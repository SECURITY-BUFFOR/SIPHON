//! Reviewers find out which passwords were real. They see who typed what for which service and
//! what hints there are, open one password at a time, and say what they found out.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::{Map, Value, json};
use siphon_db::Cipher;
use siphon_db::review::{
    self as db, AttemptRow, By, Change, ElsewhereRow, EntryRow, PasswordRow, StepRow, VerdictRow,
};
use siphon_db::services::ServiceRow;
use siphon_protocol::rules::Handling;
use uuid::Uuid;

use super::Answer;
use super::hints::{Attempt, Hints, Often};
use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::audit::{self, Entry, Event};
use crate::campaigns::participants::Participant;
use crate::campaigns::{self, Campaign};
use crate::engagements::Engagement;
use crate::input::Input;
use crate::people::Person;
use crate::scenarios::aside;
use crate::{ApiError, AppContext, companies, notifications};

/// How long a password is shown.
const SHOWN: TimeDelta = TimeDelta::seconds(30);
const NOTE_MAX: usize = 2000;
const REASON_MAX: usize = 1000;

const VERDICTS: [&str; 3] = ["real", "not_real", "unsure"];

/// When a second factor was checked, and until when that is recent enough.
pub type SecondFactor = Option<(DateTime<Utc>, DateTime<Utc>)>;

/// For the audit log.
pub(crate) fn named(p: &Person) -> String {
    let name = format!("{} {}", p.first_name, p.last_name);
    match name.trim() {
        "" => p.email.clone(),
        name => format!("{name} <{}>", p.email),
    }
}

/// Details of an entry in the audit log.
pub(crate) fn details(e: &Engagement, access: &CompanyAccess, more: Value) -> Value {
    let mut details = json!({
        "engagement": e.name,
        "engagement_id": e.id,
        "company": access.company.name(),
        "company_id": access.company.id,
    });
    if let (Some(details), Value::Object(more)) = (details.as_object_mut(), more) {
        details.extend(more);
    }
    details
}

/// Whether somebody still has to look at the passwords of one person for one service: nobody did,
/// or another one arrived after a verdict other than "real".
pub(super) fn to_decide(decided: Option<(&str, DateTime<Utc>)>, last: DateTime<Utc>) -> bool {
    decided.is_none_or(|(verdict, at)| verdict != "real" && last > at)
}

// ---- reading ----

#[derive(Serialize)]
struct Verdict {
    verdict: String,
    note: String,
    at: DateTime<Utc>,
    by: String,
}

#[derive(Serialize)]
struct Shown {
    submission: Uuid,
    position: i32,
    at: DateTime<Utc>,
    /// What the form calls it.
    label: String,
    username: Option<String>,
    /// All that was collected of it, when the page leaves passwords out.
    masked: Option<String>,
    hints: Hints,
    /// It came after the verdict, or after the review was closed.
    new: bool,
}

/// What one person typed for one service.
#[derive(Serialize)]
struct Item {
    participation: Uuid,
    person: Value,
    service: Value,
    verdict: Option<Verdict>,
    to_decide: bool,
    /// How many different passwords these are.
    different: usize,
    /// The newest is first.
    attempts: Vec<Shown>,
}

/// What is known of a form with passwords.
struct Form {
    username: Option<String>,
    /// Of all its answers.
    labels: Vec<String>,
}

impl Form {
    fn of(answers: Vec<Answer>) -> Self {
        let (mut username, mut labels) = (None, Vec::with_capacity(answers.len()));
        for a in answers {
            if username.is_none() && a.handling == Handling::Username {
                username = a.value.filter(|v| !v.is_empty());
            }
            labels.push(a.label);
        }
        Self { username, labels }
    }

    /// The forms of a campaign with passwords. There can be many with a lot of text, so only what
    /// is needed stays in memory.
    async fn all(
        ctx: &AppContext,
        campaign: Uuid,
        only: Option<Uuid>,
    ) -> Result<HashMap<Uuid, Self>, ApiError> {
        let mut all = HashMap::new();
        let mut last = Uuid::nil();
        loop {
            let rows = db::forms(&ctx.db.pool, campaign, only, last).await?;
            let Some((newest, _)) = rows.last() else {
                return Ok(all);
            };
            last = *newest;
            let cipher = ctx.cipher.clone();
            let read = aside(move || {
                let form = |(id, sealed): (Uuid, Vec<u8>)| {
                    let answers = cipher.dec_json(&sealed)?;
                    Ok::<_, ApiError>((id, Self::of(answers)))
                };
                rows.into_iter()
                    .map(form)
                    .collect::<Result<Vec<_>, ApiError>>()
            });
            all.extend(read.await??);
        }
    }
}

/// An attempt with what is sealed in it.
struct Opened {
    row: AttemptRow,
    label: String,
    attempt: Attempt,
}

impl Opened {
    fn of(cipher: &Cipher, row: AttemptRow, form: Option<&Form>) -> Result<Self, ApiError> {
        let number = usize::try_from(row.position).ok();
        let label = form.zip(number).and_then(|(f, n)| f.labels.get(n));
        Ok(Self {
            label: label.cloned().unwrap_or_default(),
            attempt: Attempt {
                service: row.service,
                username: form.and_then(|f| f.username.clone()),
                same: row.same,
                looks: cipher.dec_json(&row.looks)?,
            },
            row,
        })
    }
}

/// A participation and a service.
type Key = (Uuid, Option<Uuid>);

/// Everything about the passwords of a campaign, most of it still sealed.
struct Rows {
    attempts: Vec<AttemptRow>,
    forms: HashMap<Uuid, Form>,
    elsewhere: Vec<ElsewhereRow>,
    people: Vec<(Uuid, Vec<u8>)>,
    verdicts: Vec<VerdictRow>,
    services: Vec<ServiceRow>,
    steps: Vec<StepRow>,
}

impl Rows {
    /// Of all people, or only of one participation.
    async fn read(
        ctx: &AppContext,
        c: &Campaign,
        company: Uuid,
        only: Option<Uuid>,
    ) -> Result<Self, ApiError> {
        let pool = &ctx.db.pool;
        let attempts = db::attempts(pool, c.id, only).await?;
        let unique = |id: fn(&AttemptRow) -> Uuid| {
            let mut ids: Vec<Uuid> = attempts.iter().map(id).collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        Ok(Self {
            // After the attempts, so that none is without its form.
            forms: Form::all(ctx, c.id, only).await?,
            elsewhere: db::elsewhere(pool, c.id, &unique(|a| a.person)).await?,
            people: db::people(pool, &unique(|a| a.participation)).await?,
            verdicts: db::verdicts(pool, c.id, only).await?,
            services: siphon_db::services::list(pool, company).await?,
            steps: db::steps(pool, c.id).await?,
            attempts,
        })
    }

    fn closed_at(&self) -> Option<DateTime<Utc>> {
        let mut closed = self.steps.iter().rev().filter(|s| s.step == "closed");
        closed.next().map(|s| s.at)
    }

    fn is_closed(&self) -> bool {
        self.steps.last().is_some_and(|s| s.step == "closed")
    }

    fn items(self, cipher: &Cipher) -> Result<Vec<Item>, ApiError> {
        let closed_at = self.closed_at();
        let services: HashMap<Uuid, &ServiceRow> =
            self.services.iter().map(|s| (s.id, s)).collect();
        let mut people = HashMap::new();
        for (id, data) in &self.people {
            people.insert(*id, cipher.dec_json::<Participant>(data)?.person);
        }
        let mut verdicts = HashMap::new();
        for v in &self.verdicts {
            let note = v.note.as_ref().map(|n| cipher.dec_str(n)).transpose()?;
            let verdict = Verdict {
                verdict: v.verdict.clone(),
                note: note.unwrap_or_default(),
                at: v.decided_at,
                by: cipher.dec_str(&v.decided_by_name)?,
            };
            verdicts.insert((v.participation, v.service), verdict);
        }
        // Everything that a person typed counts for the hints, in other campaigns, too.
        let mut often = Often::default();
        for e in &self.elsewhere {
            often.count(e.same, e.service);
        }
        let mut groups: Vec<(Key, Vec<Opened>)> = Vec::new();
        let mut places = HashMap::new();
        for row in self.attempts {
            let key = (row.participation, row.service);
            let form = self.forms.get(&row.submission);
            let opened = Opened::of(cipher, row, form)?;
            often.count(opened.row.same, opened.row.service);
            let place = *places.entry(key).or_insert_with(|| {
                groups.push((key, Vec::new()));
                groups.len() - 1
            });
            groups[place].1.push(opened);
        }
        let nobody = Person::default();
        let item = |((participation, service), attempts): (Key, Vec<Opened>)| {
            let person = people.get(&participation).unwrap_or(&nobody);
            let row = service.and_then(|id| services.get(&id));
            let verdict: Option<Verdict> = verdicts.remove(&(participation, service));
            let decided = verdict.as_ref().map(|v| v.at);
            let last = attempts.iter().map(|a| a.row.arrived).max();
            let last = last.unwrap_or_default();
            let to_decide = to_decide(verdict.as_ref().map(|v| (v.verdict.as_str(), v.at)), last);
            let mut different: Vec<Uuid> = attempts.iter().map(|a| a.row.same).collect();
            different.sort_unstable();
            different.dedup();
            let known = decided.max(closed_at);
            let shown = |a: &Opened| Shown {
                submission: a.row.submission,
                position: a.row.position,
                at: a.row.at,
                label: a.label.clone(),
                username: a.attempt.username.clone(),
                masked: a.attempt.looks.masked.map(|m| m.to_string()),
                hints: Hints::of(&a.attempt, &often, person, row.map(|s| &s.fields)),
                new: known.is_some_and(|known| a.row.arrived > known),
            };
            Item {
                participation,
                person: json!({
                    "email": person.email,
                    "first_name": person.first_name,
                    "last_name": person.last_name,
                    "department": person.department,
                    "position": person.position,
                }),
                service: json!(service.map(|id| json!({
                    "id": id,
                    "name": row.map(|s| &s.fields.name),
                }))),
                to_decide,
                different: different.len(),
                attempts: attempts.iter().map(shown).collect(),
                verdict,
            }
        };
        let mut items: Vec<Item> = groups.into_iter().map(item).collect();
        items.sort_by_cached_key(|i| {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_lowercase();
            (
                text(&i.service["name"]),
                text(&i.person["last_name"]),
                text(&i.person["first_name"]),
                i.participation,
            )
        });
        Ok(items)
    }
}

fn steps_json(cipher: &Cipher, steps: &[StepRow]) -> Result<Vec<Value>, ApiError> {
    let step = |s: &StepRow| {
        let open = |sealed: &Option<Vec<u8>>| sealed.as_ref().map(|s| cipher.dec_str(s));
        Ok(json!({
            "step": s.step,
            "at": s.at,
            "by": open(&s.by_name).transpose()?,
            "reason": open(&s.reason).transpose()?,
        }))
    };
    steps.iter().map(step).collect()
}

/// All passwords of a campaign, without the passwords.
pub async fn review(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
    second_factor: SecondFactor,
) -> Result<Value, ApiError> {
    access.require(CompanyRole::Reviewer)?;
    let rows = Rows::read(ctx, c, access.company.id, None).await?;
    let steps = steps_json(&ctx.cipher, &rows.steps)?;
    let state = if rows.is_closed() { "closed" } else { "open" };
    let cipher = ctx.cipher.clone();
    let items = aside(move || rows.items(&cipher)).await??;
    Ok(json!({
        "state": state,
        "steps": steps,
        "total": items.len(),
        "to_decide": items.iter().filter(|i| i.to_decide).count(),
        "second_factor": second_factor.map(|(at, until)| json!({"at": at, "until": until})),
        "entries": items,
    }))
}

// ---- showing a password ----

/// One password, for a moment. It is written down before anybody sees it. How old it is does not
/// matter, and neither does whether the campaign or its review is over.
pub async fn password(
    ctx: &AppContext,
    caller: &Caller,
    second_factor: SecondFactor,
    submission: Uuid,
    position: i32,
) -> Result<Value, ApiError> {
    let pool = &ctx.db.pool;
    let campaign = db::campaign_of(pool, submission).await?;
    let campaign = campaign.ok_or_else(ApiError::not_found)?;
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    access.require(CompanyRole::Reviewer)?;
    if second_factor.is_none() {
        return Err(ApiError::second_factor_required());
    }
    let row = db::password(pool, submission, position).await?;
    let row: PasswordRow = row.ok_or_else(ApiError::not_found)?;
    let person = ctx.cipher.dec_json::<Participant>(&row.who)?.person;
    let password = ctx.cipher.dec_str(&row.password)?;
    let more = json!({
        "person": named(&person),
        "participation": row.participation,
        "service": row.service,
        "submission": submission,
        "typed": row.at,
    });
    audit::record_required(
        ctx,
        Event::ReviewPasswordShown,
        Some(&caller.user),
        Some(campaigns::subject(&c)),
        details(&e, &access, more),
    )
    .await?;
    Ok(json!({"password": password, "seconds": SHOWN.num_seconds()}))
}

// ---- deciding ----

fn closed() -> ApiError {
    ApiError::conflict("This review is closed. Open it again to change a verdict.")
}

/// How many passwords somebody has in front of them. What arrived since then they do not know.
fn seen(body: &Map<String, Value>) -> Option<i64> {
    body.get("seen").and_then(Value::as_i64)
}

/// What somebody wants with a verdict.
enum Wish {
    Decide(&'static str),
    TakeBack,
    /// Only the note is another one.
    Note,
}

/// Gives, changes or takes back the verdict about what a person typed for a service, or changes
/// only its note.
pub async fn decide(
    ctx: &AppContext,
    caller: &Caller,
    participation: Uuid,
    service: Option<Uuid>,
    body: Map<String, Value>,
) -> Result<Value, ApiError> {
    let pool = &ctx.db.pool;
    let campaign = siphon_db::sending::campaign_of(pool, participation).await?;
    let campaign = campaign.ok_or_else(ApiError::not_found)?;
    let (c, e, access) = campaigns::get(ctx, caller, campaign).await?;
    access.require(CompanyRole::Reviewer)?;
    let has_note = body.contains_key("note");
    let wish = match body.get("verdict") {
        Some(Value::Null) => Some(Wish::TakeBack),
        Some(Value::String(v)) => VERDICTS
            .into_iter()
            .find(|known| known == v)
            .map(Wish::Decide),
        None if has_note => Some(Wish::Note),
        _ => None,
    };
    let seen = seen(&body);
    let mut input = Input::new(body);
    let mut note = String::new();
    input.text("note", NOTE_MAX, &mut note);
    if wish.is_none() {
        input.error("verdict", "Choose real, not real or unsure.");
    }
    if matches!(wish, Some(Wish::Decide(_))) && seen.is_none() {
        input.error("seen", "Say how many attempts you have seen, as a number.");
    }
    input.finish()?;

    let row = db::people(pool, &[participation]).await?.pop();
    let person = row.map(|(_, data)| ctx.cipher.dec_json::<Participant>(&data));
    let person = person.transpose()?.map(|p| named(&p.person));
    let of = match service {
        Some(id) => siphon_db::services::get(pool, access.company.id, id).await?,
        None => None,
    };
    let mut change = Change::begin(pool, c.id).await?;
    let attempts = change.attempts(participation, service).await?;
    if attempts == 0 {
        return Err(ApiError::not_found());
    }
    if change.closed {
        return Err(closed());
    }
    let user = &caller.user;
    let (name, sealed_note) = (
        ctx.cipher.enc_str(&user.username)?,
        (!note.is_empty()).then(|| ctx.cipher.enc_str(&note)),
    );
    let sealed_note = sealed_note.transpose()?;
    let by = By {
        id: user.id,
        name: &name,
    };
    let mut more = json!({
        "person": person,
        "participation": participation,
        "service": of.map(|s| s.fields.name),
    });
    let event = match wish {
        Some(Wish::Decide(verdict)) => {
            if seen != Some(attempts) {
                return Err(ApiError::conflict(
                    "Another password arrived for this person meanwhile. Look at it, then decide.",
                ));
            }
            let note = has_note.then_some(sealed_note.as_deref());
            let done = change.decide(participation, service, verdict, note, by);
            done.await?;
            more["verdict"] = json!(verdict);
            Event::ReviewVerdict
        }
        Some(Wish::Note) => {
            let note = sealed_note.as_deref();
            if !change.note(participation, service, note).await? {
                return Err(ApiError::conflict(
                    "There is no verdict here any more. Decide first, then write the note.",
                ));
            }
            Event::ReviewNote
        }
        _ => {
            change.undecide(participation, service).await?;
            more["verdict"] = Value::Null;
            Event::ReviewVerdict
        }
    };
    let subject = Some(campaigns::subject(&c));
    let more = details(&e, &access, more);
    let entry = Entry::new(ctx, event, Some(user), subject, &more)?;
    change.finish(entry.row()).await?;

    let rows = Rows::read(ctx, &c, access.company.id, Some(participation)).await?;
    let mut items = rows.items(&ctx.cipher)?.into_iter();
    let item = items.find(|i| i.service["id"] == json!(service));
    Ok(json!(item.ok_or_else(ApiError::not_found)?))
}

/// From now on the verdicts stay as they are. The body says what somebody has in front of them who
/// closes it: how many passwords there are, and how many people and services are not decided.
pub async fn close(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
    body: Map<String, Value>,
) -> Result<(), ApiError> {
    access.require(CompanyRole::Reviewer)?;
    let known = seen(&body).zip(body.get("to_decide").and_then(Value::as_u64));
    let known = known.ok_or_else(|| {
        ApiError::field(
            "seen",
            "Say how many passwords you have seen, and how many are to decide.",
        )
    })?;
    let mut change = Change::begin(&ctx.db.pool, c.id).await?;
    if change.closed {
        return Err(ApiError::conflict("This review is closed already."));
    }
    let entries = change.entries().await?;
    let open = |e: &&EntryRow| to_decide(e.verdict.as_deref().zip(e.decided_at), e.last);
    let undecided = entries.iter().filter(open).count();
    let attempts: i64 = entries.iter().map(|e| e.attempts).sum();
    if known != (attempts, undecided as u64) {
        return Err(ApiError::conflict(
            "The review changed meanwhile. Look at what is new, then close it.",
        ));
    }
    let user = &access.caller.user;
    let name = ctx.cipher.enc_str(&user.username)?;
    let by = By {
        id: user.id,
        name: &name,
    };
    change.close(by).await?;
    let more = json!({"passwords": entries.len(), "undecided": undecided});
    let subject = Some(campaigns::subject(c));
    let more = details(e, access, more);
    let entry = Entry::new(ctx, Event::ReviewClosed, Some(user), subject, &more)?;
    Ok(change.finish(entry.row()).await?)
}

/// Lets reviewers change verdicts again.
pub async fn reopen(
    ctx: &AppContext,
    access: &CompanyAccess,
    e: &Engagement,
    c: &Campaign,
    body: Map<String, Value>,
) -> Result<(), ApiError> {
    access.require(CompanyRole::Reviewer)?;
    let mut input = Input::new(body);
    let mut reason = String::new();
    input.text("reason", REASON_MAX, &mut reason);
    if reason.is_empty() {
        input.error("reason", "Say why it is opened again.");
    }
    input.finish()?;
    let user = &access.caller.user;
    let name = ctx.cipher.enc_str(&user.username)?;
    let by = By {
        id: user.id,
        name: &name,
    };
    let sealed = ctx.cipher.enc_str(&reason)?;
    let mut change = Change::begin(&ctx.db.pool, c.id).await?;
    if !change.closed {
        return Err(ApiError::conflict("This review is open."));
    }
    change.reopen(by, &sealed).await?;
    let subject = Some(campaigns::subject(c));
    let more = details(e, access, json!({"reason": reason}));
    let entry = Entry::new(ctx, Event::ReviewReopened, Some(user), subject, &more)?;
    Ok(change.finish(entry.row()).await?)
}

/// Tells the reviewers that a password arrived for a review that was closed.
pub(super) async fn tell(ctx: &AppContext, campaign: Uuid) -> Result<(), ApiError> {
    let pool = &ctx.db.pool;
    let Some(c) = siphon_db::campaigns::get(pool, campaign).await? else {
        return Ok(());
    };
    let Some(e) = siphon_db::engagements::get(pool, c.engagement_id).await? else {
        return Ok(());
    };
    let reviewers = companies::with_role(ctx, e.company_id, CompanyRole::Reviewer).await?;
    let message = notifications::Message {
        title: "A review is opened again".into(),
        text: format!(
            "A password arrived for “{}” after its review was closed. Decide whether it is real, \
             then close the review again.",
            c.settings.name
        ),
        link_url: Some(format!("/campaigns/{}/review", c.id)),
    };
    notifications::notify(ctx, &reviewers, "review_reopened", None, &message).await?;
    Ok(())
}
