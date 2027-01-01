//! End-to-end smoke tests against a real PostgreSQL database.

use http::{Method, StatusCode, header};
use serde_json::json;

mod common;
use common::*;

#[tokio::test]
async fn healthcheck_and_public_settings() {
    let app = TestApp::new().await;
    let mut c = app.client();
    let (status, body) = c.get("/api/public/utils/healthcheck/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["database"], json!(true));
    assert_eq!(body["migrations"], json!(true));

    let (status, body) = c.get("/api/public/utils/settings/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["auth_providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["type"] == "local")
    );
    assert!(
        body.get("instance_tags").is_none(),
        "anonymous payload must not include authenticated settings"
    );

    let (status, body) = c.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], json!("not_authenticated"));
}

#[tokio::test]
async fn the_agent_can_be_downloaded() {
    let programs = tempfile::tempdir().unwrap();
    let program = programs.path().join("siphon-agent-x86_64");
    std::fs::write(&program, b"\x7fELF program").unwrap();
    std::fs::write(programs.path().join("notes.txt"), b"private").unwrap();
    let app = TestApp::with(|s| s.agent_dir = programs.path().into()).await;
    let mut stranger = app.client();
    let script = stranger.download("/agent/install.sh").await;
    assert!(script.starts_with(b"#!/bin/sh\n"));
    let sent = stranger.download("/agent/siphon-agent-x86_64").await;
    assert_eq!(sent, b"\x7fELF program");
    for missing in ["siphon-agent-aarch64", "notes.txt", "..%2Fsecret", "other"] {
        let (status, v) = stranger.get(&format!("/agent/{missing}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}: {v}");
    }
}

#[tokio::test]
async fn login_logout_and_sudo_flow() {
    let app = TestApp::new().await;
    let (username, password) = app.user(true).await;
    let mut c = app.client();

    let (status, body) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": "wrong"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["non_field_errors"][0],
        json!("Invalid username or password")
    );

    let (status, body) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": &password}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], json!("success"));
    assert_eq!(body["first_login"], json!(true));
    assert!(c.cookies.contains_key("siphon_session"));

    let (status, body) = c.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], json!(username));
    assert!(
        !body["scope"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "admin"),
        "superuser must not be admin before sudo"
    );

    // Sudo needs a recent re-authentication: first attempt is refused, a second login counts as re-auth.
    let (status, body) = c.post("/api/v1/users/self/admin/enable/", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], json!("reauth-required"));
    let (status, _) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": &password}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = c.post("/api/v1/users/self/admin/enable/", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body["scope"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "admin")
    );

    // Authenticated settings payload and configuration round-trip.
    let (status, body) = c.get("/api/public/utils/settings/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["instance_tags"].is_array());
    let (status, body) = c
        .patch(
            "/api/v1/utils/configuration/",
            json!({"FORGOT_PASSWORD_ENABLED": true}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["FORGOT_PASSWORD_ENABLED"], json!(true));
    let (status, _) = c
        .patch(
            "/api/v1/utils/configuration/",
            json!({"FORGOT_PASSWORD_ENABLED": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = c
        .patch(
            "/api/v1/utils/configuration/",
            json!({"LOCAL_USER_AUTH_ENABLED": "no"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["LOCAL_USER_AUTH_ENABLED"].is_array());

    let (status, _) = c.post("/api/v1/auth/logout/", json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = c.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn totp_mfa_and_api_tokens() {
    let app = TestApp::new().await;
    let (username, password) = app.user(false).await;
    let mut c = app.client();
    for _ in 0..2 {
        let (status, _) = c
            .post(
                "/api/v1/auth/login/",
                json!({"username": &username, "password": &password}),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    // Register TOTP.
    let (status, begin) = c
        .post("/api/v1/users/self/mfa/register/totp/begin/", json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{begin}");
    let secret = begin["s"].as_str().unwrap().to_string();
    assert!(
        begin["qrcode"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let totp = totp_rs::TOTP::new_unchecked(
        totp_rs::Algorithm::SHA1,
        6,
        1,
        30,
        totp_rs::Secret::Encoded(secret.clone()).to_bytes().unwrap(),
        None,
        String::new(),
    );
    let (status, body) = c
        .post(
            "/api/v1/users/self/mfa/register/totp/complete/",
            json!({"code": "000000"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = c
        .post(
            "/api/v1/users/self/mfa/register/totp/complete/",
            json!({"code": totp.generate_current().unwrap()}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["method_type"], json!("totp"));
    assert_eq!(body["is_primary"], json!(true));
    let mfa_id = body["id"].as_str().unwrap().to_string();

    // Backup codes.
    let (status, codes) = c
        .post("/api/v1/users/self/mfa/register/backup/begin/", json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let backup_code = codes["backup_codes"][0].as_str().unwrap().to_string();
    let (status, body) = c
        .post(
            "/api/v1/users/self/mfa/register/backup/complete/",
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let backup_id = body["id"].as_str().unwrap().to_string();

    // API token (while re-authenticated).
    let (status, tok) = c
        .post("/api/v1/users/self/apitokens/", json!({"name": "ci"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{tok}");
    let token = tok["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("siphon_"));

    // Login now requires MFA.
    let (status, _) = c.post("/api/v1/auth/logout/", json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": &password}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], json!("mfa-required"));
    assert_eq!(body["mfa"].as_array().unwrap().len(), 2);
    let (status, _) = c.get("/api/v1/users/self/").await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "half-logged-in session must not authenticate"
    );
    let (status, body) = c
        .post(
            "/api/v1/auth/login/code/",
            json!({"id": &mfa_id, "code": "123456"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    // The current code was used to register the app.
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let (status, body) = c
        .post(
            "/api/v1/auth/login/code/",
            json!({"id": &mfa_id, "code": totp.generate(now + 30)}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], json!("success"));
    let (status, body) = c.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["is_mfa_enabled"], json!(true));

    // Backup code works once.
    let (_, _) = c.post("/api/v1/auth/logout/", json!({})).await;
    let (_, _) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": &password}),
        )
        .await;
    let (status, body) = c
        .post(
            "/api/v1/auth/login/code/",
            json!({"id": &backup_id, "code": &backup_code}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, _) = c.post("/api/v1/auth/logout/", json!({})).await;
    let (_, _) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &username, "password": &password}),
        )
        .await;
    let (status, _) = c
        .post(
            "/api/v1/auth/login/code/",
            json!({"id": &backup_id, "code": &backup_code}),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "consumed backup code must be rejected"
    );

    // Bearer token authentication, and token-forbidden operations.
    let mut t = app.client();
    t.bearer = Some(token);
    let (status, body) = t.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["username"], json!(username));
    let (status, body) = t.get("/api/v1/users/self/mfa/").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], json!("permission_denied_with_apitoken_auth"));
    let mut bad = app.client();
    bad.bearer = Some("siphon_bm90LWEtdG9rZW4=".into());
    let (status, _) = bad.get("/api/v1/users/self/").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Browsers remember it, so it must not come from a server that also answers without TLS. With a
/// certificate of SIPHON's own, it would take away the way past the browser's warning.
#[tokio::test]
async fn browsers_are_told_to_use_https_only_behind_a_proxy_with_tls() {
    for (behind_proxy, local_tls) in [(true, false), (false, true), (false, false)] {
        let app = TestApp::with(|s| {
            s.secure_cookies = behind_proxy;
            s.local_tls = local_tls;
        })
        .await;
        let page = "/api/public/utils/healthcheck";
        let (_, _, headers) = app.client().call(Method::GET, page, None, &[]).await;
        let hsts = headers.get(header::STRICT_TRANSPORT_SECURITY);
        let hsts = hsts.map(|h| h.to_str().unwrap().to_string());
        assert_eq!(hsts, behind_proxy.then(|| "max-age=31536000".to_string()));
    }
}

#[tokio::test]
async fn csrf_and_security_headers() {
    let app = TestApp::new().await;
    let mut c = app.client();
    let (status, _, headers) = c.call(Method::GET, "/", None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let csp = headers
        .get(header::CONTENT_SECURITY_POLICY)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("'nonce-"));
    assert_eq!(headers.get(header::X_FRAME_OPTIONS).unwrap(), "SAMEORIGIN");
    assert!(headers.get("permissions-policy").is_some());
    assert!(c.cookies.contains_key("siphon_csrf"));

    // Form-encoded POST without a token is refused; JSON is exempt (CORS never allows it cross-origin).
    let (status, body, _) = c
        .call(
            Method::POST,
            "/api/v1/auth/logout/",
            None,
            &[("content-type", "application/x-www-form-urlencoded")],
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let token = c.cookies["siphon_csrf"].clone();
    let (status, _, _) = c
        .call(
            Method::POST,
            "/api/v1/auth/logout/",
            None,
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("x-csrftoken", token.as_str()),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = c.post("/api/v1/auth/logout/", json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
