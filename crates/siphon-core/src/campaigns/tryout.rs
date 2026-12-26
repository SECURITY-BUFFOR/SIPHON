//! Trying a campaign out before anybody else gets it, and while it runs.

use serde_json::{Value, json};
use siphon_db::campaigns as db;
use siphon_protocol::link;

use super::participants::test_token;
use super::{Campaign, subject};
use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::Event;
use crate::engagements::Engagement;
use crate::test_email::{self, Outgoing};
use crate::web_addresses::{self, WebAddress};
use crate::{ApiError, AppContext, scenarios, senders};

/// So many events of the test link are shown.
const EVENTS: i64 = 20;

/// The test link, and what stands in place of its last part.
async fn links(ctx: &AppContext, c: &Campaign) -> Result<(String, String), ApiError> {
    let row = match c.settings.web_address_id {
        Some(id) => siphon_db::web_addresses::by_id(&ctx.db.pool, id).await?,
        None => None,
    };
    let no_address = || ApiError::bad_request("Choose a web address for this campaign first.");
    let address = web_addresses::open_row(ctx, row.ok_or_else(no_address)?)?;
    let stages = scenarios::stages(ctx, c.scenario_id).await?;
    let no_page = || ApiError::bad_request("This campaign has no page yet.");
    let first = &stages.first().ok_or_else(no_page)?.slug;
    let token = test_token(ctx, c)?;
    let WebAddress {
        https, host, port, ..
    } = &address;
    let to = |slug: &str| link::url(*https, host, *port, &token, slug);
    Ok((to(first), to(link::PICTURE)))
}

/// The link for trying it out, and what happened with it last.
pub async fn test(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    let (link, _) = links(ctx, c).await?;
    let pages = scenarios::stages(ctx, c.scenario_id).await?.into_iter();
    let pages: Vec<_> = pages.map(|s| (s.id, s.slug, s.name)).collect();
    let events = siphon_db::agent_events::latest_tests(&ctx.db.pool, c.id, EVENTS).await?;
    let events = web_addresses::events_json(&events, &pages);
    Ok(json!({"link": link, "events": events}))
}

/// Sends the email of the campaign to the caller, as everybody else will get it. Its link is the
/// test link.
pub async fn test_email(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Operator)?;
    if c.ended_at.is_some() {
        return Err(ApiError::conflict(
            "This campaign is over. Nothing is sent any more.",
        ));
    }
    let no_sender = || ApiError::bad_request("Choose from where it is sent first.");
    let sender = c.settings.sender_id.ok_or_else(no_sender)?;
    let sender = senders::by_id(ctx, sender).await?;
    let (link, picture) = links(ctx, c).await?;
    let copy = scenarios::get(ctx, &access.caller, c.scenario_id).await?.0;
    let what = Outgoing {
        sender,
        scenario: copy,
        link,
        picture: c.settings.picture.then_some(picture),
        event: Event::CampaignTestEmail,
        subject: subject(c),
    };
    let (pool, id) = (ctx.db.pool.clone(), c.id);
    let sent = async move { db::tested(&pool, id).await };
    test_email::deliver(ctx, access, e, what, sent).await
}
