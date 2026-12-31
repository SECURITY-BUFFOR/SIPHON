//! What the agent serves at the moment: the state it follows and the content for it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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

use crate::store::{MadeFrom, OldLinks, Older, Store};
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

/// Pages and lists on the disk.
struct Files<'a> {
    store: &'a Store,
    /// The names of those that can be used.
    here: HashSet<Digest>,
}

impl<'a> Files<'a> {
    fn of(store: &'a Store) -> Self {
        let here = store.blobs().unwrap_or_else(|e| {
            tracing::error!("the agent's folder cannot be read: {e:#}");
            HashSet::new()
        });
        Self { store, here }
    }

    fn has(&self, blob: &Blob) -> bool {
        self.here.contains(&blob.sha256)
    }

    /// `None` when it is not here. What turns out to be damaged is not here either.
    fn read(&mut self, blob: &Blob) -> Option<Vec<u8>> {
        if !self.has(blob) {
            return None;
        }
        let data = self.store.blob(&blob.sha256).unwrap_or_else(|e| {
            tracing::error!("the agent's folder cannot be read: {e:#}");
            None
        });
        if data.is_none() {
            self.here.remove(&blob.sha256);
        }
        data
    }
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

    fn made_from(&self) -> MadeFrom {
        MadeFrom {
            stages: self.stages.iter().map(|p| p.stage.clone()).collect(),
            people: self.list,
        }
    }

    /// `None` when something is not there yet. Then nothing of it is read: this is tried again with
    /// everything that arrives.
    fn load(files: &mut Files<'_>, stages: &[Stage], list: Blob) -> Result<Option<Self>> {
        let pages = stages.iter().flat_map(|s| [Some(s.page), s.again]);
        if !pages.flatten().chain([list]).all(|blob| files.has(&blob)) {
            return Ok(None);
        }
        let mut ready = Vec::with_capacity(stages.len());
        for stage in stages {
            let Some(page) = files.read(&stage.page) else {
                return Ok(None);
            };
            let again = match &stage.again {
                Some(blob) => match files.read(blob) {
                    Some(page) => Some(Template::new(page)),
                    None => return Ok(None),
                },
                None => None,
            };
            ready.push(Page {
                stage: stage.clone(),
                page: Template::new(page),
                again,
            });
        }
        let Some(people) = files.read(&list) else {
            return Ok(None);
        };
        let people: Vec<Person> = serde_json::from_slice(&people)?;
        Ok(Some(Self {
            stages: ready,
            people: people.into_iter().map(|p| (p.token, p)).collect(),
            list,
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
    fn load(files: &mut Files<'_>, from: &Neutral) -> Result<Option<Self>> {
        let Some(data) = from.blob().and_then(|blob| files.read(&blob)) else {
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

#[derive(Clone, Default)]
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
    /// Before the first state, on a machine that served campaigns before: some of them may still
    /// need their `older` content.
    pub fn after(old_links: OldLinks, older: &Older, store: &Store) -> Self {
        let mut files = Files::of(store);
        let mut contents = HashMap::new();
        for (campaign, from) in older {
            match Content::load(&mut files, &from.stages, from.people) {
                Ok(Some(content)) => {
                    contents.insert(*campaign, Arc::new(content));
                }
                Ok(None) => tracing::error!("the older content of campaign {campaign} is gone"),
                Err(e) => {
                    tracing::error!("the older content of campaign {campaign} is damaged: {e:#}");
                }
            }
        }
        Self {
            contents,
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
        let mut files = Files::of(store);
        let mut contents = HashMap::new();
        for c in &state.campaigns {
            let old = before.contents.get(&c.id);
            if let Some(same) = old.filter(|old| old.is_for(c)) {
                contents.insert(c.id, same.clone());
                continue;
            }
            let new = Content::load(&mut files, &c.stages, c.people).unwrap_or_else(|e| {
                tracing::error!("the content of campaign {} is damaged: {e:#}", c.id);
                None
            });
            if let Some(content) = new.map(Arc::new).or_else(|| old.cloned()) {
                contents.insert(c.id, content);
            }
        }
        let mut neutral = HashMap::new();
        for site in &state.sites {
            let Some(wanted) = site.neutral.as_ref().filter(|n| n.blob().is_some()) else {
                continue;
            };
            let old = before.neutral.get(&site.id);
            if let Some(same) = old.filter(|old| old.from == *wanted) {
                neutral.insert(site.id, same.clone());
                continue;
            }
            let new = ForStrangers::load(&mut files, wanted).unwrap_or_else(|e| {
                tracing::error!("what strangers get at {} is damaged: {e:#}", site.host);
                None
            });
            if let Some(shown) = new.map(Arc::new).or_else(|| old.cloned()) {
                neutral.insert(site.id, shown);
            }
        }
        // An older list is no help here: it could let somebody in whom the new one keeps out.
        let mut visitors = HashMap::new();
        for list in state.campaigns.iter().filter_map(|c| c.visitors) {
            if let Some(same) = before.visitors.get(&list.sha256) {
                visitors.insert(list.sha256, same.clone());
            } else if let Some(data) = files.read(&list) {
                match Ranges::from_bytes(&data) {
                    Some(ranges) => {
                        visitors.insert(list.sha256, Arc::new(ranges));
                    }
                    None => tracing::error!(
                        "the list of allowed visitors is damaged, so nobody gets in"
                    ),
                }
            }
        }
        // Only now: what turned out to be damaged is missing, too.
        let missing = state.blobs().filter(|blob| !files.has(blob));
        let mut now = Self {
            missing: missing.map(|blob| blob.sha256).collect(),
            neutral,
            visitors,
            contents,
            old_links: before.old_links(&state),
            ..Self::default()
        };
        now.read_certificates(&state, store, before);
        now.state = Some(state);
        now
    }

    /// What counts until everything for the state `next` is done: the same, but nothing that it
    /// stops, and nobody whom it keeps out. This needs nothing from the disk.
    pub fn held_back(&self, next: &WantedState) -> Self {
        let mut now = self.clone();
        for c in now.state.iter_mut().flat_map(|s| &mut s.campaigns) {
            match next.campaigns.iter().find(|n| n.id == c.id) {
                Some(next) => {
                    c.serve &= next.serve;
                    c.from = c.from.max(next.from);
                    c.until = c.until.min(next.until);
                    c.visitors = next.visitors;
                }
                None => c.serve = false,
            }
        }
        now
    }

    /// The campaigns that go on with older content, because the new one is not here yet.
    pub fn older(&self) -> Older {
        let campaigns = self.state.iter().flat_map(|s| &s.campaigns);
        let older = campaigns.filter_map(|c| {
            let content = self.contents.get(&c.id)?;
            (!content.is_for(c)).then(|| (c.id, content.made_from()))
        });
        older.collect()
    }

    pub fn version(&self) -> Option<Version> {
        self.state.as_ref().map(|s| s.version)
    }

    /// Makes every certificate ready for its port, and notes what has to be asked for. A site
    /// whose certificate is missing or does not fit its key answers nothing until it is there.
    fn read_certificates(&mut self, state: &WantedState, store: &Store, before: &Current) {
        for site in &state.sites {
            let Some(kind) = &site.tls else { continue };
            if self.takes_over(site, before) {
                continue;
            }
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

    /// Keeps the certificate of a site, or the question for one, if nothing about it changed.
    fn takes_over(&mut self, site: &Site, before: &Current) -> bool {
        let mut sites = before.state.iter().flat_map(|s| &s.sites);
        if !sites.any(|s| (s.id, &s.host, &s.tls) == (site.id, &site.host, &site.tls)) {
            return false;
        }
        if let Some(same) = before.certificates.get(&site.id) {
            self.certificates.insert(site.id, same.clone());
            return true;
        }
        let asked = before.requests.iter().find(|(id, _)| *id == site.id);
        let (Some(request), Some(problem)) = (asked, before.problems.get(&site.id)) else {
            return false;
        };
        self.requests.push(request.clone());
        self.problems.insert(site.id, problem.clone());
        true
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
