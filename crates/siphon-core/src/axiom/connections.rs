//! Which account somebody in AXIOM has here. They say so themselves, with a code that SIPHON shows
//! only to whoever is signed in: names and email addresses prove nothing, because whoever manages
//! users in AXIOM can change them.

use chrono::{TimeDelta, Utc};
use serde_json::{Value, json};
use siphon_db::axiom as db;
use uuid::Uuid;

use super::signature::AxiomUser;
use crate::access::Caller;
use crate::audit::{self, Event, Subject};
use crate::users::{User, UserService};
use crate::{ApiError, AppContext, throttle};

/// So many minutes a code can be used.
const MINUTES: i32 = 10;
/// Without letters and digits that look alike.
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyz234567";
const LENGTH: usize = 12;

/// Only this is stored of a code.
fn sealed(ctx: &AppContext, code: &str) -> String {
    let key = ctx.settings.secret_key.as_bytes();
    let key = siphon_crypto::hash::hmac_sha3_256(key, b"siphon/axiom-code/v1");
    siphon_crypto::hash::hmac_sha3_256_hex(&key, code.as_bytes())
}

/// A new code for an account, as `abcd-efgh-ijkl`. The one from before is worth nothing any more.
pub async fn code(ctx: &AppContext, user: &User) -> Result<Value, ApiError> {
    super::secret(ctx).ok_or_else(ApiError::not_found)?;
    let code = siphon_crypto::hash::random_string(LENGTH, LETTERS);
    db::set_code(&ctx.db.pool, user.id, &sealed(ctx, &code), MINUTES).await?;
    let shown = [&code[..4], &code[4..8], &code[8..]].join("-");
    Ok(json!({"code": shown, "minutes": MINUTES}))
}

/// Connects somebody in AXIOM with the account that `{code}` belongs to.
pub async fn connect(ctx: &AppContext, who: &AxiomUser, body: Value) -> Result<(), ApiError> {
    let subject = who.id.to_string();
    throttle::attempt(ctx, &throttle::AXIOM_CODE, &subject).await?;
    let typed = body["code"].as_str().unwrap_or_default();
    let typed = typed.chars().filter(|c| c.is_ascii_alphanumeric());
    let typed = typed.collect::<String>().to_ascii_lowercase();
    let done = db::connect(&ctx.db.pool, who.id, &who.username, &sealed(ctx, &typed)).await?;
    let done = done.ok_or_else(|| {
        let text =
            "This code is wrong or too old. Get a new one in SIPHON, under Profile, Security.";
        ApiError::field("code", text)
    })?;
    throttle::clear(ctx, &throttle::AXIOM_CODE, &subject).await;
    let user = UserService::get(ctx, done.user_id).await?;
    if let Some(before) = done.before.filter(|id| *id != done.user_id) {
        let before = UserService::get(ctx, before).await?;
        note(ctx, false, before.as_ref(), &who.username).await;
    }
    note(ctx, true, user.as_ref(), &who.username).await;
    Ok(())
}

async fn note(ctx: &AppContext, on: bool, user: Option<&User>, axiom_user: &str) {
    let event = match on {
        true => Event::AxiomConnected,
        false => Event::AxiomDisconnected,
    };
    let details = json!({"axiom_user": axiom_user});
    audit::record(ctx, event, user, user.map(Subject::user), details).await;
}

/// Who that is here. Never in admin mode: AXIOM cannot ask for it, and whoever runs AXIOM could.
pub async fn caller(ctx: &AppContext, who: &AxiomUser) -> Result<Option<Caller>, ApiError> {
    let Some(row) = db::find(&ctx.db.pool, who.id).await? else {
        return Ok(None);
    };
    let user = UserService::get(ctx, row.user_id).await?;
    let Some(user) = user.filter(|u| u.is_active) else {
        return Ok(None);
    };
    if row.username != who.username || row.last_used < Utc::now() - TimeDelta::minutes(1) {
        db::used(&ctx.db.pool, who.id, &who.username).await?;
    }
    Ok(Some(Caller::new(user, false)))
}

/// What the tab in AXIOM says about itself.
pub async fn me(ctx: &AppContext, who: &AxiomUser) -> Result<Value, ApiError> {
    let address = ctx.settings.public_url();
    Ok(match caller(ctx, who).await? {
        Some(Caller { user, .. }) => json!({
            "connected": true, "username": user.username, "name": user.name(), "address": address,
        }),
        None => json!({"connected": false, "address": address}),
    })
}

/// Ends the connection of somebody in AXIOM, if there is one.
pub async fn leave(ctx: &AppContext, who: &AxiomUser) -> Result<(), ApiError> {
    ended(ctx, db::disconnect(&ctx.db.pool, who.id, None).await?).await?;
    Ok(())
}

/// Ends one of an account.
pub async fn end(ctx: &AppContext, user: &User, axiom_user: Uuid) -> Result<(), ApiError> {
    let gone = db::disconnect(&ctx.db.pool, axiom_user, Some(user.id)).await?;
    match ended(ctx, gone).await? {
        true => Ok(()),
        false => Err(ApiError::not_found()),
    }
}

async fn ended(ctx: &AppContext, gone: Option<db::ConnectionRow>) -> Result<bool, ApiError> {
    let Some(row) = gone else {
        return Ok(false);
    };
    let user = UserService::get(ctx, row.user_id).await?;
    note(ctx, false, user.as_ref(), &row.username).await;
    Ok(true)
}

/// `{available, connections}` of an account, for the page Security.
pub async fn list(ctx: &AppContext, user: &User) -> Result<Value, ApiError> {
    let rows = db::of_user(&ctx.db.pool, user.id).await?;
    let rows = rows.iter().map(|r| {
        json!({
            "id": r.axiom_user, "username": r.username, "since": r.since, "last_used": r.last_used,
        })
    });
    Ok(json!({
        "available": super::secret(ctx).is_some(),
        "connections": rows.collect::<Vec<_>>(),
    }))
}
