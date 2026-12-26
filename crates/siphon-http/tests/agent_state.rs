//! What the server tells an agent to do.

mod common;

use chrono::{DateTime, Days, Utc};
use common::*;
use serde_json::json;
use siphon_core::agents::{self, wanted};
use siphon_db::sqlx;
use siphon_protocol::message::PROTOCOL;
use siphon_protocol::state::{Person, Tls, WantedState};
use uuid::Uuid;

/// An engagement with one address on one agent.
async fn world() -> (TestApp, Uuid, Uuid) {
    let app = TestApp::new().await;
    let company = app.company("Acme").await;
    let engagement = app.engagement(company).await;
    let (agent, _) = app.agent("Agent 1").await;
    app.address(engagement, agent, "portal.example.com", 8443)
        .await;
    (app, engagement, agent)
}

/// The state the agent would get now, opened as the agent does it.
async fn next(app: &TestApp, agent: Uuid) -> WantedState {
    let (signed, _) = wanted::next(&app.ctx, agent, PROTOCOL)
        .await
        .unwrap()
        .unwrap();
    let server = agents::server_key(&app.ctx).await.unwrap().public();
    signed.open(&server, agent).unwrap()
}

async fn change(app: &TestApp, sql: &str) {
    sqlx::query(sql).execute(&app.ctx.db.pool).await.unwrap();
}

async fn serves(app: &TestApp) -> Vec<Uuid> {
    sqlx::query_scalar("SELECT engagement_id FROM agent_serves")
        .fetch_all(&app.ctx.db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_running_engagement_is_served() {
    let (app, engagement, agent) = world().await;
    let (signed, wanted) = wanted::next(&app.ctx, agent, PROTOCOL)
        .await
        .unwrap()
        .unwrap();
    let server = agents::server_key(&app.ctx).await.unwrap().public();
    let state = signed.open(&server, agent).unwrap();
    assert_eq!(state.version.epoch, app.epoch().await);
    let site = &state.sites[0];
    assert_eq!(
        (site.host.as_str(), site.port),
        ("portal.example.com", 8443)
    );
    assert_eq!(site.tls, Some(Tls::Issued { chain: None }));
    let c = &state.campaigns[0];
    assert_eq!((c.engagement, c.site, c.serve), (engagement, site.id, true));
    let (from, until): (DateTime<Utc>, DateTime<Utc>) = sqlx::query_as(
        "SELECT starts_on::timestamp AT TIME ZONE time_zone, \
                (ends_on + 1)::timestamp AT TIME ZONE time_zone FROM engagements",
    )
    .fetch_one(&app.ctx.db.pool)
    .await
    .unwrap();
    assert_eq!((c.from, c.until), (from, until));
    let slugs: Vec<&str> = c.stages.iter().map(|s| s.slug.as_str()).collect();
    assert_eq!(slugs, ["test", "done"]);
    assert_eq!(c.stages[0].fields[0].name, "answer");
    assert!(!c.stages[0].fields[0].handling.keeps_value());

    // Everything it names is there, and nothing in it is a secret of the test link.
    for blob in state.blobs() {
        let data = &wanted.blobs[&blob.sha256];
        assert_eq!(data.len() as u64, blob.size);
        assert!(
            !String::from_utf8_lossy(data)
                .to_lowercase()
                .contains("siphon")
        );
    }
    let people: Vec<Person> = serde_json::from_slice(&wanted.blobs[&c.people.sha256]).unwrap();
    assert_eq!((people.len(), people[0].test), (1, true));
    assert_eq!(serves(&app).await, [engagement]);
}

#[tokio::test]
async fn only_what_the_engagement_allows_is_served() {
    let (app, engagement, agent) = world().await;
    let today = Utc::now().date_naive();
    let dates = |from: u64, to: u64| {
        format!(
            "UPDATE engagements SET starts_on = '{}', ends_on = '{}'",
            today + Days::new(from),
            today + Days::new(to)
        )
    };
    let shown = async |sql: &str| {
        change(&app, sql).await;
        let state = next(&app, agent).await;
        let serve: Vec<bool> = state.campaigns.iter().map(|c| c.serve).collect();
        (state.sites.len(), serve)
    };
    assert_eq!(shown(&dates(5, 9)).await, (1, vec![true]), "upcoming");
    let stop = "UPDATE engagements SET stopped_at = now()";
    assert_eq!(shown(stop).await, (1, vec![false]), "stopped");
    // Known to be allowed once, and nobody confirmed the stop yet.
    assert_eq!(serves(&app).await, [engagement]);
    let resume = "UPDATE engagements SET stopped_at = NULL";
    assert_eq!(shown(resume).await, (1, vec![true]), "resumed");
    let over = format!(
        "UPDATE engagements SET starts_on = '{0}', ends_on = '{0}'",
        today - Days::new(3)
    );
    assert_eq!(shown(&over).await, (0, vec![]), "ended");
    assert_eq!(shown(stop).await, (0, vec![]), "stopped after its end");
    let incomplete = "UPDATE engagements SET stopped_at = NULL, ends_on = NULL";
    assert_eq!(shown(incomplete).await, (1, vec![false]), "incomplete");
}

#[tokio::test]
async fn the_version_rises_only_with_a_change() {
    let (app, _, agent) = world().await;
    let first = next(&app, agent).await.version;
    assert_eq!(next(&app, agent).await.version, first);
    change(&app, "UPDATE engagements SET stopped_at = now()").await;
    let stopped = next(&app, agent).await.version;
    assert_eq!(stopped.counter, first.counter + 1);
    assert_eq!(next(&app, agent).await.version, stopped);
    // At the same time, both get the same.
    change(&app, "UPDATE engagements SET stopped_at = NULL").await;
    let (a, b) = tokio::join!(next(&app, agent), next(&app, agent));
    assert_eq!(
        (a.version, b.version.counter),
        (b.version, first.counter + 2)
    );
}

#[tokio::test]
async fn others_get_nothing() {
    let (app, _, agent) = world().await;
    let (other, _) = app.agent("Agent 2").await;
    let state = next(&app, other).await;
    assert!(state.sites.is_empty() && state.campaigns.is_empty());

    let mut admin = app.admin().await;
    let url = format!("/api/v1/agents/{agent}");
    let (status, _) = admin.delete_with(&url, json!({"name": "Agent 1"})).await;
    assert_eq!(status.as_u16(), 204);
    let state = next(&app, agent).await;
    assert!(state.sites.is_empty() && state.campaigns.is_empty());
    assert!(serves(&app).await.is_empty());
}

#[tokio::test]
async fn a_damaged_address_does_not_hold_up_a_stop() {
    let (app, engagement, agent) = world().await;
    let company = app.company("Beta").await;
    let other = app.engagement(company).await;
    app.address(other, agent, "other.example.com", 8443).await;
    assert!(next(&app, agent).await.campaigns.iter().all(|c| c.serve));
    change(
        &app,
        "UPDATE web_addresses SET test_token = 'x' WHERE host = 'other.example.com'",
    )
    .await;
    let stop = "UPDATE engagements SET stopped_at = now() WHERE id = $1";
    sqlx::query(stop)
        .bind(engagement)
        .execute(&app.ctx.db.pool)
        .await
        .unwrap();
    let state = next(&app, agent).await;
    let serves = |c: &siphon_protocol::state::Campaign| (c.engagement, c.serve);
    let all: Vec<_> = state.campaigns.iter().map(serves).collect();
    assert_eq!(all, [(engagement, false)]);
    // Nobody can store a neutral address that leads nowhere.
    let nowhere = "UPDATE web_addresses SET neutral = 'redirect'";
    assert!(
        sqlx::query(nowhere)
            .execute(&app.ctx.db.pool)
            .await
            .is_err()
    );
}
