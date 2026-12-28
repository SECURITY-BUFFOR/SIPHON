//! `engagements` and `engagement_authorizations`.

use chrono::{DateTime, NaiveDate, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgExecutor, PgPool};
use uuid::Uuid;

use crate::emails::Header;
use crate::{DbResult, campaigns, people};

/// Everything except the private key, which only [`private_key`] reads.
#[derive(Clone, Debug, FromRow)]
pub struct EngagementRow {
    pub id: Uuid,
    pub company_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub name: String,
    pub domains: Vec<String>,
    pub starts_on: Option<NaiveDate>,
    pub ends_on: Option<NaiveDate>,
    pub time_zone: String,
    pub scope_changed: DateTime<Utc>,
    pub scope_authorization_id: Option<Uuid>,
    /// Sealed, like the emergency contact and the reason.
    pub approver: Vec<u8>,
    pub emergency_contact: Vec<u8>,
    /// The header by which the client recognises the emails.
    pub mark: Option<Json<Header>>,
    /// Those it had before.
    #[sqlx(json)]
    pub earlier_marks: Vec<Header>,
    pub public_key: Vec<u8>,
    pub stopped_at: Option<DateTime<Utc>>,
    pub stopped_by: Option<Uuid>,
    pub stop_reason: Option<Vec<u8>>,
    pub networks: Vec<String>,
    pub countries: Vec<String>,
}

const COLUMNS: &str = "id, company_id, created, updated, name, domains, starts_on, ends_on, \
    time_zone, scope_changed, scope_authorization_id, approver, emergency_contact, mark, earlier_marks, \
    public_key, stopped_at, stopped_by, stop_reason, networks, countries";

pub struct NewEngagement<'a> {
    pub company_id: Uuid,
    pub name: &'a str,
    pub time_zone: &'a str,
    pub approver: &'a [u8],
    pub emergency_contact: &'a [u8],
    pub mark: &'a Header,
    pub public_key: &'a [u8],
    /// Sealed.
    pub private_key: &'a [u8],
}

pub async fn insert(pool: &PgPool, e: NewEngagement<'_>) -> DbResult<EngagementRow> {
    Ok(sqlx::query_as(&format!(
        "INSERT INTO engagements (id, company_id, name, approver, emergency_contact, mark, \
         public_key, private_key, time_zone) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING {COLUMNS}"
    ))
    .bind(Uuid::new_v4())
    .bind(e.company_id)
    .bind(e.name)
    .bind(e.approver)
    .bind(e.emergency_contact)
    .bind(Json(e.mark))
    .bind(e.public_key)
    .bind(e.private_key)
    .bind(e.time_zone)
    .fetch_one(pool)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<EngagementRow>> {
    Ok(
        sqlx::query_as(&format!("SELECT {COLUMNS} FROM engagements WHERE id = $1"))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn get_many(pool: &PgPool, ids: &[Uuid]) -> DbResult<Vec<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM engagements WHERE id = ANY($1)"
    ))
    .bind(ids)
    .fetch_all(pool)
    .await?)
}

/// The engagements of some companies, newest first.
pub async fn list(pool: &PgPool, companies: &[Uuid]) -> DbResult<Vec<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM engagements WHERE company_id = ANY($1) ORDER BY created DESC, id"
    ))
    .bind(companies)
    .fetch_all(pool)
    .await?)
}

/// Which of these there are.
pub async fn existing(db: impl PgExecutor<'_>, ids: &[Uuid]) -> DbResult<Vec<Uuid>> {
    let sql = "SELECT id FROM engagements WHERE id = ANY($1)";
    Ok(sqlx::query_scalar(sql).bind(ids).fetch_all(db).await?)
}

/// The sealed private key for submissions.
pub async fn private_key(db: impl PgExecutor<'_>, id: Uuid) -> DbResult<Option<Vec<u8>>> {
    Ok(
        sqlx::query_scalar("SELECT private_key FROM engagements WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

pub async fn save_details(
    pool: &PgPool,
    id: Uuid,
    name: &str,
    approver: &[u8],
    emergency_contact: &[u8],
) -> DbResult<Option<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE engagements SET name = $2, approver = $3, emergency_contact = $4, updated = now() \
         WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(name)
    .bind(approver)
    .bind(emergency_contact)
    .fetch_optional(pool)
    .await?)
}

pub struct NewScope<'a> {
    /// When the scope was changed last, and the file that covers it, as the caller knows them.
    pub known: (DateTime<Utc>, Option<Uuid>),
    pub domains: &'a [String],
    pub starts_on: Option<NaiveDate>,
    pub ends_on: Option<NaiveDate>,
    pub time_zone: &'a str,
    pub authorization: Option<Uuid>,
}

/// Changes the scope, provided it is still the known one; otherwise `None`. So a decision about
/// a change is never applied to another scope than the one it was made for.
pub async fn save_scope(
    pool: &PgPool,
    id: Uuid,
    new: NewScope<'_>,
) -> DbResult<Option<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE engagements SET domains = $4, starts_on = $5, ends_on = $6, \
         scope_authorization_id = $7, time_zone = $8, scope_changed = clock_timestamp(), updated = now() \
         WHERE id = $1 AND scope_changed = $2 AND scope_authorization_id IS NOT DISTINCT FROM $3 \
         RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(new.known.0)
    .bind(new.known.1)
    .bind(new.domains)
    .bind(new.starts_on)
    .bind(new.ends_on)
    .bind(new.authorization)
    .bind(new.time_zone)
    .fetch_optional(pool)
    .await?)
}

/// Changes the header by which the client recognises the emails, or takes it off.
pub async fn save_mark(
    pool: &PgPool,
    id: Uuid,
    mark: Option<&Header>,
) -> DbResult<Option<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE engagements SET mark = $2, updated = now(), earlier_marks = CASE \
         WHEN mark IS NULL OR earlier_marks @> jsonb_build_array(mark) THEN earlier_marks \
         ELSE earlier_marks || jsonb_build_array(mark) END \
         WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(mark.map(Json))
    .fetch_optional(pool)
    .await?)
}

/// Changes from where people may open the pages.
pub async fn save_visitors(
    pool: &PgPool,
    id: Uuid,
    networks: &[String],
    countries: &[String],
) -> DbResult<Option<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE engagements SET networks = $2, countries = $3, updated = now() \
         WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(networks)
    .bind(countries)
    .fetch_optional(pool)
    .await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct AuthorizationRow {
    pub id: Uuid,
    pub engagement_id: Uuid,
    pub file_id: Uuid,
    pub created: DateTime<Utc>,
    pub uploaded_by: Option<Uuid>,
}

/// Adds a signed file. The first one covers the scope as it is.
pub async fn add_authorization(
    pool: &PgPool,
    engagement: Uuid,
    file: Uuid,
    uploaded_by: Uuid,
) -> DbResult<AuthorizationRow> {
    let mut tx = pool.begin().await?;
    // Wait for a scope change that is under way: the file counts as uploaded after it.
    sqlx::query("SELECT 1 FROM engagements WHERE id = $1 FOR UPDATE")
        .bind(engagement)
        .execute(&mut *tx)
        .await?;
    let row: AuthorizationRow = sqlx::query_as(
        "INSERT INTO engagement_authorizations (id, engagement_id, file_id, uploaded_by, created) \
         VALUES ($1, $2, $3, $4, clock_timestamp()) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(engagement)
    .bind(file)
    .bind(uploaded_by)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE engagements SET scope_authorization_id = $2, updated = now() \
         WHERE id = $1 AND scope_authorization_id IS NULL",
    )
    .bind(engagement)
    .bind(row.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row)
}

/// The signed files, newest first.
pub async fn authorizations(pool: &PgPool, engagement: Uuid) -> DbResult<Vec<AuthorizationRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM engagement_authorizations WHERE engagement_id = $1 \
         ORDER BY created DESC, id",
    )
    .bind(engagement)
    .fetch_all(pool)
    .await?)
}

/// What became of a signed file that somebody wants to remove.
pub enum Removed {
    /// The engagement as it is now, and the key of the content in the storage.
    Gone(Box<EngagementRow>, String),
    /// A campaign goes on with it, and nothing can take its place.
    Needed,
    NotThere,
}

/// Removes a signed file. When it covered the scope, the newest one that came after it does now: an
/// older one may have been signed for less. Without `is_over` a campaign that has started and not
/// ended keeps its last one.
pub async fn remove_authorization(
    pool: &PgPool,
    engagement: Uuid,
    id: Uuid,
    is_over: bool,
) -> DbResult<Removed> {
    let mut tx = pool.begin().await?;
    // A start is either before or behind this.
    let covers: Option<Option<Uuid>> = sqlx::query_scalar(
        "SELECT scope_authorization_id FROM engagements WHERE id = $1 FOR UPDATE",
    )
    .bind(engagement)
    .fetch_optional(&mut *tx)
    .await?;
    let file: Option<(Uuid, DateTime<Utc>)> = sqlx::query_as(
        "SELECT file_id, created FROM engagement_authorizations \
         WHERE id = $1 AND engagement_id = $2",
    )
    .bind(id)
    .bind(engagement)
    .fetch_optional(&mut *tx)
    .await?;
    let (Some(covers), Some((file, created))) = (covers, file) else {
        return Ok(Removed::NotThere);
    };
    let mut covers_now = covers;
    if covers == Some(id) {
        covers_now = sqlx::query_scalar(
            "SELECT id FROM engagement_authorizations WHERE engagement_id = $1 AND created > $2 \
             ORDER BY created DESC, id LIMIT 1",
        )
        .bind(engagement)
        .bind(created)
        .fetch_optional(&mut *tx)
        .await?;
        let goes_on: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM campaigns WHERE engagement_id = $1 \
             AND started_at IS NOT NULL AND ended_at IS NULL)",
        )
        .bind(engagement)
        .fetch_one(&mut *tx)
        .await?;
        if covers_now.is_none() && goes_on && !is_over {
            return Ok(Removed::Needed);
        }
    }
    let now: EngagementRow = sqlx::query_as(&format!(
        "UPDATE engagements SET scope_authorization_id = $2, updated = clock_timestamp() \
         WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(engagement)
    .bind(covers_now)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM engagement_authorizations WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let key = sqlx::query_scalar("DELETE FROM stored_files WHERE id = $1 RETURNING storage_key")
        .bind(file)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Removed::Gone(Box::new(now), key))
}

/// Pulls the kill switch; `None` when it is pulled already (or the engagement is gone).
pub async fn stop(
    pool: &PgPool,
    id: Uuid,
    by: Uuid,
    reason: Option<&[u8]>,
) -> DbResult<Option<EngagementRow>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE engagements SET stopped_at = now(), stopped_by = $2, stop_reason = $3, \
         updated = now() WHERE id = $1 AND stopped_at IS NULL RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(by)
    .bind(reason)
    .fetch_optional(pool)
    .await?)
}

/// Lifts the kill switch; `None` when it is not pulled (or the engagement is gone). Returns also
/// the names of the campaigns that wait for somebody from now on. That is not noted earlier, so
/// that a stop has nothing to wait for.
pub async fn resume(pool: &PgPool, id: Uuid) -> DbResult<Option<(EngagementRow, Vec<String>)>> {
    let mut tx = pool.begin().await?;
    let stopped = "SELECT 1 FROM engagements WHERE id = $1 AND stopped_at IS NOT NULL FOR UPDATE";
    let stopped = sqlx::query(stopped).bind(id);
    if stopped.fetch_optional(&mut *tx).await?.is_none() {
        return Ok(None);
    }
    let paused = campaigns::pause_stopped(&mut tx, id).await?;
    let row = sqlx::query_as(&format!(
        "UPDATE engagements SET stopped_at = NULL, stopped_by = NULL, stop_reason = NULL, \
         updated = now() WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some((row, paused)))
}

/// Removes the engagement with everything that belongs to it, and returns the storage keys of
/// its files.
pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<Vec<String>> {
    let mut tx = pool.begin().await?;
    let company = "SELECT company_id FROM engagements WHERE id = $1";
    let company: Option<Uuid> = sqlx::query_scalar(company)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(company) = company else {
        return Ok(Vec::new());
    };
    people::lock(&mut tx, company).await?;
    // No file can be added while this lock is held.
    sqlx::query("SELECT 1 FROM engagements WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut files: Vec<Uuid> = sqlx::query_scalar(
        "SELECT file_id FROM engagement_authorizations WHERE engagement_id = $1",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    files.extend(campaigns::delete_all(&mut tx, id).await?);
    sqlx::query("DELETE FROM engagements WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    people::drop_unused(&mut tx, company).await?;
    let keys =
        sqlx::query_scalar("DELETE FROM stored_files WHERE id = ANY($1) RETURNING storage_key")
            .bind(files)
            .fetch_all(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok(keys)
}

/// The accounts of the operators who look after an engagement.
pub async fn operators(pool: &PgPool, id: Uuid) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT m.user_id FROM company_members m \
         JOIN engagements e ON e.company_id = m.company_id JOIN users u ON u.id = m.user_id \
         WHERE e.id = $1 AND m.role = 'operator' AND u.is_active",
    )
    .bind(id)
    .fetch_all(pool)
    .await?)
}
