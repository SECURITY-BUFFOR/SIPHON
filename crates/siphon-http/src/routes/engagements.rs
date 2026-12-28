//! Engagements of a company (`/companies/{id}/engagements`, `/engagements/…`).

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Multipart, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use siphon_core::access::{self, CompanyAccess, CompanyRole};
use siphon_core::engagements::{self, Engagement};
use siphon_core::{ApiError, AppContext, visitors};

use super::support::{
    created, file_response, no_content, object, optional_str, parse_id, read_file,
    require_confirmed_identity,
};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::session::Session;

/// The engagement in the path, when the caller has anything to do with its company.
pub(super) async fn reach(
    ctx: &AppContext,
    auth: &AuthUser,
    id: &str,
) -> Result<(Engagement, CompanyAccess), ApiError> {
    engagements::get(ctx, &auth.caller(), parse_id(id)?).await
}

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(engagements::list(&ctx, &access).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let e = engagements::create(&ctx, &access, object(body)?).await?;
    Ok(created(engagements::to_json(&ctx, &e, &access).await?))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    Ok(Json(engagements::to_json(&ctx, &e, &access).await?))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let now = engagements::update(&ctx, &access, &e, object(body)?).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn set_scope(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let now = engagements::set_scope(&ctx, &access, &e, object(body)?).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn set_visitors(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let now = visitors::set(&ctx, &access, &e, object(body)?).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn set_mark(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let now = engagements::set_mark(&ctx, &access, &e, object(body)?).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

#[derive(Deserialize)]
pub struct Tried {
    #[serde(default)]
    address: String,
}

pub async fn check_visitor(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    Query(tried): Query<Tried>,
) -> ApiResult<Json<Value>> {
    let (e, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(visitors::check(&ctx, &e, &tried.address).await?))
}

pub async fn stop(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let reason = engagements::stop_reason(&body);
    let now = engagements::stop(&ctx, &access.caller, e.id, &reason).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn resume(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let reason = engagements::read_reason(object(body)?)?;
    let now = engagements::resume(&ctx, &access.caller, e.id, &reason).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    access.caller.require_admin()?;
    require_confirmed_identity(&ctx, &auth, &session).await?;
    let name = optional_str(&body, "name")?.unwrap_or_default();
    engagements::delete(&ctx, &access, &e, &name).await?;
    Ok(no_content())
}

pub async fn authorizations(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (e, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(engagements::authorizations(&ctx, &e).await?)))
}

pub async fn add_authorization(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    form: Multipart,
) -> ApiResult<Response> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    access.require(CompanyRole::Operator)?;
    let file = read_file(form).await?;
    let made = engagements::add_authorization(&ctx, &access, &e, &file.name, &file.data).await?;
    Ok(created(made))
}

pub async fn remove_authorization(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, authorization)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let id = parse_id(&authorization)?;
    let now = engagements::remove_authorization(&ctx, &access, &e, id).await?;
    Ok(Json(engagements::to_json(&ctx, &now, &access).await?))
}

pub async fn authorization_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, authorization)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (e, _) = reach(&ctx, &auth, &id).await?;
    let (file, data) = engagements::authorization_file(&ctx, &e, parse_id(&authorization)?).await?;
    Ok(file_response(&file, data, false))
}
