//! Becoming an agent of a server, with the code from the setup command.

use std::path::Path;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use http::{Request, StatusCode, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::{Enrolled, Enrollment};
use tokio::time::{sleep, timeout};

use crate::server::{self, Cause};
use crate::store::{self, Identity, Store};

const ANSWER: Duration = Duration::from_secs(30);
/// How often the server is asked when no answer comes, and how long to wait in between.
const TRIES: usize = 3;
const PAUSE: Duration = Duration::from_secs(1);
const ANSWER_MAX: usize = 64 * 1024;

/// The address of a server in the form it is kept: as browsers write it, without a slash at the end.
pub fn server_url(text: &str) -> Result<String> {
    let url = server::read_url(text.trim())?;
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// Makes this folder belong to a new agent of the server.
pub async fn enroll(
    folder: &Path,
    server: &str,
    code: &str,
    pin: Option<&str>,
    again: bool,
) -> Result<Identity> {
    let server = server_url(server)?;
    let store = Store::open(folder)?;
    let old = store.identity()?;
    if let Some(old) = &old
        && !again
    {
        bail!(
            "This machine is an agent of {} already. Remove that one first: sudo siphon-agent \
             uninstall\nOr make it a new agent that keeps the results that wait here: run the \
             command from SIPHON once more with --again at its end",
            old.server
        );
    }
    let _lock = store::lock(folder)?;
    let key = SigningKey::generate();
    let request = Enrollment {
        code: code.trim().to_string(),
        public_key: key.public(),
        version: crate::VERSION.into(),
    };
    let enrolled = ask(&server, pin, &request).await?;
    let held = store.held()?;
    if let Some(old) = old
        && old.server_key != enrolled.server_key
        && held > 0
    {
        bail!(
            "This machine holds {held} results that {} does not have yet. Let it deliver them \
             first. Nothing was changed here; remove the new agent in SIPHON",
            old.server
        );
    }
    let new = Identity {
        agent: enrolled.agent,
        server,
        server_key: enrolled.server_key,
        key,
        pin: pin.map(String::from),
    };
    store.set_identity(&new)?;
    Ok(new)
}

/// Accepts another key from the server than at the setup, after its certificate was replaced. The
/// agent stays who it is, and the server still has to prove that it is the same.
pub fn trust(folder: &Path, server: &str, pin: Option<&str>) -> Result<()> {
    let server = server_url(server)?;
    if let Some(pin) = pin
        && !is_pin(pin)
    {
        bail!("{pin} is not a key. Copy the whole command from SIPHON");
    }
    let store = Store::open(folder)?;
    let identity = store.expect_identity()?;
    // Older versions kept it as it was typed.
    if server_url(&identity.server)? != server {
        bail!(
            "This machine is an agent of {}, not of {server}",
            identity.server
        );
    }
    store.set_pin(pin)
}

fn is_pin(text: &str) -> bool {
    let hash = text.strip_prefix("sha256//");
    hash.and_then(|h| STANDARD.decode(h).ok())
        .is_some_and(|h| h.len() == 32)
}

/// The server may have the request although its answer got lost. Whoever used a code can ask
/// again with it.
async fn ask(server: &str, pin: Option<&str>, request: &Enrollment) -> Result<Enrolled> {
    for _ in 1..TRIES {
        match send(server, pin, request).await {
            Err(e) if e.is::<NoAnswer>() => sleep(PAUSE).await,
            done => return done,
        }
    }
    send(server, pin, request).await
}

#[derive(Debug, thiserror::Error)]
#[error("SIPHON does not answer: {0:#}")]
struct NoAnswer(anyhow::Error);

async fn send(server: &str, pin: Option<&str>, request: &Enrollment) -> Result<Enrolled> {
    let url = server::read_url(server)?;
    let connection = server::connect(&url, pin).await?;
    let (mut sender, connection) = http1::handshake(TokioIo::new(connection)).await?;
    let connection = tokio::spawn(connection);
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let path = format!("{}/api/agent/v1/enroll", url.path().trim_end_matches('/'));
    let request = Request::post(path)
        .header(header::HOST, host)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(serde_json::to_vec(request)?)))?;
    let exchange = async {
        let answer = sender.send_request(request).await?;
        let status = answer.status();
        let body = Limited::new(answer.into_body(), ANSWER_MAX).collect();
        let body = body.await.map_err(|e| anyhow!(e))?.to_bytes();
        Ok::<_, anyhow::Error>((status, body))
    };
    let answer = timeout(ANSWER, exchange).await;
    connection.abort();
    let answer = answer.unwrap_or_else(|e| Err(e.into()));
    let (status, body) = answer.map_err(NoAnswer)?;
    if status == StatusCode::OK {
        return serde_json::from_slice(&body).map_err(|_| Cause::NotSiphon(status.as_u16()).into());
    }
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    match body["detail"].as_str() {
        Some(detail) => Err(anyhow!("{detail}")),
        None => Err(Cause::NotSiphon(status.as_u16()).into()),
    }
}
