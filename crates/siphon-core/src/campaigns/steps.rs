//! What happens to a campaign: it starts, is paused, goes on and ends.

use std::time::Duration;

use chrono::Utc;
use rand::seq::SliceRandom;
use serde_json::{Value, json};
use siphon_db::campaigns::{self as db, CampaignRow, Start};

use super::readiness::{self, Check};
use super::{Campaign, begins, participants, record};
use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::Event;
use crate::engagements::{self, Engagement, State};
use crate::{ApiError, AppContext, backup, sending, web_addresses};

/// So many reasons are named at once.
const REASONS: usize = 5;

fn not_ready(checks: &[Check]) -> Option<ApiError> {
    let missing = checks.iter().filter(|c| c.stops());
    let missing: Vec<&str> = missing.map(|c| c.text.as_str()).take(REASONS).collect();
    (!missing.is_empty()).then(|| {
        let missing = missing.join(" ");
        ApiError::conflict(format!("This campaign cannot start yet. {missing}"))
    })
}

fn changed_meanwhile() -> ApiError {
    ApiError::conflict("Something changed meanwhile. Look at the campaign again, then repeat it.")
}

/// The campaign after a step, which is written into the audit log.
async fn after(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
    event: Event,
    details: Value,
) -> Result<Campaign, ApiError> {
    let now = db::get(&ctx.db.pool, c.id).await?;
    let now = now.ok_or_else(ApiError::not_found)?;
    record(ctx, event, access, e, &now, details).await;
    Ok(now)
}

/// Starts a draft when everything is there. From then on it is fixed who takes part. The first
/// email leaves later: when its time has come and the agent has the pages.
pub async fn start(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    if c.ended_at.is_some() {
        return Err(ApiError::conflict(
            "This campaign has ended. Make a new one.",
        ));
    }
    if c.started_at.is_some() {
        return Err(ApiError::conflict("This campaign has started already."));
    }
    let pool = &ctx.db.pool;
    let now = Utc::now();
    // Then there is no reason to ask anybody.
    if let Some(problem) = not_ready(&[readiness::engagement(e, now)]) {
        return Err(problem);
    }
    let parts = db::parts(pool, c).await?.ok_or_else(changed_meanwhile)?;
    readiness::ask(ctx, c).await?;
    let (checks, people) = readiness::examine(ctx, c, e, &access.company).await?;
    if let Some(problem) = not_ready(&checks) {
        return Err(problem);
    }
    let left_out = people.outside.len();
    let mut people = people.inside;
    let count = people.len();
    // So that people in one office do not get it one after the other.
    people.shuffle(&mut rand::thread_rng());
    let id = c.settings.web_address_id.ok_or_else(changed_meanwhile)?;
    let address = siphon_db::web_addresses::by_id(pool, id).await?;
    let address = web_addresses::open_row(ctx, address.ok_or_else(changed_meanwhile)?)?;
    let people = participants::sealed(ctx, people).await?;
    let now = Utc::now();
    let begins = begins(&c.settings, e.scope.time_zone, now);
    let schedule = sending::schedule(c, e, begins, begins, count);
    let schedule = schedule.ok_or_else(changed_meanwhile)?;
    let start = Start {
        engagement_updated: e.updated,
        parts,
        at: now,
        begins,
        link_origin: address.origin(),
        people,
        times: sending::plan(count, &schedule),
    };
    let started = match db::start(pool, c, start).await {
        // Somebody deleted one of the people.
        Err(problem) if problem.is_foreign_key_violation() => false,
        started => started?,
    };
    if !started {
        return Err(changed_meanwhile());
    }
    let details = json!({
        "people": count,
        "left_out": left_out,
        "address": address.origin(),
        "begins": begins,
    });
    let now = after(ctx, access, e, c, Event::CampaignStarted, details).await?;
    tokio::spawn(back_up(ctx.clone(), now.clone()));
    Ok(now)
}

/// How long to wait when the database does not take the result of a backup.
const NOTE_AGAIN: Duration = Duration::from_secs(5);

/// Makes the backup that knows who takes part in a campaign. Without it nobody could tell after
/// a loss of the server to whom the links belong.
pub(crate) async fn back_up(ctx: AppContext, c: CampaignRow) {
    let result = match backup::check_key(&ctx, None) {
        Err(_) => "off",
        Ok(_) => match backup::create_in_dir(&ctx, "campaign").await {
            Ok(_) => "made",
            Err(e) => {
                let name = &c.settings.name;
                tracing::error!(
                    "no backup at the start of campaign {}: {}",
                    c.id,
                    e.message()
                );
                let text = format!(
                    "The campaign “{name}” has started without a backup. Its emails go out \
                     anyway. The server's log says why it failed."
                );
                let title = "The backup at the start of a campaign failed";
                let told = backup::tell_administrators(&ctx, "backup_failed", title, text);
                if let Err(e) = told.await {
                    tracing::error!("administrators not told about it: {}", e.message());
                }
                "failed"
            }
        },
    };
    // The emails wait for this note, and the backup is there already.
    while let Err(e) = db::set_backup(&ctx.db.pool, c.id, result).await {
        tracing::error!("campaign {}: the backup cannot be noted: {e}", c.id);
        tokio::time::sleep(NOTE_AGAIN).await;
    }
}

/// Why nothing can happen with a campaign that is over or not started.
fn not_going(e: &Engagement, c: &Campaign) -> Result<(), ApiError> {
    let reason = if c.ended_at.is_some() {
        "This campaign has ended."
    } else if c.started_at.is_none() {
        "This campaign has not started yet."
    } else if engagements::state(e, Utc::now()) == State::Ended {
        "This engagement is over, and its campaigns with it."
    } else {
        return Ok(());
    };
    Err(ApiError::conflict(reason))
}

/// No more emails; the pages stay.
pub async fn pause(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    not_going(e, c)?;
    if !db::pause(&ctx.db.pool, c.id, "operator").await? {
        let now = db::get(&ctx.db.pool, c.id).await?;
        return now.ok_or_else(ApiError::not_found);
    }
    after(ctx, access, e, c, Event::CampaignPaused, json!({})).await
}

/// `continue`: emails go out again.
pub async fn go_on(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    not_going(e, c)?;
    let reason = match engagements::state(e, Utc::now()) {
        State::Stopped => "This engagement is stopped. Resume it first.",
        State::Incomplete(_) => {
            "This engagement is not complete any more. Its page says what is missing."
        }
        _ if c.paused_at.is_none() => "This campaign is not paused.",
        _ => "",
    };
    if !reason.is_empty() {
        return Err(ApiError::conflict(reason));
    }
    let now = Utc::now();
    let counts = siphon_db::sending::counts(&ctx.db.pool, c.id).await?;
    let all = usize::try_from(counts.all).unwrap_or(0);
    let begins = c.begins.unwrap_or(now);
    let schedule = sending::schedule(c, e, begins, begins.max(now), all);
    let schedule = schedule.ok_or_else(changed_meanwhile)?;
    if counts.planned > 0 && !schedule.has_time() {
        let text = "The engagement ends before another email can go out.";
        return Err(ApiError::conflict(text));
    }
    if let Some(sender) = c.settings.sender_id {
        siphon_db::sending::try_again(&ctx.db.pool, sender).await?;
    }
    if !db::go_on(&ctx.db.pool, c, |rest| sending::plan(rest, &schedule)).await? {
        return Err(changed_meanwhile());
    }
    let details = json!({"paused_at": c.paused_at, "why": c.paused_why});
    after(ctx, access, e, c, Event::CampaignContinued, details).await
}

/// No more emails, and no more pages. There is no way back.
pub async fn end(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<Campaign, ApiError> {
    access.require(CompanyRole::Operator)?;
    if c.started_at.is_none() {
        let text = "This campaign has not started yet. Delete it instead.";
        return Err(ApiError::conflict(text));
    }
    if !db::end(&ctx.db.pool, c.id).await? {
        let now = db::get(&ctx.db.pool, c.id).await?;
        return now.ok_or_else(ApiError::not_found);
    }
    after(ctx, access, e, c, Event::CampaignEnded, json!({})).await
}
