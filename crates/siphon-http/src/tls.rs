//! HTTPS by SIPHON itself (`LOCAL_TLS`), with a certificate of its own authority.

use std::sync::{Arc, Mutex, PoisonError};

use axum_server::tls_rustls::RustlsConfig;
use chrono::{DateTime, Utc};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use siphon_core::local_ca::{self, ServerIdentity};
use siphon_core::{ApiError, AppContext};

pub struct LocalTls {
    ctx: AppContext,
    config: RustlsConfig,
    renew_at: Mutex<DateTime<Utc>>,
}

fn server_config(identity: &ServerIdentity) -> anyhow::Result<Arc<ServerConfig>> {
    let chain = CertificateDer::pem_slice_iter(identity.chain.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| anyhow::anyhow!("certificate: {e}"))?;
    let key = PrivateKeyDer::from_pem_slice(identity.key.as_bytes())
        .map_err(|e| anyhow::anyhow!("key: {e}"))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(chain, key)?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

impl LocalTls {
    pub async fn new(ctx: AppContext) -> Result<Self, ApiError> {
        let identity = local_ca::server_identity(&ctx).await?;
        Ok(Self {
            config: RustlsConfig::from_config(server_config(&identity)?),
            renew_at: Mutex::new(local_ca::renew_at(identity.not_after)),
            ctx,
        })
    }

    pub fn config(&self) -> RustlsConfig {
        self.config.clone()
    }

    /// Replaces the certificate when it is time. Open connections go on.
    pub async fn renew(&self, now: DateTime<Utc>) -> Result<(), ApiError> {
        let due = *self.renew_at.lock().unwrap_or_else(PoisonError::into_inner);
        if now < due {
            return Ok(());
        }
        let identity = local_ca::server_identity(&self.ctx).await?;
        self.config.reload_from_config(server_config(&identity)?);
        let next = local_ca::renew_at(identity.not_after);
        *self.renew_at.lock().unwrap_or_else(PoisonError::into_inner) = next;
        tracing::info!("the server's own certificate was renewed");
        Ok(())
    }
}
