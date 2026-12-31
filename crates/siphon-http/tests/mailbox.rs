//! The mailbox in which a client collects suspicious emails: it is only read, SIPHON's own emails
//! are found in it, and nothing of the others stays anywhere.

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, Path, State};
use axum::routing::post;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::AppContext;
use siphon_core::campaigns::participants;
use siphon_core::reports::worker;
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod common;
#[path = "common/imap.rs"]
mod imap;
use common::mailbox::{Authority, PASSWORD, Speaks, USERNAME};
use common::ready::text;
use common::scripted::eventually;
use common::sent::Sent;
use imap::{Inbox, endless};

const ADDRESS: &str = "phishing@acme.com";

struct Read {
    s: Sent,
    inbox: Inbox,
    authority: Authority,
    url: String,
}

/// An email in which somebody forwards another one.
fn forwarded(from: &str, text: &str) -> String {
    format!(
        "From: {from}\r\nTo: {ADDRESS}\r\nSubject: Fwd: Remote work\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nIs this real?\r\n\r\n{text}\r\n"
    )
}

fn link(token: &Token) -> String {
    forwarded(
        "Ewa Nowak <ewa.nowak@acme.com>",
        &format!("Open https://portal.acme-support.com/{token}/start today."),
    )
}

impl Read {
    /// A campaign that was sent an hour ago, and a mailbox that nobody has read yet.
    async fn new() -> Self {
        Self::speaking(Speaks::Tls).await
    }

    async fn speaking(speaks: Speaks) -> Self {
        let s = Sent::new().await;
        let authority = Authority::new("Acme CA");
        let inbox = Inbox::start(speaks, &authority).await;
        let url = format!("/api/v1/companies/{}/mailbox", s.w.company);
        let mut read = Self {
            s,
            inbox,
            authority,
            url,
        };
        let encryption = match speaks {
            Speaks::Tls => "tls",
            Speaks::StartTls => "starttls",
            Speaks::Plain => "none",
        };
        read.set(json!({"encryption": encryption})).await;
        read
    }

    /// All fields for the server of this test, with these over them.
    fn fields(&self, more: Value) -> Value {
        let mut all = json!({
            "kind": "imap", "address": ADDRESS, "host": "localhost", "port": self.inbox.port,
            "encryption": "tls", "username": USERNAME, "password": PASSWORD, "folder": "INBOX",
            "authority_file": STANDARD.encode(&self.authority.pem),
        });
        let all_fields = all.as_object_mut().unwrap();
        all_fields.extend(more.as_object().unwrap().clone());
        all
    }

    async fn set(&mut self, more: Value) -> Value {
        let body = self.fields(more);
        let (status, v) = self.s.w.operator.put(&self.url, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    fn ctx(&self) -> &AppContext {
        &self.s.w.app.ctx
    }

    /// The two minutes are over.
    async fn round(&self) {
        self.s.w.sql("UPDATE mailboxes SET tried_at = NULL").await;
        worker::round(self.ctx(), self.s.w.company).await.unwrap();
    }

    async fn get(&mut self) -> Value {
        let (status, v) = self.s.w.operator.get(&self.url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn token(&self, person: usize) -> Token {
        let campaign = self.s.w.campaign_id();
        let all = participants::of(self.ctx(), campaign).await.unwrap();
        let mine = all.iter().find(|(id, _)| *id == self.s.people[person]);
        mine.unwrap().1.token().clone()
    }

    async fn reported(&mut self, person: usize) -> Value {
        self.s.person(person).await["reported"].clone()
    }

    /// When all of the mailbox was read for this campaign for the last time.
    async fn read_for(&self, campaign: Uuid) -> Option<DateTime<Utc>> {
        let sql = "SELECT reports_read FROM campaigns WHERE id = $1";
        let read = sqlx::query_scalar(sql).bind(campaign);
        read.fetch_one(&self.ctx().db.pool).await.unwrap()
    }

    async fn reports(&self) -> i64 {
        self.s.w.number("SELECT count(*) FROM reports").await
    }

    /// What the audit log says about reports that were found.
    async fn found(&self) -> Vec<Value> {
        let sql =
            "SELECT details FROM audit_log WHERE event = 'campaign.reports_found' ORDER BY seq";
        let all: Vec<Vec<u8>> = sqlx::query_scalar(sql)
            .fetch_all(&self.ctx().db.pool)
            .await
            .unwrap();
        let open = |d: &Vec<u8>| self.ctx().cipher.dec_json::<Value>(d).unwrap()["details"].clone();
        all.iter().map(open).collect()
    }

    /// Titles of what the operator was told.
    async fn told(&mut self) -> Vec<String> {
        let url = "/api/v1/users/self/notifications";
        let (_, v) = self.s.w.operator.get(url).await;
        let all = v.as_array().unwrap().iter();
        all.map(|n| text(&n["content"]["title"])).collect()
    }
}

/// The numbers of the emails that were asked for.
fn fetched(heard: &[String]) -> Vec<u32> {
    let numbers = heard.iter().filter_map(|c| c.strip_prefix("UID FETCH "));
    numbers
        .map(|c| c.split(' ').next().unwrap().parse().unwrap())
        .collect()
}

#[tokio::test]
async fn reports_are_found_and_nothing_in_the_mailbox_changes() {
    let mut r = Read::new().await;
    let now = Utc::now().trunc_subsecs(0);
    let at = now - TimeDelta::minutes(40);
    // Somebody forwards the email of Anna, somebody else that of P1, twice.
    r.inbox.arrives(
        at - TimeDelta::days(30),
        forwarded("old@acme.com", "Long ago."),
    );
    r.inbox.arrives(at, link(&r.token(0).await));
    r.inbox.arrives(
        at + TimeDelta::minutes(1),
        forwarded("x@example.com", "Cheap shoes"),
    );
    let again = link(&r.token(1).await);
    r.inbox.arrives(at + TimeDelta::minutes(5), again.clone());
    r.inbox.arrives(at + TimeDelta::minutes(9), again);
    // The clock of this mail server is wrong: it says that this came before the email was sent.
    r.inbox
        .arrives(at - TimeDelta::hours(2), link(&r.token(2).await));
    r.round().await;

    assert_eq!(
        r.reported(0).await,
        json!({"at": at, "how": "mailbox", "by": ADDRESS, "sent_by": "ewa.nowak@acme.com"})
    );
    let second = r.reported(1).await;
    assert_eq!(second["at"], json!(at + TimeDelta::minutes(5)));
    let sent: DateTime<Utc> = r.s.at;
    assert_eq!(
        r.reported(2).await["at"],
        json!(sent),
        "not before the email"
    );
    assert_eq!(r.reports().await, 3);
    let v = r.get().await;
    assert_eq!((&v["found"], &v["problem"]), (&json!(3), &Value::Null));
    assert!(!v["read_at"].is_null(), "{v}");
    let person = r.s.person(0).await;
    let line = person["timeline"].as_array().unwrap().iter();
    let mut line = line.filter(|l| l["kind"] == "reported");
    assert_eq!(
        line.next().unwrap()["detail"],
        "found in phishing@acme.com, sent in by ewa.nowak@acme.com"
    );
    // One entry for the whole round, without names.
    let found = r.found().await;
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&found[0]["people"], &found[0]["mailbox"]),
        (&json!(3), &json!(ADDRESS))
    );
    assert!(!found[0].to_string().contains("ewa"), "{}", found[0]);

    let heard = r.inbox.heard();
    assert!(
        heard.contains(&"EXAMINE \"INBOX\"".to_string()),
        "{heard:?}"
    );
    // From the first day of the campaign on, so not the old one.
    assert_eq!(fetched(&heard), [2, 3, 4, 5, 6]);
    for command in &heard {
        let harmless = [
            "CAPABILITY",
            "AUTHENTICATE PLAIN ",
            "EXAMINE ",
            "UID SEARCH ",
            "LOGOUT",
        ];
        let reads = command.starts_with("UID FETCH ")
            && command.ends_with(" (UID INTERNALDATE BODY.PEEK[]<0.10485760>)");
        let known = harmless.iter().any(|start| command.starts_with(start));
        assert!(known || reads, "{command}");
    }

    // Nothing new.
    r.inbox.heard_now("");
    r.round().await;
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), [0; 0]);
    r.inbox.arrives(now, link(&r.token(3).await));
    r.round().await;
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), [7]);
    assert_eq!((r.reports().await, r.found().await.len()), (4, 2));

    // The folder has a new number: everything is read again, and counts once.
    r.inbox.numbers_anew();
    r.round().await;
    assert_eq!(
        fetched(&r.inbox.heard_now("UID FETCH")),
        [102, 103, 104, 105, 106, 107]
    );
    assert_eq!((r.reports().await, r.found().await.len()), (4, 2));
    assert_eq!(r.reported(1).await["at"], second["at"]);

    // What an operator takes back stays taken back.
    let url = r.s.reported(0);
    let (status, _) = r.s.w.operator.delete(&url).await;
    assert_eq!(status, StatusCode::OK);
    r.inbox.arrives(now, link(&r.token(0).await));
    r.round().await;
    assert_eq!(r.reported(0).await, Value::Null);
}

#[tokio::test]
async fn an_email_to_the_mailbox_itself_is_no_report() {
    let mut r = Read::new().await;
    // The mailbox is among the people, and gets the email like everybody.
    let (own, other) = (r.token(0).await, r.token(1).await);
    r.set(json!({"address": "anna@acme.com"})).await;
    let now = Utc::now().trunc_subsecs(0);
    r.inbox.arrives(now, link(&own));
    // Somebody moved theirs into it.
    let marker: String = sqlx::query_scalar("SELECT mark->>'value' FROM engagements")
        .fetch_one(&r.ctx().db.pool)
        .await
        .unwrap();
    let moved = format!(
        "X-Engagement: {marker}\r\nFrom: it@acme-support.com\r\nTo: p1@acme.com\r\n\
         Subject: Remote work\r\n\r\nhttps://portal.acme-support.com/{other}/start\r\n"
    );
    r.inbox.arrives(now, moved);
    r.round().await;
    assert_eq!(r.reported(0).await, Value::Null);
    let p1 = r.reported(1).await;
    assert_eq!((&p1["at"], &p1["sent_by"]), (&json!(now), &Value::Null));
    assert_eq!(r.reports().await, 1);
}

#[tokio::test]
async fn a_round_that_breaks_off_goes_on_where_it_was() {
    let mut r = Read::new().await;
    let now = Utc::now().trunc_subsecs(0);
    for person in 0..5 {
        r.inbox.arrives(now, link(&r.token(person).await));
    }
    r.inbox.breaks_at(3);
    r.round().await;
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), [1, 2, 3]);
    assert_eq!((r.reports().await, r.found().await.len()), (2, 1));
    let campaign = r.s.w.campaign_id();
    assert_eq!(r.read_for(campaign).await, None);
    let v = r.get().await;
    let problem = text(&v["problem"]["text"]);
    assert!(problem.contains("broke off"), "{problem}");

    r.inbox.recover();
    r.round().await;
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), [3, 4, 5]);
    assert_eq!((r.reports().await, r.found().await.len()), (5, 2));
    assert!(r.read_for(campaign).await.is_some());
    assert_eq!(r.get().await["problem"], Value::Null);

    // An email at which it breaks off each time does not keep it from the others, and is counted.
    assert_eq!(r.get().await["left_out"], 0);
    r.s.w.sql("DELETE FROM reports").await;
    r.inbox.numbers_anew();
    r.inbox.breaks_at(102);
    r.round().await;
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), [101, 102]);
    assert_eq!(r.get().await["left_out"], 0);
    r.round().await;
    let heard = fetched(&r.inbox.heard_now("UID FETCH"));
    assert_eq!(heard, [102, 103, 104, 105]);
    assert_eq!(r.reports().await, 4);
    let v = r.get().await;
    assert_eq!((&v["problem"], &v["left_out"]), (&Value::Null, &json!(1)));
    let campaign = r.s.w.campaign.clone();
    let (_, v) = r.s.viewer.get(&campaign).await;
    assert_eq!(v["sending"]["mailbox_left_out"], 1);

    // Also when it is the first one that was ever read there.
    r.inbox.numbers_anew();
    r.inbox.breaks_at(201);
    for expected in [vec![201], vec![201, 202, 203, 204, 205]] {
        r.round().await;
        assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")), expected);
    }
    assert_eq!(r.get().await["left_out"], 2);
}

#[tokio::test]
async fn a_server_that_hands_over_nothing_loses_no_report() {
    let mut r = Read::new().await;
    for person in 0..3 {
        r.inbox.arrives(Utc::now(), link(&r.token(person).await));
    }
    // For a while, whatever is asked for.
    r.inbox.answer("UID FETCH", "{tag} NO [INUSE] Try later");
    for _ in 0..6 {
        r.round().await;
    }
    let v = r.get().await;
    let problem = text(&v["problem"]["text"]);
    assert!(problem.contains("does not hand over"), "{problem}");
    assert_eq!(v["left_out"], 0);
    r.inbox.recover();
    r.round().await;
    assert_eq!(r.reports().await, 3);

    // The last one could be broken, or the server: that shows when another one comes.
    let broken = r.inbox.arrives(Utc::now(), link(&r.token(3).await));
    r.inbox.breaks_at(broken);
    for _ in 0..4 {
        r.round().await;
    }
    let v = r.get().await;
    assert!(!v["problem"].is_null() && v["left_out"] == 0, "{v}");
    r.inbox.arrives(Utc::now(), link(&r.token(4).await));
    r.round().await;
    assert_eq!(r.reports().await, 4);
    let v = r.get().await;
    assert_eq!((&v["problem"], &v["left_out"]), (&Value::Null, &json!(1)));
}

#[tokio::test]
async fn another_username_is_another_mailbox() {
    let mut r = Read::new().await;
    r.inbox.any_user();
    r.set(json!({"username": "helpdesk"})).await;
    for _ in 0..5 {
        r.inbox
            .arrives(Utc::now(), forwarded("x@example.com", "Cheap shoes"));
    }
    r.round().await;
    // The operator notices that it is the wrong one. Folders often have the same number everywhere.
    r.inbox.empty();
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    r.inbox.arrives(Utc::now(), link(&r.token(1).await));
    r.set(json!({})).await;
    r.round().await;
    assert_eq!(r.reports().await, 2);
    // Another password opens the same one: it goes on where it was.
    r.inbox.heard_now("");
    r.set(json!({"password": "x"})).await;
    r.set(json!({})).await;
    r.round().await;
    let heard = r.inbox.heard_now("UID");
    assert!(
        heard.len() == 1 && heard[0].contains(" UID 3:*"),
        "{heard:?}"
    );
}

#[tokio::test]
async fn a_shutdown_in_a_round_keeps_what_the_audit_log_says() {
    let r = Read::new().await;
    for person in 0..3 {
        r.inbox.arrives(Utc::now(), link(&r.token(person).await));
    }
    r.inbox.hold_at(3);
    let end = CancellationToken::new();
    let running = tokio::spawn(worker::run(r.ctx().clone(), end.clone()));
    let asked = async || fetched(&r.inbox.heard()).len() == 3;
    eventually("the third is asked for", asked).await;
    end.cancel();
    running.await.unwrap();
    assert_eq!(r.reports().await, 2);
    assert_eq!(r.found().await[0]["people"], 2);
    let free = "SELECT count(*) FROM mailboxes WHERE turn IS NULL";
    assert_eq!(r.s.w.number(free).await, 1);
}

/// This installation with less patience for mail servers.
async fn hasty(r: &Read) -> AppContext {
    let mut settings = r.ctx().settings.as_ref().clone();
    settings.email.timeout = std::time::Duration::from_millis(300);
    AppContext::init(settings).await.unwrap()
}

#[tokio::test]
async fn new_settings_help_when_the_old_server_never_ends() {
    let mut r = Read::new().await;
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    let pause = std::time::Duration::from_millis(100);
    let (port, said) = endless(b"* OK still searching\r\n".to_vec(), pause).await;
    let good = r.inbox.port;
    r.set(json!({"port": port, "encryption": "none"})).await;
    let end = CancellationToken::new();
    let running = tokio::spawn(worker::run(r.ctx().clone(), end.clone()));
    eventually("it searches", async || *said.lock().unwrap() > 0).await;
    r.set(json!({"port": good})).await;
    eventually("the right one is read", async || r.reports().await == 1).await;
    end.cancel();
    running.await.unwrap();
}

#[tokio::test]
async fn no_answer_takes_forever_or_all_the_memory() {
    let mut r = Read::new().await;
    let ctx = hasty(&r).await;
    let slow = std::time::Duration::from_millis(100);
    let now = std::time::Duration::ZERO;
    let megabyte = 1024 * 1024;
    let mut long = b"* SEARCH".to_vec();
    long.extend(b" (".repeat(megabyte));
    long.extend(b"\r\n");
    let texts = [
        format!("* X {{{megabyte}}}\r\n").into_bytes(),
        vec![b'x'; megabyte],
        b"\r\n".to_vec(),
    ];
    for (what, says, pause, why) in [
        (
            "slow",
            b"* OK still searching\r\n".to_vec(),
            slow,
            "takes too long",
        ),
        (
            "short lines",
            b"* OK and\r\n".repeat(10_000),
            now,
            "more than",
        ),
        ("long lines", long, now, "more than"),
        ("texts", texts.concat(), now, "more than"),
        ("one line", vec![b'('; megabyte], now, "more than"),
    ] {
        let (port, said) = endless(says, pause).await;
        r.set(json!({"port": port, "encryption": "none"})).await;
        let begun = std::time::Instant::now();
        worker::round(&ctx, r.s.w.company).await.unwrap();
        let took = begun.elapsed();
        assert!(
            took < std::time::Duration::from_secs(10),
            "{what}: {took:?}"
        );
        let problem = text(&r.get().await["problem"]["text"]);
        assert!(problem.contains(why), "{what}: {problem}");
        // What waits in the buffers of the connection counts, too.
        let said = *said.lock().unwrap() / megabyte;
        assert!(said < 40, "{what}: {said} MB");
    }
}

#[tokio::test]
async fn no_page_shows_a_password_that_the_server_repeats() {
    let mut r = Read::new().await;
    let sent = STANDARD.encode(format!("\0{USERNAME}\0{PASSWORD}"));
    let url = r.url.clone();
    for (says, shown) in [
        (format!("unknown command: AUTHENTICATE PLAIN {sent}"), false),
        (format!("what is \"{}\"?", &sent[..20]), false),
        (format!("no such user: {USERNAME}, {PASSWORD}"), false),
        ("The account is locked. Call 1234".to_string(), true),
    ] {
        r.inbox
            .answer("AUTHENTICATE", &format!("{{tag}} NO {says}"));
        r.round().await;
        let (_, v) = r.s.viewer.get(&url).await;
        let problem = text(&v["problem"]["text"]);
        assert!(problem.contains("refuses the sign-in"), "{problem}");
        assert_eq!(problem.contains(&says), shown, "{problem}");
        assert!(!problem.contains(&sent[..20]) && !problem.contains(PASSWORD));
    }
}

#[tokio::test]
async fn two_servers_do_not_read_at_the_same_time() {
    let r = Read::new().await;
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    let other = AppContext::init(r.ctx().settings.as_ref().clone())
        .await
        .unwrap();
    r.inbox.hold();
    let (ctx, company) = (r.ctx().clone(), r.s.w.company);
    let first = tokio::spawn(async move { worker::round(&ctx, company).await.unwrap() });
    eventually("an email is asked for", async || {
        !fetched(&r.inbox.heard()).is_empty()
    })
    .await;
    // Its time has come again, but the first one is still at it.
    r.s.w
        .sql("UPDATE mailboxes SET tried_at = now() - interval '3 minutes'")
        .await;
    worker::round(&other, company).await.unwrap();
    assert_eq!(r.inbox.calls(), 1);
    r.inbox.recover();
    first.await.unwrap();
    assert_eq!(r.reports().await, 1);
    // A server that was interrupted does not keep the others from it for long.
    let gone = "UPDATE mailboxes SET turn = gen_random_uuid(), \
                turn_until = now() - interval '1 second', tried_at = NULL";
    r.s.w.sql(gone).await;
    worker::round(&other, company).await.unwrap();
    assert_eq!(r.inbox.calls(), 2);
    // Just read.
    worker::round(&other, company).await.unwrap();
    assert_eq!(r.inbox.calls(), 2);
}

#[tokio::test]
async fn it_is_read_only_while_an_engagement_runs() {
    let mut r = Read::new().await;
    let now = Utc::now().trunc_subsecs(0);
    r.inbox.arrives(now, link(&r.token(0).await));
    let days = |from: i64, to: i64| {
        let day = |n: i64| (now + TimeDelta::days(n)).date_naive();
        format!(
            "UPDATE engagements SET starts_on = '{}', ends_on = '{}'",
            day(from),
            day(to)
        )
    };
    for (what, sql) in [
        ("upcoming", days(3, 9)),
        ("ended", days(-9, -3)),
        (
            "a draft",
            "UPDATE campaigns SET started_at = NULL, begins = NULL, \
                     version_since = NULL, link_origin = NULL, paused_at = NULL, \
                 paused_why = NULL"
                .into(),
        ),
    ] {
        let mut tx = r.ctx().db.pool.begin().await.unwrap();
        let keep: Value = sqlx::query_scalar("SELECT to_jsonb(c) FROM campaigns c")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        r.s.w.sql(&sql).await;
        r.round().await;
        assert_eq!(r.inbox.calls(), 0, "{what}");
        assert_eq!(r.get().await["reads"], false, "{what}");
        r.s.w.sql(&days(-2, 30)).await;
        let back = format!(
            "UPDATE campaigns c SET started_at = k.started_at, begins = k.begins, \
             version_since = k.version_since, link_origin = k.link_origin, \
             paused_at = k.paused_at, paused_why = k.paused_why \
             FROM jsonb_populate_record(NULL::campaigns, '{keep}') k WHERE k.id = c.id"
        );
        r.s.w.sql(&back).await;
    }
    let first = r.s.w.campaign_id();
    assert_eq!(r.read_for(first).await, None);
    r.round().await;
    assert_eq!((r.inbox.calls(), r.reports().await), (1, 1));
    assert_eq!(r.get().await["reads"], true);
    let read = r.read_for(first).await.unwrap();

    // Another engagement of the same client with its own campaign.
    let other = r.s.w.app.engagement(r.s.w.company).await;
    let campaign = r.s.w.earlier("Payroll", 1).await;
    r.s.w
        .sql(&format!(
            "UPDATE campaigns SET engagement_id = '{other}' WHERE id = '{campaign}'"
        ))
        .await;
    let all = participants::of(r.ctx(), campaign).await.unwrap();
    let people = all.into_iter().map(|(id, p)| (id, p.person)).collect();
    for (id, data) in participants::sealed(r.ctx(), people).await.unwrap() {
        let sql = "UPDATE participations SET data = $1 WHERE id = $2";
        let query = sqlx::query(sql).bind(data).bind(id);
        query.execute(&r.ctx().db.pool).await.unwrap();
    }
    let all = participants::of(r.ctx(), campaign).await.unwrap();
    // "Stop everything" while a round is under way: the rest of its emails stays unread.
    let theirs = r.token(1).await;
    r.inbox.arrives(now, link(&theirs));
    r.inbox.arrives(now, link(all[0].1.token()));
    let stop = format!("/api/v1/engagements/{}/stop", r.s.w.engagement);
    let (status, _) = r.s.w.operator.post(&stop, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    r.round().await;
    assert_eq!(
        r.reports().await,
        2,
        "only that of the engagement that runs"
    );
    assert_eq!(r.reported(1).await, Value::Null);
    assert_eq!(r.read_for(first).await, Some(read));
    let theirs = r.read_for(campaign).await.unwrap();
    assert!(theirs > read);

    r.inbox.arrives(now, link(all[1].1.token()));
    r.inbox.arrives(now, link(all[2].1.token()));
    r.inbox.heard_now("");
    r.inbox.hold();
    r.s.w.sql("UPDATE mailboxes SET tried_at = NULL").await;
    let (ctx, company) = (r.ctx().clone(), r.s.w.company);
    let round = tokio::spawn(async move { worker::round(&ctx, company).await.unwrap() });
    eventually("an email is asked for", async || {
        !fetched(&r.inbox.heard()).is_empty()
    })
    .await;
    let stop = format!("/api/v1/engagements/{other}/stop");
    let (status, _) = r.s.w.operator.post(&stop, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    r.inbox.recover();
    round.await.unwrap();
    assert_eq!(fetched(&r.inbox.heard_now("UID FETCH")).len(), 1);
    assert_eq!(r.reports().await, 2);
    assert_eq!(r.read_for(campaign).await, Some(theirs));
    let calls = r.inbox.calls();
    r.round().await;
    assert_eq!(r.inbox.calls(), calls);
}

#[tokio::test]
async fn a_mailbox_that_was_removed_is_not_read_any_more() {
    let mut r = Read::new().await;
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    r.inbox.arrives(Utc::now(), link(&r.token(1).await));
    r.inbox.hold();
    let (ctx, company) = (r.ctx().clone(), r.s.w.company);
    let round = tokio::spawn(async move { worker::round(&ctx, company).await.unwrap() });
    eventually("an email is asked for", async || {
        !fetched(&r.inbox.heard()).is_empty()
    })
    .await;
    let url = r.url.clone();
    let (status, _) = r.s.w.operator.delete(&url).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    r.inbox.recover();
    round.await.unwrap();
    assert_eq!((r.reports().await, r.inbox.calls()), (0, 1));
    assert_eq!(r.get().await, Value::Null);
    worker::round(r.ctx(), company).await.unwrap();
    assert_eq!(r.inbox.calls(), 1);
    let (status, _) = r.s.w.operator.delete(&url).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---- strangers ----

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(text)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything that a server writes down at the finest level, until `end`.
struct Listening(Log, tracing::subscriber::DefaultGuard);

fn listen() -> Listening {
    let log = Log::default();
    let to = log.clone();
    let all = tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
        .with_writer(move || to.clone())
        .finish();
    Listening(log, tracing::subscriber::set_default(all))
}

impl Listening {
    fn end(self) -> String {
        drop(self.1);
        String::from_utf8_lossy(&self.0.0.lock().unwrap()).into_owned()
    }
}

/// Looks for a word in every table and in the log, also as the bytes of a column.
async fn is_nowhere(ctx: &AppContext, log: &str, word: &str) {
    assert!(!log.contains(word), "{word} is in the log");
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(&ctx.db.pool)
    .await
    .unwrap();
    assert!(tables.contains(&"mailboxes".to_string()));
    let hex: String = word.bytes().map(|b| format!("{b:02x}")).collect();
    for table in tables {
        let sql = format!(
            "SELECT count(*) FROM {table} t WHERE t::text LIKE '%{word}%' OR t::text LIKE '%{hex}%'"
        );
        let found: i64 = sqlx::query_scalar(&sql)
            .fetch_one(&ctx.db.pool)
            .await
            .unwrap();
        assert_eq!(found, 0, "{word} is in {table}");
    }
}

#[tokio::test]
async fn nothing_of_strangers_stays_anywhere() {
    const WORD: &str = "Rumpelstiltskin";
    let r = Read::new().await;
    let now = Utc::now().trunc_subsecs(0);
    let from = format!("{WORD} <{WORD}@example.com>");
    for n in 0..5_000 {
        r.inbox
            .arrives(now, forwarded(&from, &format!("{WORD} {n}")));
    }
    // 200 MB, of which our link is at the beginning.
    let large = link(&r.token(0).await);
    r.inbox.arrives_with(now, large, 200 * 1024 * 1024);
    r.inbox
        .arrives(now, format!("{WORD}\r\n\0\u{fffd}").into_bytes());
    r.inbox.arrives(now, vec![0xff; 5_000]);
    r.inbox.arrives(now, Vec::new());
    let mut nested = forwarded(&from, WORD);
    for _ in 0..50 {
        nested = format!("Subject: {WORD}\r\nContent-Type: message/rfc822\r\n\r\n{nested}");
    }
    r.inbox.arrives(now, nested);
    r.inbox.arrives(now, link(&r.token(1).await));
    let log = listen();
    let begin = std::time::Instant::now();
    r.round().await;
    // The server quotes an email in what it refuses.
    r.inbox
        .answer("UID SEARCH", &format!("{{tag}} NO cannot read {WORD}"));
    r.round().await;
    let log = log.end();
    assert!(log.contains("mailbox"), "the log says nothing");
    println!("{} emails in {:?}", r.inbox.heard().len(), begin.elapsed());
    assert_eq!(r.reports().await, 2);
    assert_eq!(r.found().await.len(), 1);
    is_nowhere(r.ctx(), &log, WORD).await;
    is_nowhere(r.ctx(), &log, PASSWORD.trim()).await;
    is_nowhere(r.ctx(), &log, "ewa.nowak").await;
    // Neither does an audit entry name it.
    let sql = "SELECT details FROM audit_log";
    let all: Vec<Vec<u8>> = sqlx::query_scalar(sql)
        .fetch_all(&r.ctx().db.pool)
        .await
        .unwrap();
    for details in all {
        let details = r
            .ctx()
            .cipher
            .dec_json::<Value>(&details)
            .unwrap()
            .to_string();
        assert!(
            !details.contains(WORD) && !details.contains("ewa.nowak"),
            "{details}"
        );
        assert!(!details.contains(PASSWORD.trim()), "{details}");
    }
}

// ---- when something is wrong ----

#[tokio::test]
async fn what_is_wrong_is_said_once() {
    let mut r = Read::new().await;
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    let unknown = Authority::new("Somebody else");
    let cases = [
        (
            "a refused sign-in",
            json!({"password": "wrong"}),
            "refuses the sign-in",
        ),
        (
            "a folder that is gone",
            json!({"folder": "Phishing"}),
            "no folder “Phishing”",
        ),
        (
            "an unknown authority",
            json!({"authority_file": STANDARD.encode(&unknown.pem)}),
            "upload the certificate of that authority",
        ),
        (
            "another name",
            json!({"host": "127.0.0.1"}),
            "not for 127.0.0.1",
        ),
    ];
    for (n, (what, change, says)) in cases.into_iter().enumerate() {
        r.set(change).await;
        r.round().await;
        let v = r.get().await;
        let said = text(&v["problem"]["text"]);
        assert!(said.contains(says), "{what}: {said}");
        let since = v["problem"]["since"].clone();
        r.round().await;
        r.round().await;
        assert_eq!(r.get().await["problem"]["since"], since, "{what}");
        let told = r.told().await;
        assert_eq!(told.len(), n + 1, "{what}: {told:?}");
        assert_eq!(told[0], "Reported emails are not counted at the moment");
        // Everybody who looks at the campaign learns since when.
        let campaign = r.s.w.campaign.clone();
        let c = r.s.get(&campaign).await;
        assert_eq!(c["sending"]["mailbox_fails_since"], since, "{what}");
        r.set(json!({})).await;
        assert_eq!(r.get().await["problem"], Value::Null, "{what}");
        r.round().await;
        let v = r.get().await;
        assert_eq!(v["problem"], Value::Null, "{what}: {v}");
        let c = r.s.get(&campaign).await;
        assert_eq!(c["sending"]["mailbox_fails_since"], Value::Null, "{what}");
    }
    assert_eq!(r.reports().await, 1);

    // A server that is away for a moment is nothing to tell.
    let away = common::free_port();
    r.set(json!({"port": away})).await;
    r.round().await;
    r.round().await;
    let v = r.get().await;
    let said = text(&v["problem"]["text"]);
    assert!(said.contains("cannot be reached"), "{said}");
    assert_eq!(r.told().await.len(), 4);
    r.s.w
        .sql("UPDATE mailboxes SET problem_since = problem_since - interval '11 minutes'")
        .await;
    r.round().await;
    r.round().await;
    assert_eq!(r.told().await.len(), 5);
}

#[tokio::test]
async fn it_signs_in_the_way_the_server_wants() {
    let mut r = Read::speaking(Speaks::StartTls).await;
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    r.round().await;
    let heard = r.inbox.heard_now("");
    assert_eq!(heard[0], "STARTTLS");
    assert_eq!(r.reports().await, 1);
    // Only LOGIN, and a folder with a name in Polish.
    r.inbox.can("IMAP4rev1");
    r.inbox.folder("Zg&AUI-oszenia &- inne");
    r.set(json!({"encryption": "starttls", "folder": "Zgłoszenia & inne"}))
        .await;
    r.round().await;
    let heard = r.inbox.heard_now("");
    assert_eq!(r.get().await["problem"], Value::Null, "{heard:?}");
    assert!(heard.iter().any(|c| c.starts_with("LOGIN ")), "{heard:?}");
    // In two steps.
    r.inbox.can("IMAP4rev1 AUTH=PLAIN");
    r.round().await;
    let heard = r.inbox.heard_now("AUTHENTICATE");
    assert_eq!(heard, ["AUTHENTICATE PLAIN"]);
    assert_eq!(r.get().await["problem"], Value::Null);
    // No password leaves without the encryption that was chosen.
    r.inbox.answer("STARTTLS", "{tag} BAD not here");
    r.round().await;
    let said = text(&r.get().await["problem"]["text"]);
    assert!(said.contains("offers no encryption"), "{said}");
    assert_eq!(r.inbox.heard_now(""), ["STARTTLS"]);
}

// ---- setting it up ----

#[tokio::test]
async fn operators_set_it_up_and_nobody_sees_the_password() {
    let mut r = Read::new().await;
    let (url, fields) = (r.url.clone(), r.fields(json!({})));
    let check = format!("{url}/check");
    let company = r.s.w.company;
    let mut reviewer = r.s.w.app.member(company, &["reviewer"]).await;
    let other = r.s.w.app.company("Other").await;
    let mut stranger = r.s.w.app.member(other, &["operator"]).await;
    let viewer = &mut r.s.viewer;
    for (client, status) in [
        (viewer, StatusCode::FORBIDDEN),
        (&mut reviewer, StatusCode::FORBIDDEN),
        (&mut stranger, StatusCode::NOT_FOUND),
    ] {
        assert_eq!(client.put(&url, fields.clone()).await.0, status);
        assert_eq!(client.delete(&url).await.0, status);
        assert_eq!(client.post(&check, json!({})).await.0, status);
        let (seen, v) = client.get(&url).await;
        match status {
            StatusCode::NOT_FOUND => assert_eq!(seen, StatusCode::NOT_FOUND),
            _ => assert_eq!((seen, &v["address"]), (StatusCode::OK, &json!(ADDRESS))),
        }
    }
    assert_eq!(r.inbox.calls(), 0);
    let v = r.get().await;
    assert_eq!(
        (&v["has_password"], &v["username"]),
        (&json!(true), &json!(USERNAME))
    );
    assert_eq!(v["authority"]["name"], "Acme CA");
    assert!(!v.to_string().contains(PASSWORD.trim()), "{v}");

    // Without the password the stored one stays, but not for another server.
    let mut kept = fields.clone();
    kept.as_object_mut().unwrap().remove("password");
    let (status, _) = r.s.w.operator.put(&url, kept.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let another = STANDARD.encode(Authority::new("Somebody else").pem);
    for (field, value) in [
        ("host", json!("imap.example.com")),
        ("encryption", json!("none")),
        ("port", json!(1430)),
        ("authority_file", json!(another)),
    ] {
        let changed = r_fields(&kept, field, value);
        let (status, v) = r.s.w.operator.put(&url, changed).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {v}");
        let said = v["password"][0].as_str().unwrap();
        assert!(said.contains("again"), "{field}: {v}");
    }

    for (field, value) in [
        ("kind", json!("pop3")),
        ("address", json!("phishing")),
        ("host", json!("")),
        ("port", json!(0)),
        ("encryption", json!("ssl")),
        ("folder", json!("a\r\nA1 DELETE b")),
        ("password", json!("a\nb")),
        ("authority_file", json!("bm8=")),
    ] {
        let (status, v) =
            r.s.w
                .operator
                .put(&url, r_fields(&fields, field, value))
                .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {v}");
        assert!(v[field].is_array(), "{field}: {v}");
    }
    let sql = "SELECT count(*) FROM audit_log WHERE event = 'mailbox.updated'";
    // The first one and the one without a change, which is none.
    assert_eq!(r.s.w.number(sql).await, 1);
}

fn r_fields(fields: &Value, field: &str, value: Value) -> Value {
    let mut all = fields.clone();
    all[field] = value;
    all
}

#[tokio::test]
async fn a_check_recognises_test_emails_and_enters_nothing() {
    let mut r = Read::new().await;
    let check = format!("{}/check", r.url);
    let sealed: Vec<u8> = sqlx::query_scalar("SELECT test_token FROM campaigns")
        .fetch_one(&r.ctx().db.pool)
        .await
        .unwrap();
    let token = r.ctx().cipher.dec_bytes(&sealed).unwrap();
    let token = Token::from_bytes(token.try_into().unwrap());
    let now = Utc::now();
    r.inbox.arrives(now - TimeDelta::days(20), link(&token));
    r.inbox.arrives(now, link(&token));
    r.inbox.arrives(now, link(&r.token(0).await));
    r.inbox
        .arrives(now, forwarded("x@example.com", "Cheap shoes"));
    // Also before the campaign starts: that is when it is set up.
    r.s.w.sql("UPDATE engagements SET stopped_at = now()").await;
    let (status, v) = r.s.w.operator.post(&check, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        (&v["ok"], &v["tests"], &v["found"]),
        (&json!(true), &json!(1), &json!(1))
    );
    assert_eq!(r.reports().await, 0);
    r.s.w.sql("UPDATE engagements SET stopped_at = NULL").await;
    // A round reads them all the same, and soon.
    worker::round(r.ctx(), r.s.w.company).await.unwrap();
    assert_eq!(r.reports().await, 1);

    r.inbox.answer("EXAMINE", "{tag} NO gone");
    let (status, v) = r.s.w.operator.post(&check, json!({})).await;
    assert_eq!((status, &v["ok"]), (StatusCode::OK, &json!(false)));
    assert!(text(&v["message"]).contains("no folder “INBOX”"), "{v}");
}

#[tokio::test]
async fn a_check_that_works_ends_the_warning() {
    let mut r = Read::new().await;
    let check = format!("{}/check", r.url);
    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    r.inbox.answer("EXAMINE", "{tag} NO gone");
    let _ = worker::round(r.ctx(), r.s.w.company).await;
    assert!(!r.get().await["problem"].is_null());
    // Nothing else reads it now.
    r.s.w.sql("UPDATE engagements SET stopped_at = now()").await;
    r.s.w.operator.post(&check, json!({})).await;
    assert!(!r.get().await["problem"].is_null());
    r.inbox.recover();
    let (_, v) = r.s.w.operator.post(&check, json!({})).await;
    assert_eq!(v["ok"], json!(true), "{v}");
    assert_eq!(r.get().await["problem"], Value::Null);

    // The check looks only at the last emails. One that cannot be read is another matter.
    let stuck = "UPDATE mailboxes SET stuck_at = 7, problem_since = now(), \
                 problem = (SELECT sign_in FROM mailboxes LIMIT 1)";
    r.s.w.sql(stuck).await;
    r.s.w.operator.post(&check, json!({})).await;
    let kept = "SELECT count(*) FROM mailboxes WHERE problem_since IS NOT NULL";
    assert_eq!(r.s.w.number(kept).await, 1);
}

// ---- Microsoft 365 ----

const TENANT: &str = "11111111-2222-4333-8444-555555555555";
const APP: &str = "99999999-2222-4333-8444-555555555555";
const SECRET: &str = "q~8Hidden-secret-value.x";

/// A stand-in for the sign-in of Microsoft.
#[derive(Clone, Default)]
struct Microsoft {
    asked: Arc<Mutex<Vec<Value>>>,
    /// What it says instead of a token.
    refuses: Arc<Mutex<Option<Value>>>,
}

async fn token(
    State(m): State<Microsoft>,
    Path(tenant): Path<String>,
    Form(mut form): Form<serde_json::Map<String, Value>>,
) -> (StatusCode, axum::Json<Value>) {
    form.insert("tenant".into(), tenant.into());
    let mut asked = m.asked.lock().unwrap();
    asked.push(form.into());
    match m.refuses.lock().unwrap().clone() {
        Some(why) => (StatusCode::UNAUTHORIZED, axum::Json(why)),
        None => {
            let token = format!("token-{}", asked.len());
            let v = json!({"token_type": "Bearer", "expires_in": 3599, "access_token": token});
            (StatusCode::OK, axum::Json(v))
        }
    }
}

#[tokio::test]
async fn microsoft_365_is_read_as_a_registered_app() {
    let microsoft = Microsoft::default();
    let service = axum::Router::new()
        .route("/{tenant}/oauth2/v2.0/token", post(token))
        .with_state(microsoft.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let login = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let mut r = Read::new().await;
    // The settings of a server do not change while it runs.
    let mut settings = r.ctx().settings.as_ref().clone();
    settings.microsoft.login = login;
    settings.microsoft.mail = ("localhost".into(), r.inbox.port);
    r.s.w.app.ctx = AppContext::init(settings).await.unwrap();
    let mut op = r.s.w.app.member(r.s.w.company, &["operator"]).await;
    let fields = json!({
        "kind": "microsoft", "address": ADDRESS, "folder": "INBOX", "tenant": TENANT,
        "app": APP, "secret": SECRET, "authority_file": STANDARD.encode(&r.authority.pem),
    });
    let url = r.url.clone();
    for (field, value, says) in [
        ("tenant", json!("../x"), "tenant"),
        ("app", json!("mail"), "ID"),
        // What people copy by mistake.
        ("secret", json!(APP), "Value"),
        ("secret", json!(""), "secret"),
    ] {
        let (status, v) = op.put(&url, r_fields(&fields, field, value)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
        assert!(text(&v[field][0]).contains(says), "{field}: {v}");
    }
    let (status, v) = op.put(&url, fields.clone()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((&v["kind"], &v["app"]), (&json!("microsoft"), &json!(APP)));
    assert!(!v.to_string().contains(SECRET), "{v}");
    // Whoever has the key of another authority can say that they are Microsoft.
    let another = STANDARD.encode(Authority::new("Somebody else").pem);
    let mut kept = r_fields(&fields, "authority_file", json!(another));
    kept.as_object_mut().unwrap().remove("secret");
    let (status, v) = op.put(&url, kept).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["secret"][0]).contains("again"), "{v}");

    r.inbox.arrives(Utc::now(), link(&r.token(0).await));
    r.inbox.opens_with("token-1");
    let log = listen();
    r.round().await;
    assert_eq!(r.reports().await, 1);
    assert_eq!(
        microsoft.asked.lock().unwrap()[0],
        json!({
            "tenant": TENANT, "client_id": APP, "client_secret": SECRET,
            "grant_type": "client_credentials", "scope": "https://localhost/.default",
        })
    );
    // A token lasts an hour. The next round has a new one.
    r.inbox.opens_with("token-2");
    r.inbox.arrives(Utc::now(), link(&r.token(1).await));
    r.round().await;
    assert_eq!(r.reports().await, 2);

    // The token is right, but the app may not open this mailbox.
    r.inbox.opens_with("another");
    r.round().await;
    let said = async |op: &mut common::Client| text(&op.get(&url).await.1["problem"]["text"]);
    let why = said(&mut op).await;
    assert!(
        why.contains("Add-MailboxPermission") && why.contains(ADDRESS),
        "{why}"
    );
    // Sometimes it says so only when the folder is opened.
    let next = format!("token-{}", microsoft.asked.lock().unwrap().len() + 1);
    r.inbox.opens_with(&next);
    let refused = "{tag} BAD User is authenticated but not connected.";
    r.inbox.answer("EXAMINE", refused);
    r.round().await;
    let why = said(&mut op).await;
    assert!(
        why.contains("Add-MailboxPermission") && why.contains("INBOX"),
        "{why}"
    );
    for (code, says) in [
        (
            "AADSTS7000222: The provided client secret keys for app are expired.",
            "has expired",
        ),
        (
            "AADSTS7000215: Invalid client secret provided.",
            "not the right secret",
        ),
        (
            "AADSTS700016: Application was not found in the directory.",
            "does not know this app",
        ),
        (
            "AADSTS90002: Tenant not found.",
            "does not know this tenant",
        ),
        (
            "AADSTS99999: Something else. Trace ID: 1",
            "AADSTS99999: Something else.",
        ),
    ] {
        let why = json!({"error": "invalid_client", "error_description": code});
        *microsoft.refuses.lock().unwrap() = Some(why);
        r.round().await;
        let why = said(&mut op).await;
        assert!(why.contains(says), "{code}: {why}");
    }
    let log = log.end();
    assert!(!log.contains("token-1"), "the token is in the log");
    is_nowhere(r.ctx(), &log, SECRET).await;
    let sql = "SELECT details FROM audit_log";
    let all: Vec<Vec<u8>> = sqlx::query_scalar(sql)
        .fetch_all(&r.ctx().db.pool)
        .await
        .unwrap();
    let open = |d: &Vec<u8>| r.ctx().cipher.dec_json::<Value>(d).unwrap().to_string();
    let all: BTreeSet<String> = all.iter().map(open).collect();
    assert!(all.iter().any(|d| d.contains("microsoft")), "{all:?}");
    assert!(all.iter().all(|d| !d.contains(SECRET)), "{all:?}");
    // From one kind to the other nothing secret is taken along.
    let (status, v) = op
        .put(&url, r_fields(&r.fields(json!({})), "password", json!("")))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["password"].is_array(), "{v}");
}
