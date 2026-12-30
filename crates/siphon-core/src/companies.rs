//! Companies: the clients whose staff are tested, and who may do what for each of them.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use siphon_db::companies::{CompanyFields, CompanyRow};
use uuid::Uuid;

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::files::{self, StoredFile};
use crate::input::{Input, NAME_MAX};
use crate::pagination::{Page, PageRequest};
use crate::users::{User, UserService, is_email};
use crate::{ApiError, AppContext, engagements};

pub const LOGO_MAX_BYTES: usize = 1024 * 1024;
pub(crate) const DEFAULT_COLOUR: &str = "#000000";

#[derive(Clone, Debug)]
pub struct Company {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub fields: CompanyFields,
    /// New engagements begin and end in this zone.
    pub time_zone: Tz,
    pub logo_file_id: Option<Uuid>,
}

impl TryFrom<CompanyRow> for Company {
    type Error = ApiError;

    fn try_from(r: CompanyRow) -> Result<Self, ApiError> {
        let time_zone = r.fields.time_zone.parse().map_err(ApiError::internal)?;
        Ok(Company {
            id: r.id,
            created: r.created,
            updated: r.updated,
            fields: r.fields,
            time_zone,
            logo_file_id: r.logo_file_id,
        })
    }
}

impl Company {
    pub fn name(&self) -> &str {
        &self.fields.name
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "created": self.created,
            "updated": self.updated,
            "name": self.fields.name,
            "colour": self.fields.colour,
            "support_address": self.fields.support_address,
            "time_zone": self.fields.time_zone,
            // The file id makes browsers load a new logo instead of the one they keep.
            "logo": self.logo_file_id
                .map(|file| format!("/api/v1/companies/{}/logo?v={file}", self.id)),
        })
    }

    pub fn subject(&self) -> Subject {
        Subject::new("company", self.id, self.name())
    }
}

/// Puts the fields of a request over `f` and checks the result.
fn read_fields(mut f: CompanyFields, body: Map<String, Value>) -> Result<CompanyFields, ApiError> {
    let mut input = Input::new(body);
    input.text("name", NAME_MAX, &mut f.name);
    input.text("colour", 7, &mut f.colour);
    input.text("support_address", 254, &mut f.support_address);
    input.text("time_zone", 64, &mut f.time_zone);
    if f.name.is_empty() {
        input.error("name", "Enter the name of the company.");
    }
    if f.colour.is_empty() {
        f.colour = DEFAULT_COLOUR.into();
    }
    f.colour.make_ascii_lowercase();
    let digits = f.colour.strip_prefix('#').unwrap_or_default();
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        input.error("colour", "Use a colour like #2a55c9.");
    }
    if !f.support_address.is_empty() && !is_email(&f.support_address) {
        input.error("support_address", "Enter a valid email address.");
    }
    if f.time_zone.is_empty() {
        input.error("time_zone", "Choose the time zone of the company.");
    } else if f.time_zone.parse::<Tz>().is_err() {
        input.error(
            "time_zone",
            "Not a known time zone. Use a name like Europe/Warsaw.",
        );
    }
    input.finish()?;
    Ok(f)
}

fn name_taken(e: siphon_db::DbError) -> ApiError {
    if e.is_unique_violation() {
        ApiError::field("name", "There is already a company with this name.")
    } else {
        e.into()
    }
}

/// The companies the caller may see, with their roles there and the engagements running now.
pub async fn list(
    ctx: &AppContext,
    caller: &Caller,
    search: &str,
    page: PageRequest,
) -> Result<Page<Value>, ApiError> {
    let pool = &ctx.db.pool;
    let member = (!caller.is_admin()).then(|| caller.id());
    let rows =
        siphon_db::companies::list(pool, member, search.trim(), page.offset, page.limit).await?;
    let mut roles: HashMap<Uuid, Vec<String>> =
        siphon_db::companies::memberships(pool, caller.id())
            .await?
            .into_iter()
            .map(|m| (m.company_id, m.roles))
            .collect();
    let companies: Vec<Company> = rows
        .into_iter()
        .map(Company::try_from)
        .collect::<Result<_, _>>()?;
    let ids: Vec<Uuid> = companies.iter().map(|c| c.id).collect();
    let running = engagements::running(ctx, &ids).await?;
    let shown = companies.iter().map(|c| {
        let mut v = c.json();
        v["roles"] = json!(roles.remove(&c.id).unwrap_or_default());
        v["running_engagements"] = json!(running.get(&c.id).unwrap_or(&0));
        v
    });
    Ok(page.finish(shown.collect()))
}

/// Where an account has a role: `[{id, name, roles}]`.
pub async fn of_user(ctx: &AppContext, user: Uuid) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::companies::memberships(&ctx.db.pool, user).await?;
    Ok(rows
        .into_iter()
        .map(|m| json!({"id": m.company_id, "name": m.name, "roles": m.roles}))
        .collect())
}

/// Administrators see every company. Anybody else becomes the manager of the one they create.
pub async fn create(
    ctx: &AppContext,
    caller: &Caller,
    body: Map<String, Value>,
) -> Result<CompanyAccess, ApiError> {
    if !caller.is_admin() && !caller.user.is_manager {
        return Err(ApiError::denied());
    }
    let fields = read_fields(CompanyFields::default(), body)?;
    let roles: BTreeSet<CompanyRole> = (!caller.is_admin())
        .then_some(CompanyRole::Manager)
        .into_iter()
        .collect();
    let names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    let row = siphon_db::companies::insert(&ctx.db.pool, &fields, caller.id(), &names)
        .await
        .map_err(name_taken)?;
    let company = Company::try_from(row)?;
    audit::record(
        ctx,
        Event::CompanyCreated,
        Some(&caller.user),
        Some(company.subject()),
        json!({"roles": names}),
    )
    .await;
    Ok(CompanyAccess {
        company,
        caller: caller.clone(),
        roles,
    })
}

/// Notes a change of the company and returns it as it is now.
async fn updated(
    ctx: &AppContext,
    access: &CompanyAccess,
    row: CompanyRow,
    details: Value,
) -> Result<CompanyAccess, ApiError> {
    let company = Company::try_from(row)?;
    audit::record(
        ctx,
        Event::CompanyUpdated,
        Some(&access.caller.user),
        Some(company.subject()),
        details,
    )
    .await;
    Ok(CompanyAccess {
        company,
        ..access.clone()
    })
}

pub async fn update(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<CompanyAccess, ApiError> {
    access.require_manager()?;
    let old = access.company.fields.clone();
    let new = read_fields(old.clone(), body)?;
    let row = siphon_db::companies::save(&ctx.db.pool, access.company.id, &new)
        .await
        .map_err(name_taken)?
        .ok_or_else(ApiError::not_found)?;
    let changed = audit::changes([
        ("name", old.name, new.name),
        ("colour", old.colour, new.colour),
        ("support_address", old.support_address, new.support_address),
        ("time_zone", old.time_zone, new.time_zone),
    ]);
    updated(ctx, access, row, changed).await
}

pub async fn delete(ctx: &AppContext, access: &CompanyAccess) -> Result<(), ApiError> {
    access.caller.require_admin()?;
    let company = &access.company;
    let keys = siphon_db::companies::delete(&ctx.db.pool, company.id)
        .await
        .map_err(|e| {
            if e.is_foreign_key_violation() {
                ApiError::conflict("This company has engagements. Delete them first.")
            } else {
                e.into()
            }
        })?;
    files::remove_content(ctx, &keys).await;
    audit::record(
        ctx,
        Event::CompanyDeleted,
        Some(&access.caller.user),
        Some(company.subject()),
        json!({}),
    )
    .await;
    Ok(())
}

// ---- logo ----

/// The media type, by content. SVG is left out on purpose: it can carry scripts.
fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

pub async fn set_logo(
    ctx: &AppContext,
    access: &CompanyAccess,
    name: &str,
    data: &[u8],
) -> Result<CompanyAccess, ApiError> {
    access.require_manager()?;
    if data.len() > LOGO_MAX_BYTES {
        return Err(ApiError::field("file", "The logo can be at most 1 MB."));
    }
    let Some(content_type) = image_type(data) else {
        return Err(ApiError::field("file", "Use a PNG, JPEG or WebP image."));
    };
    let company = access.company.id;
    let by = Some(access.caller.id());
    let file = files::store(ctx, company, by, name, content_type, data).await?;
    let Some((row, old)) = siphon_db::companies::set_logo(&ctx.db.pool, company, file.id).await?
    else {
        return Err(ApiError::not_found());
    };
    if let Some(old) = old {
        files::remove(ctx, old).await?;
    }
    updated(ctx, access, row, json!({"changed": ["logo"]})).await
}

pub async fn logo(
    ctx: &AppContext,
    access: &CompanyAccess,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    let id = access
        .company
        .logo_file_id
        .ok_or_else(ApiError::not_found)?;
    let file = files::get(ctx, id).await?;
    let data = files::read(ctx, &file).await?;
    Ok((file, data))
}

// ---- members ----

fn member_json(access: &CompanyAccess, user: &User, roles: &[impl AsRef<str>]) -> Value {
    let mut shown = user.short_json();
    if access.is_manager() {
        shown["is_mfa_enabled"] = json!(user.is_mfa_enabled);
    }
    let roles: Vec<&str> = roles.iter().map(AsRef::as_ref).collect();
    json!({"user": shown, "roles": roles})
}

/// `[{user, roles}]`, by username.
pub async fn members(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::companies::members(&ctx.db.pool, access.company.id).await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.user_id).collect();
    let users: HashMap<Uuid, User> = UserService::get_many(ctx, &ids)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    Ok(rows
        .iter()
        .filter_map(|r| Some(member_json(access, users.get(&r.user_id)?, &r.roles)))
        .collect())
}

/// The first accounts without a role in the company that have this text in their names. Fewer than
/// two letters find nobody, so that no manager pages through all accounts.
pub async fn find_others(
    ctx: &AppContext,
    access: &CompanyAccess,
    text: &str,
) -> Result<Vec<Value>, ApiError> {
    const MOST: i64 = 20;
    access.require_manager()?;
    let text = text.trim();
    if text.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let ids = siphon_db::companies::others(&ctx.db.pool, access.company.id, text, MOST).await?;
    let mut users = UserService::get_many(ctx, &ids).await?;
    users.sort_by_cached_key(|u| u.username.to_lowercase());
    Ok(users.iter().map(User::short_json).collect())
}

/// Everybody with this role in a company, for telling them something.
pub(crate) async fn with_role(
    ctx: &AppContext,
    company: Uuid,
    role: CompanyRole,
) -> Result<Vec<Uuid>, ApiError> {
    let members = siphon_db::companies::members(&ctx.db.pool, company).await?;
    let has_it = |m: &siphon_db::companies::MemberRow| m.roles.iter().any(|r| r == role.as_str());
    Ok(members
        .iter()
        .filter(|m| has_it(m))
        .map(|m| m.user_id)
        .collect())
}

fn read_roles(body: &Map<String, Value>) -> Result<BTreeSet<CompanyRole>, ApiError> {
    let wrong = || {
        ApiError::field(
            "roles",
            "Use a list of manager, operator, reviewer and viewer.",
        )
    };
    body.get("roles")
        .and_then(Value::as_array)
        .ok_or_else(wrong)?
        .iter()
        .map(|r| r.as_str().and_then(CompanyRole::parse).ok_or_else(wrong))
        .collect()
}

/// Gives an account exactly these roles (`{"roles": [...]}`); an empty list removes it from the
/// company. The change is written to the audit log first: roles decide who can read passwords.
pub async fn set_roles(
    ctx: &AppContext,
    access: &CompanyAccess,
    user_id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    access.require_manager()?;
    let new: Vec<&str> = read_roles(&body)?.into_iter().map(|r| r.as_str()).collect();
    let user = UserService::get(ctx, user_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let manager = CompanyRole::Manager.as_str();
    if user.id == access.caller.id() && !access.caller.is_admin() && !new.contains(&manager) {
        let why = "Another manager or an administrator has to take this role from you.";
        return Err(ApiError::field("roles", why));
    }
    let pool = &ctx.db.pool;
    let company = &access.company;
    let old = siphon_db::companies::roles(pool, company.id, user.id).await?;
    if old != new {
        audit::record_required(
            ctx,
            Event::CompanyMemberChanged,
            Some(&access.caller.user),
            Some(company.subject()),
            json!({"user": user.username, "user_id": user.id, "old": old, "new": new}),
        )
        .await?;
        siphon_db::companies::set_roles(pool, company.id, user.id, &new).await?;
    }
    Ok(member_json(access, &user, &new))
}
