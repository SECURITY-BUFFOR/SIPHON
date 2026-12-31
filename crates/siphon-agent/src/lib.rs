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
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use siphon_protocol::identity::VerifyingKey;
use siphon_protocol::message::{Event, MAX_EVENTS, Report, SiteReport};
use siphon_protocol::state::{Digest, SignedState, Version, WantedState};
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
    /// The server asks every 20 seconds; after this time without any sign it is gone.
    pub silence: Duration,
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
            silence: Duration::from_secs(60),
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

/// The newest state that came from the server.
#[derive(Default)]
struct Newest {
    version: Option<Version>,
    /// The state itself, until somebody does the work for it.
    waits: Option<(WantedState, SignedState)>,
}

/// Whoever holds this takes up a state, stores a page or tidies up. One after another, because
/// each of them builds on what the one before left.
type Turn<'a> = MutexGuard<'a, ()>;

/// What all parts of a running agent know.
pub struct Shared {
    pub(crate) store: Store,
    pub(crate) options: Options,
    /// What counts at the moment. Whoever changes it holds `newest`.
    current: watch::Sender<Arc<Current>>,
    newest: Mutex<Newest>,
    turn: Mutex<()>,
    status: watch::Sender<Status>,
    /// Why the last state of the server was not applied.
    refused_state: watch::Sender<Option<String>>,
    /// The state that is followed, as long as it is not on the disk.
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
    /// Why results that the server has are still here.
    deleting_problem: watch::Sender<Option<String>>,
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
        let newest = Newest {
            version: current.version(),
            waits: None,
        };
        Self {
            store,
            options,
            current: watch::Sender::new(Arc::new(current)),
            newest: Mutex::new(newest),
            turn: Mutex::default(),
            status: watch::Sender::default(),
            refused_state: watch::Sender::default(),
            unsaved: Mutex::default(),
            unsaved_problem: watch::Sender::default(),
            untidy: AtomicBool::new(true),
            waiting: Mutex::default(),
            storage_problem: watch::Sender::default(),
            pages_problem: watch::Sender::default(),
            deleting_problem: watch::Sender::default(),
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

    fn newest(&self) -> MutexGuard<'_, Newest> {
        self.newest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self) -> Turn<'_> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// The next events for the server.
    pub(crate) fn next_events(&self) -> Result<Vec<Event>> {
        let before = self.store.unreadable();
        let events = self.store.undelivered(MAX_EVENTS)?;
        if self.store.unreadable() != before {
            self.changed();
        }
        Ok(events)
    }

    /// Deletes what the server has now. If that does not work yet, it is not sent again either.
    pub(crate) fn delivered(&self, up_to: u64) {
        self.deleted(&self.store.delivered(up_to));
    }

    fn deleted(&self, done: &Result<bool>) {
        let what = "Results that SIPHON has cannot be deleted here yet";
        if note(&self.deleting_problem, what, done) {
            self.changed();
        }
        let is_last = || {
            let held = self.store.held();
            held.is_ok_and(|held| held == self.store.unreadable() as u64)
        };
        // When that was the last, nothing of it stays in the files.
        if matches!(done, Ok(true)) && is_last() {
            self.untidy.store(true, Ordering::Relaxed);
        }
    }

    /// Listens to a state from the server if it is good. Returns what is wrong with it otherwise.
    /// What it stops is stopped when this returns, however long the rest takes: that is done by
    /// [`Self::take_up`].
    fn follow(&self, signed: SignedState, server: &VerifyingKey, agent: Uuid) -> Option<String> {
        let state = match signed.open(server, agent) {
            Ok(state) => state,
            Err(e) => return Some(format!("{e}.")),
        };
        let mut newest = self.newest();
        if newest.version.is_some_and(|v| v > state.version) {
            return Some(
                "The server sent instructions that are older than the ones this agent follows."
                    .into(),
            );
        }
        let current = self.current();
        // The server says the same again after each new connection.
        if current.version() == Some(state.version) {
            return None;
        }
        self.current
            .send_replace(Arc::new(current.held_back(&state)));
        newest.version = Some(state.version);
        newest.waits = Some((state, signed));
        None
    }

    /// Does everything that the newest state needs, if nobody did that yet.
    fn take_up(&self, turn: &Turn<'_>) {
        loop {
            let next = self.newest().waits.take();
            let Some((state, signed)) = next else { return };
            let (version, before) = (state.version, self.current());
            if before.version() == Some(version) {
                continue;
            }
            let new = Current::new(state, &self.store, &before);
            let newest = self.newest();
            if newest.version != Some(version) {
                // A later one came meanwhile.
                continue;
            }
            *self.unsaved() = Some(signed);
            self.current.send_replace(Arc::new(new));
            drop(newest);
            self.save_state(turn);
            self.untidy.store(true, Ordering::Relaxed);
            self.tidy(turn);
        }
    }

    /// Deletes what the state does not need any more, as soon as that is on the disk. What does
    /// not work now is done later.
    fn tidy(&self, _: &Turn<'_>) {
        let current = self.current();
        let Some(state) = &current.state else { return };
        if self.unsaved().is_some() || !self.untidy.swap(false, Ordering::Relaxed) {
            return;
        }
        if let Err(e) = self.store.tidy(state, &current.older()) {
            self.untidy.store(true, Ordering::Relaxed);
            tracing::error!("old pages cannot be deleted yet: {e:#}");
        }
    }

    fn unsaved(&self) -> MutexGuard<'_, Option<SignedState>> {
        self.unsaved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the state that is followed to the disk, if it is not there. Until that works the
    /// server hears that nothing is confirmed: after a restart an older state would be back.
    /// Returns whether there is something new to tell.
    fn save_state(&self, _: &Turn<'_>) -> bool {
        let unsaved = self.unsaved().clone();
        let Some(signed) = unsaved else { return false };
        let saved = self.store.set_state(&signed, &self.current().older());
        if saved.is_ok() {
            *self.unsaved() = None;
        }
        note(
            &self.unsaved_problem,
            "Instructions cannot be stored",
            &saved,
        )
    }

    /// Does what did not work before, or what a connection that ended left behind.
    fn catch_up(&self) {
        self.deleted(&self.store.delete_confirmed());
        // Whoever has it does this, too, and somebody who wants to stop everything does not wait.
        let turn = match self.turn.try_lock() {
            Ok(turn) => turn,
            Err(TryLockError::Poisoned(turn)) => turn.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        self.take_up(&turn);
        if self.save_state(&turn) {
            self.changed();
        }
        self.tidy(&turn);
    }

    /// Follows what somebody wants on this machine, and writes down how the agent is unless it `said`
    /// that already. Returns what is written there now.
    fn look_around(&self, said: Option<Status>) -> Result<Option<Status>> {
        // First of all: on a full disk only reading works.
        let stopped = self.store.stopped_here()?;
        let changed = self.stopped_here.send_if_modified(|now| {
            let changed = *now != stopped;
            *now = stopped;
            changed
        });
        if changed {
            tracing::warn!(stopped, "changed on this machine");
            self.changed();
        }
        self.catch_up();
        let status = self.status();
        if said.as_ref() == Some(&status) {
            return Ok(said);
        }
        let text = serde_json::to_string(&status)?;
        let told = self.store.set_status(&text);
        if let Err(e) = &told {
            tracing::error!("the status cannot be written down: {e:#}");
        }
        Ok(told.is_ok().then_some(status))
    }

    fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    /// Keeps content that was asked for, and uses it. Returns `false` when it cannot be stored.
    fn add_blob(&self, data: &[u8]) -> bool {
        let _turn = self.turn();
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
        // A new state that came meanwhile looks for itself what is here.
        let is_newest = |newest: &Newest| newest.version == before.version();
        if !is_newest(&self.newest()) {
            return true;
        }
        let now = Current::new(state.clone(), &self.store, &before);
        let complete = |current: &Current| {
            let campaigns = state.campaigns.iter();
            let sites = state.sites.iter();
            campaigns.filter(|c| current.is_complete(c)).count()
                + sites.filter(|s| current.has_neutral(s)).count()
        };
        let more = complete(&now) > complete(&before);
        let replaced = now.older().len() < before.older().len();
        let newest = self.newest();
        if !is_newest(&newest) {
            return true;
        }
        self.current.send_replace(Arc::new(now));
        drop(newest);
        if replaced {
            // Nobody needs the older content any more.
            self.untidy.store(true, Ordering::Relaxed);
        }
        if more {
            self.changed();
        }
        true
    }

    fn report(&self) -> Result<Report> {
        let (current, confirmed) = {
            let newest = self.newest();
            let current = self.current();
            let confirmed = newest.version == current.version() && self.unsaved().is_none();
            (current, confirmed)
        };
        let conditions = self.conditions.borrow().clone();
        let unreadable = match self.store.unreadable() {
            0 => None,
            1 => Some("1 result".to_string()),
            many => Some(format!("{many} results")),
        };
        let unreadable = unreadable.map(|results| {
            format!("{results} cannot be read by this version of siphon-agent. Update it.")
        });
        let problems = [
            &self.refused_state,
            &self.unsaved_problem,
            &self.storage_problem,
            &self.pages_problem,
            &self.deleting_problem,
        ];
        let mut report = Report {
            started: Some(self.started),
            held: self.store.held()?,
            stopped_here: *self.stopped_here.borrow(),
            problems: problems
                .into_iter()
                .filter_map(|p| p.borrow().clone())
                .chain(unreadable)
                .collect(),
            ports: conditions.ports,
            ..Report::default()
        };
        if let Some(state) = &current.state {
            report.applied = confirmed.then_some(state.version);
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
        let older = store.older().unwrap_or_else(|e| {
            tracing::error!("the older pages cannot be used: {e:#}");
            Vec::new()
        });
        // It may have ended before it was done with that.
        if let Some(Err(e)) = kept.as_ref().map(|state| store.tidy(state, &older)) {
            tracing::error!("old pages cannot be deleted yet: {e:#}");
        }
        let mut current = Current::after(store.old_links()?, &older, &store);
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
        self.shared.status()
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
        let (looker, before) = (shared.clone(), said.take());
        match blocking(move || looker.look_around(before)).await {
            Ok(told) => said = told,
            Err(e) => tracing::error!("the agent's folder cannot be used: {e:#}"),
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    use chrono::TimeDelta;
    use siphon_protocol::identity::SigningKey;
    use siphon_protocol::link::Token;
    use siphon_protocol::message::EventKind;
    use siphon_protocol::state::{Blob, Campaign, Person, Site, Stage, Tls, WantedState};

    use super::*;

    fn apply(shared: &Shared, signed: &SignedState, key: &SigningKey, agent: Uuid) {
        assert_eq!(shared.follow(signed.clone(), &key.public(), agent), None);
        shared.take_up(&shared.turn());
    }

    fn is_here(shared: &Shared, data: &[u8]) -> bool {
        shared.store.blobs().unwrap().contains(&Digest::of(data))
    }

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
        let apply = |signed: &SignedState| apply(&shared, signed, &server, agent);
        let version = || shared.current().state.as_ref().unwrap().version.counter;
        let begun = || thread::sleep(Duration::from_millis(30));

        apply(&state(1, true));
        thread::scope(|s| {
            let slow = s.spawn(|| assert!(shared.add_blob(&list)));
            while !is_here(&shared, &list) {
                thread::yield_now();
            }
            begun();
            assert!(!slow.is_finished(), "too fast to show anything");
            apply(&state(2, false));
        });
        assert_eq!(version(), 2, "late pages brought the old state back");

        // With the list on the disk this takes a while from the start.
        shared.store.add_blob(&list).unwrap();
        thread::scope(|s| {
            let old = state(3, true);
            let slow = s.spawn(move || apply(&old));
            begun();
            assert!(!slow.is_finished(), "too fast to show anything");
            apply(&state(4, false));
        });
        assert_eq!(version(), 4, "an older state replaced a newer one");
        let kept = shared.store.state().unwrap().unwrap();
        let kept = kept.open(&server.public(), agent).unwrap();
        assert_eq!(kept.version.counter, 4, "it would be back after a restart");
    }

    /// A site with a campaign that has one page.
    fn served(page: &[u8], people: &[u8]) -> (Site, Campaign) {
        let site = Site {
            id: Uuid::new_v4(),
            host: "portal.example.com".into(),
            port: 8443,
            tls: Some(Tls::Issued { chain: None }),
            neutral: None,
        };
        let campaign = Campaign {
            id: Uuid::new_v4(),
            engagement: Uuid::new_v4(),
            site: site.id,
            public_key: siphon_protocol::seal::generate().1,
            serve: true,
            from: Utc::now(),
            until: Utc::now() + TimeDelta::days(1),
            stages: vec![stage(page)],
            redirect: None,
            close_links: false,
            people: Blob::of(people),
            visitors: None,
        };
        (site, campaign)
    }

    fn event() -> NewEvent {
        NewEvent {
            id: Uuid::new_v4(),
            engagement: Uuid::new_v4(),
            campaign: Uuid::new_v4(),
            person: Uuid::new_v4(),
            test: false,
            kind: EventKind::Visited,
            stage: Uuid::new_v4(),
            at: Utc::now(),
            sealed: vec![3; 60],
            reaches: None,
        }
    }

    fn stage(page: &[u8]) -> Stage {
        Stage {
            id: Uuid::new_v4(),
            slug: "start".into(),
            page: Blob::of(page),
            again: None,
            fields: vec![],
            rules: vec![],
        }
    }

    /// An agent that follows a state with these campaigns.
    fn following(folder: &Path, all: Vec<(Site, Campaign)>) -> Shared {
        let store = Store::open(folder).unwrap();
        let shared = Shared::new(store, Options::default(), Current::default(), false);
        let (server, agent) = (SigningKey::generate(), Uuid::new_v4());
        let version = Version {
            epoch: 1,
            counter: 1,
        };
        let mut state = WantedState::empty(agent, version);
        (state.sites, state.campaigns) = all.into_iter().unzip();
        let signed = state.sign(&server).unwrap();
        apply(&shared, &signed, &server, agent);
        shared
    }

    /// The work of a connection that broke goes on beside that of the next one.
    #[test]
    fn pages_that_come_at_the_same_time_all_count() {
        let folder = tempfile::tempdir().unwrap();
        let person = || Person {
            id: Uuid::new_v4(),
            token: Token::random().hash(),
            test: false,
            values: Default::default(),
        };
        let many: Vec<Person> = (0..150_000).map(|_| person()).collect();
        let (many, few) = (serde_json::to_vec(&many).unwrap(), b"[]".as_slice());
        let all = [
            served(b"one", few),
            served(b"two", few),
            served(b"three", &many),
        ];
        let ids = all.each_ref().map(|(_, c)| c.id);
        let shared = following(folder.path(), all.into());
        assert!(shared.add_blob(few) && shared.add_blob(&many));
        assert_eq!(shared.current().missing().len(), 3);
        thread::scope(|s| {
            // Both read the long list, which takes a while.
            s.spawn(|| assert!(shared.add_blob(b"three")));
            while !is_here(&shared, b"three") {
                thread::yield_now();
            }
            thread::sleep(Duration::from_millis(100));
            s.spawn(|| assert!(shared.add_blob(b"two")));
            while shared.current().content(ids[2]).is_none() {
                thread::yield_now();
            }
            assert!(shared.add_blob(b"one"));
        });
        let current = shared.current();
        let there = ids.map(|id| current.content(id).is_some());
        assert_eq!((there, current.missing().len()), ([true; 3], 0));
    }

    #[test]
    fn a_stop_on_this_machine_does_not_wait_for_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        let shared = following(folder.path(), vec![served(b"page", b"[]")]);
        shared.store.set_stopped_here(true).unwrap();
        // The server has a result that is still to be deleted here, and another program is writing.
        let other = rusqlite::Connection::open(folder.path().join("agent.db")).unwrap();
        let refuse = "CREATE TRIGGER full BEFORE DELETE ON events \
                      BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END";
        other.execute_batch(refuse).unwrap();
        shared.store.add_events(&[event()]).unwrap();
        assert!(shared.store.delivered(1).is_err());
        other
            .execute_batch("DROP TRIGGER full; BEGIN IMMEDIATE")
            .unwrap();
        let stopped = || *shared.stopped_here.borrow();
        thread::scope(|s| {
            let looking = s.spawn(|| shared.look_around(None));
            thread::sleep(Duration::from_millis(300));
            assert!(!looking.is_finished(), "nothing had to wait");
            let at_once = stopped();
            other.execute_batch("ROLLBACK").unwrap();
            looking.join().unwrap().unwrap();
            assert!(at_once && stopped());
        });
    }

    static READ: AtomicUsize = AtomicUsize::new(0);

    fn count_reading(sql: &str) {
        if sql.starts_with("SELECT data FROM blobs") {
            READ.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn what_is_here_is_not_read_again_for_each_page() {
        let folder = tempfile::tempdir().unwrap();
        let (site, mut campaign) = served(b"page 0", b"[]");
        let pages: Vec<String> = (0..20).map(|n| format!("page {n}")).collect();
        campaign.stages = pages.iter().map(|p| stage(p.as_bytes())).collect();
        let (site_id, id) = (site.id, campaign.id);
        let shared = following(folder.path(), vec![(site, campaign)]);
        let asks_for = || shared.current().requests().to_vec();
        let first = asks_for();
        assert_eq!((first.len(), first[0].0), (1, site_id));
        shared.store.db().trace(Some(count_reading));
        assert!(shared.add_blob(b"[]"));
        for page in &pages {
            assert!(shared.current().content(id).is_none());
            assert!(shared.add_blob(page.as_bytes()));
        }
        shared.store.db().trace(None);
        assert_eq!(shared.current().content(id).unwrap().stages.len(), 20);
        let read = READ.load(Ordering::Relaxed);
        assert!(read <= 21, "{read} times for 20 pages and a list");
        // Each one would be signed anew.
        assert_eq!(asks_for(), first);
    }
}
