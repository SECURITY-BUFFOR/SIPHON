//! What people got to see before somebody corrected a page or the email of a campaign.

use serde::Deserialize;
use serde_json::{Value, json};
use siphon_db::campaigns as db;
use siphon_db::emails::{Attachment, EmailContent};
use uuid::Uuid;

use super::Campaign;
use crate::access::CompanyAccess;
use crate::files::{self, StoredFile};
use crate::pages::{File, Files};
use crate::{ApiError, AppContext, emails, preview, scenarios};

/// The oldest first. What people get now is not among them.
pub async fn versions(ctx: &AppContext, c: &Campaign) -> Result<Vec<Value>, ApiError> {
    let rows = db::versions(&ctx.db.pool, c.id).await?;
    let shown = rows
        .iter()
        .map(|v| json!({"number": v.number, "since": v.since, "until": v.until}));
    Ok(shown.collect())
}

/// One of them with its email and pages.
pub async fn version(ctx: &AppContext, c: &Campaign, number: i32) -> Result<Value, ApiError> {
    let found = db::version(&ctx.db.pool, c.id, number).await?;
    let (v, mut content) = found.ok_or_else(ApiError::not_found)?;
    content["number"] = json!(v.number);
    content["since"] = json!(v.since);
    content["until"] = json!(v.until);
    Ok(content)
}

pub async fn version_file(
    ctx: &AppContext,
    c: &Campaign,
    number: i32,
    file: Uuid,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    let pool = &ctx.db.pool;
    let all = db::versions(pool, c.id).await?;
    let version = all.iter().find(|v| v.number == number);
    let version = version.ok_or_else(ApiError::not_found)?;
    if !db::version_has(pool, version.id, file).await? {
        return Err(ApiError::not_found());
    }
    let file = files::get(ctx, file).await?;
    let data = files::read(ctx, &file).await?;
    Ok((file, data))
}

// ---- as people saw it ----

#[derive(Deserialize)]
struct Kept {
    email: Option<KeptEmail>,
    stages: Vec<KeptPage>,
}

#[derive(Deserialize)]
struct KeptEmail {
    subject: String,
    html: String,
    text: String,
    #[serde(default)]
    attachments: Vec<Attachment>,
    files: Vec<KeptFile>,
}

#[derive(Deserialize)]
struct KeptPage {
    id: Uuid,
    html: String,
    files: Vec<KeptFile>,
}

#[derive(Deserialize)]
struct KeptFile {
    id: Uuid,
    path: String,
}

async fn kept(ctx: &AppContext, c: &Campaign, number: i32) -> Result<Kept, ApiError> {
    let found = db::version(&ctx.db.pool, c.id, number).await?;
    let (_, content) = found.ok_or_else(ApiError::not_found)?;
    serde_json::from_value(content).map_err(ApiError::internal)
}

async fn read_all(ctx: &AppContext, kept: Vec<KeptFile>) -> Result<Files, ApiError> {
    let mut all = Files::new();
    for one in kept {
        let file = files::get(ctx, one.id).await?;
        let data = files::read(ctx, &file).await?;
        let content_type = file.content_type;
        all.insert(one.path, File { data, content_type });
    }
    Ok(all)
}

/// The email of a version as a made-up person would have got it.
pub async fn email_preview(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
    number: i32,
) -> Result<Value, ApiError> {
    let email = kept(ctx, c, number).await?.email;
    let email = email.ok_or_else(ApiError::not_found)?;
    let files = read_all(ctx, email.files).await?;
    let brand = scenarios::brand(ctx, &access.company).await?;
    let content = EmailContent {
        subject: email.subject,
        html: email.html,
        text: email.text,
        report: None,
        attachments: email.attachments,
    };
    emails::for_sample(content, files, brand).await
}

/// A page of a version as a made-up person would have seen it.
pub async fn page_preview(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
    number: i32,
    stage: Uuid,
) -> Result<Value, ApiError> {
    let mut stages = kept(ctx, c, number).await?.stages.into_iter();
    let page = stages.find(|s| s.id == stage);
    let page = page.ok_or_else(ApiError::not_found)?;
    let files = read_all(ctx, page.files).await?;
    let brand = scenarios::brand(ctx, &access.company).await?;
    let html = preview::for_sample(page.html, files, brand, None, preview::sample()).await?;
    Ok(json!({"html": html}))
}
