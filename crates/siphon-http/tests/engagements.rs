//! Engagements: what the client authorized, and who may see and change it.

use chrono::{Days, Utc};
use http::{Method, StatusCode, header};
use serde_json::{Value, json};
use siphon_db::sqlx;
use siphon_protocol::seal;

mod common;
use common::*;

#[tokio::test]
async fn a_new_engagement_lists_what_is_missing() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let all = format!("/api/v1/companies/{acme}/engagements");
    let (status, e) = op.post(&all, json!({"name": "Spring test"})).await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    assert_eq!(e["state"], "incomplete");
    assert_eq!(
        e["missing"],
        json!([
            "domains",
            "dates",
            "approver",
            "authorization",
            "emergency_contact"
        ])
    );
    assert_eq!(e["mark"]["name"], "X-Engagement");
    assert_eq!(e["mark"]["value"].as_str().unwrap().len(), 32);
    let url = format!("/api/v1/engagements/{}", e["id"].as_str().unwrap());

    // The file first: filling in the scope afterwards does not need a second one.
    let (status, file) = op
        .upload(
            &format!("{url}/authorizations"),
            "file",
            "signed.pdf",
            b"%PDF",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{file}");
    let (_, e) = op.get(&url).await;
    assert_eq!(
        e["missing"],
        json!(["domains", "dates", "approver", "emergency_contact"])
    );
    assert_eq!(e["scope_authorization"], file["id"]);

    let (status, e) = op
        .put(
            &format!("{url}/scope"),
            json!({"domains": ["@Acme.COM ", "acme.com"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["domains"], json!(["acme.com"]));
    assert_eq!(
        e["missing"],
        json!(["dates", "approver", "emergency_contact"])
    );

    let (status, e) = op
        .patch(
            &url,
            json!({"approver": {"name": "Anna Kowalska", "role": "CISO"}}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(
        e["missing"],
        json!(["dates", "approver", "emergency_contact"])
    );
    let (_, e) = op
        .patch(&url, json!({"approver": {"contact": "anna@acme.com"}}))
        .await;
    assert_eq!(e["approver"]["name"], "Anna Kowalska");
    assert_eq!(e["missing"], json!(["dates", "emergency_contact"]));
    let desk = json!({"emergency_contact": {"name": "Service desk", "contact": "112"}});
    let (_, e) = op.patch(&url, desk).await;
    assert_eq!(e["missing"], json!(["dates"]));

    let today = Utc::now().date_naive();
    let dates = json!({"starts_on": today + Days::new(5), "ends_on": today + Days::new(9)});
    let (status, e) = op.put(&format!("{url}/scope"), dates).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(
        (&e["state"], &e["missing"]),
        (&json!("upcoming"), &json!([]))
    );

    let (_, list) = op.get(&all).await;
    assert_eq!(list[0]["state"], "upcoming");
    let running = app.engagement(acme).await;
    let (_, e) = op.get(&format!("/api/v1/engagements/{running}")).await;
    assert_eq!(e["state"], "running", "{e}");
    let (_, companies) = op.get("/api/v1/companies").await;
    assert_eq!(companies["results"][0]["running_engagements"], 1);
}

#[tokio::test]
async fn widening_the_scope_needs_a_new_authorization() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let (_, e) = op.get(&format!("/api/v1/engagements/{id}")).await;
    let scope = format!("/api/v1/engagements/{id}/scope");
    let files = format!("/api/v1/engagements/{id}/authorizations");
    let body = |domains: Value, auth: Value| json!({"domains": domains, "starts_on": e["starts_on"], "ends_on": e["ends_on"], "authorization": auth});

    let old = e["scope_authorization"].clone();
    let wider = json!(["acme.com", "acme.pl"]);
    let (status, answer) = op.put(&scope, body(wider.clone(), Value::Null)).await;
    assert_eq!(
        (status, answer["code"].as_str()),
        (StatusCode::CONFLICT, Some("authorization-required"))
    );
    let (status, _) = op.put(&scope, body(wider.clone(), old.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (_, new) = op
        .upload(&files, "file", "new.pdf", b"%PDF-1.7 signed")
        .await;
    let (_, unchanged) = op.get(&format!("/api/v1/engagements/{id}")).await;
    assert_eq!(
        unchanged["scope_authorization"], old,
        "an upload alone changes no scope"
    );
    let (status, now) = op.put(&scope, body(wider.clone(), new["id"].clone())).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert_eq!(now["scope_authorization"], new["id"]);
    let (status, _) = op.put(&scope, body(json!(["acme.pl"]), Value::Null)).await;
    assert_eq!(status, StatusCode::OK);

    // Neither the used file nor the one before it covers the wider scope again.
    for auth in [&new["id"], &old] {
        let (status, _) = op.put(&scope, body(wider.clone(), auth.clone())).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }
    // Emptying the scope would be a way around the rule.
    for empty in [
        json!({"domains": []}),
        json!({"starts_on": null}),
        json!({"ends_on": null}),
    ] {
        let (status, answer) = op.put(&scope, empty.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{empty} {answer}");
    }

    let mut admin = app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.scope.changed")
        .await;
    let entry = &log["results"][1]["data"];
    assert_eq!(entry["old"]["domains"], json!(["acme.com"]));
    assert_eq!(entry["new"]["domains"], wider);
    assert_eq!(entry["authorization"], new["id"]);
}

#[tokio::test]
async fn an_authorization_of_another_engagement_does_not_count() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let (one, two) = (app.engagement(acme).await, app.engagement(acme).await);
    let mut op = app.member(acme, &["operator"]).await;
    let (_, other) = op
        .upload(
            &format!("/api/v1/engagements/{two}/authorizations"),
            "file",
            "two.pdf",
            b"%PDF two",
        )
        .await;
    for auth in [other["id"].clone(), json!("nonsense")] {
        let (status, answer) = op
            .put(
                &format!("/api/v1/engagements/{one}/scope"),
                json!({"domains": ["acme.com", "acme.pl"], "authorization": auth}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert!(answer["authorization"].is_array(), "{answer}");
    }
    let file = format!(
        "/api/v1/engagements/{one}/authorizations/{}/file",
        other["id"].as_str().unwrap()
    );
    assert_eq!(op.get(&file).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wrong_values_are_explained() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let url = format!("/api/v1/engagements/{id}");
    for (change, field) in [
        (json!({"domains": ["*.acme.com"]}), "domains"),
        (json!({"domains": "acme.com"}), "domains"),
        (json!({"domains": [5]}), "domains"),
        (json!({"starts_on": "31.03.2027"}), "starts_on"),
        (json!({"starts_on": "2027-02-30"}), "starts_on"),
        (json!({"ends_on": "9999-01-01"}), "ends_on"),
        (
            json!({"starts_on": "2027-03-02", "ends_on": "2027-03-01"}),
            "ends_on",
        ),
    ] {
        let (status, body) = op.put(&format!("{url}/scope"), change.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change} {body}");
        assert!(body[field].is_array(), "{change} {body}");
    }
    for (change, field) in [
        (json!({"name": " "}), "name"),
        (json!({"approver": "Anna"}), "approver"),
        (json!({"approver": {"name": 5}}), "approver.name"),
        (
            json!({"emergency_contact": {"contact": "a\nb"}}),
            "emergency_contact.contact",
        ),
    ] {
        let (status, body) = op.patch(&url, change.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change} {body}");
        assert!(body[field].is_array(), "{change} {body}");
    }
}

#[tokio::test]
async fn keys_are_made_and_never_shown() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let (public, sealed): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT public_key, private_key FROM engagements WHERE id = $1")
            .bind(id)
            .fetch_one(&app.ctx.db.pool)
            .await
            .unwrap();
    assert!(siphon_crypto::is_encrypted(&sealed));
    let private = app.ctx.cipher.dec_bytes(&sealed).unwrap();
    let public = seal::PublicKey::from_bytes(&public).unwrap();
    let submission = seal::seal(&public, b"context", b"password").unwrap();
    let key = seal::PrivateKey::from_bytes(&private).unwrap();
    let opened = seal::open(&key, b"context", &submission).unwrap();
    assert_eq!(&opened[..], b"password");

    let mut op = app.member(acme, &["operator"]).await;
    for url in [
        format!("/api/v1/companies/{acme}/engagements"),
        format!("/api/v1/engagements/{id}"),
        format!("/api/v1/engagements/{id}/authorizations"),
    ] {
        let (status, body) = op.get(&url).await;
        assert_eq!(status, StatusCode::OK);
        let text = body.to_string();
        assert!(!text.contains("private"), "{url}");
        assert!(!text.contains(&siphon_crypto::hash::hex(&private)), "{url}");
    }
}

#[tokio::test]
async fn awkward_authorization_files_are_stored_and_only_downloaded() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let files = format!("/api/v1/engagements/{id}/authorizations");
    let page: &[u8] = b"<html><script>alert(1)</script></html>";
    for (sent, kept) in [
        ("../../x.pdf", "x.pdf"),
        ("C:\\Users\\jan\\y.pdf", "y.pdf"),
        ("Zgoda – ąę.pdf", "Zgoda – ąę.pdf"),
        ("a.html", "a.html"),
        ("..", "file"),
        ("exe\u{202e}fdp.pdf", "exefdp.pdf"),
    ] {
        let (status, made) = op.upload(&files, "file", sent, page).await;
        assert_eq!(status, StatusCode::CREATED, "{sent} {made}");
        assert_eq!(made["name"], kept);
        assert_eq!(made["size"], page.len());
        let url = format!("{files}/{}/file", made["id"].as_str().unwrap());
        let (status, bytes, headers) = op.send(Method::GET, &url, vec![], &[]).await;
        assert_eq!((status, &bytes[..]), (StatusCode::OK, page));
        let shown = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        let encoded = shown.strip_prefix("attachment; filename*=UTF-8''").unwrap();
        assert!(!encoded.contains(['/', '\\']), "{shown}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CONTENT_TYPE], "application/octet-stream");
    }
    let large = vec![b'x'; 25 * 1024 * 1024];
    let (status, body) = op.upload(&files, "file", "exact.pdf", &large).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    for (name, bytes) in [
        ("empty.pdf", vec![]),
        ("big.pdf", [large.clone(), vec![b'x']].concat()),
        (
            "huge.pdf",
            [large.clone(), vec![b'x'; 5 * 1024 * 1024]].concat(),
        ),
    ] {
        let (status, body) = op.upload(&files, "file", name, &bytes).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name} {body}");
        assert!(body["file"].is_array(), "{name} {body}");
    }
    let (status, _) = op.upload(&files, "other", "x.pdf", b"x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn other_companies_get_not_found_and_viewers_only_read() {
    let app = TestApp::new().await;
    let (acme, other) = (app.company("Acme").await, app.company("Other").await);
    let id = app.engagement(acme).await;
    let url = format!("/api/v1/engagements/{id}");
    let files = format!("{url}/authorizations");
    let mut viewer = app.member(acme, &["viewer", "reviewer"]).await;
    let (_, list) = viewer.get(&files).await;
    let file = format!("{files}/{}/file", list[0]["id"].as_str().unwrap());
    let mut stranger = app.member(other, &["operator"]).await;
    let all = format!("/api/v1/companies/{acme}/engagements");
    for (c, reading, changing) in [
        (&mut viewer, StatusCode::OK, StatusCode::FORBIDDEN),
        (&mut stranger, StatusCode::NOT_FOUND, StatusCode::NOT_FOUND),
    ] {
        for path in [&all, &url, &files, &file] {
            assert_eq!(c.get(path).await.0, reading, "{path}");
        }
        for answer in [
            c.post(&all, json!({"name": "X"})).await,
            c.patch(&url, json!({"name": "X"})).await,
            c.put(&format!("{url}/scope"), json!({"domains": ["acme.com"]}))
                .await,
            c.upload(&files, "file", "x.pdf", b"x").await,
        ] {
            assert_eq!(answer.0, changing, "{}", answer.1);
        }
    }
}

#[tokio::test]
async fn a_company_with_engagements_cannot_be_deleted() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut admin = app.admin().await;
    let (status, body) = admin.delete(&format!("/api/v1/companies/{acme}")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, _) = admin.get(&format!("/api/v1/engagements/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(app.files_on_disk(), 1);
}

#[tokio::test]
async fn a_new_time_zone_of_the_company_moves_no_authorized_days() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let mut admin = app.admin().await;
    let far_west = json!({"time_zone": "America/Los_Angeles"});
    let company = format!("/api/v1/companies/{acme}");
    assert_eq!(
        admin.patch(&company, far_west.clone()).await.0,
        StatusCode::OK
    );
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=company.updated")
        .await;
    let entry = &log["results"][0]["data"];
    assert_eq!(entry["old"], json!({"time_zone": "Europe/Warsaw"}));
    assert_eq!(entry["new"], far_west);

    let url = format!("/api/v1/engagements/{id}");
    let (_, e) = op.get(&url).await;
    assert_eq!(e["time_zone"], "Europe/Warsaw", "{e}");
    let (_, new) = op
        .post(&format!("{company}/engagements"), json!({"name": "Next"}))
        .await;
    assert_eq!(new["time_zone"], "America/Los_Angeles", "{new}");

    // In the engagement it is a part of the scope: ending nine hours later is wider.
    let scope = format!("{url}/scope");
    let (status, answer) = op.put(&scope, far_west.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let (status, answer) = op.put(&scope, json!({"time_zone": "Mars/Base"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer["time_zone"].is_array(), "{answer}");
    let (_, file) = op
        .upload(&format!("{url}/authorizations"), "file", "new.pdf", b"%PDF")
        .await;
    let signed = json!({"time_zone": "America/Los_Angeles", "authorization": file["id"]});
    let (status, e) = op.put(&scope, signed).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["time_zone"], "America/Los_Angeles");
}

#[tokio::test]
async fn the_log_keeps_who_approved_before() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let (status, _) = op
        .patch(
            &format!("/api/v1/engagements/{id}"),
            json!({"approver": {"name": "Jan Nowak", "contact": "jan@acme.com"}}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut admin = app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.updated")
        .await;
    let entry = &log["results"][0]["data"];
    assert_eq!(
        entry["old"],
        json!({"approver": "Anna Kowalska, CISO, anna@acme.com"})
    );
    assert_eq!(
        entry["new"],
        json!({"approver": "Jan Nowak, CISO, jan@acme.com"})
    );
}

#[tokio::test]
async fn a_wrong_signed_file_can_be_replaced() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let url = format!("/api/v1/engagements/{id}");
    let (scope, files) = (format!("{url}/scope"), format!("{url}/authorizations"));
    let wrong = op.get(&url).await.1["scope_authorization"].clone();
    let covered_by = |file: &Value| json!({"authorization": file});

    let (_, right) = op.upload(&files, "file", "right.pdf", b"%PDF right").await;
    // Also when the scope got smaller since then.
    let today = Utc::now().date_naive();
    let shorter = json!({"ends_on": today + Days::new(3)});
    assert_eq!(op.put(&scope, shorter).await.0, StatusCode::OK);
    let (status, e) = op.put(&scope, covered_by(&right["id"])).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["scope_authorization"], right["id"]);

    // The older file is refused, not silently ignored.
    let (status, answer) = op.put(&scope, covered_by(&wrong)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(answer["authorization"].is_array(), "{answer}");
    // Naming the file that covers the scope already changes nothing.
    let (status, same) = op.put(&scope, covered_by(&right["id"])).await;
    assert_eq!(status, StatusCode::OK, "{same}");
    assert_eq!(same["scope_changed"], e["scope_changed"]);
    // What replaced the wrong file covers nothing wider.
    let wider = json!({"domains": ["acme.com", "acme.pl"], "authorization": right["id"]});
    assert_eq!(op.put(&scope, wider).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_wrong_signed_file_can_be_removed() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let url = format!("/api/v1/engagements/{id}");
    let files = format!("{url}/authorizations");
    let first = op.get(&url).await.1["scope_authorization"].clone();
    let file = |id: &Value| format!("{files}/{}", id.as_str().unwrap());
    let before = (app.files_on_disk(), app.stored_file_count().await);

    // One that does not cover the scope just goes, with its content.
    let (_, other) = op
        .upload(&files, "file", "other client.pdf", b"%PDF other")
        .await;
    let (status, e) = op.delete(&file(&other["id"])).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(
        (&e["scope_authorization"], &e["state"]),
        (&first, &json!("running"))
    );
    assert_eq!((app.files_on_disk(), app.stored_file_count().await), before);
    let (_, left) = op.get(&files).await;
    assert_eq!(left.as_array().unwrap().len(), 1);
    assert_eq!(
        op.delete(&file(&other["id"])).await.0,
        StatusCode::NOT_FOUND
    );

    // A newer one takes the place of the one that covers the scope.
    let (_, second) = op.upload(&files, "file", "second.pdf", b"%PDF 2").await;
    let (_, third) = op.upload(&files, "file", "third.pdf", b"%PDF 3").await;
    let (_, e) = op.delete(&file(&second["id"])).await;
    assert_eq!(e["scope_authorization"], first);
    let (status, e) = op.delete(&file(&first)).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["scope_authorization"], third["id"]);

    // Without any nothing can start, and the next one covers the scope.
    let (status, e) = op.delete(&file(&third["id"])).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["scope_authorization"], Value::Null);
    assert_eq!(
        (&e["state"], &e["missing"]),
        (&json!("incomplete"), &json!(["authorization"]))
    );
    let (_, right) = op.upload(&files, "file", "right.pdf", b"%PDF right").await;
    let (_, e) = op.get(&url).await;
    assert_eq!(e["scope_authorization"], right["id"]);
    assert_eq!(e["state"], "running");

    let mut admin = app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=engagement.authorization.removed")
        .await;
    let entries = log["results"].as_array().unwrap();
    assert_eq!(entries.len(), 4, "{log}");
    let entry = &entries[3]["data"];
    assert_eq!(entry["file"], "other client.pdf");
    assert_eq!(entry["sha256"], other["sha256"]);
    assert_eq!(entry["id"], other["id"]);
}

#[tokio::test]
async fn an_older_signed_file_covers_the_scope_only_when_somebody_says_so() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let id = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let url = format!("/api/v1/engagements/{id}");
    let files = format!("{url}/authorizations");
    let old = op.get(&url).await.1["scope_authorization"].clone();
    let (_, new) = op.upload(&files, "file", "wider.pdf", b"%PDF wider").await;
    let wider = json!({"domains": ["acme.com", "acme.pl"], "authorization": new["id"]});
    assert_eq!(
        op.put(&format!("{url}/scope"), wider).await.0,
        StatusCode::OK
    );

    // It may have been signed for less.
    let (status, e) = op
        .delete(&format!("{files}/{}", new["id"].as_str().unwrap()))
        .await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["missing"], json!(["authorization"]));
    let (status, e) = op
        .put(&format!("{url}/scope"), json!({"authorization": old}))
        .await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["scope_authorization"], old);
    assert_eq!(e["state"], "running");
}

#[tokio::test]
async fn only_operators_remove_signed_files() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let (one, two) = (app.engagement(acme).await, app.engagement(acme).await);
    let mut op = app.member(acme, &["operator"]).await;
    let url = format!("/api/v1/engagements/{one}");
    let covers = op.get(&url).await.1["scope_authorization"].clone();
    let covers = covers.as_str().unwrap();
    for role in ["reviewer", "viewer"] {
        let mut other = app.member(acme, &[role]).await;
        let (status, _) = other
            .delete(&format!("{url}/authorizations/{covers}"))
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{role}");
    }
    let of_other = format!("/api/v1/engagements/{two}/authorizations/{covers}");
    assert_eq!(op.delete(&of_other).await.0, StatusCode::NOT_FOUND);
    assert_eq!(op.get(&url).await.1["scope_authorization"], covers);
}

#[tokio::test]
async fn operators_change_the_header_of_an_engagement() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let engagement = app.engagement(acme).await;
    let mut op = app.member(acme, &["operator"]).await;
    let of_engagement = format!("/api/v1/engagements/{engagement}");
    let url = format!("{of_engagement}/mark");
    let first = op.get(&of_engagement).await.1["mark"].clone();

    let body = json!({"mark": {"name": " X-Phish-Test: ", "value": "  acme   2026 "}});
    let (status, e) = op.put(&url, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    let now = json!({"name": "X-Phish-Test", "value": "acme 2026"});
    assert_eq!(e["mark"], now);
    // Other changes leave it alone.
    let (_, e) = op.patch(&of_engagement, json!({"name": "Autumn"})).await;
    assert_eq!(e["mark"], now);

    for (mark, field, part) in [
        (
            json!({"name": "", "value": "a"}),
            "mark.name",
            "Enter a name",
        ),
        (
            json!({"name": "X Test", "value": "a"}),
            "mark.name",
            "letters",
        ),
        (
            json!({"name": "Subject", "value": "a"}),
            "mark.name",
            "scenario",
        ),
        (
            json!({"name": "x-test", "value": "a\r\nBcc: all@acme.com"}),
            "mark.value",
            "one line",
        ),
        // Mail filters compare it as it is sent.
        (
            json!({"name": "x-test", "value": "zażółć"}),
            "mark.value",
            "ASCII",
        ),
        (
            json!({"name": "x-test", "value": "{{ email }}"}),
            "mark.value",
            "everybody",
        ),
        (json!("X-Test: a"), "mark", "object"),
    ] {
        let (status, v) = op.put(&url, json!({"mark": mark})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{mark}: {v}");
        let said = v[field][0].as_str().unwrap_or_default();
        assert!(said.contains(part), "{mark}: {v}");
    }
    assert_eq!(op.put(&url, json!({})).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(op.get(&of_engagement).await.1["mark"], now);

    let (_, e) = op.put(&url, json!({"mark": null})).await;
    assert_eq!(e["mark"], Value::Null);
    // Without a value it gets a new one that nobody can guess.
    let (_, e) = op
        .put(&url, json!({"mark": {"name": "X-Engagement", "value": ""}}))
        .await;
    assert_eq!(e["mark"]["value"].as_str().unwrap().len(), 32);
    assert_ne!(e["mark"], first);

    // The same one for two engagements is all right: the client has one rule for all of them.
    let second = app.engagement(acme).await;
    let of_second = format!("/api/v1/engagements/{second}/mark");
    for url in [&url, &of_second] {
        assert_eq!(op.put(url, body.clone()).await.0, StatusCode::OK);
    }

    let mut viewer = app.member(acme, &["viewer", "reviewer"]).await;
    let (status, _) = viewer.put(&url, json!({"mark": null})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let beta = app.company("Beta").await;
    let mut stranger = app.member(beta, &["operator"]).await;
    let (status, _) = stranger.put(&url, json!({"mark": null})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let mut admin = app.admin().await;
    let log = "/api/v1/utils/auditlog?type=engagement.mark.changed";
    let (_, log) = admin.get(log).await;
    let entries = log["results"].as_array().unwrap();
    assert_eq!(entries.len(), 5, "{log}");
    let said = entries.last().unwrap().to_string();
    assert!(said.contains(first["value"].as_str().unwrap()), "{said}");
    assert!(said.contains("X-Phish-Test: acme 2026"), "{said}");
}
