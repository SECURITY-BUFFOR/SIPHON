//! `blocks`: parts of pages and emails that somebody keeps to use them again.

use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::page_files::{self, Owner};
use crate::{DbError, DbResult};

#[derive(Clone, Debug, FromRow)]
pub struct BlockRow {
    pub id: Uuid,
    /// `None`: it is in the library.
    pub company_id: Option<Uuid>,
    /// `page`, `email` or `file`.
    pub kind: String,
    pub name: String,
    /// The kind of its element, such as `div` or `li`.
    pub tag: String,
}

pub struct NewBlock<'a> {
    pub company_id: Option<Uuid>,
    pub created_by: Uuid,
    pub kind: &'a str,
    pub name: &'a str,
    pub tag: &'a str,
    pub html: &'a str,
}

#[derive(Debug)]
pub enum Kept {
    Done(BlockRow),
    /// Another one has this name.
    Named,
    TooMany,
    /// The block or its company does not exist any more.
    Gone,
}

const COLUMNS: &str = "id, company_id, kind, name, tag";

/// Those of a company and those of the library.
pub async fn list(pool: &PgPool, company: Option<Uuid>, kind: &str) -> DbResult<Vec<BlockRow>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM blocks WHERE kind = $2 AND (company_id = $1 OR company_id IS NULL) \
         ORDER BY company_id IS NULL, lower(name), id"
    );
    Ok(sqlx::query_as(&sql)
        .bind(company)
        .bind(kind)
        .fetch_all(pool)
        .await?)
}

/// One that somebody of this company, or of the library, may use.
pub async fn get(pool: &PgPool, company: Option<Uuid>, id: Uuid) -> DbResult<Option<BlockRow>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM blocks WHERE id = $2 AND (company_id = $1 OR company_id IS NULL)"
    );
    Ok(sqlx::query_as(&sql)
        .bind(company)
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

pub async fn html(pool: &PgPool, id: Uuid) -> DbResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT html FROM blocks WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// With its stored files by their paths. `max`: how many the company or the library can have.
pub async fn insert(
    pool: &PgPool,
    new: &NewBlock<'_>,
    files: &[(String, Uuid)],
    max: i64,
) -> DbResult<Kept> {
    let mut tx = pool.begin().await?;
    // Nobody else adds one while they are counted.
    let place = match new.company_id {
        Some(id) => sqlx::query("SELECT 1 FROM companies WHERE id = $1 FOR NO KEY UPDATE").bind(id),
        None => sqlx::query("SELECT 1 FROM instance FOR NO KEY UPDATE"),
    };
    if place.fetch_optional(&mut *tx).await?.is_none() {
        return Ok(Kept::Gone);
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM blocks WHERE company_id IS NOT DISTINCT FROM $1")
            .bind(new.company_id)
            .fetch_one(&mut *tx)
            .await?;
    if count >= max {
        return Ok(Kept::TooMany);
    }
    let sql = format!(
        "INSERT INTO blocks (id, created_by, company_id, kind, name, tag, html) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {COLUMNS}"
    );
    let added = sqlx::query_as(&sql)
        .bind(Uuid::new_v4())
        .bind(new.created_by)
        .bind(new.company_id)
        .bind(new.kind)
        .bind(new.name)
        .bind(new.tag)
        .bind(new.html)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from);
    let row: BlockRow = match added {
        Err(e) if e.is_unique_violation() => return Ok(Kept::Named),
        added => added?,
    };
    page_files::add(&mut tx, Owner::Block(row.id), files).await?;
    tx.commit().await?;
    Ok(Kept::Done(row))
}

pub async fn rename(pool: &PgPool, id: Uuid, name: &str) -> DbResult<Kept> {
    let sql = format!("UPDATE blocks SET name = $2 WHERE id = $1 RETURNING {COLUMNS}");
    let renamed = sqlx::query_as(&sql)
        .bind(id)
        .bind(name)
        .fetch_optional(pool)
        .await
        .map_err(DbError::from);
    match renamed {
        Err(e) if e.is_unique_violation() => Ok(Kept::Named),
        renamed => Ok(renamed?.map_or(Kept::Gone, Kept::Done)),
    }
}

/// Returns the storage keys of its files; `None` when it is gone already.
pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<Option<Vec<String>>> {
    let mut tx = pool.begin().await?;
    let there = sqlx::query("SELECT 1 FROM blocks WHERE id = $1 FOR UPDATE").bind(id);
    if there.fetch_optional(&mut *tx).await?.is_none() {
        return Ok(None);
    }
    let keys = page_files::remove(&mut tx, Owner::Block(id)).await?;
    sqlx::query("DELETE FROM blocks WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(keys))
}
