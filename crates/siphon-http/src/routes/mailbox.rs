//! The mailbox in which a company collects suspicious emails (`/companies/{id}/mailbox`).

use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use serde_json::Value;
use siphon_core::reports::mailbox;
use siphon_core::{AppContext, access};

use super::support::{no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(mailbox::get(&ctx, &access).await?))
}

pub async fn put(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(mailbox::put(&ctx, &access, object(body)?).await?))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    mailbox::delete(&ctx, &access).await?;
    Ok(no_content())
}

pub async fn check(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let said = mailbox::check(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(said))
}
