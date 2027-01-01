//! Accounts: the signed-in user (`/users/self/…`) and user administration
//! (`/users`, `/users/{id}/…`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Uri};
use axum::response::Response;
use serde_json::Value;
use siphon_core::users::{ListQuery, PasswordChange, User, UserPatch, UserService};
use siphon_core::{ApiError, AppContext, companies, login};

use super::support::{
    created, no_content, object, optional_bool, path_user, require_confirmed_identity, required_str,
};
use crate::error::ApiResult;
use crate::extract::{ApiJson, AuthUser};
use crate::query::QueryParams;
use crate::session::{Session, key_hash};

fn patch_from(body: Value) -> Result<UserPatch, ApiError> {
    serde_json::from_value(body).map_err(|e| ApiError::validation(format!("Invalid data: {e}")))
}

/// The signed-in account as the web app keeps it: with its companies and roles.
async fn self_json(ctx: &AppContext, user: &User, admin_enabled: bool) -> Result<Value, ApiError> {
    let mut v = user.json(admin_enabled);
    v["companies"] = companies::of_user(ctx, user.id).await?.into();
    Ok(v)
}

pub async fn get_self(State(ctx): State<AppContext>, auth: AuthUser) -> ApiResult<Json<Value>> {
    Ok(Json(self_json(&ctx, &auth.user, auth.admin_enabled).await?))
}

pub async fn update_self(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let patch = patch_from(body)?;
    if patch.changes_sign_in(&auth.user) {
        require_confirmed_identity(&ctx, &auth, &session).await?;
    }
    let user = UserService::update_self(&ctx, &auth.user, patch).await?;
    Ok(Json(self_json(&ctx, &user, auth.admin_enabled).await?))
}

pub async fn change_password(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    auth.forbid_token()?;
    let password = required_str(&body, "password")?;
    let s = session.0.lock().await;
    login::require_recent_auth(&ctx, &s)?;
    let keep = s.key.as_deref().map(|k| key_hash(&ctx, k));
    drop(s);
    let new = PasswordChange {
        keep_session: keep.as_deref(),
        actor: Some(&auth.user),
        ..PasswordChange::to(&password)
    };
    UserService::set_password(&ctx, &auth.user, new).await?;
    let user = UserService::get(&ctx, auth.user.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(self_json(&ctx, &user, auth.admin_enabled).await?))
}

pub async fn admin_enable(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
) -> ApiResult<Json<Value>> {
    auth.forbid_token()?;
    let mut s = session.0.lock().await;
    login::enable_admin(&ctx, &mut s, &auth.user).await?;
    Ok(Json(self_json(&ctx, &auth.user, true).await?))
}

pub async fn admin_disable(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
) -> ApiResult<Json<Value>> {
    auth.forbid_token()?;
    let mut s = session.0.lock().await;
    login::disable_admin(&ctx, &mut s, &auth.user).await;
    Ok(Json(self_json(&ctx, &auth.user, false).await?))
}

pub async fn list(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    q: QueryParams,
    headers: HeaderMap,
    uri: Uri,
) -> ApiResult<Json<Value>> {
    let query = ListQuery {
        search: q.get("search").map(str::to_string),
        ordering: q.get("ordering").map(str::to_string),
        is_active: q.get_bool("is_active"),
    };
    let page = UserService::list(&ctx, &auth.user, auth.admin_enabled, &query, q.page()).await?;
    let page = page.map(|u| u.json(u.id == auth.user.id && auth.admin_enabled));
    Ok(super::support::paginated(&ctx, &headers, &uri, page))
}

pub async fn create(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let body = object(body)?;
    let user = UserService::admin_create(&ctx, &auth.user, auth.admin_enabled, &body).await?;
    Ok(created(user.json(false)))
}

pub async fn detail(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let target = path_user(&ctx, &auth, &id).await?;
    let admin = target.id == auth.user.id && auth.admin_enabled;
    Ok(Json(target.json(admin)))
}

pub async fn update(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let target = path_user(&ctx, &auth, &id).await?;
    let patch = patch_from(body)?;
    if target.id == auth.user.id && patch.changes_sign_in(&target) {
        require_confirmed_identity(&ctx, &auth, &session).await?;
    }
    let user = if target.id == auth.user.id && !auth.user.can_manage_users(auth.admin_enabled) {
        UserService::update_self(&ctx, &target, patch).await?
    } else {
        UserService::admin_update(&ctx, &auth.user, auth.admin_enabled, &target, patch).await?
    };
    let admin = user.id == auth.user.id && auth.admin_enabled;
    Ok(Json(user.json(admin)))
}

pub async fn delete(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let target = path_user(&ctx, &auth, &id).await?;
    UserService::admin_delete(&ctx, &auth.user, auth.admin_enabled, &target).await?;
    Ok(no_content())
}

pub async fn reset_password(
    State(ctx): State<AppContext>,
    auth: AuthUser,
    session: Session,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let target = path_user(&ctx, &auth, &id).await?;
    let password = required_str(&body, "password")?;
    let is_own = target.id == auth.user.id;
    // Otherwise two people would know it from now on.
    let must_change = optional_bool(&body, "must_change_password")?.unwrap_or(!is_own);
    if is_own {
        // The same rule as for `change-password`.
        require_confirmed_identity(&ctx, &auth, &session).await?;
    }
    let user = UserService::admin_set_password(
        &ctx,
        &auth.user,
        auth.admin_enabled,
        &target,
        &password,
        must_change,
    )
    .await?;
    Ok(Json(user.json(false)))
}
