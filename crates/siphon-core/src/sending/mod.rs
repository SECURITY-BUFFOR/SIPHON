//! Sends the emails of running campaigns.
//!
//! Everything that decides whether an email may leave is looked at right before each one, and the
//! email is only taken when nothing of it changed since. So nothing leaves after a stop, except an
//! email that a mail server is just getting. An email that is taken belongs to one server only,
//! and is never sent a second time unless somebody decides that.

mod schedule;
mod worker;

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Value, json};
use siphon_db::sending::{self as db, ProblemRow};
use tokio::task::{AbortHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub(crate) use schedule::is_open;
pub use schedule::{Schedule, plan};

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Event};
use crate::campaigns::participants::Participant;
use crate::campaigns::{self, Campaign};
use crate::engagements::{self, Engagement, State};
use crate::notifications::{self, Message};
use crate::scenarios::aside;
use crate::{ApiError, AppContext, agents, companies, web_addresses};

/// How often it is looked for emails that are due.
const LOOK: Duration = Duration::from_secs(1);
/// How long to wait when the database does not answer.
const TROUBLE: Duration = Duration::from_secs(10);
/// After this time the backup at the start of a campaign is made again.
const BACKUP: TimeDelta = TimeDelta::minutes(10);
/// So many people whose email did not simply go out are shown.
const PROBLEMS: i64 = 500;

/// Sends until `end`, and then returns when no email is on its way any more. Any number of servers
/// can do this at the same time; only the one to which an agent is connected sends for it.
pub async fn run(ctx: AppContext, end: CancellationToken) {
    let mut workers = JoinSet::new();
    let mut busy: HashMap<Uuid, AbortHandle> = HashMap::new();
    let mut backups: HashMap<Uuid, AbortHandle> = HashMap::new();
    while !end.is_cancelled() {
        while let Some(done) = workers.try_join_next() {
            if let Err(e) = done {
                tracing::error!("sending stopped unexpectedly: {e}");
            }
        }
        busy.retain(|_, worker| !worker.is_finished());
        // One that stopped unexpectedly is made again.
        backups.retain(|_, backup| !backup.is_finished());
        let pause = match look(&ctx, &mut backups).await {
            Ok(senders) => {
                for sender in senders {
                    busy.entry(sender).or_insert_with(|| {
                        workers.spawn(worker::work(ctx.clone(), sender, end.clone()))
                    });
                }
                LOOK
            }
            Err(e) => {
                tracing::warn!("no emails are sent at the moment: {}", e.message());
                TROUBLE
            }
        };
        let _ = tokio::time::timeout(pause, end.cancelled()).await;
    }
    while workers.join_next().await.is_some() {}
}

/// Tidies up after servers that were interrupted. Returns the senders with an email that is due.
async fn look(
    ctx: &AppContext,
    backups: &mut HashMap<Uuid, AbortHandle>,
) -> Result<Vec<Uuid>, ApiError> {
    let pool = &ctx.db.pool;
    let text = "The server was interrupted while this email was on its way.";
    let lost = db::give_up(pool, longest(ctx), &sealed(ctx, text)?).await?;
    if lost > 0 {
        tracing::warn!("{lost} emails were on their way when a server was interrupted");
    }
    for c in db::without_backup(pool, BACKUP).await? {
        backups
            .entry(c.id)
            .or_insert_with(|| tokio::spawn(campaigns::back_up(ctx.clone(), c)).abort_handle());
    }
    Ok(db::busy(pool).await?)
}

/// Longer than an email can be on its way: the mail server has this long for each answer, and ten
/// times as long after the email itself.
fn longest(ctx: &AppContext) -> TimeDelta {
    let patience = TimeDelta::from_std(ctx.settings.email.timeout).unwrap_or(TimeDelta::hours(1));
    patience * 15 + TimeDelta::minutes(1)
}

/// What mail servers say can contain an address.
fn sealed(ctx: &AppContext, reason: &str) -> Result<Vec<u8>, ApiError> {
    Ok(ctx.cipher.enc_str(reason)?)
}

/// The time that was chosen for the emails of a campaign, from a moment on. `None` without the days
/// of the engagement.
pub(crate) fn schedule(
    c: &Campaign,
    e: &Engagement,
    begins: DateTime<Utc>,
    from: DateTime<Utc>,
    all: usize,
) -> Option<Schedule> {
    let s = &c.settings;
    let (first, until) = e.scope.window()?;
    Some(Schedule {
        begins,
        from: from.max(first),
        until,
        days: u32::try_from(s.days).unwrap_or(0),
        hours: s.hours_from.zip(s.hours_to),
        tz: e.scope.time_zone,
        all,
    })
}

/// Why no email of a campaign may leave at this moment.
async fn obstacle(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    now: DateTime<Utc>,
) -> Result<Option<String>, ApiError> {
    let because = |text: &str| Ok(Some(text.to_string()));
    if campaigns::state(c, e, now) != campaigns::State::Running {
        return because("This campaign is not running.");
    }
    if engagements::state(e, now) != State::Running {
        return because("The engagement is not running. Its page says why.");
    }
    if c.backup.is_none() {
        return because("The backup from the start is being made.");
    }
    let hours = c.settings.hours_from.zip(c.settings.hours_to);
    if !is_open(hours, e.scope.time_zone, now) {
        return because("It is outside of the working hours.");
    }
    let address = match c.settings.web_address_id {
        Some(id) => siphon_db::web_addresses::by_id(&ctx.db.pool, id).await?,
        None => None,
    };
    let Some(address) = address else {
        return because("The web address of this campaign is gone.");
    };
    let address = web_addresses::open_row(ctx, address)?;
    let agent = agents::behind_address(ctx, address.agent_id).await?;
    let name = &agent.name;
    if agent.removed_at.is_some() || !ctx.agents.online(agent.id) {
        return Ok(Some(format!("The agent “{name}” is not connected.")));
    }
    if !db::confirmed(&ctx.db.pool, agent.id, c.id).await? {
        return Ok(Some(format!(
            "The agent “{name}” has not confirmed yet that it has the pages."
        )));
    }
    let problem = agents::problem_at(&agent, address.id, address.port);
    Ok(problem.map(|p| format!("The agent “{name}”: {p}")))
}

/// How far a campaign is that has started.
pub(crate) async fn progress(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    now: DateTime<Utc>,
) -> Result<Value, ApiError> {
    let n = db::counts(&ctx.db.pool, c.id).await?;
    let running = campaigns::state(c, e, now) == campaigns::State::Running;
    let mut waits = None;
    if running && n.planned > 0 {
        waits = obstacle(ctx, c, e, now).await?;
        if n.next.is_none() {
            waits = Some("The engagement ends before another email can go out.".into());
        }
        if let (None, Some(sender)) = (&waits, c.settings.sender_id) {
            let pace = db::pace(&ctx.db.pool, sender).await?;
            if pace.is_some_and(|(_, failures)| failures > 0) {
                waits = Some("The mail server cannot be reached. It is tried again soon.".into());
            }
        }
    }
    let mailbox = siphon_db::mailboxes::get(&ctx.db.pool, e.company_id).await?;
    let fails = mailbox.as_ref().and_then(|m| m.problem_since);
    let running = engagements::state(e, now) == State::Running;
    // Also after the end: whoever is missing can still be entered.
    let left_out = mailbox.filter(|m| m.left_out_at.is_some_and(|at| Some(at) >= c.started_at));
    Ok(json!({
        "planned": n.planned,
        "on_its_way": n.on_its_way,
        "sent": n.sent,
        "refused": n.refused,
        "unclear": n.unclear,
        "next": n.next,
        "last": n.last,
        "waits": waits,
        "mailbox_fails_since": fails.filter(|_| running),
        "mailbox_left_out": left_out.map_or(0, |m| m.left_out),
    }))
}

/// Everybody whose email did not simply go out.
pub async fn problems(ctx: &AppContext, c: &Campaign) -> Result<Vec<Value>, ApiError> {
    let rows = db::problems(&ctx.db.pool, c.id, PROBLEMS).await?;
    let ctx = ctx.clone();
    aside(move || {
        let shown = |r: ProblemRow| {
            let person = ctx.cipher.dec_json::<Participant>(&r.data).ok();
            let person = person.map(|p| p.person).unwrap_or_default();
            let reason = r.problem.and_then(|p| ctx.cipher.dec_str(&p).ok());
            json!({
                "id": r.id,
                "email": person.email,
                "first_name": person.first_name,
                "last_name": person.last_name,
                "sending": r.sending,
                "at": r.settled_at.or(r.planned_at),
                "tries": r.tries,
                "reason": reason,
            })
        };
        rows.into_iter().map(shown).collect()
    })
    .await
}

/// Sends the email of a participation again that was refused, or of which nobody knows whether it
/// arrived.
pub async fn send_again(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Value, ApiError> {
    let campaign = db::campaign_of(&ctx.db.pool, id).await?;
    let campaign = campaign.ok_or_else(ApiError::not_found)?;
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    access.require(CompanyRole::Operator)?;
    if campaigns::state(&c, &e, Utc::now()) == campaigns::State::Ended {
        return Err(ApiError::conflict("This campaign has ended."));
    }
    if !db::send_again(&ctx.db.pool, id).await? {
        let text = "This email is on its way or has arrived. Nobody gets it twice.";
        return Err(ApiError::conflict(text));
    }
    let details = json!({"participation": id});
    record(
        ctx,
        Event::CampaignSendAgain,
        Some(&access),
        &e,
        &c,
        details,
    )
    .await;
    Ok(json!({"sending": "planned"}))
}

async fn record(
    ctx: &AppContext,
    event: Event,
    access: Option<&CompanyAccess>,
    e: &Engagement,
    c: &Campaign,
    mut details: Value,
) {
    details["engagement"] = json!(e.name);
    details["engagement_id"] = json!(e.id);
    details["company_id"] = json!(e.company_id);
    let actor = access.map(|a| &a.caller.user);
    audit::record(ctx, event, actor, Some(campaigns::subject(c)), details).await;
}

/// Which campaigns wait when something is wrong with sending.
#[derive(Clone, Copy, Debug)]
enum Waits {
    One(Uuid),
    /// Everything that is running and still has emails for this sender.
    AllFrom(Uuid),
}

impl Waits {
    async fn ids(self, ctx: &AppContext) -> Result<Vec<Uuid>, ApiError> {
        let sender = match self {
            Self::One(id) => return Ok(vec![id]),
            Self::AllFrom(sender) => sender,
        };
        let all = db::waiting(&ctx.db.pool, sender).await?;
        let engagements: Vec<Uuid> = all.iter().map(|c| c.engagement_id).collect();
        let engagements = engagements::by_id(ctx, &engagements).await?;
        let now = Utc::now();
        let runs = |c: &&Campaign| {
            let e = engagements.get(&c.engagement_id);
            e.is_some_and(|e| campaigns::state(c, e, now) == campaigns::State::Running)
        };
        Ok(all.iter().filter(runs).map(|c| c.id).collect())
    }
}

/// After the days of an engagement changed: the emails that have not left get new times, at the pace
/// that was chosen. Paused campaigns get them when they go on.
pub(crate) async fn plan_again(ctx: &AppContext, e: &Engagement) -> Result<(), ApiError> {
    const TRIES: usize = 5;
    let pool = &ctx.db.pool;
    for c in siphon_db::campaigns::list(pool, e.id).await? {
        let mut seen = Some(c);
        // Somebody can change the campaign in the same moment.
        for _ in 0..TRIES {
            let goes_on = |c: &Campaign| {
                c.started_at.is_some() && c.ended_at.is_none() && c.paused_at.is_none()
            };
            let Some(c) = seen.filter(goes_on) else {
                break;
            };
            let all = db::counts(pool, c.id).await?.all;
            let now = Utc::now();
            let begins = c.begins.unwrap_or(now);
            let all = usize::try_from(all).unwrap_or(0);
            let Some(schedule) = schedule(&c, e, begins, begins.max(now), all) else {
                break;
            };
            let times = |rest| schedule::plan(rest, &schedule);
            if siphon_db::campaigns::plan_again(pool, &c, times).await? {
                break;
            }
            seen = siphon_db::campaigns::get(pool, c.id).await?;
        }
    }
    Ok(())
}

/// Something is wrong that only people can mend: the campaigns wait, and the operators are told.
async fn pause(ctx: &AppContext, which: Waits, reason: &str) -> Result<(), ApiError> {
    let pool = &ctx.db.pool;
    let ids = which.ids(ctx).await?;
    let paused = siphon_db::campaigns::pause_sending(pool, &ids, &sealed(ctx, reason)?).await?;
    for id in paused {
        let Some(c) = siphon_db::campaigns::get(pool, id).await? else {
            continue;
        };
        let Some(e) = engagements::by_id(ctx, &[c.engagement_id])
            .await?
            .remove(&c.engagement_id)
        else {
            continue;
        };
        record(
            ctx,
            Event::CampaignPaused,
            None,
            &e,
            &c,
            json!({"why": "sender"}),
        )
        .await;
        let operators = companies::with_role(ctx, e.company_id, CompanyRole::Operator).await?;
        let message = Message {
            title: "The emails of a campaign wait".into(),
            text: format!(
                "Sending does not work for “{}”. Open the campaign to see why, and continue it \
                 when that is solved.",
                c.settings.name
            ),
            link_url: Some(format!("/campaigns/{}", c.id)),
        };
        notifications::notify(ctx, &operators, "campaign_waits", None, &message).await?;
    }
    Ok(())
}
