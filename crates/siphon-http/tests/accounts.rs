//! Accounts: forced password change at sign-in, hashes from elsewhere, what administrators may do
//! and others may not, pagination links, sessions ended by a password change, and the error
//! envelope of the API.

mod common;

use base64::Engine;
use common::*;
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_core::users::{UserPatch, UserService};

#[tokio::test]
async fn forced_password_change_and_migrated_hashes() {
    let app = TestApp::new().await;
    let mut a = app.admin().await;
    let name = format!("newbie-{}", siphon_crypto::hash::random_hex(4));
    let (s, created) = a
        .post(
            "/api/v1/users/",
            json!({"username": &name, "password": "First-Pass-123!", "must_change_password": true}),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{created}");

    let mut c = app.client();
    let (s, body) = c
        .post(
            "/api/v1/auth/login/",
            json!({"username": &name, "password": "First-Pass-123!"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(body["status"], "password-change-required");
    assert_eq!(
        c.get("/api/v1/users/self/").await.0,
        StatusCode::UNAUTHORIZED
    );
    let (s, _) = c
        .post(
            "/api/v1/auth/login/change-password/",
            json!({"password": "First-Pass-123!"}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "same password refused");
    let (s, _) = c
        .post(
            "/api/v1/auth/login/change-password/",
            json!({"password": "short"}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, body) = c
        .post(
            "/api/v1/auth/login/change-password/",
            json!({"password": "Second-Pass-456!"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "success");
    let (_, me) = c.get("/api/v1/users/self/").await;
    assert_eq!(me["must_change_password"], false);

    // A pbkdf2_sha256 hash (account migrated from elsewhere) signs in and is replaced.
    let mut dk = [0u8; 32];
    pbkdf2_sha256(b"Legacy-Pass-789!", b"oldsalt", 1200, &mut dk);
    let legacy = format!(
        "pbkdf2_sha256$1200$oldsalt${}",
        base64::engine::general_purpose::STANDARD.encode(dk)
    );
    siphon_db::sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2::uuid")
        .bind(&legacy)
        .bind(created["id"].as_str().unwrap())
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let mut l = app.client();
    let (s, body) = l
        .post(
            "/api/v1/auth/login/",
            json!({"username": name.to_uppercase(), "password": "Legacy-Pass-789!"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    let stored: String =
        siphon_db::sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1::uuid")
            .bind(created["id"].as_str().unwrap())
            .fetch_one(&app.ctx.db.pool)
            .await
            .unwrap();
    assert!(stored.starts_with("argon2$argon2id$"), "{stored}");
}

/// PBKDF2-HMAC-SHA256 written out for the test (RFC 8018), independent of the server code.
fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32, out: &mut [u8; 32]) {
    use hmac::{Hmac, Mac};
    let mac = |data: &[&[u8]]| {
        let mut m = Hmac::<sha2::Sha256>::new_from_slice(password).unwrap();
        for d in data {
            m.update(d);
        }
        m.finalize().into_bytes()
    };
    let mut u = mac(&[salt, &1u32.to_be_bytes()]);
    let mut t = u;
    for _ in 1..rounds {
        u = mac(&[&u]);
        for (a, b) in t.iter_mut().zip(u.iter()) {
            *a ^= b;
        }
    }
    out.copy_from_slice(&t);
}

#[tokio::test]
async fn only_administrators_manage_and_see_other_accounts() {
    let app = TestApp::new().await;
    let mut a = app.admin().await;
    let new =
        |name: &str| json!({"username": name, "password": "Some-Pass-2026!", "first_name": name});
    let (s, editor) = a
        .post("/api/v1/users", {
            let mut v = new("editor");
            v["is_library_editor"] = json!(true);
            v
        })
        .await;
    assert_eq!(s, StatusCode::CREATED, "{editor}");
    assert_eq!(editor["scope"], json!(["library_editor"]));
    let (_, plain) = a.post("/api/v1/users", new("plain")).await;
    let (s, body) = a.post("/api/v1/users", new("PLAIN")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "duplicate username: {body}");
    assert!(body["username"].is_array());
    let (_, me) = a.get("/api/v1/users/self").await;
    let path = |user: &Value| format!("/api/v1/users/{}", user["id"].as_str().unwrap());

    // Users change their own personal data, not their rights.
    let mut p = app.sign_in("plain", "Some-Pass-2026!").await;
    let (s, body) = p
        .patch(
            "/api/v1/users/self",
            json!({"is_superuser": true, "is_library_editor": true, "is_manager": true, "phone": "+1 555"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    assert_eq!(body["is_superuser"], false);
    assert_eq!(body["is_library_editor"], false);
    assert_eq!(body["is_manager"], false);
    assert_eq!(body["phone"], "+1 555");

    // Everybody else is invisible to them, and nothing administrative works.
    let (_, list) = p.get("/api/v1/users").await;
    assert_eq!(list["results"].as_array().unwrap().len(), 1);
    assert_eq!(list["results"][0]["username"], "plain");
    assert_eq!(p.get(&path(&me)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(p.delete(&path(&editor)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        p.patch(&path(&editor), json!({"first_name": "X"})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        p.post("/api/v1/users", new("other")).await.0,
        StatusCode::FORBIDDEN
    );
    for page in ["configuration", "auditlog", "periodictasks"] {
        assert_eq!(
            p.get(&format!("/api/v1/utils/{page}")).await.0,
            StatusCode::FORBIDDEN,
            "{page}"
        );
    }
    assert_eq!(
        p.post("/api/v1/users/self/admin/enable", json!({})).await.0,
        StatusCode::FORBIDDEN
    );

    // An administrator without admin mode has no more rights than anybody.
    let (name, pw) = app.user(true).await;
    let mut off = app.sign_in(&name, &pw).await;
    assert_eq!(off.get(&path(&plain)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        off.post("/api/v1/users", new("other")).await.0,
        StatusCode::FORBIDDEN
    );

    // Pagination envelope with absolute links that keep the other parameters.
    for n in 0..3 {
        a.post("/api/v1/users", new(&format!("page-{n}"))).await;
    }
    let (_, page1) = a
        .get("/api/v1/users?search=page-&page_size=2&ordering=username")
        .await;
    assert_eq!(page1["results"].as_array().unwrap().len(), 2);
    assert!(page1["previous"].is_null());
    let next = page1["next"].as_str().unwrap();
    assert!(
        next.starts_with("http://") && next.contains("page_size=2") && next.contains("cursor="),
        "{next}"
    );
    let rest = next.split_once("://").unwrap().1;
    let (_, page2) = a.get(&rest[rest.find('/').unwrap()..]).await;
    assert_eq!(page2["results"].as_array().unwrap().len(), 1);
    assert!(page2["next"].is_null() && page2["previous"].is_string());

    // Deleting: not oneself; others yes, and the audit log records it.
    assert_eq!(a.delete(&path(&me)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(a.delete(&path(&editor)).await.0, StatusCode::NO_CONTENT);
    let (s, log) = a.get("/api/v1/utils/auditlog?type=user.deleted").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(log["results"][0]["actor"]["id"], me["id"]);
    assert_eq!(log["results"][0]["subject"]["name"], "editor");
}

#[tokio::test]
async fn the_last_administrator_cannot_be_removed() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let id = admin.get("/api/v1/users/self").await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/api/v1/users/{id}");
    for change in [json!({"is_superuser": false}), json!({"is_active": false})] {
        let (status, body) = admin.patch(&path, change).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    let (_, body) = admin.patch(&path, json!({"is_superuser": false})).await;
    assert!(
        body.to_string().contains(
            "This is the last administrator who can sign in. Make someone else an administrator first."
        ),
        "{body}"
    );
    assert!(admin.delete(&path).await.0.is_client_error());

    // An inactive administrator does not count.
    let (second, password) = app.user(true).await;
    let other = admin.get(&format!("/api/v1/users?search={second}")).await.1["results"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let other = format!("/api/v1/users/{other}");
    assert_eq!(
        admin.patch(&other, json!({"is_active": false})).await.0,
        StatusCode::OK
    );
    assert_eq!(
        admin.patch(&path, json!({"is_superuser": false})).await.0,
        StatusCode::BAD_REQUEST
    );

    assert_eq!(
        admin.patch(&other, json!({"is_active": true})).await.0,
        StatusCode::OK
    );
    app.sign_in(&second, &password).await;
    assert_eq!(
        admin.patch(&path, json!({"is_superuser": false})).await.0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn sessions_tokens_and_conventions() {
    let app = TestApp::new().await;
    let (name, pw) = app.user(false).await;
    let mut first = app.sign_in(&name, &pw).await;
    let mut second = app.sign_in(&name, &pw).await;
    // Sensitive operations need a fresh confirmation, also for the password change.
    assert_eq!(
        second
            .post(
                "/api/v1/users/self/change-password/",
                json!({"password": "Brand-New-Pass-1!"})
            )
            .await
            .1["code"],
        "reauth-required"
    );
    second
        .post(
            "/api/v1/auth/login/",
            json!({"username": &name, "password": &pw}),
        )
        .await;
    let (s, body) = second
        .post(
            "/api/v1/users/self/change-password/",
            json!({"password": "Brand-New-Pass-1!"}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{body}");
    // The other session ends, this one stays.
    assert_eq!(
        first.get("/api/v1/users/self/").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(second.get("/api/v1/users/self/").await.0, StatusCode::OK);

    // Tokens: expiry in the past refused, listing hides secrets, revoked tokens stop working.
    let (s, _) = second
        .post(
            "/api/v1/users/self/apitokens/",
            json!({"name": "old", "expire_date": "2000-01-01"}),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, tok) = second
        .post(
            "/api/v1/users/self/apitokens/",
            json!({"name": "ci", "expire_date": "2999-12-31"}),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{tok}");
    let (_, list) = second.get("/api/v1/users/self/apitokens/").await;
    assert!(list[0].get("token").is_none());
    let mut t = app.client();
    t.bearer = Some(tok["token"].as_str().unwrap().into());
    assert_eq!(t.get("/api/v1/users/self/").await.0, StatusCode::OK);
    assert_eq!(
        t.post("/api/v1/users/self/admin/enable/", json!({}))
            .await
            .1["code"],
        "permission_denied_with_apitoken_auth"
    );
    assert_eq!(
        second
            .delete(&format!(
                "/api/v1/users/self/apitokens/{}/",
                tok["id"].as_str().unwrap()
            ))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.get("/api/v1/users/self/").await.0,
        StatusCode::UNAUTHORIZED
    );

    // Notifications are listed and marked as read by their owner.
    let (_, me) = second.get("/api/v1/users/self/").await;
    let uid: uuid::Uuid = me["id"].as_str().unwrap().parse().unwrap();
    siphon_core::notifications::notify(
        &app.ctx,
        &[uid],
        "test",
        None,
        &siphon_core::notifications::Message {
            title: "Hello".into(),
            text: "World".into(),
            link_url: None,
        },
    )
    .await
    .unwrap();
    let (_, n) = second
        .get("/api/v1/users/self/notifications/?read=false")
        .await;
    assert_eq!(n[0]["content"]["title"], "Hello");
    let (s, n1) = second
        .patch(
            &format!(
                "/api/v1/users/self/notifications/{}/",
                n[0]["id"].as_str().unwrap()
            ),
            json!({"read": true}),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(n1["read"], true);
    let (_, n) = second
        .get("/api/v1/users/self/notifications/?read=false")
        .await;
    assert_eq!(n.as_array().unwrap().len(), 0);

    // Conventions: trailing slash optional, JSON 404 and 405.
    assert_eq!(second.get("/api/v1/users/self").await.0, StatusCode::OK);
    let (s, body) = second.get("/api/v1/does-not-exist/").await;
    assert_eq!(
        (s, body["code"].clone()),
        (StatusCode::NOT_FOUND, json!("not_found"))
    );
    let (s, body, _) = second
        .call(Method::DELETE, "/api/v1/auth/login/", None, &[])
        .await;
    assert_eq!(
        (s, body["code"].clone()),
        (StatusCode::METHOD_NOT_ALLOWED, json!("method_not_allowed"))
    );
    let (s, _) = app.client().get("/api/public/utils/openapi/").await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn a_late_save_does_not_bring_removed_rights_back() {
    let app = TestApp::new().await;
    app.user(true).await;
    let (name, _) = app.user(true).await;
    // A request of this person that began before the rights were taken away.
    let before = UserService::by_username(&app.ctx, &name).await.unwrap();
    let before = before.unwrap();
    let demoted = UserPatch {
        is_superuser: Some(false),
        is_active: Some(false),
        ..Default::default()
    };
    UserService::update(&app.ctx, &before, demoted)
        .await
        .unwrap();
    let own = UserPatch {
        first_name: Some(Some("Jan".into())),
        ..Default::default()
    };
    let now = UserService::update(&app.ctx, &before, own).await.unwrap();
    assert_eq!(now.first_name.as_deref(), Some("Jan"));
    assert!(!now.is_superuser && !now.is_active);
}

#[tokio::test]
async fn some_administrator_can_always_sign_in() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let me = admin.get("/api/v1/users/self").await.1["id"]
        .as_str()
        .unwrap()
        .to_string();
    let account = format!("/api/v1/users/{me}");
    let settings = "/api/v1/utils/configuration";
    let no_passwords = json!({"LOCAL_USER_AUTH_ENABLED": false});

    let (status, body) = admin.patch(settings, no_passwords.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["LOCAL_USER_AUTH_ENABLED"].is_array(), "{body}");
    assert_eq!(
        admin.get(settings).await.1["LOCAL_USER_AUTH_ENABLED"],
        json!(true)
    );
    let (status, body) = admin
        .patch(&account, json!({"can_login_local": false}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // With single sign-on both are fine.
    let clients =
        json!({"corp": {"client_id": "x", "server_metadata_url": "https://sso.example.com"}});
    let clients = json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": clients.to_string()});
    assert_eq!(admin.patch(settings, clients).await.0, StatusCode::OK);
    let (status, body) = admin.patch(settings, no_passwords.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "not linked yet: {body}");
    let links = format!("{account}/identities");
    let (status, link) = admin
        .post(&links, json!({"provider": "corp", "identifier": "me"}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    assert_eq!(admin.patch(settings, no_passwords).await.0, StatusCode::OK);

    // Now the single sign-on is the only way in.
    let link = format!("{links}/{}", link["id"].as_str().unwrap());
    assert_eq!(admin.delete(&link).await.0, StatusCode::BAD_REQUEST);
    let none = json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": null});
    assert_eq!(
        admin.patch(settings, none.clone()).await.0,
        StatusCode::BAD_REQUEST
    );
    let both = json!({"OIDC_AUTHLIB_OAUTH_CLIENTS": null, "LOCAL_USER_AUTH_ENABLED": true});
    assert_eq!(admin.patch(settings, both).await.0, StatusCode::OK);
    assert_eq!(admin.delete(&link).await.0, StatusCode::NO_CONTENT);
}

/// Otherwise two people would know it, and nobody could tell what each of them did.
#[tokio::test]
async fn a_password_from_an_administrator_is_only_for_the_next_sign_in() {
    let app = TestApp::new().await;
    let (admin_name, admin_password) = app.user(true).await;
    let mut admin = app.confirmed(&admin_name, &admin_password).await;
    let enable = "/api/v1/users/self/admin/enable";
    assert_eq!(admin.post(enable, json!({})).await.0, StatusCode::OK);
    let id = async |name: &str| {
        let user = UserService::by_username(&app.ctx, name).await;
        user.unwrap().unwrap().id
    };
    let (name, _) = app.user(false).await;
    let url = format!("/api/v1/users/{}/reset-password", id(&name).await);
    let login = async |name: &str, password: &str| {
        let account = json!({"username": name, "password": password});
        let answer = app.client().post("/api/v1/auth/login", account).await;
        answer.1["status"].clone()
    };
    let new = json!({"password": "From-An-Admin-1!"});
    let (status, v) = admin.post(&url, new).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let asked = login(&name, "From-An-Admin-1!").await;
    assert_eq!(asked, "password-change-required");

    // Programs can say something else.
    let new = json!({"password": "From-An-Admin-2!", "must_change_password": false});
    assert_eq!(admin.post(&url, new).await.0, StatusCode::OK);
    assert_eq!(login(&name, "From-An-Admin-2!").await, "success");
    // An own one is not known to anybody else.
    let url = format!("/api/v1/users/{}/reset-password", id(&admin_name).await);
    let new = json!({"password": "My-Own-New-One-3!"});
    let (status, v) = admin.post(&url, new).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(login(&admin_name, "My-Own-New-One-3!").await, "success");
}
