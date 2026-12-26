//! Scripts with an API token: everything a script needs works with only the
//! `Authorization: Bearer` header (no session cookie, no CSRF token), including multipart
//! requests, while form posts that rely on the session cookie still need the CSRF token.

mod common;

use common::*;
use http::StatusCode;
use serde_json::json;

/// Any protected address that takes a POST; the body does not matter here.
const PROTECTED: &str = "/api/v1/users/self/notifications/readall";

#[tokio::test]
async fn scripts_work_with_an_api_token() {
    let app = TestApp::new().await;
    let (name, pw) = app.user(false).await;
    // Creating a token is a sensitive operation: it needs a fresh password confirmation.
    let mut browser = app.sign_in(&name, &pw).await;
    let create = json!({"name": "script"});
    let (s, body) = browser
        .post("/api/v1/users/self/apitokens", create.clone())
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{body}");
    let mut browser = app.confirmed(&name, &pw).await;
    let (s, tok) = browser.post("/api/v1/users/self/apitokens", create).await;
    assert_eq!(s, StatusCode::CREATED, "{tok}");

    let mut script = app.client();
    script.bearer = Some(tok["token"].as_str().unwrap().to_string());
    let (s, me) = script.get("/api/v1/users/self").await;
    assert_eq!(s, StatusCode::OK, "{me}");

    // A form post with only the token, as from curl (no cookies kept between requests).
    script.cookies.clear();
    let (s, body) = script.upload(PROTECTED, "file", "x.txt", b"x").await;
    assert!(s.is_success(), "{s} {body}");

    // A form post that relies on the session cookie needs the CSRF token, also when the browser
    // adds `Basic` credentials of a password-protected proxy by itself.
    let mut forged = app.client();
    forged.cookies = browser.cookies.clone();
    forged.cookies.remove("siphon_csrf");
    let (s, body) = forged.upload(PROTECTED, "file", "x.txt", b"x").await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{body}");
    let (s, body) = forged
        .upload_with(
            PROTECTED,
            "file",
            "x.txt",
            b"x",
            &[("authorization", "Basic cHJveHk6cGFzc3dvcmQ=")],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{body}");
    let (s, body) = browser.upload(PROTECTED, "file", "x.txt", b"x").await;
    assert!(s.is_success(), "{s} {body}");

    // A wrong token is refused outright; it never falls back to the session cookie.
    let mut wrong = app.client();
    wrong.cookies = browser.cookies.clone();
    wrong.cookies.remove("siphon_csrf");
    wrong.bearer = Some("siphon_bm90LWEtdG9rZW4=".into());
    let (s, body) = wrong.upload(PROTECTED, "file", "x.txt", b"x").await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{body}");
}
