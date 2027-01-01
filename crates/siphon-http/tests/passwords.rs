//! What a new password changes, and what somebody who knows the old one can still do.

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::reset;
use siphon_core::users::{User, UserService};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;

const LOGIN: &str = "/api/v1/auth/login";

async fn user(app: &TestApp, name: &str) -> User {
    let found = UserService::by_username(&app.ctx, name).await.unwrap();
    found.unwrap()
}

async fn sql(app: &TestApp, query: &str, id: Uuid) {
    let query = sqlx::query(query).bind(id);
    query.execute(&app.ctx.db.pool).await.unwrap();
}

async fn sign_in(app: &TestApp, name: &str, password: &str) -> (Client, Value) {
    let mut client = app.client();
    let body = json!({"username": name, "password": password});
    let (_, said) = client.post(LOGIN, body).await;
    (client, said)
}

fn allow_resets(app: &TestApp, on: bool) {
    let settings = [("FORGOT_PASSWORD_ENABLED", json!(on))];
    app.ctx.config.set_db_values(settings);
}

/// The second factor is there for the case that somebody else reads the emails.
#[tokio::test]
async fn a_link_from_an_email_gives_no_new_tries_for_the_second_factor() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let (name, _) = app.user(false).await;
    allow_resets(&app, true);
    let id = user(&app, &name).await.id;
    sql(&app, "UPDATE users SET mfa_failures = 30 WHERE id = $1", id).await;
    let token = reset::issue_token(&app.ctx, &user(&app, &name).await);
    reset::reset(&app.ctx, &id.to_string(), &token, "Chosen-By-Me-1!")
        .await
        .unwrap();
    assert_eq!(user(&app, &name).await.mfa_failures, 30);
    // An administrator unlocks the account.
    let url = format!("/api/v1/users/{id}/reset-password");
    let new = json!({"password": "From-An-Admin-1!"});
    assert_eq!(admin.post(&url, new).await.0, StatusCode::OK);
    assert_eq!(user(&app, &name).await.mfa_failures, 0);
}

#[tokio::test]
async fn a_link_to_reset_a_password_ends_with_the_address_it_went_to() {
    let app = TestApp::new().await;
    allow_resets(&app, true);
    let (name, _) = app.user(false).await;
    let id = user(&app, &name).await.id;
    let address = "UPDATE users SET email = 'old@example.com' WHERE id = $1";
    sql(&app, address, id).await;
    let token = reset::issue_token(&app.ctx, &user(&app, &name).await);
    let works = async || {
        let link = json!({"user": id, "token": token});
        let url = "/api/v1/auth/forgot-password/check";
        app.client().post(url, link).await.0 == StatusCode::OK
    };
    assert!(works().await);
    // Another way to write the same address changes nothing.
    let address = "UPDATE users SET email = 'Old@Example.com' WHERE id = $1";
    sql(&app, address, id).await;
    assert!(works().await);
    allow_resets(&app, false);
    assert!(!works().await, "switched off");
    allow_resets(&app, true);
    let address = "UPDATE users SET email = 'new@example.com' WHERE id = $1";
    sql(&app, address, id).await;
    assert!(!works().await, "another address");
}

#[tokio::test]
async fn a_sign_in_ends_when_the_password_changes_meanwhile() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let (name, password) = app.user(false).await;
    let id = user(&app, &name).await.id;
    let must = "UPDATE users SET must_change_password = true WHERE id = $1";
    sql(&app, must, id).await;
    let (mut stranger, said) = sign_in(&app, &name, &password).await;
    assert_eq!(said["status"], "password-change-required");
    let url = format!("/api/v1/users/{id}/reset-password");
    let new = json!({"password": "From-An-Admin-1!"});
    assert_eq!(admin.post(&url, new).await.0, StatusCode::OK);
    let mine = json!({"password": "Now-It-Is-Mine-1!"});
    let (status, v) = stranger
        .post(&format!("{LOGIN}/change-password"), mine)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (_, said) = sign_in(&app, &name, "From-An-Admin-1!").await;
    assert_eq!(said["status"], "password-change-required");
}

/// Hashes of old programs are renewed at a sign-in, but only if nobody changed the password.
#[tokio::test]
async fn an_old_password_does_not_come_back_as_a_better_hash() {
    let app = TestApp::new().await;
    let (name, _) = app.user(false).await;
    let id = user(&app, &name).await.id;
    let pool = &app.ctx.db.pool;
    let stored = async || {
        let row = siphon_db::users::get(pool, id).await.unwrap();
        row.unwrap().password_hash.unwrap()
    };
    let hash = stored().await;
    let renewed = siphon_db::users::replace_hash(pool, id, "outdated", "new").await;
    assert!(!renewed.unwrap());
    assert_eq!(stored().await, hash);
    let renewed = siphon_db::users::replace_hash(pool, id, &hash, "new").await;
    assert!(renewed.unwrap());
}

/// Anybody can type anything there, and the log is kept.
#[tokio::test]
async fn endless_names_do_not_fill_the_audit_log() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    for name in ["x".repeat(10_000), "a\0b".into()] {
        let (_, said) = sign_in(&app, &name, "wrong").await;
        assert_eq!(said["non_field_errors"][0], "Invalid username or password");
    }
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=auth.sign_in.failed")
        .await;
    assert!(log.to_string().len() < 3_000, "{}", log.to_string().len());
}

/// Whoever saw the code while the app was set up has nothing with it.
#[tokio::test]
async fn the_code_of_the_registration_signs_nobody_in() {
    let app = TestApp::new().await;
    let (name, password) = app.user(false).await;
    let mut client = app.confirmed(&name, &password).await;
    let register = "/api/v1/users/self/mfa/register/totp";
    let (_, begun) = client.post(&format!("{register}/begin"), json!({})).await;
    let secret = totp_rs::Secret::Encoded(begun["s"].as_str().unwrap().into());
    let sha1 = totp_rs::Algorithm::SHA1;
    let secret = secret.to_bytes().unwrap();
    let totp = totp_rs::TOTP::new_unchecked(sha1, 6, 1, 30, secret, None, String::new());
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let body = json!({"code": totp.generate(now)});
    let (status, v) = client.post(&format!("{register}/complete"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");

    let (mut client, asked) = sign_in(&app, &name, &password).await;
    let mut enter = async |at: u64| {
        let body = json!({"id": asked["mfa"][0]["id"], "code": totp.generate(at)});
        client.post(&format!("{LOGIN}/code"), body).await.0
    };
    assert_eq!(enter(now).await, StatusCode::BAD_REQUEST);
    assert_eq!(enter(now + 30).await, StatusCode::OK);
}
