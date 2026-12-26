//! Reported emails from files: SIPHON's own ones are recognised however they were changed on the
//! way, and what was entered by hand stays.

use std::io::{Cursor, Write};

use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use http::StatusCode;
use mail_parser::MessageParser;
use serde_json::{Value, json};
use siphon_core::campaigns::participants::{self, Participant};
use siphon_core::sending;
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

mod common;
use common::mailbox::Arrived;
use common::ready::{World, text};
use common::scripted::eventually;
use common::sent::Sent;
use common::{Client, TestApp};

// ---- what mail programs make of an email ----

/// An email as it arrived, and what is in it.
struct Mail {
    whole: String,
    text: String,
    html: String,
    link: String,
}

impl Mail {
    fn of(arrived: &Arrived, token: &Token) -> Self {
        let whole = arrived.email.clone();
        let parsed = MessageParser::default().parse(&whole).unwrap();
        let html = parsed.body_html(0).unwrap().into_owned();
        let begin = html.find(&format!("/{token}/")).expect("no link");
        let start = html[..begin].rfind("https://").unwrap();
        let end = begin + html[begin..].find('"').unwrap();
        Self {
            text: parsed.body_text(0).unwrap().into_owned(),
            link: html[start..end].into(),
            html,
            whole,
        }
    }

    /// The HTML with another link in place of its own.
    fn with_link(&self, link: &str) -> String {
        self.html.replace(&self.link, link)
    }
}

const FROM: &str = "Ewa Nowak <Ewa.Nowak@acme.com>";

/// An email from Ewa to the mailbox of the client.
fn report(at: DateTime<Utc>, kind: &str, encoding: &str, body: &str) -> Vec<u8> {
    let later = (at + TimeDelta::hours(5)).to_rfc2822();
    let at = at.to_rfc2822();
    // The clock of her computer is wrong. That of the server is right.
    format!(
        "Received: from mail.acme.com (10.0.0.7) by mx.acme.com with ESMTPS id 4711; {at}\r\n\
         From: {FROM}\r\nTo: phishing@acme.com\r\nSubject: Fwd: suspicious\r\nDate: {later}\r\n\
         MIME-Version: 1.0\r\nContent-Type: {kind}\r\nContent-Transfer-Encoding: {encoding}\r\n\
         \r\n{body}\r\n"
    )
    .into_bytes()
}

fn base64(data: &[u8]) -> String {
    let text = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, data);
    let lines: Vec<&str> = text
        .as_bytes()
        .chunks(76)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    lines.join("\r\n")
}

/// Everything encoded that can be, in lines of 70 characters.
fn quoted(text: &str) -> String {
    let mut done = String::new();
    let mut length = 0;
    for byte in text.bytes() {
        let next = match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b' ' => char::from(byte).to_string(),
            _ => format!("={byte:02X}"),
        };
        if length + next.len() > 70 {
            done.push_str("=\r\n");
            length = 0;
        }
        length += next.len();
        done.push_str(&next);
    }
    done
}

/// With each of these emails attached.
fn attached(at: DateTime<Utc>, all: &[(&str, &str, &str)]) -> Vec<u8> {
    let mut body = String::from("--b1\r\nContent-Type: text/plain\r\n\r\nIs this real?\r\n");
    for (kind, encoding, content) in all {
        body.push_str(&format!(
            "--b1\r\nContent-Type: {kind}\r\nContent-Transfer-Encoding: {encoding}\r\n\
             Content-Disposition: attachment; filename=\"mail.eml\"\r\n\r\n{content}\r\n"
        ));
    }
    body.push_str("--b1--");
    report(at, "multipart/mixed; boundary=\"b1\"", "8bit", &body)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A time as Outlook keeps it among the properties of an email.
fn properties(at: DateTime<Utc>) -> Vec<u8> {
    let mut all = vec![0; 32];
    all.extend(0x0E06_0040u32.to_le_bytes());
    all.extend(6u32.to_le_bytes());
    let since_1601 = (at.timestamp() + 11_644_473_600) * 10_000_000;
    all.extend(since_1601.to_le_bytes());
    all
}

/// An email as Outlook saves it.
fn outlook(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (path, data) in streams {
        let path = std::path::Path::new("/").join(path);
        file.create_storage_all(path.parent().unwrap()).unwrap();
        file.create_stream(path).unwrap().write_all(data).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

fn zipped(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

// ---- asking ----

async fn look(client: &mut Client, campaign: &str, files: &[(&str, &[u8])]) -> Value {
    let files: Vec<(&str, &str, &[u8])> = files.iter().map(|(n, d)| ("file", *n, *d)).collect();
    let url = format!("{campaign}/reports/look");
    let (status, v) = client.post_files(&url, &files).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

async fn enter(client: &mut Client, campaign: &str, reports: Value) -> (StatusCode, Value) {
    let url = format!("{campaign}/reports");
    client.post(&url, json!({"reports": reports})).await
}

/// The ids of those who were found.
fn ids(v: &Value) -> Vec<String> {
    let found = v["found"].as_array().unwrap().iter();
    found.map(|f| text(&f["id"])).collect()
}

/// Everybody of the campaign with the email that they got, a little while ago.
async fn emails(w: &mut World, people: usize) -> Vec<(Uuid, Mail)> {
    let end = CancellationToken::new();
    let sending = tokio::spawn(sending::run(w.app.ctx.clone(), end.clone()));
    eventually("the emails are there", async || {
        w.mailbox.arrived().len() >= people
    })
    .await;
    w.step("pause").await;
    end.cancel();
    sending.await.unwrap();
    w.sql("UPDATE campaigns SET started_at = started_at - interval '2 hours'")
        .await;
    w.sql(
        "UPDATE participations SET claimed_at = claimed_at - interval '1 hour', \
         settled_at = settled_at - interval '1 hour'",
    )
    .await;
    let mut all = participants::of(&w.app.ctx, w.campaign_id()).await.unwrap();
    // Anna is the first.
    all.sort_by(|a, b| a.1.person.email.cmp(&b.1.person.email));
    let arrived = w.mailbox.arrived();
    let mail = |p: &Participant| {
        let mine = arrived.iter().find(|a| a.to.contains(&p.person.email));
        Mail::of(mine.unwrap(), p.token())
    };
    all.iter().map(|(id, p)| (*id, mail(p))).collect()
}

/// What it is, the file, who sent it in and when.
type Case<'a> = (&'a str, Vec<u8>, Option<&'a str>, Option<DateTime<Utc>>);

#[tokio::test]
async fn a_reported_email_is_recognised_however_it_was_changed() {
    let mut w = World::started(2).await;
    let all = emails(&mut w, 3).await;
    let campaign = w.campaign.clone();
    let (id, mail) = &all[0];
    let (link, whole) = (&mail.link, mail.whole.as_str());
    let token = link.split('/').nth(3).unwrap();
    let at = Utc::now().trunc_subsecs(0) - TimeDelta::minutes(20);
    let escaped = urlencoding::encode(link);
    let safe = format!(
        "https://eur01.safelinks.protection.outlook.com/?url={escaped}&amp;data=05%7C02%7C&amp;\
         reserved=0"
    );
    let html = "text/html; charset=utf-8";
    let plain = "text/plain; charset=utf-8";
    let deep = String::from_utf8(attached(at, &[("message/rfc822", "8bit", whole)])).unwrap();
    // A program that checks all links kept nothing of them.
    let bare = whole.replace("=\r\n", "").replace(token, "x");
    assert!(!bare.contains(token));
    let proof = link.replace(':', "-3A").replace('/', "_");
    let broken = mail
        .text
        .replace(token, &format!("{}\r\n> {}", &token[..9], &token[9..]));
    let sender = ("__substg1.0_5D01001F", utf16("ewa.nowak@acme.com"));
    let header = "X-Engagement: ";
    let marker = whole
        .split(header)
        .nth(1)
        .unwrap()
        .split("\r\n")
        .next()
        .unwrap();
    let headers = format!("Received: from x\r\n{header}{marker}\r\nTo: anna@acme.com\r\n");

    let ewa = Some("ewa.nowak@acme.com");
    let wrapped: Vec<Case> = vec![
        (
            "attached",
            attached(at, &[("message/rfc822", "8bit", whole)]),
            ewa,
            Some(at),
        ),
        (
            "attached as a file",
            attached(
                at,
                &[(
                    "application/octet-stream",
                    "base64",
                    &base64(whole.as_bytes()),
                )],
            ),
            ewa,
            Some(at),
        ),
        (
            "attached twice",
            attached(at, &[("message/rfc822", "8bit", &deep)]),
            ewa,
            Some(at),
        ),
        (
            "attached twice, encoded",
            attached(
                at,
                &[("message/rfc822", "base64", &base64(deep.as_bytes()))],
            ),
            ewa,
            Some(at),
        ),
        (
            "Gmail",
            report(at, html, "base64", &base64(mail.html.as_bytes())),
            ewa,
            Some(at),
        ),
        (
            "Thunderbird",
            report(at, html, "quoted-printable", &quoted(&mail.html)),
            ewa,
            Some(at),
        ),
        (
            "Outlook with Safe Links",
            report(
                at,
                html,
                "quoted-printable",
                &quoted(&mail.with_link(&safe)),
            ),
            ewa,
            Some(at),
        ),
        (
            "escaped twice",
            report(
                at,
                html,
                "8bit",
                &mail.with_link(&urlencoding::encode(&escaped)),
            ),
            ewa,
            Some(at),
        ),
        (
            "Proofpoint 2",
            report(
                at,
                html,
                "8bit",
                &mail.with_link(&format!(
                    "https://urldefense.proofpoint.com/v2/url?u={proof}&amp;d=DwMFaQ&amp;c=a2"
                )),
            ),
            ewa,
            Some(at),
        ),
        (
            "Proofpoint 3",
            report(
                at,
                html,
                "8bit",
                &mail.with_link(&format!("https://urldefense.com/v3/__{link}__;!!N1!a2$")),
            ),
            ewa,
            Some(at),
        ),
        (
            "a link in capitals",
            report(at, plain, "8bit", &link.to_uppercase()),
            ewa,
            Some(at),
        ),
        (
            "broken lines",
            report(at, plain, "8bit", &broken),
            ewa,
            Some(at),
        ),
        (
            "no link left",
            attached(at, &[("message/rfc822", "8bit", &bare)]),
            ewa,
            Some(at),
        ),
        // The email itself says nothing about when somebody reported it.
        ("itself", whole.as_bytes().to_vec(), None, None),
        (
            "Outlook",
            outlook(&[
                ("__properties_version1.0", properties(at)),
                sender.clone(),
                (
                    "__substg1.0_1000001F",
                    utf16(&format!("Is this real? <{link}>")),
                ),
            ]),
            ewa,
            Some(at),
        ),
        (
            "attached in Outlook",
            outlook(&[
                ("__properties_version1.0", properties(at)),
                sender.clone(),
                ("__substg1.0_1000001F", utf16("Is this real?")),
                (
                    "__attach_version1.0_#00000000/__substg1.0_37010102",
                    whole.as_bytes().to_vec(),
                ),
            ]),
            ewa,
            Some(at),
        ),
        (
            "an Outlook email in another one, without its link",
            outlook(&[
                ("__properties_version1.0", properties(at)),
                sender.clone(),
                (
                    "__attach_version1.0_#00000000/__substg1.0_3701000D/__substg1.0_007D001F",
                    utf16(&headers),
                ),
            ]),
            ewa,
            Some(at),
        ),
        (
            "itself in Outlook",
            outlook(&[
                ("__properties_version1.0", properties(at)),
                ("__substg1.0_5D01001F", utf16("it@acme-support.com")),
                ("__substg1.0_1000001F", utf16(&format!("Sign in <{link}>"))),
            ]),
            None,
            None,
        ),
        ("a page", mail.html.clone().into_bytes(), None, None),
    ];
    for (what, data, sent_by, at) in &wrapped {
        let name = if data.starts_with(b"\xd0\xcf") {
            "report.msg"
        } else {
            "report.eml"
        };
        let v = look(&mut w.operator, &campaign, &[(name, data)]).await;
        assert_eq!(ids(&v), [id.to_string()], "{what}: {v}");
        let found = &v["found"][0];
        assert_eq!(found["sent_by"], json!(sent_by), "{what}");
        assert_eq!(found["at"], json!(at), "{what}");
        assert_eq!(found["known"], Value::Null, "{what}");
        assert_eq!(v["unknown"], json!([]), "{what}");
    }

    // All of them at once are one report, and that of others is another.
    let both = [
        ("message/rfc822", "8bit", whole),
        ("message/rfc822", "8bit", &*all[1].1.whole),
    ];
    let later = attached(at + TimeDelta::minutes(5), &both);
    let mut packed: Vec<(&str, Vec<u8>)> = wrapped
        .iter()
        .map(|(name, data, ..)| (*name, data.clone()))
        .collect();
    packed.push(("later", later));
    let v = look(&mut w.operator, &campaign, &[("all.zip", &zipped(&packed))]).await;
    assert_eq!(ids(&v).len(), 2, "{v}");
    let found = v["found"].as_array().unwrap();
    let anna = found.iter().find(|f| f["id"] == json!(id)).unwrap();
    assert_eq!(anna["at"], json!(at));
    assert_eq!(anna["last_name"], "Kowalska");
}

#[tokio::test]
async fn a_report_without_a_link_is_known_by_each_header_the_engagement_had() {
    let mut w = World::started(1).await;
    let all = emails(&mut w, 2).await;
    let campaign = w.campaign.clone();
    let (id, mail) = &all[0];
    let token = mail.link.split('/').nth(3).unwrap();
    let old = mail.whole.replace("=\r\n", "").replace(token, "x");
    let url = format!("/api/v1/engagements/{}/mark", w.engagement);
    // Many mail programs write that one, too.
    for mark in [
        json!({"name": "X-Mailer", "value": "Outlook 16"}),
        Value::Null,
    ] {
        let (status, v) = w.operator.put(&url, json!({"mark": mark})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }

    let at = Utc::now().trunc_subsecs(0) - TimeDelta::minutes(5);
    let from = |from: &str| {
        let head = format!("x-mailer: Outlook\r\n 16\r\nFrom: {from}\r\nTo: anna@acme.com");
        format!("{head}\r\nSubject: Remote work\r\n\r\nThe link is gone.\r\n")
    };
    for (whole, found) in [
        (old, vec![id.to_string()]),
        (from("it@acme-support.com"), vec![id.to_string()]),
        (from("news@other.example"), vec![]),
    ] {
        let report = attached(at, &[("message/rfc822", "8bit", &whole)]);
        let v = look(&mut w.operator, &campaign, &[("report.eml", &report)]).await;
        assert_eq!(ids(&v), found, "{whole}: {v}");
    }
    // Who reports with such a program is somebody who reports.
    let text = format!("See {}", mail.link);
    let report = String::from_utf8(report(at, "text/plain", "8bit", &text)).unwrap();
    let report = format!("X-Mailer: Outlook 16\r\n{report}");
    let v = look(
        &mut w.operator,
        &campaign,
        &[("report.eml", report.as_bytes())],
    )
    .await;
    assert_eq!(v["found"][0]["sent_by"], "ewa.nowak@acme.com", "{v}");
}

#[tokio::test]
async fn what_belongs_to_nobody_here_is_named() {
    let mut w = World::started(1).await;
    let all = emails(&mut w, 2).await;
    let campaign = w.campaign.clone();
    w.sql("UPDATE users SET email = 'jan@tester.example'").await;
    let url = format!("{campaign}/test_email");
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let test = w.mailbox.arrived().pop().unwrap().email;

    // Another campaign of the same engagement, where everybody has another link.
    let other = w.earlier("Payroll", 1).await;
    let theirs = participants::of(&w.app.ctx, other).await.unwrap();
    let (theirs, person) = &theirs[0];
    let token = Token::random();
    let data = json!({"token": token.to_string(), "person": person.person});
    sqlx::query("UPDATE participations SET data = $1 WHERE id = $2")
        .bind(w.app.ctx.cipher.enc_json(&data).unwrap())
        .bind(theirs)
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    let at = Utc::now() - TimeDelta::minutes(5);
    let forwarded = |token: &str| {
        let text = format!("See https://portal.example.com/{token}/start");
        report(at, "text/plain", "8bit", &text)
    };
    let link = &all[0].1.link;
    let bare = all[0]
        .1
        .whole
        .replace("=\r\n", "")
        .replace(link.split('/').nth(3).unwrap(), "x");
    let files = [
        ("test.eml", test.into_bytes()),
        ("payroll.eml", forwarded(&token.to_string())),
        ("stranger.eml", forwarded(&Token::random().to_string())),
        (
            "lunch.eml",
            report(at, "text/plain", "8bit", "Lunch at twelve?"),
        ),
        ("photo.jpg", vec![0xff, 0xd8, 0xff, 0xe0, 0, 1]),
        // Both campaigns wrote to this person, and the link is gone.
        (
            "which.eml",
            attached(at, &[("message/rfc822", "8bit", &bare)]),
        ),
    ];
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (*n, d.as_slice())).collect();
    let v = look(&mut w.operator, &campaign, &files).await;
    assert_eq!(v["found"], json!([]));
    let unknown = v["unknown"].as_array().unwrap();
    let why: Vec<String> = unknown.iter().map(|u| text(&u["why"])).collect();
    assert_eq!(unknown[0]["file"], "test.eml");
    for (n, word) in [
        "test",
        "“Payroll”",
        "nobody",
        "nobody",
        "neither",
        "by hand",
    ]
    .iter()
    .enumerate()
    {
        assert!(why[n].contains(word), "{n}: {}", why[n]);
    }
    assert_eq!(v["unknown_total"], 6);
    // Nothing of a stranger's email is told or kept.
    assert!(!v.to_string().contains("Lunch"));
}

#[tokio::test]
async fn lists_say_who_reported_when() {
    let mut s = Sent::new().await;
    let campaign = s.w.campaign.clone();
    let zone = chrono_tz::Europe::Warsaw;
    let at = s.at + TimeDelta::minutes(12);
    let there = |form: &str| at.with_timezone(&zone).format(form).to_string();
    let who = |v: &Value| -> Vec<(String, Value)> {
        let found = v["found"].as_array().unwrap().iter();
        found
            .map(|f| (text(&f["email"]), f["at"].clone()))
            .collect()
    };
    let row = |n: usize, at: Value| (format!("p{n}@acme.com"), at);

    let good = [
        format!(
            "Kto;Zgłoszono\r\np1@acme.com;{}\r\n",
            there("%d.%m.%Y %H:%M:%S")
        ),
        format!(
            "\u{feff}Adres e-mail\tDzień\tGodzina\nP1@ACME.com\t{}\t{}\n",
            there("%Y-%m-%d"),
            there("%H:%M:%S")
        ),
        format!(
            "Name,Mail,When\n\"Nowak, P1\",p1@acme.com,{}\n",
            at.to_rfc3339()
        ),
        format!("p1@acme.com,{}\n", there("%Y-%m-%d %H:%M:%S")),
        format!(
            "sep=;\r\np1@acme.com;\"{}\"\r\n",
            there("%d.%m.%Y, %H:%M:%S")
        ),
    ];
    for list in &good {
        let v = look(
            &mut s.w.operator,
            &campaign,
            &[("list.csv", list.as_bytes())],
        )
        .await;
        assert_eq!(who(&v), [row(1, json!(at))], "{list}: {v}");
        assert_eq!(v["unknown"], json!([]), "{list}");
    }
    // Written by an old Excel in Poland, and without times.
    let old = b"Imi\xea;Adres\r\n\xa3ucja;p1@acme.com\r\nP3;p3@acme.com\r\n";
    let v = look(&mut s.w.operator, &campaign, &[("list.txt", old)]).await;
    assert_eq!(who(&v), [row(1, Value::Null), row(3, Value::Null)]);
    // Somebody is there twice.
    let twice = format!(
        "p1@acme.com\np1@acme.com,{}\np1@acme.com,{}\n",
        at.to_rfc3339(),
        (at + TimeDelta::minutes(9)).to_rfc3339()
    );
    let v = look(
        &mut s.w.operator,
        &campaign,
        &[("list.csv", twice.as_bytes())],
    )
    .await;
    assert_eq!(who(&v), [row(1, json!(at))]);

    s.w.sql(&format!(
        "UPDATE participations SET sending = 'refused', sent_from = NULL WHERE id = '{}'",
        s.people[4]
    ))
    .await;
    let bad = [
        ("p1@acme.com;11/03/2026 09:14", "2026-11-03"),
        ("p1@acme.com;2026-11-03", "time"),
        ("p1@acme.com;Tuesday morning", "time"),
        ("p1@acme.com;2026-01-02 10:00", "before"),
        ("p1@acme.com;2099-01-02 10:00", "future"),
        ("p1@acme.com;2026-11-03 09:14;2026-11-03 09:20", "several"),
        ("stranger@acme.com;2026-11-03 09:14", "nobody"),
        ("P1 Nowak;2026-11-03 09:14", "address"),
        ("p4@acme.com", "did not get"),
    ];
    let mut list = String::from("Who;When;More\n");
    for (line, _) in bad {
        list.push_str(line);
        list.push('\n');
    }
    let v = look(
        &mut s.w.operator,
        &campaign,
        &[("list.csv", list.as_bytes())],
    )
    .await;
    assert_eq!(v["found"], json!([]), "{v}");
    for (n, (line, word)) in bad.iter().enumerate() {
        let refused = &v["unknown"][n];
        assert_eq!(refused["file"], json!(format!("list.csv, line {}", n + 2)));
        assert!(text(&refused["why"]).contains(word), "{line}: {refused}");
    }
}

#[tokio::test]
async fn the_first_report_counts_and_what_was_entered_by_hand_stays() {
    let mut s = Sent::new().await;
    let campaign = s.w.campaign.clone();
    let (start, people) = (s.at, s.people.clone());
    let at = |minutes| start + TimeDelta::minutes(minutes);
    let id = |n: usize| people[n];
    let (t10, t20, t30) = (at(10), at(20), at(30));
    let first = json!([
        {"id": id(0), "at": t20, "sent_by": "ewa@acme.com"}, {"id": id(1), "at": t20},
        {"id": id(1), "at": t30}, {"id": id(2), "at": t20},
    ]);
    let (status, v) = enter(&mut s.w.operator, &campaign, first.clone()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["entered"], 3);
    assert_eq!(s.numbers().await["reported"], 3);
    let anna = s.person(0).await;
    assert_eq!(anna["reported"]["at"], json!(t20));
    assert_eq!(anna["reported"]["how"], "file");
    assert_eq!(anna["reported"]["sent_by"], "ewa@acme.com");
    let line = anna["timeline"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(line["text"], "Reported the email");
    let detail = text(&line["detail"]);
    assert!(
        detail.contains("file") && detail.contains("ewa@acme.com"),
        "{detail}"
    );

    // The same once more changes nothing, and an earlier one does.
    let (_, v) = enter(&mut s.w.operator, &campaign, first).await;
    assert_eq!(v["entered"], 0);
    let one = |n: usize, at: DateTime<Utc>| json!([{"id": id(n), "at": at}]);
    let (one_late, one_early) = (one(0, t30), one(0, t10));
    assert_eq!(
        enter(&mut s.w.operator, &campaign, one_late).await.1["entered"],
        0
    );
    assert_eq!(
        enter(&mut s.w.operator, &campaign, one_early).await.1["entered"],
        1
    );
    assert_eq!(s.person(0).await["reported"]["at"], json!(t10));

    // By hand it can be corrected in both directions, and then it stays.
    let (hand, early) = (s.reported(0), one(0, at(5)));
    s.w.operator.post(&hand, json!({"at": t30})).await;
    assert_eq!(
        enter(&mut s.w.operator, &campaign, early).await.1["entered"],
        0
    );
    let anna = s.person(0).await;
    assert_eq!(anna["reported"]["at"], json!(t30));
    assert_eq!(anna["reported"]["how"], "by_hand");
    assert_eq!(anna["reported"]["sent_by"], Value::Null);

    // Taken back it stays away, until somebody enters it by hand.
    let (hand, early) = (s.reported(1), one(1, at(5)));
    let (status, v) = s.w.operator.delete(&hand).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["reported"], Value::Null);
    assert_eq!(
        enter(&mut s.w.operator, &campaign, early).await.1["entered"],
        0
    );
    assert_eq!(s.person(1).await["reported"], Value::Null);
    assert_eq!(s.numbers().await["reported"], 2);
    assert_eq!(s.found("step=reported").await, ["Anna", "P2"]);
    let pace = s.get(&format!("{campaign}/pace")).await;
    assert_eq!(pace["first_report"], 1200);
    let known = format!(
        "p1@acme.com,{0}\np2@acme.com,{1}\np3@acme.com,{0}\nanna@acme.com,{0}\n",
        at(5).to_rfc3339(),
        t30.to_rfc3339()
    );
    let v = look(
        &mut s.w.operator,
        &campaign,
        &[("list.csv", known.as_bytes())],
    )
    .await;
    let found = v["found"].as_array().unwrap().iter();
    let mut found: Vec<(String, Value)> = found
        .map(|f| (text(&f["email"]), f["known"].clone()))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let known: Vec<Value> = found.into_iter().map(|f| f.1).collect();
    assert_eq!(
        known,
        [
            json!("reported"),
            json!("taken_back"),
            json!("reported"),
            Value::Null
        ]
    );
    let (status, _) = s.w.operator.post(&hand, json!({"at": t20})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s.numbers().await["reported"], 3);

    // One entry in the log for all of them, without their names.
    let ctx = &s.w.app.ctx;
    let sql = "SELECT details FROM audit_log WHERE event = 'campaign.reports_entered' ORDER BY seq";
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(sql)
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    let details: Vec<Value> = rows
        .iter()
        .map(|d| ctx.cipher.dec_json(d).unwrap())
        .collect();
    assert_eq!(details.len(), 2);
    assert_eq!(details[0]["details"]["people"], 3);
    assert!(!details[0].to_string().contains("ewa@"));
}

#[tokio::test]
async fn only_operators_enter_reports_and_only_right_ones() {
    let mut s = Sent::new().await;
    let campaign = s.w.campaign.clone();
    let app = &s.w.app;
    let mut others = vec![app.member(s.w.company, &["viewer", "reviewer"]).await];
    let elsewhere = app.company("Other").await;
    others.push(app.member(elsewhere, &["operator"]).await);
    let one = json!([{"id": s.people[0], "at": s.at + TimeDelta::minutes(1)}]);
    let expected = [StatusCode::FORBIDDEN, StatusCode::NOT_FOUND];
    for (client, expected) in others.iter_mut().zip(expected) {
        assert_eq!(enter(client, &campaign, one.clone()).await.0, expected);
        let url = format!("{campaign}/reports/look");
        let files = [("file", "a.csv", b"anna@acme.com".as_slice())];
        assert_eq!(client.post_files(&url, &files).await.0, expected);
    }
    for (wrong, field) in [
        (json!([{"id": Uuid::new_v4(), "at": s.at}]), "reports"),
        (
            json!([{"id": s.people[0], "at": s.at - TimeDelta::days(9)}]),
            "at",
        ),
        (
            json!([{"id": s.people[0], "at": Utc::now() + TimeDelta::hours(2)}]),
            "at",
        ),
        (json!([{"id": s.people[0]}]), "at"),
        (json!([{"id": "x", "at": s.at}]), "reports"),
        (json!("all"), "reports"),
        (json!([]), "reports"),
    ] {
        let (status, v) = enter(&mut s.w.operator, &campaign, wrong.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}: {v}");
        assert!(v[field].is_array(), "{wrong}: {v}");
    }
    // The email to this person went out later than the others.
    let later = s.at + TimeDelta::minutes(30);
    s.w.sql(&format!(
        "UPDATE participations SET settled_at = '{later}' WHERE id = '{}'",
        s.people[0]
    ))
    .await;
    let before = later - TimeDelta::minutes(5);
    let all = json!([{"id": s.people[1], "at": before}, {"id": s.people[0], "at": before}]);
    let (status, v) = enter(&mut s.w.operator, &campaign, all).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["at"][0]).contains("1 of these people"), "{v}");
    let hand = s.reported(0);
    let (status, v) = s.w.operator.post(&hand, json!({"at": before})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["at"][0]).contains("before the email"), "{v}");
    let url = format!("{campaign}/reports/look");
    let (status, v) = s.w.operator.post_files(&url, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["file"].is_array(), "{v}");
    assert_eq!(s.numbers().await["reported"], 0);
}

#[tokio::test]
async fn reports_from_the_version_before_were_entered_by_hand() {
    let app = TestApp::at_version(20261224000100).await;
    let pool = &app.ctx.db.pool;
    // Only the report itself matters, not the campaign around it.
    let mut old = pool.acquire().await.unwrap();
    for sql in [
        "SET session_replication_role = replica",
        "INSERT INTO reports (participation_id, at, entered_by_name) \
         VALUES (gen_random_uuid(), '2026-11-03 08:14:00+00', 'sealed')",
        "SET session_replication_role = DEFAULT",
    ] {
        sqlx::query(sql).execute(&mut *old).await.unwrap();
    }
    drop(old);
    app.ctx.db.migrate().await.unwrap();
    let sql = "SELECT how, sent_by, taken_back FROM reports \
               WHERE at = '2026-11-03 08:14:00+00' AND entered_by_name = 'sealed'";
    let row: (String, Option<Vec<u8>>, bool) = sqlx::query_as(sql).fetch_one(pool).await.unwrap();
    assert_eq!(row, ("by_hand".into(), None, false));
}
