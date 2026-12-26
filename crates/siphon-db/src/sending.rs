//! What became of the email of each participation, and what may leave next.

use chrono::{DateTime, TimeDelta, Utc};
use sqlx::postgres::types::PgInterval;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::campaigns::{CAMPAIGN, CampaignRow};

/// Campaigns whose emails may leave, as far as the database knows.
const MAY_SEND: &str = "c.started_at IS NOT NULL AND c.ended_at IS NULL AND c.paused_at IS NULL \
    AND c.begins <= clock_timestamp() AND EXISTS (SELECT 1 FROM engagements e \
        WHERE e.id = c.engagement_id AND e.stopped_at IS NULL)";

fn interval(time: TimeDelta) -> PgInterval {
    PgInterval {
        months: 0,
        days: 0,
        microseconds: time.num_microseconds().unwrap_or(i64::MAX),
    }
}

/// The senders from which an email is due.
pub async fn busy(pool: &PgPool) -> DbResult<Vec<Uuid>> {
    let sql = format!(
        "SELECT DISTINCT c.sender_id FROM campaigns c \
         WHERE {MAY_SEND} AND c.sender_id IS NOT NULL AND EXISTS (SELECT 1 FROM participations p \
             WHERE p.campaign_id = c.id AND p.sending = 'planned' \
             AND p.planned_at <= clock_timestamp())"
    );
    Ok(sqlx::query_scalar(&sql).fetch_all(pool).await?)
}

/// The campaigns with an email that is due from this sender, the one that waits longest first.
pub async fn due(pool: &PgPool, sender: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} JOIN LATERAL (SELECT min(p.planned_at) AS at FROM participations p \
             WHERE p.campaign_id = c.id AND p.sending = 'planned') d \
             ON d.at <= clock_timestamp() \
         WHERE c.sender_id = $1 AND {MAY_SEND} ORDER BY d.at, c.id"
    );
    Ok(sqlx::query_as(&sql).bind(sender).fetch_all(pool).await?)
}

/// The campaigns that have begun and still have emails for this sender, also those due later.
pub async fn waiting(pool: &PgPool, sender: Uuid) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} WHERE c.sender_id = $1 AND {MAY_SEND} AND EXISTS (SELECT 1 \
         FROM participations p WHERE p.campaign_id = c.id AND p.sending = 'planned')"
    );
    Ok(sqlx::query_as(&sql).bind(sender).fetch_all(pool).await?)
}

/// Somebody whose email is due.
#[derive(Clone, Debug, FromRow)]
pub struct Next {
    pub id: Uuid,
    /// Sealed.
    pub data: Vec<u8>,
    pub tries: i32,
}

pub async fn next(pool: &PgPool, campaign: Uuid) -> DbResult<Option<Next>> {
    Ok(sqlx::query_as(
        "SELECT id, data, tries FROM participations WHERE campaign_id = $1 \
         AND sending = 'planned' AND planned_at <= clock_timestamp() \
         ORDER BY planned_at, id LIMIT 1",
    )
    .bind(campaign)
    .fetch_optional(pool)
    .await?)
}

/// How long a sender has to wait until the next email may leave, and how often it could not be
/// reached before. `None` when it is gone.
pub async fn pace(pool: &PgPool, sender: Uuid) -> DbResult<Option<(TimeDelta, i32)>> {
    let row: Option<(f64, i32)> = sqlx::query_as(
        "SELECT greatest(0, extract(epoch FROM next_at - clock_timestamp()))::float8, failures \
         FROM senders WHERE id = $1",
    )
    .bind(sender)
    .fetch_optional(pool)
    .await?;
    let wait = |secs: f64| TimeDelta::microseconds((secs * 1_000_000.0) as i64);
    Ok(row.map(|(secs, failures)| (wait(secs), failures)))
}

/// Everything that was looked at before an email leaves.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    pub campaign: DateTime<Utc>,
    pub engagement: DateTime<Utc>,
    pub scenario: DateTime<Utc>,
    pub sender: (Uuid, DateTime<Utc>),
}

/// Takes the email of a participation, so that it leaves now and nobody else sends it. Returns the
/// moment by which it is known in [`settle`]. `None` when anything is different from what was
/// looked at, or another email of this sender was faster.
pub async fn claim(pool: &PgPool, id: Uuid, seen: Seen) -> DbResult<Option<DateTime<Utc>>> {
    let mut tx = pool.begin().await?;
    let turn = sqlx::query(
        "UPDATE senders SET next_at = clock_timestamp() + interval '1 minute' / per_minute \
         WHERE id = $1 AND updated = $2 AND next_at <= clock_timestamp()",
    );
    let turn = turn.bind(seen.sender.0).bind(seen.sender.1);
    if turn.execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(None);
    }
    let claimed: Option<DateTime<Utc>> = sqlx::query_scalar(&format!(
        "UPDATE participations p SET sending = 'on_its_way', claimed_at = clock_timestamp(), \
             left_before = array_remove(left_before || claimed_at, NULL) \
         FROM campaigns c, engagements e, scenarios s \
         WHERE p.id = $1 AND p.sending = 'planned' AND p.planned_at <= clock_timestamp() \
         AND c.id = p.campaign_id AND c.updated = $2 AND {MAY_SEND} \
         AND e.id = c.engagement_id AND e.updated = $3 \
         AND s.campaign_id = c.id AND s.updated = $4 \
         RETURNING p.claimed_at"
    ))
    .bind(id)
    .bind(seen.campaign)
    .bind(seen.engagement)
    .bind(seen.scenario)
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_some() {
        tx.commit().await?;
    }
    Ok(claimed)
}

/// What became of an email that left.
#[derive(Clone, Debug)]
pub enum Settled {
    Sent {
        /// The address it was sent from.
        from: String,
    },
    /// It did not leave after all, and is due again after this time.
    Planned {
        after: TimeDelta,
        tries: i32,
    },
    Refused,
    Unclear,
}

/// Notes it, with the sealed reason if something went wrong. False when it is not known any more
/// under this moment.
pub async fn settle(
    pool: &PgPool,
    id: Uuid,
    claimed: DateTime<Utc>,
    end: &Settled,
    problem: Option<&[u8]>,
) -> DbResult<bool> {
    let (sending, from, after, tries) = match end {
        Settled::Sent { from } => ("sent", Some(from), None, None),
        Settled::Planned { after, tries } => ("planned", None, Some(interval(*after)), Some(tries)),
        Settled::Refused => ("refused", None, None, None),
        Settled::Unclear => ("unclear", None, None, None),
    };
    let done = sqlx::query(
        "UPDATE participations SET sending = $3, sent_from = $4, \
         planned_at = coalesce(clock_timestamp() + $5, planned_at), tries = coalesce($6, tries), \
         settled_at = CASE WHEN $3 <> 'planned' THEN clock_timestamp() END, problem = $7 \
         WHERE id = $1 AND claimed_at = $2 AND sending IN ('on_its_way', 'unclear')",
    )
    .bind(id)
    .bind(claimed)
    .bind(sending)
    .bind(from)
    .bind(after)
    .bind(tries)
    .bind(problem)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// For somebody who must not get the email at all. False when it is not planned any more.
pub async fn refuse(pool: &PgPool, id: Uuid, problem: &[u8]) -> DbResult<bool> {
    let done = sqlx::query(
        "UPDATE participations SET sending = 'refused', settled_at = clock_timestamp(), \
         problem = $2 WHERE id = $1 AND sending = 'planned'",
    );
    let done = done.bind(id).bind(problem).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}

/// Counts emails of a campaign that were not taken, one after the other.
pub async fn failed_in_row(pool: &PgPool, campaign: Uuid, taken: bool) -> DbResult<i32> {
    let sql = match taken {
        true => {
            "UPDATE campaigns SET failed_in_row = 0 WHERE id = $1 AND failed_in_row > 0 RETURNING 0"
        }
        false => {
            "UPDATE campaigns SET failed_in_row = failed_in_row + 1 WHERE id = $1 \
             RETURNING failed_in_row"
        }
    };
    let count: Option<i32> = sqlx::query_scalar(sql)
        .bind(campaign)
        .fetch_optional(pool)
        .await?;
    Ok(count.unwrap_or(0))
}

/// Whoever sent these was interrupted. Nobody knows what became of them.
pub async fn give_up(pool: &PgPool, after: TimeDelta, problem: &[u8]) -> DbResult<u64> {
    let done = sqlx::query(
        "UPDATE participations SET sending = 'unclear', settled_at = clock_timestamp(), \
         problem = $2 WHERE sending = 'on_its_way' AND claimed_at < clock_timestamp() - $1",
    );
    let done = done.bind(interval(after)).bind(problem).execute(pool);
    Ok(done.await?.rows_affected())
}

/// The sender could not be reached: nothing leaves for a while. Returns how often that was, one
/// after the other.
pub async fn unreachable(pool: &PgPool, sender: Uuid, wait: TimeDelta) -> DbResult<i32> {
    let count: Option<i32> = sqlx::query_scalar(
        "UPDATE senders SET failures = failures + 1, next_at = clock_timestamp() + $2 \
         WHERE id = $1 RETURNING failures",
    )
    .bind(sender)
    .bind(interval(wait))
    .fetch_optional(pool)
    .await?;
    Ok(count.unwrap_or(0))
}

pub async fn reached(pool: &PgPool, sender: Uuid) -> DbResult<()> {
    let sql = "UPDATE senders SET failures = 0 WHERE id = $1 AND failures > 0";
    sqlx::query(sql).bind(sender).execute(pool).await?;
    Ok(())
}

/// Somebody looked at it, so it is tried again right away.
pub async fn try_again(pool: &PgPool, sender: Uuid) -> DbResult<()> {
    let sql = "UPDATE senders SET failures = 0, next_at = least(next_at, now()) \
               WHERE id = $1 AND failures > 0";
    sqlx::query(sql).bind(sender).execute(pool).await?;
    Ok(())
}

/// Started campaigns whose backup nobody made in this time.
pub async fn without_backup(pool: &PgPool, after: TimeDelta) -> DbResult<Vec<CampaignRow>> {
    let sql = format!(
        "{CAMPAIGN} WHERE c.backup IS NULL AND c.ended_at IS NULL \
         AND c.started_at < clock_timestamp() - $1"
    );
    let rows = sqlx::query_as(&sql).bind(interval(after));
    Ok(rows.fetch_all(pool).await?)
}

/// Since which state an agent has a campaign with everybody in it, and whether it follows that
/// state.
pub async fn confirmed(pool: &PgPool, agent: Uuid, campaign: Uuid) -> DbResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM agent_campaigns c JOIN agents a ON a.id = c.agent_id \
         WHERE c.agent_id = $1 AND c.campaign_id = $2 \
         AND (a.applied_epoch, a.applied_counter) >= (c.epoch, c.counter))",
    )
    .bind(agent)
    .bind(campaign)
    .fetch_one(pool)
    .await?)
}

/// Notes which campaigns are in the state of an agent with everybody in them.
pub(crate) async fn note(
    tx: &mut PgConnection,
    agent: Uuid,
    campaigns: &[Uuid],
    (epoch, counter): (i64, i64),
) -> DbResult<()> {
    sqlx::query("DELETE FROM agent_campaigns WHERE agent_id = $1 AND campaign_id <> ALL($2)")
        .bind(agent)
        .bind(campaigns)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO agent_campaigns (agent_id, campaign_id, epoch, counter) \
         SELECT $1, id, $3, $4 FROM campaigns WHERE id = ANY($2) FOR KEY SHARE \
         ON CONFLICT DO NOTHING",
    )
    .bind(agent)
    .bind(campaigns)
    .bind(epoch)
    .bind(counter)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO campaign_agents (campaign_id, agent_id) \
         SELECT campaign_id, agent_id FROM agent_campaigns WHERE agent_id = $1 \
         ON CONFLICT DO NOTHING",
    )
    .bind(agent)
    .execute(tx)
    .await?;
    Ok(())
}

// ---- the plan ----

/// The participations whose emails have not left.
pub(crate) async fn planned(tx: &mut PgConnection, campaign: Uuid) -> DbResult<Vec<Uuid>> {
    let sql = "SELECT id FROM participations WHERE campaign_id = $1 AND sending = 'planned' \
               ORDER BY planned_at, id FOR UPDATE";
    Ok(sqlx::query_scalar(sql).bind(campaign).fetch_all(tx).await?)
}

/// When the emails are due. For whom there is no time, there is none.
pub(crate) async fn set_plan(
    tx: &mut PgConnection,
    ids: &[Uuid],
    times: &[DateTime<Utc>],
) -> DbResult<()> {
    let times: Vec<Option<DateTime<Utc>>> = (0..ids.len()).map(|i| times.get(i).copied()).collect();
    sqlx::query(
        "UPDATE participations p SET planned_at = t.at, tries = 0 \
         FROM unnest($1::uuid[], $2::timestamptz[]) AS t (id, at) WHERE p.id = t.id",
    )
    .bind(ids)
    .bind(times)
    .execute(tx)
    .await?;
    Ok(())
}

// ---- for people ----

#[derive(Clone, Copy, Debug, Default, FromRow)]
pub struct Counts {
    pub all: i64,
    pub planned: i64,
    pub on_its_way: i64,
    pub sent: i64,
    pub refused: i64,
    pub unclear: i64,
    /// When the first and the last of the planned ones are due.
    pub next: Option<DateTime<Utc>>,
    pub last: Option<DateTime<Utc>>,
}

pub async fn counts(pool: &PgPool, campaign: Uuid) -> DbResult<Counts> {
    Ok(sqlx::query_as(
        "SELECT count(*) AS all, \
         count(*) FILTER (WHERE sending = 'planned') AS planned, \
         count(*) FILTER (WHERE sending = 'on_its_way') AS on_its_way, \
         count(*) FILTER (WHERE sending = 'sent') AS sent, \
         count(*) FILTER (WHERE sending = 'refused') AS refused, \
         count(*) FILTER (WHERE sending = 'unclear') AS unclear, \
         min(planned_at) FILTER (WHERE sending = 'planned') AS next, \
         max(planned_at) FILTER (WHERE sending = 'planned') AS last \
         FROM participations WHERE campaign_id = $1",
    )
    .bind(campaign)
    .fetch_one(pool)
    .await?)
}

#[derive(Clone, Debug, FromRow)]
pub struct ProblemRow {
    pub id: Uuid,
    /// Sealed, as the problem.
    pub data: Vec<u8>,
    pub sending: String,
    pub planned_at: Option<DateTime<Utc>>,
    pub settled_at: Option<DateTime<Utc>>,
    pub tries: i32,
    pub problem: Option<Vec<u8>>,
}

/// Everybody whose email did not simply go out, the last ones first.
pub async fn problems(pool: &PgPool, campaign: Uuid, limit: i64) -> DbResult<Vec<ProblemRow>> {
    Ok(sqlx::query_as(
        "SELECT id, data, sending, planned_at, settled_at, tries, problem FROM participations \
         WHERE campaign_id = $1 AND (sending IN ('refused', 'unclear') \
             OR (sending = 'planned' AND problem IS NOT NULL)) \
         ORDER BY sending = 'planned', settled_at DESC, id LIMIT $2",
    )
    .bind(campaign)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn campaign_of(pool: &PgPool, participation: Uuid) -> DbResult<Option<Uuid>> {
    let sql = "SELECT campaign_id FROM participations WHERE id = $1";
    let id = sqlx::query_scalar(sql).bind(participation);
    Ok(id.fetch_optional(pool).await?)
}

/// Plans an email again that did not go out, or of which nobody knows it. False when it is neither
/// or the campaign has ended.
pub async fn send_again(pool: &PgPool, id: Uuid) -> DbResult<bool> {
    let done = sqlx::query(
        "UPDATE participations p SET sending = 'planned', planned_at = clock_timestamp(), \
         tries = 0, settled_at = NULL, problem = NULL FROM campaigns c \
         WHERE p.id = $1 AND c.id = p.campaign_id AND c.ended_at IS NULL \
         AND p.sending IN ('refused', 'unclear')",
    );
    let done = done.bind(id).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}
