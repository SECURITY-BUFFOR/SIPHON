//! The SIPHON agent: serves campaign pages on its own machine, as the server told it.
//!
//! It keeps everything it needs on its disk, so it goes on when the server cannot be reached.

pub mod connect;
pub mod current;
pub mod enroll;
mod pages;
mod places;
pub mod serve;
pub mod server;
pub mod store;
mod strangers;
pub mod template;
pub mod tls;
pub mod uninstall;
pub mod user;

use std::collections::BTreeSet;
use std::mem;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use siphon_protocol::identity::VerifyingKey;
use siphon_protocol::message::{Report, SiteReport};
use siphon_protocol::state::{Digest, SignedState, Version};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

use current::Current;
use pages::Visits;
use serve::Conditions;
use store::{NewEvent, RunLock, Store};
use strangers::Strangers;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How often the agent looks whether somebody ran `siphon-agent stop`, and says how it is.
const LOOK: Duration = Duration::from_secs(1);
/// How long requests may still take when the agent stops.
const GOODBYE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug)]
pub struct Options {
    /// How long to wait before connecting again: at first, and at most.
    pub retry: RangeInclusive<Duration>,
    /// How long a browser may take to say what it wants.
    pub header_time: Duration,
    /// How many connections there can be on all ports together, and half as many from one address.
    /// Then those on which nobody asks for anything make room. If there are none, more people wait
    /// until somebody is finished.
    pub connections: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            retry: Duration::from_secs(1)..=Duration::from_secs(60),
            header_time: Duration::from_secs(10),
            connections: 2000,
        }
    }
}

/// How the agent is, for `siphon-agent status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub connected_since: Option<DateTime<Utc>>,
    /// Why there is no connection.
    pub problem: Option<String>,
    #[serde(default)]
    pub report: Report,
}

/// Runs work that waits for the disk where it holds up nobody.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .context("The agent failed unexpectedly")?
}

/// Keeps for the reports what does not work, or that it works again. Returns whether that is new.
fn note<T>(place: &watch::Sender<Option<String>>, what: &str, done: &Result<T>) -> bool {
    let problem = done.as_ref().err().map(|e| format!("{what}: {e:#}."));
    place.send_if_modified(|now| {
        let changed = *now != problem;
        *now = problem;
        changed
    })
}

/// What people did, on its way to the disk, each with whoever waits for it.
#[derive(Default)]
struct Waiting {
    events: Vec<(Vec<NewEvent>, oneshot::Sender<Result<()>>)>,
    /// Whether somebody is writing, who comes back for the rest.
    writing: bool,
}

/// What all parts of a running agent know.
pub struct Shared {
    pub(crate) store: Store,
    pub(crate) options: Options,
    current: watch::Sender<Arc<Current>>,
    status: watch::Sender<Status>,
    /// Why the last state of the server was not applied.
    refused_state: watch::Sender<Option<String>>,
    /// The state that is followed, as long as it is not on the disk. Whoever changes `current` to
    /// a new state holds this.
    unsaved: Mutex<Option<SignedState>>,
    /// Why it is not there yet.
    unsaved_problem: watch::Sender<Option<String>>,
    /// Whether the folder can have something that the state does not need any more.
    untidy: AtomicBool,
    waiting: Mutex<Waiting>,
    /// Why results cannot be stored.
    storage_problem: watch::Sender<Option<String>>,
    /// Why pages or lists of people cannot be stored.
    pages_problem: watch::Sender<Option<String>>,
    /// What does not work on the ports.
    conditions: watch::Sender<Conditions>,
    visits: Visits,
    strangers: Strangers,
    /// When this program was started.
    started: DateTime<Utc>,
    stopped_here: watch::Sender<bool>,
    /// Rings when the server should get a report.
    news: watch::Sender<()>,
    /// Rings when there are new events.
    events: watch::Sender<()>,
}

impl Shared {
    fn new(store: Store, options: Options, current: Current, stopped_here: bool) -> Self {
        Self {
            store,
            options,
            current: watch::Sender::new(Arc::new(current)),
            status: watch::Sender::default(),
            refused_state: watch::Sender::default(),
            unsaved: Mutex::default(),
            unsaved_problem: watch::Sender::default(),
            untidy: AtomicBool::new(true),
            waiting: Mutex::default(),
            storage_problem: watch::Sender::default(),
            pages_problem: watch::Sender::default(),
            conditions: watch::Sender::default(),
            visits: Visits::default(),
            strangers: Strangers::default(),
            started: Utc::now(),
            stopped_here: watch::Sender::new(stopped_here),
            news: watch::Sender::default(),
            events: watch::Sender::default(),
        }
    }

    pub(crate) fn current(&self) -> Arc<Current> {
        self.current.borrow().clone()
    }

    fn changed(&self) {
        self.news.send_replace(());
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps what a person did, and sends it as soon as there is a connection. Returns when it is
    /// safely on the disk. While one change gets there, what others do gathers for the next one.
    pub(crate) async fn keep(self: &Arc<Self>, events: Vec<NewEvent>) -> Result<()> {
        let (tell, told) = oneshot::channel();
        let first = {
            let mut waiting = self.waiting();
            waiting.events.push((events, tell));
            !mem::replace(&mut waiting.writing, true)
        };
        if first {
            let shared = self.clone();
            // This goes on also when the browser of the first one is gone.
            tokio::task::spawn_blocking(move || shared.write());
        }
        told.await.context("The agent failed unexpectedly")?
    }

    /// Writes until nobody waits any more.
    fn write(&self) {
        struct Ended<'a>(&'a Shared);
        impl Drop for Ended<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.waiting().writing = false;
                }
            }
        }
        let _ended = Ended(self);
        loop {
            let mut waiting = self.waiting();
            if waiting.events.is_empty() {
                waiting.writing = false;
                return;
            }
            let all = mem::take(&mut waiting.events);
            drop(waiting);
            let (events, who): (Vec<_>, Vec<_>) = all.into_iter().unzip();
            for (tell, added) in who.into_iter().zip(self.add_all(&events)) {
                // Nobody is there any more if the browser is gone.
                let _ = tell.send(added);
            }
        }
    }

    fn add_all(&self, all: &[Vec<NewEvent>]) -> Vec<Result<()>> {
        let added = self.store.add_all(all);
        let failed = added.iter().find_map(|a| a.as_ref().err());
        let failed = failed.map_or(Ok(()), |e| Err(anyhow!("{e:#}")));
        if note(&self.storage_problem, "Results cannot be stored", &failed) {
            self.changed();
        }
        if added.iter().any(Result::is_ok) {
            self.events.send_replace(());
        }
        added.into_iter().map(|a| a.map(|_| ())).collect()
    }

    /// Deletes what the server has now. When that was the last, nothing of it stays in the files.
    pub(crate) fn forget_events(&self, up_to: u64) -> Result<()> {
        self.store.delivered(up_to)?;
        if self.store.held()? == 0 {
            self.untidy.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Takes up a state if it is good. Returns what is wrong with it otherwise.
    fn apply(
        &self,
        signed: &SignedState,
        server: &VerifyingKey,
        agent: Uuid,
    ) -> Result<Option<String>> {
        let state = match signed.open(server, agent) {
            Ok(state) => state,
            Err(e) => return Ok(Some(format!("{e}."))),
        };
        let before = self.current();
        let version = before.version();
        if version == Some(state.version) {
            return Ok(None);
        }
        if version.is_some_and(|v| v > state.version) {
            return Ok(Some(
                "The server sent instructions that are older than the ones this agent follows."
                    .into(),
            ));
        }
        let sites: Vec<Uuid> = state.sites.iter().map(|s| s.id).collect();
        let (new, next) = (Current::new(state, &self.store, &before), signed.clone());
        // First what matters most: nothing that is stopped is served, whatever fails later.
        let mut unsaved = self.unsaved();
        let newest = self.replace(new, |now, new| now < new);
        if !newest {
            // Another connection brought a later one meanwhile.
            return Ok(None);
        }
        *unsaved = Some(next);
        drop(unsaved);
        self.save_state();
        self.untidy.store(true, Ordering::Relaxed);
        self.tidy();
        self.forget_keys(&sites);
        Ok(None)
    }

    /// Deletes what the state does not need any more, as soon as that is on the disk. What does
    /// not work now is done later.
    fn tidy(&self) {
        // As long as this is held, no other state comes.
        let unsaved = self.unsaved();
        let current = self.current();
        let Some(state) = current.state.as_ref().filter(|_| unsaved.is_none()) else {
            return;
        };
        if !self.untidy.swap(false, Ordering::Relaxed) {
            return;
        }
        if let Err(e) = self.store.tidy(state) {
            self.untidy.store(true, Ordering::Relaxed);
            tracing::error!("old pages cannot be deleted yet: {e:#}");
        }
    }

    fn unsaved(&self) -> MutexGuard<'_, Option<SignedState>> {
        self.unsaved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Goes on with `new` if the versions of what is there and of `new` allow it.
    fn replace(
        &self,
        new: Current,
        allowed: impl Fn(Option<Version>, Option<Version>) -> bool,
    ) -> bool {
        self.current.send_if_modified(|now| {
            let replaces = allowed(now.version(), new.version());
            if replaces {
                *now = Arc::new(new);
            }
            replaces
        })
    }

    /// Writes the state that is followed to the disk, if it is not there. Until that works the
    /// server hears that nothing is confirmed: after a restart an older state would be back.
    /// Returns whether there is something new to tell.
    fn save_state(&self) -> bool {
        let mut unsaved = self.unsaved();
        let Some(signed) = &*unsaved else {
            return false;
        };
        let saved = self.store.set_state(signed);
        if saved.is_ok() {
            *unsaved = None;
        }
        note(
            &self.unsaved_problem,
            "Instructions cannot be stored",
            &saved,
        )
    }

    /// Throws away keys that are of no use any more. Nothing waits for that.
    fn forget_keys(&self, sites: &[Uuid]) {
        if let Err(e) = self.store.keep_keys_of(sites) {
            tracing::error!("old keys cannot be deleted: {e:#}");
        }
    }

    /// Keeps content that was asked for, and uses it. Returns `false` when it cannot be stored.
    fn add_blob(&self, data: &[u8]) -> bool {
        let before = self.current();
        let Some(state) = &before.state else {
            return true;
        };
        if !before.missing().contains(&Digest::of(data)) {
            return true;
        }
        let stored = self.store.add_blob(data);
        if note(&self.pages_problem, "Pages cannot be stored", &stored) {
            self.changed();
        }
        if stored.is_err() {
            return false;
        }
        let now = Current::new(state.clone(), &self.store, &before);
        let complete = |current: &Current| {
            let campaigns = state.campaigns.iter();
            let sites = state.sites.iter();
            campaigns.filter(|c| current.is_complete(c)).count()
                + sites.filter(|s| current.has_neutral(s)).count()
        };
        let more = complete(&now) > complete(&before);
        // Not if there is a new state meanwhile, which asks for what it needs.
        if !self.replace(now, |now, new| now == new) {
            self.untidy.store(true, Ordering::Relaxed);
        } else if more {
            self.changed();
        }
        true
    }

    fn report(&self) -> Result<Report> {
        let current = self.current();
        let conditions = self.conditions.borrow().clone();
        let unsaved = self.unsaved().is_some();
        let problems = [
            &self.refused_state,
            &self.unsaved_problem,
            &self.storage_problem,
            &self.pages_problem,
        ];
        let mut report = Report {
            started: Some(self.started),
            held: self.store.held()?,
            stopped_here: *self.stopped_here.borrow(),
            problems: problems
                .into_iter()
                .filter_map(|p| p.borrow().clone())
                .collect(),
            ports: conditions.ports,
            ..Report::default()
        };
        if let Some(state) = &current.state {
            report.applied = (!unsaved).then_some(state.version);
            let served = state.campaigns.iter().filter(|c| c.serve);
            let engagements: BTreeSet<Uuid> = served.map(|c| c.engagement).collect();
            report.may_serve = engagements.into_iter().collect();
            for site in &state.sites {
                let mut campaigns = state.campaigns.iter().filter(|c| c.site == site.id);
                let waits =
                    campaigns.any(|c| !current.is_complete(c)) || !current.has_neutral(site);
                let pages = waits.then(|| "Its pages are not here yet.".into());
                let (wrong_links, probed) = self.strangers.at(site.id);
                report.sites.push(SiteReport {
                    site: site.id,
                    problem: conditions.sites.get(&site.id).cloned().or(pages),
                    wrong_links,
                    probed,
                });
            }
        }
        self.status.send_if_modified(|s| {
            let changed = s.report != report;
            s.report = report.clone();
            changed
        });
        Ok(report)
    }
}

/// An agent that runs until it is stopped or dropped.
pub struct Agent {
    shared: Arc<Shared>,
    tasks: JoinSet<()>,
    /// Of the people who open pages.
    connections: TaskTracker,
    _lock: RunLock,
}

impl Agent {
    pub async fn start(folder: &Path, options: Options) -> Result<Self> {
        let lock = store::lock(folder)?;
        let store = Store::open(folder)?;
        let identity = store.expect_identity()?;
        let mut kept = None;
        if let Some(signed) = store.state()? {
            match signed.open(&identity.server_key, identity.agent) {
                Ok(state) => kept = Some(state),
                Err(e) => tracing::error!("the kept state cannot be used: {e}"),
            }
        }
        // It may have ended before it was done with that.
        if let Some(Err(e)) = kept.as_ref().map(|state| store.tidy(state)) {
            tracing::error!("old pages cannot be deleted yet: {e:#}");
        }
        let mut current = Current::after(store.old_links()?);
        if let Some(state) = kept {
            current = Current::new(state, &store, &current);
        }
        let stopped_here = store.stopped_here()?;
        let shared = Arc::new(Shared::new(store, options, current, stopped_here));
        let connections = TaskTracker::new();
        let mut tasks = JoinSet::new();
        tasks.spawn(serve::run(shared.clone(), connections.clone()));
        tasks.spawn(connect::run(shared.clone(), identity));
        tasks.spawn(look(shared.clone()));
        Ok(Self {
            shared,
            tasks,
            connections,
            _lock: lock,
        })
    }

    pub fn status(&self) -> Status {
        self.shared.status.borrow().clone()
    }

    pub fn current(&self) -> Arc<Current> {
        self.shared.current()
    }

    /// See [`Shared::keep`].
    pub fn add_events(&self, events: &[NewEvent]) -> Result<()> {
        let added = self.shared.add_all(&[events.to_vec()]).pop();
        added.context("Nothing was written")?
    }

    pub fn store(&self) -> &Store {
        &self.shared.store
    }

    /// Closes the ports and lets requests on their way finish.
    pub async fn stop(mut self) {
        self.tasks.shutdown().await;
        self.connections.close();
        let _ = tokio::time::timeout(GOODBYE, self.connections.wait()).await;
    }
}

/// Exchanges with other programs that open the same folder: `siphon-agent stop` and `status`.
async fn look(shared: Arc<Shared>) {
    let mut said = None;
    loop {
        let (status, before) = (shared.status.borrow().clone(), said.take());
        let looker = shared.clone();
        let done = blocking(move || {
            // First what somebody wants: on a full disk only reading works.
            let stopped = looker.store.stopped_here()?;
            if looker.save_state() {
                looker.changed();
            }
            looker.tidy();
            if before.as_ref() == Some(&status) {
                return Ok((stopped, before));
            }
            let text = serde_json::to_string(&status)?;
            let told = looker.store.set_status(&text);
            if let Err(e) = &told {
                tracing::error!("the status cannot be written down: {e:#}");
            }
            Ok((stopped, told.is_ok().then_some(status)))
        })
        .await;
        match done {
            Ok((stopped, told)) => {
                said = told;
                let changed = shared.stopped_here.send_if_modified(|now| {
                    let changed = *now != stopped;
                    *now = stopped;
                    changed
                });
                if changed {
                    tracing::warn!(stopped, "changed on this machine");
                    shared.changed();
                }
            }
            Err(e) => tracing::error!("the agent's folder cannot be used: {e:#}"),
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use chrono::TimeDelta;
    use siphon_protocol::identity::SigningKey;
    use siphon_protocol::link::Token;
    use siphon_protocol::state::{Blob, Campaign, Person, Site, WantedState};

    use super::*;

    /// A connection can end while something it brought is still being worked on. What the next
    /// connection brings meanwhile must win, above all a stop.
    #[test]
    fn slow_work_of_an_old_connection_does_not_undo_a_stop() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let shared = Shared::new(store, Options::default(), Current::default(), false);
        let (server, agent) = (SigningKey::generate(), Uuid::new_v4());
        let people: Vec<Person> = (0..150_000)
            .map(|_| Person {
                id: Uuid::new_v4(),
                token: Token::random().hash(),
                test: false,
                values: Default::default(),
            })
            .collect();
        let list = serde_json::to_vec(&people).unwrap();
        let state = |counter, serve: bool| {
            let mut state = WantedState::empty(agent, Version { epoch: 1, counter });
            if serve {
                let site = Site {
                    id: Uuid::new_v4(),
                    host: "portal.example.com".into(),
                    port: 8080,
                    tls: None,
                    neutral: None,
                };
                state.campaigns.push(Campaign {
                    id: Uuid::new_v4(),
                    engagement: Uuid::new_v4(),
                    site: site.id,
                    public_key: siphon_protocol::seal::generate().1,
                    serve,
                    from: Utc::now(),
                    until: Utc::now() + TimeDelta::days(1),
                    stages: vec![],
                    redirect: None,
                    close_links: false,
                    people: Blob::of(&list),
                    visitors: None,
                });
                state.sites.push(site);
            }
            state.sign(&server).unwrap()
        };
        let apply = |signed: &SignedState| shared.apply(signed, &server.public(), agent).unwrap();
        let version = || shared.current().state.as_ref().unwrap().version.counter;
        let begun = || thread::sleep(Duration::from_millis(30));

        assert_eq!(apply(&state(1, true)), None);
        thread::scope(|s| {
            let slow = s.spawn(|| assert!(shared.add_blob(&list)));
            while !shared.store.has_blob(&Digest::of(&list)).unwrap() {
                thread::yield_now();
            }
            begun();
            assert!(!slow.is_finished(), "too fast to show anything");
            assert_eq!(apply(&state(2, false)), None);
        });
        assert_eq!(version(), 2, "late pages brought the old state back");

        // With the list on the disk this takes a while from the start.
        shared.store.add_blob(&list).unwrap();
        thread::scope(|s| {
            let old = state(3, true);
            let slow = s.spawn(move || apply(&old));
            begun();
            assert!(!slow.is_finished(), "too fast to show anything");
            assert_eq!(apply(&state(4, false)), None);
        });
        assert_eq!(version(), 4, "an older state replaced a newer one");
        let kept = shared.store.state().unwrap().unwrap();
        let kept = kept.open(&server.public(), agent).unwrap();
        assert_eq!(kept.version.counter, 4, "it would be back after a restart");
    }
}
