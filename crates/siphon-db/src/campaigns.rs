//! `campaigns` with their lists, the copy they work on, and what is kept of that copy.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgExecutor, PgPool};
use uuid::Uuid;

use crate::scenarios::{self, Whole};
use crate::{DbError, DbResult, sending};

#[derive(Clone, Debug, FromRow)]
pub struct CampaignRow {
    pub id: Uuid,
    pub engagement_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub settings: Settings,
    /// Sealed.
    pub test_token: Vec<u8>,
    pub tested_at: Option<DateTime<Utc>>,
    pub version: i32,
    pub version_since: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    pub begins: Option<DateTime<Utc>>,
    pub paused_at: Option<DateTime<Utc>>,
    pub paused_why: Option<String>,
    /// Sealed.
    pub paused_reason: Option<Vec<u8>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub link_origin: Option<String>,
    pub backup: Option<String>,
    /// When all of the mailbox for reports was read for it for the last time.
    pub reports_read: Option<DateTime<Utc>>,
    /// Its own copy.
    pub scenario_id: Uuid,
}

/// What people change.
#[derive(Clone, Debug, PartialEq, FromRow)]
pub struct Settings {
    pub name: String,
    pub sender_id: Option<Uuid>,
    pub web_address_id: Option<Uuid>,
    pub leave_out: bool,
    pub start_date: Option<NaiveDate>,
    pub start_time: NaiveTime,
    pub days: i32,
    pub hours_from: Option<NaiveTime>,
    pub hours_to: Option<NaiveTime>,
    pub close_links: bool,
    pub picture: bool,
}

pub(crate) const CAMPAIGN: &str = "SELECT c.*, s.id AS scenario_id FROM campaigns c \
    JOIN scenarios s ON s.campaign_id = c.id";

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<CampaignRow>> {
    let sql = format!("{CAMPAIGN} WHERE c.id = $1");
    Ok(sqlx::query_as(&sql).bind(id).fetch_optional(pool).await?)
}

/// The newest first.
pub async fn list(pool: &PgPool, engagement: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!("{CAMPAIGN} WHERE c.engagement_id = $1 ORDER BY c.created DESC, c.id");
    Ok(sqlx::query_as(&sql)
        .bind(engagement)
        .fetch_all(pool)
        .await?)
}

/// Those of a company that were started. The newest first.
pub async fn started(pool: &PgPool, company: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} JOIN engagements e ON e.id = c.engagement_id \
         WHERE e.company_id = $1 AND c.started_at IS NOT NULL ORDER BY c.started_at DESC, c.id"
    );
    Ok(sqlx::query_as(&sql).bind(company).fetch_all(pool).await?)
}

/// Those that were started in all companies where the account has a role. The newest first.
pub async fn started_for(pool: &PgPool, user: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} JOIN engagements e ON e.id = c.engagement_id \
         WHERE e.company_id IN (SELECT company_id FROM company_members WHERE user_id = $1) \
             AND c.started_at IS NOT NULL ORDER BY c.started_at DESC, c.id"
    );
    Ok(sqlx::query_as(&sql).bind(user).fetch_all(pool).await?)
}

/// Those of a company that are not over, drafts among them.
pub async fn not_over(pool: &PgPool, company: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} JOIN engagements e ON e.id = c.engagement_id \
         WHERE e.company_id = $1 AND c.ended_at IS NULL ORDER BY c.created, c.id"
    );
    Ok(sqlx::query_as(&sql).bind(company).fetch_all(pool).await?)
}

/// Those at these web addresses that are not over.
pub async fn at_addresses(pool: &PgPool, addresses: &[Uuid]) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} WHERE c.web_address_id = ANY($1) AND c.ended_at IS NULL ORDER BY c.created, c.id"
    );
    Ok(sqlx::query_as(&sql).bind(addresses).fetch_all(pool).await?)
}

/// Its email went to an operator just now.
pub async fn tested(pool: &PgPool, id: Uuid) -> DbResult<()> {
    let sql = "UPDATE campaigns SET tested_at = now() WHERE id = $1";
    sqlx::query(sql).bind(id).execute(pool).await?;
    Ok(())
}

/// A new draft with its copy.
pub async fn insert(
    pool: &PgPool,
    company: Uuid,
    engagement: Uuid,
    name: &str,
    test_token: &[u8],
    copy: &Whole,
) -> DbResult<Option<CampaignRow>> {
    let mut tx = pool.begin().await?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO campaigns (id, engagement_id, name, test_token) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(engagement)
    .bind(name)
    .bind(test_token)
    .execute(&mut *tx)
    .await?;
    scenarios::add(&mut tx, Some(company), Some(id), copy).await?;
    tx.commit().await?;
    get(pool, id).await
}

#[derive(Clone, Debug, FromRow)]
pub struct ListRow {
    pub id: Uuid,
    pub name: String,
    pub people: i64,
}

pub async fn lists(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<ListRow>> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, \
                (SELECT count(*) FROM people_list_members m WHERE m.list_id = l.id) AS people \
         FROM campaign_lists c JOIN people_lists l ON l.id = c.list_id \
         WHERE c.campaign_id = $1 ORDER BY lower(l.name), l.id",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// Everybody who takes part: their id in the company, and sealed what is known of them. Returns
/// the ids of their participations in the same order.
pub async fn add_participations(
    conn: &mut PgConnection,
    campaign: Uuid,
    people: Vec<(Uuid, Vec<u8>)>,
) -> DbResult<Vec<Uuid>> {
    let ids: Vec<Uuid> = people.iter().map(|_| Uuid::new_v4()).collect();
    let (people, data): (Vec<Uuid>, Vec<Vec<u8>>) = people.into_iter().unzip();
    sqlx::query(
        "INSERT INTO participations (id, campaign_id, person_id, data) \
         SELECT p.id, $1, p.person, p.data \
         FROM unnest($2::uuid[], $3::uuid[], $4::bytea[]) AS p (id, person, data)",
    )
    .bind(campaign)
    .bind(&ids)
    .bind(people)
    .bind(data)
    .execute(conn)
    .await?;
    Ok(ids)
}

pub async fn participations(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<(Uuid, Vec<u8>)>> {
    let sql = "SELECT id, data FROM participations WHERE campaign_id = $1 ORDER BY id";
    Ok(sqlx::query_as(sql).bind(campaign).fetch_all(pool).await?)
}

/// What was known of one of them at the start.
pub async fn participation(pool: &PgPool, id: Uuid) -> DbResult<Option<Vec<u8>>> {
    let sql = "SELECT data FROM participations WHERE id = $1";
    Ok(sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

// ---- its steps ----

/// When the parts of a draft changed last.
#[derive(Clone, Copy, Debug, FromRow)]
pub struct Parts {
    scenario: DateTime<Utc>,
    address: DateTime<Utc>,
    sender: DateTime<Utc>,
}

/// `None` while there is no address or no sender.
pub async fn parts(pool: &PgPool, c: &CampaignRow) -> DbResult<Option<Parts>> {
    Ok(sqlx::query_as(
        "SELECT s.updated AS scenario, w.updated AS address, m.updated AS sender \
         FROM campaigns c JOIN scenarios s ON s.campaign_id = c.id \
         JOIN web_addresses w ON w.id = c.web_address_id \
         JOIN senders m ON m.id = c.sender_id WHERE c.id = $1",
    )
    .bind(c.id)
    .fetch_optional(pool)
    .await?)
}

pub struct Start {
    pub engagement_updated: DateTime<Utc>,
    pub parts: Parts,
    pub at: DateTime<Utc>,
    pub begins: DateTime<Utc>,
    pub link_origin: String,
    /// Their ids in the company, and sealed what is known of them, in the order in which they get
    /// the email.
    pub people: Vec<(Uuid, Vec<u8>)>,
    /// When each of them gets it.
    pub times: Vec<DateTime<Utc>>,
}

/// Starts exactly what was looked at. False when anything of it is different by now: nothing that
/// nobody checked must go out.
pub async fn start(pool: &PgPool, seen: &CampaignRow, s: Start) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let (address, sender) = (seen.settings.web_address_id, seen.settings.sender_id);
    // Whoever stops the engagement is either before or behind this.
    for (sql, id, updated) in [
        (
            "SELECT 1 FROM engagements WHERE id = $1 AND updated = $2 FOR SHARE",
            Some(seen.engagement_id),
            s.engagement_updated,
        ),
        (
            "SELECT 1 FROM scenarios WHERE id = $1 AND updated = $2 FOR SHARE",
            Some(seen.scenario_id),
            s.parts.scenario,
        ),
        (
            "SELECT 1 FROM campaigns WHERE id = $1 AND updated = $2 AND started_at IS NULL \
             FOR UPDATE",
            Some(seen.id),
            seen.updated,
        ),
        (
            "SELECT 1 FROM web_addresses WHERE id = $1 AND updated = $2 FOR SHARE",
            address,
            s.parts.address,
        ),
        (
            "SELECT 1 FROM senders WHERE id = $1 AND updated = $2 FOR SHARE",
            sender,
            s.parts.sender,
        ),
    ] {
        let same = sqlx::query(sql).bind(id).bind(updated);
        if same.fetch_optional(&mut *tx).await?.is_none() {
            return Ok(false);
        }
    }
    sqlx::query(
        "UPDATE campaigns SET started_at = $2, version_since = $2, begins = $3, \
         link_origin = $4, updated = clock_timestamp() WHERE id = $1",
    )
    .bind(seen.id)
    .bind(s.at)
    .bind(s.begins)
    .bind(s.link_origin)
    .execute(&mut *tx)
    .await?;
    let ids = add_participations(&mut tx, seen.id, s.people).await?;
    sending::set_plan(&mut tx, &ids, &s.times).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn set_backup(pool: &PgPool, id: Uuid, result: &str) -> DbResult<()> {
    let sql = "UPDATE campaigns SET backup = $2 WHERE id = $1";
    sqlx::query(sql).bind(id).bind(result).execute(pool).await?;
    Ok(())
}

/// The condition for a campaign that still goes on.
const GOES_ON: &str = "started_at IS NOT NULL AND ended_at IS NULL";

/// False when it is paused already, or does not go on.
pub async fn pause(pool: &PgPool, id: Uuid, why: &str) -> DbResult<bool> {
    let sql = format!(
        "UPDATE campaigns SET paused_at = clock_timestamp(), paused_why = $2, \
         updated = clock_timestamp() WHERE id = $1 AND {GOES_ON} AND paused_at IS NULL"
    );
    let done = sqlx::query(&sql).bind(id).bind(why).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}

/// Pauses these campaigns because of a problem with sending, with a sealed reason. Returns those
/// that went on until now.
pub async fn pause_sending(pool: &PgPool, ids: &[Uuid], reason: &[u8]) -> DbResult<Vec<Uuid>> {
    let sql = format!(
        "UPDATE campaigns SET paused_at = clock_timestamp(), paused_why = 'sender', \
         paused_reason = $2, updated = clock_timestamp() \
         WHERE id = ANY($1) AND {GOES_ON} AND paused_at IS NULL RETURNING id"
    );
    let ids = sqlx::query_scalar(&sql).bind(ids).bind(reason);
    Ok(ids.fetch_all(pool).await?)
}

/// Continues a campaign as it was looked at. `plan` says when so many emails are due that have not
/// left. False when anything changed meanwhile.
pub async fn go_on(
    pool: &PgPool,
    seen: &CampaignRow,
    plan: impl FnOnce(usize) -> Vec<DateTime<Utc>>,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let sql = format!(
        "UPDATE campaigns SET paused_at = NULL, paused_why = NULL, paused_reason = NULL, \
         failed_in_row = 0, updated = clock_timestamp() \
         WHERE id = $1 AND updated = $2 AND {GOES_ON} AND paused_at IS NOT NULL"
    );
    let done = sqlx::query(&sql).bind(seen.id).bind(seen.updated);
    if done.execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(false);
    }
    let rest = sending::planned(&mut tx, seen.id).await?;
    sending::set_plan(&mut tx, &rest, &plan(rest.len())).await?;
    tx.commit().await?;
    Ok(true)
}

/// Gives the emails of a campaign as it was looked at new times, like [`go_on`], while it goes on.
pub async fn plan_again(
    pool: &PgPool,
    seen: &CampaignRow,
    plan: impl FnOnce(usize) -> Vec<DateTime<Utc>>,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let sql = format!(
        "UPDATE campaigns SET updated = clock_timestamp() \
         WHERE id = $1 AND updated = $2 AND {GOES_ON} AND paused_at IS NULL"
    );
    let done = sqlx::query(&sql).bind(seen.id).bind(seen.updated);
    if done.execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(false);
    }
    let rest = sending::planned(&mut tx, seen.id).await?;
    sending::set_plan(&mut tx, &rest, &plan(rest.len())).await?;
    tx.commit().await?;
    Ok(true)
}

/// False when it does not go on anyway.
pub async fn end(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    let sql = format!(
        "UPDATE campaigns SET ended_at = clock_timestamp(), paused_at = NULL, paused_why = NULL, \
         paused_reason = NULL, updated = clock_timestamp() WHERE id = $1 AND {GOES_ON}"
    );
    let done = sqlx::query(&sql).bind(id).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}

/// What still goes on in a stopped engagement is paused from its stop on. Returns the names.
pub(crate) async fn pause_stopped(
    tx: &mut PgConnection,
    engagement: Uuid,
) -> DbResult<Vec<String>> {
    let sql = format!(
        "UPDATE campaigns c SET paused_at = e.stopped_at, paused_why = 'stopped', \
         updated = clock_timestamp() FROM engagements e \
         WHERE e.id = $1 AND c.engagement_id = e.id AND {GOES_ON} AND c.paused_at IS NULL \
         RETURNING c.name"
    );
    Ok(sqlx::query_scalar(&sql)
        .bind(engagement)
        .fetch_all(tx)
        .await?)
}

/// After a restore nobody knows which emails went out since the backup. Returns how many there are.
/// All of them are in a backup, even in the one from their start, which could not say so yet.
pub async fn pause_restored(tx: &mut PgConnection) -> DbResult<u64> {
    let sql = format!(
        "UPDATE campaigns SET paused_at = clock_timestamp(), paused_why = 'restored', \
         paused_reason = NULL, backup = COALESCE(backup, 'made'), updated = clock_timestamp() \
         WHERE {GOES_ON}"
    );
    Ok(sqlx::query(&sql).execute(tx).await?.rows_affected())
}

/// What does not belong to the company or the engagement of the campaign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Sender,
    Address,
    List,
}

/// Saves over exactly what `seen` has. `None` when it is another one by now.
pub async fn save(
    pool: &PgPool,
    company: Uuid,
    seen: &CampaignRow,
    s: &Settings,
    lists: &[Uuid],
) -> DbResult<Option<Result<CampaignRow, Refused>>> {
    let mut tx = pool.begin().await?;
    let there = sqlx::query("SELECT 1 FROM campaigns WHERE id = $1 AND updated = $2 FOR UPDATE")
        .bind(seen.id)
        .bind(seen.updated)
        .fetch_optional(&mut *tx)
        .await?;
    if there.is_none() {
        return Ok(None);
    }
    for (table, column, owner, id, refused) in [
        (
            "senders",
            "company_id",
            company,
            s.sender_id,
            Refused::Sender,
        ),
        (
            "web_addresses",
            "engagement_id",
            seen.engagement_id,
            s.web_address_id,
            Refused::Address,
        ),
    ] {
        let Some(id) = id else { continue };
        let sql = format!("SELECT 1 FROM {table} WHERE id = $1 AND {column} = $2 FOR KEY SHARE");
        let found = sqlx::query(&sql).bind(id).bind(owner);
        if found.fetch_optional(&mut *tx).await?.is_none() {
            return Ok(Some(Err(refused)));
        }
    }
    let known = "SELECT id FROM people_lists WHERE id = ANY($1) AND company_id = $2 FOR KEY SHARE";
    let known: Vec<Uuid> = sqlx::query_scalar(known)
        .bind(lists)
        .bind(company)
        .fetch_all(&mut *tx)
        .await?;
    if lists.iter().any(|id| !known.contains(id)) {
        return Ok(Some(Err(Refused::List)));
    }
    sqlx::query("DELETE FROM campaign_lists WHERE campaign_id = $1 AND NOT list_id = ANY($2)")
        .bind(seen.id)
        .bind(&known)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO campaign_lists (campaign_id, list_id) SELECT $1, unnest($2::uuid[]) \
         ON CONFLICT DO NOTHING",
    )
    .bind(seen.id)
    .bind(&known)
    .execute(&mut *tx)
    .await?;
    // Nobody has tried it out with another mail server or address yet.
    sqlx::query(
        "UPDATE campaigns SET name = $2, sender_id = $3, web_address_id = $4, leave_out = $5, \
         start_date = $6, start_time = $7, days = $8, hours_from = $9, hours_to = $10, \
         close_links = $11, picture = $12, updated = clock_timestamp(), \
         tested_at = CASE WHEN (sender_id, web_address_id) IS NOT DISTINCT FROM ($3, $4) \
             THEN tested_at END WHERE id = $1",
    )
    .bind(seen.id)
    .bind(&s.name)
    .bind(s.sender_id)
    .bind(s.web_address_id)
    .bind(s.leave_out)
    .bind(s.start_date)
    .bind(s.start_time)
    .bind(s.days)
    .bind(s.hours_from)
    .bind(s.hours_to)
    .bind(s.close_links)
    .bind(s.picture)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(get(pool, seen.id).await?.map(Ok))
}

pub enum Deleted {
    /// With the storage keys of its files.
    Done(Vec<String>),
    /// It has started, so it stays.
    Started,
    Gone,
}

/// Removes a draft with its copy.
pub async fn delete(pool: &PgPool, c: &CampaignRow) -> DbResult<Deleted> {
    let mut tx = pool.begin().await?;
    scenarios::lock(&mut tx, c.scenario_id).await?;
    let started: Option<bool> =
        sqlx::query_scalar("SELECT started_at IS NOT NULL FROM campaigns WHERE id = $1 FOR UPDATE")
            .bind(c.id)
            .fetch_optional(&mut *tx)
            .await?;
    match started {
        None => return Ok(Deleted::Gone),
        Some(true) => return Ok(Deleted::Started),
        Some(false) => {}
    }
    let keys = scenarios::remove_files(&mut tx, c.scenario_id).await?;
    sqlx::query("DELETE FROM campaigns WHERE id = $1")
        .bind(c.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Deleted::Done(keys))
}

/// Removes all campaigns of an engagement with everything that is kept of them, and returns the
/// ids of files that nothing shows any more.
pub(crate) async fn delete_all(tx: &mut PgConnection, engagement: Uuid) -> DbResult<Vec<Uuid>> {
    let files = sqlx::query_scalar(
        "WITH copies AS (SELECT s.id, c.id AS campaign_id FROM scenarios s \
             JOIN campaigns c ON c.id = s.campaign_id WHERE c.engagement_id = $1) \
         SELECT f.file_id FROM copies s JOIN stages t ON t.scenario_id = s.id \
             JOIN stage_files f ON f.stage_id = t.id \
         UNION SELECT f.file_id FROM copies s JOIN scenario_emails e ON e.scenario_id = s.id \
             JOIN email_files f ON f.email_id = e.id \
         UNION SELECT f.file_id FROM copies s \
             JOIN campaign_versions v ON v.campaign_id = s.campaign_id \
             JOIN campaign_version_files f ON f.version_id = v.id",
    )
    .bind(engagement)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM campaigns WHERE engagement_id = $1")
        .bind(engagement)
        .execute(tx)
        .await?;
    Ok(files)
}

// ---- what they need ----

#[derive(Clone, Copy, Debug)]
pub enum Uses {
    /// From which emails still go out.
    Sender(Uuid),
    /// Where links still lead.
    Address(Uuid),
    /// Whose passwords were asked for, also long ago.
    Service(Uuid),
}

/// The campaigns that cannot do without it.
pub async fn using(db: impl PgExecutor<'_>, what: Uses) -> DbResult<Vec<CampaignRow>> {
    let (condition, id) = match what {
        Uses::Sender(id) => ("c.ended_at IS NULL AND c.sender_id = $1", id),
        Uses::Address(id) => ("c.ended_at IS NULL AND c.web_address_id = $1", id),
        Uses::Service(id) => (
            "(EXISTS (SELECT 1 FROM stages t WHERE t.scenario_id = s.id AND t.service_id = $1) \
              OR EXISTS (SELECT 1 FROM campaign_versions v, \
                jsonb_array_elements(v.content -> 'stages') t \
                WHERE v.campaign_id = c.id AND t -> 'service' ->> 'id' = $1::text))",
            id,
        ),
    };
    let sql = format!(
        "{CAMPAIGN} WHERE c.started_at IS NOT NULL AND {condition} ORDER BY lower(c.name), c.id"
    );
    Ok(sqlx::query_as(&sql).bind(id).fetch_all(db).await?)
}

// ---- versions ----

/// The parts of a page or an email that people get to see, with the files in `files`.
const FILES: &str = "COALESCE((SELECT jsonb_agg(jsonb_build_object('id', f.file_id, \
    'path', f.path, 'content_type', o.content_type, 'size', o.size) ORDER BY f.path) \
    FROM {files} f JOIN stored_files o ON o.id = f.file_id WHERE f.{owner}), '[]')";

/// Before the copy of a campaign changes: keeps what people got to see so far, if it has started.
/// The scenario is locked already.
pub(crate) async fn keep_version(tx: &mut PgConnection, scenario: Uuid) -> DbResult<()> {
    let campaign: Option<(Uuid, bool, bool)> = sqlx::query_as(
        "SELECT c.id, c.started_at IS NOT NULL, c.ended_at IS NOT NULL FROM campaigns c \
         JOIN scenarios s ON s.campaign_id = c.id WHERE s.id = $1 FOR UPDATE OF c",
    )
    .bind(scenario)
    .fetch_optional(&mut *tx)
    .await?;
    let campaign = match campaign {
        None | Some((_, false, _)) => return Ok(()),
        Some((_, _, true)) => return Err(DbError::CampaignEnded),
        Some((id, true, false)) => id,
    };
    // Not the beginning of this transaction, which may have waited for another one.
    let until: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    let files = |table, owner| FILES.replace("{files}", table).replace("{owner}", owner);
    let sql = format!(
        "INSERT INTO campaign_versions (id, campaign_id, number, since, until, content) \
         SELECT $1, c.id, c.version, c.version_since, $2, jsonb_build_object( \
             'redirect_url', s.redirect_url, \
             'email', (SELECT jsonb_build_object('subject', e.subject, 'html', e.html, \
                 'text', e.text, 'attachments', e.attachments, 'files', {}) \
                 FROM scenario_emails e WHERE e.scenario_id = s.id), \
             'stages', COALESCE((SELECT jsonb_agg(jsonb_build_object('id', t.id, \
                 'name', t.name, 'slug', t.slug, 'html', t.html, \
                 'service', CASE WHEN v.id IS NOT NULL \
                     THEN jsonb_build_object('id', v.id, 'name', v.name) END, \
                 'fields', t.fields, 'rules', t.rules, 'files', {}) ORDER BY t.position) \
                 FROM stages t LEFT JOIN services v ON v.id = t.service_id \
                 WHERE t.scenario_id = s.id), '[]')) \
         FROM campaigns c JOIN scenarios s ON s.campaign_id = c.id WHERE c.id = $3",
        files("email_files", "email_id = e.id"),
        files("stage_files", "stage_id = t.id"),
    );
    let version = Uuid::new_v4();
    sqlx::query(&sql)
        .bind(version)
        .bind(until)
        .bind(campaign)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO campaign_version_files (version_id, file_id) \
         SELECT $1, f.file_id FROM stages t JOIN stage_files f ON f.stage_id = t.id \
             WHERE t.scenario_id = $2 \
         UNION SELECT $1, f.file_id FROM scenario_emails e JOIN email_files f \
             ON f.email_id = e.id WHERE e.scenario_id = $2",
    )
    .bind(version)
    .bind(scenario)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE campaigns SET version = version + 1, version_since = $2, updated = $2 \
         WHERE id = $1",
    )
    .bind(campaign)
    .bind(until)
    .execute(tx)
    .await?;
    Ok(())
}

#[derive(Clone, Debug, FromRow)]
pub struct VersionRow {
    pub id: Uuid,
    pub number: i32,
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
}

/// The oldest first.
pub async fn versions(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<VersionRow>> {
    Ok(sqlx::query_as(
        "SELECT id, number, since, until FROM campaign_versions WHERE campaign_id = $1 \
         ORDER BY number",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// One version, and what it had.
pub async fn version(
    pool: &PgPool,
    campaign: Uuid,
    number: i32,
) -> DbResult<Option<(VersionRow, Value)>> {
    #[derive(FromRow)]
    struct Row {
        #[sqlx(flatten)]
        version: VersionRow,
        content: Value,
    }
    let row: Option<Row> =
        sqlx::query_as("SELECT * FROM campaign_versions WHERE campaign_id = $1 AND number = $2")
            .bind(campaign)
            .bind(number)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|r| (r.version, r.content)))
}

/// Whether a version has this file.
pub async fn version_has(pool: &PgPool, version: Uuid, file: Uuid) -> DbResult<bool> {
    let sql = "SELECT 1 FROM campaign_version_files WHERE version_id = $1 AND file_id = $2";
    let found = sqlx::query(sql).bind(version).bind(file);
    Ok(found.fetch_optional(pool).await?.is_some())
}
