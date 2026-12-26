//! The agents that are connected to this server at the moment, and the bell that rings when
//! something changed that they should know.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::campaigns::participants::Lists;
use crate::finished::FinishedPages;

/// The rhythm of a connection.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// An agent must say who it is in this time.
    pub greeting: Duration,
    /// How often the server asks whether the agent is still there.
    pub ping: Duration,
    /// After this time without any sign the agent counts as gone.
    pub silence: Duration,
    /// How often a connection looks for changes that nobody announced: time passes, and
    /// commands run outside the server.
    pub look: Duration,
    /// How long other news wait for pages that are being made. A stop never does.
    pub pages: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            greeting: Duration::from_secs(10),
            ping: Duration::from_secs(20),
            silence: Duration::from_secs(60),
            look: Duration::from_secs(15),
            pages: Duration::from_secs(5),
        }
    }
}

#[derive(Debug)]
struct Connected {
    /// Tells this connection from an older one of the same agent.
    number: u64,
    end: CancellationToken,
}

#[derive(Debug, Default)]
struct Connections {
    last: u64,
    agents: HashMap<Uuid, Connected>,
}

#[derive(Debug, Default)]
pub struct Hub {
    timing: Timing,
    connections: watch::Sender<Connections>,
    changes: watch::Sender<()>,
    /// What the agents have of scenarios, or will have soon.
    pub pages: FinishedPages,
    /// The same of the people in campaigns.
    pub people: Lists,
}

impl Hub {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            ..Default::default()
        }
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn online(&self, agent: Uuid) -> bool {
        self.connections.borrow().agents.contains_key(&agent)
    }

    /// To be called after every change that can alter what an agent should do or know.
    pub fn changed(&self) {
        self.changes.send_replace(());
    }

    /// Hears every later call of [`Hub::changed`].
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// The agent is online until the result is dropped. An older connection of it ends.
    pub fn connect(self: &Arc<Self>, agent: Uuid) -> Connection {
        let end = CancellationToken::new();
        let mut number = 0;
        self.connections.send_modify(|c| {
            c.last += 1;
            number = c.last;
            let new = Connected {
                number,
                end: end.clone(),
            };
            if let Some(old) = c.agents.insert(agent, new) {
                old.end.cancel();
            }
        });
        Connection {
            hub: self.clone(),
            agent,
            number,
            end,
        }
    }

    /// Ends all connections and waits until they are over.
    pub async fn close(&self) {
        for c in self.connections.borrow().agents.values() {
            c.end.cancel();
        }
        let mut connections = self.connections.subscribe();
        // Only fails when the hub is gone, and with it the connections.
        let _ = connections.wait_for(|c| c.agents.is_empty()).await;
    }
}

/// One agent that is connected.
pub struct Connection {
    hub: Arc<Hub>,
    agent: Uuid,
    number: u64,
    end: CancellationToken,
}

impl Connection {
    /// Returns when the agent has a newer connection, or the server stops.
    pub fn ended(&self) -> impl Future<Output = ()> + Send + 'static {
        self.end.clone().cancelled_owned()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.hub.connections.send_modify(|c| {
            if c.agents.get(&self.agent).map(|a| a.number) == Some(self.number) {
                c.agents.remove(&self.agent);
            }
        });
    }
}
