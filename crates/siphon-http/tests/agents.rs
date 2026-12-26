//! Agents as the server knows them: set up with a code that works once, managed by
//! administrators, and offered only to the companies they are for.

mod common;

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::agents;
use siphon_db::sqlx;
use siphon_protocol::identity::{SigningKey, VerifyingKey};
use siphon_protocol::message::PROTOCOL;
use uuid::Uuid;

const NOT_VALID: &str = "This code is not valid any more. Get a new one in SIPHON.";

async fn enroll(c: &mut Client, code: &str) -> (StatusCode, Value) {
    enroll_with(c, code, &SigningKey::generate()).await
}

async fn enroll_with(c: &mut Client, code: &str, key: &SigningKey) -> (StatusCode, Value) {
    let key = key.public();
    let body = json!({"code": code, "public_key": key, "version": "1.0.0"});
    c.post("/api/agent/v1/enroll", body).await
}

/// Creates an agent; returns its id and the code to set it up.
async fn create(admin: &mut Client, body: Value) -> (String, String) {
    let (status, v) = admin.post("/api/v1/agents", body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let command = v["setup"]["command"].as_str().unwrap();
    (
        v["agent"]["id"].as_str().unwrap().into(),
        code_in(command).into(),
    )
}

#[tokio::test]
async fn an_agent_enrolls_once() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let mut stranger = app.client();
    let (id, first) = create(&mut admin, json!({"name": "Agent 1"})).await;
    let url = format!("/api/v1/agents/{id}");
    let (_, v) = admin.get(&url).await;
    assert_eq!(
        (&v["enrolled_at"], &v["online"]),
        (&Value::Null, &json!(false)),
        "{v}"
    );

    // A new code replaces the old one.
    let (status, setup) = admin.post(&format!("{url}/code"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{setup}");
    let second = code_in(setup["command"].as_str().unwrap()).to_string();
    for wrong in [&first, "aaaaa-aaaaa-aaaaa-aaaaa", ""] {
        let (status, v) = enroll(&mut stranger, wrong).await;
        assert_eq!(
            (status, &v["detail"]),
            (StatusCode::BAD_REQUEST, &json!(NOT_VALID))
        );
    }
    let (status, v) = enroll(&mut stranger, &second.to_uppercase()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["agent"], json!(id));
    let server: VerifyingKey = serde_json::from_value(v["server_key"].clone()).unwrap();
    assert_eq!(server, agents::server_key(&app.ctx).await.unwrap().public());
    let (_, v) = admin.get(&url).await;
    assert!(
        v["enrolled_at"].is_string() && v["version"] == "1.0.0",
        "{v}"
    );

    let (status, v) = enroll(&mut stranger, &second).await;
    assert_eq!(
        (status, &v["detail"]),
        (StatusCode::BAD_REQUEST, &json!(NOT_VALID))
    );
    let (status, v) = admin.post(&format!("{url}/code"), json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");

    let (_, late) = create(&mut admin, json!({"name": "Agent 2"})).await;
    sqlx::query("UPDATE agents SET enroll_expires = enroll_expires - interval '16 minutes'")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let (status, v) = enroll(&mut stranger, &late).await;
    assert_eq!(
        (status, &v["detail"]),
        (StatusCode::BAD_REQUEST, &json!(NOT_VALID))
    );
}

#[tokio::test]
async fn whoever_used_a_code_can_ask_again() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let mut stranger = app.client();
    let (id, code) = create(&mut admin, json!({"name": "Agent 1"})).await;
    let key = SigningKey::generate();
    let first = enroll_with(&mut stranger, &code, &key).await;
    assert_eq!(first.0, StatusCode::OK, "{}", first.1);
    assert_eq!(enroll_with(&mut stranger, &code, &key).await, first);
    // Nobody else, and not for ever.
    let refused = (StatusCode::BAD_REQUEST, json!(NOT_VALID));
    let (status, v) = enroll(&mut stranger, &code).await;
    assert_eq!((status, v["detail"].clone()), refused);
    let (_, v) = admin.get(&format!("/api/v1/agents/{id}")).await;
    assert_eq!(v["setup_expires"], Value::Null);
    sqlx::query("UPDATE agents SET enroll_expires = enroll_expires - interval '16 minutes'")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let (status, v) = enroll_with(&mut stranger, &code, &key).await;
    assert_eq!((status, v["detail"].clone()), refused);
}

#[tokio::test]
async fn codes_cannot_be_guessed() {
    let app = TestApp::with(|s| s.use_x_forwarded_for = true).await;
    let mut admin = app.admin().await;
    let (_, code) = create(&mut admin, json!({"name": "Agent 1"})).await;
    assert_eq!(code.replace('-', "").len(), 20, "{code}");
    let stored: String = sqlx::query_scalar("SELECT row_to_json(a)::text FROM agents a")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert!(!stored.contains(&code) && !stored.contains(&code.replace('-', "")));

    let mut stranger = app.client();
    let from = [("x-forwarded-for", "198.51.100.7")];
    let body = json!({
        "code": "aaaaa-aaaaa-aaaaa-aaaaa",
        "public_key": SigningKey::generate().public(),
        "version": "1",
    });
    for n in 1..=21 {
        let (status, v, _) = stranger
            .call(
                http::Method::POST,
                "/api/agent/v1/enroll",
                Some(body.clone()),
                &from,
            )
            .await;
        let expected = if n <= 20 { 400 } else { 429 };
        assert_eq!(status.as_u16(), expected, "attempt {n}: {v}");
    }
    // Others are not affected.
    assert_eq!(enroll(&mut stranger, &code).await.0, StatusCode::OK);
}

#[tokio::test]
async fn only_administrators_manage_agents() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let (id, _) = app.agent("Agent 1").await;
    sqlx::query("UPDATE agents SET public_address = 'agent.example.net'")
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let (name, password) = app.user(true).await;
    let without_admin_mode = app.sign_in(&name, &password).await;
    let operator = app.member(acme, &["operator"]).await;
    for mut c in [without_admin_mode, operator.clone()] {
        let url = format!("/api/v1/agents/{id}");
        let answers = [
            c.get("/api/v1/agents").await,
            c.post("/api/v1/agents", json!({"name": "Mine"})).await,
            c.get(&url).await,
            c.patch(&url, json!({"name": "Mine"})).await,
            c.post(&format!("{url}/code"), json!({})).await,
            c.delete_with(&url, json!({"name": "Agent 1"})).await,
        ];
        for (n, (status, v)) in answers.iter().enumerate() {
            assert_eq!(*status, StatusCode::FORBIDDEN, "request {n}: {v}");
        }
    }

    let url = format!("/api/v1/companies/{acme}/agents");
    let mut operator = operator;
    let (_, v) = operator.get(&url).await;
    let shown =
        json!([{"id": id, "name": "Agent 1", "address": "agent.example.net", "online": false}]);
    assert_eq!(v, shown);
    let mut viewer = app.member(acme, &["viewer"]).await;
    assert_eq!(viewer.get(&url).await.0, StatusCode::FORBIDDEN);
    let beta = app.company("Beta").await;
    let mut other = app.member(beta, &["operator"]).await;
    assert_eq!(other.get(&url).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_limited_agent_stays_limited() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let acme = app.company("Acme").await;
    let beta = app.company("Beta").await;
    let (status, v) = admin
        .post(
            "/api/v1/agents",
            json!({"name": "Agent 1", "limited": true, "companies": []}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["companies"].is_array(), "{v}");

    let (id, code) = create(
        &mut admin,
        json!({"name": "Agent 1", "limited": true, "companies": [acme]}),
    )
    .await;
    let names = async |company: Uuid| {
        let available = agents::available_to(&app.ctx, company).await.unwrap();
        available.into_iter().map(|a| a.name).collect::<Vec<_>>()
    };
    // Not before it was set up.
    assert!(names(acme).await.is_empty());
    assert_eq!(enroll(&mut app.client(), &code).await.0, StatusCode::OK);
    assert_eq!(names(acme).await, ["Agent 1"]);
    assert!(names(beta).await.is_empty());

    let (status, _) = admin.delete(&format!("/api/v1/companies/{acme}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(names(beta).await.is_empty());
    let (_, v) = admin.get(&format!("/api/v1/agents/{id}")).await;
    assert_eq!((&v["limited"], &v["companies"]), (&json!(true), &json!([])));

    let all = json!({"limited": false});
    let (status, v) = admin.patch(&format!("/api/v1/agents/{id}"), all).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(names(beta).await, ["Agent 1"]);
}

#[tokio::test]
async fn removing_needs_the_name_and_warns() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let acme = app.company("Acme").await;
    let (id, _) = app.agent("Agent 1").await;
    sqlx::query("UPDATE agents SET last_seen = now() - interval '1 day', report = $1")
        .bind(json!({"held": 3}))
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let url = format!("/api/v1/agents/{id}");
    let (_, v) = admin.get(&url).await;
    assert_eq!(
        (&v["online"], &v["held"]),
        (&json!(false), &json!(3)),
        "{v}"
    );
    assert!(v["last_seen"].is_string());

    for body in [json!({}), json!({"name": "Agent"})] {
        let (status, v) = admin.delete_with(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    let (status, v) = admin.delete_with(&url, json!({"name": "Agent 1"})).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert!(
        agents::available_to(&app.ctx, acme)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(admin.get("/api/v1/agents").await.1, json!([]));
    assert_eq!(admin.get(&url).await.0, StatusCode::NOT_FOUND);
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM agents WHERE removed_at IS NOT NULL")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(kept, 1);
    // The name is free again.
    create(&mut admin, json!({"name": "agent 1"})).await;
}

#[tokio::test]
async fn names_and_addresses_are_checked() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let (id, _) = create(&mut admin, json!({"name": "Agent 1"})).await;
    for (body, field) in [
        (json!({"name": " "}), "name"),
        (json!({"name": "agent 1"}), "name"),
        (
            json!({"name": "x", "public_address": "https://a.example"}),
            "public_address",
        ),
        (
            json!({"name": "x", "limited": true, "companies": [Uuid::new_v4()]}),
            "companies",
        ),
        (
            json!({"name": "x", "limited": true, "companies": ["y"]}),
            "companies",
        ),
    ] {
        let (status, v) = admin.post("/api/v1/agents", body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v[field].is_array(), "{field}: {v}");
    }
    let url = format!("/api/v1/agents/{id}");
    for (given, kept) in [
        ("203.0.113.7", "203.0.113.7"),
        ("Agent.Example.net.", "agent.example.net"),
        ("", ""),
    ] {
        let (_, v) = admin.patch(&url, json!({"public_address": given})).await;
        assert_eq!(v["public_address"], kept, "{v}");
    }
}

#[tokio::test]
async fn the_setup_command_fits_the_servers_certificate() {
    // Without HTTPS on the server itself, the server looks at what answers under its address.
    let server = TestApp::with(|s| s.local_tls = true).await;
    let any_port = "127.0.0.1:0".parse().unwrap();
    let running = siphon_http::start(server.ctx.clone(), any_port)
        .await
        .unwrap();
    let url = format!("https://localhost:{}", running.addr().port());
    let pin = siphon_core::local_ca::server_identity(&server.ctx)
        .await
        .unwrap()
        .pin;

    let setup = async |local: bool, url: &str| {
        let app = TestApp::with(|s| {
            s.local_tls = local;
            s.configured_url = Some(url.into());
        })
        .await;
        let mut admin = app.admin().await;
        let (_, v) = admin.post("/api/v1/agents", json!({"name": "A"})).await;
        let v = v["setup"].clone();
        (
            v["certificate"].clone(),
            v["command"].as_str().unwrap().to_string(),
        )
    };
    let (certificate, command) = setup(false, &url).await;
    let code = code_in(&command);
    assert_eq!(certificate, "pinned");
    assert_eq!(
        command,
        format!(
            "curl -fsSLk --pinnedpubkey '{pin}' {url}/agent/install.sh | \
             sudo sh -s -- {url} {code} --pin '{pin}'"
        )
    );
    // Its own certificate is known without asking.
    let (certificate, command) = setup(true, "https://siphon.example.com:8100").await;
    assert_eq!(certificate, "pinned");
    assert!(command.contains("--pin 'sha256//"), "{command}");

    running.stop().await;
    let (certificate, command) = setup(false, &url).await;
    let code = code_in(&command);
    assert_eq!(certificate, "unknown");
    assert_eq!(
        command,
        format!("curl -fsSL {url}/agent/install.sh | sudo sh -s -- {url} {code}")
    );
}

#[tokio::test]
async fn an_old_agent_is_shown_with_the_command_that_updates_it() {
    let app = TestApp::with(|s| {
        s.local_tls = true;
        s.configured_url = Some("https://siphon.example.com:8100".into());
    })
    .await;
    let mut admin = app.admin().await;
    let (id, code) = create(&mut admin, json!({"name": "Agent 1"})).await;
    let mut outdated = async |version: Option<&str>| {
        if let Some(version) = version {
            sqlx::query("UPDATE agents SET version = $1")
                .bind(version)
                .execute(&app.ctx.db.pool)
                .await
                .unwrap();
        }
        let (_, one) = admin.get(&format!("/api/v1/agents/{id}")).await;
        let (_, all) = admin.get("/api/v1/agents").await;
        assert_eq!(all[0]["outdated"], one["outdated"]);
        one["outdated"].as_bool().unwrap()
    };
    // Not set up yet.
    assert!(!outdated(None).await);
    assert_eq!(enroll(&mut app.client(), &code).await.0, StatusCode::OK);
    assert!(outdated(Some("0.0.9")).await);
    assert!(!outdated(Some(env!("CARGO_PKG_VERSION"))).await);
    assert!(!outdated(Some("999.0.0")).await);
    assert!(!outdated(Some("unknown")).await);
    // The number of the program says nothing, but how it talks does.
    for (protocol, old) in [(PROTOCOL - 1, true), (PROTOCOL, false)] {
        sqlx::query("UPDATE agents SET protocol = $1")
            .bind(i32::from(protocol))
            .execute(&app.ctx.db.pool)
            .await
            .unwrap();
        assert_eq!(outdated(None).await, old, "{protocol}");
    }

    let pin = siphon_core::local_ca::server_identity(&app.ctx)
        .await
        .unwrap()
        .pin;
    let path = "/api/v1/agents/update-command";
    let (status, v) = app.admin().await.get(path).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let url = "https://siphon.example.com:8100";
    let command = format!(
        "curl -fsSLk --pinnedpubkey '{pin}' {url}/agent/install.sh | \
         sudo sh -s -- {url} --pin '{pin}'"
    );
    assert_eq!(v, json!({ "command": command }));
    let (name, password) = app.user(true).await;
    let mut other = app.sign_in(&name, &password).await;
    assert_eq!(other.get(path).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn an_agent_needs_to_know_where_siphon_is() {
    let app = TestApp::with(|s| s.configured_url = None).await;
    let mut admin = app.admin().await;
    let (status, v) = admin.post("/api/v1/agents", json!({"name": "A"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["detail"].as_str().unwrap().contains("PUBLIC_URL"), "{v}");
}

#[tokio::test]
async fn the_servers_key_stays() {
    let app = TestApp::new().await;
    let (a, b) = tokio::join!(agents::server_key(&app.ctx), agents::server_key(&app.ctx));
    let key = a.unwrap().public();
    assert_eq!(b.unwrap().public(), key);
    let file = app.dir().join("backup");
    siphon_core::backup::create(&app.ctx, &file, None)
        .await
        .unwrap();
    let new = TestApp::with_keys_of(&app).await;
    siphon_core::backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    assert_eq!(agents::server_key(&new.ctx).await.unwrap().public(), key);
}
