//! `services`: what a company runs and a stage can imitate.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct ServiceRow {
    pub id: Uuid,
    pub company_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub fields: ServiceFields,
}

/// What people fill in.
#[derive(Clone, Debug, Default, PartialEq, Eq, FromRow)]
pub struct ServiceFields {
    pub name: String,
    pub kind: String,
    pub username_pattern: String,
    pub min_password_length: Option<i32>,
}

pub async fn insert(pool: &PgPool, company: Uuid, f: &ServiceFields) -> DbResult<ServiceRow> {
    Ok(sqlx::query_as(
        "INSERT INTO services (id, company_id, name, kind, username_pattern, min_password_length) \
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(company)
    .bind(&f.name)
    .bind(&f.kind)
    .bind(&f.username_pattern)
    .bind(f.min_password_length)
    .fetch_one(pool)
    .await?)
}

pub async fn list(pool: &PgPool, company: Uuid) -> DbResult<Vec<ServiceRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM services WHERE company_id = $1 ORDER BY lower(name), id")
            .bind(company)
            .fetch_all(pool)
            .await?,
    )
}

pub async fn get(pool: &PgPool, company: Uuid, id: Uuid) -> DbResult<Option<ServiceRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM services WHERE company_id = $1 AND id = $2")
            .bind(company)
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn save(pool: &PgPool, id: Uuid, f: &ServiceFields) -> DbResult<Option<ServiceRow>> {
    Ok(sqlx::query_as(
        "UPDATE services SET name = $2, kind = $3, username_pattern = $4, \
         min_password_length = $5, updated = now() WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(&f.name)
    .bind(&f.kind)
    .bind(&f.username_pattern)
    .bind(f.min_password_length)
    .fetch_optional(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    Ok(sqlx::query("DELETE FROM services WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}
