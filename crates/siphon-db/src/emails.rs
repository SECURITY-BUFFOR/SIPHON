//! `scenario_emails`: with what a scenario begins.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::Json;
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

/// What kind of file comes with an email.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
    Html,
    Svg,
    /// An invitation for a calendar.
    Ics,
    /// Somebody made it themselves. It is one of the files of the email.
    Own,
}

/// A file that comes with an email. Everybody gets one of their own, with their link in it.
/// Every text can have placeholders.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Attachment {
    /// Agents tell with it which file was opened.
    pub id: Uuid,
    pub kind: AttachmentKind,
    /// Of the file.
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// What the link in it is called. Empty: it has none.
    #[serde(default)]
    pub button: String,
    /// It has a QR code with the link.
    #[serde(default)]
    pub qrcode: bool,
    /// It has the logo of the company.
    #[serde(default)]
    pub logo: bool,
    /// The path of a file that somebody made themselves.
    #[serde(default)]
    pub file: String,
    /// Of an invitation: so many working days after the email, when it begins, and how long it is.
    #[serde(default)]
    pub days: u16,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub minutes: u16,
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
    #[sqlx(json)]
    pub attachments: Vec<Attachment>,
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
        "INSERT INTO scenario_emails (id, scenario_id, subject, html, text, report, attachments) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (scenario_id) DO NOTHING RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(scenario)
    .bind(&c.subject)
    .bind(&c.html)
    .bind(&c.text)
    .bind(&c.report)
    .bind(Json(&c.attachments))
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

/// What becomes of the files of an email.
#[derive(Clone, Copy, Debug)]
pub enum FilesOfEmail<'a> {
    /// These take the place of all others.
    Replaced(&'a [(String, Uuid)]),
    /// All stay but those with these paths.
    Without(&'a [String]),
}

/// Saves over exactly this version. The storage keys of files that are gone come back. `None` when
/// there is another version by now.
pub async fn save(
    pool: &PgPool,
    id: Uuid,
    version: i32,
    c: &EmailContent,
    files: FilesOfEmail<'_>,
) -> DbResult<Option<(EmailRow, Vec<String>)>> {
    let mut tx = pool.begin().await?;
    let of = Owner::Email(id);
    change_around(&mut tx, of).await?;
    let row: Option<EmailRow> = sqlx::query_as(
        "UPDATE scenario_emails SET subject = $3, html = $4, text = $5, report = $6, \
         attachments = $7, version = version + 1, updated = now() WHERE id = $1 AND version = $2 RETURNING *",
    )
    .bind(id)
    .bind(version)
    .bind(&c.subject)
    .bind(&c.html)
    .bind(&c.text)
    .bind(&c.report)
    .bind(Json(&c.attachments))
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let keys = match files {
        FilesOfEmail::Replaced(files) => {
            let keys = page_files::remove(&mut tx, of).await?;
            page_files::add(&mut tx, of, files).await?;
            keys
        }
        FilesOfEmail::Without(paths) => page_files::remove_paths(&mut tx, of, paths).await?,
    };
    tx.commit().await?;
    Ok(Some((row, keys)))
}
