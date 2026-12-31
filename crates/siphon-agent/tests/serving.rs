//! What people see on the pages, and what becomes of their answers.

#[path = "../../siphon-http/tests/common/mod.rs"]
mod common;
mod fake;

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use common::scripted::eventually;
use common::{TestApp, free_port};
use fake::{Fake, Talk, campaign, field};
use reqwest::{Client, Method, StatusCode, redirect};
use serde_json::json;
use siphon_agent::store::Store;
use siphon_agent::{Agent, Options, enroll};
use siphon_core::reach::{self, Problem};
use siphon_protocol::link::{Attached, Token};
use siphon_protocol::message::{AgentMessage, Details, Event, EventKind, Report, ServerMessage};
use siphon_protocol::rules::{ANSWERS_MAX, About, Handling, Known, REPEATS_MAX, Rule, Test, Then};
use siphon_protocol::seal::{self, PrivateKey};
use siphon_protocol::state::{Blob, Campaign, Neutral, Person, Stage, Tls, WantedState};
use siphon_protocol::visitors::Ranges;
use tempfile::TempDir;
use uuid::Uuid;

const HOST: &str = "portal.example.com";

fn options() -> Options {
    Options {
        retry: Duration::from_millis(50)..=Duration::from_millis(200),
        header_time: Duration::from_millis(400),
        ..Options::default()
    }
}

fn here(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Finds [`HOST`] on this machine and does not follow by itself.
fn browser(port: u16) -> Client {
    Client::builder()
        .resolve(HOST, here(port))
        .redirect(redirect::Policy::none())
        .no_proxy()
        .build()
        .unwrap()
}

fn person(token: &Token, test: bool) -> Person {
    Person {
        id: Uuid::new_v4(),
        token: token.hash(),
        test,
        values: Default::default(),
    }
}

/// An agent of a scripted server, serving a questionnaire, a login page and an end page.
struct World {
    folder: TempDir,
    fake: Fake,
    agent: Option<Agent>,
    talk: Option<Talk>,
    state: WantedState,
    contents: HashMap<Vec<u8>, Vec<u8>>,
    key: PrivateKey,
    port: u16,
    token: Token,
    tester: Token,
    options: Options,
}

impl World {
    async fn new() -> Self {
        Self::with(&[]).await
    }

    /// With more people than the usual two.
    async fn with(more: &[Token]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new(&Store::open(folder.path()).unwrap()).await;
        let (token, tester, port) = (Token::random(), Token::random(), free_port());
        let mut people = vec![person(&token, false), person(&tester, true)];
        people.extend(more.iter().map(|t| person(t, false)));
        let mut w = Self {
            state: fake.state(1, vec![]),
            folder,
            fake,
            agent: None,
            talk: None,
            contents: HashMap::new(),
            key: seal::generate().0,
            port,
            token,
            tester,
            options: options(),
        };
        w.add_campaign(HOST, port, &people);
        w.start().await;
        w.apply().await;
        w
    }

    /// Adds a campaign with three stages; the first one can be opened with its key.
    fn add_campaign(&mut self, host: &str, port: u16, people: &[Person]) {
        let ((mut site, mut c), contents) = campaign(port, "<h1>Questions</h1>", people);
        site.host = host.into();
        let (key, public) = seal::generate();
        c.public_key = public;
        if self.state.campaigns.is_empty() {
            self.key = key;
        }
        let mut contents = contents.to_vec();
        for (slug, page) in [("login", "<h1>Login</h1>"), ("end", "<h1>End</h1>")] {
            c.stages.push(Stage {
                id: Uuid::new_v4(),
                slug: slug.into(),
                page: Blob::of(page.as_bytes()),
                again: None,
                fields: vec![
                    field("user", Handling::Username),
                    field("password", Handling::Password),
                ],
                rules: vec![],
            });
            contents.push(page.into());
        }
        for data in contents {
            let digest = Blob::of(&data).sha256;
            self.contents.insert(digest.as_bytes().to_vec(), data);
        }
        self.state.sites.push(site);
        self.state.campaigns.push(c);
    }

    /// From now on people may open the pages only from these networks.
    fn only_from(&mut self, networks: &[&str]) -> Blob {
        let networks = networks.iter().map(|n| n.parse().unwrap());
        let list = self.content(Ranges::new(networks).to_bytes());
        self.campaign().visitors = Some(list);
        list
    }

    /// Content that the agent can ask for.
    fn content(&mut self, data: impl AsRef<[u8]>) -> Blob {
        let data = data.as_ref();
        let blob = Blob::of(data);
        let key = blob.sha256.as_bytes().to_vec();
        self.contents.insert(key, data.into());
        blob
    }

    async fn start(&mut self) {
        let options = self.options.clone();
        self.agent = Some(Agent::start(self.folder.path(), options).await.unwrap());
        self.talk = Some(self.fake.accept(0).await);
    }

    async fn restart(&mut self) {
        self.agent.take().unwrap().stop().await;
        self.start_again().await;
    }

    /// Returns when the ports of the state from before are open.
    async fn start_again(&mut self) {
        self.start().await;
        let (agent, wanted) = (self.agent.as_ref().unwrap(), self.ports());
        eventually("the ports are open", async || {
            let ports = agent.status().report.ports;
            ports.iter().map(|p| p.port).eq(wanted.iter().copied())
                && ports.iter().all(|p| p.problem.is_none())
        })
        .await;
    }

    /// Sends the state as it is now and everything that is asked for.
    async fn apply(&mut self) -> Report {
        self.apply_until(|r| {
            r.sites.iter().all(|s| s.problem.is_none())
                && r.ports.iter().all(|p| p.problem.is_none())
        })
        .await
    }

    async fn apply_until(&mut self, fits: impl Fn(&Report) -> bool) -> Report {
        self.send_state().await;
        self.answer_until(fits).await
    }

    /// Sends everything that is asked for until a report about this state fits.
    async fn answer_until(&mut self, fits: impl Fn(&Report) -> bool) -> Report {
        let ports = self.ports();
        let talk = self.talk.as_mut().unwrap();
        loop {
            match talk.hear().await {
                AgentMessage::NeedBlobs { sha256 } => {
                    for digest in sha256 {
                        talk.blob(&self.contents[digest.as_bytes().as_slice()])
                            .await;
                    }
                }
                AgentMessage::Report(r)
                    if r.applied == Some(self.state.version)
                        && r.ports.iter().map(|p| p.port).eq(ports.iter().copied())
                        && fits(&r) =>
                {
                    return r;
                }
                _ => {}
            }
        }
    }

    fn ports(&self) -> BTreeSet<u16> {
        self.state.sites.iter().map(|s| s.port).collect()
    }

    fn campaign(&mut self) -> &mut Campaign {
        &mut self.state.campaigns[0]
    }

    fn url(&self, token: &Token, slug: &str) -> String {
        format!("http://{HOST}:{}/{token}{slug}", self.port)
    }

    async fn get(&self, token: &Token, slug: &str) -> (StatusCode, String) {
        let answer = browser(self.port).get(self.url(token, slug));
        outcome(answer.send().await.unwrap()).await
    }

    async fn send(
        &self,
        token: &Token,
        slug: &str,
        fields: &[(&str, &str)],
    ) -> (StatusCode, String) {
        let form = browser(self.port).post(self.url(token, slug)).form(fields);
        outcome(form.send().await.unwrap()).await
    }

    /// Everything that people did, oldest first, with what only the engagement's key shows.
    fn events(&self) -> Vec<(Event, Details)> {
        let events = self.agent.as_ref().unwrap().store().undelivered(1000);
        let open = |e: Event| {
            let text = seal::open(&self.key, e.id.as_bytes(), &e.sealed).unwrap();
            let details = serde_json::from_slice(&text).unwrap();
            (e, details)
        };
        events.unwrap().into_iter().map(open).collect()
    }

    /// Lets the agent's database refuse something, as a full disk does.
    fn refuse(&self, what: &str) -> rusqlite::Connection {
        let db = rusqlite::Connection::open(self.folder.path().join("agent.db")).unwrap();
        db.busy_timeout(Duration::from_secs(5)).unwrap();
        db.execute_batch(&format!(
            "CREATE TRIGGER full BEFORE {what} \
             BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END"
        ))
        .unwrap();
        db
    }

    /// Sends the state as it is now, as a new one.
    async fn send_state(&mut self) {
        self.state.version.counter += 1;
        let talk = self.talk.as_mut().unwrap();
        talk.state(&self.state, &self.fake.key).await;
    }

    fn command(&self, what: &str) {
        let done = Command::new(env!("CARGO_BIN_EXE_siphon-agent"))
            .args(["--folder", self.folder.path().to_str().unwrap(), what])
            .stdout(Stdio::null())
            .status();
        assert!(done.unwrap().success());
    }
}

/// The status, and where it leads or what the page says, without the script at its end.
async fn outcome(answer: reqwest::Response) -> (StatusCode, String) {
    let status = answer.status();
    let headers = answer.headers();
    let to = headers.get("location").or(headers.get("refresh")).cloned();
    let text = answer.text().await.unwrap();
    match to {
        Some(to) => (status, to.to_str().unwrap().to_string()),
        None => match text.rsplit_once("<script>") {
            Some((page, script)) if script.contains("activity.txt") => (status, page.into()),
            _ => (status, text),
        },
    }
}

/// One request, byte for byte, and the answer without its date.
fn raw(port: u16, method: &str, path: &str, host: &str) -> String {
    let mut tcp = TcpStream::connect(here(port)).unwrap();
    let request = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    tcp.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    tcp.read_to_string(&mut answer).unwrap();
    let lines = answer.split("\r\n");
    lines
        .filter(|l| !l.to_lowercase().starts_with("date:"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

/// A real server and a folder of an agent that is set up there, with one address on it.
struct Real {
    app: TestApp,
    _server: siphon_http::Running,
    folder: TempDir,
    company: Uuid,
    engagement: Uuid,
    port: u16,
    operator: common::Client,
    /// Of the address.
    address: String,
}

impl Real {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let company = app.company("Acme").await;
        let engagement = app.engagement(company).await;
        let mut admin = app.admin().await;
        let server = app.listen().await;
        let url = format!("http://127.0.0.1:{}", server.addr().port());
        let (_, new) = admin.post("/api/v1/agents", json!({"name": "A"})).await;
        let code = common::code_in(new["setup"]["command"].as_str().unwrap());
        let folder = tempfile::tempdir().unwrap();
        enroll::enroll(folder.path(), &url, code, None, false)
            .await
            .unwrap();
        let port = free_port();
        let mut operator = app.member(company, &["operator"]).await;
        let addresses = format!("/api/v1/engagements/{engagement}/addresses");
        let agent = &new["agent"]["id"];
        let body = json!({"agent": agent, "host": HOST, "port": port, "https": false});
        let (status, address) = operator.post(&addresses, body).await;
        assert_eq!(status, 201, "{address}");
        Self {
            address: format!("{addresses}/{}", address["id"].as_str().unwrap()),
            app,
            _server: server,
            folder,
            company,
            engagement,
            port,
            operator,
        }
    }

    async fn link(&mut self) -> String {
        let (_, test) = self.operator.get(&format!("{}/test", self.address)).await;
        test["link"].as_str().unwrap().to_string()
    }

    /// What was sent with the one form that arrived.
    async fn submitted(&self) -> Details {
        let pool = &self.app.ctx.db.pool;
        let (id, sealed): (Uuid, Vec<u8>) = siphon_db::sqlx::query_as(
            "SELECT id, sealed FROM agent_events WHERE kind = 'submitted'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        let key = siphon_db::engagements::private_key(pool, self.engagement).await;
        let key = key.unwrap().unwrap();
        let key = PrivateKey::from_bytes(&self.app.ctx.cipher.dec_bytes(&key).unwrap()).unwrap();
        let text = seal::open(&key, id.as_bytes(), &sealed).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_test_link_works_from_start_to_end() {
    let mut real = Real::new().await;
    let port = real.port;
    let link = real.link().await;
    let link = link.as_str();
    let test = format!("{}/test", real.address);
    let start = link.strip_suffix("/test").unwrap();

    let _agent = Agent::start(real.folder.path(), options()).await.unwrap();
    let browser = browser(port);
    eventually("the page is there", async || {
        let answer = browser.get(start).send().await;
        answer.is_ok_and(|a| a.status() == StatusCode::SEE_OTHER)
    })
    .await;
    let open = async |url: &str| outcome(browser.get(url).send().await.unwrap()).await;
    let path = |url: &str| url[url.rfind(&format!(":{port}")).unwrap() + 6..].to_string();
    assert_eq!(open(start).await.1, path(link));
    let (status, page) = open(link).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("Nothing typed here is kept."), "{page}");
    let form = browser.post(link).form(&[("answer", "Rumpelstiltskin")]);
    let (status, to) = outcome(form.send().await.unwrap()).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(to, path(&format!("{start}/done")));
    let (_, page) = open(&format!("{start}/done")).await;
    assert!(page.contains("It works"), "{page}");

    eventually("the server has it", async || {
        real.operator.get(&test).await.1["events"]
            .as_array()
            .unwrap()
            .len()
            == 4
    })
    .await;
    let (_, shown) = real.operator.get(&test).await;
    let list = shown["events"].as_array().unwrap();
    let said: Vec<[&str; 2]> = list
        .iter()
        .rev()
        .map(|e| [e["kind"].as_str().unwrap(), e["stage"].as_str().unwrap()])
        .collect();
    assert_eq!(
        said,
        [
            ["visited", "test"],
            ["submitted", "test"],
            ["finished", "done"],
            ["visited", "done"]
        ]
    );

    // Of a test the names of the filled fields are kept, and nothing else.
    let details = real.submitted().await;
    assert_eq!(details.fields, [("answer".to_string(), None)]);
    assert_eq!(details.ip, "127.0.0.1");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_sees_whether_an_address_leads_to_its_agent() {
    let mut real = Real::new().await;
    let url = real.address.clone();
    let (status, v) = real
        .operator
        .patch(&url, json!({"host": "localhost"}))
        .await;
    assert_eq!(status, 200, "{v}");
    let id = url[url.len() - 36..].parse().unwrap();
    let address = real.app.web_address(real.engagement, id).await;
    assert!(matches!(
        reach::opens(&address, None).await,
        Err(Problem::Unreachable(_))
    ));

    let agent = Agent::start(real.folder.path(), options()).await.unwrap();
    eventually("it leads there", async || {
        reach::opens(&address, None).await.is_ok()
    })
    .await;
    // Another agent, or this one with an older state, does not know the link.
    let mut other = address.clone();
    other.test_token = Token::random();
    assert_eq!(reach::opens(&other, None).await, Err(Problem::Elsewhere));

    // Also after somebody went through the test page.
    let link = real.link().await;
    let form = browser(real.port).post(&link).form(&[("answer", "x")]);
    assert_eq!(form.send().await.unwrap().status(), StatusCode::SEE_OTHER);
    assert_eq!(reach::opens(&address, None).await, Ok(()));

    // Looking is no visit.
    let test = format!("{url}/test");
    eventually("the form arrived", async || {
        let (_, v) = real.operator.get(&test).await;
        !v["events"].as_array().unwrap().is_empty()
    })
    .await;
    let (_, v) = real.operator.get(&test).await;
    let kinds = v["events"].as_array().unwrap().iter().map(|e| &e["kind"]);
    assert_eq!(kinds.collect::<Vec<_>>(), ["finished", "submitted"], "{v}");
    drop(agent);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_scenario_from_server_to_agent() {
    let mut real = Real::new().await;
    let scenarios = format!("/api/v1/companies/{}/scenarios", real.company);
    let body = json!({"name": "Codes", "from": "empty"});
    let (_, s) = real.operator.post(&scenarios, body).await;
    let scenario = format!("/api/v1/scenarios/{}", s["id"].as_str().unwrap());
    let code = "<h1>Hello {{first_name}}</h1><form action=/login><p data-message></p>\
        <label>Code <input name=code autocomplete=one-time-code></label>\
        <label>Desk <input name=desk></label><button>Go</button></form>";
    let import = format!("{scenario}/import");
    let page = json!({"name": "Code", "html": code});
    let (status, page) = real.operator.post(&import, page).await;
    assert_eq!(status, 201, "{page}");
    assert_eq!(page["fields"][0]["handling"], "one_time_code");
    let end = json!({"name": "End", "html": "<h1>Thank you</h1>"});
    real.operator.post(&import, end).await;
    let page = format!("{scenario}/stages/{}", page["id"].as_str().unwrap());
    let rules = json!([{"field": "code", "test": {"is": "empty"},
        "then": {"do": "ask_again", "message": "The code is missing."}}]);
    let body = json!({"version": 1, "rules": rules});
    let (status, v) = real.operator.patch(&page, body).await;
    assert_eq!(status, 200, "{v}");
    let (_, v) = real
        .operator
        .patch(&real.address, json!({"test_scenario": s["id"]}))
        .await;
    assert_eq!(v["test_scenario"]["name"], "Codes", "{v}");

    let link = real.link().await;
    assert!(link.ends_with("/code"), "{link}");
    let _agent = Agent::start(real.folder.path(), options()).await.unwrap();
    let browser = browser(real.port);
    let open = async || {
        let answer = browser.get(&link).send().await;
        match answer {
            Ok(answer) => outcome(answer).await.1,
            Err(_) => String::new(),
        }
    };
    eventually("the page is there", async || {
        open().await.contains("Hello Anna")
    })
    .await;
    let send = async |code: &str| {
        let form = [("code", code), ("desk", "4")];
        outcome(browser.post(&link).form(&form).send().await.unwrap()).await
    };

    // A page that is saved is there at once: without waiting for the next look around.
    let new = code.replace("Hello", "Good morning,");
    let body = json!({"version": 2, "html": new});
    let (status, v) = real.operator.patch(&page, body).await;
    assert_eq!(status, 200, "{v}");
    let saved = Instant::now();
    eventually("the new page is there", async || {
        open().await.contains("Good morning, Anna")
    })
    .await;
    assert!(saved.elapsed() < Duration::from_secs(5));

    let (status, to) = send("Rumpelstiltskin").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(to.ends_with("/end"), "{to}");
    eventually("the server has it", async || {
        let test = format!("{}/test", real.address);
        let (_, test) = real.operator.get(&test).await;
        let events = test["events"].as_array().unwrap();
        events.iter().any(|e| e["kind"] == "submitted")
    })
    .await;
    let fields = real.submitted().await.fields;
    assert_eq!(
        fields,
        [("code".to_string(), None), ("desk".to_string(), None)]
    );
    let (status, again) = send(" ").await;
    assert_eq!(status, StatusCode::OK);
    assert!(again.contains("The code is missing."), "{again}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_typed_is_sealed_at_once() {
    let mut w = World::new().await;
    let word = "Rumpelstiltskin";
    let code = field("code", Handling::OneTimeCode);
    w.campaign().stages[0].fields.push(code);
    w.apply().await;
    w.agent.take().unwrap().stop().await;
    let program = Command::new(env!("CARGO_BIN_EXE_siphon-agent"))
        .args(["--folder", w.folder.path().to_str().unwrap(), "run"])
        .env("RUST_LOG", "trace")
        .stderr(Stdio::piped())
        .spawn();
    let mut program = program.unwrap();
    let mut log = program.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut text = Vec::new();
        log.read_to_end(&mut text).unwrap();
        text
    });
    let _talk = w.fake.accept(0).await;
    eventually("it runs", async || TcpStream::connect(here(w.port)).is_ok()).await;
    let fields = [
        ("answer", word),
        ("code", "Rapunzel 493817"),
        ("other", "not defined Rapunzel"),
    ];
    let request = browser(w.port)
        .post(w.url(&w.token, "/start"))
        .header("user-agent", "Browser 7")
        .form(&fields);
    let (status, to) = outcome(request.send().await.unwrap()).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(to, format!("/{}/login", w.token));

    let mut files = Vec::new();
    for entry in std::fs::read_dir(w.folder.path()).unwrap() {
        files.extend(std::fs::read(entry.unwrap().path()).unwrap());
    }
    program.kill().unwrap();
    program.wait().unwrap();
    let log = log.join().unwrap();
    let says = |what: &str| log.windows(what.len()).any(|w| w == what.as_bytes());
    assert!(says("DEBUG"), "the log says more than usual");
    for (place, text) in [("files", &files), ("log", &log)] {
        for secret in [word, "Rapunzel", &w.token.to_string()] {
            let found = text.windows(secret.len()).any(|w| w == secret.as_bytes());
            assert!(!found, "{secret} is in the {place}");
        }
    }

    w.start().await;
    let (event, details) = w.events().pop().unwrap();
    assert_eq!((event.kind, event.test), (EventKind::Submitted, false));
    assert_eq!(event.stage, w.campaign().stages[0].id);
    let expected = json!({
        "ip": "127.0.0.1",
        "user_agent": "Browser 7",
        "fields": [["answer", word], ["code", null]],
    });
    assert_eq!(serde_json::to_value(&details).unwrap(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn later_stages_lead_back() {
    let mut w = World::new().await;
    let (token, other) = (
        Token::parse(&w.token.to_string()).unwrap(),
        StatusCode::SEE_OTHER,
    );
    let at = |slug: &str| format!("/{token}/{slug}");
    assert_eq!(w.get(&token, "").await, (other, at("start")));
    assert_eq!(w.get(&token, "/").await, (other, at("start")));
    assert_eq!(w.get(&token, "/end").await, (other, at("start")));
    assert_eq!(w.get(&token, "/no-such-page").await, (other, at("start")));
    assert!(w.events().is_empty(), "nothing was shown yet");
    let (status, page) = w.get(&token, "/start?utm_source=mail").await;
    assert_eq!(
        (status, page.as_str()),
        (StatusCode::OK, "<h1>Questions</h1>")
    );
    let sent = w.send(&token, "/start", &[("answer", "yes")]).await;
    assert_eq!(sent, (other, at("login")));

    // This survives a restart, and the way back is open.
    w.restart().await;
    assert_eq!(w.get(&token, "").await, (other, at("login")));
    assert_eq!(w.get(&token, "/end").await, (other, at("login")));
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
    assert_eq!(w.get(&token, "").await, (other, at("login")));
    let fields = [("user", "jan"), ("password", "secret")];
    assert_eq!(w.send(&token, "/login", &fields).await, (other, at("end")));
    // After the last page there is nothing more.
    assert_eq!(w.send(&token, "/end", &[]).await, (other, at("end")));

    // Another person begins at the beginning.
    let tester = Token::parse(&w.tester.to_string()).unwrap();
    let start = format!("/{tester}/start");
    assert_eq!(w.get(&tester, "").await, (other, start));
    // What somebody sends too early is kept all the same.
    let sent = w.send(&tester, "/login", &fields).await;
    assert_eq!(sent, (other, format!("/{tester}/end")));
    let (event, details) = w.events().pop().unwrap();
    assert!(event.test);
    let names: Vec<&str> = details.fields.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["user", "password"]);
    assert!(details.fields.iter().all(|f| f.1.is_none()));
}

fn rule(field: &str, test: Test, then: Then) -> Rule {
    let about = About::Field {
        field: field.into(),
    };
    Rule { about, test, then }
}

#[tokio::test(flavor = "multi_thread")]
async fn values_are_kept_as_the_field_says() {
    let mut w = World::new().await;
    w.campaign().stages[0].fields = vec![
        field("keep", Handling::Keep),
        field("only", Handling::RecordOnly),
        field("user", Handling::Username),
        field("password", Handling::Password),
        field("code", Handling::OneTimeCode),
    ];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let all = ["code", "password", "user", "only", "keep", "other"].map(|n| (n, "typed"));
    w.send(&token, "/start", &all).await;
    let kept = |w: &World| {
        let fields = w.events().pop().unwrap().1.fields;
        serde_json::to_value(fields).unwrap()
    };
    let typed = json!([
        ["code", null],
        ["password", "typed"],
        ["user", "typed"],
        ["only", null],
        ["keep", "typed"]
    ]);
    assert_eq!(kept(&w), typed);
    // Nothing was given: that is an answer to a question, but not to whether there was a code.
    let nothing = ["code", "password", "user", "only", "keep"].map(|n| (n, " "));
    w.send(&token, "/start", &nothing).await;
    assert_eq!(
        kept(&w),
        json!([["password", " "], ["user", " "], ["keep", " "]])
    );
}

/// Somebody can have no JavaScript, and the script of a page can be a broken one.
#[tokio::test(flavor = "multi_thread")]
async fn a_password_that_nobody_wants_never_leaves_the_agent() {
    let mut w = World::new().await;
    let stage = &mut w.campaign().stages[0];
    stage.fields = vec![
        field("user", Handling::Username),
        field("password", Handling::MaskedPassword),
    ];
    let message = "Enter your password.".to_string();
    stage.rules = vec![rule("password", Test::Empty, Then::AskAgain { message })];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    for (typed, kept) in [
        ("Summer2024!", "S***!***11"),
        ("S***!***11", "S***!***11"),
        ("abc", "******3"),
        ("", ""),
    ] {
        let all = [("user", "jan"), ("password", typed)];
        let (status, _) = w.send(&token, "/start", &all).await;
        let expected = match typed {
            "" => StatusCode::OK,
            _ => StatusCode::SEE_OTHER,
        };
        assert_eq!(status, expected, "“{typed}”");
        let events = w.events();
        let sent = events
            .iter()
            .rev()
            .find(|(e, _)| e.kind == EventKind::Submitted);
        let fields = &sent.unwrap().1.fields;
        assert_eq!(json!(fields), json!([["user", "jan"], ["password", kept]]));
    }
}

/// Whoever writes a form of their own can repeat a field as often as they like.
#[tokio::test(flavor = "multi_thread")]
async fn a_form_is_kept_only_as_far_as_a_page_can_ask() {
    let mut w = World::new().await;
    w.campaign().stages[0].fields = vec![
        field("keep", Handling::Keep),
        field("password", Handling::Password),
    ];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let mut all = vec![("password", "x"); 1500];
    all.extend([("other", "x"); 1500]);
    all.extend([("keep", "x"); 3000]);
    w.send(&token, "/start", &all).await;
    let kept = w.events().pop().unwrap().1.fields;
    let of = |name: &str| kept.iter().filter(|(n, _)| n == name).count();
    assert_eq!((of("password"), of("other")), (REPEATS_MAX, 0));
    assert_eq!(kept.len(), ANSWERS_MAX);
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_decide_where_people_go() {
    let mut w = World::new().await;
    let c = w.campaign();
    let [start, _, end] = [0, 1, 2].map(|i| c.stages[i].id);
    let is = |value: &str| Test::Equals(value.into());
    c.stages[0].rules = vec![
        rule("answer", is("skip"), Then::GoTo { stage: end }),
        rule("answer", is("enough"), Then::Finish),
    ];
    c.stages[1].rules = vec![rule("user", is("back"), Then::GoTo { stage: start })];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let at = |slug: &str| (StatusCode::SEE_OTHER, format!("/{token}/{slug}"));
    for (answer, slug) in [("skip", "end"), ("enough", "end"), ("no", "login")] {
        let sent = w.send(&token, "/start", &[("answer", answer)]).await;
        assert_eq!(sent, at(slug), "{answer}");
        assert_eq!(w.get(&token, "").await, at(slug), "{answer}");
    }
    // Back to an earlier page: that is where they are now.
    let sent = w.send(&token, "/login", &[("user", "back")]).await;
    assert_eq!(sent, at("start"));
    assert_eq!(w.get(&token, "").await, at("start"));
    assert_eq!(w.get(&token, "/login").await, at("start"));
}

#[tokio::test(flavor = "multi_thread")]
async fn departments_decide_where_people_go() {
    let mut w = World::new().await;
    let end = w.campaign().stages[2].id;
    let about = About::Person {
        person: Known::Department,
    };
    let test = Test::OneOf(vec!["Finance".into(), "HR".into()]);
    let then = Then::GoTo { stage: end };
    w.campaign().stages[0].rules = vec![Rule { about, test, then }];
    let (one, two, three) = (Token::random(), Token::random(), Token::random());
    let mut people = [&one, &two, &three].map(|token| person(token, false));
    people[0].values = [("department".to_string(), " hr".to_string())].into();
    people[1].values = [("department".to_string(), "IT".to_string())].into();
    let list = w.content(serde_json::to_string(&people).unwrap());
    w.campaign().people = list;
    w.apply().await;
    // Nobody can choose a way with what they type.
    for (token, slug) in [(&one, "end"), (&two, "login"), (&three, "login")] {
        let sent = w.send(token, "/start", &[("department", "Finance")]).await;
        assert_eq!(sent, (StatusCode::SEE_OTHER, format!("/{token}/{slug}")));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn asking_again_shows_the_message() {
    let mut w = World::new().await;
    let again = w.content("<h1>Login</h1><p>{{ message }}</p>");
    let message = "Enter your <password>, please.".to_string();
    let stage = &mut w.campaign().stages[1];
    stage.again = Some(again);
    stage.rules = vec![rule("password", Test::Empty, Then::AskAgain { message })];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    w.send(&token, "/start", &[("answer", "yes")]).await;
    let (status, page) = w.send(&token, "/login", &[("user", "jan")]).await;
    assert_eq!(status, StatusCode::OK);
    let safe = "<h1>Login</h1><p>Enter your &lt;password&gt;, please.</p>";
    assert_eq!(page, safe);
    let events = w.events();
    let kinds: Vec<EventKind> = events[1..].iter().map(|(e, _)| e.kind).collect();
    assert_eq!(kinds, [EventKind::Submitted, EventKind::AskedAgain]);
    let details = &events[1].1;
    assert_eq!(details.fields, [("user".to_string(), Some("jan".into()))]);
    // They are still here, and the page without a message is as before.
    assert_eq!(w.get(&token, "/login").await.1, "<h1>Login</h1>");
    let fields = [("user", "jan"), ("password", "secret")];
    let sent = w.send(&token, "/login", &fields).await;
    assert_eq!(sent, (StatusCode::SEE_OTHER, format!("/{token}/end")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_end_can_be_an_address() {
    let mut w = World::new().await;
    let to = "https://intranet.example.com/thanks?from=survey";
    let c = w.campaign();
    c.redirect = Some(to.into());
    c.stages[0].rules = vec![rule("answer", Test::Empty, Then::Finish)];
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let away = (StatusCode::SEE_OTHER, to.to_string());
    // Browsers follow no redirect to another site after a form that may only go to this one.
    let after_form = (StatusCode::OK, format!("0; url={to}"));
    assert_eq!(w.send(&token, "/start", &[]).await, after_form);
    // The link leads there from now on, also after a restart.
    w.restart().await;
    assert_eq!(w.get(&token, "").await, away);
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
    // After the last page, too.
    let sent = w.send(&token, "/start", &[("answer", "yes")]).await;
    assert_eq!(sent.1, format!("/{token}/login"));
    w.send(&token, "/login", &[("user", "jan")]).await;
    assert_eq!(w.send(&token, "/end", &[]).await, after_form);
    // Somebody changed their mind about the address.
    w.campaign().redirect = None;
    w.apply().await;
    assert_eq!(w.get(&token, "").await.1, format!("/{token}/end"));
}

#[tokio::test(flavor = "multi_thread")]
async fn people_see_their_own_name() {
    let mut w = World::new().await;
    let page = w.content("<h1>{{first_name}} Zażółć {{ department }}|{{ email }}</h1>{{ nope }}");
    w.campaign().stages[0].page = page;
    let (one, two) = (Token::random(), Token::random());
    let mut people = [person(&one, false), person(&two, false)];
    let value = |name: &str, value: &str| (name.to_string(), value.to_string());
    people[0].values = [
        value("first_name", "<Ann> & \"{{ email }}\""),
        value("email", "ann@example.com"),
    ]
    .into();
    let list = w.content(serde_json::to_string(&people).unwrap());
    w.campaign().people = list;
    w.apply().await;
    let name = "&lt;Ann&gt; &amp; &quot;&#123;&#123; email &#125;&#125;&quot;";
    let hello = format!("<h1>{name} Zażółć |ann@example.com</h1>{{{{ nope }}}}");
    assert_eq!(w.get(&one, "/start").await, (StatusCode::OK, hello));
    let nobody = "<h1> Zażółć |</h1>{{ nope }}".to_string();
    assert_eq!(w.get(&two, "/start").await, (StatusCode::OK, nobody));
    // The length is right, so browsers do not wait for more.
    let answer = raw(w.port, "GET", &format!("/{two}/start"), HOST);
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let length = format!("content-length: {}", body.len());
    assert!(head.contains(&length), "{answer}");
    assert!(body.starts_with("<h1> Zażółć |</h1>{{ nope }}"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn going_back_and_sending_twice_is_harmless() {
    let w = World::new().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let at = |slug: &str| (StatusCode::SEE_OTHER, format!("/{token}/{slug}"));
    w.send(&token, "/start", &[("answer", "one")]).await;
    let fields = [("user", "jan"), ("password", "secret")];
    let (a, b) = tokio::join!(
        w.send(&token, "/login", &fields),
        w.send(&token, "/login", &fields)
    );
    assert_eq!((a, b), (at("end"), at("end")));
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
    let sent = w.send(&token, "/start", &[("answer", "two")]).await;
    assert_eq!(sent, at("login"));
    let submitted = |w: &World| {
        let events = w.events();
        let sent = events
            .iter()
            .filter(|(e, _)| e.kind == EventKind::Submitted);
        sent.count()
    };
    assert_eq!(submitted(&w), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_all_get_the_same_page() {
    let mut w = World::new().await;
    let link = format!("/{}/start", w.token);
    let good = raw(w.port, "GET", &link, HOST);
    assert!(good.starts_with("HTTP/1.1 200 OK\r\n"), "{good}");
    for header in [
        "content-type: text/html; charset=utf-8",
        "cache-control: no-store",
        "referrer-policy: no-referrer",
        "x-robots-tag: noindex",
    ] {
        assert!(good.contains(header), "{header}: {good}");
    }
    let usual = raw(w.port, "GET", "/", HOST);
    assert!(usual.starts_with("HTTP/1.1 404 Not Found\r\n"), "{usual}");
    assert!(!usual.to_lowercase().contains("siphon"), "{usual}");
    let unknown = format!("/{}/start", Token::random());
    for (method, path, host) in [
        ("GET", unknown.as_str(), HOST),
        ("POST", unknown.as_str(), HOST),
        ("GET", link.as_str(), "other.example.com"),
        ("GET", link.as_str(), "127.0.0.1"),
        ("GET", link.as_str(), ""),
        ("DELETE", link.as_str(), HOST),
        ("GET", "/robots.txt", HOST),
        ("GET", "/../../etc/passwd", HOST),
        ("GET", "/%00", HOST),
    ] {
        assert_eq!(
            raw(w.port, method, path, host),
            usual,
            "{method} {path} {host}"
        );
    }
    let day = TimeDelta::days(1);
    let (from, until) = (w.campaign().from, w.campaign().until);
    for change in ["stopped", "not yet", "over"] {
        let c = w.campaign();
        (c.serve, c.from, c.until) = match change {
            "stopped" => (false, from, until),
            "not yet" => (true, Utc::now() + day, until + day),
            _ => (true, from - day, Utc::now() - TimeDelta::seconds(1)),
        };
        w.apply().await;
        assert_eq!(raw(w.port, "GET", &link, HOST), usual, "{change}");
        assert_eq!(raw(w.port, "POST", &link, HOST), usual, "{change}");
    }
    let c = w.campaign();
    (c.serve, c.from, c.until) = (true, from, until);
    w.apply().await;
    assert_eq!(raw(w.port, "GET", &link, HOST), good);
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_get_the_neutral_page_of_the_company() {
    let mut w = World::new().await;
    let plain = raw(w.port, "GET", "/", HOST);
    let page = w.content("<h1>Acme</h1><p>Nothing here{{first_name}}{{ message }}.</p>");
    w.state.sites[0].neutral = Some(Neutral::Page { page });
    w.apply().await;
    let neutral = raw(w.port, "GET", "/", HOST);
    let (head, body) = neutral.split_once("\r\n\r\n").unwrap();
    assert!(
        body.contains("<h1>Acme</h1><p>Nothing here.</p>"),
        "{neutral}"
    );
    // Only the page is another one.
    let without_length = |head: &str| -> Vec<String> {
        let lines = head.split("\r\n").map(String::from);
        lines.filter(|l| !l.starts_with("content-length")).collect()
    };
    assert_eq!(
        without_length(head),
        without_length(plain.split_once("\r\n\r\n").unwrap().0)
    );

    let (link, unknown) = (
        format!("/{}/start", w.token),
        format!("/{}/start", Token::random()),
    );
    for (method, path) in [
        ("GET", unknown.as_str()),
        ("POST", unknown.as_str()),
        ("DELETE", link.as_str()),
        ("GET", "/robots.txt"),
    ] {
        assert_eq!(raw(w.port, method, path, HOST), neutral, "{method} {path}");
    }
    // Whoever does not even know the name learns nothing.
    assert_eq!(raw(w.port, "GET", "/", "other.example.com"), plain);
    let day = TimeDelta::days(1);
    let c = w.campaign();
    (c.from, c.until) = (Utc::now() + day, Utc::now() + day * 2);
    w.apply().await;
    assert_eq!(raw(w.port, "GET", &link, HOST), neutral, "not yet");
    w.campaign().serve = false;
    w.apply().await;
    assert_eq!(raw(w.port, "GET", &link, HOST), neutral, "not served");

    // Also without the server.
    w.agent.take().unwrap().stop().await;
    w.agent = Some(Agent::start(w.folder.path(), options()).await.unwrap());
    eventually("the port is open", async || {
        TcpStream::connect(here(w.port)).is_ok()
    })
    .await;
    assert_eq!(raw(w.port, "GET", &link, HOST), neutral, "after a restart");

    // Whoever stops the agent on its machine wants nothing to be seen.
    w.command("stop");
    eventually("only the plain page is left", async || {
        raw(w.port, "GET", "/", HOST) == plain
    })
    .await;
}

/// What strangers get, byte for byte as the operator wrote it.
#[tokio::test(flavor = "multi_thread")]
async fn strangers_get_exactly_this_answer() {
    let mut w = World::new().await;
    let plain = raw(w.port, "GET", "/", HOST);
    let body = w.content("Closed, {{first_name}}{{ message }}.");
    let line = |name: &str, value: &str| (name.to_string(), value.to_string());
    let headers = vec![
        line("Content-Type", "text/plain"),
        line("Set-Cookie", "a=1"),
        line("set-cookie", "b=2"),
        line("X-Empty", ""),
    ];
    let answer = |status, body| Neutral::Answer {
        status,
        headers: headers.clone(),
        body,
    };
    w.state.sites[0].neutral = Some(answer(503, body));
    w.apply().await;
    let link = format!("/{}/start", w.token);
    let unknown = format!("/{}/start", Token::random());
    let given = raw(w.port, "GET", "/", HOST);
    let (head, body) = given.split_once("\r\n\r\n").unwrap();
    assert_eq!(body, "Closed, {{first_name}}{{ message }}.");
    let mut head: Vec<&str> = head.split("\r\n").collect();
    assert_eq!(head.remove(0), "HTTP/1.1 503 Service Unavailable");
    head.sort_unstable();
    // Nothing else, and in particular nothing by which to know this program.
    let mut wanted = [
        "content-type: text/plain",
        "set-cookie: a=1",
        "set-cookie: b=2",
        "x-empty: ",
        "content-length: 36",
        "connection: close",
    ];
    wanted.sort_unstable();
    assert_eq!(head, wanted);
    for (method, path) in [("GET", &unknown), ("POST", &unknown), ("DELETE", &link)] {
        assert_eq!(raw(w.port, method, path, HOST), given, "{method} {path}");
    }
    let only_head = raw(w.port, "HEAD", "/", HOST);
    assert!(only_head.ends_with("\r\n\r\n"), "{only_head}");
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
    assert_eq!(raw(w.port, "GET", "/", "other.example.com"), plain);

    // The next one counts as a whole, once all of it is here.
    let next = w.content("Moved");
    w.state.sites[0].neutral = Some(answer(410, next));
    w.send_state().await;
    assert_eq!(w.talk.as_mut().unwrap().asked().await, [next.sha256]);
    assert_eq!(raw(w.port, "GET", "/", HOST), given);
    w.talk.as_mut().unwrap().blob(b"Moved").await;
    w.answer_until(|r| r.sites[0].problem.is_none()).await;
    let now = raw(w.port, "GET", "/", HOST);
    assert!(now.starts_with("HTTP/1.1 410 Gone\r\n"), "{now}");
    assert!(now.ends_with("\r\n\r\nMoved"), "{now}");

    // Also without anything in it.
    let nothing = w.content("");
    w.state.sites[0].neutral = Some(answer(204, nothing));
    w.apply().await;
    let now = raw(w.port, "GET", "/", HOST);
    assert!(now.starts_with("HTTP/1.1 204 No Content\r\n"), "{now}");
    assert!(now.ends_with("\r\n\r\n"), "{now}");

    w.command("stop");
    eventually("only the plain page is left", async || {
        raw(w.port, "GET", "/", HOST) == plain
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_neutral_page_is_exchanged_without_a_gap() {
    let mut w = World::new().await;
    let one = w.content("<h1>One</h1>");
    w.state.sites[0].neutral = Some(Neutral::Page { page: one });
    w.apply().await;
    let two = w.content("<h1>Two</h1>");
    w.state.sites[0].neutral = Some(Neutral::Page { page: two });
    w.send_state().await;
    let asked = w.talk.as_mut().unwrap().asked().await;
    assert_eq!(asked, [two.sha256]);
    let port = w.port;
    let shown = async || {
        let answer = browser(port).get(format!("http://{HOST}:{port}/"));
        outcome(answer.send().await.unwrap()).await.1
    };
    assert_eq!(shown().await, "<h1>One</h1>");
    let report = w
        .talk
        .as_mut()
        .unwrap()
        .report(|r| r.applied == Some(w.state.version))
        .await;
    let problem = report.sites[0].problem.as_deref();
    assert_eq!(problem, Some("Its pages are not here yet."));
    w.talk.as_mut().unwrap().blob(b"<h1>Two</h1>").await;
    w.answer_until(|r| r.sites[0].problem.is_none()).await;
    assert_eq!(shown().await, "<h1>Two</h1>");
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_can_be_sent_to_the_website() {
    let mut w = World::new().await;
    let url = "https://www.example.com/".to_string();
    w.state.sites[0].neutral = Some(Neutral::Redirect { url: url.clone() });
    w.apply().await;
    for slug in ["", "/start", "/start?user=x"] {
        let (status, to) = w.get(&Token::random(), slug).await;
        assert_eq!((status, to), (StatusCode::SEE_OTHER, url.clone()), "{slug}");
    }
    // Also somebody whose link ended while they were typing.
    let sent = w.send(&Token::random(), "/start", &[("user", "x")]).await;
    assert_eq!(sent, (StatusCode::OK, format!("0; url={url}")));
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_people_type_stays_here() {
    let mut w = World::new().await;
    let neutral = w.content("<h1>Nothing here</h1>");
    w.state.sites[0].neutral = Some(Neutral::Page { page: neutral });
    w.apply().await;
    let policy = "content-security-policy: default-src 'none'; img-src data:; media-src data:; \
                  font-src data:; style-src 'unsafe-inline' data:; \
                  script-src 'unsafe-inline' data:; form-action 'self'; base-uri 'none'; \
                  frame-ancestors 'none'";
    let headers = |method: &str, path: &str| -> Vec<String> {
        let answer = raw(w.port, method, path, HOST);
        let head = answer.split("\r\n\r\n").next().unwrap();
        let lines = head.split("\r\n").skip(1);
        let lines = lines.filter(|l| !l.starts_with("content-length"));
        lines.map(String::from).collect()
    };
    let page = headers("GET", &format!("/{}", Token::random()));
    assert!(page.iter().any(|l| l == policy), "{page:#?}");
    assert!(page.iter().any(|l| l == "x-frame-options: DENY"));
    // The pages themselves can tell that somebody is active, and nothing else.
    let mut own = headers("GET", &format!("/{}/start", w.token));
    let signal = format!("; connect-src {}", w.url(&w.token, "/activity.txt"));
    for line in &mut own {
        *line = line.replace(&signal, "");
    }
    assert_eq!(own, page);
    // Nobody can tell from the headers why there is no page.
    for (method, path) in [
        ("GET", format!("/{}/start", Token::random())),
        ("GET", "/".into()),
        ("PUT", format!("/{}/start", w.token)),
        ("HEAD", format!("/{}/start", Token::random())),
    ] {
        assert_eq!(headers(method, &path), page, "{method} {path}");
    }
    let mut led = headers("GET", &format!("/{}", w.token));
    led.retain(|l| !l.starts_with("location: "));
    assert_eq!(led, page);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_address_cannot_take_all_connections() {
    let mut w = World::new().await;
    w.options.connections = 4;
    w.restart().await;
    // Forms that never arrive hold a connection for a minute.
    let head = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nContent-Length: 9\r\nExpect: 100-continue\r\n\r\n",
        w.token
    );
    let hold = || {
        let mut tcp = TcpStream::connect(here(w.port)).unwrap();
        tcp.write_all(head.as_bytes()).unwrap();
        // Until the agent waits for the form, this one could still make room for others.
        let mut said = [0; 25];
        tcp.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"HTTP/1.1 100 Continue\r\n\r\n");
        tcp
    };
    let from = |last: u8| {
        let ip = IpAddr::from([127, 0, 0, last]);
        let client = Client::builder().resolve(HOST, here(w.port));
        let client = client.local_address(ip).no_proxy().build().unwrap();
        let url = w.url(&w.token, "/start");
        async move { client.get(url).send().await.map(|a| a.status()) }
    };
    let held = [hold(), hold()];
    assert!(from(1).await.is_err());
    assert_eq!(from(2).await.unwrap(), StatusCode::OK);
    drop(held);
    let free = async || from(1).await.is_ok_and(|s| s == StatusCode::OK);
    eventually("free again", free).await;
}

/// How many changes the agent's database wrote to the disk one after another since it was tidied up.
fn commits(w: &World) -> usize {
    let log = std::fs::read(w.folder.path().join("agent.db-wal")).unwrap();
    let number = |at: usize| u32::from_be_bytes(log[at..at + 4].try_into().unwrap());
    let (page, salt) = (number(8) as usize, number(16));
    let frames = (32..log.len()).step_by(24 + page);
    // The last part of a change says how large the database is after it.
    let ends = frames.filter(|at| number(at + 8) == salt && number(at + 4) != 0);
    ends.count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_disk_does_not_make_people_wait_in_line() {
    let people: Vec<Token> = (0..200).map(|_| Token::random()).collect();
    let w = World::with(&people).await;
    // As long as another program writes, nothing gets to the disk.
    let mut other = rusqlite::Connection::open(w.folder.path().join("agent.db")).unwrap();
    let writing = other.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate);
    let writing = writing.unwrap();
    let mut visits = tokio::task::JoinSet::new();
    for token in &people {
        let request = browser(w.port).get(w.url(token, "/start"));
        visits.spawn(async move { request.send().await.unwrap().status() });
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        visits.try_join_next().is_none(),
        "answered before it was safe"
    );
    let before = commits(&w);
    drop(writing);
    let answers = visits.join_all().await;
    assert!(answers.iter().all(|s| *s == StatusCode::OK), "{answers:?}");
    assert_eq!(w.events().len(), 200);
    let commits = commits(&w) - before;
    assert!(commits < 20, "{commits} changes for 200 people");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_asks_for_nothing_makes_room() {
    let mut w = World::new().await;
    w.options.connections = 4;
    w.options.header_time = Duration::from_secs(30);
    w.restart().await;
    let quiet = |last: u8| {
        let from = SocketAddr::from(([127, 0, 0, last], 0));
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind(from).unwrap();
        socket.connect(here(w.port))
    };
    let from = |last: u8| {
        let ip = IpAddr::from([127, 0, 0, last]);
        let client = Client::builder().resolve(HOST, here(w.port));
        let client = client.local_address(ip).no_proxy().build().unwrap();
        let answer = client.get(w.url(&w.token, "/start")).send();
        async move { tokio::time::timeout(Duration::from_secs(5), answer).await }
    };
    // Somebody whose form is on its way, and connections on which nobody says anything.
    let mut form = quiet(1).await.unwrap();
    let head = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\nContent-Length: 8\r\n\r\n",
        w.token
    );
    tokio::io::AsyncWriteExt::write_all(&mut form, head.as_bytes())
        .await
        .unwrap();
    let mut idle = vec![quiet(1).await.unwrap()];
    for _ in 0..3 {
        // The share of this address is taken: its own have to go.
        let answer = from(1).await.expect("no room").unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        idle.push(quiet(1).await.unwrap());
    }
    for last in [2, 2, 3, 3, 4, 4] {
        idle.push(quiet(last).await.unwrap());
    }
    let answer = from(5).await.expect("no room").unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    // Whoever was doing something could finish it.
    tokio::io::AsyncWriteExt::write_all(&mut form, b"answer=1")
        .await
        .unwrap();
    let mut answer = String::new();
    tokio::io::AsyncReadExt::read_to_string(&mut form, &mut answer)
        .await
        .unwrap();
    assert!(answer.starts_with("HTTP/1.1 303"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_tries_out_links_is_slowed_down() {
    let mut w = World::new().await;
    let begun = Utc::now();
    let status = |path: &str| -> String {
        let answer = raw(w.port, "GET", path, HOST);
        answer.split(' ').nth(1).unwrap().to_string()
    };
    for n in 0..60 {
        let path = match n {
            0..12 => format!("/{}/start", Token::random()),
            _ => "/favicon.ico".into(),
        };
        assert_eq!(status(&path), "404", "{n}");
    }
    let unknown = format!("/{}/start", Token::random());
    let answer = raw(w.port, "GET", &unknown, HOST);
    assert!(answer.starts_with("HTTP/1.1 429 "), "{answer}");
    assert!(answer.contains("try again in a moment"), "{answer}");
    // Not the people of the same office, and nobody elsewhere.
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
    let elsewhere = Client::builder()
        .resolve(HOST, here(w.port))
        .local_address(IpAddr::from([127, 0, 0, 2]))
        .no_proxy()
        .build()
        .unwrap();
    let url = w.url(&Token::random(), "/start");
    let answer = elsewhere.get(url).send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);

    let report = w.answer_until(|r| r.sites[0].probed.is_some()).await;
    let probed = report.sites[0].probed.unwrap();
    assert!(probed >= begun && probed <= Utc::now());
    assert!(report.started.unwrap() <= begun);
    let report = w.apply().await;
    assert_eq!(report.sites[0].wrong_links, 14);
    assert_eq!(report.sites[0].probed, Some(probed));
}

#[tokio::test(flavor = "multi_thread")]
async fn links_outside_their_time_are_not_wrong() {
    let mut w = World::new().await;
    let day = TimeDelta::days(1);
    let c = w.campaign();
    (c.from, c.until) = (Utc::now() + day, Utc::now() + day * 2);
    w.apply().await;
    for _ in 0..65 {
        let link = format!("/{}/start", w.token);
        let answer = raw(w.port, "GET", &link, HOST);
        assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
    }
    let report = w.apply().await;
    assert_eq!(report.sites[0].wrong_links, 0);
    assert_eq!(report.sites[0].probed, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_from_outside_gets_the_neutral_page() {
    let mut w = World::new().await;
    let tester = Token::parse(&w.tester.to_string()).unwrap();
    let page = w.content("<h1>Acme</h1>");
    w.state.sites[0].neutral = Some(Neutral::Page { page });
    w.only_from(&["192.0.2.0/24", "2001:db8::/32"]);
    w.apply().await;
    let (status, text) = w.get(&w.token, "/start").await;
    assert_eq!(
        (status, text.as_str()),
        (StatusCode::NOT_FOUND, "<h1>Acme</h1>")
    );
    let form = [("answer", "Rumpelstiltskin")];
    let (status, text) = w.send(&w.token, "/login", &form).await;
    assert_eq!(
        (status, text.as_str()),
        (StatusCode::NOT_FOUND, "<h1>Acme</h1>")
    );
    let events = w.events();
    let slugs = ["start", "login"].map(|s| {
        let stages = &w.state.campaigns[0].stages;
        stages.iter().find(|p| p.slug == s).unwrap().id
    });
    assert_eq!(events.len(), 2);
    for ((event, details), stage) in events.iter().zip(slugs) {
        assert_eq!((event.kind, event.stage), (EventKind::Refused, stage));
        assert!(!event.test);
        assert_eq!(details.ip, "127.0.0.1");
        assert_eq!(details.fields, []);
    }

    // Nothing tells whether the link was a valid one, and forms are not waited for.
    let link = format!("/{}/start", w.token);
    let unknown = raw(w.port, "GET", &format!("/{}/start", Token::random()), HOST);
    assert_eq!(raw(w.port, "GET", &link, HOST), unknown);
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let begin = format!("POST {link} HTTP/1.1\r\nHost: {HOST}\r\nContent-Length: 100\r\n\r\n");
    tcp.write_all(begin.as_bytes()).unwrap();
    let mut answer = [0; 12];
    tcp.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 404");

    // Whoever tries the pages out may do so from everywhere.
    assert_eq!(w.get(&tester, "/start").await.0, StatusCode::OK);
    // From inside it is as always, and nobody got any further meanwhile.
    w.only_from(&["192.0.2.0/24", "127.0.0.0/8"]);
    w.apply().await;
    let (_, to) = w.get(&w.token, "/login").await;
    assert!(to.ends_with("/start"), "{to}");
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
    assert_eq!(w.events().last().unwrap().0.kind, EventKind::Visited);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_counts_for_a_form_on_its_way() {
    let mut w = World::new().await;
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    let begin = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 10\r\n\r\nanswe",
        w.token
    );
    tcp.write_all(begin.as_bytes()).unwrap();
    // So that the agent waits for the rest already.
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    tcp.write_all(b"r=yes").unwrap();
    let mut answer = String::new();
    tcp.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
    let events = w.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0.kind, EventKind::Refused);
    assert_eq!(events[0].1.fields, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_gets_in_while_the_rule_is_on_its_way() {
    let mut w = World::new().await;
    let tester = Token::parse(&w.tester.to_string()).unwrap();
    let list = w.only_from(&["127.0.0.0/8"]);
    w.send_state().await;
    assert_eq!(w.talk.as_mut().unwrap().asked().await, [list.sha256]);
    let (status, text) = w.get(&w.token, "/start").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(text.contains("try again in a moment"), "{text}");
    let sent = w.send(&w.token, "/start", &[("answer", "yes")]).await;
    assert_eq!(sent.0, StatusCode::SERVICE_UNAVAILABLE);
    assert!(w.events().is_empty());
    assert_eq!(w.get(&tester, "/start").await.0, StatusCode::OK);
    let version = w.state.version;
    let report = |r: &Report| r.applied == Some(version);
    let report = w.talk.as_mut().unwrap().report(report).await;
    let problem = report.sites[0].problem.as_deref();
    assert_eq!(problem, Some("Its pages are not here yet."));

    let data = w.contents[list.sha256.as_bytes().as_slice()].clone();
    w.talk.as_mut().unwrap().blob(&data).await;
    w.answer_until(|r| r.sites[0].problem.is_none()).await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_rule_is_fetched_again() {
    let mut w = World::new().await;
    let list = w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
    w.agent.take().unwrap().stop().await;
    // It would let in people from here.
    let wrong = Ranges::new(["127.0.0.0/8".parse().unwrap()]).to_bytes();
    let db = rusqlite::Connection::open(w.folder.path().join("agent.db")).unwrap();
    let change = "UPDATE blobs SET data = ?1 WHERE sha256 = ?2";
    let changed = db.execute(change, rusqlite::params![wrong, list.sha256.as_bytes()]);
    assert_eq!(changed.unwrap(), 1);
    drop(db);

    w.start_again().await;
    let (status, _) = w.get(&w.token, "/start").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    w.apply().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_holds_without_the_server() {
    let mut w = World::new().await;
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    w.agent.take().unwrap().stop().await;
    w.agent = Some(Agent::start(w.folder.path(), options()).await.unwrap());
    eventually("the port is open", async || {
        TcpStream::connect(here(w.port)).is_ok()
    })
    .await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.events()[0].0.kind, EventKind::Refused);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_links_work_before_the_first_day() {
    let mut w = World::new().await;
    let tester = Token::parse(&w.tester.to_string()).unwrap();
    let day = TimeDelta::days(1);
    let c = w.campaign();
    (c.from, c.until) = (Utc::now() + day, Utc::now() + day * 2);
    w.apply().await;
    assert_eq!(w.get(&tester, "/start").await.0, StatusCode::OK);
    w.campaign().serve = false;
    w.apply().await;
    assert_eq!(w.get(&tester, "/start").await.0, StatusCode::NOT_FOUND);
    let c = w.campaign();
    (c.serve, c.from, c.until) = (true, Utc::now() - day * 2, Utc::now() - day);
    w.apply().await;
    assert_eq!(w.get(&tester, "/start").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn hosts_are_compared_like_people_type_them() {
    let mut w = World::new().await;
    let link = format!("/{}/start", w.token);
    for host in [
        format!("PORTAL.example.com:{}", w.port),
        "Portal.Example.Com".into(),
        "portal.example.com.".into(),
        format!("portal.example.com.:{}", w.port),
    ] {
        let answer = raw(w.port, "GET", &link, &host);
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{host}: {answer}");
    }

    // Over HTTPS, with HTTP/2, where the host is written elsewhere.
    let made = rcgen::generate_simple_self_signed([HOST.to_string()]).unwrap();
    let port = free_port();
    w.state.sites[0].port = port;
    w.state.sites[0].tls = Some(Tls::Own {
        chain: made.cert.pem(),
        key: made.signing_key.serialize_pem(),
    });
    w.apply().await;
    let trusted = reqwest::Certificate::from_pem(made.cert.pem().as_bytes()).unwrap();
    let client = Client::builder()
        .resolve(HOST, here(port))
        .tls_certs_only([trusted])
        .no_proxy()
        .build()
        .unwrap();
    let url = format!("https://{HOST}:{port}{link}");
    let answer = client.get(&url).send().await.unwrap();
    assert_eq!(answer.version(), http::Version::HTTP_2);
    assert_eq!(answer.status(), StatusCode::OK);
    let old = client.get(&url).version(http::Version::HTTP_11);
    assert_eq!(old.send().await.unwrap().status(), StatusCode::OK);
    assert!(
        TcpStream::connect(here(w.port)).is_err(),
        "the old port is closed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_office_behind_one_address() {
    let people: Vec<Token> = (0..500).map(|_| Token::random()).collect();
    let w = World::with(&people).await;
    let start = Instant::now();
    let mut visits = tokio::task::JoinSet::new();
    for token in &people {
        // Each with a browser of their own.
        let request = browser(w.port).get(w.url(token, "/start"));
        visits.spawn(async move { request.send().await.unwrap().status() });
    }
    let answers = visits.join_all().await;
    assert!(answers.iter().all(|s| *s == StatusCode::OK), "{answers:?}");
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(w.events().len(), 500);
}

#[tokio::test(flavor = "multi_thread")]
async fn too_much_is_refused() {
    let w = World::new().await;
    let large = "x".repeat(256 * 1024);
    let (status, _) = w.send(&w.token, "/start", &[("answer", &large)]).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(w.events().is_empty());
    let much = "x".repeat(250 * 1024);
    let (status, _) = w.send(&w.token, "/start", &[("answer", &much)]).await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    // Headers that never end; ten seconds outside of tests.
    assert_eq!(Options::default().header_time, Duration::from_secs(10));
    for begun in ["", "GET / HTTP/1.1\r\nHost: a"] {
        let mut slow = TcpStream::connect(here(w.port)).unwrap();
        slow.write_all(begun.as_bytes()).unwrap();
        slow.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let start = Instant::now();
        let _ = slow.read_to_end(&mut Vec::new());
        assert!(start.elapsed() < Duration::from_secs(4), "{begun}");
    }

    let one = browser(w.port);
    let mut answers = Vec::new();
    for _ in 0..125 {
        let answer = one.get(w.url(&w.tester, "/start")).send().await.unwrap();
        answers.push(answer.status());
    }
    assert!(answers[..120].iter().all(|s| *s == StatusCode::OK));
    assert_eq!(answers[124], StatusCode::TOO_MANY_REQUESTS);
    // Only this link.
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_used_port_is_reported_and_taken_later() {
    let mut w = World::new().await;
    let other = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let token = Token::random();
    w.add_campaign("mail.example.com", port, &[person(&token, false)]);
    let report = w.apply_until(|_| true).await;
    let used = report.ports.iter().find(|p| p.port == port).unwrap();
    assert_eq!(
        used.problem.as_deref(),
        Some(&*format!(
            "Port {port} is used by another program on this machine."
        ))
    );
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
    drop(other);
    let link = format!("/{token}/start");
    let start = Instant::now();
    while TcpStream::connect(here(port)).is_err() {
        assert!(start.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let answer = raw(port, "GET", &link, "mail.example.com");
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
    let talk = w.talk.as_mut().unwrap();
    talk.report(|r| r.ports.iter().all(|p| p.problem.is_none()))
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_disk_is_not_silent() {
    let mut w = World::new().await;
    let db = w.refuse("INSERT ON events");
    let fields = [("answer", "yes")];
    let (status, page) = w.send(&w.token, "/start", &fields).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(page.contains("Please try again in a moment."), "{page}");
    let talk = w.talk.as_mut().unwrap();
    let report = talk.report(|r| !r.problems.is_empty()).await;
    assert!(report.problems[0].contains("full"), "{:?}", report.problems);
    assert!(w.events().is_empty());

    db.execute_batch("DROP TRIGGER full").unwrap();
    let start = format!("/{}/start", w.token);
    let began = w.get(&w.token, "").await;
    assert_eq!(began, (StatusCode::SEE_OTHER, start));
    assert_eq!(
        w.send(&w.token, "/start", &fields).await.0,
        StatusCode::SEE_OTHER
    );
    assert_eq!(w.events().len(), 1);
    let talk = w.talk.as_mut().unwrap();
    talk.report(|r| r.problems.is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_that_cannot_be_stored_are_reported_and_asked_for_again() {
    let mut w = World::new().await;
    let db = w.refuse("INSERT ON blobs");
    let port = free_port();
    let token = Token::random();
    w.add_campaign("mail.example.com", port, &[person(&token, false)]);
    // The connection stays, and what is here already goes on.
    let full = |r: &Report| r.problems.iter().any(|p| p.starts_with("Pages cannot be"));
    let report = w.apply_until(full).await;
    assert!(report.problems[0].contains("full"), "{:?}", report.problems);
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);

    db.execute_batch("DROP TRIGGER full").unwrap();
    let report = w.answer_until(|r| r.problems.is_empty()).await;
    assert!(report.sites.iter().all(|s| s.problem.is_none()));
    let answer = raw(port, "GET", &format!("/{token}/start"), "mail.example.com");
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_confirmed_once_it_outlasts_a_restart() {
    let mut w = World::new().await;
    let db = w.refuse("INSERT ON state");
    w.campaign().serve = false;
    w.send_state().await;
    let report = w.talk.as_mut().unwrap();
    let report = report.report(|r| !r.problems.is_empty()).await;
    assert!(report.problems[0].contains("full"), "{:?}", report.problems);
    assert_eq!(report.applied, None);
    // It follows it all the same.
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);

    // Also for a server that sends the same again after a new connection.
    w.talk = None;
    let mut talk = w.fake.accept(0).await;
    talk.state(&w.state, &w.fake.key).await;
    for _ in 0..2 {
        assert_eq!(talk.report(|_| true).await.applied, None);
    }

    db.execute_batch("DROP TRIGGER full").unwrap();
    let now = Some(w.state.version);
    let report = talk.report(|r| r.applied == now).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    w.talk = Some(talk);
    w.restart().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_key_that_cannot_be_deleted_does_not_hold_up_a_stop() {
    let mut w = World::new().await;
    let token = Token::random();
    w.add_campaign("mail.example.com", free_port(), &[person(&token, false)]);
    w.state.sites[1].tls = Some(Tls::Issued { chain: None });
    w.apply_until(|_| true).await;
    let _db = w.refuse("DELETE ON keys");
    w.state.sites.pop();
    w.state.campaigns.pop();
    w.campaign().serve = false;
    w.apply_until(|_| true).await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_on_its_way_is_not_kept_after_a_stop() {
    let mut w = World::new().await;
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    let begin = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 10\r\n\r\nanswe",
        w.token
    );
    tcp.write_all(begin.as_bytes()).unwrap();
    // So that the agent waits for the rest already.
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.campaign().serve = false;
    w.apply().await;
    tcp.write_all(b"r=yes").unwrap();
    let mut answer = String::new();
    tcp.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 404"), "{answer}");
    assert!(w.events().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_on_the_machine_works_on_a_full_disk() {
    let mut w = World::new().await;
    let _db = w.refuse("UPDATE OF status ON numbers");
    // Something new to say about itself, which it cannot write down.
    w.apply().await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    w.command("stop");
    let start = Instant::now();
    while w.get(&w.token, "/start").await.0 != StatusCode::NOT_FOUND {
        assert!(start.elapsed() < Duration::from_secs(3), "still served");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_on_the_machine_works_at_once() {
    let mut w = World::new().await;
    w.command("stop");
    let start = Instant::now();
    while w.get(&w.token, "/start").await.0 != StatusCode::NOT_FOUND {
        assert!(start.elapsed() < Duration::from_secs(2));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let talk = w.talk.as_mut().unwrap();
    talk.report(|r| r.stopped_here).await;
    w.restart().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
    w.command("resume");
    eventually("served again", async || {
        w.get(&w.token, "/start").await.0 == StatusCode::OK
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn forms_with_other_encodings_are_read() {
    let w = World::new().await;
    let boundary = "----x7";
    let part = |name: &str, more: &str, value: &str| {
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"{more}\r\n\r\n{value}\r\n"
        )
    };
    let body = [
        part("answer", "", "Zażółć"),
        part("other", "", "not defined"),
        part("answer", "; filename=\"cv.pdf\"", "content of the file"),
        format!("--{boundary}--\r\n"),
    ];
    let request = browser(w.port)
        .request(Method::POST, w.url(&w.token, "/start"))
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body.concat());
    assert_eq!(
        request.send().await.unwrap().status(),
        StatusCode::SEE_OTHER
    );
    let (_, details) = w.events().pop().unwrap();
    let expected = [("answer", "Zażółć"), ("answer", "cv.pdf")];
    let expected = expected.map(|(n, v)| (n.to_string(), Some(v.to_string())));
    assert_eq!(details.fields, expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_on_its_way_is_finished_when_the_agent_stops() {
    let mut w = World::new().await;
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    let head = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nContent-Length: 10\r\n\
         Content-Type: application/x-www-form-urlencoded\r\n\r\nanswer",
        w.token
    );
    tcp.write_all(head.as_bytes()).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let agent = w.agent.take().unwrap();
    let stopping = tokio::spawn(agent.stop());
    tokio::time::sleep(Duration::from_millis(200)).await;
    tcp.write_all(b"=yes").unwrap();
    let mut answer = [0; 12];
    tcp.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 303");
    stopping.await.unwrap();
    let store = Store::open(w.folder.path()).unwrap();
    assert_eq!(store.undelivered(10).unwrap().len(), 1);
}

/// What people did, as kind and page: its slug, or "-" for none.
fn did(w: &World) -> Vec<(EventKind, String)> {
    let stages = w.state.campaigns.iter().flat_map(|c| &c.stages);
    let stages: HashMap<Uuid, &str> = stages.map(|s| (s.id, s.slug.as_str())).collect();
    let slug = |e: &Event| match stages.get(&e.stage) {
        Some(slug) => slug.to_string(),
        None => {
            assert_eq!(e.stage, e.campaign);
            "-".into()
        }
    };
    let events = w.events().into_iter();
    events.map(|(e, _)| (e.kind, slug(&e))).collect()
}

fn list(events: &[(EventKind, &str)]) -> Vec<(EventKind, String)> {
    events.iter().map(|(k, s)| (*k, s.to_string())).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn several_campaigns_share_an_address() {
    let mut w = World::new().await;
    let (token, tester) = (Token::random(), Token::random());
    let people = [person(&token, false), person(&tester, true)];
    w.add_campaign(HOST, w.port, &people);
    w.state.sites.pop();
    let page = w.content("<h1>Another one</h1>");
    let second = &mut w.state.campaigns[1];
    second.stages[0].page = page;
    let id = second.id;
    w.state.campaigns[1].site = w.state.sites[0].id;
    w.state.campaigns[1].public_key = w.state.campaigns[0].public_key.clone();
    w.apply().await;
    assert_eq!(w.get(&w.token, "/start").await.1, "<h1>Questions</h1>");
    for theirs in [&token, &tester] {
        assert_eq!(w.get(theirs, "/start").await.1, "<h1>Another one</h1>");
    }
    let sent = w.send(&token, "/start", &[("answer", "yes")]).await;
    assert_eq!(sent.1, format!("/{token}/login"));
    let campaigns: Vec<Uuid> = w.events().iter().map(|(e, _)| e.campaign).collect();
    assert_eq!(campaigns, [w.campaign().id, id, id, id]);
    // Stopping one leaves the other as it is.
    w.campaign().serve = false;
    w.apply().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.get(&token, "").await.1, format!("/{token}/login"));
}

/// Mail gateways do that to see where a link leads.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_for_the_head_of_a_page_is_noted_as_one() {
    let mut w = World::new().await;
    let client = browser(w.port);
    for (token, slug) in [
        (&w.token, "/start"),
        // Nobody is led on by it.
        (&w.token, "/login"),
        (&w.tester, "/start"),
    ] {
        let url = w.url(token, slug);
        client.head(&url).send().await.unwrap();
    }
    w.get(&w.token, "/start").await;
    let noted: Vec<_> = w
        .events()
        .iter()
        .map(|(e, details)| (e.kind, e.test, details.head))
        .collect();
    let visited = EventKind::Visited;
    assert_eq!(noted, [(visited, false, true), (visited, false, false)]);
    // An older server or agent does not know the word.
    let plain = json!({"ip": "", "user_agent": "", "fields": []});
    let details: Details = serde_json::from_value(plain.clone()).unwrap();
    assert!(!details.head);
    assert_eq!(serde_json::to_value(details).unwrap(), plain);
    w.agent.take().unwrap().stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picture_and_the_signal_say_nothing_else() {
    use EventKind::*;
    let mut w = World::new().await;
    let picture = w.url(&w.token, "/picture.gif");
    let signal = w.url(&w.token, "/activity.txt");
    let client = browser(w.port);
    let answer = client.get(&picture).send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "image/gif");
    assert_eq!(answer.headers()["cache-control"], "no-store");
    assert!(answer.bytes().await.unwrap().starts_with(b"GIF89a"));
    // Mail filters look whether there is something.
    let head = client.head(&picture).send().await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    w.send(&w.token, "/start", &[("answer", "yes")]).await;
    let told = client.post(&signal).body("answer=Rumpelstiltskin");
    let told = told.header("content-type", "application/x-www-form-urlencoded");
    let told = told.send().await.unwrap();
    assert_eq!(told.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        did(&w),
        list(&[(Opened, "-"), (Submitted, "start"), (Active, "login")])
    );
    for (e, details) in w.events() {
        assert_eq!(details.ip, "127.0.0.1");
        assert_eq!(details.fields.is_empty(), e.kind != Submitted);
    }

    // It is only a signal, and nobody else has one.
    assert_eq!(
        w.get(&w.token, "/activity.txt").await.1,
        format!("/{}/login", w.token)
    );
    let stranger = Token::random();
    for slug in ["/picture.gif", "/activity.txt"] {
        assert_eq!(
            w.get(&stranger, slug).await,
            w.get(&stranger, "/start").await
        );
    }
    assert_eq!(
        w.send(&stranger, "/activity.txt", &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.events().len(), 3);

    // Emails are read anywhere, also when the pages can only be opened in the office.
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    assert_eq!(
        client.get(&picture).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        client.post(&signal).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    let events = did(&w);
    assert_eq!(events[3..], list(&[(Opened, "-")]));
    // Nothing of a campaign that is over.
    w.campaign().until = Utc::now() - TimeDelta::minutes(1);
    w.apply().await;
    assert_eq!(
        client.get(&picture).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(w.events().len(), 4);
}

/// The kinds of everything that happened, each with what it was about.
fn about(w: &World) -> Vec<(EventKind, Uuid)> {
    let events = w.events().into_iter();
    events.map(|(e, _)| (e.kind, e.stage)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_qr_code_leads_to_where_somebody_is() {
    use EventKind::*;
    let mut w = World::new().await;
    let campaign = w.campaign().id;
    let start = w.campaign().stages[0].id;
    let login = format!("/{}/login", w.token);
    let (status, to) = w.get(&w.token, "/code.html").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(to, format!("/{}/start", w.token));
    w.send(&w.token, "/start", &[("answer", "yes")]).await;
    assert_eq!(w.get(&w.token, "/code.html").await.1, login);
    // Nobody scans it with a form.
    assert_eq!(w.send(&w.token, "/code.html", &[]).await.1, login);
    let noted = [(Scanned, campaign), (Submitted, start), (Scanned, campaign)];
    assert_eq!(about(&w), noted);

    // A phone is not in the office: the server learns why nobody saw the page.
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    let (status, page) = w.get(&w.token, "/code.html").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let stranger = Token::random();
    assert_eq!(w.get(&stranger, "/code.html").await, (status, page));
    assert_eq!(
        about(&w)[3..],
        [(Scanned, campaign), (Refused, start)],
        "{:?}",
        about(&w)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_tells_that_it_was_opened_and_followed() {
    use EventKind::*;
    let mut w = World::new().await;
    let start = w.campaign().stages[0].id;
    let id = Uuid::new_v4();
    let picture = format!("/{}", Attached::Picture(id).slug());
    let link = format!("/{}", Attached::Link(id).slug());
    let client = browser(w.port);
    let answer = client.get(w.url(&w.token, &picture)).send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "image/png");
    assert_eq!(answer.headers()["cache-control"], "no-store");
    assert!(answer.bytes().await.unwrap().starts_with(b"\x89PNG\r\n"));
    // Whether there is something is all that a program learns from the head.
    let head = client.head(w.url(&w.token, &picture)).send().await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    let (status, to) = w.get(&w.token, &link).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(to, format!("/{}/start", w.token));
    let code = format!("/{}", Attached::Code(id).slug());
    assert_eq!(w.get(&w.token, &code).await.1, to);
    let noted = [
        (AttachmentOpened, id),
        (AttachmentFollowed, id),
        (Scanned, id),
    ];
    assert_eq!(about(&w), noted);

    // Files are opened anywhere, as emails are, and the pages stay closed.
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    assert_eq!(w.get(&w.token, &picture).await.0, StatusCode::OK);
    assert_eq!(w.get(&w.token, &link).await.0, StatusCode::NOT_FOUND);
    let noted = [
        (AttachmentOpened, id),
        (AttachmentFollowed, id),
        (Refused, start),
    ];
    assert_eq!(about(&w)[3..], noted);
    for slug in [&picture, &link] {
        let stranger = w.get(&Token::random(), slug).await;
        assert_eq!(stranger, w.get(&Token::random(), "/start").await);
    }
    assert_eq!(w.events().len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_can_send_nothing_but_the_signal() {
    let mut w = World::new().await;
    let neutral = w.content("<h1>Nothing here</h1>");
    w.state.sites[0].neutral = Some(Neutral::Page { page: neutral });
    w.apply().await;
    let answer = browser(w.port).get(w.url(&w.token, "/start")).send().await;
    let answer = answer.unwrap();
    let policy = answer.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_string();
    let allowed = format!("; connect-src {}", w.url(&w.token, "/activity.txt"));
    assert!(policy.starts_with("default-src 'none'; "), "{policy}");
    assert!(policy.ends_with(&allowed), "{policy}");
    let page = answer.text().await.unwrap();
    let (before, script) = page.split_once("<script>").unwrap();
    assert_eq!(before, "<h1>Questions</h1>");
    assert!(script.ends_with("</script>"), "{script}");
    assert!(!script.contains(&w.token.to_string()));
    let answer = raw(w.port, "GET", &format!("/{}/start", Token::random()), HOST);
    assert!(
        !answer.contains("script>") && !answer.contains("connect-src"),
        "{answer}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn getting_to_the_end_is_noted_once() {
    use EventKind::*;
    let mut w = World::new().await;
    let again = w.content("<h1>Login</h1><p>{{ message }}</p>");
    let message = "Enter your password.".to_string();
    let c = w.campaign();
    c.stages[1].again = Some(again);
    c.stages[1].rules = vec![rule("password", Test::Empty, Then::AskAgain { message })];
    c.stages[2].fields.clear();
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    w.send(&token, "/start", &[("answer", "yes")]).await;
    w.send(&token, "/login", &[("user", "jan")]).await;
    let fields = [("user", "jan"), ("password", "secret")];
    w.send(&token, "/login", &fields).await;
    // Links stay open here.
    w.send(&token, "/start", &[("answer", "no")]).await;
    w.send(&token, "/login", &fields).await;
    let expected = [
        (Submitted, "start"),
        (Submitted, "login"),
        (AskedAgain, "login"),
        (Submitted, "login"),
        (Finished, "end"),
        (Submitted, "start"),
        (Submitted, "login"),
    ];
    assert_eq!(did(&w), list(&expected));
    for (e, details) in w.events() {
        assert_eq!(
            details.fields.is_empty(),
            e.kind != Submitted,
            "{:?}",
            e.kind
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_last_page_a_link_shows_only_that_page() {
    use EventKind::*;
    let mut w = World::new().await;
    w.campaign().close_links = true;
    w.campaign().stages[2].fields.clear();
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    let to = |slug: &str| (StatusCode::SEE_OTHER, format!("/{token}/{slug}"));
    let fields = [("user", "jan"), ("password", "secret")];
    w.send(&token, "/start", &[("answer", "yes")]).await;
    // Until then everybody can go back.
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
    assert_eq!(w.send(&token, "/login", &fields).await, to("end"));
    let before = w.events().len();
    for _ in 0..2 {
        for slug in ["", "/start", "/login", "/nothing"] {
            assert_eq!(w.get(&token, slug).await, to("end"), "{slug}");
        }
        assert_eq!(
            w.send(&token, "/start", &[("answer", "no")]).await,
            to("end")
        );
        assert_eq!(w.send(&token, "/login", &fields).await, to("end"));
        assert_eq!(w.get(&token, "/end").await.1, "<h1>End</h1>");
        w.restart().await;
    }
    let events = did(&w);
    assert_eq!(
        events[before..],
        list(&[(Visited, "end"), (Visited, "end")])
    );

    // Operators try the pages out as often as they like.
    let tester = Token::parse(&w.tester.to_string()).unwrap();
    for _ in 0..2 {
        w.send(&tester, "/start", &[("answer", "yes")]).await;
        w.send(&tester, "/login", &fields).await;
        assert_eq!(w.get(&tester, "/login").await.0, StatusCode::OK);
    }
    // Somebody opened the links again.
    w.campaign().close_links = false;
    w.apply().await;
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_on_the_last_page_can_still_be_sent() {
    use EventKind::*;
    let mut w = World::new().await;
    let c = w.campaign();
    c.close_links = true;
    c.stages.pop();
    w.apply().await;
    let token = Token::parse(&w.token.to_string()).unwrap();
    w.send(&token, "/start", &[("answer", "yes")]).await;
    assert_eq!(w.get(&token, "/login").await.1, "<h1>Login</h1>");
    let fields = [("user", "jan"), ("password", "secret")];
    let sent = w.send(&token, "/login", &fields).await;
    assert_eq!(sent, (StatusCode::SEE_OTHER, format!("/{token}/login")));
    // The page is the end, and what is sent now is not kept.
    w.send(&token, "/login", &fields).await;
    let expected = [
        (Submitted, "start"),
        (Visited, "login"),
        (Submitted, "login"),
        (Finished, "login"),
    ];
    assert_eq!(did(&w), list(&expected));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_link_leads_to_the_address_at_the_end() {
    use EventKind::*;
    let mut w = World::new().await;
    let to = "https://intranet.example.com/thanks";
    let c = w.campaign();
    c.close_links = true;
    c.redirect = Some(to.into());
    c.stages[0].rules = vec![rule("answer", Test::Empty, Then::Finish)];
    w.apply().await;
    let after_form = (StatusCode::OK, format!("0; url={to}"));
    assert_eq!(w.send(&w.token, "/start", &[]).await, after_form);
    for slug in ["", "/start", "/end"] {
        let away = (StatusCode::SEE_OTHER, to.to_string());
        assert_eq!(w.get(&w.token, slug).await, away, "{slug}");
    }
    assert_eq!(w.send(&w.token, "/start", &[]).await, after_form);
    let mut expected = vec![(Submitted, "start"), (Finished, "-")];
    expected.extend([(Visited, "-"); 3]);
    assert_eq!(did(&w), list(&expected));
}

#[tokio::test(flavor = "multi_thread")]
async fn links_of_ended_campaigns_are_not_wrong() {
    let many: Vec<Token> = (0..20).map(|_| Token::random()).collect();
    let mut w = World::with(&many).await;
    let site = w.state.sites[0].id;
    // The first one ends, another one at the same address goes on.
    let token = Token::random();
    w.add_campaign(HOST, w.port, &[person(&token, false)]);
    w.state.sites.pop();
    w.state.campaigns[1].site = site;
    w.apply().await;
    w.state.campaigns.remove(0);
    w.apply().await;
    let neutral = w.get(&Token::random(), "/start").await;
    for _ in 0..2 {
        for old in &many {
            assert_eq!(w.get(old, "/start").await, neutral);
        }
        let report = w.apply().await;
        // The one from before is the only one.
        assert!(report.sites[0].wrong_links <= 1, "{report:?}");
        assert_eq!(report.sites[0].probed, None);
        w.restart().await;
    }
    assert_eq!(w.get(&token, "/start").await.0, StatusCode::OK);
    for _ in 0..12 {
        w.get(&Token::random(), "/start").await;
    }
    let report = w.apply_until(|r| r.sites[0].wrong_links > 0).await;
    assert!(report.sites[0].probed.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_left_after_the_end() {
    let mut w = World::new().await;
    let mut somebody = person(&w.token, false);
    let name = "Rumpelstiltskin".to_string();
    somebody.values = [("first_name".to_string(), name.clone())].into();
    // Many more people, so that they fill whole pages of the database.
    let mut people = vec![somebody];
    people.extend((0..500).map(|n| {
        let mut p = person(&Token::random(), false);
        p.values = [("last_name".to_string(), format!("Nightingale{n}"))].into();
        p
    }));
    let list = w.content(serde_json::to_string(&people).unwrap());
    w.campaign().people = list;
    w.apply().await;
    w.send(&w.token, "/start", &[("answer", "yes")]).await;
    let folder = w.folder.path().to_path_buf();
    let left = |what: &str| {
        loop {
            let files = std::fs::read_dir(&folder).unwrap();
            let files: std::io::Result<Vec<_>> =
                files.map(|f| std::fs::read(f.unwrap().path())).collect();
            match files {
                Ok(files) => {
                    let mut files = files.iter();
                    return files.any(|f| f.windows(what.len()).any(|w| w == what.as_bytes()));
                }
                // The database just took in its log, so what was there is in another file now.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => panic!("{e}"),
            }
        }
    };
    let all = [&name, "Nightingale", "<h1>Questions", "<h1>Login"];
    for what in all {
        assert!(left(what), "{what} was never there");
    }

    // The campaign ends, and the server gets the last results.
    let events = w.events();
    let last = events.last().unwrap().0.number;
    w.state.campaigns.clear();
    w.apply().await;
    let up_to = last;
    w.talk
        .as_mut()
        .unwrap()
        .say(&ServerMessage::Received { up_to })
        .await;
    eventually("everything is delivered", async || w.events().is_empty()).await;
    for what in all {
        assert!(!left(what), "{what}");
    }
    let campaign = events[0].0.campaign.to_string();
    eventually("nor what somebody did", async || !left(&campaign)).await;
    // Neither does a restart bring anything back.
    w.agent.take().unwrap().stop().await;
    for what in all {
        assert!(!left(what), "{what}");
    }
}

/// A form for the first page, of which the last part is still to come.
fn begin_form(w: &World) -> TcpStream {
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    let begin = format!(
        "POST /{}/start HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\
         Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 10\r\n\
         Expect: 100-continue\r\n\r\n",
        w.token
    );
    tcp.write_all(begin.as_bytes()).unwrap();
    let mut said = [0; 25];
    // Now the agent waits for the form.
    tcp.read_exact(&mut said).unwrap();
    assert_eq!(&said, b"HTTP/1.1 100 Continue\r\n\r\n");
    tcp.write_all(b"answe").unwrap();
    tcp
}

fn end_form(mut tcp: TcpStream) -> String {
    tcp.write_all(b"r=yes").unwrap();
    let mut answer = String::new();
    tcp.read_to_string(&mut answer).unwrap();
    answer
}

/// As long as this is there, nothing gets to the agent's disk.
fn write_elsewhere(w: &World) -> rusqlite::Connection {
    let other = rusqlite::Connection::open(w.folder.path().join("agent.db")).unwrap();
    other.busy_timeout(Duration::from_secs(5)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    other
}

/// How many rows a table of the agent has.
fn rows(w: &World, table: &str) -> i64 {
    let db = rusqlite::Connection::open(w.folder.path().join("agent.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let count = format!("SELECT count(*) FROM {table}");
    db.query_row(&count, [], |r| r.get(0)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_from_outside_is_no_scan() {
    let mut w = World::new().await;
    w.only_from(&["192.0.2.0/24"]);
    w.apply().await;
    let (status, _) = w.send(&w.token, "/code.html", &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let start = w.campaign().stages[0].id;
    assert_eq!(about(&w), [(EventKind::Refused, start)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_form_on_its_way_is_not_kept_after_the_end() {
    let mut w = World::new().await;
    w.campaign().close_links = true;
    // Whoever gets to the last page is done.
    w.campaign().stages[2].fields.clear();
    w.apply().await;
    let slow = begin_form(&w);
    w.send(&w.token, "/start", &[("answer", "no")]).await;
    let to = w.send(&w.token, "/login", &[("user", "jan")]).await.1;
    assert_eq!(to, format!("/{}/end", w.token));
    let before = did(&w);
    assert_eq!(before.last().unwrap().0, EventKind::Finished);
    let answer = end_form(slow).to_lowercase();
    assert!(answer.starts_with("http/1.1 303"), "{answer}");
    assert!(answer.contains(&format!("location: {to}\r\n")), "{answer}");
    assert_eq!(did(&w), before);
}

/// Neither for people whose visits wait to be written down, nor for a state before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_does_not_wait_for_the_disk() {
    let mut w = World::new().await;
    let other = write_elsewhere(&w);
    let visit = browser(w.port).get(w.url(&w.token, "/start")).send();
    let visit = tokio::spawn(visit);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(w.get(&w.token, "").await.0, StatusCode::SEE_OTHER);
    let better = w.content("<h1>Better questions</h1>");
    w.campaign().stages[0].page = better;
    w.send_state().await;
    w.campaign().serve = false;
    w.send_state().await;
    let start = Instant::now();
    while w.get(&w.token, "").await.0 != StatusCode::NOT_FOUND {
        assert!(start.elapsed() < Duration::from_secs(2), "still served");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!visit.is_finished(), "nothing had to wait");

    // It counts as done only when it outlasts a restart.
    other.execute_batch("ROLLBACK").unwrap();
    let report = w.answer_until(|_| true).await;
    assert!(report.may_serve.is_empty(), "{report:?}");
    w.restart().await;
    assert_eq!(w.get(&w.token, "").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn old_pages_outlast_a_restart_until_new_ones_are_here() {
    let mut w = World::new().await;
    let questions = |text: &str| (StatusCode::OK, format!("<h1>{text}</h1>"));
    for (number, text) in ["Better questions", "The best questions"]
        .iter()
        .enumerate()
    {
        let new = w.content(format!("<h1>{text}</h1>"));
        w.campaign().stages[0].page = new;
        w.send_state().await;
        let talk = w.talk.as_mut().unwrap();
        // After a restart it asked once more for the one before.
        while talk.asked().await != [new.sha256] {}
        let version = w.state.version;
        talk.report(|r| r.applied == Some(version)).await;
        // It never gets it, and its machine starts again.
        for _ in 0..=number {
            w.restart().await;
            assert_eq!(w.get(&w.token, "/start").await, questions("Questions"));
        }
    }
    w.apply().await;
    let now = w.get(&w.token, "/start").await;
    assert_eq!(now, questions("The best questions"));
    // Three pages and the list of people.
    eventually("the old page is deleted", async || rows(&w, "blobs") == 4).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_page_is_fetched_again_also_when_the_disk_was_full() {
    let mut w = World::new().await;
    w.agent.take().unwrap().stop().await;
    let page = w.campaign().stages[0].page.sha256;
    let db = w.refuse("DELETE ON blobs");
    let damage = "UPDATE blobs SET data = x'00' WHERE sha256 = ?1";
    assert_eq!(db.execute(damage, [page.as_bytes()]).unwrap(), 1);
    w.start_again().await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::NOT_FOUND);
    let talk = w.talk.as_mut().unwrap();
    assert_eq!(talk.asked().await, [page]);
    db.execute_batch("DROP TRIGGER full").unwrap();
    let data = w.contents[page.as_bytes().as_slice()].clone();
    w.talk.as_mut().unwrap().blob(&data).await;
    w.answer_until(|r| r.sites[0].problem.is_none()).await;
    assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
}

/// Some mail systems change the letters of a link. Browsers compare them exactly.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_in_capital_letters_can_tell_that_somebody_is_active() {
    let w = World::new().await;
    let link = |slug: &str| {
        let token = w.token.to_string().to_uppercase();
        format!("http://{HOST}:{}/{token}{slug}", w.port)
    };
    let browser = browser(w.port);
    let answer = browser.get(link("/start")).send().await.unwrap();
    let policy = answer.headers()["content-security-policy"].clone();
    let policy = policy.to_str().unwrap();
    let signal = link("/activity.txt");
    assert!(policy.ends_with(&format!(" {signal}")), "{policy}");
    let told = browser.post(signal).send().await.unwrap();
    assert_eq!(told.status(), StatusCode::NO_CONTENT);
    assert_eq!(w.events().last().unwrap().0.kind, EventKind::Active);
}

#[tokio::test(flavor = "multi_thread")]
async fn endless_headers_are_cut_off() {
    let mut w = World::new().await;
    w.options.header_time = Duration::from_secs(5);
    w.restart().await;
    let mut tcp = TcpStream::connect(here(w.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let begin = format!("GET / HTTP/1.1\r\nHost: {HOST}\r\nCookie: ");
    tcp.write_all(begin.as_bytes()).unwrap();
    // Not finished, and more than any browser sends.
    let _ = tcp.write_all(&[b'a'; 100_000]);
    let mut answer = [0; 12];
    tcp.read_exact(&mut answer).expect("it waits for more");
    assert_eq!(&answer, b"HTTP/1.1 431");

    // A few old cookies are no problem.
    let cookies = "a".repeat(20_000);
    let request = browser(w.port).get(w.url(&w.token, "/start"));
    let answer = request.header("cookie", cookies).send().await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_key_is_deleted_as_soon_as_that_works() {
    let mut w = World::new().await;
    let token = Token::random();
    w.add_campaign("mail.example.com", free_port(), &[person(&token, false)]);
    w.state.sites[1].tls = Some(Tls::Issued { chain: None });
    w.apply_until(|_| true).await;
    assert_eq!(rows(&w, "keys"), 1);
    let db = w.refuse("DELETE ON keys");
    w.state.sites.pop();
    w.state.campaigns.pop();
    w.apply().await;
    assert_eq!(rows(&w, "keys"), 1);
    db.execute_batch("DROP TRIGGER full").unwrap();
    eventually("the key is gone", async || rows(&w, "keys") == 0).await;
}

/// `net.ipv6.bindv6only` can only be changed for a whole network, so this runs in one of its own.
#[test]
fn ipv4_works_also_where_the_system_keeps_it_apart() {
    const INSIDE: &str = "SIPHON_TEST_IN_OWN_NETWORK";
    if std::env::var_os(INSIDE).is_some() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        return runtime.block_on(async {
            let w = World::new().await;
            assert!(TcpListener::bind(("0.0.0.0", w.port)).is_err(), "not open");
            assert_eq!(w.get(&w.token, "/start").await.0, StatusCode::OK);
        });
    }
    let own_network = |script: &str| {
        let mut command = Command::new("unshare");
        command.args(["-rn", "sh", "-c", script]);
        command.arg(std::env::current_exe().unwrap());
        command.env(INSIDE, "1").output()
    };
    let prepare = "sysctl -qw net.ipv6.bindv6only=1 && ip link set lo up";
    if !own_network(prepare).is_ok_and(|done| done.status.success()) {
        eprintln!("not checked: this system allows no networks of one's own");
        return;
    }
    let name = "ipv4_works_also_where_the_system_keeps_it_apart";
    let done = own_network(&format!("{prepare} && exec \"$0\" --exact {name}")).unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(done.status.success(), "{said}");
}
