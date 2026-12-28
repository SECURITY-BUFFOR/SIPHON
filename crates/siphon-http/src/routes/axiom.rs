//! What AXIOM asks for its users. These requests have no session and no API token: AXIOM signs each
//! of them, and says who asks. Without the key of an AXIOM there is nothing at these addresses.

use axum::body::{Body, to_bytes};
use axum::extract::{FromRequestParts, Path, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use chrono::{TimeDelta, Utc};
use serde_json::Value;
use siphon_core::access::Caller;
use siphon_core::axiom::language::Language;
use siphon_core::axiom::signature::{self, AxiomUser, Refused, Signed};
use siphon_core::axiom::{self, connections, findings, projects, setup};
use siphon_core::{ApiError, AppContext};

use super::spa;
use super::support::{no_content, object, parse_id};
use crate::error::{ApiResult, HttpError};
use crate::extract::ApiJson;
use crate::query::QueryParams;

/// The address of the plugin on this server.
const HERE: &str = "/api/axiom";
const BODY_MAX: usize = 64 * 1024;

pub fn router(ctx: AppContext) -> Router<AppContext> {
    // Unknown addresses are routes, too, so that only AXIOM learns which ones there are.
    Router::new()
        .route("/api/axiom", any(nothing))
        .route("/api/axiom/{*path}", any(nothing))
        .route("/api/axiom/me", get(me))
        .route("/api/axiom/connection", post(connect).delete(leave))
        .route("/api/axiom/engagements", get(engagements))
        .route("/api/axiom/engagements/{id}/findings", get(offer))
        .route("/api/axiom/projects/{id}/findings", get(made).post(note))
        .method_not_allowed_fallback(spa::method_not_allowed)
        .layer(middleware::from_fn_with_state(ctx, only_axiom))
}

async fn nothing() -> HttpError {
    HttpError(ApiError::not_found())
}

async fn only_axiom(State(ctx): State<AppContext>, request: Request, next: Next) -> Response {
    let Some(secret) = axiom::secret(&ctx) else {
        return nothing().await.into_response();
    };
    let (mut parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, BODY_MAX).await else {
        let text = "A request can have up to 64 KB.";
        return HttpError(ApiError::new(413, text, "too_large")).into_response();
    };
    let header = |name| header(&parts.headers, name);
    let path = parts.uri.path().strip_prefix(HERE).and_then(plain);
    let signed = Signed {
        plugin: header("x-axiom-plugin").unwrap_or_default(),
        timestamp: header("x-axiom-timestamp").unwrap_or_default(),
        request_id: header("x-axiom-request-id").unwrap_or_default(),
        method: parts.method.as_str(),
        path: path.as_deref().unwrap_or_default(),
        query: parts.uri.query().unwrap_or_default(),
        body: &body,
        user: header("x-axiom-user").unwrap_or_default(),
        signature: header("x-axiom-signature-v2"),
        old_signature: header("x-axiom-signature"),
    };
    let checked = match path.is_some() && signed.plugin == axiom::PLUGIN.to_string() {
        true => signature::check(&secret, Utc::now(), &signed),
        false => Err(Refused::Wrong),
    };
    match checked {
        Ok(user) => {
            setup::called(&ctx).await;
            parts.extensions.insert(user);
            next.run(Request::from_parts(parts, Body::from(body))).await
        }
        Err(why) => {
            tracing::warn!(?why, "a request for the AXIOM plugin is refused");
            // Anybody can send something here. Only what AXIOM could have sent is worth a note.
            if signed.plugin == axiom::PLUGIN.to_string() && why != Refused::Unsigned {
                setup::refused(&ctx, &problem(why)).await;
            }
            HttpError(refusal(why)).into_response()
        }
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

/// A path without percent encoding, as AXIOM signs it. Not one that means another place than it
/// says: AXIOM never sends such a path.
fn plain(path: &str) -> Option<String> {
    let parts = path.split('/').map(|part| {
        let part = urlencoding::decode(part).ok()?;
        let strange = |c: char| c.is_control() || c == '/' || c == '\\';
        (part != "." && part != ".." && !part.contains(strange)).then(|| part.into_owned())
    });
    let parts: Option<Vec<_>> = parts.collect();
    Some(parts?.join("/"))
}

/// For whoever sets AXIOM up here.
fn problem(why: Refused) -> String {
    match why {
        Refused::Clock(ahead) => clocks(ahead),
        Refused::OldAxiom => "This AXIOM is too old: it signs only a part of each request. \
            Update AXIOM."
            .into(),
        Refused::Unsigned | Refused::Wrong => "The key is not the one of this AXIOM. Download \
            the plugin again and unpack it there over the old one. If that does not help, update \
            AXIOM, or something between the two servers changes the requests."
            .into(),
    }
}

/// For whoever asked in AXIOM.
fn refusal(why: Refused) -> ApiError {
    match why {
        Refused::Clock(ahead) => {
            let text = format!("{} Then try again.", clocks(ahead));
            ApiError::new(401, text, "axiom-clock")
        }
        Refused::OldAxiom => {
            let text = "This AXIOM is too old for SIPHON. Update AXIOM and try again.";
            ApiError::new(401, text, "axiom-old")
        }
        Refused::Unsigned | Refused::Wrong => {
            let text = "SIPHON does not know this AXIOM. An administrator of SIPHON finds out more under Administration, AXIOM.";
            ApiError::new(401, text, "axiom-refused")
        }
    }
}

fn clocks(ahead: TimeDelta) -> String {
    let side = if ahead < TimeDelta::zero() {
        "behind"
    } else {
        "ahead of"
    };
    format!(
        "The clock of AXIOM is {} {side} the one of SIPHON. Set the clock of the server that is wrong.",
        length(ahead.abs())
    )
}

/// "9 minutes", "2 hours", "3 days".
fn length(time: TimeDelta) -> String {
    let minutes = (time.num_seconds() + 30) / 60;
    let (n, one) = match minutes {
        ..=89 => (minutes, "minute"),
        90..=2879 => ((minutes + 30) / 60, "hour"),
        _ => ((minutes + 720) / 1440, "day"),
    };
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

async fn me(
    State(ctx): State<AppContext>,
    Extension(who): Extension<AxiomUser>,
) -> ApiResult<Json<Value>> {
    Ok(Json(connections::me(&ctx, &who).await?))
}

async fn connect(
    State(ctx): State<AppContext>,
    Extension(who): Extension<AxiomUser>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    connections::connect(&ctx, &who, body).await?;
    let now = connections::me(&ctx, &who).await?;
    Ok((StatusCode::OK, Json(now)).into_response())
}

async fn leave(
    State(ctx): State<AppContext>,
    Extension(who): Extension<AxiomUser>,
) -> ApiResult<Response> {
    connections::leave(&ctx, &who).await?;
    Ok(no_content())
}

/// Whoever asks, with their account here.
struct Connected(Caller);

impl FromRequestParts<AppContext> for Connected {
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &AppContext,
    ) -> Result<Self, Self::Rejection> {
        let who = parts.extensions.get::<AxiomUser>();
        let who = who.ok_or_else(ApiError::not_authenticated)?;
        let caller = connections::caller(ctx, who).await?.ok_or_else(|| {
            let text = "Connect your SIPHON account first.";
            ApiError::permission_denied_code(text, "axiom-not-connected")
        })?;
        Ok(Self(caller))
    }
}

async fn engagements(
    State(ctx): State<AppContext>,
    Connected(caller): Connected,
) -> ApiResult<Json<Value>> {
    Ok(Json(findings::engagements(&ctx, &caller).await?))
}

/// `?campaigns=…,…`; without it the last ones of the engagement. `&language=pl-PL` is that of the
/// project.
async fn offer(
    State(ctx): State<AppContext>,
    Connected(caller): Connected,
    Path(id): Path<String>,
    query: QueryParams,
) -> ApiResult<Json<findings::Offer>> {
    let chosen = query.get("campaigns").filter(|c| !c.is_empty());
    let chosen = chosen.map(|c| c.split(',').map(parse_id).collect::<Result<_, _>>());
    let chosen = chosen.transpose()?;
    let language = Language::of(query.get("language").map_or("", |tag| tag));
    let offer = findings::of(&ctx, &caller, parse_id(&id)?, chosen, language).await?;
    Ok(Json(offer))
}

async fn made(
    State(ctx): State<AppContext>,
    Connected(caller): Connected,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    let made = projects::findings(&ctx, &caller, parse_id(&project)?).await?;
    Ok(Json(made))
}

async fn note(
    State(ctx): State<AppContext>,
    Connected(caller): Connected,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Response> {
    let project = parse_id(&project)?;
    projects::note(&ctx, &caller, project, object(body)?).await?;
    Ok((StatusCode::CREATED, Json(serde_json::json!({}))).into_response())
}
