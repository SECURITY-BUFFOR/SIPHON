//! Certificates of web addresses: issued by SIPHON's own authority, or uploaded by the operator.

mod common;

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::scripted::{Scripted, eventually};
use common::*;
use http::StatusCode;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, PublicKeyData, date_time_ymd,
};
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;
use serde_json::{Value, json};
use siphon_core::tasks;
use siphon_db::sqlx;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::AgentMessage;
use siphon_protocol::state::Tls;
use uuid::Uuid;

const HOST: &str = "portal.example.com";
/// As SIPHON's own authority issues them.
const DAYS: i64 = 90;
/// Long enough for something that should not happen at all.
const WHILE: Duration = Duration::from_millis(300);

/// What SIPHON keeps about one certificate.
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    csr: Option<Vec<u8>>,
    private_key: Option<Vec<u8>>,
    chain: Option<String>,
    not_after: Option<DateTime<Utc>>,
}

type KeptRow = (
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<String>,
    Option<DateTime<Utc>>,
);

struct World {
    app: TestApp,
    company: Uuid,
    engagement: Uuid,
    agent: Uuid,
    key: SigningKey,
    operator: Client,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, key) = app.agent("Agent 1").await;
    let operator = app.member(company, &["operator"]).await;
    World {
        app,
        company,
        engagement,
        agent,
        key,
        operator,
    }
}

impl World {
    fn url(&self, end: &str) -> String {
        format!("/api/v1/engagements/{}/addresses{end}", self.engagement)
    }

    /// A new HTTPS address.
    async fn new_address(&mut self, host: &str, port: u16) -> Uuid {
        let body = json!({"agent": self.agent, "host": host, "port": port});
        let (status, made) = self.operator.post(&self.url(""), body).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        made["id"].as_str().unwrap().parse().unwrap()
    }

    /// One from before, which has its certificate from SIPHON.
    async fn address(&mut self, host: &str, port: u16) -> Uuid {
        let id = self.new_address(host, port).await;
        self.app.make_old(id).await;
        id
    }

    /// What people see about one address's certificate.
    async fn shown(&mut self, address: Uuid) -> Value {
        let (_, all) = self.operator.get(&self.url("")).await;
        let all = all.as_array().unwrap().clone();
        let id = address.to_string();
        let one = all.iter().find(|a| a["id"] == id).expect("no address");
        one["certificate"].clone()
    }

    async fn kept(&self, address: Uuid) -> Option<Kept> {
        let row: Option<KeptRow> = sqlx::query_as(
            "SELECT csr, private_key, chain, not_after FROM certificates WHERE web_address_id = $1",
        )
        .bind(address)
        .fetch_optional(&self.app.ctx.db.pool)
        .await
        .unwrap();
        row.map(|(csr, private_key, chain, not_after)| Kept {
            csr,
            private_key,
            chain,
            not_after,
        })
    }

    async fn upload(&mut self, address: Uuid, chain: &str, key: &str) -> (StatusCode, Value) {
        let files = [
            ("chain", "chain.pem", chain.as_bytes()),
            ("key", "key.pem", key.as_bytes()),
        ];
        let path = self.url(&format!("/{address}/certificate"));
        self.operator.put_files(&path, &files).await
    }

    /// The reason an upload was refused.
    async fn refusal(&mut self, address: Uuid, chain: &str, key: &str) -> String {
        let (status, v) = self.upload(address, chain, key).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        let (_, reasons) = v.as_object().unwrap().iter().next().unwrap();
        reasons[0].as_str().unwrap().to_string()
    }

    async fn change(&mut self, address: Uuid, body: Value) -> Value {
        let (status, v) = self
            .operator
            .patch(&self.url(&format!("/{address}")), body)
            .await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }
}

/// A signing request for `host`, with a fresh key, as an agent sends it.
fn request(host: &str) -> (KeyPair, Vec<u8>) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new([host.to_string()]).unwrap();
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, host);
    let csr = params.serialize_request(&key).unwrap().der().to_vec();
    (key, csr)
}

/// An authority of somebody else, for example a company's own: its certificate and its signer.
fn authority() -> (String, Issuer<'static, KeyPair>) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new([]).unwrap();
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "Acme Issuing CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let pem = params.self_signed(&key).unwrap().pem();
    let issuer = Issuer::from_ca_cert_pem(&pem, key).unwrap();
    (pem, issuer)
}

fn signed_by(issuer: &Issuer<'_, KeyPair>, host: &str, over: bool) -> (String, String) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new([host.to_string()]).unwrap();
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, host);
    if over {
        params.not_before = date_time_ymd(2020, 1, 1);
        params.not_after = date_time_ymd(2021, 1, 1);
    }
    let certificate = params.signed_by(&key, issuer).unwrap();
    (certificate.pem(), key.serialize_pem())
}

/// A certificate for `host` from an authority of its own, and its key, both PEM.
fn issued(host: &str, over: bool) -> (String, String) {
    signed_by(&authority().1, host, over)
}

/// The names a certificate is for.
fn names(chain: &str) -> Vec<String> {
    let der = CertificateDer::from_pem_slice(chain.as_bytes()).unwrap();
    let (_, parsed) = x509_parser::parse_x509_certificate(&der).unwrap();
    let names = parsed.subject_alternative_name().unwrap().unwrap();
    names
        .value
        .general_names
        .iter()
        .map(|n| n.to_string())
        .collect()
}

/// Whether a certificate is for the public key of this key pair.
fn is_for(chain: &str, key: &KeyPair) -> bool {
    let der = CertificateDer::from_pem_slice(chain.as_bytes()).unwrap();
    let (_, parsed) = x509_parser::parse_x509_certificate(&der).unwrap();
    parsed.public_key().raw == key.subject_public_key_info()
}

#[tokio::test]
async fn a_local_certificate_is_issued_for_the_agent_that_asks() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    assert_eq!(w.shown(address).await["status"], "waiting");
    let server = w.app.listen().await;
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    let state = agent.state(w.agent).await;
    assert_eq!(state.sites[0].tls, Some(Tls::Issued { chain: None }));

    let (key, csr) = request(HOST);
    let ask = AgentMessage::CertificateRequest { site: address, csr };
    agent.say(&ask).await;
    let state = agent.state(w.agent).await;
    let Some(Tls::Issued { chain: Some(chain) }) = &state.sites[0].tls else {
        panic!("no certificate: {:?}", state.sites[0].tls);
    };
    assert_eq!(names(chain), [format!("DNSName({HOST})")]);
    assert!(is_for(chain, &key), "not for the agent's own key");
    assert!(!chain.is_empty());

    let shown = w.shown(address).await;
    assert_eq!(shown["status"], "ready");
    let not_after: DateTime<Utc> = shown["not_after"].as_str().unwrap().parse().unwrap();
    assert!((not_after - Utc::now() - TimeDelta::days(DAYS)).abs() < TimeDelta::hours(1));

    // The agent's own key stays on the agent.
    let kept = w.kept(address).await.unwrap();
    assert!(kept.csr.is_some(), "kept for renewing");
    assert_eq!(kept.private_key, None);
    let body = key.serialize_pem().lines().nth(1).unwrap().to_string();
    assert!(!kept.chain.unwrap().contains(&body));
}

#[tokio::test]
async fn only_the_agent_of_an_address_gets_its_certificate() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let own = w.new_address("own.example.com", 8444).await;
    let (other, other_key) = w.app.agent("Agent 2").await;
    let server = w.app.listen().await;
    let (_, csr) = request(HOST);
    let ask = |site| AgentMessage::CertificateRequest {
        site,
        csr: csr.clone(),
    };

    // Another agent asks for this address.
    let (mut stranger, _) = Scripted::connect(&w.app, server.addr(), other, &other_key).await;
    stranger.say(&ask(address)).await;
    stranger.listen_for(WHILE).await;
    assert_eq!(w.kept(address).await, None);

    // An address that nobody has, and one whose certificate the operator uploads.
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    agent.say(&ask(Uuid::new_v4())).await;
    agent.say(&ask(own)).await;
    agent.listen_for(WHILE).await;
    assert_eq!(w.kept(own).await.and_then(|k| k.chain), None);

    // Its own address still works.
    agent.say(&ask(address)).await;
    eventually("issued", async || {
        w.kept(address).await.is_some_and(|k| k.chain.is_some())
    })
    .await;
}

#[tokio::test]
async fn an_uploaded_certificate_is_checked() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    let (_, other_key) = issued(HOST, false);
    let (elsewhere, elsewhere_key) = issued("other.example.com", false);
    let (over, over_key) = issued(HOST, true);
    let locked =
        "-----BEGIN ENCRYPTED PRIVATE KEY-----\nAAAA\n-----END ENCRYPTED PRIVATE KEY-----\n"
            .to_string();
    let nothing = "hello".to_string();
    for (what, chain, key, says) in [
        ("another key", &chain, &other_key, "does not belong"),
        ("another name", &elsewhere, &elsewhere_key, HOST),
        ("over", &over, &over_key, "ended"),
        ("locked", &chain, &locked, "password"),
        ("nothing", &nothing, &key, "cannot be read"),
    ] {
        let said = w.refusal(address, chain, key).await;
        assert!(said.contains(says), "{what}: {said}");
        assert_eq!(w.shown(address).await["status"], "waiting", "{what}");
        assert_eq!(w.kept(address).await, None, "{what}");
    }

    // The one that is right is taken.
    let (status, v) = w.upload(address, &chain, &key).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["certificate"]["status"], "ready");
    assert!(w.kept(address).await.unwrap().chain.is_some());
}

/// SIPHON made them once. Browsers warn about those, so nobody gets a new one.
#[tokio::test]
async fn a_new_address_waits_for_its_certificate() {
    let mut w = world().await;
    let address = w.new_address(HOST, 8443).await;
    let shown = w.shown(address).await;
    assert_eq!(
        (&shown["kind"], &shown["status"]),
        (&json!("own"), &json!("waiting"))
    );
    let server = w.app.listen().await;
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    assert_eq!(agent.state(w.agent).await.sites, []);
    let (chain, key) = issued(HOST, false);
    assert_eq!(w.upload(address, &chain, &key).await.0, StatusCode::OK);
    let state = agent.state(w.agent).await;
    assert_eq!(state.sites[0].tls, Some(Tls::Own { chain, key }));

    let url = w.url("");
    let body =
        json!({"agent": w.agent, "host": "b.example.com", "port": 1, "certificate": "local"});
    let (status, v) = w.operator.post(&url, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["certificate"][0].as_str().unwrap().contains("Upload"));
    let url = w.url(&format!("/{address}"));
    let (status, v) = w
        .operator
        .patch(&url, json!({"certificate": "local"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}

#[tokio::test]
async fn a_certificate_from_before_stays_until_it_is_replaced() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (other, _) = w.app.agent("Agent 2").await;
    for change in [
        json!({"port": 9443, "neutral_content": "<h1>Gone</h1>"}),
        json!({"certificate": "local"}),
        json!({"agent": other}),
    ] {
        let v = w.change(address, change).await;
        assert_eq!(v["certificate"]["kind"], "local", "{v}");
    }
    let (chain, key) = issued(HOST, false);
    let (_, v) = w.upload(address, &chain, &key).await;
    assert_eq!(v["certificate"]["kind"], "own", "{v}");

    // SIPHON makes none for another name.
    let address = w.address("old.example.com", 8444).await;
    let v = w.change(address, json!({"host": "new.example.com"})).await;
    assert_eq!(
        (&v["certificate"]["kind"], &v["certificate"]["status"]),
        (&json!("own"), &json!("waiting")),
        "{v}"
    );
}

#[tokio::test]
async fn a_certificate_that_browsers_do_not_know_is_named() {
    let mut w = world().await;
    let address = w.new_address(HOST, 8443).await;
    let (ca, issuer) = authority();
    let (leaf, key) = signed_by(&issuer, HOST, false);
    let (_, v) = w.upload(address, &format!("{leaf}{ca}"), &key).await;
    assert_eq!(v["certificate"]["status"], "ready");
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("No public authority"), "{problem}");

    // As `openssl req -x509` makes them: signed by themselves, and as an authority.
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new([HOST.to_string()]).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let own = params.self_signed(&key).unwrap().pem();
    let (_, v) = w.upload(address, &own, &key.serialize_pem()).await;
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(problem.starts_with("No public authority"), "{problem}");
}

#[tokio::test]
async fn a_certificate_needs_an_https_address() {
    let mut w = world().await;
    let address = w.address(HOST, 8080).await;
    w.change(address, json!({"https": false})).await;
    let (chain, key) = issued(HOST, false);
    let said = w.refusal(address, &chain, &key).await;
    assert!(said.contains("HTTPS"), "{said}");
    assert_eq!(w.kept(address).await, None);
    assert_eq!(w.shown(address).await["status"], "none");
}

/// Waits until a query of this test's database waits for a lock of `change`, and then commits it.
async fn commit_when_awaited(pool: &sqlx::PgPool, change: sqlx::Transaction<'_, sqlx::Postgres>) {
    eventually("somebody waits", async || {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
             WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(pool)
        .await
        .unwrap()
    })
    .await;
    change.commit().await.unwrap();
}

#[tokio::test]
async fn a_local_certificate_never_replaces_an_uploaded_one() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (_, csr) = request(HOST);
    // An upload that is just being written when the agent asks for a local certificate.
    let ctx = w.app.ctx.clone();
    let pool = &ctx.db.pool;
    let mut upload = pool.begin().await.unwrap();
    for change in [
        "UPDATE web_addresses SET certificate = 'own' WHERE id = $1",
        "INSERT INTO certificates (web_address_id, private_key, chain) VALUES ($1, '\\x01', 'own')",
    ] {
        let done = sqlx::query(change).bind(address).execute(&mut *upload);
        done.await.unwrap();
    }
    let (asked, ()) = tokio::join!(
        siphon_core::certificates::requested(&ctx, w.agent, address, &csr),
        commit_when_awaited(pool, upload),
    );
    asked.unwrap();
    let kept = w.kept(address).await.unwrap();
    assert_eq!(kept.chain.as_deref(), Some("own"));
    assert_eq!(kept.private_key, Some(vec![1]));
}

#[tokio::test]
async fn a_certificate_for_a_name_that_just_changed_is_refused() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    let ctx = w.app.ctx.clone();
    let pool = &ctx.db.pool;
    let mut change = pool.begin().await.unwrap();
    sqlx::query("UPDATE web_addresses SET host = 'other.example.com' WHERE id = $1")
        .bind(address)
        .execute(&mut *change)
        .await
        .unwrap();
    let ((status, v), ()) = tokio::join!(
        w.upload(address, &chain, &key),
        commit_when_awaited(pool, change),
    );
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(w.kept(address).await, None);
    assert_eq!(w.shown(address).await["kind"], "local");
}

#[tokio::test]
async fn a_chain_without_its_intermediate_is_accepted_with_a_warning() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (ca, issuer) = authority();
    let (leaf, key) = signed_by(&issuer, HOST, false);
    let (status, v) = w.upload(address, &leaf, &key).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["certificate"]["status"], "ready");
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("intermediate"), "{problem}");

    let whole = format!("{leaf}{ca}");
    let (status, v) = w.upload(address, &whole, &key).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(!problem.contains("intermediate"), "{problem}");
}

#[tokio::test]
async fn a_certificate_with_an_old_kind_of_name_is_accepted_with_a_warning() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new([]).unwrap();
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, HOST);
    let (ca, issuer) = authority();
    let leaf = params.signed_by(&key, &issuer).unwrap().pem();
    let key = key.serialize_pem();
    let (status, v) = w.upload(address, &format!("{leaf}{ca}"), &key).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("alternative name"), "{problem}");
    // Both at once.
    let (_, v) = w.upload(address, &leaf, &key).await;
    let problem = v["certificate"]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("alternative name"), "{problem}");
    assert!(problem.contains("intermediate"), "{problem}");
}

#[tokio::test]
async fn a_removed_agent_gets_no_certificate() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let mut admin = w.app.admin().await;
    let url = format!("/api/v1/agents/{}", w.agent);
    let (status, v) = admin.delete_with(&url, json!({"name": "Agent 1"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    let (_, csr) = request(HOST);
    siphon_core::certificates::requested(&w.app.ctx, w.agent, address, &csr)
        .await
        .unwrap();
    assert_eq!(w.kept(address).await, None);
}

#[tokio::test]
async fn the_uploaded_key_is_sealed_and_never_shown() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    let (status, v) = w.upload(address, &chain, &key).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!v.to_string().contains("PRIVATE KEY"), "{v}");
    let sealed = w.kept(address).await.unwrap().private_key.unwrap();
    let body = key.lines().nth(1).unwrap();
    assert!(!String::from_utf8_lossy(&sealed).contains(body));
    assert_eq!(w.app.ctx.cipher.dec_str(&sealed).unwrap(), key);

    // The agent gets it, nobody else.
    let server = w.app.listen().await;
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    let state = agent.state(w.agent).await;
    let wanted = Tls::Own {
        chain: chain.clone(),
        key: key.clone(),
    };
    assert_eq!(state.sites[0].tls, Some(wanted));
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    assert!(!log.to_string().contains("PRIVATE KEY"), "{log}");
    let codes: Vec<&str> = log["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    assert_eq!(codes[0], "address.certificate.changed");
}

#[tokio::test]
async fn it_renews_in_time() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let server = w.app.listen().await;
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    agent.state(w.agent).await;
    let (_, csr) = request(HOST);
    let ask = AgentMessage::CertificateRequest { site: address, csr };
    agent.say(&ask).await;
    agent.state(w.agent).await;
    let first = w.kept(address).await.unwrap();

    // Still plenty of time: nothing happens.
    let task = "renew_certificates";
    assert_eq!(
        tasks::run_task(&w.app.ctx, task).await.unwrap(),
        "0 renewed"
    );
    assert_eq!(w.kept(address).await.unwrap(), first);

    // Less than a third of the lifetime left.
    sqlx::query("UPDATE certificates SET not_after = now() + interval '10 days'")
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(
        tasks::run_task(&w.app.ctx, task).await.unwrap(),
        "1 renewed"
    );
    let now = w.kept(address).await.unwrap();
    let not_after = now.not_after.unwrap();
    assert!((not_after - Utc::now() - TimeDelta::days(DAYS)).abs() < TimeDelta::hours(1));
    assert_ne!(now.chain, first.chain, "a new certificate");
    assert_eq!(now.csr, first.csr, "for the same key");

    // The agent hears of it without asking again.
    let state = agent.state(w.agent).await;
    let Some(Tls::Issued { chain: Some(sent) }) = &state.sites[0].tls else {
        panic!("no certificate");
    };
    assert_eq!(Some(sent), now.chain.as_ref());
}

#[tokio::test]
async fn plain_http_forgets_the_certificate() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    assert_eq!(w.upload(address, &chain, &key).await.0, StatusCode::OK);
    assert!(w.kept(address).await.unwrap().private_key.is_some());

    let v = w.change(address, json!({"https": false})).await;
    assert_eq!(v["certificate"]["status"], "none");
    assert_eq!(w.kept(address).await, None, "the uploaded key is gone");
    // And back again: SIPHON makes none.
    let v = w.change(address, json!({"https": true})).await;
    assert_eq!(v["certificate"]["kind"], "own");
    assert_eq!(v["certificate"]["status"], "waiting");
}

#[tokio::test]
async fn only_operators_upload_certificates() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    let path = w.url(&format!("/{address}/certificate"));
    let files = [
        ("chain", "chain.pem", chain.as_bytes()),
        ("key", "key.pem", key.as_bytes()),
    ];
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let (status, v) = viewer.put_files(&path, &files).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    let beta = w.app.company("Beta").await;
    let mut stranger = w.app.member(beta, &["operator"]).await;
    let (status, v) = stranger.put_files(&path, &files).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(w.operator.put_files(&path, &files).await.0, StatusCode::OK);
}

#[tokio::test]
async fn one_file_may_hold_both() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let (chain, key) = issued(HOST, false);
    let both = format!("{key}{chain}");
    let path = w.url(&format!("/{address}/certificate"));
    let files = [("chain", "both.pem", both.as_bytes())];
    let (status, v) = w.operator.put_files(&path, &files).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["certificate"]["status"], "ready");
}

#[tokio::test]
async fn another_name_needs_another_certificate() {
    let mut w = world().await;
    let address = w.address(HOST, 8443).await;
    let server = w.app.listen().await;
    let (mut agent, _) = Scripted::connect(&w.app, server.addr(), w.agent, &w.key).await;
    agent.state(w.agent).await;
    let (_, csr) = request(HOST);
    let ask = AgentMessage::CertificateRequest { site: address, csr };
    agent.say(&ask).await;
    agent.state(w.agent).await;
    let v = w.change(address, json!({"host": "new.example.com"})).await;
    assert_eq!(v["certificate"]["status"], "waiting");
    // Nothing is there until it has one.
    assert_eq!(agent.state(w.agent).await.sites, []);

    // An uploaded one goes as well, with its key.
    let (chain, key) = issued("new.example.com", false);
    assert_eq!(w.upload(address, &chain, &key).await.0, StatusCode::OK);
    let v = w.change(address, json!({"host": "mail.example.com"})).await;
    assert_eq!(v["certificate"]["status"], "waiting");
    assert_eq!(w.kept(address).await, None);
}
