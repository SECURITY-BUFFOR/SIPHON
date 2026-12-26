//! `web_addresses`: where an agent serves the pages of an engagement.

use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::campaigns::{Uses, using};
use crate::emails::Header;

#[derive(Clone, Debug, FromRow)]
pub struct WebAddressRow {
    pub id: Uuid,
    pub engagement_id: Uuid,
    pub agent_id: Uuid,
    pub updated: DateTime<Utc>,
    pub host: String,
    pub port: i32,
    pub https: bool,
    pub certificate: String,
    /// Sealed.
    pub test_token: Vec<u8>,
    /// What the test link shows instead of the test page.
    pub test_scenario_id: Option<Uuid>,
    pub neutral: String,
    pub neutral_scenario_id: Option<Uuid>,
    pub neutral_url: Option<String>,
    pub neutral_status: Option<i32>,
    pub neutral_headers: Json<Vec<Header>>,
    pub neutral_content: Option<String>,
}

/// What everybody gets who has no valid link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Neutral<'a> {
    pub kind: &'a str,
    pub scenario_id: Option<Uuid>,
    pub url: Option<&'a str>,
    pub status: Option<i32>,
    pub headers: &'a [Header],
    pub content: Option<&'a str>,
}

impl WebAddressRow {
    pub fn neutral(&self) -> Neutral<'_> {
        Neutral {
            kind: &self.neutral,
            scenario_id: self.neutral_scenario_id,
            url: self.neutral_url.as_deref(),
            status: self.neutral_status,
            headers: &self.neutral_headers,
            content: self.neutral_content.as_deref(),
        }
    }
}

pub struct Place<'a> {
    pub agent_id: Uuid,
    pub host: &'a str,
    pub port: i32,
    pub https: bool,
    pub certificate: &'a str,
    pub test_scenario_id: Option<Uuid>,
    pub neutral: Neutral<'a>,
}

/// Why an address cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The company cannot use this agent.
    Agent,
    /// The agent serves this host and port already.
    Taken,
    /// The agent uses this port with HTTPS and without at the same time.
    Mixed,
    /// The company has no such scenario for the test link.
    Scenario,
    /// It has none for the neutral page.
    Neutral,
    /// Links of a running campaign lead there.
    InUse,
}

pub type Saved = Result<WebAddressRow, Refused>;

/// Locks the agent, so nobody else changes its addresses or limits meanwhile, and checks the
/// place. `except`: the address that is being changed.
async fn check(
    conn: &mut PgConnection,
    company: Uuid,
    p: &Place<'_>,
    except: Option<Uuid>,
) -> DbResult<Result<(), Refused>> {
    let usable: Option<bool> = sqlx::query_scalar(
        "SELECT a.removed_at IS NULL AND a.public_key IS NOT NULL \
                AND (NOT a.limited OR EXISTS (SELECT 1 FROM agent_companies c \
                     WHERE c.agent_id = a.id AND c.company_id = $2)) \
         FROM agents a WHERE a.id = $1 FOR UPDATE OF a",
    )
    .bind(p.agent_id)
    .bind(company)
    .fetch_optional(&mut *conn)
    .await?;
    if usable != Some(true) {
        return Ok(Err(Refused::Agent));
    }
    let others: Vec<(String, bool)> = sqlx::query_as(
        "SELECT host, https FROM web_addresses \
         WHERE agent_id = $1 AND port = $2 AND id IS DISTINCT FROM $3",
    )
    .bind(p.agent_id)
    .bind(p.port)
    .bind(except)
    .fetch_all(&mut *conn)
    .await?;
    if others.iter().any(|(host, _)| host == p.host) {
        return Ok(Err(Refused::Taken));
    }
    if others.iter().any(|(_, https)| *https != p.https) {
        return Ok(Err(Refused::Mixed));
    }
    for (scenario, refused) in [
        (p.test_scenario_id, Refused::Scenario),
        (p.neutral.scenario_id, Refused::Neutral),
    ] {
        let Some(scenario) = scenario else { continue };
        let there = sqlx::query(
            "SELECT 1 FROM scenarios WHERE id = $1 AND company_id = $2 AND campaign_id IS NULL",
        )
        .bind(scenario)
        .bind(company)
        .fetch_optional(&mut *conn)
        .await?;
        if there.is_none() {
            return Ok(Err(refused));
        }
    }
    Ok(Ok(()))
}

pub async fn insert(
    pool: &PgPool,
    company: Uuid,
    engagement: Uuid,
    p: Place<'_>,
    test_token: &[u8],
) -> DbResult<Saved> {
    let mut tx = pool.begin().await?;
    if let Err(refused) = check(&mut tx, company, &p, None).await? {
        return Ok(Err(refused));
    }
    let row = sqlx::query_as(
        "INSERT INTO web_addresses (id, engagement_id, agent_id, host, port, https, certificate, \
         test_token, test_scenario_id, neutral, neutral_scenario_id, neutral_url, \
         neutral_status, neutral_headers, neutral_content) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(engagement)
    .bind(p.agent_id)
    .bind(p.host)
    .bind(p.port)
    .bind(p.https)
    .bind(p.certificate)
    .bind(test_token)
    .bind(p.test_scenario_id)
    .bind(p.neutral.kind)
    .bind(p.neutral.scenario_id)
    .bind(p.neutral.url)
    .bind(p.neutral.status)
    .bind(Json(p.neutral.headers))
    .bind(p.neutral.content)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Ok(row))
}

/// Changes an address; `None` when it is gone. Its certificate goes when it does not fit any
/// more: it was made for one host on one agent.
pub async fn save(pool: &PgPool, company: Uuid, id: Uuid, p: Place<'_>) -> DbResult<Option<Saved>> {
    let mut tx = pool.begin().await?;
    if let Err(refused) = check(&mut tx, company, &p, Some(id)).await? {
        return Ok(Some(Err(refused)));
    }
    // Agents tell campaigns apart by their site: at another one everybody would begin again.
    let moves: Option<bool> = sqlx::query_scalar(
        "SELECT (host, port, https, certificate) IS DISTINCT FROM ($2, $3, $4, $5) \
         FROM web_addresses WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .bind(p.host)
    .bind(p.port)
    .bind(p.https)
    .bind(p.certificate)
    .fetch_optional(&mut *tx)
    .await?;
    if moves == Some(true) && !using(&mut *tx, Uses::Address(id)).await?.is_empty() {
        return Ok(Some(Err(Refused::InUse)));
    }
    sqlx::query(
        "DELETE FROM certificates c USING web_addresses w \
         WHERE w.id = $1 AND c.web_address_id = w.id \
           AND (w.host, w.agent_id, w.certificate) IS DISTINCT FROM ($2, $3, $4)",
    )
    .bind(id)
    .bind(p.host)
    .bind(p.agent_id)
    .bind(p.certificate)
    .execute(&mut *tx)
    .await?;
    let row = sqlx::query_as(
        "UPDATE web_addresses SET agent_id = $2, host = $3, port = $4, https = $5, \
         certificate = $6, test_scenario_id = $7, neutral = $8, neutral_scenario_id = $9, \
         neutral_url = $10, neutral_status = $11, neutral_headers = $12, neutral_content = $13, \
         updated = now() WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(p.agent_id)
    .bind(p.host)
    .bind(p.port)
    .bind(p.https)
    .bind(p.certificate)
    .bind(p.test_scenario_id)
    .bind(p.neutral.kind)
    .bind(p.neutral.scenario_id)
    .bind(p.neutral.url)
    .bind(p.neutral.status)
    .bind(Json(p.neutral.headers))
    .bind(p.neutral.content)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row.map(Ok))
}

pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    let done = sqlx::query("DELETE FROM web_addresses WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() == 1)
}

pub async fn of_engagement(pool: &PgPool, engagement: Uuid) -> DbResult<Vec<WebAddressRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM web_addresses WHERE engagement_id = $1 ORDER BY created, id")
            .bind(engagement)
            .fetch_all(pool)
            .await?,
    )
}

/// The hosts of a company, each once.
pub async fn hosts(pool: &PgPool, company: Uuid) -> DbResult<Vec<String>> {
    let sql = "SELECT DISTINCT host FROM web_addresses a JOIN engagements e \
               ON e.id = a.engagement_id WHERE e.company_id = $1 ORDER BY host";
    Ok(sqlx::query_scalar(sql)
        .bind(company)
        .fetch_all(pool)
        .await?)
}

/// Everything this agent serves; nothing for a removed agent.
pub async fn of_agent(pool: &PgPool, agent: Uuid) -> DbResult<Vec<WebAddressRow>> {
    Ok(sqlx::query_as(
        "SELECT w.* FROM web_addresses w JOIN agents a ON a.id = w.agent_id \
         WHERE w.agent_id = $1 AND a.removed_at IS NULL ORDER BY w.created, w.id",
    )
    .bind(agent)
    .fetch_all(pool)
    .await?)
}

/// Those of these addresses of an agent whose operators have not been told for a day that somebody
/// is trying links out. From now on they count as told.
pub async fn tell_of_probing(
    pool: &PgPool,
    agent: Uuid,
    addresses: &[Uuid],
) -> DbResult<Vec<WebAddressRow>> {
    Ok(sqlx::query_as(
        "UPDATE web_addresses SET probed_at = now() WHERE agent_id = $1 AND id = ANY($2) \
         AND (probed_at IS NULL OR probed_at < now() - interval '1 day') RETURNING *",
    )
    .bind(agent)
    .bind(addresses)
    .fetch_all(pool)
    .await?)
}

pub async fn by_id(pool: &PgPool, id: Uuid) -> DbResult<Option<WebAddressRow>> {
    Ok(sqlx::query_as("SELECT * FROM web_addresses WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}
