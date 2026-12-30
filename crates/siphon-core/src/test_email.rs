//! The email of a scenario, sent to the person who tries it out and to nobody else.

use std::collections::BTreeMap;
use std::future::Future;

use chrono::Utc;
use serde_json::{Map, Value, json};
use siphon_db::DbResult;
use uuid::Uuid;

use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::{self, Event, Subject};
use crate::emails::{self, Links, Values};
use crate::engagements::{self, Engagement, State};
use crate::input::Input;
use crate::letter::{self, Letter, Prepared};
use crate::scenarios::Scenario;
use crate::senders::{self, SendError, Sender};
use crate::users::User;
use crate::web_addresses::{self, WebAddress};
use crate::{ApiError, AppContext, preview, scenarios, throttle};

/// Also before the first day, because then everything is tried out.
fn allowed(e: &Engagement) -> Result<(), ApiError> {
    let reason = match engagements::state(e, Utc::now()) {
        State::Running | State::Upcoming => return Ok(()),
        State::Stopped => "This engagement is stopped. Nothing is sent.",
        State::Ended => "This engagement is over. Nothing is sent any more.",
        State::Incomplete(_) => {
            "This engagement is not complete yet. Its page says what is missing."
        }
    };
    Err(ApiError::bad_request(reason))
}

/// Fills in what the account says about its owner, and examples for the rest.
fn person(user: &User, address: &str) -> BTreeMap<String, String> {
    let mut person = preview::sample();
    let part = |p: &Option<String>| p.as_deref().unwrap_or_default().trim().to_string();
    let (mut first, last) = (part(&user.first_name), part(&user.last_name));
    if first.is_empty() && last.is_empty() {
        first.clone_from(&user.username);
    }
    let full = format!("{first} {last}").trim().to_string();
    let known = [
        ("first_name", first),
        ("last_name", last),
        ("full_name", full),
        ("email", address.into()),
    ];
    person.extend(known.map(|(name, value)| (name.to_string(), value)));
    person
}

fn own_address(user: &User) -> Result<&str, ApiError> {
    let own = user.email.as_deref().filter(|own| !own.is_empty());
    own.ok_or_else(|| {
        let text = "Your account has no email address. Enter one in your profile first.";
        ApiError::bad_request(text)
    })
}

/// `{sender}`: sends the email of the scenario that is on the test page of an address to the
/// caller. Its link is the test link.
pub async fn send(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    address: &WebAddress,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    const NO_SENDER: &str = "Choose a sender of this company.";
    access.require(CompanyRole::Operator)?;
    let mut input = Input::new(body);
    let sender: Option<Uuid> = input.json("sender", NO_SENDER);
    input.finish()?;
    let no_sender = || ApiError::field("sender", NO_SENDER);
    let sender = sender.ok_or_else(no_sender)?;
    let sender = senders::of_company(ctx, &access.company, sender).await?;
    let sender = sender.ok_or_else(no_sender)?;
    allowed(e)?;
    own_address(&access.caller.user)?;
    let scenario = match address.test_scenario {
        Some(id) => scenarios::get(ctx, &access.caller, id).await?.0,
        None => {
            let text = "Choose a scenario for the test page of this address first.";
            return Err(ApiError::bad_request(text));
        }
    };
    let what = Outgoing {
        sender,
        scenario,
        links: Links::of(web_addresses::test_link(ctx, address).await?),
        picture: false,
        event: Event::AddressTestEmail,
        subject: address.subject(),
    };
    deliver(ctx, access, e, what, async { Ok(()) }).await
}

/// An email for the person who tries it out.
pub(crate) struct Outgoing {
    pub sender: Sender,
    pub scenario: Scenario,
    /// Where the test link leads, and what belongs to it.
    pub links: Links,
    /// Whether it has the invisible picture.
    pub picture: bool,
    /// For the audit log.
    pub event: Event,
    pub subject: Subject,
}

/// Sends it to the caller. `sent` runs when the mail server has it.
pub(crate) async fn deliver(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    what: Outgoing,
    sent: impl Future<Output = DbResult<()>> + Send + 'static,
) -> Result<Value, ApiError> {
    allowed(e)?;
    let (sender, scenario) = (&what.sender, &what.scenario);
    let user = &access.caller.user;
    let own = own_address(user)?;
    let Some(email) = emails::of(ctx, scenario).await? else {
        let text = format!("The scenario “{}” has no email yet.", scenario.about.name);
        return Err(ApiError::bad_request(text));
    };
    if let Some(problems) = emails::missing(&email) {
        return Err(ApiError::bad_request(problems));
    }
    // Everybody can change the address of their account, so this must not become a way to write
    // to many people.
    throttle::attempt(ctx, &throttle::TEST_EMAIL, &user.id.to_string()).await?;

    let mut person = person(user, own);
    let letter = Letter {
        from: sender.mailbox()?,
        to: letter::mailbox(&user.name(), own)?,
        mark: e.mark.as_ref(),
        headers: sender.headers(),
        picture: what.picture,
        zone: e.scope.time_zone,
    };
    let (from, to) = (letter.from.email.clone(), letter.to.email.clone());
    let own = own.to_string();
    let prepared = Prepared::of(ctx, email, &access.company).await?;
    emails::name_columns(prepared.names(), &mut person);
    let values = Values {
        person,
        links: &what.links,
    };
    let message = prepared.compose(&values, letter)?.formatted();

    let refused = |e: SendError| ApiError::bad_request(e.to_string());
    let mut connection = senders::connect(ctx, sender).await.map_err(refused)?;
    // Somebody may have stopped it meanwhile.
    let (now, _) = engagements::get(ctx, &access.caller, e.id).await?;
    allowed(&now)?;
    let details = json!({
        "to": own,
        "scenario": scenario.about.name,
        "sender": sender.name(),
        "engagement": e.name,
        "engagement_id": e.id,
        "company": access.company.name(),
    });
    let (ctx, user) = (ctx.clone(), user.clone());
    let (event, subject) = (what.event, what.subject);
    // Goes on when the caller hangs up, so that every email is in the log.
    let sending = tokio::spawn(async move {
        let result = connection.send(&from, &to, &message).await;
        if matches!(result, Ok(()) | Err(SendError::Unclear(_))) {
            audit::record(&ctx, event, Some(&user), Some(subject), details).await;
        }
        if result.is_ok()
            && let Err(e) = sent.await
        {
            tracing::error!("a test email was sent, but that cannot be noted: {e}");
        }
        connection.close().await;
        result
    });
    match sending.await.map_err(ApiError::internal)? {
        Ok(()) => Ok(json!({"to": own})),
        Err(SendError::Unclear(reason)) => Err(ApiError::bad_request(format!(
            "{reason} Look into your mailbox before you send it again."
        ))),
        Err(other) => Err(refused(other)),
    }
}
