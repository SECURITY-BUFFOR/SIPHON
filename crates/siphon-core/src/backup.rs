//! Backups and restores of the whole installation: database rows and stored files.
//!
//! Inside is a gzipped tar with `backup.json` (format, time, schema version, a check value for
//! the encryption keys), `db/<table>.jsonl` (one JSON object per row; sealed columns stay sealed)
//! and `files/<key>` (stored files as they are on disk). So a restore needs the same
//! `ENCRYPTION_KEYS`. Sessions and the state of periodic tasks are left out.
//!
//! Around it is the encrypted container: `SIPHBK01` | 16-byte salt | chunks. The key is
//! PBKDF2-HMAC-SHA256 of `BACKUP_KEY` with the salt. Each chunk is `u32 length | 12-byte nonce |
//! AES-256-GCM ciphertext` of at most 1 MiB plaintext; the associated data binds the chunk number
//! and a final-chunk flag, so reordered, dropped or truncated chunks are detected.
//!
//! A restore reads and checks everything before it changes anything, and then changes the
//! database in one step.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use rand::RngCore;
use serde_json::{Value, json};
use sha2::Sha256;
use siphon_db::sqlx::{self, PgConnection, Row};
use uuid::Uuid;

use crate::audit::{self, Event};
use crate::{ApiError, AppContext, files, storage};

const MAGIC: &[u8] = b"SIPHBK01";
const CHUNK: usize = 1024 * 1024;
const PBKDF2_ROUNDS: u32 = 210_000;
pub const FORMAT: &str = "siphon-backup/v1";
/// Ending of a complete backup file.
pub const EXTENSION: &str = "siphonbak";
pub const MIN_KEY_LEN: usize = 20;

fn derive(key: &str, salt: &[u8]) -> Aes256Gcm {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(key.as_bytes(), salt, PBKDF2_ROUNDS, &mut out);
    let cipher = Aes256Gcm::new_from_slice(&out).expect("32-byte key");
    out.iter_mut().for_each(|b| *b = 0);
    cipher
}

fn aad(counter: u64, last: bool) -> [u8; 9] {
    let mut a = [0u8; 9];
    a[..8].copy_from_slice(&counter.to_be_bytes());
    a[8] = u8::from(last);
    a
}

/// Streaming encryptor; call [`EncryptWriter::finish`] to write the final chunk.
pub struct EncryptWriter<W: Write> {
    inner: W,
    cipher: Aes256Gcm,
    buf: Vec<u8>,
    counter: u64,
}

impl<W: Write> EncryptWriter<W> {
    pub fn new(mut inner: W, key: &str) -> std::io::Result<Self> {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        inner.write_all(MAGIC)?;
        inner.write_all(&salt)?;
        Ok(Self {
            inner,
            cipher: derive(key, &salt),
            buf: Vec::with_capacity(CHUNK),
            counter: 0,
        })
    }

    fn emit(&mut self, last: bool) -> std::io::Result<()> {
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ct = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &self.buf,
                    aad: &aad(self.counter, last),
                },
            )
            .map_err(|_| std::io::Error::other("encryption failed"))?;
        self.inner
            .write_all(&((ct.len() + 12) as u32).to_be_bytes())?;
        self.inner.write_all(&nonce)?;
        self.inner.write_all(&ct)?;
        self.buf.clear();
        self.counter += 1;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<W> {
        self.emit(true)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for EncryptWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut rest = data;
        while !rest.is_empty() {
            let take = (CHUNK - self.buf.len()).min(rest.len());
            self.buf.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.buf.len() == CHUNK {
                self.emit(false)?;
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Decrypts a whole backup stream into `out`.
pub fn decrypt_stream(
    mut input: impl Read,
    key: &str,
    mut out: impl Write,
) -> Result<(), ApiError> {
    let not_ours = || {
        ApiError::bad_request(
            "This is not a SIPHON backup, the file is damaged, or this is the wrong BACKUP_KEY.",
        )
    };
    let mut header = [0u8; 24];
    input.read_exact(&mut header).map_err(|_| not_ours())?;
    if &header[..8] != MAGIC {
        return Err(not_ours());
    }
    let cipher = derive(key, &header[8..]);
    let mut counter = 0u64;
    loop {
        // Once a chunk could be read, the key is right.
        let bad = || if counter == 0 { not_ours() } else { damaged() };
        let mut len = [0u8; 4];
        input.read_exact(&mut len).map_err(|_| bad())?;
        let len = u32::from_be_bytes(len) as usize;
        if !(12 + 16..=CHUNK + 12 + 16).contains(&len) {
            return Err(bad());
        }
        let mut chunk = vec![0u8; len];
        input.read_exact(&mut chunk).map_err(|_| bad())?;
        let (nonce, ct) = chunk.split_at(12);
        // A chunk is the last one exactly when it decrypts with the final flag.
        let (plain, last) = match cipher.decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: &aad(counter, false),
            },
        ) {
            Ok(p) => (p, false),
            Err(_) => (
                cipher
                    .decrypt(
                        Nonce::from_slice(nonce),
                        Payload {
                            msg: ct,
                            aad: &aad(counter, true),
                        },
                    )
                    .map_err(|_| bad())?,
                true,
            ),
        };
        out.write_all(&plain).map_err(ApiError::internal)?;
        counter += 1;
        if last {
            return Ok(());
        }
    }
}

fn damaged() -> ApiError {
    ApiError::bad_request("This backup file is damaged.")
}

fn db(e: sqlx::Error) -> ApiError {
    siphon_db::DbError::from(e).into()
}

pub fn check_key(ctx: &AppContext, given: Option<&str>) -> Result<String, ApiError> {
    let Some(configured) = ctx
        .settings
        .backup_key
        .clone()
        .filter(|k| k.len() >= MIN_KEY_LEN)
    else {
        return Err(ApiError::bad_request(format!(
            "BACKUP_KEY is missing in app.env (at least {MIN_KEY_LEN} characters)."
        )));
    };
    if let Some(g) = given
        && !siphon_crypto::hash::constant_time_eq(g.as_bytes(), configured.as_bytes())
    {
        return Err(ApiError::field(
            "key",
            "This is not the BACKUP_KEY of this server.",
        ));
    }
    Ok(configured)
}

// ---- making a backup ----

/// Not needed after a restore, or even wrong there.
const LEFT_OUT: [&str; 2] = ["sessions", "periodic_tasks"];
/// What the check value for the encryption keys contains.
const KEY_CHECK: &[u8] = b"siphon";

/// One backup at a time in this process.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn tables(conn: &mut PgConnection) -> Result<Vec<String>, ApiError> {
    sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'public' \
         AND table_type = 'BASE TABLE' AND table_name <> '_sqlx_migrations' ORDER BY table_name",
    )
    .fetch_all(conn)
    .await
    .map_err(db)
}

/// The storage keys of all files, if this schema has any.
async fn storage_keys(conn: &mut PgConnection, tables: &[String]) -> Result<Vec<String>, ApiError> {
    if !tables.iter().any(|t| t == "stored_files") {
        return Ok(Vec::new());
    }
    sqlx::query_scalar("SELECT storage_key FROM stored_files ORDER BY storage_key")
        .fetch_all(conn)
        .await
        .map_err(db)
}

#[derive(Default)]
struct Counts {
    rows: usize,
    files: usize,
    /// Files in the database that are not in the storage folder.
    missing: usize,
}

/// What a backup consists of, ready to be written.
struct Contents {
    meta: Vec<u8>,
    /// Holds `<table>.jsonl` for each table; removed when this is dropped.
    dumps: tempfile::TempDir,
    tables: Vec<String>,
    files: Vec<(String, PathBuf)>,
    rows: usize,
}

/// The check value for each encryption key: a restore opens them to see that it has the keys.
fn key_check(ctx: &AppContext) -> Result<Vec<String>, ApiError> {
    let ring = ctx.cipher.ring();
    ring.key_ids()
        .into_iter()
        .filter_map(|id| ring.key(id))
        .map(|key| siphon_crypto::container::encrypt_with_key(key, KEY_CHECK))
        .map(|sealed| Ok(STANDARD.encode(sealed.map_err(ApiError::internal)?)))
        .collect()
}

/// Reads all rows in one snapshot, so the backup fits together.
///
/// The rows are readable until they are in the encrypted backup, so they wait in a private
/// temporary folder and never in `BACKUP_DIR`, which people copy to other machines.
async fn collect(ctx: &AppContext) -> Result<Contents, ApiError> {
    let dumps = tempfile::Builder::new()
        .prefix(WORK_PREFIX)
        .tempdir()
        .map_err(ApiError::internal)?;
    let mut tx = ctx.db.pool.begin().await.map_err(db)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let mut tables = tables(&mut tx).await?;
    tables.retain(|t| !LEFT_OUT.contains(&t.as_str()));
    let mut rows = 0;
    for t in &tables {
        let path = dumps.path().join(format!("{t}.jsonl"));
        let mut out = BufWriter::new(File::create(&path).map_err(ApiError::internal)?);
        let sql = format!("SELECT row_to_json(t)::text FROM \"{t}\" t");
        let mut lines = sqlx::query_scalar::<_, String>(&sql).fetch(&mut *tx);
        while let Some(line) = lines.try_next().await.map_err(db)? {
            writeln!(out, "{line}").map_err(ApiError::internal)?;
            rows += 1;
        }
        out.flush().map_err(ApiError::internal)?;
    }
    let files = storage_keys(&mut tx, &tables)
        .await?
        .into_iter()
        .map(|key| Ok((key.clone(), ctx.files.path(&key)?)))
        .collect::<Result<_, ApiError>>()?;
    let version: Option<i64> =
        sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let meta = json!({
        "format": FORMAT,
        "created": Utc::now(),
        "siphon_version": env!("CARGO_PKG_VERSION"),
        "schema_version": version.unwrap_or(0),
        "key_check": key_check(ctx)?,
        "tables": tables,
    });
    Ok(Contents {
        meta: serde_json::to_vec_pretty(&meta).map_err(ApiError::internal)?,
        dumps,
        tables,
        files,
        rows,
    })
}

fn write_contents(c: &Contents, out: File, key: &str) -> io::Result<Counts> {
    let encrypted = EncryptWriter::new(BufWriter::new(out), key)?;
    let zipped = flate2::write::GzEncoder::new(encrypted, flate2::Compression::fast());
    let mut tar = tar::Builder::new(zipped);
    let mut header = tar::Header::new_gnu();
    header.set_size(c.meta.len() as u64);
    header.set_mode(0o600);
    tar.append_data(&mut header, "backup.json", &c.meta[..])?;
    for t in &c.tables {
        let name = format!("{t}.jsonl");
        tar.append_path_with_name(c.dumps.path().join(&name), format!("db/{name}"))?;
    }
    let mut counts = Counts {
        rows: c.rows,
        ..Default::default()
    };
    for (key, path) in &c.files {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                tracing::error!("backup: file {key} is not in the storage folder");
                counts.missing += 1;
                continue;
            }
            Err(e) => return Err(e),
        };
        if !file.metadata()?.is_file() {
            return Err(io::Error::other(format!(
                "{} is not a file",
                path.display()
            )));
        }
        tar.append_file(format!("files/{key}"), &mut file)?;
        counts.files += 1;
    }
    let out = tar.into_inner()?.finish()?.finish()?;
    out.into_inner().map_err(io::Error::from)?.sync_all()?;
    Ok(counts)
}

/// Writes a complete backup to a new file, or none.
async fn write(ctx: &AppContext, out_path: &Path) -> Result<Counts, ApiError> {
    let key = check_key(ctx, None)?;
    let contents = collect(ctx).await?;
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options
        .open(out_path)
        .map_err(|e| ApiError::bad_request(format!("Cannot create {}: {e}", out_path.display())))?;
    // Compressing and encrypting takes a while and must not hold up the server.
    let written = tokio::task::spawn_blocking(move || write_contents(&contents, file, &key)).await;
    let written = written
        .map_err(ApiError::internal)
        .and_then(|r| r.map_err(ApiError::internal));
    if written.is_err() {
        let _ = std::fs::remove_file(out_path);
    }
    written
}

async fn log_backup(
    ctx: &AppContext,
    by: Option<Uuid>,
    counts: &Counts,
    name: Option<&str>,
) -> Result<(), ApiError> {
    siphon_db::backups::insert(&ctx.db.pool, "backup", by).await?;
    let details = json!({
        "rows": counts.rows,
        "files": counts.files,
        "missing_files": counts.missing,
        "name": name,
    });
    audit::record_by_id(ctx, Event::BackupCreated, by, None, details).await;
    if counts.missing > 0 {
        let text = format!(
            "Missing in the storage folder: {} of {}. No old backup is removed until this is \
             solved. How to get files out of a backup: \
             https://siphon.securitybuffor.com/docs/setup/backups/",
            counts.missing,
            counts.missing + counts.files
        );
        let told = tell_administrators(ctx, "files_missing", "Stored files are missing", text);
        if let Err(e) = told.await {
            tracing::error!("administrators not told about missing files: {e}");
        }
    }
    Ok(())
}

/// Writes an encrypted backup to the new file `out_path` (`by`: the user, `None` for the command
/// line). Returns the number of rows and files.
pub async fn create(
    ctx: &AppContext,
    out_path: &Path,
    by: Option<Uuid>,
) -> Result<(usize, usize), ApiError> {
    let _turn = ONE_AT_A_TIME.lock().await;
    let counts = write(ctx, out_path).await?;
    log_backup(ctx, by, &counts, None).await?;
    Ok((counts.rows, counts.files))
}

/// `siphon-<UTC time>-<reason>.siphonbak`: sorting by name sorts by time.
pub fn file_name(reason: &str) -> String {
    let time = Utc::now().format("%Y%m%dT%H%M%S%3fZ");
    format!("siphon-{time}-{reason}.{EXTENSION}")
}

/// Writes a backup into `BACKUP_DIR` and removes the oldest ones there beyond `BACKUP_KEEP`,
/// unless files are missing: then an old backup may be the only place that still has them.
/// While it is written its name ends with `.part`.
pub async fn create_in_dir(ctx: &AppContext, reason: &str) -> Result<PathBuf, ApiError> {
    let _turn = ONE_AT_A_TIME.lock().await;
    let folder = &ctx.settings.backup_dir;
    storage::private_folder(folder).map_err(ApiError::internal)?;
    let name = file_name(reason);
    let path = folder.join(&name);
    let part = folder.join(format!("{name}.part"));
    let counts = write(ctx, &part).await?;
    std::fs::rename(&part, &path).map_err(ApiError::internal)?;
    log_backup(ctx, None, &counts, Some(&name)).await?;
    let keep = match counts.missing {
        0 => ctx.settings.backup_keep,
        _ => usize::MAX,
    };
    if let Err(e) = clean_up(folder, keep).and_then(|()| clean_up_work(&std::env::temp_dir())) {
        tracing::warn!("old backups not removed: {e}");
    }
    Ok(path)
}

const WORK_PREFIX: &str = "siphon-work-";
const RESTORE_PREFIX: &str = "siphon-restore-";

/// A crash more than a day ago left it behind.
fn is_abandoned(entry: &std::fs::DirEntry) -> io::Result<bool> {
    let age = SystemTime::now().duration_since(entry.metadata()?.modified()?);
    Ok(age.unwrap_or_default() > Duration::from_secs(86_400))
}

/// Removes the temporary folders of crashed backups and restores: their content is readable.
fn clean_up_work(temporary: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(temporary)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with(WORK_PREFIX) || name.starts_with(RESTORE_PREFIX);
        if ours && is_abandoned(&entry)? {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

/// Removes backups beyond the newest `keep`, and what a crash left behind more than a day ago.
fn clean_up(folder: &Path, keep: usize) -> io::Result<()> {
    let mut complete = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("siphon-") {
            continue;
        }
        if name.ends_with(&format!(".{EXTENSION}")) {
            complete.push(name);
            continue;
        }
        if name.ends_with(".part") && is_abandoned(&entry)? {
            std::fs::remove_file(entry.path())?;
        }
    }
    complete.sort();
    let old = complete.len().saturating_sub(keep.max(1));
    for name in &complete[..old] {
        std::fs::remove_file(folder.join(name))?;
    }
    Ok(())
}

/// `{configured, last_backup, folder, keep, missing_files}` for the backup page.
pub async fn status(ctx: &AppContext) -> Result<Value, ApiError> {
    Ok(json!({
        "configured": check_key(ctx, None).is_ok(),
        "last_backup": siphon_db::backups::latest(&ctx.db.pool, "backup").await?,
        "folder": ctx.settings.backup_dir,
        "keep": ctx.settings.backup_keep,
        "missing_files": files::missing(ctx).await?.1.len(),
    }))
}

/// Administrators hear about it when the newest backup is older than this.
const REMIND_AFTER_DAYS: i64 = 2;

pub async fn remind(ctx: &AppContext) -> Result<String, ApiError> {
    let last = siphon_db::backups::latest(&ctx.db.pool, "backup").await?;
    let now = Utc::now();
    if last.is_some_and(|t| t > now - chrono::Duration::days(REMIND_AFTER_DAYS)) {
        return Ok("recent backup exists".into());
    }
    let text = if check_key(ctx, None).is_err() {
        "Backups are switched off, because BACKUP_KEY is missing in app.env.".to_string()
    } else {
        format!("The last {REMIND_AFTER_DAYS} days have no backup. The server's log says why.")
    };
    let told = tell_administrators(ctx, "backup_missing", "No recent backup", text).await?;
    Ok(format!("{told} administrators reminded"))
}

/// Notifies every active administrator, with a link to the backup page. Returns how many.
pub(crate) async fn tell_administrators(
    ctx: &AppContext,
    kind: &str,
    title: &str,
    text: String,
) -> Result<usize, ApiError> {
    let administrators: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE is_superuser AND is_active")
            .fetch_all(&ctx.db.pool)
            .await
            .map_err(db)?;
    crate::notifications::notify(
        ctx,
        &administrators,
        kind,
        Some(Utc::now() + chrono::Duration::days(1)),
        &crate::notifications::Message {
            title: title.into(),
            text,
            link_url: Some("/admin/backup".into()),
        },
    )
    .await?;
    Ok(administrators.len())
}

// ---- restoring ----

/// A backup that was decrypted, unpacked and checked.
struct Unpacked {
    folder: tempfile::TempDir,
    created: DateTime<Utc>,
    schema_version: i64,
    tables: Vec<String>,
    /// See [`key_check`].
    key_check: Vec<String>,
    /// Storage keys of the files in it.
    files: Vec<String>,
}

fn unpack(path: &Path, key: &str) -> Result<Unpacked, ApiError> {
    let input = File::open(path)
        .map_err(|e| ApiError::bad_request(format!("Cannot read {}: {e}", path.display())))?;
    let folder = tempfile::Builder::new()
        .prefix(RESTORE_PREFIX)
        .tempdir()
        .map_err(ApiError::internal)?;
    let plain = folder.path().join("backup.tar.gz");
    let mut out = BufWriter::new(File::create(&plain).map_err(ApiError::internal)?);
    decrypt_stream(BufReader::new(input), key, &mut out)?;
    out.flush().map_err(ApiError::internal)?;
    let zipped = BufReader::new(File::open(&plain).map_err(ApiError::internal)?);
    tar::Archive::new(flate2::read::GzDecoder::new(zipped))
        .unpack(folder.path())
        .map_err(|e| ApiError::bad_request(format!("Cannot unpack the backup: {e}")))?;
    let _ = std::fs::remove_file(&plain);

    let meta = std::fs::read(folder.path().join("backup.json")).map_err(|_| damaged())?;
    let meta: Value = serde_json::from_slice(&meta).map_err(|_| damaged())?;
    if meta["format"] != FORMAT {
        return Err(ApiError::bad_request("This format of backup is not known."));
    }
    let texts = |field: &str| -> Result<Vec<String>, ApiError> {
        serde_json::from_value(meta[field].clone()).map_err(|_| damaged())
    };
    let mut files = Vec::new();
    // `files/<two characters>/<id>`; there is no such folder when the backup has no files.
    for shard in std::fs::read_dir(folder.path().join("files"))
        .into_iter()
        .flatten()
    {
        let shard = shard.map_err(ApiError::internal)?;
        for file in std::fs::read_dir(shard.path()).map_err(|_| damaged())? {
            let (shard, file) = (
                shard.file_name(),
                file.map_err(ApiError::internal)?.file_name(),
            );
            files.push(format!("{}/{}", shard.display(), file.display()));
        }
    }
    let unpacked = Unpacked {
        created: serde_json::from_value(meta["created"].clone()).map_err(|_| damaged())?,
        schema_version: meta["schema_version"].as_i64().ok_or_else(damaged)?,
        tables: texts("tables")?,
        key_check: texts("key_check")?,
        files,
        folder,
    };
    check_version(unpacked.schema_version, &meta["siphon_version"])?;
    Ok(unpacked)
}

fn check_version(schema: i64, siphon_version: &Value) -> Result<(), ApiError> {
    if schema > siphon_db::newest_migration() {
        let version = siphon_version.as_str().unwrap_or("of the old server");
        return Err(ApiError::bad_request(format!(
            "This backup comes from a newer version. Install SIPHON {version} or later first."
        )));
    }
    Ok(())
}

/// Opens every check value, so all sealed data of the backup can be read here.
fn check_encryption_keys(ctx: &AppContext, unpacked: &Unpacked) -> Result<(), ApiError> {
    let readable = unpacked.key_check.iter().all(|value| {
        STANDARD
            .decode(value)
            .ok()
            .and_then(|sealed| ctx.cipher.dec_bytes(&sealed).ok())
            .is_some_and(|plain| plain[..] == *KEY_CHECK)
    });
    if readable {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "This backup was made with other encryption keys. Put the ENCRYPTION_KEYS of the old server into app.env.",
        ))
    }
}

/// Replaces all data of this installation by a backup. Everything that can be checked is checked
/// first; when loading fails after that, the old data stays.
pub async fn restore(ctx: &AppContext, path: &Path, key: &str) -> Result<Value, ApiError> {
    let (path, key) = (path.to_path_buf(), key.to_string());
    let unpacked = tokio::task::spawn_blocking(move || unpack(&path, &key))
        .await
        .map_err(ApiError::internal)??;
    check_encryption_keys(ctx, &unpacked)?;

    // Files first: they have names of their own and disturb nothing, and once the database is
    // switched over everything it mentions is there.
    let mut added = Vec::new();
    let loaded = match store_files(ctx, &unpacked, &mut added).await {
        Ok(()) => load(ctx, &unpacked).await,
        Err(e) => Err(e),
    };
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(e) => {
            files::remove_content(ctx, &added).await;
            return Err(e);
        }
    };
    files::remove_content(ctx, &loaded.gone).await;
    let summary = json!({
        "rows": loaded.rows,
        "files": unpacked.files.len(),
        "missing_files": loaded.missing,
        "paused_campaigns": loaded.paused,
        "created": unpacked.created,
    });
    siphon_db::backups::insert(&ctx.db.pool, "restore", None).await?;
    // Written into the restored log, so it shows when its content came back.
    audit::record(ctx, Event::BackupRestored, None, None, summary.clone()).await;
    Ok(summary)
}

/// Copies the files into the storage folder and notes which ones are new there.
async fn store_files(
    ctx: &AppContext,
    unpacked: &Unpacked,
    added: &mut Vec<String>,
) -> Result<(), ApiError> {
    for key in &unpacked.files {
        let path = unpacked.folder.path().join("files").join(key);
        let sealed = tokio::fs::read(path).await.map_err(ApiError::internal)?;
        let known = ctx.files.exists(key).await?;
        ctx.files.put_sealed(key, &sealed).await?;
        if !known {
            added.push(key.clone());
        }
    }
    Ok(())
}

struct Loaded {
    rows: usize,
    missing: usize,
    /// Campaigns that wait for somebody now.
    paused: u64,
    /// Files of the replaced data.
    gone: Vec<String>,
}

/// Replaces the whole database in one transaction.
async fn load(ctx: &AppContext, unpacked: &Unpacked) -> Result<Loaded, ApiError> {
    let mut tx = ctx.db.pool.begin().await.map_err(db)?;
    let before = tables(&mut tx).await?;
    let old_files = storage_keys(&mut tx, &before).await?;
    let has = |table: &str| before.iter().any(|t| t == table);
    let mut old_epoch = 0i64;
    if has("instance") {
        old_epoch = sqlx::query_scalar("SELECT max(epoch) FROM instance")
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
    }
    if unpacked.schema_version < siphon_db::newest_migration() {
        let in_use = has("companies")
            && sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM companies)")
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
        if in_use {
            return Err(ApiError::bad_request(
                "This backup comes from an older version. Restore it on a new installation.",
            ));
        }
        // Build the tables as they were then; they are brought up to date after loading.
        for sql in ["DROP SCHEMA public CASCADE", "CREATE SCHEMA public"] {
            sqlx::query(sql).execute(&mut *tx).await.map_err(db)?;
        }
    }
    siphon_db::migrate_on(&mut tx, unpacked.schema_version).await?;
    let rows = load_tables(&mut tx, unpacked).await?;
    siphon_db::migrate_on(&mut tx, i64::MAX).await?;

    sqlx::query(
        "UPDATE instance SET restored_at = now(), \
         epoch = greatest(extract(epoch FROM now())::bigint, epoch + 1, $1 + 1)",
    )
    .bind(old_epoch)
    .execute(&mut *tx)
    .await
    .map_err(db)?;
    let paused = siphon_db::campaigns::pause_restored(&mut tx).await?;
    let now = tables(&mut tx).await?;
    let new_files: HashSet<String> = storage_keys(&mut tx, &now).await?.into_iter().collect();
    tx.commit().await.map_err(db)?;

    let there: HashSet<&String> = unpacked.files.iter().collect();
    Ok(Loaded {
        rows,
        paused,
        missing: new_files.iter().filter(|k| !there.contains(k)).count(),
        gone: old_files
            .into_iter()
            .filter(|k| !new_files.contains(k))
            .collect(),
    })
}

/// A column that refers to another table.
#[derive(Clone)]
struct Reference {
    table: String,
    column: String,
    to: String,
    required: bool,
}

/// Columns by table.
type Columns = HashMap<String, Vec<String>>;

/// Order in which tables can be filled, and the columns that must stay empty at first because
/// tables refer to each other in a circle (or to themselves).
fn load_order(
    tables: &[String],
    references: Vec<Reference>,
) -> Result<(Vec<String>, Columns), ApiError> {
    let mut later = Columns::new();
    let (own, mut open): (Vec<_>, Vec<_>) = references.into_iter().partition(|r| r.table == r.to);
    for r in own {
        later.entry(r.table).or_default().push(r.column);
    }
    let mut order: Vec<String> = Vec::new();
    let mut waiting: Vec<String> = tables.to_vec();
    while !waiting.is_empty() {
        let (blocked, ready): (Vec<_>, Vec<_>) = waiting
            .into_iter()
            .partition(|t| open.iter().any(|r| r.table == *t && !order.contains(&r.to)));
        if ready.is_empty() {
            let optional = open
                .iter()
                .position(|r| !r.required && blocked.contains(&r.table) && blocked.contains(&r.to));
            let Some(at) = optional else {
                return Err(ApiError::internal(format!(
                    "no order to restore these tables: {blocked:?}"
                )));
            };
            let r = open.remove(at);
            later.entry(r.table).or_default().push(r.column);
        }
        order.extend(ready);
        waiting = blocked;
    }
    Ok((order, later))
}

async fn references(conn: &mut PgConnection) -> Result<Vec<Reference>, ApiError> {
    let rows = sqlx::query(
        "SELECT t.relname::text AS tbl, a.attname::text AS col, r.relname::text AS ref, \
                a.attnotnull AS required \
         FROM pg_constraint c JOIN pg_class t ON t.oid = c.conrelid \
         JOIN pg_class r ON r.oid = c.confrelid \
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = ANY(c.conkey) \
         WHERE c.contype = 'f' AND c.connamespace = 'public'::regnamespace",
    )
    .fetch_all(conn)
    .await
    .map_err(db)?;
    Ok(rows
        .iter()
        .map(|r| Reference {
            table: r.get("tbl"),
            column: r.get("col"),
            to: r.get("ref"),
            required: r.get("required"),
        })
        .collect())
}

/// Reads the rows of one table in portions.
struct Rows(io::Lines<BufReader<File>>);

impl Rows {
    fn open(unpacked: &Unpacked, table: &str) -> Result<Self, ApiError> {
        let path = unpacked.folder.path().join(format!("db/{table}.jsonl"));
        let file = File::open(path).map_err(|_| damaged())?;
        Ok(Self(BufReader::new(file).lines()))
    }

    /// The next rows, at most 500 or about 8 MB; empty at the end.
    fn next(&mut self) -> Result<Vec<Value>, ApiError> {
        let (mut rows, mut size) = (Vec::new(), 0);
        while rows.len() < 500 && size < 8 * 1024 * 1024 {
            let Some(line) = self.0.next() else { break };
            let line = line.map_err(|_| damaged())?;
            size += line.len();
            rows.push(serde_json::from_str(&line).map_err(|_| damaged())?);
        }
        Ok(rows)
    }
}

async fn load_tables(conn: &mut PgConnection, unpacked: &Unpacked) -> Result<usize, ApiError> {
    let here = tables(conn).await?;
    // The names come from the file; only known ones get into the queries below.
    if unpacked.tables.iter().any(|t| !here.contains(t)) {
        return Err(damaged());
    }
    let (order, later) = load_order(&here, references(conn).await?)?;
    let all: Vec<String> = here.iter().map(|t| format!("\"{t}\"")).collect();
    sqlx::query(&format!("TRUNCATE {}", all.join(", ")))
        .execute(&mut *conn)
        .await
        .map_err(db)?;
    let mut count = 0;
    let order: Vec<&String> = order
        .iter()
        .filter(|t| unpacked.tables.contains(t))
        .collect();
    for &t in &order {
        let mut rows = Rows::open(unpacked, t)?;
        let empty = later.get(t).cloned().unwrap_or_default();
        let sql = format!(
            "INSERT INTO \"{t}\" OVERRIDING SYSTEM VALUE \
             SELECT * FROM jsonb_populate_recordset(NULL::\"{t}\", $1::jsonb)"
        );
        loop {
            let mut batch = rows.next()?;
            if batch.is_empty() {
                break;
            }
            count += batch.len();
            for row in batch.iter_mut().filter_map(Value::as_object_mut) {
                for column in &empty {
                    row.insert(column.clone(), Value::Null);
                }
            }
            sqlx::query(&sql)
                .bind(Value::Array(batch))
                .execute(&mut *conn)
                .await
                .map_err(db)?;
        }
    }
    // Every table is filled: now the references that were left empty.
    for &t in &order {
        let Some(columns) = later.get(t) else {
            continue;
        };
        let set: Vec<String> = columns
            .iter()
            .map(|c| format!("\"{c}\" = r.\"{c}\""))
            .collect();
        let sql = format!(
            "UPDATE \"{t}\" SET {} FROM jsonb_populate_recordset(NULL::\"{t}\", $1::jsonb) r \
             WHERE \"{t}\".id = r.id",
            set.join(", ")
        );
        let mut rows = Rows::open(unpacked, t)?;
        loop {
            let batch = rows.next()?;
            if batch.is_empty() {
                break;
            }
            sqlx::query(&sql)
                .bind(Value::Array(batch))
                .execute(&mut *conn)
                .await
                .map_err(db)?;
        }
    }
    go_on_counting(conn).await?;
    Ok(count)
}

/// Numbers that the database gives by itself go on after the highest one of the backup.
async fn go_on_counting(conn: &mut PgConnection) -> Result<(), ApiError> {
    let counted: Vec<(String, String)> = sqlx::query_as(
        "SELECT table_name::text, column_name::text FROM information_schema.columns \
         WHERE table_schema = current_schema() AND is_identity = 'YES'",
    )
    .fetch_all(&mut *conn)
    .await
    .map_err(db)?;
    for (table, column) in counted {
        let sql = format!(
            "SELECT setval(pg_get_serial_sequence('\"{table}\"', '{column}'), \
                           COALESCE(max(\"{column}\"), 0) + 1, false) FROM \"{table}\""
        );
        sqlx::query(&sql).execute(&mut *conn).await.map_err(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_encryption_roundtrip_and_tamper_detection() {
        let data: Vec<u8> = (0..(CHUNK * 2 + 123)).map(|i| (i % 251) as u8).collect();
        let mut w = EncryptWriter::new(Vec::new(), "a-backup-key-of-sufficient-length").unwrap();
        w.write_all(&data).unwrap();
        let enc = w.finish().unwrap();
        let mut out = Vec::new();
        decrypt_stream(&enc[..], "a-backup-key-of-sufficient-length", &mut out).unwrap();
        assert_eq!(out, data);
        assert!(decrypt_stream(&enc[..], "wrong-key-wrong-key-wrong", &mut Vec::new()).is_err());
        // Truncation (dropping the final chunk) is detected.
        let first_len = u32::from_be_bytes(enc[24..28].try_into().unwrap()) as usize;
        assert!(
            decrypt_stream(
                &enc[..24 + 4 + first_len],
                "a-backup-key-of-sufficient-length",
                &mut Vec::new()
            )
            .is_err()
        );
        let mut flipped = enc.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 1;
        assert!(
            decrypt_stream(
                &flipped[..],
                "a-backup-key-of-sufficient-length",
                &mut Vec::new()
            )
            .is_err()
        );
    }
}
