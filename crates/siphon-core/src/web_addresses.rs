//! Web addresses of an engagement: which agent serves its pages, under which name and port.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use chrono::{TimeDelta, Utc};
use serde_json::{Map, Value, json};
use siphon_db::agent_events::EventRow;
use siphon_db::campaigns::Uses;
use siphon_db::web_addresses::{self as db, Place, Refused, Saved, WebAddressRow};
use siphon_protocol::link::{self, Token};
use uuid::Uuid;

use crate::access::{CompanyAccess, CompanyRole};
use crate::agents::{self, Agent};
use crate::audit::{self, Event, Subject};
use crate::certificates::{self, Certificate};
use crate::emails::Email;
use crate::engagements::{self, Engagement};
use crate::input::{Input, normalize_host};
use crate::neutral::{self, NO_SCENARIO, Neutral};
use crate::notifications::{self, Message};
use crate::{ApiError, AppContext, campaigns, scenarios, testpage};

/// How many events of the test page are shown.
const TEST_EVENTS: i64 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateKind {
    /// Plain HTTP.
    None,
    /// From SIPHON's own authority, as all were until operators brought their own.
    Local,
    /// Uploaded.
    Own,
}

impl CertificateKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Local => "local",
            Self::Own => "own",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::None, Self::Local, Self::Own]
            .into_iter()
            .find(|k| k.as_str() == s)
    }
}

#[derive(Clone, Debug)]
pub struct WebAddress {
    pub id: Uuid,
    pub engagement_id: Uuid,
    pub agent_id: Uuid,
    pub host: String,
    pub port: u16,
    pub https: bool,
    pub certificate: CertificateKind,
    /// Of the link to the test page.
    pub test_token: Token,
    /// What that link shows instead.
    pub test_scenario: Option<Uuid>,
    /// What everybody gets who has no valid link.
    pub neutral: Neutral,
}

pub(crate) fn open_row(ctx: &AppContext, r: WebAddressRow) -> Result<WebAddress, ApiError> {
    let damaged = || ApiError::internal(format!("web address {} is damaged", r.id));
    let token = ctx.cipher.dec_bytes(&r.test_token)?;
    Ok(WebAddress {
        id: r.id,
        engagement_id: r.engagement_id,
        agent_id: r.agent_id,
        neutral: Neutral::from_stored(&r.neutral()).ok_or_else(damaged)?,
        port: r.port.try_into().map_err(|_| damaged())?,
        https: r.https,
        certificate: CertificateKind::parse(&r.certificate).ok_or_else(damaged)?,
        test_token: Token::from_bytes(token.try_into().map_err(|_| damaged())?),
        host: r.host,
        test_scenario: r.test_scenario_id,
    })
}

impl WebAddress {
    /// `https://portal.example.com:8443`
    pub fn origin(&self) -> String {
        let (scheme, usual) = if self.https {
            ("https", 443)
        } else {
            ("http", 80)
        };
        if self.port == usual {
            format!("{scheme}://{}", self.host)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }

    pub fn subject(&self) -> Subject {
        Subject::new("web_address", self.id, self.origin())
    }
}

/// Why a test link does not show its scenario.
fn not_shown(ctx: &AppContext, scenario: Uuid, name: &str) -> Option<String> {
    let reason = ctx.agents.pages.problem(scenario)?;
    Some(format!(
        "“{name}” cannot be shown, so the test link shows the test page. {reason}"
    ))
}

/// Why strangers do not get what was chosen for them.
fn not_shown_to_strangers(
    ctx: &AppContext,
    a: &WebAddress,
    agent: &Agent,
    scenarios: &[(Uuid, String)],
    fields: &HashMap<Uuid, i32>,
) -> Option<String> {
    let too_old = match &a.neutral {
        Neutral::NotFound(None) => false,
        Neutral::Answer(_) => agents::ignores_answers(agent),
        _ => agents::ignores_visitors(agent),
    };
    if too_old {
        let problem = "Whoever has no link gets “Not found” until this agent is updated.";
        return Some(problem.into());
    }
    let Neutral::Page(scenario) = &a.neutral else {
        return None;
    };
    let named = scenarios.iter().find(|(id, _)| Some(*id) == *scenario);
    let Some((id, name)) = named else {
        let problem = "The page for everybody without a link is gone, so they get “Not found”. \
                       Choose another one.";
        return Some(problem.into());
    };
    let reason = neutral::does_not_fit(name, fields.get(id).copied()).or_else(|| {
        let reason = ctx.agents.pages.problem(*id)?;
        Some(format!("“{name}” cannot be shown: {reason}"))
    })?;
    Some(format!("Whoever has no link gets “Not found”. {reason}"))
}

/// What is in the way of checking who may open the pages.
fn cannot_check(ctx: &AppContext, e: &Engagement, agent: &Agent) -> Option<String> {
    let rule = &e.visitors;
    if !rule.is_everybody() && agents::ignores_visitors(agent) {
        let problem = "This agent cannot check who can open the pages, so it serves nothing here. \
                       Update it.";
        return Some(problem.into());
    }
    if !rule.countries.is_empty() && ctx.countries.is_broken() {
        let problem = "The country data cannot be read, so nobody gets in by their country. An \
                       administrator can repair it under Country data.";
        return Some(problem.into());
    }
    let unknown = ctx.countries.unknown(rule);
    (!unknown.is_empty()).then(|| {
        format!(
            "The country data does not know {}, so nobody gets in from there. An administrator \
             can change it under Country data.",
            unknown.join(", ")
        )
    })
}

async fn shown(ctx: &AppContext, addresses: &[WebAddress]) -> Result<Vec<Value>, ApiError> {
    let mut agents: HashMap<Uuid, Agent> = HashMap::new();
    for a in addresses {
        if let Entry::Vacant(place) = agents.entry(a.agent_id) {
            place.insert(agents::behind_address(ctx, a.agent_id).await?);
        }
    }
    let mut engagements: Vec<Uuid> = addresses.iter().map(|a| a.engagement_id).collect();
    engagements.dedup();
    let engagements = engagements::by_id(ctx, &engagements).await?;
    let ids: Vec<Uuid> = addresses.iter().map(|a| a.id).collect();
    let rows = siphon_db::certificates::of(&ctx.db.pool, &ids).await?;
    let of_strangers: Vec<Uuid> = addresses
        .iter()
        .filter_map(|a| a.neutral.scenario())
        .collect();
    let tested = addresses.iter().filter_map(|a| a.test_scenario);
    let scenarios: Vec<Uuid> = tested.chain(of_strangers.iter().copied()).collect();
    let scenarios = siphon_db::scenarios::names(&ctx.db.pool, &scenarios).await?;
    let fields = siphon_db::scenarios::fields_of_first(&ctx.db.pool, &of_strangers).await?;
    let fields: HashMap<Uuid, i32> = fields.into_iter().collect();
    // An agent that never followed anything has no rule from before.
    let mut unconfirmed = HashSet::new();
    for a in addresses {
        if agents[&a.agent_id].applied_epoch.is_some()
            && let Some(e) = engagements.get(&a.engagement_id)
            && engagements::state(e, Utc::now()).is_served()
            && !agents::confirmed(ctx, a.agent_id, e).await?
        {
            unconfirmed.insert(a.id);
        }
    }
    let shown = addresses.iter().map(|a| {
        let named = |wanted: Option<Uuid>| {
            let found = scenarios.iter().find(|(id, _)| Some(*id) == wanted);
            found.map(|(id, name)| json!({"id": id, "name": name}))
        };
        let scenario = scenarios
            .iter()
            .find(|(id, _)| Some(*id) == a.test_scenario);
        let neutral = a.neutral.stored();
        let row = rows.iter().find(|r| r.web_address_id == a.id);
        let agent = agents.get(&a.agent_id);
        json!({
            "id": a.id,
            "agent": agent.map(|agent| agents::short_json(ctx, agent)),
            "host": a.host,
            "port": a.port,
            "https": a.https,
            "url": a.origin(),
            "certificate": certificates::of(a.certificate, row).json(),
            "test_scenario": named(a.test_scenario),
            "neutral": {
                "kind": neutral.kind,
                "scenario": named(neutral.scenario_id),
                "url": neutral.url,
                "status": neutral.status,
                // The text itself can be long: see `neutral_json`.
                "own": neutral.content.is_some(),
            },
            "wrong_links": agent.and_then(|agent| agents::wrong_links(agent, a.id)),
            "problem": agent
                .and_then(|agent| agents::problem_at(agent, a.id, a.port))
                .or_else(|| cannot_check(ctx, engagements.get(&a.engagement_id)?, agent?))
                .or_else(|| {
                    let text = "The agent has not confirmed yet who can open the pages, so it may \
                                still follow the rule before.";
                    unconfirmed.contains(&a.id).then(|| text.into())
                })
                .or_else(|| scenario.and_then(|(id, name)| not_shown(ctx, *id, name)))
                .or_else(|| not_shown_to_strangers(ctx, a, agent?, &scenarios, &fields)),
        })
    });
    Ok(shown.collect())
}

/// Tells the operators that somebody is trying links out at these addresses of an agent, for each
/// address once a day.
pub(crate) async fn probed(ctx: &AppContext, agent: Uuid, sites: &[Uuid]) -> Result<(), ApiError> {
    for row in db::tell_of_probing(&ctx.db.pool, agent, sites).await? {
        let id = row.id;
        let address = match open_row(ctx, row) {
            Ok(address) => address,
            Err(e) => {
                tracing::error!("nobody was told about wrong links at {id}: {}", e.message());
                continue;
            }
        };
        let engagement = address.engagement_id;
        let message = Message {
            title: "Somebody is trying out links".into(),
            text: format!(
                "More than ten different wrong links were opened within a minute at {}. They show \
                 only what everybody without a link sees.",
                address.origin()
            ),
            link_url: Some(format!("/engagements/{engagement}")),
        };
        let operators = siphon_db::engagements::operators(&ctx.db.pool, engagement).await?;
        let until = Some(Utc::now() + TimeDelta::days(7));
        notifications::notify(ctx, &operators, "web_address.probed", until, &message).await?;
    }
    Ok(())
}

/// The certificate of one address as people see it.
pub async fn certificate(ctx: &AppContext, address: &WebAddress) -> Result<Certificate, ApiError> {
    let rows = siphon_db::certificates::of(&ctx.db.pool, &[address.id]).await?;
    Ok(certificates::of(address.certificate, rows.first()))
}

/// One address as people see it.
pub async fn to_json(ctx: &AppContext, address: &WebAddress) -> Result<Value, ApiError> {
    let mut all = shown(ctx, std::slice::from_ref(address)).await?;
    Ok(all.pop().unwrap_or_default())
}

/// What operators wrote for everybody without a link, whole.
pub fn neutral_json(address: &WebAddress) -> Value {
    let neutral = address.neutral.stored();
    json!({
        "status": neutral.status,
        "headers": neutral.headers,
        "content": neutral.content,
    })
}

async fn of(ctx: &AppContext, e: &Engagement) -> Result<Vec<WebAddress>, ApiError> {
    let rows = db::of_engagement(&ctx.db.pool, e.id).await?;
    rows.into_iter().map(|r| open_row(ctx, r)).collect()
}

/// In the order they were added.
pub async fn list(ctx: &AppContext, e: &Engagement) -> Result<Vec<Value>, ApiError> {
    shown(ctx, &of(ctx, e).await?).await
}

pub async fn get(ctx: &AppContext, e: &Engagement, id: Uuid) -> Result<WebAddress, ApiError> {
    let all = of(ctx, e).await?;
    all.into_iter()
        .find(|a| a.id == id)
        .ok_or_else(ApiError::not_found)
}

/// What people fill in.
struct Fields {
    agent: Uuid,
    host: String,
    port: Option<i32>,
    https: bool,
    certificate: CertificateKind,
    test_scenario: Option<Uuid>,
    neutral: Neutral,
}

impl Fields {
    fn place(&self) -> Place<'_> {
        Place {
            agent_id: self.agent,
            host: &self.host,
            port: self.port.unwrap_or_default(),
            https: self.https,
            certificate: self.certificate.as_str(),
            test_scenario_id: self.test_scenario,
            neutral: self.neutral.stored(),
        }
    }
}

/// SIPHON made certificates of its own once. Those stay as long as they fit.
fn read_certificate(input: &mut Input, f: &Fields, host_before: &str) -> CertificateKind {
    let before = f.certificate;
    let mut typed = before.as_str().to_string();
    input.text("certificate", 16, &mut typed);
    let typed = CertificateKind::parse(&typed);
    if typed.is_none() {
        input.error("certificate", "Use own.");
    }
    match (f.https, typed, before) {
        (false, ..) => CertificateKind::None,
        (true, Some(CertificateKind::Local), CertificateKind::Local) if f.host == host_before => {
            CertificateKind::Local
        }
        (true, Some(CertificateKind::Local), CertificateKind::None | CertificateKind::Own) => {
            let why = "SIPHON makes no certificates for web addresses. Upload one.";
            input.error("certificate", why);
            before
        }
        (true, ..) => CertificateKind::Own,
    }
}

/// Puts the fields of a request over `f` and checks the result.
fn read_fields(mut f: Fields, body: Map<String, Value>) -> Result<Fields, ApiError> {
    let mut input = Input::new(body);
    let mut agent = f.agent.to_string();
    let host_before = f.host.clone();
    input.text("agent", 64, &mut agent);
    input.text("host", 253, &mut f.host);
    input.number("port", 1..=65535, &mut f.port);
    input.flag("https", &mut f.https);
    match agent.parse() {
        Ok(id) if id != Uuid::nil() => f.agent = id,
        _ => input.error("agent", "Choose an agent."),
    }
    match normalize_host(&f.host) {
        Ok(host) => f.host = host,
        Err(e) => input.error("host", e),
    }
    if f.port.is_none() {
        input.error("port", "Enter a port, usually 443.");
    }
    f.certificate = read_certificate(&mut input, &f, &host_before);
    if let Some(scenario) = input.json("test_scenario", NO_SCENARIO) {
        f.test_scenario = scenario;
    }
    neutral::read(&mut input, &f.host, &mut f.neutral);
    input.finish()?;
    Ok(f)
}

fn saved(ctx: &AppContext, saved: Saved) -> Result<WebAddress, ApiError> {
    let (field, message) = match saved {
        Ok(row) => return open_row(ctx, row),
        Err(Refused::Agent) => (
            "agent",
            "This company cannot use this agent. Choose another.",
        ),
        Err(Refused::Taken) => (
            "host",
            "This agent uses this name and port already. Choose another name, port or agent.",
        ),
        Err(Refused::Mixed) => (
            "https",
            "This agent uses this port the other way (HTTPS or HTTP). Choose another port.",
        ),
        Err(Refused::InUse) => {
            return Err(ApiError::conflict("A running campaign uses this address."));
        }
        Err(Refused::Scenario) => ("test_scenario", NO_SCENARIO),
        Err(Refused::Neutral) => ("neutral_scenario", NO_SCENARIO),
    };
    Err(ApiError::field(field, message))
}

/// After a change: tells the agents and writes the audit entry.
async fn record(
    ctx: &AppContext,
    event: Event,
    access: &CompanyAccess,
    e: &Engagement,
    address: &WebAddress,
    mut details: Value,
) {
    ctx.agents.changed();
    details["engagement"] = json!(e.name);
    details["engagement_id"] = json!(e.id);
    details["company"] = json!(access.company.name());
    let actor = Some(&access.caller.user);
    audit::record(ctx, event, actor, Some(address.subject()), details).await;
}

pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<WebAddress, ApiError> {
    access.require(CompanyRole::Operator)?;
    let empty = Fields {
        agent: Uuid::nil(),
        host: String::new(),
        port: Some(443),
        https: true,
        certificate: CertificateKind::Own,
        test_scenario: None,
        neutral: Neutral::NotFound(None),
    };
    let f = read_fields(empty, body)?;
    neutral::check(ctx, e.company_id, &f.neutral).await?;
    let token = ctx.cipher.enc_bytes(Token::random().as_bytes())?;
    let row = db::insert(&ctx.db.pool, e.company_id, e.id, f.place(), &token).await?;
    let made = saved(ctx, row)?;
    let details = json!({"agent": agents::behind_address(ctx, made.agent_id).await?.name});
    record(ctx, Event::AddressCreated, access, e, &made, details).await;
    Ok(made)
}

pub async fn update(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    old: &WebAddress,
    body: Map<String, Value>,
) -> Result<WebAddress, ApiError> {
    access.require(CompanyRole::Operator)?;
    let fields = Fields {
        agent: old.agent_id,
        host: old.host.clone(),
        port: Some(old.port.into()),
        https: old.https,
        certificate: old.certificate,
        test_scenario: old.test_scenario,
        neutral: old.neutral.clone(),
    };
    let f = read_fields(fields, body)?;
    if f.neutral != old.neutral {
        neutral::check(ctx, e.company_id, &f.neutral).await?;
    }
    let used = Uses::Address(old.id);
    let mut row = db::save(&ctx.db.pool, e.company_id, old.id, f.place()).await?;
    if let Some(Err(Refused::InUse)) = row
        && campaigns::let_go(ctx, access, used).await?
    {
        row = db::save(&ctx.db.pool, e.company_id, old.id, f.place()).await?;
    }
    if let Some(Err(Refused::InUse)) = row {
        let names = siphon_db::campaigns::using(&ctx.db.pool, used).await?;
        let names: Vec<&str> = names.iter().map(|c| c.settings.name.as_str()).collect();
        return Err(ApiError::conflict(format!(
            "Links of a running campaign lead here ({}), so its name, port and kind of \
             certificate stay. End the campaign first.",
            names.join(", ")
        )));
    }
    let now = saved(ctx, row.ok_or_else(ApiError::not_found)?)?;
    let scenario = |a: &WebAddress| a.test_scenario.map_or(String::new(), |id| id.to_string());
    let details = audit::changes([
        ("test_scenario", scenario(old), scenario(&now)),
        ("neutral", old.neutral.text(), now.neutral.text()),
        ("url", old.origin(), now.origin()),
        ("agent", old.agent_id.to_string(), now.agent_id.to_string()),
        (
            "certificate",
            old.certificate.as_str().into(),
            now.certificate.as_str().into(),
        ),
    ]);
    record(ctx, Event::AddressUpdated, access, e, &now, details).await;
    Ok(now)
}

pub async fn delete(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    address: &WebAddress,
) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    let used = Uses::Address(address.id);
    let gone = match db::delete(&ctx.db.pool, address.id).await {
        Err(e) if e.is_check_violation() => {
            campaigns::make_way(ctx, access, used, e).await?;
            db::delete(&ctx.db.pool, address.id).await?
        }
        gone => gone?,
    };
    if !gone {
        return Err(ApiError::not_found());
    }
    record(ctx, Event::AddressDeleted, access, e, address, json!({})).await;
    Ok(())
}

/// The pages behind the test link with address and name, the first one first.
async fn test_pages(
    ctx: &AppContext,
    address: &WebAddress,
) -> Result<Vec<(Uuid, String, String)>, ApiError> {
    let mut pages: Vec<(Uuid, String, String)> = Vec::new();
    if let Some(id) = address.test_scenario {
        let stages = scenarios::stages(ctx, id).await?.into_iter();
        pages.extend(stages.map(|s| (s.id, s.slug, s.name)));
    }
    // Also after a scenario, for what happened there before.
    let test = testpage::STAGES.iter();
    pages.extend(test.map(|s| (s.id, s.slug.into(), s.name.into())));
    Ok(pages)
}

fn link_to(address: &WebAddress, pages: &[(Uuid, String, String)]) -> String {
    let slug = pages.first().map_or("", |(_, slug, _)| slug);
    let WebAddress {
        https,
        host,
        port,
        test_token,
        ..
    } = address;
    link::url(*https, host, *port, test_token, slug)
}

/// The link for trying out an address.
pub(crate) async fn test_link(ctx: &AppContext, address: &WebAddress) -> Result<String, ApiError> {
    Ok(link_to(address, &test_pages(ctx, address).await?))
}

/// The link for trying it out, and what happened there last.
pub async fn test(
    ctx: &AppContext,
    access: &CompanyAccess,
    address: &WebAddress,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let pages = test_pages(ctx, address).await?;
    let link = link_to(address, &pages);
    let events = siphon_db::agent_events::latest_tests(&ctx.db.pool, address.id, TEST_EVENTS);
    let email = match address.test_scenario {
        Some(id) => siphon_db::emails::of(&ctx.db.pool, id).await?,
        None => None,
    };
    let events = events_json(&events.await?, &pages, email.as_ref());
    Ok(json!({"link": link, "events": events}))
}

/// What happened with a test link. `pages` are its pages with address and name.
pub(crate) fn events_json(
    events: &[EventRow],
    pages: &[(Uuid, String, String)],
    email: Option<&Email>,
) -> Vec<Value> {
    let attachments = email.map_or(&[][..], |email| &email.content.attachments);
    let event = |e: &EventRow| {
        let attachment = attachments.iter().find(|a| a.id == e.stage_id);
        let page = pages.iter().find(|(id, _, _)| *id == e.stage_id);
        json!({
            "kind": e.kind,
            "stage": page.map(|(_, slug, _)| slug),
            "page": page.map(|(_, _, name)| name),
            "attachment": attachment.map(|a| &a.name),
            // The email, or an address elsewhere, is no page.
            "deleted": page.is_none() && attachment.is_none() && e.stage_id != e.campaign_id,
            "at": e.at,
        })
    };
    events.iter().map(event).collect()
}
