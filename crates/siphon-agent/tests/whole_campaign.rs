//! One campaign from the first email to the closed review, with everything real: server, database,
//! mail server, agent and browsers. And what is left of it when the server is lost or away.

#[path = "../../siphon-http/tests/common/mod.rs"]
mod common;

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::scripted::eventually;
use common::visits::BROWSER;
use common::{Member, TEST_BACKUP_KEY, TestApp, code_in, free_port, ready};
use reqwest::StatusCode;
use serde_json::{Value, json};
use siphon_agent::enroll;
use siphon_core::{AppContext, backup, local_ca, results, sending};
use siphon_db::sqlx::{self, PgPool};
use siphon_http::Running;
use siphon_protocol::link::{Attached, CODE};
use siphon_protocol::message::logs_messages;
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::Level;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::prelude::*;
use uuid::Uuid;

/// Everything the servers of all tests here log, as detailed as `siphon serve` can.
fn server_log() -> &'static Path {
    static LOG: OnceLock<PathBuf> = OnceLock::new();
    LOG.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("siphon-log-{}", std::process::id()));
        let file = File::create(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        // It has no name any more, and goes with this program.
        let path = PathBuf::from(format!(
            "/proc/self/fd/{}",
            std::os::fd::AsRawFd::as_raw_fd(&file)
        ));
        let harmless =
            filter_fn(|about| *about.level() != Level::TRACE || !logs_messages(about.target()));
        let layer = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Arc::new(file));
        tracing_subscriber::registry()
            .with(harmless)
            .with(layer)
            .init();
        path
    })
}

/// What `siphon serve` runs.
struct Server {
    running: Running,
    end: CancellationToken,
    tasks: [JoinHandle<()>; 2],
}

impl Server {
    async fn start(ctx: &AppContext, port: u16) -> Self {
        let end = CancellationToken::new();
        let tasks = [
            tokio::spawn(sending::run(ctx.clone(), end.clone())),
            tokio::spawn(results::run(ctx.clone(), end.clone())),
        ];
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let running = siphon_http::start(ctx.clone(), addr).await.unwrap();
        Self {
            running,
            end,
            tasks,
        }
    }

    async fn stop(self) {
        self.end.cancel();
        for task in self.tasks {
            task.await.unwrap();
        }
        self.running.stop().await;
    }
}

/// The program on the machine of the agent. It ends as in a crash.
struct Program(Child);

impl Program {
    fn start(folder: &Path) -> Self {
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .open(folder.join("../log"))
            .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_siphon-agent"))
            .arg("--folder")
            .arg(folder)
            .arg("run")
            .env("RUST_LOG", "trace,tungstenite::protocol=trace")
            .stderr(log)
            .spawn();
        Self(child.unwrap())
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct World {
    w: ready::World,
    port: u16,
    server: Option<Server>,
    agent: Option<Program>,
    machine: TempDir,
    browser: reqwest::Client,
    /// Where the pages are.
    pages: u16,
}

/// A browser that trusts only SIPHON's own authority.
async fn browser(ctx: &AppContext) -> reqwest::Client {
    let pem = local_ca::certificate(ctx).await.unwrap();
    let ca = reqwest::Certificate::from_pem(pem.as_bytes()).unwrap();
    let new = reqwest::Client::builder().tls_certs_only([ca]).no_proxy();
    new.user_agent(BROWSER).build().unwrap()
}

impl World {
    /// A campaign for Anna and so many more that can be started.
    async fn new(more: usize) -> Self {
        server_log();
        let mut w = ready::World::ready(more).await;
        w.disconnect().await;
        let (port, pages) = (free_port(), free_port());
        let server = Server::start(&w.app.ctx, port).await;
        let machine = tempfile::tempdir().unwrap();
        let folder = machine.path().join("agent");
        std::fs::create_dir(&folder).unwrap();
        let mut admin = w.app.admin().await;
        let (_, new) = admin
            .post("/api/v1/agents", json!({"name": "Agent 2"}))
            .await;
        let code = code_in(new["setup"]["command"].as_str().unwrap());
        let url = format!("http://127.0.0.1:{port}");
        enroll::enroll(&folder, &url, code, None, false)
            .await
            .unwrap();
        w.agent = new["agent"]["id"].as_str().unwrap().parse().unwrap();
        let address = w.app.address(w.engagement, w.agent, "localhost", pages);
        let address = address.await;
        w.set(json!({"address": address})).await;
        let agent = Program::start(&folder);
        let browser = browser(&w.app.ctx).await;
        let w = Self {
            w,
            port,
            server: Some(server),
            agent: Some(agent),
            machine,
            browser,
            pages,
        };
        w.until_served().await;
        w
    }

    fn folder(&self) -> PathBuf {
        self.machine.path().join("agent")
    }

    /// The address answers, with the certificate it should have.
    async fn until_served(&self) {
        let url = format!("https://localhost:{}/", self.pages);
        eventually("the address answers", async || {
            self.browser.get(&url).send().await.is_ok()
        })
        .await;
    }

    async fn stop_server(&mut self) {
        self.server.take().unwrap().stop().await;
    }

    async fn start_server(&mut self) {
        self.server = Some(Server::start(&self.w.app.ctx, self.port).await);
    }

    /// The link in the newest email to this address, once there is one.
    async fn link(&self, to: &str) -> String {
        let email = || {
            let mut all = self.w.mailbox.arrived().into_iter().rev();
            all.find(|a| a.to.iter().any(|a| a.contains(to)))
        };
        eventually(&format!("an email to {to}"), async || email().is_some()).await;
        let email = email().unwrap().email.replace("=\r\n", "");
        let start = format!("https://localhost:{}/", self.pages);
        let from = email.find(&start).expect("no link in the email");
        let link = &email[from..];
        let end = link.find(|c: char| c.is_whitespace() || "\"<>)".contains(c));
        link[..end.unwrap()].to_string()
    }

    /// Where it leads in the end, and what is there.
    async fn open(&self, url: &str) -> (String, String) {
        landed(self.browser.get(url).send().await.unwrap()).await
    }

    async fn send(&self, url: &str, form: &[(&str, &str)]) -> (String, String) {
        landed(self.browser.post(url).form(form).send().await.unwrap()).await
    }

    /// Answers the questionnaire; returns where the sign-in is.
    async fn answers(&self, link: &str, missing: &str) -> String {
        let (questions, page) = self.open(link).await;
        assert!(page.contains("How many days a week"), "{page}");
        let form = [
            ("days", "1 or 2 days"),
            ("device", "Both"),
            ("missing", missing),
        ];
        let (sign_in, page) = self.send(&questions, &form).await;
        assert!(page.contains("type=\"password\""), "{page}");
        sign_in
    }

    /// Signs in, and lands on the last page.
    async fn signs_in(&self, sign_in: &str, username: &str, password: &str) {
        let form = [("username", username), ("password", password)];
        let (_, page) = self.send(sign_in, &form).await;
        assert!(page.contains(LAST), "{page}");
    }

    async fn results(&mut self) -> Value {
        let url = format!("{}/results", self.w.campaign);
        let (status, v) = self.w.operator.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    /// How many people got to each step, once it is so.
    async fn steps(&mut self, expected: &[u64]) {
        for _ in 0..600 {
            if numbers(&self.results().await) == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("not {expected:?}: {}", self.results().await);
    }

    async fn person(&mut self, email: &str) -> Value {
        let id = self.w.everybody().await[email];
        let url = format!("/api/v1/participations/{id}");
        let (status, v) = self.w.operator.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    /// Everything the agent has on its disk.
    fn on_the_agent(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for file in std::fs::read_dir(self.folder()).unwrap() {
            // One that is gone again has nothing any more.
            if let Ok(data) = std::fs::read(file.unwrap().path()) {
                all.extend(data);
            }
        }
        all
    }
}

/// On the last page of the example.
const LAST: &str = "This was a security exercise";

async fn landed(answer: reqwest::Response) -> (String, String) {
    assert_eq!(answer.status(), StatusCode::OK, "{}", answer.url());
    (answer.url().to_string(), answer.text().await.unwrap())
}

fn numbers(results: &Value) -> Vec<u64> {
    let steps = results["steps"].as_array().unwrap().iter();
    steps.map(|s| s["people"].as_u64().unwrap()).collect()
}

/// Whether this can be read somewhere in it, also in the way PostgreSQL writes bytes.
fn readable(all: &[u8], what: &str) -> bool {
    let hex: String = what.bytes().map(|b| format!("{b:02x}")).collect();
    [what, &hex].iter().any(|what| {
        let what = what.as_bytes();
        all.windows(what.len()).any(|w| w == what)
    })
}

/// All rows of all tables.
async fn database(pool: &PgPool) -> Vec<u8> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT quote_ident(tablename) FROM pg_tables WHERE schemaname = 'public'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut all = String::new();
    for table in tables {
        let sql = format!("SELECT t::text FROM {table} t");
        let rows: Vec<String> = sqlx::query_scalar(&sql).fetch_all(pool).await.unwrap();
        all.push_str(&rows.join("\n"));
    }
    all.into_bytes()
}

/// What is in a backup for somebody who has the BACKUP_KEY, but no ENCRYPTION_KEYS.
fn opened(file: &Path) -> Vec<u8> {
    let mut zipped = Vec::new();
    backup::decrypt_stream(File::open(file).unwrap(), TEST_BACKUP_KEY, &mut zipped).unwrap();
    let mut all = Vec::new();
    flate2::read::GzDecoder::new(&zipped[..])
        .read_to_end(&mut all)
        .unwrap();
    all
}

/// Shows the only password that a person gave, as their reviewer.
async fn shown(reviewer: &mut Member, campaign: &str, email: &str) -> String {
    let (status, v) = reviewer.client.get(&format!("{campaign}/review")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let mut entries = v["entries"].as_array().unwrap().iter();
    let entry = entries.find(|e| e["person"]["email"] == email).unwrap();
    assert_eq!(entry["attempts"].as_array().unwrap().len(), 1, "{entry}");
    let attempt = &entry["attempts"][0];
    let url = format!(
        "/api/v1/submissions/{}/password",
        ready::text(&attempt["submission"])
    );
    let body = json!({"position": attempt["position"]});
    let (status, v) = reviewer.client.post(&url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    ready::text(&v["password"])
}

#[tokio::test(flavor = "multi_thread")]
async fn from_the_first_email_to_the_closed_review() {
    let mut w = World::new(0).await;
    // Unlikely to be anywhere by chance.
    let (first, last, email) = ("Zdzislawa", "Tumbleweed", "zdzislawa@acme.com");
    let (answer, username, password) = ("Rumpelstiltskin", "nightingale7", "example-text-1");
    let person = json!({"email": email, "first_name": first, "last_name": last});
    w.w.person(person).await;
    let campaign = w.w.campaign.clone();
    let mut reviewer = w.w.app.member_with_mfa(w.w.company, &["reviewer"]).await;
    w.w.step("start").await;
    let link = w.link(email).await;
    w.link("anna@acme.com").await;

    let sign_in = w.answers(&link, answer).await;
    w.signs_in(&sign_in, username, password).await;
    // The link leads to the last page from now on.
    assert!(w.open(&link).await.1.contains(LAST));
    w.steps(&[2, 1, 1, 1, 1, 0]).await;

    let found = w.person(email).await;
    let given = found["given"].to_string();
    assert!(
        given.contains(answer) && given.contains(username),
        "{given}"
    );
    assert!(!found.to_string().contains(password), "{found}");
    assert_eq!(shown(&mut reviewer, &campaign, email).await, password);
    let service = ready::text(&found["passwords"][0]["service"]["id"]);
    let url = format!(
        "/api/v1/participations/{}/verdicts/{service}",
        ready::text(&found["id"])
    );
    let (status, v) = reviewer
        .client
        .put(&url, json!({"verdict": "real", "seen": 1}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.steps(&[2, 1, 1, 1, 1, 1]).await;
    let url = format!("{campaign}/review/close");
    let seen = json!({"seen": 1, "to_decide": 0});
    let (status, v) = reviewer.client.post(&url, seen).await;
    assert_eq!((status, &v["state"]), (StatusCode::OK, &json!("closed")));

    // The agent has the names for its pages, and never what somebody typed.
    let token = link.split('/').nth(3).unwrap().to_string();
    assert!(token.len() > 20, "{link}");
    let typed = [answer, username, password, token.as_str()];
    let there = w.on_the_agent();
    assert!(readable(&there, first) && readable(&there, "How many days a week"));
    for what in typed {
        assert!(!readable(&there, what), "{what} is on the agent");
    }
    w.w.step("end").await;
    eventually("the agent forgets the names", async || {
        let there = w.on_the_agent();
        !readable(&there, first) && !readable(&there, "How many days a week")
    })
    .await;
    let old = w.browser.get(&link).send().await.unwrap();
    assert_eq!(old.status(), StatusCode::NOT_FOUND);

    // Reviewers open everything as before, at any time.
    assert_eq!(shown(&mut reviewer, &campaign, email).await, password);
    let kept = results::verify(&w.w.app.ctx).await.unwrap();
    assert_eq!((kept.submissions, kept.changed.len()), (2, 0));

    // Nobody reads any of it anywhere else.
    let pool = &w.w.app.ctx.db.pool;
    let file = backup::create_in_dir(&w.w.app.ctx, "test").await.unwrap();
    let id = campaign.rsplit('/').next().unwrap();
    let places = [
        ("the database", database(pool).await, id),
        ("the backup", opened(&file), id),
        (
            "the log of the server",
            std::fs::read(server_log()).unwrap(),
            "TRACE",
        ),
        (
            "the log of the agent",
            std::fs::read(w.machine.path().join("log")).unwrap(),
            "TRACE",
        ),
        ("the agent", w.on_the_agent(), "SQLite"),
    ];
    for (place, all, known) in &places {
        assert!(readable(all, known), "{place} was not read");
        for what in typed.iter().chain(&[email, first, last]) {
            assert!(!readable(all, what), "{what} is in {place}");
        }
    }
    assert!(!readable(&std::fs::read(&file).unwrap(), id));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_and_codes_tell_who_opened_and_scanned_them() {
    let mut w = World::new(2).await;
    let email = format!("{}/email", w.w.copy);
    let (_, had) = w.w.operator.get(&email).await;
    let html = format!(
        "{}<img src=\"{{{{ qrcode }}}}\">",
        ready::text(&had["html"])
    );
    let id = Uuid::new_v4();
    let design = "<a href=\"{{ link }}\">Open</a><img src=\"{{ qrcode }}\">";
    let file = json!({"id": id, "kind": "html", "name": "Plan", "html": design});
    let body = json!({"version": had["version"], "html": html, "attachments": [file]});
    let (status, v) = w.w.operator.put(&email, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.w.step("start").await;

    let mut places = Vec::new();
    for to in ["anna@acme.com", "p1@acme.com", "p2@acme.com"] {
        let link = w.link(to).await;
        places.push(link[..link.rfind('/').unwrap()].to_string());
    }
    // One opens the file and goes on from it, one scans the code in it, one that in the email.
    let picture = format!("{}/{}", places[0], Attached::Picture(id).slug());
    let got = w.browser.get(&picture).send().await.unwrap();
    assert_eq!(got.status(), StatusCode::OK);
    assert_eq!(got.headers()["content-type"], "image/png");
    let ways = [
        Attached::Link(id).slug(),
        Attached::Code(id).slug(),
        CODE.into(),
    ];
    for (place, way) in places.iter().zip(&ways) {
        w.answers(&format!("{place}/{way}"), "").await;
    }
    w.steps(&[3, 3, 3, 3, 0, 0]).await;
    let found = w.results().await;
    assert_eq!(
        (&found["scanned"], &found["opened_a_file"]),
        (&json!(2), &json!(2))
    );
    let files = json!([{"id": id, "name": "Plan.html", "opened": 2, "followed": 2}]);
    assert_eq!(found["attachments"], files);
    let anna = w.person("anna@acme.com").await.to_string();
    assert!(anna.contains("Attachment “Plan.html” opened"), "{anna}");
    assert!(
        anna.contains("Link in the attachment “Plan.html” used"),
        "{anna}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_server_after_the_old_one_was_destroyed() {
    let mut w = World::new(1).await;
    w.w.step("start").await;
    w.w.backed_up().await;
    let link = w.link("anna@acme.com").await;
    w.link("p1@acme.com").await;
    let sign_in = w.answers(&link, "").await;
    w.steps(&[2, 1, 1, 1, 0, 0]).await;

    // Only the backup from the start is left. Meanwhile somebody signs in.
    w.stop_server().await;
    let mut files = std::fs::read_dir(&w.w.app.ctx.settings.backup_dir).unwrap();
    let file = files.next().unwrap().unwrap().path();
    w.signs_in(&sign_in, "akowalska", "example-text-1").await;
    let new = TestApp::with_keys_of(&w.w.app).await;
    let summary = backup::restore(&new.ctx, &file, TEST_BACKUP_KEY).await;
    assert_eq!(summary.unwrap()["paused_campaigns"], 1);
    let before = w.w.mailbox.arrived().len();
    w.w.operator = new.member(w.w.company, &["operator"]).await;
    w.w.app = new;
    w.start_server().await;

    // The agent finds it by itself and delivers what it still has.
    for _ in 0..600 {
        if numbers(&w.results().await)[4] == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // What the old one had since the backup is lost, and is not made up.
    w.steps(&[1, 1, 1, 0, 1, 0]).await;
    let campaign = w.w.campaign.clone();
    let mut reviewer = w.w.app.member_with_mfa(w.w.company, &["reviewer"]).await;
    let password = shown(&mut reviewer, &campaign, "anna@acme.com").await;
    assert_eq!(password, "example-text-1");
    let anna = w.person("anna@acme.com").await;
    let given = anna["given"].as_array().unwrap();
    assert_eq!(
        given.len(),
        1,
        "the answers were delivered to the old server"
    );

    // Nothing is sent until somebody says so.
    let (_, now) = w.w.operator.get(&campaign).await;
    assert_eq!(now["state"], "paused", "{now}");
    assert!(w.open(&link).await.1.contains(LAST));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(w.w.mailbox.arrived().len(), before);
    w.w.step("continue").await;
    eventually("the emails go out", async || {
        w.w.mailbox.arrived().len() == before + 2
    })
    .await;
    // The same people have the same links.
    let link = w.link("p1@acme.com").await;
    w.answers(&link, "").await;
    w.steps(&[2, 2, 2, 1, 1, 0]).await;
    let chain = siphon_db::audit::verify(&w.w.app.ctx.db.pool).await;
    assert_eq!(chain.unwrap().first_bad, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn hours_without_the_server() {
    let mut w = World::new(2).await;
    w.w.step("start").await;
    let anna = w.link("anna@acme.com").await;
    let first = w.link("p1@acme.com").await;
    let second = w.link("p2@acme.com").await;
    let sign_in = w.answers(&anna, "").await;
    w.steps(&[3, 1, 1, 1, 0, 0]).await;

    // The server goes away, and people go on.
    w.stop_server().await;
    w.signs_in(&sign_in, "akowalska", "example-text-1").await;
    let sign_in = w.answers(&first, "Nothing").await;
    // The agent crashes, and somebody starts it again. It still knows where everybody is.
    w.agent = None;
    let typed = five_hours_ago(&w.folder());
    let folder = w.folder();
    w.agent = Some(Program::start(&folder));
    w.until_served().await;
    assert!(w.open(&anna).await.1.contains(LAST));
    w.signs_in(&sign_in, "pnowak", "example-text-2").await;
    w.answers(&second, "").await;
    let pool = &w.w.app.ctx.db.pool;
    let sql = "SELECT count(*) FROM submissions";
    let there: i64 = sqlx::query_scalar(sql).fetch_one(pool).await.unwrap();
    assert_eq!(there, 1);

    // Everything arrives once, with the time when it happened.
    w.w.sql("UPDATE campaigns SET started_at = started_at - interval '1 day'")
        .await;
    w.start_server().await;
    w.steps(&[3, 3, 3, 3, 2, 0]).await;
    eventually("the agent has nothing left", async || {
        events(&w.folder()) == 0
    })
    .await;
    let there: i64 = sqlx::query_scalar(sql)
        .fetch_one(&w.w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(there, 5);
    let person = w.person("p1@acme.com").await;
    let times: Vec<DateTime<Utc>> = person["given"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| ready::text(&g["at"]).parse().unwrap())
        .collect();
    let near = |a: DateTime<Utc>, b: DateTime<Utc>| (a - b).abs() < TimeDelta::milliseconds(1);
    let [questions, password] = times[..] else {
        panic!("{person}")
    };
    let same = typed.iter().any(|at| near(*at, questions));
    assert!(same, "{questions} is not in {typed:?}");
    assert!(password - questions > TimeDelta::hours(4));
}

/// How many events wait on the agent.
fn events(folder: &Path) -> i64 {
    let db = rusqlite::Connection::open(folder.join("agent.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .unwrap()
}

/// Makes what waits on the agent older; returns the times.
fn five_hours_ago(folder: &Path) -> Vec<DateTime<Utc>> {
    let db = rusqlite::Connection::open(folder.join("agent.db")).unwrap();
    let mut all = db.prepare("SELECT number, event FROM events").unwrap();
    let all: Vec<(i64, String)> = all
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let older = |(number, event): (i64, String)| {
        let mut event: Value = serde_json::from_str(&event).unwrap();
        let at: DateTime<Utc> = ready::text(&event["at"]).parse().unwrap();
        let at = at - TimeDelta::hours(5);
        event["at"] = json!(at);
        let change = "UPDATE events SET event = ?1 WHERE number = ?2";
        db.execute(change, (event.to_string(), number)).unwrap();
        at
    };
    all.into_iter().map(older).collect()
}
