//! Scenarios of a company and their pages (`/companies/{id}/scenarios`, `/scenarios/…`).

use axum::Json;
use axum::extract::{FromRequest, Multipart, Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};
use siphon_core::access;
use siphon_core::page_files::{InPlaceOf, NewFile};
use siphon_core::scenarios::{self, Place, Replaced, Scenario, Stage, Upload};
use siphon_core::{ApiError, AppContext, copies, mentions, preview, transfer};
use uuid::Uuid;

use super::support::{
    created, file_response, no_content, object, optional_str, parse_id, read_file, required_str,
};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

/// The scenario in the path, when the caller may see it.
pub async fn reach(
    ctx: &AppContext,
    auth: &AuthUser,
    id: &str,
) -> Result<(Scenario, Place), ApiError> {
    scenarios::get(ctx, &auth.caller(), parse_id(id)?).await
}

pub async fn reach_page(
    ctx: &AppContext,
    auth: &AuthUser,
    id: &str,
    stage: &str,
) -> Result<(Scenario, Place, Stage), ApiError> {
    let (s, place) = reach(ctx, auth, id).await?;
    let stage = scenarios::stage(ctx, &s, parse_id(stage)?).await?;
    Ok((s, place, stage))
}

/// A value in the query of a request.
pub fn query(request: &Request, name: &str) -> Option<String> {
    let query = request.uri().query().unwrap_or_default();
    let mut pairs = form_urlencoded::parse(query.as_bytes());
    pairs.find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

fn query_id(request: &Request, name: &str) -> Result<Option<Uuid>, ApiError> {
    let id = query(request, name).map(|id| Uuid::parse_str(&id));
    id.transpose()
        .map_err(|_| ApiError::field(name, "This is not an id."))
}

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(scenarios::list(&ctx, &access).await?)))
}

pub async fn tags(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let place = Place::Company(access);
    Ok(Json(json!(scenarios::tags(&ctx, &place).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let place = Place::Company(access);
    let s = scenarios::create(&ctx, &place, object(body)?).await?;
    Ok(created(scenarios::to_json(&ctx, &s, &place).await?))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    Ok(Json(scenarios::to_json(&ctx, &s, &place).await?))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let now = scenarios::update(&ctx, &place, &s, object(body)?).await?;
    Ok(Json(scenarios::to_json(&ctx, &now, &place).await?))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    scenarios::delete(&ctx, &place, &s).await?;
    Ok(no_content())
}

pub async fn show_mentions(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    Ok(Json(mentions::list(&ctx, &s, place.company()).await?))
}

/// `?seen=…&replace_name=true`: a ZIP.
pub async fn export(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let mut wishes = Map::new();
    if let Some(seen) = query(&request, "seen") {
        wishes.insert("seen".into(), json!(seen));
    }
    let replace_name = query(&request, "replace_name").is_some_and(|v| v == "true");
    wishes.insert("replace_name".into(), json!(replace_name));
    let saved = transfer::export(&ctx, &s, &place, wishes).await?;
    let name = format!("attachment; filename=\"{}\"", saved.name);
    let headers = [
        (header::CONTENT_TYPE, "application/zip".to_string()),
        (header::CONTENT_DISPOSITION, name),
        (header::CACHE_CONTROL, "private, no-store".to_string()),
    ];
    Ok((headers, saved.data).into_response())
}

/// A new scenario from a ZIP that somebody has saved.
pub async fn import_scenario(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    form: Multipart,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    read_scenario(&ctx, &Place::Company(access), form).await
}

pub async fn read_scenario(
    ctx: &AppContext,
    place: &Place,
    form: Multipart,
) -> ApiResult<Response> {
    // Before anything large is read.
    place.require_change()?;
    let file = read_file(form).await?;
    let made = transfer::import(ctx, place, file.data).await?;
    Ok(created(scenarios::to_json(ctx, &made, place).await?))
}

pub async fn copy(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let (made, place) = copies::copy(&ctx, &s, &place, object(body)?).await?;
    Ok(created(scenarios::to_json(&ctx, &made, &place).await?))
}

pub async fn reorder(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    scenarios::reorder(&ctx, &place, &s, object(body)?).await?;
    Ok(Json(scenarios::to_json(&ctx, &s, &place).await?))
}

pub async fn preview(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let step = preview::step(&ctx, &place, &s, object(body)?).await?;
    Ok(Json(step))
}

pub async fn create_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let stage = scenarios::create_stage(&ctx, &place, &s, object(body)?).await?;
    Ok(created(scenarios::stage_json(&ctx, stage).await?))
}

/// A file in a form, or `{name, html}`.
pub async fn read_upload(ctx: &AppContext, request: Request) -> Result<Upload, ApiError> {
    let page = query(&request, "page");
    let kind = request.headers().get(header::CONTENT_TYPE);
    let is_form = kind.is_some_and(|k| k.as_bytes().starts_with(b"multipart/"));
    if is_form {
        let form = Multipart::from_request(request, ctx).await;
        let file = read_file(form.map_err(|e| ApiError::bad_request(e.body_text()))?).await?;
        return Ok(Upload {
            file_name: file.name,
            data: file.data,
            page,
            name: None,
        });
    }
    let body = ApiJson::<Value>::from_request(request, ctx).await;
    let ApiJson(body) = body.map_err(|e| e.0)?;
    let name = optional_str(&body, "name")?;
    Ok(Upload {
        file_name: "page.html".into(),
        data: required_str(&body, "html")?.into_bytes(),
        page,
        name,
    })
}

pub async fn import(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    place.require_change()?;
    let replaces = match query_id(&request, "stage")? {
        Some(stage) => {
            let version = query(&request, "version").and_then(|v| v.parse().ok());
            let version = version
                .ok_or_else(|| ApiError::field("version", "Say which version you have seen."))?;
            Some(Replaced { stage, version })
        }
        None => None,
    };
    let upload = read_upload(&ctx, request).await?;
    let stage = scenarios::import(&ctx, &place, &s, replaces, upload).await?;
    let status = match replaces {
        Some(_) => StatusCode::OK,
        None => StatusCode::CREATED,
    };
    let shown = scenarios::stage_json(&ctx, stage).await?;
    Ok((status, Json(shown)).into_response())
}

pub async fn page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (_, _, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    Ok(Json(scenarios::stage_json(&ctx, stage).await?))
}

pub async fn update_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    let stage = parse_id(&stage)?;
    let now = scenarios::update_stage(&ctx, &place, &s, stage, object(body)?).await?;
    Ok(Json(scenarios::stage_json(&ctx, now).await?))
}

pub async fn delete_page(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (s, place) = reach(&ctx, &auth, &id).await?;
    scenarios::delete_stage(&ctx, &place, &s, parse_id(&stage)?).await?;
    Ok(no_content())
}

pub async fn view(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (s, place, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    let shown = scenarios::view(&ctx, &place, &s, &stage, object(body)?).await?;
    Ok(Json(shown))
}

pub async fn files(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (_, _, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    Ok(Json(json!(scenarios::files_json(&ctx, &stage).await?)))
}

pub async fn put_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage)): Path<(String, String)>,
    request: Request,
) -> ApiResult<Response> {
    let (s, place, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    place.require_change()?;
    let new = read_new_file(&ctx, request).await?;
    let made = scenarios::put_file(&ctx, &place, &s, &stage, new).await?;
    Ok(created(made))
}

/// A file for the address in `path`, in place of `replaces`. With `new=true` it takes the place of
/// none.
pub async fn read_new_file(ctx: &AppContext, request: Request) -> Result<NewFile, ApiError> {
    let address = query(&request, "path").unwrap_or_default();
    let new = query(&request, "new").is_some_and(|new| new == "true");
    let replaces = match query_id(&request, "replaces")? {
        Some(id) => InPlaceOf::This(id),
        None if new => InPlaceOf::Nothing,
        None => InPlaceOf::Any,
    };
    let form = Multipart::from_request(request, ctx).await;
    let file = read_file(form.map_err(|e| ApiError::bad_request(e.body_text()))?).await?;
    Ok(NewFile {
        address,
        replaces,
        data: file.data,
    })
}

pub async fn file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let (_, _, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    let (file, data) = scenarios::file(&ctx, &stage, parse_id(&file)?).await?;
    Ok(file_response(&file, data, false))
}

pub async fn delete_file(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, stage, file)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let (s, place, stage) = reach_page(&ctx, &auth, &id, &stage).await?;
    scenarios::delete_file(&ctx, &place, &s, &stage, parse_id(&file)?).await?;
    Ok(no_content())
}
