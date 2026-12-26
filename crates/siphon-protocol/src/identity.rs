//! Who is who: the server and every agent have an Ed25519 key of their own.
//!
//! Each signature is made for one purpose, so one made for a greeting can never pass as a state.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::Signer;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::bytes::base64_array;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// An agent proves that it is the one it says.
    Hello,
    /// The server proves the same to the agent.
    Welcome,
    /// What an agent shall do.
    State,
}

impl Purpose {
    fn message(self, data: &[u8]) -> Vec<u8> {
        let name: &[u8] = match self {
            Self::Hello => b"siphon/hello/v1\0",
            Self::Welcome => b"siphon/welcome/v1\0",
            Self::State => b"siphon/state/v1\0",
        };
        [name, data].concat()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("The signature is not valid")]
pub struct BadSignature;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("This is not an Ed25519 public key")]
pub struct BadKey;

/// Private. Wiped from memory when dropped.
pub struct SigningKey(Zeroizing<[u8; 32]>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct VerifyingKey(ed25519_dalek::VerifyingKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Signature(#[serde(with = "base64_array")] [u8; 64]);

/// Random, used once: makes sure an answer belongs to this conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Nonce(#[serde(with = "base64_array")] [u8; 32]);

fn random() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes
}

impl Nonce {
    pub fn random() -> Self {
        Self(random())
    }
}

impl std::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SigningKey(..)")
    }
}

impl SigningKey {
    pub fn generate() -> Self {
        Self(Zeroizing::new(random()))
    }

    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(Zeroizing::new(*bytes))
    }

    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        self.0.clone()
    }

    pub fn public(&self) -> VerifyingKey {
        VerifyingKey(ed25519_dalek::SigningKey::from_bytes(&self.0).verifying_key())
    }

    pub fn sign(&self, purpose: Purpose, data: &[u8]) -> Signature {
        let key = ed25519_dalek::SigningKey::from_bytes(&self.0);
        Signature(key.sign(&purpose.message(data)).to_bytes())
    }
}

impl VerifyingKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BadKey> {
        let bytes: &[u8; 32] = bytes.try_into().map_err(|_| BadKey)?;
        ed25519_dalek::VerifyingKey::from_bytes(bytes)
            .map(Self)
            .map_err(|_| BadKey)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }

    pub fn verify(
        &self,
        purpose: Purpose,
        data: &[u8],
        signature: &Signature,
    ) -> Result<(), BadSignature> {
        let signature = ed25519_dalek::Signature::from_bytes(&signature.0);
        self.0
            .verify_strict(&purpose.message(data), &signature)
            .map_err(|_| BadSignature)
    }
}

impl std::fmt::Debug for VerifyingKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VerifyingKey({})", STANDARD.encode(self.as_bytes()))
    }
}

impl Serialize for VerifyingKey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        base64_array::serialize(self.as_bytes(), s)
    }
}

impl<'de> Deserialize<'de> for VerifyingKey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let bytes: [u8; 32] = base64_array::deserialize(d)?;
        Self::from_bytes(&bytes).map_err(serde::de::Error::custom)
    }
}

/// What both sides sign when they connect: the agent as `Hello`, the server as `Welcome`.
pub fn handshake(
    agent: Uuid,
    server: &VerifyingKey,
    server_nonce: &Nonce,
    agent_nonce: &Nonce,
) -> Vec<u8> {
    [
        agent.as_bytes().as_slice(),
        server.as_bytes(),
        &server_nonce.0,
        &agent_nonce.0,
    ]
    .concat()
}
