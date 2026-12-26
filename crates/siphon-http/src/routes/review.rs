//! Which passwords were real (`/campaigns/{id}/review`, `/submissions/{id}/password`).

use axum::Json;
use axum::extract::{Path, State};
use serde_json::{Value, json};
use siphon_core::results::review::{self, SecondFactor};
use siphon_core::{ApiError, AppContext, campaigns, login};

use super::support::{object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::session::Session;

/// An API token stands for no second factor.
pub(super) async fn second_factor(
    ctx: &AppContext,
    auth: &AuthUser,
    session: &Session,
) -> SecondFactor {
    if auth.via_token() {
        return None;
    }
    let s = session.0.lock().await;
    login::recent_second_factor(ctx, &s)
}

pub async fn show(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let v = review::review(&ctx, &access, &c, second_factor).await?;
    Ok(Json(v))
}

pub async fn close(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    review::close(&ctx, &access, &e, &c, object(body)?).await?;
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let v = review::review(&ctx, &access, &c, second_factor).await?;
    Ok(Json(v))
}

pub async fn reopen(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    review::reopen(&ctx, &access, &e, &c, object(body)?).await?;
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let v = review::review(&ctx, &access, &c, second_factor).await?;
    Ok(Json(v))
}

/// `none` stands for passwords of pages that did not say what they ask for.
pub async fn decide(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, service)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let service = match service.as_str() {
        "none" => None,
        id => Some(parse_id(id)?),
    };
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let v = review::decide(&ctx, &caller, id, service, object(body)?).await?;
    Ok(Json(v))
}

pub async fn password(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let position = body.get("position").and_then(Value::as_i64);
    let position = position.and_then(|p| i32::try_from(p).ok());
    let position = position.ok_or_else(|| {
        ApiError::field("position", "Say which of the answers it is, as a number.")
    })?;
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let shown = review::password(&ctx, &caller, second_factor, id, position).await?;
    Ok(Json(json!(shown)))
}
