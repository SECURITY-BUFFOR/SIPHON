//! Campaigns of an engagement. Each works on its own copy of a scenario: changes in the library do
//! not reach it, and what people got to see stays known, also when somebody corrects a page while
//! it runs.

pub mod participants;
pub mod readiness;
mod steps;
mod tryout;
mod versions;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use siphon_db::campaigns::{self as db, CampaignRow, Deleted, Refused, Settings, Uses};
use siphon_db::web_addresses::WebAddressRow;
use siphon_protocol::link::Token;
use uuid::Uuid;

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::agents::Agent;
use crate::audit::{self, Event, Subject};
use crate::copies::{self, Stored, Wishes};
use crate::emails::{self, Email};
use crate::engagements::{self, Engagement};
use crate::files;
use crate::input::{Input, NAME_MAX};
use crate::scenarios::{self, Place, Scenario, Stage};
use crate::{ApiError, AppContext, agents, sending, web_addresses};

pub(crate) use steps::back_up;
pub use steps::{end, go_on, pause, start};
pub use tryout::{test, test_email};
pub use versions::{email_preview, page_preview, version, version_file, versions};

pub type Campaign = CampaignRow;

/// Most days over which emails are spread.
const DAYS_MAX: i32 = 60;
/// Most lists of one campaign.
const LISTS_MAX: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Draft,
    /// Started, but its time has not come.
    Waiting,
    Running,
    Paused,
    Ended,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Ended => "ended",
        }
    }
}

/// A stop of the engagement pauses its campaigns, and its end is theirs.
pub fn state(c: &Campaign, e: &Engagement, now: DateTime<Utc>) -> State {
    let Some(begins) = c.begins else {
        return State::Draft;
    };
    let engagement = engagements::state(e, now);
    if c.ended_at.is_some() || engagement == engagements::State::Ended {
        State::Ended
    } else if c.paused_at.is_some() || engagement == engagements::State::Stopped {
        State::Paused
    } else if now < begins {
        State::Waiting
    } else {
        State::Running
    }
}

/// A time on a day somewhere. Where the clocks skip it, the first moment after it.
pub(crate) fn local(day: NaiveDate, time: NaiveTime, tz: Tz) -> DateTime<Utc> {
    let wanted = day.and_time(time);
    (0..=12)
        .find_map(|quarters| {
            let local = wanted + TimeDelta::minutes(15 * quarters);
            tz.from_local_datetime(&local).earliest()
        })
        .map_or_else(|| wanted.and_utc(), |t| t.with_timezone(&Utc))
}

/// When the first email can go out if it is started now.
pub(crate) fn begins(s: &Settings, tz: Tz, now: DateTime<Utc>) -> DateTime<Utc> {
    let begins = s.start_date.map(|day| local(day, s.start_time, tz));
    begins.map_or(now, |begins| begins.max(now))
}

fn time(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

fn hours(s: &Settings) -> Option<(String, String)> {
    s.hours_from
        .zip(s.hours_to)
        .map(|(a, b)| (time(a), time(b)))
}

// ---- reading ----

/// The campaign with its engagement, when the caller has anything to do with its company.
pub async fn get(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(Campaign, Engagement, CompanyAccess), ApiError> {
    let row = db::get(&ctx.db.pool, id).await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    let (engagement, access) = engagements::get(ctx, caller, row.engagement_id).await?;
    Ok((row, engagement, access))
}

/// Whether a rule of these pages asks for a department or a position.
fn asks_about_people(pages: &[Stage]) -> bool {
    let mut rules = pages.iter().flat_map(|s| &s.rules);
    rules.any(|r| r.person().is_some())
}

/// Why nobody can open the pages, as far as an agent was to show them.
fn pages_problem(
    ctx: &AppContext,
    c: &Campaign,
    pages: &[Stage],
    email: Option<&Email>,
    https: bool,
    agent: Option<&Agent>,
) -> Option<String> {
    if pages.is_empty() {
        return Some("This campaign has no page any more, so its links lead nowhere.".into());
    }
    if let Some(page) = scenarios::needs_https(pages).filter(|_| !https) {
        let reason = scenarios::https_missing(&page.name);
        return Some(format!("The pages are not shown: {reason}"));
    }
    if let Some(agent) = agent.filter(|a| agents::ignores_people(a) && asks_about_people(pages)) {
        let reason = agents::too_old_for_people(&agent.name);
        return Some(format!("The pages are not shown: {reason}"));
    }
    if let Some(agent) = agent.filter(|a| agents::ignores_attachments(a))
        && email.is_some_and(|email| emails::needs_newer_agent(&email.content))
    {
        let reason = agents::too_old_for_attachments(&agent.name);
        return Some(format!(
            "Whoever scans a QR code or opens an attachment only gets “Not found”: {reason}"
        ));
    }
    let reason = ctx.agents.pages.problem(c.scenario_id)?;
    Some(format!("The pages cannot be shown: {reason}"))
}

pub async fn to_json(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    access: &CompanyAccess,
) -> Result<Value, ApiError> {
    let pool = &ctx.db.pool;
    let s = &c.settings;
    let sender = match s.sender_id {
        Some(id) => siphon_db::senders::get(pool, id).await?,
        None => None,
    };
    let address = match s.web_address_id {
        Some(id) => siphon_db::web_addresses::by_id(pool, id).await?,
        None => None,
    };
    let https = address.as_ref().is_some_and(|row| row.https);
    let mut agent = None;
    let address = match address {
        Some(row) => {
            let address = web_addresses::open_row(ctx, row)?;
            let agent = &*agent.insert(agents::behind_address(ctx, address.agent_id).await?);
            Some(json!({"id": address.id, "url": address.origin(), "agent": agent.name}))
        }
        None => None,
    };
    let lists = db::lists(pool, c.id).await?;
    let lists = lists
        .iter()
        .map(|l| json!({"id": l.id, "name": l.name, "people": l.people}));
    let pages = scenarios::stages(ctx, c.scenario_id).await?;
    let email = siphon_db::emails::of(pool, c.scenario_id).await?;
    let now = Utc::now();
    let state = state(c, e, now);
    let sending = match c.started_at {
        Some(_) => sending::progress(ctx, c, e, now).await?,
        None => Value::Null,
    };
    let parts = ["planned", "on_its_way", "sent", "refused", "unclear"];
    let people = parts.map(|part| sending[part].as_i64()).into_iter();
    let people: Option<i64> = people.sum();
    let going = !matches!(state, State::Draft | State::Ended);
    let problem =
        pages_problem(ctx, c, &pages, email.as_ref(), https, agent.as_ref()).filter(|_| going);
    let reason = c.paused_reason.as_deref().map(|r| ctx.cipher.dec_str(r));
    let reason = reason.transpose()?;
    let paused = match (state, c.paused_at) {
        (State::Paused, Some(since)) => {
            json!({"since": since, "why": c.paused_why, "reason": reason})
        }
        (State::Paused, None) => json!({"since": e.stopped_at, "why": "stopped", "reason": null}),
        _ => Value::Null,
    };
    Ok(json!({
        "id": c.id,
        "company": {
            "id": access.company.id,
            "name": access.company.name(),
            "roles": access.role_names(),
        },
        "engagement": {
            "id": e.id,
            "name": e.name,
            "state": engagements::state(e, now).as_str(),
        },
        "created": c.created,
        "updated": c.updated,
        "name": s.name,
        "state": state.as_str(),
        "scenario": {
            "id": c.scenario_id,
            "pages": pages.len(),
            "email": email.is_some(),
        },
        "lists": lists.collect::<Vec<_>>(),
        "leave_out": s.leave_out,
        "sender": sender.map(|row| json!({
            "id": row.id,
            "name": row.fields.name,
            "from_address": row.fields.from_address,
        })),
        "address": address,
        "schedule": {
            "date": s.start_date,
            "time": time(s.start_time),
            "days": s.days,
            "hours": hours(s).map(|(from, to)| json!({"from": from, "to": to})),
            "time_zone": e.scope.time_zone.name(),
        },
        "close_links": s.close_links,
        "picture": s.picture,
        "started_at": c.started_at,
        "begins": c.begins,
        "paused": paused,
        "problem": problem,
        "ended_at": c.ended_at,
        "people": people,
        "sending": sending,
        "link_origin": c.link_origin,
        "backup": c.backup,
        "version": c.version,
        "version_since": c.version_since,
    }))
}

/// The same with what a draft still needs before it can start.
pub async fn detail(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    access: &CompanyAccess,
) -> Result<Value, ApiError> {
    let mut shown = to_json(ctx, c, e, access).await?;
    let checks = match c.started_at {
        Some(_) => Vec::new(),
        None => readiness::readiness(ctx, c, e, &access.company).await?,
    };
    shown["checks"] = checks.iter().map(readiness::Check::json).collect();
    Ok(shown)
}

/// Asks the mail server and the web address of a draft again.
pub async fn check(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    access: &CompanyAccess,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    if c.started_at.is_none() {
        readiness::ask(ctx, c).await?;
    }
    detail(ctx, c, e, access).await
}

/// The newest first.
pub async fn list(
    ctx: &AppContext,
    e: &Engagement,
    access: &CompanyAccess,
) -> Result<Vec<Value>, ApiError> {
    let mut shown = Vec::new();
    for c in db::list(&ctx.db.pool, e.id).await? {
        shown.push(to_json(ctx, &c, e, access).await?);
    }
    Ok(shown)
}

/// These campaigns with their engagements and states.
async fn with_states(
    ctx: &AppContext,
    all: Vec<Campaign>,
) -> Result<Vec<(Campaign, Engagement, State)>, ApiError> {
    let ids: Vec<Uuid> = all.iter().map(|c| c.engagement_id).collect();
    let engagements = engagements::by_id(ctx, &ids).await?;
    let now = Utc::now();
    let known = all.into_iter().filter_map(|c| {
        let e = engagements.get(&c.engagement_id)?.clone();
        let state = state(&c, &e, now);
        Some((c, e, state))
    });
    Ok(known.collect())
}

/// The campaign whose copy a scenario is.
async fn of_copy(
    ctx: &AppContext,
    s: &Scenario,
) -> Result<Option<(Campaign, Engagement, State)>, ApiError> {
    let Some(id) = s.campaign_id else {
        return Ok(None);
    };
    let found = db::get(&ctx.db.pool, id).await?;
    Ok(with_states(ctx, found.into_iter().collect()).await?.pop())
}

/// The same as the scenario shows it.
pub(crate) async fn around(ctx: &AppContext, s: &Scenario) -> Result<Option<Value>, ApiError> {
    let found = of_copy(ctx, s).await?;
    Ok(found.map(|(c, e, state)| {
        json!({
            "id": c.id,
            "name": c.settings.name,
            "state": state.as_str(),
            "engagement": {"id": e.id, "name": e.name},
        })
    }))
}

/// Refuses to change the copy of a campaign that is over.
pub(crate) async fn check_change(ctx: &AppContext, s: &Scenario) -> Result<(), ApiError> {
    match of_copy(ctx, s).await? {
        Some((_, _, State::Ended)) => Err(siphon_db::DbError::CampaignEnded.into()),
        _ => Ok(()),
    }
}

/// Where people get the pages of this scenario now.
async fn live_at(ctx: &AppContext, s: &Scenario) -> Result<Option<WebAddressRow>, ApiError> {
    let c = match of_copy(ctx, s).await? {
        None | Some((_, _, State::Draft)) => return Ok(None),
        Some((c, _, _)) => c,
    };
    Ok(match c.settings.web_address_id {
        Some(id) => siphon_db::web_addresses::by_id(&ctx.db.pool, id).await?,
        None => None,
    })
}

/// Whether people get the pages of this scenario now, without encryption.
pub(crate) async fn is_open(ctx: &AppContext, s: &Scenario) -> Result<bool, ApiError> {
    let address = live_at(ctx, s).await?;
    Ok(address.is_some_and(|a| !a.https))
}

/// The agent that leads people through this scenario now, when it `ignores` something.
pub(crate) async fn is_led_by_older(
    ctx: &AppContext,
    s: &Scenario,
    ignores: impl Fn(&Agent) -> bool,
) -> Result<Option<Agent>, ApiError> {
    let Some(address) = live_at(ctx, s).await? else {
        return Ok(None);
    };
    let agent = agents::behind_address(ctx, address.agent_id).await?;
    Ok(Some(agent).filter(ignores))
}

// ---- changing ----

pub(crate) fn subject(c: &Campaign) -> Subject {
    Subject::new("campaign", c.id, &c.settings.name)
}

/// After a change: tells the agents, and writes the audit entry.
async fn record(
    ctx: &AppContext,
    event: Event,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
    mut details: Value,
) {
    ctx.agents.changed();
    details["engagement"] = json!(e.name);
    details["engagement_id"] = json!(e.id);
    details["company"] = json!(access.company.name());
    details["company_id"] = json!(access.company.id);
    let actor = Some(&access.caller.user);
    audit::record(ctx, event, actor, Some(subject(c)), details).await;
}

fn check_name(input: &mut Input, name: &str) {
    if name.is_empty() {
        input.error("name", "Enter a name.");
    }
}

/// `{scenario, name, services}`: a draft with its own copy of a scenario of the company or of the
/// library. Without a name it gets the one of the scenario.
pub async fn create(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    body: Map<String, Value>,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    const NO_SCENARIO: &str = "Choose a scenario of this company or of the library.";
    let mut input = Input::new(body);
    let id = input.json::<Option<Uuid>>("scenario", NO_SCENARIO);
    let scenario = match id.flatten() {
        Some(id) => siphon_db::scenarios::get(&ctx.db.pool, id).await?,
        None => None,
    };
    // Every operator may use the library.
    let company = Some(access.company.id);
    let usable = |s: &Scenario| s.campaign_id.is_none() && [company, None].contains(&s.company_id);
    let scenario = scenario.filter(usable);
    if scenario.is_none() {
        input.error("scenario", NO_SCENARIO);
    }
    let mut name = scenario
        .as_ref()
        .map_or(String::new(), |s| s.about.name.clone());
    input.text("name", NAME_MAX, &mut name);
    if scenario.is_some() {
        check_name(&mut input, &name);
    }
    let wishes = Wishes {
        services: copies::read_services(&mut input),
        ..Wishes::default()
    };
    input.finish()?;
    let scenario = scenario.ok_or_else(ApiError::not_found)?;

    let (ctx, access, e) = (ctx.clone(), access.clone(), e.clone());
    copies::to_the_end(async move {
        let to = Place::Company(access.clone());
        let mut stored = Stored::default();
        let made = async {
            let copy = copies::whole(&ctx, &scenario, &to, &wishes, &mut stored).await?;
            let token = ctx.cipher.enc_bytes(Token::random().as_bytes())?;
            let pool = &ctx.db.pool;
            let row = db::insert(pool, access.company.id, e.id, &name, &token, &copy).await?;
            row.ok_or_else(ApiError::not_found)
        };
        let c = match made.await {
            Ok(c) => c,
            Err(problem) => {
                stored.remove(&ctx).await;
                return Err(problem);
            }
        };
        let mut details = json!({"scenario": scenario.about.name, "scenario_id": scenario.id});
        if scenario.company_id.is_none() {
            details["from_library"] = json!(true);
        }
        record(&ctx, Event::CampaignCreated, &access, &e, &c, details).await;
        Ok(c)
    })
    .await
}

/// Hours as people type them.
#[derive(Deserialize)]
struct Hours {
    from: String,
    to: String,
}

fn read_time(typed: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(typed.trim(), "%H:%M").ok()
}

fn read_schedule(input: &mut Input, s: &mut Settings) {
    input.date("date", &mut s.start_date);
    let mut typed = time(s.start_time);
    input.text("time", 5, &mut typed);
    match read_time(&typed) {
        Some(time) => s.start_time = time,
        None => input.error("time", "Enter a time such as 09:00."),
    }
    let mut days = Some(s.days);
    input.number("days", 0..=DAYS_MAX, &mut days);
    match days {
        Some(days) => s.days = days,
        None => input.error("days", format!("Enter a number from 0 to {DAYS_MAX}.")),
    }
    const HOURS: &str = "Enter two times such as 08:00 and 16:00, the earlier one first.";
    match input.json::<Option<Hours>>("hours", HOURS) {
        None => {}
        Some(None) => (s.hours_from, s.hours_to) = (None, None),
        Some(Some(h)) => match (read_time(&h.from), read_time(&h.to)) {
            (Some(from), Some(to)) if from < to => {
                (s.hours_from, s.hours_to) = (Some(from), Some(to));
            }
            _ => input.error("hours", HOURS),
        },
    }
}

/// On one line, for the audit log.
fn schedule_text(s: &Settings) -> String {
    let day = s
        .start_date
        .map_or("after the start".into(), |d| d.to_string());
    let hours = match hours(s) {
        Some((from, to)) => format!(", Monday to Friday {from}-{to}"),
        None => String::new(),
    };
    format!("{day} {}, {} days{hours}", time(s.start_time), s.days)
}

fn changed_meanwhile() -> ApiError {
    ApiError::conflict("Somebody changed this campaign meanwhile. Load it again.")
}

/// Why a campaign cannot get these settings any more.
fn too_late(c: &Campaign, state: State, new: &Settings, same_lists: bool) -> Option<&'static str> {
    let old = &c.settings;
    let only = |s: &Settings| Settings {
        name: old.name.clone(),
        ..s.clone()
    };
    if state == State::Ended {
        let same = same_lists && only(new) == *old;
        return (!same).then_some("This campaign has ended. Only its name can change.");
    }
    c.started_at?;
    let fixed = Settings {
        sender_id: old.sender_id,
        close_links: old.close_links,
        ..only(new)
    };
    let same = same_lists && fixed == *old && new.sender_id.is_some();
    (!same).then_some(
        "This campaign has started. Only its name, from where it is sent and what happens with \
         links after the last page can change, and its pages and email.",
    )
}

/// `{name, sender, address, lists, leave_out, schedule: {date, time, days, hours: {from, to}},
/// close_links, picture}`; the parts that are not given stay.
pub async fn update(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
    body: Map<String, Value>,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    const NO_SENDER: &str = "This company has no such sender. Choose another.";
    const NO_ADDRESS: &str = "This engagement has no such web address. Choose another.";
    const NO_LIST: &str = "This company has no such list. Choose others.";
    let mut input = Input::new(body);
    let mut new = c.settings.clone();
    input.text("name", NAME_MAX, &mut new.name);
    check_name(&mut input, &new.name);
    if let Some(sender) = input.json("sender", NO_SENDER) {
        new.sender_id = sender;
    }
    if let Some(address) = input.json("address", NO_ADDRESS) {
        new.web_address_id = address;
    }
    let old_lists = db::lists(&ctx.db.pool, c.id).await?;
    let old_lists: Vec<Uuid> = old_lists.iter().map(|l| l.id).collect();
    let mut lists: Vec<Uuid> = match input.json("lists", NO_LIST) {
        Some(lists) => lists,
        None => old_lists.clone(),
    };
    lists.sort_unstable();
    lists.dedup();
    if lists.len() > LISTS_MAX {
        input.error("lists", format!("Up to {LISTS_MAX} lists are possible."));
    }
    input.flag("leave_out", &mut new.leave_out);
    input.flag("close_links", &mut new.close_links);
    input.flag("picture", &mut new.picture);
    input.object("schedule", |input| read_schedule(input, &mut new));
    input.finish()?;

    let same_lists = lists.len() == old_lists.len() && lists.iter().all(|l| old_lists.contains(l));
    if let Some(reason) = too_late(c, state(c, e, Utc::now()), &new, same_lists) {
        return Err(ApiError::conflict(reason));
    }
    if same_lists && new == c.settings {
        return Ok(c.clone());
    }
    let saved = db::save(&ctx.db.pool, access.company.id, c, &new, &lists).await?;
    let now = match saved.ok_or_else(changed_meanwhile)? {
        Ok(now) => now,
        Err(Refused::Sender) => return Err(ApiError::field("sender", NO_SENDER)),
        Err(Refused::Address) => return Err(ApiError::field("address", NO_ADDRESS)),
        Err(Refused::List) => return Err(ApiError::field("lists", NO_LIST)),
    };
    let id = |id: Option<Uuid>| id.map_or(String::new(), |id| id.to_string());
    let ids = |all: &[Uuid]| {
        let all: Vec<String> = all.iter().map(Uuid::to_string).collect();
        all.join(", ")
    };
    let old = &c.settings;
    let details = audit::changes([
        ("name", old.name.clone(), new.name.clone()),
        ("sender", id(old.sender_id), id(new.sender_id)),
        ("address", id(old.web_address_id), id(new.web_address_id)),
        (
            "lists",
            ids(&old_lists),
            if same_lists {
                ids(&old_lists)
            } else {
                ids(&lists)
            },
        ),
        (
            "leave_out",
            old.leave_out.to_string(),
            new.leave_out.to_string(),
        ),
        ("schedule", schedule_text(old), schedule_text(&new)),
        (
            "close_links",
            old.close_links.to_string(),
            new.close_links.to_string(),
        ),
        ("picture", old.picture.to_string(), new.picture.to_string()),
    ]);
    record(ctx, Event::CampaignUpdated, access, e, &now, details).await;
    Ok(now)
}

/// Only drafts: what happened in a campaign belongs to the evidence of its engagement.
pub async fn delete(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    match db::delete(&ctx.db.pool, c).await? {
        Deleted::Done(keys) => files::remove_content(ctx, &keys).await,
        Deleted::Gone => return Err(ApiError::not_found()),
        Deleted::Started => {
            return Err(ApiError::conflict(
                "This campaign has started, so it stays with its engagement. End it instead.",
            ));
        }
    }
    record(ctx, Event::CampaignDeleted, access, e, c, json!({})).await;
    Ok(())
}

/// Ends the campaigns that need something for good when all of them are over because their
/// engagements are, so that it can go. Until then an engagement could be extended, and they would
/// go on. False when that is not so, or there are none.
pub(crate) async fn let_go(
    ctx: &AppContext,
    access: &CompanyAccess,
    what: Uses,
) -> Result<bool, ApiError> {
    let all = with_states(ctx, db::using(&ctx.db.pool, what).await?).await?;
    if all.is_empty() || all.iter().any(|(_, _, state)| *state != State::Ended) {
        return Ok(false);
    }
    for (c, e, _) in &all {
        if db::end(&ctx.db.pool, c.id).await? {
            let details = json!({"why": "engagement"});
            record(ctx, Event::CampaignEnded, access, e, c, details).await;
        }
    }
    Ok(true)
}

/// After the database refused to delete something without which no campaign can go on: `Ok` when
/// it can go now, else who needs it.
pub(crate) async fn make_way(
    ctx: &AppContext,
    access: &CompanyAccess,
    what: Uses,
    refused: siphon_db::DbError,
) -> Result<(), ApiError> {
    if let_go(ctx, access, what).await? {
        return Ok(());
    }
    let reason = needed_by(ctx, what).await?;
    Err(reason.unwrap_or_else(|| refused.into()))
}

/// Why something cannot be deleted: campaigns need it.
pub(crate) async fn needed_by(ctx: &AppContext, what: Uses) -> Result<Option<ApiError>, ApiError> {
    let all = with_states(ctx, db::using(&ctx.db.pool, what).await?).await?;
    let results = matches!(what, Uses::Service(_));
    let needing = all.iter().filter(|(_, _, s)| results || *s != State::Ended);
    let names: Vec<String> = needing
        .map(|(c, _, _)| format!("“{}”", c.settings.name))
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let names = names.join(", ");
    Ok(Some(ApiError::conflict(match what {
        Uses::Sender(_) => format!("Emails still go out from here for {names}."),
        Uses::Address(_) => format!("Links still lead here from {names}. End it first."),
        Uses::Service(_) => format!("The results of {names} are about this service, so it stays."),
    })))
}
