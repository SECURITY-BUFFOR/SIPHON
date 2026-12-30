//! `scenarios` and `stages`: pages of a company, of a campaign, or of the library.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::DbResult;
use crate::campaigns::keep_version;
use crate::emails::{self, EmailContent};
use crate::page_files::{self, Owner};

#[derive(Clone, Debug, FromRow)]
pub struct ScenarioRow {
    pub id: Uuid,
    /// `None` in the library.
    pub company_id: Option<Uuid>,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub about: About,
    /// The campaign whose copy this is.
    pub campaign_id: Option<Uuid>,
}

/// What people say about a scenario as a whole.
#[derive(Clone, Debug, Default, PartialEq, FromRow)]
pub struct About {
    pub name: String,
    pub description: String,
    pub language: String,
    pub redirect_url: Option<String>,
    /// Each once, in the order of the alphabet.
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, FromRow)]
pub struct StageRow {
    pub id: Uuid,
    pub scenario_id: Uuid,
    pub position: i32,
    pub version: i32,
    pub updated: DateTime<Utc>,
    #[sqlx(flatten)]
    pub content: StageContent,
}

/// What people change.
#[derive(Clone, Debug, Default, PartialEq, FromRow)]
pub struct StageContent {
    pub name: String,
    pub slug: String,
    pub html: String,
    pub service_id: Option<Uuid>,
    /// What it is as long as no service is chosen.
    pub service_kind: Option<String>,
    pub fields: Value,
    pub rules: Value,
    pub report: Option<Value>,
}

type Files = Vec<(String, Uuid)>;

/// Everything of a new scenario. The files are its own already.
#[derive(Default)]
pub struct Whole {
    pub about: About,
    pub email: Option<(EmailContent, Files)>,
    /// With their ids, in their order. Their slugs must differ.
    pub stages: Vec<(Uuid, StageContent, Files)>,
}

/// A new scenario of a company, or without one for the library.
pub async fn insert(pool: &PgPool, company: Option<Uuid>, new: &Whole) -> DbResult<ScenarioRow> {
    let mut tx = pool.begin().await?;
    let row = add(&mut tx, company, None, new).await?;
    tx.commit().await?;
    Ok(row)
}

/// Puts `new` into a library that got nothing yet. Of two servers that do it at the same time,
/// the second waits for the first and finds it done.
pub async fn begin_library(pool: &PgPool, new: &Whole) -> DbResult<()> {
    let mut tx = pool.begin().await?;
    let first = "UPDATE instance SET library_begun = true WHERE NOT library_begun";
    if sqlx::query(first).execute(&mut *tx).await?.rows_affected() == 1 {
        add(&mut tx, None, None, new).await?;
        tx.commit().await?;
    }
    Ok(())
}

pub(crate) async fn add(
    tx: &mut PgConnection,
    company: Option<Uuid>,
    campaign: Option<Uuid>,
    new: &Whole,
) -> DbResult<ScenarioRow> {
    let row: ScenarioRow = sqlx::query_as(
        "INSERT INTO scenarios (id, company_id, in_library, campaign_id, name, description, \
         language, redirect_url, tags) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING *",
    )
    .bind(Uuid::new_v4())
    .bind(company)
    .bind(company.is_none())
    .bind(campaign)
    .bind(&new.about.name)
    .bind(&new.about.description)
    .bind(&new.about.language)
    .bind(&new.about.redirect_url)
    .bind(&new.about.tags)
    .fetch_one(&mut *tx)
    .await?;
    if let Some((email, files)) = &new.email
        && let Some(email) = emails::add(&mut *tx, row.id, email).await?
    {
        page_files::add(&mut *tx, Owner::Email(email.id), files).await?;
    }
    for (position, (id, content, files)) in (0..).zip(&new.stages) {
        add_stage(&mut *tx, *id, row.id, position, &content.slug, content).await?;
        page_files::add(&mut *tx, Owner::Stage(*id), files).await?;
    }
    Ok(row)
}

pub(crate) async fn add_stage(
    tx: &mut PgConnection,
    id: Uuid,
    scenario: Uuid,
    position: i32,
    slug: &str,
    c: &StageContent,
) -> DbResult<StageRow> {
    Ok(sqlx::query_as(
        "INSERT INTO stages \
         (id, scenario_id, position, name, slug, html, service_id, fields, rules, report, \
          service_kind) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) RETURNING *",
    )
    .bind(id)
    .bind(scenario)
    .bind(position)
    .bind(&c.name)
    .bind(slug)
    .bind(&c.html)
    .bind(c.service_id)
    .bind(&c.fields)
    .bind(&c.rules)
    .bind(&c.report)
    .bind(&c.service_kind)
    .fetch_one(tx)
    .await?)
}

/// The names of these scenarios.
pub async fn names(pool: &PgPool, ids: &[Uuid]) -> DbResult<Vec<(Uuid, String)>> {
    Ok(
        sqlx::query_as("SELECT id, name FROM scenarios WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(pool)
            .await?,
    )
}

/// How many fields the first page of each of these scenarios has. Those without a page are left
/// out.
pub async fn fields_of_first(pool: &PgPool, ids: &[Uuid]) -> DbResult<Vec<(Uuid, i32)>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT ON (scenario_id) scenario_id, jsonb_array_length(fields) FROM stages \
         WHERE scenario_id = ANY($1) ORDER BY scenario_id, position",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?)
}

/// Those in the library.
pub async fn library(pool: &PgPool) -> DbResult<Vec<ScenarioRow>> {
    let sql = "SELECT * FROM scenarios WHERE in_library ORDER BY lower(name), id";
    Ok(sqlx::query_as(sql).fetch_all(pool).await?)
}

/// The scenarios of a company, without the copies of its campaigns.
pub async fn list(pool: &PgPool, company: Uuid) -> DbResult<Vec<ScenarioRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM scenarios WHERE company_id = $1 AND campaign_id IS NULL \
         ORDER BY lower(name), id",
    )
    .bind(company)
    .fetch_all(pool)
    .await?)
}

/// Every tag in use, as each scenario has it: of a company without its campaigns, or without a
/// company of the library.
pub async fn tags(pool: &PgPool, company: Option<Uuid>) -> DbResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT unnest(tags) FROM scenarios \
         WHERE company_id IS NOT DISTINCT FROM $1 AND campaign_id IS NULL",
    )
    .bind(company)
    .fetch_all(pool)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> DbResult<Option<ScenarioRow>> {
    Ok(sqlx::query_as("SELECT * FROM scenarios WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

pub async fn save(pool: &PgPool, id: Uuid, about: &About) -> DbResult<Option<ScenarioRow>> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, id).await?;
    let other = "SELECT 1 FROM scenarios WHERE id = $1 AND redirect_url IS DISTINCT FROM $2";
    let other = sqlx::query(other).bind(id).bind(&about.redirect_url);
    if other.fetch_optional(&mut *tx).await?.is_some() {
        keep_version(&mut tx, id).await?;
    }
    let row = sqlx::query_as(
        "UPDATE scenarios SET name = $2, redirect_url = $3, description = $4, language = $5, \
         tags = $6, updated = now() WHERE id = $1 RETURNING *",
    )
    .bind(id)
    .bind(&about.name)
    .bind(&about.redirect_url)
    .bind(&about.description)
    .bind(&about.language)
    .bind(&about.tags)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(row)
}

/// Keeps others from changing which parts there are. False when the scenario is gone.
pub(crate) async fn lock(tx: &mut PgConnection, id: Uuid) -> DbResult<bool> {
    let row = sqlx::query("UPDATE scenarios SET updated = now() WHERE id = $1")
        .bind(id)
        .execute(tx)
        .await?;
    Ok(row.rows_affected() > 0)
}

/// Before something changes in a scenario: locks it, and keeps what people got to see of it in a
/// campaign. False when it is gone.
pub(crate) async fn change(tx: &mut PgConnection, id: Uuid) -> DbResult<bool> {
    let there = lock(&mut *tx, id).await?;
    if there {
        keep_version(tx, id).await?;
    }
    Ok(there)
}

/// The same for the scenario of a stage or an email. It always comes before the part itself, so
/// that two changes never wait for each other.
pub(crate) async fn change_around(tx: &mut PgConnection, part: Owner) -> DbResult<()> {
    if matches!(part, Owner::Block(_)) {
        // It is in no scenario.
        return Ok(());
    }
    let sql = format!("SELECT scenario_id FROM {} WHERE id = $1", part.table());
    let scenario = sqlx::query_scalar(&sql).bind(part.id());
    if let Some(scenario) = scenario.fetch_optional(&mut *tx).await? {
        change(tx, scenario).await?;
    }
    Ok(())
}

/// Removes the files of all its parts and returns their storage keys.
pub(crate) async fn remove_files(tx: &mut PgConnection, id: Uuid) -> DbResult<Vec<String>> {
    let mut keys = Vec::new();
    for (table, part) in [
        ("stages", Owner::Stage as fn(Uuid) -> Owner),
        ("scenario_emails", Owner::Email),
    ] {
        let sql = format!("SELECT id FROM {table} WHERE scenario_id = $1");
        let parts: Vec<Uuid> = sqlx::query_scalar(&sql)
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
        for id in parts {
            keys.extend(page_files::remove(&mut *tx, part(id)).await?);
        }
    }
    Ok(keys)
}

/// Removes a scenario and returns the storage keys of its files.
pub async fn delete(pool: &PgPool, id: Uuid) -> DbResult<Option<Vec<String>>> {
    let mut tx = pool.begin().await?;
    if !lock(&mut tx, id).await? {
        return Ok(None);
    }
    let keys = remove_files(&mut tx, id).await?;
    sqlx::query("DELETE FROM scenarios WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(keys))
}

/// The stages of these scenarios in their order.
pub async fn stages(pool: &PgPool, scenarios: &[Uuid]) -> DbResult<Vec<StageRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM stages WHERE scenario_id = ANY($1) ORDER BY scenario_id, position",
    )
    .bind(scenarios)
    .fetch_all(pool)
    .await?)
}

pub async fn stage(pool: &PgPool, scenario: Uuid, id: Uuid) -> DbResult<Option<StageRow>> {
    Ok(
        sqlx::query_as("SELECT * FROM stages WHERE scenario_id = $1 AND id = $2")
            .bind(scenario)
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

/// Adds a stage as the last one. When its slug is taken it gets a number. `None` when there are
/// `max` stages already, or no such scenario.
pub async fn insert_stage(
    pool: &PgPool,
    scenario: Uuid,
    c: &StageContent,
    files: &[(String, Uuid)],
    max: usize,
) -> DbResult<Option<StageRow>> {
    let mut tx = pool.begin().await?;
    if !lock(&mut tx, scenario).await? {
        return Ok(None);
    }
    let there: Vec<(String, i32)> =
        sqlx::query_as("SELECT slug, position FROM stages WHERE scenario_id = $1")
            .bind(scenario)
            .fetch_all(&mut *tx)
            .await?;
    if there.len() >= max {
        return Ok(None);
    }
    let position = there.iter().map(|(_, p)| p + 1).max().unwrap_or(0);
    let taken: HashSet<String> = there.into_iter().map(|(slug, _)| slug).collect();
    let mut slug = c.slug.clone();
    let mut number = 1;
    while taken.contains(&slug) {
        number += 1;
        slug = format!("{}-{number}", c.slug);
    }
    keep_version(&mut tx, scenario).await?;
    let row = add_stage(&mut tx, Uuid::new_v4(), scenario, position, &slug, c).await?;
    page_files::add(&mut tx, Owner::Stage(row.id), files).await?;
    tx.commit().await?;
    Ok(Some(row))
}

/// Saves over exactly this version. `files` replace those that were there, whose storage keys
/// come back. `None` when there is another version by now.
pub async fn save_stage(
    pool: &PgPool,
    id: Uuid,
    version: i32,
    c: &StageContent,
    files: Option<&[(String, Uuid)]>,
) -> DbResult<Option<(StageRow, Vec<String>)>> {
    let mut tx = pool.begin().await?;
    change_around(&mut tx, Owner::Stage(id)).await?;
    let row: Option<StageRow> = sqlx::query_as(
        "UPDATE stages SET name = $3, slug = $4, html = $5, service_id = $6, fields = $7, \
         rules = $8, report = $9, service_kind = $10, version = version + 1, updated = now() \
         WHERE id = $1 AND version = $2 RETURNING *",
    )
    .bind(id)
    .bind(version)
    .bind(&c.name)
    .bind(&c.slug)
    .bind(&c.html)
    .bind(c.service_id)
    .bind(&c.fields)
    .bind(&c.rules)
    .bind(&c.report)
    .bind(&c.service_kind)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let mut keys = Vec::new();
    if let Some(files) = files {
        keys = page_files::remove(&mut tx, Owner::Stage(id)).await?;
        page_files::add(&mut tx, Owner::Stage(id), files).await?;
    }
    tx.commit().await?;
    Ok(Some((row, keys)))
}

/// Removes a stage and returns the storage keys of its files.
pub async fn delete_stage(pool: &PgPool, id: Uuid) -> DbResult<Vec<String>> {
    let mut tx = pool.begin().await?;
    change_around(&mut tx, Owner::Stage(id)).await?;
    let keys = page_files::remove(&mut tx, Owner::Stage(id)).await?;
    sqlx::query("DELETE FROM stages WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(keys)
}

/// Puts the stages into this order. False when the list is not exactly the stages there are.
pub async fn reorder(pool: &PgPool, scenario: Uuid, order: &[Uuid]) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, scenario).await?;
    let there = "SELECT id FROM stages WHERE scenario_id = $1 ORDER BY position";
    let there: Vec<Uuid> = sqlx::query_scalar(there)
        .bind(scenario)
        .fetch_all(&mut *tx)
        .await?;
    if there == order {
        return Ok(true);
    }
    let wanted: HashSet<&Uuid> = order.iter().collect();
    if order.len() != there.len() || !there.iter().all(|id| wanted.contains(id)) {
        return Ok(false);
    }
    keep_version(&mut tx, scenario).await?;
    sqlx::query(
        "UPDATE stages SET position = new.position::integer \
         FROM unnest($1::uuid[]) WITH ORDINALITY AS new (id, position) WHERE stages.id = new.id",
    )
    .bind(order)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}
