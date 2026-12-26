//! The certificates a port answers with, by host name. They change while it is open.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::{Context, Result};
use rcgen::{CertificateParams, KeyPair};
use rustls::ServerConfig;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;

pub type ByHost = HashMap<String, Arc<CertifiedKey>>;

#[derive(Debug, Default)]
pub struct Certificates(RwLock<ByHost>);

impl Certificates {
    pub fn set(&self, certificates: ByHost) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = certificates;
    }

    /// HTTPS with these certificates, now and whenever they change.
    pub fn config(self: Arc<Self>) -> Result<ServerConfig> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(self);
        config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        Ok(config)
    }
}

impl ResolvesServerCert for Certificates {
    /// Whoever asks for another name, or for none, gets nothing.
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let host = hello.server_name()?.to_ascii_lowercase();
        let certificates = self.0.read().unwrap_or_else(PoisonError::into_inner);
        certificates.get(&host).cloned()
    }
}

/// Reads a certificate with its intermediates and its key, both PEM.
pub fn read(chain: &str, key: &str) -> Result<CertifiedKey> {
    let chain = CertificateDer::pem_slice_iter(chain.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .context("The certificate cannot be read")?;
    let key = PrivateKeyDer::from_pem_slice(key.as_bytes())
        .context("The key of the certificate cannot be read")?;
    CertifiedKey::from_der(chain, key, &aws_lc_rs::default_provider())
        .context("The certificate cannot be used")
}

/// A new private key for one site, as PEM. It never leaves this machine.
pub fn new_key() -> Result<String> {
    let key = KeyPair::generate().context("A key for HTTPS cannot be made")?;
    Ok(key.serialize_pem())
}

/// A signing request for this key and host, as DER, for SIPHON to answer with a certificate.
/// It carries nothing but the name and the public key.
pub fn request(key_pem: &str, host: &str) -> Result<Vec<u8>> {
    let key = KeyPair::from_pem(key_pem).context("The key for HTTPS cannot be read")?;
    let params =
        CertificateParams::new([host.to_string()]).context("The name cannot be used for HTTPS")?;
    let request = params
        .serialize_request(&key)
        .context("The certificate request cannot be made")?;
    Ok(request.der().to_vec())
}
