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
