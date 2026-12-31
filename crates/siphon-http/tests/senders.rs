//! Mail servers from which campaigns are sent.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http::StatusCode;
use lettre::Address;
use serde_json::{Value, json};
use siphon_core::senders::{self, SendError, Sender};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::mailbox::{Answer, Authority, Mailbox, PASSWORD, Speaks, USERNAME};
use common::*;

struct World {
    app: TestApp,
    company: Uuid,
    operator: Client,
}

impl World {
    async fn new() -> Self {
        // Long enough for a busy computer, short enough to wait for.
        let app = TestApp::with(|s| s.email.timeout = Duration::from_secs(2)).await;
        let company = app.company("Acme").await;
        let operator = app.member(company, &["operator"]).await;
        Self {
            app,
            company,
            operator,
        }
    }

    fn all(&self) -> String {
        format!("/api/v1/companies/{}/senders", self.company)
    }

    /// A sender that is stored, and its address in the API.
    async fn sender(&mut self, change: Value) -> (String, Value) {
        let mut body = sender("mail.acme.com", 587);
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let url = self.all();
        let (status, v) = self.operator.post(&url, body).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        (format!("/api/v1/senders/{}", v["id"].as_str().unwrap()), v)
    }

    async fn loaded(&mut self, change: Value) -> Sender {
        let (_, v) = self.sender(change).await;
        let id = v["id"].as_str().unwrap().parse().unwrap();
        senders::by_id(&self.app.ctx, id).await.unwrap()
    }

    /// What “Check the sign-in” says.
    async fn check(&mut self, url: &str) -> (bool, String) {
        let (status, v) = self.operator.post(&format!("{url}/check"), json!({})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        let message = v["message"].as_str().unwrap().to_string();
        (v["ok"].as_bool().unwrap(), message)
    }

    async fn refused(&mut self, change: Value) -> Value {
        let mut body = sender("mail.acme.com", 587);
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        let url = self.all();
        let (status, v) = self.operator.post(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        v
    }
}

fn sender(host: &str, port: u16) -> Value {
    json!({
        "name": "Client's relay",
        "host": host,
        "port": port,
        "encryption": "starttls",
        "username": USERNAME,
        "password": PASSWORD,
        "from_name": "Service desk",
        "from_address": "desk@acme-support.com",
        "per_minute": 30,
    })
}

/// The settings for a mail server of this test.
fn at(mailbox: &Mailbox, encryption: &str, authority: Option<&Authority>) -> Value {
    json!({
        "host": "localhost",
        "port": mailbox.port,
        "encryption": encryption,
        "authority_file": authority.map(|a| STANDARD.encode(&a.pem)),
    })
}

fn address(text: &str) -> Address {
    text.parse().unwrap()
}

#[tokio::test]
async fn a_password_goes_in_and_never_comes_out() {
    let mut w = World::new().await;
    let (url, made) = w.sender(json!({})).await;
    assert_eq!(made["name"], "Client's relay");
    assert_eq!(made["username"], USERNAME);
    assert_eq!(made["has_password"], true);
    assert_eq!(made["authority"], Value::Null);
    let change = json!({"name": "Relay", "per_minute": 60});
    let (status, now) = w.operator.patch(&url, change).await;
    assert_eq!(
        (status, &now["has_password"]),
        (StatusCode::OK, &json!(true))
    );
    assert_eq!(now["per_minute"], 60);
    let id = made["id"].as_str().unwrap().parse().unwrap();
    let stored = senders::by_id(&w.app.ctx, id).await.unwrap();
    assert!(!format!("{stored:?}").contains(PASSWORD.trim()));

    let mut texts = vec![made.to_string(), now.to_string()];
    for path in [url.clone(), w.all()] {
        texts.push(w.operator.get(&path).await.1.to_string());
    }
    let mut admin = w.app.admin().await;
    let log = admin.get("/api/v1/utils/auditlog").await.1.to_string();
    assert!(log.contains("sender.updated"), "{log}");
    texts.push(log);
    texts.push(
        sqlx::query_scalar("SELECT string_agg(row_to_json(s)::text, '') FROM senders s")
            .fetch_one(&w.app.ctx.db.pool)
            .await
            .unwrap(),
    );
    for text in texts {
        assert!(!text.contains(PASSWORD.trim()), "{text}");
    }

    let gone = json!({"username": ""});
    let (_, now) = w.operator.patch(&url, gone).await;
    assert_eq!(now["has_password"], false);
    let (status, _) = w.operator.delete(&url).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.operator.get(&w.all()).await.1, json!([]));
}

#[tokio::test]
async fn a_stored_password_does_not_go_to_another_server() {
    let mut w = World::new().await;
    let (url, now) = w.sender(json!({})).await;
    let authority = |name: &str| {
        let file = STANDARD.encode(Authority::new(name).pem);
        json!({"authority_file": file})
    };
    for change in [
        json!({"host": "mail.elsewhere.com"}),
        json!({"encryption": "none"}),
        // Another program on the same machine.
        json!({"port": 2525}),
        // With an authority of their own, somebody between the two can say that they are the
        // server.
        authority("Acme Root"),
        authority("Somebody else"),
    ] {
        let (status, v) = w.operator.patch(&url, change.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change}");
        assert!(v["password"][0].as_str().unwrap().contains("again"), "{v}");
        let mut with = change;
        with["password"] = json!("Another one");
        let (status, v) = w.operator.patch(&url, with).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    // Without an authority the well-known ones count, and nothing is easier than before.
    for change in [
        json!({"authority_file": null}),
        json!({"encryption": now["encryption"], "host": "mail.elsewhere.com", "port": 2525}),
    ] {
        let (status, v) = w.operator.patch(&url, change).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
}

#[tokio::test]
async fn members_look_and_only_operators_change() {
    let mut w = World::new().await;
    let (url, _) = w.sender(json!({})).await;
    let all = w.all();
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    assert_eq!(viewer.get(&all).await.1.as_array().unwrap().len(), 1);
    assert_eq!(viewer.get(&url).await.0, StatusCode::OK);
    let forbidden = StatusCode::FORBIDDEN;
    let new = sender("mail.acme.com", 587);
    assert_eq!(viewer.post(&all, new).await.0, forbidden);
    assert_eq!(viewer.patch(&url, json!({})).await.0, forbidden);
    assert_eq!(
        viewer.post(&format!("{url}/check"), json!({})).await.0,
        forbidden
    );
    assert_eq!(viewer.delete(&url).await.0, forbidden);
    let other = w.app.company("Other").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    assert_eq!(stranger.get(&url).await.0, StatusCode::NOT_FOUND);
    assert_eq!(stranger.delete(&url).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn wrong_settings_are_named() {
    let mut w = World::new().await;
    let long = "x".repeat(300);
    for (field, value) in [
        ("name", json!("")),
        ("host", json!("https://mail.acme.com")),
        ("host", json!("")),
        ("host", json!("300.1.1.1")),
        ("port", json!(0)),
        ("port", json!(70000)),
        ("port", json!(null)),
        ("encryption", json!("ssl")),
        ("username", json!(long)),
        ("password", json!(null)),
        ("password", json!("a\nb")),
        ("from_name", json!("a\r\nBcc: x@acme.com")),
        ("from_address", json!("desk")),
        ("from_address", json!("")),
        ("per_minute", json!(0)),
        ("per_minute", json!(null)),
        ("authority_file", json!("***")),
        ("authority_file", json!(STANDARD.encode("nothing"))),
    ] {
        let v = w.refused(json!({field: value})).await;
        assert!(v[field][0].is_string(), "{field} {value}: {v}");
    }
    // An address in the local network is fine.
    for host in ["10.0.0.5", "::1", "relay"] {
        assert_eq!(w.sender(json!({"host": host})).await.1["host"], host);
    }
}

#[tokio::test]
async fn an_authority_is_checked_before_it_is_stored() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let (server, key) = authority.issue("mail.acme.com");
    let file = |bytes: &[u8]| json!({"authority_file": STANDARD.encode(bytes)});

    let der = STANDARD
        .decode(
            authority
                .pem
                .lines()
                .filter(|l| !l.starts_with('-'))
                .collect::<String>(),
        )
        .unwrap();
    for bytes in [authority.pem.as_bytes(), &der] {
        let (_, v) = w.sender(file(bytes)).await;
        assert_eq!(v["authority"]["name"], "Acme Root");
        assert!(v["authority"]["until"].is_string());
    }
    let v = w.refused(file(server.pem().as_bytes())).await;
    let said = v["authority_file"][0].as_str().unwrap();
    assert!(said.contains("not of an authority"), "{said}");
    w.refused(file(key.serialize_pem().as_bytes())).await;

    // A key that is in the file, too, is not kept.
    let both = format!("{}{}", key.serialize_pem(), authority.pem);
    let (url, v) = w.sender(file(both.as_bytes())).await;
    assert_eq!(v["authority"]["name"], "Acme Root");
    let stored: String = sqlx::query_scalar("SELECT string_agg(authority, '') FROM senders")
        .fetch_one(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert!(!stored.contains("PRIVATE"));
    let (_, v) = w
        .operator
        .patch(&url, json!({"authority_file": null}))
        .await;
    assert_eq!(v["authority"], Value::Null);
}

#[tokio::test]
async fn both_ways_of_encryption_reach_the_server() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    for (speaks, encryption) in [(Speaks::StartTls, "starttls"), (Speaks::Tls, "tls")] {
        let mailbox = Mailbox::start(speaks, &authority).await;
        let (url, _) = w.sender(at(&mailbox, encryption, Some(&authority))).await;
        let (ok, said) = w.check(&url).await;
        assert!(ok, "{encryption}: {said}");

        let sender = w.loaded(at(&mailbox, encryption, Some(&authority))).await;
        let mut connection = senders::connect(&w.app.ctx, &sender).await.unwrap();
        let (from, to) = (address("desk@acme-support.com"), address("anna@acme.com"));
        let email = b"Subject: Hi\r\n\r\n.Hello\r\n";
        connection.send(&from, &to, email).await.unwrap();
        connection.close().await;
        let arrived = mailbox.arrived();
        assert_eq!(arrived.len(), 1);
        assert!(arrived[0].encrypted);
        assert_eq!(arrived[0].username, USERNAME);
        assert_eq!(arrived[0].from, "desk@acme-support.com");
        assert_eq!(arrived[0].to, ["anna@acme.com"]);
        assert_eq!(arrived[0].email.as_bytes(), email);
        // Not the name of this machine.
        assert_eq!(arrived[0].hello, "acme-support.com");
    }
}

#[tokio::test]
async fn a_certificate_must_be_known_and_for_this_server() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let mailbox = Mailbox::start(Speaks::StartTls, &authority).await;
    let (url, _) = w.sender(at(&mailbox, "starttls", None)).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains("authority"), "{said}");
    let signs_in = |m: &Mailbox| m.heard().iter().any(|l| l.starts_with("AUTH"));
    assert!(!signs_in(&mailbox));
    let file = STANDARD.encode(&authority.pem);
    let (status, v) = w
        .operator
        .patch(&url, json!({"authority_file": file, "password": PASSWORD}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(w.check(&url).await.0);

    let other = Mailbox::named("mail.elsewhere.com", Speaks::Tls, &authority).await;
    let (url, _) = w.sender(at(&other, "tls", Some(&authority))).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains("not for localhost"), "{said}");
    assert!(!signs_in(&other));
}

#[tokio::test]
async fn nothing_goes_unencrypted_unless_somebody_chose_it() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let mailbox = Mailbox::start(Speaks::Plain, &authority).await;
    let (url, _) = w.sender(at(&mailbox, "starttls", Some(&authority))).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains("encryption"), "{said}");
    assert!(!mailbox.heard().iter().any(|l| l.starts_with("AUTH")));
    let (url, _) = w.sender(at(&mailbox, "none", None)).await;
    let (ok, said) = w.check(&url).await;
    assert!(ok, "{said}");
}

#[tokio::test]
async fn the_check_says_what_is_wrong() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let mailbox = Mailbox::start(Speaks::Plain, &authority).await;
    let mut wrong = at(&mailbox, "none", None);
    wrong["password"] = json!("Wrong");
    let (url, _) = w.sender(wrong).await;
    let (ok, said) = w.check(&url).await;
    assert!(
        !ok && said.contains("535 5.7.8 Wrong username or password"),
        "{said}"
    );

    let nobody = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (url, _) = w.sender(json!({"host": "localhost", "port": nobody})).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains(&format!("port {nobody}")), "{said}");
    assert!(!said.contains("os error"), "{said}");

    let (url, _) = w.sender(json!({"host": "mail.invalid"})).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains("mail.invalid"), "{said}");

    mailbox.answer("connect", Answer::Wait);
    let (url, _) = w.sender(at(&mailbox, "none", None)).await;
    let (ok, said) = w.check(&url).await;
    assert!(!ok && said.contains("did not answer"), "{said}");
}

/// How an attempt to send to one person ends, as (kind, message).
async fn attempt(w: &World, sender: &Sender, to: &str) -> (&'static str, String) {
    let mut connection = match senders::connect(&w.app.ctx, sender).await {
        Ok(c) => c,
        Err(e) => return kind(e),
    };
    let from = address("desk@acme-support.com");
    match connection
        .send(&from, &address(to), b"Subject: Hi\r\n\r\nHello\r\n")
        .await
    {
        Ok(()) => ("sent", String::new()),
        Err(e) => kind(e),
    }
}

fn kind(e: SendError) -> (&'static str, String) {
    match e {
        SendError::Address(s) => ("address", s),
        SendError::Later(s) => ("later", s),
        SendError::Server(s) => ("server", s),
        SendError::Unreachable(s) => ("unreachable", s),
        SendError::Unclear(s) => ("unclear", s),
    }
}

#[tokio::test]
async fn every_refusal_says_who_it_concerns() {
    use Answer::*;
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let mailbox = Mailbox::start(Speaks::Plain, &authority).await;
    let sender = w.loaded(at(&mailbox, "none", None)).await;
    for (said, answer, expected) in [
        ("connect", Say("421 4.3.2 Too busy"), "later"),
        ("connect", Say("554 5.7.1 Go away"), "server"),
        ("connect", BreakOff, "unreachable"),
        ("AUTH", Say("454 4.7.0 Try later"), "later"),
        ("AUTH", Say("535 5.7.8 No"), "server"),
        ("MAIL", Say("451 4.7.1 Slow down"), "later"),
        ("MAIL", Say("421 4.7.0 Too many"), "unreachable"),
        ("MAIL", Say("553 5.7.1 Not your address"), "server"),
        ("RCPT", Say("450 4.2.1 Greylisted"), "later"),
        ("RCPT", Say("550 5.1.1 No such user"), "address"),
        ("RCPT", BreakOff, "unreachable"),
        ("RCPT", Wait, "unreachable"),
        ("DATA", Say("452 4.3.1 Full"), "later"),
        (".", Say("451 4.7.1 Come back"), "later"),
        (".", Say("554 5.7.1 Looks like spam"), "address"),
        (".", BreakOff, "unclear"),
    ] {
        mailbox.recover();
        mailbox.answer(said, answer.clone());
        let (kind, message) = attempt(&w, &sender, "anna@acme.com").await;
        assert_eq!(kind, expected, "{said}: {message}");
        if let Say(text) = answer {
            assert!(message.contains(text), "{said}: {message}");
        }
    }
    mailbox.recover();
    assert_eq!(attempt(&w, &sender, "anna@acme.com").await.0, "sent");
}

#[tokio::test]
async fn a_refused_address_does_not_stop_the_next_one() {
    let mut w = World::new().await;
    let authority = Authority::new("Acme Root");
    let mailbox = Mailbox::start(Speaks::Plain, &authority).await;
    let sender = w.loaded(at(&mailbox, "none", None)).await;
    mailbox.answer(
        "RCPT TO:<gone@acme.com>",
        Answer::Say("550 5.1.1 No such user"),
    );
    let mut connection = senders::connect(&w.app.ctx, &sender).await.unwrap();
    let from = address("desk@acme-support.com");
    let gone = connection
        .send(&from, &address("gone@acme.com"), b"One\r\n")
        .await;
    assert!(matches!(gone, Err(SendError::Address(_))));
    let jan = connection
        .send(&from, &address("jan@acme.com"), b"Two\r\n")
        .await;
    assert!(jan.is_ok());
    let arrived = mailbox.arrived();
    assert_eq!(arrived.len(), 1);
    assert_eq!(
        (&arrived[0].to[..], &arrived[0].email[..]),
        (&["jan@acme.com".to_string()][..], "Two\r\n")
    );
}

#[tokio::test]
async fn a_sender_has_headers_of_its_own() {
    let mut w = World::new().await;
    let header = |name: &str, value: &str| json!({"name": name, "value": value});
    let (url, made) = w.sender(json!({})).await;
    assert_eq!(made["headers"], json!([]));
    let typed = json!({"headers": [header(" X-Mailer: ", " Outlook  16 "), header("Reply-To", "a@acme.com")]});
    let (status, now) = w.operator.patch(&url, typed).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    let kept = json!([
        header("X-Mailer", "Outlook 16"),
        header("Reply-To", "a@acme.com")
    ]);
    assert_eq!(now["headers"], kept);
    let (_, now) = w.operator.patch(&url, json!({"name": "Relay 2"})).await;
    assert_eq!(now["headers"], kept);

    for (headers, part) in [
        (json!([header("", "a")]), "name"),
        (json!([header("X-Mailer", " ")]), "“X-Mailer”"),
        (json!([header("X:Mailer", "a")]), "“X:Mailer”"),
        (json!([header("From", "a@acme.com")]), "“From”"),
        (json!([header("TO", "a@acme.com")]), "“TO”"),
        (json!([header("bcc", "a@acme.com")]), "“bcc”"),
        (
            json!([header("Message-ID", "<1@acme.com>")]),
            "“Message-ID”",
        ),
        (
            json!([header("Content-Type", "text/plain")]),
            "“Content-Type”",
        ),
        (json!([header("DKIM-Signature", "v=1")]), "“DKIM-Signature”"),
        (json!([header("X-A", "a\nBcc: b@acme.com")]), "one line"),
        (json!([header("X-A", "{{ first_name }}")]), "everybody"),
        (json!([header("X-A", &"a".repeat(501))]), "500"),
        (json!([header("Reply-To", "the desk")]), "address"),
        (
            json!([header("Sender", "a@acme.com, b@acme.com")]),
            "address",
        ),
        (json!([header("X-A", "1"), header("x-a", "2")]), "twice"),
        (
            json!(
                (0..31)
                    .map(|n| header(&format!("X-{n}"), "a"))
                    .collect::<Vec<_>>()
            ),
            "30",
        ),
        (json!({"X-A": "1"}), "list"),
    ] {
        let v = w.refused(json!({"headers": headers})).await;
        let said = v["headers"][0].as_str().unwrap_or_default();
        assert!(said.contains(part), "{headers}: {v}");
    }

    let mut admin = w.app.admin().await;
    let (_, log) = admin
        .get("/api/v1/utils/auditlog?type=sender.updated")
        .await;
    let first = log["results"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string();
    assert!(first.contains("X-Mailer: Outlook 16"), "{first}");
}
