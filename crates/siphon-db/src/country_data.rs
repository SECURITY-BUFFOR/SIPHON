//! `country_data`: the uploaded file that takes the place of the built-in country data.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct CountryDataRow {
    pub file_id: Uuid,
    pub uploaded: DateTime<Utc>,
}

pub async fn get(pool: &PgPool) -> DbResult<Option<CountryDataRow>> {
    Ok(sqlx::query_as("SELECT file_id, uploaded FROM country_data")
        .fetch_optional(pool)
        .await?)
}

/// Uses this file from now on; `None` is the built-in data. Returns the file that was used before.
pub async fn replace(pool: &PgPool, new: Option<(Uuid, Uuid)>) -> DbResult<Option<Uuid>> {
    let mut tx = pool.begin().await?;
    // One after the other, also when there is no row yet.
    sqlx::query("LOCK TABLE country_data IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let before = sqlx::query_scalar("DELETE FROM country_data RETURNING file_id")
        .fetch_optional(&mut *tx)
        .await?;
    if let Some((file, by)) = new {
        sqlx::query("INSERT INTO country_data (file_id, uploaded_by) VALUES ($1, $2)")
            .bind(file)
            .bind(by)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(before)
}
