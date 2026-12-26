//! Countries: where addresses belong to, and engagements that are only for some of them.

mod common;

use std::io::Write;
use std::sync::Arc;

use common::*;
use http::StatusCode;
use serde_json::{Value, json};
use siphon_core::agents::{self, wanted};
use siphon_core::countries::Data;
use siphon_core::{AppContext, backup};
use siphon_db::sqlx;
use siphon_protocol::message::PROTOCOL;
use siphon_protocol::state::WantedState;
use siphon_protocol::visitors::Ranges;
use uuid::Uuid;

const URL: &str = "/api/v1/utils/countries";

/// Data that no real file has.
fn small() -> Vec<u8> {
    mmdb::countries(
        "Test-Country",
        &[
            ("192.0.2.0/25", Some("PL")),
            ("192.0.2.128/26", Some("DE")),
            ("198.51.100.0/24", Some("PL")),
            ("2001:db8::/33", Some("PL")),
            ("203.0.113.0/24", None),
        ],
    )
}

fn packed(data: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    out.write_all(data).unwrap();
    out.finish().unwrap()
}

struct World {
    app: TestApp,
    company: Uuid,
    /// Of the engagement.
    url: String,
    agent: Uuid,
    operator: Client,
    admin: Client,
}

/// A running engagement with one address on one agent.
async fn world() -> World {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, _) = app.agent("Agent 1").await;
    app.address(engagement, agent, "portal.example.com", 443)
        .await;
    World {
        operator: app.member(company, &["operator"]).await,
        admin: app.admin().await,
        app,
        company,
        url: format!("/api/v1/engagements/{engagement}"),
        agent,
    }
}

/// What the agent gets as soon as nothing has to be waited for any more.
async fn next(app: &TestApp, agent: Uuid) -> (WantedState, wanted::Wanted) {
    let mut changes = app.ctx.agents.changes();
    let (signed, wanted) = loop {
        if let Some(next) = wanted::next(&app.ctx, agent, PROTOCOL).await.unwrap() {
            break next;
        }
        changes.changed().await.unwrap();
    };
    let server = agents::server_key(&app.ctx).await.unwrap().public();
    (signed.open(&server, agent).unwrap(), wanted)
}

impl World {
    async fn upload(&mut self, data: &[u8]) -> (StatusCode, Value) {
        self.admin.put_file(URL, "countries.mmdb", data).await
    }

    async fn only(&mut self, rule: Value) -> (StatusCode, Value) {
        let url = format!("{}/visitors", self.url);
        self.operator.put(&url, rule).await
    }

    /// Which of these addresses get in, as the agent decides.
    async fn let_in<'a>(&self, addresses: &[&'a str]) -> Vec<&'a str> {
        let (state, wanted) = next(&self.app, self.agent).await;
        let campaign = &state.campaigns[0];
        assert!(campaign.serve);
        let list = campaign.visitors.unwrap();
        let ranges = Ranges::from_bytes(&wanted.blobs[&list.sha256]).unwrap();
        let inside = addresses
            .iter()
            .filter(|a| ranges.contains(a.parse().unwrap()));
        inside.copied().collect()
    }

    /// Nothing that was read is known any more.
    async fn restart(&mut self) {
        self.app.ctx.countries = Arc::default();
        self.operator = self.app.member(self.company, &["operator"]).await;
        self.admin = self.app.admin().await;
    }

    async fn problem(&mut self) -> Value {
        let addresses = format!("{}/addresses", self.url);
        self.operator.get(&addresses).await.1[0]["problem"].clone()
    }
}

const ADDRESSES: [&str; 7] = [
    "192.0.2.1",
    "192.0.2.129",
    "198.51.100.255",
    "2001:db8::1",
    "2001:db8:8000::1",
    "203.0.113.1",
    "192.0.2.200",
];

#[test]
fn the_built_in_data_knows_the_world() {
    let data = Data::built_in();
    assert!(data.codes().count() >= 200);
    for (address, country) in [
        ("8.8.8.8", Some("US")),
        ("193.0.6.139", Some("NL")),
        ("194.204.159.1", Some("PL")),
        ("::ffff:194.204.159.1", Some("PL")),
        ("2001:67c:2e8:22::c100:68b", Some("NL")),
        ("10.0.0.1", None),
        ("192.168.1.1", None),
        ("127.0.0.1", None),
        ("::1", None),
    ] {
        let found = data.country_of(address.parse().unwrap());
        assert_eq!(found, country, "{address}");
    }
    for code in data.codes() {
        let letters = code.bytes().all(|b| b.is_ascii_uppercase());
        assert!(code.len() == 2 && letters && code != "ZZ", "{code}");
    }
}

#[test]
fn a_file_gives_exactly_its_ranges() {
    for file in [small(), packed(&small())] {
        let data = Data::read(&file).unwrap();
        assert_eq!(data.codes().collect::<Vec<_>>(), ["DE", "PL"]);
        assert_eq!(data.kind, "Test-Country");
        assert_eq!(data.built.to_rfc3339(), "2026-12-01T00:00:00+00:00");
        let expected = ["192.0.2.0/25", "198.51.100.0/24", "2001:db8::/33"];
        let expected = Ranges::new(expected.map(|n| n.parse().unwrap()));
        assert_eq!(data.ranges(&["PL".into()]), expected);
        assert_eq!(data.ranges(&["FR".into()]), Ranges::default());
        assert_eq!(data.country_of("203.0.113.1".parse().unwrap()), None);
    }
}

#[test]
fn files_that_are_no_country_data_are_refused() {
    let good = small();
    let cut = packed(&good);
    // Every branch leads back to the first node.
    let mut circle = mmdb::countries("Test", &[("128.0.0.0/1", Some("PL"))]);
    for byte in &mut circle[..6] {
        *byte = 0;
    }
    for (what, file) in [
        ("empty", vec![]),
        ("text", b"country,network\nPL,192.0.2.0/24\n".to_vec()),
        ("cut", good[..good.len() / 2].to_vec()),
        ("cut and packed", cut[..cut.len() / 2].to_vec()),
        (
            "without countries",
            mmdb::countries("Test-ASN", &[("192.0.2.0/24", None)]),
        ),
        (
            "no code",
            mmdb::countries("Test", &[("192.0.2.0/24", Some("Poland"))]),
        ),
        ("a circle", circle),
        ("too large", packed(&vec![0; 129 * 1024 * 1024])),
    ] {
        assert!(Data::read(&file).is_err(), "{what}");
    }
}

#[tokio::test]
async fn an_engagement_can_name_countries() {
    let mut w = world().await;
    assert_eq!(w.upload(&small()).await.0, StatusCode::OK);
    let (status, e) = w.only(json!({"countries": ["PL", "pl", "PL"]})).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    let rule = json!({"networks": [], "countries": ["PL"]});
    assert_eq!(e["visitors"], rule);
    let poland = ["192.0.2.1", "198.51.100.255", "2001:db8::1"];
    assert_eq!(w.let_in(&ADDRESSES).await, poland);

    // One match is enough.
    let (_, e) = w.only(json!({"networks": ["203.0.113.0/24"]})).await;
    assert_eq!(e["visitors"]["countries"], json!(["PL"]));
    let both = ["192.0.2.1", "198.51.100.255", "2001:db8::1", "203.0.113.1"];
    assert_eq!(w.let_in(&ADDRESSES).await, both);
    let check = format!("{}/visitors/check?address=", w.url);
    for (address, allowed, country) in [
        ("192.0.2.1", true, json!("PL")),
        ("192.0.2.129", false, json!("DE")),
        ("203.0.113.1", true, Value::Null),
        ("203.0.114.1", false, Value::Null),
    ] {
        let (_, v) = w.operator.get(&format!("{check}{address}")).await;
        assert_eq!(v, json!({"allowed": allowed, "country": country}));
    }

    let (status, v) = w.only(json!({"countries": ["PL", "FR"]})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["countries"][0].as_str().unwrap().contains("FR"), "{v}");
    assert_eq!(w.problem().await, Value::Null);
}

#[tokio::test]
async fn administrators_replace_the_data() {
    let mut w = world().await;
    let (_, built_in) = w.operator.get(URL).await;
    assert_eq!(built_in["type"], "DBIP-Country-Lite");
    assert_eq!(built_in["uploaded"], Value::Null);
    assert!(built_in["codes"].as_array().unwrap().len() >= 200);
    assert_eq!(built_in["problem"], Value::Null);
    w.only(json!({"countries": ["PL"]})).await;
    assert_eq!(
        w.let_in(&["194.204.159.1", "192.0.2.1"]).await,
        ["194.204.159.1"]
    );

    // Only administrators, and only good files.
    for c in [
        &mut w.operator,
        &mut w.app.member(w.company, &["viewer"]).await,
    ] {
        assert_eq!(
            c.put_file(URL, "x", &small()).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(c.delete(URL).await.0, StatusCode::FORBIDDEN);
    }
    let (status, v) = w.upload(&small()[..300]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["file"][0].as_str().unwrap().contains("MMDB"), "{v}");
    assert_eq!(w.operator.get(URL).await.1, built_in);
    assert_eq!(w.app.stored_file_count().await, 1, "the signed file");

    let (status, now) = w.upload(&packed(&small())).await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert_eq!(now["codes"], json!(["DE", "PL"]));
    assert_eq!(now["type"], "Test-Country");
    assert_eq!(now["built"], "2026-12-01T00:00:00Z");
    assert!(now["uploaded"].is_string());
    assert_eq!(
        w.let_in(&["194.204.159.1", "192.0.2.1"]).await,
        ["192.0.2.1"]
    );
    // The one before is not kept.
    let newer = mmdb::countries("Newer", &[("192.0.2.128/25", Some("PL"))]);
    w.upload(&newer).await;
    assert_eq!(w.app.stored_file_count().await, 2);
    assert_eq!(w.app.files_on_disk(), 2);
    assert_eq!(
        w.let_in(&["192.0.2.1", "192.0.2.129"]).await,
        ["192.0.2.129"]
    );

    let (status, now) = w.admin.delete(URL).await;
    assert_eq!((status, &now), (StatusCode::OK, &built_in));
    assert_eq!(w.app.files_on_disk(), 1);
    assert_eq!(
        w.let_in(&["194.204.159.1", "192.0.2.1"]).await,
        ["194.204.159.1"]
    );
    let (_, log) = w.admin.get("/api/v1/utils/auditlog?type=countries").await;
    let entries = log["results"].as_array().unwrap();
    let kinds: Vec<&Value> = entries.iter().map(|e| &e["type"]).collect();
    assert_eq!(
        kinds,
        [
            "countries.reset",
            "countries.uploaded",
            "countries.uploaded"
        ]
    );
}

#[tokio::test]
async fn uploaded_data_is_in_the_backup() {
    let mut w = world().await;
    w.upload(&small()).await;
    w.only(json!({"countries": ["DE"]})).await;
    let file = backup::create_in_dir(&w.app.ctx, "test").await.unwrap();
    let new = TestApp::with_keys_of(&w.app).await;
    // It has looked into its own data before.
    let mut admin = new.admin().await;
    assert_eq!(admin.get(URL).await.1["type"], "DBIP-Country-Lite");
    backup::restore(&new.ctx, &file, TEST_BACKUP_KEY)
        .await
        .unwrap();
    let mut operator = new.member(w.company, &["operator"]).await;
    assert_eq!(operator.get(URL).await.1["type"], "Test-Country");
    w.app = new;
    assert_eq!(w.let_in(&ADDRESSES).await, ["192.0.2.129"]);
}

#[tokio::test]
async fn without_readable_data_nobody_gets_in_by_country() {
    let mut w = world().await;
    w.upload(&small()).await;
    w.only(json!({"countries": ["PL"], "networks": ["203.0.113.0/24"]}))
        .await;
    let key: String = sqlx::query_scalar(
        "SELECT storage_key FROM stored_files f JOIN country_data c ON c.file_id = f.id",
    )
    .fetch_one(&w.app.ctx.db.pool)
    .await
    .unwrap();
    std::fs::remove_file(w.app.ctx.settings.media_root.join(&key)).unwrap();
    w.restart().await;
    assert_eq!(w.let_in(&ADDRESSES).await, ["203.0.113.1"]);
    let problem = w.problem().await;
    let problem = problem.as_str().unwrap();
    assert!(problem.contains("country data cannot be read"), "{problem}");
    let (_, now) = w.operator.get(URL).await;
    assert!(now["problem"].is_string(), "{now}");
    assert_eq!(now["codes"], json!([]));
    // The rule stays as it is, also when something else in it is changed.
    let (status, v) = w.only(json!({"networks": [], "countries": ["PL"]})).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(w.let_in(&ADDRESSES).await.is_empty());

    assert_eq!(w.admin.delete(URL).await.0, StatusCode::OK);
    assert_eq!(w.let_in(&["194.204.159.1"]).await, ["194.204.159.1"]);
    assert_eq!(w.problem().await, Value::Null);
}

#[tokio::test]
async fn a_stop_does_not_wait_for_country_data() {
    let mut w = world().await;
    w.upload(&small()).await;
    w.only(json!({"countries": ["PL"]})).await;
    let other = w.app.engagement(w.company).await;
    w.app
        .address(other, w.agent, "other.example.com", 8443)
        .await;
    next(&w.app, w.agent).await;
    let stop = format!("/api/v1/engagements/{other}/stop");
    w.operator.post(&stop, json!({})).await;
    // As after a restart: the first look finds nothing.
    let fresh = || {
        let ctx = w.app.ctx.clone();
        AppContext {
            countries: Arc::default(),
            ..ctx
        }
    };
    let ctx = fresh();
    let (signed, _) = wanted::next(&ctx, w.agent, PROTOCOL)
        .await
        .unwrap()
        .unwrap();
    let server = agents::server_key(&ctx).await.unwrap().public();
    let state = signed.open(&server, w.agent).unwrap();
    assert!(state.campaigns.iter().all(|c| !c.serve), "{state:?}");
    // With nothing to stop, it is worth to wait.
    sqlx::query("DELETE FROM agent_serves")
        .execute(&ctx.db.pool)
        .await
        .unwrap();
    let ctx = fresh();
    let next = wanted::next(&ctx, w.agent, PROTOCOL).await.unwrap();
    assert!(next.is_none());
}

#[tokio::test]
async fn a_new_rule_does_not_wait_for_country_data() {
    let mut w = world().await;
    next(&w.app, w.agent).await;
    w.only(json!({"countries": ["PL"]})).await;
    // As after a restart: the first look finds nothing.
    let restarted = || AppContext {
        countries: Arc::default(),
        ..w.app.ctx.clone()
    };
    let ctx = restarted();
    let (signed, _) = wanted::next(&ctx, w.agent, PROTOCOL)
        .await
        .unwrap()
        .expect("the agent lets everybody in until it hears of the rule");
    let server = agents::server_key(&ctx).await.unwrap().public();
    let state = signed.open(&server, w.agent).unwrap();
    assert!(!state.campaigns[0].serve);
    // Once it has the rule, it goes on while the server reads the data again.
    let (state, _) = next(&w.app, w.agent).await;
    assert!(state.campaigns[0].serve);
    let ctx = restarted();
    let next = wanted::next(&ctx, w.agent, PROTOCOL).await.unwrap();
    assert!(next.is_none());
}

#[tokio::test]
async fn countries_that_new_data_does_not_know_are_named() {
    let mut w = world().await;
    w.only(json!({"countries": ["PL", "NL", "FR"]})).await;
    assert_eq!(w.problem().await, Value::Null);
    let (status, v) = w.upload(&small()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(w.let_in(&ADDRESSES[..1]).await, ["192.0.2.1"]);
    let problem = w.problem().await;
    let problem = problem.as_str().unwrap();
    assert!(problem.contains("does not know NL, FR"), "{problem}");
    w.admin.delete(URL).await;
    w.let_in(&[]).await;
    assert_eq!(w.problem().await, Value::Null);
}

/// A few bytes can stand for more networks than fit into the memory.
#[test]
fn a_file_with_too_many_networks_is_refused() {
    assert!(Data::read(&mmdb::doubling(20, "PL")).is_ok());
    assert!(Data::read(&mmdb::doubling(23, "PL")).is_err());
}
