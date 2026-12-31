//! The emails of a running campaign, with a real connection to a mail server.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Days, Utc};
use http::StatusCode;
use mail_parser::{MessageParser, MimeHeaders};
use serde_json::{Value, json};
use siphon_core::{AppContext, sending};
use siphon_db::sqlx;
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

mod common;
use common::mailbox::{Answer, Arrived};
use common::ready::{World, text};
use common::scripted::eventually;

/// Long enough for an email that must not go out to go out.
const QUIET: Duration = Duration::from_millis(2500);

/// A server that sends, until this is dropped.
struct Sending {
    _end: DropGuard,
    task: tokio::task::JoinHandle<()>,
}

fn sending(ctx: &AppContext) -> Sending {
    let end = CancellationToken::new();
    let task = tokio::spawn(sending::run(ctx.clone(), end.clone()));
    Sending {
        _end: end.drop_guard(),
        task,
    }
}

impl Sending {
    /// Everything that was on its way is written down.
    async fn over(self) {
        drop(self._end);
        self.task.await.unwrap();
    }
}

impl World {
    async fn now(&mut self) -> Value {
        self.operator.get(&self.campaign).await.1
    }

    /// One more campaign like this one, which is started too, and is the one of this from now on.
    async fn another(&mut self, like: &str) {
        let w = self;
        let ids: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM scenarios WHERE campaign_id IS NULL")
                .fetch_all(&w.app.ctx.db.pool)
                .await
                .unwrap();
        let url = format!("/api/v1/engagements/{}/campaigns", w.engagement);
        let made = w.make(&url, json!({"scenario": ids[0]})).await;
        let mut settings = w.operator.get(like).await.1;
        let mut set =
            json!({"schedule": {"days": 0}, "lists": [settings["lists"][0]["id"].take()]});
        set["sender"] = settings["sender"]["id"].take();
        set["address"] = settings["address"]["id"].take();
        w.campaign = format!("/api/v1/campaigns/{}", text(&made["id"]));
        w.copy = format!("/api/v1/scenarios/{}", text(&made["scenario"]["id"]));
        w.set(set).await;
        w.backed_up().await;
        let service = "UPDATE stages SET service_id = (SELECT id FROM services LIMIT 1)";
        w.sql(service).await;
        w.step("start").await;
        w.backed_up().await;
    }

    async fn count(&mut self, sending: &str) -> u64 {
        self.now().await["sending"][sending].as_u64().unwrap_or(999)
    }

    async fn arrive(&self, count: usize) -> Vec<Arrived> {
        eventually(&format!("{count} emails arrive"), async || {
            self.mailbox.arrived().len() >= count
        })
        .await;
        self.mailbox.arrived()
    }

    /// Nothing more arrives than there is.
    async fn quiet(&self) {
        let before = self.mailbox.arrived().len();
        tokio::time::sleep(QUIET).await;
        assert_eq!(self.mailbox.arrived().len(), before);
    }

    /// Nobody waits for the next try any longer.
    async fn hurry(&self) {
        self.sql("UPDATE participations SET planned_at = now() WHERE sending = 'planned'")
            .await;
        self.sql("UPDATE senders SET next_at = now()").await;
    }

    async fn problems(&mut self) -> Vec<Value> {
        let url = format!("{}/problems", self.campaign);
        let (status, v) = self.operator.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v.as_array().unwrap().clone()
    }
}

/// The addresses that got an email.
fn to(arrived: &[Arrived]) -> Vec<&str> {
    let mut to: Vec<&str> = arrived
        .iter()
        .flat_map(|a| &a.to)
        .map(String::as_str)
        .collect();
    to.sort_unstable();
    to
}

/// The addresses in an email, without the breaks of its encoding.
fn links(email: &str) -> BTreeSet<String> {
    let email = email.replace("=\r\n", "").replace("=3D", "=");
    let links = email.split("https://localhost").skip(1);
    links
        .map(|rest| {
            let end = rest.find(|c: char| c.is_whitespace() || "\"<>)".contains(c));
            rest[..end.unwrap_or(rest.len())].to_string()
        })
        .collect()
}

#[tokio::test]
async fn everybody_gets_an_email_with_their_own_link() {
    let mut w = World::started(2).await;
    let v = w.now().await;
    assert_eq!(
        (&v["sending"]["planned"], &v["sending"]["sent"]),
        (&json!(3), &json!(0)),
        "{v}"
    );
    let _sending = sending(&w.app.ctx);
    let arrived = w.arrive(3).await;
    assert_eq!(
        to(&arrived),
        ["anna@acme.com", "p1@acme.com", "p2@acme.com"]
    );
    let mut all = BTreeSet::new();
    for a in &arrived {
        assert_eq!((a.from.as_str(), a.to.len()), ("it@acme-support.com", 1));
        assert!(a.email.contains("X-Engagement: "), "{}", a.email);
        let own = links(&a.email);
        // The link, and the picture.
        assert_eq!(own.len(), 2, "{own:?}");
        assert!(own.iter().any(|l| l.ends_with("/picture.gif")));
        all.extend(own);
    }
    assert_eq!(all.len(), 6);
    assert!(arrived.iter().any(|a| a.email.contains("Anna")));
    eventually("all is known", async || w.count("sent").await == 3).await;
    let v = w.now().await;
    assert_eq!(
        (&v["state"], &v["sending"]["planned"]),
        (&json!("running"), &json!(0))
    );
    assert_eq!(
        w.number("SELECT count(*) FROM participations WHERE sent_from = 'it@acme-support.com'")
            .await,
        3
    );
    w.quiet().await;
}

#[tokio::test]
async fn everybody_gets_files_of_their_own() {
    let mut w = World::started(2).await;
    let id = Uuid::new_v4();
    let html = "<p>{{ first_name }}</p><a href=\"{{ link }}\">Go</a>";
    let (own, path) = (
        Uuid::new_v4(),
        format!("attachments/{}.html", Uuid::new_v4()),
    );
    let email = format!("{}/email", w.copy);
    let url = format!("{email}/files?path={path}");
    let (status, v) = w.operator.upload(&url, "file", "a", html.as_bytes()).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let version = w.operator.get(&email).await.1["version"].clone();
    let body = json!({"version": version, "attachments": [
        {"id": id, "kind": "html", "name": "For {{ first_name }}", "html": "{{ last_name }}"},
        {"id": own, "kind": "own", "name": "Own", "file": path},
    ]});
    let (status, v) = w.operator.put(&email, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let _sending = sending(&w.app.ctx);
    let arrived = w.arrive(3).await;
    let mut opened = BTreeSet::new();
    for a in &arrived {
        let email = MessageParser::default().parse(a.email.as_bytes());
        let email = email.unwrap();
        let link = links(&email.body_html(0).unwrap())
            .into_iter()
            .next()
            .unwrap();
        let base = &link[..link.rfind('/').unwrap()];
        let all = email.attachments();
        // The pictures in the email have an id.
        let files: Vec<_> = all.filter(|p| p.content_id().is_none()).collect();
        let text = |n: usize| String::from_utf8_lossy(files[n].contents()).into_owned();
        assert!(text(0).contains(&format!("{base}/{id}.png")), "{}", text(0));
        assert!(
            text(1).contains(&format!("{base}/{own}.html")),
            "{}",
            text(1)
        );
        opened.insert(base.to_string());
        if a.to == ["anna@acme.com"] {
            assert_eq!(files[0].attachment_name(), Some("For Anna.html"));
            assert!(text(1).contains("<p>Anna</p>"), "{}", text(1));
        }
    }
    assert_eq!(opened.len(), 3);
    w.quiet().await;
}

#[tokio::test]
async fn emails_leave_with_the_headers_of_that_moment() {
    let mut w = World::started(1).await;
    let (sender, engagement) = (w.sender.clone(), w.engagement);
    let mark = format!("/api/v1/engagements/{engagement}/mark");
    let body = json!({"headers": [{"name": "Reply-To", "value": "help@acme-support.com"}]});
    let (status, v) = w.operator.patch(&sender, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let body = json!({"mark": {"name": "X-Phish-Test", "value": "acme 2026"}});
    let (status, v) = w.operator.put(&mark, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let _sending = sending(&w.app.ctx);
    for a in w.arrive(2).await {
        let head = a.email.split_once("\r\n\r\n").unwrap().0;
        for line in ["Reply-To: help@acme-support.com", "X-Phish-Test: acme 2026"] {
            assert!(head.lines().any(|l| l == line), "{head}");
        }
        assert!(!head.contains("X-Engagement"), "{head}");
    }
}

#[tokio::test]
async fn the_first_email_waits_until_the_agent_has_the_pages() {
    let mut w = World::started(0).await;
    let not_yet = "UPDATE agents SET applied_epoch = NULL, applied_counter = NULL";
    w.sql(not_yet).await;
    let _sending = sending(&w.app.ctx);
    w.quiet().await;
    let v = w.now().await;
    assert!(
        text(&v["sending"]["waits"]).contains("has not confirmed"),
        "{v}"
    );
    // The state before the one with everybody in it is not enough.
    let known = "SELECT count(*) FROM agent_campaigns";
    eventually("the server knows which state it is", async || {
        w.number(known).await == 1
    })
    .await;
    let from = "FROM agent_campaigns c WHERE c.agent_id = agents.id";
    w.sql(&format!(
        "UPDATE agents SET applied_epoch = c.epoch, applied_counter = c.counter - 1 {from}"
    ))
    .await;
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 0);
    w.sql(&format!(
        "UPDATE agents SET applied_counter = c.counter {from}"
    ))
    .await;
    w.arrive(1).await;
}

#[tokio::test]
async fn it_waits_while_the_agent_is_away() {
    let mut w = World::started(0).await;
    w.disconnect().await;
    let _sending = sending(&w.app.ctx);
    w.quiet().await;
    let v = w.now().await;
    assert_eq!(v["state"], "running");
    assert!(text(&v["sending"]["waits"]).contains("Agent 1"), "{v}");
    w.connect(siphon_protocol::message::PROTOCOL, Vec::new())
        .await;
    w.arrive(1).await;
    eventually("nothing is in the way", async || {
        w.now().await["sending"]["waits"] == Value::Null
    })
    .await;
}

#[tokio::test]
async fn nothing_goes_out_before_the_backup() {
    let mut w = World::started(0).await;
    w.sql("UPDATE campaigns SET backup = NULL").await;
    let _sending = sending(&w.app.ctx);
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 0);
    // The server was interrupted, so nobody makes it any more.
    w.sql("UPDATE campaigns SET started_at = now() - interval '1 hour'")
        .await;
    w.arrive(1).await;
    assert_eq!(w.now().await["backup"], "made");
}

/// The database can be away just when a backup is ready.
#[tokio::test]
async fn a_backup_that_cannot_be_noted_stops_nothing_for_long() {
    let mut w = World::started(0).await;
    // A sequence keeps its number when everything else is taken back.
    for sql in [
        "CREATE SEQUENCE notes",
        "CREATE FUNCTION away() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN IF nextval('notes') = 1 THEN RAISE 'away'; END IF; RETURN NEW; END $$",
        "UPDATE campaigns SET backup = NULL, started_at = now() - interval '1 hour'",
        "CREATE TRIGGER away BEFORE UPDATE OF backup ON campaigns \
         FOR EACH ROW EXECUTE FUNCTION away()",
    ] {
        w.sql(sql).await;
    }
    let folder = w.app.ctx.settings.backup_dir.clone();
    let backups = || std::fs::read_dir(&folder).unwrap().count();
    let before = backups();
    let _sending = sending(&w.app.ctx);
    w.arrive(1).await;
    assert_eq!(w.now().await["backup"], "made");
    assert_eq!(w.number("SELECT last_value FROM notes").await, 2);
    // The one that is there is enough.
    assert_eq!(backups(), before + 1);
}

#[tokio::test]
async fn after_eight_tries_it_gives_up() {
    let mut w = World::started(1).await;
    w.mailbox
        .answer("RCPT TO:<anna", Answer::Say("451 4.7.1 Greylisted"));
    let _sending = sending(&w.app.ctx);
    // The others do not wait for it.
    assert_eq!(to(&w.arrive(1).await), ["p1@acme.com"]);
    for tries in 1..8 {
        eventually(&format!("try {tries}"), async || {
            w.number("SELECT coalesce(max(tries), 0)::bigint FROM participations WHERE sending = 'planned'")
                .await
                == tries
        })
        .await;
        let wait = "SELECT extract(epoch FROM max(planned_at) - now())::bigint \
                    FROM participations WHERE sending = 'planned'";
        assert!(w.number(wait).await > 30 * tries, "try {tries}");
        let problem = w.problems().await[0].clone();
        assert_eq!(
            (&problem["sending"], &problem["tries"]),
            (&json!("planned"), &json!(tries))
        );
        assert!(
            text(&problem["reason"]).contains("451 4.7.1 Greylisted"),
            "{problem}"
        );
        w.hurry().await;
    }
    eventually("it is given up", async || w.count("refused").await == 1).await;
    let problems = w.problems().await;
    assert_eq!(problems.len(), 1);
    assert_eq!(
        (&problems[0]["sending"], &problems[0]["email"]),
        (&json!("refused"), &json!("anna@acme.com"))
    );
    assert!(text(&problems[0]["reason"]).contains("Greylisted"));
    let tried = w.mailbox.heard();
    assert_eq!(
        tried
            .iter()
            .filter(|l| l.starts_with("RCPT TO:<anna"))
            .count(),
        8
    );
    // What went out has no problem, and somebody can try the other one again.
    w.mailbox.recover();
    let again = format!(
        "/api/v1/participations/{}/send_again",
        text(&problems[0]["id"])
    );
    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    assert_eq!(
        viewer.post(&again, json!({})).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, v) = w.operator.post(&again, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(to(&w.arrive(2).await), ["anna@acme.com", "p1@acme.com"]);
    eventually("it is out", async || w.count("sent").await == 2).await;
    assert!(w.problems().await.is_empty());
    let (status, v) = w.operator.post(&again, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn a_server_that_refuses_us_stops_the_campaign() {
    let mut w = World::started(1).await;
    w.mailbox
        .answer("connect", Answer::Say("554 5.7.1 Not from here"));
    let running = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    let v = w.now().await;
    assert_eq!(v["paused"]["why"], "sender");
    assert!(
        text(&v["paused"]["reason"]).contains("554 5.7.1 Not from here"),
        "{v}"
    );
    assert_eq!(v["sending"]["planned"], 2);
    let (_, told) = w.operator.get("/api/v1/users/self/notifications/").await;
    assert!(told.to_string().contains("Remote work"), "{told}");
    let log = w.number(
        "SELECT count(*) FROM audit_log WHERE event = 'campaign.paused' AND actor_id IS NULL",
    );
    assert_eq!(log.await, 1);
    w.mailbox.recover();
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 0);
    let v = w.step("continue").await;
    assert_eq!(
        (&v["state"], &v["paused"]),
        (&json!("running"), &Value::Null)
    );
    w.arrive(2).await;

    // The same when it takes nobody's email any more.
    drop(running);
    w.sql("UPDATE participations SET sending = 'planned', planned_at = now(), tries = 0")
        .await;
    w.mailbox.answer(
        "MAIL",
        Answer::Say("550 5.7.60 You cannot send as this address"),
    );
    let _sending = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    let v = w.now().await;
    assert_eq!(
        (&v["sending"]["planned"], &v["sending"]["refused"]),
        (&json!(2), &json!(0))
    );
}

#[tokio::test]
async fn a_server_that_is_away_for_a_moment_is_tried_again() {
    let mut w = World::started(0).await;
    w.mailbox
        .answer("connect", Answer::Say("421 4.3.2 Back soon"));
    let first = sending(&w.app.ctx);
    for failures in 1..5 {
        eventually(&format!("failure {failures}"), async || {
            w.number("SELECT failures::bigint FROM senders").await == failures
        })
        .await;
        let v = w.now().await;
        assert_eq!(v["state"], "running");
        assert!(text(&v["sending"]["waits"]).contains("mail server"), "{v}");
        if failures == 2 {
            w.mailbox.recover();
            w.hurry().await;
            w.arrive(1).await;
            eventually("it counts anew", async || {
                w.number("SELECT failures::bigint FROM senders").await == 0
            })
            .await;
            break;
        }
        w.hurry().await;
    }
    first.over().await;
    w.sql("UPDATE participations SET sending = 'planned', planned_at = now()")
        .await;
    w.sql("UPDATE senders SET failures = 4, next_at = now()")
        .await;
    w.mailbox
        .answer("connect", Answer::Say("421 4.3.2 Back soon"));
    let _sending = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    assert!(text(&w.now().await["paused"]["reason"]).contains("Back soon"));
}

#[tokio::test]
async fn many_refusals_in_a_row_stop_the_campaign() {
    let mut w = World::started(8).await;
    w.mailbox
        .answer("RCPT", Answer::Say("550 5.7.1 Relaying denied"));
    let _sending = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    let v = w.now().await;
    assert_eq!(
        (&v["sending"]["refused"], &v["sending"]["planned"]),
        (&json!(5), &json!(4))
    );
    assert!(
        text(&v["paused"]["reason"]).contains("Relaying denied"),
        "{v}"
    );
}

/// As when somebody updates the server.
#[tokio::test]
async fn a_server_that_stops_finishes_the_email_on_its_way() {
    let mut w = World::started(2).await;
    w.mailbox.answer(".", Answer::Hold);
    let end = CancellationToken::new();
    let mut task = tokio::spawn(sending::run(w.app.ctx.clone(), end.clone()));
    w.arrive(1).await;
    end.cancel();
    let early = tokio::time::timeout(Duration::from_millis(300), &mut task).await;
    assert!(early.is_err());
    w.mailbox.recover();
    task.await.unwrap();
    assert_eq!((w.count("sent").await, w.count("planned").await), (1, 2));
    assert_eq!(w.mailbox.arrived().len(), 1);
}

#[tokio::test]
async fn whoever_comes_later_gets_the_corrected_email() {
    let mut w = World::started(1).await;
    w.mailbox.answer(".", Answer::Hold);
    let _sending = sending(&w.app.ctx);
    w.arrive(1).await;
    w.email(json!({"subject": "Corrected subject"})).await;
    w.mailbox.recover();
    let arrived = w.arrive(2).await;
    let has = |a: &Arrived| a.email.contains("Subject: Corrected subject");
    assert_eq!(arrived.iter().map(has).collect::<Vec<_>>(), [false, true]);
}

/// Without an email nobody gets anything, instead of an error for each person.
#[tokio::test]
async fn it_waits_when_the_email_is_gone() {
    let mut w = World::started(1).await;
    w.sql(
        "DELETE FROM scenario_emails WHERE scenario_id IN \
           (SELECT id FROM scenarios WHERE campaign_id IS NOT NULL)",
    )
    .await;
    let _sending = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    let v = w.now().await;
    assert!(text(&v["paused"]["reason"]).contains("no email"), "{v}");
    assert_eq!(v["sending"]["planned"], 2);
}

/// Makes the files of all emails unreadable, or readable again.
const DAMAGE: &str = "UPDATE stored_files SET sha256 = decode(translate(encode(sha256, 'hex'), \
                      '0123456789abcdef', 'fedcba9876543210'), 'hex')";

async fn with_a_file(w: World) -> World {
    let mut w = w.with_people(0).await;
    let url = format!("{}/email/files?path=img/logo.png", w.copy);
    let (status, v) = w.operator.upload(&url, "file", "logo.png", b"PNG").await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    w.start().await
}

/// The database or the storage can be away for a moment. Nobody has to do anything about it.
#[tokio::test]
async fn a_short_trouble_with_the_storage_stops_no_campaign() {
    let mut w = with_a_file(World::new().await).await;
    w.sql(DAMAGE).await;
    let _sending = sending(&w.app.ctx);
    w.quiet().await;
    let v = w.now().await;
    assert_eq!(
        (&v["state"], &v["sending"]["planned"]),
        (&json!("running"), &json!(1))
    );
    w.sql(DAMAGE).await;
    w.arrive(1).await;
}

#[tokio::test]
async fn a_file_that_stays_unreadable_stops_the_campaign() {
    let hasty = |s: &mut siphon_config::Settings| s.email.timeout = Duration::from_millis(800);
    let mut w = with_a_file(World::with(hasty).await).await;
    w.sql(DAMAGE).await;
    let _sending = sending(&w.app.ctx);
    eventually("it is paused", async || w.now().await["state"] == "paused").await;
    let v = w.now().await;
    let reason = text(&v["paused"]["reason"]);
    assert!(reason.contains("img/logo.png cannot be read"), "{v}");
    assert_eq!(v["sending"]["planned"], 1);
}

#[tokio::test]
async fn a_shorter_engagement_gives_the_other_emails_new_times() {
    let mut w = World::ready(9).await;
    // Its days are those of `today` below, also around midnight.
    w.sql("UPDATE engagements SET time_zone = 'UTC'").await;
    w.set(json!({"schedule": {"days": 10}})).await;
    let mut w = w.start().await;
    let last = async |w: &mut World| -> DateTime<Utc> {
        text(&w.now().await["sending"]["last"]).parse().unwrap()
    };
    let today = Utc::now().date_naive();
    assert!(last(&mut w).await.date_naive() > today + Days::new(7));
    let scope = format!("/api/v1/engagements/{}/scope", w.engagement);
    let until = |days| json!({"ends_on": today + Days::new(days)});
    let (status, v) = w.operator.put(&scope, until(3)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let now = last(&mut w).await;
    assert!(now.date_naive() <= today + Days::new(3), "{now}");
    assert_eq!(w.count("planned").await, 10);

    // For a paused one that is done when it goes on.
    w.step("pause").await;
    let (status, _) = w.operator.put(&scope, until(2)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(w.now().await["state"], "paused");
    w.step("continue").await;
    assert!(last(&mut w).await.date_naive() <= today + Days::new(2));

    // Without any time left it says so.
    w.sql("UPDATE campaigns SET hours_from = '00:00', hours_to = '00:00:01'")
        .await;
    w.sql("UPDATE engagements SET starts_on = starts_on - 7")
        .await;
    let (status, v) = w.operator.put(&scope, until(0)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let v = w.now().await;
    assert_eq!(v["state"], "running", "{v}");
    assert!(text(&v["sending"]["waits"]).contains("ends before"), "{v}");
}

#[tokio::test]
async fn nothing_goes_on_without_time_for_it() {
    let mut w = World::started(1).await;
    w.step("pause").await;
    // The working hours of the last day are over.
    let hours = "UPDATE campaigns SET hours_from = '00:00', hours_to = '00:00:01'";
    w.sql(hours).await;
    w.sql(
        "UPDATE engagements SET time_zone = 'UTC', starts_on = current_date - 1, \
           ends_on = current_date",
    )
    .await;
    let url = format!("{}/continue", w.campaign);
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v.to_string().contains("ends before"), "{v}");
    // When everybody has their email there is nothing to have time for.
    w.sql("UPDATE participations SET sending = 'sent', settled_at = now(), sent_from = 'x'")
        .await;
    w.step("continue").await;
}

/// Many mail servers end a connection after some emails.
#[tokio::test]
async fn a_connection_that_the_server_ends_costs_no_try() {
    let mut w = World::started(3).await;
    w.mailbox.answer(".", Answer::Hold);
    let _sending = sending(&w.app.ctx);
    w.arrive(1).await;
    w.mailbox
        .answer("MAIL", Answer::Once("421 4.7.0 Too many emails"));
    w.mailbox.usual(".");
    w.arrive(4).await;
    eventually("all is known", async || w.count("sent").await == 4).await;
    let tries = "SELECT sum(tries)::bigint FROM participations";
    assert_eq!(w.number(tries).await, 0);
    let heard = w.mailbox.heard();
    let hellos = heard.iter().filter(|l| l.starts_with("EHLO")).count();
    // The first one is from the check before the start.
    assert_eq!(hellos, 3);
}

/// At most the email that is on its way still leaves.
#[tokio::test]
async fn a_stop_in_the_middle_ends_it() {
    for change in ["stop", "pause", "last day"] {
        let mut w = World::started(5).await;
        w.mailbox.answer(".", Answer::Hold);
        let _sending = sending(&w.app.ctx);
        eventually("the first one is on its way", async || {
            w.mailbox.arrived().len() == 1
        })
        .await;
        match change {
            "stop" => {
                let url = format!("/api/v1/engagements/{}/stop", w.engagement);
                let (status, v) = w.operator.post(&url, json!({"reason": "Stop"})).await;
                assert_eq!(status, StatusCode::OK, "{v}");
            }
            "pause" => {
                w.step("pause").await;
            }
            _ => {
                w.sql("UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'")
                    .await;
            }
        }
        w.mailbox.recover();
        eventually("it is known", async || w.count("sent").await == 1).await;
        w.quiet().await;
        let v = w.now().await;
        assert_eq!(
            (&v["sending"]["planned"], w.mailbox.arrived().len()),
            (&json!(5), 1),
            "{change}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_servers_send_each_email_once() {
    let mut w = World::started(29).await;
    let mut other = w.app.ctx.clone();
    other.agents = Arc::default();
    let _connected = other.agents.connect(w.agent);
    let _both = (sending(&w.app.ctx), sending(&other));
    let arrived = w.arrive(30).await;
    assert_eq!(arrived.len(), 30);
    // Together they are not faster than the mail server allows: 1000 in a minute.
    let took = arrived[29].at.unwrap() - arrived[0].at.unwrap();
    assert!(took >= Duration::from_millis(1600), "{took:?}");
    assert_eq!(to(&arrived).into_iter().collect::<BTreeSet<_>>().len(), 30);
    eventually("all is known", async || w.count("sent").await == 30).await;
    w.quiet().await;
}

/// Nobody knows whether the email arrived, so nobody gets it twice by accident.
#[tokio::test]
async fn a_crash_and_a_broken_connection_leave_it_unclear() {
    let mut w = World::started(1).await;
    w.mailbox.answer(".", Answer::Hold);
    let first = sending(&w.app.ctx);
    eventually("one is on its way", async || {
        w.count("on_its_way").await == 1
    })
    .await;
    eventually("the server has it", async || w.mailbox.arrived().len() == 1).await;
    first.task.abort();
    w.mailbox.recover();
    let _sending = sending(&w.app.ctx);
    // The other one goes out. This one can still be on its way from another server.
    w.arrive(2).await;
    assert_eq!(w.count("on_its_way").await, 1);
    w.sql("UPDATE participations SET claimed_at = now() - interval '1 hour' WHERE sending = 'on_its_way'").await;
    eventually("it is unclear", async || w.count("unclear").await == 1).await;
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 2);
    let problems = w.problems().await;
    assert_eq!(
        (problems.len(), &problems[0]["sending"]),
        (1, &json!("unclear"))
    );

    // Whoever asked the person decides.
    w.mailbox.answer(".", Answer::BreakOff);
    let again = format!(
        "/api/v1/participations/{}/send_again",
        text(&problems[0]["id"])
    );
    let (status, v) = w.operator.post(&again, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.arrive(3).await;
    eventually("it is unclear again", async || {
        w.count("unclear").await == 1
    })
    .await;
    w.mailbox.recover();
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 3);
    let log = "SELECT count(*) FROM audit_log WHERE event = 'campaign.send_again'";
    assert_eq!(w.number(log).await, 1);
    // After the end nobody can.
    w.step("end").await;
    let (status, v) = w.operator.post(&again, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn an_address_that_left_the_engagement_gets_nothing() {
    let mut w = World::started(0).await;
    w.sql("UPDATE engagements SET domains = '{example.org}', updated = now()")
        .await;
    let _sending = sending(&w.app.ctx);
    eventually("it is refused", async || w.count("refused").await == 1).await;
    assert_eq!(w.mailbox.arrived().len(), 0);
    let problem = w.problems().await[0].clone();
    assert!(text(&problem["reason"]).contains("engagement"), "{problem}");
    let log = "SELECT count(*) FROM audit_log WHERE event = 'campaign.address_refused'";
    assert_eq!(w.number(log).await, 1);
    assert!(!w.mailbox.heard().iter().any(|l| l.contains("anna")));
}

#[tokio::test]
async fn outside_of_working_hours_it_waits() {
    let mut w = World::started(0).await;
    // An hour that is not now, whatever time it is.
    let now = Utc::now()
        .time()
        .signed_duration_since(chrono::NaiveTime::MIN)
        .num_hours();
    let (from, to) = if now < 12 { (20, 21) } else { (3, 4) };
    w.sql(&format!(
        "UPDATE campaigns SET hours_from = '{from}:00', hours_to = '{to}:00'"
    ))
    .await;
    w.sql("UPDATE engagements SET time_zone = 'UTC'").await;
    let _sending = sending(&w.app.ctx);
    w.quiet().await;
    assert_eq!(w.mailbox.arrived().len(), 0);
    let v = w.now().await;
    assert!(
        text(&v["sending"]["waits"]).contains("working hours"),
        "{v}"
    );
    w.sql("UPDATE campaigns SET hours_from = NULL, hours_to = NULL")
        .await;
    w.arrive(1).await;
}

/// Signing in can take as long as the mail server likes.
#[tokio::test]
async fn nothing_leaves_when_the_time_ends_while_it_connects() {
    for change in [
        "UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01'",
        // An hour that is never now, on a day that is never today.
        "UPDATE campaigns SET hours_from = '00:00', hours_to = '00:00:00.000001'",
    ] {
        let mut w = World::started(0).await;
        w.mailbox.answer("connect", Answer::Hold);
        let before = w.mailbox.calls();
        let _sending = sending(&w.app.ctx);
        eventually("it connects", async || w.mailbox.calls() > before).await;
        w.sql(change).await;
        w.mailbox.recover();
        w.quiet().await;
        assert_eq!(w.mailbox.arrived().len(), 0, "{change}");
        assert_eq!(w.count("planned").await, 1, "{change}");
    }
}

/// Otherwise every later answer would be taken for the one before it.
#[tokio::test]
async fn an_answer_that_comes_too_late_is_not_taken_for_the_next() {
    let mut w = World::started(1).await;
    w.mailbox.answer("RCPT", Answer::Once("550 5.1.1 Unknown"));
    w.mailbox.answer("RSET", Answer::Hold);
    w.mailbox.answer(".", Answer::Say("554 5.7.1 Not wanted"));
    let _sending = sending(&w.app.ctx);
    eventually("the first one is refused", async || {
        w.count("refused").await == 1
    })
    .await;
    w.mailbox.usual("RSET");
    eventually("so is the second one", async || {
        w.count("planned").await + w.count("on_its_way").await == 0
    })
    .await;
    assert_eq!((w.count("sent").await, w.count("refused").await), (0, 2));
}

/// Nobody has to do anything about them.
#[tokio::test]
async fn campaigns_without_emails_left_do_not_wait_for_a_mail_server() {
    let mut w = World::ready(0).await;
    let first = w.campaign.clone();
    w.step("start").await;
    w.backed_up().await;
    w.another(&first).await;
    // All of the first one's emails are out. The second one's engagement is over.
    w.sql(
        "UPDATE participations SET sending = 'sent', settled_at = now(), sent_from = 'x' \
           WHERE campaign_id = (SELECT id FROM campaigns ORDER BY created LIMIT 1)",
    )
    .await;
    let other = w.campaign.clone();
    w.another(&first).await;
    let over = w.app.engagement(w.company).await;
    let id = other.rsplit('/').next().unwrap();
    w.sql(&format!(
        "UPDATE campaigns SET engagement_id = '{over}' WHERE id = '{id}'"
    ))
    .await;
    w.sql(&format!(
        "UPDATE engagements SET starts_on = '2020-01-01', ends_on = '2020-02-01' \
         WHERE id = '{over}'"
    ))
    .await;
    w.mailbox
        .answer("connect", Answer::Say("554 5.7.1 Not from here"));
    let _sending = sending(&w.app.ctx);
    eventually("the last one is paused", async || {
        w.now().await["state"] == "paused"
    })
    .await;
    assert_eq!(w.operator.get(&first).await.1["state"], "running");
    assert_eq!(
        w.number("SELECT count(*) FROM campaigns WHERE paused_at IS NOT NULL")
            .await,
        1
    );
    assert_eq!(w.number("SELECT count(*) FROM notifications").await, 1);
}

/// The mail server's limit counts for everything that is sent from it.
#[tokio::test]
async fn campaigns_with_one_mail_server_share_its_limit() {
    let mut w = World::ready(1).await;
    let other = w.campaign.clone();
    w.step("start").await;
    w.another(&other).await;
    w.sql("UPDATE senders SET per_minute = 100, next_at = now()")
        .await;
    let _sending = sending(&w.app.ctx);
    let arrived = w.arrive(4).await;
    let times: Vec<_> = arrived.iter().map(|a| a.at.unwrap()).collect();
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] >= Duration::from_millis(500), "{times:?}");
    }
    assert_eq!(
        to(&arrived),
        [
            "anna@acme.com",
            "anna@acme.com",
            "p1@acme.com",
            "p1@acme.com"
        ]
    );
}

#[tokio::test]
async fn they_are_planned_over_the_days_in_random_order() {
    let mut w = World::ready(40).await;
    w.set(json!({"schedule": {"days": 2}})).await;
    let v = w.step("start").await;
    let begins: DateTime<Utc> = text(&v["begins"]).parse().unwrap();
    let order: Vec<(Uuid, DateTime<Utc>)> =
        sqlx::query_as("SELECT person_id, planned_at FROM participations ORDER BY planned_at")
            .fetch_all(&w.app.ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(order.len(), 41);
    let pace = (order[1].1 - order[0].1).num_seconds();
    assert!(
        order[0].1 == begins && (4214..=4215).contains(&pace),
        "{pace}"
    );
    let by_list = "SELECT person_id FROM people_list_members ORDER BY person_id";
    let listed: Vec<Uuid> = sqlx::query_scalar(by_list)
        .fetch_all(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert!(!listed.iter().eq(order.iter().map(|(id, _)| id)));

    // After a pause the rest is planned anew, at the same pace.
    w.sql(
        "UPDATE participations SET sending = 'sent', settled_at = now(), sent_from = 'x' \
           WHERE planned_at <= (SELECT planned_at FROM participations ORDER BY planned_at LIMIT 1)",
    )
    .await;
    w.step("pause").await;
    w.sql("UPDATE participations SET planned_at = '2020-01-01' WHERE sending = 'planned'")
        .await;
    let before = Utc::now();
    let v = w.step("continue").await;
    let first: DateTime<Utc> = text(&v["sending"]["next"]).parse().unwrap();
    let last: DateTime<Utc> = text(&v["sending"]["last"]).parse().unwrap();
    assert!(first >= before && first <= Utc::now(), "{v}");
    assert_eq!((last - first).num_minutes(), pace * 39 / 60);
}
