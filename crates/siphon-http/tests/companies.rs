//! Companies, who may do what in them, and their services.

use http::{Method, StatusCode, header};
use serde_json::{Value, json};
use siphon_core::access::{self, Caller, CompanyRole};
use siphon_core::users::UserService;
use uuid::Uuid;

mod common;
use common::*;

/// One transparent pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae,
    0x42, 0x60, 0x82,
];

fn vpn() -> Value {
    json!({"name": "Acme VPN", "kind": "vpn", "username_pattern": "{f}{last}", "min_password_length": 10})
}

#[tokio::test]
async fn people_only_see_companies_where_they_have_a_role() {
    let app = TestApp::new().await;
    let (acme, other) = (app.company("Acme").await, app.company("Other").await);
    let mut viewer = app.member(acme, &["viewer"]).await;
    let (_, list) = viewer.get("/api/v1/companies").await;
    assert_eq!(list["results"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["results"][0]["name"], "Acme");
    assert_eq!(list["results"][0]["roles"], json!(["viewer"]));
    for path in ["", "/members", "/services", "/logo"] {
        let url = format!("/api/v1/companies/{other}{path}");
        assert_eq!(viewer.get(&url).await.0, StatusCode::NOT_FOUND, "{path}");
    }
    let (_, me) = viewer.get("/api/v1/users/self").await;
    assert_eq!(
        me["companies"],
        json!([{"id": acme, "name": "Acme", "roles": ["viewer"]}])
    );

    let mut admin = app.admin().await;
    let (_, list) = admin.get("/api/v1/companies").await;
    assert_eq!(list["results"].as_array().unwrap().len(), 2, "{list}");
    let (_, list) = admin.get("/api/v1/companies?search=OTH").await;
    assert_eq!(list["results"].as_array().unwrap().len(), 1, "{list}");
}

#[tokio::test]
async fn each_role_can_do_exactly_its_part() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let company = format!("/api/v1/companies/{acme}");
    let services = format!("{company}/services");
    for (roles, expected) in [
        (["operator"], StatusCode::CREATED),
        (["viewer"], StatusCode::FORBIDDEN),
        (["reviewer"], StatusCode::FORBIDDEN),
    ] {
        let mut c = app.member(acme, &roles).await;
        assert_eq!(c.post(&services, vpn()).await.0, expected, "{roles:?}");
        assert_eq!(c.get(&services).await.0, StatusCode::OK);
        assert_eq!(c.get(&format!("{company}/members")).await.0, StatusCode::OK);
        // Everything about the company itself is for administrators.
        let member = format!("{company}/members/{}", Uuid::new_v4());
        for answer in [
            c.patch(&company, json!({"name": "X"})).await,
            c.delete(&company).await,
            c.put(&member, json!({"roles": ["reviewer"]})).await,
            c.put_file(&format!("{company}/logo"), "logo.png", PNG)
                .await,
            c.post(
                "/api/v1/companies",
                json!({"name": "N", "time_zone": "UTC"}),
            )
            .await,
        ] {
            assert_eq!(answer.0, StatusCode::FORBIDDEN, "{roles:?} {}", answer.1);
        }
    }
}

#[tokio::test]
async fn administrators_get_no_company_role_by_themselves() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut admin = app.admin().await;
    let company = format!("/api/v1/companies/{acme}");
    let (status, body) = admin.get(&company).await;
    assert_eq!((status, &body["roles"]), (StatusCode::OK, &json!([])));
    let (status, _) = admin.post(&format!("{company}/services"), vpn()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Without admin mode the company does not exist for them.
    let (status, _) = admin
        .post("/api/v1/users/self/admin/disable", json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin.get(&company).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_values_are_explained() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut admin = app.admin().await;
    let company = |change: Value| {
        let mut body = json!({"name": "New", "time_zone": "Europe/Berlin"});
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        body
    };
    for (change, field) in [
        (json!({"time_zone": "Mars/Base"}), "time_zone"),
        (json!({"time_zone": null}), "time_zone"),
        (json!({"colour": "red"}), "colour"),
        (json!({"colour": 7}), "colour"),
        (
            json!({"support_address": "not an address"}),
            "support_address",
        ),
        (json!({"name": "aCME "}), "name"),
        (json!({"name": "  "}), "name"),
        (json!({"name": "two\nlines"}), "name"),
        (json!({"name": "zero\u{0}byte"}), "name"),
        (json!({"name": "x".repeat(201)}), "name"),
    ] {
        let (status, body) = admin
            .post("/api/v1/companies", company(change.clone()))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change} {body}");
        assert_eq!(body[field].as_array().unwrap().len(), 1, "{change} {body}");
        assert_eq!(body.as_object().unwrap().len(), 1, "{change} {body}");
    }
    let (status, made) = admin.post("/api/v1/companies", company(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["colour"], "#000000");
    let url = format!("/api/v1/companies/{}", made["id"].as_str().unwrap());
    let (status, body) = admin.patch(&url, json!({"name": "ACME"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["name"].is_array(), "{body}");
    let (status, body) = admin.patch(&url, json!({"colour": "#A1B2C3"})).await;
    assert_eq!(
        (status, &body["colour"]),
        (StatusCode::OK, &json!("#a1b2c3"))
    );
    assert_eq!(body["time_zone"], "Europe/Berlin");

    let mut operator = app.member(acme, &["operator"]).await;
    let services = format!("/api/v1/companies/{acme}/services");
    let (status, made) = operator.post(&services, vpn()).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let service = format!("{services}/{}", made["id"].as_str().unwrap());
    for (change, field) in [
        (json!({"kind": "unknown"}), "kind"),
        (json!({"name": ""}), "name"),
        (json!({"username_pattern": "{middle}"}), "username_pattern"),
        (json!({"username_pattern": "{first"}), "username_pattern"),
        (json!({"min_password_length": -1}), "min_password_length"),
        (json!({"min_password_length": 129}), "min_password_length"),
        (json!({"min_password_length": "10"}), "min_password_length"),
    ] {
        let (status, body) = operator.patch(&service, change.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change} {body}");
        assert!(body[field].is_array(), "{change} {body}");
    }
    let (status, body) = operator
        .patch(&service, json!({"min_password_length": null}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["min_password_length"], Value::Null);
    assert_eq!(body["username_pattern"], "{f}{last}");
}

#[tokio::test]
async fn services_belong_to_one_company() {
    let app = TestApp::new().await;
    let (acme, other) = (app.company("Acme").await, app.company("Other").await);
    let mut operator = app.member(acme, &["operator"]).await;
    let (_, made) = operator
        .post(&format!("/api/v1/companies/{acme}/services"), vpn())
        .await;
    let id = made["id"].as_str().unwrap();
    let mut stranger = app.member(other, &["operator"]).await;
    let through_other = format!("/api/v1/companies/{other}/services/{id}");
    let (status, _) = stranger.patch(&through_other, json!({"name": "X"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        stranger.delete(&through_other).await.0,
        StatusCode::NOT_FOUND
    );

    let own = format!("/api/v1/companies/{acme}/services/{id}");
    assert_eq!(operator.delete(&own).await.0, StatusCode::NO_CONTENT);
    let (_, list) = operator
        .get(&format!("/api/v1/companies/{acme}/services"))
        .await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn a_logo_must_be_a_real_image() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let url = format!("/api/v1/companies/{acme}/logo");
    let mut admin = app.admin().await;
    assert_eq!(admin.get(&url).await.0, StatusCode::NOT_FOUND);
    let too_big = [PNG, &vec![0; 1024 * 1024]].concat();
    for (name, bytes) in [
        (
            "logo.svg",
            &b"<svg xmlns='http://www.w3.org/2000/svg'/>"[..],
        ),
        ("logo.png", b"<html><script>alert(1)</script></html>"),
        ("logo.png", b""),
        ("logo.png", &too_big),
    ] {
        let (status, body) = admin.put_file(&url, name, bytes).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name} {body}");
        assert!(body["file"].is_array(), "{name} {body}");
    }

    let (status, body) = admin.put_file(&url, "logo.html", PNG).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut viewer = app.member(acme, &["viewer"]).await;
    let address = body["logo"].as_str().unwrap();
    let (status, bytes, headers) = viewer.send(Method::GET, address, vec![], &[]).await;
    assert_eq!((status, &bytes[..]), (StatusCode::OK, PNG));
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    // A new logo replaces the old file, and both go with the company.
    assert_eq!(app.files_on_disk(), 1);
    assert_eq!(admin.put_file(&url, "b.png", PNG).await.0, StatusCode::OK);
    assert_eq!(app.files_on_disk(), 1);
    let company = format!("/api/v1/companies/{acme}");
    assert_eq!(admin.delete(&company).await.0, StatusCode::NO_CONTENT);
    assert_eq!(app.files_on_disk(), 0);
    assert_eq!(viewer.get(&company).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn reviewers_need_a_second_factor() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut reviewer = app.member(acme, &["reviewer"]).await;
    let (_, me) = reviewer.get("/api/v1/users/self").await;
    let id = Uuid::parse_str(me["id"].as_str().unwrap()).unwrap();
    let access = || async {
        let user = UserService::get(&app.ctx, id).await.unwrap().unwrap();
        access::company(&app.ctx, &Caller::new(user, false), acme)
            .await
            .unwrap()
    };
    let refused = access().await.require(CompanyRole::Reviewer).unwrap_err();
    assert_eq!(
        (refused.status, &refused.body["code"]),
        (403, &json!("mfa-required"))
    );
    assert_eq!(
        access()
            .await
            .require(CompanyRole::Operator)
            .unwrap_err()
            .body["code"],
        "permission_denied"
    );

    app.add_totp(id).await;
    access().await.require(CompanyRole::Reviewer).unwrap();
}

#[tokio::test]
async fn role_changes_are_logged() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut viewer = app.member(acme, &["viewer"]).await;
    let (_, me) = viewer.get("/api/v1/users/self").await;
    let member = format!(
        "/api/v1/companies/{acme}/members/{}",
        me["id"].as_str().unwrap()
    );
    let mut admin = app.admin().await;
    let (status, body) = admin
        .put(
            &member,
            json!({"roles": ["reviewer", "operator", "operator"]}),
        )
        .await;
    assert_eq!(
        (status, &body["roles"]),
        (StatusCode::OK, &json!(["operator", "reviewer"]))
    );
    let (_, members) = admin
        .get(&format!("/api/v1/companies/{acme}/members"))
        .await;
    assert_eq!(members[0]["user"]["username"], me["username"]);
    assert_eq!(members[0]["user"]["is_mfa_enabled"], false);
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=company.member.changed")
        .await;
    let entry = &log["results"][0];
    assert_eq!(entry["subject"]["name"], "Acme");
    assert_eq!(entry["data"]["user"], me["username"]);
    assert_eq!(entry["data"]["old"], json!(["viewer"]));
    assert_eq!(entry["data"]["new"], json!(["operator", "reviewer"]));

    let (status, body) = admin.put(&member, json!({"roles": ["boss"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["roles"].is_array(), "{body}");
    assert_eq!(
        admin.put(&member, json!({})).await.0,
        StatusCode::BAD_REQUEST
    );
    let nobody = format!("/api/v1/companies/{acme}/members/{}", Uuid::new_v4());
    let (status, _) = admin.put(&nobody, json!({"roles": ["viewer"]})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(
        admin.put(&member, json!({"roles": []})).await.0,
        StatusCode::OK
    );
    assert_eq!(
        viewer.get(&format!("/api/v1/companies/{acme}")).await.0,
        StatusCode::NOT_FOUND
    );
}
