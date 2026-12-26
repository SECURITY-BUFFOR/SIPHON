//! What agents deliver is opened once, kept apart by what it is, and stays as it arrived.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::campaigns::participants;
use siphon_core::people::Person;
use siphon_core::{AppContext, results};
use siphon_db::results::Opening;
use siphon_db::sqlx::{self, Row};
use siphon_protocol::message::{AgentMessage, Event, EventKind, ServerMessage};
use siphon_protocol::seal::{self, PublicKey};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod common;
use common::TestApp;
use common::ready::World;
use common::scripted::{Heard, Scripted, eventually};
use common::visits::{Did, Started};

const EXAMPLE: &str = "example-text-1";
const OTHER: &str = "Another example 22!";

/// A submission as the server keeps it.
#[derive(Debug)]
struct Kept {
    answers: Value,
    passwords: Vec<(Uuid, String)>,
}

async fn kept(ctx: &AppContext, id: Uuid) -> Option<Kept> {
    let pool = &ctx.db.pool;
    let row = sqlx::query("SELECT answers FROM submissions WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()?;
    let rows = sqlx::query(
        "SELECT same, password FROM submission_passwords WHERE submission_id = $1 ORDER BY position",
    )
    .bind(id)
    .fetch_all(pool)
    .await
    .unwrap();
    let open = |r: &sqlx::postgres::PgRow| {
        let password: Vec<u8> = r.get("password");
        (r.get("same"), ctx.cipher.dec_str(&password).unwrap())
    };
    Some(Kept {
        answers: ctx.cipher.dec_json(row.get("answers")).unwrap(),
        passwords: rows.iter().map(open).collect(),
    })
}

async fn problem(w: &World, id: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT problem FROM agent_events WHERE id = $1 AND opened_at IS NOT NULL")
        .bind(id)
        .fetch_one(&w.app.ctx.db.pool)
        .await
        .unwrap()
}

/// Every table as text, with sealed columns in hexadecimal digits.
async fn whole_database(w: &World) -> String {
    let pool = &w.app.ctx.db.pool;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut all = String::new();
    for table in tables {
        let sql = format!("SELECT COALESCE(string_agg(t::text, ' '), '') FROM \"{table}\" t");
        all += &sqlx::query_scalar::<_, String>(&sql)
            .fetch_one(pool)
            .await
            .unwrap();
    }
    all
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The entries of the audit log about answers, the oldest first.
async fn logged(w: &World) -> Vec<Value> {
    let sealed: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT details FROM audit_log WHERE event = 'campaign.answers' ORDER BY seq",
    )
    .fetch_all(&w.app.ctx.db.pool)
    .await
    .unwrap();
    let open = |s: &Vec<u8>| w.app.ctx.cipher.dec_json::<Value>(s).unwrap()["details"].clone();
    sealed.iter().map(open).collect()
}

async fn started() -> Started {
    Started::new().await
}

#[tokio::test]
async fn answers_are_opened_and_passwords_kept_apart() {
    let s = started().await;
    let answers = [("days", "3 days"), ("device", "Both"), ("missing", "")];
    let first = Did::typed(s.anna, s.questions, &answers);
    let second = s.signs_in(s.anna, EXAMPLE);
    let visit = Did::new("visited", s.anna, s.questions);
    s.w.deliver(&[visit.clone(), first.clone(), second.clone()])
        .await;
    assert_eq!(s.open().await, 3);
    assert_eq!(s.open().await, 0);

    let ctx = &s.w.app.ctx;
    let one = kept(ctx, first.id).await.unwrap();
    assert_eq!(one.passwords, []);
    let values: Vec<_> = one.answers.as_array().unwrap().iter().collect();
    assert_eq!(values.len(), 3, "{}", one.answers);
    assert_eq!(values[0]["name"], "days");
    assert_eq!(values[0]["value"], "3 days");
    assert_eq!(values[0]["handling"], "keep");
    assert!(!values[0]["label"].as_str().unwrap().is_empty());

    let two = kept(ctx, second.id).await.unwrap();
    assert_eq!(two.passwords.len(), 1);
    assert_eq!(two.passwords[0].1, EXAMPLE);
    assert_eq!(two.answers[0]["value"], "akowalska");
    assert_eq!(two.answers[1]["name"], "password");
    assert_eq!(two.answers[1]["value"], Value::Null);
    let service: Option<Uuid> =
        sqlx::query_scalar("SELECT service_id FROM submissions WHERE id = $1")
            .bind(second.id)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
    assert!(service.is_some());
    assert!(kept(ctx, visit.id).await.is_none());

    // From where, for everything that happened.
    let details: Vec<u8> = sqlx::query_scalar("SELECT details FROM agent_events WHERE id = $1")
        .bind(visit.id)
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    let details: Value = ctx.cipher.dec_json(&details).unwrap();
    assert_eq!(details["ip"], "198.51.100.7");
    assert!(details["user_agent"].as_str().unwrap().contains("Firefox"));

    let all = whole_database(&s.w).await;
    for secret in [EXAMPLE, "akowalska", "3 days", "198.51.100.7"] {
        assert!(!all.contains(secret), "{secret}");
        assert!(!all.contains(&hex(secret.as_bytes())), "{secret}");
    }
}

#[tokio::test]
async fn an_agent_that_delivers_wakes_the_server() {
    let mut s = started().await;
    let end = CancellationToken::new();
    let task = tokio::spawn(results::run(s.w.app.ctx.clone(), end.clone()));
    // Not only what it finds when it begins.
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.w.disconnect().await;
    let addr = s.w.server.addr();
    let (mut agent, _) = Scripted::connect(&s.w.app, addr, s.w.agent, &s.w.key).await;
    let did = s.signs_in(s.anna, EXAMPLE);
    let event = Event {
        number: 1,
        id: did.id,
        engagement: s.w.engagement,
        campaign: s.w.campaign_id(),
        person: did.person,
        test: false,
        kind: EventKind::Submitted,
        stage: did.stage,
        at: did.at,
        sealed: did.sealed(&s.w.public_key().await),
    };
    let events = vec![event];
    agent.say(&AgentMessage::Events { events }).await;
    while agent.hear().await != Heard::Message(ServerMessage::Received { up_to: 1 }) {}
    eventually("it is opened", async || {
        kept(&s.w.app.ctx, did.id).await.is_some()
    })
    .await;
    end.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn results_from_before_are_opened_too() {
    let app = TestApp::at_version(20261223000800).await;
    let ctx = &app.ctx;
    let company = app.company("Acme").await;
    let (agent, _) = app.agent("Agent 1").await;
    let [engagement, campaign, scenario, stage, who] = [(); 5].map(|()| Uuid::new_v4());
    // As it was made then: today's code expects columns that are not there yet.
    let nobody = ctx.cipher.enc_json(&json!({})).unwrap();
    let (private, public) = seal::generate();
    sqlx::query(
        "INSERT INTO engagements (id, company_id, name, approver, emergency_contact, mail_marker, \
         public_key, private_key, time_zone) \
         VALUES ($1, $2, 'Old', $3, $3, 'a1b2', $4, $5, 'Europe/Warsaw')",
    )
    .bind(engagement)
    .bind(company)
    .bind(nobody)
    .bind(public.as_bytes().to_vec())
    .bind(ctx.cipher.enc_bytes(private.as_bytes()).unwrap())
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    let person = Person {
        email: "anna@acme.com".into(),
        ..Person::default()
    };
    let part = participants::sealed(ctx, vec![(who, person)])
        .await
        .unwrap();
    let (part, data) = part.into_iter().next().unwrap();
    let fields = json!([{"name": "password", "label": "Password", "handling": "password"}]);
    let sql = [
        format!(
            "INSERT INTO campaigns (id, engagement_id, name, test_token, started_at, begins, \
             version_since, link_origin, ended_at) \
             VALUES ('{campaign}', '{engagement}', 'Old', '', now(), now(), now(), 'x', now())"
        ),
        format!(
            "INSERT INTO scenarios (id, company_id, name, campaign_id) \
             VALUES ('{scenario}', '{company}', 'Old', '{campaign}')"
        ),
        format!(
            "INSERT INTO stages (id, scenario_id, position, name, slug, html, fields) \
             VALUES ('{stage}', '{scenario}', 1, 'Sign-in', 'sign-in', '', '{fields}')"
        ),
        format!(
            "INSERT INTO people (id, company_id, email_hash, data) \
             VALUES ('{who}', '{company}', '', '')"
        ),
        format!(
            "INSERT INTO participations (id, campaign_id, person_id, data) \
             VALUES ('{part}', '{campaign}', '{who}', '\\x{}')",
            hex(&data)
        ),
    ];
    for sql in sql {
        sqlx::query(&sql).execute(&ctx.db.pool).await.unwrap();
    }
    let key: Vec<u8> = sqlx::query_scalar("SELECT public_key FROM engagements")
        .fetch_one(&ctx.db.pool)
        .await
        .unwrap();
    let did = Did::typed(part, stage, &[("password", EXAMPLE)]);
    let sealed = did.sealed(&PublicKey::from_bytes(&key).unwrap());
    sqlx::query(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
         stage_id, test, kind, at, sealed) \
         VALUES ($1, $2, 1, $3, $4, $5, $6, false, 'submitted', $7, $8)",
    )
    .bind(did.id)
    .bind(agent)
    .bind(engagement)
    .bind(campaign)
    .bind(part)
    .bind(stage)
    .bind(did.at)
    .bind(sealed)
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    ctx.db.migrate().await.unwrap();
    assert_eq!(results::open_events(ctx).await.unwrap(), 1);
    let found = kept(ctx, did.id).await.unwrap();
    assert_eq!(found.passwords[0].1, EXAMPLE);
    let verified = results::verify(ctx).await.unwrap();
    assert_eq!((verified.submissions, verified.changed.len()), (1, 0));
}

#[tokio::test]
async fn what_comes_twice_is_kept_once() {
    let s = started().await;
    let did = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&did)).await;
    s.w.deliver(std::slice::from_ref(&did)).await;
    s.open().await;
    s.w.deliver(&[did]).await;
    assert_eq!(s.open().await, 0);
    let count = "SELECT count(*) FROM submission_passwords";
    assert_eq!(s.w.number(count).await, 1);
    let log = logged(&s.w).await;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["answers"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn two_servers_open_it_once() {
    let s = started().await;
    let all: Vec<Did> = (0..40).map(|_| s.signs_in(s.anna, EXAMPLE)).collect();
    s.w.deliver(&all).await;
    let (a, b) = tokio::join!(s.open(), s.open());
    assert_eq!(a + b, 40);
    let same = "SELECT count(DISTINCT same) FROM submission_passwords";
    assert_eq!(s.w.number(same).await, 1);
    let entries: usize = logged(&s.w)
        .await
        .iter()
        .map(|e| e["answers"].as_array().unwrap().len())
        .sum();
    assert_eq!(entries, 40);
}

#[tokio::test]
async fn damaged_results_are_named_and_hold_up_nobody() {
    let s = started().await;
    let key = s.w.public_key().await;
    let new = || s.signs_in(s.anna, EXAMPLE);
    let [changed, moved, no_json, empty, stranger, no_page, good] = [(); 7].map(|()| new());
    let mut broken = changed.sealed(&key);
    *broken.last_mut().unwrap() ^= 1;
    let of_another = good.sealed(&key);
    let words = seal::seal(&key, no_json.id.as_bytes(), b"hello").unwrap();
    let stranger = Did {
        person: Uuid::new_v4(),
        ..stranger
    };
    let no_page = Did {
        stage: Uuid::new_v4(),
        ..no_page
    };
    let all: [(&Did, &[u8]); 7] = [
        (&changed, &broken),
        (&moved, &of_another),
        (&no_json, &words),
        (&empty, &[]),
        (&stranger, &stranger.sealed(&key)),
        (&no_page, &no_page.sealed(&key)),
        (&good, &of_another),
    ];
    s.w.deliver_sealed(s.w.agent, &all).await;
    assert_eq!(s.open().await, 7);
    assert!(kept(&s.w.app.ctx, good.id).await.is_some());
    for (did, why) in [
        (&changed, "damaged"),
        (&moved, "damaged"),
        (&no_json, "damaged"),
        (&empty, "damaged"),
        (&stranger, "unknown"),
        (&no_page, "unknown"),
    ] {
        assert_eq!(problem(&s.w, did.id).await.as_deref(), Some(why));
        assert!(kept(&s.w.app.ctx, did.id).await.is_none());
    }
    assert_eq!(problem(&s.w, good.id).await, None);
    // The proof when it arrived is there for all of them, and they are named.
    let v = s.verified().await;
    assert_eq!((v.submissions, v.changed.len(), v.lost.len()), (7, 0, 0));
    let named: Vec<Uuid> = v.unreadable.iter().map(|u| u.id).collect();
    assert_eq!(named.len(), 6);
    assert!(!named.contains(&good.id));
    assert!(v.unreadable.iter().all(|u| u.agent == "Agent 1"));
}

#[tokio::test]
async fn results_wait_for_a_key_that_is_missing() {
    let s = started().await;
    let did = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&did)).await;
    // As if a line in the settings of the server were gone.
    s.w.sql("CREATE TABLE aside AS SELECT private_key FROM engagements")
        .await;
    s.w.sql("UPDATE engagements SET private_key = '\\x00'")
        .await;
    assert_eq!(s.open().await, 1);
    assert_eq!(problem(&s.w, did.id).await.as_deref(), Some("locked"));
    assert_eq!(results::try_again(&s.w.app.ctx).await.unwrap(), 0);
    s.w.sql("UPDATE engagements SET private_key = (SELECT private_key FROM aside)")
        .await;
    assert_eq!(results::try_again(&s.w.app.ctx).await.unwrap(), 1);
    assert_eq!(problem(&s.w, did.id).await, None);
    assert!(kept(&s.w.app.ctx, did.id).await.is_some());
    assert_eq!(logged(&s.w).await.len(), 1);
}

#[tokio::test]
async fn results_of_an_agent_that_never_had_the_campaign_are_marked() {
    let s = started().await;
    let (other, _) = s.w.app.agent("Agent 2").await;
    let key = s.w.public_key().await;
    let (own, foreign) = (s.signs_in(s.anna, EXAMPLE), s.signs_in(s.anna, OTHER));
    s.w.deliver(std::slice::from_ref(&own)).await;
    s.w.deliver_sealed(other, &[(&foreign, &foreign.sealed(&key))])
        .await;
    s.open().await;
    let marked: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM agent_events WHERE not_given")
        .fetch_all(&s.w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(marked, [foreign.id]);
    assert!(kept(&s.w.app.ctx, foreign.id).await.is_some());

    // An agent that had it once is no stranger later.
    let mut s = s;
    s.w.step("end").await;
    eventually("the agent does not have it any more", async || {
        s.w.number("SELECT count(*) FROM agent_campaigns").await == 0
    })
    .await;
    let late = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&late)).await;
    s.open().await;
    let marked = "SELECT count(*) FROM agent_events WHERE not_given";
    assert_eq!(s.w.number(marked).await, 1);
}

#[tokio::test]
async fn later_changes_show() {
    let s = started().await;
    let all: Vec<Did> = [EXAMPLE, OTHER, "third example", "fourth example"]
        .iter()
        .zip([s.anna, s.second, s.anna, s.second])
        .map(|(password, who)| s.signs_in(who, password))
        .collect();
    s.w.deliver(&all).await;
    s.open().await;
    let v = s.verified().await;
    assert_eq!((v.submissions, v.changed.len(), v.lost.len()), (4, 0, 0));
    assert!(v.unreadable.is_empty());

    let log = logged(&s.w).await;
    let first = &log[0]["answers"][0];
    assert_eq!(first["fingerprint"].as_str().unwrap().len(), 64);
    let arrived: DateTime<Utc> = serde_json::from_value(first["arrived"].clone()).unwrap();
    assert!((Utc::now() - arrived).abs() < TimeDelta::minutes(1));

    let table = "agent_events";
    for (table, change, back) in [
        (
            table,
            "at = at + interval '1 day'",
            "at = at - interval '1 day'",
        ),
        (
            table,
            "received = received + interval '1 s'",
            "received = received - interval '1 s'",
        ),
        (
            table,
            "sealed = sealed || '\\x00'",
            "sealed = substr(sealed, 1, length(sealed) - 1)",
        ),
    ] {
        let of = format!("WHERE id = '{}'", all[1].id);
        s.w.sql(&format!("UPDATE {table} SET {change} {of}")).await;
        assert_eq!(s.verified().await.changed, [all[1].id], "{change}");
        s.w.sql(&format!("UPDATE {table} SET {back} {of}")).await;
        assert!(s.verified().await.changed.is_empty(), "{back}");
    }
    // Two people change places.
    let swap = |table: &str, id: &str, what: &str| {
        let (a, b) = (all[0].id, all[1].id);
        format!(
            "UPDATE {table} t SET {what} = o.{what} FROM {table} o \
             WHERE (t.{id}, o.{id}) IN (('{a}', '{b}'), ('{b}', '{a}'))"
        )
    };
    for sql in [
        swap("agent_events", "id", "person_id"),
        swap("submissions", "id", "participation_id"),
        swap("submissions", "id", "answers"),
        swap("submission_passwords", "submission_id", "password"),
    ] {
        s.w.sql(&sql).await;
        let mut changed = s.verified().await.changed;
        changed.sort();
        let mut both = [all[0].id, all[1].id];
        both.sort();
        assert_eq!(changed, both, "{sql}");
        s.w.sql(&sql).await;
        assert!(s.verified().await.changed.is_empty(), "{sql}");
    }

    s.w.sql(&format!(
        "DELETE FROM submissions WHERE id = '{}'",
        all[2].id
    ))
    .await;
    assert_eq!(s.verified().await.changed, [all[2].id]);
    s.w.sql(&format!(
        "DELETE FROM agent_events WHERE id = '{}'",
        all[3].id
    ))
    .await;
    assert_eq!(s.verified().await.lost, [all[3].id]);

    // With its engagement they are deleted on purpose, and the log says that too.
    let mut s = s;
    s.w.disconnect().await;
    s.w.sql("DELETE FROM agent_serves").await;
    let mut admin = s.w.app.admin().await;
    let url = format!("/api/v1/engagements/{}", s.w.engagement);
    let (status, v) = admin
        .delete_with(&url, json!({"name": "Spring test"}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let v = s.verified().await;
    assert_eq!((v.submissions, v.changed.len(), v.lost.len()), (0, 0, 0));
    let url = format!("/api/v1/companies/{}", s.w.company);
    assert_eq!(admin.delete(&url).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn visits_with_a_test_link_do_not_count() {
    let s = started().await;
    let campaign = s.w.campaign_id();
    let test = Did {
        test: true,
        ..Did::typed(campaign, s.sign_in, &[("password", EXAMPLE)])
    };
    s.w.deliver(&[test]).await;
    assert_eq!(s.open().await, 0);
    assert!(logged(&s.w).await.is_empty());
    assert_eq!(s.verified().await.submissions, 0);
}

#[tokio::test]
async fn what_is_only_noted_has_no_value() {
    let s = started().await;
    let fields = json!([
        {"name": "username", "label": "Username", "handling": "record_only"},
        {"name": "password", "label": "Code", "handling": "one_time_code"},
    ]);
    s.w.sql(&format!(
        "UPDATE stages SET fields = '{fields}' WHERE id = '{}'",
        s.sign_in
    ))
    .await;
    // An agent that does not keep to it.
    let did = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&did)).await;
    s.open().await;
    let found = kept(&s.w.app.ctx, did.id).await.unwrap();
    assert_eq!(found.passwords, []);
    let expected = json!([
        {"name": "username", "label": "Username", "handling": "record_only", "value": null},
        {"name": "password", "label": "Code", "handling": "one_time_code", "value": null},
    ]);
    assert_eq!(found.answers, expected);
}

#[tokio::test]
async fn what_was_a_password_once_stays_locked() {
    let mut s = started().await;
    let visible = json!([
        {"name": "username", "label": "Login", "handling": "username"},
        {"name": "password", "label": "Password", "handling": "keep"},
    ]);
    s.w.page(1, json!({"fields": visible})).await;
    let (before, after) = (s.signs_in(s.anna, EXAMPLE), s.signs_in(s.anna, OTHER));
    let before = Did {
        at: Utc::now() - TimeDelta::minutes(1),
        ..before
    };
    s.w.deliver(&[before.clone(), after.clone()]).await;
    s.open().await;
    let ctx = &s.w.app.ctx;
    let old = kept(ctx, before.id).await.unwrap();
    let new = kept(ctx, after.id).await.unwrap();
    assert_eq!((old.passwords.len(), new.passwords.len()), (1, 1));
    // With the names that the page had when they were typed.
    assert_ne!(old.answers[0]["label"], "Login");
    assert_eq!(new.answers[0]["label"], "Login");
}

#[tokio::test]
async fn equal_passwords_are_known_without_a_hash() {
    let s = started().await;
    let typed = [
        s.signs_in(s.anna, EXAMPLE),
        s.signs_in(s.anna, OTHER),
        s.signs_in(s.second, EXAMPLE),
    ];
    s.w.deliver(&typed).await;
    s.open().await;
    // One that comes later is compared with those that are there.
    let later = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&later)).await;
    s.open().await;
    let ctx = &s.w.app.ctx;
    let mut same = Vec::new();
    for did in typed.iter().chain([&later]) {
        same.push(kept(ctx, did.id).await.unwrap().passwords[0].0);
    }
    assert_eq!(same[0], same[3]);
    assert_ne!(same[0], same[1]);
    // Nobody learns from the database that two people have the same one.
    assert_ne!(same[0], same[2]);

    let all = whole_database(&s.w).await;
    use sha2::{Digest, Sha256, Sha512};
    for password in [EXAMPLE, OTHER] {
        assert!(!all.contains(password));
        for hash in [
            hex(&Sha256::digest(password)),
            hex(&Sha512::digest(password)),
            hex(password.as_bytes()),
        ] {
            assert!(!all.contains(&hash));
        }
    }
}

#[tokio::test]
async fn a_damaged_password_holds_up_no_new_one() {
    let s = started().await;
    let old = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&old)).await;
    s.open().await;
    s.w.sql("UPDATE submission_passwords SET password = '\\x00'")
        .await;
    s.w.sql("UPDATE agent_events SET details = '\\x00'").await;
    let new = s.signs_in(s.anna, EXAMPLE);
    s.w.deliver(std::slice::from_ref(&new)).await;
    assert_eq!(s.open().await, 1);
    let found = kept(&s.w.app.ctx, new.id).await.unwrap();
    assert_eq!(found.passwords[0].1, EXAMPLE);
    assert_eq!(s.verified().await.changed, [old.id]);
}

#[tokio::test]
async fn an_empty_password_is_no_password() {
    let s = started().await;
    let did = s.signs_in(s.anna, "");
    s.w.deliver(std::slice::from_ref(&did)).await;
    s.open().await;
    let found = kept(&s.w.app.ctx, did.id).await.unwrap();
    assert_eq!(found.passwords, []);
    assert_eq!(found.answers[1]["value"], "");
}

/// Only an agent that somebody changed delivers this.
#[tokio::test]
async fn a_form_with_too_many_answers_is_only_named() {
    let s = started().await;
    let many = |count| Did::typed(s.anna, s.sign_in, &vec![("password", EXAMPLE); count]);
    let unknown = Did::typed(s.anna, s.questions, &vec![("days", "x"); 2001]);
    let (much, fine) = (many(1001), s.signs_in(s.second, EXAMPLE));
    s.w.deliver(&[much.clone(), unknown.clone(), fine.clone()])
        .await;
    assert_eq!(s.open().await, 3);
    for did in [&much, &unknown] {
        assert_eq!(problem(&s.w, did.id).await.as_deref(), Some("too_much"));
        assert!(kept(&s.w.app.ctx, did.id).await.is_none());
    }
    assert!(kept(&s.w.app.ctx, fine.id).await.is_some());
    // They stay as they came, and the check names them.
    let v = s.verified().await;
    assert_eq!((v.changed.len(), v.unreadable.len()), (0, 2));
}

#[tokio::test]
async fn large_results_are_opened_a_few_at_a_time() {
    let s = started().await;
    let large = vec![0; 6 * 1024 * 1024];
    let all: Vec<Did> = (0..4).map(|_| s.signs_in(s.anna, EXAMPLE)).collect();
    let parts: Vec<(&Did, &[u8])> = all.iter().map(|d| (d, large.as_slice())).collect();
    s.w.deliver_sealed(s.w.agent, &parts).await;
    let pool = &s.w.app.ctx.db.pool;
    let mut opening = Opening::begin(pool).await.unwrap();
    assert_eq!(opening.new_ones(200).await.unwrap().len(), 2);
    drop(opening);
    // One that is larger than all together may be still gets its turn.
    let huge = vec![0; 20 * 1024 * 1024];
    let one = s.signs_in(s.anna, EXAMPLE);
    s.w.sql("DELETE FROM agent_events").await;
    s.w.deliver_sealed(s.w.agent, &[(&one, huge.as_slice())])
        .await;
    assert_eq!(s.open().await, 1);
    assert_eq!(problem(&s.w, one.id).await.as_deref(), Some("damaged"));
}

/// Somebody notices passwords among the answers and corrects the field.
#[tokio::test]
async fn a_field_that_becomes_a_password_locks_what_came_before() {
    let mut s = started().await;
    let (_, copy) = s.w.operator.get(&s.w.copy).await;
    // The fields of a page, with another handling for one of them.
    let with = |page: usize, name: &str, handling: &str| {
        let mut fields = copy["stages"][page]["fields"].clone();
        let mut all = fields.as_array_mut().unwrap().iter_mut();
        all.find(|f| f["name"] == name).unwrap()["handling"] = json!(handling);
        fields
    };
    // As if the import had not recognised it.
    s.w.sql(&format!(
        "UPDATE stages SET fields = '{}' WHERE id = '{}'",
        with(1, "password", "keep"),
        s.sign_in
    ))
    .await;
    let (anna, second) = (s.signs_in(s.anna, EXAMPLE), s.signs_in(s.second, OTHER));
    let days = Did::typed(s.anna, s.questions, &[("days", "3 days")]);
    let all = [anna.clone(), second.clone(), days.clone()];
    s.w.deliver(&all).await;
    s.open().await;
    let ctx = s.w.app.ctx.clone();
    let answer = kept(&ctx, anna.id).await.unwrap().answers;
    assert_eq!(answer[1]["value"], EXAMPLE);
    let when = "SELECT count(DISTINCT arrived) FROM submissions";
    assert_eq!(s.w.number(when).await, 3);
    let untouched = format!(
        "SELECT (extract(epoch FROM arrived) * 1000000)::bigint FROM submissions WHERE id = '{}'",
        days.id
    );
    let before = s.w.number(&untouched).await;
    let closed = format!(
        "INSERT INTO review_steps (campaign_id, step, by_name) VALUES ('{}', 'closed', '\\x00')",
        s.w.campaign_id()
    );
    s.w.sql(&closed).await;

    s.w.page(1, json!({"fields": with(1, "password", "password")}))
        .await;
    assert_eq!(results::read_again(&ctx).await.unwrap(), 2);
    for (did, password) in [(&anna, EXAMPLE), (&second, OTHER)] {
        let now = kept(&ctx, did.id).await.unwrap();
        assert_eq!(now.answers[1]["value"], Value::Null);
        assert_eq!(now.answers[1]["handling"], "password");
        assert_eq!(now.passwords[0].1, password);
    }
    // The reviewers have something to decide.
    let last = "SELECT count(*) FROM review_steps WHERE step = 'late'";
    assert_eq!(s.w.number(last).await, 1);
    assert_eq!(s.w.number(&untouched).await, before);
    let v = s.verified().await;
    assert_eq!((v.submissions, v.changed.len()), (3, 0));
    assert_eq!(logged(&s.w).await.len(), 1);
    // Once is enough.
    assert_eq!(results::read_again(&ctx).await.unwrap(), 0);

    // The server does it by itself.
    let end = CancellationToken::new();
    let running = tokio::spawn(results::run(ctx.clone(), end.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.w.page(0, json!({"fields": with(0, "days", "password")}))
        .await;
    eventually("the answer is locked", async || {
        kept(&ctx, days.id).await.unwrap().passwords.len() == 1
    })
    .await;
    end.cancel();
    running.await.unwrap();
}

/// `update.sh` and the guide for a restore run the check just when agents deliver what they had.
#[tokio::test]
async fn the_check_is_right_while_answers_arrive() {
    let s = started().await;
    let some = |n: usize| -> Vec<Did> { (0..n).map(|_| s.signs_in(s.anna, EXAMPLE)).collect() };
    s.w.deliver(&some(300)).await;
    s.open().await;
    let arriving = std::cell::Cell::new(true);
    let arrive = async {
        for _ in 0..60 {
            s.w.deliver(&some(1)).await;
            s.open().await;
        }
        arriving.set(false);
    };
    let check = async {
        let mut wrong = Vec::new();
        while arriving.get() {
            let v = s.verified().await;
            wrong.extend(v.changed);
            wrong.extend(v.lost);
        }
        wrong
    };
    let (wrong, ()) = tokio::join!(check, arrive);
    assert_eq!(wrong, Vec::<Uuid>::new());
    assert_eq!(s.verified().await.submissions, 360);
}

#[tokio::test]
async fn what_cannot_be_compared_is_not_called_fine() {
    let s = started().await;
    let all = [s.signs_in(s.anna, EXAMPLE), s.signs_in(s.second, OTHER)];
    s.w.deliver(&all).await;
    s.open().await;
    assert_eq!(s.verified().await.unchecked, 0);
    s.w.sql("UPDATE engagements SET private_key = '\\x00'")
        .await;
    let v = s.verified().await;
    assert_eq!((v.changed.len(), v.unchecked), (0, 2));
}

/// Every new visit is compared with everything that happened with its link.
#[tokio::test]
async fn what_one_person_did_is_found_without_reading_everything() {
    let s = started().await;
    s.w.deliver(&[Did::new("visited", s.anna, s.questions)])
        .await;
    s.w.sql(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
         stage_id, test, kind, at, sealed, opened_at) SELECT gen_random_uuid(), agent_id, \
         number + n, engagement_id, campaign_id, gen_random_uuid(), stage_id, false, kind, \
         at + n * interval '1 second', sealed, now() FROM agent_events, generate_series(1, 20000) n",
    )
    .await;
    s.w.sql("ANALYZE agent_events").await;
    let plan: Vec<String> = sqlx::query_scalar(&format!(
        "EXPLAIN SELECT details FROM agent_events WHERE campaign_id = '{}' AND person_id = '{}'",
        s.w.campaign_id(),
        s.anna
    ))
    .fetch_all(&s.w.app.ctx.db.pool)
    .await
    .unwrap();
    let plan = plan.join("\n");
    let by_person = |line: &str| line.contains("Index Cond") && line.contains("person_id");
    assert!(plan.lines().any(by_person), "{plan}");
}
