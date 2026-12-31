//! An agent that does exactly what a test tells it, over a real connection.

use std::net::SocketAddr;
use std::time::Duration;

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use siphon_core::agents;
use siphon_protocol::identity::{Nonce, Purpose, SigningKey, VerifyingKey, handshake};
use siphon_protocol::message::{AgentMessage, PROTOCOL, ServerMessage};
use siphon_protocol::state::{SignedState, WantedState};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

use super::TestApp;

/// How long a test waits for something that should happen soon. All tests of a program share one
/// process, and with it the turn for making a backup.
pub const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, PartialEq)]
pub enum Heard {
    Message(ServerMessage),
    Blob(Vec<u8>),
    /// The connection is over.
    End,
}

pub struct Scripted {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    server: VerifyingKey,
    /// What the server wants to be signed.
    pub challenge: Nonce,
}

impl Scripted {
    /// Connected, but not greeted yet.
    pub async fn open(app: &TestApp, addr: SocketAddr) -> Self {
        let url = format!("ws://{addr}/api/agent/v1/connect");
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let server = agents::server_key(&app.ctx).await.unwrap().public();
        let mut new = Self {
            socket,
            server,
            challenge: Nonce::random(),
        };
        match new.hear().await {
            Heard::Message(ServerMessage::Challenge { nonce, .. }) => new.challenge = nonce,
            other => panic!("no challenge: {other:?}"),
        }
        new
    }

    /// The greeting an honest agent would send now.
    pub fn hello(&self, agent: Uuid, key: &SigningKey) -> (AgentMessage, Nonce) {
        let nonce = Nonce::random();
        let signed = handshake(agent, &self.server, &self.challenge, &nonce);
        let hello = AgentMessage::Hello {
            agent,
            protocol: PROTOCOL,
            version: "9.9.9".into(),
            nonce,
            time: Utc::now(),
            signature: key.sign(Purpose::Hello, &signed),
            last_event: 0,
        };
        (hello, nonce)
    }

    /// Connected and accepted. Returns also the last event the server has.
    pub async fn connect(
        app: &TestApp,
        addr: SocketAddr,
        agent: Uuid,
        key: &SigningKey,
    ) -> (Self, u64) {
        Self::greeted(app, addr, agent, key, PROTOCOL).await
    }

    /// Like [`Self::connect`], as an older program.
    pub async fn connect_as(
        app: &TestApp,
        addr: SocketAddr,
        agent: Uuid,
        key: &SigningKey,
        number: u16,
    ) -> Self {
        Self::greeted(app, addr, agent, key, number).await.0
    }

    async fn greeted(
        app: &TestApp,
        addr: SocketAddr,
        agent: Uuid,
        key: &SigningKey,
        number: u16,
    ) -> (Self, u64) {
        let mut new = Self::open(app, addr).await;
        let (mut hello, nonce) = new.hello(agent, key);
        if let AgentMessage::Hello { protocol, .. } = &mut hello {
            *protocol = number;
        }
        new.say(&hello).await;
        let Heard::Message(ServerMessage::Welcome {
            signature,
            received,
        }) = new.hear().await
        else {
            panic!("not welcome");
        };
        let signed = handshake(agent, &new.server, &new.challenge, &nonce);
        new.server
            .verify(Purpose::Welcome, &signed, &signature)
            .unwrap();
        (new, received)
    }

    pub async fn say(&mut self, message: &AgentMessage) {
        self.say_text(&serde_json::to_string(message).unwrap())
            .await;
    }

    pub async fn say_text(&mut self, text: &str) {
        self.socket.send(Message::text(text)).await.unwrap();
    }

    pub async fn hear(&mut self) -> Heard {
        loop {
            let next = tokio::time::timeout(PATIENCE, self.socket.next());
            match next.await.expect("the server says nothing") {
                Some(Ok(Message::Text(text))) => {
                    return Heard::Message(serde_json::from_str(&text).unwrap());
                }
                Some(Ok(Message::Binary(data))) => return Heard::Blob(data.to_vec()),
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
                Some(Ok(Message::Close(_)) | Err(_)) | None => return Heard::End,
            }
        }
    }

    /// Whatever still comes, until the connection is over.
    pub async fn until_end(&mut self) {
        while self.hear().await != Heard::End {}
    }

    /// Reads for a while, as every agent does all the time; so pings are answered.
    pub async fn listen_for(&mut self, time: Duration) {
        let read = async { while let Some(Ok(_)) = self.socket.next().await {} };
        let _ = tokio::time::timeout(time, read).await;
    }

    /// Checks a state as an agent does it.
    pub fn open_state(&self, state: SignedState, agent: Uuid) -> WantedState {
        state.open(&self.server, agent).unwrap()
    }

    /// The next state, checked as an agent does it.
    pub async fn state(&mut self, agent: Uuid) -> WantedState {
        loop {
            match self.hear().await {
                Heard::Message(ServerMessage::State(s)) => {
                    return s.open(&self.server, agent).unwrap();
                }
                Heard::End => panic!("the connection ended"),
                _ => {}
            }
        }
    }
}

/// Waits until `check` is true.
pub async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let start = std::time::Instant::now();
    while !check().await {
        assert!(start.elapsed() < PATIENCE, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
