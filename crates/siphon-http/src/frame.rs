//! `/frame`: an empty page in which the web interface shows pages that others wrote. It cannot
//! reach SIPHON, and it loads nothing from anywhere.

use axum::Extension;
use axum::extract::{Path, Query};
use axum::http::{HeaderValue, header};
use axum::response::{Html, IntoResponse, Response};
use serde::Deserialize;
use siphon_core::ApiError;

use crate::error::ApiResult;
use crate::headers::CspNonce;

#[derive(Deserialize)]
pub struct Asked {
    /// `1`: the scripts of the page may run.
    scripts: Option<String>,
}

pub async fn show(nonce: Extension<CspNonce>, Query(asked): Query<Asked>) -> ApiResult<Response> {
    let nonce = &nonce.0.0;
    let (runs, tag) = if asked.scripts.as_deref() == Some("1") {
        // A nonce would keep the scripts of the page from running.
        ("'unsafe-inline' data:".to_string(), "<script>".to_string())
    } else {
        (
            format!("'nonce-{nonce}'"),
            format!("<script nonce=\"{nonce}\">"),
        )
    };
    // The files of a page are in it as `data:` addresses.
    let policy = format!(
        "sandbox allow-scripts allow-forms; default-src 'none'; img-src data:; media-src data:; \
         font-src data:; style-src 'unsafe-inline' data:; form-action 'none'; \
         frame-ancestors 'self'; script-src {runs}"
    );
    let page = include_str!("frame.html")
        .replace("<script NONCE>", &tag)
        .replace("DESIGN", include_str!("design.js"))
        .replace("SCRIPT", include_str!("frame.js"));
    let mut answer = Html(page).into_response();
    let policy = HeaderValue::from_str(&policy).map_err(ApiError::internal)?;
    let headers = answer.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    Ok(answer)
}

/// Files from SIPHON are written in Calibri. Its place takes a free font with letters of the same
/// width where a computer does not have it.
pub async fn font(Path(name): Path<String>) -> ApiResult<Response> {
    let data = name
        .strip_suffix(".ttf")
        .and_then(siphon_core::attachments::font_file)
        .ok_or_else(ApiError::not_found)?;
    let headers = [
        (header::CONTENT_TYPE, "font/ttf"),
        (header::CACHE_CONTROL, "public, max-age=604800"),
    ];
    Ok((headers, data).into_response())
}
