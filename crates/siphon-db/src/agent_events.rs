//! `agent_events`: what people did on the pages.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct EventRow {
    pub id: Uuid,
    pub agent_id: Uuid,
    pub number: i64,
    pub received: DateTime<Utc>,
    pub engagement_id: Uuid,
    pub campaign_id: Uuid,
    pub person_id: Uuid,
    pub stage_id: Uuid,
    pub test: bool,
    pub kind: String,
    pub at: DateTime<Utc>,
    pub sealed: Vec<u8>,
    /// How far the clock of the agent was ahead when it delivered this.
    pub clock_offset_ms: i64,
}

/// The newest events of somebody who tries a campaign or an address out, newest first.
pub async fn latest_tests(pool: &PgPool, campaign: Uuid, limit: i64) -> DbResult<Vec<EventRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM agent_events WHERE campaign_id = $1 AND test \
         ORDER BY at DESC, number DESC LIMIT $2",
    )
    .bind(campaign)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Whether the email or a page was opened with the test link after this time.
pub async fn tested_after(pool: &PgPool, campaign: Uuid, time: DateTime<Utc>) -> DbResult<bool> {
    // Clocks of agents can be wrong.
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agent_events WHERE campaign_id = $1 AND test \
         AND kind IN ('opened', 'visited', 'scanned', 'attachment_opened', 'attachment_followed') \
         AND received >= $2)",
    )
    .bind(campaign)
    .bind(time)
    .fetch_one(pool)
    .await?)
}

pub struct NewEvent<'a> {
    pub id: Uuid,
    pub number: i64,
    pub engagement_id: Uuid,
    pub campaign_id: Uuid,
    pub person_id: Uuid,
    pub stage_id: Uuid,
    pub test: bool,
    pub kind: &'a str,
    pub at: DateTime<Utc>,
    pub sealed: &'a [u8],
}

/// Stores events, and that the agent delivered everything up to the number `last`. Left out are
/// those that are here already and those of deleted engagements.
///
/// Both changes are visible at the same moment, so a backup never says that it has more events
/// than it has.
pub async fn store(pool: &PgPool, agent: Uuid, last: i64, events: &[NewEvent<'_>]) -> DbResult<()> {
    let mut tx = pool.begin().await?;
    let ahead: Option<i64> = sqlx::query_scalar(
        "UPDATE agents SET events_received = greatest(events_received, $2), last_seen = now() \
         WHERE id = $1 RETURNING clock_offset_ms",
    )
    .bind(agent)
    .bind(last)
    .fetch_optional(&mut *tx)
    .await?;
    let engagements: Vec<Uuid> = events.iter().map(|e| e.engagement_id).collect();
    // They cannot be deleted before the events are in.
    let there: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM engagements WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
    )
    .bind(engagements)
    .fetch_all(&mut *tx)
    .await?;
    if let Some(mut insert) = insert(agent, ahead.unwrap_or(0), events, &there) {
        insert.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Adds the events of engagements that are `there`; `None` when there are none.
fn insert<'a>(
    agent: Uuid,
    ahead: i64,
    events: &'a [NewEvent<'a>],
    there: &[Uuid],
) -> Option<sqlx::QueryBuilder<'a, sqlx::Postgres>> {
    let kept: Vec<&NewEvent<'_>> = events
        .iter()
        .filter(|e| there.contains(&e.engagement_id))
        .collect();
    if kept.is_empty() {
        return None;
    }
    let mut rows = sqlx::QueryBuilder::new(
        "INSERT INTO agent_events (id, agent_id, number, engagement_id, campaign_id, person_id, \
         stage_id, test, kind, at, sealed, clock_offset_ms) ",
    );
    rows.push_values(kept, |mut row, e| {
        row.push_bind(e.id)
            .push_bind(agent)
            .push_bind(e.number)
            .push_bind(e.engagement_id)
            .push_bind(e.campaign_id)
            .push_bind(e.person_id)
            .push_bind(e.stage_id)
            .push_bind(e.test)
            .push_bind(e.kind)
            .push_bind(e.at)
            .push_bind(e.sealed)
            .push_bind(ahead);
    });
    rows.push(" ON CONFLICT (id) DO NOTHING");
    Some(rows)
}
