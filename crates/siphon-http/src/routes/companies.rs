//! Companies, their members and services (`/companies/…`).

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::access::{self, CompanyAccess};
use siphon_core::{ApiError, AppContext, companies, services};

use super::support::{created, file_response, no_content, object, paginated, parse_id, read_file};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;

/// The company in the path, when the caller has anything to do with it.
async fn reach(ctx: &AppContext, auth: &AuthUser, id: &str) -> Result<CompanyAccess, ApiError> {
    access::company(ctx, &auth.caller(), parse_id(id)?).await
}

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    q: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    let search = q.get("search").unwrap_or_default();
    let page = companies::list(&ctx, &auth.caller(), search, q.page()).await?;
    Ok(paginated(&ctx, &headers, &uri, page))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let made = companies::create(&ctx, &auth.caller(), object(body)?).await?;
    Ok(created(made.json()))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(reach(&ctx, &auth, &id).await?.json()))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    let now = companies::update(&ctx, &access, object(body)?).await?;
    Ok(Json(now.json()))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let access = reach(&ctx, &auth, &id).await?;
    companies::delete(&ctx, &access).await?;
    Ok(no_content())
}

pub async fn logo(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let access = reach(&ctx, &auth, &id).await?;
    let (file, data) = companies::logo(&ctx, &access).await?;
    Ok(file_response(&file, data, true))
}

pub async fn set_logo(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    form: Multipart,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    access.require_manager()?;
    let file = read_file(form).await?;
    let now = companies::set_logo(&ctx, &access, &file.name, &file.data).await?;
    Ok(Json(now.json()))
}

pub async fn members(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(companies::members(&ctx, &access).await?)))
}

/// `?search=`: whom a manager can add.
pub async fn find_others(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    q: QueryParams,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    let search = q.get("search").unwrap_or_default();
    let found = companies::find_others(&ctx, &access, search).await?;
    Ok(Json(json!(found)))
}

pub async fn set_member(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, user)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    let member = companies::set_roles(&ctx, &access, parse_id(&user)?, object(body)?).await?;
    Ok(Json(member))
}

pub async fn services(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(services::list(&ctx, &access).await?)))
}

pub async fn create_service(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let access = reach(&ctx, &auth, &id).await?;
    let made = services::create(&ctx, &access, object(body)?).await?;
    Ok(created(made))
}

pub async fn update_service(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, service)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let access = reach(&ctx, &auth, &id).await?;
    let now = services::update(&ctx, &access, parse_id(&service)?, object(body)?).await?;
    Ok(Json(now))
}

pub async fn delete_service(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, service)): Path<(String, String)>,
) -> ApiResult<Response> {
    let access = reach(&ctx, &auth, &id).await?;
    services::delete(&ctx, &access, parse_id(&service)?).await?;
    Ok(no_content())
}
