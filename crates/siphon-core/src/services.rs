//! Services of a company: what a stage can imitate, and what usernames and passwords look like
//! there (hints for the review).

use serde_json::{Map, Value, json};
use siphon_db::campaigns::Uses;
use siphon_db::services::{ServiceFields, ServiceRow};
use uuid::Uuid;

use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::input::{Input, NAME_MAX};
use crate::{ApiError, AppContext, campaigns};

pub const KINDS: [&str; 8] = [
    "vpn", "webmail", "sso", "payroll", "hr", "files", "intranet", "other",
];
/// What a username pattern can contain. `{local}` is the part of the address before the @.
pub const PLACEHOLDERS: [&str; 6] = ["first", "last", "f", "l", "email", "local"];

pub fn service_json(r: &ServiceRow) -> Value {
    json!({
        "id": r.id,
        "created": r.created,
        "updated": r.updated,
        "name": r.fields.name,
        "kind": r.fields.kind,
        "username_pattern": r.fields.username_pattern,
        "min_password_length": r.fields.min_password_length,
    })
}

/// Every brace must belong to a known placeholder.
fn check_pattern(pattern: &str) -> Result<(), String> {
    let mut rest = pattern;
    while let Some(at) = rest.find(['{', '}']) {
        let known = PLACEHOLDERS.iter().find_map(|p| {
            rest[at..]
                .strip_prefix('{')?
                .strip_prefix(p)?
                .strip_prefix('}')
        });
        let Some(after) = known else {
            return Err("Use only {first}, {last}, {f}, {l}, {email} and {local}.".into());
        };
        rest = after;
    }
    Ok(())
}

/// Puts the fields of a request over `f` and checks the result.
fn read_fields(mut f: ServiceFields, body: Map<String, Value>) -> Result<ServiceFields, ApiError> {
    let mut input = Input::new(body);
    input.text("name", NAME_MAX, &mut f.name);
    input.text("kind", 20, &mut f.kind);
    input.text("username_pattern", 200, &mut f.username_pattern);
    input.number("min_password_length", 1..=128, &mut f.min_password_length);
    if f.name.is_empty() {
        input.error("name", "Enter the name of the service.");
    }
    if !KINDS.contains(&f.kind.as_str()) {
        input.error("kind", format!("Choose one of: {}.", KINDS.join(", ")));
    }
    if let Err(message) = check_pattern(&f.username_pattern) {
        input.error("username_pattern", message);
    }
    input.finish()?;
    Ok(f)
}

async fn record(ctx: &AppContext, event: Event, access: &CompanyAccess, r: &ServiceRow) {
    audit::record(
        ctx,
        event,
        Some(&access.caller.user),
        Some(Subject::new("service", r.id, &r.fields.name)),
        json!({"company": access.company.name(), "company_id": access.company.id}),
    )
    .await;
}

pub async fn list(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::services::list(&ctx.db.pool, access.company.id).await?;
    Ok(rows.iter().map(service_json).collect())
}

pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let fields = read_fields(ServiceFields::default(), body)?;
    let row = siphon_db::services::insert(&ctx.db.pool, access.company.id, &fields).await?;
    record(ctx, Event::ServiceCreated, access, &row).await;
    Ok(service_json(&row))
}

/// A service of this company, for a caller who may change it.
async fn to_change(
    ctx: &AppContext,
    access: &CompanyAccess,
    id: Uuid,
) -> Result<ServiceRow, ApiError> {
    access.require(CompanyRole::Operator)?;
    siphon_db::services::get(&ctx.db.pool, access.company.id, id)
        .await?
        .ok_or_else(ApiError::not_found)
}

pub async fn update(
    ctx: &AppContext,
    access: &CompanyAccess,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let old = to_change(ctx, access, id).await?;
    let fields = read_fields(old.fields, body)?;
    let row = siphon_db::services::save(&ctx.db.pool, id, &fields)
        .await?
        .ok_or_else(ApiError::not_found)?;
    record(ctx, Event::ServiceUpdated, access, &row).await;
    Ok(service_json(&row))
}

pub async fn delete(ctx: &AppContext, access: &CompanyAccess, id: Uuid) -> Result<(), ApiError> {
    let row = to_change(ctx, access, id).await?;
    if let Some(reason) = campaigns::needed_by(ctx, Uses::Service(id)).await? {
        return Err(reason);
    }
    if siphon_db::services::delete(&ctx.db.pool, id).await? {
        record(ctx, Event::ServiceDeleted, access, &row).await;
    }
    Ok(())
}
