//! Results as files: that they say what the pages say, and who gets which passwords.

use std::io::Cursor;
use std::time::{Duration, Instant};

use calamine::{Data, Reader, Xlsx};
use chrono::{DateTime, NaiveDateTime, SubsecRound, TimeDelta, Utc};
use http::{HeaderMap, Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;

mod common;
// Not in `common`: the agent's tests use that, too, and read no Excel files.
#[path = "common/files.rs"]
mod files;
use common::ready::text;
use common::scripted::eventually;
use common::sent::Sent;
use common::visits::Did;
use common::{Client, Member};
use files::{Book, number};

/// To the second: Excel keeps times as fractions of a day.
fn time(cell: &Data) -> NaiveDateTime {
    use calamine::DataType;
    let at = cell.as_datetime();
    let at = at.unwrap_or_else(|| panic!("no time: {cell:?}"));
    at.round_subsecs(0)
}

/// As the clocks show it where the client is.
fn there(at: DateTime<Utc>) -> NaiveDateTime {
    at.with_timezone(&chrono_tz::Europe::Warsaw).naive_local()
}

fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(text.as_bytes());
    let rows = reader
        .records()
        .map(|r| r.unwrap().iter().map(String::from).collect());
    rows.collect()
}

async fn ask(client: &mut Client, campaign: &str, body: Value) -> (StatusCode, Vec<u8>, HeaderMap) {
    let url = format!("{campaign}/export");
    let body = body.to_string().into_bytes();
    let json = [("content-type", "application/json")];
    client.send(Method::POST, &url, body, &json).await
}

async fn file(client: &mut Client, campaign: &str, body: Value) -> Vec<u8> {
    let (status, data, _) = ask(client, campaign, body.clone()).await;
    let shown = String::from_utf8_lossy(&data[..data.len().min(300)]).into_owned();
    assert_eq!(status, StatusCode::OK, "{body}: {shown}");
    data
}

async fn excel(client: &mut Client, campaign: &str) -> Book {
    Book::of(&file(client, campaign, json!({"format": "xlsx"})).await)
}

async fn csv(client: &mut Client, campaign: &str, table: &str) -> String {
    let data = file(client, campaign, json!({"format": "csv", "table": table})).await;
    String::from_utf8(data).unwrap()
}

/// What the audit log says about each file.
async fn logged(s: &Sent, event: &str) -> Vec<Value> {
    let ctx = &s.w.app.ctx;
    let sql = "SELECT details FROM audit_log WHERE event = $1 ORDER BY seq";
    let rows = sqlx::query_scalar::<_, Vec<u8>>(sql).bind(event);
    let rows = rows.fetch_all(&ctx.db.pool).await.unwrap().into_iter();
    let open = |d: Vec<u8>| {
        let envelope: Value = ctx.cipher.dec_json(&d).unwrap();
        envelope["details"].clone()
    };
    rows.map(open).collect()
}

const TABLES: [&str; 11] = [
    "summary",
    "departments",
    "services",
    "pages",
    "choices",
    "automatic",
    "people",
    "forms",
    "answers",
    "passwords",
    "events",
];

#[tokio::test]
async fn a_file_says_what_the_pages_say() {
    let mut s = Sent::new().await;
    s.everything().await;
    s.all_real().await;
    let reported = json!({"at": s.at + TimeDelta::minutes(40)});
    let (status, _) = s.w.operator.post(&s.reported(3), reported).await;
    assert_eq!(status, StatusCode::OK);
    let campaign = s.w.campaign.clone();
    let shown = s.numbers().await;
    let book = excel(&mut s.viewer, &campaign).await;

    // The summary: every step with its number and its share.
    let (_, about) = s.viewer.get(&campaign).await;
    assert_eq!(book.says("Company"), text(&about["company"]["name"]));
    assert_eq!(book.says("Engagement"), text(&about["engagement"]["name"]));
    assert_eq!(book.says("Campaign"), text(&about["name"]));
    assert_eq!(book.says("Time zone"), "Europe/Warsaw");
    assert_eq!(book.says("Until the first click"), "10 minutes");
    assert_eq!(book.says("Until the first report"), "40 minutes");
    assert_eq!(book.says("Review"), "Open. Nothing left to decide");
    assert_eq!(
        book.says("Passwords"),
        "First and last character, and how long it is"
    );
    assert_eq!(book.says("Forms sent, all together"), "4");
    let steps = shown["steps"].as_array().unwrap();
    for step in steps {
        let mut rows = book.rows("Summary").iter();
        let row = rows.find(|r| r[0].to_string() == text(&step["title"]));
        let row = row.unwrap();
        assert_eq!(number(&row[1]), step["people"].as_f64().unwrap(), "{step}");
        let share = step["people"].as_f64().unwrap() / 5.0;
        assert!((number(&row[2]) - share).abs() < 1e-9, "{step}");
    }

    let departments = book.table("Departments");
    for (row, d) in departments
        .iter()
        .zip(shown["departments"].as_array().unwrap())
    {
        let name = d["name"].as_str().unwrap_or("No department");
        assert_eq!(row["Department"].to_string(), name);
        for (column, key) in [
            ("People", "people"),
            ("Clicked", "clicked"),
            ("Gave a password", "password"),
            ("Real", "real"),
            ("Reported", "reported"),
        ] {
            assert_eq!(
                number(&row[column]),
                d[key].as_f64().unwrap(),
                "{name}: {key}"
            );
        }
    }
    assert_eq!(departments.len(), 3);
    assert_eq!(number(&departments[2]["Share that gave a password"]), 0.5);
    let service = &book.table("Services")[0];
    assert_eq!(service["Password for"].to_string(), "VPN");
    assert_eq!(
        (number(&service["People"]), number(&service["Real"])),
        (1.0, 1.0)
    );
    let pages = book.table("Pages");
    assert_eq!(pages[0]["Page"].to_string(), "Questionnaire");
    assert_eq!(number(&pages[0]["Opened"]), 3.0);
    assert_eq!(pages[2]["Sent the form"], Data::Empty);
    // Whoever sent a form had its page open, also when the visit never arrived.
    assert_eq!(number(&pages[0]["Times opened"]), 3.0);
    assert_eq!(number(&pages[0]["Times sent"]), 2.0);
    assert_eq!(pages[2]["Times sent"], Data::Empty);
    let choices = book.table("Choices");
    let both = choices.iter().find(|c| c["Answer"] == "Both");
    assert_eq!(number(&both.unwrap()["People"]), 2.0);
    assert_eq!(number(&both.unwrap()["Share"]), 1.0);

    // Everybody, in the order of the page, with real times where the client is.
    let people = book.table("People");
    let url = format!("{campaign}/people");
    let on_page = s.get(&url).await["results"].clone();
    let names: Vec<String> = people.iter().map(|p| p["Email"].to_string()).collect();
    let expected = on_page.as_array().unwrap().iter();
    assert_eq!(
        names,
        expected.map(|p| text(&p["email"])).collect::<Vec<_>>()
    );
    let after = |seconds| there(s.at + TimeDelta::seconds(seconds));
    let anna = &people[0];
    assert_eq!(anna["Last name"].to_string(), "Kowalska");
    assert_eq!(time(&anna["Email sent"]), after(0));
    assert_eq!(time(&anna["Clicked"]), after(600));
    assert_eq!(time(&anna["Gave a password"]), after(700));
    assert_eq!(anna["Password was real"].to_string(), "Real");
    assert_eq!(anna["Answered “Questionnaire”"].to_string(), "yes");
    assert_eq!(anna["Reported"], Data::Empty);
    assert_eq!(anna["Furthest page"].to_string(), "Explanation");
    assert_eq!(number(&anna["Forms sent"]), 2.0);
    assert!(time(&anna["Last seen"]) >= after(700));
    assert_eq!(people[4]["Furthest page"], Data::Empty);
    assert_eq!(people[4]["Email sent"], Data::Empty);
    assert_eq!(time(&people[3]["Reported"]), after(2400));

    let answers = book.table("Answers");
    let mine: Vec<[String; 3]> = answers
        .iter()
        .filter(|a| a["Email"] == "anna@acme.com")
        .map(|a| ["Page", "Question", "Answer"].map(|c| a[c].to_string()))
        .collect();
    let line =
        |page: &str, question: &str, answer: &str| [page, question, answer].map(String::from);
    let days = "How many days a week do you work from home?";
    assert_eq!(mine[0], line("Questionnaire", days, "3 or 4 days"));
    assert_eq!(mine[2][2], "");
    assert_eq!(mine[3][2], "akowalska");
    assert_eq!(mine[4][2], "e••••••••••••1 (14 characters)");
    assert_eq!(mine.len(), 5);

    // Each form in one row, with a column for each question and where it came from.
    let forms = book.table("Forms");
    let mine: Vec<_> = forms
        .iter()
        .filter(|f| f["Email"] == "anna@acme.com")
        .collect();
    assert_eq!(mine.len(), 2);
    assert_eq!(mine[0]["Page"].to_string(), "Questionnaire");
    assert_eq!(mine[0][days].to_string(), "3 or 4 days");
    assert_eq!(mine[0]["User name"], Data::Empty);
    assert_eq!(mine[1]["Page"].to_string(), "Sign in");
    assert_eq!(mine[1]["Service"].to_string(), "VPN");
    assert_eq!(mine[1][days], Data::Empty);
    assert_eq!(mine[1]["User name"].to_string(), "akowalska");
    assert_eq!(
        mine[1]["Password"].to_string(),
        "e••••••••••••1 (14 characters)"
    );
    assert_eq!(time(&mine[1]["Time"]), after(700));
    assert_eq!(
        mine[1]["User agent"].to_string(),
        common::visits::BROWSER,
        "word for word"
    );
    assert_ne!(mine[1]["IP address"], Data::Empty);
    assert_ne!(mine[1]["Program"], Data::Empty);
    let columns: Vec<String> = book.rows("Forms")[0]
        .iter()
        .map(ToString::to_string)
        .collect();
    let place = |name: &str| columns.iter().position(|c| c == name).unwrap();
    assert!(place("Service") < place(days) && place(days) < place("User name"));
    assert!(place("User name") < place("Password") && place("Password") < place("IP address"));

    let passwords = book.table("Passwords");
    assert_eq!(passwords.len(), 1);
    let given = &passwords[0];
    assert_eq!(given["Username"].to_string(), "akowalska");
    assert_eq!(given["Password"].to_string(), "e••••••••••••1");
    assert_eq!(number(&given["Length"]), 14.0);
    assert_eq!(given["Service"].to_string(), "VPN");
    assert_eq!(given["Verdict"].to_string(), "Real");
    assert_eq!(time(&given["Time"]), after(700));

    // What happened, in its order, also what does not count.
    let events = book.table("Events");
    let times: Vec<_> = events.iter().map(|e| time(&e["Time"])).collect();
    assert!(times.is_sorted());
    let first = |what: &str| {
        let found = events.iter().find(|e| e["What"] == *what);
        found.unwrap_or_else(|| panic!("no {what}"))
    };
    assert_eq!(first("Email sent")["Page"], Data::Empty);
    assert_eq!(time(&first("Reported the email")["Time"]), after(2400));
    let scanner = events.iter().find(|e| e["IP address"] == "203.0.113.9");
    let scanner = scanner.unwrap();
    assert!(scanner["Not counted"].to_string().starts_with("automatic"));
    assert_eq!(
        first("Opened the page")["Not counted"].to_string(),
        scanner["Not counted"].to_string()
    );
    assert!(
        scanner["User agent"]
            .to_string()
            .contains("MailScanner/5.4")
    );
    // Those that do not count, by what they were.
    let automatic = book.table("Automatic visits");
    let visits: f64 = automatic.iter().map(|a| number(&a["Visits"])).sum();
    let marked = events.iter().filter(|e| e["Not counted"] != Data::Empty);
    assert_eq!(visits, marked.count() as f64);
    assert!(automatic.iter().any(|a| a["Program"] == "a scanner"));
    // 5 emails sent, one refused, 15 things in the browser, one report.
    assert_eq!(events.len(), 22);

    // The same in CSV, with times that say how far they are from Greenwich.
    for (table, sheet) in [
        ("people", "People"),
        ("events", "Events"),
        ("departments", "Departments"),
    ] {
        let text = csv(&mut s.viewer, &campaign, table).await;
        assert!(text.starts_with('\u{feff}'), "{table}");
        let mut read = csv_rows(&text);
        assert_eq!(read.remove(0).len(), book.rows(sheet)[0].len());
        assert_eq!(read.len() + 1, book.rows(sheet).len(), "{table}");
    }
    let text = csv(&mut s.viewer, &campaign, "passwords").await;
    let at = (s.at + TimeDelta::seconds(700)).with_timezone(&chrono_tz::Europe::Warsaw);
    assert!(text.contains(&at.to_rfc3339()), "{text}");
}

#[tokio::test]
async fn files_and_qr_codes_are_in_the_tables() {
    let mut s = Sent::new().await;
    let campaign = s.w.campaign.clone();
    let says = |book: &Book, name: &str| {
        let row = book.rows("Summary").iter().find(|r| r[0] == *name);
        row.map(|r| number(&r[1]))
    };
    let columns = |book: &Book| -> Vec<String> {
        let first = book.rows("People")[0].iter();
        first.map(ToString::to_string).collect()
    };
    // Without them nobody is asked to understand a nought.
    let before = excel(&mut s.viewer, &campaign).await;
    for name in ["Scanned a QR code", "Opened an attachment"] {
        assert_eq!(says(&before, name), None);
        assert!(!columns(&before).iter().any(|c| c == name), "{name}");
    }

    let (invoice, list) = s.with_files().await;
    s.files_are_opened(invoice, list).await;
    let book = excel(&mut s.viewer, &campaign).await;
    for (name, count) in [
        ("Scanned a QR code", 2.0),
        ("Opened an attachment", 2.0),
        ("Opened “Invoice.docx”", 1.0),
        ("Went on from “Invoice.docx”", 1.0),
        ("Opened “List.pdf”", 1.0),
        ("Went on from “List.pdf”", 1.0),
        ("Visits by programs, not counted", 2.0),
    ] {
        assert_eq!(says(&book, name), Some(count), "{name}");
    }
    // The table of these visits says the same.
    let programs = book.table("Automatic visits");
    let visits = programs.iter().map(|p| number(&p["Visits"]));
    assert_eq!(visits.sum::<f64>(), 2.0);
    let people = book.table("People");
    let did =
        |column: &str| -> Vec<String> { people.iter().map(|p| p[column].to_string()).collect() };
    let who = did("Email");
    let place = |email: &str| who.iter().position(|e| e == email).unwrap();
    let (anna, second, third) = (
        place("anna@acme.com"),
        place("p1@acme.com"),
        place("p2@acme.com"),
    );
    let scanned = did("Scanned a QR code");
    assert_eq!(
        [&scanned[anna], &scanned[second], &scanned[third]],
        ["yes", "", "yes"]
    );
    let opened = did("Opened an attachment");
    assert_eq!(
        [&opened[anna], &opened[second], &opened[third]],
        ["", "Invoice.docx", "List.pdf"]
    );

    let events = book.table("Events");
    let named = |what: &str| -> Vec<String> {
        let found = events.iter().filter(|e| e["What"] == *what);
        found.map(|e| e["Page"].to_string()).collect()
    };
    for (what, times) in [
        ("Opened the email", 1),
        ("Scanned the QR code", 2),
        ("Opened the attachment “Invoice.docx”", 3),
        ("Used the link in the attachment “Invoice.docx”", 1),
        ("Scanned the QR code in the attachment “List.pdf”", 1),
    ] {
        // None of it happened on a page.
        assert_eq!(named(what), vec![""; times], "{what}");
    }
}

/// Typed in the browser as they are.
const TYPED: [&str; 8] = [
    "example-text-1",
    "=1+1",
    "0123",
    "  spaces around  ",
    "Zażółć gęślą",
    "_x0041_",
    "a<b>&\"c'",
    "łódź!",
];

async fn with_passwords() -> (Sent, Member) {
    let mut s = Sent::new().await;
    let all: Vec<Did> = TYPED
        .iter()
        .zip(700..)
        .map(|(password, after)| {
            let typed = [("username", "akowalska"), ("password", password)];
            s.typed(0, s.sign_in, after, &typed)
        })
        .collect();
    s.arrives(&all).await;
    let mut reviewer = s.w.app.member_with_mfa(s.w.company, &["reviewer"]).await;
    let service = s.numbers().await["services"][0]["id"].clone();
    let url = format!(
        "/api/v1/participations/{}/verdicts/{}",
        s.people[0],
        text(&service)
    );
    let body =
        json!({"verdict": "real", "note": "Checked with the help desk", "seen": TYPED.len()});
    let (status, v) = reviewer.client.put(&url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (s, reviewer)
}

#[tokio::test]
async fn only_a_reviewer_gets_whole_passwords() {
    let (s, mut reviewer) = with_passwords().await;
    let campaign = s.w.campaign.clone();
    let company = s.w.company;
    // Everything longer than the two characters that a file may show.
    let secret = |raw: &str, by: &str| {
        // The time of something can have these digits, too.
        for typed in TYPED.into_iter().filter(|t| *t != "0123") {
            let escaped = typed
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            for typed in [typed, &escaped] {
                assert!(!raw.contains(typed), "{by}: {typed}");
            }
            let inner: String = typed.chars().skip(1).take(4).collect();
            // These four are in no name and no word of the file.
            if ["1+1", "ażół", "ódź!"].contains(&inner.as_str()) {
                assert!(!raw.contains(&inner), "{by}: {inner}");
            }
        }
        for never in ["help desk", "typed_again", "too_short"] {
            assert!(!raw.contains(never), "{by}: {never}");
        }
    };
    let mut viewer = s.w.app.member(company, &["viewer"]).await;
    let mut operator = s.w.app.member(company, &["operator"]).await;
    for (by, client) in [
        ("viewer", &mut viewer),
        ("operator", &mut operator),
        ("reviewer", &mut reviewer.client),
    ] {
        let book = excel(client, &campaign).await;
        secret(&book.raw, by);
        let shown = book.table("Passwords");
        let shown: Vec<String> = shown.iter().map(|p| p["Password"].to_string()).collect();
        let expected = [
            "e••••••••••••1",
            "=••1",
            "0••3",
            " ••••••••••••••• ",
            "Z••••••••••ą",
            "_•••••_",
            "a••••••'",
            "ł•••!",
        ];
        assert_eq!(shown, expected, "{by}");
        let lengths = book.table("Passwords");
        let lengths: Vec<f64> = lengths.iter().map(|p| number(&p["Length"])).collect();
        assert_eq!(lengths, TYPED.map(|t| t.chars().count() as f64), "{by}");
        for table in TABLES {
            secret(
                &csv(client, &campaign, table).await,
                &format!("{by}: {table}"),
            );
        }
    }
    assert!(logged(&s, "campaign.passwords_exported").await.is_empty());

    let wish = json!({"format": "xlsx", "passwords": "whole"});
    let (status, data, headers) = ask(&mut reviewer.client, &campaign, wish).await;
    assert_eq!(status, StatusCode::OK);
    let cache = headers["cache-control"].to_str().unwrap();
    assert!(cache.contains("no-store"), "{cache}");
    let name = headers["content-disposition"].to_str().unwrap();
    assert!(name.contains("with%20passwords"), "{name}");
    let book = Book::of(&data);
    let shown = book.table("Passwords");
    let shown: Vec<String> = shown.iter().map(|p| p["Password"].to_string()).collect();
    // The reader leaves this sign of Excel for the underscore as it is.
    let expected = TYPED.map(|t| if t == "_x0041_" { "_x005F_x0041_" } else { t });
    assert_eq!(shown, expected);
    assert!(!book.raw.contains("<f>") && !book.raw.contains("help desk"));
    assert!(book.says("Passwords").contains("Whole"));
    // Each stands where it was typed, too, and nowhere else.
    for (sheet, column) in [("Forms", "Password"), ("Answers", "Answer")] {
        let table = book.table(sheet);
        let found: Vec<String> = table.iter().map(|r| r[column].to_string()).collect();
        for typed in expected {
            assert!(found.contains(&typed.to_string()), "{sheet}: {typed}");
        }
    }
    let has_them = ["Passwords", "Forms", "Answers"];
    let others = book.sheets.iter();
    for (sheet, rows) in others.filter(|(name, _)| !has_them.contains(&name.as_str())) {
        let cells = rows.iter().flatten().map(ToString::to_string);
        for cell in cells {
            assert!(!TYPED.contains(&cell.as_str()), "{sheet}: {cell}");
        }
    }
    let entries = logged(&s, "campaign.passwords_exported").await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["passwords"], TYPED.len());
    assert!(TYPED.iter().all(|t| !entries[0].to_string().contains(t)));
    // The other files are in the log as well.
    let entries = logged(&s, "campaign.exported").await;
    assert_eq!(entries.len(), 3 * (1 + TABLES.len()));
    assert_eq!(entries[0]["format"], "xlsx");
    assert_eq!(entries[0]["names"], true);
    assert_eq!(entries[1]["table"], "summary");
}

#[tokio::test]
async fn a_file_shows_as_much_of_a_password_as_was_collected() {
    let mut s = Sent::new().await;
    let before = [("username", "akowalska"), ("password", "Winter2023?")];
    let before = s.typed(0, s.sign_in, 600, &before);
    s.w.leave_passwords_out().await;
    let typed = ["Summer2024!", "S***!***11", "abc"].map(|password| {
        let typed = [("username", "akowalska"), ("password", password)];
        Did {
            at: Utc::now(),
            ..s.typed(0, s.sign_in, 700, &typed)
        }
    });
    let all: Vec<Did> = [before].into_iter().chain(typed).collect();
    s.arrives(&all).await;
    let mut reviewer = s.w.app.member_with_mfa(s.w.company, &["reviewer"]).await;
    let campaign = s.w.campaign.clone();
    for passwords in ["masked", "whole"] {
        let wish = json!({"format": "xlsx", "passwords": passwords});
        let book = Book::of(&file(&mut reviewer.client, &campaign, wish).await);
        assert!(!book.raw.contains("Summer") && !book.raw.contains("***"));
        let (whole, first) = match passwords {
            "whole" => ("Winter2023?", "Winter2023?"),
            _ => ("W•••••••••?", "W•••••••••? (11 characters)"),
        };
        let table = book.table("Passwords");
        let shown: Vec<String> = table.iter().map(|p| p["Password"].to_string()).collect();
        assert_eq!(shown, [whole, "S•••••••••!", "S•••••••••!", "•••"]);
        let lengths: Vec<f64> = table.iter().map(|p| number(&p["Length"])).collect();
        assert_eq!(lengths, [11.0, 11.0, 11.0, 3.0]);
        let short = [
            "S•••••••••! (11 characters)",
            "S•••••••••! (11 characters)",
            "••• (3 characters)",
        ];
        let expected: Vec<&str> = [first].into_iter().chain(short).collect();
        for (sheet, column) in [("Forms", "Password"), ("Answers", "Answer")] {
            let table = book.table(sheet);
            let found = table.iter().map(|r| r[column].to_string());
            let found: Vec<String> = found.filter(|a| expected.contains(&a.as_str())).collect();
            assert_eq!(found, expected, "{sheet}");
        }
        let said = match passwords {
            "whole" => "Whole, except where whole ones were not collected",
            _ => "First and last character",
        };
        assert!(book.says("Passwords").starts_with(said), "{passwords}");
    }
}

#[tokio::test]
async fn whole_passwords_need_more_than_a_changed_request() {
    let (mut s, mut reviewer) = with_passwords().await;
    let campaign = s.w.campaign.clone();
    let company = s.w.company;
    let whole = json!({"format": "xlsx", "passwords": "whole"});
    let refused = async |client: &mut Client, body: &Value, status, why: &str| {
        let (found, data, headers) = ask(client, &campaign, body.clone()).await;
        let said = String::from_utf8(data).expect("this is a file");
        assert_eq!(found, status, "{why}: {said}");
        assert!(said.contains(why), "{said}");
        assert!(!headers.contains_key("content-disposition"));
    };
    let mut operator = s.w.app.member(company, &["operator", "viewer"]).await;
    for client in [&mut s.viewer, &mut operator] {
        refused(client, &whole, StatusCode::FORBIDDEN, "").await;
    }
    let mut stranger =
        s.w.app
            .member(s.w.app.company("Other").await, &["reviewer"])
            .await;
    let plain = json!({"format": "xlsx"});
    for body in [&plain, &whole] {
        refused(&mut stranger, body, StatusCode::NOT_FOUND, "").await;
    }
    // CSV has them never, and neither has a file without names.
    for more in [
        json!({"format": "csv", "table": "passwords", "passwords": "whole"}),
        json!({"format": "xlsx", "names": false, "passwords": "whole"}),
        json!({"format": "xlsx", "passwords": "all"}),
        json!({"format": "csv", "table": "secrets"}),
        json!({"format": "csv"}),
        json!({"format": "pdf"}),
        json!({"format": "csv", "table": "people", "names": false}),
    ] {
        refused(&mut reviewer.client, &more, StatusCode::BAD_REQUEST, "").await;
    }
    // Neither an API token nor somebody without a second factor is enough.
    reviewer.sign_in(1).await;
    let made = reviewer
        .client
        .post("/api/v1/users/self/apitokens", json!({"name": "Script"}));
    let (status, token) = made.await;
    assert_eq!(status, StatusCode::CREATED, "{token}");
    let mut script = s.w.app.client();
    script.bearer = Some(text(&token["token"]));
    refused(
        &mut script,
        &whole,
        StatusCode::FORBIDDEN,
        "reauth-required",
    )
    .await;
    let mut late = s.w.app.member_without_mfa(company, &["reviewer"]).await;
    refused(&mut late.client, &whole, StatusCode::FORBIDDEN, "").await;

    // What nobody can write down is not sent.
    s.w.sql("ALTER TABLE audit_log RENAME TO away").await;
    for body in [&plain, &whole] {
        let error = StatusCode::INTERNAL_SERVER_ERROR;
        refused(&mut reviewer.client, body, error, "").await;
    }
    s.w.sql("ALTER TABLE away RENAME TO audit_log").await;
    // Whoever loses the role loses this.
    s.w.sql(&format!(
        "UPDATE company_members SET role = 'viewer' WHERE user_id = '{}'",
        reviewer.id
    ))
    .await;
    refused(&mut reviewer.client, &whole, StatusCode::FORBIDDEN, "").await;
    assert!(logged(&s, "campaign.passwords_exported").await.is_empty());
    assert!(logged(&s, "campaign.exported").await.is_empty());
}

#[tokio::test]
async fn whoever_loses_the_role_meanwhile_gets_no_file() {
    let (s, mut reviewer) = with_passwords().await;
    let campaign = s.w.campaign.clone();
    let pool = s.w.app.ctx.db.pool.clone();
    for (loses, status, body) in [
        (
            "UPDATE company_members SET role = 'viewer'",
            StatusCode::FORBIDDEN,
            json!({"format": "xlsx", "passwords": "whole"}),
        ),
        (
            "DELETE FROM company_members",
            StatusCode::NOT_FOUND,
            json!({"format": "xlsx"}),
        ),
    ] {
        // Making the file waits for this.
        let mut lock = pool.begin().await.unwrap();
        let sql = "LOCK TABLE submissions IN ACCESS EXCLUSIVE MODE";
        sqlx::query(sql).execute(&mut *lock).await.unwrap();
        let asking = ask(&mut reviewer.client, &campaign, body);
        let losing = async {
            let waits = "SELECT count(*) FROM pg_locks WHERE NOT granted \
                         AND database = (SELECT oid FROM pg_database WHERE datname = current_database())";
            eventually("the file waits", async || s.w.number(waits).await > 0).await;
            s.w.sql(&format!("{loses} WHERE user_id = '{}'", reviewer.id))
                .await;
            lock.rollback().await.unwrap();
        };
        let ((found, data, _), ()) = tokio::join!(asking, losing);
        assert_eq!(found, status, "{}", String::from_utf8_lossy(&data));
    }
    assert!(logged(&s, "campaign.passwords_exported").await.is_empty());
    assert!(logged(&s, "campaign.exported").await.is_empty());
}

#[tokio::test]
async fn no_program_runs_what_people_typed() {
    let mut s = Sent::new().await;
    let names = json!({"email": "x@acme.com", "first_name": "=HYPERLINK(\"http://x\")",
        "last_name": "@SUM(1)", "department": "+48 22", "position": "-1", "extra": {}});
    let link =
        json!({"token": siphon_protocol::link::Token::random().to_string(), "person": names});
    let sealed = s.w.app.ctx.cipher.enc_json(&link).unwrap();
    sqlx::query("UPDATE participations SET data = $1 WHERE id = $2")
        .bind(sealed)
        .bind(s.people[0])
        .execute(&s.w.app.ctx.db.pool)
        .await
        .unwrap();
    let typed = [("days", "=1+1"), ("device", "@home"), ("missing", "\t=2+2")];
    let long = "x".repeat(40_000);
    s.arrives(&[
        s.typed(0, s.questions, 60, &typed),
        s.typed(1, s.questions, 61, &[("missing", &long)]),
    ])
    .await;
    let campaign = s.w.campaign.clone();
    let book = excel(&mut s.viewer, &campaign).await;
    assert!(!book.raw.contains("<f>") && !book.raw.contains("<hyperlink "));
    let person = &book.table("People")[0];
    assert_eq!(person["Last name"], Data::String("@SUM(1)".into()));
    let answers = book.table("Answers");
    assert_eq!(answers[0]["Answer"], Data::String("=1+1".into()));
    // Longer than a cell can be.
    let cut = answers.last().unwrap()["Answer"].to_string();
    assert!(cut.chars().count() <= 32_767, "{}", cut.len());
    assert!(cut.starts_with("xxx") && cut.ends_with("(cut: 40,000 characters)"));

    let rows = csv_rows(&csv(&mut s.viewer, &campaign, "answers").await);
    let first = &rows[1];
    assert_eq!(first[..2], ["'@SUM(1)", "'=HYPERLINK(\"http://x\")"]);
    assert_eq!(rows[1].last().unwrap(), "'=1+1");
    assert_eq!(rows[3].last().unwrap(), "'\t'=2+2");
    let people = csv_rows(&csv(&mut s.viewer, &campaign, "people").await);
    assert!(people[1].contains(&"'+48 22".to_string()), "{people:?}");
}

#[tokio::test]
async fn a_file_without_names_points_at_nobody() {
    let mut s = Sent::new().await;
    // Sales has 6 people, the board and finance have 2 each, and 2 have no department.
    for n in 0..6 {
        let department = if n < 4 { "Sales" } else { "Board" };
        s.w.sql(&format!(
            "INSERT INTO people (id, company_id, email_hash, data) \
                 VALUES (gen_random_uuid(), '{}', 'm{n}', '\\x')",
            s.w.company
        ))
        .await;
        let person = json!({"email": format!("m{n}@acme.com"), "first_name": format!("M{n}"),
            "last_name": "Nowak", "department": department, "position": "", "extra": {}});
        let link =
            json!({"token": siphon_protocol::link::Token::random().to_string(), "person": person});
        sqlx::query(
            "INSERT INTO participations (id, campaign_id, person_id, data, sending, claimed_at, \
                 settled_at, sent_from) \
             SELECT gen_random_uuid(), $1, id, $2, 'sent', $3, $3, 'it@acme-support.com' \
             FROM people WHERE email_hash = $4::text::bytea",
        )
        .bind(s.w.campaign_id())
        .bind(s.w.app.ctx.cipher.enc_json(&link).unwrap())
        .bind(s.at)
        .bind(format!("m{n}"))
        .execute(&s.w.app.ctx.db.pool)
        .await
        .unwrap();
    }
    // A page that was changed by its visitor sends a name as a choice.
    let typed = [("days", "Kowalska"), ("device", "Both")];
    s.arrives(&[s.typed(0, s.questions, 60, &typed)]).await;
    let campaign = s.w.campaign.clone();
    let wish = json!({"format": "xlsx", "names": false});
    let book = Book::of(&file(&mut s.viewer, &campaign, wish).await);
    let mut sheets: Vec<&str> = book.sheets.keys().map(String::as_str).collect();
    sheets.sort_unstable();
    assert_eq!(
        sheets,
        [
            "Automatic visits",
            "Choices",
            "Departments",
            "Pages",
            "Services",
            "Summary"
        ]
    );
    for name in ["Kowalska", "Nowak", "Anna", "acme.com", "Board", "Finance"] {
        assert!(!book.raw.contains(name), "{name}");
    }
    let departments = book.table("Departments");
    let rows: Vec<(String, f64)> = departments
        .iter()
        .map(|d| (d["Department"].to_string(), number(&d["People"])))
        .collect();
    let expected = [
        ("Sales".to_string(), 6.0),
        ("3 others, put together".into(), 6.0),
    ];
    assert_eq!(rows, expected);
    assert_eq!(book.says("Names"), "Left out");
    let entries = logged(&s, "campaign.exported").await;
    assert_eq!(entries[0]["names"], false);
    // With names everybody has their own line.
    assert_eq!(
        excel(&mut s.viewer, &campaign)
            .await
            .table("Departments")
            .len(),
        4
    );
}

/// People go before programs, when there is no room for all.
#[tokio::test]
async fn visits_of_programs_are_left_out_first() {
    let s = Sent::new().await;
    s.everything().await;
    let pool = &s.w.app.ctx.db.pool;
    let campaign = s.w.campaign_id();
    let all = siphon_db::export::events(pool, campaign, 1000)
        .await
        .unwrap();
    assert_eq!(all.len(), 15);
    let some = siphon_db::export::events(pool, campaign, 12).await.unwrap();
    assert_eq!(some.len(), 12);
    let marked = some.iter().filter(|e| e.mark.is_some()).count();
    assert_eq!(marked, 0);
}

#[tokio::test]
async fn a_large_campaign_is_a_file_in_seconds() {
    let mut s = Sent::new().await;
    let ids = s.crowd(10_000).await;
    let ctx = &s.w.app.ctx;
    let pool = &ctx.db.pool;
    let origin = json!({"ip": "198.51.100.7", "country": "PL",
        "user_agent": common::visits::BROWSER, "head": false});
    sqlx::query(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
             stage_id, test, kind, at, sealed, details, opened_at) \
         SELECT gen_random_uuid(), $2, 1000 + row_number() OVER (), $3, $4, id, $5, false, \
             'visited', $6::timestamptz + n * interval '1 minute', '\\x', $7, now() \
         FROM unnest($1::uuid[]) id, generate_series(1, 20) n",
    )
    .bind(&ids)
    .bind(s.w.agent)
    .bind(s.w.engagement)
    .bind(s.w.campaign_id())
    .bind(s.questions)
    .bind(s.at)
    .bind(ctx.cipher.enc_json(&origin).unwrap())
    .execute(pool)
    .await
    .unwrap();
    s.w.sql("ANALYZE").await;
    let campaign = s.w.campaign.clone();
    let begun = Instant::now();
    let data = file(&mut s.viewer, &campaign, json!({"format": "xlsx"})).await;
    let took = begun.elapsed();
    println!("{} bytes in {took:?}", data.len());
    // The release build needs a fraction of this.
    let limit = if cfg!(debug_assertions) { 60 } else { 15 };
    assert!(took < Duration::from_secs(limit), "{took:?}");
    let mut book: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(&data)).unwrap();
    let events = book.worksheet_range("Events").unwrap();
    assert_eq!(events.height(), 1 + 200_000 + 10_006);
}
