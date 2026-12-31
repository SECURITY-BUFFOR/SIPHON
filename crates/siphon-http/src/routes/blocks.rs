//! Parts of pages, emails and attachments that somebody keeps, as whoever works on a scenario meets them.

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::{AppContext, blocks, emails, scenarios};

use super::scenarios::{query, reach, reach_page};
use super::support::{created, no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

/// `?for=page`, `?for=email` or `?for=file`.
pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    request: Request,
) -> ApiResult<Json<Value>> {
    let (_, place) = reach(&ctx, &auth, &id).await?;
    let kind = query(&request, "for").unwrap_or_default();
    Ok(Json(json!(blocks::list(&ctx, &place, &kind).await?)))
}

pub async fn rename(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, block)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (_, place) = reach(&ctx, &auth, &id).await?;
    let block = blocks::rename(&ctx, &place, parse_id(&block)?, object(body)?).await?;
    Ok(Json(block))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, block)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (_, place) = reach(&ctx, &auth, &id).await?;
    blocks::delete(&ctx, &place, parse_id(&block)?).await?;
    Ok(no_content())
}

pub async fn keep_of_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (_, place, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    let block = scenarios::keep_block(&ctx, &place, &stage, object(body)?).await?;
    Ok(created(block))
}

pub async fn use_in_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage, block)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (s, place, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    let used = scenarios::use_block(&ctx, &place, &s, &stage, parse_id(&block)?).await?;
    Ok(Json(used))
}

pub async fn keep_of_email(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let block = emails::keep_block(&ctx, &place, &s, object(body)?).await?;
    Ok(created(block))
}

pub async fn use_in_email(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, block)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let used = emails::use_block(&ctx, &place, &s, parse_id(&block)?).await?;
    Ok(Json(used))
}
