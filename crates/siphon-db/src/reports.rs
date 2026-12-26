//! Who reported an email instead of falling for it.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::audit::{self, NewEntry};
use crate::review::By;

/// How SIPHON knows of a report. Without one all of it is missing.
#[derive(Clone, Debug, FromRow)]
pub struct Source {
    /// 'by_hand', 'file' or 'mailbox'.
    pub how: Option<String>,
    /// Who entered it, or the address of the mailbox. Sealed.
    pub entered_by_name: Option<Vec<u8>>,
    /// Who sent it in. Sealed.
    pub sent_by: Option<Vec<u8>>,
}

/// What is known of the email to somebody and of their report.
#[derive(Clone, Debug, FromRow)]
pub struct StateRow {
    pub id: Uuid,
    /// 'sent', 'refused' and so on, and when that was clear.
    pub sending: String,
    pub settled_at: Option<DateTime<Utc>>,
    pub at: Option<DateTime<Utc>>,
    pub how: Option<String>,
    pub taken_back: bool,
}

pub async fn states(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<StateRow>> {
    let sql = "SELECT p.id, p.sending, p.settled_at, r.at, r.how, \
                   COALESCE(r.taken_back, false) AS taken_back \
               FROM participations p LEFT JOIN reports r ON r.participation_id = p.id \
               WHERE p.campaign_id = $1";
    Ok(sqlx::query_as(sql).bind(campaign).fetch_all(pool).await?)
}

/// The addresses from which the emails of a campaign were sent.
pub async fn senders(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<String>> {
    let sql = "SELECT DISTINCT sent_from FROM participations \
               WHERE campaign_id = $1 AND sent_from IS NOT NULL";
    Ok(sqlx::query_scalar(sql)
        .bind(campaign)
        .fetch_all(pool)
        .await?)
}

/// That somebody reported the email then, or (without a time) that they did not. This counts more
/// than what files and mailboxes say. Returns whether it changed anything.
pub async fn by_hand(
    pool: &PgPool,
    participation: Uuid,
    at: Option<DateTime<Utc>>,
    by: By<'_>,
    entry: NewEntry<'_>,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let done = match at {
        Some(at) => {
            let sql = "INSERT INTO reports (participation_id, at, how, entered_by, \
                           entered_by_name) \
                       VALUES ($1, $2, 'by_hand', $3, $4) \
                       ON CONFLICT (participation_id) DO UPDATE SET at = $2, how = 'by_hand', \
                           sent_by = NULL, taken_back = false, entered_at = now(), \
                           entered_by = $3, entered_by_name = $4";
            let query = sqlx::query(sql).bind(participation).bind(at);
            query.bind(by.id).bind(by.name).execute(&mut *tx).await?
        }
        None => {
            let sql = "UPDATE reports SET taken_back = true \
                       WHERE participation_id = $1 AND NOT taken_back";
            let query = sqlx::query(sql).bind(participation);
            query.execute(&mut *tx).await?
        }
    };
    let changed = done.rows_affected() > 0;
    if changed {
        audit::append_to(&mut tx, entry).await?;
    }
    tx.commit().await?;
    Ok(changed)
}

/// When the emails to these people were on their way.
pub async fn sent(
    tx: &mut PgConnection,
    people: &[Uuid],
) -> DbResult<HashMap<Uuid, Option<DateTime<Utc>>>> {
    let sql = "SELECT id, settled_at FROM participations WHERE id = ANY($1)";
    let rows: Vec<(Uuid, Option<DateTime<Utc>>)> =
        sqlx::query_as(sql).bind(people).fetch_all(tx).await?;
    Ok(rows.into_iter().collect())
}

/// Reports that were found, each person once. The places of the three lists belong together.
pub struct Found<'a> {
    pub people: &'a [Uuid],
    pub at: &'a [DateTime<Utc>],
    /// Sealed.
    pub sent_by: &'a [Option<Vec<u8>>],
    /// 'file' or 'mailbox'.
    pub how: &'a str,
    /// The account, if somebody read them in.
    pub by: Option<Uuid>,
    /// The name of the account, or the address of the mailbox. Sealed.
    pub by_name: &'a [u8],
}

/// Enters reports. The first one of a person counts; what was entered or taken back by hand stays.
/// Returns how many are new or earlier than before.
pub async fn enter(tx: &mut PgConnection, found: Found<'_>) -> DbResult<u64> {
    let sql = "INSERT INTO reports (participation_id, at, sent_by, how, entered_by, \
                   entered_by_name) \
               SELECT person, at, sent_by, $4, $5, $6 \
               FROM unnest($1::uuid[], $2::timestamptz[], $3::bytea[]) t (person, at, sent_by) \
               ORDER BY person \
               ON CONFLICT (participation_id) DO UPDATE SET at = excluded.at, \
                   sent_by = excluded.sent_by, how = excluded.how, entered_at = now(), \
                   entered_by = excluded.entered_by, entered_by_name = excluded.entered_by_name \
               WHERE reports.how <> 'by_hand' AND NOT reports.taken_back \
                   AND excluded.at < reports.at";
    let done = sqlx::query(sql)
        .bind(found.people)
        .bind(found.at)
        .bind(found.sent_by)
        .bind(found.how)
        .bind(found.by)
        .bind(found.by_name)
        .execute(tx)
        .await?;
    Ok(done.rows_affected())
}
