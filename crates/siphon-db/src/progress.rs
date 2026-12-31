//! How far people went in a campaign: everything about each of them in one row.

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::emails::Attachment;
use crate::reports::Source;
use crate::results::{LEFT, portion};

/// What one person did. Visits by programs are only counted.
#[derive(Clone, Debug, FromRow)]
pub struct WentRow {
    pub id: Uuid,
    /// Who it is. Sealed.
    pub data: Vec<u8>,
    pub sending: String,
    /// They loaded the picture in the email.
    pub opened: bool,
    pub clicked: bool,
    pub finished: bool,
    pub passed_on: bool,
    /// They came from where the engagement lets nobody in.
    pub not_let_in: bool,
    /// The pages that they saw, and those whose form they sent.
    pub seen: Vec<Uuid>,
    pub sent: Vec<Uuid>,
    /// By programs.
    pub visits: i64,
    pub pictures: i64,
    pub files: i64,
    /// They scanned the QR code in the email.
    pub scanned: bool,
    /// The attachments that they opened, and those whose link they used.
    pub files_opened: Vec<Uuid>,
    pub files_followed: Vec<Uuid>,
    pub last: Option<DateTime<Utc>>,
    pub reported: Option<DateTime<Utc>>,
}

/// Everybody of a campaign, or one of them.
pub async fn went(pool: &PgPool, campaign: Uuid, only: Option<Uuid>) -> DbResult<Vec<WentRow>> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.data, p.sending, COALESCE(e.opened, false) AS opened, \
             COALESCE(e.clicked, false) AS clicked, COALESCE(e.finished, false) AS finished, \
             COALESCE(e.passed_on, false) AS passed_on, \
             COALESCE(e.not_let_in, false) AS not_let_in, \
             COALESCE(e.seen, '{}') AS seen, COALESCE(e.sent, '{}') AS sent, \
             COALESCE(e.visits, 0) AS visits, COALESCE(e.pictures, 0) AS pictures, \
             COALESCE(e.files, 0) AS files, COALESCE(e.scanned, false) AS scanned, \
             COALESCE(e.files_opened, '{}') AS files_opened, \
             COALESCE(e.files_followed, '{}') AS files_followed, e.last, \
             r.at AS reported \
         FROM participations p \
         LEFT JOIN ( \
             SELECT person_id, bool_or(human AND kind = 'opened') AS opened, \
                 bool_or(human AND on_page) AS clicked, bool_or(kind = 'finished') AS finished, \
                 bool_or(mark = 'passed_on') AS passed_on, \
                 bool_or(human AND kind = 'refused') AS not_let_in, \
                 array_agg(DISTINCT stage_id) FILTER (WHERE human AND on_page) AS seen, \
                 array_agg(DISTINCT stage_id) FILTER (WHERE kind = 'submitted') AS sent, \
                 count(*) FILTER (WHERE NOT human AND (kind IN ('visited', 'refused') \
                     OR kind = 'scanned' AND NOT of_file)) AS visits, \
                 count(*) FILTER (WHERE NOT human AND kind = 'opened') AS pictures, \
                 count(*) FILTER (WHERE NOT human AND of_file) AS files, \
                 bool_or(human AND kind = 'scanned') AS scanned, \
                 array_agg(DISTINCT stage_id) FILTER (WHERE human AND of_file) AS files_opened, \
                 array_agg(DISTINCT stage_id) \
                     FILTER (WHERE human AND of_file AND kind <> 'attachment_opened') \
                     AS files_followed, \
                 max(at) FILTER (WHERE human) AS last \
             FROM (SELECT person_id, kind, stage_id, mark, at, \
                     mark IS NULL OR mark = 'passed_on' AS human, \
                     kind IN ('visited', 'active', 'submitted') AS on_page, \
                     kind IN ('attachment_opened', 'attachment_followed') \
                         OR kind = 'scanned' AND stage_id <> campaign_id AS of_file \
                 FROM agent_events \
                 WHERE campaign_id = $1 AND NOT test AND opened_at IS NOT NULL \
                     AND problem IS NULL AND ($2::uuid IS NULL OR person_id = $2)) v \
             GROUP BY person_id \
         ) e ON e.person_id = p.id \
         LEFT JOIN reports r ON r.participation_id = p.id AND NOT r.taken_back \
         WHERE p.campaign_id = $1 AND ($2::uuid IS NULL OR p.id = $2)",
    )
    .bind(campaign)
    .bind(only)
    .fetch_all(pool)
    .await?)
}

/// That somebody gave passwords for a service, and what a reviewer found out.
#[derive(Clone, Debug, FromRow)]
pub struct GaveRow {
    pub participation: Uuid,
    pub service: Option<Uuid>,
    /// Forms with a password in them.
    pub attempts: i64,
    /// When the last one arrived.
    pub last: DateTime<Utc>,
    pub verdict: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
}

pub async fn gave(pool: &PgPool, campaign: Uuid, only: Option<Uuid>) -> DbResult<Vec<GaveRow>> {
    Ok(sqlx::query_as(
        "SELECT p.id AS participation, s.service_id AS service, \
             count(DISTINCT s.id) AS attempts, max(s.arrived) AS last, v.verdict, v.decided_at \
         FROM participations p JOIN submissions s ON s.participation_id = p.id \
         JOIN submission_passwords w ON w.submission_id = s.id \
         LEFT JOIN verdicts v ON v.participation_id = p.id \
             AND v.service_id IS NOT DISTINCT FROM s.service_id \
         WHERE p.campaign_id = $1 AND ($2::uuid IS NULL OR p.id = $2) \
         GROUP BY p.id, s.service_id, v.verdict, v.decided_at",
    )
    .bind(campaign)
    .bind(only)
    .fetch_all(pool)
    .await?)
}

/// A page that a campaign has or had, in one of its versions.
#[derive(Clone, Debug, FromRow)]
pub struct KnownPage {
    pub id: Uuid,
    pub name: String,
    pub fields: Value,
    /// This is how it was before somebody changed it, or took it away.
    pub before: bool,
}

/// Pages as they are now, in their order, and after them those from before, the newest first.
pub async fn pages(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<KnownPage>> {
    Ok(sqlx::query_as(
        "SELECT id, name, fields, number IS NOT NULL AS before FROM ( \
             SELECT t.id, t.name, t.fields, NULL::integer AS number, t.position::bigint AS place \
             FROM stages t JOIN scenarios s ON s.id = t.scenario_id WHERE s.campaign_id = $1 \
             UNION ALL \
             SELECT (t ->> 'id')::uuid, t ->> 'name', t -> 'fields', v.number, place \
             FROM campaign_versions v, \
                 jsonb_array_elements(v.content -> 'stages') WITH ORDINALITY x (t, place) \
             WHERE v.campaign_id = $1 \
         ) p ORDER BY number DESC NULLS FIRST, place",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// The email of a campaign, as it is or was.
#[derive(Clone, Debug, FromRow)]
pub struct KnownEmail {
    pub html: String,
    #[sqlx(json)]
    pub attachments: Vec<Attachment>,
}

/// The one of now, and after it those from before, the newest first.
pub async fn emails(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<KnownEmail>> {
    Ok(sqlx::query_as(
        "SELECT html, attachments FROM ( \
             SELECT e.html, e.attachments, NULL::integer AS number \
             FROM scenario_emails e JOIN scenarios s ON s.id = e.scenario_id \
             WHERE s.campaign_id = $1 \
             UNION ALL \
             SELECT content -> 'email' ->> 'html', \
                 COALESCE(content -> 'email' -> 'attachments', '[]'), number \
             FROM campaign_versions \
             WHERE campaign_id = $1 AND content -> 'email' ->> 'html' IS NOT NULL \
         ) e ORDER BY number DESC NULLS FIRST",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// How many events of a campaign cannot be used, by the reason.
pub async fn problems(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<(String, i64)>> {
    let sql = "SELECT problem, count(*) FROM agent_events \
               WHERE campaign_id = $1 AND problem IS NOT NULL AND NOT test \
               GROUP BY problem ORDER BY problem";
    Ok(sqlx::query_as(sql).bind(campaign).fetch_all(pool).await?)
}

/// How many events came from agents that never got the campaign.
pub async fn not_given(pool: &PgPool, campaign: Uuid) -> DbResult<i64> {
    let sql = "SELECT count(*) FROM agent_events \
               WHERE campaign_id = $1 AND not_given AND problem IS NULL AND NOT test";
    Ok(sqlx::query_scalar(sql)
        .bind(campaign)
        .fetch_one(pool)
        .await?)
}

/// When somebody did something for the first time, by the clock of this server.
#[derive(Clone, Debug, FromRow)]
pub struct MomentRow {
    pub participation: Uuid,
    /// Each time that their email left. Empty when it never did.
    pub times: Vec<DateTime<Utc>>,
    pub clicked: Option<DateTime<Utc>>,
    pub password: Option<DateTime<Utc>>,
    pub reported: Option<DateTime<Utc>>,
}

pub async fn moments(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<MomentRow>> {
    let ours = "at - clock_offset_ms * interval '1 millisecond'";
    let sql = format!(
        "SELECT p.id AS participation, CASE WHEN p.sending = 'sent' OR c.at IS NOT NULL \
             OR r.at IS NOT NULL THEN {LEFT} ELSE p.left_before END AS times, \
             c.at AS clicked, w.at AS password, r.at AS reported \
         FROM participations p \
         LEFT JOIN (SELECT person_id, min({ours}) AS at FROM agent_events \
             WHERE campaign_id = $1 AND NOT test AND opened_at IS NOT NULL AND problem IS NULL \
                 AND (mark IS NULL OR mark = 'passed_on') \
                 AND kind IN ('visited', 'active', 'submitted') \
             GROUP BY person_id) c ON c.person_id = p.id \
         LEFT JOIN (SELECT participation_id, min({ours}) AS at \
             FROM submissions s JOIN agent_events e ON e.id = s.id \
             WHERE e.campaign_id = $1 AND EXISTS \
                 (SELECT FROM submission_passwords w WHERE w.submission_id = s.id) \
             GROUP BY participation_id) w ON w.participation_id = p.id \
         LEFT JOIN reports r ON r.participation_id = p.id AND NOT r.taken_back \
         WHERE p.campaign_id = $1"
    );
    Ok(sqlx::query_as(&sql).bind(campaign).fetch_all(pool).await?)
}

// ---- what people chose ----

/// A page of a campaign as it was until then, or as it is.
#[derive(Clone, Debug, FromRow)]
pub struct ShownPage {
    pub id: Uuid,
    pub name: String,
    pub fields: Value,
    pub until: Option<DateTime<Utc>>,
    /// See [`htmls`].
    pub html: String,
}

/// Pages as they are now, in their order, and after them those from before, the newest first.
pub async fn shown_pages(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<ShownPage>> {
    Ok(sqlx::query_as(
        "SELECT id, name, fields, until, html FROM ( \
             SELECT t.id, t.name, t.fields, NULL::timestamptz AS until, md5(t.html) AS html, \
                 t.position::bigint AS place \
             FROM stages t JOIN scenarios s ON s.id = t.scenario_id WHERE s.campaign_id = $1 \
             UNION ALL \
             SELECT (t ->> 'id')::uuid, t ->> 'name', t -> 'fields', v.until, \
                 md5(t ->> 'html'), place \
             FROM campaign_versions v, \
                 jsonb_array_elements(v.content -> 'stages') WITH ORDINALITY x (t, place) \
             WHERE v.campaign_id = $1 \
         ) p ORDER BY until DESC NULLS FIRST, place",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// The texts of those pages, each only once, by what [`ShownPage::html`] says.
pub async fn htmls(pool: &PgPool, campaign: Uuid) -> DbResult<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (md5(html)) md5(html), html FROM ( \
             SELECT t.html FROM stages t JOIN scenarios s ON s.id = t.scenario_id \
             WHERE s.campaign_id = $1 \
             UNION ALL \
             SELECT t ->> 'html' FROM campaign_versions v, \
                 jsonb_array_elements(v.content -> 'stages') t \
             WHERE v.campaign_id = $1 \
         ) p",
    )
    .bind(campaign)
    .fetch_all(pool)
    .await?)
}

/// The last form that each person sent on one of these pages. An agent delivers in order, so of the
/// same agent the last one to arrive counts, whatever its clock says.
pub async fn last_forms(pool: &PgPool, campaign: Uuid, pages: &[Uuid]) -> DbResult<Vec<FormRow>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (person, stage) stage, at, answers FROM ( \
             SELECT DISTINCT ON (s.participation_id, s.stage_id, e.agent_id) \
                 s.participation_id AS person, s.stage_id AS stage, s.answers, \
                 e.at - e.clock_offset_ms * interval '1 millisecond' AS at \
             FROM submissions s JOIN agent_events e ON e.id = s.id \
             WHERE e.campaign_id = $1 AND s.stage_id = ANY($2) \
             ORDER BY s.participation_id, s.stage_id, e.agent_id, e.received DESC, e.number DESC \
         ) forms ORDER BY person, stage, at DESC",
    )
    .bind(campaign)
    .bind(pages)
    .fetch_all(pool)
    .await?)
}

/// The next forms from these pages in the order of their ids, after this one: whose they are, and
/// what was typed there, sealed.
pub async fn forms_on(
    pool: &PgPool,
    campaign: Uuid,
    pages: &[Uuid],
    after: Uuid,
) -> DbResult<Vec<(Uuid, Uuid, Vec<u8>)>> {
    let next = "SELECT s.id, octet_length(s.answers) AS size FROM participations p \
                JOIN submissions s ON s.participation_id = p.id \
                WHERE p.campaign_id = $1 AND s.stage_id = ANY($2) AND s.id > $3 \
                ORDER BY s.id LIMIT 5000";
    let sql = format!(
        "SELECT id, participation_id, answers FROM submissions WHERE id IN ({}) ORDER BY id",
        portion(next, "id")
    );
    let rows = sqlx::query_as(&sql).bind(campaign).bind(pages).bind(after);
    Ok(rows.fetch_all(pool).await?)
}

// ---- one person ----

/// Something that happened with a link.
#[derive(Clone, Debug, FromRow)]
pub struct HappenedRow {
    pub kind: String,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    pub clock_offset_ms: i64,
    pub mark: Option<String>,
    /// From where, and with which program. Sealed.
    pub details: Option<Vec<u8>>,
}

/// So much of what happened, in its order. What people did goes before visits by programs, which
/// can be thousands.
pub async fn happened(
    pool: &PgPool,
    campaign: Uuid,
    participation: Uuid,
    limit: i64,
) -> DbResult<Vec<HappenedRow>> {
    Ok(sqlx::query_as(
        "SELECT kind, stage, at, clock_offset_ms, mark, details FROM ( \
             SELECT kind, stage_id AS stage, at, clock_offset_ms, mark, details, number \
             FROM agent_events \
             WHERE campaign_id = $1 AND person_id = $2 AND NOT test AND opened_at IS NOT NULL \
                 AND problem IS NULL \
             ORDER BY mark IS NOT NULL AND mark <> 'passed_on', at, number LIMIT $3 \
         ) e ORDER BY at, number",
    )
    .bind(campaign)
    .bind(participation)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

/// A form that somebody sent.
#[derive(Clone, Debug, FromRow)]
pub struct FormRow {
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    /// Sealed.
    pub answers: Vec<u8>,
}

/// All of one person, the first one first.
pub async fn forms(pool: &PgPool, participation: Uuid) -> DbResult<Vec<FormRow>> {
    Ok(sqlx::query_as(
        "SELECT s.stage_id AS stage, e.at, s.answers \
         FROM submissions s JOIN agent_events e ON e.id = s.id \
         WHERE s.participation_id = $1 ORDER BY e.at, e.number",
    )
    .bind(participation)
    .fetch_all(pool)
    .await?)
}

/// What became of the email to somebody, and who said that they reported it.
#[derive(Clone, Debug, FromRow)]
pub struct EmailRow {
    pub settled_at: Option<DateTime<Utc>>,
    /// Each time that it left.
    pub times: Vec<DateTime<Utc>>,
    /// Sealed.
    pub problem: Option<Vec<u8>>,
    #[sqlx(flatten)]
    pub source: Source,
}

pub async fn email(pool: &PgPool, participation: Uuid) -> DbResult<Option<EmailRow>> {
    let sql = format!(
        "SELECT p.settled_at, {LEFT} AS times, p.problem, r.how, r.entered_by_name, r.sent_by \
         FROM participations p \
         LEFT JOIN reports r ON r.participation_id = p.id AND NOT r.taken_back \
         WHERE p.id = $1"
    );
    let row = sqlx::query_as(&sql).bind(participation);
    Ok(row.fetch_optional(pool).await?)
}
