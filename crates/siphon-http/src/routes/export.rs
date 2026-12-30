//! Results as files (`/campaigns/{id}/export`, `/companies/{id}/results/export`), and those of
//! several campaigns side by side (`/companies/{id}/results`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use siphon_core::export::{self, Saved};
use siphon_core::results::compare;
use siphon_core::{AppContext, access};

use super::review::second_factor;
use super::support::{object, parse_id};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;
use crate::session::Session;

/// Not a GET, because it writes into the audit log, and no link on another website may start it.
pub async fn campaign(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let saved = export::save(&ctx, &caller, second_factor, id, &object(body)?).await?;
    Ok(answer(saved))
}

pub(super) fn answer(saved: Saved) -> Response {
    let name = urlencoding::encode(&saved.name);
    let headers = [
        (header::CONTENT_TYPE, saved.content_type.to_string()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{name}"),
        ),
        (header::CACHE_CONTROL, "private, no-store".to_string()),
    ];
    (headers, saved.data).into_response()
}

/// `?campaigns=…,…`; without it the last ones.
pub async fn comparison(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    query: QueryParams,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let chosen = query.get("campaigns").filter(|c| !c.is_empty());
    let chosen = chosen.map(|c| c.split(',').map(String::from).collect());
    Ok(Json(compare::compare(&ctx, &access, chosen).await?.json()))
}

pub async fn save_comparison(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let second_factor = second_factor(&ctx, &auth, &session).await;
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let body = object(body)?;
    let saved = export::save_comparison(&ctx, &caller, second_factor, id, &body).await?;
    Ok(answer(saved))
}
