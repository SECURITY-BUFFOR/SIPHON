//! Sends what is due from one mail server, one email after the other.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use lettre::Address;
use serde_json::json;
use siphon_db::sending::{self as db, Next, Seen, Settled};
use siphon_protocol::link;
use siphon_protocol::text;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{TROUBLE, Waits, obstacle, pause, record, sealed};
use crate::audit::Event;
use crate::campaigns::Campaign;
use crate::campaigns::participants::Participant;
use crate::companies::Company;
use crate::emails::{self, Values};
use crate::engagements::{self, Engagement};
use crate::letter::{self, Letter, Prepared};
use crate::scenarios::{self, aside};
use crate::senders::{self, Connection, SendError, Sender};
use crate::{ApiError, AppContext};

/// How long to wait after each try that a mail server put off. After the last one it is refused.
const PAUSES: [TimeDelta; 7] = [
    TimeDelta::minutes(1),
    TimeDelta::minutes(5),
    TimeDelta::minutes(15),
    TimeDelta::hours(1),
    TimeDelta::hours(2),
    TimeDelta::hours(4),
    TimeDelta::hours(8),
];
/// The same when the mail server cannot be reached at all. After the last one the campaigns wait.
const UNREACHABLE: [TimeDelta; 4] = [
    TimeDelta::minutes(1),
    TimeDelta::minutes(2),
    TimeDelta::minutes(4),
    TimeDelta::minutes(8),
];
/// After so many emails in a row that were not taken something is wrong with all of them.
const IN_A_ROW: i32 = 5;
/// Many mail servers take only so many emails over one connection.
const PER_CONNECTION: u32 = 50;
/// And end one on which nothing happens.
const IDLE: Duration = Duration::from_secs(20);
/// Logo and colours of the company can change while a campaign runs.
const PREPARED: Duration = Duration::from_secs(60);
/// How many times as long as for a mail server it waits for the database and the storage, until a
/// campaign whose email cannot be made is paused.
const PATIENCE: u32 = 12;
/// The longest time without a look at whether anything changed.
const NAP: Duration = Duration::from_secs(1);

/// A connection that is signed in.
struct Line {
    connection: Connection,
    /// Of which state of the sender.
    updated: DateTime<Utc>,
    emails: u32,
    last: Instant,
}

/// What everybody in a campaign gets.
#[derive(Clone)]
struct Ready {
    updated: DateTime<Utc>,
    since: Instant,
    prepared: Arc<Prepared>,
    /// What it says about people.
    names: BTreeSet<String>,
    /// The first page.
    slug: String,
}

enum Step {
    /// There is nothing to do for now.
    Nothing,
    Wait(Duration),
    /// Look again.
    Next,
}

struct Worker {
    ctx: AppContext,
    sender: Uuid,
    line: Option<Line>,
    ready: HashMap<Uuid, Ready>,
    /// Campaigns whose email cannot be made because of the server, and since when.
    failing: HashMap<Uuid, Instant>,
}

/// Works until nothing is due any more, or `end`.
pub(super) async fn work(ctx: AppContext, sender: Uuid, end: CancellationToken) {
    let mut worker = Worker {
        ctx,
        sender,
        line: None,
        ready: HashMap::new(),
        failing: HashMap::new(),
    };
    while !end.is_cancelled() {
        let wait = match worker.step().await {
            Ok(Step::Nothing) => break,
            Ok(Step::Next) => continue,
            Ok(Step::Wait(time)) => time.min(NAP),
            Err(e) => {
                tracing::error!("sender {sender} sends nothing: {}", e.message());
                worker.hang_up().await;
                TROUBLE
            }
        };
        let _ = tokio::time::timeout(wait, end.cancelled()).await;
    }
    worker.hang_up().await;
}

fn to_std(time: TimeDelta) -> Duration {
    time.to_std().unwrap_or_default()
}

/// One person's email, ready to leave.
struct Outgoing {
    from: Address,
    to: Address,
    message: Vec<u8>,
}

impl Worker {
    async fn hang_up(&mut self) {
        if let Some(line) = self.line.take() {
            line.connection.close().await;
        }
    }

    async fn step(&mut self) -> Result<Step, ApiError> {
        let ctx = self.ctx.clone();
        let pool = &ctx.db.pool;
        let Some((wait, failures)) = db::pace(pool, self.sender).await? else {
            return Ok(Step::Nothing);
        };
        let Some((c, e)) = self.campaign().await? else {
            return Ok(Step::Nothing);
        };
        let Some(next) = db::next(pool, c.id).await? else {
            return Ok(Step::Wait(NAP));
        };
        let Ok(who) = ctx.cipher.dec_json::<Participant>(&next.data) else {
            tracing::error!("participation {} is damaged, so it gets no email", next.id);
            let text = "What was kept of this person cannot be read any more.";
            db::refuse(pool, next.id, &sealed(&ctx, text)?).await?;
            return Ok(Step::Next);
        };
        if !e.allows_address(&who.person.email) {
            let text = "The engagement does not cover this address any more.";
            if db::refuse(pool, next.id, &sealed(&ctx, text)?).await? {
                let details = json!({"participation": next.id});
                record(&ctx, Event::CampaignAddressRefused, None, &e, &c, details).await;
            }
            return Ok(Step::Next);
        }
        if wait > TimeDelta::zero() {
            return Ok(Step::Wait(to_std(wait)));
        }

        let sender = senders::by_id(&ctx, self.sender).await?;
        let ready = match self.ready(&c, &e).await? {
            Ok(ready) => ready,
            Err(problem) => {
                pause(&ctx, Waits::One(c.id), &problem).await?;
                return Ok(Step::Next);
            }
        };
        let email = match compose(&c, &e, &sender, &ready, who).await {
            Ok(email) => email,
            Err(problem) => {
                let text = format!("This email cannot be made: {}", problem.message());
                db::refuse(pool, next.id, &sealed(&ctx, &text)?).await?;
                return Ok(Step::Next);
            }
        };
        if !self.connect(&sender, failures).await? {
            return Ok(Step::Next);
        }
        // That can have taken so long that the last day or the working hours are over.
        let still = self.campaign().await?;
        if still.is_none_or(|(now, _)| now.id != c.id) {
            return Ok(Step::Next);
        }
        let seen = Seen {
            campaign: c.updated,
            engagement: e.updated,
            scenario: ready.updated,
            sender: (sender.id(), sender.updated()),
        };
        // From here on the email is this server's, whatever happens.
        let Some(claimed) = db::claim(pool, next.id, seen).await? else {
            return Ok(Step::Wait(Duration::from_millis(50)));
        };
        self.send(&c, &next, claimed, email).await?;
        Ok(Step::Next)
    }

    /// The first campaign with an email that is due and may leave.
    async fn campaign(&self) -> Result<Option<(Campaign, Engagement)>, ApiError> {
        let ctx = &self.ctx;
        for c in db::due(&ctx.db.pool, self.sender).await? {
            let mut found = engagements::by_id(ctx, &[c.engagement_id]).await?;
            let Some(e) = found.remove(&c.engagement_id) else {
                continue;
            };
            if obstacle(ctx, &c, &e, Utc::now()).await?.is_none() {
                return Ok(Some((c, e)));
            }
        }
        Ok(None)
    }

    /// The email of a campaign as it is now, or what is wrong with it.
    async fn ready(
        &mut self,
        c: &Campaign,
        e: &Engagement,
    ) -> Result<Result<Ready, String>, ApiError> {
        let ctx = &self.ctx;
        let pool = &ctx.db.pool;
        let gone = || ApiError::internal(format!("campaign {} is incomplete", c.id));
        let scenario = siphon_db::scenarios::get(pool, c.scenario_id).await?;
        let updated = scenario.ok_or_else(gone)?.updated;
        if let Some(known) = self.ready.get(&c.id)
            && known.updated == updated
            && known.since.elapsed() < PREPARED
        {
            return Ok(Ok(known.clone()));
        }
        let email = siphon_db::emails::of(pool, c.scenario_id).await?;
        let Some(email) = email else {
            return Ok(Err("The campaign has no email any more.".into()));
        };
        if let Some(problems) = emails::missing(&email) {
            return Ok(Err(problems));
        }
        let pages = scenarios::stages(ctx, c.scenario_id).await?;
        let Some(first) = pages.into_iter().next() else {
            return Ok(Err("The campaign has no page any more.".into()));
        };
        let parts = [
            &email.content.subject,
            &email.content.html,
            &email.content.text,
        ];
        let names = parts.into_iter().flat_map(|part| text::placeholders(part));
        let names = names.map(|(_, name)| name.to_string()).collect();
        let company = siphon_db::companies::get(pool, e.company_id).await?;
        let company = Company::try_from(company.ok_or_else(gone)?)?;
        let prepared = match Prepared::of(ctx, email, &company).await {
            Ok(prepared) => Arc::new(prepared),
            // The database or the storage can be away for a moment.
            Err(problem) if problem.status >= 500 && self.may_pass(c.id) => return Err(problem),
            Err(problem) => {
                return Ok(Err(format!(
                    "The email cannot be made: {}",
                    problem.message()
                )));
            }
        };
        let ready = Ready {
            updated,
            since: Instant::now(),
            prepared,
            names,
            slug: first.slug,
        };
        self.failing.remove(&c.id);
        self.ready.insert(c.id, ready.clone());
        Ok(Ok(ready))
    }

    /// Whether to try a campaign again before people have to look after it.
    fn may_pass(&mut self, campaign: Uuid) -> bool {
        let since = self.failing.entry(campaign).or_insert_with(Instant::now);
        let passes = since.elapsed() < self.ctx.settings.email.timeout * PATIENCE;
        if !passes {
            self.failing.remove(&campaign);
        }
        passes
    }

    /// Signs in if there is no connection that can be used. False when that does not work.
    async fn connect(&mut self, sender: &Sender, failures: i32) -> Result<bool, ApiError> {
        if let Some(line) = &self.line {
            let usable = line.updated == sender.updated()
                && line.emails < PER_CONNECTION
                && line.last.elapsed() < IDLE;
            if usable {
                return Ok(true);
            }
            self.hang_up().await;
        }
        let ctx = &self.ctx;
        let pool = &ctx.db.pool;
        let problem = match senders::connect(ctx, sender).await {
            Ok(connection) => {
                if failures > 0 {
                    db::reached(pool, self.sender).await?;
                }
                self.line = Some(Line {
                    connection,
                    updated: sender.updated(),
                    emails: 0,
                    last: Instant::now(),
                });
                return Ok(true);
            }
            Err(problem) => problem,
        };
        if let SendError::Later(_) | SendError::Unreachable(_) = problem {
            let wait = usize::try_from(failures)
                .ok()
                .and_then(|n| UNREACHABLE.get(n));
            let pause = wait.copied().unwrap_or(TimeDelta::minutes(1));
            db::unreachable(pool, self.sender, pause).await?;
            if wait.is_some() {
                tracing::warn!(
                    "sender {} cannot be reached; it is tried again",
                    self.sender
                );
                return Ok(false);
            }
        }
        pause(ctx, Waits::AllFrom(self.sender), &problem.to_string()).await?;
        Ok(false)
    }

    /// Sends an email that is claimed, and notes what became of it.
    async fn send(
        &mut self,
        c: &Campaign,
        next: &Next,
        claimed: DateTime<Utc>,
        email: Outgoing,
    ) -> Result<(), ApiError> {
        let ctx = self.ctx.clone();
        let pool = &ctx.db.pool;
        let Some(line) = &mut self.line else {
            return Err(ApiError::internal("there is no connection"));
        };
        let sent = line.connection.send(&email.from, &email.to, &email.message);
        let sent = sent.await;
        let fresh = line.emails == 0;
        line.emails += 1;
        line.last = Instant::now();
        // Nothing is known about a connection on which something went wrong.
        let sound = matches!(sent, Ok(()) | Err(SendError::Address(_)));
        if !(sound && line.connection.is_ready()) {
            self.hang_up().await;
        }

        let soon = |tries| Settled::Planned {
            after: TimeDelta::zero(),
            tries,
        };
        let (end, reason) = match sent {
            Ok(()) => {
                let from = email.from.to_string();
                (Settled::Sent { from }, None)
            }
            Err(SendError::Address(reason)) => (Settled::Refused, Some(reason)),
            Err(SendError::Unclear(reason)) => (Settled::Unclear, Some(reason)),
            Err(SendError::Server(reason)) => {
                self.settle(next.id, claimed, &soon(next.tries), None)
                    .await?;
                return pause(&ctx, Waits::AllFrom(self.sender), &reason).await;
            }
            // Mail servers end old connections like this. A new one is tried right away.
            Err(SendError::Unreachable(_)) if !fresh => {
                return self.settle(next.id, claimed, &soon(next.tries), None).await;
            }
            Err(SendError::Later(reason) | SendError::Unreachable(reason)) => {
                let wait = usize::try_from(next.tries).ok().and_then(|n| PAUSES.get(n));
                let end = wait.map_or(Settled::Refused, |wait| Settled::Planned {
                    after: *wait,
                    tries: next.tries + 1,
                });
                (end, Some(reason))
            }
        };
        self.settle(next.id, claimed, &end, reason.as_deref())
            .await?;
        let taken = match end {
            Settled::Sent { .. } => true,
            Settled::Refused | Settled::Unclear => false,
            Settled::Planned { .. } => return Ok(()),
        };
        let failed = db::failed_in_row(pool, c.id, taken).await?;
        if failed >= IN_A_ROW {
            let reason = format!(
                "{failed} emails in a row did not go out. The last time: {}",
                reason.unwrap_or_default()
            );
            pause(&ctx, Waits::One(c.id), &reason).await?;
        }
        Ok(())
    }

    /// Without this note nobody would know that the email left, so it is tried for a while.
    async fn settle(
        &self,
        id: Uuid,
        claimed: DateTime<Utc>,
        end: &Settled,
        reason: Option<&str>,
    ) -> Result<(), ApiError> {
        const TRIES: usize = 5;
        let problem = reason.map(|r| sealed(&self.ctx, r)).transpose()?;
        for tried in 1.. {
            match db::settle(&self.ctx.db.pool, id, claimed, end, problem.as_deref()).await {
                Ok(_) => break,
                Err(e) if tried == TRIES => return Err(e.into()),
                Err(e) => tracing::warn!("participation {id}: {e}"),
            }
            tokio::time::sleep(NAP).await;
        }
        Ok(())
    }
}

/// The email as one person gets it.
async fn compose(
    c: &Campaign,
    e: &Engagement,
    sender: &Sender,
    ready: &Ready,
    who: Participant,
) -> Result<Outgoing, ApiError> {
    let origin = c.link_origin.as_deref().unwrap_or_default();
    let to = |place: &str| format!("{origin}/{}/{place}", who.token());
    let link = to(&ready.slug);
    let picture = c.settings.picture.then(|| to(link::PICTURE));
    let person = &who.person;
    let name = person.value("full_name").unwrap_or_default();
    let (from, to) = (sender.mailbox()?, letter::mailbox(&name, &person.email)?);
    let known = |name: &String| (name.clone(), person.value(name).unwrap_or_default());
    let values: BTreeMap<String, String> = ready.names.iter().map(known).collect();
    let prepared = ready.prepared.clone();
    let (mark, headers) = (e.mark.clone(), sender.headers().to_vec());
    aside(move || {
        let addresses = (from.email.clone(), to.email.clone());
        let letter = Letter {
            from,
            to,
            mark: mark.as_ref(),
            headers: &headers,
            picture: picture.as_deref(),
        };
        let values = Values {
            person: values,
            link: &link,
        };
        let message = prepared.compose(&values, letter)?.formatted();
        Ok(Outgoing {
            from: addresses.0,
            to: addresses.1,
            message,
        })
    })
    .await?
}
