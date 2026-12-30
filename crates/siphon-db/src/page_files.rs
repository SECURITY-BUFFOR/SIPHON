//! `stage_files`, `email_files` and `block_files`: what pages, emails and parts of them show.

use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::scenarios::change_around;

/// What a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Stage(Uuid),
    Email(Uuid),
    Block(Uuid),
}

impl Owner {
    pub fn id(self) -> Uuid {
        match self {
            Self::Stage(id) | Self::Email(id) | Self::Block(id) => id,
        }
    }

    /// Where the owner itself is.
    pub(crate) fn table(self) -> &'static str {
        match self {
            Self::Stage(_) => "stages",
            Self::Email(_) => "scenario_emails",
            Self::Block(_) => "blocks",
        }
    }

    /// Where its files are, and the column with its id.
    fn files(self) -> (&'static str, &'static str) {
        match self {
            Self::Stage(_) => ("stage_files", "stage_id"),
            Self::Email(_) => ("email_files", "email_id"),
            Self::Block(_) => ("block_files", "block_id"),
        }
    }
}

#[derive(Clone, Debug, FromRow)]
pub struct FileRow {
    pub id: Uuid,
    pub path: String,
    pub file_id: Uuid,
    pub content_type: String,
    pub size: i64,
    pub sha256: Vec<u8>,
}

/// Limits for all files of one owner.
#[derive(Clone, Copy, Debug)]
pub struct FileLimits {
    pub count: i64,
    pub bytes: i64,
}

/// What a file may take the place of.
#[derive(Clone, Copy, Debug)]
pub enum InPlaceOf {
    /// Whatever has its path.
    Any,
    /// This one, if it is still there.
    This(Uuid),
    /// Nothing: its path must be free.
    Nothing,
}

#[derive(Debug)]
pub enum PutFile {
    /// With the storage key of the file that was there before, if it is gone.
    Done(FileRow, Vec<String>),
    /// The file to replace is another one by now.
    Changed,
    /// There is a file already where a new one was to be.
    Taken,
    TooMany,
    /// That many bytes all files would have.
    TooLarge(i64),
    /// The owner does not exist.
    Gone,
}

#[derive(Debug)]
pub enum AddFiles {
    /// With the stored files that are not needed: the same ones were there already.
    Done(Vec<Uuid>),
    /// Another file has the path of one of them by now.
    Changed,
    TooMany,
    TooLarge,
    Gone,
}

fn too_large(files: &[FileRow], limits: FileLimits) -> Option<i64> {
    let bytes = files.iter().map(|f| f.size).sum();
    (bytes > limits.bytes).then_some(bytes)
}

fn too_many(files: &[FileRow], limits: FileLimits) -> bool {
    i64::try_from(files.len()).unwrap_or(i64::MAX) > limits.count
}

async fn all(db: impl sqlx::PgExecutor<'_>, of: Owner) -> DbResult<Vec<FileRow>> {
    let (table, column) = of.files();
    let sql = format!(
        "SELECT f.id, f.path, f.file_id, s.content_type, s.size, s.sha256 \
         FROM {table} f JOIN stored_files s ON s.id = f.file_id \
         WHERE f.{column} = $1 ORDER BY f.path"
    );
    Ok(sqlx::query_as(&sql).bind(of.id()).fetch_all(db).await?)
}

/// The files by their path.
pub async fn list(pool: &PgPool, of: Owner) -> DbResult<Vec<FileRow>> {
    all(pool, of).await
}

/// Forgets stored files that no page or email has any more, and returns their storage keys. Those
/// that people got to see in a campaign stay.
pub(crate) async fn forget(tx: &mut PgConnection, files: &[Uuid]) -> DbResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "DELETE FROM stored_files s WHERE s.id = ANY($1) AND NOT EXISTS \
         (SELECT 1 FROM campaign_version_files v WHERE v.file_id = s.id) RETURNING s.storage_key",
    )
    .bind(files)
    .fetch_all(tx)
    .await?)
}

/// Removes all files and returns the storage keys of those that are gone.
pub(crate) async fn remove(tx: &mut PgConnection, of: Owner) -> DbResult<Vec<String>> {
    let (table, column) = of.files();
    let sql = format!("DELETE FROM {table} WHERE {column} = $1 RETURNING file_id");
    let files: Vec<Uuid> = sqlx::query_scalar(&sql)
        .bind(of.id())
        .fetch_all(&mut *tx)
        .await?;
    forget(tx, &files).await
}

/// The same for the files with these paths.
pub(crate) async fn remove_paths(
    tx: &mut PgConnection,
    of: Owner,
    paths: &[String],
) -> DbResult<Vec<String>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let (table, column) = of.files();
    let sql =
        format!("DELETE FROM {table} WHERE {column} = $1 AND path = ANY($2) RETURNING file_id");
    let files: Vec<Uuid> = sqlx::query_scalar(&sql)
        .bind(of.id())
        .bind(paths)
        .fetch_all(&mut *tx)
        .await?;
    forget(tx, &files).await
}

/// The same for one file.
async fn remove_one(tx: &mut PgConnection, of: Owner, id: Uuid) -> DbResult<Vec<String>> {
    let (table, column) = of.files();
    let sql = format!("DELETE FROM {table} WHERE {column} = $1 AND id = $2 RETURNING file_id");
    let files: Vec<Uuid> = sqlx::query_scalar(&sql)
        .bind(of.id())
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    forget(tx, &files).await
}

/// Removes a file and returns its storage key if it is gone.
pub async fn take(pool: &PgPool, of: Owner, id: Uuid) -> DbResult<Vec<String>> {
    let mut tx = pool.begin().await?;
    change_around(&mut tx, of).await?;
    let keys = remove_one(&mut tx, of, id).await?;
    tx.commit().await?;
    Ok(keys)
}

async fn insert(tx: &mut PgConnection, of: Owner, path: &str, file: Uuid) -> DbResult<Uuid> {
    let (table, column) = of.files();
    let id = Uuid::new_v4();
    let sql = format!("INSERT INTO {table} (id, {column}, path, file_id) VALUES ($1, $2, $3, $4)");
    sqlx::query(&sql)
        .bind(id)
        .bind(of.id())
        .bind(path)
        .bind(file)
        .execute(tx)
        .await?;
    Ok(id)
}

pub(crate) async fn add(
    tx: &mut PgConnection,
    of: Owner,
    files: &[(String, Uuid)],
) -> DbResult<()> {
    for (path, file) in files {
        insert(&mut *tx, of, path, *file).await?;
    }
    Ok(())
}

/// The stages with the files they have, both by their id.
pub async fn of_stages(pool: &PgPool, stages: &[Uuid]) -> DbResult<Vec<(Uuid, Uuid)>> {
    Ok(sqlx::query_as(
        "SELECT stage_id, file_id FROM stage_files WHERE stage_id = ANY($1) \
         ORDER BY stage_id, path",
    )
    .bind(stages)
    .fetch_all(pool)
    .await?)
}

/// Before the files of an owner change: nobody else changes them meanwhile. `false`: it is gone.
async fn hold(tx: &mut PgConnection, of: Owner) -> DbResult<bool> {
    change_around(tx, of).await?;
    let sql = format!("SELECT 1 FROM {} WHERE id = $1 FOR UPDATE", of.table());
    let there = sqlx::query(&sql).bind(of.id());
    Ok(there.fetch_optional(tx).await?.is_some())
}

/// Links stored files to their owner: all of them or none.
pub async fn add_all(
    pool: &PgPool,
    of: Owner,
    new: &[(String, Uuid)],
    limits: FileLimits,
) -> DbResult<AddFiles> {
    let mut tx = pool.begin().await?;
    if !hold(&mut tx, of).await? {
        return Ok(AddFiles::Gone);
    }
    let there = all(&mut *tx, of).await?;
    let mut spare = Vec::new();
    for (path, file) in new {
        let Some(old) = there.iter().find(|f| f.path == *path) else {
            insert(&mut tx, of, path, *file).await?;
            continue;
        };
        let same = sqlx::query("SELECT 1 FROM stored_files WHERE id = $1 AND sha256 = $2");
        let same = same.bind(file).bind(&old.sha256);
        if same.fetch_optional(&mut *tx).await?.is_none() {
            return Ok(AddFiles::Changed);
        }
        spare.push(*file);
    }
    let files = all(&mut *tx, of).await?;
    if too_large(&files, limits).is_some() {
        return Ok(AddFiles::TooLarge);
    }
    if too_many(&files, limits) {
        return Ok(AddFiles::TooMany);
    }
    tx.commit().await?;
    Ok(AddFiles::Done(spare))
}

/// Links a stored file to its owner, in place of the one with this path.
pub async fn put(
    pool: &PgPool,
    of: Owner,
    path: &str,
    file: Uuid,
    replaces: InPlaceOf,
    limits: FileLimits,
) -> DbResult<PutFile> {
    let mut tx = pool.begin().await?;
    if !hold(&mut tx, of).await? {
        return Ok(PutFile::Gone);
    }
    let files = all(&mut *tx, of).await?;
    let old = files.iter().find(|f| f.path == path);
    match replaces {
        InPlaceOf::This(id) if old.is_none_or(|f| f.id != id) => return Ok(PutFile::Changed),
        InPlaceOf::Nothing if old.is_some() => return Ok(PutFile::Taken),
        _ => {}
    }
    let old_keys = match old {
        Some(old) => remove_one(&mut tx, of, old.id).await?,
        None => Vec::new(),
    };
    let id = insert(&mut tx, of, path, file).await?;
    let files = all(&mut *tx, of).await?;
    if let Some(bytes) = too_large(&files, limits) {
        return Ok(PutFile::TooLarge(bytes));
    }
    if too_many(&files, limits) {
        return Ok(PutFile::TooMany);
    }
    let Some(row) = files.into_iter().find(|f| f.id == id) else {
        return Ok(PutFile::Gone);
    };
    tx.commit().await?;
    Ok(PutFile::Done(row, old_keys))
}
