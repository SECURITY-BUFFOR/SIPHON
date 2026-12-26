//! Backups (`/api/v1/utils/backup`, `/api/v1/utils/backuplogs`): state, making and downloading
//! an encrypted backup, the backup log. Administrators in admin mode only.

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use siphon_core::users::{User, UserService};
use siphon_core::{ApiError, AppContext, backup};

use super::support::{paginated, required_str};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;

pub async fn status(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    Ok(Json(backup::status(&ctx).await?))
}

/// `{key}` → the encrypted backup as a download. The key must equal `BACKUP_KEY`.
pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    auth.require_admin()?;
    let key = required_str(&body, "key")?;
    backup::check_key(&ctx, Some(&key))?;
    // The open file stays readable after its folder is gone, so nothing is left behind whether or
    // not the download completes.
    let folder = tempfile::tempdir().map_err(ApiError::internal)?;
    let path = folder.path().join("backup");
    backup::create(&ctx, &path, Some(auth.user.id)).await?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(ApiError::internal)?;
    let name = backup::file_name("download");
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        Body::from_stream(tokio_util::io::ReaderStream::new(file)),
    )
        .into_response())
}

/// The backup log, newest first: `{id, created, type, user}`.
pub async fn logs(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    q: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    auth.require_admin()?;
    let page = q.page();
    let rows = siphon_db::backups::list(&ctx.db.pool, page.offset, page.limit).await?;
    let page = page.finish(rows);
    let ids: Vec<uuid::Uuid> = page.items.iter().filter_map(|r| r.user_id).collect();
    let users = UserService::get_many(&ctx, &ids).await?;
    let page = page.map(|r| {
        json!({
            "id": r.id,
            "created": r.created,
            "type": r.kind,
            "user": users.iter().find(|u| Some(u.id) == r.user_id).map(User::short_json),
        })
    });
    Ok(paginated(&ctx, &headers, &uri, page))
}
