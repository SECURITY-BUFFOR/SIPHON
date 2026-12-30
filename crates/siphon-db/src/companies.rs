//! `companies` and `company_members`.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct CompanyRow {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub fields: CompanyFields,
    pub logo_file_id: Option<Uuid>,
}

/// What people fill in.
#[derive(Clone, Debug, Default, PartialEq, Eq, FromRow)]
pub struct CompanyFields {
    pub name: String,
    pub colour: String,
    pub support_address: String,
    pub time_zone: String,
}

/// Insert, with the roles of whoever creates it; a name used already is reported as a unique
/// violation.
pub async fn insert(
    pool: &PgPool,
    f: &CompanyFields,
    creator: Uuid,
    roles: &[&str],
) -> DbResult<CompanyRow> {
    let mut tx = pool.begin().await?;
    let row: CompanyRow = sqlx::query_as(
        "INSERT INTO companies (id, name, colour, support_address, time_zone) \
         VALUES ($1, $2, $3, $4, $5) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(&f.name)
    .bind(&f.colour)
    .bind(&f.support_address)
    .bind(&f.time_zone)
    .fetch_one(&mut *tx)
    .await?;
    give_roles(&mut tx, row.id, creator, roles).await?;
    tx.commit().await?;
    Ok(row)
}

async fn give_roles(
    conn: &mut PgConnection,
    company: Uuid,
    user: Uuid,
    roles: &[&str],
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO company_members (company_id, user_id, role) SELECT $1, $2, unnest($3::text[])",
    )
    .bind(company)
    .bind(user)
    .bind(roles)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<CompanyRow>> {
    Ok(sqlx::query_as("SELECT * FROM companies WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// By name, `limit + 1` rows. With `member` only companies where that account has a role.
pub async fn list(
    pool: &PgPool,
    member: Option<Uuid>,
    search: &str,
    offset: i64,
    limit: i64,
) -> DbResult<Vec<CompanyRow>> {
    Ok(sqlx::query_as(
        "SELECT c.* FROM companies c \
         WHERE ($1::uuid IS NULL OR EXISTS (SELECT 1 FROM company_members m \
                WHERE m.company_id = c.id AND m.user_id = $1)) \
           AND position(lower($2) IN lower(c.name)) > 0 \
         ORDER BY lower(c.name), c.id OFFSET $3 LIMIT $4",
    )
    .bind(member)
    .bind(search)
    .bind(offset)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?)
}

/// Update; a name used already is reported as a unique violation.
pub async fn save(pool: &PgPool, id: Uuid, f: &CompanyFields) -> DbResult<Option<CompanyRow>> {
    Ok(sqlx::query_as(
        "UPDATE companies SET name = $2, colour = $3, support_address = $4, time_zone = $5, \
         updated = now() WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(&f.name)
    .bind(&f.colour)
    .bind(&f.support_address)
    .bind(&f.time_zone)
    .fetch_optional(pool)
    .await?)
}

/// Sets the logo and returns the company with the logo it had before.
pub async fn set_logo(
    pool: &PgPool,
    id: Uuid,
    file: Uuid,
) -> DbResult<Option<(CompanyRow, Option<Uuid>)>> {
    let mut tx = pool.begin().await?;
    let old: Option<Option<Uuid>> =
        sqlx::query_scalar("SELECT logo_file_id FROM companies WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(old) = old else { return Ok(None) };
    let row = sqlx::query_as(
        "UPDATE companies SET logo_file_id = $2, updated = now() WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(file)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some((row, old)))
}

/// Removes the company and returns the storage keys of its files.
pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<Vec<String>> {
    let mut tx = pool.begin().await?;
    // No file can be added while this lock is held.
    sqlx::query("SELECT 1 FROM companies WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let keys = sqlx::query_scalar("SELECT storage_key FROM stored_files WHERE company_id = $1")
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM companies WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(keys)
}

/// The roles of one account in one company.
pub async fn roles(pool: &PgPool, company: Uuid, user: Uuid) -> DbResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT role FROM company_members WHERE company_id = $1 AND user_id = $2 ORDER BY role",
    )
    .bind(company)
    .bind(user)
    .fetch_all(pool)
    .await?)
}

/// Whether somebody has this role in any company.
pub async fn has_role(pool: &PgPool, user: Uuid, role: &str) -> DbResult<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM company_members WHERE user_id = $1 AND role = $2)";
    let found = sqlx::query_scalar(sql).bind(user).bind(role);
    Ok(found.fetch_one(pool).await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct MemberRow {
    pub user_id: Uuid,
    pub roles: Vec<String>,
}

/// Everybody with a role in the company, by username.
pub async fn members(pool: &PgPool, company: Uuid) -> DbResult<Vec<MemberRow>> {
    Ok(sqlx::query_as(
        "SELECT m.user_id, array_agg(m.role ORDER BY m.role) AS roles \
         FROM company_members m JOIN users u ON u.id = m.user_id \
         WHERE m.company_id = $1 GROUP BY m.user_id, u.username ORDER BY lower(u.username)",
    )
    .bind(company)
    .fetch_all(pool)
    .await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct MembershipRow {
    pub company_id: Uuid,
    pub name: String,
    pub roles: Vec<String>,
}

/// Active accounts without a role in the company whose names have this text in them, by username.
pub async fn others(pool: &PgPool, company: Uuid, text: &str, limit: i64) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT u.id FROM users u \
         WHERE u.is_active \
           AND position(lower($2) IN lower(concat_ws(' ', u.username, u.first_name, u.last_name))) > 0 \
           AND NOT EXISTS (SELECT 1 FROM company_members m \
                           WHERE m.company_id = $1 AND m.user_id = u.id) \
         ORDER BY lower(u.username) LIMIT $3",
    )
    .bind(company)
    .bind(text)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// Every company where the account has a role, by name.
pub async fn memberships(pool: &PgPool, user: Uuid) -> DbResult<Vec<MembershipRow>> {
    Ok(sqlx::query_as(
        "SELECT m.company_id, c.name, array_agg(m.role ORDER BY m.role) AS roles \
         FROM company_members m JOIN companies c ON c.id = m.company_id \
         WHERE m.user_id = $1 GROUP BY m.company_id, c.name ORDER BY lower(c.name)",
    )
    .bind(user)
    .fetch_all(pool)
    .await?)
}

/// Replaces the roles of one account in one company.
pub async fn set_roles(pool: &PgPool, company: Uuid, user: Uuid, roles: &[&str]) -> DbResult<()> {
    let mut tx = pool.begin().await?;
    // One change after the other.
    sqlx::query("SELECT 1 FROM companies WHERE id = $1 FOR UPDATE")
        .bind(company)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM company_members WHERE company_id = $1 AND user_id = $2")
        .bind(company)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    give_roles(&mut tx, company, user, roles).await?;
    tx.commit().await?;
    Ok(())
}
