//! What people did and typed, as agents deliver it.
//!
//! Agents seal what they deliver and cannot read it any more. The server opens each event once,
//! soon after it arrived, and keeps the parts by what they are: from where it came, the answers,
//! and apart from them the passwords. The original stays as it is, and the audit log gets its
//! fingerprint, so [`verify`] finds out what was changed later.

pub mod choices;
pub mod compare;
pub(crate) mod departments;
pub mod hints;
pub mod marks;
pub mod pace;
pub mod programs;
pub mod progress;
pub mod review;
mod typed;
mod verify;

use std::collections::hash_map::Entry::Vacant;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use siphon_db::Cipher;
use siphon_db::agent_events::EventRow;
use siphon_db::results::{
    self as db, Delivered, Earlier, KnownPassword, NewPassword, NewSubmission, Opened, Opening,
    SentRow,
};
use siphon_db::sqlx::PgExecutor;
use siphon_protocol::message::Details;
use siphon_protocol::rules::{ANSWERS_MAX, REPEATS_MAX};
use siphon_protocol::seal::{self, PrivateKey};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub use typed::Answer;
pub use verify::{Verified, verify};

use crate::audit::Entry;
use crate::countries::Data;
use crate::pages::FIELDS_MAX;
use crate::scenarios::aside;
use crate::{ApiError, AppContext};
use marks::{Mark, Sent};
use typed::{Pages, Typed};

/// So many events are opened at once.
const BATCH: i64 = 200;
/// Most passwords in one form.
const PASSWORDS_MAX: usize = FIELDS_MAX * REPEATS_MAX;
/// How often it is looked for events that another server left behind.
const LOOK: Duration = Duration::from_secs(30);

/// Opens what arrives, until `end`. Any number of servers can do this at the same time.
pub async fn run(ctx: AppContext, end: CancellationToken) {
    let work = async {
        let mut tried_again = false;
        loop {
            let done = async {
                if !tried_again {
                    try_again(&ctx).await?;
                    tried_again = true;
                }
                // First what is new: nothing may hold it up.
                open_events(&ctx).await?;
                read_again(&ctx).await
            };
            if let Err(e) = done.await {
                tracing::warn!("results are not opened at the moment: {}", e.message());
            }
            let _ = tokio::time::timeout(LOOK, ctx.arrived.notified()).await;
        }
    };
    // Whatever is not finished is undone, and begins anew next time.
    tokio::select! {
        () = end.cancelled() => {}
        () = work => {}
    }
}

/// Opens every event that nobody looked into yet, and returns how many there were. One that cannot
/// be opened stays and is marked.
pub async fn open_events(ctx: &AppContext) -> Result<usize, ApiError> {
    let mut all = 0;
    loop {
        let mut opening = Opening::begin(&ctx.db.pool).await?;
        let events = opening.new_ones(BATCH).await?;
        if events.is_empty() {
            return Ok(all);
        }
        all += events.len();
        open(ctx, opening, events).await?;
    }
}

/// Tries the events with a problem once more: a key can be back, or this version knows more than
/// the last one. Returns how many have none any more.
pub async fn try_again(ctx: &AppContext) -> Result<usize, ApiError> {
    let all = db::with_problem(&ctx.db.pool).await?;
    let mut solved = 0;
    for ids in portions(all) {
        let mut opening = Opening::begin(&ctx.db.pool).await?;
        let events = opening.again(&ids).await?;
        solved += open(ctx, opening, events).await?;
    }
    Ok(solved)
}

/// So many of them as are not too much at once. Each has its size.
fn portions(all: Vec<(Uuid, i64)>) -> Vec<Vec<Uuid>> {
    let mut portions: Vec<Vec<Uuid>> = Vec::new();
    let mut size = 0;
    for (id, more) in all {
        size += more;
        match portions.last_mut() {
            Some(last) if last.len() < BATCH as usize && size <= db::PORTION => last.push(id),
            _ => {
                portions.push(vec![id]);
                size = more;
            }
        }
    }
    portions
}

/// Reads the answers of corrected pages once more: what somebody calls a password now is locked,
/// also where it was typed before. Returns how many forms changed.
pub async fn read_again(ctx: &AppContext) -> Result<usize, ApiError> {
    let pool = &ctx.db.pool;
    let mut changed = 0;
    for (campaign, version) in db::corrected(pool).await? {
        let mut complete = true;
        let mut pages = Pages::of(ctx, campaign).await?;
        let mut last = Uuid::nil();
        loop {
            let forms = db::forms(pool, campaign, last).await?;
            let Some(newest) = forms.last() else { break };
            last = newest.id;
            let cipher = ctx.cipher.clone();
            let work = move || {
                let open = forms.iter().filter(|f| {
                    let answers = cipher.dec_json::<Vec<Answer>>(&f.answers);
                    // A damaged one holds up nobody.
                    answers.is_ok_and(|a| pages.locks_more(f.stage, f.at, &a))
                });
                let ids = open.map(|f| (f.id, f.size)).collect();
                (portions(ids), pages)
            };
            let open;
            (open, pages) = aside(work).await?;
            for ids in open {
                let done = lock(ctx, campaign, &ids).await?;
                complete &= done == ids.len();
                changed += done;
            }
        }
        // What cannot be opened at the moment is tried again later.
        if complete {
            db::read_with(pool, campaign, version).await?;
        }
    }
    Ok(changed)
}

/// Makes these submissions of a campaign anew from what arrived. Returns how many there are.
async fn lock(ctx: &AppContext, campaign: Uuid, ids: &[Uuid]) -> Result<usize, ApiError> {
    let mut opening = Opening::begin(&ctx.db.pool).await?;
    let events = opening.opened(ids).await?;
    let mut all = look_into(ctx, events).await?;
    // Without their key the others stay as they are.
    all.retain(|r| r.problem.is_none());
    let known = opening.passwords(&typists(&all)).await?;
    let cipher = ctx.cipher.clone();
    let work = move || sealed(&cipher, &all, &known).map(|parts| (all, parts));
    let (all, parts) = aside(work).await??;
    let (submissions, passwords) = typed_parts(&all, &parts);
    let stored = opening.replace(&submissions, &passwords, campaign);
    let reopened = stored.await?;
    let reason = "What was typed before is a password now, because a page was corrected.";
    let entries = verify::reopened(ctx, &all, &reopened, reason)?;
    let entries: Vec<_> = entries.iter().map(Entry::row).collect();
    opening.finish(&entries).await?;
    tell(ctx, reopened).await;
    Ok(all.len())
}

/// Why an event cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    Damaged,
    Locked,
    Unknown,
    TooMuch,
}

impl Problem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Damaged => "damaged",
            Self::Locked => "locked",
            Self::Unknown => "unknown",
            Self::TooMuch => "too_much",
        }
    }
}

/// What a stored problem means, for people.
pub fn explained(problem: &str) -> &'static str {
    match problem {
        "locked" => {
            "The key of its engagement cannot be read. Check ENCRYPTION_KEYS in app.env, then \
             restart SIPHON."
        }
        "unknown" => "It names a campaign, person or page that SIPHON does not know.",
        "too_much" => {
            "It has more answers than a page can ask for, so somebody made it by hand or changed \
             the agent."
        }
        _ => "It is damaged, or was not made for this engagement.",
    }
}

/// The keys that open what was sealed for engagements, each read once.
#[derive(Default)]
struct Keys(HashMap<Uuid, Option<PrivateKey>>);

impl Keys {
    async fn read(
        &mut self,
        db: impl PgExecutor<'_>,
        cipher: &Cipher,
        engagement: Uuid,
    ) -> Result<(), ApiError> {
        if let Vacant(place) = self.0.entry(engagement) {
            let sealed = siphon_db::engagements::private_key(db, engagement).await?;
            let key = sealed.and_then(|s| cipher.dec_bytes(&s).ok());
            place.insert(key.and_then(|k| PrivateKey::from_bytes(&k).ok()));
        }
        Ok(())
    }

    /// `None` when it cannot be read.
    fn of(&self, engagement: Uuid) -> Option<&PrivateKey> {
        self.0.get(&engagement)?.as_ref()
    }
}

fn details_of(event: &EventRow, key: Option<&PrivateKey>) -> Result<Details, Problem> {
    let key = key.ok_or(Problem::Locked)?;
    let plain = seal::open(key, event.id.as_bytes(), &event.sealed);
    let plain = plain.map_err(|_| Problem::Damaged)?;
    serde_json::from_slice(&plain).map_err(|_| Problem::Damaged)
}

/// When something happened by the clock of this server, from the time that an agent said and how
/// far its clock was ahead.
fn by_our_clock(at: DateTime<Utc>, ahead_ms: i64) -> DateTime<Utc> {
    let ahead = TimeDelta::try_milliseconds(ahead_ms);
    ahead
        .and_then(|ahead| at.checked_sub_signed(ahead))
        .unwrap_or(at)
}

/// From where something was done, as it is kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Origin {
    pub ip: String,
    /// Where the address belonged to when it arrived; `None` when nobody knows.
    pub country: Option<String>,
    pub user_agent: String,
    /// It asked only for the head of the page.
    #[serde(default)]
    pub head: bool,
}

impl Origin {
    fn of(details: Details, countries: Option<&Data>) -> Self {
        let address = details.ip.parse::<IpAddr>().ok();
        let country = address.and_then(|a| countries?.country_of(a.to_canonical()));
        Self {
            country: country.map(String::from),
            ip: details.ip,
            user_agent: details.user_agent,
            head: details.head,
        }
    }

    /// `at` is by the clock of this server.
    fn event<'a>(&'a self, kind: &'a str, stage: Uuid, at: DateTime<Utc>) -> marks::Event<'a> {
        marks::Event {
            kind,
            stage,
            at,
            ip: &self.ip,
            user_agent: &self.user_agent,
            head: self.head,
        }
    }
}

/// An event after a look into it.
struct Read {
    event: Delivered,
    origin: Option<Origin>,
    problem: Option<Problem>,
    typed: Option<Typed>,
}

/// What is needed to look into events.
struct Tools {
    keys: Keys,
    /// Of the campaigns that got answers.
    pages: HashMap<Uuid, Pages>,
    countries: Option<Arc<Data>>,
}

impl Tools {
    async fn gather(ctx: &AppContext, events: &[Delivered]) -> Result<Self, ApiError> {
        let mut tools = Self {
            keys: Keys::default(),
            pages: HashMap::new(),
            // Without them a visit still is one.
            countries: ctx.countries.data(ctx).await?.ok(),
        };
        for e in events {
            let of = e.event.engagement_id;
            tools.keys.read(&ctx.db.pool, &ctx.cipher, of).await?;
            let typed = e.who.is_some() && e.event.kind == "submitted";
            if typed && let Vacant(place) = tools.pages.entry(e.event.campaign_id) {
                place.insert(Pages::of(ctx, e.event.campaign_id).await?);
            }
        }
        Ok(tools)
    }

    fn read(&self, event: Delivered) -> Read {
        let mut read = Read {
            event,
            origin: None,
            problem: None,
            typed: None,
        };
        let e = &read.event.event;
        match details_of(e, self.keys.of(e.engagement_id)) {
            Ok(mut details) => {
                let submitted = e.kind == "submitted";
                let fields = std::mem::take(&mut details.fields);
                let mut too_much = fields.len() > ANSWERS_MAX;
                if submitted && read.event.who.is_some() && !too_much {
                    let pages = self.pages.get(&e.campaign_id);
                    read.typed = pages.and_then(|p| p.read(e.stage_id, e.at, fields));
                    let typed = read.typed.as_ref();
                    too_much = typed.is_some_and(|t| t.passwords.len() > PASSWORDS_MAX);
                }
                if too_much {
                    (read.typed, read.problem) = (None, Some(Problem::TooMuch));
                } else if read.event.who.is_none() || (submitted && read.typed.is_none()) {
                    read.problem = Some(Problem::Unknown);
                }
                read.origin = Some(Origin::of(details, self.countries.as_deref()));
            }
            Err(problem) => read.problem = Some(problem),
        }
        read
    }
}

/// The parts of an event, sealed.
struct Sealed {
    details: Option<Vec<u8>>,
    answers: Option<Vec<u8>>,
    /// Number, equality, looks and password.
    passwords: Vec<(i32, Uuid, Vec<u8>, Vec<u8>)>,
}

/// Seals everything. Equal passwords of one person get the same id, those that are `known` too.
fn sealed(cipher: &Cipher, all: &[Read], known: &[KnownPassword]) -> Result<Vec<Sealed>, ApiError> {
    let mut same: HashMap<(Uuid, String), Uuid> = HashMap::new();
    for k in known {
        // A damaged one holds up nobody.
        if let Ok(password) = cipher.dec_str(&k.password) {
            same.insert((k.person, password), k.same);
        }
    }
    let mut one = |r: &Read| {
        let origin = r.origin.as_ref().map(|o| cipher.enc_json(o));
        let answers = r.typed.as_ref().map(|t| cipher.enc_json(&t.answers));
        let mut passwords = Vec::new();
        for (number, password, looks) in r.typed.iter().flat_map(|t| &t.passwords) {
            let who = r.event.who.unwrap_or_default();
            let same = same.entry((who, password.clone()));
            passwords.push((
                i32::try_from(*number).map_err(ApiError::internal)?,
                *same.or_insert_with(Uuid::new_v4),
                cipher.enc_json(looks)?,
                cipher.enc_str(password)?,
            ));
        }
        Ok(Sealed {
            details: origin.transpose()?,
            answers: answers.transpose()?,
            passwords,
        })
    };
    all.iter().map(&mut one).collect()
}

/// What changes in the marks of everything that happened with these links, now that there is more.
fn marked(
    cipher: &Cipher,
    all: &[Read],
    earlier: &[Earlier],
    sent: &[SentRow],
) -> Vec<(Uuid, Option<&'static str>)> {
    struct Known<'a> {
        id: Uuid,
        event: marks::Event<'a>,
        mark: Option<&'a str>,
    }
    let origins = earlier
        .iter()
        .map(|e| cipher.dec_json::<Origin>(&e.details));
    let origins: Vec<Option<Origin>> = origins.map(Result::ok).collect();
    let mut links: HashMap<Uuid, Vec<Known<'_>>> = HashMap::new();
    for (e, origin) in earlier.iter().zip(&origins) {
        let Some(origin) = origin else { continue };
        links.entry(e.participation).or_default().push(Known {
            id: e.id,
            event: origin.event(&e.kind, e.stage, by_our_clock(e.at, e.clock_offset_ms)),
            mark: e.mark.as_deref(),
        });
    }
    for r in all.iter().filter(|r| r.problem.is_none()) {
        let (Some(origin), e) = (&r.origin, &r.event.event) else {
            continue;
        };
        links.entry(e.person_id).or_default().push(Known {
            id: e.id,
            event: origin.event(&e.kind, e.stage_id, by_our_clock(e.at, e.clock_offset_ms)),
            mark: None,
        });
    }
    let mut changes = Vec::new();
    for (participation, known) in links {
        let sent = sent.iter().find(|s| s.participation == participation);
        let sent = Sent::new(sent.map_or(&[], |s| s.times.as_slice()));
        let events: Vec<marks::Event<'_>> = known.iter().map(|k| k.event.clone()).collect();
        for (k, mark) in known.iter().zip(marks::of(&sent, &events)) {
            let mark = mark.map(Mark::as_str);
            if mark != k.mark {
                changes.push((k.id, mark));
            }
        }
    }
    changes
}

async fn look_into(ctx: &AppContext, events: Vec<Delivered>) -> Result<Vec<Read>, ApiError> {
    let tools = Tools::gather(ctx, &events).await?;
    aside(move || events.into_iter().map(|e| tools.read(e)).collect()).await
}

/// The people who typed a password.
fn typists(all: &[Read]) -> Vec<Uuid> {
    let typed = |r: &&Read| r.typed.as_ref().is_some_and(|t| !t.passwords.is_empty());
    let people = all.iter().filter(typed).filter_map(|r| r.event.who);
    Vec::from_iter(people.collect::<HashSet<Uuid>>())
}

/// What people typed, as it is stored.
fn typed_parts<'a>(
    all: &[Read],
    parts: &'a [Sealed],
) -> (Vec<NewSubmission<'a>>, Vec<NewPassword<'a>>) {
    let (mut submissions, mut passwords) = (Vec::new(), Vec::new());
    for (r, sealed) in all.iter().zip(parts) {
        let e = &r.event.event;
        if let (Some(typed), Some(answers)) = (&r.typed, &sealed.answers) {
            submissions.push(NewSubmission {
                id: e.id,
                participation: e.person_id,
                stage: e.stage_id,
                service: typed.service,
                answers,
            });
        }
        for (position, same, looks, password) in &sealed.passwords {
            passwords.push(NewPassword {
                submission: e.id,
                position: *position,
                same: *same,
                looks,
                password,
            });
        }
    }
    (submissions, passwords)
}

/// Tells the reviewers of these campaigns that there is something to decide again.
async fn tell(ctx: &AppContext, reopened: Vec<Uuid>) {
    for campaign in reopened {
        if let Err(e) = review::tell(ctx, campaign).await {
            tracing::error!("nobody was told about a late password: {}", e.message());
        }
    }
}

/// Looks into these events and stores what is found. Returns how many have no problem.
async fn open(
    ctx: &AppContext,
    mut opening: Opening,
    events: Vec<Delivered>,
) -> Result<usize, ApiError> {
    let all = look_into(ctx, events).await?;
    let known = opening.passwords(&typists(&all)).await?;
    let links = all.iter().filter(|r| r.problem.is_none());
    let links: HashSet<Uuid> = links.map(|r| r.event.event.person_id).collect();
    let (earlier, sent) = opening.history(&Vec::from_iter(links)).await?;
    let cipher = ctx.cipher.clone();
    let work = move || {
        let parts = sealed(&cipher, &all, &known);
        let marks = marked(&cipher, &all, &earlier, &sent);
        parts.map(|parts| (all, parts, marks))
    };
    let (all, parts, marks) = aside(work).await??;

    let opened = all.iter().zip(&parts).map(|(r, sealed)| Opened {
        id: r.event.event.id,
        details: sealed.details.as_deref(),
        problem: r.problem.map(Problem::as_str),
        not_given: r.event.campaign.is_some() && !r.event.given,
    });
    let opened: Vec<Opened<'_>> = opened.collect();
    let (submissions, passwords) = typed_parts(&all, &parts);
    let typed_in = all.iter().filter(|r| r.typed.is_some());
    let campaigns: HashSet<Uuid> = typed_in.map(|r| r.event.event.campaign_id).collect();
    let campaigns = Vec::from_iter(campaigns);
    let stored = opening.store(&opened, &submissions, &passwords, &marks, &campaigns);
    let reopened = stored.await?;
    let mut entries = verify::entries(ctx, &all)?;
    let reason = "A password arrived after the review was closed.";
    entries.extend(verify::reopened(ctx, &all, &reopened, reason)?);
    let entries: Vec<_> = entries.iter().map(Entry::row).collect();
    opening.finish(&entries).await?;
    tell(ctx, reopened).await;
    let mut fine = 0;
    for r in &all {
        let Some(problem) = r.problem else {
            fine += 1;
            continue;
        };
        let (e, why) = (&r.event, explained(problem.as_str()));
        let id = e.event.id;
        tracing::error!("a result ({id}) of agent {} cannot be used. {why}", e.agent);
    }
    Ok(fine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portions_are_limited_by_number_and_size() {
        let sizes = |sizes: &[i64]| {
            let all = sizes.iter().map(|size| (Uuid::new_v4(), *size)).collect();
            let portions: Vec<usize> = portions(all).iter().map(Vec::len).collect();
            portions
        };
        assert_eq!(sizes(&[]), [0; 0]);
        assert_eq!(sizes(&[1; 450]), [200, 200, 50]);
        let half = db::PORTION / 2;
        assert_eq!(sizes(&[half, half, 1, 3 * half, 1, 1]), [2, 1, 1, 2]);
    }
}
