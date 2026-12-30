//! How far people went in a campaign, and what is known of each of them.

use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::results;
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::ready::text;
use common::sent::{EXAMPLE, Sent};
use common::visits::Did;

/// The people of each step.
fn steps(v: &Value) -> Vec<(String, i64)> {
    let all = v["steps"].as_array().unwrap().iter();
    all.map(|s| (text(&s["title"]), s["people"].as_i64().unwrap()))
        .collect()
}

fn is(all: &[(&str, i64)]) -> Vec<(String, i64)> {
    all.iter().map(|(t, n)| (t.to_string(), *n)).collect()
}

#[tokio::test]
async fn the_numbers_agree_with_what_people_did() {
    let mut s = Sent::new().await;
    let v = s.numbers().await;
    assert_eq!(v["people"], 6);
    let nothing = [
        ("Sent", 6),
        ("Opened", 0),
        ("Clicked", 0),
        ("Answered “Questionnaire”", 0),
        ("Gave a password", 0),
        ("Password was real", 0),
    ];
    assert_eq!(steps(&v), is(&nothing));

    s.everything().await;
    let v = s.numbers().await;
    let expected = [
        ("Sent", 5),
        // Whoever clicked has the email open, whatever their mail program does with pictures.
        ("Opened", 4),
        ("Clicked", 3),
        ("Answered “Questionnaire”", 2),
        // An empty field is no password.
        ("Gave a password", 1),
        ("Password was real", 0),
    ];
    assert_eq!(steps(&v), is(&expected));
    assert_eq!(v["to_decide"], 1);
    assert_eq!(v["finished"], 1);
    assert_eq!(
        v["automatic"],
        json!({"visits": 2, "pictures": 1, "files": 0})
    );
    assert_eq!(v["not_let_in"], 0);
    assert_eq!(v["passed_on"], 0);
    assert_eq!(v["reported"], 0);
    assert_eq!(v["problems"], json!([]));

    let page = |n: usize| {
        let p = &v["pages"][n];
        (text(&p["name"]), p["opened"].clone(), p["sent"].clone())
    };
    assert_eq!(page(0), ("Questionnaire".into(), json!(3), json!(2)));
    assert_eq!(page(1), ("Sign in".into(), json!(2), json!(2)));
    let last = page(2);
    // It has nothing to send.
    assert_eq!((last.1, last.2), (json!(1), json!(null)));

    let departments = json!([
        {"name": "Finance", "people": 2, "sent": 2, "clicked": 0, "password": 0, "real": 0, "reported": 0},
        {"name": "Sales", "people": 2, "sent": 1, "clicked": 1, "password": 0, "real": 0, "reported": 0},
        {"name": null, "people": 2, "sent": 2, "clicked": 2, "password": 1, "real": 0, "reported": 0},
    ]);
    assert_eq!(v["departments"], departments);
    let service = |v: &Value| {
        let mut service = v["services"][0].clone();
        assert!(service.as_object_mut().unwrap().remove("id").is_some());
        service
    };
    assert_eq!(
        service(&v),
        json!({"name": "VPN", "password": 1, "real": 0, "not_real": 0, "unsure": 0, "to_decide": 1})
    );

    s.all_real().await;
    let v = s.numbers().await;
    assert_eq!(steps(&v)[5].1, 1);
    assert_eq!(v["to_decide"], 0);
    assert_eq!(v["departments"][2]["real"], 1);
    assert_eq!(service(&v)["real"], 1);
}

#[tokio::test]
async fn without_the_picture_nobody_guesses_who_opened_the_email() {
    let mut s = Sent::new().await;
    s.w.sql("UPDATE campaigns SET picture = false").await;
    let titles: Vec<String> = steps(&s.numbers().await).into_iter().map(|s| s.0).collect();
    assert_eq!(titles[..2], ["Sent", "Clicked"]);
}

#[tokio::test]
async fn files_and_qr_codes_have_numbers_of_their_own() {
    let mut s = Sent::new().await;
    // Without them nobody is asked to understand a nought.
    let v = s.numbers().await;
    assert_eq!(
        (&v["scanned"], &v["attachments"]),
        (&Value::Null, &json!([]))
    );
    let (invoice, list) = (Uuid::new_v4(), Uuid::new_v4());
    s.w.sql(&format!(
        "UPDATE scenario_emails SET html = html || '<img src=\"{{{{ qrcode }}}}\">', attachments = \
         '[{{\"id\": \"{invoice}\", \"kind\": \"docx\", \"name\": \"Invoice.docx\"}}, \
           {{\"id\": \"{list}\", \"kind\": \"pdf\", \"name\": \"List.pdf\"}}]'"
    ))
    .await;
    let v = s.numbers().await;
    assert_eq!(v["scanned"], 0);

    let phone = |did: Did| Did {
        ip: "203.0.113.77".into(),
        program: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 \
                  (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1"
            .into(),
        ..did
    };
    let campaign = s.w.campaign_id();
    s.arrives(&[
        // Somebody at their desk, and then with their phone.
        s.did("visited", 0, s.questions, 900),
        phone(s.did("scanned", 0, campaign, 1000)),
        phone(s.did("visited", 0, s.questions, 1001)),
        s.did("attachment_opened", 1, invoice, 1100),
        s.did("attachment_opened", 1, invoice, 1200),
        s.did("attachment_followed", 1, invoice, 1210),
        s.did("visited", 1, s.questions, 1211),
        // The picture was not loaded, and still the file was open.
        s.did("opened", 2, campaign, 1290),
        phone(s.did("scanned", 2, list, 1300)),
        phone(s.did("refused", 2, s.questions, 1301)),
        // A gateway opens everything that comes with an email.
        s.did("attachment_opened", 3, invoice, 4),
    ])
    .await;
    let v = s.numbers().await;
    // Whoever scanned the code in a file has it open, and scanned one.
    assert_eq!(v["scanned"], 2);
    assert_eq!(v["opened_a_file"], 2);
    assert_eq!(
        v["attachments"],
        json!([
            {"id": invoice, "name": "Invoice.docx", "opened": 1, "followed": 1},
            {"id": list, "name": "List.pdf", "opened": 1, "followed": 1},
        ])
    );
    assert_eq!(
        v["automatic"],
        json!({"visits": 0, "pictures": 0, "files": 1})
    );
    assert_eq!((&v["passed_on"], &v["not_let_in"]), (&json!(0), &json!(1)));
    // Whoever has a file open has the email open.
    assert_eq!(steps(&v)[1..3], is(&[("Opened", 3), ("Clicked", 2)]));

    for (step, expected) in [("scanned", 2), ("opened_a_file", 2)] {
        assert_eq!(s.found(&format!("step={step}")).await.len(), expected);
    }
    let texts = |v: &Value| -> Vec<String> {
        let all = v["timeline"].as_array().unwrap().iter();
        all.map(|t| text(&t["text"])).collect()
    };
    let one = s.person(1).await;
    assert_eq!(
        texts(&one)[1..4],
        [
            "Attachment “Invoice.docx” opened",
            "Attachment “Invoice.docx” opened",
            "Link in the attachment “Invoice.docx” used",
        ]
    );
    let first = s.person(0).await;
    assert_eq!(texts(&first)[2], "QR code scanned");
    let third = s.person(2).await;
    assert_eq!(
        texts(&third)[2],
        "QR code in the attachment “List.pdf” scanned"
    );
    // What people did with a file counts, whatever became of it.
    s.w.sql("UPDATE scenario_emails SET attachments = '[]'")
        .await;
    let v = s.numbers().await;
    assert_eq!(
        v["attachments"],
        json!([{"id": null, "name": "an attachment that is gone", "opened": 2, "followed": 2}])
    );
}

#[tokio::test]
async fn an_email_that_did_something_arrived() {
    let mut s = Sent::new().await;
    // The mail server never said whether it took it.
    s.w.sql("UPDATE participations SET sending = 'unclear', sent_from = NULL")
        .await;
    s.arrives(&[s.did("visited", 3, s.questions, 1800)]).await;
    let now = steps(&s.numbers().await);
    assert_eq!((now[0].1, now[2].1), (1, 1));
}

#[tokio::test]
async fn what_is_left_out_is_counted() {
    let mut s = Sent::new().await;
    let mut damaged = s.did("visited", 1, s.questions, 900);
    damaged.id = Uuid::new_v4();
    let colleague = Did {
        ip: "203.0.113.77".into(),
        program: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 \
                  (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1"
            .into(),
        ..s.did("visited", 0, s.questions, 2000)
    };
    s.arrives(&[
        s.did("visited", 0, s.questions, 900),
        colleague,
        s.did("refused", 3, s.questions, 1000),
        s.did("refused", 3, s.questions, 1001),
        Did {
            test: true,
            ..s.did("visited", 5, s.questions, 1000)
        },
    ])
    .await;
    let (agent, junk) = (s.w.agent, b"no seal".as_slice());
    s.w.deliver_sealed(agent, &[(&damaged, junk)]).await;
    results::open_events(&s.w.app.ctx).await.unwrap();

    let v = s.numbers().await;
    // Neither the one who was not let in, nor the test, nor what nobody can read.
    assert_eq!(steps(&v)[2], ("Clicked".into(), 1));
    assert_eq!(v["passed_on"], 1);
    assert_eq!(v["not_let_in"], 1);
    let problem = &v["problems"][0];
    assert_eq!(problem["count"], 1);
    assert!(text(&problem["text"]).contains("damaged"), "{problem}");
    assert_eq!(s.found("step=passed_on").await, ["Anna"]);
    assert_eq!(s.found("step=not_let_in").await, ["P3"]);
}

#[tokio::test]
async fn people_are_found_by_what_they_did() {
    let mut s = Sent::new().await;
    s.everything().await;
    let all = ["Anna", "P1", "P2", "P3", "P4", "P5"];
    assert_eq!(s.found("").await, all);
    assert_eq!(s.found("search=kowalska").await, ["Anna"]);
    assert_eq!(s.found("search=sales+p3").await, ["P3"]);
    assert_eq!(s.found("department=finance").await, ["P1", "P2"]);
    assert_eq!(s.found("department=").await, ["Anna", "P5"]);
    let questions = format!("step={}", s.questions);
    for (query, names) in [
        ("step=sent", vec!["Anna", "P1", "P2", "P3", "P5"]),
        ("step=not_sent", vec!["P4"]),
        ("step=opened", vec!["Anna", "P1", "P3", "P5"]),
        ("step=clicked", vec!["Anna", "P3", "P5"]),
        ("step=not_clicked", vec!["P1", "P2"]),
        (questions.as_str(), vec!["Anna", "P5"]),
        ("step=password", vec!["Anna"]),
        ("step=to_decide", vec!["Anna"]),
        ("step=real", vec![]),
        ("step=finished", vec!["Anna"]),
        ("step=reported", vec![]),
        ("step=password&department=sales", vec![]),
    ] {
        assert_eq!(s.found(query).await, names, "{query}");
    }
    // One step more than somebody knows is no reason to show everybody.
    let url = format!("{}/people?step=somewhere", s.w.campaign);
    assert_eq!(s.viewer.get(&url).await.0, StatusCode::BAD_REQUEST);

    let url = format!("{}/people", s.w.campaign);
    let v = s.get(&url).await;
    let reached = v["results"].as_array().unwrap().iter();
    let reached: Vec<String> = reached.map(|p| text(&p["reached"])).collect();
    assert_eq!(
        reached,
        [
            "Gave a password",
            "Opened",
            "Sent",
            "Clicked",
            "Not sent",
            "Answered “Questionnaire”"
        ]
    );
    assert_eq!(v["results"][0]["verdict"], "to_decide");
    assert_eq!(v["results"][1]["verdict"], json!(null));

    let first = s.get(&format!("{url}?page_size=2")).await;
    assert_eq!(first["results"].as_array().unwrap().len(), 2);
    let next = text(&first["next"]);
    let next = &next[next.find("/api/").unwrap()..];
    assert_eq!(s.get(next).await["results"][0]["first_name"], "P2");

    // An email that may have arrived is not one that was not sent.
    let id = s.people[4];
    let sql = format!("UPDATE participations SET sending = 'unclear' WHERE id = '{id}'");
    s.w.sql(&sql).await;
    assert_eq!(s.found("step=unclear").await, ["P4"]);
    assert!(s.found("step=not_sent").await.is_empty());
    let url = format!("{}/people?step=unclear", s.w.campaign);
    assert_eq!(s.get(&url).await["results"][0]["reached"], "Maybe not sent");
}

#[tokio::test]
async fn one_person_from_the_email_to_the_end() {
    let mut s = Sent::new().await;
    s.everything().await;
    let mut anna = s.person(0).await;
    assert_eq!(anna["person"]["last_name"], "Kowalska");
    assert_eq!(anna["campaign"]["name"], "Remote work");
    let line = |v: &Value| -> Vec<String> {
        let all = v["timeline"].as_array().unwrap().iter();
        all.map(|e| text(&e["text"])).collect()
    };
    assert_eq!(
        line(&anna),
        [
            "Email sent",
            "Email opened",
            "“Questionnaire” opened",
            "Moved or typed on “Questionnaire”",
            "“Questionnaire” sent",
            "“Sign in” opened",
            "“Sign in” sent",
            "Reached the end",
            "“Explanation” opened",
        ]
    );
    let visit = &anna["timeline"][2];
    assert_eq!(visit["ip"], "198.51.100.7");
    assert_eq!(visit["program"], "Firefox on Linux");
    assert_eq!(visit["mark"], json!(null));
    assert_eq!(
        visit["at"]
            .as_str()
            .unwrap()
            .parse::<DateTime<Utc>>()
            .unwrap()
            .timestamp(),
        (s.at + TimeDelta::seconds(600)).timestamp()
    );

    // What they gave, by page. Nothing about the password but that there was one.
    let given = anna["given"].take();
    assert_eq!(given[0]["answers"][0]["value"], "3 or 4 days");
    assert_eq!(
        given[1]["answers"],
        json!([
            {"label": "User name", "handling": "username", "value": "akowalska", "given": true},
            {"label": "Password", "handling": "password", "value": null, "given": true},
        ])
    );
    let password = &anna["passwords"][0];
    assert_eq!(password["service"]["name"], "VPN");
    assert_eq!(password["attempts"], 1);
    assert_eq!(password["verdict"], "to_decide");

    // An empty field.
    let p5 = s.person(5).await;
    assert_eq!(p5["given"][1]["answers"][1]["given"], false);
    assert_eq!(p5["passwords"], json!([]));

    // Programs are in sight, and marked.
    let p2 = s.person(2).await;
    let marks: Vec<&Value> = p2["timeline"].as_array().unwrap().iter().collect();
    assert_eq!(marks[0]["automatic"], false);
    assert_eq!(marks[1]["automatic"], true);
    assert!(text(&marks[1]["mark"]).starts_with("automatic: "));
    assert_eq!(line(&s.person(4).await), ["Email refused"]);
}

#[tokio::test]
async fn nobody_learns_anything_about_passwords_here() {
    let mut s = Sent::new().await;
    let typed = s.everything().await;
    s.all_real().await;
    let company = s.w.company;
    let mut reviewer = s.w.app.member(company, &["reviewer"]).await;
    let id = s.people[0];
    let urls = [
        format!("{}/results", s.w.campaign),
        format!("{}/people", s.w.campaign),
        format!("/api/v1/participations/{id}"),
        format!("{}/pace", s.w.campaign),
        format!("{}/choices", s.w.campaign),
    ];
    let mut stranger =
        s.w.app
            .member(s.w.app.company("Other").await, &["viewer"])
            .await;
    for url in &urls {
        for client in [&mut s.viewer, &mut s.w.operator, &mut reviewer] {
            let (status, v) = client.get(url).await;
            assert_eq!(status, StatusCode::OK, "{url}: {v}");
            let v = v.to_string();
            assert!(!v.contains(EXAMPLE), "{url}: {v}");
            for hint in ["length", "kinds", "typed_again", "note"] {
                assert!(!v.contains(&format!("\"{hint}\"")), "{url}: {hint}");
            }
            assert!(!v.contains(&typed.id.to_string()), "{url}");
        }
        assert_eq!(stranger.get(url).await.0, StatusCode::NOT_FOUND, "{url}");
    }
    let (status, _) = stranger.post(&s.reported(0), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = s.viewer.post(&s.reported(0), json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let unknown = format!("/api/v1/participations/{}", Uuid::new_v4());
    assert_eq!(s.viewer.get(&unknown).await.0, StatusCode::NOT_FOUND);
}

fn end(line: &Value) -> Value {
    line.as_array().unwrap().last().unwrap().clone()
}

#[tokio::test]
async fn it_is_known_how_fast_people_were() {
    let mut s = Sent::new().await;
    let url = format!("{}/pace", s.w.campaign);
    let nothing = json!({
        "first_click": null, "half_of_clicks": null, "first_password": null,
        "first_report": null, "before_first_report": null, "after_email": null,
        "without_time": 0, "days": null,
    });
    assert_eq!(s.get(&url).await, nothing);
    // Neither the test of an operator nor a program is somebody who clicked.
    let test = Did {
        test: true,
        ..s.did("visited", 1, s.questions, 100)
    };
    s.arrives(&[test]).await;
    assert_eq!(s.get(&url).await, nothing);

    s.everything().await;
    // P5 got the email a second time, and clicked 100 seconds later.
    let again = s.at + TimeDelta::seconds(1800);
    s.w.sql(&format!(
        "UPDATE participations SET left_before = ARRAY[claimed_at, settled_at], \
             claimed_at = '{0}', settled_at = '{0}' WHERE id = '{1}'",
        again.to_rfc3339(),
        s.people[5]
    ))
    .await;
    let reported = json!({"at": s.at + TimeDelta::minutes(40)});
    let (status, v) = s.w.operator.post(&s.reported(3), reported).await;
    assert_eq!(status, StatusCode::OK, "{v}");

    let v = s.get(&url).await;
    // From the first email of the campaign.
    assert_eq!(v["first_click"], 600);
    assert_eq!(v["first_password"], 700);
    assert_eq!(v["first_report"], 2400);
    assert_eq!(
        v["before_first_report"],
        json!({"clicked": 3, "password": 1})
    );
    // After 100, 600 and 1800 seconds, each from their own.
    assert_eq!(v["half_of_clicks"], 600);
    let after = &v["after_email"];
    let ends = ["clicked", "password", "reported"].map(|line| end(&after[line]));
    assert_eq!(ends, [3, 1, 1]);
    let two_minutes = after["seconds"]
        .as_array()
        .unwrap()
        .iter()
        .position(|t| *t == 120);
    assert_eq!(after["clicked"][two_minutes.unwrap()], 1);
    assert_eq!(v["without_time"], 0);
    assert_eq!(v["days"]["step"], 900);
    assert_eq!(end(&v["days"]["clicked"]), 3);
}

/// Emails leave by the clock of SIPHON, and people click by that of an agent.
#[tokio::test]
async fn a_clock_that_is_wrong_makes_nobody_faster() {
    let mut s = Sent::new().await;
    for (person, ahead) in [(0, 600), (1, -600)] {
        s.w.sql(&format!(
            "UPDATE agents SET clock_offset_ms = {}",
            ahead * 1000
        ))
        .await;
        let ip = format!("198.51.{person}.7");
        let clicks = Did {
            ip: ip.clone(),
            ..s.did("visited", person, s.questions, 120 + ahead)
        };
        let types = Did {
            ip,
            ..s.typed(person, s.sign_in, 180 + ahead, &[("password", EXAMPLE)])
        };
        s.arrives(&[clicks, types]).await;
    }
    let v = s.get(&format!("{}/pace", s.w.campaign)).await;
    assert_eq!([&v["first_click"], &v["half_of_clicks"]], [120, 120]);
    assert_eq!(v["first_password"], 180);
    assert_eq!(v["without_time"], 0);
}

/// Text and people of every choice.
fn chosen(question: &Value) -> Vec<(String, i64)> {
    let all = question["choices"].as_array().unwrap().iter();
    all.map(|c| (text(&c["text"]), c["people"].as_i64().unwrap()))
        .collect()
}

#[tokio::test]
async fn what_people_chose_is_counted() {
    let mut s = Sent::new().await;
    s.everything().await;
    let url = format!("{}/choices", s.w.campaign);
    let v = s.get(&url).await;
    // What people write themselves is not among them.
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
    let days = [
        ("None", 0),
        ("1 or 2 days", 0),
        ("3 or 4 days", 2),
        ("Every day", 0),
    ];
    let first = &v[0];
    assert_eq!(
        first["stage"],
        json!({"id": s.questions, "name": "Questionnaire"})
    );
    assert_eq!(
        first["label"],
        "How many days a week do you work from home?"
    );
    assert_eq!(chosen(first), is(&days));
    let counts = |q: &Value| ["answers", "other", "empty"].map(|n| q[n].as_i64().unwrap());
    assert_eq!(counts(first), [2, 0, 0]);
    assert_eq!(chosen(&v[1])[2], ("Both".into(), 2));

    // Then somebody changes the page.
    let html = "<form><label>Days <select name=days><option value=''>Choose<option value=0>None\
        <option value=2>Some<option value=4>Most</select></label>\
        <fieldset><legend>Tools</legend>\
        <label><input type=checkbox name=tools value=a> Mail</label>\
        <label><input type=checkbox name=tools value=b> Files</label>\
        <label><input type=checkbox name=tools value=c> Chat</label></fieldset>\
        <label>Union <select name=member><option>Yes<option>No</select></label>\
        <label>Code <select name=code><option>12<option>34</select></label></form>";
    let kept = |name, handling| json!({"name": name, "label": name, "handling": handling});
    let fields = [
        kept("days", "keep"),
        kept("tools", "keep"),
        kept("member", "record_only"),
        kept("code", "one_time_code"),
    ];
    s.w.page(0, json!({"html": html, "fields": fields})).await;
    let now = |person, typed: &[(&str, &str)]| Did {
        at: Utc::now(),
        ..s.typed(person, s.questions, 0, typed)
    };
    s.arrives(&[
        // Only the last one counts.
        now(3, &[("days", "0"), ("tools", "c")]),
        now(
            3,
            &[
                ("days", "2"),
                ("tools", "a"),
                ("tools", "b"),
                ("member", "Yes"),
                ("code", "12"),
            ],
        ),
        // The page never offered this.
        now(
            1,
            &[
                ("days", "=Nowak"),
                ("tools", "=Nowak"),
                ("tools", "=Nowak 2"),
            ],
        ),
        now(2, &[("days", "")]),
    ])
    .await;
    let v = s.get(&url).await;
    let labels: Vec<String> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|q| text(&q["label"]))
        .collect();
    assert_eq!(labels, ["days", "tools", "What do you work on?"]);
    // As each of them saw it when they chose.
    let days = [("None", 0), ("Some", 1), ("Most", 0), ("3 or 4 days", 2)];
    assert_eq!(chosen(&v[0]), is(&days));
    assert_eq!(counts(&v[0]), [5, 1, 1]);
    // Those from before were not asked for tools.
    assert_eq!(chosen(&v[1]), is(&[("Mail", 1), ("Files", 1), ("Chat", 0)]));
    assert_eq!(counts(&v[1]), [3, 1, 1]);
    assert_eq!(chosen(&v[2])[2], ("Both".into(), 2));
    assert_eq!(counts(&v[2]), [2, 0, 0]);
    assert!(!v.to_string().contains("Nowak"), "{v}");
}

/// The clock of an agent can be set back while somebody corrects an answer.
#[tokio::test]
async fn the_last_answer_counts_whatever_the_clock_says() {
    let mut s = Sent::new().await;
    for (after, days) in [(4000, "1 or 2 days"), (100, "3 or 4 days")] {
        s.arrives(&[s.typed(3, s.questions, after, &[("days", days)])])
            .await;
    }
    let v = s.get(&format!("{}/choices", s.w.campaign)).await;
    let counted = chosen(&v[0]);
    assert!(counted.contains(&("3 or 4 days".into(), 1)), "{counted:?}");
    assert!(counted.contains(&("1 or 2 days".into(), 0)), "{counted:?}");
}

/// The end at another website is no page of the campaign.
#[tokio::test]
async fn a_visit_after_the_end_is_named() {
    let mut s = Sent::new().await;
    let campaign = s.w.campaign.rsplit('/').next().unwrap().parse().unwrap();
    s.arrives(&[s.did("visited", 0, campaign, 900)]).await;
    let v = s.person(0).await;
    let line = v["timeline"].as_array().unwrap().last().unwrap();
    assert_eq!(line["text"], "Link opened again after the end");
    assert_eq!(line["stage"]["name"], "the website at the end");
}

#[tokio::test]
async fn who_reported_the_email_is_entered_by_hand() {
    let mut s = Sent::new().await;
    s.everything().await;
    let url = s.reported(3);
    let at = s.at + TimeDelta::minutes(40);
    for (wrong, why) in [
        (json!("yesterday"), "time"),
        (json!(Utc::now() + TimeDelta::hours(2)), "future"),
        (json!(s.at - TimeDelta::days(3)), "before"),
    ] {
        let (status, v) = s.w.operator.post(&url, json!({"at": wrong})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(text(&v["at"][0]).contains(why), "{v}");
    }
    let (status, v) = s.w.operator.post(&url, json!({"at": at})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!text(&v["reported"]["by"]).is_empty());
    let last = v["timeline"].as_array().unwrap().last().unwrap();
    assert_eq!(last["text"], "Reported the email");
    assert_eq!(s.numbers().await["reported"], 1);
    assert_eq!(s.numbers().await["departments"][1]["reported"], 1);
    assert_eq!(s.found("step=reported").await, ["P3"]);

    // Not before the email to this person, although the campaign had begun.
    let early = json!({"at": s.at - TimeDelta::minutes(2)});
    let (status, v) = s.w.operator.post(&url, early).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(text(&v["at"][0]).contains("before the email"), "{v}");

    // People enter minutes, and the campaign began somewhere in one. This email
    // left at once.
    let sql = "SELECT started_at FROM campaigns";
    let pool = &s.w.app.ctx.db.pool;
    let start: DateTime<Utc> = sqlx::query_scalar(sql).fetch_one(pool).await.unwrap();
    let sent = |at: DateTime<Utc>| {
        let id = s.people[3];
        format!("UPDATE participations SET settled_at = '{at}' WHERE id = '{id}'")
    };
    let (at_once, later) = (sent(start), sent(s.at));
    s.w.sql(&at_once).await;
    let minute = json!({"at": start - TimeDelta::seconds(59)});
    let (status, v) = s.w.operator.post(&url, minute).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["reported"]["at"], json!(start));
    s.w.sql(&later).await;

    // The same with the email: nobody reports it before it is there.
    let minute = json!({"at": s.at - TimeDelta::seconds(30)});
    let v = s.w.operator.post(&url, minute).await.1;
    let line = |n: usize| text(&v["timeline"][n]["text"]);
    assert_eq!([line(0), line(1)], ["Email sent", "Reported the email"]);

    // Entered again it is corrected, also after the end.
    s.w.step("end").await;
    let (status, _) = s.w.operator.post(&url, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s.numbers().await["reported"], 1);
    let (status, v) = s.w.operator.delete(&url).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["reported"], json!(null));
    assert_eq!(s.numbers().await["reported"], 0);
    let logged = "SELECT count(*) FROM audit_log WHERE event = ";
    assert_eq!(s.w.number(&format!("{logged}'campaign.reported'")).await, 4);
    assert_eq!(
        s.w.number(&format!("{logged}'campaign.not_reported'"))
            .await,
        1
    );
}

#[tokio::test]
async fn ten_thousand_people_are_counted_in_a_moment() {
    let mut s = Sent::new().await;
    let ctx = &s.w.app.ctx;
    let campaign = s.w.campaign_id();
    let mut people = Vec::new();
    for n in 0..10_000 {
        let person = json!({"email": format!("n{n}@acme.com"), "first_name": format!("N{n}"),
            "last_name": "Nowak", "department": format!("Department {}", n % 40),
            "position": "", "extra": {}});
        let link =
            json!({"token": siphon_protocol::link::Token::random().to_string(), "person": person});
        people.push(ctx.cipher.enc_json(&link).unwrap());
    }
    let pool = &ctx.db.pool;
    let ids: Vec<Uuid> = people.iter().map(|_| Uuid::new_v4()).collect();
    sqlx::query(
        "WITH p AS (INSERT INTO people (id, company_id, email_hash, data) \
             SELECT id, $3, id::text::bytea, '\\x' FROM unnest($1::uuid[]) id) \
         INSERT INTO participations (id, campaign_id, person_id, data, sending, claimed_at, \
             settled_at, sent_from) \
         SELECT id, $4, id, data, 'sent', $5, $5, 'it@acme-support.com' \
         FROM unnest($1::uuid[], $2::bytea[]) t (id, data)",
    )
    .bind(&ids)
    .bind(&people)
    .bind(s.w.company)
    .bind(campaign)
    .bind(s.at)
    .execute(pool)
    .await
    .unwrap();
    // Five things that each of them did.
    sqlx::query(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
             stage_id, test, kind, at, sealed, opened_at) \
         SELECT gen_random_uuid(), $2, 1000 + row_number() OVER (), $3, $4, id, \
             CASE WHEN n < 4 THEN $5 ELSE $6 END, false, \
             (ARRAY['opened', 'visited', 'active', 'submitted', 'visited'])[n], \
             $7::timestamptz + n * interval '1 minute', '\\x', now() \
         FROM unnest($1::uuid[]) id, generate_series(1, 5) n",
    )
    .bind(&ids)
    .bind(s.w.agent)
    .bind(s.w.engagement)
    .bind(campaign)
    .bind(s.questions)
    .bind(s.sign_in)
    .bind(s.at)
    .execute(pool)
    .await
    .unwrap();
    // And everybody gave a password.
    let answers = json!([
        {"name": "username", "label": "User name", "handling": "username", "value": "nnowak"},
        {"name": "password", "label": "Password", "handling": "password", "value": null},
    ]);
    let kinds = json!({"lower": true, "upper": false, "digits": true, "others": false});
    let looks = json!({"length": 11, "kinds": kinds});
    sqlx::query(
        "WITH s AS (INSERT INTO submissions (id, participation_id, stage_id, service_id, answers) \
             SELECT e.id, person_id, stage_id, v.id, $1 FROM agent_events e, services v \
             WHERE e.kind = 'submitted' RETURNING id) \
         INSERT INTO submission_passwords (submission_id, position, same, looks, password) \
         SELECT id, 1, gen_random_uuid(), $2, '\\x' FROM s",
    )
    .bind(ctx.cipher.enc_json(&answers).unwrap())
    .bind(ctx.cipher.enc_json(&looks).unwrap())
    .execute(pool)
    .await
    .unwrap();
    // Before that they answered the questions.
    let answers = json!([
        {"name": "days", "label": "Days", "handling": "keep", "value": "3 or 4 days"},
        {"name": "device", "label": "Device", "handling": "keep", "value": "Both"},
    ]);
    sqlx::query(
        "WITH e AS (INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, \
                 person_id, stage_id, test, kind, at, sealed, opened_at) \
             SELECT gen_random_uuid(), agent_id, 100000 + number, engagement_id, campaign_id, \
                 person_id, $1, false, kind, at - interval '30 seconds', sealed, now() \
             FROM agent_events WHERE kind = 'submitted' RETURNING id, person_id, stage_id) \
         INSERT INTO submissions (id, participation_id, stage_id, answers) \
         SELECT id, person_id, stage_id, $2 FROM e",
    )
    .bind(s.questions)
    .bind(ctx.cipher.enc_json(&answers).unwrap())
    .execute(pool)
    .await
    .unwrap();
    s.w.sql("ANALYZE").await;

    let url = format!("{}/people?search=n77&step=clicked", s.w.campaign);
    let review = format!("{}/review", s.w.campaign);
    let mut reviewer = s.w.app.member_with_mfa(s.w.company, &["reviewer"]).await;
    let pace = format!("{}/pace", s.w.campaign);
    let choices = format!("{}/choices", s.w.campaign);
    let mut took = [Duration::MAX; 5];
    for _ in 0..3 {
        let begun = Instant::now();
        let v = s.numbers().await;
        took[0] = took[0].min(begun.elapsed());
        assert_eq!(steps(&v)[2], ("Clicked".into(), 10_000));
        assert_eq!(v["departments"].as_array().unwrap().len(), 43);
        let begun = Instant::now();
        assert_eq!(s.get(&url).await["results"][0]["first_name"], "N77");
        took[1] = took[1].min(begun.elapsed());
        let begun = Instant::now();
        assert_eq!(reviewer.client.get(&review).await.1["total"], 10_000);
        took[2] = took[2].min(begun.elapsed());
        let begun = Instant::now();
        assert_eq!(s.get(&pace).await["before_first_report"], json!(null));
        took[3] = took[3].min(begun.elapsed());
        let begun = Instant::now();
        assert_eq!(s.get(&choices).await[0]["answers"], 10_000);
        took[4] = took[4].min(begun.elapsed());
    }
    println!("numbers, people, review, pace and choices: {took:?}");
    let [numbers, people, review, pace, choices] = took;
    let quick = numbers.max(people).max(pace).max(choices);
    assert!(quick < Duration::from_secs(1), "{took:?}");
    assert!(review < Duration::from_secs(3), "{took:?}");
}
