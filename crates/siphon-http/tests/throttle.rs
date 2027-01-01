//! Limits on password guessing: attempts per username are capped per client address and window,
//! a correct password resets that count, and guessing from one address does not lock the account
//! owner out from another.

mod common;

use std::sync::Arc;

use common::*;
use http::{Method, StatusCode};
use serde_json::json;
use siphon_db::sqlx;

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

/// A server behind a reverse proxy that reports the client address.
async fn behind_a_proxy() -> TestApp {
    TestApp::with(|s| s.use_x_forwarded_for = true).await
}

/// Whoever has one IPv6 connection can take another address for every try.
#[tokio::test]
async fn a_whole_ipv6_network_counts_as_one_client() {
    let app = behind_a_proxy().await;
    let (name, password) = app.user(false).await;
    for n in 1..=10 {
        let from = format!("2001:db8:77:1::{n}");
        let status = attempt(&app, &from, &name, "wrong").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let same = attempt(&app, "2001:db8:77:1:ab::1", &name, &password).await;
    assert_eq!(same, StatusCode::TOO_MANY_REQUESTS);
    let other = attempt(&app, "2001:db8:77:2::1", &name, &password).await;
    assert_eq!(other, StatusCode::OK);

    // The same IPv4 address in two spellings.
    for n in 0..10 {
        let from = ["192.0.2.177", "::ffff:192.0.2.177"][n % 2];
        let status = attempt(&app, from, &name, "wrong").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let same = attempt(&app, "192.0.2.177", &name, &password).await;
    assert_eq!(same, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn proxies_can_add_the_port_of_the_client() {
    let app = behind_a_proxy().await;
    let (name, password) = app.user(false).await;
    for (one, other) in [
        ("203.0.113.177", "203.0.113.178"),
        ("[2001:db8:78:1::1]", "[2001:db8:78:2::1]"),
    ] {
        for port in 50_000..50_010 {
            let status = attempt(&app, &format!("{one}:{port}"), &name, "wrong").await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{one}");
        }
        let same = attempt(&app, one, &name, &password).await;
        assert_eq!(same, StatusCode::TOO_MANY_REQUESTS, "{one}");
        // Not everybody behind the proxy is meant.
        let other = attempt(&app, &format!("{other}:443"), &name, &password).await;
        assert_eq!(other, StatusCode::OK, "{one}");
    }
}

/// Every try takes a while and a lot of memory, whatever the name is.
#[tokio::test]
async fn one_client_cannot_try_out_any_number_of_names() {
    let app = behind_a_proxy().await;
    let (name, password) = app.user(false).await;
    let from = "198.51.100.77";
    // Right passwords do not count: a whole company can have one address.
    for _ in 0..5 {
        assert_eq!(attempt(&app, from, &name, &password).await, StatusCode::OK);
    }
    let names: Vec<String> = (0..200).map(|n| format!("nobody-{n}")).collect();
    for some in names.chunks(20) {
        let tries = some.iter().map(|name| attempt(&app, from, name, "x"));
        for status in futures_util::future::join_all(tries).await {
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
    }
    let more = attempt(&app, from, "nobody-else", "x").await;
    assert_eq!(more, StatusCode::TOO_MANY_REQUESTS);
    let other = attempt(&app, "198.51.100.78", &name, &password).await;
    assert_eq!(other, StatusCode::OK);
}

#[tokio::test]
async fn one_client_cannot_ask_for_any_number_of_new_passwords() {
    let app = behind_a_proxy().await;
    app.ctx
        .config
        .set_db_values([("FORGOT_PASSWORD_ENABLED", json!(true))]);
    let ask = async |from: &str, n: usize| {
        let body = json!({"email": format!("nobody-{n}@example.com")});
        let header = [("x-forwarded-for", from)];
        let mut client = app.client();
        let url = "/api/v1/auth/forgot-password";
        let answer = client.call(Method::POST, url, Some(body), &header);
        answer.await.0
    };
    for n in 0..20 {
        assert_eq!(ask("198.51.100.87", n).await, StatusCode::OK);
    }
    let more = ask("198.51.100.87", 20).await;
    assert_eq!(more, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(ask("198.51.100.88", 21).await, StatusCode::OK);
}

/// Somebody who signs in often, such as a program, does not lock themselves out.
#[tokio::test]
async fn right_passwords_do_not_use_up_the_attempts_of_an_account() {
    let app = behind_a_proxy().await;
    let (name, password) = app.user(false).await;
    for _ in 0..101 {
        let status = attempt(&app, "192.0.2.77", &name, &password).await;
        assert_eq!(status, StatusCode::OK);
    }
}

/// The database takes `İ` and `i` for the same letter.
#[tokio::test]
async fn all_spellings_of_a_name_count_together() {
    let app = behind_a_proxy().await;
    let (name, _) = app.user(false).await;
    let name = format!("{name}-I");
    sqlx::query("UPDATE users SET username = $1 WHERE username || '-I' = $1")
        .bind(&name)
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let other = name.replace('I', "\u{130}");
    let same: bool = sqlx::query_scalar("SELECT lower($1) = lower($2)")
        .bind(&name)
        .bind(&other)
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert!(same);
    for _ in 0..10 {
        attempt(&app, "192.0.2.78", &other, "wrong").await;
    }
    let status = attempt(&app, "192.0.2.78", &name, "wrong").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
