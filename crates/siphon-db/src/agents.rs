//! `agents` and `agent_companies`.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct AgentRow {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub name: String,
    pub limited: bool,
    pub public_address: String,
    pub enroll_expires: Option<DateTime<Utc>>,
    pub public_key: Option<Vec<u8>>,
    pub enrolled_at: Option<DateTime<Utc>>,
    pub removed_at: Option<DateTime<Utc>>,
    pub last_seen: Option<DateTime<Utc>>,
    pub seen_address: Option<String>,
    pub version: String,
    /// How its program talks, once it did.
    pub protocol: Option<i32>,
    pub clock_offset_ms: i64,
    pub report: Value,
    pub state_counter: i64,
    pub applied_epoch: Option<i64>,
    pub applied_counter: Option<i64>,
    pub events_received: i64,
}

/// What administrators fill in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentFields {
    pub name: String,
    pub limited: bool,
    /// Only used when `limited`.
    pub companies: Vec<Uuid>,
    pub public_address: String,
}

pub struct Code<'a> {
    pub hash: &'a [u8],
    pub expires: DateTime<Utc>,
}

/// Insert; a name in use is a unique violation, an unknown company a foreign key violation.
pub async fn insert(pool: &PgPool, f: &AgentFields, code: Code<'_>) -> DbResult<AgentRow> {
    let mut tx = pool.begin().await?;
    let row: AgentRow = sqlx::query_as(
        "INSERT INTO agents (id, name, limited, public_address, enroll_code_hash, enroll_expires) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(&f.name)
    .bind(f.limited)
    .bind(&f.public_address)
    .bind(code.hash)
    .bind(code.expires)
    .fetch_one(&mut *tx)
    .await?;
    set_companies(&mut tx, row.id, f).await?;
    tx.commit().await?;
    Ok(row)
}

/// The new limits would leave out these companies, which have web addresses on the agent.
#[derive(Debug)]
pub struct LeftOut(pub Vec<String>);

/// Update of an agent that is not removed; fails like [`insert`]. The row stays locked meanwhile,
/// so no web address can be added that the new limits do not allow.
pub async fn save(
    pool: &PgPool,
    id: Uuid,
    f: &AgentFields,
) -> DbResult<Option<Result<AgentRow, LeftOut>>> {
    let mut tx = pool.begin().await?;
    let row: Option<AgentRow> = sqlx::query_as(
        "UPDATE agents SET name = $2, limited = $3, public_address = $4, updated = now() \
         WHERE id = $1 AND removed_at IS NULL RETURNING *",
    )
    .bind(id)
    .bind(&f.name)
    .bind(f.limited)
    .bind(&f.public_address)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    if f.limited {
        let left_out: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT c.name FROM web_addresses w \
             JOIN engagements e ON e.id = w.engagement_id JOIN companies c ON c.id = e.company_id \
             WHERE w.agent_id = $1 AND c.id <> ALL($2) ORDER BY c.name",
        )
        .bind(id)
        .bind(&f.companies)
        .fetch_all(&mut *tx)
        .await?;
        if !left_out.is_empty() {
            return Ok(Some(Err(LeftOut(left_out))));
        }
    }
    set_companies(&mut tx, id, f).await?;
    tx.commit().await?;
    Ok(Some(Ok(row)))
}

async fn set_companies(conn: &mut PgConnection, id: Uuid, f: &AgentFields) -> DbResult<()> {
    sqlx::query("DELETE FROM agent_companies WHERE agent_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    if f.limited {
        sqlx::query(
            "INSERT INTO agent_companies (agent_id, company_id) \
             SELECT DISTINCT $1::uuid, c FROM unnest($2::uuid[]) c",
        )
        .bind(id)
        .bind(&f.companies)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Replaces the code of an agent that was not set up yet.
pub async fn set_code(pool: &PgPool, id: Uuid, code: Code<'_>) -> DbResult<bool> {
    let done = sqlx::query(
        "UPDATE agents SET enroll_code_hash = $2, enroll_expires = $3 \
         WHERE id = $1 AND public_key IS NULL AND removed_at IS NULL",
    )
    .bind(id)
    .bind(code.hash)
    .bind(code.expires)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Uses up a code. `None` when it is wrong, used or too old. Whoever used it can come again with
/// the same key as long as it is valid; the second value says whether this was the first time.
pub async fn enroll(
    pool: &PgPool,
    code_hash: &[u8],
    public_key: &[u8],
    version: &str,
    address: &str,
) -> DbResult<Option<(AgentRow, bool)>> {
    let first = sqlx::query_as(
        "UPDATE agents SET public_key = $2, version = $3, seen_address = $4, enrolled_at = now() \
         WHERE enroll_code_hash = $1 AND enroll_expires > now() AND public_key IS NULL \
           AND removed_at IS NULL RETURNING *",
    )
    .bind(code_hash)
    .bind(public_key)
    .bind(version)
    .bind(address)
    .fetch_optional(pool)
    .await?;
    if let Some(agent) = first {
        return Ok(Some((agent, true)));
    }
    let again: Option<AgentRow> = sqlx::query_as(
        "SELECT * FROM agents WHERE enroll_code_hash = $1 AND enroll_expires > now() \
           AND public_key = $2 AND removed_at IS NULL",
    )
    .bind(code_hash)
    .bind(public_key)
    .fetch_optional(pool)
    .await?;
    Ok(again.map(|agent| (agent, false)))
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<AgentRow>> {
    Ok(sqlx::query_as("SELECT * FROM agents WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// All agents that are not removed, by name.
pub async fn list(pool: &PgPool) -> DbResult<Vec<AgentRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM agents WHERE removed_at IS NULL ORDER BY lower(name)")
            .fetch_all(pool)
            .await?,
    )
}

/// Agents that this company can use, by name.
pub async fn available_to(pool: &PgPool, company: Uuid) -> DbResult<Vec<AgentRow>> {
    Ok(sqlx::query_as(
        "SELECT a.* FROM agents a \
         WHERE a.removed_at IS NULL AND a.public_key IS NOT NULL \
           AND (NOT a.limited OR EXISTS (SELECT 1 FROM agent_companies c \
                WHERE c.agent_id = a.id AND c.company_id = $1)) \
         ORDER BY lower(a.name)",
    )
    .bind(company)
    .fetch_all(pool)
    .await?)
}

/// `(agent, company, name of the company)` for the limits of these agents.
pub async fn companies(pool: &PgPool, agents: &[Uuid]) -> DbResult<Vec<(Uuid, Uuid, String)>> {
    Ok(sqlx::query_as(
        "SELECT l.agent_id, c.id, c.name FROM agent_companies l \
         JOIN companies c ON c.id = l.company_id \
         WHERE l.agent_id = ANY($1) ORDER BY lower(c.name)",
    )
    .bind(agents)
    .fetch_all(pool)
    .await?)
}

/// Marks an agent as removed. From then on nobody waits for it to confirm a stop.
pub async fn remove(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let done = sqlx::query(
        "UPDATE agents SET removed_at = now(), enroll_code_hash = NULL, enroll_expires = NULL \
         WHERE id = $1 AND removed_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM agent_serves WHERE agent_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(done.rows_affected() == 1)
}

/// An engagement that an agent shall serve, and who may open its pages, as text.
pub struct Serves {
    pub engagement: Uuid,
    pub rule: String,
}

impl Serves {
    fn columns(all: &[Self]) -> (Vec<Uuid>, Vec<&str>) {
        all.iter().map(|s| (s.engagement, s.rule.as_str())).unzip()
    }
}

/// The state counter of an agent for a state with this content: a higher one than before if the
/// content is new. Before anybody can send that state, it is noted that the agent may serve
/// `serves`, and that `campaigns` are in it with everybody. `None` when one of those engagements was stopped meanwhile, or the agent removed, so
/// the state is outdated already.
pub async fn next_state(
    pool: &PgPool,
    id: Uuid,
    hash: &[u8],
    serves: &[Serves],
    campaigns: &[Uuid],
) -> DbResult<Option<(i64, i64)>> {
    let (serves, rules) = Serves::columns(serves);
    let mut tx = pool.begin().await?;
    let agent: Option<(i64, bool)> = sqlx::query_as(
        "UPDATE agents SET state_hash = $2, state_counter = state_counter + \
                (CASE WHEN state_hash IS DISTINCT FROM $2 THEN 1 ELSE 0 END) \
         WHERE id = $1 RETURNING state_counter, removed_at IS NOT NULL",
    )
    .bind(id)
    .bind(hash)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((counter, removed)) = agent else {
        return Ok(None);
    };
    if removed && !serves.is_empty() {
        return Ok(None);
    }
    // Whoever pulls the kill switch waits for this lock and then sees the rows below.
    let going: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM engagements WHERE id = ANY($1) AND stopped_at IS NULL ORDER BY id FOR SHARE",
    )
    .bind(&serves)
    .fetch_all(&mut *tx)
    .await?;
    if going.len() != serves.len() {
        return Ok(None);
    }
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM instance")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO agent_serves (agent_id, engagement_id, rule, epoch, counter) \
         SELECT $1, e, r, $4, $5 FROM unnest($2::uuid[], $3::text[]) s (e, r) \
         ON CONFLICT (agent_id, engagement_id) \
         DO UPDATE SET rule = excluded.rule, epoch = $4, counter = $5",
    )
    .bind(id)
    .bind(&serves)
    .bind(&rules)
    .bind(epoch)
    .bind(counter)
    .execute(&mut *tx)
    .await?;
    crate::sending::note(&mut tx, id, campaigns, (epoch, counter)).await?;
    tx.commit().await?;
    Ok(Some((epoch, counter)))
}

/// Whether an agent may still serve an engagement that is not among these, or to other people.
pub async fn serves_others(pool: &PgPool, id: Uuid, these: &[Serves]) -> DbResult<bool> {
    let (these, rules) = Serves::columns(these);
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agent_serves a WHERE a.agent_id = $1 \
         AND NOT EXISTS (SELECT 1 FROM unnest($2::uuid[], $3::text[]) s (e, r) \
                         WHERE s.e = a.engagement_id AND s.r = a.rule))",
    )
    .bind(id)
    .bind(&these)
    .bind(&rules)
    .fetch_one(pool)
    .await?)
}

/// What an agent says about itself when it connects.
pub struct Greeting<'a> {
    pub address: &'a str,
    pub version: &'a str,
    pub protocol: u16,
    /// Above zero when its clock is ahead.
    pub clock_offset_ms: i64,
}

pub async fn greeted(pool: &PgPool, id: Uuid, g: Greeting<'_>) -> DbResult<()> {
    sqlx::query(
        "UPDATE agents SET last_seen = now(), seen_address = $2, version = $3, \
         clock_offset_ms = $4, protocol = $5 WHERE id = $1",
    )
    .bind(id)
    .bind(g.address)
    .bind(g.version)
    .bind(g.clock_offset_ms)
    .bind(i32::from(g.protocol))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn seen(pool: &PgPool, id: Uuid, at: DateTime<Utc>) -> DbResult<()> {
    sqlx::query("UPDATE agents SET last_seen = greatest(last_seen, $2) WHERE id = $1")
        .bind(id)
        .bind(at)
        .execute(pool)
        .await?;
    Ok(())
}

pub struct Reported<'a> {
    /// The state it follows: epoch and counter.
    pub applied: Option<(i64, i64)>,
    pub may_serve: &'a [Uuid],
    /// All of it, to be shown.
    pub report: Value,
}

/// Keeps a report. An engagement that it does not name any more is confirmed as not served, but
/// only by a state that is newer than the last one that allowed it. One that it still names is
/// noted, as after a restore of the server; for a removed agent nobody waits.
pub async fn reported(pool: &PgPool, id: Uuid, r: Reported<'_>) -> DbResult<()> {
    let mut tx = pool.begin().await?;
    let (epoch, counter) = r.applied.unzip();
    let removed: Option<bool> = sqlx::query_scalar(
        "UPDATE agents SET report = $2, applied_epoch = $3, applied_counter = $4, \
         last_seen = now() WHERE id = $1 RETURNING removed_at IS NOT NULL",
    )
    .bind(id)
    .bind(&r.report)
    .bind(epoch)
    .bind(counter)
    .fetch_optional(&mut *tx)
    .await?;
    if let (Some(false), Some((epoch, counter))) = (removed, r.applied) {
        sqlx::query(
            "DELETE FROM agent_serves WHERE agent_id = $1 AND engagement_id <> ALL($2) \
             AND (epoch, counter) < ($3, $4)",
        )
        .bind(id)
        .bind(r.may_serve)
        .bind(epoch)
        .bind(counter)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO agent_serves (agent_id, engagement_id, epoch, counter) \
             SELECT $1, id, $3, $4 FROM engagements WHERE id = ANY($2) FOR KEY SHARE \
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(r.may_serve)
        .bind(epoch)
        .bind(counter)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The rule about visitors that an agent got last for an engagement, and whether it follows the state
/// with it.
pub async fn rule(
    pool: &PgPool,
    agent: Uuid,
    engagement: Uuid,
) -> DbResult<Option<(String, bool)>> {
    Ok(sqlx::query_as(
        "SELECT s.rule, COALESCE((a.applied_epoch, a.applied_counter) >= (s.epoch, s.counter), \
                                 false) \
         FROM agent_serves s JOIN agents a ON a.id = s.agent_id \
         WHERE s.agent_id = $1 AND s.engagement_id = $2",
    )
    .bind(agent)
    .bind(engagement)
    .fetch_optional(pool)
    .await?)
}

/// An agent that may serve an engagement, as far as the server knows.
#[derive(Clone, Debug, FromRow)]
pub struct ServingRow {
    pub engagement_id: Uuid,
    pub agent_id: Uuid,
    pub name: String,
    pub last_seen: Option<DateTime<Utc>>,
}

pub async fn serving(pool: &PgPool, engagements: &[Uuid]) -> DbResult<Vec<ServingRow>> {
    Ok(sqlx::query_as(
        "SELECT s.engagement_id, s.agent_id, a.name, a.last_seen \
         FROM agent_serves s JOIN agents a ON a.id = s.agent_id \
         WHERE s.engagement_id = ANY($1) ORDER BY lower(a.name)",
    )
    .bind(engagements)
    .fetch_all(pool)
    .await?)
}
