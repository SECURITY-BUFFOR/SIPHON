//! `axiom_codes` and `axiom_connections`: users of AXIOM and their accounts here.
//! `axiom_findings`: what they made there. `axiom_state`: whether AXIOM gets through to here.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct ConnectionRow {
    /// The user in AXIOM.
    pub axiom_user: Uuid,
    pub username: String,
    /// The account here.
    pub user_id: Uuid,
    pub since: DateTime<Utc>,
    pub last_used: DateTime<Utc>,
}

/// Stores the only code of an account.
pub async fn set_code(pool: &PgPool, user: Uuid, code: &str, minutes: i32) -> DbResult<()> {
    let sql = "INSERT INTO axiom_codes (user_id, code, until) \
               VALUES ($1, $2, now() + make_interval(mins => $3)) \
               ON CONFLICT (user_id) DO UPDATE SET code = excluded.code, until = excluded.until";
    sqlx::query(sql)
        .bind(user)
        .bind(code)
        .bind(minutes)
        .execute(pool)
        .await?;
    Ok(())
}

/// The account that was connected now, and the one from before.
#[derive(Clone, Copy, Debug)]
pub struct Connected {
    pub user_id: Uuid,
    pub before: Option<Uuid>,
}

/// Uses a code up and connects its account, if the code is valid and the account active.
pub async fn connect(
    pool: &PgPool,
    axiom_user: Uuid,
    username: &str,
    code: &str,
) -> DbResult<Option<Connected>> {
    let mut tx = pool.begin().await?;
    let sql = "DELETE FROM axiom_codes c USING users u \
               WHERE c.code = $1 AND c.until > now() AND u.id = c.user_id AND u.is_active \
               RETURNING c.user_id";
    let user: Option<Uuid> = sqlx::query_scalar(sql)
        .bind(code)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(user_id) = user else {
        return Ok(None);
    };
    let sql = "DELETE FROM axiom_connections WHERE axiom_user = $1 RETURNING user_id";
    let before = sqlx::query_scalar(sql)
        .bind(axiom_user)
        .fetch_optional(&mut *tx)
        .await?;
    // Two codes of the same person at the same moment: the later one counts.
    let sql = "INSERT INTO axiom_connections (axiom_user, username, user_id) VALUES ($1, $2, $3) \
               ON CONFLICT (axiom_user) DO UPDATE SET username = excluded.username, \
                   user_id = excluded.user_id, since = now(), last_used = now()";
    sqlx::query(sql)
        .bind(axiom_user)
        .bind(username)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(Connected { user_id, before }))
}

pub async fn find(pool: &PgPool, axiom_user: Uuid) -> DbResult<Option<ConnectionRow>> {
    let sql = "SELECT * FROM axiom_connections WHERE axiom_user = $1";
    Ok(sqlx::query_as(sql)
        .bind(axiom_user)
        .fetch_optional(pool)
        .await?)
}

/// Those of an account, the newest first.
pub async fn of_user(pool: &PgPool, user: Uuid) -> DbResult<Vec<ConnectionRow>> {
    let sql = "SELECT * FROM axiom_connections WHERE user_id = $1 ORDER BY since DESC, axiom_user";
    Ok(sqlx::query_as(sql).bind(user).fetch_all(pool).await?)
}

/// Notes that a connection is used, and what its user is called in AXIOM now.
pub async fn used(pool: &PgPool, axiom_user: Uuid, username: &str) -> DbResult<()> {
    let sql = "UPDATE axiom_connections SET last_used = now(), username = $2 WHERE axiom_user = $1";
    sqlx::query(sql)
        .bind(axiom_user)
        .bind(username)
        .execute(pool)
        .await?;
    Ok(())
}

/// Ends a connection. With `user` only if it leads to that account.
pub async fn disconnect(
    pool: &PgPool,
    axiom_user: Uuid,
    user: Option<Uuid>,
) -> DbResult<Option<ConnectionRow>> {
    let sql = "DELETE FROM axiom_connections \
               WHERE axiom_user = $1 AND ($2::uuid IS NULL OR user_id = $2) RETURNING *";
    Ok(sqlx::query_as(sql)
        .bind(axiom_user)
        .bind(user)
        .fetch_optional(pool)
        .await?)
}

/// A finding in a project of AXIOM.
#[derive(Clone, Debug, FromRow)]
pub struct FindingRow {
    pub project: Uuid,
    pub finding: Uuid,
    pub engagement_id: Uuid,
    pub key: String,
    pub created: DateTime<Utc>,
}

/// Notes a finding. `false` when it was noted before.
pub async fn add_finding(
    pool: &PgPool,
    project: Uuid,
    finding: Uuid,
    engagement: Uuid,
    key: &str,
) -> DbResult<bool> {
    let sql = "INSERT INTO axiom_findings (project, finding, engagement_id, key) \
               VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING";
    let done = sqlx::query(sql)
        .bind(project)
        .bind(finding)
        .bind(engagement)
        .bind(key)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Those in a project, the newest first, as far as the account has a role in their company.
pub async fn findings(pool: &PgPool, project: Uuid, user: Uuid) -> DbResult<Vec<FindingRow>> {
    let sql = "SELECT f.* FROM axiom_findings f JOIN engagements e ON e.id = f.engagement_id \
               WHERE f.project = $1 AND e.company_id IN \
                   (SELECT company_id FROM company_members WHERE user_id = $2) \
               ORDER BY f.created DESC, f.finding";
    let rows = sqlx::query_as(sql).bind(project).bind(user);
    Ok(rows.fetch_all(pool).await?)
}

/// How the last requests of AXIOM went.
#[derive(Clone, Debug, Default, FromRow)]
pub struct StateRow {
    /// The last one that was in order, to the minute.
    pub last_call: Option<DateTime<Utc>>,
    pub problem: Option<String>,
    pub problem_at: Option<DateTime<Utc>>,
}

/// Notes a request that was in order, at most once a minute.
pub async fn called(pool: &PgPool) -> DbResult<()> {
    let sql = "INSERT INTO axiom_state (last_call) VALUES (now()) \
               ON CONFLICT (only_one) DO UPDATE \
               SET last_call = now(), problem = NULL, problem_at = NULL \
               WHERE axiom_state.problem IS NOT NULL OR axiom_state.last_call IS NULL \
                   OR axiom_state.last_call < now() - interval '1 minute'";
    sqlx::query(sql).execute(pool).await?;
    Ok(())
}

/// Notes why a request was refused, the same reason at most once a minute.
pub async fn refused(pool: &PgPool, why: &str) -> DbResult<()> {
    let sql = "INSERT INTO axiom_state (problem, problem_at) VALUES ($1, now()) \
               ON CONFLICT (only_one) DO UPDATE SET problem = $1, problem_at = now() \
               WHERE axiom_state.problem IS DISTINCT FROM $1 \
                   OR axiom_state.problem_at < now() - interval '1 minute'";
    sqlx::query(sql).bind(why).execute(pool).await?;
    Ok(())
}

pub async fn state(pool: &PgPool) -> DbResult<StateRow> {
    let sql = "SELECT last_call, problem, problem_at FROM axiom_state";
    let row = sqlx::query_as(sql).fetch_optional(pool).await?;
    Ok(row.unwrap_or_default())
}

pub async fn forget_state(pool: &PgPool) -> DbResult<()> {
    sqlx::query("DELETE FROM axiom_state").execute(pool).await?;
    Ok(())
}
