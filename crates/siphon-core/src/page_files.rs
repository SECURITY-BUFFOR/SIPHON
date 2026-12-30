//! Files of the pages and emails of scenarios, and of parts of them: images, styles, fonts.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use siphon_db::page_files::{AddFiles, FileLimits, FileRow, PutFile};
use uuid::Uuid;

pub use siphon_db::page_files::{InPlaceOf, Owner};

use crate::attachments;
use crate::files::{self, StoredFile};
use crate::input::Input;
use crate::pages::{self, FILE_MAX, FILES_MAX, File, Files, Kind, View, megabytes};
use crate::scenarios::{Place, aside};
use crate::{ApiError, AppContext};

/// What the owner of files is, and what it is for whoever looks at it.
fn kind(of: Owner) -> (Kind, View) {
    match of {
        Owner::Stage(_) | Owner::Block(_) => (Kind::Page, View::Page),
        Owner::Email(_) => (Kind::Email, View::Email),
    }
}

fn limits(kind: Kind) -> FileLimits {
    FileLimits {
        count: FILES_MAX as i64,
        bytes: kind.files_size_max() as i64,
    }
}

fn too_many() -> String {
    format!("Up to {FILES_MAX} files are possible here.")
}

fn too_large(kind: Kind) -> String {
    format!(
        "The files of this {} can have up to {} together. Make them smaller.",
        kind.name(),
        megabytes(kind.files_size_max())
    )
}

/// The files by their paths, with what tells one content from another.
pub(crate) async fn contents(
    ctx: &AppContext,
    of: Owner,
) -> Result<BTreeMap<String, Vec<u8>>, ApiError> {
    let rows = siphon_db::page_files::list(&ctx.db.pool, of).await?;
    Ok(rows.into_iter().map(|f| (f.path, f.sha256)).collect())
}

pub(crate) async fn read_all(ctx: &AppContext, of: Owner) -> Result<Files, ApiError> {
    read_without(ctx, of, None).await
}

/// `{path: text}` of the styles and drawings that somebody is changing and has not saved yet.
pub(crate) fn unsaved(input: &mut Input) -> BTreeMap<String, String> {
    let message = "This must be the texts of styles by their paths.";
    let styles: BTreeMap<String, String> = input.json("styles", message).unwrap_or_default();
    if styles.values().any(|text| text.len() > FILE_MAX) {
        let max = megabytes(FILE_MAX);
        input.error("styles", format!("A file can have up to {max}."));
    }
    styles
}

/// Only those that the page has: other files say nothing about how it looks, or are no text.
pub(crate) fn replace_styles(files: &mut Files, styles: BTreeMap<String, String>) {
    for (path, text) in styles {
        let file = files
            .get_mut(&path)
            .filter(|f| ["text/css", "image/svg+xml"].contains(&f.content_type.as_str()));
        if let Some(file) = file {
            *file = pages::file(&path, text.into_bytes());
        }
    }
}

/// How often the files are read when somebody replaces one of them meanwhile.
const READS: usize = 5;

/// One that is replaced is not needed, and may be lost.
async fn read_without(
    ctx: &AppContext,
    of: Owner,
    without: Option<&str>,
) -> Result<Files, ApiError> {
    let list = async || {
        let mut rows = siphon_db::page_files::list(&ctx.db.pool, of).await?;
        rows.retain(|row| without != Some(row.path.as_str()));
        Ok::<_, ApiError>(rows)
    };
    let mut rows = list().await?;
    let mut reads = 1;
    loop {
        let error = match read_rows(ctx, &rows).await {
            Ok(all) => return Ok(all),
            Err(e) => e,
        };
        // A file that is not there any more is no failure when another one took its place.
        let now = list().await?;
        let same = now
            .iter()
            .map(|r| r.file_id)
            .eq(rows.iter().map(|r| r.file_id));
        if same || reads == READS {
            return Err(error);
        }
        rows = now;
        reads += 1;
    }
}

async fn read_rows(ctx: &AppContext, rows: &[FileRow]) -> Result<Files, ApiError> {
    let mut all = Files::new();
    for row in rows {
        let file = files::get(ctx, row.file_id).await?;
        // The reason is in the log.
        let data = files::read(ctx, &file).await.map_err(|e| {
            let text = format!("The file {} cannot be read. Upload it again.", row.path);
            ApiError::new(e.status, text, "error")
        })?;
        let content = File {
            data,
            content_type: file.content_type,
        };
        all.insert(row.path.clone(), content);
    }
    Ok(all)
}

/// Encrypts and stores files. When one fails, none is left.
pub(crate) async fn store(
    ctx: &AppContext,
    place: &Place,
    all: &Files,
) -> Result<Vec<(String, Uuid)>, ApiError> {
    let mut stored = Vec::new();
    for (path, file) in all {
        let by = Some(place.caller().id());
        let company = place.company_id();
        match files::store(ctx, company, by, path, &file.content_type, &file.data).await {
            Ok(file) => stored.push((path.clone(), file.id)),
            Err(e) => {
                drop_stored(ctx, &stored).await;
                return Err(e);
            }
        }
    }
    Ok(stored)
}

/// Removes files that were stored for a change that did not happen.
pub(crate) async fn drop_stored(ctx: &AppContext, stored: &[(String, Uuid)]) {
    for (_, id) in stored {
        if let Err(e) = files::remove(ctx, *id).await {
            tracing::warn!("file {id} not removed: {}", e.message());
        }
    }
}

fn to_json(f: &FileRow) -> Value {
    json!({"id": f.id, "path": f.path, "content_type": f.content_type, "size": f.size})
}

pub async fn list(ctx: &AppContext, of: Owner) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::page_files::list(&ctx.db.pool, of).await?;
    Ok(rows.iter().map(to_json).collect())
}

async fn row(ctx: &AppContext, of: Owner, id: Uuid) -> Result<FileRow, ApiError> {
    let rows = siphon_db::page_files::list(&ctx.db.pool, of).await?;
    let row = rows.into_iter().find(|f| f.id == id);
    row.ok_or_else(ApiError::not_found)
}

pub async fn read(
    ctx: &AppContext,
    of: Owner,
    id: Uuid,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    let row = row(ctx, of, id).await?;
    let file = files::get(ctx, row.file_id).await?;
    let data = files::read(ctx, &file).await?;
    Ok((file, data))
}

pub struct NewFile {
    /// As the page has it.
    pub address: String,
    pub replaces: InPlaceOf,
    pub data: Vec<u8>,
}

/// Adds a file to a page or email with this HTML, in place of the one that is there. Returns its
/// path and how the API shows it.
pub(crate) async fn put(
    ctx: &AppContext,
    place: &Place,
    of: Owner,
    html: String,
    new: NewFile,
) -> Result<(String, Value), ApiError> {
    let (kind, view) = kind(of);
    let path = pages::file_path(&new.address).ok_or_else(|| {
        let text = format!(
            "Enter the address as the {} has it, such as img/logo.png.",
            kind.name()
        );
        ApiError::field("path", text)
    })?;
    // Whoever takes the last rule out of a style leaves an empty one, and a new script begins so.
    let may_be_empty = ["text/css", "text/javascript"];
    if new.data.is_empty() && !may_be_empty.contains(&pages::import::content_type(&path, &[])) {
        return Err(ApiError::field("file", "This file is empty."));
    }
    let max = kind.file_max(&path);
    if new.data.len() > max {
        let text = format!("A file can have up to {}.", megabytes(max));
        return Err(ApiError::field("file", text));
    }
    if kind == Kind::Email && attachments::is_own(&path) {
        let (name, data) = (path.clone(), new.data.clone());
        let looked = aside(move || attachments::look_into(&name, &data)).await?;
        looked.map_err(|e| ApiError::field("file", e.message()))?;
    }
    let one: Files = [(path.clone(), pages::file(&path, new.data))].into();
    let brand = place.brand(ctx).await?;
    let mut all = read_without(ctx, of, Some(&path)).await?;
    all.extend(one.clone());
    let finished = aside(move || pages::render(&html, &all, &brand, view)).await?;
    finished.map_err(|e| ApiError::field("file", e.message()))?;
    let stored = store(ctx, place, &one).await?;
    let limits = limits(kind);
    let mut result = Err(ApiError::not_found());
    for (path, file) in &stored {
        let put = siphon_db::page_files::put(&ctx.db.pool, of, path, *file, new.replaces, limits);
        result = match put.await {
            Ok(PutFile::Done(row, old)) => Ok((row, old)),
            Ok(PutFile::Changed) => Err(ApiError::conflict(
                "Somebody changed this file meanwhile. Copy your changes, then load it again.",
            )),
            Ok(PutFile::Taken) => {
                let text = "There is a file with this name already.";
                Err(ApiError::field("path", text))
            }
            Ok(PutFile::TooMany) => Err(ApiError::field("file", too_many())),
            Ok(PutFile::TooLarge(_)) => Err(ApiError::field("file", too_large(kind))),
            Ok(PutFile::Gone) => Err(ApiError::not_found()),
            Err(e) => Err(e.into()),
        };
    }
    let (row, old) = match result {
        Ok(done) => done,
        Err(e) => {
            drop_stored(ctx, &stored).await;
            return Err(e);
        }
    };
    files::remove_content(ctx, &old).await;
    Ok((path, to_json(&row)))
}

/// Adds files to a page or email that will have this HTML: all of them or none.
pub(crate) async fn add(
    ctx: &AppContext,
    place: &Place,
    of: Owner,
    html: String,
    new: Files,
) -> Result<(), ApiError> {
    let (kind, view) = kind(of);
    let brand = place.brand(ctx).await?;
    let mut all = read_all(ctx, of).await?;
    all.extend(new.clone());
    aside(move || pages::render(&html, &all, &brand, view)).await??;
    let stored = store(ctx, place, &new).await?;
    let added = siphon_db::page_files::add_all(&ctx.db.pool, of, &stored, limits(kind)).await;
    let refused = match added {
        Ok(AddFiles::Done(spare)) => {
            let spare = stored.into_iter().filter(|(_, id)| spare.contains(id));
            drop_stored(ctx, &spare.collect::<Vec<_>>()).await;
            return Ok(());
        }
        Ok(AddFiles::Changed) => {
            ApiError::conflict("Somebody changed the files here in the same moment. Try again.")
        }
        Ok(AddFiles::TooMany) => ApiError::bad_request(too_many()),
        Ok(AddFiles::TooLarge) => ApiError::bad_request(too_large(kind)),
        Ok(AddFiles::Gone) => ApiError::not_found(),
        Err(e) => e.into(),
    };
    drop_stored(ctx, &stored).await;
    Err(refused)
}

/// Returns the path that is free now.
pub(crate) async fn remove(ctx: &AppContext, of: Owner, id: Uuid) -> Result<String, ApiError> {
    let row = row(ctx, of, id).await?;
    let keys = siphon_db::page_files::take(&ctx.db.pool, of, row.id).await?;
    files::remove_content(ctx, &keys).await;
    Ok(row.path)
}
