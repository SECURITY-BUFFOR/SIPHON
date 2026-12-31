//! The way to the server: name, port, HTTPS, and what is wrong when it does not work.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use sha2::{Digest, Sha256};
use siphon_protocol::message::Refusal;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

use crate::blocking;

/// For each step: finding the address, connecting, HTTPS.
const STEP: Duration = Duration::from_secs(10);

/// Why there is no connection, as people read it.
#[derive(Clone, Debug, thiserror::Error)]
pub enum Cause {
    #[error(
        "The name {0} is not known here. Check the address and the DNS settings of this machine."
    )]
    UnknownName(String),
    #[error("{0} refuses the connection. Is SIPHON running there?")]
    RefusesConnection(String),
    #[error("{0} does not answer. Does a firewall block the way?")]
    NoAnswer(String),
    #[error(
        "This machine does not trust the certificate of {0}. If SIPHON has a certificate of its \
         own, use the command that SIPHON shows for a new agent."
    )]
    Untrusted(String),
    #[error("The certificate of {0} is for another name.")]
    OtherName(String),
    #[error("The certificate of {0} is not valid today. Check the clock of this machine.")]
    WrongTime(String),
    #[error(
        "{0} uses another key than the one this agent accepts. If its certificate was replaced, \
         run the command for an update, which SIPHON shows at the agent."
    )]
    OtherKey(String),
    #[error(
        "The reverse proxy in front of SIPHON does not pass on WebSockets. \
         See https://siphon.securitybuffor.com/docs/setup/https/."
    )]
    NoWebSockets,
    #[error(
        "The reverse proxy in front of SIPHON refuses the agent (HTTP {0}). It has to let \
         /api/agent/ through without a sign-in of its own."
    )]
    RefusesAgents(u16),
    #[error("SIPHON refuses the connection: {0}")]
    Says(String),
    #[error("The server answers with an error (HTTP {0}). Its log says more.")]
    Failing(u16),
    #[error("The reverse proxy answers, but SIPHON behind it does not (HTTP {0}).")]
    NothingBehind(u16),
    #[error("There is no SIPHON server at this address (HTTP {0}).")]
    NotSiphon(u16),
    #[error("This is not the SIPHON server that the agent belongs to.")]
    OtherServer,
    #[error("{0}.")]
    Refused(Refusal),
    #[error("SIPHON ended the connection.")]
    Ended,
    #[error(
        "The connection was cut after {0} seconds. If this happens again and again, the reverse \
         proxy in front of SIPHON closes quiet connections. \
         See https://siphon.securitybuffor.com/docs/setup/https/."
    )]
    Cut(u64),
    #[error("{0}")]
    Other(String),
}

impl From<anyhow::Error> for Cause {
    fn from(e: anyhow::Error) -> Self {
        Self::Other(format!("{e:#}"))
    }
}

pub trait Connection: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Connection for T {}

pub type Stream = Box<dyn Connection>;

/// Reads the address of a server. Over plain HTTP the enrolment code could be stolen on the way,
/// so that is only for the same machine.
pub fn read_url(text: &str) -> anyhow::Result<url::Url> {
    let url = url::Url::parse(text).ok();
    url.filter(|u| match u.scheme() {
        "https" => u.host_str().is_some(),
        "http" => matches!(u.host_str(), Some("localhost" | "127.0.0.1")),
        _ => false,
    })
    .ok_or_else(|| anyhow::anyhow!("The address of SIPHON must begin with https://, not: {text}"))
}

/// Opens a connection to the server.
pub async fn connect(url: &url::Url, pin: Option<&str>) -> Result<Stream, Cause> {
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url.port_or_known_default().unwrap_or(443);
    let shown = format!("{host}:{port}");

    let found = timeout(STEP, lookup_host((host, port))).await;
    let Ok(Ok(addresses)) = found else {
        return Err(Cause::UnknownName(host.into()));
    };
    let mut problem = Cause::UnknownName(host.into());
    let mut connected = None;
    for address in addresses {
        match timeout(STEP, TcpStream::connect(address)).await {
            Ok(Ok(tcp)) => {
                connected = Some(tcp);
                break;
            }
            Ok(Err(e)) => problem = tcp_cause(&shown, &e),
            Err(_) => problem = Cause::NoAnswer(shown.clone()),
        }
    }
    let Some(tcp) = connected else {
        return Err(problem);
    };
    let _ = tcp.set_nodelay(true);
    if url.scheme() == "http" {
        return Ok(Box::new(tcp));
    }
    let name = ServerName::try_from(host.to_string());
    let name = name.map_err(|_| Cause::UnknownName(host.into()))?;
    let pin = pin.map(String::from);
    // It reads the authorities of this machine from its disk.
    let config = blocking(move || Ok(config(pin))).await??;
    let config = Arc::new(config);
    let tls = tokio_rustls::TlsConnector::from(config).connect(name, tcp);
    match timeout(STEP, tls).await {
        Ok(Ok(tls)) => Ok(Box::new(tls)),
        Ok(Err(e)) => Err(tls_cause(&shown, &e)),
        Err(_) => Err(Cause::NoAnswer(shown)),
    }
}

fn tcp_cause(server: &str, e: &io::Error) -> Cause {
    match e.kind() {
        io::ErrorKind::ConnectionRefused => Cause::RefusesConnection(server.into()),
        io::ErrorKind::TimedOut => Cause::NoAnswer(server.into()),
        _ => Cause::Other(format!("{server} cannot be reached: {e}.")),
    }
}

fn tls_cause(server: &str, e: &io::Error) -> Cause {
    let inner = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
    let Some(rustls::Error::InvalidCertificate(problem)) = inner else {
        return Cause::Other(format!("{server} does not speak HTTPS correctly: {e}."));
    };
    let server = server.to_string();
    match problem {
        CertificateError::ApplicationVerificationFailure => Cause::OtherKey(server),
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            Cause::OtherName(server)
        }
        CertificateError::Expired
        | CertificateError::ExpiredContext { .. }
        | CertificateError::NotValidYet
        | CertificateError::NotValidYetContext { .. } => Cause::WrongTime(server),
        _ => Cause::Untrusted(server),
    }
}

/// With a pin only that key counts. Otherwise the machine's own authorities and the public ones
/// that this program knows.
fn config(pin: Option<String>) -> Result<ClientConfig, Cause> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| Cause::Other(e.to_string()))?;
    if let Some(pin) = pin {
        let check = Arc::new(Pinned { pin, provider });
        return Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(check)
            .with_no_client_auth());
    }
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    Ok(builder.with_root_certificates(roots).with_no_client_auth())
}

/// Accepts exactly one key, whatever its certificate says.
#[derive(Debug)]
struct Pinned {
    /// `sha256//` and the hash of the public key, as curl writes it.
    pin: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let (_, parsed) = x509_parser::parse_x509_certificate(certificate)
            .map_err(|_| CertificateError::BadEncoding)?;
        let digest = Sha256::digest(parsed.public_key().raw);
        if format!("sha256//{}", STANDARD.encode(digest)) != self.pin {
            return Err(CertificateError::ApplicationVerificationFailure.into());
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
