//! Engagements: what a client authorized, for which domains and days, and with which signature.
//!
//! The scope is free until it is complete and a signed file covers it. From then on it can be
//! narrowed at any time, but a wider scope needs a new signed file.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDate, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use siphon_db::engagements::{AuthorizationRow, EngagementRow, NewEngagement, NewScope, Removed};
use siphon_protocol::seal;
use uuid::Uuid;

use crate::access::{self, Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::files::{self, StoredFile};
use crate::headers::{self, Header};
use crate::input::{Input, NAME_MAX};
use crate::sending;
use crate::users::{User, UserService};
use crate::visitors::Visitors;
use crate::{ApiError, AppContext};

pub const AUTHORIZATION_MAX_BYTES: usize = 25 * 1024 * 1024;
const DOMAINS_MAX: usize = 500;

/// Longest reason for stopping or going on, in characters.
const REASON_MAX: usize = 500;

/// For whom and when the client allows tests. Both days are included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub domains: Vec<String>,
    pub starts_on: Option<NaiveDate>,
    pub ends_on: Option<NaiveDate>,
    /// Where the days begin and end. It stays when the company moves: the client signed it.
    pub time_zone: Tz,
}

impl Scope {
    fn is_complete(&self) -> bool {
        !self.domains.is_empty() && self.starts_on.is_some() && self.ends_on.is_some()
    }

    fn json(&self) -> Value {
        json!({
            "domains": self.domains,
            "starts_on": self.starts_on,
            "ends_on": self.ends_on,
            "time_zone": self.time_zone.name(),
        })
    }

    /// See [`window`].
    pub fn window(&self) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        Some(window(self.starts_on?, self.ends_on?, self.time_zone))
    }
}

/// A person at the client. The emergency contact has no role.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Contact {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub role: String,
    pub contact: String,
}

impl Contact {
    /// On one line, for the audit log.
    fn text(&self) -> String {
        let parts = [&self.name, &self.role, &self.contact].map(String::as_str);
        let filled: Vec<&str> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        filled.join(", ")
    }
}

#[derive(Clone, Debug)]
pub struct Engagement {
    pub id: Uuid,
    pub company_id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub name: String,
    pub scope: Scope,
    pub scope_changed: DateTime<Utc>,
    /// The signed file that covers the scope.
    pub scope_authorization: Option<Uuid>,
    /// At the client: who signed.
    pub approver: Contact,
    pub emergency_contact: Contact,
    /// The header by which the client recognises the emails.
    pub mark: Option<Header>,
    /// Those that emails carry which left before it was changed.
    pub earlier_marks: Vec<Header>,
    /// Submissions are sealed for this key.
    pub public_key: Vec<u8>,
    pub stopped_at: Option<DateTime<Utc>>,
    pub stopped_by: Option<Uuid>,
    pub stop_reason: Option<String>,
    pub visitors: Visitors,
}

pub(crate) fn open_row(ctx: &AppContext, r: EngagementRow) -> Result<Engagement, ApiError> {
    let reason = r.stop_reason.map(|s| ctx.cipher.dec_str(&s)).transpose()?;
    Ok(Engagement {
        id: r.id,
        company_id: r.company_id,
        created: r.created,
        updated: r.updated,
        name: r.name,
        scope: Scope {
            domains: r.domains,
            starts_on: r.starts_on,
            ends_on: r.ends_on,
            time_zone: r.time_zone.parse().map_err(ApiError::internal)?,
        },
        scope_changed: r.scope_changed,
        scope_authorization: r.scope_authorization_id,
        approver: ctx.cipher.dec_json(&r.approver)?,
        emergency_contact: ctx.cipher.dec_json(&r.emergency_contact)?,
        mark: r.mark.map(|m| m.0),
        earlier_marks: r.earlier_marks,
        public_key: r.public_key,
        stopped_at: r.stopped_at,
        stopped_by: r.stopped_by,
        stop_reason: reason,
        visitors: Visitors::stored(&r.networks, r.countries)?,
    })
}

// ---- scope ----

/// The stored form of a domain as people type it; the error says what is wrong.
pub fn normalize_domain(input: &str) -> Result<String, String> {
    let typed = input.trim();
    let typed = typed.strip_prefix('@').unwrap_or(typed);
    let typed = typed.strip_suffix('.').unwrap_or(typed);
    let problem = if typed.is_empty() {
        "Enter a domain such as acme.com."
    } else if typed.contains('*') {
        "List each subdomain by itself; * is not possible."
    } else if typed.contains('@') {
        "Enter only the part after the @."
    } else if typed.contains(['/', ':']) {
        "Enter only the domain, without https:// and path."
    } else if !typed.contains('.') {
        "The ending is missing, as in acme.com."
    } else {
        // An IP address is no domain either: its last part is a number.
        return idna::domain_to_ascii_strict(typed)
            .ok()
            .filter(|d| {
                !d.rsplit('.')
                    .next()
                    .is_some_and(|l| l.parse::<u64>().is_ok())
            })
            .ok_or_else(|| "This is not a valid domain.".to_string());
    };
    Err(problem.to_string())
}

/// True when `new` allows anything that `old` does not.
pub fn is_wider(old: &Scope, new: &Scope) -> bool {
    let known: HashSet<&String> = old.domains.iter().collect();
    let more_domains = new.domains.iter().any(|d| !known.contains(d));
    let longer = match (old.window(), new.window()) {
        (Some(old), Some(new)) => new.0 < old.0 || new.1 > old.1,
        _ => true,
    };
    more_domains || longer
}

/// The first moment of a day. Where the clocks change at midnight, that is not midnight.
fn day_start(day: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let midnight = day.and_time(chrono::NaiveTime::MIN);
    (0..=12)
        .find_map(|quarters| {
            let local = midnight + TimeDelta::minutes(15 * quarters);
            tz.from_local_datetime(&local).earliest()
        })
        .map_or_else(|| midnight.and_utc(), |t| t.with_timezone(&Utc))
}

/// From the first moment of the first day (included) to the end of the last day (excluded).
pub fn window(starts_on: NaiveDate, ends_on: NaiveDate, tz: Tz) -> (DateTime<Utc>, DateTime<Utc>) {
    (
        day_start(starts_on, tz),
        day_start(ends_on + Days::new(1), tz),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Incomplete(Vec<&'static str>),
    Ended,
    Upcoming,
    Running,
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Incomplete(_) => "incomplete",
            State::Ended => "ended",
            State::Upcoming => "upcoming",
            State::Running => "running",
        }
    }

    /// Whether agents get the pages. Before the first day they only answer test links.
    pub fn is_served(&self) -> bool {
        match self {
            State::Running | State::Upcoming => true,
            State::Stopped | State::Incomplete(_) | State::Ended => false,
        }
    }
}

pub fn state(e: &Engagement, now: DateTime<Utc>) -> State {
    if e.stopped_at.is_some() {
        return State::Stopped;
    }
    let missing = e.missing();
    let (Some((start, end)), true) = (e.scope.window(), missing.is_empty()) else {
        return State::Incomplete(missing);
    };
    if now >= end {
        State::Ended
    } else if now < start {
        State::Upcoming
    } else {
        State::Running
    }
}

impl Engagement {
    /// What must be filled in before anything can start.
    pub fn missing(&self) -> Vec<&'static str> {
        let (a, c) = (&self.approver, &self.emergency_contact);
        let dates = self.scope.starts_on.is_some() && self.scope.ends_on.is_some();
        [
            ("domains", !self.scope.domains.is_empty()),
            ("dates", dates),
            (
                "approver",
                ![&a.name, &a.role, &a.contact].iter().any(|s| s.is_empty()),
            ),
            ("authorization", self.scope_authorization.is_some()),
            (
                "emergency_contact",
                !c.name.is_empty() && !c.contact.is_empty(),
            ),
        ]
        .into_iter()
        .filter_map(|(name, there)| (!there).then_some(name))
        .collect()
    }

    /// True when the scope names exactly the domain of this address.
    pub fn allows_address(&self, email: &str) -> bool {
        if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return false;
        }
        let Some((local, domain)) = email.split_once('@') else {
            return false;
        };
        // A second @ is refused here, not cut off as at the start of a typed domain.
        !local.is_empty()
            && !domain.contains('@')
            && normalize_domain(domain).is_ok_and(|d| self.scope.domains.contains(&d))
    }

    fn subject(&self) -> Subject {
        Subject::new("engagement", self.id, &self.name)
    }

    fn json(
        &self,
        access: &CompanyAccess,
        users: &HashMap<Uuid, User>,
        unconfirmed: &HashMap<Uuid, Vec<Value>>,
    ) -> Value {
        let state = state(self, Utc::now());
        let missing = match &state {
            State::Incomplete(missing) => missing.clone(),
            _ => self.missing(),
        };
        let stopped_by = self.stopped_by.and_then(|id| users.get(&id));
        json!({
            "id": self.id,
            "company": {
                "id": access.company.id,
                "name": access.company.name(),
                "roles": access.role_names(),
            },
            "created": self.created,
            "updated": self.updated,
            "name": self.name,
            "state": state.as_str(),
            "missing": missing,
            "domains": self.scope.domains,
            "starts_on": self.scope.starts_on,
            "ends_on": self.scope.ends_on,
            "time_zone": self.scope.time_zone.name(),
            "scope_changed": self.scope_changed,
            "scope_authorization": self.scope_authorization,
            "approver": {
                "name": self.approver.name,
                "role": self.approver.role,
                "contact": self.approver.contact,
            },
            "emergency_contact": {
                "name": self.emergency_contact.name,
                "contact": self.emergency_contact.contact,
            },
            "mark": self.mark,
            "stopped_at": self.stopped_at,
            "stopped_by": stopped_by.map(User::short_json),
            "stop_reason": self.stop_reason,
            "visitors": self.visitors.json(),
            // They may still serve it, although it is not to be served.
            "unconfirmed_agents": unconfirmed.get(&self.id).unwrap_or(&Vec::new()),
        })
    }
}

// ---- reading ----

async fn users_by_id(
    ctx: &AppContext,
    ids: impl Iterator<Item = Uuid>,
) -> Result<HashMap<Uuid, User>, ApiError> {
    let ids: Vec<Uuid> = ids.collect::<HashSet<_>>().into_iter().collect();
    let users = UserService::get_many(ctx, &ids).await?;
    Ok(users.into_iter().map(|u| (u.id, u)).collect())
}

/// The engagement, for callers who may see its company.
pub async fn get(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(Engagement, CompanyAccess), ApiError> {
    let row = siphon_db::engagements::get(&ctx.db.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let access = access::company(ctx, caller, row.company_id).await?;
    Ok((open_row(ctx, row)?, access))
}

/// Several at once, for the server itself. One that cannot be read is left out, so it is not
/// served, and the others are not held up.
pub(crate) async fn by_id(
    ctx: &AppContext,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Engagement>, ApiError> {
    let mut found = HashMap::new();
    for row in siphon_db::engagements::get_many(&ctx.db.pool, ids).await? {
        let id = row.id;
        match open_row(ctx, row) {
            Ok(e) => {
                found.insert(id, e);
            }
            Err(e) => tracing::error!("engagement {id} cannot be read: {}", e.message()),
        }
    }
    Ok(found)
}

/// For engagements that are not to be served: agents that did not confirm yet that they stopped.
async fn unconfirmed(
    ctx: &AppContext,
    engagements: &[Engagement],
) -> Result<HashMap<Uuid, Vec<Value>>, ApiError> {
    let now = Utc::now();
    let silent = engagements.iter().filter(|e| !state(e, now).is_served());
    let ids: Vec<Uuid> = silent.map(|e| e.id).collect();
    let mut found: HashMap<Uuid, Vec<Value>> = HashMap::new();
    if ids.is_empty() {
        return Ok(found);
    }
    for a in siphon_db::agents::serving(&ctx.db.pool, &ids).await? {
        let agent = json!({
            "id": a.agent_id,
            "name": a.name,
            "online": ctx.agents.online(a.agent_id),
            "last_seen": a.last_seen,
        });
        found.entry(a.engagement_id).or_default().push(agent);
    }
    Ok(found)
}

/// As shown to people; the private key is not even loaded.
pub async fn to_json(
    ctx: &AppContext,
    e: &Engagement,
    access: &CompanyAccess,
) -> Result<Value, ApiError> {
    let users = users_by_id(ctx, e.stopped_by.into_iter()).await?;
    let unconfirmed = unconfirmed(ctx, std::slice::from_ref(e)).await?;
    Ok(e.json(access, &users, &unconfirmed))
}

pub async fn list(ctx: &AppContext, access: &CompanyAccess) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::engagements::list(&ctx.db.pool, &[access.company.id]).await?;
    let users = users_by_id(ctx, rows.iter().filter_map(|r| r.stopped_by)).await?;
    let all: Vec<Engagement> = rows
        .into_iter()
        .map(|r| open_row(ctx, r))
        .collect::<Result<_, _>>()?;
    let unconfirmed = unconfirmed(ctx, &all).await?;
    Ok(all
        .iter()
        .map(|e| e.json(access, &users, &unconfirmed))
        .collect())
}

/// How many engagements run right now, by company.
pub async fn running(
    ctx: &AppContext,
    companies: &[Uuid],
) -> Result<HashMap<Uuid, usize>, ApiError> {
    let now = Utc::now();
    let mut out = HashMap::new();
    for row in siphon_db::engagements::list(&ctx.db.pool, companies).await? {
        let e = open_row(ctx, row)?;
        if state(&e, now) == State::Running {
            *out.entry(e.company_id).or_default() += 1;
        }
    }
    Ok(out)
}

// ---- changing ----

fn check_name(input: &mut Input, name: &str) {
    if name.is_empty() {
        input.error("name", "Enter a name for the engagement.");
    }
}

/// After a change: tells the agents and writes the audit entry.
pub(crate) async fn record(
    ctx: &AppContext,
    event: Event,
    access: &CompanyAccess,
    e: &Engagement,
    mut details: Value,
) {
    ctx.agents.changed();
    details["company"] = json!(access.company.name());
    details["company_id"] = json!(access.company.id);
    let actor = Some(&access.caller.user);
    audit::record(ctx, event, actor, Some(e.subject()), details).await;
}

/// A new engagement (`{"name": …}`) with its own keys and its own mark in emails.
pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    body: Map<String, Value>,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let mut input = Input::new(body);
    let mut name = String::new();
    input.text("name", NAME_MAX, &mut name);
    check_name(&mut input, &name);
    input.finish()?;

    let nobody = ctx.cipher.enc_json(&Contact::default())?;
    let (private_key, public_key) = seal::generate();
    let row = siphon_db::engagements::insert(
        &ctx.db.pool,
        NewEngagement {
            company_id: access.company.id,
            name: &name,
            time_zone: access.company.time_zone.name(),
            approver: &nobody,
            emergency_contact: &nobody,
            mark: &headers::new_mark(),
            public_key: public_key.as_bytes(),
            private_key: &ctx.cipher.enc_bytes(private_key.as_bytes())?,
        },
    )
    .await?;
    let e = open_row(ctx, row)?;
    record(ctx, Event::EngagementCreated, access, &e, json!({})).await;
    Ok(e)
}

/// Changes name, approver and emergency contact.
pub async fn update(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let mut input = Input::new(body);
    let mut name = e.name.clone();
    let mut approver = e.approver.clone();
    let mut emergency = e.emergency_contact.clone();
    input.text("name", NAME_MAX, &mut name);
    check_name(&mut input, &name);
    input.object("approver", |i| {
        i.text("name", NAME_MAX, &mut approver.name);
        i.text("role", NAME_MAX, &mut approver.role);
        i.text("contact", NAME_MAX, &mut approver.contact);
    });
    input.object("emergency_contact", |i| {
        i.text("name", NAME_MAX, &mut emergency.name);
        i.text("contact", NAME_MAX, &mut emergency.contact);
    });
    input.finish()?;

    let row = siphon_db::engagements::save_details(
        &ctx.db.pool,
        e.id,
        &name,
        &ctx.cipher.enc_json(&approver)?,
        &ctx.cipher.enc_json(&emergency)?,
    )
    .await?
    .ok_or_else(ApiError::not_found)?;
    let now = open_row(ctx, row)?;
    let details = audit::changes([
        ("name", e.name.clone(), name),
        ("approver", e.approver.text(), approver.text()),
        (
            "emergency_contact",
            e.emergency_contact.text(),
            emergency.text(),
        ),
    ]);
    record(ctx, Event::EngagementUpdated, access, &now, details).await;
    Ok(now)
}

/// Changes the header by which the client recognises the emails, or takes it off
/// (`{mark: {name, value}}` or `{mark: null}`).
pub async fn set_mark(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let new = headers::read_mark(body)?;
    if new == e.mark {
        return Ok(e.clone());
    }
    let row = siphon_db::engagements::save_mark(&ctx.db.pool, e.id, new.as_ref()).await?;
    let now = open_row(ctx, row.ok_or_else(ApiError::not_found)?)?;
    let text = |mark: &Option<Header>| mark.as_ref().map(headers::text);
    let details = json!({"old": text(&e.mark), "new": text(&now.mark)});
    record(ctx, Event::MarkChanged, access, &now, details).await;
    Ok(now)
}

/// Domains as typed, in stored form and without repetitions.
fn read_domains(input: &mut Input, target: &mut Vec<String>) {
    let Some(typed) = input.list("domains", DOMAINS_MAX) else {
        return;
    };
    let mut domains: Vec<String> = Vec::with_capacity(typed.len());
    for t in &typed {
        match normalize_domain(t) {
            Ok(d) if domains.contains(&d) => {}
            Ok(d) => domains.push(d),
            Err(problem) => return input.error("domains", format!("{}: {problem}", t.trim())),
        }
    }
    *target = domains;
}

/// Changes domains, days and time zone. Once a signed file covers a complete scope, a wider one
/// needs `authorization` to name a file that was uploaded after the last change. Otherwise
/// `authorization` corrects which file covers the scope: any that is newer than the one so far.
pub async fn set_scope(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let pool = &ctx.db.pool;
    let mut input = Input::new(body);
    let mut new = e.scope.clone();
    read_domains(&mut input, &mut new.domains);
    input.date("starts_on", &mut new.starts_on);
    input.date("ends_on", &mut new.ends_on);
    input.time_zone("time_zone", &mut new.time_zone);
    if let (Some(from), Some(to)) = (new.starts_on, new.ends_on)
        && to < from
    {
        input.error("ends_on", "The last day is before the first day.");
    }
    let covered = e.scope_authorization.is_some() && e.scope.is_complete();
    if covered {
        // Otherwise the scope could be emptied first and then filled with anything.
        if new.domains.is_empty() {
            input.error("domains", "Keep at least one domain.");
        }
        for (field, day) in [("starts_on", new.starts_on), ("ends_on", new.ends_on)] {
            if day.is_none() {
                input.error(field, "Enter a date as YYYY-MM-DD.");
            }
        }
    }
    let mut named = String::new();
    input.text("authorization", 64, &mut named);
    let files = siphon_db::engagements::authorizations(pool, e.id).await?;
    let file = files.iter().find(|a| a.id.to_string() == named);
    if !named.is_empty() && file.is_none() {
        input.error(
            "authorization",
            "This file does not belong to the engagement.",
        );
    }
    input.finish()?;

    let named_new = file.filter(|a| Some(a.id) != e.scope_authorization);
    if covered && is_wider(&e.scope, &new) && named_new.is_none_or(|a| a.created <= e.scope_changed)
    {
        return Err(ApiError::new(
            409,
            "The client must approve a wider scope. Upload the new signed authorization first.",
            "authorization-required",
        ));
    }
    let so_far = files.iter().find(|a| Some(a.id) == e.scope_authorization);
    if let (Some(named), Some(so_far)) = (named_new, so_far)
        && named.created <= so_far.created
    {
        return Err(ApiError::field(
            "authorization",
            "This file is older than the one that covers the scope now. Upload it again to use it.",
        ));
    }
    let authorization = named_new.map(|a| a.id).or(e.scope_authorization);
    if new == e.scope && authorization == e.scope_authorization {
        return Ok(e.clone());
    }
    let row = siphon_db::engagements::save_scope(
        pool,
        e.id,
        NewScope {
            known: (e.scope_changed, e.scope_authorization),
            domains: &new.domains,
            starts_on: new.starts_on,
            ends_on: new.ends_on,
            time_zone: new.time_zone.name(),
            authorization,
        },
    )
    .await?
    .ok_or_else(|| {
        ApiError::conflict("Someone else changed the scope a moment ago. Load the page again.")
    })?;
    let now = open_row(ctx, row)?;
    let details = json!({
        "old": e.scope.json(),
        "new": now.scope.json(),
        "authorization": now.scope_authorization,
    });
    record(ctx, Event::ScopeChanged, access, &now, details).await;
    let days = |s: &Scope| (s.starts_on, s.ends_on, s.time_zone);
    if days(&e.scope) != days(&now.scope)
        && let Err(problem) = sending::plan_again(ctx, &now).await
    {
        // The change itself is saved.
        let (id, why) = (e.id, problem.message());
        tracing::error!("emails of engagement {id} keep their old times: {why}");
    }
    Ok(now)
}

// ---- kill switch ----

/// Stops sending and serving for the whole engagement. Everybody who may see it can do this.
/// Stopping again changes nothing: the first time, person and reason stay.
pub async fn stop(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    reason: &str,
) -> Result<Engagement, ApiError> {
    let (e, access) = get(ctx, caller, id).await?;
    let sealed = (!reason.is_empty())
        .then(|| ctx.cipher.enc_str(reason))
        .transpose()?;
    let row = siphon_db::engagements::stop(&ctx.db.pool, id, caller.id(), sealed.as_deref());
    let Some(row) = row.await? else {
        return Ok(get(ctx, caller, id).await?.0);
    };
    let details = json!({"reason": reason});
    record(ctx, Event::EngagementStopped, &access, &e, details).await;
    open_row(ctx, row)
}

/// Lifts the kill switch, with a reason. What was running stays paused until someone continues
/// it.
pub async fn resume(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    reason: &str,
) -> Result<Engagement, ApiError> {
    let (e, access) = get(ctx, caller, id).await?;
    access.require(CompanyRole::Operator)?;
    if reason.is_empty() {
        return Err(ApiError::field("reason", "Say why it can go on."));
    }
    let Some((row, paused)) = siphon_db::engagements::resume(&ctx.db.pool, id).await? else {
        return Ok(get(ctx, caller, id).await?.0);
    };
    let details = json!({
        "reason": reason,
        "stopped_at": e.stopped_at,
        "paused_campaigns": paused,
    });
    record(ctx, Event::EngagementResumed, &access, &e, details).await;
    open_row(ctx, row)
}

/// The reason in a request to stop, which may be missing. Whatever is wrong with it, it never
/// keeps an engagement running: it is shortened and put on one line instead of refused.
pub fn stop_reason(body: &[u8]) -> String {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let typed = body["reason"].as_str().unwrap_or_default().trim();
    let line = typed.chars().map(|c| if c.is_control() { ' ' } else { c });
    line.take(REASON_MAX).collect()
}

/// The field `reason` of a request.
pub fn read_reason(body: Map<String, Value>) -> Result<String, ApiError> {
    let mut input = Input::new(body);
    let mut reason = String::new();
    input.text("reason", REASON_MAX, &mut reason);
    input.finish()?;
    Ok(reason)
}

/// Deletes the engagement with all its evidence. `name` must repeat its name. The audit entry
/// comes first: without one nothing is deleted.
pub async fn delete(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    name: &str,
) -> Result<(), ApiError> {
    access.caller.require_admin()?;
    if name.trim() != e.name {
        return Err(ApiError::field(
            "name",
            "Type the name of the engagement to delete it.",
        ));
    }
    let pool = &ctx.db.pool;
    let serving = siphon_db::agents::serving(pool, &[e.id]).await?;
    if !serving.is_empty() {
        let names: Vec<&str> = serving.iter().map(|a| a.name.as_str()).collect();
        return Err(still_served(&names.join(", ")));
    }
    let files = siphon_db::engagements::authorizations(pool, e.id)
        .await?
        .len();
    audit::record_required(
        ctx,
        Event::EngagementDeleted,
        Some(&access.caller.user),
        Some(e.subject()),
        json!({
            "company": access.company.name(),
            "company_id": access.company.id,
            "authorizations": files,
            "files": files,
        }),
    )
    .await?;
    let keys = siphon_db::engagements::delete(pool, e.id)
        .await
        .map_err(|problem| {
            if problem.is_foreign_key_violation() {
                // An agent got it a moment ago.
                still_served("one that connected just now")
            } else {
                problem.into()
            }
        })?;
    ctx.agents.changed();
    files::remove_content(ctx, &keys).await;
    Ok(())
}

fn still_served(agents: &str) -> ApiError {
    ApiError::conflict(format!(
        "Agents may still serve this engagement: {agents}. Stop the engagement and wait until \
         they confirm it, or remove these agents."
    ))
}

// ---- signed authorizations ----

fn authorization_json(
    e: &Engagement,
    a: &AuthorizationRow,
    file: &StoredFile,
    users: &HashMap<Uuid, User>,
) -> Value {
    json!({
        "id": a.id,
        "created": a.created,
        "uploaded_by": a.uploaded_by.and_then(|id| users.get(&id)).map(User::short_json),
        "name": file.name,
        "size": file.size,
        "sha256": siphon_crypto::hash::hex(&file.sha256),
        "covers_scope": e.scope_authorization == Some(a.id),
    })
}

/// Adds a signed file. The first one covers the scope; later ones wait for a scope change.
pub async fn add_authorization(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    name: &str,
    data: &[u8],
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    if data.is_empty() {
        return Err(ApiError::field("file", "This file is empty."));
    }
    if data.len() > AUTHORIZATION_MAX_BYTES {
        return Err(ApiError::field("file", "The file can be at most 25 MB."));
    }
    let by = &access.caller.user;
    // Always this type: signed files are only ever downloaded.
    let kind = "application/octet-stream";
    let file = files::store(ctx, e.company_id, Some(by.id), name, kind, data).await?;
    let added = siphon_db::engagements::add_authorization(&ctx.db.pool, e.id, file.id, by.id).await;
    let row = match added {
        Ok(row) => row,
        Err(problem) => {
            files::remove(ctx, file.id).await?;
            return Err(problem.into());
        }
    };
    let mut e = e.clone();
    e.scope_authorization.get_or_insert(row.id);
    let users = HashMap::from([(by.id, by.clone())]);
    let shown = authorization_json(&e, &row, &file, &users);
    let details = json!({"file": file.name, "sha256": shown["sha256"], "id": row.id});
    record(ctx, Event::AuthorizationAdded, access, &e, details).await;
    Ok(shown)
}

/// Newest first.
pub async fn authorizations(ctx: &AppContext, e: &Engagement) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::engagements::authorizations(&ctx.db.pool, e.id).await?;
    let users = users_by_id(ctx, rows.iter().filter_map(|a| a.uploaded_by)).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let file = files::get(ctx, row.file_id).await?;
        out.push(authorization_json(e, row, &file, &users));
    }
    Ok(out)
}

pub async fn authorization_file(
    ctx: &AppContext,
    e: &Engagement,
    id: Uuid,
) -> Result<(StoredFile, Vec<u8>), ApiError> {
    let row = siphon_db::engagements::authorizations(&ctx.db.pool, e.id)
        .await?
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(ApiError::not_found)?;
    let file = files::get(ctx, row.file_id).await?;
    let data = files::read(ctx, &file).await?;
    Ok((file, data))
}

/// Removes a signed file, for example the wrong one. Its name and its hash stay in the audit log. A
/// campaign that goes on needs one, so its last one stays until there is another.
pub async fn remove_authorization(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    id: Uuid,
) -> Result<Engagement, ApiError> {
    access.require(CompanyRole::Operator)?;
    let pool = &ctx.db.pool;
    let rows = siphon_db::engagements::authorizations(pool, e.id).await?;
    let row = rows.iter().find(|a| a.id == id);
    let row = row.ok_or_else(ApiError::not_found)?;
    let file = files::get(ctx, row.file_id).await?;
    let is_over = state(e, Utc::now()) == State::Ended;
    let removed = siphon_db::engagements::remove_authorization(pool, e.id, id, is_over);
    let (now, key) = match removed.await? {
        Removed::Gone(now, key) => (open_row(ctx, *now)?, key),
        Removed::NotThere => return Err(ApiError::not_found()),
        Removed::Needed => {
            return Err(ApiError::conflict(
                "A campaign is under way with this file. Upload the right one first, then remove \
                 this one.",
            ));
        }
    };
    files::remove_content(ctx, &[key]).await;
    let details = json!({
        "file": file.name,
        "sha256": siphon_crypto::hash::hex(&file.sha256),
        "id": id,
        "covered_scope": e.scope_authorization == Some(id),
        "authorization": now.scope_authorization,
    });
    record(ctx, Event::AuthorizationRemoved, access, &now, details).await;
    Ok(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WARSAW: Tz = chrono_tz::Europe::Warsaw;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn scope(domains: &[&str], from: &str, to: &str) -> Scope {
        Scope {
            domains: domains.iter().map(|d| d.to_string()).collect(),
            starts_on: Some(day(from)),
            ends_on: Some(day(to)),
            time_zone: WARSAW,
        }
    }

    /// Complete, for March 2027.
    fn engagement(domains: &[&str]) -> Engagement {
        let filled = || Contact {
            name: "Anna".into(),
            role: "CISO".into(),
            contact: "112".into(),
        };
        Engagement {
            id: Uuid::nil(),
            company_id: Uuid::nil(),
            created: DateTime::UNIX_EPOCH,
            updated: DateTime::UNIX_EPOCH,
            name: "Spring test".into(),
            scope: scope(domains, "2027-03-01", "2027-03-31"),
            scope_changed: DateTime::UNIX_EPOCH,
            scope_authorization: Some(Uuid::nil()),
            approver: filled(),
            emergency_contact: filled(),
            mark: None,
            earlier_marks: Vec::new(),
            public_key: Vec::new(),
            stopped_at: None,
            stopped_by: None,
            stop_reason: None,
            visitors: Visitors::default(),
        }
    }

    #[test]
    fn domains_are_accepted_the_way_people_type_them() {
        for (typed, stored) in [
            ("Acme.COM", "acme.com"),
            (" @acme.com. ", "acme.com"),
            ("bücher.de", "xn--bcher-kva.de"),
            ("mail.acme.co.uk", "mail.acme.co.uk"),
        ] {
            assert_eq!(normalize_domain(typed).unwrap(), stored);
        }
        for refused in [
            "",
            "@",
            "*.acme.com",
            "jan@acme.com",
            "https://acme.com",
            "acme",
            "acme..com",
            "acme.com/x",
            "acme com.pl",
            "10.0.0.1",
            "-acme.com",
            "acme.com\u{0}",
        ] {
            assert!(normalize_domain(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn only_exact_domains_are_in_scope() {
        let e = engagement(&["acme.com", "xn--bcher-kva.de"]);
        for ok in ["jan@acme.com", "Jan@ACME.com", "jan@bücher.de"] {
            assert!(e.allows_address(ok), "{ok}");
        }
        for no in [
            "jan@mail.acme.com",
            "jan@notacme.com",
            "jan@acme.com.evil.org",
            "a@evil.org@acme.com",
            "acme.com",
            "@acme.com",
            "jan@acme.com\r\nBcc: x@evil.org",
            "jan@@acme.com",
            "",
        ] {
            assert!(!e.allows_address(no), "{no}");
        }
    }

    #[test]
    fn the_last_day_counts_in_the_clients_time_zone() {
        // Clocks change in Warsaw on 28 March 2027.
        let (start, end) = window(day("2027-03-27"), day("2027-03-28"), WARSAW);
        assert_eq!(start.to_rfc3339(), "2027-03-26T23:00:00+00:00");
        assert_eq!(end.to_rfc3339(), "2027-03-28T22:00:00+00:00");
        // In Beirut the clocks change at midnight: 28 March 2027 begins at one o'clock.
        let (start, _) = window(
            day("2027-03-28"),
            day("2027-03-28"),
            chrono_tz::Asia::Beirut,
        );
        assert_eq!(start.to_rfc3339(), "2027-03-27T22:00:00+00:00");
    }

    #[test]
    fn wider_means_a_new_domain_or_more_days() {
        let old = scope(&["acme.com", "acme.pl"], "2027-01-10", "2027-01-20");
        let wider = |d: &[&str], from, to| is_wider(&old, &scope(d, from, to));
        assert!(!wider(&["acme.pl", "acme.com"], "2027-01-10", "2027-01-20"));
        assert!(!wider(&["acme.com"], "2027-01-11", "2027-01-19"));
        assert!(wider(&["acme.com", "acme.de"], "2027-01-10", "2027-01-20"));
        assert!(wider(&["acme.com"], "2027-01-09", "2027-01-20"));
        assert!(wider(&["acme.com"], "2027-01-10", "2027-01-21"));
        assert!(wider(&["acme.com"], "2027-02-10", "2027-02-11"));
        // The same days somewhere else are other hours; fewer days there can fit in.
        let los_angeles = |from, to| Scope {
            time_zone: chrono_tz::America::Los_Angeles,
            ..scope(&["acme.com"], from, to)
        };
        assert!(is_wider(&old, &los_angeles("2027-01-10", "2027-01-20")));
        assert!(!is_wider(&old, &los_angeles("2027-01-10", "2027-01-19")));
    }

    #[test]
    fn state_follows_the_order_stopped_incomplete_ended_upcoming_running() {
        let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
        let (before, during, after) = (
            at("2027-02-28T22:59:59Z"),
            at("2027-03-31T21:59:59Z"),
            at("2027-03-31T22:00:00Z"),
        );
        let e = engagement(&["acme.com"]);
        assert_eq!(state(&e, before), State::Upcoming);
        assert_eq!(state(&e, at("2027-02-28T23:00:00Z")), State::Running);
        assert_eq!(state(&e, during), State::Running);
        assert_eq!(state(&e, after), State::Ended);

        let mut open = e.clone();
        open.scope.starts_on = None;
        open.approver.role.clear();
        assert_eq!(
            state(&open, after),
            State::Incomplete(vec!["dates", "approver"])
        );
        for mut stopped in [e, open] {
            stopped.stopped_at = Some(during);
            assert_eq!(state(&stopped, after), State::Stopped);
        }
    }
}
