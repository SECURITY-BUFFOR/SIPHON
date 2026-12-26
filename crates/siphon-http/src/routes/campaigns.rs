//! Campaigns of an engagement (`/engagements/{id}/campaigns`, `/campaigns/…`).

use axum::Json;
use axum::extract::{Path, State};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::access::CompanyAccess;
use siphon_core::campaigns::{self, Campaign};
use siphon_core::engagements::{self, Engagement};
use siphon_core::{ApiError, AppContext, sending};

use super::support::{created, file_response, no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

/// The campaign in the path, when the caller has anything to do with its company.
async fn reach(
    ctx: &AppContext,
    auth: &AuthUser,
    id: &str,
) -> Result<(Campaign, Engagement, CompanyAccess), ApiError> {
    campaigns::get(ctx, &auth.caller(), parse_id(id)?).await
}

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (e, access) = engagements::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(campaigns::list(&ctx, &e, &access).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (e, access) = engagements::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let c = campaigns::create(&ctx, &access, &e, object(body)?).await?;
    Ok(created(campaigns::detail(&ctx, &c, &e, &access).await?))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    Ok(Json(campaigns::detail(&ctx, &c, &e, &access).await?))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let now = campaigns::update(&ctx, &access, &e, &c, object(body)?).await?;
    Ok(Json(campaigns::detail(&ctx, &now, &e, &access).await?))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    campaigns::delete(&ctx, &access, &e, &c).await?;
    Ok(no_content())
}

pub async fn check(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    Ok(Json(campaigns::check(&ctx, &c, &e, &access).await?))
}

pub async fn start(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let now = campaigns::start(&ctx, &access, &e, &c).await?;
    Ok(Json(campaigns::detail(&ctx, &now, &e, &access).await?))
}

pub async fn pause(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let now = campaigns::pause(&ctx, &access, &e, &c).await?;
    Ok(Json(campaigns::detail(&ctx, &now, &e, &access).await?))
}

pub async fn go_on(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let now = campaigns::go_on(&ctx, &access, &e, &c).await?;
    Ok(Json(campaigns::detail(&ctx, &now, &e, &access).await?))
}

pub async fn end(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let now = campaigns::end(&ctx, &access, &e, &c).await?;
    Ok(Json(campaigns::detail(&ctx, &now, &e, &access).await?))
}

pub async fn problems(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(sending::problems(&ctx, &c).await?)))
}

pub async fn send_again(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let done = sending::send_again(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(done))
}

pub async fn test(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = reach(&ctx, &auth, &id).await?;
    Ok(Json(campaigns::test(&ctx, &access, &c).await?))
}

pub async fn test_email(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, e, access) = reach(&ctx, &auth, &id).await?;
    let sent = campaigns::test_email(&ctx, &access, &e, &c).await?;
    Ok(Json(sent))
}

fn number(typed: &str) -> Result<i32, ApiError> {
    typed.parse().map_err(|_| ApiError::not_found())
}

pub async fn versions(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(campaigns::versions(&ctx, &c).await?)))
}

pub async fn version(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, version)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (c, _, _) = reach(&ctx, &auth, &id).await?;
    let version = campaigns::version(&ctx, &c, number(&version)?).await?;
    Ok(Json(version))
}

pub async fn version_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, version, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let (c, _, _) = reach(&ctx, &auth, &id).await?;
    let (version, file) = (number(&version)?, parse_id(&file)?);
    let (file, data) = campaigns::version_file(&ctx, &c, version, file).await?;
    Ok(file_response(&file, data, false))
}

pub async fn version_email(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, version)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = reach(&ctx, &auth, &id).await?;
    let shown = campaigns::email_preview(&ctx, &access, &c, number(&version)?).await?;
    Ok(Json(shown))
}

pub async fn version_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, version, stage)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = reach(&ctx, &auth, &id).await?;
    let (version, stage) = (number(&version)?, parse_id(&stage)?);
    let shown = campaigns::page_preview(&ctx, &access, &c, version, stage).await?;
    Ok(Json(shown))
}
