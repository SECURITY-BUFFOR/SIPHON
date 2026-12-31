//! The email of a scenario.

use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use siphon_core::{ApiError, AppContext, emails};

use super::scenarios::{query, reach, read_new_file, read_upload};
use super::support::{created, download, file_response, no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(emails::detail(&ctx, &s).await?))
}

pub async fn save(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    Ok(Json(emails::save(&ctx, &place, &s, object(body)?).await?))
}

pub async fn import(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    place.require_change()?;
    let version = query(&request, "version").map(|v| v.parse());
    let version = version
        .transpose()
        .map_err(|_| ApiError::field("version", "This must be a number."))?;
    let upload = read_upload(&ctx, request).await?;
    let email = emails::import(&ctx, &place, &s, version, upload).await?;
    let status = match version {
        Some(_) => StatusCode::OK,
        None => StatusCode::CREATED,
    };
    Ok((status, Json(email)).into_response())
}

pub async fn view(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    Ok(Json(emails::view(&ctx, &place, &s, object(body)?).await?))
}

pub async fn point_links(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    reach(&ctx, &auth, &id).await?;
    Ok(Json(emails::point_links(object(body)?).await?))
}

pub async fn preview(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    Ok(Json(emails::preview(&ctx, &place, &s).await?))
}

/// The pages of an attachment as its editor shows them.
pub async fn view_attachment(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let shown = emails::view_attachment(&ctx, &place, &s, object(body)?).await?;
    Ok(Json(shown))
}

/// The pages of an attachment as a made-up person would see them.
pub async fn preview_attachment(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let shown = emails::preview_attachment(&ctx, &place, &s, object(body)?).await?;
    Ok(Json(shown))
}

/// A file that comes with the email, as a made-up person would get it.
pub async fn sample(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let made = emails::sample_file(&ctx, &place, &s, object(body)?).await?;
    Ok(download(&made.name, made.data))
}

pub async fn files(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(emails::files_json(&ctx, &s).await?)))
}

pub async fn put_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    place.require_change()?;
    let new = read_new_file(&ctx, request).await?;
    Ok(created(emails::put_file(&ctx, &place, &s, new).await?))
}

pub async fn file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (s, _) = reach(&ctx, &auth, &id).await?;
    let (file, data) = emails::file(&ctx, &s, parse_id(&file)?).await?;
    Ok(file_response(&file, data, false))
}

pub async fn delete_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, file)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    emails::delete_file(&ctx, &place, &s, parse_id(&file)?).await?;
    Ok(no_content())
}
