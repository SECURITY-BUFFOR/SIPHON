//! Limits on password guessing: attempts per username are capped per client address and window,
//! a correct password resets that count, and guessing from one address does not lock the account
//! owner out from another.

mod common;

use std::sync::Arc;

use common::*;
use http::{Method, StatusCode};
use serde_json::json;

async fn attempt(app: &TestApp, from: &str, username: &str, password: &str) -> StatusCode {
    let mut c = app.client();
    c.call(
        Method::POST,
        "/api/v1/auth/login/",
        Some(json!({"username": username, "password": password})),
        &[("x-forwarded-for", &format!("198.51.100.250, {from}"))],
    )
    .await
    .0
}

#[tokio::test]
async fn password_guessing_is_limited() {
    let mut app = TestApp::new().await;
    // Behind a reverse proxy that reports the client address.
    let mut settings = (*app.ctx.settings).clone();
    settings.use_x_forwarded_for = true;
    app.ctx.settings = Arc::new(settings);
    let (name, pw) = app.user(false).await;
    let tag = siphon_crypto::hash::random_hex(2);
    let attacker = format!("203.0.113.{}", u8::from_str_radix(&tag[..2], 16).unwrap());
    let owner = "192.0.2.10";

    // A correct password clears earlier failures.
    for _ in 0..9 {
        assert_eq!(
            attempt(&app, &attacker, &name, "wrong").await,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(attempt(&app, &attacker, &name, &pw).await, StatusCode::OK);

    // Ten attempts in a row from one address: further ones from there are refused, even with the
    // right password and in other spellings of the username.
    for _ in 0..10 {
        assert_eq!(
            attempt(&app, &attacker, &name, "wrong").await,
            StatusCode::BAD_REQUEST
        );
    }
    for (user, password) in [
        (name.as_str(), "wrong"),
        (&name, &pw),
        (&name.to_uppercase(), &pw),
    ] {
        assert_eq!(
            attempt(&app, &attacker, user, password).await,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
    // The owner, elsewhere, still logs in.
    assert_eq!(attempt(&app, owner, &name, &pw).await, StatusCode::OK);

    // Unknown usernames are limited the same way (no hint that the account does not exist).
    let ghost = format!("ghost-{tag}");
    for _ in 0..10 {
        assert_eq!(
            attempt(&app, &attacker, &ghost, "x").await,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        attempt(&app, &attacker, &ghost, "x").await,
        StatusCode::TOO_MANY_REQUESTS
    );

    // Guessing spread over many addresses stops at the per-account limit (100 per window):
    // each address contributes at most 10 attempts.
    let (spread, spw) = app.user(false).await;
    for a in 0..10 {
        for _ in 0..10 {
            assert_eq!(
                attempt(&app, &format!("198.18.{a}.1"), &spread, "wrong").await,
                StatusCode::BAD_REQUEST
            );
        }
    }
    assert_eq!(
        attempt(&app, "198.18.99.1", &spread, &spw).await,
        StatusCode::TOO_MANY_REQUESTS
    );

    // Other accounts are unaffected.
    let (other, opw) = app.user(false).await;
    assert_eq!(attempt(&app, &attacker, &other, &opw).await, StatusCode::OK);
}
