//! Web addresses of an engagement (`/engagements/{id}/addresses/…`).

use axum::Json;
use axum::extract::{Multipart, Path, State};
use axum::response::Response;
use serde_json::{Value, json};
use siphon_core::{ApiError, AppContext, certificates, test_email, web_addresses};

use super::engagements::reach;
use super::support::{created, no_content, object, parse_id, read_files};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (e, _) = reach(&ctx, &auth, &id).await?;
    Ok(Json(json!(web_addresses::list(&ctx, &e).await?)))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let made = web_addresses::create(&ctx, &access, &e, object(body)?).await?;
    Ok(created(web_addresses::to_json(&ctx, &made).await?))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let old = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    let now = web_addresses::update(&ctx, &access, &e, &old, object(body)?).await?;
    Ok(Json(web_addresses::to_json(&ctx, &now).await?))
}

/// What the operators wrote for everybody without a link: `{status, headers, content}`.
pub async fn neutral(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (e, _) = reach(&ctx, &auth, &id).await?;
    let address = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    Ok(Json(web_addresses::neutral_json(&address)))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
) -> ApiResult<Response> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let address = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    web_addresses::delete(&ctx, &access, &e, &address).await?;
    Ok(no_content())
}

pub async fn test(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let address = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    Ok(Json(web_addresses::test(&ctx, &access, &address).await?))
}

/// `{sender}`: sends the email of the scenario on the test page to the caller.
pub async fn test_email(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let address = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    let sent = test_email::send(&ctx, &access, &e, &address, object(body)?).await?;
    Ok(Json(sent))
}

/// Uploads the operator's own certificate for an address: the chain and its key, as PEM. One file
/// that holds both may be given for either part.
pub async fn put_certificate(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path((id, address)): Path<(String, String)>,
    form: Multipart,
) -> ApiResult<Json<Value>> {
    let (e, access) = reach(&ctx, &auth, &id).await?;
    let address = web_addresses::get(&ctx, &e, parse_id(&address)?).await?;
    let files = read_files(form, &["chain", "key"]).await?;
    let part = |name: &str| {
        let found = files.iter().find(|(field, _)| field == name);
        found.map(|(_, file)| file.data.as_slice())
    };
    let (chain, key) = match (part("chain"), part("key")) {
        (Some(chain), Some(key)) => (chain, key),
        // A file that holds the certificate and its key together.
        (Some(both), None) | (None, Some(both)) => (both, both),
        (None, None) => {
            let said = "Choose the certificate file.";
            return Err(ApiError::field("chain", said).into());
        }
    };
    certificates::set_own(&ctx, &access, &e, &address, chain, key).await?;
    let now = web_addresses::get(&ctx, &e, address.id).await?;
    Ok(Json(web_addresses::to_json(&ctx, &now).await?))
}
