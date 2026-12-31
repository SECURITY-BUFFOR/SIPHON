//! Setting up an agent: a command with a code that works once, and the keys both sides keep.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, TimeDelta, Utc};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use siphon_db::agents as db;
use siphon_db::instance::Kept;
use siphon_protocol::identity::SigningKey;
use siphon_protocol::message::{Enrolled, Enrollment};

use super::subject;
use crate::audit::{self, Event};
use crate::{ApiError, AppContext, local_ca, throttle};

const CODE_MINUTES: i64 = 15;
/// Twenty of 32 signs: 100 random bits.
const CODE_SIGNS: usize = 20;
const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz234567";
/// How long the server looks for its own address.
const LOOK: Duration = Duration::from_secs(5);

/// What an administrator runs on the agent's machine.
#[derive(Clone, Debug, Serialize)]
pub struct Setup {
    pub command: String,
    pub expires: DateTime<Utc>,
    pub certificate: Certificate,
}

/// Will the agent's machine accept the server's certificate?
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Certificate {
    /// It comes from a public authority.
    Trusted,
    /// Not by itself, so the command names the server's key.
    Pinned,
    /// The server could not look at it.
    Unknown,
}

pub(super) struct Code {
    hash: [u8; 32],
    expires: DateTime<Utc>,
}

impl Code {
    pub fn row(&self) -> db::Code<'_> {
        db::Code {
            hash: &self.hash,
            expires: self.expires,
        }
    }
}

/// Dashes, spaces and capital letters do not matter.
fn hash(code: &str) -> [u8; 32] {
    let signs = code.chars().filter(|c| c.is_ascii_alphanumeric());
    let plain: String = signs.map(|c| c.to_ascii_lowercase()).collect();
    Sha256::digest(plain.as_bytes()).into()
}

/// The command that installs the agent's program, and sets the agent up if there is a code.
pub(super) async fn install(
    ctx: &AppContext,
    code: Option<&str>,
) -> Result<(String, Certificate), ApiError> {
    let url = ctx.settings.public_url().ok_or_else(|| {
        ApiError::bad_request(
            "Agents need to know where SIPHON is. Set PUBLIC_URL in app.env, for example \
             PUBLIC_URL=https://siphon.example.com, and restart SIPHON.",
        )
    })?;
    let (certificate, pin) = shown_at(ctx, &url).await?;
    let code = code.map(|code| format!(" {code}")).unwrap_or_default();
    let command = match pin {
        Some(pin) => format!(
            "curl -fsSLk --pinnedpubkey '{pin}' {url}/agent/install.sh | \
             sudo sh -s -- {url}{code} --pin '{pin}'"
        ),
        None => format!("curl -fsSL {url}/agent/install.sh | sudo sh -s -- {url}{code}"),
    };
    Ok((command, certificate))
}

/// A new code and the command around it.
pub(super) async fn prepare(ctx: &AppContext) -> Result<(Code, Setup), ApiError> {
    let signs = siphon_crypto::hash::random_string(CODE_SIGNS, ALPHABET);
    let groups: Vec<&str> = (0..CODE_SIGNS / 5).map(|i| &signs[i * 5..][..5]).collect();
    let code = groups.join("-");
    let (command, certificate) = install(ctx, Some(&code)).await?;
    let expires = Utc::now() + TimeDelta::minutes(CODE_MINUTES);
    let stored = Code {
        hash: hash(&code),
        expires,
    };
    let setup = Setup {
        command,
        expires,
        certificate,
    };
    Ok((stored, setup))
}

/// The key that signs everything agents get.
pub async fn server_key(ctx: &AppContext) -> Result<SigningKey, ApiError> {
    let key = crate::kept_secret(ctx, Kept::SigningKey, || {
        Ok(SigningKey::generate().to_bytes().to_vec())
    })
    .await?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| ApiError::internal("the server's signing key is damaged"))?;
    Ok(SigningKey::from_bytes(&key))
}

/// Accepts a new agent. `from` is the address it calls from.
pub async fn enroll(
    ctx: &AppContext,
    from: &str,
    request: Enrollment,
) -> Result<Enrolled, ApiError> {
    let client = throttle::client(from);
    throttle::attempt(ctx, &throttle::ENROLL, &client).await?;
    let version: String = request.version.chars().take(40).collect();
    let key = request.public_key.as_bytes();
    let (agent, first) = db::enroll(&ctx.db.pool, &hash(&request.code), key, &version, from)
        .await?
        .ok_or_else(|| {
            ApiError::bad_request("This code is not valid any more. Get a new one in SIPHON.")
        })?;
    throttle::clear(ctx, &throttle::ENROLL, &client).await;
    if first {
        let details = json!({"address": from, "version": version});
        let who = Some(subject(&agent));
        audit::record(ctx, Event::AgentEnrolled, None, who, details).await;
    }
    Ok(Enrolled {
        agent: agent.id,
        server_key: server_key(ctx).await?.public(),
    })
}

/// How others see the certificate of SIPHON at its own address, and the fingerprint of the key that
/// they have to be told when no public authority vouches for it.
pub(crate) async fn shown_at(
    ctx: &AppContext,
    url: &str,
) -> Result<(Certificate, Option<String>), ApiError> {
    if ctx.settings.local_tls {
        let pin = local_ca::server_identity(ctx).await?.pin;
        return Ok((Certificate::Pinned, Some(pin)));
    }
    Ok(look(url).await)
}

/// Connects to SIPHON's own address and looks at the certificate there. Nothing is sent.
async fn look(url: &str) -> (Certificate, Option<String>) {
    if url.starts_with("http://") {
        return (Certificate::Trusted, None);
    }
    match tokio::time::timeout(LOOK, seen_at(url)).await {
        Ok(Ok(Seen { trusted: true, .. })) => (Certificate::Trusted, None),
        Ok(Ok(Seen { pin, .. })) => (Certificate::Pinned, Some(pin)),
        Ok(Err(e)) => {
            tracing::warn!("cannot look at the certificate of {url}: {e}");
            (Certificate::Unknown, None)
        }
        Err(_) => {
            tracing::warn!("cannot look at the certificate of {url}: no answer");
            (Certificate::Unknown, None)
        }
    }
}

async fn seen_at(url: &str) -> anyhow::Result<Seen> {
    let url = reqwest::Url::parse(url)?;
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or(443);
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let public =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build()?;
    let watcher = Arc::new(Watcher {
        public,
        seen: Mutex::new(None),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(watcher.clone())
        .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect((host, port)).await?;
    let name = ServerName::try_from(host.to_string())?;
    tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await?;
    let seen = watcher.seen.lock().unwrap_or_else(PoisonError::into_inner);
    seen.clone()
        .ok_or_else(|| anyhow::anyhow!("no certificate was shown"))
}

#[derive(Clone, Debug)]
struct Seen {
    pin: String,
    trusted: bool,
}

/// Accepts every certificate, but notes what a careful client would say.
#[derive(Debug)]
struct Watcher {
    public: Arc<WebPkiServerVerifier>,
    seen: Mutex<Option<Seen>>,
}

impl ServerCertVerifier for Watcher {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let checked = self
            .public
            .verify_server_cert(certificate, intermediates, name, ocsp, now);
        let (_, parsed) = x509_parser::parse_x509_certificate(certificate)
            .map_err(|_| rustls::CertificateError::BadEncoding)?;
        let digest = Sha256::digest(parsed.public_key().raw);
        let seen = Seen {
            pin: format!("sha256//{}", STANDARD.encode(digest)),
            trusted: checked.is_ok(),
        };
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(seen);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.public
            .verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.public
            .verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.public.supported_verify_schemes()
    }
}
