//! What AXIOM may ask, and for whom.

use chrono::Utc;
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;

mod common;
#[path = "common/axiom.rs"]
mod signed;
use common::*;
use signed::{Axiom, Sent, new_code};

const CONNECTIONS: &str = "/api/v1/users/self/axiom";

async fn sql(app: &TestApp, change: &str) {
    let done = sqlx::raw_sql(change).execute(&app.ctx.db.pool).await;
    done.unwrap();
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

/// The entries of the audit log about connections, the newest first.
async fn log(app: &TestApp) -> Vec<(String, Value)> {
    let mut admin = app.admin().await;
    let (status, v) = admin.get("/api/v1/utils/auditlog?type=user").await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let entries = v["results"].as_array().unwrap().iter();
    let mine = entries.filter(|e| e["type"].as_str().unwrap().contains("axiom"));
    mine.map(|e| (e["type"].as_str().unwrap().into(), e.clone()))
        .collect()
}

#[tokio::test]
async fn without_a_key_there_is_no_plugin() {
    let app = TestApp::new().await;
    let mut axiom = Axiom::new(&app).await;
    let mut unknown = app.client();
    let (_, unknown) = unknown.get("/api/nothing").await;
    sql(&app, "DELETE FROM config_values").await;
    let ids = ["AXIOM_PLUGIN_SECRET".to_string()];
    let reload = siphon_core::configuration::reload_ids(&app.ctx, &ids).await;
    reload.unwrap();
    for (method, path) in [
        (Method::GET, "/me"),
        (Method::PUT, "/me"),
        (Method::POST, "/connection"),
        (Method::GET, "/nothing"),
        (Method::GET, ""),
    ] {
        let (status, body) = axiom.ask(method, path, Some(json!({}))).await;
        assert_eq!((status, &body), (StatusCode::NOT_FOUND, &unknown), "{path}");
    }
    let member = app.company("Acme").await;
    let member = app.member_without_mfa(member, &["viewer"]).await;
    let mut browser = app.confirmed(&member.name, &member.password).await;
    let (status, v) = browser.get(CONNECTIONS).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v, json!({"available": false, "connections": []}));
    let (status, _) = browser
        .post(&format!("{CONNECTIONS}/code"), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_key_must_look_like_one() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let settings = "/api/v1/utils/configuration";
    for wrong in ["secret", &"g".repeat(64), &"a".repeat(63)] {
        let body = json!({"AXIOM_PLUGIN_SECRET": wrong});
        let (status, v) = admin.post(settings, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        let why = v["AXIOM_PLUGIN_SECRET"][0].as_str().unwrap();
        assert!(why.contains("64 digits and letters"), "{why}");
    }
    let key = "0f1e2d3c".repeat(8);
    for right in [key.clone(), format!(" {key}\n")] {
        let body = json!({"AXIOM_PLUGIN_SECRET": right});
        let (status, v) = admin.post(settings, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert!(!v.to_string().contains(&key), "{v}");
        let mut axiom = Axiom::new(&app).await;
        // As if this were the key of that AXIOM.
        let body = json!({"AXIOM_PLUGIN_SECRET": right});
        admin.post(settings, body).await;
        axiom.key = key.clone();
        assert_eq!(axiom.get("/me").await.0, StatusCode::OK);
    }
    let body = json!({"AXIOM_PLUGIN_SECRET": null});
    let (status, _) = admin.post(settings, body).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn only_what_axiom_signed_is_answered() {
    let app = TestApp::new().await;
    let mut axiom = Axiom::new(&app).await;
    let stranger = axiom.colleague("stranger");
    let sent = axiom.sign(Method::GET, "/me?a=b+c%20d", vec![]);
    let (status, body) = axiom.send(sent.clone()).await;
    assert_eq!(status, StatusCode::OK, "{:?}", json_of(&body));

    let changed = |change: &dyn Fn(&mut Sent)| {
        let mut other = sent.clone();
        change(&mut other);
        other
    };
    let user = stranger
        .sign(Method::GET, "/me", vec![])
        .header("x-axiom-user")
        .clone();
    let mut other_key = axiom.clone();
    other_key.key = axiom.key.chars().rev().collect();
    let all = [
        ("no signature at all", {
            let mut nothing = sent.clone();
            nothing.headers.clear();
            nothing
        }),
        ("path", changed(&|s| s.path = "/nothing".into())),
        ("query", changed(&|s| s.query = "a=b+c%20e".into())),
        ("no query", changed(&|s| s.query.clear())),
        ("query decoded", changed(&|s| s.query = "a=b+c+d".into())),
        ("body", changed(&|s| s.body = b"{}".to_vec())),
        ("method", changed(&|s| s.method = Method::DELETE)),
        (
            "user",
            changed(&|s| *s.header("x-axiom-user") = user.clone()),
        ),
        ("no user", sent.clone().without("x-axiom-user")),
        ("no time", sent.clone().without("x-axiom-timestamp")),
        (
            "time",
            changed(&|s| s.header("x-axiom-timestamp").push('0')),
        ),
        (
            "other plugin",
            changed(&|s| *s.header("x-axiom-plugin") = stranger.user.to_string()),
        ),
        ("no plugin", sent.clone().without("x-axiom-plugin")),
        ("other key", other_key.sign(Method::GET, "/me", vec![])),
        (
            "other key, unknown address",
            other_key.sign(Method::GET, "/nothing", vec![]),
        ),
        // AXIOM never sends these, whatever they are signed with.
        ("dots", axiom.sign(Method::GET, "/x/../me", vec![])),
        ("dot", axiom.sign(Method::GET, "/./me", vec![])),
        ("backslash", axiom.sign(Method::GET, "/x\\me", vec![])),
        ("dots in percent", {
            let mut s = axiom.sign(Method::GET, "/x/../me", vec![]);
            s.path = "/x/%2e%2e/me".into();
            s
        }),
        ("slash in percent", {
            let mut s = axiom.sign(Method::GET, "/x/me", vec![]);
            s.path = "/x%2Fme".into();
            s
        }),
        ("not UTF-8", {
            let mut s = axiom.sign(Method::GET, "/x", vec![]);
            s.path = "/%ff".into();
            s
        }),
    ];
    let mut answers = Vec::new();
    for (what, sent) in all {
        let (status, body) = axiom.send(sent).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{what}");
        answers.push((what, body));
    }
    for (what, body) in &answers {
        assert_eq!(body, &answers[0].1, "{what}");
    }
    let v = json_of(&answers[0].1);
    assert_eq!(v["code"], "axiom-refused");
    assert_eq!(
        v["detail"],
        "SIPHON does not know this AXIOM. An administrator of SIPHON finds out more under Administration, AXIOM."
    );

    // Only whoever has the key learns what there is.
    let (status, _) = axiom.get("/nothing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = axiom.get("/działy/łódź?q=a+b").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = axiom.ask(Method::PUT, "/me", None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn clocks_and_old_versions_are_named() {
    let app = TestApp::new().await;
    let mut axiom = Axiom::new(&app).await;
    let now = Utc::now().timestamp();
    for (seconds, words) in [
        (
            -540,
            "The clock of AXIOM is 9 minutes behind the one of SIPHON.",
        ),
        (
            400,
            "The clock of AXIOM is 7 minutes ahead of the one of SIPHON.",
        ),
        (
            -7300,
            "The clock of AXIOM is 2 hours behind the one of SIPHON.",
        ),
    ] {
        let sent = axiom.sign_at(Method::GET, "/me", vec![], now + seconds);
        let (status, body) = axiom.send(sent).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let v = json_of(&body);
        assert_eq!(v["code"], "axiom-clock");
        let said = v["detail"].as_str().unwrap();
        assert!(said.starts_with(words), "{said}");
    }
    for seconds in [-290, 290] {
        let sent = axiom.sign_at(Method::GET, "/me", vec![], now + seconds);
        assert_eq!(axiom.send(sent).await.0, StatusCode::OK, "{seconds}");
    }
    let old = axiom.sign(Method::GET, "/me", vec![]);
    let (status, body) = axiom.send(old.without("x-axiom-signature-v2")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let v = json_of(&body);
    assert_eq!(v["code"], "axiom-old");
    assert_eq!(
        v["detail"],
        "This AXIOM is too old for SIPHON. Update AXIOM and try again."
    );
}

#[tokio::test]
async fn a_code_connects_once() {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut axiom = Axiom::new(&app).await;
    let (_, v) = axiom.get("/me").await;
    assert_eq!(
        v,
        json!({"connected": false, "address": "https://localhost:9"})
    );

    // Only in the browser, by somebody who has just said who they are.
    let mut browser = app.sign_in(&member.name, &member.password).await;
    let code = format!("{CONNECTIONS}/code");
    let (status, v) = browser.post(&code, json!({})).await;
    assert_eq!(
        (status, &v["code"]),
        (StatusCode::FORBIDDEN, &json!("reauth-required"))
    );
    let mut browser = app.confirmed(&member.name, &member.password).await;
    let tokens = "/api/v1/users/self/apitokens";
    let (_, token) = browser.post(tokens, json!({"name": "x"})).await;
    let mut api = app.client();
    api.bearer = Some(token["token"].as_str().unwrap().into());
    for path in [CONNECTIONS, &code] {
        let (status, _) = match path == CONNECTIONS {
            true => api.get(path).await,
            false => api.post(path, json!({})).await,
        };
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }

    let first = new_code(&mut browser).await;
    let second = new_code(&mut browser).await;
    let wrong = |v: &Value| {
        let why = v["code"][0].as_str().unwrap();
        assert!(why.contains("Profile, Security"), "{v}");
    };
    let (status, v) = axiom.post("/connection", json!({"code": first})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    wrong(&v);
    for nothing in [json!({}), json!({"code": 7}), json!({"code": ""})] {
        let (status, v) = axiom.post("/connection", nothing).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
    // Spaces, dashes and capital letters do not matter.
    let typed = second.replace('-', " ").to_uppercase();
    let (status, v) = axiom.post("/connection", json!({"code": typed})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let expected = json!({
        "connected": true, "username": member.name, "name": v["name"],
        "address": "https://localhost:9",
    });
    assert_eq!(v, expected);
    assert_eq!(axiom.get("/me").await.1, expected);
    let mut other = axiom.colleague("a.lis");
    let (status, _) = other.post("/connection", json!({"code": second})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // One account for several people there, but never the other way round.
    let third = new_code(&mut browser).await;
    let (status, _) = other.post("/connection", json!({"code": third})).await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = browser.get(CONNECTIONS).await;
    assert_eq!(v["available"], true);
    let names: Vec<_> = v["connections"].as_array().unwrap().iter().collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[0]["username"], "a.lis");
    assert_eq!(names[1]["username"], "k.nowak");
    assert!(names[0]["since"].is_string() && names[0]["last_used"].is_string());
    let colleague = app.member_without_mfa(company, &["viewer"]).await;
    other.connect(&app, &colleague).await;
    let (_, v) = other.get("/me").await;
    assert_eq!(v["username"], json!(colleague.name));
    let (_, v) = browser.get(CONNECTIONS).await;
    assert_eq!(v["connections"].as_array().unwrap().len(), 1);

    // The code itself is nowhere, only that and with whom there is a connection.
    let log = log(&app).await;
    let events: Vec<_> = log.iter().rev().map(|(e, _)| e.as_str()).collect();
    let (on, off) = ("user.axiom_connected", "user.axiom_disconnected");
    assert_eq!(events, [on, on, off, on]);
    assert_eq!(log[3].1["actor_name"], json!(member.name));
    assert_eq!(log[3].1["data"]["axiom_user"], "k.nowak");
    let all = format!("{log:?}");
    assert!(!all.contains(&second) && !all.contains(&axiom.key));
}

#[tokio::test]
async fn codes_run_out_and_cannot_be_guessed() {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut browser = app.confirmed(&member.name, &member.password).await;
    let mut axiom = Axiom::new(&app).await;
    let late = new_code(&mut browser).await;
    let stored: String = sqlx::query_scalar("SELECT row_to_json(c)::text FROM axiom_codes c")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert!(!stored.contains(&late), "{stored}");
    let left: f64 =
        sqlx::query_scalar("SELECT extract(epoch FROM until - now())::float8 FROM axiom_codes")
            .fetch_one(&app.ctx.db.pool)
            .await
            .unwrap();
    assert!((590.0..=600.0).contains(&left), "{left}");
    sql(&app, "UPDATE axiom_codes SET until = now()").await;
    let (status, _) = axiom.post("/connection", json!({"code": late})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The first one is counted, too.
    let code = new_code(&mut browser).await;
    for _ in 0..9 {
        let (status, _) = axiom
            .post("/connection", json!({"code": "abcd-abcd-abcd"}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, v) = axiom.post("/connection", json!({"code": code})).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{v}");
    // Everybody else still can.
    let mut other = axiom.colleague("a.lis");
    let (status, _) = other.post("/connection", json!({"code": code})).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_connection_ends_from_both_sides() {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut browser = app.confirmed(&member.name, &member.password).await;
    let mut axiom = Axiom::new(&app).await;
    axiom.connect(&app, &member).await;
    let (status, _) = axiom.ask(Method::DELETE, "/connection", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(axiom.get("/me").await.1["connected"], false);
    let (status, _) = axiom.ask(Method::DELETE, "/connection", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    axiom.connect(&app, &member).await;
    let (_, v) = browser.get(CONNECTIONS).await;
    let one = format!(
        "{CONNECTIONS}/{}",
        v["connections"][0]["id"].as_str().unwrap()
    );
    let stranger = app.member_without_mfa(company, &["operator"]).await;
    let mut stranger = app.confirmed(&stranger.name, &stranger.password).await;
    assert_eq!(stranger.delete(&one).await.0, StatusCode::NOT_FOUND);
    assert_eq!(axiom.get("/me").await.1["connected"], true);
    // Ending it needs nothing but the session.
    let mut browser = app.sign_in(&member.name, &member.password).await;
    assert_eq!(browser.delete(&one).await.0, StatusCode::NO_CONTENT);
    assert_eq!(browser.delete(&one).await.0, StatusCode::NOT_FOUND);
    assert_eq!(axiom.get("/me").await.1["connected"], false);
    let log = log(&app).await;
    assert_eq!(log.len(), 4);
    assert_eq!(log[0].0, "user.axiom_disconnected");
    assert_eq!(log[0].1["data"]["axiom_user"], "k.nowak");
}

#[tokio::test]
async fn an_account_that_is_switched_off_is_not_connected() {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut axiom = Axiom::new(&app).await;
    axiom.connect(&app, &member).await;
    let mut admin = app.admin().await;
    let account = format!("/api/v1/users/{}", member.id);
    let (status, v) = admin.patch(&account, json!({"is_active": false})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(axiom.get("/me").await.1["connected"], false);
    admin.patch(&account, json!({"is_active": true})).await;
    assert_eq!(axiom.get("/me").await.1["connected"], true);

    // A code of an account that was switched off meanwhile.
    let mut browser = app.confirmed(&member.name, &member.password).await;
    let code = new_code(&mut browser).await;
    admin.patch(&account, json!({"is_active": false})).await;
    let mut other = axiom.colleague("a.lis");
    let (status, _) = other.post("/connection", json!({"code": code})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = admin.delete(&account).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(axiom.get("/me").await.1["connected"], false);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM axiom_connections) + (SELECT count(*) FROM axiom_codes)",
    )
    .fetch_one(&app.ctx.db.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn sessions_and_tokens_do_not_count_here() {
    let app = TestApp::new().await;
    let mut axiom = Axiom::new(&app).await;
    let mut admin = app.admin().await;
    let tokens = "/api/v1/users/self/apitokens";
    let (_, token) = admin.post(tokens, json!({"name": "x"})).await;
    let mut api = app.client();
    api.bearer = Some(token["token"].as_str().unwrap().into());
    for who in [&mut admin, &mut api] {
        let before = who.cookies.clone();
        let (status, v) = who.get("/api/axiom/me").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(v["code"], "axiom-refused");
        assert_eq!(who.cookies, before);
    }
    // The signature says who it is, and nothing else does.
    axiom.client.bearer = api.bearer.clone();
    let sent = axiom.sign(Method::GET, "/me", vec![]);
    let (status, body) = axiom.send(sent).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&body)["connected"], false);
}

#[tokio::test]
async fn large_bodies_are_refused() {
    let app = TestApp::new().await;
    let mut axiom = Axiom::new(&app).await;
    let body = |size: usize| {
        let code = "a".repeat(size - r#"{"code":""}"#.len());
        json!({"code": code}).to_string().into_bytes()
    };
    let sent = axiom.sign(Method::POST, "/connection", body(64 * 1024));
    assert_eq!(axiom.send(sent).await.0, StatusCode::BAD_REQUEST);
    let sent = axiom.sign(Method::POST, "/connection", body(64 * 1024 + 1));
    assert_eq!(axiom.send(sent).await.0, StatusCode::PAYLOAD_TOO_LARGE);
}

const SETUP: &str = "/api/v1/utils/axiom";

/// The files in the ZIP of the plugin, by their place.
async fn plugin(admin: &mut Client) -> Vec<(String, Vec<u8>)> {
    let url = format!("{SETUP}/plugin.zip");
    let json = [("content-type", "application/json")];
    let sent = admin.send(Method::POST, &url, b"{}".to_vec(), &json).await;
    let (status, data, headers) = sent;
    assert_eq!(status, StatusCode::OK);
    let name = headers["content-disposition"].to_str().unwrap();
    assert!(name.ends_with("siphon-for-axiom.zip"), "{name}");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut files = Vec::new();
    for n in 0..zip.len() {
        let mut file = zip.by_index(n).unwrap();
        let mut content = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut content).unwrap();
        files.push((file.name().unwrap().to_string(), content));
    }
    files
}

/// A value of the manifest, as it stands there.
fn entry<'a>(manifest: &'a str, name: &str) -> &'a str {
    let mut lines = manifest.lines().filter_map(|l| l.split_once(" = "));
    lines.find(|(n, _)| *n == name).unwrap().1
}

#[tokio::test]
async fn administrators_get_the_plugin_as_a_file() {
    let app = TestApp::with(|s| {
        s.configured_url = Some("https://127.0.0.1:9".into());
    })
    .await;
    let mut admin = app.admin().await;
    let files = plugin(&mut admin).await;
    let manifest = String::from_utf8(files[0].1.clone()).unwrap();
    assert_eq!(files[0].0, "siphon/plugin.toml");
    let url = "\"https://127.0.0.1:9/api/axiom\"";
    assert_eq!(entry(&manifest, "url"), url);
    let version = format!("{:?}", env!("CARGO_PKG_VERSION"));
    assert_eq!(entry(&manifest, "version"), version);
    assert_eq!(entry(&manifest, "id"), format!("{:?}", signed::PLUGIN));
    assert_eq!(entry(&manifest, "name"), "\"siphon\"");
    assert!(!manifest.contains("{{"), "{manifest}");

    // Nothing that belongs to its pages is missing.
    let folder = "../siphon-core/src/axiom/plugin/static";
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(folder);
    let mut there: Vec<(String, Vec<u8>)> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            let content = std::fs::read(file.path()).unwrap();
            (format!("siphon/static/{name}"), content)
        })
        .collect();
    there.sort();
    let mut sent = files[1..].to_vec();
    sent.sort();
    let names = |all: &[(String, Vec<u8>)]| all.iter().map(|f| f.0.clone()).collect::<Vec<_>>();
    assert_eq!(names(&sent), names(&there));
    assert!(sent == there, "a file is not the one of the folder");

    // Only for administrators, and only while they are at it.
    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut operator = app.sign_in(&member.name, &member.password).await;
    let zip = format!("{SETUP}/plugin.zip");
    assert_eq!(operator.get(SETUP).await.0, StatusCode::FORBIDDEN);
    assert_eq!(app.client().get(SETUP).await.0, StatusCode::UNAUTHORIZED);
    let (status, v) = operator.post(&zip, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    let (status, v) = app.client().post(&zip, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{v}");
    // Another website cannot have it made either.
    let sent = admin.send(Method::POST, &zip, vec![], &[]).await;
    assert_eq!(sent.0, StatusCode::FORBIDDEN);
    // It changes something the first time, so no link can do it.
    let (status, _) = admin.get(&zip).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn administrators_get_the_design_as_a_file() {
    // It says nothing about this SIPHON, so it needs no address.
    let app = TestApp::with(|s| s.configured_url = None).await;
    let mut admin = app.admin().await;
    let url = format!("{SETUP}/design.tar.gz");
    let (status, data, headers) = admin.send(Method::GET, &url, vec![], &[]).await;
    assert_eq!(status, StatusCode::OK);
    let name = headers["content-disposition"].to_str().unwrap();
    let expected = "security-buffor-social-engineering-report.tar.gz";
    assert!(name.ends_with(expected), "{name}");

    // As AXIOM reads it: a description, and next to it the files that it names.
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&*data));
    let mut files = std::collections::BTreeMap::new();
    for file in archive.entries().unwrap() {
        let mut file = file.unwrap();
        let path = file.path().unwrap().to_str().unwrap().to_string();
        let mut content = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut content).unwrap();
        files.insert(path, content);
    }
    let first = files.keys().find(|p| p.ends_with(".json")).unwrap().clone();
    let design: Value = serde_json::from_slice(&files.remove(&first).unwrap()).unwrap();
    let id = design["id"].as_str().unwrap();
    assert_eq!(first, format!("{id}.json"));
    assert_eq!(design["format"], "projecttypes/v2");
    assert_eq!(design["language"], "en-US");
    for part in ["report_template", "report_styles"] {
        assert!(design[part].as_str().unwrap().len() > 1000, "{part}");
    }
    let named: Vec<String> = design["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| format!("{id}-assets/{}", a["name"].as_str().unwrap()))
        .collect();
    assert!(!named.is_empty());
    let mut there: Vec<String> = files.into_keys().collect();
    let mut expected = named;
    there.sort();
    expected.sort();
    assert_eq!(there, expected);

    let company = app.company("Acme").await;
    let member = app.member_without_mfa(company, &["operator"]).await;
    let mut operator = app.sign_in(&member.name, &member.password).await;
    assert_eq!(operator.get(&url).await.0, StatusCode::FORBIDDEN);
    assert_eq!(app.client().get(&url).await.0, StatusCode::UNAUTHORIZED);
}

/// The manifest in the ZIP.
async fn manifest(admin: &mut Client) -> String {
    let files = plugin(admin).await;
    String::from_utf8(files[0].1.clone()).unwrap()
}

/// The key in the ZIP, without quotes.
async fn key_in_plugin(admin: &mut Client) -> String {
    let manifest = manifest(admin).await;
    entry(&manifest, "secret").trim_matches('"').to_string()
}

#[tokio::test]
async fn the_plugin_brings_the_key_along() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let key = key_in_plugin(&mut admin).await;
    assert!(key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(v["has_key"], true);
    assert!(!v.to_string().contains(&key), "{v}");
    let (_, log) = admin.get("/api/v1/utils/auditlog").await;
    assert_eq!(log["results"][0]["type"], "settings.changed", "{log}");

    // AXIOM gets through with it, and also with the file of a later download.
    let mut axiom = Axiom::new(&app).await;
    let settings = "/api/v1/utils/configuration";
    let set = async |admin: &mut Client, key: Value| {
        let body = json!({"AXIOM_PLUGIN_SECRET": key});
        assert_eq!(admin.patch(settings, body).await.0, StatusCode::OK);
    };
    set(&mut admin, json!(key)).await;
    axiom.key = key.clone();
    assert_eq!(axiom.get("/me").await.0, StatusCode::OK);
    assert_eq!(key_in_plugin(&mut admin).await, key);
    assert_eq!(axiom.get("/me").await.0, StatusCode::OK);

    // One that was set by hand is in it as well.
    let own = "0f1e2d3c".repeat(8);
    set(&mut admin, json!(format!(" {own}\n"))).await;
    assert_eq!(key_in_plugin(&mut admin).await, own);

    // When the file got into the wrong hands: the old key is worth nothing any more.
    set(&mut admin, Value::Null).await;
    assert_eq!(axiom.get("/me").await.0, StatusCode::NOT_FOUND);
    let new = key_in_plugin(&mut admin).await;
    assert!(new != key && new != own);
    assert_eq!(axiom.get("/me").await.0, StatusCode::UNAUTHORIZED);
    axiom.key = new;
    assert_eq!(axiom.get("/me").await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_plugin_knows_a_certificate_that_nobody_vouches_for() {
    // As behind a proxy with a certificate of its own: SIPHON looks at what answers there.
    let server = TestApp::with(|s| s.local_tls = true).await;
    let any_port = "127.0.0.1:0".parse().unwrap();
    let running = siphon_http::start(server.ctx.clone(), any_port)
        .await
        .unwrap();
    let url = format!("https://localhost:{}", running.addr().port());
    let identity = siphon_core::local_ca::server_identity(&server.ctx).await;
    let pin = format!("\"{}\"", identity.unwrap().pin);
    let made = async |local: bool, url: &str| {
        let app = TestApp::with(|s| {
            s.local_tls = local;
            s.configured_url = Some(url.into());
        })
        .await;
        let mut admin = app.admin().await;
        manifest(&mut admin).await
    };
    assert_eq!(entry(&made(false, &url).await, "pin"), pin);
    // Its own certificate is known without asking.
    let own = made(true, "https://siphon.example.com:8100").await;
    assert!(entry(&own, "pin").starts_with("\"sha256//"), "{own}");
    // Nothing answers there, or it needs no certificate.
    running.stop().await;
    for url in [&*url, "http://localhost:8100"] {
        let without = made(false, url).await;
        assert!(!without.contains("pin ="), "{without}");
    }
}

#[tokio::test]
async fn without_an_address_there_is_no_file() {
    let app = TestApp::with(|s| s.configured_url = None).await;
    let mut admin = app.admin().await;
    let (status, v) = admin.get(SETUP).await;
    assert_eq!((status, &v["url"]), (StatusCode::OK, &Value::Null), "{v}");
    let zip = format!("{SETUP}/plugin.zip");
    let (status, v) = admin.post(&zip, json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(v["detail"].as_str().unwrap().contains("PUBLIC_URL"), "{v}");
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(v["has_key"], false, "{v}");
}

#[tokio::test]
async fn whoever_sets_it_up_sees_what_is_wrong() {
    let app = TestApp::new().await;
    let mut admin = app.admin().await;
    let nothing = json!({"url": "https://localhost:9/api/axiom", "has_key": false,
        "read_only": false, "last_call": null, "problem": null, "problem_at": null});
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(v, nothing);

    let mut axiom = Axiom::new(&app).await;
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(
        (&v["has_key"], &v["last_call"]),
        (&json!(true), &Value::Null)
    );
    // Strangers who find the address are no news.
    let mut stranger = app.client();
    stranger.get("/api/axiom/me").await;
    let mut other = axiom.sign(Method::GET, "/me", vec![]);
    *other.header("x-axiom-plugin") = uuid::Uuid::new_v4().to_string();
    axiom.send(other).await;
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(v["problem"], Value::Null);

    let another = Axiom {
        key: siphon_crypto::hash::random_hex(32),
        ..axiom.clone()
    };
    let late = Utc::now().timestamp() - 9 * 60;
    let old = axiom.sign(Method::GET, "/me", vec![]);
    for (sent, expected) in [
        (
            another.sign(Method::GET, "/me", vec![]),
            "The key is not the one of this AXIOM",
        ),
        (
            axiom.sign_at(Method::GET, "/me", vec![], late),
            "The clock of AXIOM is 9 minutes behind",
        ),
        (old.without("x-axiom-signature-v2"), "This AXIOM is too old"),
    ] {
        let (status, _) = axiom.send(sent).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (_, v) = admin.get(SETUP).await;
        assert!(v["problem"].as_str().unwrap().starts_with(expected), "{v}");
        assert!(v["problem_at"].is_string(), "{v}");
        assert_eq!(v["last_call"], Value::Null, "{v}");
        let said = v.to_string();
        assert!(!said.contains(&axiom.key) && !said.contains(&another.key));
    }
    let (status, _) = axiom.get("/me").await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = admin.get(SETUP).await;
    assert!(v["last_call"].is_string(), "{v}");
    assert_eq!(
        (&v["problem"], &v["problem_at"]),
        (&Value::Null, &Value::Null)
    );

    // With another key it begins anew.
    axiom.send(another.sign(Method::GET, "/me", vec![])).await;
    let url = "/api/v1/utils/configuration";
    let (status, _) = admin
        .patch(url, json!({"AXIOM_PLUGIN_SECRET": another.key}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, v) = admin.get(SETUP).await;
    assert_eq!(
        (&v["problem"], &v["last_call"]),
        (&Value::Null, &Value::Null)
    );
}
