//! Which findings of SIPHON are in which project of AXIOM. AXIOM creates them; this only remembers
//! it, so that nobody creates one twice without wanting to, and so that the audit log says who did.

use serde_json::{Map, Value, json};
use siphon_db::axiom as db;
use uuid::Uuid;

use super::language::Language;
use super::texts::{self, About, Filled, Values};
use crate::access::Caller;
use crate::audit::{self, Event, Subject};
use crate::input::Input;
use crate::{ApiError, AppContext, engagements};

const NAME_MAX: usize = 500;

/// Those in a project, as far as the caller may see their engagement.
pub async fn findings(ctx: &AppContext, caller: &Caller, project: Uuid) -> Result<Value, ApiError> {
    let rows = db::findings(&ctx.db.pool, project, caller.id()).await?;
    let row = |r: &db::FindingRow| {
        json!({
            "finding": r.finding,
            "engagement": r.engagement_id,
            "key": r.key,
            "created": r.created,
        })
    };
    Ok(rows.iter().map(row).collect())
}

/// Notes that a finding was created: `{engagement, key, finding, project}`, the last one with the
/// name of the project.
pub async fn note(
    ctx: &AppContext,
    caller: &Caller,
    project: Uuid,
    body: Map<String, Value>,
) -> Result<(), ApiError> {
    let mut input = Input::new(body);
    let id = "This must be an id.";
    let engagement: Option<Uuid> = input.json("engagement", id);
    let finding: Option<Uuid> = input.json("finding", id);
    let (mut key, mut name) = (String::new(), String::new());
    input.text("key", NAME_MAX, &mut key);
    input.text("project", NAME_MAX, &mut name);
    let about = About::parse(&key);
    if about.is_none() {
        input.error("key", "SIPHON has no such finding.");
    }
    if finding.is_none() {
        input.error("finding", id);
    }
    if engagement.is_none() {
        input.error("engagement", id);
    }
    input.finish()?;
    let (Some(engagement), Some(finding), Some(about)) = (engagement, finding, about) else {
        return Err(ApiError::not_found());
    };
    let (e, access) = engagements::get(ctx, caller, engagement).await?;
    let mut values = Values::new();
    if let About::Service(Some(id)) = about {
        let service = siphon_db::services::get(&ctx.db.pool, access.company.id, id).await?;
        let service =
            service.ok_or_else(|| ApiError::field("key", "SIPHON has no such finding."))?;
        values.insert("service", Filled::name(&service.fields.name));
    }
    let title = texts::fill(texts::of(about, Language::English).title, &values, false);
    if !db::add_finding(&ctx.db.pool, project, finding, e.id, &about.to_string()).await? {
        return Ok(());
    }
    let details = json!({
        "company": access.company.name(),
        "company_id": access.company.id,
        "finding": title,
        "project": name,
        "project_id": project,
    });
    let subject = Subject::new("engagement", e.id, &e.name);
    audit::record(
        ctx,
        Event::FindingCreated,
        Some(&caller.user),
        Some(subject),
        details,
    )
    .await;
    Ok(())
}
