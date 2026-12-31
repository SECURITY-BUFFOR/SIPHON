//! The agent and its connection to the server.

#[path = "../../siphon-http/tests/common/mod.rs"]
mod common;
mod fake;

use std::net::SocketAddr;
use std::process::Command;
use std::time::{Duration, Instant};

use common::scripted::eventually;
use common::{TestApp, free_port};
use fake::{Fake, campaign};
use futures_util::FutureExt;
use http_body_util::BodyExt;
use serde_json::json;
use siphon_agent::store::{NewEvent, Store};
use siphon_agent::template::Template;
use siphon_agent::{Agent, Options, enroll};
use siphon_db::sqlx;
use siphon_http::Running;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::link::Token;
use siphon_protocol::message::{EventKind, ServerMessage};
use siphon_protocol::state::{Person, Version};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

/// Quick enough for tests.
fn options() -> Options {
    Options {
        retry: Duration::from_millis(50)..=Duration::from_millis(200),
        ..Options::default()
    }
}

struct World {
    app: TestApp,
    addr: SocketAddr,
    server: Option<Running>,
    engagement: Uuid,
}

impl World {
    /// A server with certificates of its own, as `install.sh --local` sets it up, and a running
    /// engagement.
    async fn new() -> Self {
        let port = free_port();
        let app = TestApp::with(|s| {
            s.local_tls = true;
            s.configured_url = Some(format!("https://localhost:{port}"));
        })
        .await;
        let company = app.company("Acme").await;
        let engagement = app.engagement(company).await;
        let mut w = Self {
            app,
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            server: None,
            engagement,
        };
        w.start_server().await;
        w
    }

    async fn start_server(&mut self) {
        let server = siphon_http::start(self.app.ctx.clone(), self.addr);
        self.server = Some(server.await.unwrap());
    }

    async fn stop_server(&mut self) {
        self.server.take().unwrap().stop().await;
    }

    /// Server, code and pin of the command that sets up a new agent.
    async fn command(&self, name: &str) -> [String; 3] {
        let mut admin = self.app.admin().await;
        let (_, v) = admin.post("/api/v1/agents", json!({"name": name})).await;
        let command = v["setup"]["command"].as_str().unwrap().to_string();
        let (_, arguments) = command.split_once("-- ").unwrap();
        let arguments: Vec<&str> = arguments.split_whitespace().collect();
        let [server, code, "--pin", pin] = arguments[..] else {
            panic!("{command}");
        };
        [server, code, pin.trim_matches('\'')].map(String::from)
    }

    /// Sets up an agent in a folder of its own.
    async fn enrolled(&self, name: &str) -> (TempDir, Uuid) {
        let folder = tempfile::tempdir().unwrap();
        let [server, code, pin] = self.command(name).await;
        enroll::enroll(folder.path(), &server, &code, Some(&pin), false)
            .await
            .unwrap();
        let store = Store::open(folder.path()).unwrap();
        let agent = store.identity().unwrap().unwrap().agent;
        (folder, agent)
    }

    fn online(&self, agent: Uuid) -> bool {
        self.app.ctx.agents.online(agent)
    }
}

/// A page as it was sent to the agent.
fn text_of(page: &Template) -> String {
    let body = page.fill(|_| None).collect().now_or_never();
    String::from_utf8(body.unwrap().unwrap().to_bytes().to_vec()).unwrap()
}

async fn start(folder: &TempDir) -> Agent {
    Agent::start(folder.path(), options()).await.unwrap()
}

fn event(engagement: Uuid) -> NewEvent {
    NewEvent {
        id: Uuid::new_v4(),
        engagement,
        campaign: Uuid::new_v4(),
        person: Uuid::new_v4(),
        test: false,
        kind: EventKind::Visited,
        stage: Uuid::new_v4(),
        at: chrono::Utc::now(),
        sealed: vec![1; 48],
        reaches: None,
    }
}

/// What `siphon-agent status` says would come from here.
async fn problem_of(agent: &Agent) -> String {
    let start = Instant::now();
    loop {
        if let Some(problem) = agent.status().problem {
            return problem;
        }
        assert!(start.elapsed() < Duration::from_secs(12), "no problem");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn it_enrolls_connects_and_applies_the_state() {
    let w = World::new().await;
    let (folder, id) = w.enrolled("Agent 1").await;
    let site = w
        .app
        .address(w.engagement, id, "portal.example.com", 8443)
        .await;
    let agent = start(&folder).await;
    eventually("the state is complete", async || {
        let current = agent.current();
        current.content(site).is_some()
    })
    .await;
    let current = agent.current();
    let content = current.content(site).unwrap();
    assert!(text_of(&content.stages[0].page).starts_with("<!DOCTYPE html>"));
    assert_eq!(content.people.len(), 1);
    assert!(agent.status().connected_since.is_some());

    let mut admin = w.app.admin().await;
    let shown = &admin.get("/api/v1/agents").await.1[0];
    assert_eq!(shown["online"], true, "{shown}");
    assert_eq!(shown["version"], env!("CARGO_PKG_VERSION"));

    // A stop reaches it, and the server knows.
    let url = format!("/api/v1/engagements/{}", w.engagement);
    admin.post(&format!("{url}/stop"), json!({})).await;
    eventually("stopped", async || {
        !agent.current().state.as_ref().unwrap().campaigns[0].serve
    })
    .await;
    eventually("confirmed", async || {
        admin.get(&url).await.1["unconfirmed_agents"] == json!([])
    })
    .await;

    // What happens on its pages is delivered.
    agent.add_events(&[event(w.engagement)]).unwrap();
    agent.add_events(&[event(w.engagement)]).unwrap();
    eventually("delivered", async || {
        agent.store().undelivered(10).unwrap().is_empty()
    })
    .await;
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM agent_events")
        .fetch_one(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(stored, 2);
    agent.stop().await;
    eventually("offline", async || !w.online(id)).await;
}

#[tokio::test]
async fn it_refuses_wrong_states() {
    let folder = tempfile::tempdir().unwrap();
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    let good = fake.state(5, vec![]);
    talk.state(&good, &fake.key).await;
    talk.report(|r| r.applied == Some(good.version)).await;

    let mut other = fake.state(6, vec![]);
    other.agent = Uuid::new_v4();
    for (case, state, key) in [
        ("signed", fake.state(6, vec![]), &SigningKey::generate()),
        ("another agent", other, &fake.key),
        ("older", fake.state(4, vec![]), &fake.key),
    ] {
        talk.state(&state, key).await;
        let report = talk.report(|r| !r.problems.is_empty()).await;
        assert_eq!(report.applied, Some(good.version));
        assert!(report.problems[0].contains(case), "{:?}", report.problems);
        // The next good one makes up for it; the version may stay the same.
        talk.state(&good, &fake.key).await;
        talk.report(|r| r.problems.is_empty()).await;
    }
    assert_eq!(
        agent.current().state.as_ref().unwrap().version,
        Version {
            epoch: 1,
            counter: 5
        }
    );
}

#[tokio::test]
async fn it_reads_its_state_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let token = Token::random();
    let person = Person {
        id: Uuid::new_v4(),
        token: token.hash(),
        test: false,
        values: [("name".to_string(), "Jan".to_string())].into(),
    };
    let (served, contents) = campaign(free_port(), "<p>Hello</p>", &[person]);
    let (campaign, state) = (served.1.id, fake.state(1, vec![served]));

    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    talk.state(&state, &fake.key).await;
    assert_eq!(talk.asked().await.len(), 2);
    for data in &contents {
        talk.blob(data).await;
    }
    talk.report(|r| r.sites.iter().all(|s| s.problem.is_none()))
        .await;
    let engagement = state.campaigns[0].engagement;
    let number = agent.store().add_events(&[event(engagement)]).unwrap();
    assert_eq!(number, 1);
    agent.stop().await;
    drop((talk, fake));

    let agent = start(&folder).await;
    let current = agent.current();
    assert_eq!(current.state.as_ref(), Some(&state));
    let content = current.content(campaign).unwrap();
    assert_eq!(text_of(&content.stages[0].page), "<p>Hello</p>");
    assert_eq!(content.people[&token.hash()].values["name"], "Jan");
    assert_eq!(agent.store().undelivered(10).unwrap().len(), 1);
}

#[tokio::test]
async fn it_reconnects_without_end() {
    let mut w = World::new().await;
    let (folder, id) = w.enrolled("Agent 1").await;
    let agent = start(&folder).await;
    eventually("online", async || w.online(id)).await;
    w.stop_server().await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let status = agent.status();
    assert!(status.connected_since.is_none());
    let problem = status.problem.unwrap();
    assert!(problem.contains("refuses the connection"), "{problem}");
    w.start_server().await;
    let start = Instant::now();
    eventually("online again", async || w.online(id)).await;
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(agent.status().problem, None);
}

/// Answers every request in the same way, like a proxy that knows nothing of WebSockets.
async fn answering(status: &'static str) -> String {
    answering_with(status, "no").await
}

async fn answering_with(status: &'static str, body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut tcp, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let _ = tcp.read(&mut request).await;
            let length = body.len();
            let answer = format!("HTTP/1.1 {status}\r\ncontent-length: {length}\r\n\r\n{body}");
            let _ = tcp.write_all(answer.as_bytes()).await;
        }
    });
    url
}

#[tokio::test]
async fn it_names_the_cause() {
    let w = World::new().await;
    let proxy = "The reverse proxy in front of SIPHON does not pass on WebSockets. \
                 See https://siphon.securitybuffor.com/docs/setup/https/.";
    let real = format!("https://localhost:{}", w.addr.port());
    let nobody = format!("https://localhost:{}", free_port());
    let wrong_pin = format!("sha256//{}=", "A".repeat(43));
    for (server, pin, wanted) in [
        (answering("200 OK").await, None, proxy),
        (answering("400 Bad Request").await, None, proxy),
        (answering("502 Bad Gateway").await, None, "HTTP 502"),
        (answering("404 Not Found").await, None, "no SIPHON server"),
        (
            answering("401 Unauthorized").await,
            None,
            "without a sign-in of its own",
        ),
        (
            answering("403 Forbidden").await,
            None,
            "without a sign-in of its own",
        ),
        (
            answering("500 Internal Server Error").await,
            None,
            "HTTP 500",
        ),
        (
            answering_with("400 Bad Request", r#"{"detail": "Unknown host."}"#).await,
            None,
            "SIPHON refuses the connection: Unknown host.",
        ),
        (real.clone(), None, "does not trust the certificate"),
        (real, Some(wrong_pin), "another key"),
        ("https://nobody.invalid".into(), None, "is not known"),
        (nobody, None, "refuses the connection"),
    ] {
        let (folder, _) = w.enrolled(&Uuid::new_v4().to_string()).await;
        let store = Store::open(folder.path()).unwrap();
        let mut identity = store.identity().unwrap().unwrap();
        identity.server = server.clone();
        identity.pin = pin;
        store.set_identity(&identity).unwrap();
        drop(store);
        let agent = start(&folder).await;
        let problem = problem_of(&agent).await;
        assert!(problem.contains(wanted), "{server}: {problem}");
        agent.stop().await;
    }

    // The server does not know it, or it is not the same server any more.
    let (folder, id) = w.enrolled("Gone").await;
    let own = agents_key(&folder);
    set_key(&w, id, SigningKey::generate()).await;
    let agent = start(&folder).await;
    let problem = problem_of(&agent).await;
    assert!(
        problem.contains("did not accept this agent's key"),
        "{problem}"
    );
    agent.stop().await;
    set_key(&w, id, own).await;
    let store = Store::open(folder.path()).unwrap();
    let mut identity = store.identity().unwrap().unwrap();
    identity.agent = Uuid::new_v4();
    store.set_identity(&identity).unwrap();
    drop(store);
    let agent = start(&folder).await;
    let problem = problem_of(&agent).await;
    assert!(problem.contains("does not know this agent"), "{problem}");
}

fn agents_key(folder: &TempDir) -> SigningKey {
    let store = Store::open(folder.path()).unwrap();
    store.identity().unwrap().unwrap().key
}

async fn set_key(w: &World, agent: Uuid, key: SigningKey) {
    sqlx::query("UPDATE agents SET public_key = $2 WHERE id = $1")
        .bind(agent)
        .bind(key.public().as_bytes().as_slice())
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn it_does_not_obey_another_server() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let mut fake = Fake::new(&store).await;
    drop(store);
    // Somebody else at the same address, who cannot prove to be the server.
    fake.key = SigningKey::generate();
    let agent = start(&folder).await;
    let mut talk = fake.accept_as_somebody_else().await;
    talk.state(&fake.state(1, vec![]), &fake.key).await;
    let problem = problem_of(&agent).await;
    assert!(problem.contains("not the SIPHON server"), "{problem}");
    assert!(agent.current().state.is_none());
}

#[tokio::test]
async fn plain_http_only_to_the_same_machine() {
    for good in [
        "https://siphon.example.com",
        "https://siphon.example.com:8443/",
        "http://localhost:8100",
        "http://127.0.0.1:8100",
    ] {
        let read = enroll::server_url(good).unwrap();
        assert_eq!(read, good.trim_end_matches('/'));
    }
    let read = enroll::server_url(" HTTPS://SIPHON.example.com/audits/ ").unwrap();
    assert_eq!(read, "https://siphon.example.com/audits");
    for bad in [
        "http://siphon.example.com",
        "http://192.0.2.7:8000",
        "http://localhost.example.com",
        "siphon.example.com",
        "ftp://siphon.example.com",
        "",
    ] {
        let error = enroll::server_url(bad).unwrap_err().to_string();
        assert!(error.contains("https://"), "{bad}: {error}");
    }
}

#[tokio::test]
async fn ten_thousand_people_fit() {
    let folder = tempfile::tempdir().unwrap();
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let people: Vec<Person> = (0..10_000)
        .map(|i| Person {
            id: Uuid::new_v4(),
            token: Token::random().hash(),
            test: false,
            values: [
                ("name".to_string(), format!("Person {i}")),
                ("email".to_string(), format!("person.{i}@acme.com")),
            ]
            .into(),
        })
        .collect();
    let (served, contents) = campaign(free_port(), "<p>Hello</p>", &people);
    let id = served.1.id;
    let mut state = fake.state(1, vec![served]);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;

    let start = Instant::now();
    talk.state(&state, &fake.key).await;
    // Until the content is there, the site says so.
    let report = talk_until_waiting(&mut talk).await;
    assert_eq!(report, 2);
    for data in &contents {
        talk.blob(data).await;
    }
    talk.report(|r| r.sites.iter().all(|s| s.problem.is_none()))
        .await;
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(agent.current().content(id).unwrap().people.len(), 10_000);

    // A stop is small: nothing is asked for again.
    state.version.counter = 2;
    state.campaigns[0].serve = false;
    talk.state(&state, &fake.key).await;
    let report = talk.report(|r| r.applied == Some(state.version)).await;
    assert!(report.may_serve.is_empty());
}

/// How many contents the agent asks for.
async fn talk_until_waiting(talk: &mut fake::Talk) -> usize {
    talk.asked().await.len()
}

#[tokio::test]
async fn a_stop_does_not_wait_for_new_pages() {
    let folder = tempfile::tempdir().unwrap();
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let (one, contents) = campaign(free_port(), "<p>One</p>", &[]);
    let (two, _) = campaign(free_port(), "<p>Two</p>", &[]);
    let first = one.1.engagement;
    let mut state = fake.state(1, vec![one]);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    talk.state(&state, &fake.key).await;
    talk.asked().await;
    for data in &contents {
        talk.blob(data).await;
    }
    talk.report(|r| r.may_serve == [first]).await;

    // The first is stopped, another begins, and its pages never come.
    state.version.counter = 2;
    state.campaigns[0].serve = false;
    let second = two.1.clone();
    state.sites.push(two.0);
    state.campaigns.push(two.1);
    talk.state(&state, &fake.key).await;
    assert_eq!(talk.asked().await, [second.stages[0].page.sha256]);
    let report = talk.report(|r| r.applied == Some(state.version)).await;
    assert_eq!(report.may_serve, [second.engagement]);
    let waits = report.sites.iter().find(|s| s.site == second.site).unwrap();
    assert!(waits.problem.is_some());

    // Changed pages do not take away the ones that are there.
    state.version.counter = 3;
    state.campaigns[0].serve = true;
    let old = state.campaigns[0].id;
    let (other, _) = campaign(1, "<p>One, but better</p>", &[]);
    state.campaigns[0].stages[0].page = other.1.stages[0].page;
    talk.state(&state, &fake.key).await;
    talk.asked().await;
    let content = agent.current().content(old).cloned().unwrap();
    assert_eq!(text_of(&content.stages[0].page), "<p>One</p>");

    // A connection that ends meanwhile makes it ask again.
    drop(talk);
    let mut talk = fake.accept(0).await;
    talk.state(&state, &fake.key).await;
    assert_eq!(talk.asked().await.len(), 2);
    talk.blob(b"<p>One, but better</p>").await;
    eventually("the new page", async || {
        let current = agent.current();
        let content = current.content(old).unwrap();
        text_of(&content.stages[0].page) == "<p>One, but better</p>"
    })
    .await;
}

#[tokio::test]
async fn enrolling_again_needs_a_reason() {
    let w = World::new().await;
    let (folder, first) = w.enrolled("Agent 1").await;
    let store = Store::open(folder.path()).unwrap();
    store.add_events(&[event(w.engagement)]).unwrap();
    drop(store);
    let path = folder.path();
    let [server, code, pin] = w.command("Agent 2").await;
    let refused = enroll::enroll(path, &server, &code, Some(&pin), false).await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("--again at its end"), "{refused}");
    assert!(refused.contains("sudo siphon-agent uninstall"), "{refused}");

    // Not while it runs.
    let agent = start(&folder).await;
    let refused = enroll::enroll(path, &server, &code, Some(&pin), false).await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("already"), "{refused}");
    let running = enroll::enroll(path, &server, &code, Some(&pin), true).await;
    let running = running.unwrap_err().to_string();
    assert!(running.contains("is running"), "{running}");
    eventually("delivered", async || {
        agent.store().undelivered(10).unwrap().is_empty()
    })
    .await;
    agent.stop().await;

    let store = Store::open(path).unwrap();
    store.add_events(&[event(w.engagement)]).unwrap();
    drop(store);
    enroll::enroll(path, &server, &code, Some(&pin), true)
        .await
        .unwrap();
    let agent = start(&folder).await;
    eventually("delivered", async || {
        agent.store().undelivered(10).unwrap().is_empty()
    })
    .await;
    let from: Vec<Uuid> = sqlx::query_scalar("SELECT agent_id FROM agent_events ORDER BY at")
        .fetch_all(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!((from.len(), from[0]), (2, first));
    assert_ne!(from[1], first);
    agent.stop().await;

    // Another server would throw away what belongs to this one.
    let other = World::new().await;
    let store = Store::open(path).unwrap();
    store.add_events(&[event(w.engagement)]).unwrap();
    drop(store);
    let [server, code, pin] = other.command("Agent 3").await;
    let refused = enroll::enroll(path, &server, &code, Some(&pin), true).await;
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("does not have yet"), "{refused}");
    let store = Store::open(path).unwrap();
    assert_eq!(store.undelivered(10).unwrap().len(), 1);
}

#[tokio::test]
async fn a_used_code_is_explained() {
    let w = World::new().await;
    let [server, code, pin] = w.command("Agent 1").await;
    let folders = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
    let [one, two] = folders.each_ref().map(|f| f.path());
    enroll::enroll(one, &server, &code, Some(&pin), false)
        .await
        .unwrap();
    let error = enroll::enroll(two, &server, &code, Some(&pin), false).await;
    let error = error.unwrap_err().to_string();
    assert_eq!(
        error,
        "This code is not valid any more. Get a new one in SIPHON."
    );
    let error = enroll::enroll(two, &server, &code, None, false).await;
    let error = error.unwrap_err().to_string();
    assert!(error.contains("does not trust the certificate"), "{error}");
}

#[test]
fn the_command_line_says_how_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| {
        let program = env!("CARGO_BIN_EXE_siphon-agent");
        let done = Command::new(program)
            .arg("--folder")
            .arg(folder.path())
            .args(arguments)
            .output()
            .unwrap();
        let text = [done.stdout, done.stderr].concat();
        (done.status.code(), String::from_utf8(text).unwrap())
    };
    let (code, text) = run(&["status"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("not set up"), "{text}");
    let (code, text) = run(&["run"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("not set up"), "{text}");
    let (code, text) = run(&["enroll", "http://siphon.example.com", "abcd"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("https://"), "{text}");

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let _fake = runtime.block_on(Fake::new(&store));
    let (code, text) = run(&["status"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("not running"), "{text}");
    assert_eq!(run(&["stop"]).0, Some(0));
    assert!(store.stopped_here().unwrap());
    let (_, text) = run(&["status"]);
    assert!(text.contains("siphon-agent resume"), "{text}");
    assert_eq!(run(&["resume"]).0, Some(0));
    assert!(!store.stopped_here().unwrap());
    let (code, text) = run(&["--version"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        text.trim(),
        format!("siphon-agent {}", env!("CARGO_PKG_VERSION"))
    );
}

/// Passes everything on to `to`, except the first answer: there the connection ends.
async fn losing_the_first_answer(to: SocketAddr) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut first = true;
        loop {
            let (mut near, _) = listener.accept().await.unwrap();
            let mut far = tokio::net::TcpStream::connect(to).await.unwrap();
            if std::mem::take(&mut first) {
                let mut request = vec![0; 8192];
                let mut length = 0;
                while !request[..length].ends_with(b"}") {
                    length += near.read(&mut request[length..]).await.unwrap();
                }
                far.write_all(&request[..length]).await.unwrap();
                // The server has done its part when it answers.
                assert!(far.read(&mut request).await.unwrap() > 0);
            } else {
                let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
            }
        }
    });
    url
}

#[tokio::test]
async fn a_lost_answer_does_not_use_up_the_code() {
    let app = TestApp::new().await;
    let server = app.listen().await;
    let mut admin = app.admin().await;
    let (_, new) = admin.post("/api/v1/agents", json!({"name": "A"})).await;
    let code = common::code_in(new["setup"]["command"].as_str().unwrap());
    let folder = tempfile::tempdir().unwrap();
    let proxy = losing_the_first_answer(server.addr()).await;
    let identity = enroll::enroll(folder.path(), &proxy, code, None, false)
        .await
        .unwrap();
    assert_eq!(json!(identity.agent), new["agent"]["id"]);
    let _agent = start(&folder).await;
    eventually("online", async || app.ctx.agents.online(identity.agent)).await;
    let entries: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE event = 'agent.enrolled'")
            .fetch_one(&app.ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(entries, 1);
}

#[tokio::test]
async fn a_changed_key_of_the_server_can_be_trusted() {
    let w = World::new().await;
    let (folder, id) = w.enrolled("Agent 1").await;
    let store = Store::open(folder.path()).unwrap();
    let identity = store.identity().unwrap().unwrap();
    let (server, pin) = (identity.server.as_str(), identity.pin.as_deref().unwrap());
    let old = format!("sha256//{}=", "A".repeat(43));
    enroll::trust(folder.path(), server, Some(&old)).unwrap();
    let agent = start(&folder).await;
    let problem = problem_of(&agent).await;
    assert!(
        problem.contains("run the command for an update"),
        "{problem}"
    );
    agent.stop().await;

    // It stays the same agent.
    enroll::trust(folder.path(), &format!("{server}/"), Some(pin)).unwrap();
    let agent = start(&folder).await;
    eventually("online", async || w.online(id)).await;
    agent.stop().await;

    // Without a key the machine's own authorities count.
    enroll::trust(folder.path(), server, None).unwrap();
    assert_eq!(store.identity().unwrap().unwrap().pin, None);

    for (server, pin, says) in [
        (
            "https://other.example.com",
            Some(pin),
            "agent of https://localhost",
        ),
        (server, Some("sha256//short"), "not a key"),
        (server, Some("md5//AAAA"), "not a key"),
    ] {
        let error = enroll::trust(folder.path(), server, pin).unwrap_err();
        assert!(error.to_string().contains(says), "{error}");
    }
    let empty = tempfile::tempdir().unwrap();
    let error = enroll::trust(empty.path(), server, Some(pin)).unwrap_err();
    assert!(error.to_string().contains("not set up"), "{error}");
}

/// The ids of the events it sends next.
async fn sent(talk: &mut fake::Talk) -> Vec<Uuid> {
    loop {
        if let siphon_protocol::message::AgentMessage::Events { events } = talk.hear().await {
            return events.iter().map(|e| e.id).collect();
        }
    }
}

#[tokio::test]
async fn results_leave_the_agent_when_the_server_has_them() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let fake = Fake::new(&store).await;
    let new = [(); 3].map(|()| event(Uuid::new_v4()));
    for e in &new {
        store.add_events(std::slice::from_ref(e)).unwrap();
    }
    let ids = new.map(|e| e.id);
    drop(store);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    assert_eq!(sent(&mut talk).await, ids);

    // The connection ends before the answer: nobody knows whether they arrived.
    drop(talk);
    let mut talk = fake.accept(3).await;
    assert_eq!(sent(&mut talk).await, ids, "sent again");
    assert_eq!(agent.store().held().unwrap(), 3);
    talk.say(&ServerMessage::Received { up_to: 3 }).await;
    eventually("deleted", async || agent.store().held().unwrap() == 0).await;
}

/// The agent's database, as another program sees it.
fn database(folder: &TempDir) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(folder.path().join("agent.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db
}

fn stored_events(folder: &TempDir) -> i64 {
    let count = "SELECT count(*) FROM events";
    database(folder).query_row(count, [], |r| r.get(0)).unwrap()
}

/// An agent that knows one campaign, and its conversation with the server.
async fn talking(folder: &TempDir, options: Options, page: &str) -> (Agent, Fake, fake::Talk) {
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let (served, contents) = campaign(free_port(), page, &[]);
    let state = fake.state(1, vec![served]);
    let agent = Agent::start(folder.path(), options).await.unwrap();
    let mut talk = fake.accept(0).await;
    talk.state(&state, &fake.key).await;
    assert_eq!(talk.asked().await.len(), 2);
    talk.blob(&contents[1]).await;
    (agent, fake, talk)
}

/// Whatever takes its time on the way is on its way.
#[tokio::test]
async fn a_slow_line_is_no_silence() {
    let folder = tempfile::tempdir().unwrap();
    let options = Options {
        silence: Duration::from_millis(500),
        ..options()
    };
    let page = "<p>Hello</p>".repeat(20_000);
    let (agent, _fake, mut talk) = talking(&folder, options, &page).await;
    let pause = Duration::from_millis(100);
    talk.slow_blob(page.as_bytes(), 15, pause).await;
    talk.report(|r| r.sites.iter().all(|s| s.problem.is_none()))
        .await;

    // Nothing at all is one.
    let problem = problem_of(&agent).await;
    assert!(problem.contains("was cut after"), "{problem}");
}

#[tokio::test]
async fn results_that_cannot_be_deleted_yet_are_sent_only_once() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let fake = Fake::new(&store).await;
    let [first, second] = [(); 2].map(|()| event(Uuid::new_v4()));
    store.add_events(std::slice::from_ref(&first)).unwrap();
    drop(store);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    assert_eq!(sent(&mut talk).await, [first.id]);
    let db = database(&folder);
    db.execute_batch(
        "CREATE TRIGGER full BEFORE DELETE ON events \
         BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END",
    )
    .unwrap();
    talk.say(&ServerMessage::Received { up_to: 1 }).await;
    let report = talk.report(|r| !r.problems.is_empty()).await;
    assert!(report.problems[0].contains("full"), "{:?}", report.problems);
    assert_eq!(report.held, 0, "the server has it");

    // The conversation goes on.
    agent.add_events(std::slice::from_ref(&second)).unwrap();
    assert_eq!(sent(&mut talk).await, [second.id]);
    talk.say(&ServerMessage::Received { up_to: 2 }).await;
    drop(talk);
    let mut talk = fake.accept(2).await;
    assert_eq!(stored_events(&folder), 2);
    db.execute_batch("DROP TRIGGER full").unwrap();
    talk.report(|r| r.problems.is_empty()).await;
    assert_eq!(stored_events(&folder), 0);
}

/// Such as one of a newer program that was here before.
#[tokio::test]
async fn a_result_that_cannot_be_read_holds_up_no_other() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let fake = Fake::new(&store).await;
    let new = [(); 3].map(|()| event(Uuid::new_v4()));
    store.add_events(&new).unwrap();
    drop(store);
    let change = "UPDATE events SET event = replace(event, 'visited', 'dreamt') WHERE number = 2";
    let write = |sql: &str| assert_eq!(database(&folder).execute(sql, []).unwrap(), 1);
    write(change);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    assert_eq!(sent(&mut talk).await, [new[0].id, new[2].id]);
    talk.say(&ServerMessage::Received { up_to: 3 }).await;
    let report = talk.report(|r| !r.problems.is_empty()).await;
    let says = "1 result cannot be read by this version of siphon-agent. Update it.";
    assert_eq!(report.problems, [says]);
    eventually("the others are deleted", async || {
        stored_events(&folder) == 1
    })
    .await;
    assert_eq!(agent.store().held().unwrap(), 1);
    agent.stop().await;

    // It is still there for a program that can.
    write("UPDATE events SET event = replace(event, 'dreamt', 'visited')");
    let _agent = start(&folder).await;
    let mut talk = fake.accept(3).await;
    assert_eq!(sent(&mut talk).await, [new[1].id]);
}

#[tokio::test]
async fn a_server_that_ends_every_conversation_is_asked_less_and_less() {
    let folder = tempfile::tempdir().unwrap();
    let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
    let options = Options {
        retry: Duration::from_millis(50)..=Duration::from_secs(2),
        ..Options::default()
    };
    let _agent = Agent::start(folder.path(), options).await.unwrap();
    let mut times = 0;
    let all = async {
        loop {
            drop(fake.accept(0).await);
            times += 1;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), all).await;
    assert!((3..12).contains(&times), "{times} times");
}

/// All in one thread, as on a machine with one processor.
#[tokio::test]
async fn connecting_holds_up_nothing_else() {
    let folder = tempfile::tempdir().unwrap();
    let (agent, fake, talk) = talking(&folder, options(), "<p>Hello</p>").await;
    eventually("the list is stored", async || {
        agent.current().missing().len() == 1
    })
    .await;
    let other = database(&folder);
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    // Somebody's visit waits for the disk, and has the agent's database for itself.
    let agent = std::sync::Arc::new(agent);
    let visited = agent.clone();
    let visit = tokio::task::spawn_blocking(move || visited.add_events(&[event(Uuid::new_v4())]));
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(talk);
    let back = tokio::spawn(async move { fake.accept(0).await });
    let mut longest = Duration::ZERO;
    for _ in 0..50 {
        let start = Instant::now();
        tokio::time::sleep(Duration::from_millis(20)).await;
        longest = longest.max(start.elapsed());
    }
    other.execute_batch("ROLLBACK").unwrap();
    assert!(longest < Duration::from_millis(500), "{longest:?}");
    visit.await.unwrap().unwrap();
    back.await.unwrap();
}

#[tokio::test]
async fn the_address_of_the_server_can_have_capital_letters() {
    let w = World::new().await;
    let folder = tempfile::tempdir().unwrap();
    let [server, code, pin] = w.command("Agent 1").await;
    let typed = server.replace("https://localhost", "HTTPS://Localhost");
    enroll::enroll(folder.path(), &typed, &code, Some(&pin), false)
        .await
        .unwrap();
    let store = Store::open(folder.path()).unwrap();
    let mut identity = store.identity().unwrap().unwrap();
    assert_eq!(identity.server, server);
    // As older versions kept it.
    identity.server = typed.clone();
    store.set_identity(&identity).unwrap();
    let agent = start(&folder).await;
    eventually("online", async || w.online(identity.agent)).await;
    agent.stop().await;
    for server in [server, typed] {
        enroll::trust(folder.path(), &server, Some(&pin)).unwrap();
    }
}

/// What is still done after a connection does not count for how long it lasted.
#[tokio::test]
async fn work_that_is_left_does_not_make_a_connection_longer() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path()).unwrap();
    let fake = Fake::new(&store).await;
    store.add_events(&[event(Uuid::new_v4())]).unwrap();
    drop(store);
    let agent = start(&folder).await;
    let mut talk = fake.accept(0).await;
    assert_eq!(sent(&mut talk).await.len(), 1);
    let other = database(&folder);
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    talk.say(&ServerMessage::Received { up_to: 1 }).await;
    drop(talk);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    other.execute_batch("ROLLBACK").unwrap();
    let problem = problem_of(&agent).await;
    assert!(problem.contains("was cut after 0 seconds"), "{problem}");
    assert_eq!(stored_events(&folder), 0);
}
