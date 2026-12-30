//! Small helpers shared by the route handlers: path ids, request bodies, list envelopes.

use axum::Json;
use axum::extract::Multipart;
use axum::extract::multipart::MultipartError;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use siphon_core::files::StoredFile;
use siphon_core::pagination::Page;
use siphon_core::users::{User, UserService};
use siphon_core::{ApiError, AppContext};
use uuid::Uuid;

use crate::extract::AuthUser;
use crate::session::Session;

/// A path id; malformed ids are "not found".
pub fn parse_id(s: &str) -> Result<Uuid, ApiError> {
    Uuid::parse_str(s).map_err(|_| ApiError::not_found())
}

/// The account named by a `{uid}` path segment: `self`, the caller's own id, or another id.
/// Only administrators in admin mode reach other accounts; for everybody else those do not
/// exist.
pub async fn path_user(ctx: &AppContext, auth: &AuthUser, uid: &str) -> Result<User, ApiError> {
    if uid == "self" {
        return Ok(auth.user.clone());
    }
    let id = parse_id(uid)?;
    if id == auth.user.id {
        return Ok(auth.user.clone());
    }
    if !auth.user.can_manage_users(auth.admin_enabled) {
        return Err(ApiError::not_found());
    }
    UserService::get(ctx, id)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// Body as a JSON object (anything else is a validation error).
pub fn object(body: Value) -> Result<serde_json::Map<String, Value>, ApiError> {
    match body {
        Value::Object(m) => Ok(m),
        Value::Null => Ok(Default::default()),
        _ => Err(ApiError::validation("Expected a JSON object.")),
    }
}

/// A required text field.
pub fn required_str(body: &Value, key: &str) -> Result<String, ApiError> {
    match body.get(key) {
        Some(Value::String(s)) => Ok(s.clone()),
        None | Some(Value::Null) => Err(ApiError::field(key, "This field is required.")),
        Some(_) => Err(ApiError::field(key, "Not a valid string.")),
    }
}

/// An optional text field.
pub fn optional_str(body: &Value, key: &str) -> Result<Option<String>, ApiError> {
    match body.get(key) {
        Some(Value::String(s)) => Ok(Some(s.clone())),
        None | Some(Value::Null) => Ok(None),
        Some(_) => Err(ApiError::field(key, "Not a valid string.")),
    }
}

/// An optional boolean field.
pub fn optional_bool(body: &Value, key: &str) -> Result<Option<bool>, ApiError> {
    match body.get(key) {
        Some(Value::Bool(b)) => Ok(Some(*b)),
        None | Some(Value::Null) => Ok(None),
        Some(_) => Err(ApiError::field(key, "Must be a valid boolean.")),
    }
}

pub fn created(v: Value) -> Response {
    (StatusCode::CREATED, Json(v)).into_response()
}

pub fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

/// `{next, previous, results}` with absolute URLs for the neighbouring pages.
pub fn paginated(
    ctx: &AppContext,
    headers: &HeaderMap,
    uri: &Uri,
    page: Page<Value>,
) -> Json<Value> {
    let link = |cursor: Option<String>| -> Value {
        let Some(cursor) = cursor else {
            return Value::Null;
        };
        let mut params: Vec<(String, String)> =
            form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
                .filter(|(k, _)| k != "cursor")
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
        params.push(("cursor".into(), cursor));
        let query = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(params)
            .finish();
        let mut url = crate::query::base_url(ctx, headers);
        url.push_str(uri.path());
        if !url.ends_with('/') {
            url.push('/');
        }
        url.push('?');
        url.push_str(&query);
        json!(url)
    };
    Json(json!({
        "next": link(page.next),
        "previous": link(page.previous),
        "results": page.items,
    }))
}

/// For changes to how the caller signs in: they need the browser session (not an API token) and
/// a recent confirmation of the identity, so a stolen token or an unattended session is not
/// enough to take over the account.
pub async fn require_confirmed_identity(
    ctx: &AppContext,
    auth: &AuthUser,
    session: &Session,
) -> Result<(), ApiError> {
    auth.forbid_token()?;
    let s = session.0.lock().await;
    siphon_core::login::require_recent_auth(ctx, &s)
}

/// A file from an upload form.
pub struct Upload {
    pub name: String,
    pub data: Vec<u8>,
}

/// Reads the part `file` of an upload form.
pub async fn read_file(mut form: Multipart) -> Result<Upload, ApiError> {
    let bad = |e: MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::field("file", "This file is too large.")
        } else {
            ApiError::bad_request(e.body_text())
        }
    };
    while let Some(part) = form.next_field().await.map_err(bad)? {
        if part.name() == Some("file") {
            return Ok(Upload {
                name: part.file_name().unwrap_or_default().to_string(),
                data: part.bytes().await.map_err(bad)?.to_vec(),
            });
        }
    }
    Err(ApiError::field("file", "Choose a file."))
}

/// Reads the named parts of an upload form, in the order they arrive. Other parts are skipped,
/// and a name that is not there is simply absent from the result.
pub async fn read_files(
    mut form: Multipart,
    names: &[&str],
) -> Result<Vec<(String, Upload)>, ApiError> {
    let first = names.first().copied().unwrap_or("file");
    let bad = |e: MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::field(first, "This file is too large.")
        } else {
            ApiError::bad_request(e.body_text())
        }
    };
    let mut found = Vec::new();
    while let Some(part) = form.next_field().await.map_err(bad)? {
        let Some(name) = part.name().map(String::from) else {
            continue;
        };
        if !names.contains(&name.as_str()) {
            continue;
        }
        let file_name = part.file_name().unwrap_or_default().to_string();
        let data = part.bytes().await.map_err(bad)?.to_vec();
        found.push((
            name,
            Upload {
                name: file_name,
                data,
            },
        ));
    }
    Ok(found)
}

/// Should a browser ever open an uploaded file as a page, it runs no scripts and is not part of
/// SIPHON's origin.
const FILE_CSP: &str = "default-src 'none'; frame-ancestors 'none'; sandbox";

/// The content of a stored file. With `show` the browser may display it (images checked at the
/// upload), otherwise it only downloads it, as plain bytes.
pub fn file_response(file: &StoredFile, data: Vec<u8>, show: bool) -> Response {
    if show {
        answer(&file.name, &file.content_type, "inline", data)
    } else {
        download(&file.name, data)
    }
}

/// A file that a browser only downloads.
pub fn download(name: &str, data: Vec<u8>) -> Response {
    answer(name, "application/octet-stream", "attachment", data)
}

fn answer(name: &str, content_type: &str, disposition: &str, data: Vec<u8>) -> Response {
    let name = urlencoding::encode(name);
    (
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("{disposition}; filename*=UTF-8''{name}"),
            ),
            (header::CACHE_CONTROL, "private, max-age=0".to_string()),
            (header::CONTENT_SECURITY_POLICY, FILE_CSP.to_string()),
        ],
        data,
    )
        .into_response()
}
