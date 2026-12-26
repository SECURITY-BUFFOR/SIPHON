//! HTTPS on the agent: certificates from SIPHON's own authority, and the operator's own.

#[path = "../../siphon-http/tests/common/mod.rs"]
mod common;

use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use common::scripted::eventually;
use common::{Client, TestApp, free_port};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use reqwest::StatusCode;
use serde_json::json;
use siphon_agent::store::Store;
use siphon_agent::{Agent, Options, enroll};
use siphon_db::sqlx;
use siphon_http::Running;
use tempfile::TempDir;
use uuid::Uuid;

const HOST: &str = "portal.example.com";

fn here(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// A real server with a running engagement, and a machine set up as its agent.
struct World {
    app: TestApp,
    engagement: Uuid,
    agent: Uuid,
    folder: TempDir,
    operator: Client,
    /// Kept so the server goes on answering.
    _server: Running,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let operator = app.member(company, &["operator"]).await;
    let server = app.listen().await;
    let mut admin = app.admin().await;
    let (_, new) = admin
        .post("/api/v1/agents", json!({"name": "Agent 1"}))
        .await;
    let code = common::code_in(new["setup"]["command"].as_str().unwrap());
    let folder = tempfile::tempdir().unwrap();
    let url = format!("http://{}", server.addr());
    enroll::enroll(folder.path(), &url, code, None, false)
        .await
        .unwrap();
    World {
        app,
        engagement,
        agent: new["agent"]["id"].as_str().unwrap().parse().unwrap(),
        folder,
        operator,
        _server: server,
    }
}

impl World {
    fn url(&self, end: &str) -> String {
        format!("/api/v1/engagements/{}/addresses{end}", self.engagement)
    }

    async fn new_address(&mut self, host: &str, port: u16) -> Uuid {
        let body = json!({"agent": self.agent, "host": host, "port": port});
        let (status, made) = self.operator.post(&self.url(""), body).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        made["id"].as_str().unwrap().parse().unwrap()
    }

    /// An HTTPS address from before, which has its certificate from SIPHON.
    async fn address(&mut self, host: &str, port: u16) -> Uuid {
        let id = self.new_address(host, port).await;
        self.app.make_old(id).await;
        id
    }

    /// The link to an address's test page.
    async fn link(&mut self, address: Uuid) -> String {
        let (_, test) = self
            .operator
            .get(&self.url(&format!("/{address}/test")))
            .await;
        test["link"].as_str().unwrap().to_string()
    }

    async fn start(&self) -> Agent {
        let options = Options {
            retry: Duration::from_millis(50)..=Duration::from_millis(200),
            ..Options::default()
        };
        Agent::start(self.folder.path(), options).await.unwrap()
    }

    /// A browser that trusts only SIPHON's own authority and finds `host` on this machine.
    async fn trusting(&self, host: &str, port: u16) -> reqwest::Client {
        let pem = siphon_core::local_ca::certificate(&self.app.ctx)
            .await
            .unwrap();
        let ca = reqwest::Certificate::from_pem(pem.as_bytes()).unwrap();
        reqwest::Client::builder()
            .resolve(host, here(port))
            .tls_certs_only([ca])
            .no_proxy()
            .build()
            .unwrap()
    }

    async fn upload(&mut self, address: Uuid, chain: &str, key: &str) -> StatusCode {
        let files = [
            ("chain", "chain.pem", chain.as_bytes()),
            ("key", "key.pem", key.as_bytes()),
        ];
        let path = self.url(&format!("/{address}/certificate"));
        let (status, v) = self.operator.put_files(&path, &files).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        status
    }
}

/// A certificate for `host` from an authority of its own, and its key, both PEM.
fn issued(host: &str) -> (String, String) {
    issued_for(host, KeyPair::generate().unwrap())
}

fn issued_for(host: &str, key: KeyPair) -> (String, String) {
    let ca_key = KeyPair::generate().unwrap();
    let mut ca = CertificateParams::new([]).unwrap();
    ca.distinguished_name = DistinguishedName::new();
    ca.distinguished_name
        .push(DnType::CommonName, "Acme Issuing CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let ca_pem = ca.self_signed(&ca_key).unwrap().pem();
    let issuer = Issuer::from_ca_cert_pem(&ca_pem, ca_key).unwrap();

    let mut params = CertificateParams::new([host.to_string()]).unwrap();
    params.distinguished_name = DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, host);
    let leaf = params.signed_by(&key, &issuer).unwrap();
    (format!("{}{ca_pem}", leaf.pem()), key.serialize_pem())
}

/// Who signed the certificate that this port answers with, as the browser sees it.
async fn issuer_at(host: &str, port: u16) -> Option<String> {
    let mut tcp = TcpStream::connect(here(port)).ok()?;
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).ok()?;
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .ok()?
    .dangerous()
    .with_custom_certificate_verifier(Arc::new(AnyCertificate))
    .with_no_client_auth();
    let mut connection = rustls::ClientConnection::new(Arc::new(config), name).ok()?;
    let mut stream = rustls::Stream::new(&mut connection, &mut tcp);
    // The handshake happens on the first write.
    use std::io::Write;
    let _ = stream.write_all(b"GET / HTTP/1.0\r\n\r\n");
    let chain = connection.peer_certificates()?;
    let (_, parsed) = x509_parser::parse_x509_certificate(chain.first()?).ok()?;
    let name = parsed.issuer().iter_common_name().next()?;
    Some(name.as_str().ok()?.to_string())
}

/// Reads whatever a site sends, to see which certificate it is; it checks nothing.
#[derive(Debug)]
struct AnyCertificate;

impl rustls::client::danger::ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end: &rustls::pki_types::CertificateDer<'_>,
        _rest: &[rustls::pki_types::CertificateDer<'_>],
        _name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_certificate_comes_by_itself() {
    let mut w = world().await;
    let port = free_port();
    let address = w.address(HOST, port).await;
    let link = w.link(address).await;
    assert!(
        link.starts_with(&format!("https://{HOST}:{port}/")),
        "{link}"
    );
    let _agent = w.start().await;
    let browser = w.trusting(HOST, port).await;

    // Nobody did anything: the agent asked and SIPHON answered.
    eventually("the page is there", async || {
        let answer = browser.get(&link).send().await;
        answer.is_ok_and(|a| a.status() == StatusCode::OK)
    })
    .await;
    let page = browser
        .get(&link)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(page.contains("Nothing typed here is kept."), "{page}");

    // The key it answers with is on the agent and nowhere else.
    let store = Store::open(w.folder.path()).unwrap();
    let key = store.key(address).unwrap().expect("no key on the agent");
    assert!(key.contains("PRIVATE KEY"), "{key}");
    let body = key.lines().nth(1).unwrap();
    let kept: Vec<(Option<Vec<u8>>, Option<String>)> =
        sqlx::query_as("SELECT private_key, chain FROM certificates")
            .fetch_all(&w.app.ctx.db.pool)
            .await
            .unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, None, "SIPHON has no key of the agent");
    assert!(!kept[0].1.as_ref().unwrap().contains(body));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uploaded_key_is_in_no_log() {
    let mut w = world().await;
    let port = free_port();
    let address = w.address(HOST, port).await;
    let (chain, key) = issued(HOST);
    w.upload(address, &chain, &key).await;
    let log = w.folder.path().join("log");
    let mut agent = std::process::Command::new(env!("CARGO_BIN_EXE_siphon-agent"))
        .arg("--folder")
        .arg(w.folder.path())
        .arg("run")
        .env("RUST_LOG", "trace,tungstenite::protocol=trace")
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    eventually("the certificate is served", async || {
        issuer_at(HOST, port).await.as_deref() == Some("Acme Issuing CA")
    })
    .await;
    agent.kill().unwrap();
    agent.wait().unwrap();
    let log = String::from_utf8_lossy(&std::fs::read(&log).unwrap()).to_string();
    assert!(log.contains("TRACE"), "{log}");
    let secret = key.lines().nth(1).unwrap();
    assert!(!log.contains(secret), "the key is in the log");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_uploaded_certificate_replaces_it_without_closing_the_port() {
    let mut w = world().await;
    let port = free_port();
    let address = w.address(HOST, port).await;
    let link = w.link(address).await;
    let _agent = w.start().await;
    let browser = w.trusting(HOST, port).await;
    eventually("served", async || {
        browser
            .get(&link)
            .send()
            .await
            .is_ok_and(|a| a.status() == StatusCode::OK)
    })
    .await;

    // Nobody is refused while the certificate changes.
    let (refused, stop) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (counting, until) = (refused.clone(), stop.clone());
    let knocking = std::thread::spawn(move || {
        while !until.load(Ordering::Relaxed) {
            if TcpStream::connect(here(port)).is_err() {
                counting.fetch_add(1, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let (chain, key) = issued(HOST);
    w.upload(address, &chain, &key).await;
    eventually("the new certificate is served", async || {
        issuer_at(HOST, port).await.as_deref() == Some("Acme Issuing CA")
    })
    .await;
    stop.store(true, Ordering::Relaxed);
    knocking.join().unwrap();
    assert_eq!(refused.load(Ordering::Relaxed), 0, "the port was closed");

    // And the pages are still there behind it.
    let any = reqwest::Client::builder()
        .resolve(HOST, here(port))
        .danger_accept_invalid_certs(true)
        .no_proxy()
        .build()
        .unwrap();
    assert_eq!(
        any.get(&link).send().await.unwrap().status(),
        StatusCode::OK
    );
}

/// ADCS and `openssl req -newkey rsa` make such keys.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_address_answers_once_its_certificate_is_uploaded() {
    let mut w = world().await;
    let port = free_port();
    let address = w.new_address(HOST, port).await;
    let _agent = w.start().await;
    let key = KeyPair::generate_rsa_for(&rcgen::PKCS_RSA_SHA256, rcgen::RsaKeySize::_3072);
    let (chain, key) = issued_for(HOST, key.unwrap());
    assert!(TcpStream::connect(here(port)).is_err(), "nothing to show");
    assert_eq!(w.upload(address, &chain, &key).await, StatusCode::OK);
    eventually("the certificate is served", async || {
        issuer_at(HOST, port).await.as_deref() == Some("Acme Issuing CA")
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_names_on_one_port_each_get_their_own() {
    let mut w = world().await;
    let port = free_port();
    let one = w.address("one.example.com", port).await;
    let two = w.address("two.example.com", port).await;
    let first = w.link(one).await;
    let second = w.link(two).await;
    let _agent = w.start().await;

    for (host, link) in [("one.example.com", &first), ("two.example.com", &second)] {
        let browser = w.trusting(host, port).await;
        eventually(host, async || {
            browser
                .get(link)
                .send()
                .await
                .is_ok_and(|a| a.status() == StatusCode::OK)
        })
        .await;
    }
    // Each name has a certificate of its own, for itself only.
    let browser = w.trusting("one.example.com", port).await;
    let crossed = browser.get(&second).send().await;
    assert!(crossed.is_err(), "one name answered for the other");

    // A name that SIPHON does not serve here gets no certificate at all.
    assert_eq!(issuer_at("three.example.com", port).await, None);
}
