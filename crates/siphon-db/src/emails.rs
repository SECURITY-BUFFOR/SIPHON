//! `scenario_emails`: with what a scenario begins.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::page_files::{self, Owner};
use crate::scenarios::{change, change_around};

/// A line in front of an email.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, FromRow)]
pub struct EmailRow {
    pub id: Uuid,
    pub scenario_id: Uuid,
    pub version: i32,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub content: EmailContent,
}

/// What people change.
#[derive(Clone, Debug, Default, PartialEq, FromRow)]
pub struct EmailContent {
    pub subject: String,
    pub html: String,
    /// Empty when it is made from the HTML.
    pub text: String,
    pub report: Option<Value>,
}

pub async fn of(pool: &PgPool, scenario: Uuid) -> DbResult<Option<EmailRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM scenario_emails WHERE scenario_id = $1")
            .bind(scenario)
            .fetch_optional(pool)
            .await?,
    )
}

pub(crate) async fn add(
    tx: &mut PgConnection,
    scenario: Uuid,
    c: &EmailContent,
) -> DbResult<Option<EmailRow>> {
    Ok(sqlx::query_as(
        "INSERT INTO scenario_emails (id, scenario_id, subject, html, text, report) \
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (scenario_id) DO NOTHING RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(scenario)
    .bind(&c.subject)
    .bind(&c.html)
    .bind(&c.text)
    .bind(&c.report)
    .fetch_optional(tx)
    .await?)
}

/// The first email of a scenario. `None` when there is one already, or no such scenario.
pub async fn insert(
    pool: &PgPool,
    scenario: Uuid,
    c: &EmailContent,
    files: &[(String, Uuid)],
) -> DbResult<Option<EmailRow>> {
    let mut tx = pool.begin().await?;
    if !change(&mut tx, scenario).await? {
        return Ok(None);
    }
    let Some(row) = add(&mut tx, scenario, c).await? else {
        return Ok(None);
    };
    page_files::add(&mut tx, Owner::Email(row.id), files).await?;
    tx.commit().await?;
    Ok(Some(row))
}

/// Saves over exactly this version. `files` replace those that were there, whose storage keys
/// come back. `None` when there is another version by now.
pub async fn save(
    pool: &PgPool,
    id: Uuid,
    version: i32,
    c: &EmailContent,
    files: Option<&[(String, Uuid)]>,
) -> DbResult<Option<(EmailRow, Vec<String>)>> {
    let mut tx = pool.begin().await?;
    let of = Owner::Email(id);
    change_around(&mut tx, of).await?;
    let row: Option<EmailRow> = sqlx::query_as(
        "UPDATE scenario_emails SET subject = $3, html = $4, text = $5, report = $6, \
         version = version + 1, updated = now() WHERE id = $1 AND version = $2 RETURNING *",
    )
    .bind(id)
    .bind(version)
    .bind(&c.subject)
    .bind(&c.html)
    .bind(&c.text)
    .bind(&c.report)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let mut keys = Vec::new();
    if let Some(files) = files {
        keys = page_files::remove(&mut tx, of).await?;
        page_files::add(&mut tx, of, files).await?;
    }
    tx.commit().await?;
    Ok(Some((row, keys)))
}
