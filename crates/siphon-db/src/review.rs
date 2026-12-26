//! What reviewers decide: `verdicts` and `review_steps`.

use chrono::{DateTime, Utc};
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::DbResult;
use crate::audit::{self, NewEntry};
use crate::results::portion;

/// A password that somebody typed in a campaign, without the password.
#[derive(Clone, Debug, FromRow)]
pub struct AttemptRow {
    pub submission: Uuid,
    /// Which of the answers it is.
    pub position: i32,
    pub participation: Uuid,
    pub person: Uuid,
    pub service: Option<Uuid>,
    pub at: DateTime<Utc>,
    pub arrived: DateTime<Utc>,
    pub same: Uuid,
    /// Sealed.
    pub looks: Vec<u8>,
}

/// All of a campaign, or only those of one participation. The newest come first.
pub async fn attempts(
    pool: &PgPool,
    campaign: Uuid,
    only: Option<Uuid>,
) -> DbResult<Vec<AttemptRow>> {
    Ok(sqlx::query_as(
        "SELECT s.id AS submission, w.position, p.id AS participation, p.person_id AS person, \
             s.service_id AS service, e.at, s.arrived, w.same, w.looks \
         FROM participations p JOIN submissions s ON s.participation_id = p.id \
         JOIN submission_passwords w ON w.submission_id = s.id \
         JOIN agent_events e ON e.id = s.id \
         WHERE p.campaign_id = $1 AND ($2::uuid IS NULL OR p.id = $2) \
         ORDER BY e.at DESC, e.number DESC, w.position DESC",
    )
    .bind(campaign)
    .bind(only)
    .fetch_all(pool)
    .await?)
}

/// The next forms with a password in the order of their ids, after this one: what else was typed
/// there, sealed.
pub async fn forms(
    pool: &PgPool,
    campaign: Uuid,
    only: Option<Uuid>,
    after: Uuid,
) -> DbResult<Vec<(Uuid, Vec<u8>)>> {
    let next = "SELECT s.id, octet_length(s.answers) AS size FROM participations p \
                JOIN submissions s ON s.participation_id = p.id \
                WHERE p.campaign_id = $1 AND ($2::uuid IS NULL OR p.id = $2) AND s.id > $3 \
                    AND EXISTS (SELECT 1 FROM submission_passwords w WHERE w.submission_id = s.id) \
                ORDER BY s.id LIMIT 5000";
    let sql = format!(
        "SELECT id, answers FROM submissions WHERE id IN ({}) ORDER BY id",
        portion(next, "id")
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(only).bind(after);
    Ok(rows.fetch_all(pool).await?)
}

/// That somebody typed a password in another campaign.
#[derive(Clone, Debug, FromRow)]
pub struct ElsewhereRow {
    pub person: Uuid,
    pub service: Option<Uuid>,
    pub same: Uuid,
}

/// What these people typed in other campaigns than this one.
pub async fn elsewhere(
    pool: &PgPool,
    campaign: Uuid,
    people: &[Uuid],
) -> DbResult<Vec<ElsewhereRow>> {
    Ok(sqlx::query_as(
        "SELECT p.person_id AS person, s.service_id AS service, w.same \
         FROM participations p JOIN submissions s ON s.participation_id = p.id \
         JOIN submission_passwords w ON w.submission_id = s.id \
         WHERE p.person_id = ANY($2) AND p.campaign_id <> $1",
    )
    .bind(campaign)
    .bind(people)
    .fetch_all(pool)
    .await?)
}

/// These participations as they are sealed.
pub async fn people(pool: &PgPool, participations: &[Uuid]) -> DbResult<Vec<(Uuid, Vec<u8>)>> {
    let sql = "SELECT id, data FROM participations WHERE id = ANY($1)";
    let rows = sqlx::query_as(sql).bind(participations).fetch_all(pool);
    Ok(rows.await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct VerdictRow {
    pub participation: Uuid,
    pub service: Option<Uuid>,
    pub verdict: String,
    /// Sealed.
    pub note: Option<Vec<u8>>,
    pub decided_at: DateTime<Utc>,
    /// Sealed.
    pub decided_by_name: Vec<u8>,
}

const VERDICT: &str = "SELECT v.participation_id AS participation, v.service_id AS service, \
     v.verdict, v.note, v.decided_at, v.decided_by_name FROM verdicts v";

pub async fn verdicts(
    pool: &PgPool,
    campaign: Uuid,
    only: Option<Uuid>,
) -> DbResult<Vec<VerdictRow>> {
    let sql = format!(
        "{VERDICT} JOIN participations p ON p.id = v.participation_id \
         WHERE p.campaign_id = $1 AND ($2::uuid IS NULL OR p.id = $2)"
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(only);
    Ok(rows.fetch_all(pool).await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct StepRow {
    pub step: String,
    pub at: DateTime<Utc>,
    /// Both sealed.
    pub by_name: Option<Vec<u8>>,
    pub reason: Option<Vec<u8>>,
}

/// What happened to a review, the oldest first.
pub async fn steps(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<StepRow>> {
    let sql = "SELECT step, at, by_name, reason FROM review_steps WHERE campaign_id = $1 \
               ORDER BY id";
    Ok(sqlx::query_as(sql).bind(campaign).fetch_all(pool).await?)
}

// ---- one password ----

/// Where a password is, for finding out who may see it.
#[derive(Clone, Debug, FromRow)]
pub struct PasswordRow {
    pub campaign: Uuid,
    pub participation: Uuid,
    pub service: Option<String>,
    pub at: DateTime<Utc>,
    /// Both sealed.
    pub who: Vec<u8>,
    pub password: Vec<u8>,
}

/// The campaign of a submission.
pub async fn campaign_of(pool: &PgPool, submission: Uuid) -> DbResult<Option<Uuid>> {
    let sql = "SELECT p.campaign_id FROM submissions s \
               JOIN participations p ON p.id = s.participation_id WHERE s.id = $1";
    let id = sqlx::query_scalar(sql).bind(submission);
    Ok(id.fetch_optional(pool).await?)
}

pub async fn password(
    pool: &PgPool,
    submission: Uuid,
    position: i32,
) -> DbResult<Option<PasswordRow>> {
    Ok(sqlx::query_as(
        "SELECT p.campaign_id AS campaign, p.id AS participation, v.name AS service, e.at, \
             p.data AS who, w.password \
         FROM submission_passwords w JOIN submissions s ON s.id = w.submission_id \
         JOIN participations p ON p.id = s.participation_id \
         JOIN agent_events e ON e.id = s.id LEFT JOIN services v ON v.id = s.service_id \
         WHERE w.submission_id = $1 AND w.position = $2",
    )
    .bind(submission)
    .bind(position)
    .fetch_optional(pool)
    .await?)
}

// ---- changes ----

/// Locks the campaigns, so that a review is not closed while something arrives for it.
pub(crate) async fn lock(tx: &mut PgConnection, campaigns: &[Uuid]) -> DbResult<()> {
    let sql = "SELECT id FROM campaigns WHERE id = ANY($1) ORDER BY id FOR NO KEY UPDATE";
    sqlx::query(sql).bind(campaigns).execute(tx).await?;
    Ok(())
}

pub(crate) async fn is_closed(tx: &mut PgConnection, campaign: Uuid) -> DbResult<bool> {
    let sql = "SELECT step = 'closed' FROM review_steps WHERE campaign_id = $1 \
               ORDER BY id DESC LIMIT 1";
    let last: Option<bool> = sqlx::query_scalar(sql)
        .bind(campaign)
        .fetch_optional(tx)
        .await?;
    Ok(last == Some(true))
}

/// Who does something. The name is sealed.
#[derive(Clone, Copy)]
pub struct By<'a> {
    pub id: Uuid,
    pub name: &'a [u8],
}

/// What one person typed for one service.
#[derive(Clone, Debug, FromRow)]
pub struct EntryRow {
    pub attempts: i64,
    /// When the newest arrived.
    pub last: DateTime<Utc>,
    pub verdict: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
}

/// A change of one review. Nothing holds before [`Change::finish`].
pub struct Change {
    tx: Transaction<'static, Postgres>,
    campaign: Uuid,
    /// Whether the review is closed now.
    pub closed: bool,
}

impl Change {
    pub async fn begin(pool: &PgPool, campaign: Uuid) -> DbResult<Self> {
        let mut tx = pool.begin().await?;
        lock(&mut tx, &[campaign]).await?;
        let closed = is_closed(&mut tx, campaign).await?;
        Ok(Self {
            tx,
            campaign,
            closed,
        })
    }

    pub async fn close(&mut self, by: By<'_>) -> DbResult<()> {
        self.step("closed", by, None).await
    }

    pub async fn reopen(&mut self, by: By<'_>, reason: &[u8]) -> DbResult<()> {
        self.step("reopened", by, Some(reason)).await
    }

    async fn step(&mut self, step: &str, by: By<'_>, reason: Option<&[u8]>) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO review_steps (campaign_id, step, by_id, by_name, reason) \
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(self.campaign)
        .bind(step)
        .bind(by.id)
        .bind(by.name)
        .bind(reason)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// How many passwords this person typed for this service.
    pub async fn attempts(&mut self, participation: Uuid, service: Option<Uuid>) -> DbResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM submissions s \
             JOIN submission_passwords w ON w.submission_id = s.id \
             WHERE s.participation_id = $1 AND s.service_id IS NOT DISTINCT FROM $2",
        )
        .bind(participation)
        .bind(service)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// What there is to decide in the campaign.
    pub async fn entries(&mut self) -> DbResult<Vec<EntryRow>> {
        Ok(sqlx::query_as(
            "SELECT t.attempts, t.last, v.verdict, v.decided_at FROM ( \
                 SELECT s.participation_id, s.service_id, count(*) AS attempts, \
                     max(s.arrived) AS last \
                 FROM participations p JOIN submissions s ON s.participation_id = p.id \
                 JOIN submission_passwords w ON w.submission_id = s.id \
                 WHERE p.campaign_id = $1 GROUP BY s.participation_id, s.service_id) t \
             LEFT JOIN verdicts v ON v.participation_id = t.participation_id \
                 AND v.service_id IS NOT DISTINCT FROM t.service_id",
        )
        .bind(self.campaign)
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// Changes only the note of a verdict; without one it goes away. False when there is no
    /// verdict.
    pub async fn note(
        &mut self,
        participation: Uuid,
        service: Option<Uuid>,
        note: Option<&[u8]>,
    ) -> DbResult<bool> {
        let sql = "UPDATE verdicts SET note = $3 \
                   WHERE participation_id = $1 AND service_id IS NOT DISTINCT FROM $2";
        let update = sqlx::query(sql).bind(participation).bind(service);
        let done = update.bind(note).execute(&mut *self.tx).await?;
        Ok(done.rows_affected() == 1)
    }

    /// `note` replaces the old one when it is there; an empty one takes it away.
    pub async fn decide(
        &mut self,
        participation: Uuid,
        service: Option<Uuid>,
        verdict: &str,
        note: Option<Option<&[u8]>>,
        by: By<'_>,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO verdicts (id, participation_id, service_id, verdict, note, decided_at, \
                 decided_by, decided_by_name) \
             VALUES ($1, $2, $3, $4, $5, clock_timestamp(), $6, $7) \
             ON CONFLICT ON CONSTRAINT verdicts_once DO UPDATE SET verdict = EXCLUDED.verdict, \
                 note = CASE WHEN $8 THEN EXCLUDED.note ELSE verdicts.note END, \
                 decided_at = EXCLUDED.decided_at, decided_by = EXCLUDED.decided_by, \
                 decided_by_name = EXCLUDED.decided_by_name",
        )
        .bind(Uuid::new_v4())
        .bind(participation)
        .bind(service)
        .bind(verdict)
        .bind(note.flatten())
        .bind(by.id)
        .bind(by.name)
        .bind(note.is_some())
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Takes a verdict back.
    pub async fn undecide(&mut self, participation: Uuid, service: Option<Uuid>) -> DbResult<()> {
        let sql = "DELETE FROM verdicts \
                   WHERE participation_id = $1 AND service_id IS NOT DISTINCT FROM $2";
        let delete = sqlx::query(sql).bind(participation).bind(service);
        delete.execute(&mut *self.tx).await?;
        Ok(())
    }

    /// Stores the change together with its entry in the audit log.
    pub async fn finish(mut self, entry: NewEntry<'_>) -> DbResult<()> {
        audit::append_to(&mut self.tx, entry).await?;
        self.tx.commit().await?;
        Ok(())
    }
}

/// Opens closed reviews again for which these submissions have a password. Returns their
/// campaigns, which are locked.
pub(crate) async fn late(tx: &mut PgConnection, submissions: &[Uuid]) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "INSERT INTO review_steps (campaign_id, step) \
         SELECT DISTINCT p.campaign_id, 'late' FROM submissions s \
         JOIN participations p ON p.id = s.participation_id \
         WHERE s.id = ANY($1) \
             AND EXISTS (SELECT 1 FROM submission_passwords w WHERE w.submission_id = s.id) \
             AND (SELECT r.step FROM review_steps r WHERE r.campaign_id = p.campaign_id \
                 ORDER BY r.id DESC LIMIT 1) = 'closed' \
         RETURNING campaign_id",
    )
    .bind(submissions)
    .fetch_all(tx)
    .await?)
}
