//! What AXIOM gets of the results of an engagement: findings, without anybody's name.

use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use uuid::Uuid;

mod common;
#[path = "common/axiom.rs"]
#[allow(dead_code)]
mod signed;
use common::Member;
use common::ready::text;
use common::sent::{EXAMPLE, Sent};
use common::visits::Did;
use signed::Axiom;

const FIELDS: [&str; 8] = [
    "affected_components",
    "description",
    "impact",
    "recommendation",
    "references",
    "short_recommendation",
    "summary",
    "title",
];

/// A campaign and somebody in AXIOM who may see it here.
struct Asked {
    s: Sent,
    axiom: Axiom,
    member: Member,
}

impl Asked {
    async fn new() -> Self {
        let s = Sent::new().await;
        let member = s.w.app.member_without_mfa(s.w.company, &["viewer"]).await;
        let mut axiom = Axiom::new(&s.w.app).await;
        axiom.connect(&s.w.app, &member).await;
        Self { s, axiom, member }
    }

    fn url(&self) -> String {
        format!("/engagements/{}/findings", self.s.w.engagement)
    }

    async fn offer_of(&mut self, campaigns: &[Uuid]) -> Value {
        let ids: Vec<String> = campaigns.iter().map(Uuid::to_string).collect();
        let query = match ids.is_empty() {
            true => String::new(),
            false => format!("?campaigns={}", ids.join(",")),
        };
        let url = format!("{}{query}", self.url());
        let (status, v) = self.axiom.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn offer(&mut self) -> Value {
        self.offer_of(&[]).await
    }

    /// For a project in this language.
    async fn offer_in(&mut self, language: &str) -> Value {
        let url = format!("{}?language={language}", self.url());
        let (status, v) = self.axiom.get(&url).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn vpn(&self) -> Uuid {
        let sql = "SELECT id FROM services WHERE name = 'VPN'";
        let id = sqlx::query_scalar(sql).fetch_one(&self.s.w.app.ctx.db.pool);
        id.await.unwrap()
    }

    /// Another service, which the page of that campaign asked for instead.
    async fn webmail(&mut self, campaign: Uuid) -> Uuid {
        let url = format!("/api/v1/companies/{}/services", self.s.w.company);
        let made = self
            .s
            .w
            .make(&url, json!({"name": "Webmail", "kind": "webmail"}))
            .await;
        let id: Uuid = text(&made["id"]).parse().unwrap();
        self.s
            .w
            .sql(&format!(
                "UPDATE submissions SET service_id = '{id}' FROM participations p \
                 WHERE p.id = participation_id AND p.campaign_id = '{campaign}'"
            ))
            .await;
        id
    }

    /// What is known of a person in all campaigns.
    async fn known(&self, participation: Uuid, person: Value) {
        let mut whole = json!({"email": "", "first_name": "", "last_name": "", "department": "",
            "position": "", "extra": {}});
        for (field, value) in person.as_object().unwrap() {
            whole[field] = value.clone();
        }
        let link = json!({"token": Token::random().to_string(), "person": whole});
        let ctx = &self.s.w.app.ctx;
        sqlx::query("UPDATE participations SET data = $1 WHERE id = $2")
            .bind(ctx.cipher.enc_json(&link).unwrap())
            .bind(participation)
            .execute(&ctx.db.pool)
            .await
            .unwrap();
    }

    /// The page with questions had these fields from the beginning.
    async fn asks(&self, fields: Value) {
        self.s.w.sql("DELETE FROM campaign_versions").await;
        let sql = "UPDATE stages SET fields = $1 WHERE id = $2";
        let query = sqlx::query(sql).bind(fields).bind(self.s.questions);
        query.execute(&self.s.w.app.ctx.db.pool).await.unwrap();
    }

    fn signs_in(&self, person: Uuid, after: i64, password: &str) -> Did {
        Did {
            at: self.s.at + TimeDelta::seconds(after),
            ..Did::typed(
                person,
                self.s.sign_in,
                &[("username", "someone"), ("password", password)],
            )
        }
    }
}

fn keys(offer: &Value) -> Vec<String> {
    let all = offer["findings"].as_array().unwrap().iter();
    all.map(|f| text(&f["key"])).collect()
}

fn finding<'a>(offer: &'a Value, tag: &str) -> &'a Value {
    let mut all = offer["findings"].as_array().unwrap().iter();
    let found = all.find(|f| f["tag"] == format!("siphon:{tag}"));
    found.unwrap_or_else(|| panic!("no {tag}: {offer}"))
}

fn line(offer: &Value, tag: &str) -> String {
    text(&finding(offer, tag)["line"])
}

fn note(offer: &Value, part: &str) -> bool {
    let mut notes = offer["notes"].as_array().unwrap().iter();
    notes.any(|n| n.as_str().unwrap().contains(part))
}

/// Everything that a finding says.
fn said(finding: &Value) -> String {
    let fields = finding["data"].as_object().unwrap().values();
    let mut all = String::new();
    for field in fields {
        match field {
            Value::Array(parts) => parts.iter().for_each(|p| all += &text(p)),
            one => all += &text(one),
        }
        all.push('\n');
    }
    all
}

#[tokio::test]
async fn the_results_of_a_campaign_become_findings() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let offer = a.offer().await;
    let vpn = a.vpn().await;
    assert_eq!(
        keys(&offer),
        ["clicked", &format!("service:{vpn}"), "data"].map(String::from)
    );
    assert_eq!(line(&offer, "clicked"), "3 of 5 people");
    assert_eq!(
        line(&offer, "service"),
        "1 of 5 people, no password real, 1 to decide"
    );
    assert_eq!(line(&offer, "data"), "2 of 5 people");
    assert_eq!(offer["to_decide"], 1);
    // Nobody entered any, which does not mean that nobody reported.
    assert!(note(&offer, "no reports were entered"), "{offer}");
    assert!(!offer.to_string().contains("obody reported"), "{offer}");
    // With so few people it would be about each of them.
    assert!(note(&offer, "at least 5 people"), "{offer}");
    for f in offer["findings"].as_array().unwrap() {
        let mut fields: Vec<&String> = f["data"].as_object().unwrap().keys().collect();
        fields.sort();
        assert_eq!(fields, FIELDS);
        assert_eq!(f["title"], f["data"]["title"]);
        assert_eq!(f["chosen"], true);
        let said = said(f);
        assert!(!said.contains("TODO"), "{said}");
        assert!(
            f["data"]["references"][0]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
        assert!(
            !f["data"]["affected_components"][0]
                .as_str()
                .unwrap()
                .is_empty()
        );
    }
    let service = finding(&offer, "service");
    assert_eq!(
        service["title"],
        "Employees gave their password for \"VPN\""
    );
    assert_eq!(service["data"]["affected_components"], json!(["VPN"]));
    assert!(said(service).contains("still wait"), "{}", said(service));
    let questions = said(finding(&offer, "data"));
    assert!(
        questions.contains("- How many days a week do you work from home?\n"),
        "{questions}"
    );

    // A reviewer decides, and somebody reports the email 40 minutes after it was sent.
    a.s.all_real().await;
    let reported = json!({"at": a.s.at + TimeDelta::minutes(40)});
    let url = a.s.reported(3);
    let (status, _) = a.s.w.operator.post(&url, reported).await;
    assert_eq!(status, StatusCode::OK);
    let offer = a.offer().await;
    assert_eq!(line(&offer, "service"), "1 of 5 people, 1 password real");
    assert_eq!(line(&offer, "reporting"), "1 of 5 people reported it");
    let reporting = said(finding(&offer, "reporting"));
    assert!(reporting.contains("11 minutes"), "{reporting}");
    assert!(reporting.contains("40 minutes"), "{reporting}");
    assert_eq!(offer["to_decide"], 0);
    assert!(!note(&offer, "reports"), "{offer}");
    let service = said(finding(&offer, "service"));
    assert!(!service.contains("still wait"), "{service}");
    assert!(
        service.contains("The password of 1 person was real."),
        "{service}"
    );

    // The same numbers as on the page of the campaign.
    let page = a.s.numbers().await;
    let people = |key: &str| {
        let mut steps = page["steps"].as_array().unwrap().iter();
        steps.find(|s| s["key"] == key).unwrap()["people"].to_string()
    };
    for (name, key) in [
        ("sent", "sent"),
        ("clicked", "clicked"),
        ("gave", "password"),
    ] {
        let value = &finding(&offer, "clicked")["values"][name];
        assert_eq!(value["text"], people(key), "{name}");
        assert_eq!(value["markdown"], people(key), "{name}");
    }
    let service = &finding(&offer, "service")["values"];
    let on_page = &page["services"][0];
    assert_eq!(service["gave"]["text"], on_page["password"].to_string());
    assert_eq!(service["real"]["text"], on_page["real"].to_string());
}

#[tokio::test]
async fn a_person_in_two_campaigns_counts_once() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let first = a.s.w.earlier("Parcel notice", 30).await;
    // This one did it only in the second campaign.
    a.s.arrives(&[a.s.did("visited", 1, a.s.questions, 2000)])
        .await;
    let offer = a.offer().await;
    let clicked = finding(&offer, "clicked");
    assert_eq!(clicked["line"], "4 of 5 people");
    let description = text(&clicked["data"]["description"]);
    let rows: Vec<&str> = description.lines().filter(|l| l.starts_with('|')).collect();
    // The first one was first.
    assert!(rows[2].starts_with("| Parcel notice |"), "{rows:?}");
    assert!(rows[2].contains("| 5 | 3 (60%) |"), "{rows:?}");
    assert!(rows[3].starts_with("| Remote work |"), "{rows:?}");
    assert!(rows[3].contains("| 5 | 4 (80%) |"), "{rows:?}");
    assert_eq!(rows.len(), 4);
    let campaigns = text(&clicked["values"]["campaigns"]["text"]);
    assert!(campaigns.starts_with("Parcel notice ("), "{campaigns}");
    assert!(campaigns.contains("), Remote work ("), "{campaigns}");

    // Of a person who gave a password twice, one that was real is enough.
    a.s.w
        .sql(&format!(
            "INSERT INTO verdicts (id, participation_id, service_id, verdict, decided_at, \
             decided_by_name) \
         SELECT gen_random_uuid(), participation_id, service_id, \
             CASE WHEN p.campaign_id = '{first}' THEN 'real' ELSE 'not_real' END, now(), '\\x' \
         FROM submissions s JOIN submission_passwords ON submission_id = s.id \
         JOIN participations p ON p.id = participation_id"
        ))
        .await;
    let offer = a.offer().await;
    assert_eq!(line(&offer, "service"), "1 of 5 people, 1 password real");
    let offer = a.offer_of(&[first]).await;
    assert_eq!(line(&offer, "clicked"), "3 of 5 people");
    let second = a.s.w.campaign_id();
    let offer = a.offer_of(&[second]).await;
    let service = finding(&offer, "service");
    assert_eq!(service["line"], "1 of 5 people, no password real");
    // Nothing that is worth a finding, unless somebody wants it.
    assert_eq!(service["chosen"], false);
}

#[tokio::test]
async fn a_polish_report_gets_polish_findings() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    a.s.all_real().await;
    let reported = json!({"at": a.s.at + TimeDelta::minutes(40)});
    let url = a.s.reported(3);
    let (status, _) = a.s.w.operator.post(&url, reported).await;
    assert_eq!(status, StatusCode::OK);
    let english = a.offer_in("en-US").await;
    assert_eq!(english, a.offer().await);
    // Of a language that SIPHON does not know, nobody hears anything.
    assert_eq!(english, a.offer_in("de-DE").await);
    let polish = a.offer_in("pl-PL").await;
    // The page around them is in English, and the findings are the same ones.
    assert_eq!(keys(&english), keys(&polish));
    assert_eq!(english["notes"], polish["notes"]);
    for tag in ["clicked", "service", "data", "reporting"] {
        assert_eq!(line(&english, tag), line(&polish, tag));
    }
    let service = finding(&polish, "service");
    assert_eq!(service["title"], "Pracownicy podali hasło do usługi „VPN”");
    let service = said(service);
    assert!(
        service
            .contains("| Kampania | Początek | Wysłane e-maile | Podało hasło | Hasło prawdziwe |"),
        "{service}"
    );
    assert!(service.contains("| 5 | 1 (20%) | 1 |"), "{service}");
    assert!(
        service.contains("Liczba osób, których hasło było prawdziwe: 1."),
        "{service}"
    );
    let reporting = said(finding(&polish, "reporting"));
    assert!(reporting.contains("| 11 minut | 40 minut |"), "{reporting}");
    assert!(
        reporting.contains("Pierwsze hasła podano, zanim ktokolwiek zgłosił wiadomość."),
        "{reporting}"
    );
    // Nothing of the English ones is left.
    for f in polish["findings"].as_array().unwrap() {
        let values = f["values"].as_object().unwrap().values();
        let values: String = values.map(|v| text(&v["markdown"]) + "\n").collect();
        let all = said(f) + &values;
        for word in [
            " the ",
            " of ",
            "Emails",
            "Campaign",
            "Started",
            "password",
            "people",
            "minutes",
            "There are",
            "Employees",
        ] {
            assert!(!all.contains(word), "{word}: {all}");
        }
    }
}

/// What a design can say in fields of its own, as in the guide.
#[tokio::test]
async fn a_report_gets_the_numbers() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    a.s.w.earlier("Parcel notice", 30).await;
    let offer = a.offer().await;
    let report = &offer["report"];
    // Nobody counts twice, and nobody knows yet who reported it.
    assert_eq!(
        report["siphon_people"],
        json!({"sent": 5, "clicked": 3, "answered": 2, "codes": 0, "gave": 1, "real": 0,
            "unsure": 0, "to_decide": 1, "reported": null, "scanned": null, "attachment": null})
    );
    let campaigns = report["siphon_campaigns"].as_array().unwrap();
    assert_eq!(campaigns.len(), 2);
    assert_eq!(campaigns[0]["name"], "Parcel notice");
    let second = &campaigns[1];
    let numbers = [
        ("sent", 5),
        ("clicked", 3),
        ("answered", 2),
        ("codes", 0),
        ("gave", 1),
        ("real", 0),
    ];
    for (field, count) in numbers {
        assert_eq!(second[field], count, "{field}: {second}");
    }
    assert_eq!(second["first_password"], "11 minutes");
    for unknown in ["reported", "first_report", "before_report"] {
        assert_eq!(second[unknown], Value::Null, "{unknown}: {second}");
    }
    // As the guide says it.
    for field in siphon_core::axiom::numbers::FIELDS {
        let value = &report[field.id];
        let one = value.get(0).unwrap_or(value);
        if let Some(object) = one.as_object() {
            let mut names: Vec<&str> = object.keys().map(String::as_str).collect();
            let sent = field.parts.iter().filter(|p| !p.is_own);
            let mut expected: Vec<&str> = sent.map(|p| p.id).collect();
            names.sort_unstable();
            expected.sort_unstable();
            assert_eq!(names, expected, "{}", field.id);
        }
    }
    let known = siphon_core::axiom::numbers::FIELDS.len();
    assert_eq!(report.as_object().unwrap().len(), known);
    let day = text(&second["started"]);
    assert!(day.parse::<chrono::NaiveDate>().is_ok(), "{day}");
    assert_eq!(second["ended"], Value::Null);
    assert_eq!(
        report["siphon_services"],
        json!([{"name": "VPN", "gave": 1, "real": 0}])
    );
    // They have fewer than five people each.
    assert_eq!(report["siphon_departments"], json!([]));

    let reported = json!({"at": a.s.at + TimeDelta::minutes(40)});
    let url = a.s.reported(3);
    let (status, _) = a.s.w.operator.post(&url, reported).await;
    assert_eq!(status, StatusCode::OK);
    let one = a.offer_of(&[a.s.w.campaign_id()]).await;
    let report = &one["report"];
    assert_eq!(report["siphon_people"]["reported"], 1);
    let only = &report["siphon_campaigns"][0];
    assert_eq!(only["reported"], 1);
    assert_eq!(only["first_report"], "40 minutes");
    assert_eq!(only["before_report"], 1);
    let polish = a.offer_in("pl").await;
    let last = &polish["report"]["siphon_campaigns"][1];
    assert_eq!(last["first_report"], "40 minut");
}

/// For the drawing in the report, and the places for its screenshots.
#[tokio::test]
async fn a_report_shows_how_the_scenario_goes() {
    let mut a = Asked::new().await;
    let id = a.s.w.campaign_id();
    let offer = a.offer_of(&[id]).await;
    let all = &offer["report"]["siphon_scenarios"];
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    let one = &all[0];
    assert_eq!(one["name"], "Remote work");
    assert_eq!(one["subject"], "How do you work best?");
    assert_eq!(one["sender"], "IT <it@acme-support.com>");
    assert!(text(&one["address"]).starts_with("https://"), "{one}");
    assert_eq!(one["end"], "People stay on the last page");
    let pages = one["pages"].as_array().unwrap();
    let short = |p: &Value| {
        let fields = p["fields"].as_array().unwrap().len();
        json!([p["name"], p["asks"], fields, p["ways"], p["goes_on"]])
    };
    let short: Vec<Value> = pages.iter().map(short).collect();
    let again = json!({"rule": "“Password” is empty", "to": 0});
    assert_eq!(
        json!(short),
        json!([
            ["Questionnaire", "3 fields", 3, [], true],
            ["Sign in", "Username, password", 2, [again], true],
            ["Explanation", "", 0, [], true],
        ])
    );
    let kept = json!([
        {"label": "User name", "kept": "The username"},
        {"label": "Password", "kept": "The password, encrypted"},
    ]);
    assert_eq!(pages[1]["fields"], kept);
    let polish = a.offer_in("pl").await;
    let one = &polish["report"]["siphon_scenarios"][0];
    assert_eq!(one["pages"][1]["ways"][0]["rule"], "„Password” jest puste");
    assert_eq!(one["pages"][1]["asks"], "Nazwa użytkownika, hasło");
    assert_eq!(one["end"], "Ostatnia strona pozostaje otwarta");

    // Rules that lead somewhere, and one that leads to a page that is gone.
    let to = |id: Uuid| json!({"do": "go_to", "stage": id});
    let of_field =
        |field: &str, test: Value, then: Value| json!({"field": field, "test": test, "then": then});
    let equals = |value: &str| json!({"is": "equals", "value": value});
    let people = json!({"is": "one_of", "value": ["HR", "IT"]});
    let rules = json!([
        {"person": "department", "test": people, "then": to(a.s.last)},
        of_field("username", equals("a.kowalska"), json!({"do": "finish"})),
        of_field("username", json!({"is": "not_empty"}), to(Uuid::new_v4())),
        of_field("password", json!({"is": "empty"}), to(a.s.questions)),
    ]);
    let sql = "UPDATE stages SET rules = $1 WHERE id = $2";
    let query = sqlx::query(sql).bind(rules).bind(a.s.sign_in);
    query.execute(&a.s.w.app.ctx.db.pool).await.unwrap();
    a.s.w
        .sql("UPDATE scenario_emails SET subject = 'Hi {{ first_name }}, {{ company.name }} asks'")
        .await;
    a.s.w
        .sql("UPDATE scenarios SET redirect_url = 'https://www.acme.com/'")
        .await;
    let offer = a.offer_of(&[id]).await;
    let one = &offer["report"]["siphon_scenarios"][0];
    // Nobody can tell from it who somebody was looking for.
    assert!(!offer.to_string().contains("a.kowalska"), "{offer}");
    assert_eq!(
        one["pages"][1]["ways"],
        json!([
            {"rule": "Department is “HR” or “IT”", "to": 3},
            {"rule": "“User name” is “…”", "to": 4},
            {"rule": "“Password” is empty", "to": 1},
        ])
    );
    assert_eq!(one["subject"], "Hi [first name], Acme asks");
    assert_eq!(one["end"], "People go to https://www.acme.com/");
    // It has no form, so nobody gets on from there.
    assert_eq!(one["pages"][2]["goes_on"], false);
}

#[tokio::test]
async fn a_campaign_in_which_nobody_did_anything() {
    let mut a = Asked::new().await;
    let offer = a.offer().await;
    assert_eq!(offer["findings"], json!([]));
    assert!(note(&offer, "Nobody opened the link"), "{offer}");
}

#[tokio::test]
async fn passwords_are_compared_and_measured_only_when_there_are_enough() {
    let mut a = Asked::new().await;
    let crowd = a.s.crowd(8).await;
    let password = |n: usize| match n {
        ..6 => format!("tiny-{n}"),
        _ => format!("a-much-longer-example-{n}"),
    };
    let mut all: Vec<Did> = (0..8)
        .map(|n| a.signs_in(crowd[n], 100, &password(n)))
        .collect();
    a.s.arrives(&all).await;
    let first = a.s.w.earlier("Parcel notice", 30).await;
    a.webmail(first).await;
    // Which one of them was real nobody knows, so nothing is said about this person.
    all = vec![a.signs_in(crowd[6], 200, "another-long-example")];
    a.s.arrives(&all).await;
    a.s.w
        .sql(
            "INSERT INTO verdicts (id, participation_id, service_id, verdict, decided_at, \
             decided_by_name) \
         SELECT DISTINCT ON (participation_id) gen_random_uuid(), participation_id, service_id, \
             'real', now() + interval '1 minute', '\\x' FROM submissions",
        )
        .await;
    let offer = a.offer().await;
    assert_eq!(
        line(&offer, "reuse"),
        "7 of 8 people whose password was real"
    );
    assert_eq!(
        line(&offer, "short"),
        "6 of 8 people whose password was real"
    );
    assert!(!note(&offer, "at least 5"), "{offer}");
    let services = said(finding(&offer, "reuse"));
    assert!(services.contains("VPN") && services.contains("Webmail"));

    // Not for the same service in two campaigns.
    a.s.w.sql("UPDATE verdicts v SET service_id = s.id FROM services s WHERE s.name = 'VPN' AND v.service_id <> s.id")
        .await;
    a.s.w
        .sql("UPDATE submissions u SET service_id = s.id FROM services s WHERE s.name = 'VPN'")
        .await;
    let offer = a.offer().await;
    assert!(!keys(&offer).contains(&"reuse".into()), "{offer}");
    assert_eq!(
        line(&offer, "short"),
        "6 of 8 people whose password was real"
    );

    // Four are not enough: it would say something about each of them.
    let few: Vec<String> = crowd[..4].iter().map(|id| format!("'{id}'")).collect();
    a.s.w
        .sql(&format!(
            "UPDATE verdicts SET verdict = 'not_real' WHERE participation_id NOT IN ({0})",
            few.join(",")
        ))
        .await;
    let offer = a.offer_of(&[a.s.w.campaign_id()]).await;
    assert!(!keys(&offer).contains(&"short".into()), "{offer}");
    assert!(note(&offer, "at least 5 people"), "{offer}");
    assert!(line(&offer, "service").contains("4 passwords real"));
}

#[tokio::test]
async fn codes_are_a_finding_of_their_own() {
    let mut a = Asked::new().await;
    let html = "<form><label>Code from the app <input name=code></label></form>";
    let fields = json!([
        {"name": "code", "label": "Code from the app", "handling": "one_time_code"},
    ]);
    a.s.w.page(2, json!({"html": html, "fields": fields})).await;
    let now = |person, typed: &[(&str, &str)]| Did {
        at: chrono::Utc::now(),
        ..a.s.typed(person, a.s.last, 0, typed)
    };
    a.s.arrives(&[
        now(0, &[("code", "123456")]),
        // They corrected it.
        now(0, &[("code", "654321")]),
        now(1, &[("code", "777777")]),
        // Sent without one.
        now(3, &[]),
    ])
    .await;
    let offer = a.offer().await;
    assert_eq!(line(&offer, "codes"), "2 of 6 people");
    // A code is not an answer to a question.
    assert_eq!(keys(&offer), ["clicked", "codes"]);
    assert!(!offer.to_string().contains("123456"), "{offer}");
}

#[tokio::test]
async fn attachments_are_a_finding_of_their_own() {
    let mut a = Asked::new().await;
    let (invoice, list) = a.s.with_files().await;
    // It is known that nobody did it.
    let nobody = a.offer().await;
    let people = &nobody["report"]["siphon_people"];
    assert_eq!([&people["scanned"], &people["attachment"]], [0, 0]);
    assert_eq!(keys(&nobody), [""; 0]);

    // Somebody who opens the file and does not go on from there.
    let only = a.s.did("attachment_opened", 1, invoice, 1100);
    a.s.arrives(&[only]).await;
    let offer = a.offer().await;
    assert_eq!(keys(&offer), ["attachment"]);
    assert_eq!(line(&offer, "attachment"), "1 of 6 people");
    assert!(note(&offer, "Nobody opened the link"), "{offer}");

    a.s.files_are_opened(invoice, list).await;
    a.s.w
        .sql(
            "UPDATE scenario_emails SET attachments = jsonb_set(attachments, '{1,name}', \
              '\"List for {{ first_name }}.pdf\"')",
        )
        .await;
    let offer = a.offer().await;
    assert_eq!(keys(&offer), ["clicked", "attachment"]);
    assert_eq!(line(&offer, "clicked"), "2 of 6 people");
    assert_eq!(line(&offer, "attachment"), "2 of 6 people");
    let found = finding(&offer, "attachment");
    let text_of = said(found);
    // Whose name it was in is nobody's business.
    for name in ["Invoice.docx", r"List for \[first name\].pdf"] {
        assert!(text_of.contains(name), "{text_of}");
    }
    let names = &found["values"]["attachments"]["text"];
    assert_eq!(names, "Invoice.docx, List for [first name].pdf");
    let report = &offer["report"];
    for numbers in [&report["siphon_people"], &report["siphon_campaigns"][0]] {
        assert_eq!([&numbers["scanned"], &numbers["attachment"]], [2, 2]);
    }
    let scenario = &report["siphon_scenarios"][0];
    assert_eq!(
        scenario["attachments"],
        "Invoice.docx, List for [first name].pdf"
    );
    let polish = a.offer_in("pl").await;
    let found = finding(&polish, "attachment");
    assert_eq!(
        found["title"],
        "Pracownicy otworzyli załącznik fałszywej wiadomości e-mail"
    );
    assert!(said(found).contains(r"List for \[imię\].pdf"), "{found}");

    // Whoever got an email without one had nothing to open.
    let earlier = a.s.w.earlier("Parcel notice", 30).await;
    a.s.w
        .sql(&format!(
            "DELETE FROM agent_events WHERE campaign_id = '{earlier}'"
        ))
        .await;
    let gone = format!("DELETE FROM participations WHERE id = '{}'", a.s.people[5]);
    a.s.w.sql(&gone).await;
    let offer = a.offer().await;
    let campaigns = &offer["report"]["siphon_campaigns"];
    assert_eq!(campaigns[0]["attachment"], Value::Null);
    assert_eq!(campaigns[1]["attachment"], 2);
    assert_eq!(line(&offer, "attachment"), "2 of 5 people");
    let table = text(&finding(&offer, "attachment")["values"]["table"]["markdown"]);
    let first = table.lines().nth(2).unwrap();
    assert!(
        first.contains("Parcel notice") && first.contains("| – |"),
        "{table}"
    );
}

#[tokio::test]
async fn reports_are_a_finding_only_when_they_came_too_late() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let enter = |after: i64| json!({"at": a.s.at + TimeDelta::seconds(after)});
    // Before the first password, which came after 700 seconds.
    let (body, url) = (enter(300), a.s.reported(3));
    let (status, _) = a.s.w.operator.post(&url, body).await;
    assert_eq!(status, StatusCode::OK);
    let offer = a.offer().await;
    assert!(!keys(&offer).contains(&"reporting".into()), "{offer}");
    assert!(note(&offer, "before the first password"), "{offer}");

    a.s.w.sql("DELETE FROM reports").await;
    let read = |when: &str| format!("UPDATE campaigns SET reports_read = {when}");
    // The mailbox was read, but not after the last password.
    for when in ["NULL", "now() - interval '1 year'"] {
        a.s.w.sql(&read(when)).await;
        let offer = a.offer().await;
        assert!(!keys(&offer).contains(&"reporting".into()), "{offer}");
        assert!(note(&offer, "no reports were entered"), "{offer}");
        // Nobody knows, so a template cannot say "0".
        for f in offer["findings"].as_array().unwrap() {
            assert_eq!(f["values"]["reported"], Value::Null, "{f}");
        }
    }
    a.s.w.sql(&read("now()")).await;
    let offer = a.offer().await;
    assert_eq!(line(&offer, "reporting"), "nobody of 5 people reported it");
    for key in ["reporting", "clicked"] {
        assert_eq!(finding(&offer, key)["values"]["reported"]["text"], "0");
    }
    assert!(said(finding(&offer, "reporting")).contains(
        "The first passwords were given before anybody reported the email. In the end it was \
         reported by 0 of 5 people."
    ));

    // Another campaign in which somebody was fast enough.
    let first = a.s.w.earlier("Parcel notice", 30).await;
    a.s.w
        .sql(&format!(
            "INSERT INTO reports (participation_id, at, entered_by_name, how) \
             SELECT id, settled_at + interval '5 minutes', '\\x', 'by_hand' \
             FROM participations WHERE campaign_id = '{first}' AND sending = 'sent' LIMIT 1"
        ))
        .await;
    let offer = a.offer().await;
    let summary = said(finding(&offer, "reporting"));
    let expected = "In 1 of 2 campaigns passwords were given before anybody reported the email.";
    assert!(summary.contains(expected), "{summary}");
    // In the one without reports there were passwords, in the one with a report there were none.
    a.s.w.sql(&read("NULL")).await;
    a.s.w
        .sql(&format!(
            "DELETE FROM submission_passwords WHERE submission_id IN (SELECT s.id \
             FROM submissions s JOIN participations p ON p.id = participation_id \
             WHERE campaign_id = '{first}')"
        ))
        .await;
    let offer = a.offer().await;
    assert!(note(&offer, "no reports were entered"), "{offer}");
    // Of one of the two campaigns nobody knows.
    assert_eq!(
        finding(&offer, "clicked")["values"]["reported"],
        Value::Null
    );
}

#[tokio::test]
async fn what_nobody_could_find_out_is_said() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    a.s.all_real().await;
    a.s.w.sql("UPDATE verdicts SET verdict = 'unsure'").await;
    let offer = a.offer().await;
    let service = finding(&offer, "service");
    assert_eq!(service["line"], "1 of 5 people, no password real, 1 unsure");
    assert_eq!(service["chosen"], true);
    let text = said(service);
    assert!(!text.contains("None of these"), "{text}");
    assert!(
        text.contains("Whether the password of 1 person was real could not be found out."),
        "{text}"
    );
    assert_eq!(service["values"]["unsure"]["text"], "1");
    a.s.w.sql("UPDATE verdicts SET verdict = 'not_real'").await;
    let offer = a.offer().await;
    let service = finding(&offer, "service");
    assert!(said(service).contains("None of these passwords was real."));
    assert_eq!(service["values"]["unsure"]["text"], "0");
}

#[tokio::test]
async fn only_answers_that_somebody_gave_are_internal_information() {
    let mut a = Asked::new().await;
    let field = |name: &str, label: &str, handling: &str| json!({"name": name, "label": label, "handling": handling});
    // Nobody gets as far as this page.
    let html = "<form><label>Your room <input name=room></label></form>";
    let fields = json!([field("room", "Your room", "keep")]);
    a.s.w.page(2, json!({"html": html, "fields": fields})).await;
    a.s.everything().await;
    let offer = a.offer().await;
    let asked = text(&finding(&offer, "data")["values"]["questions"]["text"]);
    assert!(asked.contains("How many days"), "{asked}");
    assert!(!asked.contains("Your room"), "{asked}");

    // The first of two pages of a sign-in asks only for the username.
    let user = field("days", "Email address", "username");
    a.asks(json!([user])).await;
    let offer = a.offer().await;
    assert!(!keys(&offer).contains(&"data".into()), "{offer}");
    a.asks(json!([user, field("device", "Your device", "keep")]))
        .await;
    let offer = a.offer().await;
    let asked = &finding(&offer, "data")["values"]["questions"]["text"];
    assert_eq!(asked, "Your device");
}

#[tokio::test]
async fn two_offers_beside_each_other_say_nothing_about_one_person() {
    let mut a = Asked::new().await;
    let crowd = a.s.crowd(40).await;
    for (n, person) in crowd.iter().enumerate() {
        let department = ["Production", "Transport"][n % 2];
        let email = format!("n{n}@acme.com");
        a.known(*person, json!({"email": email, "department": department}))
            .await;
    }
    let all: Vec<Did> = crowd[..20]
        .iter()
        .map(|p| a.signs_in(*p, 100, "tiny"))
        .collect();
    a.s.arrives(&all).await;
    let first = a.s.w.earlier("Parcel notice", 30).await;
    let second = a.s.w.campaign_id();
    a.s.w
        .sql(&format!(
            "INSERT INTO verdicts (id, participation_id, service_id, verdict, decided_at, \
             decided_by_name) SELECT gen_random_uuid(), s.participation_id, s.service_id, \
             CASE WHEN p.campaign_id = '{second}' OR p.id = (SELECT min(x.participation_id::text) \
                 FROM submissions x JOIN participations y ON y.id = x.participation_id \
                 WHERE y.campaign_id = '{first}')::uuid THEN 'real' ELSE 'not_real' END, \
             now(), '\\x' FROM submissions s JOIN participations p ON p.id = s.participation_id"
        ))
        .await;
    let offer = a.offer_of(&[second]).await;
    let departments = |offer: &Value| said(finding(offer, "clicked"));
    assert!(departments(&offer).contains("| Production | 20 |"));
    assert!(keys(&offer).contains(&"short".into()), "{offer}");
    // Of the first campaign one password was real. Whose it was, the difference would say.
    let offer = a.offer_of(&[first, second]).await;
    assert!(departments(&offer).contains("| Production | 20 |"));
    assert!(!keys(&offer).contains(&"short".into()), "{offer}");
    assert!(note(&offer, "at least 5 people"), "{offer}");
    // And now only one person of each department was in it.
    a.s.w
        .sql(&format!(
            "DELETE FROM participations WHERE campaign_id = '{first}' \
             AND person_id NOT IN ('{}', '{}')",
            crowd[0], crowd[1]
        ))
        .await;
    let offer = a.offer_of(&[first, second]).await;
    let clicked = departments(&offer);
    assert!(
        !clicked.contains("Production") && !clicked.contains("Transport"),
        "{clicked}"
    );
}

#[tokio::test]
async fn small_departments_are_put_together() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let offer = a.offer().await;
    // Three departments, and the largest one has two people.
    let text_of = |offer: &Value| said(finding(offer, "clicked"));
    assert!(!offer.to_string().contains("Finance"), "{offer}");
    assert!(!text_of(&offer).contains("Department"), "{offer}");

    let crowd = a.s.crowd(80).await;
    for (n, person) in crowd.iter().enumerate() {
        let department = match n {
            // Not as most of them have it.
            0 => "PRODUCTION",
            1..40 => "Production",
            40..76 => "Transport",
            _ => "Board",
        };
        let email = format!("n{n}@acme.com");
        a.known(*person, json!({"email": email, "department": department}))
            .await;
    }
    let visits: Vec<Did> = crowd[..20]
        .iter()
        .chain(&crowd[70..])
        .map(|p| Did {
            at: a.s.at + TimeDelta::seconds(500),
            ..Did::new("visited", *p, a.s.questions)
        })
        .collect();
    a.s.arrives(&visits).await;
    let offer = a.offer().await;
    let clicked = text_of(&offer);
    assert!(
        clicked.contains("| Production | 40 | 20 (50%) |"),
        "{clicked}"
    );
    assert!(
        clicked.contains("| Transport | 36 | 6 (17%) |"),
        "{clicked}"
    );
    assert!(
        clicked.contains("others, put together | 9 | 7 (78%) |"),
        "{clicked}"
    );
    let polish = a.offer_in("pl-PL").await;
    let clicked = text_of(&polish);
    assert!(
        clicked.contains("| Transport | 36 | 6 (17%) |"),
        "{clicked}"
    );
    assert!(clicked.contains("| Pozostałe działy ("), "{clicked}");
    // The numbers for the report know no more of them.
    let of = |offer: &Value| offer["report"]["siphon_departments"].clone();
    assert_eq!(
        of(&offer)[0],
        json!({"name": "Production", "sent": 40, "clicked": 20, "gave": 0})
    );
    assert_eq!(of(&offer)[2]["sent"], 9);
    assert_eq!(of(&offer).as_array().unwrap().len(), 3);
    assert!(text(&of(&polish)[2]["name"]).starts_with("Pozostałe działy"));
    for small in ["Board", "Finance", "finance", "Sales"] {
        assert!(!offer.to_string().contains(small), "{small}: {offer}");
    }
}

#[tokio::test]
async fn no_name_leaves_this_way() {
    let mut a = Asked::new().await;
    let secret = "Ω-example-of-a-secret-Ж";
    for (n, person) in a.s.people.clone().into_iter().enumerate() {
        a.known(
            person,
            json!({"email": format!("qqmail{n}@acme.com"), "first_name": format!("Qqfirst{n}"),
                "last_name": format!("Qqlast{n}"), "position": "Qqposition",
                "department": "Qqdepartment"}),
        )
        .await;
    }
    let mut all = Vec::new();
    for n in 0..6 {
        let answers = [("days", "Qqanswer"), ("missing", "Qqfree")];
        all.push(a.s.typed(n, a.s.questions, 60, &answers));
        let typed = [("username", "Qquser"), ("password", secret)];
        all.push(a.s.typed(n, a.s.sign_in, 90, &typed));
    }
    a.s.arrives(&all).await;
    a.s.all_real().await;
    let project = Uuid::new_v4();
    let offer = a.offer().await;
    // All that can be offered, except what nobody was asked for.
    assert_eq!(offer["findings"].as_array().unwrap().len(), 3, "{offer}");
    let addresses = [
        "/me".to_string(),
        "/engagements".into(),
        a.url(),
        format!("/projects/{project}/findings"),
    ];
    for address in &addresses {
        let sent = a.axiom.sign(Method::GET, address, Vec::new());
        let (status, body) = a.axiom.send(sent).await;
        assert_eq!(status, StatusCode::OK, "{address}");
        let body = String::from_utf8(body).unwrap();
        // The department is large enough to be named.
        let body = body.replace("Qqdepartment", "");
        for never in ["Qq", "qq", "Ω", "Ж", "example-of", "Kowalska"] {
            assert!(!body.contains(never), "{never} in {address}: {body}");
        }
    }
}

#[tokio::test]
async fn names_stand_in_the_texts_as_somebody_typed_them() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let strange = "{{ 7*7 }} <script>a|b</script> # x_y";
    for table in ["services", "campaigns", "companies", "engagements"] {
        let sql = format!("UPDATE {table} SET name = $1");
        let pool = &a.s.w.app.ctx.db.pool;
        let done = sqlx::query(&sql).bind(strange).execute(pool).await;
        assert!(done.unwrap().rows_affected() > 0);
    }
    let label = "# 1. {{ 7*7 }}\n<b>a|b</b>";
    a.asks(json!([{"name": "days", "label": label, "handling": "keep"}]))
        .await;
    for person in a.s.people.clone() {
        let email = format!("{person}@acme.com");
        a.known(person, json!({"email": email, "department": strange}))
            .await;
    }
    let crowd = a.s.crowd(5).await;
    a.s.arrives(&[Did::new("visited", crowd[0], a.s.questions)])
        .await;
    let offer = a.offer().await;
    let escaped = r"\{\{ 7\*7 }} \<script\>a\|b\</script\> # x\_y";
    let service = finding(&offer, "service");
    // Not Markdown, but a design can treat it so.
    let plain = "{ { 7*7 }} <script>a|b</script> # x_y";
    assert_eq!(
        service["title"],
        format!("Employees gave their password for \"{plain}\"")
    );
    assert_eq!(service["data"]["affected_components"], json!([plain]));
    assert_eq!(service["values"]["service"]["text"], plain);
    assert_eq!(service["values"]["service"]["markdown"], escaped);
    assert!(said(service).contains(&format!("| {escaped} |")), "{offer}");
    let question = r"- \# 1. \{\{ 7\*7 }} \<b\>a\|b\</b\>";
    let data = said(finding(&offer, "data"));
    assert!(data.contains(question), "{data}");
    let clicked = said(finding(&offer, "clicked"));
    assert!(clicked.contains(&format!("| {escaped} | 5 |")), "{clicked}");
    // Nowhere anything that a report would work out.
    assert!(!offer.to_string().contains("{{"), "{offer}");
}

#[tokio::test]
async fn each_finding_has_all_values_for_templates() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    a.s.w
        .sql(&format!(
            "INSERT INTO reports (participation_id, at, entered_by_name, how) \
         VALUES ('{}', now(), '\\x', 'by_hand')",
            a.s.people[3]
        ))
        .await;
    let offer = a.offer().await;
    let known = siphon_core::axiom::texts::PLACEHOLDERS;
    for f in offer["findings"].as_array().unwrap() {
        let tag = text(&f["tag"]);
        let tag = tag.strip_prefix("siphon:").unwrap();
        let mut expected: Vec<&str> = known
            .iter()
            .filter(|p| p.only.is_none_or(|only| only == tag))
            .map(|p| p.name)
            .collect();
        expected.sort_unstable();
        let values = f["values"].as_object().unwrap();
        let mut names: Vec<&str> = values.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, expected, "{tag}");
        for (name, value) in values {
            assert!(!text(&value["markdown"]).is_empty(), "{tag}: {name}");
            let in_a_line = value["text"].as_str();
            assert!(in_a_line.is_none_or(|t| !t.is_empty() && !t.contains('\n')));
        }
    }
}

#[tokio::test]
async fn only_what_somebody_may_see_here() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let (status, list) = a.axiom.get("/engagements").await;
    assert_eq!(status, StatusCode::OK);
    let campaign = a.s.w.campaign_id();
    assert_eq!(list[0]["id"], json!(a.s.w.engagement));
    assert_eq!(list[0]["company"]["name"], "Acme");
    assert_eq!(list[0]["campaigns"][0]["id"], json!(campaign));
    assert_eq!(list[0]["campaigns"][0]["name"], "Remote work");
    assert!(list[0]["campaigns"][0]["started_at"].is_string());
    // One without a started campaign, and one of another company.
    let app = &a.s.w.app;
    app.engagement(a.s.w.company).await;
    let other = app.company("Other").await;
    let theirs = app.engagement(other).await;
    let foreign = a.s.w.earlier("Foreign", 3).await;
    a.s.w
        .sql(&format!(
            "UPDATE campaigns SET engagement_id = '{theirs}' WHERE id = '{foreign}'"
        ))
        .await;
    let (_, list) = a.axiom.get("/engagements").await;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert!(!list.to_string().contains("Foreign"), "{list}");
    let theirs = format!("/engagements/{theirs}/findings");
    let mine = a.url();
    for wrong in [
        theirs.clone(),
        format!("{theirs}?campaigns={foreign}"),
        format!("{mine}?campaigns={foreign}"),
        format!("{mine}?campaigns={campaign},{foreign}"),
        format!("{mine}?campaigns={}", Uuid::new_v4()),
        format!("{mine}?campaigns=nothing"),
        format!("/engagements/{}/findings", Uuid::new_v4()),
    ] {
        let (status, v) = a.axiom.get(&wrong).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{wrong}: {v}");
    }

    // An administrator without a role there, who is signed in in admin mode at the same time.
    let mut boss = a.axiom.colleague("boss");
    let (name, password) = a.s.w.app.user(true).await;
    let mut browser = a.s.w.app.confirmed(&name, &password).await;
    let enable = "/api/v1/users/self/admin/enable";
    assert!(browser.post(enable, json!({})).await.0.is_success());
    let code = signed::new_code(&mut browser).await;
    let done = boss.post("/connection", json!({"code": code})).await;
    assert_eq!(done.0, StatusCode::OK);
    assert_eq!(boss.get("/engagements").await, (StatusCode::OK, json!([])));
    assert_eq!(boss.get(&mine).await.0, StatusCode::NOT_FOUND);

    // Nobody without a connection, and nothing any more when the role is gone.
    let mut nobody = a.axiom.colleague("nobody");
    let project = format!("/projects/{}/findings", Uuid::new_v4());
    for address in ["/engagements", &mine, &project] {
        let (status, v) = nobody.get(address).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{address}: {v}");
        assert_eq!(v["code"], "axiom-not-connected", "{v}");
    }
    a.s.w
        .sql(&format!(
            "DELETE FROM company_members WHERE user_id = '{}'",
            a.member.id
        ))
        .await;
    assert_eq!(a.axiom.get(&mine).await.0, StatusCode::NOT_FOUND);
    assert_eq!(a.axiom.get("/engagements").await.1, json!([]));
}

#[tokio::test]
async fn siphon_remembers_which_findings_are_in_a_project() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let project = Uuid::new_v4();
    let url = format!("/projects/{project}/findings");
    assert_eq!(a.axiom.get(&url).await, (StatusCode::OK, json!([])));
    let made = json!({"engagement": a.s.w.engagement, "key": "clicked",
        "finding": Uuid::new_v4(), "project": "ACME {{ 2026 }}"});
    let (status, v) = a.axiom.post(&url, made.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    // The answer got lost, and the page says it again.
    let (status, _) = a.axiom.post(&url, made.clone()).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, list) = a.axiom.get(&url).await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["key"], "clicked");
    assert_eq!(list[0]["finding"], made["finding"]);
    assert_eq!(list[0]["engagement"], json!(a.s.w.engagement));
    assert!(list[0]["created"].is_string());
    let another = format!("/projects/{}/findings", Uuid::new_v4());
    assert_eq!(a.axiom.get(&another).await.1, json!([]));

    // Who did it is in the audit log of SIPHON, once.
    let mut admin = a.s.w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=engagement").await;
    let log = log["results"].as_array().unwrap().iter();
    let mine: Vec<&Value> = log
        .filter(|e| e["type"] == "engagement.finding_created")
        .collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["actor_name"], json!(a.member.name));
    let data = mine[0]["data"].to_string();
    assert!(data.contains("ACME {{ 2026 }}"), "{data}");
    assert!(data.contains("Employees opened the link"), "{data}");

    for (field, wrong) in [
        ("key", json!("nothing")),
        ("key", json!(7)),
        ("key", json!(format!("service:{}", Uuid::new_v4()))),
        ("finding", json!("nothing")),
        ("project", json!("x".repeat(1000))),
    ] {
        let mut body = made.clone();
        body[field] = wrong.clone();
        let (status, v) = a.axiom.post(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field} {wrong}: {v}");
        assert!(v[field].is_array(), "{field}: {v}");
    }
    let mut body = made.clone();
    body["engagement"] = json!(Uuid::new_v4());
    assert_eq!(a.axiom.post(&url, body).await.0, StatusCode::NOT_FOUND);
    let (status, _) = a.axiom.get("/projects/nothing/findings").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Somebody of another company learns nothing of it, and cannot write there.
    let app = &a.s.w.app;
    let other = app.company("Other").await;
    let stranger = app.member_without_mfa(other, &["operator"]).await;
    let mut there = a.axiom.colleague("stranger");
    there.connect(app, &stranger).await;
    assert_eq!(there.get(&url).await, (StatusCode::OK, json!([])));
    assert_eq!(there.post(&url, made).await.0, StatusCode::NOT_FOUND);
    // Without the engagement nothing is left of it.
    a.s.w.sql("DELETE FROM agent_serves").await;
    a.s.w.sql("DELETE FROM engagements").await;
    assert_eq!(a.axiom.get(&url).await, (StatusCode::OK, json!([])));
}

#[tokio::test]
async fn twelve_large_campaigns_become_findings_in_seconds() {
    let mut a = Asked::new().await;
    a.s.everything().await;
    let ids = a.s.crowd(10_000).await;
    let ctx = a.s.w.app.ctx.clone();
    let answers = json!([
        {"name": "username", "label": "User name", "handling": "username", "value": "someone"},
        {"name": "password", "label": "Password", "handling": "password", "value": null},
    ]);
    let looks = json!({"length": 9, "kinds":
        {"lower": true, "upper": false, "digits": true, "others": false}});
    let events: Vec<Uuid> = ids.iter().map(|_| Uuid::new_v4()).collect();
    sqlx::query(
        "WITH e AS (INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, \
                 person_id, stage_id, test, kind, at, sealed, opened_at) \
             SELECT event, $3, 1000 + n, $4, $5, id, $6, false, 'submitted', $7, '\\x', now() \
             FROM unnest($1::uuid[], $2::uuid[]) WITH ORDINALITY t (id, event, n)), \
         s AS (INSERT INTO submissions (id, participation_id, stage_id, service_id, answers) \
             SELECT event, id, $6, (SELECT id FROM services LIMIT 1), $8 \
             FROM unnest($1::uuid[], $2::uuid[]) t (id, event)) \
         INSERT INTO submission_passwords (submission_id, position, same, looks, password) \
         SELECT event, 1, event, $9, '\\x' FROM unnest($2::uuid[]) event",
    )
    .bind(&ids)
    .bind(&events)
    .bind(a.s.w.agent)
    .bind(a.s.w.engagement)
    .bind(a.s.w.campaign_id())
    .bind(a.s.sign_in)
    .bind(a.s.at + TimeDelta::minutes(5))
    .bind(ctx.cipher.enc_json(&answers).unwrap())
    .bind(ctx.cipher.enc_json(&looks).unwrap())
    .execute(&ctx.db.pool)
    .await
    .unwrap();
    for days in 1..=11 {
        a.s.w.earlier(&format!("Number {days}"), days).await;
    }
    a.s.all_real().await;
    a.s.w.sql("ANALYZE").await;
    let begun = Instant::now();
    let offer = a.offer().await;
    let took = begun.elapsed();
    println!("12 campaigns in {took:?}");
    assert_eq!(
        line(&offer, "short"),
        "10000 of 10001 people whose password was real"
    );
    // The release build needs a fraction of this.
    let limit = if cfg!(debug_assertions) { 60 } else { 10 };
    assert!(took < Duration::from_secs(limit), "{took:?}");
    assert!(!offer.to_string().contains(EXAMPLE));
}

/// Their first and last characters can be the same by chance.
#[tokio::test]
async fn nobody_says_that_passwords_are_the_same_without_having_them() {
    let mut a = Asked::new().await;
    a.s.w.leave_passwords_out().await;
    let crowd = a.s.crowd(8).await;
    let password = |n: usize| {
        if n < 6 {
            "tiny-1"
        } else {
            "a-much-longer-example"
        }
    };
    let all = (0..8).map(|n| Did {
        at: Utc::now(),
        ..a.signs_in(crowd[n], 100, password(n))
    });
    let all: Vec<Did> = all.collect();
    a.s.arrives(&all).await;
    let first = a.s.w.earlier("Parcel notice", 30).await;
    a.webmail(first).await;
    a.s.all_real().await;
    let offer = a.offer().await;
    assert!(!keys(&offer).contains(&"reuse".into()), "{offer}");
    // This is known of each.
    assert_eq!(
        line(&offer, "short"),
        "6 of 8 people whose password was real"
    );
    assert!(!offer.to_string().contains("***"), "{offer}");
}

/// The documentation on the website has the same tables, for people who make designs and templates:
/// https://siphon.securitybuffor.com/docs/axiom/numbers/. They are in the repository SIPHON-website.
#[test]
fn the_reference_has_every_field_and_placeholder() {
    use std::fmt::Write;
    let mut now = String::from(
        "# Fields and placeholders for AXIOM\n\n\
         Written by the test `the_reference_has_every_field_and_placeholder` with \
         `SIPHON_UPDATE_REFERENCE=1`. After a change, change\nthe tables in the documentation, too: \
         `content/docs/axiom/numbers.md` and `texts.md` in SIPHON-website.\n\n\
         ## Fields\n",
    );
    for f in siphon_core::axiom::numbers::FIELDS {
        write!(
            now,
            "\n### {}\n\n| Field in it | Type | |\n|---|---|---|\n",
            f.id
        )
        .unwrap();
        for part in f.parts {
            writeln!(now, "| `{}` | {} | {} |", part.id, part.kind, part.means).unwrap();
            for inner in part.parts {
                let id = format!("{}.{}", part.id, inner.id);
                writeln!(now, "| `{id}` | {} | {} |", inner.kind, inner.means).unwrap();
                for last in inner.parts {
                    writeln!(
                        now,
                        "| `{id}.{}` | {} | {} |",
                        last.id, last.kind, last.means
                    )
                    .unwrap();
                }
            }
        }
    }
    now += "\n## Placeholders\n\n| Placeholder | | Only in |\n|---|---|---|\n";
    for p in siphon_core::axiom::texts::PLACEHOLDERS {
        let only = p.only.map(|tag| format!("`siphon:{tag}`"));
        writeln!(
            now,
            "| `%{}%` | {} | {} |",
            p.name,
            p.means,
            only.unwrap_or_default()
        )
        .unwrap();
    }
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/axiom_reference.md");
    if std::env::var_os("SIPHON_UPDATE_REFERENCE").is_some() {
        std::fs::write(file, &now).unwrap();
    }
    let kept = std::fs::read_to_string(file).unwrap_or_default();
    assert_eq!(kept, now, "run this test with SIPHON_UPDATE_REFERENCE=1");
}
