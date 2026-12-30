//! The library: scenarios for all companies, who sees them, and who changes them.

use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_core::library;
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const LOGIN: &str = "<title>Sign in</title><form><label for=u>User</label><input id=u name=user>\
    <input type=password name=pass><img src=img/logo.png><button>Go</button></form>\
    <p>{{ company.name }}, {{ company.support_address }}</p>";
const LIBRARY: &str = "/api/v1/library";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

async fn sql(app: &TestApp, change: &str) {
    sqlx::raw_sql(change)
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
}

/// Somebody who changes the library and has nothing to do with any company.
async fn editor(app: &TestApp) -> Client {
    let (name, password) = app.user(false).await;
    let change = format!("UPDATE users SET is_library_editor = true WHERE username = '{name}'");
    sql(app, &change).await;
    app.sign_in(&name, &password).await
}

/// An empty entry; returns its address.
async fn entry(editor: &mut Client, name: &str) -> String {
    let (status, s) = editor.post(LIBRARY, json!({"name": name})).await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    format!("/api/v1/scenarios/{}", text(&s["id"]))
}

async fn page(who: &mut Client, url: &str, name: &str, html: &str) -> Value {
    let body = json!({"name": name, "html": html});
    let (status, page) = who.post(&format!("{url}/import"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    page
}

fn names(list: &Value) -> Vec<String> {
    let list = list.as_array().unwrap().iter();
    list.map(|s| text(&s["name"])).collect()
}

#[tokio::test]
async fn an_entry_is_seen_by_operators_and_changed_by_editors() {
    let app = TestApp::new().await;
    let mut ed = editor(&app).await;
    let url = entry(&mut ed, "Survey").await;
    let made = page(&mut ed, &url, "Login", LOGIN).await;
    let one = format!("{url}/stages/{}", text(&made["id"]));
    let upload = format!("{one}/files?path=img/logo.png");
    let (status, file) = ed.upload(&upload, "file", "logo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{file}");
    let file = format!("{one}/files/{}", text(&file["id"]));
    let email = json!({"subject": "Hello"});
    let (status, v) = ed.put(&format!("{url}/email"), email).await;
    assert!(status.is_success(), "{v}");

    let view = json!({"html": "<p>x", "view": "design"});
    let reads = [
        (Method::GET, LIBRARY.to_string(), None),
        (Method::GET, url.clone(), None),
        (Method::GET, one.clone(), None),
        (Method::GET, format!("{one}/files"), None),
        (Method::POST, format!("{one}/view"), Some(view)),
        (Method::POST, format!("{url}/preview"), Some(json!({}))),
        (Method::GET, format!("{url}/email"), None),
        (Method::GET, format!("{url}/email/preview"), None),
    ];
    let writes = [
        (
            Method::POST,
            LIBRARY.to_string(),
            Some(json!({"name": "x"})),
        ),
        (Method::PATCH, url.clone(), Some(json!({"name": "x"}))),
        (
            Method::PUT,
            format!("{url}/order"),
            Some(json!({"stages": [made["id"]]})),
        ),
        (
            Method::POST,
            format!("{url}/stages"),
            Some(json!({"name": "x"})),
        ),
        (
            Method::POST,
            format!("{url}/import"),
            Some(json!({"name": "x", "html": "<p>x"})),
        ),
        (
            Method::PATCH,
            one.clone(),
            Some(json!({"version": 1, "name": "x"})),
        ),
        (
            Method::POST,
            format!("{one}/files?path=a.png"),
            Some(json!({})),
        ),
        (
            Method::PUT,
            format!("{url}/email"),
            Some(json!({"version": 1, "subject": "Hi"})),
        ),
        (Method::DELETE, file, None),
        (Method::DELETE, one.clone(), None),
        (Method::DELETE, url.clone(), None),
    ];

    let acme = app.company("Acme").await;
    let mut operator = app.member_without_mfa(acme, &["operator"]).await;
    let mut admin = app.admin().await;
    for (who, client, can_change) in [
        ("operator", &mut operator.client, false),
        ("administrator", &mut admin, true),
        ("editor", &mut ed, true),
    ] {
        for (method, path, body) in &reads {
            let (status, v, _) = client.call(method.clone(), path, body.clone(), &[]).await;
            assert_eq!(status, StatusCode::OK, "{who} {method} {path} {v}");
        }
        let (_, v) = client.get(&url).await;
        assert_eq!(v["library"], json!({"can_change": can_change}), "{who}");
        assert_eq!(v["company"], Value::Null);
    }
    for (method, path, body) in &writes {
        let client = &mut operator.client;
        let (status, v, _) = client.call(method.clone(), path, body.clone(), &[]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} {v}");
    }

    // A client's own staff can be reviewers and viewers. Entries come from work for others.
    let mut nobody = vec![
        app.member_with_mfa(acme, &["reviewer", "viewer"])
            .await
            .client,
    ];
    let (name, password) = app.user(false).await;
    nobody.push(app.sign_in(&name, &password).await);
    let (name, password) = app.user(true).await;
    nobody.push(app.sign_in(&name, &password).await);
    // Whoever is no operator any more sees nothing from this moment on.
    let change = "UPDATE company_members SET role = 'viewer' WHERE role = 'operator'";
    sql(&app, change).await;
    nobody.push(operator.client);
    for (number, client) in nobody.iter_mut().enumerate() {
        for (method, path, body) in reads.iter().chain(&writes) {
            let (status, v, _) = client.call(method.clone(), path, body.clone(), &[]).await;
            assert_eq!(
                status,
                StatusCode::NOT_FOUND,
                "{number} {method} {path} {v}"
            );
        }
    }
    let answer = app.client().get(&url).await;
    assert_eq!(answer.0, StatusCode::UNAUTHORIZED);

    // An editor sees no scenario of a company.
    let mut op = app.member(acme, &["operator"]).await;
    let all = format!("/api/v1/companies/{acme}/scenarios");
    let (_, theirs) = op.post(&all, json!({"name": "Theirs"})).await;
    let theirs = format!("/api/v1/scenarios/{}", text(&theirs["id"]));
    assert_eq!(ed.get(&theirs).await.0, StatusCode::NOT_FOUND);
    assert_eq!(names(&ed.get(LIBRARY).await.1), ["Survey"]);
    assert_eq!(names(&op.get(&all).await.1), ["Theirs"]);

    for (method, path, body) in &writes[1..] {
        if path.contains("files?") {
            continue;
        }
        let (status, v, _) = ed.call(method.clone(), path, body.clone(), &[]).await;
        assert!(status.is_success(), "{method} {path} {status} {v}");
    }
    assert_eq!(ed.get(&url).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.stored_file_count().await, 0);
}

#[tokio::test]
async fn nothing_gets_into_the_library_by_mistake() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let engagement = app.engagement(acme).await;
    let campaign = Uuid::new_v4();
    sql(
        &app,
        &format!(
            "INSERT INTO campaigns (id, engagement_id, name, test_token) \
             VALUES ('{campaign}', '{engagement}', 'Spring', '')"
        ),
    )
    .await;
    let (acme, campaign) = (format!("'{acme}'"), format!("'{campaign}'"));
    let mut results = Vec::new();
    for (company, in_library, campaign) in [
        ("NULL", "false", "NULL"),
        (&acme, "true", "NULL"),
        ("NULL", "true", &campaign),
        ("NULL", "DEFAULT", "NULL"),
        // These two are as they should be.
        ("NULL", "true", "NULL"),
        (&acme, "false", &campaign),
    ] {
        let insert = format!(
            "INSERT INTO scenarios (id, company_id, name, in_library, campaign_id) \
             VALUES ('{}', {company}, 'x', {in_library}, {campaign})",
            Uuid::new_v4()
        );
        let done = sqlx::raw_sql(&insert).execute(&app.ctx.db.pool).await;
        results.push(done.is_ok());
    }
    assert_eq!(results, [false, false, false, false, true, true]);
}

#[tokio::test]
async fn an_entry_names_only_the_kind_of_a_service() {
    let app = TestApp::new().await;
    let mut ed = editor(&app).await;
    let url = entry(&mut ed, "Survey").await;
    let made = page(&mut ed, &url, "Login", LOGIN).await;
    let one = format!("{url}/stages/{}", text(&made["id"]));
    let missing = |s: &Value| -> Vec<String> {
        let list = s["missing"].as_array().unwrap().iter();
        let list = list.filter(|m| m["about"] == "service");
        list.map(|m| text(&m["text"])).collect()
    };
    let (_, s) = ed.get(&url).await;
    let text_of_entry = "Choose the kind of service that this page asks a password for.";
    assert_eq!(missing(&s), [text_of_entry]);

    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let services = format!("/api/v1/companies/{acme}/services");
    let (_, vpn) = op
        .post(&services, json!({"name": "Acme VPN", "kind": "vpn"}))
        .await;
    for (body, about) in [
        (json!({"version": 1, "service": vpn["id"]}), "service"),
        (
            json!({"version": 1, "service_kind": "castle"}),
            "service_kind",
        ),
        (json!({"version": 1, "service_kind": 5}), "service_kind"),
    ] {
        let (status, v) = ed.patch(&one, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v[about].is_array(), "{v}");
    }
    let (status, v) = ed
        .patch(&one, json!({"version": 1, "service_kind": "vpn"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["service_kind"], "vpn");
    let (_, s) = ed.get(&url).await;
    assert!(missing(&s).is_empty(), "{s}");
    let (_, all) = ed.get(LIBRARY).await;
    assert_eq!(all[0]["asks"], json!(["vpn"]));

    // In a company it is the other way round.
    let all = format!("/api/v1/companies/{acme}/scenarios");
    let (_, theirs) = op.post(&all, json!({"name": "Theirs"})).await;
    let theirs = format!("/api/v1/scenarios/{}", text(&theirs["id"]));
    let made = page(&mut op, &theirs, "Login", LOGIN).await;
    let one = format!("{theirs}/stages/{}", text(&made["id"]));
    let (status, v) = op
        .patch(&one, json!({"version": 1, "service_kind": "vpn"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["service_kind"].is_array(), "{v}");
    let (status, v) = op
        .patch(&one, json!({"version": 1, "service": vpn["id"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn an_entry_has_no_rules_about_people() {
    let app = TestApp::new().await;
    let mut ed = editor(&app).await;
    let url = entry(&mut ed, "Survey").await;
    let made = page(&mut ed, &url, "Login", LOGIN).await;
    let one = format!("{url}/stages/{}", text(&made["id"]));
    let finish = json!({"do": "finish"});
    let rules = json!([
        {"field": "user", "test": {"is": "empty"}, "then": finish},
        {"person": "position", "test": {"is": "contains", "value": "Director"}, "then": finish},
    ]);
    // It is said while somebody writes it, and when it is to be saved.
    let body = json!({"html": LOGIN, "rules": rules, "view": "none"});
    let (_, seen) = ed.post(&format!("{one}/view"), body).await;
    let (status, refused) = ed.patch(&one, json!({"version": 1, "rules": rules})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    for v in [&seen, &refused] {
        let problems = v["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 1, "{v}");
        assert_eq!(problems[0]["rule"], 1, "{v}");
        let said = text(&problems[0]["text"]);
        assert!(said.contains("Only a scenario of a company"), "{said}");
    }
}

#[tokio::test]
async fn an_entry_works_like_any_scenario() {
    let app = TestApp::new().await;
    let mut ed = editor(&app).await;
    let body = json!({
        "name": " Survey ", "description": "What it is about", "language": "pl",
    });
    let (status, s) = ed.post(LIBRARY, body).await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    let url = format!("/api/v1/scenarios/{}", text(&s["id"]));
    let about = |s: &Value| ["name", "description", "language"].map(|n| text(&s[n]));
    assert_eq!(about(&s), ["Survey", "What it is about", "pl"]);
    for (body, field) in [
        (json!({"name": ""}), "name"),
        (json!({"language": "Polish"}), "language"),
        (json!({"description": "x".repeat(501)}), "description"),
    ] {
        let (status, v) = ed.patch(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v[field].is_array(), "{v}");
    }
    let (_, s) = ed.patch(&url, json!({"description": "Another one"})).await;
    assert_eq!(about(&s), ["Survey", "Another one", "pl"]);

    let made = page(&mut ed, &url, "Login", LOGIN).await;
    let one = format!("{url}/stages/{}", text(&made["id"]));
    let upload = format!("{one}/files?path=img/logo.png");
    assert_eq!(
        ed.upload(&upload, "file", "logo.png", PNG).await.0,
        StatusCode::CREATED
    );
    let html = format!("{LOGIN}<p>More");
    let (status, v) = ed.patch(&one, json!({"version": 1, "html": html})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, v) = ed
        .put(
            &format!("{url}/email"),
            json!({"subject": "From {{ company.name }}"}),
        )
        .await;
    assert!(status.is_success(), "{v}");

    // Without a company there is a made-up one to look at.
    let (_, shown) = ed.post(&format!("{url}/preview"), json!({})).await;
    let shown = text(&shown["html"]);
    assert!(
        shown.contains("Example Company, support@example.com"),
        "{shown}"
    );
    assert!(shown.contains("data:image/png;base64,"), "{shown}");
    let (_, email) = ed.get(&format!("{url}/email/preview")).await;
    assert_eq!(email["subject"], "From Example Company");

    // The log says where it happened, and names no company.
    let mut admin = app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=page.updated").await;
    let entry = log["results"][0].clone();
    assert_eq!(entry["data"]["library"], true, "{log}");
    assert!(entry["data"].get("company").is_none(), "{log}");

    // A company takes nothing of the library with it.
    let acme = app.company("Acme").await;
    let (status, v) = admin.delete(&format!("/api/v1/companies/{acme}")).await;
    assert!(status.is_success(), "{v}");
    assert_eq!(names(&ed.get(LIBRARY).await.1), ["Survey"]);
    assert_eq!(app.stored_file_count().await, 1);
}

#[tokio::test]
async fn the_library_begins_with_the_example() {
    // An installation of the version before, with a scenario of its own.
    let app = TestApp::at_version(20261223000900).await;
    let acme = app.company("Acme").await;
    let theirs = format!(
        "INSERT INTO scenarios (id, company_id, name) VALUES ('{}', '{acme}', 'Old one')",
        Uuid::new_v4()
    );
    sql(&app, &theirs).await;
    app.ctx.db.migrate().await.unwrap();
    // Two servers start at once.
    let (one, other) = tokio::join!(library::begin(&app.ctx), library::begin(&app.ctx));
    one.unwrap();
    other.unwrap();

    let mut ed = editor(&app).await;
    let (_, list) = ed.get(LIBRARY).await;
    assert_eq!(names(&list), ["Staff survey with sign-in"]);
    let example = &list[0];
    assert_eq!(example["language"], "en");
    assert_eq!(example["asks"], json!(["vpn"]));
    assert_eq!(example["missing"], 0);
    assert!(!text(&example["description"]).is_empty());
    assert_eq!(example["tags"], json!(["Awareness", "Phishing", "Survey"]));
    let mut op = app.member(acme, &["operator"]).await;
    let (_, old) = op.get(&format!("/api/v1/companies/{acme}/scenarios")).await;
    assert_eq!(names(&old), ["Old one"]);
    assert_eq!(old[0]["tags"], json!([]));

    // Whoever deletes it does not want it back.
    let url = format!("/api/v1/scenarios/{}", text(&example["id"]));
    assert_eq!(ed.delete(&url).await.0, StatusCode::NO_CONTENT);
    library::begin(&app.ctx).await.unwrap();
    assert_eq!(ed.get(LIBRARY).await.1, json!([]));
}

#[tokio::test]
async fn a_company_begins_with_an_empty_scenario() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let body = json!({"name": "New", "description": "For the spring", "language": "pl"});
    let url = format!("/api/v1/companies/{acme}/scenarios");
    let (status, s) = op.post(&url, body).await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    assert_eq!(s["description"], "For the spring");
    assert_eq!(s["language"], "pl");
    assert_eq!(s["stages"], json!([]));
    let (status, v) = op.post(&url, json!({"name": " "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}
