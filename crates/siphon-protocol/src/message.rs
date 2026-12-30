//! What server and agent tell each other over their connection, as JSON text messages.
//!
//! The server begins with `Challenge`, the agent answers `Hello`, the server `Welcome` and then
//! the state. Pages and lists that the agent asks for come as binary messages, one for each.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::bytes::base64_vec;
use crate::identity::{Nonce, Signature, VerifyingKey};
use crate::state::{Digest, SignedState, Version};

/// Raised when an older program could misunderstand a newer one. SIPHON shows how to update agents
/// with a lower number.
///
/// 2: handling of fields, rules, and an end somewhere else.
/// 3: who may see the pages, and what everybody else gets.
/// 4: campaigns, whose links can close, and what people do besides sending forms.
/// 5: passwords of which only the ends and the length are collected.
/// 6: any answer for people without a link.
/// 7: rules about the department and the position of people.
/// 8: QR codes, and files that come with an email.
pub const PROTOCOL: u16 = 8;

/// Agents from this number on tell who scanned a QR code or opened a file.
pub const PROTOCOL_ATTACHMENTS: u16 = 8;

/// Agents from this number on know rules about people.
pub const PROTOCOL_PEOPLE: u16 = 7;

/// Agents from this number on can give people without a link any answer.
pub const PROTOCOL_ANSWERS: u16 = 6;

/// Agents from this number on can leave passwords out.
pub const PROTOCOL_MASKED: u16 = 5;

/// Agents from this number on know everything that a campaign needs.
pub const PROTOCOL_CAMPAIGNS: u16 = 4;

/// Agents from this number on know neutral pages and rules about visitors.
pub const PROTOCOL_VISITORS: u16 = 3;

/// Agents from this number on serve what they understand. Older ones are told to serve nothing:
/// they would go on with what they know if nobody talked to them.
pub const PROTOCOL_BEFORE: u16 = 2;

/// Most events in one message.
pub const MAX_EVENTS: usize = 500;

/// Longest message of an agent, in bytes. An agent sends fewer events at once when they are large.
pub const MAX_MESSAGE: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Challenge {
        nonce: Nonce,
        time: DateTime<Utc>,
    },
    Welcome {
        signature: Signature,
        /// The last event the server has.
        received: u64,
    },
    State(SignedState),
    Received {
        up_to: u64,
    },
    Refused {
        reason: Refusal,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    #[error("The SIPHON server does not know this agent. Add it again in SIPHON")]
    UnknownAgent,
    #[error("The SIPHON server did not accept this agent's key. Add it again in SIPHON")]
    BadSignature,
    #[error("This agent is too old for the SIPHON server. Update the agent")]
    ProtocolTooOld,
    #[error("This agent is newer than the SIPHON server. Update SIPHON")]
    ProtocolTooNew,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    Hello {
        agent: Uuid,
        protocol: u16,
        version: String,
        nonce: Nonce,
        time: DateTime<Utc>,
        signature: Signature,
        /// The highest number this agent has given to an event.
        last_event: u64,
    },
    NeedBlobs {
        sha256: Vec<Digest>,
    },
    Report(Report),
    Events {
        events: Vec<Event>,
    },
    CertificateRequest {
        site: Uuid,
        #[serde(with = "base64_vec")]
        csr: Vec<u8>,
    },
}

/// Sent once, over plain HTTPS, to become an agent of this server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrollment {
    /// From the setup command; works once.
    pub code: String,
    pub public_key: VerifyingKey,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrolled {
    pub agent: Uuid,
    /// Everything the server signs later is checked with it.
    pub server_key: VerifyingKey,
}

/// How the agent is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// When this program was started; from then on it counts.
    #[serde(default)]
    pub started: Option<DateTime<Utc>>,
    /// The state it follows. `None` before the first one, and as long as it would not follow this
    /// one after a restart.
    pub applied: Option<Version>,
    pub ports: Vec<PortReport>,
    pub sites: Vec<SiteReport>,
    /// Engagements that the applied state lets it serve.
    pub may_serve: Vec<Uuid>,
    /// Events the server does not have yet.
    pub held: u64,
    /// Somebody ran `siphon-agent stop` on the machine.
    pub stopped_here: bool,
    /// Such as a full disk.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortReport {
    pub port: u16,
    pub problem: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteReport {
    pub site: Uuid,
    pub problem: Option<String>,
    /// How many times somebody opened a link that nobody was given.
    #[serde(default)]
    pub wrong_links: u64,
    /// When it last looked as if somebody was trying links out.
    #[serde(default)]
    pub probed: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A page was opened. After the last one, with an end somewhere else: the link was.
    Visited,
    /// A form was sent. Only this one says what was typed.
    Submitted,
    /// Somebody with a valid link who may not open the pages from there.
    Refused,
    /// The picture in the email was loaded, by a person or by their mail program.
    Opened,
    /// Somebody moved or typed on a page. Not what.
    Active,
    /// The form just sent was answered with the same page and a message.
    AskedAgain,
    /// Somebody got to the end for the first time.
    Finished,
    /// A QR code was scanned, in the email or in a file. The page that it leads to is noted by
    /// itself.
    Scanned,
    /// The picture in a file that came with the email was loaded.
    AttachmentOpened,
    /// Somebody used the link in such a file.
    AttachmentFollowed,
}

/// Something a person did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Given by the agent, rising by one.
    pub number: u64,
    /// Stays the same when the event is sent again.
    pub id: Uuid,
    pub engagement: Uuid,
    pub campaign: Uuid,
    pub person: Uuid,
    pub test: bool,
    pub kind: EventKind,
    /// The campaign's own id where no page is meant: for the email, and for an end somewhere else.
    /// For a file that came with the email, the id of that file.
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    /// [`Details`] as JSON, sealed for the engagement with `id` as context.
    #[serde(with = "base64_vec")]
    pub sealed: Vec<u8>,
}

/// What only the engagement's private key shows of an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub ip: String,
    pub user_agent: String,
    /// The filled fields of a form, in its order. Of a test only the names: the values are `None`.
    pub fields: Vec<(String, Option<String>)>,
    /// It asked only whether the page is there. Browsers of people do not do that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head: bool,
}

/// Whether a part of a program writes whole messages to its log at the level "trace". A state can
/// hold a private key, so neither side lets it.
pub fn logs_messages(target: &str) -> bool {
    target.starts_with("tungstenite") || target.starts_with("tokio_tungstenite")
}
