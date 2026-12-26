//! SIPHON's own certificate authority, for HTTPS on one machine or in a closed network.
//!
//! Browsers and agents do not know it: a browser warns until somebody adds the authority there,
//! an agent gets the server's key as a pin when it is set up. The names in its certificates do
//! not mention SIPHON, because the people a campaign is for can look at them.

use std::net::IpAddr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Days, TimeDelta, Utc};
use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DistinguishedName,
    DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, PublicKeyData,
    SerialNumber,
};
use sha2::{Digest, Sha256};
use siphon_config::Settings;
use siphon_db::instance::{self, Kept};
use time::OffsetDateTime;

use crate::{ApiError, AppContext};

const AUTHORITY_DAYS: u64 = 3650;
pub const CERTIFICATE_DAYS: u64 = 90;
/// The longest common name a certificate may have.
const MAX_COMMON_NAME: usize = 64;

#[derive(Debug)]
pub struct Issued {
    /// PEM, without the authority.
    pub chain: String,
    pub not_after: DateTime<Utc>,
}

/// What SIPHON answers HTTPS with.
pub struct ServerIdentity {
    pub chain: String,
    /// PEM.
    pub key: String,
    /// The key's fingerprint as curl writes it. Stays the same when the certificate is renewed.
    pub pin: String,
    pub not_after: DateTime<Utc>,
}

/// A certificate is replaced when a third of its lifetime is left.
pub fn renew_at(not_after: DateTime<Utc>) -> DateTime<Utc> {
    not_after - Days::new(CERTIFICATE_DAYS / 3)
}

/// The certificate people add to their browser, as PEM.
pub async fn certificate(ctx: &AppContext) -> Result<String, ApiError> {
    if let Some(pem) = instance::ca_certificate(&ctx.db.pool).await? {
        return Ok(pem);
    }
    let key = kept_key(ctx, Kept::CaKey).await?;
    let mut params = CertificateParams::default();
    params.distinguished_name = DistinguishedName::new();
    let number = siphon_crypto::hash::random_hex(4).to_uppercase();
    let name = format!("Local authority {}-{}", &number[..4], &number[4..]);
    params.distinguished_name.push(DnType::CommonName, name);
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.serial_number = Some(serial_number());
    lasts(&mut params, AUTHORITY_DAYS)?;
    let pem = params.self_signed(&key).map_err(ApiError::internal)?.pem();
    Ok(instance::keep_ca_certificate(&ctx.db.pool, &pem).await?)
}

/// A certificate for the key of a signing request. Only the key is taken from the request: which
/// name it gets was decided by whoever calls this.
pub async fn issue(ctx: &AppContext, csr_der: &[u8], host: &str) -> Result<Issued, ApiError> {
    let request = CertificateSigningRequestParams::from_der(&csr_der.into()).map_err(|e| {
        ApiError::bad_request(format!("The certificate request cannot be used: {e}."))
    })?;
    sign(ctx, &request.public_key, vec![host.to_string()]).await
}

/// The certificate and key for the server itself, for every name it is reached under.
pub async fn server_identity(ctx: &AppContext) -> Result<ServerIdentity, ApiError> {
    let key = kept_key(ctx, Kept::TlsKey).await?;
    let issued = sign(ctx, &key, server_names(&ctx.settings)).await?;
    let pin = STANDARD.encode(Sha256::digest(key.subject_public_key_info()));
    Ok(ServerIdentity {
        chain: issued.chain,
        key: key.serialize_pem(),
        pin: format!("sha256//{pin}"),
        not_after: issued.not_after,
    })
}

async fn kept_key(ctx: &AppContext, which: Kept) -> Result<KeyPair, ApiError> {
    let der = crate::kept_secret(ctx, which, || {
        let key = KeyPair::generate().map_err(ApiError::internal)?;
        Ok(key.serialize_der())
    })
    .await?;
    KeyPair::try_from(der).map_err(ApiError::internal)
}

async fn sign(
    ctx: &AppContext,
    key: &impl PublicKeyData,
    names: Vec<String>,
) -> Result<Issued, ApiError> {
    let authority = certificate(ctx).await?;
    let issuer = Issuer::from_ca_cert_pem(&authority, kept_key(ctx, Kept::CaKey).await?)
        .map_err(ApiError::internal)?;
    let common_name = names.iter().find(|n| n.len() <= MAX_COMMON_NAME).cloned();
    let mut params = CertificateParams::new(names).map_err(ApiError::internal)?;
    params.distinguished_name = DistinguishedName::new();
    if let Some(name) = common_name {
        params.distinguished_name.push(DnType::CommonName, name);
    }
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;
    params.serial_number = Some(serial_number());
    let not_after = lasts(&mut params, CERTIFICATE_DAYS)?;
    let certificate = params.signed_by(key, &issuer).map_err(ApiError::internal)?;
    Ok(Issued {
        chain: certificate.pem(),
        not_after,
    })
}

/// Random: browsers refuse two certificates of one authority with the same number.
fn serial_number() -> SerialNumber {
    let mut bytes = siphon_crypto::hash::random_bytes(16);
    // Positive and without a leading zero.
    bytes[0] = bytes[0] & 0x7f | 0x40;
    SerialNumber::from_slice(&bytes)
}

/// Valid from an hour ago, for machines whose clock is a little behind.
fn lasts(params: &mut CertificateParams, days: u64) -> Result<DateTime<Utc>, ApiError> {
    let now = Utc::now();
    let not_after = now + Days::new(days);
    let convert = |t: DateTime<Utc>| {
        OffsetDateTime::from_unix_timestamp(t.timestamp()).map_err(ApiError::internal)
    };
    params.not_before = convert(now - TimeDelta::hours(1))?;
    params.not_after = convert(not_after)?;
    Ok(not_after)
}

/// `ALLOWED_HOSTS` as names for a certificate. It always contains this machine's own.
fn server_names(settings: &Settings) -> Vec<String> {
    let mut names = Vec::new();
    for host in &settings.allowed_hosts {
        let host = host.trim().to_lowercase();
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        if bare.parse::<IpAddr>().is_ok() {
            names.push(bare.to_string());
        } else if let Some(domain) = host.strip_prefix('.') {
            names.extend([domain.to_string(), format!("*.{domain}")]);
        } else if host != "*" {
            match idna::domain_to_ascii(&host) {
                Ok(name) if !name.is_empty() => names.push(name),
                _ => tracing::warn!("{host} in ALLOWED_HOSTS cannot be in a certificate"),
            }
        }
    }
    names.dedup();
    names
}
