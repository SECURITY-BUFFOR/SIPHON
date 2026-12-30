//! Lists of people who get emails (`/companies/{id}/lists`, `/lists/…`).

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::access::{self, CompanyAccess, CompanyRole};
use siphon_core::people::table::Part;
use siphon_core::people::{self, Import, List};
use siphon_core::{ApiError, AppContext};

use super::support::{created, no_content, object, paginated, parse_id, read_file};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;

/// The list in the path, when the caller has anything to do with its company.
async fn reach(
    ctx: &AppContext,
    auth: &AuthUser,
    id: &str,
) -> Result<(List, CompanyAccess), ApiError> {
    people::get(ctx, &auth.caller(), parse_id(id)?).await
}

pub async fn lists(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(json!(people::lists(&ctx, &access).await?)))
}

pub async fn groups(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    Ok(Json(people::groups(&ctx, &access).await?))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let access = access::company(&ctx, &auth.caller(), parse_id(&id)?).await?;
    let list = people::create(&ctx, &access, object(body)?).await?;
    Ok(created(people::list_json(&list, &access)))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    Ok(Json(people::list_json(&list, &access)))
}

pub async fn rename(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    let now = people::rename(&ctx, &access, &list, object(body)?).await?;
    Ok(Json(people::list_json(&now, &access)))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    people::delete(&ctx, &access, &list).await?;
    Ok(no_content())
}

pub async fn people(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    query: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    let (list, _) = reach(&ctx, &auth, &id).await?;
    let search = query.get("search").unwrap_or_default();
    let page = people::on_list(&ctx, &list, search, query.page()).await?;
    Ok(paginated(&ctx, &headers, &uri, page))
}

pub async fn add(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    Ok(created(
        people::add(&ctx, &access, &list, object(body)?).await?,
    ))
}

pub async fn change(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, person)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    let now = people::change(&ctx, &access, &list, parse_id(&person)?, object(body)?).await?;
    Ok(Json(now))
}

pub async fn take_off(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, person)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    people::take_off(&ctx, &access, &list, parse_id(&person)?).await?;
    Ok(no_content())
}

/// `{"separator": ";"}`, or a comma. Not a GET, as with every file that goes into the audit log.
pub async fn export(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    let separator = match object(body)?.get("separator").map(Value::as_str) {
        None | Some(Some(",")) => b',',
        Some(Some(";")) => b';',
        Some(_) => {
            let why = "Use a comma or a semicolon.";
            return Err(ApiError::field("separator", why).into());
        }
    };
    let saved = people::export(&ctx, &access, &list, separator).await?;
    Ok(super::export::answer(saved))
}

/// `?columns=email,first_name,…&check=true&absent=remove`
fn how(query: &QueryParams) -> Result<Import, ApiError> {
    let part = |name: &str| serde_json::from_value::<Part>(json!(name)).ok();
    let columns = query
        .get("columns")
        .map(|c| c.split(',').map(part).collect());
    let columns = match columns {
        Some(None) => {
            let message = "One of the columns has a kind that does not exist.";
            return Err(ApiError::field("columns", message));
        }
        Some(columns) => columns,
        None => None,
    };
    Ok(Import {
        columns,
        check: query.get_bool("check").unwrap_or(false),
        remove_absent: query.get("absent") == Some("remove"),
    })
}

pub async fn import(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    query: QueryParams,
    form: Multipart,
) -> ApiResult<Json<Value>> {
    let (list, access) = reach(&ctx, &auth, &id).await?;
    access.require(CompanyRole::Operator)?;
    let how = how(&query)?;
    let file = read_file(form).await?;
    Ok(Json(
        people::import(&ctx, &access, &list, how, file.data).await?,
    ))
}
