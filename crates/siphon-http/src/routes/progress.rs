//! How far people went in a campaign (`/campaigns/{id}/results`, `/campaigns/{id}/pace`,
//! `/campaigns/{id}/choices`, `/campaigns/{id}/people`, `/participations/{id}`), and who reported
//! the email (`/participations/{id}/reported`, `/campaigns/{id}/reports`).

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, Uri};
use serde_json::Value;
use siphon_core::access::CompanyRole;
use siphon_core::reports::files::File;
use siphon_core::results::progress::{self, Filter};
use siphon_core::results::{choices, pace};
use siphon_core::{AppContext, campaigns, reports};

use super::support::{object, paginated, parse_id, read_files};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;

pub async fn results(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(progress::results(&ctx, &access, &c).await?))
}

pub async fn pace(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, engagement, _) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(pace::pace(&ctx, &c, &engagement).await?))
}

pub async fn choices(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (c, _, access) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(choices::choices(&ctx, &access.company, &c).await?))
}

pub async fn people(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    query: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    let (c, _, _) = campaigns::get(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let text = |name| query.get(name).map(String::from);
    let filter = Filter {
        search: text("search").unwrap_or_default(),
        step: text("step").unwrap_or_default(),
        department: text("department"),
    };
    let page = progress::people(&ctx, &c, filter, query.page()).await?;
    Ok(paginated(&ctx, &headers, &uri, page))
}

pub async fn person(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    Ok(Json(progress::person(&ctx, &caller, id).await?))
}

pub async fn report(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let v = reports::by_hand(&ctx, &caller, id, Some(object(body)?)).await?;
    Ok(Json(v))
}

pub async fn take_back(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    Ok(Json(reports::by_hand(&ctx, &caller, id, None).await?))
}

/// Says what is in files with reports, and enters nothing.
pub async fn look_for_reports(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    form: Multipart,
) -> ApiResult<Json<Value>> {
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    // Nobody sends large files for nothing.
    let (_, _, access) = campaigns::get(&ctx, &caller, id).await?;
    access.require(CompanyRole::Operator)?;
    let files = read_files(form, &["file"]).await?.into_iter();
    let files = files.map(|(_, f)| File {
        name: f.name,
        data: f.data,
    });
    let v = reports::look(&ctx, &caller, id, files.collect()).await?;
    Ok(Json(v))
}

pub async fn enter_reports(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (caller, id) = (auth.caller(), parse_id(&id)?);
    let v = reports::enter_found(&ctx, &caller, id, object(body)?.get("reports")).await?;
    Ok(Json(v))
}
