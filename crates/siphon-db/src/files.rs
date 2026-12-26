//! `stored_files`: what the encrypted file storage holds. The content is stored by its key.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct FileRow {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub uploaded_by: Option<Uuid>,
    /// `None` for files of SIPHON itself.
    pub company_id: Option<Uuid>,
    /// Sealed.
    pub name: Vec<u8>,
    pub content_type: String,
    pub size: i64,
    pub sha256: Vec<u8>,
    pub storage_key: String,
}

pub struct NewFile<'a> {
    pub uploaded_by: Option<Uuid>,
    pub company_id: Option<Uuid>,
    pub name: &'a [u8],
    pub content_type: &'a str,
    pub size: i64,
    pub sha256: &'a [u8],
    pub storage_key: &'a str,
}

pub async fn insert(pool: &PgPool, f: NewFile<'_>) -> DbResult<FileRow> {
    Ok(sqlx::query_as(
        "INSERT INTO stored_files \
         (id, uploaded_by, company_id, name, content_type, size, sha256, storage_key) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(f.uploaded_by)
    .bind(f.company_id)
    .bind(f.name)
    .bind(f.content_type)
    .bind(f.size)
    .bind(f.sha256)
    .bind(f.storage_key)
    .fetch_one(pool)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<FileRow>> {
    Ok(sqlx::query_as("SELECT * FROM stored_files WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// Removes the row and returns its storage key.
pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar("DELETE FROM stored_files WHERE id = $1 RETURNING storage_key")
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

/// The storage keys of all files.
pub async fn storage_keys(pool: &PgPool) -> DbResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT storage_key FROM stored_files")
        .fetch_all(pool)
        .await?)
}
