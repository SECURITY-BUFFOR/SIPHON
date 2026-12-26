//! The campaigns of a company side by side.

use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use uuid::Uuid;

mod common;
// Not in `common`: the agent's tests use that, too, and read no Excel files.
#[path = "common/files.rs"]
mod files;
use common::ready::text;
use common::sent::{EXAMPLE, Sent};
use files::{Book, number};

/// What was known of a person at the start of a campaign.
async fn known(s: &Sent, campaign: Uuid, place: usize, person: Value) {
    let mut whole = json!({"email": "", "first_name": "", "last_name": "", "department": "",
        "position": "", "extra": {}});
    for (field, value) in person.as_object().unwrap() {
        whole[field] = value.clone();
    }
    let link = json!({"token": Token::random().to_string(), "person": whole});
    let id = "SELECT person_id FROM participations WHERE id = $1";
    let id: Uuid = sqlx::query_scalar(id)
        .bind(s.people[place])
        .fetch_one(&s.w.app.ctx.db.pool)
        .await
        .unwrap();
    let sql = "UPDATE participations SET data = $1 WHERE campaign_id = $2 AND person_id = $3";
    let done = sqlx::query(sql)
        .bind(s.w.app.ctx.cipher.enc_json(&link).unwrap())
        .bind(campaign)
        .bind(id)
        .execute(&s.w.app.ctx.db.pool)
        .await;
    assert_eq!(done.unwrap().rows_affected(), 1);
}

fn url(s: &Sent) -> String {
    format!("/api/v1/companies/{}/results", s.w.company)
}

/// This campaign, and one a month before in which nobody has reported the email and nothing is
/// decided yet.
async fn two() -> (Sent, Uuid) {
    let mut s = Sent::new().await;
    s.everything().await;
    let first = s.w.earlier("Parcel notice", 30).await;
    s.all_real().await;
    s.w.sql(&format!(
        "DELETE FROM verdicts USING participations p WHERE p.id = participation_id \
             AND p.campaign_id = '{first}'"
    ))
    .await;
    let reported = json!({"at": s.at + TimeDelta::minutes(40)});
    let (status, _) = s.w.operator.post(&s.reported(3), reported).await;
    assert_eq!(status, StatusCode::OK);
    (s, first)
}

#[tokio::test]
async fn campaigns_stand_side_by_side_with_their_own_numbers() {
    let (mut s, first) = two().await;
    // The same departments, written in another way, and one that is gone now.
    for (place, department) in [(1, "FINANCE"), (2, " fiNance "), (3, "Board")] {
        let email = format!("p{place}@acme.com");
        known(
            &s,
            first,
            place,
            json!({"email": email, "department": department}),
        )
        .await;
    }
    let url = url(&s);
    let v = s.get(&url).await;
    let campaigns = v["campaigns"].as_array().unwrap();
    // The first one was first.
    assert_eq!(campaigns[0]["name"], "Parcel notice");
    assert_eq!(campaigns[0]["id"], json!(first));
    assert_eq!(campaigns[0]["engagement"]["id"], json!(s.w.engagement));
    assert_eq!(campaigns.len(), 2);
    for c in campaigns {
        let of = format!("/api/v1/campaigns/{}", text(&c["id"]));
        let results = s.get(&format!("{of}/results")).await;
        let pace = s.get(&format!("{of}/pace")).await;
        for key in ["sent", "clicked", "password", "real"] {
            let mut steps = results["steps"].as_array().unwrap().iter();
            let step = steps.find(|step| step["key"] == key).unwrap();
            assert_eq!(c[key], step["people"], "{key}");
        }
        assert_eq!(c["reported"], results["reported"]);
        assert_eq!(c["first_report"], pace["first_report"]);
        assert_eq!(c["to_decide"], results["to_decide"]);
    }
    assert_eq!(
        (&campaigns[0]["real"], &campaigns[1]["real"]),
        (&json!(0), &json!(1))
    );
    assert_eq!(campaigns[0]["first_report"], Value::Null);
    assert_eq!(campaigns[1]["first_report"], 2400);

    let departments = v["departments"].as_array().unwrap();
    let names: Vec<&Value> = departments.iter().map(|d| &d["name"]).collect();
    // As the newest one writes them, and those without one at the end.
    assert_eq!(
        names[..3],
        [&json!("Board"), &json!("Finance"), &json!("Sales")]
    );
    assert_eq!(names[3], &Value::Null);
    let at = |d: usize, c: usize| &departments[d]["campaigns"][c];
    // Who is not there has no share, which is not the same as nobody.
    assert_eq!((&at(0, 0)["clicked"], at(0, 1)), (&json!(1), &Value::Null));
    assert_eq!(
        (&at(1, 0)["sent"], &at(1, 1)["sent"]),
        (&json!(2), &json!(2))
    );
    assert_eq!(at(1, 1)["password"], 0);
    // The email to one of them was refused.
    assert_eq!(
        (&at(2, 1)["sent"], &at(2, 1)["reported"]),
        (&json!(1), &json!(1))
    );
}

#[tokio::test]
async fn people_are_found_again_by_their_address() {
    let (mut s, first) = two().await;
    let married = json!({"email": "Anna@ACME.com", "first_name": "Anna", "last_name": "Before",
        "department": "Sales"});
    known(&s, first, 0, married).await;
    let url = url(&s);
    let v = s.get(&url).await;
    // Whether the passwords were real does not matter.
    let again = &v["again"];
    assert_eq!(again["total"], 1);
    let anna = &again["people"][0];
    assert_eq!(anna["email"], "anna@acme.com");
    // What is known of her now.
    assert_eq!(anna["last_name"], "Kowalska");
    assert_eq!(anna["of"], 2);
    let given = anna["campaigns"].as_array().unwrap();
    assert_eq!(given[0]["id"], json!(first));
    assert_eq!(given[1]["participation"], json!(s.people[0]));
    assert_eq!(given.len(), 2);
    assert!(!v.to_string().contains(EXAMPLE));

    // One campaign more, to which she was not invited.
    let third = s.w.earlier("Payroll", 60).await;
    s.w.sql(&format!(
        "DELETE FROM participations WHERE campaign_id = '{third}' AND person_id = \
             (SELECT person_id FROM participations WHERE id = '{}')",
        s.people[0]
    ))
    .await;
    let v = s.get(&url).await;
    assert_eq!(v["campaigns"].as_array().unwrap().len(), 3);
    assert_eq!(v["again"]["people"][0]["of"], 2);
    // With one campaign nobody can do anything again.
    let v = s.get(&format!("{url}?campaigns={first}")).await;
    assert_eq!(v["again"]["total"], 0);
    assert_eq!(v["campaigns"].as_array().unwrap().len(), 1);
    assert_eq!(v["available"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn only_started_campaigns_of_this_company_are_compared() {
    let mut s = Sent::new().await;
    let url = url(&s);
    let mut made = vec![s.w.campaign_id()];
    for n in 1..=7 {
        made.push(s.w.earlier(&format!("Number {n}"), n).await);
    }
    let draft = s.w.earlier("Draft", 1).await;
    s.w.sql(&format!(
        "UPDATE campaigns SET started_at = NULL, begins = NULL, version_since = NULL, \
             link_origin = NULL, paused_at = NULL, paused_why = NULL WHERE id = '{draft}'"
    ))
    .await;
    let v = s.get(&url).await;
    // Without a choice the last six.
    let ids = |v: &Value| -> Vec<Value> {
        let all = v["campaigns"].as_array().unwrap().iter();
        all.map(|c| c["id"].clone()).collect()
    };
    let last: Vec<Value> = made[..6].iter().rev().map(|id| json!(id)).collect();
    assert_eq!(ids(&v), last);
    let available = v["available"].as_array().unwrap();
    assert_eq!(available.len(), 8);
    assert_eq!(available[0]["id"], json!(made[0]));
    // The order of the choice does not matter, and neither does something twice.
    let chosen = format!("{url}?campaigns={},{},{0}", made[1], made[7]);
    assert_eq!(ids(&s.get(&chosen).await), [json!(made[7]), json!(made[1])]);

    let other = s.w.app.company("Other").await;
    let theirs = s.w.app.engagement(other).await;
    let foreign = made.pop().unwrap();
    s.w.sql(&format!(
        "UPDATE campaigns SET engagement_id = '{theirs}' WHERE id = '{foreign}'"
    ))
    .await;
    let many: Vec<String> = (0..13).map(|_| Uuid::new_v4().to_string()).collect();
    for wrong in [
        foreign.to_string(),
        draft.to_string(),
        Uuid::new_v4().to_string(),
        "nothing".into(),
        many.join(","),
    ] {
        let (status, v) = s.viewer.get(&format!("{url}?campaigns={wrong}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}: {v}");
        assert!(v["campaigns"].is_array(), "{v}");
        assert!(!v.to_string().contains("Number"), "{v}");
    }
    let mut stranger = s.w.app.member(other, &["reviewer", "operator"]).await;
    assert_eq!(stranger.get(&url).await.0, StatusCode::NOT_FOUND);
    let body = json!({"format": "xlsx"});
    let (status, _) = stranger.post(&format!("{url}/export"), body).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A company without any.
    let v = stranger
        .get(&format!("/api/v1/companies/{other}/results"))
        .await;
    assert_eq!(v.0, StatusCode::OK);
    assert_eq!(v.1["campaigns"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn two_campaigns_with_the_same_name_can_be_told_apart() {
    let (mut s, first) = two().await;
    s.w.earlier("Payroll", 60).await;
    s.w.sql(&format!(
        "UPDATE campaigns SET name = 'Remote work' WHERE id = '{first}'"
    ))
    .await;
    let url = url(&s);
    let v = s.get(&url).await;
    let started = "SELECT max(started_at) FROM campaigns";
    let started: DateTime<Utc> = sqlx::query_scalar(started)
        .fetch_one(&s.w.app.ctx.db.pool)
        .await
        .unwrap();
    let zone = chrono_tz::Europe::Warsaw;
    let day = |days| {
        (started - TimeDelta::days(days))
            .with_timezone(&zone)
            .format("%-d %B %Y")
    };
    let labels: Vec<String> = [30, 0]
        .map(|days| format!("Remote work ({})", day(days)))
        .into();
    let campaigns = v["campaigns"].as_array().unwrap();
    assert_eq!(campaigns[0]["label"], "Payroll");
    assert_eq!(campaigns[1]["label"], json!(labels[0]));
    assert_eq!(campaigns[2]["label"], json!(labels[1]));
    assert_eq!(
        v["again"]["people"][0]["campaigns"][1]["label"],
        json!(labels[0])
    );

    let json = [("content-type", "application/json")];
    let body = json!({"format": "xlsx"}).to_string().into_bytes();
    let url = format!("{url}/export");
    let sent = s.viewer.send(Method::POST, &url, body, &json).await;
    let book = Book::of(&sent.1);
    let which = book.table("Gave a password again")[0]["Which"].to_string();
    assert_eq!(which, format!("Payroll, {}", labels.join(", ")));
    let departments = book.table("Departments");
    assert_eq!(departments[1]["Campaign"].to_string(), labels[0]);
}

/// Whoever tries something twice on one day gives it the same name again.
#[tokio::test]
async fn campaigns_of_one_day_with_the_same_name_can_be_told_apart() {
    let (mut s, _) = two().await;
    s.w.sql(
        "UPDATE campaigns SET name = 'Test', started_at = CASE WHEN name = 'Remote work' \
         THEN '2026-11-03 10:15Z' ELSE '2026-11-03 07:05Z'::timestamptz END",
    )
    .await;
    let v = s.get(&url(&s)).await;
    let labels = [&v["campaigns"][0]["label"], &v["campaigns"][1]["label"]];
    assert_eq!(
        labels,
        [
            "Test (3 November 2026, 08:05)",
            "Test (3 November 2026, 11:15)"
        ]
    );
}

#[tokio::test]
async fn the_file_of_a_comparison_has_everything_of_each_campaign() {
    let (mut s, first) = two().await;
    let url = format!("{}/export", url(&s));
    let json = [("content-type", "application/json")];
    let mut file = async |body: Value| {
        let sent = s
            .viewer
            .send(Method::POST, &url, body.to_string().into_bytes(), &json);
        let (status, data, headers) = sent.await;
        let name = headers
            .get("content-disposition")
            .map(|n| n.to_str().unwrap().to_string());
        (status, data, name.unwrap_or_default())
    };
    let (status, data, name) = file(json!({"format": "xlsx"})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(name.contains("results"), "{name}");
    let book = Book::of(&data);
    assert!(!book.raw.contains(EXAMPLE));
    let mut sheets: Vec<&str> = book.sheets.keys().map(String::as_str).collect();
    sheets.sort_unstable();
    let all = [
        "Answers",
        "Automatic visits",
        "Campaigns",
        "Choices",
        "Departments",
        "Events",
        "Forms",
        "Gave a password again",
        "Pages",
        "Passwords",
        "People",
        "Services",
        "Summary",
    ];
    assert_eq!(sheets, all);
    // Each row says of which campaign it is.
    for sheet in [
        "People",
        "Forms",
        "Answers",
        "Passwords",
        "Events",
        "Choices",
    ] {
        let rows = book.table(sheet);
        for campaign in ["Parcel notice", "Remote work"] {
            let of = rows.iter().filter(|r| r["Campaign"] == *campaign);
            assert!(of.count() > 0, "{sheet}: {campaign}");
        }
        let names = book.rows(sheet)[0].iter().map(ToString::to_string);
        let names: Vec<String> = names.collect();
        assert_eq!(names[..2], ["Campaign", "Engagement"], "{sheet}");
        let once: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(once.len(), names.len(), "{sheet}: {names:?}");
    }
    let forms = book.table("Forms");
    let mut given = forms.iter().filter(|f| f["User name"] == "akowalska");
    let given = given.next().unwrap();
    assert_eq!(
        given["Password"].to_string(),
        "e••••••••••••1 (14 characters)"
    );
    assert_eq!(number(&book.table("Passwords")[0]["Length"]), 14.0);
    let hidden = "First and last character, and how long it is";
    assert_eq!(book.says("Passwords"), hidden);
    let campaigns = book.table("Campaigns");
    assert_eq!(campaigns[0]["Campaign"].to_string(), "Parcel notice");
    assert_eq!(number(&campaigns[1]["Sent"]), 5.0);
    assert_eq!(number(&campaigns[1]["Share that reported"]), 0.2);
    assert_eq!(campaigns[1]["First report after"].to_string(), "40 minutes");
    let again = &book.table("Gave a password again")[0];
    assert_eq!(again["Email"].to_string(), "anna@acme.com");
    assert_eq!(again["Which"].to_string(), "Parcel notice, Remote work");
    assert!(book.says("Please note").contains("not equally hard"));

    // Without names, and of one campaign only.
    let one = json!({"format": "xlsx", "names": false, "campaigns": [first]});
    let book = Book::of(&file(one).await.1);
    for sheet in ["Gave a password again", "People", "Forms", "Events"] {
        assert!(!book.sheets.contains_key(sheet), "{sheet}");
    }
    assert!(!book.raw.contains("•"));
    assert!(!book.raw.contains("Kowalska") && !book.raw.contains("Finance"));
    assert_eq!(book.table("Departments").len(), 1);
    let (status, data, name) = file(json!({"format": "csv", "table": "campaigns"})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8(data).unwrap().contains("Parcel notice"));
    assert!(name.contains("campaigns"), "{name}");
    let (status, data, _) = file(json!({"format": "csv", "table": "passwords"})).await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(data).unwrap();
    assert!(text.contains("e••••••••••••1") && !text.contains(EXAMPLE));
    let whole = json!({"format": "xlsx", "passwords": "whole"});
    assert_eq!(file(whole).await.0, StatusCode::FORBIDDEN, "a viewer");
    for wrong in [
        json!({"format": "csv", "table": "passwords", "passwords": "whole"}),
        json!({"format": "xlsx", "names": false, "passwords": "whole"}),
        json!({"format": "xlsx", "campaigns": [Uuid::new_v4()]}),
        json!({"format": "xlsx", "campaigns": "all"}),
    ] {
        let (status, _, _) = file(wrong.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
    }
    let ctx = &s.w.app.ctx;
    let sql = "SELECT details FROM audit_log WHERE event = 'company.results_exported' ORDER BY seq";
    let rows: Vec<Vec<u8>> = sqlx::query_scalar(sql)
        .fetch_all(&ctx.db.pool)
        .await
        .unwrap();
    let details: Vec<Value> = rows
        .iter()
        .map(|d| ctx.cipher.dec_json(d).unwrap())
        .collect();
    assert_eq!(details.len(), 4);
    let names = &details[0]["details"]["campaigns"];
    assert_eq!(names, &json!(["Parcel notice", "Remote work"]));
    assert_eq!(details[1]["details"]["names"], false);
}

#[tokio::test]
async fn only_a_reviewer_gets_whole_passwords_of_several_campaigns() {
    let (s, _) = two().await;
    let company = s.w.company;
    let url = format!("{}/export", url(&s));
    let whole = json!({"format": "xlsx", "passwords": "whole"}).to_string();
    let json = [("content-type", "application/json")];
    let ask = async |client: &mut common::Client| {
        let body = whole.clone().into_bytes();
        client.send(Method::POST, &url, body, &json).await
    };
    let logged = "SELECT count(*) FROM audit_log WHERE event = 'company.passwords_exported'";
    let mut operator = s.w.app.member(company, &["operator", "viewer"]).await;
    assert_eq!(ask(&mut operator).await.0, StatusCode::FORBIDDEN);
    let mut without = s.w.app.member_without_mfa(company, &["reviewer"]).await;
    assert_eq!(ask(&mut without.client).await.0, StatusCode::FORBIDDEN);
    assert_eq!(s.w.number(logged).await, 0);

    let mut reviewer = s.w.app.member_with_mfa(company, &["reviewer"]).await;
    let (status, data, headers) = ask(&mut reviewer.client).await;
    assert_eq!(status, StatusCode::OK);
    let name = headers["content-disposition"].to_str().unwrap();
    assert!(name.contains("with%20passwords"), "{name}");
    let book = Book::of(&data);
    assert!(book.says("Passwords").contains("Whole"));
    for (sheet, column) in [
        ("Passwords", "Password"),
        ("Forms", "Password"),
        ("Answers", "Answer"),
    ] {
        let rows = book.table(sheet);
        for campaign in ["Parcel notice", "Remote work"] {
            let mut of = rows.iter().filter(|r| r["Campaign"] == *campaign);
            assert!(of.any(|r| r[column] == *EXAMPLE), "{sheet}: {campaign}");
        }
    }
    assert_eq!(s.w.number(logged).await, 1);

    // Whoever loses the role loses this.
    s.w.sql(&format!(
        "UPDATE company_members SET role = 'viewer' WHERE user_id = '{}'",
        reviewer.id
    ))
    .await;
    assert_eq!(ask(&mut reviewer.client).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn twelve_large_campaigns_are_compared_in_seconds() {
    let mut s = Sent::new().await;
    s.everything().await;
    let ids = s.crowd(10_000).await;
    sqlx::query(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
             stage_id, test, kind, at, sealed, opened_at) \
         SELECT gen_random_uuid(), $2, 1000 + row_number() OVER (), $3, $4, id, $5, false, \
             'visited', $6, '\\x', now() FROM unnest($1::uuid[]) id",
    )
    .bind(&ids)
    .bind(s.w.agent)
    .bind(s.w.engagement)
    .bind(s.w.campaign_id())
    .bind(s.questions)
    .bind(s.at + TimeDelta::minutes(5))
    .execute(&s.w.app.ctx.db.pool)
    .await
    .unwrap();
    let mut chosen = vec![s.w.campaign_id().to_string()];
    for days in 1..=11 {
        chosen.push(
            s.w.earlier(&format!("Number {days}"), days)
                .await
                .to_string(),
        );
    }
    s.w.sql("ANALYZE").await;
    let url = format!("{}?campaigns={}", url(&s), chosen.join(","));
    let begun = Instant::now();
    let v = s.get(&url).await;
    let took = begun.elapsed();
    println!("12 campaigns in {took:?}");
    assert_eq!(v["campaigns"][11]["clicked"], 10_003);
    // The release build needs a fraction of this.
    let limit = if cfg!(debug_assertions) { 40 } else { 10 };
    assert!(took < Duration::from_secs(limit), "{took:?}");

    let body = json!({"format": "xlsx", "campaigns": chosen}).to_string();
    let json = [("content-type", "application/json")];
    let export = format!("/api/v1/companies/{}/results/export", s.w.company);
    let begun = Instant::now();
    let sent = s
        .viewer
        .send(Method::POST, &export, body.into_bytes(), &json);
    let (status, data, _) = sent.await;
    let took = begun.elapsed();
    println!("{} bytes in {took:?}", data.len());
    assert_eq!(status, StatusCode::OK);
    let limit = if cfg!(debug_assertions) { 90 } else { 20 };
    assert!(took < Duration::from_secs(limit), "{took:?}");
}
