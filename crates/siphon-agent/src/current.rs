//! What the agent serves at the moment: the state it follows and the content for it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::sync::Arc;

use anyhow::Result;
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use rustls::sign::CertifiedKey;
use siphon_protocol::link::TokenHash;
use siphon_protocol::state::{
    Blob, Campaign, Digest, Neutral, Person, Site, Stage, Tls, Version, WantedState,
};
use siphon_protocol::visitors::Ranges;
use uuid::Uuid;

use crate::store::{OldLinks, Store};
use crate::template::Template;
use crate::tls;

/// A reason people read, from an error that explains itself.
fn problem(e: &anyhow::Error) -> String {
    format!("{e}.")
}

pub struct Page {
    pub stage: Stage,
    pub page: Template,
    /// With a place for the message of a rule.
    pub again: Option<Template>,
}

/// The pages and people of a campaign.
pub struct Content {
    pub stages: Vec<Page>,
    pub people: HashMap<TokenHash, Person>,
    /// The list it was made from.
    list: Blob,
}

impl Content {
    fn is_for(&self, c: &Campaign) -> bool {
        self.list == c.people && self.stages.iter().map(|p| &p.stage).eq(&c.stages)
    }

    /// `None` when something is not there yet.
    fn load(store: &Store, c: &Campaign) -> Result<Option<Self>> {
        let mut stages = Vec::with_capacity(c.stages.len());
        for stage in &c.stages {
            let Some(page) = store.blob(&stage.page.sha256)? else {
                return Ok(None);
            };
            let again = match &stage.again {
                Some(blob) => match store.blob(&blob.sha256)? {
                    Some(page) => Some(Template::new(page)),
                    None => return Ok(None),
                },
                None => None,
            };
            stages.push(Page {
                stage: stage.clone(),
                page: Template::new(page),
                again,
            });
        }
        let Some(list) = store.blob(&c.people.sha256)? else {
            return Ok(None);
        };
        let people: Vec<Person> = serde_json::from_slice(&list)?;
        Ok(Some(Self {
            stages,
            people: people.into_iter().map(|p| (p.token, p)).collect(),
            list: c.people,
        }))
    }
}

/// What a site gives to strangers.
pub enum Shown {
    Page(Template),
    Answer {
        status: StatusCode,
        headers: HeaderMap,
        body: Bytes,
    },
}

/// The same with what it was made from.
struct ForStrangers {
    from: Neutral,
    shown: Shown,
}

impl ForStrangers {
    /// `None` when something is not here yet, or when it goes elsewhere.
    fn load(store: &Store, from: &Neutral) -> Result<Option<Self>> {
        let Some(blob) = from.blob() else {
            return Ok(None);
        };
        let Some(data) = store.blob(&blob.sha256)? else {
            return Ok(None);
        };
        let shown = match from {
            Neutral::Answer {
                status, headers, ..
            } => {
                let mut all = HeaderMap::with_capacity(headers.len());
                for (name, value) in headers {
                    let name = HeaderName::from_bytes(name.as_bytes())?;
                    all.append(name, HeaderValue::from_str(value)?);
                }
                Shown::Answer {
                    status: StatusCode::from_u16(*status)?,
                    headers: all,
                    body: data.into(),
                }
            }
            _ => Shown::Page(Template::new(data)),
        };
        let from = from.clone();
        Ok(Some(Self { from, shown }))
    }
}

#[derive(Default)]
pub struct Current {
    /// `None` until the server sent the first one.
    pub state: Option<WantedState>,
    contents: HashMap<Uuid, Arc<Content>>,
    /// By site.
    neutral: HashMap<Uuid, Arc<ForStrangers>>,
    /// From where people may come, by the name of the list.
    visitors: HashMap<Digest, Arc<Ranges>>,
    missing: BTreeSet<Digest>,
    /// Those of campaigns that are over.
    old_links: Arc<OldLinks>,
    /// What each site answers HTTPS with.
    certificates: HashMap<Uuid, Arc<CertifiedKey>>,
    /// Signing requests to send to the server, by site.
    requests: Vec<(Uuid, Vec<u8>)>,
    /// Why a site cannot answer HTTPS yet.
    problems: BTreeMap<Uuid, String>,
}

impl Current {
    /// Before the first state, on a machine that served campaigns before.
    pub fn after(old_links: OldLinks) -> Self {
        Self {
            old_links: Arc::new(old_links),
            ..Self::default()
        }
    }

    /// Those from before, and those of campaigns that are over with `state`.
    fn old_links(&self, state: &WantedState) -> Arc<OldLinks> {
        let before = self.state.iter().flat_map(|s| &s.campaigns);
        let ended = before.filter(|c| state.campaigns.iter().all(|now| now.id != c.id));
        let ended: Vec<&Campaign> = ended.collect();
        let is_there = |site: &Uuid| state.sites.iter().any(|s| s.id == *site);
        if ended.is_empty() && self.old_links.keys().all(is_there) {
            return self.old_links.clone();
        }
        let mut links = OldLinks::clone(&self.old_links);
        for c in ended {
            if let Some(content) = self.contents.get(&c.id) {
                let tokens = content.people.keys().copied();
                links.entry(c.site).or_default().extend(tokens);
            }
        }
        links.retain(|site, _| is_there(site));
        Arc::new(links)
    }

    /// Takes up a state. What it stops is stopped, even if content for something else is not here
    /// yet. Until changed pages have arrived, a campaign goes on with those it had (`before`).
    pub fn new(state: WantedState, store: &Store, before: &Current) -> Self {
        let mut contents = HashMap::new();
        for c in &state.campaigns {
            let old = before.contents.get(&c.id);
            if let Some(same) = old.filter(|old| old.is_for(c)) {
                contents.insert(c.id, same.clone());
                continue;
            }
            match Content::load(store, c) {
                Ok(Some(new)) => {
                    contents.insert(c.id, Arc::new(new));
                    continue;
                }
                Ok(None) => {}
                Err(e) => tracing::error!("the content of campaign {} is damaged: {e:#}", c.id),
            }
            if let Some(old) = old {
                contents.insert(c.id, old.clone());
            }
        }
        let neutral = state.sites.iter().filter_map(|site| {
            let wanted = site.neutral.as_ref().filter(|n| n.blob().is_some())?;
            let old = before.neutral.get(&site.id);
            if let Some(same) = old.filter(|old| old.from == *wanted) {
                return Some((site.id, same.clone()));
            }
            let new = ForStrangers::load(store, wanted).unwrap_or_else(|e| {
                tracing::error!("what strangers get at {} is damaged: {e:#}", site.host);
                None
            });
            Some((site.id, new.map(Arc::new).or_else(|| old.cloned())?))
        });
        // An older list is no help here: it could let somebody in whom the new one keeps out.
        let lists = state.campaigns.iter().filter_map(|c| c.visitors);
        let visitors = lists.filter_map(|list| {
            if let Some(same) = before.visitors.get(&list.sha256) {
                return Some((list.sha256, same.clone()));
            }
            let data = store.blob(&list.sha256).unwrap_or_else(|e| {
                tracing::error!("the list of allowed visitors cannot be read: {e:#}");
                None
            })?;
            let ranges = Ranges::from_bytes(&data);
            if ranges.is_none() {
                tracing::error!("the list of allowed visitors is damaged, so nobody gets in");
            }
            Some((list.sha256, Arc::new(ranges?)))
        });
        let (neutral, visitors) = (neutral.collect(), visitors.collect());
        // Only now: what turned out to be damaged is missing, too.
        let mut missing = BTreeSet::new();
        for blob in state.blobs() {
            let here = store.has_blob(&blob.sha256).unwrap_or_else(|e| {
                tracing::error!("the agent's folder cannot be read: {e:#}");
                false
            });
            if !here {
                missing.insert(blob.sha256);
            }
        }
        let mut now = Self {
            neutral,
            visitors,
            contents,
            missing,
            old_links: before.old_links(&state),
            ..Self::default()
        };
        now.read_certificates(&state, store);
        now.state = Some(state);
        now
    }

    pub fn version(&self) -> Option<Version> {
        self.state.as_ref().map(|s| s.version)
    }

    /// Makes every certificate ready for its port, and notes what has to be asked for. A site
    /// whose certificate is missing or does not fit its key answers nothing until it is there.
    fn read_certificates(&mut self, state: &WantedState, store: &Store) {
        for site in &state.sites {
            let Some(kind) = &site.tls else { continue };
            let ready = match kind {
                Tls::Own { chain, key } => tls::read(chain, key),
                Tls::Issued { chain } => match self.issued(site, chain.as_deref(), store) {
                    Ok(ready) => ready,
                    Err(e) => Err(e),
                },
            };
            match ready {
                Ok(ready) => {
                    self.certificates.insert(site.id, Arc::new(ready));
                }
                Err(e) => {
                    tracing::warn!("no HTTPS for {}: {e:#}", site.host);
                    self.problems.insert(site.id, problem(&e));
                }
            }
        }
    }

    /// A certificate from SIPHON for the key this machine made. Asks for one when it is not here
    /// or was made for another key.
    fn issued(
        &mut self,
        site: &Site,
        chain: Option<&str>,
        store: &Store,
    ) -> Result<Result<CertifiedKey>> {
        let key = match store.key(site.id)? {
            Some(key) => key,
            None => store.keep_key(site.id, &tls::new_key()?)?,
        };
        if let Some(chain) = chain {
            match tls::read(chain, &key) {
                Ok(ready) => return Ok(Ok(ready)),
                // Such as after this machine was set up again: the key here is a newer one.
                Err(e) => tracing::warn!("the certificate for {} does not fit: {e:#}", site.host),
            }
        }
        self.requests
            .push((site.id, tls::request(&key, &site.host)?));
        Ok(Err(anyhow::anyhow!("Its certificate is not here yet")))
    }

    pub fn content(&self, campaign: Uuid) -> Option<&Arc<Content>> {
        self.contents.get(&campaign)
    }

    /// Whether somebody was given this link, also when it does not count now. `None` when nobody can
    /// say: without a campaign here, or as long as something for one is missing.
    pub fn was_given(&self, site: &Site, link: &TokenHash) -> Option<bool> {
        let old = self.old_links.get(&site.id);
        if old.is_some_and(|links| links.contains(link)) {
            return Some(true);
        }
        let all = &self.state.as_ref()?.campaigns;
        let here: Vec<&Campaign> = all.iter().filter(|c| c.site == site.id).collect();
        let content = |c: &&Campaign| self.contents.get(&c.id);
        let mut contents = here.iter().filter_map(content);
        if contents.any(|c| c.people.contains_key(link)) {
            return Some(true);
        }
        (!here.is_empty() && here.iter().all(|c| self.is_complete(c))).then_some(false)
    }

    /// What those get who have no valid link here, if it is something of its own. Until a new one has
    /// arrived, it is the one before.
    pub fn neutral(&self, site: Uuid) -> Option<&Shown> {
        self.neutral.get(&site).map(|n| &n.shown)
    }

    /// Whether that is here, in its newest form, or is not needed.
    pub fn has_neutral(&self, site: &Site) -> bool {
        let Some(wanted) = site.neutral.as_ref().filter(|n| n.blob().is_some()) else {
            return true;
        };
        self.neutral
            .get(&site.id)
            .is_some_and(|n| n.from == *wanted)
    }

    /// Whether everything of this campaign is here, in its newest form.
    pub fn is_complete(&self, c: &Campaign) -> bool {
        self.contents.get(&c.id).is_some_and(|have| have.is_for(c))
            && c.visitors
                .is_none_or(|list| self.visitors.contains_key(&list.sha256))
    }

    /// Whether people may open the pages from this address; `None` when nobody can say yet.
    pub fn lets_in(&self, c: &Campaign, from: IpAddr) -> Option<bool> {
        let Some(list) = c.visitors else {
            return Some(true);
        };
        Some(self.visitors.get(&list.sha256)?.contains(from))
    }

    /// What must still come from the server.
    pub fn missing(&self) -> &BTreeSet<Digest> {
        &self.missing
    }

    /// What a site answers HTTPS with, if it can.
    pub fn certificate(&self, site: Uuid) -> Option<&Arc<CertifiedKey>> {
        self.certificates.get(&site)
    }

    /// Why a site cannot answer HTTPS.
    pub fn certificate_problem(&self, site: Uuid) -> String {
        let problem = self.problems.get(&site).cloned();
        problem.unwrap_or_else(|| "Its certificate is not here yet.".into())
    }

    /// The signing requests the server has not answered yet.
    pub fn requests(&self) -> &[(Uuid, Vec<u8>)] {
        &self.requests
    }
}
