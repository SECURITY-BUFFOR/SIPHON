//! Certificates of web addresses. Operators upload them (from a public authority, ADCS, or anywhere
//! else). SIPHON's own authority issues them only for addresses from before, for the agent that
//! asks.
//!
//! A key that SIPHON issues a certificate for is made by the agent and never leaves it. An
//! uploaded key is sealed and goes only to the agent that serves the address.

use std::sync::Arc;

use chrono::{DateTime, Days, Utc};
use rcgen::{KeyPair, PublicKeyData};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, RootCertStore};
use serde_json::{Value, json};
use siphon_db::certificates::{self as db, CertificateRow};
use uuid::Uuid;
use x509_parser::prelude::*;

use crate::access::{CompanyAccess, CompanyRole};
use crate::audit::{self, Event};
use crate::engagements::Engagement;
use crate::web_addresses::{CertificateKind, WebAddress};
use crate::{ApiError, AppContext, local_ca};

/// How far a certificate has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Plain HTTP: there is none.
    None,
    Waiting,
    Ready,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Waiting => "waiting",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Certificate {
    pub kind: CertificateKind,
    pub status: Status,
    pub not_after: Option<DateTime<Utc>>,
    /// What is wrong with it, or what the operator should know about it.
    pub problem: Option<String>,
}

impl Certificate {
    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind.as_str(),
            "status": self.status.as_str(),
            "not_after": self.not_after,
            "problem": self.problem,
        })
    }
}

/// What people see about an address's certificate.
pub fn of(kind: CertificateKind, row: Option<&CertificateRow>) -> Certificate {
    let mut certificate = Certificate {
        kind,
        status: Status::None,
        not_after: None,
        problem: None,
    };
    if kind == CertificateKind::None {
        return certificate;
    }
    let Some(row) = row else {
        certificate.status = Status::Waiting;
        return certificate;
    };
    certificate.status = match (&row.chain, &row.problem) {
        (Some(_), _) => Status::Ready,
        (None, Some(_)) => Status::Failed,
        (None, None) => Status::Waiting,
    };
    certificate.not_after = row.not_after;
    certificate.problem = row.problem.clone();
    certificate
}

/// An agent asks SIPHON's own authority for a certificate for one of its sites.
///
/// Whoever asks for an address that is not theirs, that nobody has, or whose certificate the
/// operator uploads, gets nothing: the request is only noted in the log.
pub async fn requested(
    ctx: &AppContext,
    agent: Uuid,
    site: Uuid,
    csr: &[u8],
) -> Result<(), ApiError> {
    let pool = &ctx.db.pool;
    let row = siphon_db::web_addresses::by_id(pool, site).await?;
    let own = row.filter(|r| r.agent_id == agent);
    let Some(row) = own.filter(|r| r.certificate == CertificateKind::Local.as_str()) else {
        tracing::warn!("agent {agent} asked for a certificate for {site}, which is not its own");
        return Ok(());
    };
    let by = siphon_db::agents::get(pool, agent).await?;
    if by.is_none_or(|a| a.removed_at.is_some()) {
        tracing::warn!("agent {agent} was removed and gets no certificate");
        return Ok(());
    }
    match local_ca::issue(ctx, csr, &row.host).await {
        Ok(issued) => {
            let (chain, not_after) = (&issued.chain, issued.not_after);
            if db::set_issued(pool, site, &row.host, csr, chain, not_after).await? {
                ctx.agents.changed();
            }
        }
        // The agent cannot mend this; the operator has to see it.
        Err(e) => db::set_problem(pool, site, &row.host, &e.message()).await?,
    }
    Ok(())
}

/// Replaces the certificate of an address with an uploaded one. The address serves it from now on.
pub async fn set_own(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    address: &WebAddress,
    chain_pem: &[u8],
    key_pem: &[u8],
) -> Result<(), ApiError> {
    access.require(CompanyRole::Operator)?;
    if !address.https {
        return Err(bad_chain(
            "This address uses plain HTTP. Switch it to HTTPS first.",
        ));
    }
    let checked = check(chain_pem, key_pem, &address.host)?;
    let sealed = ctx.cipher.enc_str(&checked.key)?;
    let new = db::Uploaded {
        private_key: &sealed,
        chain: &checked.chain,
        not_after: checked.not_after,
        problem: checked.warning.as_deref(),
    };
    if !db::set_own(&ctx.db.pool, address.id, &address.host, new).await? {
        return Err(ApiError::conflict(
            "This address was changed meanwhile. Look at it again, then upload the certificate.",
        ));
    }
    ctx.agents.changed();
    let details = json!({
        "engagement": e.name,
        "engagement_id": e.id,
        "company": access.company.name(),
        "host": address.host,
        "issuer": checked.issuer,
        "not_after": checked.not_after,
    });
    let actor = Some(&access.caller.user);
    let event = Event::AddressCertificateChanged;
    audit::record(ctx, event, actor, Some(address.subject()), details).await;
    Ok(())
}

/// Issues again every local certificate whose end comes close. The agent keeps its key, so the
/// same signing request is used and the site goes on answering until the new one arrives.
pub async fn renew_due(ctx: &AppContext) -> Result<usize, ApiError> {
    let pool = &ctx.db.pool;
    let soon = Utc::now() + Days::new(local_ca::CERTIFICATE_DAYS / 3);
    let mut renewed = 0;
    for one in db::due(pool, soon).await? {
        match local_ca::issue(ctx, &one.csr, &one.host).await {
            Ok(issued) => {
                let (id, chain) = (one.web_address_id, &issued.chain);
                let not_after = issued.not_after;
                if db::set_issued(pool, id, &one.host, &one.csr, chain, not_after).await? {
                    renewed += 1;
                }
            }
            Err(e) => {
                tracing::warn!("no new certificate for {}: {}", one.host, e.message());
                db::set_problem(pool, one.web_address_id, &one.host, &e.message()).await?;
            }
        }
    }
    if renewed > 0 {
        ctx.agents.changed();
    }
    Ok(renewed)
}

/// An uploaded certificate that may be used.
struct Checked {
    chain: String,
    key: String,
    not_after: DateTime<Utc>,
    /// Who signed it, for the audit entry.
    issuer: String,
    /// Accepted, but the operator should know.
    warning: Option<String>,
}

fn bad_chain(message: impl Into<String>) -> ApiError {
    ApiError::field("chain", message)
}

fn bad_key(message: impl Into<String>) -> ApiError {
    ApiError::field("key", message)
}

/// Everything that must be right before an agent is asked to answer with this.
fn check(chain_pem: &[u8], key_pem: &[u8], host: &str) -> Result<Checked, ApiError> {
    let key_text = String::from_utf8_lossy(key_pem).to_string();
    if key_text.contains("ENCRYPTED PRIVATE KEY") {
        return Err(bad_key(
            "The key is protected by a password. Upload it without one.",
        ));
    }
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(chain_pem)
        .collect::<Result<_, _>>()
        .map_err(|e| bad_chain(format!("The certificate cannot be read: {e}.")))?;
    let Some(first) = chain.first() else {
        return Err(bad_chain(
            "The certificate cannot be read. Upload the file your authority gave you, as PEM.",
        ));
    };
    let (_, leaf) = X509Certificate::from_der(first)
        .map_err(|e| bad_chain(format!("The certificate cannot be read: {e}.")))?;

    let date = |t: ASN1Time| DateTime::from_timestamp(t.timestamp(), 0);
    let not_after = date(leaf.validity().not_after)
        .ok_or_else(|| bad_chain("The certificate has an end date that cannot be read."))?;
    let not_before = date(leaf.validity().not_before)
        .ok_or_else(|| bad_chain("The certificate has a start date that cannot be read."))?;
    let day = |t: DateTime<Utc>| t.format("%Y-%m-%d").to_string();
    if not_after <= Utc::now() {
        let said = format!(
            "The certificate ended on {}. Upload a current one.",
            day(not_after)
        );
        return Err(bad_chain(said));
    }
    if not_before > Utc::now() {
        let said = format!("The certificate is valid only from {}.", day(not_before));
        return Err(bad_chain(said));
    }
    let names = dns_names(&leaf);
    if !names.all.iter().any(|n| covers(n, host)) {
        let said = match names.all.is_empty() {
            true => format!("The certificate has no name in it, so it cannot be used for {host}."),
            false => format!(
                "The certificate is for {}, not for {host}.",
                names.all.join(", ")
            ),
        };
        return Err(bad_chain(said));
    }

    let key = KeyPair::from_pem(&key_text)
        .map_err(|e| bad_key(format!("The key cannot be read: {e}.")))?;
    if key.subject_public_key_info() != leaf.public_key().raw {
        return Err(bad_key(
            "This key does not belong to this certificate. Upload the key it was made with.",
        ));
    }

    let mut warnings = Vec::new();
    let signs_itself = leaf.issuer() == leaf.subject();
    let distrust = match signs_itself {
        true => Some(NOT_PUBLIC.into()),
        false => distrust(&chain, host),
    };
    if chain.len() == 1 && !signs_itself {
        // Without it nobody can say who signed the certificate.
        warnings.push(
            "The intermediate certificate is missing. Add it under the certificate in the same \
             file, or browsers that do not know your authority will warn.",
        );
    } else if let Some(why) = &distrust {
        warnings.push(why);
    }
    if !names.modern {
        warnings.push(
            "Browsers will refuse this certificate: it has the name only as its common name. Ask \
             your authority for one with a subject alternative name.",
        );
    }
    let warning = (!warnings.is_empty()).then(|| warnings.join(" "));
    let issuer = leaf
        .issuer()
        .iter_common_name()
        .next()
        .and_then(|n| n.as_str().ok())
        .unwrap_or("unknown")
        .to_string();
    Ok(Checked {
        // Written again, so only certificates are kept and a stray key cannot slip in.
        chain: chain.iter().map(|der| pem(der)).collect(),
        key: key_text,
        not_after,
        issuer,
        warning,
    })
}

const NOT_PUBLIC: &str = "No public authority signed this certificate, so browsers warn about it, \
    except on computers that trust your own authority.";

/// Why browsers do not trust a certificate, as far as anybody can say who does not know their
/// computers.
fn distrust(chain: &[CertificateDer<'_>], host: &str) -> Option<String> {
    let (leaf, others) = chain.split_first()?;
    let name = ServerName::try_from(host).ok()?;
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let public = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider);
    let public = public.build().ok()?;
    match public.verify_server_cert(leaf, others, &name, &[], UnixTime::now()) {
        Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {
            Some(NOT_PUBLIC.into())
        }
        // The names were compared before.
        Ok(_)
        | Err(rustls::Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        )) => None,
        Err(e) => Some(format!("Browsers will refuse this certificate: {e}.")),
    }
}

/// A certificate as text.
pub(crate) fn pem(der: &[u8]) -> String {
    use base64::Engine;
    let body = base64::engine::general_purpose::STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap_or_default())
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

/// The names a certificate is for.
struct Names {
    all: Vec<String>,
    /// From its subject alternative names. An old certificate has only a common name, which
    /// browsers do not read any more.
    modern: bool,
}

fn dns_names(leaf: &X509Certificate<'_>) -> Names {
    let mut all = Vec::new();
    if let Ok(Some(san)) = leaf.subject_alternative_name() {
        for name in &san.value.general_names {
            if let GeneralName::DNSName(n) = name {
                all.push((*n).to_string());
            }
        }
    }
    let modern = !all.is_empty();
    if !modern {
        let common = leaf.subject().iter_common_name().next();
        all.extend(common.and_then(|n| n.as_str().ok()).map(String::from));
    }
    Names { all, modern }
}

/// Whether a name in a certificate stands for this host. One `*` stands for one label.
fn covers(name: &str, host: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    match name.strip_prefix("*.") {
        Some(parent) => host
            .split_once('.')
            .is_some_and(|(_, rest)| rest == parent && !parent.is_empty()),
        None => name == host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_stands_for_one_label() {
        assert!(covers("portal.example.com", "portal.example.com"));
        assert!(covers("PORTAL.example.com", "portal.example.com"));
        assert!(!covers("portal.example.com", "other.example.com"));
        assert!(covers("*.example.com", "portal.example.com"));
        assert!(!covers("*.example.com", "a.portal.example.com"));
        assert!(!covers("*.example.com", "example.com"));
        assert!(!covers("*.", "example.com"));
    }
}
