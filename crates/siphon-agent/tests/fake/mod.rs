//! A server that says exactly what a test wants, also what a real one never would.
#![allow(dead_code)]

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use futures_util::{SinkExt, StreamExt};
use siphon_agent::store::{Identity, Store};
use siphon_protocol::identity::{Nonce, Purpose, SigningKey, VerifyingKey, handshake};
use siphon_protocol::message::{AgentMessage, Report, ServerMessage};
use siphon_protocol::rules::{Field, Handling};
use siphon_protocol::state::{Blob, Campaign, Digest, Person, Site, Stage, Version, WantedState};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const PATIENCE: Duration = Duration::from_secs(10);

pub struct Fake {
    listener: TcpListener,
    pub key: SigningKey,
    pub agent: Uuid,
    agent_key: VerifyingKey,
}

impl Fake {
    /// Listens, and makes the store belong to an agent of this server.
    pub async fn new(store: &Store) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (key, own) = (SigningKey::generate(), SigningKey::generate());
        let agent = Uuid::new_v4();
        let agent_key = own.public();
        let identity = Identity {
            agent,
            server: format!("http://{}", listener.local_addr().unwrap()),
            server_key: key.public(),
            key: own,
            pin: None,
        };
        store.set_identity(&identity).unwrap();
        Self {
            listener,
            key,
            agent,
            agent_key,
        }
    }

    /// Waits for the agent and greets it. `received` as in `Welcome`.
    pub async fn accept(&self, received: u64) -> Talk {
        self.greet(received, true).await
    }

    async fn greet(&self, received: u64, check: bool) -> Talk {
        let tcp = tokio::time::timeout(PATIENCE, self.listener.accept());
        let (tcp, _) = tcp.await.expect("no agent came").unwrap();
        let socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let mut talk = Talk { socket };
        let ours = Nonce::random();
        let time = Utc::now();
        talk.say(&ServerMessage::Challenge { nonce: ours, time })
            .await;
        let AgentMessage::Hello {
            agent,
            nonce,
            signature,
            ..
        } = talk.hear().await
        else {
            panic!("no greeting");
        };
        assert_eq!(agent, self.agent);
        let signed = handshake(agent, &self.key.public(), &ours, &nonce);
        let proof = self.agent_key.verify(Purpose::Hello, &signed, &signature);
        assert!(proof.is_ok() || !check);
        talk.say(&ServerMessage::Welcome {
            signature: self.key.sign(Purpose::Welcome, &signed),
            received,
        })
        .await;
        talk
    }

    /// Like [`Self::accept`], for a server with another key than the agent knows.
    pub async fn accept_as_somebody_else(&self) -> Talk {
        self.greet(0, false).await
    }

    pub fn state(&self, counter: i64, campaigns: Vec<(Site, Campaign)>) -> WantedState {
        let version = Version { epoch: 1, counter };
        let mut state = WantedState::empty(self.agent, version);
        for (site, campaign) in campaigns {
            state.sites.push(site);
            state.campaigns.push(campaign);
        }
        state
    }
}

pub struct Talk {
    socket: WebSocketStream<TcpStream>,
}

impl Talk {
    pub async fn say(&mut self, message: &ServerMessage) {
        let text = serde_json::to_string(message).unwrap();
        self.socket.send(Message::text(text)).await.unwrap();
    }

    pub async fn state(&mut self, state: &WantedState, key: &SigningKey) {
        self.say(&ServerMessage::State(state.sign(key).unwrap()))
            .await;
    }

    pub async fn blob(&mut self, data: &[u8]) {
        self.socket
            .send(Message::binary(data.to_vec()))
            .await
            .unwrap();
    }

    /// The same over a slow line: so many parts, each after a pause.
    pub async fn slow_blob(&mut self, data: &[u8], parts: usize, pause: Duration) {
        let tcp = self.socket.get_mut();
        // One frame, whose length has eight bytes.
        tcp.write_all(&[0x82, 127]).await.unwrap();
        let length = data.len() as u64;
        tcp.write_all(&length.to_be_bytes()).await.unwrap();
        for part in data.chunks(data.len().div_ceil(parts)) {
            tokio::time::sleep(pause).await;
            tcp.write_all(part).await.unwrap();
        }
    }

    pub async fn hear(&mut self) -> AgentMessage {
        loop {
            let next = tokio::time::timeout(PATIENCE, self.socket.next());
            match next.await.expect("the agent says nothing") {
                Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).unwrap(),
                Some(Ok(_)) => {}
                other => panic!("the agent left: {other:?}"),
            }
        }
    }

    /// The hashes it asks for next.
    pub async fn asked(&mut self) -> Vec<Digest> {
        loop {
            if let AgentMessage::NeedBlobs { sha256 } = self.hear().await {
                return sha256;
            }
        }
    }

    /// The first report that fits. Fails when the agent asks for anything meanwhile.
    pub async fn report(&mut self, fits: impl Fn(&Report) -> bool) -> Report {
        loop {
            match self.hear().await {
                AgentMessage::Report(r) if fits(&r) => return r,
                AgentMessage::NeedBlobs { sha256 } => panic!("asked for {sha256:?}"),
                _ => {}
            }
        }
    }
}

pub fn field(name: &str, handling: Handling) -> Field {
    Field {
        name: name.into(),
        handling,
    }
}

/// A campaign with one page, on its own address, and the content it needs.
pub fn campaign(port: u16, page: &str, people: &[Person]) -> ((Site, Campaign), [Vec<u8>; 2]) {
    let site = Site {
        id: Uuid::new_v4(),
        host: "localhost".into(),
        port,
        tls: None,
        neutral: None,
    };
    let contents = [
        page.as_bytes().to_vec(),
        serde_json::to_vec(people).unwrap(),
    ];
    let now: DateTime<Utc> = Utc::now();
    let campaign = Campaign {
        id: Uuid::new_v4(),
        engagement: Uuid::new_v4(),
        site: site.id,
        public_key: siphon_protocol::seal::generate().1,
        serve: true,
        from: now - TimeDelta::days(1),
        until: now + TimeDelta::days(1),
        stages: vec![Stage {
            id: Uuid::new_v4(),
            slug: "start".into(),
            page: Blob::of(&contents[0]),
            again: None,
            fields: vec![field("answer", Handling::Keep)],
            rules: vec![],
        }],
        redirect: None,
        close_links: false,
        people: Blob::of(&contents[1]),
        visitors: None,
    };
    ((site, campaign), contents)
}
