//! Starting, pausing, continuing and ending a campaign.

use chrono::{DateTime, Days, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::campaigns::participants;
use siphon_core::{agents, backup};
use siphon_db::sqlx;
use siphon_protocol::message::{PROTOCOL, PROTOCOL_ATTACHMENTS, PROTOCOL_PEOPLE};
use siphon_protocol::state::WantedState;
use uuid::Uuid;

mod common;
use common::ready::{World, text};
use common::scripted::eventually;
use common::*;

impl World {
    fn id(&self) -> Uuid {
        self.campaign.rsplit('/').next().unwrap().parse().unwrap()
    }

    async fn go(&mut self, step: &str) -> (StatusCode, Value) {
        let url = format!("{}/{step}", self.campaign);
        self.operator.post(&url, json!({})).await
    }

    /// Does a step that has to work. Returns the campaign as it is then.
    async fn done(&mut self, step: &str) -> Value {
        let (status, v) = self.go(step).await;
        assert_eq!(status, StatusCode::OK, "{step}: {v}");
        v
    }

    async fn refused(&mut self, step: &str, words: &str) {
        let (status, v) = self.go(step).await;
        assert_eq!(status, StatusCode::CONFLICT, "{step}: {v}");
        assert!(v.to_string().contains(words), "“{words}” is not in {v}");
    }

    async fn now(&mut self) -> Value {
        self.operator.get(&self.campaign).await.1
    }

    /// What its agent would get, as soon as everything is made.
    async fn wanted(&self) -> WantedState {
        let ctx = &self.app.ctx;
        let server = agents::server_key(ctx).await.unwrap().public();
        loop {
            if let Some((signed, _)) = agents::wanted::next(ctx, self.agent, PROTOCOL)
                .await
                .unwrap()
            {
                return signed.open(&server, self.agent).unwrap();
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// Whether the pages of the campaign can be opened.
    async fn is_served(&self) -> bool {
        let id = self.id();
        let state = self.wanted().await;
        state.campaigns.iter().any(|c| c.id == id && c.serve)
    }

    /// The names of the audit entries about the campaign, the oldest first.
    async fn log(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT event FROM audit_log WHERE subject_id = $1 ORDER BY seq")
            .bind(self.id())
            .fetch_all(&self.app.ctx.db.pool)
            .await
            .unwrap()
    }

    async fn stop_engagement(&mut self) {
        let url = format!("/api/v1/engagements/{}/stop", self.engagement);
        let (status, v) = self
            .operator
            .post(&url, json!({"reason": "Something is wrong"}))
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    async fn lift(&mut self) {
        let url = format!("/api/v1/engagements/{}/resume", self.engagement);
        let (status, v) = self
            .operator
            .post(&url, json!({"reason": "All is well"}))
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
}

fn backups(app: &TestApp) -> Vec<String> {
    let folder = std::fs::read_dir(&app.ctx.settings.backup_dir);
    let names = folder.into_iter().flatten();
    let names = names.map(|f| f.unwrap().file_name().into_string().unwrap());
    names
        .filter(|n| n.ends_with("-campaign.siphonbak"))
        .collect()
}

#[tokio::test]
async fn it_starts_only_when_everything_is_there() {
    let mut w = World::new().await;
    // It asks the mail server and the address itself, also when nobody did before.
    let list = w.list.rsplit('/').next().unwrap().to_string();
    w.set(json!({"lists": []})).await;
    w.refused("start", "Choose a list with people.").await;
    w.set(json!({"lists": [list]})).await;
    w.mailbox.answer(
        "connect",
        common::mailbox::Answer::Say("421 Come back tomorrow"),
    );
    w.refused("start", "Come back tomorrow").await;
    w.mailbox.recover();
    w.web.answer(common::ready::LEADS_ELSEWHERE);
    w.refused("start", "something else answers there").await;
    w.web.answer(common::ready::LEADS_ON);
    assert_eq!(w.now().await["state"], "draft");
    assert_eq!(backups(&w.app), [""; 0]);
    // What is only advised is not in the way: nobody sent a test email.
    let before = Utc::now();
    let v = w.done("start").await;
    assert_eq!(v["state"], "running");
    let started: DateTime<Utc> = text(&v["started_at"]).parse().unwrap();
    assert!(started >= before && v["begins"] == v["started_at"], "{v}");
    assert_eq!(v["version_since"], v["started_at"]);
    assert_eq!(v["checks"], json!([]));
    w.refused("start", "has started already").await;
    assert!(w.log().await.ends_with(&["campaign.started".into()]));

    // Only operators do any of this.
    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    for step in ["start", "pause", "continue", "end"] {
        let url = format!("{}/{step}", w.campaign);
        assert_eq!(
            viewer.post(&url, json!({})).await.0,
            StatusCode::FORBIDDEN,
            "{step}"
        );
    }
}

#[tokio::test]
async fn the_start_fixes_who_takes_part_and_what_is_known_of_them() {
    let mut w = World::new().await;
    let jan = json!({"email": "jan@acme.com", "first_name": "Jan", "last_name": "Nowak"});
    let jan = w.person(jan).await;
    w.person(json!({"email": "eve@acme.de", "first_name": "Eve", "last_name": "Weber"}))
        .await;
    w.refused("start", "acme.de").await;
    w.set(json!({"leave_out": true})).await;
    let v = w.done("start").await;
    assert_eq!(v["people"], 2);

    // What happens to the list afterwards changes nothing.
    let (status, v) = w.operator.put(&jan, json!({"first_name": "Johann"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.person(json!({"email": "late@acme.com", "first_name": "Late", "last_name": "Comer"}))
        .await;
    let list = w.list.clone();
    assert_eq!(w.operator.delete(&list).await.0, StatusCode::NO_CONTENT);
    let all = participants::of(&w.app.ctx, w.id()).await.unwrap();
    let mut names: Vec<(&str, &str)> = all
        .iter()
        .map(|(_, p)| (p.person.email.as_str(), p.person.first_name.as_str()))
        .collect();
    names.sort_unstable();
    assert_eq!(names, [("anna@acme.com", "Anna"), ("jan@acme.com", "Jan")]);
    assert_ne!(all[0].1.token(), all[1].1.token());
    assert_eq!(w.now().await["people"], 2);
    assert!(w.is_served().await);
}

#[tokio::test]
async fn the_start_makes_a_backup_that_has_it() {
    let mut w = World::new().await;
    w.done("start").await;
    eventually("there is a backup", async || backups(&w.app).len() == 1).await;
    let file = w.app.ctx.settings.backup_dir.join(&backups(&w.app)[0]);
    eventually("it is known", async || {
        let known = sqlx::query_scalar("SELECT backup FROM campaigns");
        let known: Option<String> = known.fetch_one(&w.app.ctx.db.pool).await.unwrap();
        known.as_deref() == Some("made")
    })
    .await;

    // On another server it is there with its people, and waits for somebody.
    let other = TestApp::with_keys_of(&w.app).await;
    backup::restore(&other.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(participants::of(&other.ctx, w.id()).await.unwrap().len(), 1);
    let mut operator = other.member(w.company, &["operator"]).await;
    let (_, v) = operator.get(&w.campaign).await;
    assert_eq!(
        (&v["state"], &v["paused"]["why"]),
        (&json!("paused"), &json!("restored"))
    );
    let (status, v) = operator
        .post(&format!("{}/continue", w.campaign), json!({}))
        .await;
    assert_eq!(
        (status, &v["state"]),
        (StatusCode::OK, &json!("running")),
        "{v}"
    );
    let (_, log) = other
        .admin()
        .await
        .get("/api/v1/utils/auditlog?type=backup.restored")
        .await;
    assert_eq!(log["results"][0]["data"]["paused_campaigns"], 1, "{log}");
}

/// No backup is no reason to do nothing, but somebody has to know.
/// They are numbered, and the numbers go on after the restore.
#[tokio::test]
async fn closed_reviews_come_back_from_a_backup() {
    let w = World::new().await;
    let step = format!(
        "INSERT INTO review_steps (campaign_id, step, by_name) VALUES ('{}', 'closed', '\\x00')",
        w.id()
    );
    w.sql(&step).await;
    w.sql(&step).await;
    let file = backup::create_in_dir(&w.app.ctx, "test").await.unwrap();
    let other = TestApp::with_keys_of(&w.app).await;
    backup::restore(&other.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    let pool = &other.ctx.db.pool;
    sqlx::query(&step).execute(pool).await.unwrap();
    let ids = sqlx::query_scalar("SELECT id FROM review_steps ORDER BY id");
    let ids: Vec<i64> = ids.fetch_all(pool).await.unwrap();
    assert_eq!(ids, [1, 2, 3]);
}

#[tokio::test]
async fn it_starts_without_a_backup_and_says_so() {
    let mut w = World::new().await;
    let mut admin = w.app.admin().await;
    std::fs::write(&w.app.ctx.settings.backup_dir, "not a folder").unwrap();
    w.done("start").await;
    eventually("administrators know", async || {
        let (_, all) = admin.get("/api/v1/users/self/notifications/").await;
        all.to_string().contains("Remote work")
    })
    .await;
    assert_eq!(w.now().await["backup"], "failed");
}

#[tokio::test]
async fn a_pause_leaves_the_pages_and_an_end_closes_them() {
    let mut w = World::new().await;
    for step in ["pause", "continue", "end"] {
        w.refused(step, "has not started").await;
    }
    w.done("start").await;
    w.refused("continue", "is not paused").await;
    let v = w.done("pause").await;
    assert_eq!(
        (&v["state"], &v["paused"]["why"]),
        (&json!("paused"), &json!("operator"))
    );
    assert!(w.is_served().await);
    // Somebody else was faster: nothing changes.
    assert_eq!(w.done("pause").await["paused"], v["paused"]);
    let v = w.done("continue").await;
    assert_eq!(
        (&v["state"], &v["paused"]),
        (&json!("running"), &Value::Null)
    );
    w.done("pause").await;
    let v = w.done("end").await;
    assert_eq!((&v["state"], &v["paused"]), (&json!("ended"), &Value::Null));
    assert!(!w.is_served().await);
    let ended = v["ended_at"].clone();
    assert_eq!(w.done("end").await["ended_at"], ended);
    for step in ["start", "pause", "continue"] {
        w.refused(step, "has ended").await;
    }
    let steps = ["started", "paused", "continued", "paused", "ended"];
    let steps: Vec<String> = steps.iter().map(|s| format!("campaign.{s}")).collect();
    assert!(w.log().await.ends_with(&steps), "{:?}", w.log().await);
}

#[tokio::test]
async fn after_a_stop_somebody_has_to_continue_it() {
    let mut w = World::new().await;
    w.done("start").await;
    w.stop_engagement().await;
    let v = w.now().await;
    assert_eq!(
        (&v["state"], &v["paused"]["why"]),
        (&json!("paused"), &json!("stopped"))
    );
    assert!(!w.is_served().await);
    w.refused("continue", "This engagement is stopped").await;
    w.lift().await;
    let after = w.now().await;
    assert_eq!(
        (&after["state"], &after["paused"]),
        (&json!("paused"), &v["paused"])
    );
    // The pages are back, only the emails wait.
    assert!(w.is_served().await);
    assert_eq!(w.done("continue").await["state"], "running");

    // One that ends during the stop stays that way, and a new one does not start.
    w.stop_engagement().await;
    assert_eq!(w.done("end").await["state"], "ended");
    w.lift().await;
    assert_eq!(w.now().await["state"], "ended");
}

#[tokio::test]
async fn nothing_starts_in_a_stopped_engagement() {
    let mut w = World::new().await;
    w.stop_engagement().await;
    w.refused("start", "This engagement is stopped").await;
    w.lift().await;
    assert_eq!(w.now().await["state"], "draft");
    w.done("start").await;
}

#[tokio::test]
async fn it_waits_for_its_day_and_ends_with_the_engagement() {
    let mut w = World::new().await;
    let (_, e) = w
        .operator
        .get(&format!("/api/v1/engagements/{}", w.engagement))
        .await;
    let tomorrow = Utc::now().date_naive() + Days::new(1);
    w.set(json!({"schedule": {"date": tomorrow, "time": "10:15"}}))
        .await;
    let v = w.done("start").await;
    assert_eq!(v["state"], "waiting", "{e}");
    assert!(w.is_served().await);
    let begins: DateTime<Utc> = text(&v["begins"]).parse().unwrap();
    assert!(begins > Utc::now());
    assert_eq!(w.done("pause").await["state"], "paused");
    assert_eq!(w.done("continue").await["state"], "waiting");
    w.sql("UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'")
        .await;
    assert_eq!(w.now().await["state"], "ended");
    w.refused("continue", "This engagement is over").await;
}

/// Without its place the agent would forget how far everybody got.
#[tokio::test]
async fn the_place_of_a_running_campaign_stays() {
    let mut w = World::new().await;
    w.done("start").await;
    let url = w.address.clone();
    for change in [
        json!({"host": "other.example.com"}),
        json!({"port": 9443}),
        json!({"https": false}),
        json!({"certificate": "own"}),
    ] {
        let (status, v) = w.operator.patch(&url, change.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{change}: {v}");
        assert!(v.to_string().contains("Remote work"), "{v}");
    }
    let (status, v) = w
        .operator
        .patch(
            &url,
            json!({"neutral": "redirect", "neutral_url": "https://www.example.com/"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // Another machine can take over, for example when the first one is broken.
    let (other, _) = w.app.agent("Agent 2").await;
    let (status, v) = w.operator.patch(&url, json!({"agent": other})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let link = w.now().await["address"]["url"].clone();
    w.done("end").await;
    let (status, v) = w.operator.patch(&url, json!({"port": 9443})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.operator.delete(&url).await.0, StatusCode::NO_CONTENT);
    // It is still known where the links led.
    let v = w.now().await;
    assert_eq!((&v["address"], &v["link_origin"]), (&Value::Null, &link));
}

/// The usual end: nobody has to end anything before the next engagement can use the same place.
#[tokio::test]
async fn what_an_engagement_that_is_over_used_can_go() {
    let mut w = World::new().await;
    w.done("start").await;
    w.done("pause").await;
    let (address, sender) = (w.address.clone(), w.sender.clone());
    assert_eq!(w.operator.delete(&sender).await.0, StatusCode::CONFLICT);
    let over = "UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'";
    w.sql(over).await;

    // What people got stays as it was.
    let (_, copy) = w.operator.get(&w.copy).await;
    let page = &copy["stages"][0];
    let page_url = format!("{}/stages/{}", w.copy, text(&page["id"]));
    let body = json!({"version": page["version"], "name": "Other"});
    let email_url = format!("{}/email", w.copy);
    let email = w.operator.get(&email_url).await.1;
    for (status, v) in [
        w.operator.patch(&page_url, body).await,
        w.operator.delete(&page_url).await,
        w.operator
            .put(
                &email_url,
                json!({"version": email["version"], "subject": "Other"}),
            )
            .await,
        w.operator
            .patch(
                &w.copy.clone(),
                json!({"redirect_url": "https://x.example"}),
            )
            .await,
        w.operator
            .patch(&w.campaign.clone(), json!({"close_links": false}))
            .await,
    ] {
        assert_eq!(status, StatusCode::CONFLICT, "{v}");
        assert!(v.to_string().contains("ended"), "{v}");
    }
    assert_eq!(w.now().await["version"], 1);
    let (status, v) = w
        .operator
        .patch(&w.campaign.clone(), json!({"name": "Spring"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");

    // Something that takes nothing away ends nothing: the engagement can still be extended.
    let (status, v) = w
        .operator
        .patch(
            &address,
            json!({"neutral": "redirect", "neutral_url": "https://x.example/"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.now().await["ended_at"], Value::Null);
    let (status, v) = w.operator.patch(&address, json!({"port": 9443})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let v = w.now().await;
    assert_eq!(v["state"], "ended");
    assert!(v["ended_at"].is_string(), "{v}");
    assert_eq!(w.log().await.last().unwrap(), "campaign.ended");
    assert_eq!(w.operator.delete(&address).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.operator.delete(&sender).await.0, StatusCode::NO_CONTENT);
}

/// The sender is of the company, so other engagements can still need it.
#[tokio::test]
async fn a_sender_goes_only_when_all_its_campaigns_are_over() {
    let mut w = World::new().await;
    w.done("start").await;
    let over = "UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'";
    w.sql(over).await;
    // One more engagement with a campaign that goes on, as far as this matters.
    let other = w.app.engagement(w.company).await;
    let copy = "INSERT INTO campaigns (id, engagement_id, name, sender_id, web_address_id, \
        test_token, started_at, begins, version_since, link_origin) \
        SELECT gen_random_uuid(), $1, 'Autumn', sender_id, web_address_id, test_token, now(), \
        now(), now(), link_origin FROM campaigns";
    let pool = &w.app.ctx.db.pool;
    sqlx::query(copy).bind(other).execute(pool).await.unwrap();
    let scenario = "INSERT INTO scenarios (id, company_id, name, campaign_id) \
        SELECT gen_random_uuid(), $1, 'x', id FROM campaigns WHERE name = 'Autumn'";
    let scenario = sqlx::query(scenario).bind(w.company);
    scenario.execute(pool).await.unwrap();
    let sender = w.sender.clone();
    let (status, v) = w.operator.delete(&sender).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v.to_string().contains("“Autumn”"), "{v}");
    assert!(!v.to_string().contains("Remote work"), "{v}");
    // Nothing was ended for it.
    assert_eq!(w.now().await["ended_at"], Value::Null);
}

/// People get every change at once, so what holds for the start holds for each of them.
#[tokio::test]
async fn answers_never_travel_openly_after_the_start() {
    let mut w = World::new().await;
    let (_, copy) = w.operator.get(&w.copy).await;
    let page = copy["stages"][1].clone();
    let url = format!("{}/stages/{}", w.copy, text(&page["id"]));
    let (_, page) = w.operator.get(&url).await;
    // Without what people type everything can be at an address without HTTPS.
    let only_seen = |page: &Value| {
        let mut fields = page["fields"].clone();
        for field in fields.as_array_mut().unwrap() {
            field["handling"] = json!("record_only");
        }
        fields
    };
    for number in 0..2 {
        let (_, copy) = w.operator.get(&w.copy).await;
        let id = text(&copy["stages"][number]["id"]);
        let (_, page) = w.operator.get(&format!("{}/stages/{id}", w.copy)).await;
        w.page(number, json!({"fields": only_seen(&page), "rules": []}))
            .await;
    }
    w.done("start").await;
    w.sql("UPDATE web_addresses SET https = false, certificate = 'none'")
        .await;
    assert!(w.is_served().await);
    assert_eq!(w.now().await["problem"], Value::Null);

    for handling in ["keep", "username", "password", "one_time_code"] {
        let (_, now) = w.operator.get(&url).await;
        let mut fields = now["fields"].clone();
        fields[0]["handling"] = json!(handling);
        let body = json!({"version": now["version"], "fields": fields});
        let (status, v) = w.operator.patch(&url, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{handling}: {v}");
        assert!(v.to_string().contains("HTTPS"), "{v}");
    }
    let (_, now) = w.operator.get(&url).await;
    let version = &now["version"];
    let html = b"<form><input name=\"answer\"><button>Send</button></form>";
    let import = format!(
        "{}/import?stage={}&version={version}",
        w.copy,
        text(&page["id"])
    );
    let (status, v) = w.operator.upload(&import, "file", "page.html", html).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v.to_string().contains("HTTPS"), "{v}");
    // A page that asks for nothing is still welcome.
    w.page(1, json!({"name": "Sign in here"})).await;
    assert!(w.is_served().await);

    // Whatever way it got there.
    let kept = json!(page["fields"]).to_string();
    let sql = format!("UPDATE stages SET fields = '{kept}' WHERE name = 'Sign in here'");
    w.sql(&sql).await;
    w.sql("UPDATE scenarios SET updated = now()").await;
    assert!(!w.is_served().await);
    let problem = text(&w.now().await["problem"]);
    assert!(problem.contains("“Sign in here”"), "{problem}");
    assert!(problem.contains("HTTPS"), "{problem}");
}

/// Then its links lead nowhere, and nobody would notice it.
#[tokio::test]
async fn it_says_when_its_pages_cannot_be_shown_any_more() {
    let mut w = World::new().await;
    assert_eq!(w.done("start").await["problem"], Value::Null);
    let (_, copy) = w.operator.get(&w.copy).await;
    let stages = copy["stages"].as_array().unwrap().iter();
    let pages = stages.map(|s| format!("{}/stages/{}", w.copy, text(&s["id"])));
    let pages: Vec<String> = pages.collect();
    let url = format!("{}/files?path=desk.png", pages[0]);
    let png = b"\x89PNG\r\n\x1a\n made up";
    let (status, v) = w.operator.upload(&url, "file", "desk.png", png).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let html = "<img src=\"desk.png\" alt=\"\">";
    w.page(0, json!({"html": html, "fields": [], "rules": []}))
        .await;
    assert!(w.is_served().await);
    for folder in std::fs::read_dir(&w.app.ctx.settings.media_root).unwrap() {
        std::fs::remove_dir_all(folder.unwrap().path()).unwrap();
    }
    // With another name on them they are made again.
    w.sql("UPDATE companies SET name = 'Acme Group'").await;
    assert!(!w.is_served().await);
    let problem = text(&w.now().await["problem"]);
    assert!(
        problem.starts_with("The pages cannot be shown: "),
        "{problem}"
    );
    assert!(problem.contains("desk.png"), "{problem}");

    for page in &pages {
        assert_eq!(w.operator.delete(page).await.0, StatusCode::NO_CONTENT);
    }
    assert!(!w.is_served().await);
    let nothing = "This campaign has no page any more, so its links lead nowhere.";
    assert_eq!(w.now().await["problem"], nothing);
    assert_eq!(w.done("end").await["problem"], Value::Null);
}

/// Somebody can click twice, and two people can be there at the same time.
#[tokio::test(flavor = "multi_thread")]
async fn it_starts_once() {
    let w = World::new().await;
    let url = format!("{}/start", w.campaign);
    let (mut a, mut b) = (w.operator.clone(), w.operator.clone());
    let (a, b) = tokio::join!(a.post(&url, json!({})), b.post(&url, json!({})));
    let mut answers = [a.0, b.0];
    answers.sort_unstable();
    assert_eq!(
        answers,
        [StatusCode::OK, StatusCode::CONFLICT],
        "{a:?} {b:?}"
    );
    assert_eq!(participants::of(&w.app.ctx, w.id()).await.unwrap().len(), 1);
    let started = w
        .log()
        .await
        .iter()
        .filter(|e| *e == "campaign.started")
        .count();
    assert_eq!(started, 1);
}

#[tokio::test]
async fn a_campaign_never_loses_its_signed_file() {
    let mut w = World::started(1).await;
    let url = format!("/api/v1/engagements/{}", w.engagement);
    let files = format!("{url}/authorizations");
    let covers = |e: &Value| e["scope_authorization"].as_str().unwrap().to_string();
    let first = covers(&w.operator.get(&url).await.1);
    let (status, said) = w.operator.delete(&format!("{files}/{first}")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{said}");
    assert!(said.to_string().contains("under way"), "{said}");
    assert_eq!(covers(&w.operator.get(&url).await.1), first);

    // Neither while everything is stopped, for it can go on.
    let stopped = w.operator.post(&format!("{url}/stop"), json!({})).await;
    assert_eq!(stopped.0, StatusCode::OK);
    let refused = w.operator.delete(&format!("{files}/{first}")).await;
    assert_eq!(refused.0, StatusCode::CONFLICT);
    let on = json!({"reason": "Go on"});
    let (status, _) = w.operator.post(&format!("{url}/resume"), on).await;
    assert_eq!(status, StatusCode::OK);

    // With the right one it goes on, without a break.
    let (_, right) = w
        .operator
        .upload(&files, "file", "right.pdf", b"%PDF right")
        .await;
    let (status, e) = w.operator.delete(&format!("{files}/{first}")).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["scope_authorization"], right["id"]);
    assert_eq!(e["state"], "running");

    w.step("end").await;
    let right = covers(&e);
    let (status, e) = w.operator.delete(&format!("{files}/{right}")).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["missing"], json!(["authorization"]));
}

#[tokio::test]
async fn a_running_campaign_gets_no_attachment_that_its_agent_ignores() {
    let mut w = World::started(0).await;
    w.connect(PROTOCOL_ATTACHMENTS - 1, Vec::new()).await;
    let url = format!("{}/email", w.copy);
    let change = async |w: &mut World, mut body: Value| {
        body["version"] = w.operator.get(&url).await.1["version"].clone();
        w.operator.put(&url, body).await
    };
    let html = "<a href=\"{{ link }}\">Go</a><img src=\"{{ qrcode }}\">";
    let a = json!({"id": Uuid::new_v4(), "kind": "pptx", "name": "Rules"});
    for body in [json!({"html": html}), json!({"attachments": [a]})] {
        // Whoever scans or opens them would only get “Not found”.
        let (status, v) = change(&mut w, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{v}");
        let said = text(&v["detail"]);
        assert!(said.contains("“Agent 1” is too old"), "{said}");
    }
    let other = json!({"subject": "Another"});
    assert_eq!(change(&mut w, other).await.0, StatusCode::OK);
    w.connect(PROTOCOL, Vec::new()).await;
    let (status, v) = change(&mut w, json!({"html": html})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

/// Somebody can move the address of a running campaign to another agent.
#[tokio::test]
async fn a_campaign_says_when_its_agent_ignores_its_qr_codes() {
    let mut w = World::started(0).await;
    let url = format!("{}/email", w.copy);
    let version = w.operator.get(&url).await.1["version"].clone();
    let html = "<a href=\"{{ link }}\">Go</a><img src=\"{{ qrcode }}\">";
    let (status, v) = w
        .operator
        .put(&url, json!({"version": version, "html": html}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.now().await["problem"], Value::Null);
    w.connect(PROTOCOL_ATTACHMENTS - 1, Vec::new()).await;
    let said = w.now().await["problem"].to_string();
    assert!(said.contains("“Agent 1” is too old for QR codes"), "{said}");
    w.connect(PROTOCOL, Vec::new()).await;
    assert_eq!(w.now().await["problem"], Value::Null);
}

#[tokio::test]
async fn a_running_campaign_gets_no_rule_that_its_agent_ignores() {
    let mut w = World::started(0).await;
    w.connect(PROTOCOL_PEOPLE - 1, Vec::new()).await;
    let (_, copy) = w.operator.get(&w.copy).await;
    let url = format!("{}/stages/{}", w.copy, text(&copy["stages"][0]["id"]));
    let test = json!({"is": "one_of", "value": ["HR"]});
    let rules = json!([{"person": "department", "test": test, "then": {"do": "finish"}}]);
    let change = async |w: &mut World, rules: &Value| {
        let (_, page) = w.operator.get(&url).await;
        let body = json!({"version": page["version"], "rules": rules});
        w.operator.patch(&url, body).await
    };
    // With it this agent would serve nothing from now on.
    let (status, v) = change(&mut w, &rules).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    let said = text(&v["detail"]);
    assert!(said.contains("“Agent 1” is too old"), "{said}");
    assert_eq!(change(&mut w, &json!([])).await.0, StatusCode::OK);
    w.connect(PROTOCOL, Vec::new()).await;
    let (status, v) = change(&mut w, &rules).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}
