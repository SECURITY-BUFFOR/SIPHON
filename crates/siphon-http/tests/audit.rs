//! The audit log over HTTP: it stays readable, and says when somebody changed it.

use http::StatusCode;
use serde_json::json;
use siphon_core::audit::{self, Event};
use siphon_db::sqlx;

mod common;
use common::*;

const VERIFY: &str = "/api/v1/utils/auditlog/verify";

#[tokio::test]
async fn deleting_an_account_keeps_the_log_valid_and_readable() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let (status, user) = admin
        .post(
            "/api/v1/users",
            json!({"username": "jan", "password": "First-Pass-123!"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{user}");
    let path = format!("/api/v1/users/{}", user["id"].as_str().unwrap());
    assert_eq!(admin.delete(&path).await.0, StatusCode::NO_CONTENT);

    let (status, report) = admin.get(VERIFY).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["first_bad"], json!(null));
    assert!(report["entries"].as_i64().unwrap() >= 2);
    assert_eq!(report["head"].as_str().unwrap().len(), 64);
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=user.deleted").await;
    assert_eq!(log["results"][0]["subject"]["name"], "jan", "{log}");
}

#[tokio::test]
async fn a_changed_entry_is_reported() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    sqlx::query("UPDATE audit_log SET event = 'auth.logout' WHERE seq = 1")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let (status, report) = admin.get(VERIFY).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&report["ok"], &report["first_bad"]),
        (&json!(false), &json!(1))
    );

    let (name, password) = app.user(false).await;
    let mut other = app.sign_in(&name, &password).await;
    assert_eq!(other.get(VERIFY).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_required_entry_that_cannot_be_written_is_an_error() {
    let app = TestApp::new().await;
    audit::record_required(&app.ctx, Event::SettingsChanged, None, None, json!({}))
        .await
        .unwrap();
    sqlx::query("ALTER TABLE audit_log RENAME TO audit_log_gone")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let refused =
        audit::record_required(&app.ctx, Event::SettingsChanged, None, None, json!({})).await;
    assert_eq!(refused.unwrap_err().status, 500);
    // The ordinary kind only writes the failure to the program's log.
    audit::record(&app.ctx, Event::SettingsChanged, None, None, json!({})).await;
}
