//! Service endpoints: API indexes, health check, public settings, dynamic configuration,
//! audit log and periodic tasks.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use siphon_core::axiom::{design, setup};
use siphon_core::configuration::ConfigurationService;
use siphon_core::{AppContext, audit, local_ca, public_settings, tasks, updates};

use super::support::object;
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser, OptionalAuthUser};
use crate::query::QueryParams;

pub async fn public_index() -> Json<Value> {
    Json(json!({
        "settings": "/api/public/utils/settings/",
        "healthcheck": "/api/public/utils/healthcheck/",
        "openapi": "/api/public/utils/openapi/",
        "swagger-ui": "/api/public/utils/swagger-ui/",
    }))
}

pub async fn api_index() -> Json<Value> {
    Json(json!({
        "users": "/api/v1/users/",
        "companies": "/api/v1/companies/",
        "utils": "/api/v1/utils/",
        "auth": "/api/v1/auth/",
        "configuration": "/api/v1/utils/configuration/",
        "healthcheck": "/api/v1/utils/healthcheck/",
    }))
}

/// Database reachable, migrations applied, cache (Redis) reachable when configured.
pub async fn healthcheck(State(ctx): State<AppContext>) -> Response {
    let database = ctx.db.ping().await;
    let migrations = database && ctx.db.migrations_applied().await.unwrap_or(false);
    let cache = match &ctx.redis {
        Some(_) => ctx.redis_ping().await,
        None => ctx.settings.redis_url.is_none(),
    };
    let status = if database && migrations && cache {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (
        status,
        Json(json!({"database": database, "migrations": migrations, "cache": cache})),
    )
        .into_response()
}

pub async fn settings(
    State(ctx): State<AppContext>,
    OptionalAuthUser(auth): OptionalAuthUser,
) -> ApiResult<Json<Value>> {
    let mut settings = public_settings::build(&ctx, auth.as_ref().map(|a| &a.user));
    // Also while administrator mode is off. Nobody else learns that this server is old.
    if auth.is_some_and(|a| a.user.is_superuser) {
        settings["update"] = json!(updates::available(&ctx).await?);
    }
    Ok(Json(settings))
}

/// The certificate of SIPHON's own authority, for people who want their browser to trust it.
pub async fn local_ca(State(ctx): State<AppContext>) -> ApiResult<Response> {
    let headers = [
        (header::CONTENT_TYPE, "application/x-pem-file"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"local-ca.pem\"",
        ),
    ];
    Ok((headers, local_ca::certificate(&ctx).await?).into_response())
}

pub async fn configuration(
    State(ctx): State<AppContext>,
    auth: AuthUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(Value::Object(ConfigurationService::values(&ctx))))
}

pub async fn configuration_definition(
    State(ctx): State<AppContext>,
    auth: AuthUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(ConfigurationService::definition(&ctx)))
}

pub async fn configuration_update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let values = ConfigurationService::update(&ctx, object(body)?, Some(&auth.user)).await?;
    Ok(Json(Value::Object(values)))
}

/// How far the plugin for AXIOM is set up.
pub async fn axiom(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(setup::state(&ctx).await?))
}

pub async fn axiom_plugin(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Response> {
    auth.require_admin()?;
    let headers = [
        (header::CONTENT_TYPE, "application/zip"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename*=UTF-8''siphon-for-axiom.zip",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ];
    Ok((headers, setup::plugin(&ctx, &auth.user).await?).into_response())
}

pub async fn axiom_design(auth: AuthUser) -> ApiResult<Response> {
    auth.require_admin()?;
    let headers = [
        (header::CONTENT_TYPE, "application/gzip"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename*=UTF-8''security-buffor-social-engineering-report.tar.gz",
        ),
        (header::CACHE_CONTROL, "private, no-store"),
    ];
    Ok((headers, design::archive()?).into_response())
}

pub async fn auditlog(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    q: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let page = audit::list(&ctx, q.get("type").filter(|t| !t.is_empty()), q.page()).await?;
    Ok(super::support::paginated(&ctx, &headers, &uri, page))
}

/// Recalculates the audit log. Entries removed at the very end leave no trace in it, so the
/// answer names the newest entry for comparison with an earlier answer.
pub async fn auditlog_verify(
    State(ctx): State<AppContext>,
    auth: AuthUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let report = siphon_db::audit::verify(&ctx.db.pool).await?;
    Ok(Json(json!({
        "entries": report.entries,
        "ok": report.first_bad.is_none(),
        "first_bad": report.first_bad,
        "head": report.head.map(|h| siphon_crypto::hash::hex(&h)),
    })))
}

pub async fn periodictasks(
    State(ctx): State<AppContext>,
    auth: AuthUser,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(json!(tasks::status_json(&ctx).await?)))
}

pub async fn periodictask_run(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    auth.require_admin()?;
    tasks::run_now(&ctx, &id).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"id": id, "status": "started"})),
    )
        .into_response())
}
