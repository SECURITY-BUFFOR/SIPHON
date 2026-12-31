//! Agents: the programs that serve campaign pages on machines of their own.

pub(crate) mod enroll;
pub mod hub;
pub mod session;
pub mod wanted;

use std::collections::HashMap;
use std::net::IpAddr;

use serde_json::{Map, Value, json};
pub use siphon_db::agents::AgentRow as Agent;
use siphon_db::agents::{self as db, AgentFields};
use siphon_protocol::message::{
    PROTOCOL, PROTOCOL_ANSWERS, PROTOCOL_ATTACHMENTS, PROTOCOL_BEFORE, PROTOCOL_CAMPAIGNS,
    PROTOCOL_MASKED, PROTOCOL_PEOPLE, PROTOCOL_VISITORS,
};
use uuid::Uuid;

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::engagements::Engagement;
use crate::input::{Input, NAME_MAX, normalize_host};
use crate::updates::numbers;
use crate::{ApiError, AppContext};

pub use enroll::{Certificate, Setup, enroll, server_key};

/// A new agent with the command that sets it up.
pub struct Created {
    pub agent: Agent,
    pub setup: Setup,
}

fn subject(agent: &Agent) -> Subject {
    Subject::new("agent", agent.id, agent.name.clone())
}

/// Where people reach the agent: what was entered, or the address it connects from.
fn address(agent: &Agent) -> &str {
    if agent.public_address.is_empty() {
        agent.seen_address.as_deref().unwrap_or_default()
    } else {
        &agent.public_address
    }
}

fn admin_json(ctx: &AppContext, agent: &Agent, companies: &[Value]) -> Value {
    let reported = |name: &str| agent.report.get(name).cloned();
    json!({
        "id": agent.id,
        "created": agent.created,
        "name": agent.name,
        "limited": agent.limited,
        "companies": companies,
        "public_address": agent.public_address,
        "seen_address": agent.seen_address,
        // Of a code that still sets up an agent.
        "setup_expires": agent.enroll_expires.filter(|_| agent.enrolled_at.is_none()),
        "enrolled_at": agent.enrolled_at,
        "online": ctx.agents.online(agent.id),
        "last_seen": agent.last_seen,
        "version": agent.version,
        "outdated": agent.enrolled_at.is_some()
            && (is_older(&agent.version) || talks_as_before(agent, PROTOCOL)),
        "serves_nothing": serves_nothing(agent),
        "clock_offset_ms": agent.clock_offset_ms,
        "ports": reported("ports").unwrap_or_else(|| json!([])),
        "problems": reported("problems").unwrap_or_else(|| json!([])),
        "stopped_here": reported("stopped_here").unwrap_or_else(|| json!(false)),
        // Collected and not delivered yet, as far as the agent said.
        "held": reported("held").unwrap_or_else(|| json!(0)),
    })
}

/// Whether a program is older than this server. What is not a version is not called old.
fn is_older(version: &str) -> bool {
    let own = numbers(env!("CARGO_PKG_VERSION"));
    numbers(version).is_some_and(|theirs| Some(theirs) < own)
}

/// Whether the program of an agent talks in an older way than this. Unknown is not old.
fn talks_as_before(agent: &Agent, protocol: u16) -> bool {
    agent.protocol.is_some_and(|p| p < protocol.into())
}

/// Whether an agent is too old to be told what to serve.
pub(crate) fn serves_nothing(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_BEFORE)
}

/// Whether an agent does not know neutral pages and rules about visitors.
pub(crate) fn ignores_visitors(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_VISITORS)
}

/// Whether an agent cannot give strangers an answer that an operator wrote whole.
pub(crate) fn ignores_answers(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_ANSWERS)
}

/// Whether an agent cannot serve campaigns.
pub(crate) fn ignores_campaigns(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_CAMPAIGNS)
}

/// Whether an agent cannot leave passwords out.
pub(crate) fn ignores_masked(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_MASKED)
}

/// Whether an agent cannot follow rules about the department and position of people.
pub(crate) fn ignores_people(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_PEOPLE)
}

/// Says it about the agent with this name.
pub(crate) fn too_old_for_people(name: &str) -> String {
    format!("The agent “{name}” is too old for rules about departments and positions. Update it.")
}

/// Whether an agent does not know the addresses of QR codes and attachments.
pub(crate) fn ignores_attachments(agent: &Agent) -> bool {
    talks_as_before(agent, PROTOCOL_ATTACHMENTS)
}

/// Says it about the agent with this name.
pub(crate) fn too_old_for_attachments(name: &str) -> String {
    format!("The agent “{name}” is too old for QR codes and attachments. Update it.")
}

/// Whether an agent follows the rule about visitors as it is now. Letting everybody in needs no
/// answer, except to a stricter rule from before.
pub(crate) async fn confirmed(
    ctx: &AppContext,
    agent: Uuid,
    e: &Engagement,
) -> Result<bool, ApiError> {
    let given = db::rule(&ctx.db.pool, agent, e.id).await?;
    let everybody = e.visitors.is_everybody();
    Ok(match given {
        Some((rule, applied)) => rule == e.visitors.text() && (applied || everybody),
        None => everybody,
    })
}

/// `[{id, name}]` for each agent, by name.
async fn limits(ctx: &AppContext, agents: &[Uuid]) -> Result<HashMap<Uuid, Vec<Value>>, ApiError> {
    let mut found: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for (agent, id, name) in db::companies(&ctx.db.pool, agents).await? {
        let entry = json!({"id": id, "name": name});
        found.entry(agent).or_default().push(entry);
    }
    Ok(found)
}

async fn shown(ctx: &AppContext, agent: &Agent) -> Result<Value, ApiError> {
    let companies = limits(ctx, &[agent.id]).await?.remove(&agent.id);
    Ok(admin_json(ctx, agent, &companies.unwrap_or_default()))
}

async fn find(ctx: &AppContext, id: Uuid) -> Result<Agent, ApiError> {
    let agent = db::get(&ctx.db.pool, id).await?;
    agent
        .filter(|a| a.removed_at.is_none())
        .ok_or_else(ApiError::not_found)
}

/// The agent of a web address, also when it was removed.
pub(crate) async fn behind_address(ctx: &AppContext, id: Uuid) -> Result<Agent, ApiError> {
    let agent = db::get(&ctx.db.pool, id).await?;
    agent.ok_or_else(ApiError::not_found)
}

/// For people who see one of its web addresses.
pub(crate) fn short_json(ctx: &AppContext, agent: &Agent) -> Value {
    json!({
        "id": agent.id,
        "name": agent.name,
        "address": address(agent),
        "online": ctx.agents.online(agent.id),
        "removed": agent.removed_at.is_some(),
    })
}

/// What keeps a web address from working, as far as its agent said.
pub(crate) fn problem_at(agent: &Agent, site: Uuid, port: u16) -> Option<String> {
    if serves_nothing(agent) {
        return Some("This agent is too old to serve anything. Update it.".into());
    }
    let find = |list: &str, key: &str, value: Value| {
        let entries = agent.report.get(list)?.as_array()?;
        let entry = entries.iter().find(|e| e[key] == value)?;
        entry["problem"].as_str().map(String::from)
    };
    find("ports", "port", json!(port)).or_else(|| find("sites", "site", json!(site)))
}

/// The wrong links at a web address, as its agent counted them: `{count, since, probed}`. `None`
/// for agents that do not count.
pub(crate) fn wrong_links(agent: &Agent, site: Uuid) -> Option<Value> {
    let since = agent.report.get("started").filter(|s| !s.is_null())?;
    let sites = agent.report.get("sites")?.as_array()?;
    let own = sites.iter().find(|s| s["site"] == json!(site))?;
    Some(json!({"count": own["wrong_links"], "since": since, "probed": own["probed"]}))
}

/// Every agent that is not removed, for administrators.
pub async fn list(ctx: &AppContext, caller: &Caller) -> Result<Vec<Value>, ApiError> {
    caller.require_admin()?;
    let agents = db::list(&ctx.db.pool).await?;
    let ids: Vec<Uuid> = agents.iter().map(|a| a.id).collect();
    let limits = limits(ctx, &ids).await?;
    let none = Vec::new();
    Ok(agents
        .iter()
        .map(|a| admin_json(ctx, a, limits.get(&a.id).unwrap_or(&none)))
        .collect())
}

pub async fn get(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Value, ApiError> {
    caller.require_admin()?;
    shown(ctx, &find(ctx, id).await?).await
}

/// Agents a company can use: set up, not removed, not limited to others.
pub async fn available_to(ctx: &AppContext, company: Uuid) -> Result<Vec<Agent>, ApiError> {
    Ok(db::available_to(&ctx.db.pool, company).await?)
}

/// What operators of a company see of these agents.
pub async fn for_operators(
    ctx: &AppContext,
    access: &CompanyAccess,
) -> Result<Vec<Value>, ApiError> {
    access.require(CompanyRole::Operator)?;
    let agents = available_to(ctx, access.company.id).await?;
    let shown = agents.iter().map(|a| {
        json!({
            "id": a.id,
            "name": a.name,
            "address": address(a),
            "online": ctx.agents.online(a.id),
        })
    });
    Ok(shown.collect())
}

/// Puts the fields of a request over `f` and checks the result.
fn read_fields(mut f: AgentFields, body: Map<String, Value>) -> Result<AgentFields, ApiError> {
    let mut input = Input::new(body);
    input.text("name", NAME_MAX, &mut f.name);
    input.text("public_address", 253, &mut f.public_address);
    input.flag("limited", &mut f.limited);
    if let Some(ids) = input.list("companies", 1000) {
        match ids.iter().map(|id| Uuid::parse_str(id)).collect() {
            Ok(ids) => f.companies = ids,
            Err(_) => input.error("companies", "Use a list of company ids."),
        }
    }
    if f.name.is_empty() {
        input.error("name", "Enter a name for the agent.");
    }
    if f.limited && f.companies.is_empty() {
        input.error(
            "companies",
            "Choose at least one company, or allow the agent for all.",
        );
    }
    if !f.public_address.is_empty() && f.public_address.parse::<IpAddr>().is_err() {
        match normalize_host(&f.public_address) {
            Ok(host) => f.public_address = host,
            Err(e) => input.error("public_address", e),
        }
    }
    input.finish()?;
    Ok(f)
}

fn refused(e: siphon_db::DbError) -> ApiError {
    if e.is_unique_violation() {
        ApiError::field("name", "There is already an agent with this name.")
    } else if e.is_foreign_key_violation() {
        ApiError::field("companies", "One of these companies does not exist.")
    } else {
        e.into()
    }
}

pub async fn create(
    ctx: &AppContext,
    caller: &Caller,
    body: Map<String, Value>,
) -> Result<Created, ApiError> {
    caller.require_admin()?;
    let fields = read_fields(AgentFields::default(), body)?;
    let (code, setup) = enroll::prepare(ctx).await?;
    let agent = db::insert(&ctx.db.pool, &fields, code.row())
        .await
        .map_err(refused)?;
    audit::record(
        ctx,
        Event::AgentCreated,
        Some(&caller.user),
        Some(subject(&agent)),
        json!({"limited": agent.limited}),
    )
    .await;
    Ok(Created { agent, setup })
}

/// `{"agent": …, "setup": …}` for a new agent.
pub async fn created_json(ctx: &AppContext, made: &Created) -> Result<Value, ApiError> {
    Ok(json!({"agent": shown(ctx, &made.agent).await?, "setup": made.setup}))
}

/// Another command for an agent that was not set up yet; the old one stops working.
pub async fn new_code(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Setup, ApiError> {
    caller.require_admin()?;
    find(ctx, id).await?;
    let (code, setup) = enroll::prepare(ctx).await?;
    if !db::set_code(&ctx.db.pool, id, code.row()).await? {
        return Err(ApiError::conflict(
            "This agent is set up already. For another machine, add another agent.",
        ));
    }
    Ok(setup)
}

/// The command that brings the program on an agent's machine up to date.
pub async fn update_command(ctx: &AppContext, caller: &Caller) -> Result<Value, ApiError> {
    caller.require_admin()?;
    Ok(json!({"command": enroll::install(ctx, None).await?.0}))
}

pub async fn update(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    caller.require_admin()?;
    let old = find(ctx, id).await?;
    let names = |list: Option<Vec<Value>>| {
        let list = list.unwrap_or_default();
        let names = list.iter().filter_map(|c| c["name"].as_str());
        names.collect::<Vec<_>>().join(", ")
    };
    let companies = limits(ctx, &[id]).await?.remove(&id).unwrap_or_default();
    let fields = AgentFields {
        name: old.name.clone(),
        limited: old.limited,
        companies: companies
            .iter()
            .filter_map(|c| c["id"].as_str()?.parse().ok())
            .collect(),
        public_address: old.public_address.clone(),
    };
    let fields = read_fields(fields, body)?;
    let new = db::save(&ctx.db.pool, id, &fields)
        .await
        .map_err(refused)?
        .ok_or_else(ApiError::not_found)?
        .map_err(|db::LeftOut(companies)| {
            let companies = companies.join(", ");
            let message =
                format!("The agent has web addresses of {companies}. Remove those first.");
            ApiError::field("companies", message)
        })?;
    let now = limits(ctx, &[id]).await?.remove(&id);
    let changed = audit::changes([
        ("name", old.name, new.name.clone()),
        ("limited", old.limited.to_string(), new.limited.to_string()),
        ("companies", names(Some(companies)), names(now)),
        (
            "public_address",
            old.public_address,
            new.public_address.clone(),
        ),
    ]);
    audit::record(
        ctx,
        Event::AgentUpdated,
        Some(&caller.user),
        Some(subject(&new)),
        changed,
    )
    .await;
    shown(ctx, &new).await
}

/// Takes the agent out of use. At its next contact it still delivers what it holds, then ends.
pub async fn remove(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    name: &str,
) -> Result<(), ApiError> {
    caller.require_admin()?;
    let agent = find(ctx, id).await?;
    if name.trim() != agent.name {
        return Err(ApiError::field(
            "name",
            "Type the name of the agent to remove it.",
        ));
    }
    let details = json!({
        "online": ctx.agents.online(id),
        "last_seen": agent.last_seen,
        "held": agent.report.get("held"),
    });
    audit::record_required(
        ctx,
        Event::AgentRemoved,
        Some(&caller.user),
        Some(subject(&agent)),
        details,
    )
    .await?;
    db::remove(&ctx.db.pool, id).await?;
    ctx.agents.changed();
    Ok(())
}
