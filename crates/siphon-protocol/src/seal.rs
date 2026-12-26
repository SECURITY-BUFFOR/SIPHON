//! Sealing what people enter on a campaign page.
//!
//! An agent holds only the engagement's public key: it can seal a submission but never open one,
//! so a seized or hacked agent gives nothing away. The server opens it with the private key.
//!
//! Format: version byte `01`, 32-byte encapsulated key, ciphertext with its tag. Version 1 is
//! HPKE (RFC 9180) in base mode with X25519, HKDF-SHA256 and ChaCha20-Poly1305. The context (which
//! event the data belongs to) is authenticated, so a submission cannot be moved to another event.
//! Evidence is kept for years: never change version 1, add a version 2 beside it.

use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem as _, OpModeR, OpModeS, Serializable};
use zeroize::Zeroizing;

type Kem = X25519HkdfSha256;

const VERSION: u8 = 1;
const INFO: &[u8] = b"siphon/submission/v1";
const KEY_LEN: usize = 32;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SealError {
    #[error("The key is not usable: it must be a valid X25519 key of 32 bytes")]
    InvalidKey,
    #[error("The sealed data has version {0}, which this version of SIPHON does not know")]
    UnknownVersion(u8),
    #[error("The sealed data is incomplete")]
    Truncated,
    #[error("The sealed data cannot be opened: wrong key, wrong place, or it was changed")]
    CannotOpen,
    #[error("The data could not be sealed")]
    CannotSeal,
}

/// Given to agents. Not secret.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "RawKey", into = "RawKey")]
pub struct PublicKey([u8; KEY_LEN]);

#[derive(serde::Serialize, serde::Deserialize)]
struct RawKey(#[serde(with = "crate::bytes::base64_array")] [u8; KEY_LEN]);

impl TryFrom<RawKey> for PublicKey {
    type Error = SealError;

    fn try_from(raw: RawKey) -> Result<Self, SealError> {
        Self::from_bytes(&raw.0)
    }
}

impl From<PublicKey> for RawKey {
    fn from(key: PublicKey) -> Self {
        Self(key.0)
    }
}

/// Stays on the server. Wiped from memory when dropped.
pub struct PrivateKey(Zeroizing<[u8; KEY_LEN]>);

impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PrivateKey(..)")
    }
}

impl PublicKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SealError> {
        <Kem as hpke::Kem>::PublicKey::from_bytes(bytes).map_err(|_| SealError::InvalidKey)?;
        Ok(Self(bytes.try_into().map_err(|_| SealError::InvalidKey)?))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl PrivateKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, SealError> {
        <Kem as hpke::Kem>::PrivateKey::from_bytes(bytes).map_err(|_| SealError::InvalidKey)?;
        let key = bytes.try_into().map_err(|_| SealError::InvalidKey)?;
        Ok(Self(Zeroizing::new(key)))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

/// A new key pair for an engagement.
pub fn generate() -> (PrivateKey, PublicKey) {
    let (private, public) = Kem::gen_keypair();
    (
        PrivateKey(Zeroizing::new(private.to_bytes().into())),
        PublicKey(public.to_bytes().into()),
    )
}

/// Seal `plain` for the holder of the private key. `context` names the place the data belongs to.
pub fn seal(to: &PublicKey, context: &[u8], plain: &[u8]) -> Result<Vec<u8>, SealError> {
    let key =
        <Kem as hpke::Kem>::PublicKey::from_bytes(&to.0).map_err(|_| SealError::InvalidKey)?;
    let (encapsulated, ciphertext) = hpke::single_shot_seal::<ChaCha20Poly1305, HkdfSha256, Kem>(
        &OpModeS::Base,
        &key,
        INFO,
        plain,
        context,
    )
    .map_err(|_| SealError::CannotSeal)?;
    let mut out = Vec::with_capacity(1 + KEY_LEN + ciphertext.len());
    out.push(VERSION);
    out.extend_from_slice(&encapsulated.to_bytes());
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Open sealed data. `context` must be the one it was sealed with.
pub fn open(
    key: &PrivateKey,
    context: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, SealError> {
    let (version, rest) = sealed.split_first().ok_or(SealError::Truncated)?;
    if *version != VERSION {
        return Err(SealError::UnknownVersion(*version));
    }
    let (encapsulated, ciphertext) = rest.split_at_checked(KEY_LEN).ok_or(SealError::Truncated)?;
    let key = <Kem as hpke::Kem>::PrivateKey::from_bytes(key.as_bytes())
        .map_err(|_| SealError::InvalidKey)?;
    let encapsulated = <Kem as hpke::Kem>::EncappedKey::from_bytes(encapsulated)
        .map_err(|_| SealError::CannotOpen)?;
    hpke::single_shot_open::<ChaCha20Poly1305, HkdfSha256, Kem>(
        &OpModeR::Base,
        &key,
        &encapsulated,
        INFO,
        ciphertext,
        context,
    )
    .map(Zeroizing::new)
    .map_err(|_| SealError::CannotOpen)
}
