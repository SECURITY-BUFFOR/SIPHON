//! SIPHON's own certificate authority, and HTTPS without a reverse proxy.

mod common;

use chrono::{Days, Utc};
use common::{TEST_BACKUP_KEY, TestApp};
use reqwest::tls::{Certificate, TlsInfo};
use serde_json::json;
use siphon_core::{AppContext, backup, local_ca};
use siphon_http::Running;
use x509_parser::prelude::*;

async fn https_server() -> (TestApp, Running) {
    let app = TestApp::with(|s| s.local_tls = true).await;
    let any_port = "127.0.0.1:0".parse().unwrap();
    let running = siphon_http::start(app.ctx.clone(), any_port).await.unwrap();
    (app, running)
}

/// A client that trusts exactly this authority, as a machine with only the public ones does not.
fn client(authority: Option<&str>) -> reqwest::Client {
    let roots = authority.map(|pem| Certificate::from_pem(pem.as_bytes()).unwrap());
    reqwest::Client::builder()
        .tls_certs_only(roots)
        .tls_info(true)
        .build()
        .unwrap()
}

/// A signing request for `host`, made by somebody who wants more than that.
fn request(host: &str, authority: bool) -> Vec<u8> {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new([host.to_string()]).unwrap();
    if authority {
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    }
    params.serialize_request(&key).unwrap().der().to_vec()
}

fn der(pem: &str) -> Vec<u8> {
    parse_x509_pem(pem.as_bytes()).unwrap().1.contents
}

#[tokio::test]
async fn the_server_answers_https_with_its_own_certificate() {
    let (app, running) = https_server().await;
    let base = format!("https://localhost:{}", running.addr().port());
    let health = format!("{base}/api/public/utils/healthcheck");
    let error = client(None).get(&health).send().await.unwrap_err();
    assert!(error.is_connect(), "{error:?}");

    let authority = local_ca::certificate(&app.ctx).await.unwrap();
    let client = client(Some(&authority));
    assert_eq!(client.get(&health).send().await.unwrap().status(), 200);
    let (name, password) = app.user(false).await;
    let answer = client
        .post(format!("{base}/api/v1/auth/login"))
        .header("content-type", "application/json")
        .body(json!({"username": name, "password": password}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    let cookies = answer.headers().get_all("set-cookie");
    let mut cookies = cookies.iter().map(|c| c.to_str().unwrap());
    let session = cookies.find(|c| c.starts_with("siphon_session=")).unwrap();
    assert!(session.contains("; Secure"), "{session}");

    let shown = client
        .get(format!("{base}/api/public/utils/local-ca.pem"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(shown, authority);
    running.stop().await;
    assert!(client.get(&health).send().await.is_err());
}

#[tokio::test]
async fn the_authority_and_the_pin_stay() {
    let app = TestApp::new().await;
    let again = AppContext::init((*app.ctx.settings).clone()).await.unwrap();
    let (a, b) = tokio::join!(
        local_ca::certificate(&app.ctx),
        local_ca::certificate(&again)
    );
    let authority = a.unwrap();
    assert_eq!(b.unwrap(), authority);
    let (a, b) = tokio::join!(
        local_ca::server_identity(&app.ctx),
        local_ca::server_identity(&again)
    );
    let pin = a.unwrap().pin;
    assert_eq!(b.unwrap().pin, pin);
    assert!(pin.starts_with("sha256//") && pin.len() == 52, "{pin}");

    let file = app.dir().join("backup");
    backup::create(&app.ctx, &file, None).await.unwrap();
    let new = TestApp::with_keys_of(&app).await;
    assert_ne!(local_ca::certificate(&new.ctx).await.unwrap(), authority);
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(local_ca::certificate(&new.ctx).await.unwrap(), authority);
    assert_eq!(local_ca::server_identity(&new.ctx).await.unwrap().pin, pin);
}

#[tokio::test]
async fn a_request_gets_only_the_name_it_was_checked_for() {
    let app = TestApp::new().await;
    let greedy = request("bank.example", true);
    let issued = local_ca::issue(&app.ctx, &greedy, "portal.example.com")
        .await
        .unwrap();
    let days = (issued.not_after - Utc::now()).num_days();
    assert!((88..=90).contains(&days), "{days}");

    let certificate = der(&issued.chain);
    let (_, certificate) = X509Certificate::from_der(&certificate).unwrap();
    assert!(!certificate.is_ca());
    let names = certificate.subject_alternative_name().unwrap().unwrap();
    assert_eq!(
        names.value.general_names,
        [GeneralName::DNSName("portal.example.com")]
    );
    assert!(!certificate.subject().to_string().contains("bank.example"));
    let authority = der(&local_ca::certificate(&app.ctx).await.unwrap());
    let (_, authority) = X509Certificate::from_der(&authority).unwrap();
    assert!(
        certificate
            .verify_signature(Some(authority.public_key()))
            .is_ok()
    );
    // The people a page is meant for can look at its certificate.
    assert!(
        !certificate
            .issuer()
            .to_string()
            .to_lowercase()
            .contains("siphon")
    );

    let mut damaged = request("portal.example.com", false);
    *damaged.last_mut().unwrap() ^= 1;
    for bad in [damaged, b"nonsense".to_vec()] {
        let error = local_ca::issue(&app.ctx, &bad, "portal.example.com").await;
        assert_eq!(error.unwrap_err().status, 400);
    }
}

#[tokio::test]
async fn keys_are_never_shown() {
    let app = TestApp::new().await;
    local_ca::server_identity(&app.ctx).await.unwrap();
    let (ca, tls): (Vec<u8>, Vec<u8>) =
        siphon_db::sqlx::query_as("SELECT ca_key, tls_key FROM instance")
            .fetch_one(&app.ctx.db.pool)
            .await
            .unwrap();
    assert!(siphon_crypto::is_encrypted(&ca) && siphon_crypto::is_encrypted(&tls));
    let shown = app
        .client()
        .download("/api/public/utils/local-ca.pem")
        .await;
    let shown = String::from_utf8(shown).unwrap();
    assert!(shown.contains("BEGIN CERTIFICATE") && !shown.contains("PRIVATE"));
}

#[tokio::test]
async fn it_renews_itself() {
    let (app, running) = https_server().await;
    let authority = local_ca::certificate(&app.ctx).await.unwrap();
    let url = format!(
        "https://localhost:{}/api/public/utils/healthcheck",
        running.addr().port()
    );
    let seen = async || {
        let answer = client(Some(&authority)).get(&url).send().await.unwrap();
        let info = answer.extensions().get::<TlsInfo>().unwrap();
        info.peer_certificate().unwrap().to_vec()
    };
    let first = seen().await;
    let now = Utc::now();
    running
        .renew_certificate(now + Days::new(50))
        .await
        .unwrap();
    assert_eq!(seen().await, first);
    running
        .renew_certificate(now + Days::new(61))
        .await
        .unwrap();
    assert_ne!(seen().await, first);
    running.stop().await;
}
