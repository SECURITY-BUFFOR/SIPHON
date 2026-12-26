//! The connection to the server: kept up without end, and what is said over it.

use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use chrono::Utc;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use siphon_protocol::identity::{Nonce, Purpose, handshake};
use siphon_protocol::message::{
    AgentMessage, Event, MAX_EVENTS, MAX_MESSAGE, PROTOCOL, ServerMessage,
};
use siphon_protocol::state::{Digest, SignedState};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::server::{self, Cause, Stream};
use crate::store::Identity;
use crate::{Shared, blocking};

/// For each step of the greeting.
const GREETING: Duration = Duration::from_secs(15);
/// The server asks every 20 seconds; after this time without any sign it is gone.
const SILENCE: Duration = Duration::from_secs(60);
const SENDING: Duration = Duration::from_secs(60);
/// Without news the server hears from the agent this often.
const REPORT: Duration = Duration::from_secs(30);
/// Largest page or list from the server.
const BLOB_MAX: usize = 64 * 1024 * 1024;
/// Hashes in one question.
const ASK_MAX: usize = 1000;

type Socket = WebSocketStream<Stream>;

/// Connects again and again; never returns.
pub async fn run(shared: Arc<Shared>, identity: Identity) {
    let (first, longest) = (*shared.options.retry.start(), *shared.options.retry.end());
    let mut wait = first;
    loop {
        let mut welcome = None;
        let cause = match once(&shared, &identity, &mut welcome).await {
            Ok(never) => match never {},
            Err(cause) => cause,
        };
        if welcome.is_some() {
            wait = first;
        }
        tracing::warn!("no connection to {}: {cause}", identity.server);
        shared.status.send_modify(|s| {
            s.connected_since = None;
            s.problem = Some(cause.to_string());
        });
        // Not all agents at the same moment after the server was away.
        let part = rand::thread_rng().gen_range(0.5..=1.0);
        sleep(wait.mul_f64(part)).await;
        wait = (wait * 2).min(longest);
    }
}

enum Never {}

async fn once(
    shared: &Arc<Shared>,
    identity: &Identity,
    welcome: &mut Option<Instant>,
) -> Result<Never, Cause> {
    let url = server::read_url(&identity.server)?;
    let stream = server::connect(&url, identity.pin.as_deref()).await?;
    let mut socket = open(&identity.server, stream).await?;
    greet(shared, identity, &mut socket).await?;
    let start = Instant::now();
    *welcome = Some(start);
    tracing::info!("connected to {}", identity.server);
    shared.status.send_modify(|s| {
        s.connected_since = Some(Utc::now());
        s.problem = None;
    });
    let (sink, mut stream) = socket.split();
    let (say, queue) = unbounded_channel();
    // Side by side: while the server sends something large, it does not read.
    let talk = Talk {
        shared,
        identity,
        say,
    };
    let ended = tokio::select! {
        ended = talk.listen(&mut stream) => ended,
        ended = send(sink, queue) => ended,
    };
    Err(match ended {
        Err(End::Because(cause)) => cause,
        Ok(()) | Err(End::Cut) => Cause::Cut(start.elapsed().as_secs()),
    })
}

/// Makes a WebSocket out of the connection.
async fn open(server: &str, stream: Stream) -> Result<Socket, Cause> {
    let address = format!("ws{}/api/agent/v1/connect", &server["http".len()..]);
    let config = WebSocketConfig::default()
        .max_message_size(Some(BLOB_MAX))
        .max_frame_size(Some(BLOB_MAX));
    let opening = tokio_tungstenite::client_async_with_config(address, stream, Some(config));
    match timeout(GREETING, opening).await {
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(tungstenite::Error::Http(answer))) => Err(no_socket(&answer)),
        // Such as an ordinary page instead of a WebSocket.
        Ok(Err(tungstenite::Error::Protocol(_))) => Err(Cause::NoWebSockets),
        Ok(Err(e)) => Err(Cause::Other(format!("SIPHON cannot be reached: {e}."))),
        Err(_) => Err(Cause::NoAnswer("SIPHON".into())),
    }
}

/// Why there is an ordinary answer instead of a WebSocket.
fn no_socket(answer: &http::Response<Option<Vec<u8>>>) -> Cause {
    let body = answer.body().as_deref().unwrap_or_default();
    let body: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    if let Some(detail) = body["detail"].as_str() {
        return Cause::Says(detail.into());
    }
    match answer.status().as_u16() {
        status @ (401 | 403 | 407) => Cause::RefusesAgents(status),
        status @ (404 | 300..=399) => Cause::NotSiphon(status),
        status @ 502..=504 => Cause::NothingBehind(status),
        status @ (429 | 500..) => Cause::Failing(status),
        _ => Cause::NoWebSockets,
    }
}

/// The next message of the greeting.
async fn next(socket: &mut Socket) -> Result<ServerMessage, Cause> {
    let read = async {
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(text))) => {
                    return serde_json::from_str(&text).map_err(|_| Cause::NotSiphon(101));
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Close(_))) => return Err(Cause::Ended),
                _ => return Err(Cause::Cut(0)),
            }
        }
    };
    let read = timeout(GREETING, read).await;
    read.map_err(|_| Cause::NoAnswer("SIPHON".into()))?
}

/// Both sides prove who they are.
async fn greet(shared: &Shared, identity: &Identity, socket: &mut Socket) -> Result<(), Cause> {
    let ServerMessage::Challenge { nonce: theirs, .. } = next(socket).await? else {
        return Err(Cause::NotSiphon(101));
    };
    let ours = Nonce::random();
    let signed = handshake(identity.agent, &identity.server_key, &theirs, &ours);
    let hello = AgentMessage::Hello {
        agent: identity.agent,
        protocol: PROTOCOL,
        version: crate::VERSION.into(),
        nonce: ours,
        time: Utc::now(),
        signature: identity.key.sign(Purpose::Hello, &signed),
        last_event: shared.store.last_number()?,
    };
    let text = serde_json::to_string(&hello).map_err(|e| anyhow!(e))?;
    let sent = timeout(GREETING, socket.send(Message::text(text))).await;
    if !matches!(sent, Ok(Ok(()))) {
        return Err(Cause::Cut(0));
    }
    match next(socket).await? {
        ServerMessage::Welcome { signature, .. } => {
            let key = &identity.server_key;
            key.verify(Purpose::Welcome, &signed, &signature)
                .map_err(|_| Cause::OtherServer)?;
            Ok(())
        }
        ServerMessage::Refused { reason } => Err(Cause::Refused(reason)),
        _ => Err(Cause::NotSiphon(101)),
    }
}

/// Why a conversation is over.
enum End {
    /// Without a goodbye.
    Cut,
    Because(Cause),
}

impl From<anyhow::Error> for End {
    fn from(e: anyhow::Error) -> Self {
        Self::Because(e.into())
    }
}

async fn send(
    mut sink: SplitSink<Socket, Message>,
    mut queue: UnboundedReceiver<Message>,
) -> Result<(), End> {
    while let Some(message) = queue.recv().await {
        match timeout(SENDING, sink.send(message)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) | Err(_) => return Err(End::Cut),
        }
    }
    Ok(())
}

struct Talk<'a> {
    shared: &'a Arc<Shared>,
    identity: &'a Identity,
    say: UnboundedSender<Message>,
}

impl Talk<'_> {
    fn say(&self, message: &AgentMessage) -> Result<(), End> {
        let text = serde_json::to_string(message).map_err(|e| anyhow!(e))?;
        self.say.send(Message::text(text)).map_err(|_| End::Cut)
    }

    async fn listen(
        &self,
        stream: &mut (impl StreamExt<Item = Result<Message, tungstenite::Error>> + Unpin),
    ) -> Result<(), End> {
        let shared = self.shared;
        let mut news = shared.news.subscribe();
        let mut events = shared.events.subscribe();
        news.mark_changed();
        events.mark_changed();
        let mut regular = interval(REPORT);
        regular.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = Instant::now();
        // The last number of the events that are on their way.
        let mut under_way = None;
        // When to ask again for pages that could not be stored.
        let mut again = None;
        self.ask()?;
        loop {
            tokio::select! {
                message = stream.next() => {
                    let Some(Ok(message)) = message else {
                        return Err(End::Cut);
                    };
                    heard = Instant::now();
                    match message {
                        Message::Text(text) => {
                            let message = serde_json::from_str(&text)
                                .map_err(|e| anyhow!("SIPHON sent something unknown: {e}"))?;
                            if let Some(up_to) = self.take(message).await?
                                && let Some(last) = under_way.filter(|last| up_to >= *last)
                            {
                                // Nothing goes that was not just sent and confirmed.
                                self.forget(last).await?;
                                under_way = self.deliver().await?;
                            }
                        }
                        Message::Binary(data) => {
                            if !self.take_blob(data.into()).await? {
                                let wait = *shared.options.retry.end();
                                again.get_or_insert_with(|| Instant::now() + wait);
                            }
                        }
                        Message::Close(_) => return Err(End::Because(Cause::Ended)),
                        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                    }
                }
                changed = news.changed() => {
                    changed.map_err(|_| End::Cut)?;
                    self.report().await?;
                }
                _ = regular.tick() => self.report().await?,
                changed = events.changed(), if under_way.is_none() => {
                    changed.map_err(|_| End::Cut)?;
                    under_way = self.deliver().await?;
                }
                () = sleep_until(again.unwrap_or(heard)), if again.is_some() => {
                    again = None;
                    self.ask()?;
                }
                () = sleep_until(heard + SILENCE) => return Err(End::Cut),
            }
        }
    }

    /// Follows a message. Returns up to which event the server has them now, if it says so.
    async fn take(&self, message: ServerMessage) -> Result<Option<u64>, End> {
        match message {
            ServerMessage::State(signed) => {
                self.apply(signed).await?;
                Ok(None)
            }
            ServerMessage::Received { up_to } => Ok(Some(up_to)),
            ServerMessage::Refused { reason } => Err(End::Because(Cause::Refused(reason))),
            ServerMessage::Challenge { .. } | ServerMessage::Welcome { .. } => {
                Err(anyhow!("SIPHON greeted twice").into())
            }
        }
    }

    async fn apply(&self, signed: SignedState) -> Result<(), End> {
        let (shared, key, agent) = (
            self.shared.clone(),
            self.identity.server_key,
            self.identity.agent,
        );
        let refused = blocking(move || shared.apply(&signed, &key, agent)).await?;
        if let Some(problem) = &refused {
            tracing::error!("a state from the server was not applied: {problem}");
        }
        self.shared.refused_state.send_replace(refused);
        self.ask()?;
        self.shared.changed();
        Ok(())
    }

    /// Asks for everything that is missing: pages, lists of people, and certificates for HTTPS.
    fn ask(&self) -> Result<(), End> {
        let current = self.shared.current();
        let missing: Vec<Digest> = current.missing().iter().copied().collect();
        for part in missing.chunks(ASK_MAX) {
            let sha256 = part.to_vec();
            self.say(&AgentMessage::NeedBlobs { sha256 })?;
        }
        for (site, csr) in current.requests() {
            let ask = AgentMessage::CertificateRequest {
                site: *site,
                csr: csr.clone(),
            };
            self.say(&ask)?;
        }
        Ok(())
    }

    /// Returns `false` when it could not be stored.
    async fn take_blob(&self, data: Vec<u8>) -> Result<bool, End> {
        let shared = self.shared.clone();
        Ok(blocking(move || Ok(shared.add_blob(&data))).await?)
    }

    async fn report(&self) -> Result<(), End> {
        let shared = self.shared.clone();
        let report = blocking(move || shared.report()).await?;
        self.say(&AgentMessage::Report(report))
    }

    /// Deletes what the server confirmed.
    async fn forget(&self, up_to: u64) -> Result<(), End> {
        let shared = self.shared.clone();
        blocking(move || shared.forget_events(up_to)).await?;
        Ok(())
    }

    /// Sends the next events. Returns the number of the last one, if there are any.
    async fn deliver(&self) -> Result<Option<u64>, End> {
        let shared = self.shared.clone();
        let mut events = blocking(move || shared.store.undelivered(MAX_EVENTS)).await?;
        events.truncate(fitting(&events));
        let last = events.last().map(|e| e.number);
        if last.is_some() {
            self.say(&AgentMessage::Events { events })?;
        }
        Ok(last)
    }
}

/// How many of the events fit into one message; at least one.
fn fitting(events: &[Event]) -> usize {
    let mut size = 0;
    let fitting = events.iter().take_while(|e| {
        // Base64, and everything around it.
        size += e.sealed.len() * 4 / 3 + 1000;
        size < MAX_MESSAGE / 2
    });
    fitting.count().max(1)
}

#[cfg(test)]
mod tests {
    use siphon_protocol::message::EventKind;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn large_events_go_in_several_messages() {
        let event = |size: usize| Event {
            number: 1,
            id: Uuid::new_v4(),
            engagement: Uuid::new_v4(),
            campaign: Uuid::new_v4(),
            person: Uuid::new_v4(),
            test: false,
            kind: EventKind::Submitted,
            stage: Uuid::new_v4(),
            at: Utc::now(),
            sealed: vec![0; size],
        };
        assert_eq!(fitting(&vec![event(100); MAX_EVENTS]), MAX_EVENTS);
        let large = vec![event(300_000); MAX_EVENTS];
        let fits = fitting(&large);
        assert!(fits > 1);
        let events = large[..fits].to_vec();
        let text = serde_json::to_string(&AgentMessage::Events { events }).unwrap();
        assert!(text.len() < MAX_MESSAGE);
        assert_eq!(fitting(&[event(MAX_MESSAGE)]), 1);
    }
}
