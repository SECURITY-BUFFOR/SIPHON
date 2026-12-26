//! Agents (`/agents/…`), and their own way in (`/api/agent/v1/…`).

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use siphon_core::{ApiError, AppContext, access, agents};
use siphon_protocol::message::{Enrolled, Enrollment};
use tower::ServiceExt;
use tower_http::services::ServeFile;

use super::support::{created, no_content, object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser, ClientAddr};

pub async fn list(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!(agents::list(&ctx, &auth.caller()).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let made = agents::create(&ctx, &auth.caller(), object(body)?).await?;
    Ok(created(agents::created_json(&ctx, &made).await?))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let agent = agents::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(agent))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let now = agents::update(&ctx, &auth.caller(), parse_id(&id)?, object(body)?).await?;
    Ok(Json(now))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let body = object(body)?;
    let name = body.get("name").and_then(Value::as_str).unwrap_or_default();
    agents::remove(&ctx, &auth.caller(), parse_id(&id)?, name).await?;
    Ok(no_content())
}

pub async fn new_code(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let setup = agents::new_code(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(setup)))
}

pub async fn update_command(
    State(ctx): State<AppContext>,
    auth: AuthUser,
) -> ApiResult<Json<Value>> {
    let command = agents::update_command(&ctx, &auth.caller()).await?;
    Ok(Json(command))
}

pub async fn of_company(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(agents::for_operators(&ctx, &access).await?)))
}

/// What the command for a new agent downloads, without a sign-in.
pub async fn download(
    State(ctx): State<AppContext>,
    Path(name): Path<String>,
    request: Request,
) -> ApiResult<Response> {
    const SCRIPT: &str = include_str!("../../../siphon-agent/install.sh");
    match name.as_str() {
        "install.sh" => Ok(([(CONTENT_TYPE, "text/x-shellscript")], SCRIPT).into_response()),
        "siphon-agent-x86_64" | "siphon-agent-aarch64" => {
            let program = ctx.settings.agent_dir.join(&name);
            if !tokio::fs::try_exists(&program).await.unwrap_or(false) {
                tracing::warn!("{} is not there, so no agent gets it", program.display());
                return Err(ApiError::not_found().into());
            }
            let Ok(sent) = ServeFile::new(program).oneshot(request).await;
            Ok(sent.map(Body::new))
        }
        _ => Err(ApiError::not_found().into()),
    }
}

/// A new agent shows its code. No session: the code is what lets it in.
pub async fn enroll(
    State(ctx): State<AppContext>,
    ClientAddr(from): ClientAddr,
    ApiJson(request): ApiJson<Enrollment>,
) -> ApiResult<Json<Enrolled>> {
    Ok(Json(agents::enroll(&ctx, &from, request).await?))
}
