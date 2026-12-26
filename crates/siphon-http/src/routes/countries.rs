//! Country data (`/utils/countries`): what is in use, for everybody; administrators replace it.

use axum::Json;
use axum::extract::{Multipart, State};
use serde_json::Value;
use siphon_core::{AppContext, countries};

use super::support::read_file;
use crate::error::ApiResult;
use crate::extract::AuthUser;

pub async fn show(State(ctx): State<AppContext>, _: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(countries::about(&ctx).await?))
}

pub async fn upload(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    form: Multipart,
) -> ApiResult<Json<Value>> {
    let caller = auth.caller();
    caller.require_admin()?;
    let file = read_file(form).await?;
    countries::upload(&ctx, &caller, &file.name, file.data).await?;
    Ok(Json(countries::about(&ctx).await?))
}

pub async fn reset(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    countries::reset(&ctx, &auth.caller()).await?;
    Ok(Json(countries::about(&ctx).await?))
}
