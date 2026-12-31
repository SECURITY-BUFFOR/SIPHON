//! The connection between an agent and the server, seen from the agent's side.

mod common;

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use common::scripted::{Heard, Scripted, eventually};
use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::agents::hub::{Hub, Timing};
use siphon_db::sqlx;
use siphon_http::Running;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::{
    AgentMessage, Event, EventKind, PROTOCOL, PortReport, Refusal, Report, ServerMessage,
    SiteReport,
};
use siphon_protocol::state::{Digest, Version, WantedState};
use uuid::Uuid;

struct World {
    app: TestApp,
    company: Uuid,
    engagement: Uuid,
    agent: Uuid,
    key: SigningKey,
    server: Running,
}

/// A running engagement with one address on one agent, and a server that listens.
async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, key) = app.agent("Agent 1").await;
    app.address(engagement, agent, "portal.example.com", 8443)
        .await;
    let server = app.listen().await;
    World {
        app,
        company,
        engagement,
        agent,
        key,
        server,
    }
}

impl World {
    async fn connect(&self) -> Scripted {
        self.connect_with_numbers().await.0
    }

    async fn connect_with_numbers(&self) -> (Scripted, u64) {
        Scripted::connect(&self.app, self.server.addr(), self.agent, &self.key).await
    }

    fn event(&self, number: u64) -> Event {
        Event {
            number,
            id: Uuid::new_v4(),
            engagement: self.engagement,
            campaign: Uuid::new_v4(),
            person: Uuid::new_v4(),
            test: false,
            kind: EventKind::Submitted,
            stage: Uuid::new_v4(),
            at: Utc::now(),
            sealed: vec![7; 40],
        }
    }

    /// Agents that may still serve the engagement, as its page shows them.
    async fn unconfirmed(&self, c: &mut Client) -> Vec<Value> {
        let (status, v) = c.get(&self.url("")).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["unconfirmed_agents"].as_array().unwrap().clone()
    }

    fn url(&self, end: &str) -> String {
        format!("/api/v1/engagements/{}{end}", self.engagement)
    }

    async fn stored(&self) -> Vec<i64> {
        sqlx::query_scalar("SELECT number FROM agent_events ORDER BY number")
            .fetch_all(&self.app.ctx.db.pool)
            .await
            .unwrap()
    }
}

/// A stored file that nobody can read to its end, as from a disk that hangs.
struct Blocked {
    path: PathBuf,
    pipe: PathBuf,
    content: Vec<u8>,
}

impl Blocked {
    fn new(path: PathBuf) -> Self {
        let content = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        let pipe = path.with_extension("pipe");
        Self {
            path,
            pipe,
            content,
        }
    }
}

/// Whoever waits gets the content now, also when a test fails: a runtime ends only then.
impl Drop for Blocked {
    fn drop(&mut self) {
        std::fs::rename(&self.path, &self.pipe).unwrap();
        std::fs::write(&self.path, &self.content).unwrap();
        // Without a reader this fails instead of waiting for one.
        const O_NONBLOCK: i32 = 0o4000;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).custom_flags(O_NONBLOCK);
        if let Ok(mut pipe) = options.open(&self.pipe) {
            pipe.write_all(&self.content).unwrap();
        }
        std::fs::remove_file(&self.pipe).unwrap();
    }
}

/// A scenario with one picture, and that picture.
async fn scenario_with_picture(w: &World, operator: &mut Client) -> (String, PathBuf) {
    scenario_with(w, operator, b"PNG").await
}

async fn scenario_with(w: &World, operator: &mut Client, picture: &[u8]) -> (String, PathBuf) {
    let scenarios = format!("/api/v1/companies/{}/scenarios", w.company);
    let body = json!({"name": "Pictures"});
    let (_, s) = operator.post(&scenarios, body).await;
    let id = s["id"].as_str().unwrap().to_string();
    let import = format!("/api/v1/scenarios/{id}/import");
    let body = json!({"name": "One", "html": "<img src=a.png><p>Pictures</p>"});
    let (status, page) = operator.post(&import, body).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    let page = page["id"].as_str().unwrap();
    let files = format!("/api/v1/scenarios/{id}/stages/{page}/files?path=a.png");
    let (status, v) = operator.upload(&files, "file", "a.png", picture).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let key: String = sqlx::query_scalar(
        "SELECT storage_key FROM stored_files f JOIN stage_files s ON s.file_id = f.id",
    )
    .fetch_one(&w.app.ctx.db.pool)
    .await
    .unwrap();
    (id, w.app.ctx.settings.media_root.join(&key))
}

/// Sends events and waits until the server has them.
async fn deliver(agent: &mut Scripted, events: &[Event]) -> u64 {
    let events = events.to_vec();
    agent.say(&AgentMessage::Events { events }).await;
    loop {
        match agent.hear().await {
            Heard::Message(ServerMessage::Received { up_to }) => return up_to,
            Heard::End => panic!("the connection ended"),
            _ => {}
        }
    }
}

fn report(applied: Version, may_serve: &[Uuid]) -> AgentMessage {
    AgentMessage::Report(Report {
        applied: Some(applied),
        may_serve: may_serve.to_vec(),
        ..Default::default()
    })
}

#[tokio::test]
async fn only_the_real_agent_gets_in() {
    let w = world().await;
    let addr = w.server.addr();
    let mut admin = w.app.admin().await;
    let (_, new) = admin.post("/api/v1/agents", json!({"name": "New"})).await;
    let not_set_up: Uuid = new["agent"]["id"].as_str().unwrap().parse().unwrap();
    let (old_hello, _) = Scripted::open(&w.app, addr).await.hello(w.agent, &w.key);

    let stranger = SigningKey::generate();
    for (case, wanted) in [
        ("wrong key", Refusal::BadSignature),
        ("replayed", Refusal::BadSignature),
        ("unknown", Refusal::UnknownAgent),
        ("not set up", Refusal::UnknownAgent),
        ("no version", Refusal::ProtocolTooOld),
        ("too new", Refusal::ProtocolTooNew),
    ] {
        let mut c = Scripted::open(&w.app, addr).await;
        let mut hello = match case {
            "wrong key" => c.hello(w.agent, &stranger).0,
            "replayed" => old_hello.clone(),
            "unknown" => c.hello(Uuid::new_v4(), &w.key).0,
            "not set up" => c.hello(not_set_up, &w.key).0,
            _ => c.hello(w.agent, &w.key).0,
        };
        if let AgentMessage::Hello { protocol, .. } = &mut hello {
            match case {
                "no version" => *protocol = 0,
                "too new" => *protocol = PROTOCOL + 1,
                _ => {}
            }
        }
        c.say(&hello).await;
        let refused = ServerMessage::Refused { reason: wanted };
        assert_eq!(c.hear().await, Heard::Message(refused), "{case}");
        assert_eq!(c.hear().await, Heard::End, "{case}");
    }

    // Nothing else is listened to before the greeting.
    let mut c = Scripted::open(&w.app, addr).await;
    let events = vec![w.event(1)];
    c.say(&AgentMessage::Events { events }).await;
    assert_eq!(c.hear().await, Heard::End);
    assert!(w.stored().await.is_empty());
    assert!(!w.app.ctx.agents.online(w.agent));

    let (_real, numbers) = w.connect_with_numbers().await;
    assert_eq!(numbers, 0);
    let (_, shown) = admin.get(&format!("/api/v1/agents/{}", w.agent)).await;
    assert_eq!(shown["online"], true, "{shown}");
    assert_eq!(shown["version"], "9.9.9");
    assert_eq!(shown["seen_address"], "127.0.0.1");
}

#[tokio::test]
async fn an_agent_from_long_ago_is_told_to_stop() {
    let w = world().await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let mut agent = w.connect().await;
    let served = agent.state(w.agent).await.version;
    agent.say(&report(served, &[w.engagement])).await;
    deliver(&mut agent, &[w.event(1)]).await;

    // As after an update of the server alone.
    let mut agent = Scripted::connect_as(&w.app, w.server.addr(), w.agent, &w.key, 1).await;
    let state = agent.state(w.agent).await;
    assert!(state.version > served);
    assert!(state.sites.is_empty() && state.campaigns.is_empty());
    deliver(&mut agent, &[w.event(2)]).await;
    assert_eq!(w.stored().await, [1, 2]);
    let problem = async |c: &mut Client| {
        let (_, all) = c.get(&w.url("/addresses")).await;
        all[0]["problem"].as_str().map(String::from)
    };
    let said = "This agent is too old to serve anything. Update it.";
    assert_eq!(problem(&mut operator).await.as_deref(), Some(said));
    let (_, stopped) = operator.post(&w.url("/stop"), json!({})).await;
    assert_eq!(stopped["unconfirmed_agents"].as_array().unwrap().len(), 1);
    agent.say(&report(state.version, &[])).await;
    eventually("confirmed", async || {
        w.unconfirmed(&mut operator).await.is_empty()
    })
    .await;

    // Updated, it serves again.
    operator
        .post(&w.url("/resume"), json!({"reason": "Agreed"}))
        .await;
    let mut agent = w.connect().await;
    assert_eq!(agent.state(w.agent).await.sites.len(), 1);
    assert_eq!(problem(&mut operator).await, None);
}

#[tokio::test]
async fn an_agent_of_the_version_before_goes_on() {
    let w = world().await;
    let mut agent = w.connect().await;
    let now = agent.state(w.agent).await;
    let before = PROTOCOL - 1;
    let mut agent = Scripted::connect_as(&w.app, w.server.addr(), w.agent, &w.key, before).await;
    assert_eq!(agent.state(w.agent).await, now);
}

#[tokio::test]
async fn a_newer_program_is_told_so_whatever_it_says() {
    let w = world().await;
    let mut c = Scripted::open(&w.app, w.server.addr()).await;
    let newer = json!({"type": "hello", "protocol": PROTOCOL + 1, "who": "me"});
    c.say_text(&newer.to_string()).await;
    let reason = Refusal::ProtocolTooNew;
    let refused = ServerMessage::Refused { reason };
    assert_eq!(c.hear().await, Heard::Message(refused));
}

#[tokio::test]
async fn changes_arrive_at_once() {
    let w = world().await;
    let mut agent = w.connect().await;
    let first = agent.state(w.agent).await;
    assert!(first.campaigns[0].serve);
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let start = Instant::now();
    let (status, v) = viewer.post(&w.url("/stop"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let stopped = agent.state(w.agent).await;
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(stopped.version > first.version);
    assert!(!stopped.campaigns[0].serve);

    // So does a new address, and one that goes away.
    let id = w
        .app
        .address(w.engagement, w.agent, "mail.example.com", 8443)
        .await;
    assert_eq!(agent.state(w.agent).await.sites.len(), 2);
    let mut operator = w.app.member(w.company, &["operator"]).await;
    operator.delete(&w.url(&format!("/addresses/{id}"))).await;
    assert_eq!(agent.state(w.agent).await.sites.len(), 1);
}

#[tokio::test]
async fn a_stop_counts_when_the_agent_says_so() {
    let w = world().await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let mut agent = w.connect().await;
    let one = agent.state(w.agent).await.version;
    agent.say(&report(one, &[w.engagement])).await;
    assert_eq!(w.unconfirmed(&mut operator).await, Vec::<Value>::new());

    let (_, stopped) = operator.post(&w.url("/stop"), json!({})).await;
    let waiting = stopped["unconfirmed_agents"].as_array().unwrap();
    assert_eq!(waiting.len(), 1, "{stopped}");
    assert_eq!(waiting[0]["id"], json!(w.agent));
    assert_eq!(waiting[0]["name"], "Agent 1");
    assert_eq!(waiting[0]["online"], true);
    assert!(waiting[0]["last_seen"].is_string());
    let two = agent.state(w.agent).await.version;

    // A late report about the state before does not count.
    agent.say(&report(one, &[])).await;
    deliver(&mut agent, &[w.event(1)]).await;
    assert_eq!(w.unconfirmed(&mut operator).await.len(), 1);

    // Neither does one from before it was allowed again.
    let reason = json!({"reason": "Agreed"});
    operator.post(&w.url("/resume"), reason).await;
    let three = agent.state(w.agent).await.version;
    operator.post(&w.url("/stop"), json!({})).await;
    let four = agent.state(w.agent).await.version;
    assert!(one < two && two < three && three < four);
    agent.say(&report(two, &[])).await;
    deliver(&mut agent, &[w.event(2)]).await;
    assert_eq!(w.unconfirmed(&mut operator).await.len(), 1);

    agent.say(&report(four, &[])).await;
    eventually("confirmed", async || {
        w.unconfirmed(&mut operator).await.is_empty()
    })
    .await;
    let list = format!("/api/v1/companies/{}/engagements", w.company);
    let (_, list) = operator.get(&list).await;
    assert_eq!(list[0]["unconfirmed_agents"], json!([]));

    // It says that it still serves, as after a restore of the server: then it is asked again.
    agent.say(&report(one, &[w.engagement])).await;
    eventually("listed again", async || {
        w.unconfirmed(&mut operator).await.len() == 1
    })
    .await;
}

#[tokio::test]
async fn what_an_agent_may_serve_is_not_deleted() {
    let w = world().await;
    let mut agent = w.connect().await;
    agent.state(w.agent).await;
    let mut admin = w.app.admin().await;
    let name = json!({"name": "Spring test"});
    let (status, v) = admin.delete_with(&w.url(""), name.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v.to_string().contains("Agent 1"), "{v}");
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.deleted")
        .await;
    assert_eq!(log["results"], json!([]), "nothing was deleted");

    admin.post(&w.url("/stop"), json!({})).await;
    let stopped = agent.state(w.agent).await.version;
    let (status, _) = admin.delete_with(&w.url(""), name.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    agent.say(&report(stopped, &[])).await;
    deliver(&mut agent, &[w.event(1)]).await;
    let (status, v) = admin.delete_with(&w.url(""), name).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert!(agent.state(w.agent).await.sites.is_empty());

    // The agent may still hold something about it. That is taken, but not kept.
    assert_eq!(deliver(&mut agent, &[w.event(2)]).await, 2);
    assert!(w.stored().await.is_empty());
}

#[tokio::test]
async fn events_are_stored_once_and_in_order() {
    let w = world().await;
    let mut agent = w.connect().await;
    let mut events = [w.event(1), w.event(2), w.event(3)];
    events[1].kind = EventKind::Visited;
    events[2].kind = EventKind::Refused;
    assert_eq!(deliver(&mut agent, &events).await, 3);
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM agent_events ORDER BY number")
        .fetch_all(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(kinds, ["submitted", "visited", "refused"]);
    assert_eq!(w.stored().await, [1, 2, 3]);
    assert_eq!(deliver(&mut agent, &events).await, 3);
    let mut again = events[0].clone();
    again.number = 4;
    assert_eq!(deliver(&mut agent, &[again]).await, 4);
    assert_eq!(w.stored().await, [1, 2, 3]);
    let sealed: Vec<Vec<u8>> = sqlx::query_scalar("SELECT sealed FROM agent_events")
        .fetch_all(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(sealed[0], events[0].sealed);

    drop(agent);
    let (mut agent, numbers) = w.connect_with_numbers().await;
    assert_eq!(numbers, 4);
    // Numbers that cannot be right end the connection.
    let events = vec![w.event(u64::MAX)];
    agent.say(&AgentMessage::Events { events }).await;
    agent.until_end().await;
    assert_eq!(w.connect_with_numbers().await.1, 4);
}

#[tokio::test]
async fn blobs_only_from_the_own_state() {
    let w = world().await;
    let mut agent = w.connect().await;
    let state = agent.state(w.agent).await;
    let wanted: Vec<_> = state.blobs().collect();
    let sha256 = wanted.iter().map(|b| b.sha256).collect();
    agent.say(&AgentMessage::NeedBlobs { sha256 }).await;
    for blob in &wanted {
        let Heard::Blob(data) = agent.hear().await else {
            panic!("no blob");
        };
        assert_eq!(Digest::of(&data), blob.sha256);
    }

    // The same content on the server, but for another agent.
    let (other, key) = w.app.agent("Agent 2").await;
    let addr = w.server.addr();
    let (mut c, _) = Scripted::connect(&w.app, addr, other, &key).await;
    assert_eq!(c.state(other).await.blobs().count(), 0);
    let sha256 = vec![wanted[0].sha256];
    c.say(&AgentMessage::NeedBlobs { sha256 }).await;
    assert_eq!(c.hear().await, Heard::End);
}

#[tokio::test]
async fn an_agent_with_a_wrong_clock_is_shown() {
    let w = world().await;
    let mut c = Scripted::open(&w.app, w.server.addr()).await;
    let (mut hello, _) = c.hello(w.agent, &w.key);
    if let AgentMessage::Hello { time, .. } = &mut hello {
        *time = Utc::now() + TimeDelta::minutes(5);
    }
    c.say(&hello).await;
    c.state(w.agent).await;
    let mut admin = w.app.admin().await;
    let (_, shown) = admin.get(&format!("/api/v1/agents/{}", w.agent)).await;
    let offset = shown["clock_offset_ms"].as_i64().unwrap();
    assert!((295_000..=300_100).contains(&offset), "{offset}");
}

#[tokio::test]
async fn an_operator_sees_what_keeps_an_address_from_working() {
    let w = world().await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let mut agent = w.connect().await;
    let state = agent.state(w.agent).await;
    let mut shown = async || {
        let (status, v) = operator.get(&w.url("/addresses")).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v[0]["problem"].clone()
    };
    assert_eq!(shown().await, Value::Null);

    let port = |port, problem: Option<&str>| PortReport {
        port,
        problem: problem.map(String::from),
    };
    let site = |site, problem: Option<&str>| SiteReport {
        site,
        problem: problem.map(String::from),
        wrong_links: 0,
        probed: None,
    };
    let own = state.sites[0].id;
    let used = "Port 8443 is used by another program on this machine.";
    for (ports, sites, expected) in [
        (vec![port(8443, Some(used))], vec![], json!(used)),
        // Others on the same agent are not the business of this address.
        (
            vec![port(8443, None), port(443, Some("Port 443 is used."))],
            vec![site(Uuid::new_v4(), Some("Not here yet."))],
            Value::Null,
        ),
        (
            vec![port(8443, None)],
            vec![site(own, Some("Not here yet."))],
            json!("Not here yet."),
        ),
        (vec![port(8443, None)], vec![site(own, None)], Value::Null),
    ] {
        agent
            .say(&AgentMessage::Report(Report {
                applied: Some(state.version),
                ports,
                sites,
                ..Default::default()
            }))
            .await;
        eventually("the report counts", async || shown().await == expected).await;
    }
}

#[tokio::test]
async fn operators_hear_of_somebody_who_tries_out_links() {
    let w = world().await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    let other = w.app.company("Beta").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    let mut agent = w.connect().await;
    let state = agent.state(w.agent).await;
    let shown = async |c: &mut Client| {
        let (_, v) = c.get(&w.url("/addresses")).await;
        v[0]["wrong_links"].clone()
    };
    let told = async |c: &mut Client| -> Vec<Value> {
        let (_, all) = c.get("/api/v1/users/self/notifications/").await;
        let all = all.as_array().unwrap().iter();
        all.map(|n| n["content"].clone()).collect()
    };
    // Agents of the version before do not count.
    agent.say(&report(state.version, &[w.engagement])).await;
    assert_eq!(shown(&mut operator).await, Value::Null);

    let since = Utc::now() - TimeDelta::hours(3);
    let own = state.sites[0].id;
    let said = |site, wrong_links, probed| {
        AgentMessage::Report(Report {
            applied: Some(state.version),
            started: Some(since),
            sites: vec![SiteReport {
                site,
                problem: None,
                wrong_links,
                probed,
            }],
            ..Default::default()
        })
    };
    agent.say(&said(own, 3, None)).await;
    let numbers = |count: u64, probed| json!({"count": count, "since": since, "probed": probed});
    let expected = numbers(3, None);
    eventually("counted", async || shown(&mut operator).await == expected).await;
    assert!(told(&mut operator).await.is_empty());

    let first = Utc::now();
    agent.say(&said(own, 40, Some(first))).await;
    let expected = numbers(40, Some(first));
    eventually("probed", async || shown(&mut operator).await == expected).await;
    let hint = told(&mut operator).await;
    assert_eq!(hint.len(), 1);
    let text = hint[0]["text"].as_str().unwrap();
    assert!(text.contains("https://portal.example.com:8443"), "{text}");
    assert_eq!(
        hint[0]["link_url"],
        format!("/engagements/{}", w.engagement)
    );
    assert!(told(&mut viewer).await.is_empty());
    assert!(told(&mut stranger).await.is_empty());

    // Once a day, whatever the clock of the agent says; and only about its own addresses.
    let far = Utc::now() + TimeDelta::days(400);
    for (site, count, at) in [
        (own, 41, first + TimeDelta::hours(2)),
        (own, 42, far),
        (Uuid::new_v4(), 1, first),
        (own, 43, far),
    ] {
        agent.say(&said(site, count, Some(at))).await;
    }
    let expected = numbers(43, Some(far));
    eventually("reported", async || shown(&mut operator).await == expected).await;
    assert_eq!(told(&mut operator).await.len(), 1);
    sqlx::query("UPDATE web_addresses SET probed_at = probed_at - interval '25 hours'")
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    // It says the same again in every report; only something new is worth another hint.
    agent.say(&said(own, 44, Some(far))).await;
    let expected = numbers(44, Some(far));
    eventually("reported", async || shown(&mut operator).await == expected).await;
    assert_eq!(told(&mut operator).await.len(), 1);
    agent.say(&said(own, 45, Some(first))).await;
    let expected = numbers(45, Some(first));
    eventually("reported", async || shown(&mut operator).await == expected).await;
    assert_eq!(told(&mut operator).await.len(), 2);
}

#[tokio::test]
async fn the_newer_connection_counts() {
    let w = world().await;
    let mut old = w.connect().await;
    old.state(w.agent).await;
    let mut new = w.connect().await;
    old.until_end().await;
    new.state(w.agent).await;
    assert!(w.app.ctx.agents.online(w.agent));
    drop(new);
    eventually("offline", async || !w.app.ctx.agents.online(w.agent)).await;
}

#[tokio::test]
async fn silence_ends_a_connection() {
    let mut w = world().await;
    let hub = Hub::new(Timing {
        greeting: Duration::from_millis(300),
        ping: Duration::from_millis(100),
        silence: Duration::from_millis(500),
        look: Duration::from_millis(200),
        ..Timing::default()
    });
    w.app.ctx.agents = Arc::new(hub);
    w.server = w.app.listen().await;

    // Nobody says who they are.
    let mut nobody = Scripted::open(&w.app, w.server.addr()).await;
    assert_eq!(nobody.hear().await, Heard::End);

    // It answers pings while it listens, and is lost when it stops.
    let mut agent = w.connect().await;
    agent.listen_for(Duration::from_millis(900)).await;
    assert!(w.app.ctx.agents.online(w.agent));
    eventually("offline", async || !w.app.ctx.agents.online(w.agent)).await;
    drop(agent);

    // What changes without the server's knowledge arrives as well.
    let mut agent = w.connect().await;
    let first = agent.state(w.agent).await.version;
    sqlx::query("UPDATE engagements SET stopped_at = now()")
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert!(agent.state(w.agent).await.version > first);
}

#[tokio::test]
async fn a_stop_never_waits_for_pages() {
    let w = world().await;
    let mut agent = w.connect().await;
    assert!(agent.state(w.agent).await.campaigns[0].serve);
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let (scenario, file) = scenario_with_picture(&w, &mut operator).await;
    let blocked = Blocked::new(file);

    // Another engagement gets a scenario that takes long to put together.
    let other = w.app.engagement(w.company).await;
    let addresses = format!("/api/v1/engagements/{other}/addresses");
    let body = json!({"agent": w.agent, "host": "new.example.com", "port": 8444, "https": false, "test_scenario": scenario});
    let (status, v) = operator.post(&addresses, body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let early = tokio::time::timeout(Duration::from_millis(500), agent.state(w.agent)).await;
    assert!(early.is_err(), "it is told once, with the pages: {early:?}");

    // Meanwhile the agents of others hear everything at once.
    let (second, key) = w.app.agent("Agent 2").await;
    let start = Instant::now();
    let (mut elsewhere, _) = Scripted::connect(&w.app, w.server.addr(), second, &key).await;
    elsewhere.state(second).await;

    // So does this one when something has to stop. What is not ready is not served yet.
    let (status, v) = operator.post(&w.url("/stop"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let state = agent.state(w.agent).await;
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    let serves = |state: &WantedState| -> Vec<(Uuid, bool)> {
        let campaigns = state.campaigns.iter();
        campaigns.map(|c| (c.engagement, c.serve)).collect()
    };
    let mut served = serves(&state);
    served.sort_by_key(|(id, _)| *id != w.engagement);
    assert_eq!(served, [(w.engagement, false), (other, false)]);

    drop(blocked);
    let state = agent.state(w.agent).await;
    assert!(serves(&state).contains(&(other, true)), "{state:?}");
    let campaign = state.campaigns.iter().find(|c| c.engagement == other);
    assert_eq!(campaign.unwrap().stages[0].slug, "one");
}

/// Another campaign with a large page, for an agent that connects afterwards.
async fn large_page(w: &World) {
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let (scenario, _) = scenario_with(w, &mut operator, &vec![7; 1_900_000]).await;
    let other = w.app.engagement(w.company).await;
    let addresses = format!("/api/v1/engagements/{other}/addresses");
    let body = json!({"agent": w.agent, "host": "new.example.com", "port": 8444, "https": false, "test_scenario": scenario});
    let (status, v) = operator.post(&addresses, body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
}

/// Asks for the largest page so many times. Nothing of it was read yet.
async fn ask_for_much(w: &World, agent: &mut Scripted, times: usize) {
    let state = agent.state(w.agent).await;
    assert!(state.campaigns.iter().any(|c| c.serve));
    let largest = state.blobs().max_by_key(|b| b.size).unwrap();
    assert!(largest.size > 1_900_000, "{largest:?}");
    let sha256 = vec![largest.sha256; times];
    agent.say(&AgentMessage::NeedBlobs { sha256 }).await;
}

/// On a slow line it would take minutes until the pages are gone.
#[tokio::test]
async fn a_stop_overtakes_pages_that_are_on_their_way() {
    let w = world().await;
    large_page(&w).await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let mut agent = w.connect().await;
    ask_for_much(&w, &mut agent, 60).await;
    let (status, v) = operator.post(&w.url("/stop"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let mut before = 0;
    let state = loop {
        match agent.hear().await {
            Heard::Blob(_) => before += 1,
            Heard::Message(ServerMessage::State(s)) => break agent.open_state(s, w.agent),
            other => panic!("{other:?}"),
        }
    };
    let stopped = state
        .campaigns
        .iter()
        .find(|c| c.engagement == w.engagement);
    assert!(!stopped.unwrap().serve);
    // Some were on the line already.
    assert!(before < 30, "{before}");

    // It asks again for what it still needs, so nothing comes twice.
    let asked = state.blobs().next().unwrap().sha256;
    let sha256 = vec![asked];
    agent.say(&AgentMessage::NeedBlobs { sha256 }).await;
    let Heard::Blob(data) = agent.hear().await else {
        panic!("no blob");
    };
    assert_eq!(Digest::of(&data), asked);
}

/// The server hears nothing while it sends, and whoever takes everything is not gone.
#[tokio::test]
async fn a_long_transfer_is_no_silence() {
    let mut w = world().await;
    // Before the agent connects: it answers no ping while it does not read.
    large_page(&w).await;
    let hub = Hub::new(Timing {
        ping: Duration::from_millis(100),
        silence: Duration::from_millis(1000),
        ..Timing::default()
    });
    w.app.ctx.agents = Arc::new(hub);
    w.server = w.app.listen().await;
    let mut agent = w.connect().await;
    ask_for_much(&w, &mut agent, 60).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    for n in 0..60 {
        let heard = agent.hear().await;
        assert!(matches!(heard, Heard::Blob(_)), "{n} {heard:?}");
    }
    agent.listen_for(Duration::from_millis(300)).await;
    assert!(w.app.ctx.agents.online(w.agent));
}

#[tokio::test]
async fn a_new_rule_never_waits_for_pages() {
    let w = world().await;
    let mut agent = w.connect().await;
    assert!(agent.state(w.agent).await.campaigns[0].serve);
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let (scenario, file) = scenario_with_picture(&w, &mut operator).await;
    let _blocked = Blocked::new(file);
    let other = w.app.engagement(w.company).await;
    let addresses = format!("/api/v1/engagements/{other}/addresses");
    let body = json!({"agent": w.agent, "host": "new.example.com", "port": 8444, "https": false, "test_scenario": scenario});
    let (status, v) = operator.post(&addresses, body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");

    // Until the agent hears of it, everybody gets in.
    let start = Instant::now();
    let rule = json!({"networks": ["192.0.2.0/24"]});
    let (status, v) = operator.put(&w.url("/visitors"), rule).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let state = agent.state(w.agent).await;
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    let own = state
        .campaigns
        .iter()
        .find(|c| c.engagement == w.engagement);
    let own = own.unwrap();
    assert!(own.serve && own.visitors.is_some(), "{own:?}");
}

#[tokio::test]
async fn pages_that_take_too_long_hold_up_nothing() {
    let mut w = world().await;
    let hub = Hub::new(Timing {
        pages: Duration::from_millis(300),
        look: Duration::from_millis(100),
        ..Timing::default()
    });
    w.app.ctx.agents = Arc::new(hub);
    w.server = w.app.listen().await;
    let mut operator = w.app.member(w.company, &["operator"]).await;
    let (scenario, file) = scenario_with_picture(&w, &mut operator).await;
    let _blocked = Blocked::new(file);
    let addresses = w.url("/addresses");
    let body = json!({"agent": w.agent, "host": "new.example.com", "port": 8444, "https": false, "test_scenario": scenario});
    let (status, v) = operator.post(&addresses, body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let mut agent = w.connect().await;
    let state = agent.state(w.agent).await;
    let mut served: Vec<bool> = state.campaigns.iter().map(|c| c.serve).collect();
    served.sort();
    assert_eq!(served, [false, true], "{state:?}");
}

#[tokio::test]
async fn a_removed_agent_still_delivers() {
    let w = world().await;
    let mut agent = w.connect().await;
    let one = agent.state(w.agent).await.version;
    let mut admin = w.app.admin().await;
    let url = format!("/api/v1/agents/{}", w.agent);
    let (status, v) = admin.delete_with(&url, json!({"name": "Agent 1"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let state = agent.state(w.agent).await;
    assert!(state.sites.is_empty() && state.campaigns.is_empty());
    assert!(state.version > one);
    assert_eq!(deliver(&mut agent, &[w.event(1)]).await, 1);
    assert_eq!(w.stored().await, [1]);

    // Nobody waits for it any more, whatever it says.
    agent.say(&report(one, &[w.engagement])).await;
    deliver(&mut agent, &[w.event(2)]).await;
    admin.post(&w.url("/stop"), json!({})).await;
    assert!(w.unconfirmed(&mut admin).await.is_empty());
    drop(agent);
    assert_eq!(w.connect_with_numbers().await.1, 2);
}

#[tokio::test]
async fn the_server_can_stop_with_agents_connected() {
    let w = world().await;
    let mut agent = w.connect().await;
    agent.state(w.agent).await;
    let start = Instant::now();
    w.server.stop().await;
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(agent.hear().await, Heard::End);
    assert!(!w.app.ctx.agents.online(w.agent));
}
