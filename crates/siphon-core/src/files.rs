//! Uploaded files: the encrypted content in the storage folder, everything else in the database.

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use siphon_db::files::{FileRow, NewFile};
use uuid::Uuid;

use crate::storage::{Storage, StorageError};
use crate::{ApiError, AppContext};

#[derive(Clone, Debug)]
pub struct StoredFile {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub uploaded_by: Option<Uuid>,
    /// `None` for files of SIPHON itself.
    pub company_id: Option<Uuid>,
    pub name: String,
    pub content_type: String,
    pub size: i64,
    pub sha256: Vec<u8>,
    storage_key: String,
}

impl From<StorageError> for ApiError {
    fn from(e: StorageError) -> Self {
        Self::internal(e)
    }
}

fn open_row(ctx: &AppContext, r: FileRow) -> Result<StoredFile, ApiError> {
    Ok(StoredFile {
        id: r.id,
        created: r.created,
        uploaded_by: r.uploaded_by,
        company_id: r.company_id,
        name: ctx.cipher.dec_str(&r.name)?,
        content_type: r.content_type,
        size: r.size,
        sha256: r.sha256,
        storage_key: r.storage_key,
    })
}

/// A name people can safely download: without folders, control characters and the marks that
/// turn the direction of text around (they can hide the real ending).
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let turns = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let kept: String = last
        .chars()
        .filter(|c| !c.is_control() && !turns(*c))
        .take(200)
        .collect();
    match kept.trim() {
        "" | "." | ".." => "file".to_string(),
        name => name.to_string(),
    }
}

/// Encrypts and stores a file.
pub async fn store(
    ctx: &AppContext,
    company_id: impl Into<Option<Uuid>>,
    uploaded_by: Option<Uuid>,
    name: &str,
    content_type: &str,
    data: &[u8],
) -> Result<StoredFile, ApiError> {
    let sealed_name = ctx.cipher.enc_str(&clean_name(name))?;
    let storage_key = Storage::new_key();
    ctx.files.put(&storage_key, data).await?;
    let row = siphon_db::files::insert(
        &ctx.db.pool,
        NewFile {
            uploaded_by,
            company_id: company_id.into(),
            name: &sealed_name,
            content_type,
            size: data.len() as i64,
            sha256: &Sha256::digest(data),
            storage_key: &storage_key,
        },
    )
    .await;
    match row {
        Ok(row) => open_row(ctx, row),
        Err(e) => {
            remove_content(ctx, &[storage_key]).await;
            Err(e.into())
        }
    }
}

pub async fn get(ctx: &AppContext, id: Uuid) -> Result<StoredFile, ApiError> {
    let row = siphon_db::files::get(&ctx.db.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    open_row(ctx, row)
}

/// The content. Fails when it is not what was uploaded.
pub async fn read(ctx: &AppContext, file: &StoredFile) -> Result<Vec<u8>, ApiError> {
    let data = ctx.files.get(&file.storage_key).await?;
    if Sha256::digest(&data)[..] != file.sha256[..] {
        return Err(ApiError::internal(format!(
            "file {} is not the one that was uploaded",
            file.id
        )));
    }
    Ok(data)
}

pub async fn remove(ctx: &AppContext, id: Uuid) -> Result<(), ApiError> {
    if let Some(key) = siphon_db::files::delete(&ctx.db.pool, id).await? {
        remove_content(ctx, &[key]).await;
    }
    Ok(())
}

/// How many files there should be, and the storage keys of those that are not in the storage
/// folder.
pub async fn missing(ctx: &AppContext) -> Result<(usize, Vec<String>), ApiError> {
    let keys = siphon_db::files::storage_keys(&ctx.db.pool).await?;
    let storage = ctx.files.clone();
    tokio::task::spawn_blocking(move || {
        let there = |key: &String| storage.path(key).is_ok_and(|path| path.is_file());
        let total = keys.len();
        (total, keys.into_iter().filter(|key| !there(key)).collect())
    })
    .await
    .map_err(ApiError::internal)
}

/// Removes contents whose rows are gone already. A failure leaves an unreadable file behind,
/// which harms nobody, so it is only logged.
pub async fn remove_content(ctx: &AppContext, keys: &[String]) {
    for key in keys {
        if let Err(e) = ctx.files.delete(key).await {
            tracing::warn!("file {key} not removed: {e}");
        }
    }
}
