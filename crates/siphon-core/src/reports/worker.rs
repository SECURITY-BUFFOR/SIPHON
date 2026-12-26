//! Reads the mailboxes of companies while an engagement of theirs with a started campaign is
//! running. Only whose email was reported and when is kept, and nothing of any other email.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Days, TimeDelta, Utc};
use serde_json::json;
use siphon_db::mailboxes::{self as db, Turn};
use tokio::task::{AbortHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::imap::{Email, Inbox, Trouble};
use super::mailbox::Mailbox;
use super::recognise::{Found, Known};
use super::{Report, first_ones, save};
use crate::access::CompanyRole;
use crate::audit::{self, Event};
use crate::campaigns::{self, Campaign};
use crate::engagements::{self, Engagement, State};
use crate::notifications::{self, Message};
use crate::scenarios::aside;
use crate::{ApiError, AppContext, companies};

/// How often a mailbox is read.
const EVERY: TimeDelta = TimeDelta::minutes(2);
/// How often it is looked whether one is due.
const LOOK: Duration = Duration::from_secs(5);
/// How long to wait when the database does not answer.
const TROUBLE: Duration = Duration::from_secs(10);
/// How long other servers wait for one that says nothing.
const LASTS: TimeDelta = TimeDelta::minutes(5);
/// How often it is looked during a round whether it still may go on, and how far it is noted.
const STEP: Duration = Duration::from_secs(1);
/// So long a mail server may be away before operators are told.
const PATIENCE: TimeDelta = TimeDelta::minutes(10);

/// How often it is looked during a long answer whether anybody still wants it.
const WATCH: Duration = Duration::from_secs(2);
/// When an email cannot be fetched, so many later ones are tried, and no more of them after so long.
const LATER: usize = 5;
const LATER_TIME: Duration = Duration::from_secs(60);
/// How long a server that ends waits until it is written down what was found.
const PARTING: Duration = Duration::from_secs(5);

type Watched = HashMap<Uuid, (Campaign, Engagement)>;

/// The campaigns of a company whose reports count now. Without any the mailbox is not read.
pub(super) async fn watched(ctx: &AppContext, company: Uuid) -> Result<Watched, ApiError> {
    let started = siphon_db::campaigns::started(&ctx.db.pool, company).await?;
    let ids: Vec<Uuid> = started.iter().map(|c| c.engagement_id).collect();
    let engagements = engagements::by_id(ctx, &ids).await?;
    let now = Utc::now();
    let running = started.into_iter().filter_map(|c| {
        let e = engagements.get(&c.engagement_id)?;
        (engagements::state(e, now) == State::Running).then(|| (c.id, (c, e.clone())))
    });
    Ok(running.collect())
}

/// Reads until `end`. Any number of servers can do this at the same time.
pub async fn run(ctx: AppContext, end: CancellationToken) {
    let server = Uuid::new_v4();
    let mut rounds = JoinSet::new();
    let mut busy: HashMap<Uuid, AbortHandle> = HashMap::new();
    while !end.is_cancelled() {
        while rounds.try_join_next().is_some() {}
        busy.retain(|_, round| !round.is_finished());
        let pause = match db::due(&ctx.db.pool, EVERY).await {
            Ok(companies) => {
                for company in companies {
                    let (ctx, end) = (ctx.clone(), end.clone());
                    busy.entry(company).or_insert_with(|| {
                        rounds.spawn(async move {
                            if let Err(e) = as_server(&ctx, company, server, end).await {
                                let e = e.message();
                                tracing::error!("the mailbox of company {company}: {e}");
                            }
                        })
                    });
                }
                LOOK
            }
            Err(e) => {
                tracing::warn!("no mailbox is read at the moment: {e}");
                TROUBLE
            }
        };
        let _ = tokio::time::timeout(pause, end.cancelled()).await;
    }
    // They end by themselves. What was not noted then is read again.
    let ending = async { while rounds.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(PARTING, ending).await;
    rounds.shutdown().await;
    if let Err(e) = db::let_go(&ctx.db.pool, server, None).await {
        tracing::warn!("other servers wait some minutes until they read mailboxes: {e}");
    }
}

/// Reads the mailbox of a company once, if it is time for that.
pub async fn round(ctx: &AppContext, company: Uuid) -> Result<(), ApiError> {
    as_server(ctx, company, Uuid::new_v4(), CancellationToken::new()).await
}

/// Looks at an email. Whatever is in it, it does not keep us from the others.
pub(super) async fn look(known: &Arc<Known>, email: Vec<u8>) -> Found {
    let known = known.clone();
    let looked = aside(move || known.look(&email)).await;
    looked.unwrap_or_else(|_| {
        tracing::error!("an email in the mailbox of a company could not be looked at");
        Found::default()
    })
}

/// Why a round ends early.
enum Halt {
    /// The engagement was stopped or has ended, somebody changed the mailbox, or this server ends.
    Over,
    /// Perhaps because of one email.
    Trouble(Trouble, Option<u32>),
    Failed(ApiError),
}

impl From<ApiError> for Halt {
    fn from(e: ApiError) -> Self {
        Self::Failed(e)
    }
}

impl From<siphon_db::DbError> for Halt {
    fn from(e: siphon_db::DbError) -> Self {
        Self::Failed(e.into())
    }
}

async fn as_server(
    ctx: &AppContext,
    company: Uuid,
    server: Uuid,
    end: CancellationToken,
) -> Result<(), ApiError> {
    let pool = &ctx.db.pool;
    if watched(ctx, company).await?.is_empty() {
        return Ok(());
    }
    let turn = Turn {
        server,
        lasts: LASTS,
    };
    let Some(row) = db::take(pool, company, EVERY, turn).await? else {
        return Ok(());
    };
    let mut round = Round {
        ctx,
        company,
        turn,
        end,
        mailbox: Mailbox::new(ctx, row)?,
        found: HashMap::new(),
    };
    let begun = Utc::now();
    let ended = round.read().await;
    // Also what was found before something went wrong.
    round.record().await;
    match ended {
        Ok(campaigns) => db::done(pool, company, server, &campaigns, begun).await?,
        Err(Halt::Over) => db::let_go(pool, server, Some(company)).await?,
        Err(Halt::Trouble(trouble, email)) => round.failed(trouble, email).await?,
        Err(Halt::Failed(e)) => {
            db::let_go(pool, server, Some(company)).await?;
            return Err(e);
        }
    }
    Ok(())
}

struct Round<'a> {
    ctx: &'a AppContext,
    company: Uuid,
    turn: Turn,
    end: CancellationToken,
    mailbox: Mailbox,
    /// How many reports are new, by campaign.
    found: HashMap<Uuid, (Campaign, Engagement, u64)>,
}

/// What a round looks for.
struct Wanted {
    watched: Watched,
    known: Arc<Known>,
    /// When this was looked up.
    since: Instant,
}

impl Round<'_> {
    /// Comes back when nobody wants this round any more.
    async fn over(&self) {
        loop {
            tokio::select! {
                () = self.end.cancelled() => return,
                () = tokio::time::sleep(WATCH) => {}
            }
            let mine = db::stay(&self.ctx.db.pool, self.company, self.turn).await;
            let wanted = watched(self.ctx, self.company).await;
            // Without an answer of the database it goes on for now.
            if matches!(mine, Ok(false)) || wanted.is_ok_and(|w| w.is_empty()) {
                return;
            }
        }
    }

    /// Waits for the mail server, as long as somebody wants its answer.
    async fn wait<T>(&self, answer: impl Future<Output = T>) -> Result<T, Halt> {
        tokio::select! {
            answer = answer => Ok(answer),
            () = self.over() => Err(Halt::Over),
        }
    }

    async fn wanted(&self) -> Result<Wanted, Halt> {
        let since = Instant::now();
        let watched = watched(self.ctx, self.company).await?;
        if watched.is_empty() {
            return Err(Halt::Over);
        }
        let all: Vec<_> = watched.values().cloned().collect();
        let known = Known::of(self.ctx, &all, Some(self.mailbox.address())).await?;
        Ok(Wanted {
            watched,
            known: Arc::new(known),
            since,
        })
    }

    /// The same campaigns as before, or others when one was started or stopped meanwhile.
    async fn still(&self, before: &mut Wanted) -> Result<(), Halt> {
        let now = watched(self.ctx, self.company).await?;
        if now.len() == before.watched.len() && now.keys().all(|c| before.watched.contains_key(c)) {
            before.since = Instant::now();
        } else {
            *before = self.wanted().await?;
        }
        Ok(())
    }

    /// The campaigns for which all of it was read.
    async fn read(&mut self) -> Result<Vec<Uuid>, Halt> {
        let trouble = |t| Halt::Trouble(t, None);
        let started = watched(self.ctx, self.company).await?;
        let first = started.values().filter_map(|(c, _)| c.started_at).min();
        // The day before, because the mail server has a time zone of its own.
        let since = first.ok_or(Halt::Over)?.date_naive();
        let since = since.checked_sub_days(Days::new(1)).unwrap_or(since);
        let opening = self.mailbox.open(self.ctx);
        let (mut inbox, folder) = self.wait(opening).await?.map_err(trouble)?;
        let row = &self.mailbox.row;
        let same = row.folder_number == Some(folder);
        let mut last = if same { row.last_email } else { 0 };
        let stuck = row.stuck_at.filter(|_| same);
        let numbers = self.wait(inbox.after(last, since)).await?;
        let numbers = numbers.map_err(trouble)?;
        if numbers.is_empty() {
            let _ = self.wait(inbox.close()).await;
            return Ok(started.into_keys().collect());
        }
        if !same {
            self.note(folder, 0).await?;
        }
        // Only now: so it knows every link that can be in these emails.
        let mut wanted = self.wanted().await?;
        let mut noted = Instant::now();
        let mut waiting = &numbers[..];
        while let [number, later @ ..] = waiting {
            if wanted.since.elapsed() > STEP {
                self.still(&mut wanted).await?;
            }
            if noted.elapsed() > STEP {
                self.note(folder, last).await?;
                noted = Instant::now();
            }
            let mut number = *number;
            waiting = later;
            let email = match self.wait(inbox.email(number)).await? {
                Ok(email) => email,
                Err(trouble) => {
                    self.note(folder, last).await?;
                    let halt = Halt::Trouble(trouble, Some(number));
                    if stuck != Some(i64::from(number)) {
                        return Err(halt);
                    }
                    let Some((again, place, email)) = self.beyond(folder, later).await? else {
                        return Err(halt);
                    };
                    let before = place.checked_sub(1).map_or(number, |n| later[n]);
                    self.leave_out(place + 1, before).await?;
                    (inbox, number, waiting) = (again, later[place], &later[place + 1..]);
                    Some(email)
                }
            };
            last = i64::from(number);
            let Some(email) = email else {
                continue;
            };
            let found = look(&wanted.known, email.data).await;
            if !found.people.is_empty() {
                // A stop counts at once.
                self.still(&mut wanted).await?;
                self.count(&wanted, found, email.at, (folder, last)).await?;
                noted = Instant::now();
            }
        }
        self.note(folder, last).await?;
        let _ = self.wait(inbox.close()).await;
        // Not one that was started or stopped meanwhile.
        let all = started.into_keys();
        Ok(all.filter(|c| wanted.watched.contains_key(c)).collect())
    }

    /// An email could not be fetched for the second time. If one of the `later` ones can be, it is
    /// that email and not the server. Returns the first such one with its place among them.
    async fn beyond(
        &self,
        folder: i64,
        later: &[u32],
    ) -> Result<Option<(Inbox, usize, Email)>, Halt> {
        let begun = Instant::now();
        for (place, number) in later.iter().enumerate().take(LATER) {
            if begun.elapsed() > LATER_TIME {
                break;
            }
            // The connection may have ended, too.
            let Ok((mut inbox, now)) = self.wait(self.mailbox.open(self.ctx)).await? else {
                break;
            };
            if now != folder {
                break;
            }
            if let Ok(Some(email)) = self.wait(inbox.email(*number)).await? {
                return Ok(Some((inbox, place, email)));
            }
        }
        Ok(None)
    }

    async fn leave_out(&self, emails: usize, last: u32) -> Result<(), Halt> {
        let company = self.company;
        tracing::warn!("{emails} emails in the mailbox of company {company} cannot be fetched");
        let emails = i64::try_from(emails).unwrap_or(i64::MAX);
        let (pool, server) = (&self.ctx.db.pool, self.turn.server);
        match db::leave_out(pool, company, server, emails, last.into()).await? {
            true => Ok(()),
            false => Err(Halt::Over),
        }
    }

    async fn note(&self, folder: i64, last: i64) -> Result<(), Halt> {
        let pool = &self.ctx.db.pool;
        let mut connection = pool.acquire().await.map_err(siphon_db::DbError::from)?;
        match db::go_on(&mut connection, self.company, self.turn, folder, last).await? {
            true => Ok(()),
            false => Err(Halt::Over),
        }
    }

    /// Enters who reported an email, together with how far the mailbox was read.
    async fn count(
        &mut self,
        wanted: &Wanted,
        found: Found,
        at: Option<DateTime<Utc>>,
        (folder, last): (i64, i64),
    ) -> Result<(), Halt> {
        let now = Utc::now();
        let pool = &self.ctx.db.pool;
        let mut tx = pool.begin().await.map_err(siphon_db::DbError::from)?;
        if !db::go_on(&mut tx, self.company, self.turn, folder, last).await? {
            return Err(Halt::Over);
        }
        for (id, (c, e)) in &wanted.watched {
            let people = found.people.iter().filter(|w| w.campaign == *id);
            let people: Vec<Uuid> = people.map(|w| w.participation).collect();
            if people.is_empty() {
                continue;
            }
            let sent = siphon_db::reports::sent(&mut tx, &people).await?;
            let reports = people.into_iter().map(|person| {
                // Nobody reports what is not there yet: then the clock over there is wrong.
                let sent = sent.get(&person).copied().flatten().or(c.started_at);
                let at = at.unwrap_or(now).max(sent.unwrap_or(now)).min(now);
                Report {
                    participation: person,
                    at,
                    sent_by: found.sent_by.clone(),
                }
            });
            let reports = first_ones(reports);
            let address = self.mailbox.address();
            let new = save(self.ctx, &mut tx, reports, "mailbox", None, address).await?;
            if new > 0 {
                let known = self.found.entry(*id);
                known.or_insert_with(|| (c.clone(), e.clone(), 0)).2 += new;
            }
        }
        tx.commit().await.map_err(siphon_db::DbError::from)?;
        Ok(())
    }

    async fn record(&self) {
        for (c, e, people) in self.found.values() {
            let details = json!({
                "engagement": e.name,
                "engagement_id": e.id,
                "company_id": e.company_id,
                "people": people,
                "mailbox": self.mailbox.address(),
            });
            let subject = Some(campaigns::subject(c));
            audit::record(
                self.ctx,
                Event::CampaignReportsFound,
                None,
                subject,
                details,
            )
            .await;
        }
    }

    async fn failed(&self, trouble: Trouble, email: Option<u32>) -> Result<(), ApiError> {
        let (ctx, company, pool) = (self.ctx, self.company, &self.ctx.db.pool);
        tracing::warn!("the mailbox of company {company} cannot be read; its page says why");
        let text = ctx.cipher.enc_str(&trouble.to_string())?;
        let email = email.map(i64::from);
        let failing = db::failed(pool, company, self.turn.server, &text, email).await?;
        let Some(failing) = failing.filter(|f| !f.told) else {
            return Ok(());
        };
        let long = Utc::now() - failing.problem_since > PATIENCE;
        if matches!(trouble, Trouble::Away(_)) && !long || !db::told(pool, company).await? {
            return Ok(());
        }
        let operators = companies::with_role(ctx, company, CompanyRole::Operator).await?;
        let message = Message {
            title: "Reported emails are not counted at the moment".into(),
            text: format!(
                "SIPHON cannot read the mailbox {}. The page “Senders” says why.",
                self.mailbox.address()
            ),
            link_url: Some(format!("/companies/{company}/senders")),
        };
        notifications::notify(ctx, &operators, "mailbox_fails", None, &message).await
    }
}
