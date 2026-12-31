//! What is still missing before a campaign can start.

use std::time::Duration;

use chrono::{Days, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_db::sqlx;
use siphon_protocol::message::{
    PROTOCOL, PROTOCOL_ATTACHMENTS, PROTOCOL_CAMPAIGNS, PROTOCOL_MASKED, PROTOCOL_PEOPLE,
    PortReport,
};
use uuid::Uuid;

mod common;
use common::mailbox::Answer;
use common::ready::{LEADS_ELSEWHERE, LEADS_ON, World, text};
use common::scripted::eventually;

/// Kind, whether it must be there, and text of everything that is not ready.
async fn missing(w: &mut World) -> Vec<(String, bool, String)> {
    let url = format!("{}/check", w.campaign);
    let (status, v) = w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let checks = v["checks"].as_array().unwrap().iter();
    checks
        .filter(|c| c["ready"] == json!(false))
        .filter(|c| c["kind"] != "test_email")
        .map(|c| {
            (
                text(&c["kind"]),
                c["required"].as_bool().unwrap(),
                text(&c["text"]),
            )
        })
        .collect()
}

/// Exactly this is missing, and its text has these words.
#[track_caller]
fn only(missing: &[(String, bool, String)], kind: &str, words: &[&str]) {
    let kinds: Vec<&str> = missing.iter().map(|(k, _, _)| k.as_str()).collect();
    assert_eq!(kinds, [kind], "{missing:?}");
    let (_, required, text) = &missing[0];
    assert!(required, "{text}");
    for word in words {
        assert!(text.contains(word), "“{word}” is not in: {text}");
    }
}

/// Files get lost when somebody tidies up a server.
#[tokio::test]
async fn pages_that_cannot_be_shown_are_in_the_way() {
    let mut w = World::new().await;
    let (_, copy) = w.operator.get(&w.copy).await;
    let page = format!("{}/stages/{}", w.copy, text(&copy["stages"][0]["id"]));
    let url = format!("{page}/files?path=desk.png");
    let png = b"\x89PNG\r\n\x1a\n made up";
    let (status, v) = w.operator.upload(&url, "file", "desk.png", png).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let html = text(&w.operator.get(&page).await.1["html"]);
    let html = html.replace("</form>", "<img src=\"desk.png\" alt=\"\"></form>");
    let before = |v: &Value| {
        let checks = v["checks"].as_array().unwrap().iter();
        checks
            .filter(|c| c["ready"] == json!(false) && c["kind"] == "page")
            .count()
    };
    w.page(0, json!({"html": html})).await;
    assert_eq!(before(&w.operator.get(&w.campaign).await.1), 0);
    for folder in std::fs::read_dir(&w.app.ctx.settings.media_root).unwrap() {
        std::fs::remove_dir_all(folder.unwrap().path()).unwrap();
    }
    // With another name on them they are made again.
    w.sql("UPDATE companies SET name = 'Acme Group'").await;
    w.app.ctx.agents.changed();
    let (url, mut operator) = (w.campaign.clone(), w.operator.clone());
    eventually("it says so", async || {
        let (_, v) = operator.get(&url).await;
        before(&v) == 1 && v.to_string().contains("The pages cannot be shown: ")
    })
    .await;
}

#[tokio::test]
async fn everything_can_be_ready() {
    let mut w = World::new().await;
    assert_eq!(missing(&mut w).await, []);
    // Nothing was sent to find that out, and nobody was on a page.
    assert!(w.mailbox.arrived().is_empty());
    let asked = w.web.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].matches('/').count(), 1, "only the link: {asked:?}");

    let (_, v) = w.operator.get(&w.campaign).await;
    let checks = v["checks"].as_array().unwrap();
    let find = |kind: &str| checks.iter().find(|c| c["kind"] == kind).unwrap();
    assert_eq!(find("people")["text"], "1 person from 1 list.");
    assert_eq!(find("sender")["ready"], true);
    // Recommended only.
    let test = find("test_email");
    assert_eq!(
        (&test["ready"], &test["required"]),
        (&json!(false), &json!(false))
    );
    w.sql("UPDATE campaigns SET tested_at = now()").await;
    let (_, v) = w.operator.get(&w.campaign).await;
    let last = v["checks"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (&last["kind"], &last["ready"]),
        (&json!("test_email"), &json!(true))
    );
    w.email(json!({"subject": "Changed since"})).await;
    let (_, v) = w.operator.get(&w.campaign).await;
    let last = v["checks"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["ready"], false);

    // The list of campaigns does without.
    let url = format!("/api/v1/engagements/{}/campaigns", w.engagement);
    let (_, all) = w.operator.get(&url).await;
    assert_eq!(all[0]["checks"], Value::Null);
    // Viewers see it, and only operators have it checked again.
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    assert_eq!(viewer.get(&w.campaign).await.0, StatusCode::OK);
    let url = format!("{}/check", w.campaign);
    assert_eq!(viewer.post(&url, json!({})).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn nothing_is_there_at_first() {
    let mut w = World::new().await;
    w.set(json!({"sender": null, "address": null, "lists": []}))
        .await;
    let missing = missing(&mut w).await;
    let kinds: Vec<&str> = missing.iter().map(|(k, _, _)| k.as_str()).collect();
    assert_eq!(kinds, ["people", "address", "sender"], "{missing:?}");
}

#[tokio::test]
async fn the_engagement_must_allow_it() {
    let mut w = World::new().await;
    w.sql("UPDATE engagements SET scope_authorization_id = NULL")
        .await;
    only(&missing(&mut w).await, "engagement", &["not complete"]);
    w.sql(
        "UPDATE engagements SET scope_authorization_id = \
         (SELECT id FROM engagement_authorizations LIMIT 1), stopped_at = now()",
    )
    .await;
    only(&missing(&mut w).await, "engagement", &["stopped"]);
    let today = Utc::now().date_naive();
    let ended = today - Days::new(2);
    w.sql(&format!(
        "UPDATE engagements SET stopped_at = NULL, starts_on = '{ended}', ends_on = '{ended}'"
    ))
    .await;
    only(&missing(&mut w).await, "engagement", &["over"]);

    // Its first day decides when emails can go out.
    let (first, last) = (today + Days::new(5), today + Days::new(9));
    w.sql(&format!(
        "UPDATE engagements SET starts_on = '{first}', ends_on = '{last}'"
    ))
    .await;
    only(&missing(&mut w).await, "schedule", &[&first.to_string()]);
    w.set(json!({"schedule": {"date": first}})).await;
    assert_eq!(missing(&mut w).await, []);
    w.set(json!({"schedule": {"date": last + Days::new(1)}}))
        .await;
    only(&missing(&mut w).await, "schedule", &[&last.to_string()]);
}

#[tokio::test]
async fn people_must_be_in_the_scope_and_have_what_is_used() {
    let mut w = World::new().await;
    let hans = json!({"email": "hans@acme.de", "first_name": "Hans"});
    let hans = w.person(hans).await;
    w.person(json!({"email": "ola@acme.de", "first_name": "Ola"}))
        .await;
    w.person(json!({"email": "x@sub.acme.com", "first_name": "X"}))
        .await;
    only(
        &missing(&mut w).await,
        "domains",
        &["3 people", "acme.de", "sub.acme.com"],
    );
    w.set(json!({"leave_out": true})).await;
    assert_eq!(missing(&mut w).await, []);
    let (_, v) = w.operator.get(&w.campaign).await;
    assert_eq!(
        v["checks"][2]["text"],
        "1 person from 1 list, 3 are left out."
    );

    // Nobody is asked for what those have who get nothing.
    let nameless = json!({"email": "hans@acme.de", "first_name": ""});
    let (status, v) = w.operator.put(&hans, nameless).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(missing(&mut w).await, []);
    let jan = w.person(json!({"email": "jan@acme.com"})).await;
    only(
        &missing(&mut w).await,
        "values",
        &["1 person", "first name"],
    );
    let (status, _) = w
        .operator
        .put(&jan, json!({"email": "jan@acme.com", "first_name": "Jan"}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let html = "<p>{{ extra.office }}</p><a href=\"{{ link }}\">Go</a>";
    w.email(json!({"html": html})).await;
    only(
        &missing(&mut w).await,
        "values",
        &["2 people", "office", "email"],
    );
    w.email(json!({"html": "<a href=\"{{ link }}\">Go</a>"}))
        .await;
    // Of the company.
    w.sql("UPDATE companies SET support_address = ''").await;
    only(&missing(&mut w).await, "values", &["support address"]);
    w.sql("UPDATE companies SET support_address = 'help@acme.com'")
        .await;

    let (status, _) = w.operator.delete(&w.list).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    only(&missing(&mut w).await, "people", &["Choose"]);
}

#[tokio::test]
async fn ten_thousand_people_are_looked_at_quickly() {
    let mut w = World::new().await;
    let row = |n: usize| {
        let first = if n < 7 { "" } else { "First" };
        let domain = if n.is_multiple_of(1000) {
            "acme.de"
        } else {
            "acme.com"
        };
        format!("person{n}@{domain},{first},Last{n}\n")
    };
    let file: String = (0..10_000).map(row).collect();
    let file = format!("email,first name,last name\n{file}");
    let url = format!("{}/import", w.list);
    let (status, v) = w
        .operator
        .upload(&url, "file", "staff.csv", file.as_bytes())
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let start = std::time::Instant::now();
    let (_, v) = w.operator.get(&w.campaign).await;
    let took = start.elapsed();
    let texts: Vec<String> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| text(&c["text"]))
        .collect();
    let has = |words: &str| texts.iter().any(|t| t.contains(words));
    assert!(has("10001 people from 1 list"), "{texts:?}");
    assert!(has("10 people have addresses at acme.de"), "{texts:?}");
    assert!(has("7 people have no first name"), "{texts:?}");
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[tokio::test]
async fn pages_and_email_must_be_complete() {
    let mut w = World::new().await;
    w.page(1, json!({"service": null})).await;
    only(&missing(&mut w).await, "service", &["Sign in", "service"]);
    let (_, v) = w.operator.get(&w.campaign).await;
    let check = v["checks"].as_array().unwrap().iter();
    let check = check.clone().find(|c| c["kind"] == "service").unwrap();
    let (_, copy) = w.operator.get(&w.copy).await;
    assert_eq!(check["stage"], copy["stages"][1]["id"]);
    w.sql("UPDATE stages SET service_id = (SELECT id FROM services) WHERE slug = 'sign-in'")
        .await;

    w.sql("DELETE FROM scenario_emails").await;
    only(&missing(&mut w).await, "email", &["no email"]);
}

#[tokio::test]
async fn answers_need_https() {
    let mut w = World::new().await;
    w.sql("UPDATE web_addresses SET https = false, certificate = 'none'")
        .await;
    // The first page asks for no password, but its answers are kept.
    let found = missing(&mut w).await;
    let https = found.iter().find(|(kind, _, _)| kind == "https");
    let (_, required, text) = https.unwrap_or_else(|| panic!("{found:?}"));
    assert!(required & text.contains("“Questionnaire”"), "{text}");
    for handling in ["username", "password", "one_time_code", "record_only"] {
        w.sql(&format!(
            "UPDATE stages SET fields = '[{{\"name\": \"a\", \"label\": \"A\", \
             \"handling\": \"{handling}\"}}]', rules = '[]'"
        ))
        .await;
        let found = missing(&mut w).await;
        let https = found.iter().any(|(kind, _, _)| kind == "https");
        assert_eq!(https, handling != "record_only", "{handling}: {found:?}");
    }
}

#[tokio::test]
async fn rules_about_people_fit_somebody() {
    let mut w = World::new().await;
    let (_, copy) = w.operator.get(&w.copy).await;
    let last = copy["stages"][2]["id"].clone();
    let rule = |person: &str, test: Value| {
        let then = json!({"do": "go_to", "stage": last});
        json!({"person": person, "test": test, "then": then})
    };
    let one_of = |names: Value| json!({"is": "one_of", "value": names});
    let rules = json!([
        rule("department", one_of(json!(["HR", "IT"]))),
        rule("position", json!({"is": "contains", "value": "director"})),
    ]);
    // An agent from before works as long as there is no such rule.
    w.connect(PROTOCOL_PEOPLE - 1, Vec::new()).await;
    assert!(missing(&mut w).await.is_empty());
    w.page(0, json!({"rules": rules})).await;
    let found = missing(&mut w).await;
    let (_, required, said) = found.iter().find(|(kind, _, _)| kind == "agent").unwrap();
    assert!(*required, "{found:?}");
    for words in ["“Agent 1”", "too old", "department", "Update it"] {
        assert!(said.contains(words), "{said}");
    }

    // Most likely the list has no such column. It may still be meant like that.
    w.connect(PROTOCOL, Vec::new()).await;
    let ways = async |w: &mut World| -> Vec<(bool, String)> {
        let found = missing(w).await.into_iter();
        let ways = found.filter(|(kind, _, _)| kind == "ways");
        ways.map(|(_, required, said)| (required, said)).collect()
    };
    let found = ways(&mut w).await;
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        !found[0].0 && found[0].1.contains("“HR” or “IT”"),
        "{found:?}"
    );
    assert!(found[0].1.contains("“Questionnaire”"), "{found:?}");
    assert!(found[1].1.contains("“director”"), "{found:?}");
    let person = json!({"email": "ola@acme.com", "first_name": "Ola", "department": "it"});
    let person = w.person(person).await;
    assert_eq!(ways(&mut w).await.len(), 1);
    let now = json!({"email": "ola@acme.com", "first_name": "Ola", "department": "it", "position": "IT Director"});
    assert_eq!(w.operator.put(&person, now).await.0, StatusCode::OK);
    assert_eq!(missing(&mut w).await, []);
}

#[tokio::test]
async fn whether_whole_passwords_are_collected_is_said() {
    let mut w = World::new().await;
    let said = async |w: &mut World| {
        let (_, c) = w.operator.get(&w.campaign).await;
        let mut checks = c["checks"].as_array().unwrap().clone();
        checks.retain(|c| c["kind"] == "passwords");
        checks
    };
    assert!(said(&mut w).await.is_empty(), "as always");
    // An agent from before works as long as nobody asks for more.
    w.connect(PROTOCOL_MASKED - 1, Vec::new()).await;
    assert!(missing(&mut w).await.is_empty());
    w.leave_passwords_out().await;
    let words = ["“Agent 1”", "too old", "passwords", "Update it"];
    only(&missing(&mut w).await, "agent", &words);
    w.connect(PROTOCOL, Vec::new()).await;
    assert!(missing(&mut w).await.is_empty());
    let found = said(&mut w).await;
    assert_eq!((found.len(), &found[0]["ready"]), (1, &json!(true)));
    assert!(
        text(&found[0]["text"]).contains("not collected"),
        "{found:?}"
    );
    // One page of two was forgotten.
    let secret = json!([{"name": "a", "label": "A", "handling": "password"}]);
    w.sql(&format!(
        "UPDATE stages SET fields = fields || '{secret}'::jsonb \
         WHERE position = 0"
    ))
    .await;
    let found = missing(&mut w).await;
    let found = found.iter().find(|(kind, _, _)| kind == "passwords");
    let (_, required, text) = found.unwrap();
    assert!(!required & text.contains("“Questionnaire”"), "{text}");
}

/// It would say that a mail server works which nobody tried.
#[tokio::test]
async fn another_sender_or_address_was_not_tested() {
    let mut w = World::new().await;
    let test = async |w: &mut World| {
        w.operator.get(&w.campaign.clone()).await.1["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["kind"] == "test_email")
            .unwrap()["text"]
            .clone()
    };
    let tested = "UPDATE campaigns SET tested_at = clock_timestamp()";
    w.sql(tested).await;
    assert_eq!(test(&mut w).await, "Test email: sent, not opened yet.");
    w.set(json!({"picture": false})).await;
    assert_eq!(test(&mut w).await, "Test email: sent, not opened yet.");

    let body = json!({
        "name": "Other", "host": "localhost", "port": w.mailbox.port, "encryption": "none",
        "username": "", "from_name": "IT", "from_address": "it@acme-support.com",
        "per_minute": 30,
    });
    let url = format!("/api/v1/companies/{}/senders", w.company);
    let other = w.make(&url, body).await["id"].clone();
    w.set(json!({"sender": other})).await;
    assert_eq!(test(&mut w).await, "Send yourself a test email first.");

    w.sql(tested).await;
    let address = w.app.address(w.engagement, w.agent, "other", 9443).await;
    w.set(json!({"address": address})).await;
    assert_eq!(test(&mut w).await, "Send yourself a test email first.");
}

const WITH_CODE: &str = "<a href=\"{{ link }}\">Go</a><img src=\"{{ qrcode }}\">";

#[tokio::test]
async fn qr_codes_and_attachments_need_a_newer_agent() {
    let mut w = World::new().await;
    w.connect(PROTOCOL_ATTACHMENTS - 1, Vec::new()).await;
    assert_eq!(missing(&mut w).await, []);
    let words = [
        "“Agent 1”",
        "too old",
        "QR codes",
        "attachments",
        "Update it",
    ];
    w.email(json!({"html": WITH_CODE})).await;
    only(&missing(&mut w).await, "agent", &words);
    let a = json!({"id": Uuid::new_v4(), "kind": "docx", "name": "Rules", "title": "Rules"});
    let html = "<a href=\"{{ link }}\">Go</a>";
    w.email(json!({"html": html, "attachments": [a]})).await;
    only(&missing(&mut w).await, "agent", &words);
    w.connect(PROTOCOL, Vec::new()).await;
    assert_eq!(missing(&mut w).await, []);
}

#[tokio::test]
async fn attachments_must_have_what_they_use() {
    let mut w = World::new().await;
    let a = json!({"id": Uuid::new_v4(), "kind": "docx", "name": "For {{ extra.office }}"});
    w.email(json!({"attachments": [a]})).await;
    let words = [
        "1 person",
        "“office”",
        "the attachment “For {{ extra.office }}.docx”",
    ];
    only(&missing(&mut w).await, "values", &words);

    let html = "<section><p>{{ extra.room }}</p></section>";
    let a = json!({"id": Uuid::new_v4(), "kind": "docx", "name": "Rules", "html": html});
    w.email(json!({"attachments": [a]})).await;
    let words = ["“room”", "the attachment “Rules.docx”"];
    only(&missing(&mut w).await, "values", &words);

    // What stands in a file that somebody made counts, too.
    let path = format!("attachments/{}.html", Uuid::new_v4());
    let url = format!("{}/email/files?path={path}", w.copy);
    let html = b"<p>{{ extra.floor }}</p>";
    let (status, v) = w.operator.upload(&url, "file", "a", html).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    let own = json!({"id": Uuid::new_v4(), "kind": "own", "name": "Plan", "file": path});
    w.email(json!({"attachments": [own]})).await;
    let words = ["“floor”", "the attachment “Plan.html”"];
    only(&missing(&mut w).await, "values", &words);
    // Somebody deleted it.
    w.sql("DELETE FROM email_files WHERE path LIKE 'attachments/%'")
        .await;
    let words = ["“Plan.html”", "Upload it again"];
    only(&missing(&mut w).await, "email", &words);
}

/// The logo of the company is in the attachments, too, and somebody else changes it.
#[tokio::test]
async fn an_email_that_grew_too_large_is_in_the_way() {
    let mut w = World::new().await;
    let html = "<section><p>Rules</p><img src=\"a.jpg\"></section>";
    let all = (0..5).map(|n| {
        json!({"id": Uuid::new_v4(), "kind": "docx", "name": format!("Rules {n}"), "html": html})
    });
    let mut seed = 1_u32;
    let noise = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 24) as u8
    });
    let noise: Vec<u8> = noise.take(1_900_000).collect();
    let head = b"\xff\xd8\xff\xc0\x00\x0b\x08\x00\x10\x00\x10\x03\xff\xd9";
    for (path, size) in [("a.jpg", 1000), ("b.jpg", noise.len())] {
        let url = format!("{}/email/files?path={path}", w.copy);
        let picture = [&head[..], &noise[..size]].concat();
        let (status, v) = w.operator.upload(&url, "file", path, &picture).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
    }
    w.email(json!({"attachments": all.collect::<Vec<_>>()}))
        .await;
    assert_eq!(missing(&mut w).await, []);
    w.sql("DELETE FROM email_files WHERE path = 'a.jpg'").await;
    w.sql("UPDATE email_files SET path = 'a.jpg'").await;
    only(&missing(&mut w).await, "email", &["10 MB", "smaller"]);
}

#[tokio::test]
async fn phones_come_from_other_networks() {
    let mut w = World::new().await;
    let url = format!("/api/v1/engagements/{}/visitors", w.engagement);
    let rule = json!({"networks": ["10.0.0.0/8"]});
    assert_eq!(w.operator.put(&url, rule).await.0, StatusCode::OK);
    let codes = async |w: &mut World| -> Vec<(bool, String)> {
        let found = missing(w).await.into_iter();
        let codes = found.filter(|(kind, _, _)| kind == "qrcode");
        codes.map(|(_, required, said)| (required, said)).collect()
    };
    assert_eq!(codes(&mut w).await, []);
    w.email(json!({"html": WITH_CODE})).await;
    let found = codes(&mut w).await;
    assert_eq!(found.len(), 1);
    assert!(!found[0].0 && found[0].1.contains("phone"), "{found:?}");
    let design = "<img src=\"{{ qrcode }}\">";
    let a = json!({"id": Uuid::new_v4(), "kind": "pdf", "name": "Rules", "html": design});
    let html = "<a href=\"{{ link }}\">Go</a>";
    w.email(json!({"html": html, "attachments": [a]})).await;
    assert_eq!(codes(&mut w).await.len(), 1);
    let everybody = json!({"networks": []});
    assert_eq!(w.operator.put(&url, everybody).await.0, StatusCode::OK);
    assert_eq!(codes(&mut w).await, []);
}

#[tokio::test]
async fn the_address_must_work() {
    let mut w = World::new().await;
    w.sql("UPDATE certificates SET chain = NULL").await;
    only(&missing(&mut w).await, "certificate", &["certificate"]);
    w.sql("UPDATE certificates SET problem = 'The name is too long.'")
        .await;
    only(
        &missing(&mut w).await,
        "certificate",
        &["The name is too long."],
    );
    w.sql("UPDATE certificates SET problem = NULL, chain = 'PEM', not_after = now()")
        .await;
    only(&missing(&mut w).await, "certificate", &["ended"]);
    w.sql("UPDATE certificates SET not_after = now() + interval '1 year'")
        .await;
    // It works, but people see a warning first.
    w.sql("UPDATE certificates SET problem = 'Nobody knows it.'")
        .await;
    let unknown = missing(&mut w).await;
    assert_eq!(unknown.len(), 1, "{unknown:?}");
    assert_eq!(
        (unknown[0].0.as_str(), unknown[0].1),
        ("certificate", false)
    );
    assert!(unknown[0].2.contains("Nobody knows it."), "{unknown:?}");
    w.sql("UPDATE certificates SET problem = NULL").await;

    let problem = "Port 443 is used by another program on this machine.";
    let port = PortReport {
        port: w.web.port,
        problem: Some(problem.into()),
    };
    w.connect(PROTOCOL, vec![port]).await;
    only(&missing(&mut w).await, "agent", &[problem]);
    w.connect(PROTOCOL_CAMPAIGNS - 1, Vec::new()).await;
    only(&missing(&mut w).await, "agent", &["“Agent 1”", "too old"]);
    w.disconnect().await;
    only(
        &missing(&mut w).await,
        "agent",
        &["“Agent 1”", "not connected"],
    );
    w.sql("UPDATE agents SET removed_at = now()").await;
    only(&missing(&mut w).await, "agent", &["“Agent 1”", "removed"]);
}

#[tokio::test]
async fn the_name_must_lead_to_the_agent() {
    let mut w = World::new().await;
    w.web.answer(LEADS_ELSEWHERE);
    only(
        &missing(&mut w).await,
        "open",
        &["https://localhost", "“Agent 1”"],
    );
    // Also when it leads on, but not as the agent does.
    let other = LEADS_ON.replace("{path}/test", "https://www.example.com/");
    w.web.answer(&other);
    only(&missing(&mut w).await, "open", &["https://localhost"]);
    w.web.answer(LEADS_ON);
    assert_eq!(missing(&mut w).await, []);

    // Where the server cannot get to, other people may.
    let body = json!({"host": "nowhere.invalid"});
    let (status, v) = w.operator.patch(&w.address, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.sql(
        "INSERT INTO certificates (web_address_id, chain, not_after) \
         SELECT id, 'PEM', now() + interval '1 year' FROM web_addresses",
    )
    .await;
    let missing = missing(&mut w).await;
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!((missing[0].0.as_str(), missing[0].1), ("open", false));
    assert!(missing[0].2.contains("nowhere.invalid"), "{missing:?}");
}

#[tokio::test]
async fn the_mail_server_must_accept_the_sender() {
    let mut w = World::new().await;
    w.mailbox
        .answer("connect", Answer::Say("554 5.7.1 Go away"));
    only(&missing(&mut w).await, "sender", &["554 5.7.1 Go away"]);
    // What was found stays known until something changes.
    w.mailbox.recover();
    let sender = async |w: &mut World| {
        let (_, v) = w.operator.get(&w.campaign).await;
        let checks = v["checks"].as_array().unwrap().iter();
        checks
            .clone()
            .find(|c| c["kind"] == "sender")
            .unwrap()
            .clone()
    };
    assert!(text(&sender(&mut w).await["text"]).contains("Go away"));
    let body = json!({"name": "Other name"});
    let (status, v) = w.operator.patch(&w.sender.clone(), body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let now = sender(&mut w).await;
    assert_eq!(now["ready"], false);
    assert!(text(&now["text"]).contains("not checked"), "{now}");
    assert_eq!(missing(&mut w).await, []);
}

#[tokio::test]
async fn the_agent_must_have_confirmed_who_can_open_the_pages() {
    let mut w = World::new().await;
    let agent = w.agent;
    let engagement = w.engagement;
    let rule = json!({"networks": ["10.0.0.0/8"]});
    let url = format!("/api/v1/engagements/{engagement}/visitors");
    let addresses = format!("/api/v1/engagements/{engagement}/addresses");
    w.sql(&format!(
        "DELETE FROM agent_serves WHERE agent_id = '{agent}'"
    ))
    .await;
    let (status, v) = w.operator.put(&url, rule).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // It gets the rule at once, but its report is about an earlier state.
    eventually("the agent was given the rule", async || {
        let given: Option<String> = sqlx::query_scalar("SELECT rule FROM agent_serves")
            .fetch_optional(&w.app.ctx.db.pool)
            .await
            .unwrap();
        given.is_some_and(|rule| rule.contains("10.0.0.0/8"))
    })
    .await;
    w.sql("UPDATE agents SET applied_epoch = 0, applied_counter = 0")
        .await;
    only(&missing(&mut w).await, "visitors", &["not confirmed"]);
    let (_, v) = w.operator.get(&addresses).await;
    assert!(text(&v[0]["problem"]).contains("not confirmed"), "{v}");
    w.sql(
        "UPDATE agents SET applied_epoch = s.epoch, applied_counter = s.counter \
         FROM agent_serves s WHERE s.agent_id = agents.id",
    )
    .await;
    assert_eq!(missing(&mut w).await, []);
    let (_, v) = w.operator.get(&addresses).await;
    assert_eq!(v[0]["problem"], Value::Null);
}

#[tokio::test]
async fn there_must_be_time_for_the_emails() {
    let mut w = World::new().await;
    w.sql(
        "UPDATE engagements SET time_zone = 'UTC', starts_on = current_date - 1, \
           ends_on = current_date + 1",
    )
    .await;
    w.set(json!({"schedule": {"days": 5}})).await;
    let (_, v) = w.operator.get(&w.campaign).await;
    let checks = v["checks"].as_array().unwrap();
    let schedule = checks.iter().find(|c| c["kind"] == "schedule").unwrap();
    assert_eq!(
        (&schedule["ready"], &schedule["required"]),
        (&json!(false), &json!(false))
    );
    assert!(text(&schedule["text"]).contains("less time"), "{schedule}");
    // From a Saturday on until Sunday.
    w.sql("UPDATE engagements SET starts_on = '2030-06-01', ends_on = '2030-06-02'")
        .await;
    let hours = json!({"from": "09:00", "to": "17:00"});
    let body =
        json!({"schedule": {"date": "2030-06-01", "time": "09:00", "days": 1, "hours": hours}});
    w.set(body).await;
    let missing = missing(&mut w).await;
    let schedule = missing
        .iter()
        .find(|(kind, _, _)| kind == "schedule")
        .unwrap();
    assert!(
        schedule.1 && schedule.2.contains("no working hours"),
        "{schedule:?}"
    );
}
