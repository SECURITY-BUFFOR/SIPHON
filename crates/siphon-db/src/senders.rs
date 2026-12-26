//! `senders`: mail servers from which campaigns are sent.

use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::emails::Header;

#[derive(Clone, Debug, FromRow)]
pub struct SenderRow {
    pub id: Uuid,
    pub company_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub fields: SenderFields,
}

#[derive(Clone, Debug, FromRow)]
pub struct SenderFields {
    pub name: String,
    pub host: String,
    pub port: i32,
    /// `starttls`, `tls` or `none`.
    pub encryption: String,
    /// Sealed.
    pub sign_in: Option<Vec<u8>>,
    pub authority: Option<String>,
    pub from_name: String,
    pub from_address: String,
    pub per_minute: i32,
    /// In every email.
    #[sqlx(json)]
    pub headers: Vec<Header>,
}

pub async fn insert(pool: &PgPool, company: Uuid, f: &SenderFields) -> DbResult<SenderRow> {
    Ok(sqlx::query_as(
        "INSERT INTO senders (id, company_id, name, host, port, encryption, sign_in, authority, \
         from_name, from_address, per_minute, headers) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(company)
    .bind(&f.name)
    .bind(&f.host)
    .bind(f.port)
    .bind(&f.encryption)
    .bind(&f.sign_in)
    .bind(&f.authority)
    .bind(&f.from_name)
    .bind(&f.from_address)
    .bind(f.per_minute)
    .bind(Json(&f.headers))
    .fetch_one(pool)
    .await?)
}

pub async fn list(pool: &PgPool, company: Uuid) -> DbResult<Vec<SenderRow>> {
    let sql = "SELECT * FROM senders WHERE company_id = $1 ORDER BY lower(name), id";
    Ok(sqlx::query_as(sql).bind(company).fetch_all(pool).await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<SenderRow>> {
    let sql = "SELECT * FROM senders WHERE id = $1";
    Ok(sqlx::query_as(sql).bind(id).fetch_optional(pool).await?)
}

pub async fn save(pool: &PgPool, id: Uuid, f: &SenderFields) -> DbResult<Option<SenderRow>> {
    Ok(sqlx::query_as(
        "UPDATE senders SET name = $2, host = $3, port = $4, encryption = $5, sign_in = $6, \
         authority = $7, from_name = $8, from_address = $9, per_minute = $10, headers = $11, \
         updated = now() \
         WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(&f.name)
    .bind(&f.host)
    .bind(f.port)
    .bind(&f.encryption)
    .bind(&f.sign_in)
    .bind(&f.authority)
    .bind(&f.from_name)
    .bind(&f.from_address)
    .bind(f.per_minute)
    .bind(Json(&f.headers))
    .fetch_optional(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    let sql = "DELETE FROM senders WHERE id = $1";
    let gone = sqlx::query(sql).bind(id).execute(pool).await?;
    Ok(gone.rows_affected() > 0)
}
