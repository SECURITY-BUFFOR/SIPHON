//! `audit_log`: security-relevant events, written as a chain so that later changes show.
//!
//! Every entry has the next number and the SHA-256 of the entry before it, its own fields
//! included ([`entry_hash`]). Changing or removing an entry breaks the chain from there on.
//! Two things the chain alone cannot show: entries removed at the very end, and a chain that
//! somebody with access to the database calculated anew. For that, [`verify`] reports the number
//! and hash of the newest entry, to be compared with a value noted earlier elsewhere.
//!
//! The format of the hash must not change: old logs have to stay verifiable.

use chrono::{DateTime, SubsecRound, Utc};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgExecutor, PgPool};
use uuid::Uuid;

use crate::DbResult;

/// `pg_advisory_xact_lock` number that lets one writer at a time append (arbitrary, fixed).
const CHAIN_LOCK: i64 = 0x5349_5048_4F4E_0001;
/// What the first entry has as the hash of the entry before it.
const START: [u8; 32] = [0; 32];
/// Rows read at a time by [`verify`].
const VERIFY_PAGE: i64 = 1000;

#[derive(Clone, Debug, FromRow)]
pub struct AuditRow {
    pub seq: i64,
    pub created: DateTime<Utc>,
    pub event: String,
    pub actor_id: Option<Uuid>,
    pub subject_type: Option<String>,
    pub subject_id: Option<Uuid>,
    /// Sealed JSON.
    pub details: Vec<u8>,
    pub prev_hash: Vec<u8>,
    pub hash: Vec<u8>,
}

/// An entry to write.
#[derive(Clone, Copy, Debug)]
pub struct NewEntry<'a> {
    pub event: &'a str,
    pub actor_id: Option<Uuid>,
    pub subject_type: Option<&'a str>,
    pub subject_id: Option<Uuid>,
    /// Sealed JSON.
    pub details: &'a [u8],
}

/// SHA-256 of: `prev_hash`; `seq` and `created` (microseconds since 1970) as big-endian `i64`;
/// then event, actor, subject type, subject id and details, each with its length as big-endian
/// `u32` in front. A missing value is the length `0xFFFFFFFF`.
fn entry_hash(prev_hash: &[u8], seq: i64, created: DateTime<Utc>, e: &NewEntry<'_>) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(prev_hash);
    h.update(seq.to_be_bytes());
    h.update(created.timestamp_micros().to_be_bytes());
    for field in [
        Some(e.event.as_bytes()),
        e.actor_id.as_ref().map(|id| id.as_bytes().as_slice()),
        e.subject_type.map(str::as_bytes),
        e.subject_id.as_ref().map(|id| id.as_bytes().as_slice()),
        Some(e.details),
    ] {
        match field {
            Some(bytes) => {
                h.update((bytes.len() as u32).to_be_bytes());
                h.update(bytes);
            }
            None => h.update(u32::MAX.to_be_bytes()),
        }
    }
    h.finalize().into()
}

/// Appends an entry and returns its number (1, 2, 3, ... without gaps).
pub async fn append(pool: &PgPool, entry: NewEntry<'_>) -> DbResult<i64> {
    let mut tx = pool.begin().await?;
    let seq = append_to(&mut tx, entry).await?;
    tx.commit().await?;
    Ok(seq)
}

/// Like [`append`], together with what else happens in a transaction. Nobody else can append
/// until that is over.
pub async fn append_to(tx: &mut PgConnection, entry: NewEntry<'_>) -> DbResult<i64> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(CHAIN_LOCK)
        .execute(&mut *tx)
        .await?;
    let last: Option<(i64, Vec<u8>)> =
        sqlx::query_as("SELECT seq, hash FROM audit_log ORDER BY seq DESC LIMIT 1")
            .fetch_optional(&mut *tx)
            .await?;
    let (last_seq, prev_hash) = last.unwrap_or((0, START.to_vec()));
    let seq = last_seq + 1;
    // The database keeps microseconds; the hash must be made from what it will return.
    let created = Utc::now().trunc_subsecs(6);
    let hash = entry_hash(&prev_hash, seq, created, &entry);
    sqlx::query(
        "INSERT INTO audit_log \
           (seq, created, event, actor_id, subject_type, subject_id, details, prev_hash, hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(seq)
    .bind(created)
    .bind(entry.event)
    .bind(entry.actor_id)
    .bind(entry.subject_type)
    .bind(entry.subject_id)
    .bind(entry.details)
    .bind(&prev_hash)
    .bind(&hash[..])
    .execute(tx)
    .await?;
    Ok(seq)
}

/// Result of [`verify`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainReport {
    pub entries: i64,
    /// Number of the first entry that does not fit the one before it.
    pub first_bad: Option<i64>,
    /// Hash of the newest entry.
    pub head: Option<Vec<u8>>,
}

/// Recalculates the whole chain.
pub async fn verify(pool: &PgPool) -> DbResult<ChainReport> {
    let mut report = ChainReport {
        entries: 0,
        first_bad: None,
        head: None,
    };
    let (mut last_seq, mut prev_hash) = (0, START.to_vec());
    loop {
        let rows: Vec<AuditRow> =
            sqlx::query_as("SELECT * FROM audit_log WHERE seq > $1 ORDER BY seq LIMIT $2")
                .bind(last_seq)
                .bind(VERIFY_PAGE)
                .fetch_all(pool)
                .await?;
        if rows.is_empty() {
            return Ok(report);
        }
        for row in rows {
            let entry = NewEntry {
                event: &row.event,
                actor_id: row.actor_id,
                subject_type: row.subject_type.as_deref(),
                subject_id: row.subject_id,
                details: &row.details,
            };
            let fits = row.seq == last_seq + 1
                && row.prev_hash == prev_hash
                && row.hash == entry_hash(&row.prev_hash, row.seq, row.created, &entry);
            if !fits && report.first_bad.is_none() {
                report.first_bad = Some(row.seq);
            }
            report.entries += 1;
            last_seq = row.seq;
            prev_hash = row.hash;
        }
        report.head = Some(prev_hash.clone());
    }
}

/// The entries of one event after this number, the oldest first.
pub async fn of_event(
    db: impl PgExecutor<'_>,
    event: &str,
    after: i64,
    limit: i64,
) -> DbResult<Vec<AuditRow>> {
    let sql = "SELECT * FROM audit_log WHERE event = $1 AND seq > $2 ORDER BY seq LIMIT $3";
    let rows = sqlx::query_as(sql).bind(event).bind(after).bind(limit);
    Ok(rows.fetch_all(db).await?)
}

/// Which events [`list`] returns.
#[derive(Clone, Copy, Debug, Default)]
pub enum EventFilter<'a> {
    #[default]
    All,
    /// Exactly this event code.
    Code(&'a str),
    /// Every code starting with `<area>.`.
    Area(&'a str),
}

/// Newest first; fetches `limit + 1` rows so the caller can tell whether more follow.
pub async fn list(
    pool: &PgPool,
    filter: EventFilter<'_>,
    offset: i64,
    limit: i64,
) -> DbResult<Vec<AuditRow>> {
    let (code, area) = match filter {
        EventFilter::All => (None, None),
        EventFilter::Code(c) => (Some(c), None),
        EventFilter::Area(a) => (None, Some(format!("{a}."))),
    };
    Ok(sqlx::query_as(
        "SELECT * FROM audit_log WHERE ($1::text IS NULL OR event = $1) \
         AND ($2::text IS NULL OR starts_with(event, $2)) \
         ORDER BY seq DESC OFFSET $3 LIMIT $4",
    )
    .bind(code)
    .bind(area)
    .bind(offset)
    .bind(limit + 1)
    .fetch_all(pool)
    .await?)
}
