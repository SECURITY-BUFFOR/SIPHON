//! The email of a scenario: writing, importing, and who may do it.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

mod common;
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const HTML: &str = "<p>Hi {{ first_name }}, <a href=\"{{ link }}\">open</a> it.</p>";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

struct World {
    app: TestApp,
    company: Uuid,
    operator: Client,
    /// Of the scenario.
    url: String,
}

impl World {
    async fn new(example: bool) -> Self {
        let app = TestApp::new().await;
        let company = app.company("Acme").await;
        let mut operator = app.member(company, &["operator"]).await;
        let s = if example {
            app.example(&mut operator, company, "Remote work").await
        } else {
            let all = format!("/api/v1/companies/{company}/scenarios");
            operator.post(&all, json!({"name": "Remote work"})).await.1
        };
        let url = format!("/api/v1/scenarios/{}", text(&s["id"]));
        Self {
            app,
            company,
            operator,
            url,
        }
    }

    fn email(&self) -> String {
        format!("{}/email", self.url)
    }

    async fn put(&mut self, body: Value) -> (StatusCode, Value) {
        self.operator.put(&self.email(), body).await
    }

    async fn written(&mut self) -> Value {
        let (status, v) = self.put(json!({"subject": "Rules", "html": HTML})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn import(
        &mut self,
        name: &str,
        data: &[u8],
        version: Option<&Value>,
    ) -> (StatusCode, Value) {
        let version = version.map_or(String::new(), |v| format!("?version={v}"));
        let url = format!("{}/import{version}", self.email());
        self.operator.upload(&url, "file", name, data).await
    }

    async fn scenario(&mut self) -> Value {
        self.operator.get(&self.url).await.1
    }
}

fn eml(subject: &str) -> Vec<u8> {
    let png = STANDARD.encode(PNG);
    format!(
        "Subject: {subject}\nMIME-Version: 1.0\nContent-Type: multipart/related; boundary=b\n\n\
         --b\nContent-Type: text/html; charset=utf-8\n\n<p>Zażółć</p><img src=\"cid:logo\">\n\
         --b\nContent-Type: image/png; name=\"logo.png\"\nContent-ID: <logo>\n\
         Content-Transfer-Encoding: base64\n\n{png}\n--b--\n"
    )
    .replace('\n', "\r\n")
    .into_bytes()
}

#[tokio::test]
async fn an_email_is_written_and_stays_as_it_was_typed() {
    let mut w = World::new(false).await;
    assert_eq!(w.operator.get(&w.email()).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.scenario().await["email"], Value::Null);
    // Something to begin with.
    let (status, first) = w.put(json!({})).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["version"], 1);
    assert!(text(&first["html"]).contains("{{ link }}"));
    assert_eq!(w.put(json!({})).await.0, StatusCode::CONFLICT);

    let odd = "<P  class='a'>\r\n\t{{first_name}}&nbsp;</P>\n<a href='{{link}}'>x</a>  ";
    let body =
        json!({"version": 1, "subject": "  Rules ", "html": odd, "text": " a\r\n{{ link }}\n"});
    let (status, now) = w.put(body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert_eq!(
        (&now["version"], &now["subject"]),
        (&json!(2), &json!("Rules"))
    );
    assert_eq!(
        (&now["html"], &now["text"]),
        (&json!(odd), &json!(" a\r\n{{ link }}\n"))
    );
    assert_eq!(w.operator.get(&w.email()).await.1["html"], odd);
    // Nothing changed, so no new version.
    let same = json!({"version": 2, "html": odd});
    assert_eq!(w.put(same).await.1["version"], 2);
    let (status, v) = w.put(body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    let short = w.scenario().await["email"].clone();
    assert_eq!(
        (&short["subject"], &short["version"]),
        (&json!("Rules"), &json!(2))
    );
}

#[tokio::test]
async fn an_email_with_problems_is_not_saved() {
    let mut w = World::new(false).await;
    w.written().await;
    let html = "<form></form>\n{{ nope }}";
    let bad = json!({"version": 1, "subject": "", "html": html, "text": "No link"});
    let (status, v) = w.put(bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(v["code"], "page_problems");
    let parts: Vec<String> = v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| text(&p["part"]))
        .collect();
    assert_eq!(parts, ["subject", "html", "html", "html", "text"], "{v}");
    assert_eq!(w.operator.get(&w.email()).await.1["version"], 1);
    for (field, value) in [
        ("html", json!("a\0b")),
        ("text", json!("a\0b")),
        ("html", json!("x".repeat(1_100_000))),
    ] {
        let (status, v) = w.put(json!({"version": 1, field: value})).await;
        assert_eq!(
            (status, v[field][0].is_string()),
            (StatusCode::BAD_REQUEST, true),
            "{v}"
        );
    }
}

#[tokio::test]
async fn an_imported_email_brings_its_pictures() {
    let mut w = World::new(false).await;
    let (status, made) = w.import("a.eml", &eml("One"), None).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!(
        (&made["subject"], &made["version"]),
        (&json!("One"), &json!(1))
    );
    assert_eq!(
        text(&made["html"]).trim(),
        "<p>Zażółć</p><img src=\"logo.png\">"
    );
    let file = &made["files"][0];
    assert_eq!(
        (&file["path"], &file["content_type"]),
        (&json!("logo.png"), &json!("image/png"))
    );
    let url = format!("{}/files/{}", w.email(), text(&file["id"]));
    assert_eq!(w.operator.download(&url).await, PNG);
    assert_eq!(w.app.files_on_disk(), 1);
    // It has no link yet, which the scenario says.
    assert!(w.scenario().await["missing"].to_string().contains("email"));

    // Somebody else has to know what they replace.
    assert_eq!(
        w.import("b.eml", &eml("Two"), None).await.0,
        StatusCode::CONFLICT
    );
    let (status, now) = w.import("b.eml", &eml("Two"), Some(&made["version"])).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert_eq!(
        (&now["subject"], &now["version"]),
        (&json!("Two"), &json!(2))
    );
    assert_eq!(
        (w.app.files_on_disk(), w.app.stored_file_count().await),
        (1, 1)
    );

    // An HTML file has no subject, so the one that is there stays.
    let (_, now) = w.import("c.html", HTML.as_bytes(), Some(&json!(2))).await;
    assert_eq!(
        (&now["subject"], &now["html"]),
        (&json!("Two"), &json!(HTML))
    );
    assert_eq!(w.app.files_on_disk(), 0);
    let (status, v) = w.import("d.eml", b"nothing", Some(&json!(3))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}

#[tokio::test]
async fn pictures_are_added_and_go_with_the_scenario() {
    let mut w = World::new(false).await;
    w.written().await;
    let files = format!("{}/files", w.email());
    let html = format!("{HTML}<img src=\"img/a.png\">");
    let (_, v) = w.put(json!({"version": 1, "html": html})).await;
    assert_eq!(v["version"], 2, "{v}");
    let (_, seen) = w
        .operator
        .post(&format!("{}/view", w.email()), json!({}))
        .await;
    assert_eq!(seen["missing"], json!(["img/a.png"]));
    let url = format!("{files}?path=img/a.png");
    let (status, file) = w.operator.upload(&url, "file", "a.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{file}");
    assert_eq!(w.operator.get(&files).await.1.as_array().unwrap().len(), 1);
    let one = format!("{files}/{}", text(&file["id"]));
    assert_eq!(w.operator.delete(&one).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.app.files_on_disk(), 0);
    w.operator.upload(&url, "file", "a.png", PNG).await;
    assert_eq!(w.operator.delete(&w.url).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        (w.app.files_on_disk(), w.app.stored_file_count().await),
        (0, 0)
    );
}

#[tokio::test]
async fn an_email_can_be_looked_at_before_it_is_saved() {
    let mut w = World::new(false).await;
    w.written().await;
    let view = format!("{}/view", w.email());
    let html = "<body><script>1</script><p>Hi {{ first_name }}</p><a href=\"https://example.com\">x</a></body>";
    let body = json!({"subject": "Rules", "html": html, "view": "design"});
    let (status, v) = w.operator.post(&view, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let shown = text(&v["html"]);
    assert!(
        shown.contains("data-at") && !shown.contains("<script"),
        "{shown}"
    );
    assert_eq!(
        v["links"],
        json!([{"line": 1, "text": "x", "address": "https://example.com"}])
    );
    assert_eq!(v["plain"], "Hi {{ first_name }}\n\nx: https://example.com");
    assert_eq!(v["problems"].as_array().unwrap().len(), 2, "{v}");
    assert!(v["colour"].is_string(), "{v}");
    let (_, v) = w
        .operator
        .post(&format!("{}/links", w.email()), json!({"html": html}))
        .await;
    assert_eq!(v["html"], html.replace("https://example.com", "{{ link }}"));
    assert_eq!(w.operator.get(&w.email()).await.1["html"], HTML);
}

#[tokio::test]
async fn the_preview_is_filled_in_for_a_made_up_person() {
    let mut w = World::new(false).await;
    w.written().await;
    let files = format!("{}/files?path=a.png", w.email());
    w.operator.upload(&files, "file", "a.png", PNG).await;
    let html = format!(
        "{HTML}<img src=\"a.png\" alt=\"A\"><img src=\"https://example.com/x.png\">\
         {{{{ company.name }}}} {{{{ extra.office }}}}"
    );
    let subject = "Rules for {{ full_name }}";
    w.put(json!({"version": 1, "subject": subject, "html": html}))
        .await;
    let (status, v) = w.operator.get(&format!("{}/preview", w.email())).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["subject"], "Rules for Anna Kowalska");
    let shown = text(&v["html"]);
    assert!(
        shown.contains("Hi Anna,") && shown.contains("Acme"),
        "{shown}"
    );
    assert!(shown.contains(&STANDARD.encode(PNG)), "{shown}");
    // Nothing is loaded from elsewhere, and no placeholder stays.
    assert!(
        !shown.contains("example.com/x.png") && !shown.contains("{{"),
        "{shown}"
    );
    let bare = text(&v["without_pictures"]);
    assert!(
        !bare.contains("<img") && bare.contains("Hi Anna,"),
        "{bare}"
    );
    let plain = text(&v["text"]);
    assert!(
        plain.contains("Hi Anna,") && plain.contains("https://"),
        "{plain}"
    );
    assert_eq!(v["attachments"], json!([]));
    let all = json!([word("Rules for {{ first_name }}: {{ extra.office }}")]);
    let (_, v) = w.put(json!({"version": 2, "attachments": all})).await;
    assert_eq!(v["version"], 3, "{v}");
    let (_, v) = w.operator.get(&format!("{}/preview", w.email())).await;
    assert_eq!(v["attachments"], json!(["Rules for Anna_ office.docx"]));
}

#[tokio::test]
async fn the_example_has_an_email_that_works() {
    let mut w = World::new(true).await;
    let s = w.scenario().await;
    // Only the service that its page asks a password for has to be chosen.
    let about: Vec<&Value> = s["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["about"])
        .collect();
    assert_eq!(about, ["service"]);
    assert!(!text(&s["email"]["subject"]).is_empty());
    let (_, email) = w.operator.get(&w.email()).await;
    let html = text(&email["html"]);
    assert!(html.contains("{{ company.name }}") && html.contains("{{ link }}"));
    // It can be saved as it is.
    let again = json!({"version": 1, "subject": "Another", "html": html});
    let (status, v) = w.put(again).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn members_read_and_only_operators_change_it() {
    let mut w = World::new(true).await;
    let (company, email) = (w.company, w.email());
    let mut viewer = w.app.member(company, &["viewer"]).await;
    assert_eq!(viewer.get(&email).await.0, StatusCode::OK);
    assert_eq!(
        viewer.get(&format!("{email}/preview")).await.0,
        StatusCode::OK
    );
    let forbidden = StatusCode::FORBIDDEN;
    assert_eq!(viewer.put(&email, json!({"version": 1})).await.0, forbidden);
    let import = format!("{email}/import?version=1");
    assert_eq!(
        viewer.upload(&import, "file", "a.eml", &eml("x")).await.0,
        forbidden
    );
    let files = format!("{email}/files?path=a.png");
    assert_eq!(
        viewer.upload(&files, "file", "a.png", PNG).await.0,
        forbidden
    );
    let other = w.app.company("Other").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    for path in [
        email.clone(),
        format!("{email}/preview"),
        format!("{email}/files"),
    ] {
        assert_eq!(stranger.get(&path).await.0, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        stranger.put(&email, json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    w.put(json!({"version": 1, "subject": "Another"})).await;
    let mut admin = w.app.admin().await;
    let log = admin.get("/api/v1/utils/auditlog").await.1.to_string();
    assert!(log.contains("scenario.email.updated"), "{log}");
}

// ---- attachments ----

const RULES: &str = "<section><h1>Rules</h1><p>Hi {{ first_name }}</p>\
    <p><a href=\"{{ link }}\">Read them</a></p></section>";

fn word(name: &str) -> Value {
    json!({"id": Uuid::new_v4(), "kind": "docx", "name": name, "html": RULES})
}

/// A file of Word with this in its text, and a picture of this size.
fn docx(text: &str, size: usize) -> Vec<u8> {
    use std::io::Write;
    const RELATED: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let types = "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
        <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
        <Default Extension=\"png\" ContentType=\"image/png\"/>\
        <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
    let needs = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{RELATED}/officeDocument\" Target=\"word/document.xml\"/>\
         </Relationships>"
    );
    let document = format!(
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>"
    );
    for (name, data) in [
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", needs.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/media/image1.png", &vec![7; size]),
    ] {
        zip.start_file(name, stored).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The text of a part of a file of Word.
fn part(data: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut zip.by_name(name).unwrap(), &mut text).unwrap();
    text
}

impl World {
    async fn give(&mut self, path: &str, data: &[u8]) -> (StatusCode, Value) {
        let url = format!("{}/files?path={path}", self.email());
        self.operator.upload(&url, "file", "a", data).await
    }
}

#[tokio::test]
async fn attachments_belong_to_the_email() {
    let mut w = World::new(false).await;
    assert_eq!(w.written().await["attachments"], json!([]));
    let mut rules = word("Rules for {{ first_name }}");
    // Only what this kind of file has is kept.
    rules["time"] = json!("25:61");
    rules["file"] = json!("attachments/else.docx");
    rules["paper"] = json!({"size": "a5", "margin": 900, "colour": "red;", "font": "arial"});
    let (status, v) = w.put(json!({"version": 1, "attachments": [rules]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!((&v["version"], &v["html"]), (&json!(2), &json!(HTML)));
    let saved = &v["attachments"][0];
    assert_eq!(
        saved,
        &json!({"id": rules["id"], "kind": "docx", "name": "Rules for {{ first_name }}.docx",
                "html": RULES, "title": "", "text": "", "button": "", "qrcode": false,
                "paper": {"size": "a5", "sideways": false, "margin": 80.0, "colour": "#ffffff",
                          "font": "arial", "text": 11.0, "ink": "#1f2933"},
                "file": "", "days": 0, "time": "", "minutes": 0})
    );
    assert_eq!(w.operator.get(&w.email()).await.1["attachments"][0], *saved);
    // Nothing changed.
    let same = json!({"version": 2, "attachments": [saved]});
    assert_eq!(w.put(same).await.1["version"], 2);
    // Whoever changes something else does not have to know about them.
    let (_, v) = w.put(json!({"version": 2, "subject": "News"})).await;
    assert_eq!((&v["version"], &v["attachments"][0]), (&json!(3), saved));
    // An email out of a file takes the place of what people read, and of nothing else.
    let (status, v) = w.import("a.eml", &eml("Hi"), Some(&json!(3))).await;
    assert_eq!(
        (status, &v["attachments"][0]),
        (StatusCode::OK, saved),
        "{v}"
    );
    let (_, v) = w
        .put(json!({"version": 4, "html": HTML, "attachments": []}))
        .await;
    assert_eq!(v["attachments"], json!([]));

    let mut admin = w.app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=scenario.email.updated")
        .await;
    let changed: Vec<&Value> = log["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["data"]["changed"])
        .collect();
    assert_eq!(
        json!(changed),
        json!([["html", "attachments"], ["subject"], ["attachments"]])
    );
}

/// Files that were made before there was an editor for them.
#[tokio::test]
async fn older_attachments_become_designs() {
    let mut w = World::new(false).await;
    w.written().await;
    let old = json!({"id": Uuid::new_v4(), "kind": "docx", "name": "Old", "title": "Rules",
                     "text": "Hi {{ first_name }}", "button": "Read them",
                     "qrcode": true, "logo": true});
    let (status, v) = w.put(json!({"version": 1, "attachments": [old]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let saved = &v["attachments"][0];
    let html = text(&saved["html"]);
    for part in [
        "Rules</h1>",
        "Hi {{ first_name }}",
        "alt=\"QR code\"",
        "Read them</a>",
        "{{ qrcode }}",
        "{{ company.logo }}",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    assert_eq!(
        (&saved["title"], &saved["qrcode"]),
        (&json!(""), &json!(true))
    );
}

#[tokio::test]
async fn attachments_with_problems_are_not_saved() {
    let mut w = World::new(false).await;
    w.written().await;
    let mut bad = word("{{ nope }}");
    let (status, v) = w.put(json!({"version": 1, "attachments": [bad]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let problem = &v["problems"][0];
    assert_eq!(
        (&problem["part"], &problem["attachment"]),
        (&json!("attachment"), &bad["id"]),
        "{v}"
    );
    assert!(text(&problem["text"]).contains("nope"), "{v}");
    let (_, seen) = w
        .operator
        .post(
            &format!("{}/view", w.email()),
            json!({"attachments": [bad]}),
        )
        .await;
    assert_eq!(seen["problems"], v["problems"]);
    bad["kind"] = json!("exe");
    let (status, v) = w.put(json!({"version": 1, "attachments": [bad]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["attachments"].is_array(), "{v}");
    assert_eq!(w.operator.get(&w.email()).await.1["version"], 1);
    // An email whose only link is in a file leads there, too.
    let alone = json!({"version": 1, "html": "<p>Hi</p>", "attachments": [word("a")]});
    assert_eq!(w.put(alone).await.0, StatusCode::OK);
    let gone = json!({"version": 2, "attachments": []});
    assert_eq!(w.put(gone).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn files_of_their_own_come_with_the_email() {
    let mut w = World::new(false).await;
    w.written().await;
    let path = |ending: &str| format!("attachments/{}.{ending}", Uuid::new_v4());
    for (ending, data, about) in [
        ("exe", &b"MZ"[..], "Word"),
        ("docm", &docx("x", 1), "macros"),
        ("docx", b"MZ", "no Word file"),
        ("html", b"<form></form>", "form"),
        ("pdf", b"%PDF", "PDF"),
    ] {
        let (status, v) = w.give(&path(ending), data).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{ending}: {v}");
        assert!(text(&v["file"][0]).contains(about), "{ending}: {v}");
    }
    assert_eq!(w.app.files_on_disk(), 0);

    // Files of Office are larger than pictures may be.
    let (own, large) = (
        path("docx"),
        docx("Hi {{ first_name }} {{ qrcode }}", 3 << 20),
    );
    let (status, v) = w.give("img/a.png", &large).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = w.give(&own, &large).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, v) = w.give(&path("docx"), &docx("x", 6 << 20)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["file"][0]).contains("5 MB"), "{v}");

    let id = Uuid::new_v4();
    let a = json!({"id": id, "kind": "own", "name": "Rules", "file": own});
    let (_, seen) = w
        .operator
        .post(
            &format!("{}/view", w.email()),
            json!({"attachments": [a, word("b")]}),
        )
        .await;
    assert_eq!(seen["problems"], json!([]));
    assert_eq!(
        seen["tells"][id.to_string()],
        json!({"opened": true, "link": false, "code": true})
    );
    assert_eq!(seen["tells"].as_object().unwrap().len(), 2);
    let (status, v) = w.put(json!({"version": 1, "attachments": [a]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let saved = &v["attachments"][0];
    assert_eq!(
        (&saved["name"], &saved["qrcode"]),
        (&json!("Rules.docx"), &json!(true))
    );
    // It stays when the email comes out of another file.
    let (_, v) = w.import("a.eml", &eml("Hi"), Some(&json!(2))).await;
    assert_eq!(v["attachments"][0], *saved, "{v}");
    let paths = v["files"].as_array().unwrap().iter().map(|f| &f["path"]);
    assert_eq!(paths.filter(|p| **p == json!(own)).count(), 1);
    assert_eq!(w.app.files_on_disk(), 2);
    // One that nothing needs any more goes with its attachment.
    let (status, v) = w
        .put(json!({"version": 3, "html": HTML, "attachments": []}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(w.app.files_on_disk(), 1);
    let again = json!({"version": 4, "attachments": [a]});
    let (_, v) = w.put(again).await;
    assert!(v.to_string().contains("Upload it again"), "{v}");
}

/// Whoever closes the page before saving leaves the file behind that they uploaded.
#[tokio::test]
async fn files_that_nobody_saved_go_with_the_next_save() {
    let mut w = World::new(false).await;
    w.written().await;
    let path = || format!("attachments/{}.docx", Uuid::new_v4());
    let (left, own) = (path(), path());
    for path in [left.as_str(), &own, "img/a.txt"] {
        let (status, v) = w.give(path, &docx("Hi", 3 << 19)).await;
        assert_eq!(status, StatusCode::CREATED, "{path}: {v}");
    }
    let a = json!({"id": Uuid::new_v4(), "kind": "own", "name": "Rules", "file": own});
    let (status, v) = w.put(json!({"version": 1, "attachments": [a]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let mut paths: Vec<String> = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| text(&f["path"]))
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, [own, "img/a.txt".to_string()]);
    assert_eq!(w.app.files_on_disk(), 2);
}

/// Attachments that all show the picture `img/a.jpg`.
fn with_picture(count: usize) -> Value {
    let html = "<section><p>{{ link }}</p><img src=\"img/a.jpg\"></section>";
    let all = (0..count).map(|n| {
        json!({"id": Uuid::new_v4(), "kind": "docx", "name": format!("Rules {n}"), "html": html})
    });
    json!({"version": 1, "attachments": all.collect::<Vec<_>>()})
}

/// Pictures are in the attachments, and those can be changed without the email.
#[tokio::test]
async fn an_email_stays_as_small_as_mail_servers_take_it() {
    let mut w = World::new(false).await;
    w.written().await;
    let (status, v) = w.give("img/a.jpg", &jpeg(1_200_000)).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, saved) = w.put(with_picture(5)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");

    let large = jpeg(1_900_000);
    let (status, v) = w.give("img/a.jpg", &large).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let said = text(&v["file"][0]);
    assert!(said.contains("13 MB") || said.contains("12."), "{said}");
    assert!(said.contains("10 MB"), "{said}");
    // Nobody sees this one.
    let (status, v) = w.give("img/b.jpg", &large).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");

    let page = "<p>Hi</p><img src=\"c.jpg\"><a href=\"https://a.example/\">Go</a>";
    let data = zip(&[("index.html", page.as_bytes()), ("c.jpg", &large)]);
    let (status, v) = w.import("a.zip", &data, Some(&json!(2))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["detail"]).contains("10 MB"), "{v}");
    let (_, now) = w.operator.get(&w.email()).await;
    assert_eq!(
        (&now["version"], &now["html"]),
        (&saved["version"], &saved["html"])
    );

    // An email that grew in another way can be made smaller, step by step.
    for sql in [
        "DELETE FROM email_files WHERE path = 'img/a.jpg'",
        "UPDATE email_files SET path = 'img/a.jpg'",
    ] {
        let pool = &w.app.ctx.db.pool;
        siphon_db::sqlx::query(sql).execute(pool).await.unwrap();
    }
    let (status, v) = w.give("img/a.jpg", &jpeg(1_800_000)).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
}

/// Something that looks like a picture and does not get smaller in a ZIP.
fn jpeg(size: usize) -> Vec<u8> {
    let mut seed = 1_u32;
    let noise = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    });
    let mut jpeg = b"\xff\xd8\xff\xc0\x00\x0b\x08\x00\x10\x00\x10\x03\xff\xd9".to_vec();
    jpeg.extend(noise.take(size));
    jpeg
}

/// Each attachment has its own copy of a picture, and mail servers count all of them.
#[tokio::test]
async fn an_email_that_no_mail_server_takes_is_a_problem() {
    let mut w = World::new(false).await;
    w.written().await;
    let (status, v) = w.give("img/a.jpg", &jpeg(1_900_000)).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let (status, v) = w.put(with_picture(5)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let said = text(&v["problems"][0]["text"]);
    assert!(said.contains("12.") && said.contains("10 MB"), "{said}");
    let (status, v) = w.put(with_picture(3)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        std::io::Write::write_all(&mut zip, data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A picture that every program can read.
fn dot() -> Vec<u8> {
    let dot = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    STANDARD.decode(dot).unwrap()
}

/// The pictures in attachments are files of the email.
#[tokio::test]
async fn pictures_of_attachments_stay_with_another_email() {
    let mut w = World::new(false).await;
    w.written().await;
    for path in ["images/a.png", "x.png", "unused.png"] {
        assert_eq!(w.give(path, &dot()).await.0, StatusCode::CREATED);
    }
    let mut a = word("a");
    a["html"] = json!("<section><p>x</p><img src=\"images/a.png\"><img src=\"x.png\"></section>");
    let (status, v) = w.put(json!({"version": 1, "attachments": [a]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // The new email has a picture with the name of one of them.
    let page = "<p>Hi</p><img src=\"x.png\"><a href=\"https://a.example/\">Go</a>";
    let data = zip(&[("index.html", page.as_bytes()), ("x.png", PNG)]);
    let (status, v) = w.import("a.zip", &data, Some(&json!(2))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let paths = v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| text(&f["path"]));
    let paths: Vec<String> = paths.collect();
    assert_eq!(paths, ["attachments/x.png", "images/a.png", "x.png"]);
    let html = text(&v["attachments"][0]["html"]);
    let expected = ["src=\"images/a.png\"", "src=\"attachments/x.png\""];
    assert!(expected.iter().all(|src| html.contains(src)), "{html}");
}

#[tokio::test]
async fn the_editor_shows_the_pages_of_an_attachment() {
    let mut w = World::new(false).await;
    w.written().await;
    w.give("a.png", &dot()).await;
    let url = format!("{}/attachment/view", w.email());
    let mut a = word("Rules");
    let html = "<section>\n<p style=\"color: {{ company.colour }}\">Żó {{ first_name }}</p>\
                <img src=\"a.png\"><img src=\"{{ qrcode }}\"></section>";
    a["html"] = json!(html);
    let (status, v) = w.operator.post(&url, json!({"attachment": a})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["problems"], json!([]));
    assert_eq!(
        v["tells"],
        json!({"opened": true, "link": false, "code": true})
    );
    let shown = text(&v["html"]);
    // Placeholders stay, and everything says where it stands in the text.
    let at = |part: &str| html[..html.find(part).unwrap()].encode_utf16().count();
    assert!(
        shown.contains("Żó &#123;&#123; first_name &#125;&#125;"),
        "{shown}"
    );
    for part in ["<section", "<p", "<img src=\"a", "<img src=\"{"] {
        let place = format!("data-at=\"{}\"", at(part));
        assert!(shown.contains(&place), "{part} {place}: {shown}");
    }
    assert_eq!(shown.matches("src=\"data:image/png").count(), 2, "{shown}");
    // A picture that nobody has chosen yet can be selected, too.
    a["html"] = json!("<section><img alt=\"New picture\"></section>");
    let (_, v) = w.operator.post(&url, json!({"attachment": a})).await;
    let shown = text(&v["html"]);
    assert!(
        shown.contains("<img data-at=\"9\" src=\"data:image/svg+xml"),
        "{shown}"
    );
    // It is shown although something in it is wrong, unless nobody can read it.
    a["html"] = json!("<section><p>{{ nope }}</p></section>");
    let (_, v) = w.operator.post(&url, json!({"attachment": a})).await;
    assert!(text(&v["html"]).contains(" nope "), "{v}");
    let problem = &v["problems"][0];
    assert_eq!(
        (&problem["line"], &problem["attachment"]),
        (&json!(1), &a["id"])
    );

    // What people will see, without anything that tells about them.
    let url = format!("{}/attachment/preview", w.email());
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    a["html"] = json!(html);
    for kind in ["docx", "xlsx", "pptx", "pdf", "html", "svg"] {
        a["kind"] = json!(kind);
        let (status, v) = viewer.post(&url, json!({"attachment": a})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let shown = text(&v["html"]);
        assert!(shown.contains("Żó Anna"), "{shown}");
        assert!(!shown.contains("https://www.example.com"), "{shown}");
    }
    a["html"] = json!("{{ nope }}");
    let (status, v) = viewer.post(&url, json!({"attachment": a})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    a["kind"] = json!("ics");
    let (status, v) = viewer.post(&url, json!({"attachment": a})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}

#[tokio::test]
async fn everybody_can_look_at_a_sample_of_an_attachment() {
    let mut w = World::new(false).await;
    w.written().await;
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let url = format!("{}/sample", w.email());
    let mut a = word("Rules for {{ first_name }}");
    let html = "<p>Hi {{ first_name }} from {{ extra.office }}, {{ company.name }}</p>\
                <a href=\"{{ link }}\">Go</a>";
    a["html"] = json!(html);
    let body = json!({"attachment": a});
    let (status, data, headers) = viewer.post_for_file(&url, body).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&data));
    let named = headers["content-disposition"].to_str().unwrap();
    assert!(named.starts_with("attachment;"), "{named}");
    assert!(named.contains("Rules%20for%20Anna.docx"), "{named}");
    let document = part(&data, "word/document.xml");
    assert!(document.contains("Hi Anna from office, Acme"), "{document}");
    let link = part(&data, "word/_rels/document.xml.rels");
    assert!(link.contains("https://www.example.com/a1b2c3d4/"), "{link}");
    a["html"] = json!("{{ nope }}");
    let (status, v) = viewer.post(&url, json!({"attachment": a})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(text(&v["detail"]).contains("nope"), "{v}");
    let other = w.app.company("Other").await;
    let mut other = w.app.member(other, &["operator"]).await;
    let body = json!({"attachment": word("a")});
    assert_eq!(other.post(&url, body).await.0, StatusCode::NOT_FOUND);
}
