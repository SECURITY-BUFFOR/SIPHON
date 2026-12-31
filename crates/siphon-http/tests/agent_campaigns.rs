//! Campaigns as agents get them, and trying one out.

use std::sync::Arc;
use std::time::{Duration, Instant};

use http::StatusCode;
use mail_parser::{MessageParser, MimeHeaders};
use serde_json::{Value, json};
use siphon_core::agents::{self, wanted};
use siphon_core::campaigns::participants::{self, Participant};
use siphon_core::people::Person as Known;
use siphon_core::testpage;
use siphon_db::sqlx;
use siphon_protocol::link::{self, Token};
use siphon_protocol::message::{
    PROTOCOL, PROTOCOL_BEFORE, PROTOCOL_CAMPAIGNS, PROTOCOL_MASKED, PROTOCOL_PEOPLE,
};
use siphon_protocol::rules::Handling;
use siphon_protocol::state::{Blob, Campaign, Person, WantedState};
use uuid::Uuid;

mod common;
use common::mailbox::{Authority, Mailbox, Speaks};
use common::scripted::eventually;
use common::*;

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

struct World {
    app: TestApp,
    company: Uuid,
    engagement: Uuid,
    agent: Uuid,
    address: Uuid,
    operator: Client,
    scenario: Value,
    id: Uuid,
    /// Addresses in the API.
    campaign: String,
    copy: String,
}

impl World {
    /// A draft at a web address.
    async fn new() -> Self {
        let app = TestApp::with(|s| s.email.timeout = Duration::from_secs(2)).await;
        let company = app.company("Acme").await;
        let engagement = app.engagement(company).await;
        let (agent, _) = app.agent("Agent 1").await;
        let host = "portal.example.com";
        let address = app.address(engagement, agent, host, 8443).await;
        let mut operator = app.member(company, &["operator"]).await;
        let scenario = app.example(&mut operator, company, "Remote work").await;
        let mut w = Self {
            app,
            company,
            engagement,
            agent,
            address,
            operator,
            scenario: scenario["id"].clone(),
            id: Uuid::nil(),
            campaign: String::new(),
            copy: String::new(),
        };
        let made = w.another("Remote work").await;
        w.id = text(&made["id"]).parse().unwrap();
        w.campaign = format!("/api/v1/campaigns/{}", w.id);
        w.copy = format!("/api/v1/scenarios/{}", text(&made["scenario"]["id"]));
        w
    }

    /// One more campaign at the same address.
    async fn another(&mut self, name: &str) -> Value {
        let url = format!("/api/v1/engagements/{}/campaigns", self.engagement);
        let body = json!({"scenario": self.scenario, "name": name});
        let (status, made) = self.operator.post(&url, body).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let url = format!("/api/v1/campaigns/{}", text(&made["id"]));
        self.set(&url, json!({"address": self.address})).await;
        made
    }

    async fn set(&mut self, url: &str, change: Value) {
        let (status, v) = self.operator.patch(url, change).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    async fn sql(&self, change: &str) {
        let done = sqlx::query(change).execute(&self.app.ctx.db.pool).await;
        done.unwrap();
    }

    /// Begins the campaign with these people. Returns what is kept of them.
    async fn start(&self, people: Vec<Known>) -> Vec<(Uuid, Participant)> {
        let mut rows = Vec::new();
        for _ in &people {
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO people (id, company_id, email_hash, data) VALUES ($1, $2, $3, '')",
            )
            .bind(id)
            .bind(self.company)
            .bind(id.as_bytes().as_slice())
            .execute(&self.app.ctx.db.pool)
            .await
            .unwrap();
            rows.push(id);
        }
        let people: Vec<(Uuid, Known)> = rows.into_iter().zip(people).collect();
        let people = participants::sealed(&self.app.ctx, people).await.unwrap();
        let mut db = self.app.ctx.db.pool.acquire().await.unwrap();
        siphon_db::campaigns::add_participations(&mut db, self.id, people)
            .await
            .unwrap();
        drop(db);
        self.sql(&format!(
            "INSERT INTO senders (id, company_id, name, host, port, encryption, from_name, \
             from_address, per_minute) \
             VALUES (gen_random_uuid(), '{}', 'Relay', 'mail', 25, 'none', 'IT', 'it@x.com', 30)",
            self.company
        ))
        .await;
        self.sql(&format!(
            "UPDATE campaigns SET started_at = now(), link_origin = 'https://x', begins = now(), version_since = now(), \
             sender_id = (SELECT id FROM senders LIMIT 1) WHERE id = '{}'",
            self.id
        ))
        .await;
        participants::of(&self.app.ctx, self.id).await.unwrap()
    }

    /// What the agent would get now, as soon as everything for it is made.
    async fn next(&self) -> (WantedState, wanted::Wanted) {
        self.next_for(PROTOCOL).await
    }

    async fn next_for(&self, protocol: u16) -> (WantedState, wanted::Wanted) {
        let ctx = &self.app.ctx;
        let begun = Instant::now();
        let (signed, wanted) = loop {
            if let Some(next) = wanted::next(ctx, self.agent, protocol).await.unwrap() {
                break next;
            }
            assert!(begun.elapsed() < Duration::from_secs(10), "never ready");
            tokio::time::sleep(Duration::from_millis(5)).await;
        };
        let server = agents::server_key(ctx).await.unwrap().public();
        (signed.open(&server, self.agent).unwrap(), wanted)
    }
}

fn find(state: &WantedState, id: Uuid) -> Option<&Campaign> {
    state.campaigns.iter().find(|c| c.id == id)
}

fn people(wanted: &wanted::Wanted, list: Blob) -> Vec<Person> {
    serde_json::from_slice(&wanted.blobs[&list.sha256]).unwrap()
}

fn known(email: &str, first_name: &str) -> Known {
    Known {
        email: email.into(),
        first_name: first_name.into(),
        last_name: "Lewandowska".into(),
        ..Default::default()
    }
}

/// The token in a link.
fn token(link: &str) -> Token {
    Token::parse(link.split('/').nth(3).unwrap()).unwrap()
}

#[tokio::test]
async fn a_draft_can_be_tried_out() {
    let mut w = World::new().await;
    let (_, test) = w.operator.get(&format!("{}/test", w.campaign)).await;
    let link = text(&test["link"]);
    assert!(
        link.starts_with("https://portal.example.com:8443/"),
        "{link}"
    );
    assert!(link.ends_with("/questionnaire"), "{link}");
    assert_eq!(test["events"], json!([]));

    let (state, wanted) = w.next().await;
    assert_eq!((state.sites.len(), state.campaigns.len()), (1, 2));
    // The address still has its own test page.
    assert_eq!(find(&state, w.address).unwrap().stages[0].slug, "test");
    let c = find(&state, w.id).unwrap();
    assert_eq!((c.engagement, c.site), (w.engagement, w.address));
    assert!(c.serve && c.close_links);
    let (_, copy) = w.operator.get(&w.copy).await;
    let expected: Vec<&Value> = copy["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["id"])
        .collect();
    let stages: Vec<Value> = c.stages.iter().map(|s| json!(s.id)).collect();
    assert_eq!(stages.iter().collect::<Vec<_>>(), expected);
    let list = people(&wanted, c.people);
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].id, list[0].test), (w.id, true));
    assert_eq!(list[0].token, token(&link).hash());

    // Changes reach the agent.
    let url = w.campaign.clone();
    w.set(&url, json!({"close_links": false})).await;
    assert!(!find(&w.next().await.0, w.id).unwrap().close_links);
    w.set(&url, json!({"address": null})).await;
    assert!(find(&w.next().await.0, w.id).is_none());
    let (status, v) = w.operator.get(&format!("{url}/test")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v.to_string().contains("web address"), "{v}");
    // Only operators have the link.
    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    assert_eq!(
        viewer.get(&format!("{url}/test")).await.0,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn an_agent_knows_of_people_only_what_the_pages_show() {
    let mut w = World::new().await;
    let kept = w
        .start(vec![
            known("anna@acme.com", "Anna"),
            known("jan@acme.com", "Jan"),
        ])
        .await;
    assert_eq!(kept.len(), 2);
    let (state, wanted) = w.next().await;
    let c = find(&state, w.id).unwrap();
    assert!(c.serve);
    let list = people(&wanted, c.people);
    assert_eq!(list.iter().filter(|p| p.test).count(), 1);
    for (id, participant) in &kept {
        let p = list.iter().find(|p| p.id == *id).unwrap();
        assert!(!p.test);
        assert_eq!(p.token, participant.token().hash());
        let values: Vec<(&str, &str)> = p
            .values
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            values,
            [("first_name", participant.person.first_name.as_str())]
        );
    }
    let all = wanted
        .blobs
        .values()
        .map(|b| String::from_utf8_lossy(b).into_owned());
    let all: String = all
        .chain([serde_json::to_string(&state).unwrap()])
        .collect();
    for secret in [
        "anna@acme.com",
        "Lewandowska",
        &kept[0].1.token().to_string(),
    ] {
        assert!(!all.contains(secret), "{secret}");
    }

    // A page that shows more gets more.
    let (_, copy) = w.operator.get(&w.copy).await;
    let page = &copy["stages"][0];
    let url = format!("{}/stages/{}", w.copy, text(&page["id"]));
    let html =
        text(&w.operator.get(&url).await.1["html"]).replace("{{first_name}}", "{{ last_name }}");
    let body = json!({"version": page["version"], "html": html});
    let (status, v) = w.operator.patch(&url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (state, wanted) = w.next().await;
    let list = people(&wanted, find(&state, w.id).unwrap().people);
    let names = list
        .iter()
        .filter(|p| !p.test)
        .map(|p| p.values.keys().collect::<Vec<_>>());
    assert!(
        names.clone().all(|n| n == ["last_name"]),
        "{:?}",
        names.collect::<Vec<_>>()
    );

    // What ended is gone.
    w.sql("UPDATE campaigns SET ended_at = now()").await;
    let (state, _) = w.next().await;
    assert!(find(&state, w.id).is_none() && find(&state, w.address).is_some());
}

#[tokio::test]
async fn older_agents_get_no_campaign() {
    let w = World::new().await;
    for protocol in [PROTOCOL_BEFORE, PROTOCOL_CAMPAIGNS - 1] {
        w.sql("UPDATE engagements SET stopped_at = NULL").await;
        let (state, _) = w.next_for(protocol).await;
        let ids: Vec<Uuid> = state.campaigns.iter().map(|c| c.id).collect();
        assert_eq!(ids, [w.address], "{protocol}");
        assert!(state.campaigns[0].serve);
        w.sql("UPDATE engagements SET stopped_at = now()").await;
        let (state, _) = w.next_for(protocol).await;
        assert!(!state.campaigns[0].serve, "{protocol}");
    }
    let (state, _) = w.next().await;
    assert_eq!(state.campaigns.len(), 2);
    assert!(state.campaigns.iter().all(|c| !c.serve));
}

/// They would not understand the rest either, or collect the whole password.
#[tokio::test]
async fn older_agents_leave_passwords_out_altogether() {
    let w = World::new().await;
    w.sql("UPDATE stages SET fields = replace(fields::text, '\"password\"}', '\"masked_password\"}')::jsonb")
        .await;
    w.sql("UPDATE web_addresses SET test_scenario_id = (SELECT id FROM scenarios WHERE campaign_id IS NOT NULL)")
        .await;
    for (protocol, handling) in [
        (PROTOCOL_MASKED - 1, Handling::RecordOnly),
        (PROTOCOL, Handling::MaskedPassword),
    ] {
        let (state, _) = w.next_for(protocol).await;
        assert_eq!(state.campaigns.len(), 2);
        for c in &state.campaigns {
            let mut fields = c.stages.iter().flat_map(|s| &s.fields);
            let field = fields.find(|f| f.name == "password").unwrap();
            assert_eq!(field.handling, handling, "{protocol}");
        }
    }
}

/// They could not read the state, and would miss a stop.
#[tokio::test]
async fn older_agents_serve_nothing_with_rules_about_people() {
    let w = World::new().await;
    let mut anna = known("anna@acme.com", "Anna");
    anna.department = "HR".into();
    let kept = w.start(vec![anna]).await;
    w.sql(
        "UPDATE stages SET rules = '[{\"person\": \"department\", \"test\": {\"is\": \"one_of\", \
         \"value\": [\"HR\"]}, \"then\": {\"do\": \"finish\"}}]' WHERE position = 0",
    )
    .await;
    let (state, wanted) = w.next_for(PROTOCOL_PEOPLE - 1).await;
    let c = find(&state, w.id).unwrap();
    assert!(!c.serve);
    let rules = |c: &Campaign| {
        let rules = c.stages.iter().flat_map(|s| &s.rules);
        rules.filter(|r| r.person().is_some()).count()
    };
    assert_eq!(rules(c), 0);
    assert!(find(&state, w.address).unwrap().serve);
    drop(wanted);

    // Others learn what the rule needs, although no page shows it.
    let (state, wanted) = w.next().await;
    let c = find(&state, w.id).unwrap();
    assert!(c.serve && rules(c) == 1);
    let list = people(&wanted, c.people);
    let anna = list.iter().find(|p| p.id == kept[0].0).unwrap();
    assert_eq!(anna.values["department"], "HR");
    assert!(!anna.values.contains_key("position"));
}

#[tokio::test]
async fn a_campaign_never_shows_the_test_page() {
    let w = World::new().await;
    let test: Vec<Uuid> = testpage::STAGES.iter().map(|s| s.id).collect();
    let test_page = |c: &Campaign| c.stages.iter().any(|s| test.contains(&s.id));
    // Also not while its pages are being made; a stop does not wait for them.
    w.sql("UPDATE engagements SET stopped_at = now()").await;
    let (state, _) = w.next().await;
    assert!(!test_page(find(&state, w.id).unwrap()));
    w.sql("UPDATE engagements SET stopped_at = NULL").await;
    assert!(!find(&w.next().await.0, w.id).unwrap().stages.is_empty());

    w.sql("DELETE FROM stages WHERE scenario_id IN (SELECT id FROM scenarios WHERE campaign_id IS NOT NULL)")
        .await;
    let (state, _) = w.next().await;
    let c = find(&state, w.id).unwrap();
    assert!(!c.serve && c.stages.is_empty());
    assert!(find(&state, w.address).unwrap().serve);
}

#[tokio::test]
async fn ten_thousand_people_are_prepared_once() {
    let w = World::new().await;
    let all = (0..10_000).map(|n| known(&format!("person{n}@acme.com"), &format!("First{n}")));
    w.start(all.collect()).await;
    let (state, first) = w.next().await;
    let list = find(&state, w.id).unwrap().people;
    assert_eq!(people(&first, list).len(), 10_001);
    // Something else changes, again and again.
    let begun = Instant::now();
    for n in 1..=10 {
        w.sql(&format!("UPDATE web_addresses SET port = {}", 9000 + n))
            .await;
        let (state, again) = w.next().await;
        assert_eq!(find(&state, w.id).unwrap().people, list);
        let same = Arc::ptr_eq(&first.blobs[&list.sha256], &again.blobs[&list.sha256]);
        assert!(same, "the list was made again");
    }
    assert!(
        begun.elapsed() < Duration::from_secs(2),
        "{:?}",
        begun.elapsed()
    );
}

#[tokio::test]
async fn one_damaged_person_is_left_out() {
    let w = World::new().await;
    let kept = w
        .start(vec![
            known("anna@acme.com", "Anna"),
            known("jan@acme.com", "Jan"),
        ])
        .await;
    w.sql(&format!(
        "UPDATE participations SET data = 'x' WHERE id = '{}'",
        kept[0].0
    ))
    .await;
    let (state, wanted) = w.next().await;
    let c = find(&state, w.id).unwrap();
    let ids: Vec<Uuid> = people(&wanted, c.people)
        .iter()
        .filter(|p| !p.test)
        .map(|p| p.id)
        .collect();
    assert!(c.serve);
    assert_eq!(ids, [kept[1].0]);
}

#[tokio::test]
async fn operators_get_the_email_of_a_campaign() {
    let mut w = World::new().await;
    let mailbox = Mailbox::start(Speaks::Plain, &Authority::new("Acme")).await;
    let url = format!("{}/test_email", w.campaign);
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v.to_string().contains("from where it is sent"), "{v}");
    let body = json!({
        "name": "Relay", "host": "localhost", "port": mailbox.port, "encryption": "none",
        "username": "", "from_name": "IT", "from_address": "it@acme-support.com", "per_minute": 30,
    });
    let senders = format!("/api/v1/companies/{}/senders", w.company);
    let (_, sender) = w.operator.post(&senders, body).await;
    w.sql("UPDATE users SET email = 'jan@tester.example'").await;
    let campaign = w.campaign.clone();
    w.set(&campaign, json!({"sender": sender["id"]})).await;
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    let arrived = mailbox.arrived();
    assert_eq!(arrived.len(), 1);
    assert_eq!(arrived[0].to, ["jan@tester.example"]);
    assert_eq!(v["to"], "jan@tester.example");
    let email = MessageParser::default().parse(&arrived[0].email).unwrap();
    assert!(email.attachments().all(|a| a.attachment_name().is_some()));
    let html = email.body_html(0).unwrap().into_owned();
    let (_, test) = w.operator.get(&format!("{campaign}/test")).await;
    let link = text(&test["link"]);
    assert!(html.contains(&link), "{html}");
    let picture = link.replace("/questionnaire", &format!("/{}", link::PICTURE));
    assert_eq!(html.matches(&picture).count(), 1, "{html}");
    assert!(html.find(&picture) < html.find("</body>"), "{html}");
    assert!(!email.body_text(0).unwrap().contains(link::PICTURE));

    // It counts as tried out, and what happened with it is shown.
    let check = async |w: &mut World| {
        let (_, v) = w.operator.get(&w.campaign).await;
        let last = v["checks"].as_array().unwrap().last().unwrap().clone();
        (last["ready"] == json!(true), text(&last["text"]))
    };
    assert_eq!(
        check(&mut w).await,
        (true, "Test email: sent, not opened yet.".into())
    );
    let opened = format!(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
         stage_id, test, kind, at, sealed) VALUES (gen_random_uuid(), '{agent}', 1, '{engagement}', \
         '{id}', '{id}', '{id}', true, 'opened', now(), '')",
        agent = w.agent,
        engagement = w.engagement,
        id = w.id,
    );
    w.sql(&opened).await;
    assert_eq!(
        check(&mut w).await,
        (true, "Test email: sent and opened.".into())
    );
    let (_, test) = w.operator.get(&format!("{campaign}/test")).await;
    assert_eq!(test["events"][0]["kind"], "opened");
    assert_eq!(test["events"][0]["page"], Value::Null);

    // An attachment is called by its name, as long as it is there.
    let (file, gone) = (Uuid::new_v4(), Uuid::new_v4());
    let email = format!("{}/email", w.copy);
    let version = w.operator.get(&email).await.1["version"].clone();
    let a = json!({"id": file, "kind": "docx", "name": "Rules"});
    let body = json!({"version": version, "attachments": [a]});
    let (status, v) = w.operator.put(&email, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for (number, (stage, kind)) in [
        (file, "attachment_opened"),
        (gone, "attachment_followed"),
        (w.id, "scanned"),
        (file, "scanned"),
    ]
    .into_iter()
    .enumerate()
    {
        let event = opened.replace("true, 'opened'", &format!("true, '{kind}'"));
        let event = event.replace(", 1, ", &format!(", {}, ", number + 2));
        let event = event.replacen(&format!("'{}', true", w.id), &format!("'{stage}', true"), 1);
        w.sql(&event).await;
    }
    let (_, test) = w.operator.get(&format!("{campaign}/test")).await;
    let shown = test["events"].as_array().unwrap().iter().take(4);
    let shown: Vec<_> = shown
        .map(|e| json!([e["kind"], e["attachment"], e["deleted"]]))
        .collect();
    assert_eq!(
        json!(shown),
        json!([
            ["scanned", "Rules.docx", false],
            ["scanned", null, false],
            ["attachment_followed", null, true],
            ["attachment_opened", "Rules.docx", false],
        ])
    );

    // The picture can be left out.
    w.set(&campaign, json!({"picture": false})).await;
    let (status, _) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!mailbox.arrived()[1].email.contains(link::PICTURE));
    eventually("both are in the log", async || {
        let logged: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log WHERE event = 'campaign.test_email'",
        )
        .fetch_one(&w.app.ctx.db.pool)
        .await
        .unwrap();
        logged == 2
    })
    .await;

    // Not when it is over, and not for others.
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    assert_eq!(viewer.post(&url, json!({})).await.0, StatusCode::FORBIDDEN);
    w.start(vec![]).await;
    w.sql("UPDATE campaigns SET ended_at = now()").await;
    assert_eq!(
        w.operator.post(&url, json!({})).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(mailbox.arrived().len(), 2);
}
