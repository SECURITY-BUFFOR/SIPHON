//! Query-string parsing with repeated keys (`?tag=a&tag=b`), pagination helpers and absolute URL building.

use axum::extract::{FromRequestParts, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use siphon_core::AppContext;
use siphon_core::pagination::PageRequest;

use crate::error::HttpError;

/// All query parameters in order; repeated keys preserved.
#[derive(Clone, Debug, Default)]
pub struct QueryParams(pub Vec<(String, String)>);

impl QueryParams {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    pub fn all(&self, key: &str) -> Vec<String> {
        self.0
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .filter(|v| !v.is_empty())
            .collect()
    }
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(siphon_config::settings::parse_bool)
    }
    pub fn page(&self) -> PageRequest {
        PageRequest::from_params(self.get("cursor"), self.get("page_size"))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for QueryParams {
    type Rejection = HttpError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let q = parts.uri.query().unwrap_or("");
        Ok(QueryParams(
            form_urlencoded::parse(q.as_bytes())
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect(),
        ))
    }
}

/// Under which name, and which port, this request reached the server. A reverse proxy says it in a
/// header of its own if the operator said so.
pub fn host<'a>(ctx: &AppContext, headers: &'a HeaderMap) -> Option<&'a str> {
    let text = |name: HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    let forwarded = HeaderName::from_static("x-forwarded-host");
    let forwarded = ctx.settings.use_x_forwarded_host.then(|| text(forwarded));
    forwarded.flatten().or_else(|| text(header::HOST))
}

/// With HTTP/2 the name stands in the address of the request. This puts it where everything looks
/// for it.
pub async fn name_host(mut request: Request, next: Next) -> Response {
    if !request.headers().contains_key(header::HOST)
        && let Some(host) = request.uri().authority()
        && let Ok(host) = HeaderValue::from_str(host.as_str())
    {
        request.headers_mut().insert(header::HOST, host);
    }
    next.run(request).await
}

/// `scheme://host` of the current request, honouring the reverse-proxy headers the operator enabled.
pub fn base_url(ctx: &AppContext, headers: &HeaderMap) -> String {
    let host = host(ctx, headers).unwrap_or("localhost");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|p| p.split(',').next().unwrap_or("").trim().to_string());
    let scheme = match proto.as_deref() {
        Some("https") => "https",
        Some("http") => "http",
        _ => {
            if ctx.settings.https() {
                "https"
            } else {
                "http"
            }
        }
    };
    format!("{scheme}://{host}")
}
