//! What an agent shall do. The server signs it, the agent keeps it and follows it on its own.
//!
//! Large parts (pages, lists of people) are only named by their hash. The agent asks for those it
//! does not have, so a small change stays small on the wire.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use crate::bytes::hex_type;
use crate::identity::{Purpose, Signature, SigningKey, VerifyingKey};
use crate::link::TokenHash;
use crate::rules::{Field, Rule};
use crate::seal::PublicKey;

/// Later states have a higher version. The epoch rises when a backup is restored, so a restored
/// server is newer than everything the lost one sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version {
    pub epoch: i64,
    pub counter: i64,
}

hex_type! {
    /// SHA-256 of a page or a list of people.
    Digest
}

impl Digest {
    pub fn of(data: &[u8]) -> Self {
        Self::from_bytes(Sha256::digest(data).into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WantedState {
    pub agent: Uuid,
    pub version: Version,
    pub sites: Vec<Site>,
    pub campaigns: Vec<Campaign>,
}

/// A web address the agent answers under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub id: Uuid,
    pub host: String,
    pub port: u16,
    /// Plain HTTP without it.
    pub tls: Option<Tls>,
    /// What everybody gets who has no valid link; plain "Not found" without it.
    #[serde(default)]
    pub neutral: Option<Neutral>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Neutral {
    Page {
        page: Blob,
    },
    Redirect {
        url: String,
    },
    /// Exactly this.
    Answer {
        status: u16,
        /// Name and value. A name can be there several times.
        headers: Vec<(String, String)>,
        body: Blob,
    },
}

impl Neutral {
    /// What the agent must have to give this answer.
    pub fn blob(&self) -> Option<Blob> {
        match self {
            Self::Page { page: blob } | Self::Answer { body: blob, .. } => Some(*blob),
            Self::Redirect { .. } => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tls {
    /// The agent made the key and asked for a certificate; there is no chain until it is issued.
    Issued { chain: Option<String> },
    /// Uploaded by an operator, as PEM.
    Own { chain: String, key: String },
}

impl std::fmt::Debug for Tls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Issued { chain } => write!(f, "Issued(ready: {})", chain.is_some()),
            Self::Own { .. } => f.write_str("Own(..)"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Campaign {
    pub id: Uuid,
    pub engagement: Uuid,
    pub site: Uuid,
    pub public_key: PublicKey,
    /// `false` while stopped or not complete. The agent keeps what it has, but answers nobody.
    pub serve: bool,
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub stages: Vec<Stage>,
    /// Where people go after the last stage; they stay on it without one.
    pub redirect: Option<String>,
    /// Whoever got to the end sees only that from then on, so nobody fills in the forms with a link
    /// that was passed on. Test links always work.
    #[serde(default)]
    pub close_links: bool,
    /// A JSON list of [`Person`].
    pub people: Blob,
    /// From where people may open the pages, as [`crate::visitors::Ranges`]; from everywhere
    /// without it. Test links always work.
    #[serde(default)]
    pub visitors: Option<Blob>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub id: Uuid,
    pub slug: String,
    pub page: Blob,
    /// The page with a place for `{{ message }}`, when a rule can ask again.
    pub again: Option<Blob>,
    /// Everything else in the form is ignored.
    pub fields: Vec<Field>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blob {
    pub sha256: Digest,
    pub size: u64,
}

impl Blob {
    pub fn of(data: &[u8]) -> Self {
        Self {
            sha256: Digest::of(data),
            size: data.len() as u64,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: Uuid,
    pub token: TokenHash,
    /// Somebody trying the pages out: what they type is not kept.
    pub test: bool,
    /// By the names in [`crate::text::PERSON`].
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StateError {
    #[error("The instructions were not signed by the SIPHON server of this agent")]
    BadSignature,
    #[error("The instructions are for another agent")]
    OtherAgent,
    #[error("The instructions cannot be read. Update the agent")]
    Unreadable,
}

/// The signature covers the text as it is, so it holds for parts this version does not know.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedState {
    pub body: String,
    pub signature: Signature,
}

impl std::fmt::Debug for SignedState {
    // The text may contain the key of an uploaded certificate.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SignedState({} bytes)", self.body.len())
    }
}

impl WantedState {
    pub fn empty(agent: Uuid, version: Version) -> Self {
        Self {
            agent,
            version,
            sites: Vec::new(),
            campaigns: Vec::new(),
        }
    }

    pub fn sign(&self, key: &SigningKey) -> Result<SignedState, serde_json::Error> {
        let body = serde_json::to_string(self)?;
        let signature = key.sign(Purpose::State, body.as_bytes());
        Ok(SignedState { body, signature })
    }

    /// The hashes of everything the agent must have to follow this state.
    pub fn blobs(&self) -> impl Iterator<Item = Blob> + '_ {
        let campaigns = self.campaigns.iter().flat_map(|c| {
            let pages = c.stages.iter().flat_map(|s| [Some(s.page), s.again]);
            pages.flatten().chain([c.people]).chain(c.visitors)
        });
        let neutral = self.sites.iter().filter_map(|s| s.neutral.as_ref()?.blob());
        campaigns.chain(neutral)
    }
}

impl SignedState {
    pub fn open(&self, server: &VerifyingKey, agent: Uuid) -> Result<WantedState, StateError> {
        server
            .verify(Purpose::State, self.body.as_bytes(), &self.signature)
            .map_err(|_| StateError::BadSignature)?;
        let state: WantedState =
            serde_json::from_str(&self.body).map_err(|_| StateError::Unreadable)?;
        if state.agent != agent {
            return Err(StateError::OtherAgent);
        }
        Ok(state)
    }
}
