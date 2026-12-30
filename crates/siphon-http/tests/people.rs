//! Lists of people who get emails.

use std::time::{Duration, Instant};

use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_core::backup;
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::*;

const STAFF: &str = "email;first name;last name;department;office\n\
    anna@acme.com;Anna;Kowalska;Finance;Warsaw\n\
    jan@acme.com;Jan;Nowak;IT;Gdansk\n";

struct World {
    app: TestApp,
    company: Uuid,
    operator: Client,
}

impl World {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let company = app.company("Acme").await;
        let operator = app.member(company, &["operator"]).await;
        Self {
            app,
            company,
            operator,
        }
    }

    async fn list(&mut self, name: &str) -> String {
        let url = format!("/api/v1/companies/{}/lists", self.company);
        let (status, v) = self.operator.post(&url, json!({"name": name})).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        format!("/api/v1/lists/{}", v["id"].as_str().unwrap())
    }

    async fn import(&mut self, list: &str, query: &str, file: &str) -> Value {
        let url = format!("{list}/import{query}");
        let bytes = file.as_bytes();
        let (status, v) = self.operator.upload(&url, "file", "staff.csv", bytes).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v
    }

    async fn people(&mut self, list: &str) -> Vec<Value> {
        let (status, v) = self.operator.get(&format!("{list}/people")).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["results"].as_array().unwrap().clone()
    }

    async fn rows(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM people")
            .fetch_one(&self.app.ctx.db.pool)
            .await
            .unwrap()
    }
}

fn counts(v: &Value) -> [i64; 4] {
    ["added", "updated", "unchanged", "removed"].map(|k| v[k].as_i64().unwrap())
}

#[tokio::test]
async fn a_list_is_checked_first_and_then_imported() {
    let mut w = World::new().await;
    let list = w.list("Head office").await;
    let checked = w.import(&list, "?check=true", STAFF).await;
    assert_eq!(counts(&checked), [2, 0, 0, 0]);
    let columns = checked["columns"].as_array().unwrap();
    assert_eq!(
        columns[0],
        json!({"name": "email", "part": "email", "example": "anna@acme.com"})
    );
    assert_eq!(
        columns[4],
        json!({"name": "office", "part": "extra", "example": "Warsaw"})
    );
    assert_eq!(w.rows().await, 0);
    assert!(w.people(&list).await.is_empty());

    let columns = "?columns=email,first_name,last_name,department,extra";
    assert_eq!(counts(&w.import(&list, columns, STAFF).await), [2, 0, 0, 0]);
    // In the order of their last names.
    let people = w.people(&list).await;
    assert_eq!(people[0]["email"], "anna@acme.com");
    assert_eq!(people[0]["extra"], json!({"office": "Warsaw"}));
    assert_eq!(people[1]["last_name"], "Nowak");
    let (_, v) = w.operator.get(&list).await;
    assert_eq!(
        (&v["name"], &v["people"]),
        (&json!("Head office"), &json!(2))
    );
}

#[tokio::test]
async fn importing_again_updates_people() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    w.import(&list, "", STAFF).await;
    let id = w.people(&list).await[0]["id"].clone();
    // Written differently, it is still the same address. Columns that are not there stay.
    let file = "email,last name\nANNA@Acme.com,Lis\nnew@acme.com,New\n";
    let v = w.import(&list, "?check=true", file).await;
    assert_eq!((counts(&v), &v["absent"]), ([1, 1, 0, 0], &json!(1)));
    w.import(&list, "", file).await;
    let people = w.people(&list).await;
    assert_eq!(people.len(), 3);
    let anna = people.iter().find(|p| p["id"] == id).unwrap();
    let shown = ["email", "first_name", "last_name", "department"].map(|k| &anna[k]);
    assert_eq!(shown, ["ANNA@acme.com", "Anna", "Lis", "Finance"]);
    assert_eq!(anna["extra"], json!({"office": "Warsaw"}));
    assert_eq!(counts(&w.import(&list, "", file).await), [0, 0, 2, 0]);

    // Whoever left the company is not in the file any more.
    let v = w.import(&list, "?absent=remove", file).await;
    assert_eq!(counts(&v), [0, 0, 2, 1]);
    assert_eq!(w.people(&list).await.len(), 2);
    assert_eq!(w.rows().await, 2);
}

#[tokio::test]
async fn a_saved_list_can_be_imported_again() {
    let mut w = World::new().await;
    let list = w.list("Head / office").await;
    let staff = "email,first name,last name,department,position,office,phone\n\
        anna@acme.com,Anna,Kowalska,\"Finance; \"\"Audit\"\", Tax\",=1+1,Łódź,+48 600 100 200\n\
        +jan@acme.com,Jan,Nowak,IT; -Dev,@home,,\n";
    w.import(&list, "", staff).await;
    // Only Ewa has a floor, so the others have none in the file.
    let ewa = json!({"email": "ewa@acme.com", "extra": {"floor": "3"}});
    let (status, _) = w.operator.post(&format!("{list}/people"), ewa).await;
    assert_eq!(status, StatusCode::CREATED);
    let before = w.people(&list).await;

    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let url = format!("{list}/export");
    for (separator, first) in [
        (
            ",",
            "email,first name,last name,department,position,floor,office,phone",
        ),
        (
            ";",
            "email;first name;last name;department;position;floor;office;phone",
        ),
    ] {
        let body = json!({"separator": separator}).to_string();
        let json_type = [("content-type", "application/json")];
        let (status, file, headers) = viewer
            .send(Method::POST, &url, body.into_bytes(), &json_type)
            .await;
        let text = String::from_utf8(file.to_vec()).unwrap();
        assert_eq!(status, StatusCode::OK, "{text}");
        assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
        let name = headers["content-disposition"].to_str().unwrap();
        assert!(name.contains("Head%20-%20office%20"), "{name}");
        // Excel reads the letters only with this mark, and must not calculate anything.
        let lines: Vec<&str> = text.strip_prefix('\u{feff}').unwrap().lines().collect();
        assert_eq!((lines[0], lines.len()), (first, 4), "{text}");
        assert!(
            text.contains("'=1+1") && text.contains("'+48 600"),
            "{text}"
        );

        // Nothing changes, and everything arrives elsewhere.
        assert_eq!(counts(&w.import(&list, "", &text).await), [0, 0, 3, 0]);
        assert_eq!(w.people(&list).await, before);
        let other = w
            .app
            .company(&format!("Other {}", separator.len() + first.len()))
            .await;
        let mut there = w.app.member(other, &["operator"]).await;
        let lists = format!("/api/v1/companies/{other}/lists");
        let (_, made) = there.post(&lists, json!({"name": "Copy"})).await;
        let copy = format!("/api/v1/lists/{}", made["id"].as_str().unwrap());
        let to = format!("{copy}/import");
        let (status, v) = there.upload(&to, "file", "a.csv", text.as_bytes()).await;
        assert_eq!((status, counts(&v)), (StatusCode::OK, [3, 0, 0, 0]), "{v}");
        let (_, v) = there.get(&format!("{copy}/people")).await;
        let people = v["results"].as_array().unwrap();
        for (one, two) in people.iter().zip(&before) {
            for part in ["email", "first_name", "last_name", "department", "position"] {
                assert_eq!(one[part], two[part]);
            }
        }
        // For everybody without a role there the list is not there.
        let (status, _) = there.post(&url, json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        sqlx::query("DELETE FROM companies WHERE id = $1")
            .bind(other)
            .execute(&w.app.ctx.db.pool)
            .await
            .unwrap();
    }
    let (status, v) = viewer.post(&url, json!({"separator": "x"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");

    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=list.exported").await;
    assert_eq!(log["results"].as_array().unwrap().len(), 2, "{log}");
    let entry = &log["results"][0];
    assert_eq!(entry["data"]["people"], 3);
    assert!(!entry.to_string().contains("anna"), "{entry}");
}

#[tokio::test]
async fn people_in_a_refused_row_stay_on_the_list() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    w.import(&list, "", STAFF).await;
    // Jan is in the file, although something in the row is wrong.
    let long = "x".repeat(201);
    let file = format!("email,department\nnew@acme.com,IT\nJAN@acme.com,{long}\n");
    for query in ["?absent=remove&check=true", "?absent=remove"] {
        let v = w.import(&list, query, &file).await;
        assert_eq!((counts(&v), &v["absent"]), ([1, 0, 0, 1], &json!(1)));
        assert_eq!(v["refused_count"], 1);
    }
    let people = w.people(&list).await;
    let mut left: Vec<_> = people
        .iter()
        .map(|p| p["email"].as_str().unwrap())
        .collect();
    left.sort_unstable();
    assert_eq!(left, ["jan@acme.com", "new@acme.com"]);
}

#[tokio::test]
async fn rows_that_cannot_be_used_are_named() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    let v = w.import(&list, "", "email\nnobody\na@acme.com\n").await;
    assert_eq!(
        v["refused"],
        json!([{"line": 2, "reason": "“nobody” is not an email address."}])
    );
    assert_eq!((&v["refused_count"], &v["added"]), (&json!(1), &json!(1)));
    let url = format!("{list}/import");
    for (query, file, word) in [
        ("", "PK\u{3}\u{4}", "CSV"),
        ("", "name\nAnna\n", "email address"),
        ("?columns=email,what", "a,b\nx@acme.com,1\n", "columns"),
    ] {
        let url = format!("{url}{query}");
        let (status, v) = w
            .operator
            .upload(&url, "file", "x.csv", file.as_bytes())
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v.to_string().contains(word), "{v}");
    }
}

#[tokio::test]
async fn people_can_be_added_changed_and_taken_off() {
    let mut w = World::new().await;
    let (one, two) = (w.list("One").await, w.list("Two").await);
    w.import(&one, "", STAFF).await;
    w.import(&two, "", STAFF).await;
    assert_eq!(w.rows().await, 2, "a person in two lists is one person");

    let url = format!("{one}/people");
    let ewa = json!({"email": " ewa@acme.com ", "first_name": "Ewa", "extra": {"Floor No.": "3"}});
    let (status, v) = w.operator.post(&url, ewa).await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!(
        (&v["email"], &v["extra"]),
        (&json!("ewa@acme.com"), &json!({"floor_no": "3"}))
    );
    let ewa = format!("{url}/{}", v["id"].as_str().unwrap());
    let (status, v) = w.operator.put(&ewa, json!({"department": "HR"})).await;
    assert_eq!(
        (status, &v["first_name"], &v["department"]),
        (StatusCode::OK, &json!("Ewa"), &json!("HR"))
    );
    for (body, field) in [
        (json!({"email": "JAN@acme.com"}), "email"),
        (json!({"email": "nobody"}), "email"),
        (json!({"position": "x".repeat(201)}), "position"),
        (json!({"extra": {"a": 1}}), "extra"),
    ] {
        let (status, v) = w.operator.put(&ewa, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v[field].is_array(), "{v}");
    }
    let (status, v) = w
        .operator
        .post(&url, json!({"email": "ewa@acme.com"}))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    // Somebody on another list only comes onto this one.
    let (status, _) = w
        .operator
        .post(&format!("{two}/people"), json!({"email": "ewa@acme.com"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(w.rows().await, 3);

    assert_eq!(w.operator.delete(&ewa).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.operator.delete(&ewa).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        w.operator.put(&ewa, json!({})).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        (w.people(&one).await.len(), w.people(&two).await.len()),
        (2, 3)
    );
    assert_eq!(w.operator.delete(&two).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.rows().await, 2, "whoever is on no list any more is gone");

    let (status, v) = w.operator.patch(&one, json!({"name": "Everybody"})).await;
    assert_eq!((status, &v["name"]), (StatusCode::OK, &json!("Everybody")));
    assert_eq!(
        w.operator.patch(&one, json!({"name": ""})).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn people_are_found_and_shown_in_parts() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    w.import(&list, "", STAFF).await;
    let mut found = async |query: &str| {
        let (_, v) = w.operator.get(&format!("{list}/people?{query}")).await;
        let results = v["results"].as_array().unwrap().clone();
        let emails = results
            .iter()
            .map(|p| p["email"].as_str().unwrap().to_string());
        (emails.collect::<Vec<_>>(), v["next"].is_string())
    };
    assert_eq!(found("search=KOWAL").await.0, ["anna@acme.com"]);
    assert_eq!(found("search=anna+kow").await.0, ["anna@acme.com"]);
    assert_eq!(found("search=gdansk").await.0, ["jan@acme.com"]);
    assert!(found("search=nobody").await.0.is_empty());
    assert_eq!(
        found("page_size=1").await,
        (vec!["anna@acme.com".to_string()], true)
    );
}

#[tokio::test]
async fn the_departments_and_positions_of_a_company_are_named_once() {
    let mut w = World::new().await;
    let url = format!("/api/v1/companies/{}/groups", w.company);
    let (status, v) = w.operator.get(&url).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v, json!({"people": 0, "departments": [], "positions": []}));
    let (one, two) = (w.list("One").await, w.list("Two").await);
    let file = "email,department,position\n\
        a@acme.com,Sales,Sales Director\n\
        b@acme.com,sales ,Clerk\n\
        c@acme.com,Sales,\n\
        d@acme.com,IT  Security,Director\n\
        e@acme.com,,Clerk\n";
    w.import(&one, "", file).await;
    // Whoever is on two lists counts once.
    w.import(
        &two,
        "",
        "email,department\na@acme.com,Sales\nf@acme.com,HR\n",
    )
    .await;
    let (_, v) = w.operator.get(&url).await;
    let group = |name: &str, people: usize| json!({"name": name, "people": people});
    assert_eq!(v["people"], 6);
    assert_eq!(
        v["departments"],
        json!([group("HR", 1), group("IT Security", 1), group("Sales", 3)])
    );
    assert_eq!(
        v["positions"],
        json!([
            group("Clerk", 2),
            group("Director", 1),
            group("Sales Director", 1)
        ])
    );
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    assert_eq!(viewer.get(&url).await.0, StatusCode::OK);
    let other = w.app.company("Other").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    assert_eq!(stranger.get(&url).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_operators_change_lists_and_strangers_see_none() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    w.import(&list, "", STAFF).await;
    let person = w.people(&list).await[0]["id"].as_str().unwrap().to_string();
    let other = w.app.company("Other").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let lists = format!("/api/v1/companies/{}/lists", w.company);
    let (person, people) = (format!("{list}/people/{person}"), format!("{list}/people"));
    let name = json!({"name": "X"});
    for (client, read, write) in [
        (&mut stranger, StatusCode::NOT_FOUND, StatusCode::NOT_FOUND),
        (&mut viewer, StatusCode::OK, StatusCode::FORBIDDEN),
    ] {
        for url in [&lists, &list, &people] {
            assert_eq!(client.get(url).await.0, read, "{url}");
        }
        let import = format!("{list}/import");
        for (status, v) in [
            client.post(&lists, name.clone()).await,
            client.patch(&list, name.clone()).await,
            client.delete(&list).await,
            client.post(&people, json!({"email": "x@acme.com"})).await,
            client.put(&person, json!({})).await,
            client.delete(&person).await,
            client
                .upload(&import, "file", "x.csv", STAFF.as_bytes())
                .await,
        ] {
            assert_eq!(status, write, "{v}");
        }
    }
    assert_eq!(w.people(&list).await.len(), 2);
}

#[tokio::test]
async fn names_are_encrypted_and_still_found_after_a_restore() {
    let mut w = World::new().await;
    let list = w.list("Staff").await;
    w.import(&list, "", STAFF).await;
    let pool = &w.app.ctx.db.pool;
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT row_to_json(p)::text FROM people p \
         UNION ALL SELECT row_to_json(a)::text FROM audit_log a",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let all = rows.join("\n");
    // Bytes are written as hex.
    for word in ["Kowalska", "anna@acme", "Warsaw"] {
        assert!(!all.contains(word));
        assert!(!all.contains(&siphon_crypto::hash::hex(word.as_bytes())));
    }
    // Nobody can see that somebody is known to two clients.
    let other = w.app.company("Other").await;
    let mut operator = w.app.member(other, &["operator"]).await;
    let url = format!("/api/v1/companies/{other}/lists");
    let (_, v) = operator.post(&url, json!({"name": "Staff"})).await;
    let theirs = format!("/api/v1/lists/{}/import", v["id"].as_str().unwrap());
    let (_, v) = operator
        .upload(&theirs, "file", "x.csv", STAFF.as_bytes())
        .await;
    assert_eq!(v["added"], 2);
    let hashes: i64 = sqlx::query_scalar("SELECT count(DISTINCT email_hash) FROM people")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(hashes, 4);

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("backup.siphon");
    backup::create(&w.app.ctx, &file, None).await.unwrap();
    let new = TestApp::with_keys_of(&w.app).await;
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    let mut operator = new.member(w.company, &["operator"]).await;
    let import = format!("{list}/import");
    let (_, v) = operator
        .upload(&import, "file", "x.csv", STAFF.as_bytes())
        .await;
    assert_eq!(counts(&v), [0, 0, 2, 0], "{v}");
}

#[tokio::test]
async fn ten_thousand_people_take_a_moment() {
    let mut w = World::new().await;
    let list = w.list("Everybody").await;
    let row = |n: usize| {
        format!(
            "person{n}@acme.com,First{n},Last{n},Department {}\n",
            n % 20
        )
    };
    let file: String = (0..10_000).map(row).collect();
    let file = format!("email,first name,last name,department\n{file}");
    for expected in [[10_000, 0, 0, 0], [0, 0, 10_000, 0]] {
        let start = Instant::now();
        assert_eq!(counts(&w.import(&list, "", &file).await), expected);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
    let start = Instant::now();
    let (_, v) = w
        .operator
        .get(&format!("{list}/people?search=last9999"))
        .await;
    assert_eq!(v["results"].as_array().unwrap().len(), 1);
    assert!(start.elapsed() < Duration::from_secs(2));
}
