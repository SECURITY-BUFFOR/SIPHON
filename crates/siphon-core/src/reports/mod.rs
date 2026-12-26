//! Who reported an email instead of falling for it: entered by hand, or found in files or in the
//! mailbox that the client collects such emails in.

pub mod files;
mod imap;
pub mod mailbox;
mod microsoft;
mod outlook;
pub mod recognise;
pub mod worker;

use std::collections::HashMap;
use std::collections::hash_map::Entry as Place;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Map, Value, json};
use siphon_db::Cipher;
use siphon_db::reports::{self as db, StateRow};
use siphon_db::review::By;
use siphon_db::sqlx::PgConnection;
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::audit::{Entry, Event};
use crate::campaigns::{self, Campaign, participants};
use crate::engagements::Engagement;
use crate::people::Person;
use crate::results::progress::{reach, whole};
use crate::results::review::{details, named};
use crate::scenarios::aside;
use crate::{ApiError, AppContext};
use files::{Contents, File};
use recognise::{Found, Known, Who};

/// The clock of whoever enters something can be a little ahead.
const AHEAD: TimeDelta = TimeDelta::minutes(5);
/// So many can be entered at once.
const REPORTS_MAX: usize = 50_000;
/// Files are read one after the other, because each can need much memory.
static TURN: Semaphore = Semaphore::const_new(1);

// ---- how it is known ----

/// How SIPHON knows of a report.
pub(crate) struct Source {
    how: String,
    /// Who entered it, or the address of the mailbox.
    by: String,
    sent_by: Option<String>,
}

impl Source {
    /// `None` without a report.
    pub fn open(row: &db::Source, cipher: &Cipher) -> Result<Option<Self>, ApiError> {
        let (Some(how), Some(by)) = (&row.how, &row.entered_by_name) else {
            return Ok(None);
        };
        let sent_by = row
            .sent_by
            .as_ref()
            .map(|s| cipher.dec_str(s))
            .transpose()?;
        Ok(Some(Self {
            how: how.clone(),
            by: cipher.dec_str(by)?,
            sent_by,
        }))
    }

    pub fn text(&self) -> String {
        let by = &self.by;
        let mut text = match self.how.as_str() {
            "file" => format!("found in a file, entered by {by}"),
            "mailbox" => format!("found in {by}"),
            _ => format!("entered by {by}"),
        };
        if let Some(sent_by) = &self.sent_by {
            text.push_str(&format!(", sent in by {sent_by}"));
        }
        text
    }

    pub fn json(&self, at: DateTime<Utc>) -> Value {
        json!({"at": at, "how": self.how, "by": self.by, "sent_by": self.sent_by})
    }
}

// ---- times ----

const TOO_EARLY: &str = "This is before the email to this person was sent.";

/// People enter minutes, without the seconds. What began in the minute `at` was there before.
fn after(at: DateTime<Utc>, begun: Option<DateTime<Utc>>) -> DateTime<Utc> {
    let same = begun.filter(|b| (TimeDelta::zero()..TimeDelta::minutes(1)).contains(&(*b - at)));
    same.unwrap_or(at)
}

/// A time that is possible for a report in this campaign, or why it is not.
fn possible(at: DateTime<Utc>, c: &Campaign) -> Result<DateTime<Utc>, &'static str> {
    let now = Utc::now();
    let at = after(at, c.started_at);
    if at > now + AHEAD {
        return Err("This is in the future.");
    }
    if c.started_at.is_none_or(|start| at < start) {
        return Err("This is before the campaign was started.");
    }
    Ok(at.min(now))
}

fn time(value: Option<&Value>, c: &Campaign) -> Result<DateTime<Utc>, ApiError> {
    let at = value.and_then(Value::as_str);
    let at = at.and_then(|t| t.parse::<DateTime<Utc>>().ok());
    let wrong = |why: &str| ApiError::field("at", why);
    let at = at.ok_or_else(|| wrong("Enter a day and a time."))?;
    possible(at, c).map_err(wrong)
}

// ---- by hand ----

/// Enters that somebody reported the email, or without a `body` that they did not. People often
/// tell so when a campaign is over.
pub async fn by_hand(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
    body: Option<Map<String, Value>>,
) -> Result<Value, ApiError> {
    let (c, e, access) = reach(ctx, caller, id).await?;
    access.require(CompanyRole::Operator)?;
    let at = match body {
        // Now, if nobody says when.
        Some(body) if body.get("at").is_none_or(Value::is_null) => Some(Utc::now()),
        Some(body) => Some(time(body.get("at"), &c)?),
        None => None,
    };
    let sent = siphon_db::progress::email(&ctx.db.pool, id).await?;
    let sent = sent.and_then(|e| e.settled_at);
    let at = at.map(|at| after(at, sent));
    if at.zip(sent).is_some_and(|(at, sent)| at < sent) {
        return Err(ApiError::field("at", TOO_EARLY));
    }
    let person = participants::person(ctx, id).await?;
    let name = ctx.cipher.enc_str(&caller.user.username)?;
    let by = By {
        id: caller.user.id,
        name: &name,
    };
    let event = match at {
        Some(_) => Event::CampaignReported,
        None => Event::CampaignNotReported,
    };
    let more = json!({"person": named(&person), "participation": id, "at": at});
    let more = details(&e, &access, more);
    let subject = Some(campaigns::subject(&c));
    let entry = Entry::new(ctx, event, Some(&caller.user), subject, &more)?;
    db::by_hand(&ctx.db.pool, id, at, by, entry.row()).await?;
    whole(ctx, &c, &e, &access, id).await
}

// ---- found ----

/// Something says that somebody reported the email then.
pub struct Report {
    pub participation: Uuid,
    pub at: DateTime<Utc>,
    pub sent_by: Option<String>,
}

/// The first report of each person.
fn first_ones(all: impl IntoIterator<Item = Report>) -> Vec<Report> {
    let mut first: HashMap<Uuid, Report> = HashMap::new();
    for r in all {
        match first.entry(r.participation) {
            Place::Vacant(free) => {
                free.insert(r);
            }
            Place::Occupied(mut known) if r.at < known.get().at => {
                known.insert(r);
            }
            Place::Occupied(_) => {}
        }
    }
    first.into_values().collect()
}

/// Enters reports, one for each person. The first one counts, and what was entered or taken back
/// by hand stays. `by` is an account with its name, or a mailbox with its address. Returns how many
/// are new or earlier than before.
async fn save(
    ctx: &AppContext,
    tx: &mut PgConnection,
    all: Vec<Report>,
    how: &str,
    by: Option<Uuid>,
    by_name: &str,
) -> Result<u64, ApiError> {
    let (mut people, mut at, mut sent_by) = (Vec::new(), Vec::new(), Vec::new());
    for r in all {
        people.push(r.participation);
        at.push(r.at);
        let sealed = r.sent_by.map(|s| ctx.cipher.enc_str(&s)).transpose()?;
        sent_by.push(sealed);
    }
    let found = db::Found {
        people: &people,
        at: &at,
        sent_by: &sent_by,
        how,
        by,
        by_name: &ctx.cipher.enc_str(by_name)?,
    };
    Ok(db::enter(tx, found).await?)
}

/// Enters reports from files.
async fn enter(
    ctx: &AppContext,
    caller: &Caller,
    (c, e, access): (&Campaign, &Engagement, &CompanyAccess),
    all: Vec<Report>,
) -> Result<u64, ApiError> {
    let user = &caller.user;
    let mut tx = ctx
        .db
        .pool
        .begin()
        .await
        .map_err(siphon_db::DbError::from)?;
    let all = first_ones(all);
    let entered = save(ctx, &mut tx, all, "file", Some(user.id), &user.username).await?;
    if entered > 0 {
        let more = details(e, access, json!({"people": entered}));
        let subject = Some(campaigns::subject(c));
        let event = Event::CampaignReportsEntered;
        let entry = Entry::new(ctx, event, Some(user), subject, &more)?;
        siphon_db::audit::append_to(&mut tx, entry.row()).await?;
    }
    tx.commit().await.map_err(siphon_db::DbError::from)?;
    Ok(entered)
}

/// Enters what somebody saw in files: `[{id, at, sent_by}]`.
pub async fn enter_found(
    ctx: &AppContext,
    caller: &Caller,
    campaign: Uuid,
    reports: Option<&Value>,
) -> Result<Value, ApiError> {
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    access.require(CompanyRole::Operator)?;
    let wrong = || ApiError::field("reports", "Choose the files once more.");
    let given = reports.and_then(Value::as_array).ok_or_else(wrong)?;
    if given.is_empty() || given.len() > REPORTS_MAX {
        return Err(wrong());
    }
    let states = db::states(&ctx.db.pool, c.id).await?;
    let states: HashMap<Uuid, StateRow> = states.into_iter().map(|s| (s.id, s)).collect();
    let mut early = 0;
    let mut read = |r: &Value| {
        let id = r["id"].as_str().and_then(|id| id.parse::<Uuid>().ok());
        let state = id.and_then(|id| states.get(&id)).ok_or_else(wrong)?;
        let sent_by = r["sent_by"].as_str().filter(|s| s.len() <= 254);
        let at = after(time(r.get("at"), &c)?, state.settled_at);
        early += usize::from(state.settled_at.is_some_and(|sent| at < sent));
        Ok(Report {
            participation: state.id,
            at,
            sent_by: sent_by.map(String::from),
        })
    };
    let all = given.iter().map(&mut read);
    let all = all.collect::<Result<_, ApiError>>()?;
    if early > 0 {
        let why = "this is before their email was sent. Enter a later time.";
        let why = format!("For {early} of these people {why}");
        return Err(ApiError::field("at", why));
    }
    let entered = enter(ctx, caller, (&c, &e, &access), all).await?;
    Ok(json!({"entered": entered}))
}

/// One person in the files, with the first time of them all.
struct Seen {
    at: Option<DateTime<Utc>>,
    sent_by: Option<String>,
}

/// What files say about one campaign.
struct Look<'a> {
    c: &'a Campaign,
    /// The names of the other campaigns that were looked for.
    others: HashMap<Uuid, &'a str>,
    states: HashMap<Uuid, StateRow>,
    people: HashMap<Uuid, Person>,
    seen: HashMap<Uuid, Seen>,
}

impl Look<'_> {
    fn saw(&mut self, id: Uuid, at: Option<DateTime<Utc>>, sent_by: Option<&String>) {
        let new = Seen {
            at,
            sent_by: sent_by.cloned(),
        };
        match self.seen.entry(id) {
            Place::Vacant(free) => {
                free.insert(new);
            }
            Place::Occupied(mut known) => {
                let before = known.get().at;
                if at.is_some_and(|at| before.is_none_or(|before| at < before)) {
                    known.insert(new);
                }
            }
        }
    }

    fn settled(&self, id: Uuid) -> Option<DateTime<Utc>> {
        self.states.get(&id).and_then(|s| s.settled_at)
    }

    /// Returns why it says nothing about this campaign.
    fn email(&mut self, found: &Found) -> Result<(), String> {
        let here = |who: &&Who| who.campaign == self.c.id;
        let mine: Vec<Uuid> = found
            .people
            .iter()
            .filter(here)
            .map(|w| w.participation)
            .collect();
        for id in &mine {
            // Nobody reported it before it was there: then a clock was wrong.
            let sent = self.settled(*id);
            let at = found.at.and_then(|at| possible(at, self.c).ok());
            let at = at.map(|at| after(at, sent));
            let at = at.filter(|at| sent.is_none_or(|sent| *at >= sent));
            self.saw(*id, at, found.sent_by.as_ref());
        }
        if !mine.is_empty() {
            return Ok(());
        }
        let other = found
            .people
            .iter()
            .find_map(|w| self.others.get(&w.campaign));
        Err(match other {
            Some(name) => format!("This belongs to the campaign “{name}”. Enter it there."),
            None if found.tests > 0 => "This is a test email. Nobody is counted for it.".into(),
            None if found.unclear => "The link in this email is gone, and this person got emails \
                 of several campaigns. Enter it by hand where it belongs."
                .into(),
            None => "This email names nobody of this campaign.".into(),
        })
    }

    fn row(&mut self, id: Option<Uuid>, at: Option<DateTime<Utc>>) -> Result<(), &'static str> {
        let state = id.and_then(|id| self.states.get(&id));
        let state = state.ok_or("There is nobody with this address in this campaign.")?;
        if !["sent", "unclear"].contains(&state.sending.as_str()) {
            return Err("This person did not get the email.");
        }
        let (id, sent) = (state.id, state.settled_at);
        let at = at.map(|at| possible(at, self.c)).transpose()?;
        let at = at.map(|at| after(at, sent));
        if at.zip(sent).is_some_and(|(at, sent)| at < sent) {
            return Err(TOO_EARLY);
        }
        self.saw(id, at, None);
        Ok(())
    }

    fn finish(self, mut contents: Contents) -> Value {
        let mut found: Vec<_> = self.seen.into_iter().collect();
        found.sort_by_cached_key(|(id, _)| self.people.get(id).map(Person::order));
        let found = found.into_iter().filter_map(|(id, seen)| {
            let (person, state) = (self.people.get(&id)?, self.states.get(&id)?);
            let earlier = |before: DateTime<Utc>| seen.at.is_some_and(|at| at < before);
            let by_hand = state.how.as_deref() == Some("by_hand");
            let known = match state.at {
                Some(_) if state.taken_back => Some("taken_back"),
                Some(before) if by_hand || !earlier(before) => Some("reported"),
                _ => None,
            };
            Some(json!({
                "id": id,
                "first_name": person.first_name,
                "last_name": person.last_name,
                "email": person.email,
                "at": seen.at,
                "sent_by": seen.sent_by,
                "known": known,
            }))
        });
        contents.refused.sort_by_key(|r| r.number);
        json!({
            "found": found.collect::<Vec<_>>(),
            "unknown": std::mem::take(&mut contents.refused),
            "unknown_total": contents.refused_total,
        })
    }
}

/// Says who reported the email according to these files. Enters nothing.
pub async fn look(
    ctx: &AppContext,
    caller: &Caller,
    campaign: Uuid,
    files: Vec<File>,
) -> Result<Value, ApiError> {
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    access.require(CompanyRole::Operator)?;
    if files.is_empty() {
        return Err(ApiError::field("file", "Choose a file."));
    }
    let _turn = TURN.acquire().await.map_err(ApiError::internal)?;
    // An email of another campaign must not count for this one.
    let all = siphon_db::campaigns::list(&ctx.db.pool, e.id).await?;
    let started = all.into_iter().filter(|c| c.started_at.is_some());
    let all: Vec<_> = started.map(|c| (c, e.clone())).collect();
    let known = Known::of(ctx, &all, None).await?;
    let states = db::states(&ctx.db.pool, c.id).await?;
    let people = participants::of(ctx, c.id).await?;
    let zone = e.scope.time_zone;
    aside(move || {
        let mut contents = files::read(&known, zone, files);
        let mut look = Look {
            c: &c,
            others: all
                .iter()
                .map(|(c, _)| (c.id, c.settings.name.as_str()))
                .collect(),
            states: states.into_iter().map(|s| (s.id, s)).collect(),
            people: people.into_iter().map(|(id, p)| (id, p.person)).collect(),
            seen: HashMap::new(),
        };
        let by_address = look
            .people
            .iter()
            .map(|(id, p)| (p.email.to_lowercase(), *id));
        let by_address: HashMap<String, Uuid> = by_address.collect();
        for email in std::mem::take(&mut contents.emails) {
            if let Err(why) = look.email(&email.found) {
                contents.refuse_later(email.number, email.file, why);
            }
        }
        for row in std::mem::take(&mut contents.rows) {
            let id = by_address.get(&row.address.to_lowercase()).copied();
            if let Err(why) = look.row(id, row.at) {
                contents.refuse_later(row.number, row.place, why);
            }
        }
        look.finish(contents)
    })
    .await
}
