//! The people of a campaign, as they were known at its start. From then on nothing that happens to
//! a list changes them.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use siphon_db::campaigns as db;
use siphon_protocol::link::Token;
use siphon_protocol::state::{Blob, Person as Shown};
use tokio::time::Instant;
use uuid::Uuid;

use super::Campaign;
use crate::finished::Content;
use crate::people::Person;
use crate::scenarios::aside;
use crate::{ApiError, AppContext, preview};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Participant {
    /// Of the personal link.
    #[serde(with = "as_text")]
    token: Token,
    pub person: Person,
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    use siphon_protocol::link::Token;

    pub fn serialize<S: Serializer>(token: &Token, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(token)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Token, D::Error> {
        let text = String::deserialize(d)?;
        Token::parse(&text).ok_or_else(|| D::Error::custom("this is no token"))
    }
}

impl Participant {
    pub fn token(&self) -> &Token {
        &self.token
    }
}

/// What is kept of people from the start of a campaign on: everybody gets their own link.
pub async fn sealed(
    ctx: &AppContext,
    people: Vec<(Uuid, Person)>,
) -> Result<Vec<(Uuid, Vec<u8>)>, ApiError> {
    let ctx = ctx.clone();
    aside(move || {
        let seal = |(id, person)| {
            let token = Token::random();
            Ok((id, ctx.cipher.enc_json(&Participant { token, person })?))
        };
        people.into_iter().map(seal).collect()
    })
    .await?
}

/// Everybody by the id of their participation, always in the same order. One damaged person must
/// not keep the others from being served, so they are left out.
pub async fn of(ctx: &AppContext, campaign: Uuid) -> Result<Vec<(Uuid, Participant)>, ApiError> {
    let rows = db::participations(&ctx.db.pool, campaign).await?;
    let ctx = ctx.clone();
    aside(move || {
        let open = |(id, data): (Uuid, Vec<u8>)| match ctx.cipher.dec_json(&data) {
            Ok(participant) => Some((id, participant)),
            Err(e) => {
                tracing::error!("participation {id} is damaged, so its link leads nowhere: {e}");
                None
            }
        };
        rows.into_iter().filter_map(open).collect()
    })
    .await
}

/// Who takes part with this id.
pub async fn person(ctx: &AppContext, participation: Uuid) -> Result<Person, ApiError> {
    let data = db::participation(&ctx.db.pool, participation).await?;
    let data = data.ok_or_else(ApiError::not_found)?;
    Ok(ctx.cipher.dec_json::<Participant>(&data)?.person)
}

/// The token of the link with which operators try a campaign out.
pub(crate) fn test_token(ctx: &AppContext, c: &Campaign) -> Result<Token, ApiError> {
    let token = ctx.cipher.dec_bytes(&c.test_token)?;
    let token = token.try_into();
    let damaged = |_| ApiError::internal(format!("the test link of campaign {} is damaged", c.id));
    Ok(Token::from_bytes(token.map_err(damaged)?))
}

// ---- for agents ----

/// Agents take a new list in this time. Then it is held only by those who did.
const HANDED_OVER: Duration = Duration::from_secs(60);
/// After this time it is tried again, because the reason may be gone.
const TRIED_AGAIN: Duration = Duration::from_secs(60);

/// Everything that a list depends on: nobody comes later, and nothing about them changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    campaign: Uuid,
    started_at: DateTime<Utc>,
    /// What the pages show of people.
    names: BTreeSet<String>,
}

#[derive(Clone, Debug)]
enum Known {
    Making(Instant),
    /// Gone when no agent has it any more.
    Made(Blob, Weak<[u8]>),
    Failed(Instant),
}

/// Lists for agents, each made once for all of them.
#[derive(Debug, Default)]
pub struct Lists(Mutex<HashMap<Key, Known>>);

impl Lists {
    fn known(&self) -> MutexGuard<'_, HashMap<Key, Known>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What an agent can be told about the people of a campaign at the moment.
pub(crate) enum List {
    Ready(Content),
    /// It is in work since then. Afterwards [`crate::agents::hub::Hub::changed`] is called.
    Making(Instant),
    Failed,
}

fn content(people: &[Shown]) -> Result<Content, ApiError> {
    let list = serde_json::to_vec(people)?;
    Ok((Blob::of(&list), list.into()))
}

/// Who tries a campaign out. The names are made up.
fn tester(ctx: &AppContext, c: &Campaign) -> Result<Shown, ApiError> {
    Ok(Shown {
        id: c.id,
        token: test_token(ctx, c)?.hash(),
        test: true,
        values: preview::sample(),
    })
}

/// The list with nobody but the one who tries it out.
pub(crate) fn only_tester(ctx: &AppContext, c: &Campaign) -> Result<Content, ApiError> {
    content(&[tester(ctx, c)?])
}

/// Everybody whose link leads anywhere, with nothing but `names`. If the list is not there yet,
/// this begins to make it.
pub(crate) fn list(
    ctx: &AppContext,
    c: &Campaign,
    names: BTreeSet<String>,
) -> Result<List, ApiError> {
    let Some(started_at) = c.started_at else {
        return Ok(List::Ready(only_tester(ctx, c)?));
    };
    let key = Key {
        campaign: c.id,
        started_at,
        names,
    };
    let mut known = ctx.agents.people.known();
    match known.get(&key) {
        Some(Known::Making(since)) => return Ok(List::Making(*since)),
        Some(Known::Failed(at)) if at.elapsed() < TRIED_AGAIN => return Ok(List::Failed),
        Some(Known::Made(blob, data)) => {
            if let Some(data) = data.upgrade() {
                return Ok(List::Ready((*blob, data)));
            }
        }
        _ => {}
    }
    known.retain(|_, known| match known {
        Known::Making(_) => true,
        Known::Made(_, data) => data.strong_count() > 0,
        Known::Failed(at) => at.elapsed() < TRIED_AGAIN,
    });
    let since = Instant::now();
    known.insert(key.clone(), Known::Making(since));
    drop(known);
    tokio::spawn(work(ctx.clone(), c.clone(), key));
    Ok(List::Making(since))
}

/// Says how it ended, however that was.
struct InWork {
    ctx: AppContext,
    key: Key,
    end: Known,
}

impl Drop for InWork {
    fn drop(&mut self) {
        let mut known = self.ctx.agents.people.known();
        known.insert(self.key.clone(), self.end.clone());
        drop(known);
        self.ctx.agents.changed();
    }
}

async fn make(ctx: &AppContext, c: &Campaign, key: &Key) -> Result<Content, ApiError> {
    let everybody = of(ctx, c.id).await?;
    let (tester, names) = (tester(ctx, c)?, key.names.clone());
    aside(move || {
        let shown = |(id, p): (Uuid, Participant)| {
            let value = |name: &String| Some((name.clone(), p.person.value(name)?));
            Shown {
                id,
                token: p.token.hash(),
                test: false,
                values: names.iter().filter_map(value).collect(),
            }
        };
        let people = everybody.into_iter().map(shown);
        content(&people.chain([tester]).collect::<Vec<_>>())
    })
    .await?
}

async fn work(ctx: AppContext, c: Campaign, key: Key) {
    let mut in_work = InWork {
        ctx,
        key,
        end: Known::Failed(Instant::now()),
    };
    let made = make(&in_work.ctx, &c, &in_work.key).await;
    match &made {
        Ok((blob, data)) => in_work.end = Known::Made(*blob, Arc::downgrade(data)),
        Err(e) => {
            in_work.end = Known::Failed(Instant::now());
            tracing::error!("campaign {} has no list of people: {}", c.id, e.message());
        }
    }
    drop(in_work);
    if let Ok(held) = made {
        tokio::time::sleep(HANDED_OVER).await;
        drop(held);
    }
}
