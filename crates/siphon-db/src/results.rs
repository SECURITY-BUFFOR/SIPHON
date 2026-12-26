//! What agents delivered, once it is opened: `submissions` and `submission_passwords`.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::DbResult;
use crate::agent_events::EventRow;
use crate::audit::{self, NewEntry};
use crate::review;

/// `pg_advisory_xact_lock` number of [`Opening`].
const OPENING_LOCK: i64 = 0x5349_5048_4F4E_0003;

/// So many bytes of sealed data are read at once: an agent says how large its results are.
pub const PORTION: i64 = 16 * 1024 * 1024;

/// The ids of the first rows of `source` that are not too much together, and always of the first
/// one. `source` has an `id` and a `size` for each.
pub(crate) fn portion(source: &str, order: &str) -> String {
    format!(
        "SELECT id FROM (SELECT id, sum(size) OVER o AS all_sizes, row_number() OVER o AS place \
             FROM ({source}) s WINDOW o AS (ORDER BY {order})) s \
         WHERE all_sizes <= {PORTION} OR place = 1"
    )
}

/// When the email of a participation left, each time that it did.
pub(crate) const LEFT: &str = "array_remove(p.left_before || ARRAY[p.claimed_at, \
     CASE WHEN p.sending = 'sent' THEN p.settled_at END], NULL)";

/// An event with what the server knows about it.
#[derive(Clone, Debug, FromRow)]
pub struct Delivered {
    #[sqlx(flatten)]
    pub event: EventRow,
    /// Nobody looked into it before.
    pub first: bool,
    pub agent: String,
    pub engagement: String,
    /// The campaign, if this engagement has it.
    pub campaign: Option<String>,
    /// Whose participation it is, if this campaign has it.
    pub who: Option<Uuid>,
    /// The agent got this campaign at some time.
    pub given: bool,
}

const DELIVERED: &str = "SELECT e.*, e.opened_at IS NULL AS first, a.name AS agent, \
     g.name AS engagement, c.name AS campaign, p.person_id AS who, \
     EXISTS (SELECT 1 FROM campaign_agents o \
         WHERE o.campaign_id = e.campaign_id AND o.agent_id = e.agent_id) AS given \
     FROM agent_events e JOIN agents a ON a.id = e.agent_id \
     JOIN engagements g ON g.id = e.engagement_id \
     LEFT JOIN campaigns c ON c.id = e.campaign_id AND c.engagement_id = e.engagement_id \
     LEFT JOIN participations p ON p.id = e.person_id AND p.campaign_id = c.id";

/// What became of an event.
pub struct Opened<'a> {
    pub id: Uuid,
    /// Sealed.
    pub details: Option<&'a [u8]>,
    pub problem: Option<&'a str>,
    pub not_given: bool,
}

pub struct NewSubmission<'a> {
    pub id: Uuid,
    pub participation: Uuid,
    pub stage: Uuid,
    pub service: Option<Uuid>,
    /// Sealed.
    pub answers: &'a [u8],
}

pub struct NewPassword<'a> {
    pub submission: Uuid,
    pub position: i32,
    pub same: Uuid,
    /// Both sealed.
    pub looks: &'a [u8],
    pub password: &'a [u8],
}

/// What happened with a link before.
#[derive(Clone, Debug, FromRow)]
pub struct Earlier {
    pub id: Uuid,
    pub participation: Uuid,
    pub kind: String,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    pub clock_offset_ms: i64,
    /// Sealed.
    pub details: Vec<u8>,
    pub mark: Option<String>,
}

/// When the email of a participation left.
#[derive(Clone, Debug, FromRow)]
pub struct SentRow {
    pub participation: Uuid,
    pub times: Vec<DateTime<Utc>>,
}

/// A password that somebody typed before.
#[derive(Clone, Debug, FromRow)]
pub struct KnownPassword {
    pub person: Uuid,
    pub same: Uuid,
    /// Sealed.
    pub password: Vec<u8>,
}

/// Only one server at a time opens events, so that it sees all passwords that came before.
pub struct Opening(Transaction<'static, Postgres>);

impl Opening {
    pub async fn begin(pool: &PgPool) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(OPENING_LOCK)
            .execute(&mut *tx)
            .await?;
        Ok(Self(tx))
    }

    /// The next events that nobody looked into, in the order in which they came.
    pub async fn new_ones(&mut self, limit: i64) -> DbResult<Vec<Delivered>> {
        const ORDER: &str = "received, agent_id, number";
        let first = format!(
            "SELECT id, {ORDER}, octet_length(sealed) AS size FROM agent_events \
             WHERE opened_at IS NULL AND NOT test ORDER BY {ORDER} LIMIT $1"
        );
        let sql = format!(
            "{DELIVERED} WHERE e.id IN ({}) ORDER BY e.received, e.agent_id, e.number",
            portion(&first, ORDER)
        );
        let rows = sqlx::query_as(&sql).bind(limit).fetch_all(&mut *self.0);
        Ok(rows.await?)
    }

    /// Those of these events that still have a problem.
    pub async fn again(&mut self, ids: &[Uuid]) -> DbResult<Vec<Delivered>> {
        let sql = format!("{DELIVERED} WHERE e.id = ANY($1) AND e.problem IS NOT NULL");
        let rows = sqlx::query_as(&sql).bind(ids).fetch_all(&mut *self.0);
        Ok(rows.await?)
    }

    /// What happened with the links of these participations so far, as far as it is opened, and
    /// when their emails left.
    pub async fn history(
        &mut self,
        participations: &[Uuid],
    ) -> DbResult<(Vec<Earlier>, Vec<SentRow>)> {
        let earlier = sqlx::query_as(
            "SELECT e.id, e.person_id AS participation, e.kind, e.stage_id AS stage, e.at, \
                 e.clock_offset_ms, e.details, e.mark \
             FROM participations p JOIN agent_events e \
                 ON e.campaign_id = p.campaign_id AND e.person_id = p.id \
             WHERE p.id = ANY($1) AND NOT e.test AND e.details IS NOT NULL AND e.problem IS NULL",
        )
        .bind(participations)
        .fetch_all(&mut *self.0)
        .await?;
        let sent = sqlx::query_as(&format!(
            "SELECT p.id AS participation, {LEFT} AS times FROM participations p \
             WHERE p.id = ANY($1)"
        ))
        .bind(participations)
        .fetch_all(&mut *self.0)
        .await?;
        Ok((earlier, sent))
    }

    /// What these people typed in any campaign, each password once.
    pub async fn passwords(&mut self, people: &[Uuid]) -> DbResult<Vec<KnownPassword>> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT ON (p.person_id, w.same) p.person_id AS person, w.same, w.password \
             FROM participations p JOIN submissions s ON s.participation_id = p.id \
             JOIN submission_passwords w ON w.submission_id = s.id \
             WHERE p.person_id = ANY($1) ORDER BY p.person_id, w.same",
        )
        .bind(people)
        .fetch_all(&mut *self.0)
        .await?)
    }

    /// Stores everything. Returns the campaigns whose closed reviews this opened again.
    pub async fn store(
        &mut self,
        opened: &[Opened<'_>],
        submissions: &[NewSubmission<'_>],
        passwords: &[NewPassword<'_>],
        marks: &[(Uuid, Option<&str>)],
        campaigns: &[Uuid],
    ) -> DbResult<Vec<Uuid>> {
        let tx = &mut *self.0;
        review::lock(tx, campaigns).await?;
        sqlx::query(
            "UPDATE agent_events e SET opened_at = COALESCE(e.opened_at, now()), \
                 details = n.details, problem = n.problem, not_given = n.not_given \
             FROM unnest($1::uuid[], $2::bytea[], $3::text[], $4::boolean[]) \
                 n (id, details, problem, not_given) WHERE e.id = n.id",
        )
        .bind(opened.iter().map(|o| o.id).collect::<Vec<_>>())
        .bind(opened.iter().map(|o| o.details).collect::<Vec<_>>())
        .bind(opened.iter().map(|o| o.problem).collect::<Vec<_>>())
        .bind(opened.iter().map(|o| o.not_given).collect::<Vec<_>>())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE agent_events e SET mark = n.mark \
             FROM unnest($1::uuid[], $2::text[]) n (id, mark) WHERE e.id = n.id",
        )
        .bind(marks.iter().map(|(id, _)| *id).collect::<Vec<_>>())
        .bind(marks.iter().map(|(_, mark)| *mark).collect::<Vec<_>>())
        .execute(&mut *tx)
        .await?;
        self.keep(submissions, passwords).await
    }

    /// These submissions as they were opened before.
    pub async fn opened(&mut self, ids: &[Uuid]) -> DbResult<Vec<Delivered>> {
        let sql = format!("{DELIVERED} JOIN submissions s ON s.id = e.id WHERE e.id = ANY($1)");
        let rows = sqlx::query_as(&sql).bind(ids).fetch_all(&mut *self.0);
        Ok(rows.await?)
    }

    /// Stores these submissions anew, in place of what was made of them before. Returns the
    /// campaigns whose closed reviews this opened again.
    pub async fn replace(
        &mut self,
        submissions: &[NewSubmission<'_>],
        passwords: &[NewPassword<'_>],
        campaign: Uuid,
    ) -> DbResult<Vec<Uuid>> {
        review::lock(&mut self.0, &[campaign]).await?;
        self.keep(submissions, passwords).await
    }

    async fn keep(
        &mut self,
        submissions: &[NewSubmission<'_>],
        passwords: &[NewPassword<'_>],
    ) -> DbResult<Vec<Uuid>> {
        let tx = &mut *self.0;
        let ids: Vec<Uuid> = submissions.iter().map(|s| s.id).collect();
        sqlx::query("DELETE FROM submissions WHERE id = ANY($1)")
            .bind(&ids)
            .execute(&mut *tx)
            .await?;
        let of = submissions.iter();
        sqlx::query(
            "INSERT INTO submissions (id, participation_id, stage_id, service_id, answers) \
             SELECT n.id, n.participation, n.stage, v.id, n.answers \
             FROM unnest($1::uuid[], $2::uuid[], $3::uuid[], $4::uuid[], $5::bytea[]) \
                 n (id, participation, stage, service, answers) \
             LEFT JOIN services v ON v.id = n.service",
        )
        .bind(of.clone().map(|s| s.id).collect::<Vec<_>>())
        .bind(of.clone().map(|s| s.participation).collect::<Vec<_>>())
        .bind(of.clone().map(|s| s.stage).collect::<Vec<_>>())
        .bind(of.clone().map(|s| s.service).collect::<Vec<_>>())
        .bind(of.map(|s| s.answers).collect::<Vec<_>>())
        .execute(&mut *tx)
        .await?;
        let of = passwords.iter();
        sqlx::query(
            "INSERT INTO submission_passwords (submission_id, position, same, looks, password) \
             SELECT * FROM unnest($1::uuid[], $2::integer[], $3::uuid[], $4::bytea[], $5::bytea[])",
        )
        .bind(of.clone().map(|p| p.submission).collect::<Vec<_>>())
        .bind(of.clone().map(|p| p.position).collect::<Vec<_>>())
        .bind(of.clone().map(|p| p.same).collect::<Vec<_>>())
        .bind(of.clone().map(|p| p.looks).collect::<Vec<_>>())
        .bind(of.map(|p| p.password).collect::<Vec<_>>())
        .execute(&mut *tx)
        .await?;
        review::late(tx, &ids).await
    }

    /// Everything holds from now on, together with its entries in the audit log.
    pub async fn finish(mut self, entries: &[NewEntry<'_>]) -> DbResult<()> {
        for entry in entries {
            audit::append_to(&mut self.0, *entry).await?;
        }
        self.0.commit().await?;
        Ok(())
    }
}

/// The events with a problem, and how large they are.
pub async fn with_problem(pool: &PgPool) -> DbResult<Vec<(Uuid, i64)>> {
    let sql = "SELECT id, octet_length(sealed)::bigint FROM agent_events \
               WHERE problem IS NOT NULL ORDER BY received";
    Ok(sqlx::query_as(sql).fetch_all(pool).await?)
}

// ---- after a page was corrected ----

/// Campaigns whose answers were read with older pages than they have now, with that version.
pub async fn corrected(pool: &PgPool) -> DbResult<Vec<(Uuid, i32)>> {
    let sql = "SELECT id, version FROM campaigns WHERE version > read_version ORDER BY id";
    let all: Vec<_> = sqlx::query_as(sql).fetch_all(pool).await?;
    if !all.is_empty() {
        // Whoever opens answers now may have read the pages before they were corrected.
        drop(Opening::begin(pool).await?);
    }
    Ok(all)
}

/// All answers of a campaign were read with this version of its pages.
pub async fn read_with(pool: &PgPool, campaign: Uuid, version: i32) -> DbResult<()> {
    let sql = "UPDATE campaigns SET read_version = $2 WHERE id = $1 AND read_version < $2";
    let done = sqlx::query(sql).bind(campaign).bind(version);
    done.execute(pool).await?;
    Ok(())
}

/// A form as it was read.
#[derive(Clone, Debug, FromRow)]
pub struct FormRow {
    pub id: Uuid,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    /// Sealed.
    pub answers: Vec<u8>,
    /// Of the original.
    pub size: i64,
}

/// The next forms of a campaign in the order of their ids, after this one.
pub async fn forms(pool: &PgPool, campaign: Uuid, after: Uuid) -> DbResult<Vec<FormRow>> {
    let next = "SELECT s.id, octet_length(s.answers) AS size FROM participations p \
                JOIN submissions s ON s.participation_id = p.id \
                WHERE p.campaign_id = $1 AND s.id > $2 ORDER BY s.id LIMIT 1000";
    Ok(sqlx::query_as(&format!(
        "SELECT s.id, s.stage_id AS stage, e.at, s.answers, \
             octet_length(e.sealed)::bigint AS size \
         FROM submissions s JOIN agent_events e ON e.id = s.id \
         WHERE s.id IN ({}) ORDER BY s.id",
        portion(next, "id")
    ))
    .bind(campaign)
    .bind(after)
    .fetch_all(pool)
    .await?)
}

/// A page of a campaign as it was until then, or as it is.
#[derive(Clone, Debug, FromRow)]
pub struct PageRow {
    pub id: Uuid,
    pub until: Option<DateTime<Utc>>,
    pub service: Option<Uuid>,
    pub fields: Value,
}

/// All pages that a campaign has or had, the oldest first.
pub async fn pages(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<PageRow>> {
    Ok(sqlx::query_as(
        "SELECT (t ->> 'id')::uuid AS id, v.until, (t #>> '{service,id}')::uuid AS service, \
             t -> 'fields' AS fields \
         FROM campaign_versions v, jsonb_array_elements(v.content -> 'stages') t \
         WHERE v.campaign_id = $1 \
         UNION ALL \
         SELECT t.id, NULL, t.service_id, t.fields \
         FROM stages t JOIN scenarios s ON s.id = t.scenario_id WHERE s.campaign_id = $1 \
         ORDER BY until NULLS LAST",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

// ---- comparing ----

/// A submission as it came, and what was made of it.
#[derive(Clone, Debug, FromRow)]
pub struct Stored {
    #[sqlx(flatten)]
    pub event: EventRow,
    pub opened_at: Option<DateTime<Utc>>,
    pub problem: Option<String>,
    pub participation: Option<Uuid>,
    pub stage: Option<Uuid>,
    /// Sealed.
    pub answers: Option<Vec<u8>>,
    /// Which of the answers are passwords, and those, sealed.
    pub positions: Vec<i32>,
    pub passwords: Vec<Vec<u8>>,
}

/// Everything as it is at this moment, whatever arrives while it is read.
pub async fn at_once(pool: &PgPool) -> DbResult<Transaction<'static, Postgres>> {
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

/// The next submissions in the order of their ids, after this one.
pub async fn stored(db: &mut PgConnection, after: Uuid, limit: i64) -> DbResult<Vec<Stored>> {
    let next = "SELECT id, octet_length(sealed) AS size FROM agent_events \
                WHERE kind = 'submitted' AND NOT test AND id > $1 ORDER BY id LIMIT $2";
    Ok(sqlx::query_as(&format!(
        "SELECT e.*, s.participation_id AS participation, s.stage_id AS stage, s.answers, \
             ARRAY(SELECT position FROM submission_passwords w WHERE w.submission_id = e.id \
                 ORDER BY position) AS positions, \
             ARRAY(SELECT password FROM submission_passwords w WHERE w.submission_id = e.id \
                 ORDER BY position) AS passwords \
         FROM agent_events e LEFT JOIN submissions s ON s.id = e.id \
         WHERE e.id IN ({}) ORDER BY e.id",
        portion(next, "id")
    ))
    .bind(after)
    .bind(limit)
    .fetch_all(db)
    .await?)
}

/// An event that cannot be used.
#[derive(Clone, Debug, FromRow)]
pub struct Unreadable {
    pub id: Uuid,
    pub agent: String,
    pub engagement: String,
    pub kind: String,
    pub at: DateTime<Utc>,
    pub problem: String,
}

pub async fn unreadable(db: &mut PgConnection) -> DbResult<Vec<Unreadable>> {
    Ok(sqlx::query_as(
        "SELECT e.id, a.name AS agent, g.name AS engagement, e.kind, e.at, e.problem \
         FROM agent_events e JOIN agents a ON a.id = e.agent_id \
         JOIN engagements g ON g.id = e.engagement_id \
         WHERE e.problem IS NOT NULL ORDER BY e.received, e.number",
    )
    .fetch_all(db)
    .await?)
}
