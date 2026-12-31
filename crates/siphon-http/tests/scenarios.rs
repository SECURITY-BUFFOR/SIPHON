//! Scenarios: pages, their fields and rules, and who may change them.

use std::io::Write;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const LOGIN: &str = "<title>Sign in</title><form><label for=u>User</label><input id=u name=user>\
    <input type=password name=pass><img src=img/logo.png><button>Go</button></form>";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

/// A company with an operator and an empty scenario; the last is its address.
async fn scenario(app: &TestApp) -> (Uuid, Client, String) {
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let body = json!({"name": "Remote work"});
    let (status, s) = op
        .post(&format!("/api/v1/companies/{acme}/scenarios"), body)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    let url = format!("/api/v1/scenarios/{}", text(&s["id"]));
    (acme, op, url)
}

/// Imports a page from its text and returns it.
async fn page(op: &mut Client, url: &str, name: &str, html: &str) -> Value {
    let body = json!({"name": name, "html": html});
    let (status, page) = op.post(&format!("{url}/import"), body).await;
    assert_eq!(status, StatusCode::CREATED, "{page}");
    page
}

fn stage_url(url: &str, page: &Value) -> String {
    format!("{url}/stages/{}", text(&page["id"]))
}

fn missing(scenario: &Value) -> Vec<(bool, String)> {
    let list = scenario["missing"].as_array().unwrap().iter();
    list.map(|m| (m["stage"].is_string(), text(&m["text"])))
        .collect()
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn only_operators_change_scenarios() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Login", LOGIN).await;
    let one = stage_url(&url, &made);
    let (_, file) = op
        .upload(
            &format!("{one}/files?path=img/logo.png"),
            "file",
            "logo.png",
            PNG,
        )
        .await;
    let file = format!("{one}/files/{}", text(&file["id"]));
    let all = format!("/api/v1/companies/{acme}/scenarios");

    let reads = [
        (Method::GET, all.clone(), None),
        (Method::GET, url.clone(), None),
        (Method::GET, one.clone(), None),
        (Method::GET, format!("{one}/files"), None),
        (Method::GET, file.clone(), None),
        (
            Method::POST,
            format!("{one}/view"),
            Some(json!({"html": "<p>x", "view": "design"})),
        ),
    ];
    let writes = [
        (Method::POST, all, Some(json!({"name": "x"}))),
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
        (Method::DELETE, file, None),
        (Method::DELETE, one, None),
        (Method::DELETE, url.clone(), None),
    ];
    let other = app.company("Other").await;
    let mut stranger = app.member(other, &["operator"]).await;
    let mut admin = app.admin().await;
    for roles in [&["viewer"][..], &["reviewer"]] {
        let mut c = app.member(acme, roles).await;
        for (method, path, body) in &reads {
            let (status, bytes, _) = c.send(method.clone(), path, to_bytes(body), JSON).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "{roles:?} {method} {path} {bytes:?}"
            );
        }
        for (method, path, body) in &writes {
            let (status, answer, _) = c.call(method.clone(), path, body.clone(), &[]).await;
            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{roles:?} {method} {path} {answer}"
            );
        }
    }
    for (method, path, body) in reads.iter().chain(&writes) {
        let (status, _, _) = stranger.call(method.clone(), path, body.clone(), &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        let (status, _, _) = app
            .client()
            .call(method.clone(), path, body.clone(), &[])
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    // Administrators see everything, but only operators change it.
    for (method, path, body) in &writes {
        let (status, _, _) = admin.call(method.clone(), path, body.clone(), &[]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "admin {method} {path}");
    }
    assert_eq!(admin.get(&url).await.0, StatusCode::OK);
    // A page belongs to its scenario.
    let (_, second) = op
        .post(
            &format!("/api/v1/companies/{acme}/scenarios"),
            json!({"name": "Second"}),
        )
        .await;
    let wrong = stage_url(&format!("/api/v1/scenarios/{}", text(&second["id"])), &made);
    assert_eq!(op.get(&wrong).await.0, StatusCode::NOT_FOUND);
    assert_eq!(op.delete(&wrong).await.0, StatusCode::NOT_FOUND);
}

const JSON: &[(&str, &str)] = &[("content-type", "application/json")];

fn to_bytes(body: &Option<Value>) -> Vec<u8> {
    body.as_ref()
        .map(|b| b.to_string().into_bytes())
        .unwrap_or_default()
}

#[tokio::test]
async fn a_page_is_imported_and_saved() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let html = "<title>Portal</title><link rel=stylesheet href='Portal_files/a.css'><script>x()</script>\
        <body><img src='gone.png'><form><input name=user><input type=password name=pass></form></body>";
    let files: &[(&str, &[u8])] = &[
        ("Portal.html", html.as_bytes()),
        ("Portal_files/a.css", b"a{}"),
    ];
    let (status, made) = op
        .upload(&format!("{url}/import"), "file", "p.zip", &zip(files))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(
        (&made["name"], &made["slug"], &made["version"]),
        (&json!("Portal"), &json!("portal"), &json!(1))
    );
    let fields = json!([
        {"name": "user", "label": "user", "handling": "username"},
        {"name": "pass", "label": "pass", "handling": "password"},
    ]);
    assert_eq!(made["fields"], fields);
    assert_eq!(made["report"]["missing"], json!(["gone.png"]));
    assert_eq!(made["report"]["scripts"], json!([{"code": "x()"}]));
    assert_eq!(made["files"][0]["path"], "Portal_files/a.css");
    assert_eq!(made["inspection"]["inputs"].as_array().unwrap().len(), 2);
    let one = stage_url(&url, &made);

    // The missing file, then a change to everything.
    let (status, file) = op
        .upload(
            &format!("{one}/files?path=./gone.png"),
            "file",
            "x.png",
            PNG,
        )
        .await;
    assert_eq!(
        (status, &file["path"]),
        (StatusCode::CREATED, &json!("gone.png")),
        "{file}"
    );
    assert_eq!(
        op.download(&format!("{one}/files/{}", text(&file["id"])))
            .await,
        PNG
    );
    let service = json!({"name": "VPN", "kind": "vpn"});
    let (_, service) = op
        .post(&format!("/api/v1/companies/{acme}/services"), service)
        .await;
    let new = text(&made["html"]).replace("Portal</title>", "Zażółć</title>");
    let rules = json!([{"field": "pass", "test": {"is": "empty"}, "then": {"do": "ask_again", "message": "Enter it."}}]);
    let mut changed = fields.clone();
    changed[0]["label"] = "Login".into();
    let body = json!({
        "version": 1, "name": "Company portal", "slug": "sign-in", "html": new,
        "service": service["id"], "fields": changed, "rules": rules,
    });
    let (status, saved) = op.patch(&one, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["version"], 2);
    let (_, again) = op.get(&one).await;
    for part in ["name", "slug", "html", "service", "fields", "rules"] {
        assert_eq!(again[part], body[part], "{part}");
    }
    let (_, shown) = op.get(&url).await;
    assert_eq!(shown["stages"][0]["name"], "Company portal");
    assert_eq!(shown["missing"], json!([]), "{shown}");
    assert_eq!(shown["company"]["roles"], json!(["operator"]));

    // The editor sees where each element stands, with the files in the page.
    let view = json!({"html": "<p>ż</p><img src=gone.png><form><input></form>", "view": "design"});
    let (status, view) = op.post(&format!("{one}/view"), view).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let html = text(&view["html"]);
    assert!(
        html.contains("data-at=\"8\"") && html.contains("data:image/png"),
        "{html}"
    );
    assert_eq!(view["inspection"]["problems"].as_array().unwrap().len(), 1);
    assert_eq!(view["missing"], json!([]));
    // Also what only a style file loads from other servers.
    let style = b"a{background:url(//two.example.com/b.png)}";
    let (status, v) = op
        .upload(&format!("{one}/files?path=a.css"), "file", "a.css", style)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let view = "<link rel=stylesheet href=a.css><img src='https://one.example.com/a.png'>";
    let (_, view) = op.post(&format!("{one}/view"), json!({"html": view})).await;
    assert_eq!(
        view["elsewhere"],
        json!(["//two.example.com/b.png", "https://one.example.com/a.png"]),
        "{view}"
    );
    // The editor offers the colour of the company beside all others.
    let (_, company) = op.get(&format!("/api/v1/companies/{acme}")).await;
    assert_eq!(view["colour"], company["colour"], "{company}");
    assert!(view["colour"].is_string());
    // A style that is not saved yet is shown as it is now, and nothing is stored.
    let html = "<link rel=stylesheet href=a.css><p>x</p>";
    let styles = json!({"a.css": "p{color:red;background:url(away.png)}", "img/logo.png": "x", "b.css": "p{}"});
    let look = json!({"html": html, "styles": styles, "view": "design"});
    let (status, view) = op.post(&format!("{one}/view"), look.clone()).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let shown = text(&view["html"]);
    let sheet = shown.split("base64,").nth(1).unwrap();
    let sheet = STANDARD.decode(sheet.split('"').next().unwrap()).unwrap();
    let sheet = String::from_utf8(sheet).unwrap();
    assert!(sheet.starts_with("p{color:red;"), "{sheet}");
    assert_eq!(view["missing"], json!(["away.png"]), "{view}");
    assert_eq!(view["elsewhere"], json!([]), "{view}");
    let list = op.get(&format!("{one}/files")).await.1;
    let mut list = list.as_array().unwrap().iter();
    let stored = list.find(|f| f["path"] == "a.css").unwrap();
    let stored = format!("{one}/files/{}", text(&stored["id"]));
    assert_eq!(op.download(&stored).await, style);
    // The same for a drawing, but not for what nobody can change as a text.
    let drawing = b"<svg xmlns='http://www.w3.org/2000/svg'><!--old--></svg>";
    let (status, v) = op
        .upload(&format!("{one}/files?path=a.svg"), "file", "a.svg", drawing)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let code = b"document.title = 'x'";
    let (status, v) = op
        .upload(&format!("{one}/files?path=js/a.js"), "file", "a.js", code)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let html = "<img src=a.svg><script src=js/a.js></script>";
    let styles = json!({"a.svg": "<svg xmlns='http://www.w3.org/2000/svg'><!--new--></svg>"});
    let look = json!({"html": html, "styles": styles, "view": "design"});
    let (status, view) = op.post(&format!("{one}/view"), look).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let shown = text(&view["html"]);
    let shown = shown.split("base64,").nth(1).unwrap();
    let shown = STANDARD.decode(shown.split('"').next().unwrap()).unwrap();
    assert!(String::from_utf8(shown).unwrap().contains("<!--new-->"));
    // Which of its files the page needs, also those that Design leaves out.
    assert_eq!(view["used"], json!(["a.svg", "js/a.js"]), "{view}");
    // A style that says nothing any more is still the one that the page asks for, and a script may be
    // written later. Other files are never empty.
    let files = format!("{one}/files?path");
    let (status, v) = op
        .upload(&format!("{files}=empty.css"), "file", "empty.css", b"")
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let empty = format!("{one}/files/{}", text(&v["id"]));
    assert_eq!(op.download(&empty).await, b"");
    let (status, v) = op
        .upload(&format!("{files}=empty.js"), "file", "empty.js", b"")
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, v) = op
        .upload(&format!("{files}=empty.png"), "file", "empty.png", b"")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["file"], json!(["This file is empty."]), "{v}");
    for wrong in [
        json!(["a.css"]),
        json!({"a.css": 5}),
        json!({"a.css": "x".repeat(2 * 1024 * 1024 + 1)}),
    ] {
        let (status, v) = op
            .post(
                &format!("{one}/view"),
                json!({"html": html, "styles": wrong}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["styles"].is_array(), "{v}");
    }

    // Replacing a page keeps its place, its name, and what was decided about its fields.
    let other = "<title>New</title><form><input name=pass type=text><input name=more><button>x</button></form>";
    let import = format!("{url}/import?stage={}", text(&made["id"]));
    // Not a version that this person has never seen.
    for (seen, wanted) in [("", 400), ("&version=x", 400), ("&version=1", 409)] {
        let old = format!("{import}{seen}");
        let (status, v) = op.upload(&old, "file", "new.html", other.as_bytes()).await;
        assert_eq!(status.as_u16(), wanted, "{seen}: {v}");
    }
    assert_eq!(op.get(&one).await.1["html"], saved["html"]);
    let import = format!("{import}&version=2");
    let (status, replaced) = op
        .upload(&import, "file", "new.html", other.as_bytes())
        .await;
    assert_eq!(status, StatusCode::OK, "{replaced}");
    assert_eq!(
        (&replaced["name"], &replaced["slug"]),
        (&json!("Company portal"), &json!("sign-in"))
    );
    assert_eq!(
        (&replaced["version"], &replaced["service"]),
        (&json!(3), &service["id"])
    );
    assert_eq!(replaced["fields"][0]["handling"], "password");
    assert_eq!(replaced["fields"][1]["handling"], "keep");
    assert_eq!(replaced["files"], json!([]));
    assert_eq!(app.stored_file_count().await, 0);

    // A new page of its own works at once.
    let (status, made) = op
        .post(
            &format!("{url}/stages"),
            json!({"name": "Dziękujemy, łatwe!"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(made["slug"], "dziekujemy-latwe");
    assert_eq!(made["inspection"]["problems"], json!([]));
    assert!(text(&made["html"]).contains("<h1>Dziękujemy, łatwe!</h1>"));
    let mut admin = app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=page").await;
    let codes: Vec<_> = log["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| text(&e["type"]))
        .collect();
    assert_eq!(
        codes,
        [
            "page.created",
            "page.imported",
            "page.updated",
            "page.updated",
            "page.updated",
            "page.updated",
            "page.updated",
            "page.updated",
            "page.updated",
            "page.imported"
        ]
    );
}

/// The editor looks at a page while it saves one of its files.
#[tokio::test]
async fn a_page_can_be_looked_at_while_its_files_change() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Login", LOGIN).await;
    let one = stage_url(&url, &made);
    for n in 0..20 {
        let path = format!("{one}/files?path=css/{n}.css");
        let (status, v) = op.upload(&path, "file", "a.css", b"p { top: 0 }").await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
    }
    let mut other = app.member(acme, &["operator"]).await;
    let saves = async {
        for n in 0..60 {
            let path = format!("{one}/files?path=css/{}.css", 19 - n % 3);
            let style = format!("p {{ top: {n}px }}");
            let saved = op.upload(&path, "file", "a.css", style.as_bytes()).await;
            assert_eq!(saved.0, StatusCode::CREATED, "{}", saved.1);
        }
    };
    let looks = async {
        loop {
            let look = json!({"html": LOGIN, "view": "design"});
            let (status, v) = other.post(&format!("{one}/view"), look).await;
            assert_eq!(status, StatusCode::OK, "{v}");
        }
    };
    tokio::select! {
        () = saves => {}
        () = looks => {}
    }
}

#[tokio::test]
async fn an_unchanged_save_changes_nothing() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let odd =
        "<P  CLASS=x >\r\n<form method='post'><input name=a\t><button>Go</button></form>\u{a0}\n\n";
    let made = page(&mut op, &url, "Odd", odd).await;
    assert_eq!(made["html"], odd);
    let one = stage_url(&url, &made);
    let mut body = json!({});
    for part in [
        "version", "name", "slug", "html", "service", "fields", "rules",
    ] {
        body[part] = made[part].clone();
    }
    let (status, same) = op.patch(&one, body).await;
    assert_eq!(status, StatusCode::OK, "{same}");
    assert_eq!((&same["version"], &same["html"]), (&json!(1), &json!(odd)));
    assert_eq!(same["updated"], made["updated"]);
}

#[tokio::test]
async fn a_save_over_somebody_elses_is_refused() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Page", "<p>One</p>").await;
    let one = stage_url(&url, &made);
    let mut second = app.member(acme, &["operator"]).await;
    let (a, b) = tokio::join!(
        op.patch(&one, json!({"version": 1, "html": "<p>Two</p>"})),
        second.patch(&one, json!({"version": 1, "html": "<p>Three</p>"})),
    );
    let mut both = [a.0, b.0];
    both.sort();
    assert_eq!(both, [StatusCode::OK, StatusCode::CONFLICT], "{a:?} {b:?}");
    let (won, lost) = if a.0 == StatusCode::OK {
        (a.1, b.1)
    } else {
        (b.1, a.1)
    };
    let said = "Somebody changed this page meanwhile. Copy your changes, then load it again.";
    assert_eq!(lost["detail"], said);
    let (_, now) = op.get(&one).await;
    assert_eq!((&now["html"], &now["version"]), (&won["html"], &json!(2)));
    // Without the number it is not clear what is changed.
    let (status, _) = op.patch(&one, json!({"html": "<p>x</p>"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // The same for a file that is changed as a text.
    let path = format!("{one}/files?path=a.css");
    let (_, file) = op.upload(&path, "file", "a.css", b"a{}").await;
    let replace = format!("{path}&replaces={}", text(&file["id"]));
    let (status, _) = op.upload(&replace, "file", "a.css", b"b{}").await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, answer) = second.upload(&replace, "file", "a.css", b"c{}").await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    // And a file that is meant to be new takes the place of none, however its address is written.
    for address in ["a.css", "css/../a.css", "./a.css", "%61.css"] {
        let new = urlencoding::encode(address);
        let new = format!("{one}/files?path={new}&new=true");
        let (status, answer) = op.upload(&new, "file", "a.css", b"").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{address}: {answer}");
        let said = json!(["There is a file with this name already."]);
        assert_eq!(answer["path"], said, "{address}: {answer}");
    }
    let (_, files) = op.get(&format!("{one}/files")).await;
    assert_eq!(files.as_array().unwrap().len(), 1);
    let kept = format!("{one}/files/{}", text(&files[0]["id"]));
    assert_eq!(op.download(&kept).await, b"b{}");
    assert_eq!(app.stored_file_count().await, 1);
    let new = format!("{one}/files?path=b.css&new=true");
    let (status, answer) = op.upload(&new, "file", "b.css", b"").await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
}

#[tokio::test]
async fn problems_stop_a_save() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Page", LOGIN).await;
    let one = stage_url(&url, &made);
    let html = format!("{LOGIN}\n<p>{{{{ nope }}}}</p>");
    let gone = Uuid::new_v4();
    let rules = json!([
        {"field": "user", "test": {"is": "not_empty"}, "then": {"do": "finish"}},
        {"field": "pass", "test": {"is": "equals", "value": "x"}, "then": {"do": "finish"}},
        {"field": "user", "test": {"is": "empty"}, "then": {"do": "go_to", "stage": gone}},
    ]);
    let body = json!({"version": 1, "html": html, "fields": [made["fields"][0]], "rules": rules});
    let (status, answer) = op.patch(&one, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let problems = answer["problems"].as_array().unwrap();
    let found: Vec<_> = problems
        .iter()
        .map(|p| (p["line"].as_u64(), p["rule"].as_u64()))
        .collect();
    let expected = [
        (Some(2), None),
        (Some(1), None),
        (Some(0), Some(1)),
        (Some(0), Some(2)),
    ];
    assert_eq!(found, expected, "{answer}");
    assert!(text(&problems[0]["text"]).contains("nope"), "{answer}");
    assert!(text(&answer["detail"]).contains("4 problems"), "{answer}");
    let (_, now) = op.get(&one).await;
    assert_eq!(now["version"], 1);

    // Other mistakes are said at their field.
    for (body, field) in [
        (json!({"name": ""}), "name"),
        (json!({"slug": "Sign in"}), "slug"),
        (json!({"slug": ""}), "slug"),
        (json!({"slug": "a".repeat(41)}), "slug"),
        (json!({"fields": "x"}), "fields"),
        (json!({"rules": [{"field": "a"}]}), "rules"),
        (json!({"html": 5}), "html"),
        (json!({"service": gone}), "service"),
    ] {
        let mut all = body.clone();
        all["version"] = 1.into();
        let (status, answer) = op.patch(&one, all).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(answer[field].is_array(), "{body}: {answer}");
    }

    // A page can be imported with problems, and get another name before they are gone.
    let bad = page(&mut op, &url, "Bad", "<p>{{ nope }}</p>").await;
    let (_, shown) = op.get(&url).await;
    assert!(
        missing(&shown)
            .iter()
            .any(|(of, m)| *of && m.contains("1 problem")),
        "{shown}"
    );
    let (status, answer) = op
        .patch(
            &stage_url(&url, &bad),
            json!({"version": 1, "name": "Better"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

#[tokio::test]
async fn a_page_that_a_rule_leads_to_is_not_deleted() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let first = page(&mut op, &url, "First", LOGIN).await;
    let last = page(&mut op, &url, "Last", "<p>Bye</p>").await;
    let go = json!({"field": "user", "test": {"is": "empty"}, "then": {"do": "go_to", "stage": last["id"]}});
    let one = stage_url(&url, &first);
    let (status, saved) = op.patch(&one, json!({"version": 1, "rules": [go]})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let (status, answer) = op.delete(&stage_url(&url, &last)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(text(&answer["detail"]).contains("“First”"), "{answer}");
    let (status, _) = op.patch(&one, json!({"version": 2, "rules": []})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        op.delete(&stage_url(&url, &last)).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, shown) = op.get(&url).await;
    assert_eq!(shown["stages"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn the_order_must_name_every_page_once() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let mut ids = Vec::new();
    for name in ["Same", "Same", "Same"] {
        ids.push(page(&mut op, &url, name, "<p>x").await["id"].clone());
    }
    let (_, shown) = op.get(&url).await;
    let slugs: Vec<_> = shown["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| text(&s["slug"]))
        .collect();
    assert_eq!(slugs, ["same", "same-2", "same-3"]);
    let order = format!("{url}/order");
    let new = json!([ids[2], ids[0], ids[1]]);
    let (status, shown) = op.put(&order, json!({"stages": new})).await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    let now: Vec<_> = shown["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].clone())
        .collect();
    assert_eq!(json!(now), new);
    for wrong in [
        json!([ids[0], ids[1]]),
        json!([ids[0], ids[1], ids[1]]),
        json!([ids[0], ids[1], ids[2], ids[2]]),
        json!([ids[0], ids[1], Uuid::new_v4()]),
        json!(["x"]),
        json!(null),
    ] {
        let (status, answer) = op.put(&order, json!({"stages": wrong})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    }
    // A page that goes leaves no gap that matters, and a new one comes last.
    op.delete(&format!("{url}/stages/{}", text(&ids[0]))).await;
    page(&mut op, &url, "New", "<p>x").await;
    let (_, shown) = op.get(&url).await;
    let names: Vec<_> = shown["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| text(&s["name"]))
        .collect();
    assert_eq!(names, ["Same", "Same", "New"]);
}

#[tokio::test]
async fn a_page_is_checked_while_it_is_written() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Login", LOGIN).await;
    let look = format!("{}/view", stage_url(&url, &made));
    let html = "<form><input name=token>\n<input name=user><button>x</button></form>";
    let decided = json!([
        {"name": "user", "label": "Who", "handling": "record_only"},
        {"name": "gone", "label": "Gone", "handling": "keep"},
    ]);
    let rules = json!([
        {"field": "user", "test": {"is": "empty"}, "then": {"do": "finish"}},
        {"field": "gone", "test": {"is": "empty"}, "then": {"do": "finish"}},
    ]);
    let body = json!({"html": html, "fields": decided, "rules": rules, "view": "none"});
    let (status, seen) = op.post(&look, body).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["html"], Value::Null, "nobody asked to see it");
    // New inputs get a field, in the order of the page. Fields without an input go.
    assert_eq!(seen["fields"][0]["name"], "token");
    assert_eq!(seen["fields"][1], decided[0]);
    assert_eq!(seen["fields"].as_array().unwrap().len(), 2);
    // A rule about a field that is gone stays, and is marked.
    let problems = seen["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{seen}");
    assert_eq!(problems[0]["rule"], 1);
    assert!(text(&problems[0]["text"]).contains("gone"), "{seen}");

    // What is wrong with the page itself is among them, with its line.
    let body = json!({"html": "<form>\n<input><button>x</button></form>", "view": "none"});
    let (_, seen) = op.post(&look, body).await;
    assert_eq!(seen["problems"][0]["line"], 2, "{seen}");
    // Nothing was saved.
    let (_, saved) = op.get(&stage_url(&url, &made)).await;
    assert_eq!(saved["html"], made["html"]);
    assert_eq!(saved["version"], 1);
}

#[tokio::test]
async fn what_is_missing_is_listed() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let (_, shown) = op.get(&url).await;
    assert_eq!(
        missing(&shown),
        [(false, "This scenario has no page yet.".into())]
    );

    let start = page(&mut op, &url, "Start", "<h1>Hello</h1>").await;
    let (_, shown) = op.get(&url).await;
    assert_eq!(missing(&shown), [], "a last page needs no form");
    let login = page(&mut op, &url, "Login", LOGIN).await;
    let (_, shown) = op.get(&url).await;
    let form = "People cannot get on from here: the page has no form.".to_string();
    let service = "Choose the service that this page asks a password for.".to_string();
    assert_eq!(
        missing(&shown),
        [(true, form.clone()), (true, service.clone())]
    );
    assert_eq!(shown["missing"][0]["stage"], start["id"]);
    // For the interface, which knows where to go.
    let about = |v: &Value| -> Vec<String> {
        let list = v["missing"].as_array().unwrap().iter();
        list.map(|m| text(&m["about"])).collect()
    };
    assert_eq!(about(&shown), ["form", "service"]);

    let body = json!({"name": "VPN", "kind": "vpn"});
    let services = format!("/api/v1/companies/{acme}/services");
    let (_, vpn) = op.post(&services, body).await;
    let one = stage_url(&url, &login);
    op.patch(&one, json!({"version": 1, "service": vpn["id"]}))
        .await;
    let (_, shown) = op.get(&url).await;
    assert_eq!(missing(&shown), [(true, form.clone())]);
    op.delete(&format!("{services}/{}", text(&vpn["id"]))).await;
    let (_, shown) = op.get(&url).await;
    assert_eq!(missing(&shown), [(true, form), (true, service)]);
    // The list shows it, too.
    let (_, list) = op.get(&format!("/api/v1/companies/{acme}/scenarios")).await;
    assert_eq!(list[0]["pages"], json!(["Start", "Login"]));
    assert_eq!(list[0]["missing"], 2, "{list}");
    assert_eq!(list[0]["fields_first"], 0, "{list}");
}

#[tokio::test]
async fn addresses_of_pages_are_checked() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let first = page(&mut op, &url, "One", "<p>x").await;
    page(&mut op, &url, "Two", "<p>x").await;
    let (status, answer) = op
        .patch(
            &stage_url(&url, &first),
            json!({"version": 1, "slug": "two"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        text(&answer["slug"][0]).contains("another page"),
        "{answer}"
    );

    for (typed, stored) in [
        (
            "https://intranet.example.com/thanks?a=1",
            "https://intranet.example.com/thanks?a=1",
        ),
        (
            " http://żółw.example.com/ż ",
            "http://xn--w-uga1v8h.example.com/%C5%BC",
        ),
    ] {
        let (status, s) = op.patch(&url, json!({"redirect_url": typed})).await;
        assert_eq!(
            (status, &s["redirect_url"]),
            (StatusCode::OK, &json!(stored)),
            "{s}"
        );
    }
    for wrong in [
        "example.com",
        "javascript:alert(1)",
        "ftp://example.com",
        "https://",
        "https://example.com/{{ email }}",
    ] {
        let (status, answer) = op.patch(&url, json!({"redirect_url": wrong})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
        assert!(answer["redirect_url"].is_array(), "{answer}");
    }
    let (status, s) = op
        .patch(&url, json!({"redirect_url": null, "name": "Other"}))
        .await;
    assert_eq!(
        (status, &s["redirect_url"], &s["name"]),
        (StatusCode::OK, &Value::Null, &json!("Other"))
    );
    assert_eq!(
        op.patch(&url, json!({"name": " "})).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn limits_are_said() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "One", LOGIN).await;
    let one = stage_url(&url, &made);
    let large = format!("{LOGIN}{}", "ż".repeat(600_000));
    let (status, answer) = op.patch(&one, json!({"version": 1, "html": large})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(answer.to_string().contains("1 MB"), "{answer}");
    let rule = json!({"field": "user", "test": {"is": "empty"}, "then": {"do": "finish"}});
    let (status, answer) = op
        .patch(&one, json!({"version": 1, "rules": vec![rule; 21]}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer.to_string().contains("20 rules"), "{answer}");
    let (status, answer) = op
        .upload(
            &format!("{one}/files?path=a.png"),
            "file",
            "a.png",
            &vec![0; 2 * 1024 * 1024 + 1],
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer.to_string().contains("2 MB"), "{answer}");
    for wrong in [
        "",
        "?path=",
        "?path=https://example.com/a.png",
        "?path=%23a",
    ] {
        let (status, answer) = op
            .upload(&format!("{one}/files{wrong}"), "file", "a.png", PNG)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong} {answer}");
    }
    let megabyte = vec![0; 2 * 1024 * 1024];
    for i in 0..5 {
        let (status, _) = op
            .upload(&format!("{one}/files?path={i}.bin"), "file", "a", &megabyte)
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (status, answer) = op
        .upload(&format!("{one}/files?path=6.bin"), "file", "a", b"x")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer.to_string().contains("10 MB"), "{answer}");
    // One of them in place of another is fine.
    let (status, _) = op
        .upload(&format!("{one}/files?path=0.bin"), "file", "a", b"x")
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(app.stored_file_count().await, 5);

    for i in 2..=20 {
        page(&mut op, &url, &format!("Page {i}"), "<p>x").await;
    }
    for (path, body) in [
        ("stages", json!({"name": "x"})),
        ("import", json!({"name": "x", "html": "<p>x"})),
    ] {
        let (status, answer) = op.post(&format!("{url}/{path}"), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(answer.to_string().contains("20 pages"), "{answer}");
    }
    let (status, answer) = op
        .upload(&format!("{url}/import"), "file", "a.pdf", b"%PDF-1")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer.to_string().contains("not an HTML page"), "{answer}");
}

#[tokio::test]
async fn deleting_leaves_no_file_behind() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let data = zip(&[
        ("a.html", b"<img src=a.png><img src=b.png>"),
        ("a.png", PNG),
        ("b.png", PNG),
    ]);
    let mut pages = Vec::new();
    for _ in 0..3 {
        let (status, made) = op
            .upload(&format!("{url}/import"), "file", "a.zip", &data)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        pages.push(made);
    }
    assert_eq!(app.stored_file_count().await, 6);
    let one = stage_url(&url, &pages[0]);
    let file = format!("{one}/files/{}", text(&pages[0]["files"][0]["id"]));
    assert_eq!(op.delete(&file).await.0, StatusCode::NO_CONTENT);
    assert_eq!(op.delete(&file).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.stored_file_count().await, 5);
    assert_eq!(op.delete(&one).await.0, StatusCode::NO_CONTENT);
    assert_eq!(app.stored_file_count().await, 4);
    assert_eq!(op.delete(&url).await.0, StatusCode::NO_CONTENT);
    assert_eq!(op.get(&url).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.stored_file_count().await, 0);

    // The whole company with a scenario in it.
    let (_, s) = op
        .post(
            &format!("/api/v1/companies/{acme}/scenarios"),
            json!({"name": "x"}),
        )
        .await;
    let import = format!("/api/v1/scenarios/{}/import", text(&s["id"]));
    op.upload(&import, "file", "a.zip", &data).await;
    assert_eq!(app.stored_file_count().await, 2);
    let mut admin = app.admin().await;
    let (status, answer) = admin.delete(&format!("/api/v1/companies/{acme}")).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
    assert_eq!(app.stored_file_count().await, 0);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM stages")
        .fetch_one(&app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

async fn save(op: &mut Client, url: &str, page: &Value, mut change: Value) -> Value {
    let one = stage_url(url, page);
    change["version"] = op.get(&one).await.1["version"].clone();
    let (status, v) = op.patch(&one, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

/// One step of a walk through the pages.
async fn walk(who: &mut Client, url: &str, at: &Value, answers: Value) -> Value {
    let body = json!({"at": at, "answers": answers});
    let (status, v) = who.post(&format!("{url}/preview"), body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

const SURVEY: &str = "<title>Survey</title><p>Hello {{ first_name }} from {{department}} at \
    {{company.name}}</p><form><label>VPN? <input name=vpn></label>\
    <label>Note <input name=note></label><button>Go</button></form>";
const CODE: &str = "<title>Sign in</title><form><p data-message>Hidden</p>\
    <label>User <input name=user></label><label>Password <input type=password name=pass></label>\
    <label>Code <input name=code></label><button>Go</button></form>";

/// A survey, a sign-in page and a last page. Whoever has no VPN skips the second.
async fn three_pages(op: &mut Client, url: &str) -> [Value; 3] {
    let survey = page(op, url, "Survey", SURVEY).await;
    let login = page(op, url, "Sign in", CODE).await;
    let thanks = page(op, url, "Thanks", "<h1>Thanks, {{full_name}}</h1>").await;
    let rules = json!([{"field": "vpn", "test": {"is": "equals", "value": "no"},
        "then": {"do": "go_to", "stage": thanks["id"]}}]);
    let fields = json!([{"name": "vpn", "label": "VPN", "handling": "keep"},
        {"name": "note", "label": "Note", "handling": "record_only"}]);
    save(op, url, &survey, json!({"rules": rules, "fields": fields})).await;
    let rules = json!([{"field": "pass", "test": {"is": "empty"},
        "then": {"do": "ask_again", "message": "Enter your <password>."}}]);
    let fields = json!([{"name": "user", "label": "User", "handling": "username"},
        {"name": "pass", "label": "Password", "handling": "password"},
        {"name": "code", "label": "Code", "handling": "one_time_code"}]);
    save(op, url, &login, json!({"rules": rules, "fields": fields})).await;
    [survey, login, thanks]
}

#[tokio::test]
async fn a_walk_follows_the_rules() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    let preview = format!("{url}/preview");
    let (status, v) = op.post(&preview, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["detail"]).contains("no page"), "{v}");
    let [survey, login, thanks] = three_pages(&mut op, &url).await;

    // Members who cannot change anything can walk as well.
    let mut viewer = app.member(acme, &["viewer"]).await;
    let first = walk(&mut viewer, &url, &Value::Null, json!([])).await;
    assert_eq!(first["stage"], survey["id"]);
    assert_eq!(
        (&first["stored"], &first["redirect"]),
        (&json!([]), &Value::Null)
    );
    let html = text(&first["html"]);
    assert!(html.contains("Hello Anna from Finance at Acme"), "{html}");
    let other = app.company("Other").await;
    let mut stranger = app.member(other, &["operator"]).await;
    let (status, _) = stranger.post(&preview, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Skips the sign-in page.
    let answers = json!([["vpn", "No"], ["note", "secret plan"], ["unknown", "x"]]);
    let v = walk(&mut op, &url, &survey["id"], answers).await;
    assert_eq!(v["stage"], thanks["id"]);
    assert!(text(&v["html"]).contains("Thanks, Anna Kowalska"), "{v}");
    let stored = json!([{"label": "VPN", "value": "No", "whole": false}, {"label": "Note", "value": null, "whole": false}]);
    assert_eq!(v["stored"], stored);

    // Goes on, and asks again with the message as text.
    let v = walk(&mut op, &url, &survey["id"], json!([["vpn", "yes"]])).await;
    assert_eq!(v["stage"], login["id"]);
    assert!(!text(&v["html"]).contains("Enter your"), "{v}");
    let answers = json!([["user", "anna"], ["pass", ""], ["code", "123456"]]);
    let v = walk(&mut op, &url, &login["id"], answers).await;
    assert_eq!(v["stage"], login["id"]);
    let html = text(&v["html"]);
    assert!(html.contains("Enter your &lt;password&gt;."), "{html}");
    assert_eq!(
        v["stored"][0],
        json!({"label": "User", "value": "anna", "whole": false})
    );
    assert_eq!(
        v["stored"][2],
        json!({"label": "Code", "value": null, "whole": false})
    );

    // Whoever works on a page begins there. Nothing was sent yet.
    let (status, v) = op.post(&preview, json!({"at": login["id"]})).await;
    assert_eq!((status, &v["stage"]), (StatusCode::OK, &login["id"]));
    assert_eq!(v["stored"], json!([]));
    assert!(!text(&v["html"]).contains("Enter your"), "{v}");

    // The end: the last page, or an address.
    let answers = json!([["user", "anna"], ["pass", "x"]]);
    let v = walk(&mut op, &url, &login["id"], answers).await;
    assert_eq!(v["stage"], thanks["id"]);
    let v = walk(&mut op, &url, &thanks["id"], json!([])).await;
    assert_eq!((&v["stage"], &v["redirect"]), (&thanks["id"], &Value::Null));
    let to = json!({"redirect_url": "https://intranet.example.com/"});
    assert_eq!(op.patch(&url, to).await.0, StatusCode::OK);
    let v = walk(&mut op, &url, &thanks["id"], json!([])).await;
    assert_eq!(v["redirect"], "https://intranet.example.com/");
    assert_eq!((&v["stage"], &v["html"]), (&Value::Null, &Value::Null));

    // A page that somebody deleted meanwhile, and nonsense.
    for body in [
        json!({"at": Uuid::new_v4()}),
        json!({"at": 5}),
        json!({"at": survey["id"], "answers": [["vpn"]]}),
    ] {
        let (status, v) = op.post(&preview, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
}

#[tokio::test]
async fn a_walk_is_led_by_the_department() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let [survey, login, thanks] = three_pages(&mut op, &url).await;
    let to = json!({"do": "go_to", "stage": thanks["id"]});
    let one_of = json!({"is": "one_of", "value": ["HR", "IT"]});
    let contains = json!({"is": "contains", "value": "Director"});
    let rules = json!([
        {"person": "department", "test": one_of, "then": to},
        {"person": "position", "test": contains, "then": to},
    ]);
    let v = save(&mut op, &url, &survey, json!({"rules": rules})).await;
    assert_eq!(v["rules"], rules);

    let preview = format!("{url}/preview");
    let (_, v) = op.post(&preview, json!({"at": login["id"]})).await;
    assert_eq!(v["asks_about"], json!(["department", "position"]));
    let mut walk = async |person: Value| {
        let body = json!({"at": survey["id"], "answers": [["vpn", "yes"]], "person": person});
        let (status, v) = op.post(&preview, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["stage"].clone()
    };
    assert_eq!(walk(Value::Null).await, login["id"]);
    assert_eq!(walk(json!({"department": "hr"})).await, thanks["id"]);
    assert_eq!(walk(json!({"department": "HR team"})).await, login["id"]);
    let director = json!({"department": "Sales", "position": "Sales director"});
    assert_eq!(walk(director).await, thanks["id"]);
    // The pages show it, too.
    let body = json!({"at": survey["id"], "person": {"department": "Sales <b>"}});
    let (_, v) = op.post(&preview, body).await;
    let html = text(&v["html"]);
    assert!(html.contains("from Sales &lt;b&gt; at"), "{html}");
    for wrong in [json!("HR"), json!({"department": 5}), json!({"shoe": "44"})] {
        let body = json!({"at": survey["id"], "person": wrong});
        let (status, v) = op.post(&preview, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong} {v}");
    }

    // What can never work is not saved.
    let version = op.get(&stage_url(&url, &survey)).await.1["version"].clone();
    let again = json!({"do": "ask_again", "message": "No"});
    for (test, then) in [
        (one_of.clone(), again),
        (json!({"is": "one_of", "value": []}), to),
    ] {
        let rules = json!([{"person": "department", "test": test, "then": then}]);
        let body = json!({"version": version, "rules": rules});
        let (status, v) = op.patch(&stage_url(&url, &survey), body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v.to_string().contains("department") || v.to_string().contains("ask again"));
    }
}

#[tokio::test]
async fn a_page_leaves_out_all_its_passwords_or_none() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let html = "<title>New password</title><form><input type=password name=old>\
        <input type=password name=new><input name=pin><button>Go</button></form>";
    let made = page(&mut op, &url, "New password", html).await;
    let field =
        |name: &str, handling: &str| json!({"name": name, "label": name, "handling": handling});
    let some = json!([
        field("old", "password"),
        field("new", "masked_password"),
        field("pin", "keep")
    ]);
    let saved = save(&mut op, &url, &made, json!({"fields": some})).await;
    let all = json!([
        field("old", "masked_password"),
        field("new", "masked_password"),
        field("pin", "keep")
    ]);
    assert_eq!(saved["fields"], all);

    // One that is added while the page is written, too.
    let more = html.replace("<button>", "<input type=password name=again><button>");
    let body = json!({"html": more, "fields": [field("old", "masked_password"), field("pin", "keep")], "view": "none"});
    let (status, seen) = op
        .post(&format!("{}/view", stage_url(&url, &made)), body)
        .await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    let fields = seen["fields"].as_array().unwrap().iter();
    let handled: Vec<_> = fields.map(|f| f["handling"].clone()).collect();
    let masked = "masked_password";
    assert_eq!(json!(handled), json!([masked, masked, "keep", masked]));

    let answers = json!([["old", "Summer2024!"], ["new", "W***4***12"], ["pin", "1"]]);
    let v = walk(&mut op, &url, &made["id"], answers).await;
    // It says which one the browser should have shortened.
    let stored = json!([
        {"label": "old", "value": "S***!***11", "whole": true},
        {"label": "new", "value": "W***4***12", "whole": false},
        {"label": "pin", "value": "1", "whole": false},
    ]);
    assert_eq!(v["stored"], stored);
    let answers = json!([["old", ""], ["new", " "]]);
    let v = walk(&mut op, &url, &made["id"], answers).await;
    let stored = v["stored"].as_array().unwrap();
    assert!(stored.iter().all(|s| s["whole"] == false), "{v}");
}

#[tokio::test]
async fn a_walk_stays_in_the_preview() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "One", "<h1>One</h1>").await;
    let html = "<head><meta http-equiv=\" Refresh\" content=\"0;url=https://example.com\">\
        <meta charset=utf-8></head><h1>One</h1>";
    save(&mut op, &url, &made, json!({"html": html})).await;
    let v = walk(&mut op, &url, &Value::Null, json!([])).await;
    let shown = text(&v["html"]);
    assert!(!shown.to_lowercase().contains("refresh"), "{shown}");
    assert!(
        shown.contains("charset") && shown.contains("<h1>One</h1>"),
        "{shown}"
    );
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().write(text)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn nothing_typed_in_a_walk_is_kept() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let [survey, login, _] = three_pages(&mut op, &url).await;
    let log = Log::default();
    let to = log.clone();
    let guard = tracing_subscriber::util::SubscriberInitExt::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
            .with_writer(move || to.clone())
            .finish(),
    );
    const TYPED: &str = "Rumpelstiltskin";
    walk(
        &mut op,
        &url,
        &survey["id"],
        json!([["vpn", TYPED], ["note", TYPED]]),
    )
    .await;
    let all = json!([["user", TYPED], ["pass", TYPED], ["code", TYPED]]);
    walk(&mut op, &url, &login["id"], all).await;
    // Also when something is wrong with it.
    let broken = json!({"at": survey["id"], "answers": [[TYPED]]});
    op.post(&format!("{url}/preview"), broken).await;
    drop(guard);
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("/preview"), "the log says nothing: {log}");
    assert!(!log.contains(TYPED), "{log}");

    let pool = &app.ctx.db.pool;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(tables.len() > 10);
    let hex: String = TYPED.bytes().map(|b| format!("{b:02x}")).collect();
    for table in tables {
        let sql = format!(
            "SELECT count(*) FROM {table} t WHERE t::text LIKE '%{TYPED}%' OR t::text LIKE '%{hex}%'"
        );
        let found: i64 = sqlx::query_scalar(&sql).fetch_one(pool).await.unwrap();
        assert_eq!(found, 0, "in {table}");
    }
}

/// How well text can be read on a background: from 1 to 21, and 4.5 is enough.
fn contrast(a: &str, b: &str) -> f64 {
    let light = |colour: &str| {
        let part = |i: usize| {
            let c = f64::from(u8::from_str_radix(&colour[i..i + 2], 16).unwrap()) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(1) + 0.7152 * part(3) + 0.0722 * part(5)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[tokio::test]
async fn the_example_is_complete() {
    let app = TestApp::new().await;
    let acme = app.company("Acme").await;
    let mut op = app.member(acme, &["operator"]).await;
    let s = app.example(&mut op, acme, "Example").await;
    let url = format!("/api/v1/scenarios/{}", text(&s["id"]));
    let stages = s["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 3, "{s}");
    let service = "Choose the service that this page asks a password for.";
    assert_eq!(missing(&s), [(true, service.to_string())]);
    assert_eq!(s["missing"][0]["stage"], stages[1]["id"]);

    for stage in stages {
        let (_, page) = op.get(&stage_url(&url, stage)).await;
        let seen = &page["inspection"];
        for list in ["problems", "elsewhere", "files"] {
            assert_eq!(seen[list], json!([]), "{list} of {}", stage["name"]);
        }
        let html = text(&page["html"]);
        assert!(!html.contains("http"), "{html}");
        // Whatever colour a company has, nobody has to read text on it.
        for (at, _) in html.match_indices("{{company.colour}}") {
            assert!(html[..at].ends_with("solid "), "{}", &html[..at]);
        }
        let style = html.split_once("<style>").unwrap().1;
        let style = style.split_once("</style>").unwrap().0;
        for block in style.split('}') {
            let colour = |name: &str| {
                let at = block.find(name)? + name.len();
                block[at..]
                    .trim_start()
                    .get(..7)
                    .filter(|c| c.starts_with('#'))
            };
            if let Some(front) = colour(" color:") {
                let back = colour("background:").unwrap_or("#ffffff");
                assert!(contrast(front, back) >= 4.5, "{block}");
            }
        }
    }
    // It asks again when no password is there, and ends with an explanation.
    let at = &stages[1]["id"];
    let v = walk(
        &mut op,
        &url,
        at,
        json!([["username", "anna"], ["password", ""]]),
    )
    .await;
    assert_eq!(&v["stage"], at);
    let v = walk(
        &mut op,
        &url,
        at,
        json!([["username", "anna"], ["password", "x"]]),
    )
    .await;
    assert_eq!(v["stage"], stages[2]["id"]);
    assert!(text(&v["html"]).contains("security exercise"), "{v}");

    let all = format!("/api/v1/companies/{acme}/scenarios");
    let (_, list) = op.get(&all).await;
    assert_eq!(list[0]["pages"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn the_frame_is_locked() {
    let app = TestApp::new().await;
    let mut anyone = app.client();
    let mut open = async |path: &str| {
        let (status, body, headers) = anyone.send(Method::GET, path, vec![], &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["x-frame-options"], "SAMEORIGIN");
        assert_eq!(headers["content-type"], "text/html; charset=utf-8");
        let policy = headers["content-security-policy"].to_str().unwrap();
        (String::from_utf8(body).unwrap(), policy.to_string())
    };
    let locked = "sandbox allow-scripts allow-forms; default-src 'none'; img-src data:; \
        media-src data:; font-src data:; style-src 'unsafe-inline' data:; form-action 'none'; \
        frame-ancestors 'self'; script-src ";
    let (page, policy) = open("/frame").await;
    let nonce = policy
        .strip_prefix(locked)
        .and_then(|rest| rest.strip_prefix("'nonce-"))
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap_or_else(|| panic!("{policy}"));
    assert!(nonce.len() > 20, "{nonce}");
    assert!(
        page.contains(&format!("<script nonce=\"{nonce}\">")),
        "{page}"
    );
    assert_ne!(open("/frame").await.1, policy);
    // Only Preview lets the scripts of a page run.
    let (page, policy) = open("/frame?scripts=1").await;
    assert_eq!(policy, format!("{locked}'unsafe-inline' data:"));
    assert!(page.contains("<script>"), "{page}");
    assert!(open("/frame?scripts=0").await.1.contains("'nonce-"));
}

/// Texts of files are as wide in the editor as in the program that opens them.
#[tokio::test]
async fn the_editor_of_files_gets_the_font_of_the_files() {
    let app = TestApp::new().await;
    let mut anyone = app.client();
    for name in ["Regular", "Bold", "Italic", "BoldItalic"] {
        let path = format!("/frame/fonts/Carlito-{name}.ttf");
        let (status, font, headers) = anyone.send(Method::GET, &path, vec![], &[]).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert_eq!(headers["content-type"], "font/ttf");
        assert_eq!(headers["cache-control"], "public, max-age=604800");
        assert_eq!(font[..4], [0, 1, 0, 0]);
    }
    for path in ["Other.ttf", "Carlito-Regular", "..%2FCarlito-Regular.ttf"] {
        let path = format!("/frame/fonts/{path}");
        let (status, _, _) = anyone.send(Method::GET, &path, vec![], &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_page_can_always_be_finished() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let made = page(&mut op, &url, "Photos", "<img src=0.png><img src=1.png>").await;
    let add = format!("{}/files", stage_url(&url, &made));
    let photo = vec![7; 2_000_000];
    // Each photo is there twice, so the page grows by about 5 MB with each.
    let html = "<img src=0.png><img src=0.png><img src=1.png><img src=1.png>";
    save(&mut op, &url, &made, json!({"html": html})).await;
    let (status, v) = op
        .upload(&format!("{add}?path=0.png"), "file", "0.png", &photo)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, v) = op
        .upload(&format!("{add}?path=1.png"), "file", "1.png", &photo)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["file"][0]).contains("10 MB"), "{v}");
    assert_eq!(app.stored_file_count().await, 1);
    assert_eq!(op.get(&add).await.1.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_page_that_nobody_gets_to_is_named() {
    let app = TestApp::new().await;
    let (_, mut op, url) = scenario(&app).await;
    let ask = "<form><input name=home><button>Go</button></form>";
    let first = page(&mut op, &url, "Ask", ask).await;
    page(&mut op, &url, "Left out", ask).await;
    let last = page(&mut op, &url, "End", "<p>Thank you").await;
    let ways = async |op: &mut Client| -> Vec<(bool, bool)> {
        let (_, s) = op.get(&url).await;
        let pages = s["stages"].as_array().unwrap().iter();
        pages
            .map(|p| {
                (
                    p["reached"].as_bool().unwrap(),
                    p["leads_on"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(
        ways(&mut op).await,
        [(true, true), (true, true), (true, false)]
    );
    let to = json!({"do": "go_to", "stage": last["id"]});
    let rules = json!([{"field": "home", "test": {"is": "empty"}, "then": to},
                       {"field": "home", "test": {"is": "not_empty"}, "then": to}]);
    let one = stage_url(&url, &first);
    let (status, v) = op.patch(&one, json!({"version": 1, "rules": rules})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        ways(&mut op).await,
        [(true, false), (false, true), (true, false)]
    );
    // It is no reason to stop a campaign.
    assert_eq!(missing(&op.get(&url).await.1), []);

    // Whoever finishes sees the last page, unless an address takes its place.
    let rules = json!([{"field": "home", "test": {"is": "empty"}, "then": {"do": "finish"}},
                       {"field": "home", "test": {"is": "not_empty"}, "then": {"do": "finish"}}]);
    let (status, v) = op.patch(&one, json!({"version": 2, "rules": rules})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let reached = [(true, false), (false, true), (true, false)];
    assert_eq!(ways(&mut op).await, reached);
    let to = json!({"redirect_url": "https://www.example.com/"});
    let (status, v) = op.patch(&url, to).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let reached = [(true, false), (false, true), (false, false)];
    assert_eq!(ways(&mut op).await, reached);
}

#[tokio::test]
async fn a_scenario_has_tags() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    assert_eq!(op.get(&url).await.1["tags"], json!([]));

    // Each once, however it is written, in the order of the alphabet.
    let typed = [
        "  Vishing ",
        "awareness",
        "Phishing \t kit",
        "Awareness",
        "",
        "Świadomość",
    ];
    let (status, s) = op.patch(&url, json!({"tags": typed})).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let tidy = json!(["awareness", "Phishing kit", "Vishing", "Świadomość"]);
    assert_eq!(s["tags"], tidy);
    let list = format!("/api/v1/companies/{acme}/scenarios");
    assert_eq!(op.get(&list).await.1[0]["tags"], tidy);

    // Who changes something else keeps them.
    let (_, s) = op.patch(&url, json!({"name": "Survey"})).await;
    assert_eq!(s["tags"], tidy);
    let twenty: Vec<String> = (0..20).map(|n| format!("Tag {n}")).collect();
    let many: Vec<String> = (0..21).map(|n| format!("Tag {n}")).collect();
    for wrong in [
        json!(many),
        json!(["x".repeat(41)]),
        json!("one"),
        json!([1]),
        json!(["a\u{0}"]),
    ] {
        let (status, v) = op.patch(&url, json!({"tags": wrong})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong} {v}");
        assert!(v["tags"].is_array(), "{v}");
    }
    for right in [json!(twenty), json!(["x".repeat(40)]), json!([])] {
        let (status, v) = op.patch(&url, json!({"tags": right})).await;
        assert_eq!(status, StatusCode::OK, "{right} {v}");
        assert_eq!(
            v["tags"].as_array().unwrap().len(),
            right.as_array().unwrap().len()
        );
    }

    let (status, s) = op.post(&list, json!({"name": "New", "tags": ["HR"]})).await;
    assert_eq!(status, StatusCode::CREATED, "{s}");
    assert_eq!(s["tags"], json!(["HR"]));
    let mut admin = app.admin().await;
    let log = "/api/v1/utils/auditlog?type=scenario.updated";
    let (_, log) = admin.get(log).await;
    let first = log["results"].as_array().unwrap().last().unwrap();
    assert_eq!(first["data"]["changed"], json!(["tags"]), "{log}");
    assert_eq!(
        first["data"]["new"]["tags"],
        "awareness, Phishing kit, Vishing, Świadomość"
    );
}

/// Tags can name a client, or what is planned there.
#[tokio::test]
async fn tags_of_a_company_stay_there() {
    let app = TestApp::new().await;
    let (acme, mut op, url) = scenario(&app).await;
    op.patch(&url, json!({"tags": ["Spring", "Awareness"]}))
        .await;
    let other = app.company("Globex").await;
    let mut theirs = app.member(other, &["operator"]).await;
    let list = format!("/api/v1/companies/{other}/scenarios");
    for tags in [["globex", "awareness"], ["Merger", "Awareness"]] {
        let body = json!({"name": "Theirs", "tags": tags});
        assert_eq!(theirs.post(&list, body).await.0, StatusCode::CREATED);
    }
    let mut admin = app.admin().await;
    let body = json!({"name": "For all", "tags": ["Survey"]});
    let (status, v) = admin.post("/api/v1/library", body).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");

    let of = |company: Uuid| format!("/api/v1/companies/{company}/scenarios/tags");
    assert_eq!(op.get(&of(acme)).await.1, json!(["Awareness", "Spring"]));
    let (_, both) = theirs.get(&of(other)).await;
    // One spelling of each.
    assert_eq!(both, json!(["Awareness", "globex", "Merger"]));
    assert_eq!(op.get(&of(other)).await.0, StatusCode::NOT_FOUND);
    let library = "/api/v1/library/tags";
    assert_eq!(op.get(library).await.1, json!(["Survey"]));
    let mut viewer = app.member(acme, &["viewer"]).await;
    assert_eq!(viewer.get(&of(acme)).await.0, StatusCode::OK);
    assert_eq!(viewer.get(library).await.0, StatusCode::NOT_FOUND);
}
