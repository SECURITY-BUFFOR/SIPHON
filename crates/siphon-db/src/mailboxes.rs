//! `mailboxes`: where clients collect suspicious emails, and how far they were read.

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;

#[derive(Clone, Debug, FromRow)]
pub struct MailboxRow {
    pub company_id: Uuid,
    #[sqlx(flatten)]
    pub fields: MailboxFields,
    pub folder_number: Option<i64>,
    pub last_email: i64,
    /// The email that could not be fetched the last time.
    pub stuck_at: Option<i64>,
    /// How many emails could never be fetched.
    pub left_out: i64,
    pub left_out_at: Option<DateTime<Utc>>,
    pub read_at: Option<DateTime<Utc>>,
    /// Sealed.
    pub problem: Option<Vec<u8>>,
    pub problem_since: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Eq, FromRow)]
pub struct MailboxFields {
    pub address: String,
    /// `imap` or `microsoft`.
    pub kind: String,
    pub host: String,
    pub port: i32,
    /// `starttls`, `tls` or `none`.
    pub encryption: String,
    /// Sealed.
    pub sign_in: Vec<u8>,
    pub authority: Option<String>,
    pub folder: String,
}

pub async fn get(pool: &PgPool, company: Uuid) -> DbResult<Option<MailboxRow>> {
    let sql = "SELECT * FROM mailboxes WHERE company_id = $1";
    Ok(sqlx::query_as(sql)
        .bind(company)
        .fetch_optional(pool)
        .await?)
}

/// Whoever is reading it stops, and it is read again soon: from the beginning when it is `another`
/// mailbox now.
pub async fn save(
    pool: &PgPool,
    company: Uuid,
    f: &MailboxFields,
    another: bool,
) -> DbResult<MailboxRow> {
    let mut tx = pool.begin().await?;
    if another {
        delete_in(&mut tx, company).await?;
    }
    let row = sqlx::query_as(
        "INSERT INTO mailboxes (company_id, address, kind, host, port, encryption, sign_in, \
             authority, folder) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (company_id) DO UPDATE SET address = $2, kind = $3, host = $4, port = $5, \
             encryption = $6, sign_in = $7, authority = $8, folder = $9, updated = now(), \
             stuck_at = NULL, tried_at = NULL, problem = NULL, problem_since = NULL, \
             told = false, turn = NULL, turn_until = NULL \
         RETURNING *",
    )
    .bind(company)
    .bind(&f.address)
    .bind(&f.kind)
    .bind(&f.host)
    .bind(f.port)
    .bind(&f.encryption)
    .bind(&f.sign_in)
    .bind(&f.authority)
    .bind(&f.folder)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row)
}

async fn delete_in(tx: &mut PgConnection, company: Uuid) -> DbResult<bool> {
    let sql = "DELETE FROM mailboxes WHERE company_id = $1";
    let gone = sqlx::query(sql).bind(company).execute(tx).await?;
    Ok(gone.rows_affected() > 0)
}

pub async fn delete(pool: &PgPool, company: Uuid) -> DbResult<bool> {
    delete_in(&mut *pool.acquire().await?, company).await
}

/// How many people reported an email according to it, in all campaigns of the company.
pub async fn found(pool: &PgPool, company: Uuid) -> DbResult<i64> {
    let sql = "SELECT count(*) FROM reports r \
               JOIN participations p ON p.id = r.participation_id \
               JOIN campaigns c ON c.id = p.campaign_id \
               JOIN engagements e ON e.id = c.engagement_id \
               WHERE e.company_id = $1 AND r.how = 'mailbox' AND NOT r.taken_back";
    Ok(sqlx::query_scalar(sql)
        .bind(company)
        .fetch_one(pool)
        .await?)
}

// ---- reading ----

/// Whether it is time to read a mailbox, and nobody does.
const DUE: &str = "(tried_at IS NULL OR tried_at < now() - $1) \
                   AND (turn_until IS NULL OR turn_until < now())";

/// The companies whose mailbox was not read for so long.
pub async fn due(pool: &PgPool, every: TimeDelta) -> DbResult<Vec<Uuid>> {
    let sql = format!("SELECT company_id FROM mailboxes WHERE {DUE}");
    Ok(sqlx::query_scalar(&sql).bind(every).fetch_all(pool).await?)
}

/// A server and how long the others wait for it after its last sign of life.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub server: Uuid,
    pub lasts: TimeDelta,
}

/// Only one server gets it.
pub async fn take(
    pool: &PgPool,
    company: Uuid,
    every: TimeDelta,
    turn: Turn,
) -> DbResult<Option<MailboxRow>> {
    let sql = format!(
        "UPDATE mailboxes SET turn = $3, turn_until = now() + $4, tried_at = now() \
         WHERE {DUE} AND company_id = $2 RETURNING *"
    );
    Ok(sqlx::query_as(&sql)
        .bind(every)
        .bind(company)
        .bind(turn.server)
        .bind(turn.lasts)
        .fetch_optional(pool)
        .await?)
}

/// The others wait on. `false` when it is not this server's turn any more, for example because
/// somebody changed the mailbox.
pub async fn stay(pool: &PgPool, company: Uuid, turn: Turn) -> DbResult<bool> {
    let sql = "UPDATE mailboxes SET turn_until = now() + $3 WHERE company_id = $1 AND turn = $2";
    let query = sqlx::query(sql).bind(company).bind(turn.server);
    let done = query.bind(turn.lasts).execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// Notes that everything up to this email was read. `false` when it is not this server's turn any
/// more.
pub async fn go_on(
    tx: &mut PgConnection,
    company: Uuid,
    turn: Turn,
    folder_number: i64,
    last_email: i64,
) -> DbResult<bool> {
    let sql = "UPDATE mailboxes SET folder_number = $4, last_email = $5, \
                   turn_until = now() + $3 \
               WHERE company_id = $1 AND turn = $2";
    let done = sqlx::query(sql)
        .bind(company)
        .bind(turn.server)
        .bind(turn.lasts)
        .bind(folder_number)
        .bind(last_email)
        .execute(tx)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// So many emails up to this one cannot be fetched, but later ones can. `false` when it is not this
/// server's turn any more.
pub async fn leave_out(
    pool: &PgPool,
    company: Uuid,
    server: Uuid,
    emails: i64,
    last_email: i64,
) -> DbResult<bool> {
    let sql = "UPDATE mailboxes SET last_email = $4, stuck_at = NULL, \
                   left_out = left_out + $3, left_out_at = now() \
               WHERE company_id = $1 AND turn = $2";
    let query = sqlx::query(sql).bind(company).bind(server).bind(emails);
    let done = query.bind(last_email).execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// Everything was read for these campaigns, as it was at the time `begun`.
pub async fn done(
    pool: &PgPool,
    company: Uuid,
    server: Uuid,
    campaigns: &[Uuid],
    begun: DateTime<Utc>,
) -> DbResult<()> {
    let sql = "WITH mine AS (UPDATE mailboxes SET turn = NULL, turn_until = NULL, \
                   read_at = now(), stuck_at = NULL, problem = NULL, problem_since = NULL, \
                   told = false WHERE company_id = $1 AND turn = $2 RETURNING company_id) \
               UPDATE campaigns SET reports_read = $4 \
               WHERE id = ANY($3) AND EXISTS (SELECT 1 FROM mine)";
    let query = sqlx::query(sql).bind(company).bind(server);
    query.bind(campaigns).bind(begun).execute(pool).await?;
    Ok(())
}

/// Since when it cannot be read, and whether operators know.
#[derive(Clone, Copy, Debug, FromRow)]
pub struct Failing {
    pub problem_since: DateTime<Utc>,
    pub told: bool,
}

/// It could not be read, perhaps because of one email. `None` when it is not this server's turn.
pub async fn failed(
    pool: &PgPool,
    company: Uuid,
    server: Uuid,
    problem: &[u8],
    email: Option<i64>,
) -> DbResult<Option<Failing>> {
    let sql = "UPDATE mailboxes SET turn = NULL, turn_until = NULL, problem = $3, \
                   problem_since = COALESCE(problem_since, now()), \
                   stuck_at = COALESCE($4, stuck_at) \
               WHERE company_id = $1 AND turn = $2 RETURNING problem_since, told";
    Ok(sqlx::query_as(sql)
        .bind(company)
        .bind(server)
        .bind(problem)
        .bind(email)
        .fetch_optional(pool)
        .await?)
}

/// `false` when operators got a notification about it before.
pub async fn told(pool: &PgPool, company: Uuid) -> DbResult<bool> {
    let sql = "UPDATE mailboxes SET told = true \
               WHERE company_id = $1 AND NOT told AND problem IS NOT NULL";
    let done = sqlx::query(sql).bind(company).execute(pool).await?;
    Ok(done.rows_affected() > 0)
}

/// This server reads no more: one mailbox, or none at all.
pub async fn let_go(pool: &PgPool, server: Uuid, company: Option<Uuid>) -> DbResult<()> {
    let sql = "UPDATE mailboxes SET turn = NULL, turn_until = NULL \
               WHERE turn = $1 AND ($2::uuid IS NULL OR company_id = $2)";
    let query = sqlx::query(sql).bind(server).bind(company);
    query.execute(pool).await?;
    Ok(())
}

/// Somebody tried this mailbox out, and it can be read: that is done soon, and not only when its
/// time has come. A warning ends, except for one about an email that cannot be fetched.
pub async fn worked(pool: &PgPool, tried: &MailboxRow) -> DbResult<()> {
    let sql = "UPDATE mailboxes SET tried_at = NULL WHERE company_id = $1";
    let query = sqlx::query(sql).bind(tried.company_id);
    query.execute(pool).await?;
    let f = &tried.fields;
    let sql = "UPDATE mailboxes SET problem = NULL, problem_since = NULL, told = false \
               WHERE company_id = $1 AND stuck_at IS NULL \
                   AND (host, port, folder, sign_in) = ($2, $3, $4, $5)";
    let query = sqlx::query(sql).bind(tried.company_id).bind(&f.host);
    let query = query.bind(f.port).bind(&f.folder).bind(&f.sign_in);
    query.execute(pool).await?;
    Ok(())
}
