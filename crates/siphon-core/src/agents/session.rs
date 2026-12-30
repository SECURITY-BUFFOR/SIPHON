//! What an agent says over its connection, and what the server does about it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use siphon_db::agent_events::{self, NewEvent};
use siphon_db::agents::{self as db, Greeting, Reported};
use siphon_protocol::identity::{Nonce, Purpose, VerifyingKey, handshake};
use siphon_protocol::message::{
    AgentMessage, Event, EventKind, MAX_EVENTS, PROTOCOL, Refusal, Report, ServerMessage,
};
use siphon_protocol::state::{Digest, Version};
use uuid::Uuid;

use super::{server_key, wanted};
use crate::{ApiError, AppContext};

/// Something for the agent.
pub enum Answer {
    Message(ServerMessage),
    /// A page or list it asked for.
    Blob(Arc<[u8]>),
}

/// The conversation with one agent that proved who it is.
pub struct Session {
    ctx: AppContext,
    agent: Uuid,
    /// How it talks.
    protocol: u16,
    /// The state it was sent last, and what belongs to it.
    sent: Option<Version>,
    blobs: BTreeMap<Digest, Arc<[u8]>>,
    /// Everything that any state in this conversation named.
    named: HashSet<Digest>,
}

fn number(n: i64) -> u64 {
    n.try_into().unwrap_or_default()
}

/// The first message, if this server understands its protocol.
fn read_hello(text: &str) -> Result<Result<AgentMessage, Refusal>, ApiError> {
    // The number comes first: another program may write the rest in another way.
    let message: Value = serde_json::from_str(text)?;
    let protocol = message["protocol"].as_u64();
    let (Some("hello"), Some(protocol)) = (message["type"].as_str(), protocol) else {
        return Err(ApiError::bad_request("it did not say who it is"));
    };
    if protocol == 0 {
        return Ok(Err(Refusal::ProtocolTooOld));
    }
    if protocol > PROTOCOL.into() {
        return Ok(Err(Refusal::ProtocolTooNew));
    }
    Ok(Ok(serde_json::from_value(message)?))
}

impl Session {
    /// Reads the first message of an agent that calls from the address `from`. `challenge` is what
    /// it had to sign. Returns the answer, too.
    pub async fn begin(
        ctx: &AppContext,
        from: &str,
        challenge: &Nonce,
        first: &str,
    ) -> Result<Result<(Self, ServerMessage), Refusal>, ApiError> {
        let hello = match read_hello(first)? {
            Ok(hello) => hello,
            Err(refusal) => return Ok(Err(refusal)),
        };
        let AgentMessage::Hello {
            agent,
            protocol,
            version,
            nonce,
            time,
            signature,
            last_event,
        } = hello
        else {
            return Err(ApiError::bad_request("it did not say who it is"));
        };
        let row = db::get(&ctx.db.pool, agent).await?;
        let Some((row, key)) = row.and_then(|r| r.public_key.clone().map(|key| (r, key))) else {
            return Ok(Err(Refusal::UnknownAgent));
        };
        let key = VerifyingKey::from_bytes(&key).map_err(ApiError::internal)?;
        let own = server_key(ctx).await?;
        let signed = handshake(agent, &own.public(), challenge, &nonce);
        if key.verify(Purpose::Hello, &signed, &signature).is_err() {
            return Ok(Err(Refusal::BadSignature));
        }
        let version: String = version.chars().take(40).collect();
        let greeting = Greeting {
            address: from,
            version: &version,
            protocol,
            clock_offset_ms: (time - Utc::now()).num_milliseconds(),
        };
        db::greeted(&ctx.db.pool, agent, greeting).await?;
        if last_event < number(row.events_received) {
            tracing::warn!(
                "agent {} was set back to an older copy: it knows events up to {last_event}, \
                 the server has {}",
                row.name,
                row.events_received
            );
        }
        let welcome = ServerMessage::Welcome {
            signature: own.sign(Purpose::Welcome, &signed),
            received: number(row.events_received),
        };
        let session = Self {
            ctx: ctx.clone(),
            agent,
            protocol,
            sent: None,
            blobs: BTreeMap::new(),
            named: HashSet::new(),
        };
        Ok(Ok((session, welcome)))
    }

    pub fn agent(&self) -> Uuid {
        self.agent
    }

    /// What changed since the agent was told last.
    pub async fn news(&mut self) -> Result<Vec<ServerMessage>, ApiError> {
        let mut news = Vec::new();
        let Some((signed, wanted)) = wanted::next(&self.ctx, self.agent, self.protocol).await?
        else {
            return Ok(news);
        };
        let version = wanted.state.version;
        if self.sent != Some(version) {
            self.sent = Some(version);
            self.named.extend(wanted.blobs.keys());
            self.blobs = wanted.blobs;
            news.push(ServerMessage::State(signed));
        }
        Ok(news)
    }

    /// Notes when the agent was heard last.
    pub async fn seen(&self, at: DateTime<Utc>) -> Result<(), ApiError> {
        Ok(db::seen(&self.ctx.db.pool, self.agent, at).await?)
    }

    /// An error ends the conversation; the agent begins a new one and says again what was not
    /// answered.
    pub async fn answer(&mut self, message: AgentMessage) -> Result<Vec<Answer>, ApiError> {
        match message {
            AgentMessage::Hello { .. } => Err(ApiError::bad_request("it said hello twice")),
            AgentMessage::NeedBlobs { sha256 } => self.find(sha256),
            AgentMessage::Report(report) => {
                self.note(report).await?;
                Ok(Vec::new())
            }
            AgentMessage::Events { events } => {
                let up_to = self.keep(events).await?;
                Ok(vec![Answer::Message(ServerMessage::Received { up_to })])
            }
            AgentMessage::CertificateRequest { site, csr } => {
                crate::certificates::requested(&self.ctx, self.agent, site, &csr).await?;
                Ok(Vec::new())
            }
        }
    }

    fn find(&self, wanted: Vec<Digest>) -> Result<Vec<Answer>, ApiError> {
        let mut found = Vec::new();
        for digest in wanted {
            match self.blobs.get(&digest) {
                Some(data) => found.push(Answer::Blob(data.clone())),
                // From the state before; a newer one is on its way.
                None if self.named.contains(&digest) => {}
                None => return Err(ApiError::bad_request("it asked for content of others")),
            }
        }
        Ok(found)
    }

    async fn note(&self, report: Report) -> Result<(), ApiError> {
        if report.sites.iter().any(|s| s.probed.is_some()) {
            // It says the same again in every report.
            let before = db::get(&self.ctx.db.pool, self.agent).await?;
            let before = before.and_then(|a| Report::deserialize(a.report).ok());
            let known: HashMap<Uuid, _> = before
                .iter()
                .flat_map(|r| r.sites.iter().map(|s| (s.site, s.probed)))
                .collect();
            let new = report.sites.iter().filter(|s| {
                s.probed.is_some() && known.get(&s.site).copied().flatten() != s.probed
            });
            let new: Vec<Uuid> = new.map(|s| s.site).collect();
            crate::web_addresses::probed(&self.ctx, self.agent, &new).await?;
        }
        let reported = Reported {
            applied: report.applied.map(|v| (v.epoch, v.counter)),
            may_serve: &report.may_serve,
            report: serde_json::to_value(&report)?,
        };
        Ok(db::reported(&self.ctx.db.pool, self.agent, reported).await?)
    }

    /// Stores events and returns the highest number among them.
    async fn keep(&self, events: Vec<Event>) -> Result<u64, ApiError> {
        if events.len() > MAX_EVENTS {
            return Err(ApiError::bad_request("it sent too many events at once"));
        }
        let mut rows = Vec::with_capacity(events.len());
        for e in &events {
            let number = i64::try_from(e.number)
                .ok()
                .filter(|n| (1..i64::MAX).contains(n))
                .ok_or_else(|| ApiError::bad_request("it sent an impossible event number"))?;
            rows.push(NewEvent {
                id: e.id,
                number,
                engagement_id: e.engagement,
                campaign_id: e.campaign,
                person_id: e.person,
                stage_id: e.stage,
                test: e.test,
                kind: match e.kind {
                    EventKind::Visited => "visited",
                    EventKind::Submitted => "submitted",
                    EventKind::Refused => "refused",
                    EventKind::Opened => "opened",
                    EventKind::Active => "active",
                    EventKind::AskedAgain => "asked_again",
                    EventKind::Finished => "finished",
                    EventKind::Scanned => "scanned",
                    EventKind::AttachmentOpened => "attachment_opened",
                    EventKind::AttachmentFollowed => "attachment_followed",
                },
                at: e.at,
                sealed: &e.sealed,
            });
        }
        let Some(last) = rows.iter().map(|r| r.number).max() else {
            return Ok(0);
        };
        agent_events::store(&self.ctx.db.pool, self.agent, last, &rows).await?;
        self.ctx.arrived.notify_one();
        Ok(number(last))
    }
}
