//! What people do on the pages of a campaign, as its agent delivers it.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use siphon_core::campaigns::participants;
use siphon_core::results;
use siphon_db::agent_events::{self, NewEvent};
use siphon_db::sqlx;
use siphon_protocol::message::Details;
use siphon_protocol::seal::{self, PublicKey};
use uuid::Uuid;

use super::ready::{World, text};
use super::scripted::eventually;

pub const BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0";

/// Something a person did.
#[derive(Clone, Debug)]
pub struct Did {
    pub id: Uuid,
    pub kind: &'static str,
    pub person: Uuid,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    pub test: bool,
    pub ip: String,
    pub program: String,
    /// It asked only for the head of the page.
    pub head: bool,
    /// Names and values in the form.
    pub typed: Vec<(String, Option<String>)>,
}

impl Did {
    pub fn new(kind: &'static str, person: Uuid, stage: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            person,
            stage,
            at: Utc::now(),
            test: false,
            ip: "198.51.100.7".into(),
            program: BROWSER.into(),
            head: false,
            typed: Vec::new(),
        }
    }

    pub fn typed(person: Uuid, stage: Uuid, typed: &[(&str, &str)]) -> Self {
        let typed = typed
            .iter()
            .map(|(n, v)| (n.to_string(), Some(v.to_string())));
        Self {
            typed: typed.collect(),
            ..Self::new("submitted", person, stage)
        }
    }

    /// Sealed as the agent does it.
    pub fn sealed(&self, to: &PublicKey) -> Vec<u8> {
        let details = Details {
            ip: self.ip.clone(),
            user_agent: self.program.clone(),
            fields: self.typed.clone(),
            head: self.head,
        };
        let details = serde_json::to_vec(&details).unwrap();
        seal::seal(to, self.id.as_bytes(), &details).unwrap()
    }
}

impl World {
    pub fn campaign_id(&self) -> Uuid {
        self.campaign.rsplit('/').next().unwrap().parse().unwrap()
    }

    /// The participations by the address of the person.
    pub async fn everybody(&self) -> BTreeMap<String, Uuid> {
        let all = participants::of(&self.app.ctx, self.campaign_id()).await;
        let all = all.unwrap().into_iter();
        all.map(|(id, p)| (p.person.email, id)).collect()
    }

    /// The pages of the campaign, in their order.
    pub async fn pages(&mut self) -> Vec<Uuid> {
        let (_, copy) = self.operator.get(&self.copy).await;
        let pages = copy["stages"].as_array().unwrap().iter();
        pages.map(|p| text(&p["id"]).parse().unwrap()).collect()
    }

    pub async fn public_key(&self) -> PublicKey {
        let key: Vec<u8> = sqlx::query_scalar("SELECT public_key FROM engagements WHERE id = $1")
            .bind(self.engagement)
            .fetch_one(&self.app.ctx.db.pool)
            .await
            .unwrap();
        PublicKey::from_bytes(&key).unwrap()
    }

    /// Stores it as if the agent had just delivered it.
    pub async fn deliver(&self, all: &[Did]) {
        let key = self.public_key().await;
        let sealed: Vec<Vec<u8>> = all.iter().map(|d| d.sealed(&key)).collect();
        let parts: Vec<(&Did, &[u8])> = all.iter().zip(sealed.iter().map(Vec::as_slice)).collect();
        self.deliver_sealed(self.agent, &parts).await;
    }

    pub async fn deliver_sealed(&self, agent: Uuid, all: &[(&Did, &[u8])]) {
        let last = self
            .number("SELECT COALESCE(max(number), 0) FROM agent_events")
            .await;
        let events: Vec<NewEvent> = all
            .iter()
            .zip(last + 1..)
            .map(|((d, sealed), number)| NewEvent {
                id: d.id,
                number,
                engagement_id: self.engagement,
                campaign_id: self.campaign_id(),
                person_id: d.person,
                stage_id: d.stage,
                test: d.test,
                kind: d.kind,
                at: d.at,
                sealed,
            })
            .collect();
        let last = last + all.len() as i64;
        agent_events::store(&self.app.ctx.db.pool, agent, last, &events)
            .await
            .unwrap();
    }
}

/// A started campaign that its agent has, with Anna and one more person.
pub struct Started {
    pub w: World,
    pub anna: Uuid,
    pub second: Uuid,
    pub questions: Uuid,
    pub sign_in: Uuid,
}

impl Started {
    pub async fn new() -> Self {
        Self::of(World::started(1).await).await
    }

    pub async fn of(mut w: World) -> Self {
        eventually("the agent has the campaign", async || {
            w.number("SELECT count(*) FROM campaign_agents").await == 1
        })
        .await;
        let everybody = w.everybody().await;
        let pages = w.pages().await;
        Self {
            anna: everybody["anna@acme.com"],
            second: everybody["p1@acme.com"],
            questions: pages[0],
            sign_in: pages[1],
            w,
        }
    }

    pub async fn open(&self) -> usize {
        results::open_events(&self.w.app.ctx).await.unwrap()
    }

    pub fn signs_in(&self, person: Uuid, password: &str) -> Did {
        let username = if person == self.anna {
            "akowalska"
        } else {
            "pnowak"
        };
        let typed = [("username", username), ("password", password)];
        Did::typed(person, self.sign_in, &typed)
    }

    pub async fn verified(&self) -> results::Verified {
        results::verify(&self.w.app.ctx).await.unwrap()
    }
}
