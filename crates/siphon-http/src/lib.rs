//! HTTP layer: axum router, middleware (sessions, CSRF, security headers), extractors and routes.

mod agent_socket;
pub mod csrf;
pub mod error;
pub mod extract;
mod frame;
pub mod headers;
pub mod openapi;
pub mod query;
pub mod routes;
pub mod session;
mod tls;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use axum::Router;
use axum::extract::Request;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum_server::Handle;
use chrono::{DateTime, Utc};
use siphon_core::agents::hub::Hub;
use siphon_core::{ApiError, AppContext};
use tokio::task::JoinHandle;
use tower::Layer;
use tower_http::normalize_path::NormalizePathLayer;
use tower_http::trace::TraceLayer;
use tracing::Instrument as _;

use error::HttpError;
use tls::LocalTls;

/// The whole application (without path normalisation; see [`serve`]).
pub fn build_router(ctx: AppContext) -> Router {
    routes::router(ctx.clone())
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            csrf::csrf_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            session::session_middleware,
        ))
        // Has no session: AXIOM says who asks.
        .merge(routes::axiom::router(ctx.clone()))
        .layer(middleware::from_fn_with_state(
            ctx.clone(),
            headers::security_headers_middleware,
        ))
        .layer(middleware::from_fn(query::name_host))
        .layer(middleware::from_fn(finish_changes))
        .layer(TraceLayer::new_for_http())
        .with_state(ctx)
}

/// Goes on with a change when the caller hangs up, so that nothing stays half done.
async fn finish_changes(request: Request, next: Next) -> Response {
    if request.method().is_safe() {
        return next.run(request).await;
    }
    let work = tokio::spawn(next.run(request).in_current_span());
    work.await
        .unwrap_or_else(|e| HttpError::from(ApiError::internal(e)).into_response())
}

/// How long requests may still take when the server is stopped.
const GOODBYE: Duration = Duration::from_secs(5);
/// A new connection must send its first request in this time.
const FIRST_REQUEST: Duration = Duration::from_secs(30);

/// A server that answers requests until it is stopped.
pub struct Running {
    addr: SocketAddr,
    handle: Handle<SocketAddr>,
    server: JoinHandle<std::io::Result<()>>,
    tls: Option<Arc<LocalTls>>,
    renewal: Option<JoinHandle<()>>,
    agents: Arc<Hub>,
}

impl Running {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Replaces the server's own certificate if it is due at `now`.
    pub async fn renew_certificate(&self, now: DateTime<Utc>) -> Result<(), ApiError> {
        match &self.tls {
            Some(tls) => tls.renew(now).await,
            None => Ok(()),
        }
    }

    pub async fn stop(self) {
        if let Some(renewal) = &self.renewal {
            renewal.abort();
        }
        self.handle.graceful_shutdown(Some(GOODBYE));
        // Their connections are not requests any more, so the server does not wait for them.
        let agents = tokio::time::timeout(GOODBYE, self.agents.close());
        let _ = tokio::join!(self.server, agents);
    }
}

/// Listen on `bind` and answer requests in the background.
pub async fn start(ctx: AppContext, bind: SocketAddr) -> anyhow::Result<Running> {
    // Trailing slashes are optional on every route (AXIOM accepts both forms).
    let app = NormalizePathLayer::trim_trailing_slash().layer(build_router(ctx.clone()));
    let app = axum::ServiceExt::<Request>::into_make_service_with_connect_info::<SocketAddr>(app);
    let listener =
        std::net::TcpListener::bind(bind).with_context(|| format!("cannot listen on {bind}"))?;
    let addr = listener.local_addr()?;
    let handle = Handle::new();
    let agents = ctx.agents.clone();
    let tls = if ctx.settings.local_tls {
        let tls = LocalTls::new(ctx).await;
        Some(Arc::new(
            tls.map_err(|e| anyhow::anyhow!("{}", e.message()))?,
        ))
    } else {
        None
    };
    let server = match &tls {
        Some(tls) => tokio::spawn(
            axum_server::from_tcp_rustls(listener, tls.config())?
                .handle(handle.clone())
                .first_request_timeout(FIRST_REQUEST)
                .serve(app),
        ),
        None => tokio::spawn(
            axum_server::from_tcp(listener)?
                .handle(handle.clone())
                .first_request_timeout(FIRST_REQUEST)
                .serve(app),
        ),
    };
    let renewal = tls.clone().map(|tls| tokio::spawn(keep_renewing(tls)));
    Ok(Running {
        addr,
        handle,
        server,
        tls,
        renewal,
        agents,
    })
}

async fn keep_renewing(tls: Arc<LocalTls>) {
    loop {
        tokio::time::sleep(Duration::from_secs(3600)).await;
        if let Err(e) = tls.renew(Utc::now()).await {
            tracing::error!("the certificate could not be renewed: {}", e.message());
        }
    }
}

/// Run the server until SIGINT/SIGTERM.
pub async fn serve(ctx: AppContext, bind: SocketAddr) -> anyhow::Result<()> {
    let scheme = if ctx.settings.local_tls {
        "https"
    } else {
        "http"
    };
    let mut running = start(ctx, bind).await?;
    tracing::info!("listening on {scheme}://{}", running.addr);
    tokio::select! {
        () = shutdown_signal() => running.stop().await,
        ended = &mut running.server => ended??,
    }
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
