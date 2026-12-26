//! Web addresses: where the pages of an engagement are served, and by which agent.

mod common;

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::agents::{self, wanted};
use siphon_core::finished::{self, Pages};
use siphon_db::sqlx;
use siphon_protocol::link::Token;
use siphon_protocol::message::{PROTOCOL, PROTOCOL_ANSWERS, PROTOCOL_BEFORE, PROTOCOL_VISITORS};
use siphon_protocol::rules::Handling;
use siphon_protocol::state::{Blob, Neutral, Person, WantedState};
use std::sync::Arc;
use uuid::Uuid;

struct World {
    app: TestApp,
    company: Uuid,
    /// The addresses of the engagement.
    url: String,
    agent: Uuid,
    operator: Client,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, _) = app.agent("Agent 1").await;
    let operator = app.member(company, &["operator"]).await;
    World {
        app,
        company,
        url: format!("/api/v1/engagements/{engagement}/addresses"),
        agent,
        operator,
    }
}

impl World {
    fn address(&self, host: &str, port: u32) -> Value {
        json!({"agent": self.agent, "host": host, "port": port})
    }

    async fn add(&mut self, body: Value) -> Value {
        let (status, v) = self.operator.post(&self.url, body).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
        // So that the agent hears of it.
        let sql = "INSERT INTO certificates (web_address_id, chain, private_key) \
                   VALUES ($1::uuid, 'PEM', $2)";
        sqlx::query(sql)
            .bind(v["id"].as_str().unwrap())
            .bind(self.app.ctx.cipher.enc_str("KEY").unwrap())
            .execute(&self.app.ctx.db.pool)
            .await
            .unwrap();
        v
    }

    /// The field that a new address is refused for, with the reason.
    async fn refusal(&mut self, body: Value) -> (String, String) {
        let (status, v) = self.operator.post(&self.url, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        let (field, reasons) = v.as_object().unwrap().iter().next().unwrap();
        (field.clone(), reasons[0].as_str().unwrap().to_string())
    }
}

#[tokio::test]
async fn only_operators_change_addresses() {
    let mut w = world().await;
    let made = w.add(w.address("portal.example.com", 8443)).await;
    assert_eq!(made["https"], true, "{made}");
    assert_eq!(made["certificate"]["kind"], "own", "{made}");
    assert_eq!(made["agent"]["name"], "Agent 1", "{made}");
    let one = format!("{}/{}", w.url, made["id"].as_str().unwrap());

    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    let (status, v) = viewer.get(&w.url).await;
    assert_eq!((status, v.as_array().unwrap().len()), (StatusCode::OK, 1));
    let body = w.address("other.example.com", 443);
    for (status, v) in [
        viewer.post(&w.url, body.clone()).await,
        viewer.patch(&one, json!({"port": 1})).await,
        viewer.delete(&one).await,
        viewer.get(&format!("{one}/test")).await,
    ] {
        assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
    }
    let beta = w.app.company("Beta").await;
    let mut stranger = w.app.member(beta, &["operator"]).await;
    for (status, v) in [
        stranger.get(&w.url).await,
        stranger.post(&w.url, body).await,
        stranger.patch(&one, json!({"port": 1})).await,
        stranger.delete(&one).await,
        stranger.get(&format!("{one}/test")).await,
    ] {
        assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
    }

    // An address is only reached through its own engagement.
    let other = w.app.engagement(w.company).await;
    let id = made["id"].as_str().unwrap();
    let wrong = format!("/api/v1/engagements/{other}/addresses/{id}");
    assert_eq!(w.operator.delete(&wrong).await.0, StatusCode::NOT_FOUND);

    let (status, v) = w.operator.patch(&one, json!({"port": 9443})).await;
    assert_eq!((status, &v["port"]), (StatusCode::OK, &json!(9443)));
    assert_eq!(w.operator.delete(&one).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.operator.get(&w.url).await.1, json!([]));
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    let codes: Vec<&str> = log["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        ["address.deleted", "address.updated", "address.created"]
    );
}

#[tokio::test]
async fn hosts_are_stored_in_one_form() {
    let mut w = world().await;
    for (typed, stored) in [
        ("Portal.Example.COM.", "portal.example.com"),
        ("bücher.example", "xn--bcher-kva.example"),
        ("localhost", "localhost"),
    ] {
        let made = w.add(w.address(typed, 443)).await;
        assert_eq!(made["host"], stored);
    }
    for bad in [
        "203.0.113.7",
        "https://a.example",
        "a.example/x",
        "*.example.com",
        "a.example:80",
        "",
    ] {
        let (field, reason) = w.refusal(w.address(bad, 443)).await;
        assert_eq!(field, "host", "{bad}: {reason}");
    }
}

#[tokio::test]
async fn an_agent_serves_each_place_once() {
    let mut w = world().await;
    w.add(w.address("portal.example.com", 443)).await;
    w.add(w.address("mail.example.com", 443)).await;
    for port in [0, 65536] {
        let (field, _) = w.refusal(w.address("a.example", port)).await;
        assert_eq!(field, "port");
    }
    let mut plain = w.address("a.example", 443);
    plain["https"] = json!(false);
    let (field, reason) = w.refusal(plain).await;
    assert_eq!(field, "https", "{reason}");
    let (field, taken) = w.refusal(w.address("PORTAL.example.com", 443)).await;
    assert_eq!(field, "host");

    // For another company the same, without a hint whose it is.
    let beta = w.app.company("Beta").await;
    let engagement = w.app.engagement(beta).await;
    let mut other = w.app.member(beta, &["operator"]).await;
    let url = format!("/api/v1/engagements/{engagement}/addresses");
    let (_, v) = other.post(&url, w.address("portal.example.com", 443)).await;
    assert_eq!(v["host"], json!([taken]));
    assert!(!taken.contains("Acme"), "{taken}");

    // Changing an address does not collide with itself.
    let (_, list) = w.operator.get(&w.url).await;
    let one = format!("{}/{}", w.url, list[0]["id"].as_str().unwrap());
    let (status, v) = w.operator.patch(&one, json!({"https": false})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, v) = w
        .operator
        .patch(&one, json!({"https": false, "port": 8080}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["certificate"]["kind"], "none");
}

#[tokio::test]
async fn only_agents_the_company_may_use() {
    let mut w = world().await;
    let beta = w.app.company("Beta").await;
    let mut admin = w.app.admin().await;
    let (limited, _) = w.app.agent("For Beta").await;
    let limits = json!({"limited": true, "companies": [beta]});
    let (status, v) = admin
        .patch(&format!("/api/v1/agents/{limited}"), limits.clone())
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (removed, _) = w.app.agent("Old").await;
    let (status, _) = admin
        .delete_with(&format!("/api/v1/agents/{removed}"), json!({"name": "Old"}))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, new) = admin.post("/api/v1/agents", json!({"name": "New"})).await;
    let not_set_up = &new["agent"]["id"];
    for agent in [
        json!(limited),
        json!(removed),
        not_set_up.clone(),
        json!(Uuid::new_v4()),
        json!("x"),
        Value::Null,
    ] {
        let mut body = w.address("a.example", 443);
        body["agent"] = agent;
        let (field, _) = w.refusal(body).await;
        assert_eq!(field, "agent");
    }

    // An agent cannot be taken away from a company while it has addresses there.
    w.add(w.address("a.example", 443)).await;
    let url = format!("/api/v1/agents/{}", w.agent);
    let (status, v) = admin.patch(&url, limits).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["companies"][0].as_str().unwrap().contains("Acme"), "{v}");
}

#[tokio::test]
async fn the_test_link_is_for_operators() {
    let mut w = world().await;
    let made = w.add(w.address("portal.example.com", 8443)).await;
    let one = format!("{}/{}/test", w.url, made["id"].as_str().unwrap());
    let (status, v) = w.operator.get(&one).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let link = v["link"].as_str().unwrap();
    let token = link
        .strip_prefix("https://portal.example.com:8443/")
        .and_then(|rest| rest.strip_suffix("/test"))
        .unwrap();
    assert!(Token::parse(token).is_some(), "{link}");
    assert_eq!(v["events"], json!([]));
    assert_eq!(w.operator.get(&one).await.1["link"], v["link"]);
    assert!(!made.to_string().contains(token));

    let sealed: Vec<u8> = sqlx::query_scalar("SELECT test_token FROM web_addresses")
        .fetch_one(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert!(siphon_crypto::is_encrypted(&sealed));
}

/// What the agent gets as soon as its pages are ready, with everything it names.
async fn next(w: &World) -> (WantedState, wanted::Wanted) {
    next_for(w, PROTOCOL).await
}

/// The same for an agent that talks as `protocol` says.
async fn next_for(w: &World, protocol: u16) -> (WantedState, wanted::Wanted) {
    let mut changes = w.app.ctx.agents.changes();
    let (signed, wanted) = loop {
        if let Some(next) = wanted::next(&w.app.ctx, w.agent, protocol).await.unwrap() {
            break next;
        }
        changes.changed().await.unwrap();
    };
    let server = agents::server_key(&w.app.ctx).await.unwrap().public();
    (signed.open(&server, w.agent).unwrap(), wanted)
}

#[tokio::test]
async fn an_address_shows_a_scenario() {
    let mut w = world().await;
    let s = w
        .app
        .example(&mut w.operator, w.company, "Remote work")
        .await;
    let scenario = format!("/api/v1/scenarios/{}", s["id"].as_str().unwrap());
    let to = "https://intranet.example.com/";
    let (_, s) = w
        .operator
        .patch(&scenario, json!({"redirect_url": to}))
        .await;
    let made = w.add(w.address("portal.example.com", 443)).await;
    assert_eq!(made["test_scenario"], Value::Null);
    let one = format!("{}/{}", w.url, made["id"].as_str().unwrap());
    let before = next(&w).await.0;

    let (status, v) = w
        .operator
        .patch(&one, json!({"test_scenario": s["id"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let shown = json!({"id": s["id"], "name": "Remote work"});
    assert_eq!(v["test_scenario"], shown);
    // Changing something else leaves it alone.
    let (_, v) = w.operator.patch(&one, json!({"port": 8443})).await;
    assert_eq!(v["test_scenario"], shown);

    let (state, wanted) = next(&w).await;
    assert!(state.version > before.version);
    let c = &state.campaigns[0];
    assert_eq!((c.serve, c.redirect.as_deref()), (true, Some(to)));
    let slugs: Vec<&str> = c.stages.iter().map(|s| s.slug.as_str()).collect();
    let expected = s["stages"].as_array().unwrap().iter();
    let expected: Vec<&str> = expected.map(|s| s["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, expected);
    let login = &c.stages[1];
    assert_eq!(login.fields[1].handling, Handling::Password);
    assert_eq!(login.rules.len(), 1);
    let content = |blob: &Blob| String::from_utf8(wanted.blobs[&blob.sha256].to_vec()).unwrap();
    // Everything about the company is in it already, and people come later.
    let page = content(&login.page);
    assert!(
        page.contains("Acme") && !page.contains("{{company"),
        "{page}"
    );
    assert!(!page.contains("{{"), "{page}");
    assert!(content(&c.stages[0].page).contains("{{first_name}}"));
    assert!(content(login.again.as_ref().unwrap()).contains("{{ message }}"));
    assert!(c.stages[0].again.is_none(), "it never asks again");
    let people: Vec<Person> = serde_json::from_str(&content(&c.people)).unwrap();
    assert!(people.len() == 1 && people[0].test);
    assert_eq!(people[0].values["full_name"], "Anna Kowalska");

    let test = format!("{one}/test");
    let (_, v) = w.operator.get(&test).await;
    let link = v["link"].as_str().unwrap();
    assert!(link.ends_with(&format!("/{}", slugs[0])), "{link}");

    // Of another company, or none at all.
    let beta = w.app.company("Beta").await;
    let mut other = w.app.member(beta, &["operator"]).await;
    let body = json!({"name": "Theirs"});
    let theirs = format!("/api/v1/companies/{beta}/scenarios");
    let (_, theirs) = other.post(&theirs, body).await;
    for wrong in [
        theirs["id"].clone(),
        json!(Uuid::new_v4()),
        json!("x"),
        json!(1),
    ] {
        let (status, v) = w
            .operator
            .patch(&one, json!({"test_scenario": wrong}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["test_scenario"].is_array(), "{v}");
        let mut body = w.address("new.example.com", 8443);
        body["test_scenario"] = wrong;
        assert_eq!(w.refusal(body).await.0, "test_scenario");
    }

    // Back to the test page, by hand or because the scenario is gone.
    let (_, v) = w.operator.patch(&one, json!({"test_scenario": null})).await;
    assert_eq!(v["test_scenario"], Value::Null);
    assert_eq!(next(&w).await.0.campaigns[0].stages[0].slug, "test");
    w.operator
        .patch(&one, json!({"test_scenario": s["id"]}))
        .await;
    assert_eq!(next(&w).await.0.campaigns[0].stages.len(), 3);
    assert_eq!(w.operator.delete(&scenario).await.0, StatusCode::NO_CONTENT);
    let state = next(&w).await.0;
    assert_eq!(state.campaigns[0].stages[0].slug, "test");
    assert_eq!(state.campaigns[0].redirect, None);
    let (_, v) = w.operator.get(&test).await;
    assert!(v["link"].as_str().unwrap().ends_with("/test"), "{v}");
}

#[tokio::test]
async fn a_scenario_without_pages_shows_the_test_page() {
    let mut w = world().await;
    let scenarios = format!("/api/v1/companies/{}/scenarios", w.company);
    let body = json!({"name": "New"});
    let (_, s) = w.operator.post(&scenarios, body).await;
    let mut body = w.address("portal.example.com", 443);
    body["test_scenario"] = s["id"].clone();
    let made = w.add(body).await;
    assert_eq!(made["test_scenario"]["name"], "New");
    assert_eq!(next(&w).await.0.campaigns[0].stages[0].slug, "test");
    let test = format!("{}/{}/test", w.url, made["id"].as_str().unwrap());
    let (_, v) = w.operator.get(&test).await;
    assert!(v["link"].as_str().unwrap().ends_with("/test"), "{v}");
}

#[tokio::test]
async fn a_scenario_that_cannot_be_shown_says_why() {
    let mut w = world().await;
    let scenarios = format!("/api/v1/companies/{}/scenarios", w.company);
    let body = json!({"name": "Pictures"});
    let (_, s) = w.operator.post(&scenarios, body).await;
    let scenario = format!("/api/v1/scenarios/{}", s["id"].as_str().unwrap());
    let body = json!({"name": "One", "html": "<img src=a.png><p>x</p>"});
    let (_, page) = w.operator.post(&format!("{scenario}/import"), body).await;
    let files = format!("{scenario}/stages/{}/files", page["id"].as_str().unwrap());
    let picture = format!("{files}?path=a.png");
    w.operator.upload(&picture, "file", "a.png", b"PNG").await;
    let key: String = sqlx::query_scalar(
        "SELECT storage_key FROM stored_files f JOIN stage_files s ON s.file_id = f.id",
    )
    .fetch_one(&w.app.ctx.db.pool)
    .await
    .unwrap();
    std::fs::remove_file(w.app.ctx.settings.media_root.join(&key)).unwrap();

    let mut body = w.address("portal.example.com", 443);
    body["test_scenario"] = s["id"].clone();
    w.add(body).await;
    assert_eq!(next(&w).await.0.campaigns[0].stages[0].slug, "test");
    let (_, v) = w.operator.get(&w.url).await;
    let problem = v[0]["problem"].as_str().unwrap_or_default().to_string();
    assert!(
        problem.contains("“Pictures” cannot be shown") && problem.contains("a.png"),
        "{v}"
    );

    // As soon as somebody corrects it.
    let (status, v) = w.operator.upload(&picture, "file", "a.png", b"PNG").await;
    assert_eq!(status, StatusCode::CREATED, "{v}");
    assert_eq!(next(&w).await.0.campaigns[0].stages[0].slug, "one");
    let (_, v) = w.operator.get(&w.url).await;
    assert_eq!(v[0]["problem"], Value::Null, "{v}");
}

#[tokio::test]
async fn an_older_agent_has_no_neutral_page() {
    let mut w = world().await;
    let mut body = w.address("portal.example.com", 443);
    body["neutral"] = json!("redirect");
    body["neutral_url"] = json!("https://www.example.com/");
    w.add(body).await;
    for (protocol, problem) in [
        (
            PROTOCOL_BEFORE,
            json!("Whoever has no link gets “Not found” until this agent is updated."),
        ),
        (PROTOCOL, Value::Null),
    ] {
        sqlx::query("UPDATE agents SET protocol = $1")
            .bind(i32::from(protocol))
            .execute(&w.app.ctx.db.pool)
            .await
            .unwrap();
        let (_, v) = w.operator.get(&w.url).await;
        assert_eq!(v[0]["problem"], problem, "{v}");
    }
}

/// A new scenario with these pages; its id.
async fn scenario(w: &mut World, name: &str, pages: &[&str]) -> Value {
    let scenarios = format!("/api/v1/companies/{}/scenarios", w.company);
    let body = json!({"name": name});
    let (_, s) = w.operator.post(&scenarios, body).await;
    for (n, html) in pages.iter().enumerate() {
        let import = format!("/api/v1/scenarios/{}/import", s["id"].as_str().unwrap());
        let body = json!({"name": format!("Page {n}"), "html": html});
        let (status, v) = w.operator.post(&import, body).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
    }
    s["id"].clone()
}

#[tokio::test]
async fn an_address_has_a_neutral_page() {
    let mut w = world().await;
    let made = w.add(w.address("portal.example.com", 443)).await;
    let shown = |change: Value| {
        let mut shown = json!({"kind": "not_found", "scenario": null, "url": null, "status": null,
                               "own": false});
        for (name, value) in change.as_object().unwrap() {
            shown[name] = value.clone();
        }
        shown
    };
    let usual = shown(json!({}));
    assert_eq!(made["neutral"], usual);
    assert_eq!(next(&w).await.0.sites[0].neutral, None);
    let one = format!("{}/{}", w.url, made["id"].as_str().unwrap());

    let form = "<form><input name=a><button>x</button></form>";
    let page = scenario(&mut w, "Nothing here", &["<h1>{{company.name}}</h1>", form]).await;
    let body = json!({"neutral": "page", "neutral_scenario": page});
    let (status, v) = w.operator.patch(&one, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let named = json!({"id": page, "name": "Nothing here"});
    let the_page = shown(json!({"kind": "page", "scenario": named}));
    assert_eq!(v["neutral"], the_page);
    // Changing something else leaves it alone.
    let (_, v) = w.operator.patch(&one, json!({"port": 8443})).await;
    assert_eq!(v["neutral"], the_page);
    let (state, wanted) = next(&w).await;
    let Some(Neutral::Page { page: blob }) = &state.sites[0].neutral else {
        panic!("{:?}", state.sites)
    };
    let html = String::from_utf8_lossy(&wanted.blobs[&blob.sha256]);
    assert!(html.contains("<h1>Acme</h1>"), "{html}");

    let to = json!({"neutral": "redirect", "neutral_url": " https://www.example.com "});
    let (status, v) = w.operator.patch(&one, to).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let url = "https://www.example.com/";
    assert_eq!(v["neutral"], shown(json!({"kind": "redirect", "url": url})));
    let redirect = Neutral::Redirect { url: url.into() };
    assert_eq!(next(&w).await.0.sites[0].neutral, Some(redirect));

    // Nothing of the engagement stays after a stop, and nothing comes before it is complete.
    let engagement = w.url.strip_suffix("/addresses").unwrap().to_string();
    w.operator
        .post(&format!("{engagement}/stop"), json!({}))
        .await;
    assert_eq!(next(&w).await.0.sites[0].neutral, None);
    let incomplete = "UPDATE engagements SET stopped_at = NULL, ends_on = NULL";
    sqlx::query(incomplete)
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    assert_eq!(next(&w).await.0.sites[0].neutral, None);

    let (_, v) = w
        .operator
        .patch(&one, json!({"neutral": "not_found"}))
        .await;
    assert_eq!(v["neutral"], usual);
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    let changed = &log["results"][0]["data"]["changed"];
    assert_eq!(changed, &json!(["neutral"]), "{log}");
}

/// The first thing that is known to have changed last.
async fn logged(w: &World) -> Value {
    let mut admin = w.app.admin().await;
    let (_, log) = admin.get("/api/v1/utils/auditlog?type=address").await;
    log["results"][0]["data"].clone()
}

#[tokio::test]
async fn not_found_can_be_written_by_hand() {
    let mut w = world().await;
    let made = w.add(w.address("portal.example.com", 443)).await;
    let one = format!("{}/{}", w.url, made["id"].as_str().unwrap());
    let answer = format!("{one}/neutral");
    let html = "<style>h1 { color: teal }</style>\n<h1>Gone, {{ nobody }}</h1>\n";
    let (status, v) = w
        .operator
        .patch(&one, json!({"neutral_content": html}))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["neutral"]["kind"], "not_found");
    assert_eq!(v["neutral"]["own"], true);
    // The list stays small.
    assert!(!v.to_string().contains("teal"), "{v}");
    let kept = json!({"status": null, "headers": [], "content": html});
    let mut viewer = w.app.member(w.company, &["viewer"]).await;
    assert_eq!(viewer.get(&answer).await, (StatusCode::OK, kept.clone()));
    let said = logged(&w).await;
    assert_eq!(said["changed"], json!(["neutral"]));
    assert!(!said.to_string().contains("teal"), "{said}");
    // Agents from before can show it, too.
    for protocol in [PROTOCOL_VISITORS, PROTOCOL] {
        let (state, wanted) = next_for(&w, protocol).await;
        let Some(Neutral::Page { page }) = &state.sites[0].neutral else {
            panic!("{:?}", state.sites)
        };
        assert_eq!(&*wanted.blobs[&page.sha256], html.as_bytes());
    }

    // A change of nothing but its text is a change.
    w.operator.patch(&one, json!({"port": 8443})).await;
    assert_eq!(w.operator.get(&answer).await.1, kept);
    let other = html.replace("teal", "gold");
    w.operator
        .patch(&one, json!({"neutral_content": other}))
        .await;
    assert_eq!(logged(&w).await["changed"], json!(["neutral"]));

    // Without a text it is the usual page again.
    let (_, v) = w
        .operator
        .patch(&one, json!({"neutral_content": " \n"}))
        .await;
    assert_eq!(v["neutral"]["own"], false);
    assert_eq!(next(&w).await.0.sites[0].neutral, None);
}

#[tokio::test]
async fn strangers_can_get_any_answer() {
    let mut w = world().await;
    let headers = json!([
        {"name": "Content-Type", "value": "application/json"},
        {"name": "Set-Cookie", "value": "a=1"},
        {"name": " set-cookie: ", "value": " b=2 "},
        {"name": "X-Empty", "value": ""},
    ]);
    let mut body = w.address("portal.example.com", 443);
    body["neutral"] = json!("answer");
    body["neutral_status"] = json!(503);
    body["neutral_headers"] = headers;
    body["neutral_content"] = json!("{\"error\": \"{{first_name}}\"}");
    let made = w.add(body).await;
    let shown =
        json!({"kind": "answer", "scenario": null, "url": null, "status": 503, "own": true});
    assert_eq!(made["neutral"], shown);
    let one = format!("{}/{}", w.url, made["id"].as_str().unwrap());
    let kept = json!({
        "status": 503,
        "headers": [
            {"name": "Content-Type", "value": "application/json"},
            {"name": "Set-Cookie", "value": "a=1"},
            {"name": "set-cookie", "value": "b=2"},
            {"name": "X-Empty", "value": ""},
        ],
        "content": "{\"error\": \"{{first_name}}\"}",
    });
    let answer = format!("{one}/neutral");
    assert_eq!(w.operator.get(&answer).await.1, kept);
    let (state, wanted) = next(&w).await;
    let Some(Neutral::Answer {
        status,
        headers,
        body,
    }) = &state.sites[0].neutral
    else {
        panic!("{:?}", state.sites)
    };
    assert_eq!((*status, headers.len()), (503, 4));
    assert_eq!(headers[2], ("set-cookie".to_string(), "b=2".to_string()));
    assert_eq!(
        &*wanted.blobs[&body.sha256],
        b"{\"error\": \"{{first_name}}\"}"
    );

    // An older agent could not even read this, and would miss a stop.
    let (state, _) = next_for(&w, PROTOCOL_ANSWERS - 1).await;
    assert_eq!(state.sites[0].neutral, None);
    sqlx::query("UPDATE agents SET protocol = $1")
        .bind(i32::from(PROTOCOL_ANSWERS - 1))
        .execute(&w.app.ctx.db.pool)
        .await
        .unwrap();
    let (_, v) = w.operator.get(&w.url).await;
    let problem = v[0]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("until this agent is updated"), "{v}");

    // One part of it, and nothing in it.
    let change = json!({"neutral_status": 204, "neutral_headers": [], "neutral_content": ""});
    let (status, v) = w.operator.patch(&one, change).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (_, v) = w.operator.patch(&one, json!({"neutral_status": 410})).await;
    assert_eq!(v["neutral"]["status"], 410);
    let kept = json!({"status": 410, "headers": [], "content": ""});
    assert_eq!(w.operator.get(&answer).await.1, kept);
    let beta = w.app.company("Beta").await;
    let mut stranger = w.app.member(beta, &["operator"]).await;
    assert_eq!(stranger.get(&answer).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_answer_that_nobody_can_send_is_refused() {
    let mut w = world().await;
    let header = |name: &str, value: &str| json!([{"name": name, "value": value}]);
    let many: Vec<Value> = (0..51)
        .map(|n| json!({"name": format!("X-{n}"), "value": "x"}))
        .collect();
    let large = "x".repeat(256 * 1024 + 1);
    for (status, headers, content, field, reason) in [
        (json!(null), json!([]), "", "neutral_status", "Enter"),
        (json!(199), json!([]), "", "neutral_status", "200"),
        (json!(600), json!([]), "", "neutral_status", "599"),
        (json!("x"), json!([]), "", "neutral_status", "number"),
        (json!(204), json!([]), "x", "neutral_content", "204"),
        (json!(304), json!([]), "x", "neutral_content", "304"),
        (json!(200), json!("x"), "", "neutral_headers", "list"),
        (json!(200), header("", "x"), "", "neutral_headers", "name"),
        (
            json!(200),
            header("A b", "x"),
            "",
            "neutral_headers",
            "“A b”",
        ),
        (
            json!(200),
            header("X", "a\r\nb"),
            "",
            "neutral_headers",
            "line",
        ),
        (
            json!(200),
            header("X", "zażółć"),
            "",
            "neutral_headers",
            "ASCII",
        ),
        (
            json!(200),
            header("Content-Length", "1"),
            "",
            "neutral_headers",
            "agent",
        ),
        (
            json!(200),
            header("Transfer-Encoding", "x"),
            "",
            "neutral_headers",
            "agent",
        ),
        (
            json!(200),
            header("date", "x"),
            "",
            "neutral_headers",
            "agent",
        ),
        (json!(200), json!(many), "", "neutral_headers", "50"),
        (json!(200), json!([]), &large, "neutral_content", "256 KB"),
        (json!(200), json!([]), "a\0b", "neutral_content", "text"),
        (
            json!(200),
            json!([]),
            "<form>\n<input name=\"pin\"></form>",
            "neutral_content",
            "line 2",
        ),
    ] {
        let mut body = w.address("portal.example.com", 443);
        body["neutral"] = json!("answer");
        body["neutral_status"] = status;
        body["neutral_headers"] = headers;
        body["neutral_content"] = json!(content);
        let (at, why) = w.refusal(body).await;
        assert!(at == field && why.contains(reason), "{field}: {at}, {why}");
    }
    let mut body = w.address("portal.example.com", 443);
    body["neutral_content"] = json!("<form><input name=pin></form>");
    let (at, why) = w.refusal(body).await;
    assert!(at == "neutral_content" && why.contains("type"), "{why}");
}

#[tokio::test]
async fn a_neutral_page_that_does_not_fit_is_refused() {
    let mut w = world().await;
    let empty = scenario(&mut w, "Empty", &[]).await;
    let form = "<form><input name=a><button>x</button></form>";
    let asks = scenario(&mut w, "Login", &[form]).await;
    let beta = w.app.company("Beta").await;
    let mut other = w.app.member(beta, &["operator"]).await;
    let theirs = w.app.example(&mut other, beta, "Theirs").await["id"].clone();
    for (kind, scenario, url, field, reason) in [
        (json!("other"), json!(null), "", "neutral", "Use "),
        (json!(1), json!(null), "", "neutral", "text"),
        (json!("page"), json!(null), "", "neutral_scenario", "Choose"),
        (json!("page"), empty, "", "neutral_scenario", "no page"),
        (
            json!("page"),
            asks,
            "",
            "neutral_scenario",
            "without fields",
        ),
        (json!("page"), theirs, "", "neutral_scenario", "no such"),
        (json!("page"), json!("x"), "", "neutral_scenario", "no such"),
        (json!("redirect"), json!(null), "", "neutral_url", "Enter"),
        (json!("redirect"), json!(null), "x", "neutral_url", "Enter"),
        (
            json!("redirect"),
            json!(null),
            "javascript:alert(1)",
            "neutral_url",
            "Enter",
        ),
        (
            json!("redirect"),
            json!(null),
            "https://PORTAL.example.com/x",
            "neutral_url",
            "itself",
        ),
    ] {
        let mut body = w.address("portal.example.com", 443);
        body["neutral"] = kind;
        body["neutral_scenario"] = scenario;
        body["neutral_url"] = json!(url);
        let (at, why) = w.refusal(body.clone()).await;
        assert!(at == field && why.contains(reason), "{body}: {at}, {why}");
    }
}

#[tokio::test]
async fn a_neutral_page_that_changes_later_is_not_shown() {
    let mut w = world().await;
    let page = scenario(&mut w, "Nothing here", &["<h1>Nothing</h1>"]).await;
    let mut body = w.address("portal.example.com", 443);
    body["neutral"] = json!("page");
    body["neutral_scenario"] = page.clone();
    w.add(body).await;
    assert!(next(&w).await.0.sites[0].neutral.is_some());

    let one = format!("/api/v1/scenarios/{}", page.as_str().unwrap());
    let (_, s) = w.operator.get(&one).await;
    let stage = format!("{one}/stages/{}", s["stages"][0]["id"].as_str().unwrap());
    let form = "<form><input name=a><button>x</button></form>";
    let fields = json!([{"name": "a", "label": "A", "handling": "keep"}]);
    let body = json!({"version": 1, "html": form, "fields": fields});
    let (status, v) = w.operator.patch(&stage, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(next(&w).await.0.sites[0].neutral, None);
    let problem = async |w: &mut World| {
        let (_, v) = w.operator.get(&w.url).await;
        v[0]["problem"].as_str().unwrap_or_default().to_string()
    };
    let said = problem(&mut w).await;
    assert!(said.contains("“Nothing here” has fields"), "{said}");
    assert_eq!(w.operator.delete(&one).await.0, StatusCode::NO_CONTENT);
    assert_eq!(next(&w).await.0.sites[0].neutral, None);
    let said = problem(&mut w).await;
    assert!(
        said.contains("page for everybody without a link is gone"),
        "{said}"
    );
}

#[tokio::test]
async fn finished_pages_are_kept_while_they_are_used() {
    let mut w = world().await;
    let s = w
        .app
        .example(&mut w.operator, w.company, "Remote work")
        .await;
    let mut body = w.address("portal.example.com", 443);
    body["test_scenario"] = s["id"].clone();
    w.add(body).await;
    let pages = |(state, wanted): &(WantedState, wanted::Wanted)| -> Vec<Arc<[u8]>> {
        let stages = state.campaigns[0].stages.iter();
        stages
            .map(|s| wanted.blobs[&s.page.sha256].clone())
            .collect()
    };
    let same = |a: &[Arc<[u8]>], b: &[Arc<[u8]>]| -> Vec<bool> {
        a.iter().zip(b).map(|(a, b)| Arc::ptr_eq(a, b)).collect()
    };
    let first = pages(&next(&w).await);
    assert_eq!(same(&first, &pages(&next(&w).await)), [true, true, true]);

    // Only what changed is made again.
    let stage = &s["stages"][0];
    let page = format!(
        "/api/v1/scenarios/{}/stages/{}",
        s["id"].as_str().unwrap(),
        stage["id"].as_str().unwrap()
    );
    let html = "<img src=a.png><form><input name=a><button>x</button></form>";
    let fields = json!([{"name": "a", "label": "A", "handling": "keep"}]);
    let body = json!({"version": 1, "html": html, "fields": fields});
    let (status, v) = w.operator.patch(&page, body).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let second = pages(&next(&w).await);
    assert_eq!(same(&first, &second), [false, true, true]);
    // A file belongs to its page.
    let file = format!("{page}/files?path=a.png");
    let (status, _) = w.operator.upload(&file, "file", "a.png", b"PNG").await;
    assert_eq!(status, StatusCode::CREATED);
    let third = pages(&next(&w).await);
    assert_eq!(same(&second, &third), [false, true, true]);
    assert!(String::from_utf8_lossy(&third[0]).contains("data:image/png;base64,"));
    // The company is on every page.
    let company = format!("/api/v1/companies/{}", w.company);
    let mut admin = w.app.admin().await;
    let (status, v) = admin.patch(&company, json!({"name": "Acme & Sons"})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let fourth = pages(&next(&w).await);
    assert!(String::from_utf8_lossy(&fourth[1]).contains("Acme &amp; Sons"));
}

#[tokio::test]
async fn equal_pages_are_kept_once() {
    let mut w = world().await;
    let scenarios = format!("/api/v1/companies/{}/scenarios", w.company);
    let body = json!({"name": "Twins"});
    let (_, s) = w.operator.post(&scenarios, body).await;
    let import = format!("/api/v1/scenarios/{}/import", s["id"].as_str().unwrap());
    for name in ["One", "Two"] {
        let body = json!({"name": name, "html": "<form><button>x</button></form>"});
        let (status, v) = w.operator.post(&import, body).await;
        assert_eq!(status, StatusCode::CREATED, "{v}");
    }
    let mut body = w.address("portal.example.com", 443);
    body["test_scenario"] = s["id"].clone();
    w.add(body).await;
    let _held = next(&w).await;
    let id = s["id"].as_str().unwrap().parse().unwrap();
    let Ok(Pages::Ready(Some(again))) = finished::pages(&w.app.ctx, id).await else {
        panic!("they are there")
    };
    let [one, two] = &again.stages[..] else {
        panic!("two pages")
    };
    assert!(Arc::ptr_eq(&one.page.1, &two.page.1));
}
