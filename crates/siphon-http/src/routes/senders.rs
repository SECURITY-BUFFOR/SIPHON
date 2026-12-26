//! Mail servers from which campaigns are sent (`/companies/{id}/senders`, `/senders/…`).

use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::{AppContext, access, senders};

use super::support::{created, no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(senders::list(&ctx, &access).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let made = senders::create(&ctx, &access, object(body)?).await?;
    Ok(created(made))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let sender = senders::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(sender))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let now = senders::update(&ctx, &auth.caller(), parse_id(&id)?, object(body)?).await?;
    Ok(Json(now))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    senders::delete(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(no_content())
}

pub async fn check(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let said = senders::check(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(said))
}
