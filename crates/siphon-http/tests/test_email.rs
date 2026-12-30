//! An operator sends the email of a scenario to themselves.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::StatusCode;
use mail_parser::{HeaderForm, Message, MessageParser, MimeHeaders, PartType};
use serde_json::{Value, json};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::mailbox::{Answer, Arrived, Authority, Mailbox, Speaks};
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const HTML: &str = r#"<p>Hello {{ first_name }}, from {{ extra.office }}.</p>
<img src="{{ company.logo }}" alt="{{ company.name }}">
<p><a href="{{ link }}">Open the page</a></p>
<img src="images/desk.png" alt="Desk"><img src="images/desk.png" alt="Again">"#;

struct World {
    app: TestApp,
    mailbox: Mailbox,
    company: Uuid,
    engagement: Uuid,
    operator: Client,
    /// The addresses in the API.
    scenario: String,
    address: String,
    sender: Value,
}

fn sender(port: u16) -> Value {
    json!({
        "name": "Relay",
        "host": "localhost",
        "port": port,
        "encryption": "none",
        "username": "",
        "from_name": "Zespół IT",
        "from_address": "desk@acme-support.com",
        "per_minute": 30,
    })
}

impl World {
    async fn new() -> Self {
        let app = TestApp::with(|s| s.email.timeout = Duration::from_secs(2)).await;
        let mailbox = Mailbox::start(Speaks::Plain, &Authority::new("Acme")).await;
        let company = app.company("Acme & Sons").await;
        let engagement = app.engagement(company).await;
        let (agent, _) = app.agent("Agent 1").await;
        let address = app
            .address(engagement, agent, "portal.example.com", 8443)
            .await;
        let mut operator = app.member(company, &["operator"]).await;
        let (_, me) = operator.get("/api/v1/users/self").await;
        let name = "UPDATE users SET email = 'jan@tester.example', first_name = 'Jan <b>', \
                    last_name = 'Nowak' WHERE username = $1";
        let me = sqlx::query(name).bind(me["username"].as_str());
        me.execute(&app.ctx.db.pool).await.unwrap();

        let of_company = format!("/api/v1/companies/{company}");
        let s = app.example(&mut operator, company, "Remote work").await;
        let (status, sender) = operator
            .post(&format!("{of_company}/senders"), sender(mailbox.port))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{sender}");
        let address = format!("/api/v1/engagements/{engagement}/addresses/{address}");
        let body = json!({"test_scenario": s["id"]});
        assert_eq!(operator.patch(&address, body).await.0, StatusCode::OK);
        Self {
            app,
            mailbox,
            company,
            engagement,
            operator,
            scenario: format!("/api/v1/scenarios/{}", s["id"].as_str().unwrap()),
            address,
            sender: sender["id"].clone(),
        }
    }

    async fn write(&mut self, change: Value) {
        let url = format!("{}/email", self.scenario);
        let mut body = change;
        body["version"] = self.operator.get(&url).await.1["version"].clone();
        let (status, v) = self.operator.put(&url, body).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    async fn send(&mut self) -> (StatusCode, Value) {
        let url = format!("{}/test_email", self.address);
        let body = json!({"sender": self.sender});
        self.operator.post(&url, body).await
    }

    /// The only email that arrived.
    async fn sent(&mut self) -> Arrived {
        let (status, v) = self.send().await;
        assert_eq!(
            (status, &v["to"]),
            (StatusCode::OK, &json!("jan@tester.example")),
            "{v}"
        );
        let mut arrived = self.mailbox.arrived();
        assert_eq!(arrived.len(), 1);
        arrived.pop().unwrap()
    }

    /// Why nothing was sent.
    async fn refused(&mut self) -> String {
        let (status, v) = self.send().await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(self.mailbox.arrived().is_empty(), "{v}");
        v.to_string()
    }

    async fn sql(&self, change: &str) {
        let done = sqlx::query(change).execute(&self.app.ctx.db.pool).await;
        done.unwrap();
    }
}

fn read(arrived: &Arrived) -> Message<'_> {
    MessageParser::default()
        .parse(arrived.email.as_bytes())
        .unwrap()
}

/// The pictures of an email with their names in it.
fn pictures<'a>(email: &'a Message<'_>) -> Vec<(&'a str, &'a [u8])> {
    let parts = email.parts.iter().filter_map(|p| match &p.body {
        PartType::Binary(data) | PartType::InlineBinary(data) => {
            Some((p.content_id().unwrap(), data.as_ref()))
        }
        _ => None,
    });
    parts.collect()
}

#[tokio::test]
async fn a_test_email_arrives_whole() {
    let mut w = World::new().await;
    let upload = format!("{}/email/files?path=images/desk.png", w.scenario);
    let (status, v) = w.operator.upload(&upload, "file", "desk.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    w.write(json!({"subject": "{{ first_name }}, zażółć \u{1f600}", "html": HTML}))
        .await;

    let arrived = w.sent().await;
    assert_eq!(arrived.from, "desk@acme-support.com");
    assert_eq!(arrived.to, ["jan@tester.example"]);
    let email = read(&arrived);
    assert_eq!(email.subject(), Some("Jan <b>, zażółć \u{1f600}"));
    let from = email.from().unwrap().first().unwrap();
    assert_eq!(from.name(), Some("Zespół IT"));
    assert_eq!(from.address(), Some("desk@acme-support.com"));
    let to = email.to().unwrap().first().unwrap();
    assert_eq!(to.name(), Some("Jan <b> Nowak"));
    assert!(email.date().is_some());

    let (_, test) = w.operator.get(&format!("{}/test", w.address)).await;
    let link = test["link"].as_str().unwrap();
    let html = email.body_html(0).unwrap();
    assert!(html.contains("Hello Jan &lt;b&gt;, from office."), "{html}");
    assert!(html.contains(&format!("href=\"{link}\"")), "{html}");
    let text = email.body_text(0).unwrap();
    assert!(text.contains("Hello Jan <b>, from office."), "{text}");
    assert!(text.contains(link), "{text}");
    for part in [&html, &text] {
        assert!(!part.contains("{{") && !part.contains("data:"), "{part}");
    }

    // The desk is inside once, and shown twice.
    let pictures = pictures(&email);
    let (name, _) = pictures.iter().find(|(_, data)| *data == PNG).unwrap();
    assert_eq!(pictures.iter().filter(|(_, data)| *data == PNG).count(), 1);
    assert_eq!(
        html.matches(&format!("src=\"cid:{name}\"")).count(),
        2,
        "{html}"
    );
    for (name, _) in &pictures {
        assert!(html.contains(&format!("cid:{name}")), "{name} is not shown");
    }
    assert_eq!(html.matches("cid:").count(), 3, "{html}");
}

#[tokio::test]
async fn attachments_are_made_for_whoever_gets_them() {
    let mut w = World::new().await;
    let (rules, visit, own) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let path = format!("attachments/{own}.svg");
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>{{ extra.desk }}</text>\
               <a href=\"{{ link }}\"><text>Go</text></a></svg>";
    let upload = format!("{}/email/files?path={path}", w.scenario);
    let (status, v) = w
        .operator
        .upload(&upload, "file", "a", svg.as_bytes())
        .await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    w.write(json!({"attachments": [
        {"id": rules, "kind": "html", "name": "Żaneta {{ first_name }}", "title": "Rules",
         "text": "For {{ last_name }}", "button": "Open", "qrcode": true},
        {"id": visit, "kind": "ics", "name": "invite", "title": "Audit", "text": "",
         "days": 1, "time": "10:00", "minutes": 30},
        {"id": own, "kind": "own", "name": "Plan", "file": path},
    ]}))
    .await;

    let arrived = w.sent().await;
    let email = read(&arrived);
    let whole = email.content_type().unwrap();
    assert_eq!(whole.subtype(), Some("mixed"));
    // What people read is as before.
    assert!(email.body_html(0).unwrap().contains("Hello"));
    assert!(email.body_text(0).unwrap().contains("Hello"));
    let files: Vec<(&str, &str, String)> = email
        .attachments()
        .filter_map(|p| {
            let kind = p.content_type()?.subtype()?;
            let name = p.attachment_name()?;
            let is_inside = p.content_id().is_some();
            let text = String::from_utf8_lossy(p.contents()).into_owned();
            (!is_inside).then_some((name, kind, text))
        })
        .collect();
    let names: Vec<_> = files.iter().map(|(name, kind, _)| (*name, *kind)).collect();
    assert_eq!(
        names,
        [
            ("Żaneta Jan _b_.html", "html"),
            ("invite.ics", "calendar"),
            ("Plan.svg", "svg+xml")
        ]
    );
    let (_, test) = w.operator.get(&format!("{}/test", w.address)).await;
    let link = test["link"].as_str().unwrap();
    let base = &link[..link.rfind('/').unwrap()];
    let (html, ics, svg) = (&files[0].2, &files[1].2, &files[2].2);
    assert!(html.contains("For Nowak"), "{html}");
    for end in ["html", "png"] {
        let address = format!("{base}/{rules}.{end}");
        assert!(html.contains(&address), "{address}: {html}");
    }
    let unfolded = ics.replace("\r\n ", "");
    assert!(unfolded.contains(&format!("{base}/{visit}.html")), "{ics}");
    // Ten in the morning where the engagement is, by whoever sends it.
    let begins = ["T080000Z", "T090000Z"].map(|time| ics.contains(time));
    assert!(begins.contains(&true), "{ics}");
    assert!(unfolded.contains("mailto:desk@acme-support.com"), "{ics}");
    assert!(svg.contains("<text>desk</text>"), "{svg}");
    assert!(svg.contains(&format!("{base}/{own}.html")), "{svg}");
    assert!(svg.contains(&format!("{base}/{own}.png")), "{svg}");
}

#[tokio::test]
async fn the_logo_of_the_company_is_inside() {
    let mut w = World::new().await;
    let logo = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
        .unwrap();
    let url = format!("/api/v1/companies/{}/logo", w.company);
    let (status, v) = w.app.admin().await.put_file(&url, "logo.png", &logo).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let html = "<img src=\"{{ company.logo }}\"><a href=\"{{ link }}\">Open</a>";
    w.write(json!({"html": html})).await;
    let arrived = w.sent().await;
    let email = read(&arrived);
    let html = email.body_html(0).unwrap();
    let pictures = pictures(&email);
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].1, logo);
    // Some programs show it.
    let names: Vec<&str> = email
        .parts
        .iter()
        .filter_map(|p| p.attachment_name())
        .collect();
    assert_eq!(names, ["logo.png"]);
    assert!(
        html.contains(&format!("src=\"cid:{}\"", pictures[0].0)),
        "{html}"
    );
}

#[tokio::test]
async fn an_email_says_to_whom_it_belongs_and_not_what_sent_it() {
    let mut w = World::new().await;
    let arrived = w.sent().await;
    let (head, _) = arrived.email.split_once("\r\n\r\n").unwrap();
    let (_, e) = w
        .operator
        .get(&format!("/api/v1/engagements/{}", w.engagement))
        .await;
    let value = e["mark"]["value"].as_str().unwrap();
    assert_eq!(
        (&e["mark"]["name"], value.len()),
        (&json!("X-Engagement"), 32)
    );
    let mark = format!("X-Engagement: {value}");
    assert!(head.lines().any(|l| l == mark), "{head}");
    let id = head.lines().find(|l| l.starts_with("Message-ID:")).unwrap();
    assert!(id.ends_with("@acme-support.com>"), "{id}");

    let mut names: Vec<&str> = head
        .lines()
        .filter(|l| !l.starts_with([' ', '\t']))
        .map(|l| l.split(':').next().unwrap())
        .collect();
    names.sort_unstable();
    let expected = [
        "Content-Type",
        "Date",
        "From",
        "MIME-Version",
        "Message-ID",
        "Subject",
        "To",
        "X-Engagement",
    ];
    assert_eq!(names, expected);
    let all = arrived.email.to_lowercase();
    for word in ["siphon", "lettre", "localhost"] {
        assert!(!all.contains(word), "{word} is in {all}");
    }
}

#[tokio::test]
async fn operators_choose_the_headers() {
    let mut w = World::new().await;
    let sender = format!("/api/v1/senders/{}", w.sender.as_str().unwrap());
    let mark = format!("/api/v1/engagements/{}/mark", w.engagement);
    let headers = json!({"headers": [
        {"name": "Reply-To", "value": "Zespół IT <help@acme-support.com>, it@acme-support.com"},
        {"name": "X-Mailer", "value": "Microsoft Outlook 16.0"},
        {"name": "Organization", "value": "Zażółć Sp. z o.o."},
        {"name": "x-phish-test", "value": "from the sender"},
        {"name": "List-Unsubscribe", "value": "<mailto:off@acme-support.com>, <https://acme-support.com/off>"},
    ]});
    let (status, v) = w.operator.patch(&sender, headers).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let body = json!({"mark": {"name": "X-Phish-Test", "value": "acme 2026"}});
    let (status, v) = w.operator.put(&mark, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    let arrived = w.sent().await;
    let (head, _) = arrived.email.split_once("\r\n\r\n").unwrap();
    // The one of the engagement is what the client knows.
    let marks = head
        .lines()
        .filter(|l| l.to_lowercase().starts_with("x-phish-test"));
    assert_eq!(marks.collect::<Vec<_>>(), ["X-Phish-Test: acme 2026"]);
    assert!(!head.contains("X-Engagement"), "{head}");
    assert!(
        head.lines()
            .any(|l| l == "X-Mailer: Microsoft Outlook 16.0"),
        "{head}"
    );
    assert!(head.is_ascii(), "{head}");
    let email = read(&arrived);
    let answers = email.reply_to().unwrap();
    let answers: Vec<_> = answers
        .iter()
        .map(|a| (a.name(), a.address().unwrap()))
        .collect();
    assert_eq!(
        answers,
        [
            (Some("Zespół IT"), "help@acme-support.com"),
            (None, "it@acme-support.com")
        ]
    );
    let organization = email.header_as("Organization", HeaderForm::Text);
    assert_eq!(organization[0].as_text(), Some("Zażółć Sp. z o.o."));
    let unfolded = head.replace("\r\n ", " ");
    let off = "List-Unsubscribe: <mailto:off@acme-support.com>, <https://acme-support.com/off>";
    assert!(unfolded.lines().any(|l| l == off), "{head}");

    // And both can go.
    let (status, v) = w.operator.put(&mark, json!({"mark": null})).await;
    assert_eq!((status, &v["mark"]), (StatusCode::OK, &Value::Null), "{v}");
    let (status, v) = w.operator.patch(&sender, json!({"headers": []})).await;
    assert_eq!((status, &v["headers"]), (StatusCode::OK, &json!([])), "{v}");
    assert_eq!(w.send().await.0, StatusCode::OK);
    let arrived = w.mailbox.arrived().pop().unwrap();
    let head = arrived
        .email
        .split_once("\r\n\r\n")
        .unwrap()
        .0
        .to_lowercase();
    for gone in ["x-", "reply-to", "organization", "list-"] {
        assert!(!head.lines().any(|l| l.starts_with(gone)), "{gone}: {head}");
    }
}

#[tokio::test]
async fn a_test_email_goes_only_to_the_own_account() {
    let mut w = World::new().await;
    let url = format!("{}/test_email", w.address);
    let body = json!({"sender": w.sender, "to": "someone@acme.com", "email": "someone@acme.com"});
    let (status, v) = w.operator.post(&url, body).await;
    assert_eq!(
        (status, &v["to"]),
        (StatusCode::OK, &json!("jan@tester.example")),
        "{v}"
    );
    let arrived = w.mailbox.arrived();
    assert_eq!(arrived.len(), 1);
    assert_eq!(arrived[0].to, ["jan@tester.example"]);

    // It is known who sent what to whom, because everybody can change their own address.
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    let entries = log["results"].as_array().unwrap().iter();
    let sent: Vec<&Value> = entries
        .filter(|e| e["type"] == "address.test_email")
        .collect();
    assert_eq!(sent.len(), 1, "{log}");
    let details = sent[0].to_string();
    assert!(details.contains("jan@tester.example"), "{details}");
    assert!(details.contains("Remote work"), "{details}");

    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    let beta = w.app.company("Beta").await;
    let mut stranger = w.app.member(beta, &["operator"]).await;
    let body = json!({"sender": w.sender});
    let (status, v) = viewer.post(&url, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    let (status, v) = stranger.post(&url, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");

    // Nor through the mail server of another company.
    let theirs = format!("/api/v1/companies/{beta}/senders");
    let (_, theirs) = stranger.post(&theirs, sender(w.mailbox.port)).await;
    for wrong in [
        &theirs["id"],
        &json!(Uuid::new_v4()),
        &json!("x"),
        &Value::Null,
    ] {
        let (status, v) = w.operator.post(&url, json!({"sender": wrong})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["sender"].is_array(), "{v}");
    }
    assert_eq!(w.mailbox.arrived().len(), 1);
}

#[tokio::test]
async fn a_test_email_follows_the_engagement() {
    let mut w = World::new().await;
    for (change, word) in [
        ("stopped_at = now()", "stopped"),
        ("stopped_at = NULL, ends_on = NULL", "complete"),
        (
            "starts_on = current_date - 9, ends_on = current_date - 3",
            "over",
        ),
    ] {
        w.sql(&format!("UPDATE engagements SET {change}")).await;
        let said = w.refused().await;
        assert!(said.contains(word), "{said}");
    }
    w.sql("UPDATE engagements SET starts_on = current_date + 3, ends_on = current_date + 9")
        .await;
    w.sent().await;
}

#[tokio::test]
async fn it_says_what_is_missing() {
    let mut w = World::new().await;
    let mut refused = async |change: &str, word: &str| {
        w.sql(change).await;
        let said = w.refused().await;
        assert!(said.contains(word), "{change}: {said}");
    };
    refused(
        "UPDATE scenario_emails SET html = '<p>No link</p>'",
        "problem",
    )
    .await;
    refused("DELETE FROM email_files", "problem").await;
    refused("DELETE FROM scenario_emails", "has no email").await;
    refused(
        "UPDATE web_addresses SET test_scenario_id = NULL",
        "scenario",
    )
    .await;
    refused(
        "UPDATE users SET email = NULL",
        "Your account has no email address",
    )
    .await;
}

#[tokio::test]
async fn a_refusal_of_the_mail_server_is_shown() {
    let mut w = World::new().await;
    w.mailbox.answer("RCPT", Answer::Say("550 Unknown here"));
    let said = w.refused().await;
    assert!(said.contains("550 Unknown here"), "{said}");
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    assert!(!log.to_string().contains("address.test_email"), "{log}");

    w.mailbox.recover();
    w.mailbox.answer(".", Answer::BreakOff);
    let (status, v) = w.send().await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v.to_string().contains("Look into your mailbox"), "{v}");
    // It may have arrived, so it is in the log.
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    let entries = log.to_string();
    assert_eq!(entries.matches("address.test_email").count(), 1, "{log}");
}

#[tokio::test]
async fn nobody_sends_test_emails_all_day() {
    let mut w = World::new().await;
    for n in 0..20 {
        let (status, v) = w.send().await;
        assert_eq!(status, StatusCode::OK, "{n}: {v}");
    }
    let (status, v) = w.send().await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{v}");
    assert_eq!(w.mailbox.arrived().len(), 20);
}
