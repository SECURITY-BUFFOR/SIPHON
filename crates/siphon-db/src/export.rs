//! What files say about a campaign, beyond what [`crate::progress`] and [`crate::review`] read.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::reports::Source;
use crate::results::portion;

/// When something happened, by the clock of this server.
const OURS: &str = "e.at - e.clock_offset_ms * interval '1 millisecond'";

/// What became of the email to somebody.
#[derive(Clone, Debug, FromRow)]
pub struct EmailRow {
    pub participation: Uuid,
    pub sending: String,
    pub settled_at: Option<DateTime<Utc>>,
    /// Sealed.
    pub problem: Option<Vec<u8>>,
    #[sqlx(flatten)]
    pub source: Source,
}

pub async fn emails(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<EmailRow>> {
    let sql = "SELECT p.id AS participation, p.sending, p.settled_at, p.problem, \
                   r.how, r.entered_by_name, r.sent_by \
               FROM participations p \
               LEFT JOIN reports r ON r.participation_id = p.id AND NOT r.taken_back \
               WHERE p.campaign_id = $1";
    Ok(sqlx::query_as(sql).bind(campaign).fetch_all(pool).await?)
}

/// Something that happened with somebody's link.
#[derive(Clone, Debug, FromRow)]
pub struct EventRow {
    pub participation: Uuid,
    pub kind: String,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    pub mark: Option<String>,
    /// From where, and with which program. Sealed.
    pub details: Option<Vec<u8>>,
}

const COUNTED: &str = "e.campaign_id = $1 AND NOT e.test AND e.opened_at IS NOT NULL \
     AND e.problem IS NULL AND e.person_id IS NOT NULL";
const BY_PROGRAMS: &str = "e.mark IS NOT NULL AND e.mark <> 'passed_on'";

/// So many events in their order. What people did goes before visits by programs.
pub async fn events(pool: &PgPool, campaign: Uuid, limit: i64) -> DbResult<Vec<EventRow>> {
    let sql = format!(
        "SELECT participation, kind, stage, at, mark, details FROM ( \
             SELECT e.person_id AS participation, e.kind, e.stage_id AS stage, {OURS} AS at, \
                 e.mark, e.details, e.number \
             FROM agent_events e WHERE {COUNTED} \
             ORDER BY {BY_PROGRAMS}, at, number LIMIT $2 \
         ) e ORDER BY at, number"
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(limit);
    Ok(rows.fetch_all(pool).await?)
}

/// What programs did, in any order.
pub async fn automatic(pool: &PgPool, campaign: Uuid, limit: i64) -> DbResult<Vec<EventRow>> {
    let sql = format!(
        "SELECT e.person_id AS participation, e.kind, e.stage_id AS stage, {OURS} AS at, \
             e.mark, e.details \
         FROM agent_events e WHERE {COUNTED} AND {BY_PROGRAMS} LIMIT $2"
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(limit);
    Ok(rows.fetch_all(pool).await?)
}

pub async fn count_automatic(pool: &PgPool, campaign: Uuid) -> DbResult<i64> {
    let sql = format!("SELECT count(*) FROM agent_events e WHERE {COUNTED} AND {BY_PROGRAMS}");
    let count = sqlx::query_scalar(&sql).bind(campaign);
    Ok(count.fetch_one(pool).await?)
}

pub async fn count_events(pool: &PgPool, campaign: Uuid) -> DbResult<i64> {
    let sql = format!("SELECT count(*) FROM agent_events e WHERE {COUNTED}");
    let count = sqlx::query_scalar(&sql).bind(campaign);
    Ok(count.fetch_one(pool).await?)
}

/// How often somebody opened a page and sent its form, and when they did something there last.
#[derive(Clone, Debug, FromRow)]
pub struct TimesRow {
    pub participation: Uuid,
    pub stage: Uuid,
    pub opened: i64,
    pub sent: i64,
    pub last: DateTime<Utc>,
}

/// Without the visits of programs. Whoever did something on a page had it open.
pub async fn times(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<TimesRow>> {
    let sql = format!(
        "SELECT e.person_id AS participation, e.stage_id AS stage, \
             GREATEST(count(*) FILTER (WHERE e.kind = 'visited'), 1) AS opened, \
             count(*) FILTER (WHERE e.kind = 'submitted') AS sent, max({OURS}) AS last \
         FROM agent_events e WHERE {COUNTED} AND e.kind IN ('visited', 'active', 'submitted') \
             AND NOT ({BY_PROGRAMS}) \
         GROUP BY e.person_id, e.stage_id"
    );
    Ok(sqlx::query_as(&sql).bind(campaign).fetch_all(pool).await?)
}

/// A form that somebody sent.
#[derive(Clone, Debug, FromRow)]
pub struct FormRow {
    pub id: Uuid,
    pub participation: Uuid,
    pub stage: Uuid,
    pub service: Option<Uuid>,
    pub at: DateTime<Utc>,
    pub number: i64,
    /// Sealed.
    pub answers: Vec<u8>,
    /// From where, and with which program. Sealed.
    pub details: Option<Vec<u8>>,
}

/// The next forms in the order of their ids, after this one.
pub async fn forms(pool: &PgPool, campaign: Uuid, after: Uuid) -> DbResult<Vec<FormRow>> {
    let next = "SELECT s.id, octet_length(s.answers) AS size FROM participations p \
                JOIN submissions s ON s.participation_id = p.id \
                WHERE p.campaign_id = $1 AND s.id > $2 ORDER BY s.id LIMIT 5000";
    let sql = format!(
        "SELECT s.id, s.participation_id AS participation, s.stage_id AS stage, \
             s.service_id AS service, {OURS} AS at, e.number, s.answers, e.details \
         FROM submissions s JOIN agent_events e ON e.id = s.id \
         WHERE s.id IN ({}) ORDER BY s.id",
        portion(next, "id")
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(after);
    Ok(rows.fetch_all(pool).await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct PasswordRow {
    pub form: Uuid,
    /// The number of its answer in the form.
    pub position: i32,
    /// Sealed.
    pub password: Vec<u8>,
}

/// The passwords in these forms, as they came in each.
pub async fn passwords(pool: &PgPool, forms: &[Uuid]) -> DbResult<Vec<PasswordRow>> {
    let sql = "SELECT submission_id AS form, position, password FROM submission_passwords \
               WHERE submission_id = ANY($1) ORDER BY submission_id, position";
    Ok(sqlx::query_as(sql).bind(forms).fetch_all(pool).await?)
}
