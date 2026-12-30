//! The library (`/library`). What is in it is reached like any scenario, at `/scenarios/…`.

use axum::Json;
use axum::extract::{Multipart, State};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::scenarios::Place;
use siphon_core::{AppContext, library, scenarios};

use super::scenarios::read_scenario;
use super::support::{created, object};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

pub async fn list(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    let access = library::access(&ctx, &auth.caller()).await?;
    Ok(Json(json!(library::list(&ctx, &access).await?)))
}

pub async fn tags(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    let place = Place::Library(library::access(&ctx, &auth.caller()).await?);
    Ok(Json(json!(scenarios::tags(&ctx, &place).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let place = Place::Library(library::access(&ctx, &auth.caller()).await?);
    let s = scenarios::create(&ctx, &place, object(body)?).await?;
    Ok(created(scenarios::to_json(&ctx, &s, &place).await?))
}

pub async fn import(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    form: Multipart,
) -> ApiResult<Response> {
    let access = library::access(&ctx, &auth.caller()).await?;
    read_scenario(&ctx, &Place::Library(access), form).await
}
