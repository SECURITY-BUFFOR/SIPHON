//! The kill switch, and deleting an engagement with its evidence.

use std::time::Duration;

use http::StatusCode;
use serde_json::json;

mod common;
use common::*;

#[tokio::test]
async fn anyone_in_the_company_can_stop_but_only_operators_resume() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let url = |end: &str| format!("/api/v1/engagements/{id}/{end}");
    let mut viewer = app.member(acme, &["viewer"]).await;
    let mut operator = app.member(acme, &["operator"]).await;

    let (status, first) = viewer
        .post(
            &url("stop"),
            json!({"reason": "Service desk is overloaded"}),
        )
        .await;
    assert_eq!(
        (status, first["state"].as_str()),
        (StatusCode::OK, Some("stopped")),
        "{first}"
    );
    let (_, me) = viewer.get("/api/v1/users/self").await;
    assert_eq!(first["stopped_by"]["id"], me["id"]);
    let (status, second) = operator.post(&url("stop"), json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["stopped_at"], first["stopped_at"]);
    assert_eq!(second["stop_reason"], "Service desk is overloaded");

    let resume = |reason: &str| json!({"reason": reason});
    assert_eq!(
        viewer.post(&url("resume"), resume("ok")).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, body) = operator.post(&url("resume"), resume("  ")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["reason"].is_array(), "{body}");
    let (_, now) = operator
        .post(&url("resume"), resume("Agreed with J. Nowak"))
        .await;
    assert_eq!(now["state"], "running", "{now}");
    assert_eq!(now["stop_reason"], json!(null));

    let mut admin = app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.resumed")
        .await;
    assert_eq!(log["results"].as_array().unwrap().len(), 1);
    assert_eq!(log["results"][0]["data"]["reason"], "Agreed with J. Nowak");
}

#[tokio::test]
async fn strangers_cannot_stop_or_even_see_it() {
    let app = TestApp::new().await;
    let (acme, other) = (app.company("Acme").await, app.company("Other").await);
    let id = app.engagement(acme).await;
    let mut stranger = app.member(other, &["operator"]).await;
    let url = format!("/api/v1/engagements/{id}");
    for answer in [
        stranger.post(&format!("{url}/stop"), json!({})).await,
        stranger
            .post(&format!("{url}/resume"), json!({"reason": "x"}))
            .await,
        stranger
            .delete_with(&url, json!({"name": "Spring test"}))
            .await,
    ] {
        assert_eq!(answer.0, StatusCode::NOT_FOUND);
    }
}

#[tokio::test]
async fn stopping_twice_at_once_keeps_one_time_and_one_entry() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let url = format!("/api/v1/engagements/{id}/stop");
    let mut one = app.member(acme, &["viewer"]).await;
    let mut two = app.member(acme, &["operator"]).await;
    let (a, b) = tokio::join!(
        one.post(&url, json!({"reason": "one"})),
        two.post(&url, json!({"reason": "two"}))
    );
    assert_eq!((a.0, b.0), (StatusCode::OK, StatusCode::OK));
    assert_eq!(a.1["stopped_at"], b.1["stopped_at"]);
    assert_eq!(a.1["stop_reason"], b.1["stop_reason"]);
    let mut admin = app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.stopped")
        .await;
    assert_eq!(log["results"].as_array().unwrap().len(), 1, "{log}");
}

#[tokio::test]
async fn only_administrators_delete_and_only_with_the_name() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let kept = app.engagement(acme).await;
    let url = format!("/api/v1/engagements/{id}");
    let mut operator = app.member(acme, &["operator"]).await;
    let name = operator.get(&url).await.1["name"].clone();
    assert_eq!(
        operator.delete_with(&url, json!({"name": name})).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, _) = operator
        .upload(&format!("{url}/authorizations"), "file", "second.pdf", b"x")
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let mut admin = app.admin().await;
    for wrong in [json!({"name": "wrong"}), json!({})] {
        let (status, body) = admin.delete_with(&url, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["name"].is_array(), "{body}");
    }
    assert_eq!(app.stored_file_count().await, 3);
    assert_eq!(
        admin.delete_with(&url, json!({"name": name})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(admin.get(&url).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.stored_file_count().await, 1);
    let (status, _) = admin.get(&format!("/api/v1/engagements/{kept}")).await;
    assert_eq!(status, StatusCode::OK);
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.deleted")
        .await;
    let entry = &log["results"][0];
    assert_eq!(entry["subject"]["name"], name);
    assert_eq!(entry["data"]["company"], "Acme");
    assert_eq!(entry["data"]["files"], 2);
}

#[tokio::test]
async fn deleting_needs_a_recent_sign_in() {
    let app = TestApp::with(|s| s.sensitive_operation_timeout = Duration::from_secs(2)).await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut admin = app.admin().await;
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let url = format!("/api/v1/engagements/{id}");
    let (status, body) = admin
        .delete_with(&url, json!({"name": "Spring test"}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "reauth-required", "{body}");
    assert_eq!(admin.get(&url).await.0, StatusCode::OK);
}

#[tokio::test]
async fn no_reason_keeps_it_running() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let long = "x".repeat(600);
    for (body, shown) in [
        (
            json!({"reason": "Too\nmany\tcalls"}),
            json!("Too many calls"),
        ),
        (json!({"reason": long}), json!("x".repeat(500))),
        (json!({"reason": 5}), json!(null)),
        (json!([]), json!(null)),
    ] {
        let id = app.engagement(acme).await;
        let mut viewer = app.member(acme, &["viewer"]).await;
        let url = format!("/api/v1/engagements/{id}/stop");
        let (status, e) = viewer.post(&url, body).await;
        assert_eq!(status, StatusCode::OK, "{e}");
        assert_eq!(e["state"], "stopped", "{e}");
        assert_eq!(e["stop_reason"], shown);
    }
    // A script that sends nothing at all.
    let id = app.engagement(acme).await;
    let mut viewer = app.member(acme, &["viewer"]).await;
    let token = viewer.cookies["siphon_csrf"].clone();
    let url = format!("/api/v1/engagements/{id}/stop");
    let (status, _, _) = viewer
        .call(http::Method::POST, &url, None, &[("x-csrftoken", &token)])
        .await;
    assert_eq!(status, StatusCode::OK);
}
