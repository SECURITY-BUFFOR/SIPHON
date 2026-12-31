//! Everything the agent must still have after a crash, in one SQLite database.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockWriteGuard};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use siphon_protocol::identity::{SigningKey, VerifyingKey};
use siphon_protocol::link::TokenHash;
use siphon_protocol::message::{Event, EventKind};
use siphon_protocol::state::{Blob, Campaign, Digest, Person, SignedState, Stage, WantedState};
use uuid::Uuid;

const DATABASE: &str = "agent.db";
const LOCK: &str = "running.lock";
/// Rises when the tables change.
const VERSION: i64 = 3;
const TABLES: &str = "
CREATE TABLE identity (
    one        INTEGER PRIMARY KEY CHECK (one = 1),
    agent      BLOB NOT NULL,
    server     TEXT NOT NULL,
    server_key BLOB NOT NULL,
    key        BLOB NOT NULL,
    pin        TEXT
) STRICT;
-- The last event number that was given.
CREATE TABLE numbers (
    one          INTEGER PRIMARY KEY CHECK (one = 1),
    last         INTEGER NOT NULL DEFAULT 0,
    stopped_here INTEGER NOT NULL DEFAULT 0,
    -- What the running agent says about itself, for `siphon-agent status`.
    status       TEXT NOT NULL DEFAULT ''
) STRICT;
INSERT INTO numbers (one) VALUES (1);
CREATE TABLE state (
    one    INTEGER PRIMARY KEY CHECK (one = 1),
    signed TEXT NOT NULL
) STRICT;
CREATE TABLE blobs (
    sha256 BLOB PRIMARY KEY,
    data   BLOB NOT NULL
) STRICT;
-- The last stage that a person may open.
CREATE TABLE progress (
    campaign BLOB NOT NULL,
    person   BLOB NOT NULL,
    stage    BLOB NOT NULL,
    PRIMARY KEY (campaign, person)
) STRICT, WITHOUT ROWID;
-- The private key of a certificate that SIPHON issues for a site. It never leaves this machine.
CREATE TABLE keys (
    site BLOB PRIMARY KEY,
    key  TEXT NOT NULL
) STRICT, WITHOUT ROWID;
-- Only what the server has not confirmed yet.
CREATE TABLE events (
    number     INTEGER PRIMARY KEY,
    id         BLOB NOT NULL UNIQUE,
    engagement BLOB NOT NULL,
    event      TEXT NOT NULL
) STRICT;
";
/// What version 2 adds to version 1.
const CAMPAIGNS: &str = "
-- Whether somebody got to the end.
ALTER TABLE progress ADD COLUMN finished INTEGER NOT NULL DEFAULT 0;
-- Campaigns that are over, as long as something of them is still here.
CREATE TABLE ended (
    campaign BLOB PRIMARY KEY,
    site     BLOB NOT NULL,
    -- The list of its people.
    people   BLOB NOT NULL
) STRICT, WITHOUT ROWID;
-- Their links, by site. Whoever opens one is not trying links out.
CREATE TABLE old_links (
    site BLOB NOT NULL,
    link BLOB NOT NULL,
    PRIMARY KEY (site, link)
) STRICT, WITHOUT ROWID;
";

/// What version 3 adds to version 2.
const OLDER: &str = "
-- Campaigns that go on with older pages or people until the new ones are here, and with which.
CREATE TABLE older (
    campaign  BLOB PRIMARY KEY,
    made_from TEXT NOT NULL
) STRICT, WITHOUT ROWID;
";

/// The links of campaigns that are over, by site.
pub type OldLinks = HashMap<Uuid, HashSet<TokenHash>>;

/// Where the last form of a person led them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reached {
    /// A stage, or the campaign when that is somewhere else.
    pub stage: Uuid,
    /// Whether they got to the end, then or before.
    pub finished: bool,
}

/// The pages and people that a campaign has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeFrom {
    pub stages: Vec<Stage>,
    pub people: Blob,
}

/// Campaigns that go on with something older than the state wants.
pub type Older = Vec<(Uuid, MadeFrom)>;

/// Who this agent is, and whom it obeys.
#[derive(Debug)]
pub struct Identity {
    pub agent: Uuid,
    /// Address of the server, without a slash at the end.
    pub server: String,
    pub server_key: VerifyingKey,
    pub key: SigningKey,
    /// The only key accepted for HTTPS, as `sha256//…`.
    pub pin: Option<String>,
}

/// Something a person did, before it has a number.
#[derive(Clone, Debug)]
pub struct NewEvent {
    pub id: Uuid,
    pub engagement: Uuid,
    pub campaign: Uuid,
    pub person: Uuid,
    pub test: bool,
    pub kind: EventKind,
    pub stage: Uuid,
    pub at: DateTime<Utc>,
    /// For the engagement's key, with `id` as context.
    pub sealed: Vec<u8>,
    /// Where it leads the person, if that is somewhere new.
    pub reaches: Option<Reached>,
}

pub struct Store {
    db: Mutex<Connection>,
    /// The table `progress` by campaign and person: whoever opens a page does not wait for the disk.
    progress: RwLock<Progress>,
    delivery: Mutex<Delivery>,
}

type Progress = HashMap<(Uuid, Uuid), Reached>;

/// What the table `events` does not say by itself.
#[derive(Default)]
struct Delivery {
    /// The server has everything up to this number.
    confirmed: u64,
    /// And up to this one it is deleted here.
    deleted: u64,
    /// Events that this program cannot read. They stay for one that can.
    unreadable: BTreeSet<u64>,
}

/// While this exists, no other program runs an agent in the folder.
pub struct RunLock(#[allow(dead_code)] File);

/// Only the folder's owner may read it.
fn private_folder(folder: &Path) -> Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true).mode(0o700);
    let shown = folder.display();
    builder
        .create(folder)
        .with_context(|| format!("The folder {shown} cannot be created"))?;
    fs::set_permissions(folder, Permissions::from_mode(0o700))
        .with_context(|| format!("The folder {shown} belongs to another user, try sudo"))?;
    Ok(())
}

fn private_file(folder: &Path, name: &str) -> Result<(PathBuf, File)> {
    let path = folder.join(name);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).mode(0o600);
    let file = options
        .open(&path)
        .with_context(|| format!("{} cannot be opened", path.display()))?;
    Ok((path, file))
}

/// Fails when an agent runs in this folder.
pub fn lock(folder: &Path) -> Result<RunLock> {
    private_folder(folder)?;
    let (_, file) = private_file(folder, LOCK)?;
    match file.try_lock() {
        Ok(()) => Ok(RunLock(file)),
        Err(TryLockError::WouldBlock) => bail!(
            "siphon-agent is running in {}. End it first, with Ctrl+C where it runs.",
            folder.display()
        ),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// Deletes what an agent stored, and the folder if nothing else is in it. Says whether that is gone.
pub fn remove(folder: &Path) -> Result<bool> {
    let mut files = vec![LOCK.to_string()];
    files.extend(["", "-wal", "-shm", "-journal"].map(|end| format!("{DATABASE}{end}")));
    let missing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    for file in files {
        let path = folder.join(file);
        match fs::remove_file(&path) {
            Err(e) if !missing(&e) => {
                return Err(e).with_context(|| format!("{} cannot be removed", path.display()));
            }
            _ => {}
        }
    }
    match fs::remove_dir(folder) {
        Err(e) if missing(&e) => Ok(true),
        // In a container it is a volume.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::ResourceBusy
            ) =>
        {
            Ok(false)
        }
        done => done
            .map(|()| true)
            .with_context(|| format!("{} cannot be removed", folder.display())),
    }
}

fn uuid(row: &Row<'_>, column: usize) -> rusqlite::Result<Uuid> {
    row.get::<_, [u8; 16]>(column).map(Uuid::from_bytes)
}

fn unsigned(n: i64) -> u64 {
    n.try_into().unwrap_or_default()
}

fn signed(n: u64) -> Result<i64> {
    n.try_into().context("The number is too large")
}

/// As the server signed them; none if the text cannot be read any more.
fn campaigns(state: &SignedState) -> Vec<Campaign> {
    let state: Option<WantedState> = serde_json::from_str(&state.body).ok();
    state.map(|s| s.campaigns).unwrap_or_default()
}

/// Deletes the rows whose key nobody needs. Names of tables and columns are not from outside.
fn delete_others(
    change: &Transaction<'_>,
    table: &str,
    column: &str,
    needed: impl Fn(&[u8]) -> bool,
) -> Result<()> {
    let keys: Vec<Vec<u8>> = {
        let mut query = change.prepare(&format!("SELECT DISTINCT {column} FROM {table}"))?;
        let rows = query.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut delete = change.prepare(&format!("DELETE FROM {table} WHERE {column} = ?1"))?;
    for key in keys.iter().filter(|key| !needed(key)) {
        delete.execute([key])?;
    }
    Ok(())
}

fn read_progress(db: &Connection) -> Result<Progress> {
    let mut query = db.prepare("SELECT campaign, person, stage, finished FROM progress")?;
    let rows = query.query_map([], |r| {
        let reached = Reached {
            stage: uuid(r, 2)?,
            finished: r.get(3)?,
        };
        Ok(((uuid(r, 0)?, uuid(r, 1)?), reached))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// See [`Store::add_all`]. An error means that nothing was kept.
fn add_all(db: &mut Connection, all: &[Vec<NewEvent>]) -> Result<Vec<Result<u64>>> {
    let mut change = db.transaction()?;
    let mut done = Vec::with_capacity(all.len());
    for events in all {
        let part = change.savepoint()?;
        let added = events.iter().try_fold(0, |_, e| add_event(&part, e));
        match added {
            Ok(_) => part.commit()?,
            Err(_) => drop(part),
        }
        // A full disk can undo everything, not only this part.
        if change.is_autocommit() {
            return Err(added.err().unwrap_or_else(|| anyhow!("the change is gone")));
        }
        done.push(added);
    }
    change.commit()?;
    Ok(done)
}

fn add_event(change: &Connection, new: &NewEvent) -> Result<u64> {
    let number: i64 = change
        .prepare_cached("UPDATE numbers SET last = last + 1 RETURNING last")?
        .query_row([], |r| r.get(0))?;
    let event = Event {
        number: unsigned(number),
        id: new.id,
        engagement: new.engagement,
        campaign: new.campaign,
        person: new.person,
        test: new.test,
        kind: new.kind,
        stage: new.stage,
        at: new.at,
        sealed: new.sealed.clone(),
    };
    change
        .prepare_cached(
            "INSERT INTO events (number, id, engagement, event) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![
            number,
            event.id.as_bytes(),
            event.engagement.as_bytes(),
            serde_json::to_string(&event)?,
        ])?;
    if let Some(to) = new.reaches {
        change
            .prepare_cached(
                "INSERT INTO progress (campaign, person, stage, finished) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT DO UPDATE SET stage = ?3, finished = max(finished, ?4)",
            )?
            .execute(params![
                new.campaign.as_bytes(),
                new.person.as_bytes(),
                to.stage.as_bytes(),
                to.finished,
            ])?;
    }
    Ok(event.number)
}

impl MadeFrom {
    fn blobs(&self) -> impl Iterator<Item = Blob> + '_ {
        let pages = self.stages.iter().flat_map(|s| [Some(s.page), s.again]);
        pages.flatten().chain([self.people])
    }
}

impl Store {
    pub fn open(folder: &Path) -> Result<Self> {
        private_folder(folder)?;
        let (path, _) = private_file(folder, DATABASE)?;
        let mut db = Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(10))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        // A commit is on the disk when it returns, also if the power fails.
        db.pragma_update(None, "synchronous", "FULL")?;
        // What is deleted is overwritten.
        db.pragma_update(None, "secure_delete", true)?;
        let change = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: i64 = change.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > VERSION {
            bail!(
                "{} was used by a newer siphon-agent. Update this one",
                folder.display()
            );
        }
        if version < 1 {
            change.execute_batch(TABLES)?;
        }
        if version < 2 {
            change.execute_batch(CAMPAIGNS)?;
        }
        if version < 3 {
            change.execute_batch(OLDER)?;
        }
        if version < VERSION {
            change.pragma_update(None, "user_version", VERSION)?;
        }
        change.commit()?;
        Ok(Self {
            progress: RwLock::new(read_progress(&db)?),
            db: Mutex::new(db),
            delivery: Mutex::default(),
        })
    }

    pub(crate) fn db(&self) -> MutexGuard<'_, Connection> {
        // A transaction that a panic interrupted was rolled back.
        self.db.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn progress(&self) -> RwLockWriteGuard<'_, Progress> {
        self.progress
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn delivery(&self) -> MutexGuard<'_, Delivery> {
        self.delivery.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ---- identity ----

    pub fn identity(&self) -> Result<Option<Identity>> {
        let db = self.db();
        let row = db
            .query_row(
                "SELECT agent, server, server_key, key, pin FROM identity",
                [],
                |r| {
                    Ok((
                        uuid(r, 0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, [u8; 32]>(2)?,
                        r.get::<_, [u8; 32]>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((agent, server, server_key, key, pin)) = row else {
            return Ok(None);
        };
        Ok(Some(Identity {
            agent,
            server,
            server_key: VerifyingKey::from_bytes(&server_key)?,
            key: SigningKey::from_bytes(&key),
            pin,
        }))
    }

    /// Becomes another agent. Events that wait stay and are delivered under the new identity; the state was meant for the old one. For another server everything goes: call
    /// this only when nothing waits for the old one.
    pub fn set_identity(&self, new: &Identity) -> Result<()> {
        let old = self.identity()?;
        let other = old.is_some_and(|old| old.server_key != new.server_key);
        let mut db = self.db();
        let change = db.transaction()?;
        change.execute_batch(
            "DELETE FROM state; DELETE FROM older; UPDATE numbers SET status = '';",
        )?;
        if other {
            change.execute_batch(
                "DELETE FROM events; DELETE FROM blobs; DELETE FROM keys; DELETE FROM progress; \
                 DELETE FROM ended; DELETE FROM old_links;",
            )?;
        }
        change.execute(
            "INSERT OR REPLACE INTO identity (one, agent, server, server_key, key, pin) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5)",
            params![
                new.agent.as_bytes(),
                new.server,
                new.server_key.as_bytes(),
                new.key.to_bytes().as_slice(),
                new.pin,
            ],
        )?;
        change.commit()?;
        if other {
            self.progress().clear();
        }
        Ok(())
    }

    /// The only key to accept from the server; `None` for any certificate this machine trusts.
    pub fn set_pin(&self, pin: Option<&str>) -> Result<()> {
        self.db().execute("UPDATE identity SET pin = ?1", [pin])?;
        Ok(())
    }

    // ---- state ----

    /// The last state that was applied, as the server signed it.
    pub fn state(&self) -> Result<Option<SignedState>> {
        let text: Option<String> = self
            .db()
            .query_row("SELECT signed FROM state", [], |r| r.get(0))
            .optional()?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    /// Notes also which campaigns are over with it, for [`Self::tidy`], and which ones have to go on
    /// with something `older`, also after a restart.
    pub fn set_state(&self, state: &SignedState, older: &Older) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        let before: Option<String> = change
            .query_row("SELECT signed FROM state", [], |r| r.get(0))
            .optional()?;
        let before = before.and_then(|text| serde_json::from_str(&text).ok());
        let before = before.as_ref().map(campaigns).unwrap_or_default();
        let now: HashSet<Uuid> = campaigns(state).iter().map(|c| c.id).collect();
        for gone in before.iter().filter(|c| !now.contains(&c.id)) {
            change.execute(
                "INSERT OR REPLACE INTO ended (campaign, site, people) VALUES (?1, ?2, ?3)",
                params![
                    gone.id.as_bytes(),
                    gone.site.as_bytes(),
                    gone.people.sha256.as_bytes(),
                ],
            )?;
        }
        change.execute(
            "INSERT OR REPLACE INTO state (one, signed) VALUES (1, ?1)",
            [serde_json::to_string(state)?],
        )?;
        change.execute("DELETE FROM older", [])?;
        for (campaign, made_from) in older {
            change.execute(
                "INSERT INTO older (campaign, made_from) VALUES (?1, ?2)",
                params![campaign.as_bytes(), serde_json::to_string(made_from)?],
            )?;
        }
        change.commit()?;
        Ok(())
    }

    /// See [`Self::set_state`].
    pub fn older(&self) -> Result<Older> {
        let db = self.db();
        let mut query = db.prepare("SELECT campaign, made_from FROM older")?;
        let rows = query.query_map([], |r| Ok((uuid(r, 0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (campaign, made_from) = row?;
            Ok((campaign, serde_json::from_str(&made_from)?))
        })
        .collect()
    }

    /// Deletes everything that neither the state needs any more nor campaigns that go on with
    /// something `older`: pages, people, how far they got, and the keys of sites that are gone. Of
    /// campaigns that are over only the hashes of their links stay, as long as the site is there.
    /// Afterwards nothing of the rest is in the files.
    pub fn tidy(&self, state: &WantedState, older: &Older) -> Result<()> {
        let mut db = self.db();
        let change = db.transaction()?;
        let ended: Vec<(Uuid, Uuid, [u8; 32])> = {
            let mut query = change.prepare("SELECT campaign, site, people FROM ended")?;
            let rows = query.query_map([], |r| Ok((uuid(r, 0)?, uuid(r, 1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (campaign, site, people) in &ended {
            // One that is back is not over.
            if state.campaigns.iter().any(|c| c.id == *campaign) {
                continue;
            }
            let list: Option<Vec<u8>> = change
                .query_row("SELECT data FROM blobs WHERE sha256 = ?1", [people], |r| {
                    r.get(0)
                })
                .optional()?;
            let list = list.and_then(|list| serde_json::from_slice::<Vec<Person>>(&list).ok());
            for person in list.iter().flatten() {
                change.execute(
                    "INSERT OR IGNORE INTO old_links (site, link) VALUES (?1, ?2)",
                    params![site.as_bytes(), person.token.as_bytes()],
                )?;
            }
        }
        change.execute("DELETE FROM ended", [])?;
        let blobs = older.iter().flat_map(|(_, made_from)| made_from.blobs());
        let blobs = state.blobs().chain(blobs);
        let keep: HashSet<[u8; 32]> = blobs.map(|b| *b.sha256.as_bytes()).collect();
        delete_others(&change, "blobs", "sha256", |key| {
            <[u8; 32]>::try_from(key).is_ok_and(|key| keep.contains(&key))
        })?;
        let is = |id: &Uuid, key: &[u8]| id.as_bytes() == key;
        delete_others(&change, "progress", "campaign", |key| {
            state.campaigns.iter().any(|c| is(&c.id, key))
        })?;
        delete_others(&change, "older", "campaign", |key| {
            older.iter().any(|(campaign, _)| is(campaign, key))
        })?;
        for table in ["old_links", "keys"] {
            delete_others(&change, table, "site", |key| {
                state.sites.iter().any(|s| is(&s.id, key))
            })?;
        }
        change.commit()?;
        self.progress()
            .retain(|(campaign, _), _| state.campaigns.iter().any(|c| c.id == *campaign));
        // Until then the old pages of the database are still in its main file.
        let busy: bool = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            r.get::<_, bool>(0)
        })?;
        if busy {
            bail!("another program is reading the agent's folder");
        }
        Ok(())
    }

    pub fn old_links(&self) -> Result<OldLinks> {
        let db = self.db();
        let mut query = db.prepare("SELECT site, link FROM old_links")?;
        let rows = query.query_map([], |r| Ok((uuid(r, 0)?, r.get::<_, [u8; 32]>(1)?)))?;
        let mut links = OldLinks::new();
        for row in rows {
            let (site, link) = row?;
            links
                .entry(site)
                .or_default()
                .insert(TokenHash::from_bytes(link));
        }
        Ok(links)
    }

    /// `None` when it is not here, or damaged. Then the agent has to ask the server for it.
    pub fn blob(&self, digest: &Digest) -> Result<Option<Vec<u8>>> {
        let key = [digest.as_bytes()];
        let db = self.db();
        let data: Option<Vec<u8>> = db
            .query_row("SELECT data FROM blobs WHERE sha256 = ?1", key, |r| {
                r.get(0)
            })
            .optional()?;
        if data.as_ref().is_some_and(|d| Digest::of(d) != *digest) {
            tracing::error!("something in the agent's folder is damaged and is fetched again");
            return Ok(None);
        }
        Ok(data)
    }

    /// The names of all content that is here.
    pub fn blobs(&self) -> Result<HashSet<Digest>> {
        let db = self.db();
        let mut query = db.prepare_cached("SELECT sha256 FROM blobs")?;
        let rows = query.query_map([], |r| r.get(0).map(Digest::from_bytes))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Also in the place of something damaged.
    pub fn add_blob(&self, data: &[u8]) -> Result<()> {
        self.db().execute(
            "INSERT OR REPLACE INTO blobs (sha256, data) VALUES (?1, ?2)",
            params![Digest::of(data).as_bytes(), data],
        )?;
        Ok(())
    }

    // ---- certificates ----

    /// The private key this machine made for a site, as PEM.
    pub fn key(&self, site: Uuid) -> Result<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT key FROM keys WHERE site = ?1",
                [site.as_bytes()],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Keeps a new key, unless the site has one already; returns the one that counts from now on.
    pub fn keep_key(&self, site: Uuid, new: &str) -> Result<String> {
        let mut db = self.db();
        let change = db.transaction()?;
        change.execute(
            "INSERT OR IGNORE INTO keys (site, key) VALUES (?1, ?2)",
            params![site.as_bytes(), new],
        )?;
        let kept = change.query_row(
            "SELECT key FROM keys WHERE site = ?1",
            [site.as_bytes()],
            |r| r.get(0),
        )?;
        change.commit()?;
        Ok(kept)
    }

    // ---- events ----

    /// Where the last form of a person led them, if they sent one.
    pub fn reached(&self, campaign: Uuid, person: Uuid) -> Option<Reached> {
        let progress = self.progress.read().unwrap_or_else(PoisonError::into_inner);
        progress.get(&(campaign, person)).copied()
    }

    /// Returns the last number when all of them are safely on the disk, together with the progress.
    /// Either all are or none is.
    pub fn add_events(&self, new: &[NewEvent]) -> Result<u64> {
        let done = self.add_all(&[new.to_vec()]).pop();
        done.context("Nothing was written")?
    }

    /// The same for the events of many people with one change on the disk, which is what takes
    /// time. What cannot be kept harms none of the others.
    pub fn add_all(&self, all: &[Vec<NewEvent>]) -> Vec<Result<u64>> {
        let mut db = self.db();
        let done = match add_all(&mut db, all) {
            Ok(done) => done,
            Err(e) => return all.iter().map(|_| Err(anyhow!("{e:#}"))).collect(),
        };
        let mut progress = self.progress();
        let kept = all.iter().zip(&done).filter(|(_, done)| done.is_ok());
        for event in kept.flat_map(|(events, _)| events) {
            let Some(to) = event.reaches else { continue };
            let now = progress.entry((event.campaign, event.person)).or_insert(to);
            *now = Reached {
                stage: to.stage,
                finished: now.finished || to.finished,
            };
        }
        done
    }

    /// The first events that the server has not confirmed, at most `limit`. Those that this program
    /// cannot read are left out.
    pub fn undelivered(&self, limit: usize) -> Result<Vec<Event>> {
        let confirmed = signed(self.delivery().confirmed)?;
        let db = self.db();
        let mut query = db
            .prepare_cached("SELECT number, event FROM events WHERE number > ?1 ORDER BY number")?;
        let mut rows = query.query([confirmed])?;
        let mut events = Vec::new();
        while events.len() < limit
            && let Some(row) = rows.next()?
        {
            let number = unsigned(row.get(0)?);
            let text = row.get_ref(1)?.as_bytes()?;
            match serde_json::from_slice::<Event>(text) {
                Ok(event) => events.push(Event { number, ..event }),
                Err(e) => {
                    if self.delivery().unreadable.insert(number) {
                        tracing::error!("result {number} cannot be read: {e}");
                    }
                }
            }
        }
        Ok(events)
    }

    /// How many events the server has not confirmed.
    pub fn held(&self) -> Result<u64> {
        let (confirmed, kept) = {
            let delivery = self.delivery();
            let kept = delivery.unreadable.range(..=delivery.confirmed).count();
            (delivery.confirmed, kept)
        };
        let count = "SELECT count(*) FROM events WHERE number > ?1";
        let count: i64 = self
            .db()
            .query_row(count, [signed(confirmed)?], |r| r.get(0))?;
        Ok(unsigned(count) + u64::try_from(kept)?)
    }

    /// How many of them this program cannot read.
    pub fn unreadable(&self) -> usize {
        self.delivery().unreadable.len()
    }

    pub fn last_number(&self) -> Result<u64> {
        let last = "SELECT last FROM numbers";
        let last: i64 = self.db().query_row(last, [], |r| r.get(0))?;
        Ok(unsigned(last))
    }

    /// The server confirmed everything up to this number: from now on only the server has it. Fails
    /// when it cannot be deleted yet; it does not wait for the server any more in any case.
    pub fn delivered(&self, up_to: u64) -> Result<bool> {
        let mut delivery = self.delivery();
        delivery.confirmed = delivery.confirmed.max(up_to);
        drop(delivery);
        self.delete_confirmed()
    }

    /// Returns whether there was something to delete.
    pub fn delete_confirmed(&self) -> Result<bool> {
        let (up_to, kept) = {
            let delivery = self.delivery();
            if delivery.deleted >= delivery.confirmed {
                return Ok(false);
            }
            let kept = serde_json::to_string(&delivery.unreadable)?;
            (delivery.confirmed, kept)
        };
        self.db().execute(
            "DELETE FROM events WHERE number <= ?1 \
             AND number NOT IN (SELECT value FROM json_each(?2))",
            params![signed(up_to)?, kept],
        )?;
        self.delivery().deleted = up_to;
        Ok(true)
    }

    // ---- this machine ----

    /// Somebody ran `siphon-agent stop`.
    pub fn stopped_here(&self) -> Result<bool> {
        Ok(self
            .db()
            .query_row("SELECT stopped_here FROM numbers", [], |r| r.get(0))?)
    }

    pub fn set_stopped_here(&self, stopped: bool) -> Result<()> {
        self.db()
            .execute("UPDATE numbers SET stopped_here = ?1", [stopped])?;
        Ok(())
    }

    /// What the running agent said about itself last, as JSON.
    pub fn status(&self) -> Result<String> {
        Ok(self
            .db()
            .query_row("SELECT status FROM numbers", [], |r| r.get(0))?)
    }

    pub fn set_status(&self, json: &str) -> Result<()> {
        self.db()
            .execute("UPDATE numbers SET status = ?1", [json])?;
        Ok(())
    }

    /// Fails with an explanation when the machine is not an agent yet.
    pub fn expect_identity(&self) -> Result<Identity> {
        self.identity()?.ok_or_else(|| {
            anyhow!(
                "This machine is not set up as an agent. In SIPHON, add one under Agents and run the command from there"
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use siphon_protocol::link::Token;
    use siphon_protocol::state::{Site, Version};

    use super::*;

    fn event() -> NewEvent {
        NewEvent {
            id: Uuid::new_v4(),
            engagement: Uuid::new_v4(),
            campaign: Uuid::new_v4(),
            person: Uuid::new_v4(),
            test: false,
            kind: EventKind::Submitted,
            stage: Uuid::new_v4(),
            at: Utc::now(),
            sealed: vec![3; 60],
            reaches: None,
        }
    }

    #[test]
    fn events_from_many_threads_have_no_gap_and_survive_a_crash() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        std::thread::scope(|threads| {
            for _ in 0..8 {
                threads.spawn(|| {
                    for _ in 0..125 {
                        store.add_events(&[event()]).unwrap();
                    }
                });
            }
        });
        // As a killed program leaves the folder: nothing was closed or tidied up.
        let left = tempfile::tempdir().unwrap();
        for entry in fs::read_dir(folder.path()).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), left.path().join(entry.file_name())).unwrap();
        }
        let after = Store::open(left.path()).unwrap();
        let events = after.undelivered(2000).unwrap();
        let numbers: Vec<u64> = events.iter().map(|e| e.number).collect();
        assert_eq!(numbers, (1..=1000).collect::<Vec<_>>());
        assert_eq!(after.add_events(&[event()]).unwrap(), 1001);
    }

    #[test]
    fn what_the_server_has_is_deleted_here() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        for _ in 0..5 {
            store.add_events(&[event()]).unwrap();
        }
        let rows = || -> i64 {
            let count = "SELECT count(*) FROM events";
            store.db().query_row(count, [], |r| r.get(0)).unwrap()
        };
        store.delivered(3).unwrap();
        assert_eq!(rows(), 2);
        let left = store.undelivered(10).unwrap();
        assert_eq!(left.iter().map(|e| e.number).collect::<Vec<_>>(), [4, 5]);
        assert_eq!(store.held().unwrap(), 2);
        store.delivered(5).unwrap();
        assert_eq!((rows(), store.held().unwrap()), (0, 0));
        // A number is never given twice.
        assert_eq!(store.add_events(&[event()]).unwrap(), 6);
    }

    #[test]
    fn only_its_own_user_can_read_the_folder() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join("a/b");
        let store = Store::open(&folder).unwrap();
        let _lock = lock(&folder).unwrap();
        store.add_events(&[event()]).unwrap();
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        let files: Vec<PathBuf> = fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert!(files.len() >= 3, "database, its log and the lock");
        for file in files {
            assert_eq!(mode(&file), 0o600, "{}", file.display());
        }

        // One that was open to others is closed.
        drop(store);
        fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
        Store::open(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
    }

    #[test]
    fn one_agent_for_each_folder() {
        let folder = tempfile::tempdir().unwrap();
        let first = lock(folder.path()).unwrap();
        let second = lock(folder.path()).err().unwrap().to_string();
        assert!(second.contains("is running"), "{second}");
        drop(first);
        lock(folder.path()).unwrap();
    }

    #[test]
    fn a_newer_folder_is_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        store
            .db()
            .pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(store);
        let error = Store::open(folder.path()).err().unwrap().to_string();
        assert!(error.contains("newer siphon-agent"), "{error}");
    }

    const PAGE: &str = "<h1>Questions for the staff</h1>";

    fn signed(state: &WantedState) -> SignedState {
        state.sign(&SigningKey::generate()).unwrap()
    }

    /// Two campaigns at one site, with their pages and people.
    fn state(store: &Store) -> (WantedState, [TokenHash; 2]) {
        let mut state = WantedState::empty(
            Uuid::new_v4(),
            Version {
                epoch: 1,
                counter: 1,
            },
        );
        let site = Site {
            id: Uuid::new_v4(),
            host: "portal.example.com".into(),
            port: 443,
            tls: None,
            neutral: None,
        };
        let links = ["Rumpelstiltskin", "Rapunzel"].map(|name| {
            let token = Token::random().hash();
            let people = [Person {
                id: Uuid::new_v4(),
                token,
                test: false,
                values: [("first_name".to_string(), name.to_string())].into(),
            }];
            let people = serde_json::to_vec(&people).unwrap();
            let page = format!("{PAGE} {name}").into_bytes();
            store.add_blob(&people).unwrap();
            store.add_blob(&page).unwrap();
            state.campaigns.push(Campaign {
                id: Uuid::new_v4(),
                engagement: Uuid::new_v4(),
                site: site.id,
                public_key: siphon_protocol::seal::generate().1,
                serve: true,
                from: Utc::now(),
                until: Utc::now(),
                stages: vec![Stage {
                    id: Uuid::new_v4(),
                    slug: "start".into(),
                    page: Blob::of(&page),
                    again: None,
                    fields: vec![],
                    rules: vec![],
                }],
                redirect: None,
                close_links: true,
                people: Blob::of(&people),
                visitors: None,
            });
            token
        });
        state.sites.push(site);
        (state, links)
    }

    fn holds(folder: &Path, what: &str) -> bool {
        fs::read_dir(folder)
            .unwrap()
            .map(|f| fs::read(f.unwrap().path()).unwrap())
            .any(|f| f.windows(what.len()).any(|w| w == what.as_bytes()))
    }

    #[test]
    fn of_an_ended_campaign_only_its_links_stay() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let (mut state, [ended, goes_on]) = state(&store);
        store.set_state(&signed(&state), &vec![]).unwrap();
        store.tidy(&state, &vec![]).unwrap();
        assert_eq!(store.old_links().unwrap(), OldLinks::new());
        let [first, second] = [0, 1].map(|n| state.campaigns[n].id);
        let person = Uuid::new_v4();
        for campaign in [first, second] {
            let stage = Uuid::new_v4();
            let mut event = event();
            (event.campaign, event.person) = (campaign, person);
            event.reaches = Some(Reached {
                stage,
                finished: true,
            });
            store.add_events(&[event]).unwrap();
        }
        store.delivered(2).unwrap();

        state.campaigns.remove(0);
        store.set_state(&signed(&state), &vec![]).unwrap();
        // The program can end here, before it has tidied up.
        drop(store);
        let store = Store::open(folder.path()).unwrap();
        store.tidy(&state, &vec![]).unwrap();
        let site = state.sites[0].id;
        assert_eq!(store.old_links().unwrap(), [(site, [ended].into())].into());
        assert_eq!(store.reached(first, person), None);
        assert!(store.reached(second, person).unwrap().finished);
        assert!(!holds(folder.path(), "Rumpelstiltskin"));
        assert!(holds(folder.path(), "Rapunzel") && holds(folder.path(), PAGE));

        // When the site is gone, nobody can open its links.
        state.campaigns.clear();
        store.set_state(&signed(&state), &vec![]).unwrap();
        store.tidy(&state, &vec![]).unwrap();
        let both: HashSet<TokenHash> = [ended, goes_on].into();
        assert_eq!(store.old_links().unwrap(), [(site, both)].into());
        state.sites.clear();
        store.tidy(&state, &vec![]).unwrap();
        assert_eq!(store.old_links().unwrap(), OldLinks::new());
        assert!(!holds(folder.path(), "Rapunzel") && !holds(folder.path(), PAGE));
    }

    #[test]
    fn whoever_got_to_the_end_did_so_for_good() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let [end, start] = [(); 2].map(|()| Uuid::new_v4());
        let mut new = event();
        for (stage, finished) in [(end, true), (start, false)] {
            new.id = Uuid::new_v4();
            new.reaches = Some(Reached { stage, finished });
            store.add_events(std::slice::from_ref(&new)).unwrap();
            let expected = Reached {
                stage,
                finished: true,
            };
            assert_eq!(store.reached(new.campaign, new.person), Some(expected));
        }
    }

    #[test]
    fn events_of_one_moment_are_kept_together() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let twice = event();
        assert!(store.add_events(&[event(), twice.clone(), twice]).is_err());
        assert_eq!(
            (store.held().unwrap(), store.last_number().unwrap()),
            (0, 0)
        );
        assert_eq!(store.add_events(&[event(), event()]).unwrap(), 2);
    }

    /// Many people wait for the same change on the disk, but only for their own events.
    #[test]
    fn what_cannot_be_kept_harms_nobody_else() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let (twice, mut good) = (event(), event());
        let stage = Uuid::new_v4();
        let to = Reached {
            stage,
            finished: false,
        };
        good.reaches = Some(to);
        let mut bad = event();
        bad.reaches = Some(to);
        let all = [
            vec![event()],
            vec![bad.clone(), twice.clone(), twice],
            vec![good.clone(), event()],
        ];
        let done = store.add_all(&all).into_iter().map(|d| d.ok());
        assert_eq!(done.collect::<Vec<_>>(), [Some(1), None, Some(3)]);
        let numbers = store.undelivered(10).unwrap();
        let numbers: Vec<u64> = numbers.iter().map(|e| e.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        for store in [&store, &Store::open(folder.path()).unwrap()] {
            assert_eq!(store.reached(good.campaign, good.person), Some(to));
            assert_eq!(store.reached(bad.campaign, bad.person), None);
        }
    }

    #[test]
    fn a_folder_of_a_version_before_is_taken_over() {
        for (version, tables) in [(1, vec![TABLES]), (2, vec![TABLES, CAMPAIGNS])] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join(DATABASE);
            let db = Connection::open(&path).unwrap();
            for part in tables {
                db.execute_batch(part).unwrap();
            }
            db.pragma_update(None, "user_version", version).unwrap();
            let ids = [(); 3].map(|()| Uuid::new_v4());
            db.execute(
                "INSERT INTO progress (campaign, person, stage) VALUES (?1, ?2, ?3)",
                ids.map(Uuid::into_bytes),
            )
            .unwrap();
            drop(db);
            for _ in 0..2 {
                let store = Store::open(folder.path()).unwrap();
                let expected = Reached {
                    stage: ids[2],
                    finished: false,
                };
                assert_eq!(store.reached(ids[0], ids[1]), Some(expected));
                assert_eq!(store.old_links().unwrap(), OldLinks::new());
                assert_eq!(store.older().unwrap(), vec![]);
            }
        }
    }

    #[test]
    fn another_server_finds_nothing_of_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path()).unwrap();
        let identity = || Identity {
            agent: Uuid::new_v4(),
            server: "https://siphon.example.com".into(),
            server_key: SigningKey::generate().public(),
            key: SigningKey::generate(),
            pin: None,
        };
        let first = identity();
        store.set_identity(&first).unwrap();
        let (mut state, _) = state(&store);
        store.set_state(&signed(&state), &vec![]).unwrap();
        store.keep_key(state.sites[0].id, "PRIVATE KEY").unwrap();
        let mut event = event();
        event.reaches = Some(Reached {
            stage: Uuid::new_v4(),
            finished: true,
        });
        store.add_events(&[event.clone()]).unwrap();
        store
            .set_status(r#"{"problem":"Rumpelstiltskin"}"#)
            .unwrap();
        // One campaign ended and is tidied up, the other only ended.
        for tidied in [true, false] {
            state.campaigns.pop();
            store.set_state(&signed(&state), &vec![]).unwrap();
            if tidied {
                store.tidy(&state, &vec![]).unwrap();
            }
        }
        let filled = || -> Vec<&str> {
            let tables = [
                "state",
                "blobs",
                "keys",
                "progress",
                "ended",
                "old_links",
                "events",
            ];
            let has = |table: &&str| -> bool {
                let any = format!("SELECT EXISTS (SELECT 1 FROM {table})");
                store.db().query_row(&any, [], |r| r.get(0)).unwrap()
            };
            tables.into_iter().filter(has).collect()
        };
        assert_eq!(filled().len(), 6, "{:?}", filled());

        // The same server under another name still needs most of it.
        let mut again = identity();
        again.server_key = first.server_key;
        store.set_identity(&again).unwrap();
        assert!(filled().contains(&"keys") && filled().contains(&"events"));

        store.set_identity(&identity()).unwrap();
        assert_eq!(filled(), [""; 0]);
        assert_eq!(store.reached(event.campaign, event.person), None);
        drop(store);
        for what in ["PRIVATE KEY", "Rumpelstiltskin", "Rapunzel"] {
            assert!(!holds(folder.path(), what), "{what}");
        }
    }
}
