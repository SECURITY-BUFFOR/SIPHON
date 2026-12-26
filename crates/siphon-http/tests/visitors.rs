//! Who may open the pages of an engagement.

mod common;

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::agents::{self, wanted};
use siphon_db::sqlx;
use siphon_protocol::message::{PROTOCOL, PROTOCOL_VISITORS};
use siphon_protocol::state::WantedState;
use siphon_protocol::visitors::Ranges;
use uuid::Uuid;

struct World {
    app: TestApp,
    company: Uuid,
    /// Of the engagement.
    url: String,
    agent: Uuid,
    operator: Client,
}

/// A running engagement with one address on one agent.
async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, _) = app.agent("Agent 1").await;
    app.address(engagement, agent, "portal.example.com", 443)
        .await;
    let operator = app.member(company, &["operator"]).await;
    World {
        app,
        company,
        url: format!("/api/v1/engagements/{engagement}"),
        agent,
        operator,
    }
}

impl World {
    async fn only(&mut self, rule: Value) -> Value {
        let url = format!("{}/visitors", self.url);
        let (status, v) = self.operator.put(&url, rule).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["visitors"].clone()
    }

    async fn next(&self, protocol: u16) -> (WantedState, wanted::Wanted) {
        let next = wanted::next(&self.app.ctx, self.agent, protocol).await;
        let (signed, wanted) = next.unwrap().unwrap();
        let server = agents::server_key(&self.app.ctx).await.unwrap().public();
        (signed.open(&server, self.agent).unwrap(), wanted)
    }

    /// The list that the agent gets.
    async fn ranges(&self) -> Option<Ranges> {
        let (state, wanted) = self.next(PROTOCOL).await;
        let list = state.campaigns[0].visitors?;
        Some(Ranges::from_bytes(&wanted.blobs[&list.sha256]).unwrap())
    }
}

#[tokio::test]
async fn an_engagement_can_name_networks() {
    let mut w = world().await;
    let (_, e) = w.operator.get(&w.url).await;
    assert_eq!(e["visitors"], json!({"networks": [], "countries": []}));
    assert_eq!(w.ranges().await, None);

    let typed = json!({"networks": ["10.1.2.3/8", " 2001:DB8::/32", "10.0.0.0/8", "192.0.2.7"]});
    let stored = json!(["10.0.0.0/8", "2001:db8::/32", "192.0.2.7"]);
    assert_eq!(w.only(typed).await["networks"], stored);
    let (_, e) = w.operator.get(&w.url).await;
    assert_eq!(e["visitors"]["networks"], stored);
    let ranges = w.ranges().await.unwrap();
    for (ip, inside) in [
        ("10.9.9.9", true),
        ("192.0.2.7", true),
        ("192.0.2.8", false),
    ] {
        assert_eq!(ranges.contains(ip.parse().unwrap()), inside, "{ip}");
    }
    // The scope and its signature have nothing to do with it.
    assert_eq!(e["state"], "running");
    let (state, _) = w.next(PROTOCOL).await;
    assert!(state.campaigns[0].serve);

    // The same rule in other words is the same for the agent.
    let same = json!({"networks": ["192.0.2.7", "2001:db8::/32", "10.128.0.0/9", "10.0.0.0/9"]});
    w.only(same).await;
    assert_eq!(w.next(PROTOCOL).await.0, state);

    let mut admin = w.app.admin().await;
    let log = "/api/v1/utils/auditlog?type=engagement.visitors.changed";
    let (_, log) = admin.get(log).await;
    let entry = &log["results"][1]["data"];
    assert_eq!(entry["old"]["networks"], json!([]), "{log}");
    assert_eq!(entry["new"]["networks"], stored, "{log}");
    assert_eq!(entry["company"], "Acme");

    w.only(json!({"networks": []})).await;
    assert_eq!(w.ranges().await, None);
}

#[tokio::test]
async fn a_network_that_cannot_be_read_is_named() {
    let mut w = world().await;
    let url = format!("{}/visitors", w.url);
    for (networks, says) in [
        (json!(["192.0.2.0/24", "acme.com"]), "acme.com: "),
        (json!(["0.0.0.0/0"]), "Leave the list empty"),
        (json!("192.0.2.1"), "a list"),
        (json!([1]), "a list"),
        (json!(vec!["192.0.2.1"; 501]), "at most 500"),
    ] {
        let (status, v) = w.operator.put(&url, json!({"networks": networks})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        let said = v["networks"][0].as_str().unwrap();
        assert!(said.contains(says), "{said}");
    }
    assert_eq!(w.ranges().await, None);
}

#[tokio::test]
async fn only_operators_change_who_may_open_the_pages() {
    let mut w = world().await;
    let mut viewer = w.app.member(w.company, &["viewer", "reviewer"]).await;
    let other = w.app.company("Beta").await;
    let mut stranger = w.app.member(other, &["operator"]).await;
    let rule = json!({"networks": ["192.0.2.0/24"]});
    let (url, check) = (
        format!("{}/visitors", w.url),
        format!("{}/visitors/check?address=192.0.2.1", w.url),
    );
    let answer = viewer.put(&url, rule.clone()).await;
    assert_eq!(answer.0, StatusCode::FORBIDDEN);
    assert_eq!(viewer.get(&check).await.0, StatusCode::OK);
    let answer = stranger.put(&url, rule.clone()).await;
    assert_eq!(answer.0, StatusCode::NOT_FOUND);
    assert_eq!(stranger.get(&check).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.ranges().await, None);
    // Also after a stop: it is no way to go on.
    w.operator.post(&format!("{}/stop", w.url), json!({})).await;
    w.only(rule).await;
    let (_, e) = w.operator.get(&w.url).await;
    assert_eq!(e["state"], "stopped");
    assert!(!w.next(PROTOCOL).await.0.campaigns[0].serve);
}

#[tokio::test]
async fn an_address_can_be_tried_out() {
    let mut w = world().await;
    let url = format!("{}/visitors/check", w.url);
    let answer = async |c: &mut Client, address: &str| {
        let (status, v) = c.get(&format!("{url}?address={address}")).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        v["allowed"].as_bool().unwrap()
    };
    assert!(answer(&mut w.operator, "198.51.100.1").await);
    w.only(json!({"networks": ["192.0.2.0/24", "2001:db8::/32"]}))
        .await;
    for (address, allowed) in [
        ("192.0.2.9", true),
        ("%20192.0.2.9%20", true),
        ("::ffff:192.0.2.9", true),
        ("2001:db8::7", true),
        ("198.51.100.1", false),
        ("2001:db9::7", false),
    ] {
        assert_eq!(answer(&mut w.operator, address).await, allowed, "{address}");
    }
    for wrong in [
        "?address=acme.com",
        "?address=192.0.2.0/24",
        "?address=",
        "",
    ] {
        let (status, v) = w.operator.get(&format!("{url}{wrong}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
        assert!(v["address"][0].as_str().unwrap().contains("such as"), "{v}");
    }
}

#[tokio::test]
async fn an_older_agent_does_not_serve_what_it_cannot_check() {
    let mut w = world().await;
    let before = PROTOCOL_VISITORS - 1;
    let set = "UPDATE agents SET protocol = $1";
    let pool = w.app.ctx.db.pool.clone();
    sqlx::query(set)
        .bind(i32::from(before))
        .execute(&pool)
        .await
        .unwrap();
    assert!(w.next(before).await.0.campaigns[0].serve);
    w.only(json!({"networks": ["192.0.2.0/24"]})).await;
    let (state, _) = w.next(before).await;
    assert!(!state.campaigns[0].serve);
    let addresses = format!("{}/addresses", w.url);
    let (_, v) = w.operator.get(&addresses).await;
    let problem = v[0]["problem"].as_str().unwrap_or_default();
    assert!(problem.contains("who can open the pages"), "{v}");
    assert!(problem.contains("Update it"), "{v}");

    sqlx::query(set)
        .bind(i32::from(PROTOCOL))
        .execute(&pool)
        .await
        .unwrap();
    assert!(w.next(PROTOCOL).await.0.campaigns[0].serve);
    let (_, v) = w.operator.get(&addresses).await;
    assert_eq!(v[0]["problem"], Value::Null);
}
