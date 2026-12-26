//! Campaigns: their own copy of a scenario, their settings, and what is kept of them.

use http::{Method, StatusCode};
use serde_json::{Value, json};
use siphon_db::sqlx;
use uuid::Uuid;

mod common;
use common::*;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n made up";
const JPG: &[u8] = b"\xff\xd8\xff made up";

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}")).into()
}

struct World {
    app: TestApp,
    company: Uuid,
    engagement: Uuid,
    agent: Uuid,
    address: Uuid,
    operator: Client,
    /// Address in the API of a scenario with an email and three pages.
    library: String,
}

impl World {
    async fn new() -> Self {
        let app = TestApp::new().await;
        let company = app.company("Acme").await;
        let engagement = app.engagement(company).await;
        let (agent, _) = app.agent("Agent 1").await;
        let address = app
            .address(engagement, agent, "portal.example.com", 443)
            .await;
        let operator = app.member(company, &["operator"]).await;
        let mut w = Self {
            app,
            company,
            engagement,
            agent,
            address,
            operator,
            library: String::new(),
        };
        let made = w.app.example(&mut w.operator, company, "Remote work").await;
        w.library = format!("/api/v1/scenarios/{}", text(&made["id"]));
        w
    }

    async fn get(&mut self, url: &str) -> Value {
        let (status, v) = self.operator.get(url).await;
        assert_eq!(status, StatusCode::OK, "{url}: {v}");
        v
    }

    /// Posts to an address below the API's.
    async fn make(&mut self, url: &str, body: Value) -> Value {
        let (status, v) = self.operator.post(&format!("/api/v1{url}"), body).await;
        assert_eq!(status, StatusCode::CREATED, "{url}: {v}");
        v
    }

    async fn sender(&mut self, company: Uuid) -> Value {
        let body = json!({
            "name": "Relay", "host": "mail.example.com", "port": 25, "encryption": "none",
            "username": "", "from_name": "IT", "from_address": "it@acme-support.com",
            "per_minute": 30,
        });
        self.make(&format!("/companies/{company}/senders"), body)
            .await["id"]
            .clone()
    }

    /// A list with Anna, and her id.
    async fn list(&mut self, company: Uuid) -> (Value, String) {
        let url = format!("/companies/{company}/lists");
        let list = self.make(&url, json!({"name": "Staff"})).await["id"].clone();
        let url = format!("/lists/{}/people", text(&list));
        let person = self.make(&url, json!({"email": "anna@acme.com"})).await;
        (list, text(&person["id"]))
    }

    /// A campaign with a copy of the scenario in the library.
    async fn campaign(&mut self) -> Campaign {
        let url = format!("/engagements/{}/campaigns", self.engagement);
        let scenario = self.library.rsplit('/').next().unwrap();
        let made = self.make(&url, json!({"scenario": scenario})).await;
        Campaign {
            url: format!("/api/v1/campaigns/{}", text(&made["id"])),
            copy: format!("/api/v1/scenarios/{}", text(&made["scenario"]["id"])),
        }
    }

    /// As if it was started a moment ago.
    async fn start(&mut self, c: &Campaign) {
        let sender = self.sender(self.company).await;
        let settings = json!({"sender": sender, "address": self.address});
        let (status, v) = self.operator.patch(&c.url, settings).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        self.set(
            c,
            "started_at = now(), link_origin = 'https://x', begins = now(), version_since = now()",
        )
        .await;
    }

    async fn set(&mut self, c: &Campaign, what: &str) {
        let sql = format!("UPDATE campaigns SET {what} WHERE id = $1");
        let id: Uuid = c.url.rsplit('/').next().unwrap().parse().unwrap();
        let done = sqlx::query(&sql).bind(id).execute(&self.app.ctx.db.pool);
        assert_eq!(done.await.unwrap().rows_affected(), 1);
    }

    async fn upload(&mut self, url: &str, path: &str, bytes: &[u8]) -> Value {
        let url = format!("{url}/files?path={path}");
        let (status, v) = self.operator.upload(&url, "file", "a", bytes).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        v
    }

    async fn versions(&mut self, c: &Campaign) -> Vec<Value> {
        let list = self.get(&format!("{}/versions", c.url)).await;
        list.as_array().unwrap().clone()
    }

    async fn version(&mut self, c: &Campaign, number: i64) -> Value {
        self.get(&format!("{}/versions/{number}", c.url)).await
    }

    /// Changes a page or an email and returns the answer.
    async fn write(&mut self, url: &str, method: Method, change: Value) -> (StatusCode, Value) {
        let mut body = change;
        body["version"] = self.get(url).await["version"].clone();
        let (status, v, _) = self.operator.call(method, url, Some(body), &[]).await;
        (status, v)
    }

    async fn people(&self) -> i64 {
        let count = sqlx::query_scalar("SELECT count(*) FROM people");
        count.fetch_one(&self.app.ctx.db.pool).await.unwrap()
    }
}

struct Campaign {
    url: String,
    /// Address in the API of its own scenario.
    copy: String,
}

impl Campaign {
    async fn pages(&self, w: &mut World) -> Vec<String> {
        pages(w, &self.copy).await
    }
}

/// The addresses in the API of the pages of a scenario.
async fn pages(w: &mut World, scenario: &str) -> Vec<String> {
    let shown = w.get(scenario).await;
    let stages = shown["stages"].as_array().unwrap().iter();
    stages
        .map(|s| format!("{scenario}/stages/{}", text(&s["id"])))
        .collect()
}

#[tokio::test]
async fn a_campaign_works_on_its_own_copy() {
    let mut w = World::new().await;
    let library = w.library.clone();
    let from = pages(&mut w, &library).await;
    w.upload(&from[0], "img/desk.png", PNG).await;
    w.upload(&format!("{library}/email"), "img/mail.png", PNG)
        .await;
    let last = from[2].rsplit('/').next().unwrap();
    let service = json!({"name": "VPN", "kind": "vpn"});
    let service = w
        .make(&format!("/companies/{}/services", w.company), service)
        .await["id"]
        .clone();
    let first = w.get(&from[0]).await;
    let rules = json!([{"field": first["fields"][0]["name"], "test": {"is": "empty"},
                        "then": {"do": "go_to", "stage": last}}]);
    let change = json!({"rules": rules, "service": service});
    let (status, v) = w.write(&from[0], Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let body = json!({"redirect_url": "https://intranet.acme.com/"});
    assert_eq!(w.operator.patch(&library, body).await.0, StatusCode::OK);

    let c = w.campaign().await;
    let shown = w.get(&c.url).await;
    assert_eq!(shown["name"], "Remote work");
    assert_eq!(shown["state"], "draft");
    assert_eq!(shown["engagement"]["id"], json!(w.engagement));
    assert_eq!(shown["company"]["roles"], json!(["operator"]));
    assert_eq!(
        (&shown["scenario"]["pages"], &shown["scenario"]["email"]),
        (&json!(3), &json!(true))
    );
    let all = format!("/api/v1/engagements/{}/campaigns", w.engagement);
    assert_eq!(w.get(&all).await[0]["id"], shown["id"]);

    // The same content under other ids, also where a rule leads to a page.
    let copy = w.get(&c.copy).await;
    assert_eq!(copy["campaign"]["id"], shown["id"]);
    let around = json!({"id": w.engagement, "name": "Spring test"});
    assert_eq!(copy["campaign"]["engagement"], around);
    assert_eq!(copy["redirect_url"], "https://intranet.acme.com/");
    let to = c.pages(&mut w).await;
    assert_eq!(to.len(), 3);
    for (from, to) in from.iter().zip(&to) {
        let (from, to) = (w.get(from).await, w.get(to).await);
        assert_ne!(from["id"], to["id"]);
        for part in ["name", "slug", "html", "fields", "service"] {
            assert_eq!(from[part], to[part], "{part}");
        }
    }
    let first = w.get(&to[0]).await;
    let third = w.get(&to[2]).await;
    assert_eq!(first["rules"][0]["then"]["stage"], third["id"]);
    let file = format!("{}/files/{}", to[0], text(&first["files"][0]["id"]));
    assert_eq!(first["files"][0]["path"], "img/desk.png");
    assert_eq!(w.operator.download(&file).await, PNG);
    let email = w.get(&format!("{}/email", c.copy)).await;
    let original = w.get(&format!("{library}/email")).await;
    assert_eq!(email["html"], original["html"]);
    assert_eq!(email["files"][0]["path"], "img/mail.png");

    // The library shows only its own.
    let listed = format!("/api/v1/companies/{}/scenarios", w.company);
    let listed = w.get(&listed).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(w.get(&library).await["campaign"], Value::Null);

    // Neither side sees what happens on the other.
    let change = json!({"html": "<p>Library</p>", "fields": [], "rules": []});
    let (status, v) = w.write(&from[2], Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let change = json!({"html": "<p>Campaign</p>", "fields": [], "rules": []});
    let (status, v) = w.write(&to[1], Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.get(&to[2]).await["html"], third["html"]);
    assert_ne!(w.get(&from[1]).await["html"], "<p>Campaign</p>");
    assert_eq!(w.operator.delete(&library).await.0, StatusCode::NO_CONTENT);
    assert_eq!(c.pages(&mut w).await, to);
    assert_eq!(w.operator.download(&file).await, PNG);

    // It goes only together with its campaign, and is no page for testing an address.
    let (status, v) = w.operator.delete(&c.copy).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    let address = format!(
        "/api/v1/engagements/{}/addresses/{}",
        w.engagement, w.address
    );
    for body in [
        json!({"test_scenario": copy["id"]}),
        json!({"neutral": "page", "neutral_scenario": copy["id"]}),
    ] {
        let (status, v) = w.operator.patch(&address, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    }
}

#[tokio::test]
async fn a_change_after_the_start_keeps_what_was_there() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let to = c.pages(&mut w).await;
    let picture = w.upload(&to[0], "img/desk.png", PNG).await;
    let (status, v) = w
        .write(&to[0], Method::PATCH, json!({"name": "First"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.versions(&c).await, [Value::Null; 0], "a draft keeps none");

    w.start(&c).await;
    let before = w.get(&to[2]).await["html"].clone();
    let change = json!({"html": "<p>Corrected</p>", "fields": [], "rules": []});
    let (status, v) = w.write(&to[2], Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let all = w.versions(&c).await;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["number"], 1);
    let shown = w.get(&c.url).await;
    assert_eq!(all[0]["since"], shown["started_at"]);
    assert_eq!(all[0]["until"], shown["version_since"]);
    assert_eq!(shown["version"], 2);
    let first = w.version(&c, 1).await;
    assert_eq!(first["stages"][0]["name"], "First");
    assert_eq!(first["stages"][2]["html"], before);
    assert_eq!(first["stages"][0]["files"][0]["path"], "img/desk.png");
    assert_eq!(first["email"]["subject"], "How do you work best?");

    // Saving without a change is none.
    let email = format!("{}/email", c.copy);
    for (url, method) in [(&to[2], Method::PATCH), (&email, Method::PUT)] {
        let (status, v) = w.write(url, method, json!({})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    let order: Vec<&str> = to.iter().map(|t| t.rsplit('/').next().unwrap()).collect();
    let order_url = format!("{}/order", c.copy);
    let (status, _) = w
        .operator
        .put(&order_url, json!({"stages": order.clone()}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = w
        .operator
        .patch(&c.copy, json!({"name": "Other name", "redirect_url": ""}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(w.versions(&c).await.len(), 1);

    // A new picture in place of the old one, then none.
    let new = w.upload(&to[0], "img/desk.png", JPG).await;
    assert_ne!(new["id"], picture["id"]);
    let url = format!("{}/files/{}", to[0], text(&new["id"]));
    assert_eq!(w.operator.delete(&url).await.0, StatusCode::NO_CONTENT);
    for (number, bytes) in [(1, PNG), (2, PNG), (3, JPG)] {
        let version = w.version(&c, number).await;
        let file = &version["stages"][0]["files"][0];
        assert_eq!(file["path"], "img/desk.png");
        let url = format!("{}/versions/{number}/files/{}", c.url, text(&file["id"]));
        assert_eq!(w.operator.download(&url).await, bytes);
    }

    // The email, the address at the end, the order, and which pages there are.
    let (status, v) = w
        .write(&email, Method::PUT, json!({"subject": "Another subject"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let redirect = json!({"redirect_url": "https://intranet.acme.com/"});
    let (status, v) = w.operator.patch(&c.copy, redirect).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let turned: Vec<&str> = order.iter().rev().copied().collect();
    let (status, v) = w.operator.put(&order_url, json!({"stages": turned})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let copy = c.copy.strip_prefix("/api/v1").unwrap();
    let added = w
        .make(&format!("{copy}/stages"), json!({"name": "Added"}))
        .await;
    let added = format!("{}/stages/{}", c.copy, text(&added["id"]));
    assert_eq!(w.operator.delete(&added).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.versions(&c).await.len(), 8);
    let subject = |v: &Value| v["email"]["subject"].clone();
    assert_eq!(subject(&w.version(&c, 4).await), "How do you work best?");
    let fifth = w.version(&c, 5).await;
    assert_eq!(subject(&fifth), "Another subject");
    assert_eq!(fifth["redirect_url"], Value::Null);
    let sixth = w.version(&c, 6).await;
    assert_eq!(sixth["redirect_url"], "https://intranet.acme.com/");
    assert_eq!(sixth["stages"][0]["id"], json!(order[0]));
    let seventh = w.version(&c, 7).await;
    assert_eq!(seventh["stages"][0]["id"], json!(order[2]));
    assert_eq!(seventh["stages"].as_array().unwrap().len(), 3);
    let eighth = w.version(&c, 8).await;
    assert_eq!(eighth["stages"][3]["name"], "Added");
    // One follows the other without a gap.
    for pair in w.versions(&c).await.windows(2) {
        assert_eq!(pair[0]["until"], pair[1]["since"]);
    }
    w.app.stored_file_count().await;

    // Nothing changes after the end.
    w.set(&c, "ended_at = now()").await;
    let (status, v) = w.write(&email, Method::PUT, json!({"subject": "x"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    let url = format!("{}/files?path=img/late.png", to[0]);
    let (status, v) = w.operator.upload(&url, "file", "a", PNG).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(w.versions(&c).await.len(), 8);
    let (status, _) = w.operator.get(&format!("{}/versions/9", c.url)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // An engagement takes everything with it.
    let mut admin = w.app.admin().await;
    let url = format!("/api/v1/engagements/{}", w.engagement);
    let (status, v) = admin
        .delete_with(&url, json!({"name": "Spring test"}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(w.app.stored_file_count().await, 0);
}

#[tokio::test]
async fn only_drafts_can_be_deleted() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let first = c.pages(&mut w).await[0].clone();
    w.upload(&first, "img/desk.png", PNG).await;
    assert_eq!(w.operator.delete(&c.url).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.operator.get(&c.url).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.operator.get(&c.copy).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.app.stored_file_count().await, 1, "only the signed scope");

    let c = w.campaign().await;
    w.start(&c).await;
    let (status, v) = w.operator.delete(&c.url).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    w.set(&c, "ended_at = now()").await;
    let (status, v) = w.operator.delete(&c.url).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(c.pages(&mut w).await.len(), 3);
}

#[tokio::test]
async fn it_uses_only_what_belongs_to_its_company() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let other = w.app.company("Other").await;
    let elsewhere = w.app.engagement(other).await;
    let beside = w.app.engagement(w.company).await;
    let of_other = w
        .app
        .address(elsewhere, w.agent, "a.example.com", 443)
        .await;
    let of_beside = w.app.address(beside, w.agent, "b.example.com", 443).await;
    let mine = w.operator.clone();
    w.operator = w.app.member(other, &["operator"]).await;
    let foreign_sender = w.sender(other).await;
    let (foreign_list, _) = w.list(other).await;
    let theirs = w.app.example(&mut w.operator, other, "Theirs").await;
    let foreign_scenario = theirs["id"].clone();
    w.operator = mine;
    let sender = w.sender(w.company).await;
    let (list, _) = w.list(w.company).await;

    let nothing = Uuid::new_v4();
    for (field, value) in [
        ("sender", foreign_sender),
        ("sender", json!(nothing)),
        ("address", json!(of_other)),
        // Of the same company, but the rules of another engagement.
        ("address", json!(of_beside)),
        ("lists", json!([list, foreign_list])),
        ("lists", json!([nothing])),
        ("lists", json!("Staff")),
    ] {
        let body = json!({field: value, "name": "Changed"});
        let (status, v) = w.operator.patch(&c.url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {v}");
        assert!(v[field][0].is_string(), "{field}: {v}");
    }
    let shown = w.get(&c.url).await;
    assert_eq!(shown["name"], "Remote work");
    assert_eq!(
        (&shown["sender"], &shown["address"], &shown["lists"]),
        (&Value::Null, &Value::Null, &json!([]))
    );
    let copy = c.copy.rsplit('/').next().unwrap();
    let url = format!("/api/v1/engagements/{}/campaigns", w.engagement);
    for scenario in [foreign_scenario, json!(nothing), json!(copy), Value::Null] {
        let body = json!({"scenario": scenario});
        let (status, v) = w.operator.post(&url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["scenario"][0].is_string(), "{v}");
    }

    let body = json!({"sender": sender, "address": w.address, "lists": [list, list]});
    let (status, v) = w.operator.patch(&c.url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["sender"]["name"], "Relay");
    assert_eq!(v["sender"]["from_address"], "it@acme-support.com");
    assert_eq!(v["address"]["url"], "https://portal.example.com");
    assert_eq!(v["address"]["agent"], "Agent 1");
    let lists = json!([{"id": list, "name": "Staff", "people": 1}]);
    assert_eq!(v["lists"], lists);
    // A draft can also do without them again.
    let body = json!({"sender": null, "address": null, "lists": []});
    let (_, v) = w.operator.patch(&c.url, body).await;
    assert_eq!((&v["sender"], &v["lists"]), (&Value::Null, &json!([])));
}

#[tokio::test]
async fn what_a_campaign_needs_stays_while_it_runs() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let service = json!({"name": "VPN", "kind": "vpn"});
    let services = format!("/companies/{}/services", w.company);
    let service = w.make(&services, service).await["id"].clone();
    let first = c.pages(&mut w).await[0].clone();
    let change = json!({"service": service});
    let (status, v) = w.write(&first, Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.start(&c).await;
    let sender = text(&w.get(&c.url).await["sender"]["id"]);
    let urls = [
        format!("/api/v1/senders/{sender}"),
        format!(
            "/api/v1/engagements/{}/addresses/{}",
            w.engagement, w.address
        ),
        format!("/api/v1{services}/{}", text(&service)),
    ];
    for url in &urls {
        let (status, v) = w.operator.delete(url).await;
        assert_eq!(status, StatusCode::CONFLICT, "{url}: {v}");
        assert!(text(&v["detail"]).contains("“Remote work”"), "{v}");
    }
    w.set(&c, "ended_at = now()").await;
    for url in &urls[..2] {
        let (status, v) = w.operator.delete(url).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{url}: {v}");
    }
    // What was asked for belongs to the results.
    assert_eq!(w.operator.delete(&urls[2]).await.0, StatusCode::CONFLICT);

    // A draft only has to choose again.
    let c = w.campaign().await;
    let sender = w.sender(w.company).await;
    let (list, _) = w.list(w.company).await;
    let body = json!({"sender": sender, "lists": [list]});
    assert_eq!(w.operator.patch(&c.url, body).await.0, StatusCode::OK);
    for url in [
        format!("/api/v1/senders/{}", text(&sender)),
        format!("/api/v1/lists/{}", text(&list)),
    ] {
        assert_eq!(w.operator.delete(&url).await.0, StatusCode::NO_CONTENT);
    }
    let shown = w.get(&c.url).await;
    assert_eq!(
        (&shown["sender"], &shown["lists"]),
        (&Value::Null, &json!([]))
    );
}

#[tokio::test]
async fn settings_are_checked() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let shown = w.get(&c.url).await;
    assert_eq!(
        shown["schedule"],
        json!({"date": null, "time": "09:00", "days": 1, "hours": null,
               "time_zone": "Europe/Warsaw"})
    );
    assert_eq!(
        (
            &shown["close_links"],
            &shown["picture"],
            &shown["leave_out"]
        ),
        (&json!(true), &json!(true), &json!(false))
    );
    let schedule = json!({"date": "2026-11-03", "time": "10:30", "days": 2,
                          "hours": {"from": "08:00", "to": "16:00"}});
    let body = json!({"name": " Autumn ", "schedule": schedule, "close_links": false,
                      "picture": false, "leave_out": true});
    let (status, v) = w.operator.patch(&c.url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["name"], "Autumn");
    assert_eq!(v["schedule"]["date"], "2026-11-03");
    assert_eq!(v["schedule"]["time"], "10:30");
    assert_eq!(v["schedule"]["hours"], schedule["hours"]);
    assert_eq!(
        (&v["close_links"], &v["picture"], &v["leave_out"]),
        (&json!(false), &json!(false), &json!(true))
    );
    // Only what is named changes.
    let body = json!({"schedule": {"days": 0}});
    let (_, v) = w.operator.patch(&c.url, body).await;
    assert_eq!(v["schedule"]["days"], 0);
    assert_eq!(v["schedule"]["hours"], schedule["hours"]);

    for (body, field) in [
        (json!({"name": ""}), "name"),
        (json!({"close_links": 1}), "close_links"),
        (json!({"schedule": {"days": 61}}), "schedule.days"),
        (json!({"schedule": {"time": "25:00"}}), "schedule.time"),
        (json!({"schedule": {"date": "3 May"}}), "schedule.date"),
        (
            json!({"schedule": {"hours": {"from": "16:00", "to": "08:00"}}}),
            "schedule.hours",
        ),
    ] {
        let (status, v) = w.operator.patch(&c.url, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {v}");
        assert!(v[field][0].is_string(), "{body}: {v}");
    }

    // After the start, the emails that are out decide most of it.
    let (list, _) = w.list(w.company).await;
    let (status, v) = w.operator.patch(&c.url, json!({"lists": [list]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.start(&c).await;
    let sender = w.sender(w.company).await;
    let body = json!({"name": "Autumn 2026", "sender": sender, "close_links": true});
    let (status, v) = w.operator.patch(&c.url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for body in [
        json!({"address": null}),
        json!({"sender": null}),
        json!({"lists": []}),
        json!({"schedule": {"days": 3}}),
        json!({"leave_out": false}),
        json!({"picture": true}),
    ] {
        let (status, v) = w.operator.patch(&c.url, body.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}: {v}");
    }
    // Repeating what is there is no change.
    let shown = w.get(&c.url).await;
    let body = json!({"address": shown["address"]["id"], "lists": [list], "leave_out": true});
    let (status, v) = w.operator.patch(&c.url, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.set(&c, "ended_at = now()").await;
    let (status, _) = w
        .operator
        .patch(&c.url, json!({"close_links": false}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = w.operator.patch(&c.url, json!({"name": "Done"})).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn what_people_got_before_can_be_looked_at() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let first = c.pages(&mut w).await[0].clone();
    let email = format!("{}/email", c.copy);
    for (url, path) in [(&first, "img/desk.png"), (&email, "img/mail.png")] {
        w.upload(url, path, PNG).await;
    }
    let old = "<p>Hello {{first_name}}</p><img src=\"img/desk.png\">";
    let change = json!({"html": old, "fields": [], "rules": []});
    let (status, v) = w.write(&first, Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let old = "<p>Dear {{first_name}}</p><img src=\"img/mail.png\"><a href=\"{{link}}\">Go</a>";
    let change = json!({"html": old, "subject": "For {{department}}"});
    let (status, v) = w.write(&email, Method::PUT, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    w.start(&c).await;

    // Both change, and the pictures go.
    let change = json!({"html": "<p>New</p>", "fields": [], "rules": []});
    let (status, v) = w.write(&first, Method::PATCH, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let change = json!({"html": "<a href=\"{{link}}\">New</a>", "subject": "New"});
    let (status, v) = w.write(&email, Method::PUT, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for url in [&first, &email] {
        let file = text(&w.get(url).await["files"][0]["id"]).to_string();
        let gone = w.operator.delete(&format!("{url}/files/{file}")).await;
        assert_eq!(gone.0, StatusCode::NO_CONTENT);
    }

    let version = format!("{}/versions/1", c.url);
    let stage = first.rsplit('/').next().unwrap();
    let page = w.get(&format!("{version}/stages/{stage}/preview")).await;
    let html = text(&page["html"]);
    assert!(html.contains("Hello Anna"), "{html}");
    assert!(html.contains("data:image/png;base64,"), "{html}");
    let shown = w.get(&format!("{version}/email/preview")).await;
    assert_eq!(shown["subject"], "For Finance");
    let html = text(&shown["html"]);
    assert!(html.contains("Dear Anna"), "{html}");
    assert!(html.contains("data:image/png;base64,"), "{html}");
    assert!(!text(&shown["without_pictures"]).contains("base64"));
    assert!(text(&shown["text"]).contains("Dear Anna"));
    // The second one had the new page and the old email.
    let version = format!("{}/versions/2", c.url);
    let page = w.get(&format!("{version}/stages/{stage}/preview")).await;
    assert!(text(&page["html"]).contains("New"));
    let shown = w.get(&format!("{version}/email/preview")).await;
    assert_eq!(shown["subject"], "For Finance");

    let nobody = Uuid::new_v4();
    for url in [
        format!("{version}/stages/{nobody}/preview"),
        format!("{}/versions/9/email/preview", c.url),
        format!("{}/versions/9/stages/{stage}/preview", c.url),
    ] {
        let (status, v) = w.operator.get(&url).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{url}: {v}");
    }
}

#[tokio::test]
async fn members_see_campaigns_and_operators_change_them() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    w.start(&c).await;
    let first = c.pages(&mut w).await[0].clone();
    let (status, _) = w.write(&first, Method::PATCH, json!({"name": "New"})).await;
    assert_eq!(status, StatusCode::OK);
    let all = format!("/api/v1/engagements/{}/campaigns", w.engagement);
    let scenario = w.library.rsplit('/').next().unwrap();
    let stage = first.rsplit('/').next().unwrap();
    let requests = [
        (Method::GET, all.clone(), None, true),
        (Method::GET, c.url.clone(), None, true),
        (Method::GET, format!("{}/versions", c.url), None, true),
        (Method::GET, format!("{}/versions/1", c.url), None, true),
        (
            Method::GET,
            format!("{}/versions/1/email/preview", c.url),
            None,
            true,
        ),
        (
            Method::GET,
            format!("{}/versions/1/stages/{stage}/preview", c.url),
            None,
            true,
        ),
        (
            Method::POST,
            all,
            Some(json!({"scenario": scenario})),
            false,
        ),
        (
            Method::PATCH,
            c.url.clone(),
            Some(json!({"name": "x"})),
            false,
        ),
        (Method::DELETE, c.url.clone(), None, false),
    ];
    let other = w.app.company("Other").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    for role in ["reviewer", "viewer"] {
        let mut member = w.app.member(w.company, &[role]).await;
        for (method, url, body, reads) in &requests {
            let (status, v, _) = member.call(method.clone(), url, body.clone(), &[]).await;
            let expected = match reads {
                true => StatusCode::OK,
                false => StatusCode::FORBIDDEN,
            };
            assert_eq!(status, expected, "{role} {method} {url}: {v}");
            let (status, _, _) = stranger.call(method.clone(), url, body.clone(), &[]).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {url}");
        }
    }
}

#[tokio::test]
async fn people_of_a_campaign_stay_without_a_list() {
    let mut w = World::new().await;
    let c = w.campaign().await;
    let (list, anna) = w.list(w.company).await;
    let id: Uuid = c.url.rsplit('/').next().unwrap().parse().unwrap();
    let person: Uuid = anna.parse().unwrap();
    sqlx::query(
        "INSERT INTO participations (id, campaign_id, person_id, data) VALUES ($1, $2, $3, '')",
    )
    .bind(Uuid::new_v4())
    .bind(id)
    .bind(person)
    .execute(&w.app.ctx.db.pool)
    .await
    .unwrap();
    let url = format!("/api/v1/lists/{}", text(&list));
    assert_eq!(w.operator.delete(&url).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.people().await, 1);
    // They come back as the same person.
    let url = format!("/companies/{}/lists", w.company);
    let list = w.make(&url, json!({"name": "Staff again"})).await["id"].clone();
    let url = format!("/lists/{}/people", text(&list));
    let again = w.make(&url, json!({"email": "Anna@acme.com"})).await;
    assert_eq!(again["id"], json!(anna));
    let url = format!("/api/v1/lists/{}", text(&list));
    assert_eq!(w.operator.delete(&url).await.0, StatusCode::NO_CONTENT);

    let mut admin = w.app.admin().await;
    let url = format!("/api/v1/engagements/{}", w.engagement);
    let (status, v) = admin
        .delete_with(&url, json!({"name": "Spring test"}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(w.people().await, 0);
}
