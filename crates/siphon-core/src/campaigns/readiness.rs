//! What a campaign needs before it can start, and what of it is there.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use siphon_protocol::rules::Handling;
use siphon_protocol::text;
use uuid::Uuid;

use super::{Campaign, begins};
use crate::agents;
use crate::axiom::language::Language;
use crate::certificates::Status;
use crate::companies::Company;
use crate::emails::{self, Email};
use crate::engagements::{self, Engagement, State};
use crate::flow;
use crate::people::{self, Person};
use crate::reach::{self, Problem};
use crate::scenarios::{self, Stage, aside};
use crate::senders::{self, Sender};
use crate::web_addresses::{self, WebAddress};
use crate::{ApiError, AppContext, sending};

/// One thing that a campaign needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub kind: &'static str,
    pub ready: bool,
    /// Whether it cannot start without.
    pub required: bool,
    pub text: String,
    /// The page that it is about.
    pub stage: Option<Uuid>,
}

impl Check {
    fn ready(kind: &'static str, text: impl Into<String>) -> Self {
        Self {
            kind,
            ready: true,
            required: true,
            text: text.into(),
            stage: None,
        }
    }

    fn missing(kind: &'static str, text: impl Into<String>) -> Self {
        Self {
            ready: false,
            ..Self::ready(kind, text)
        }
    }

    fn advice(kind: &'static str, text: impl Into<String>) -> Self {
        Self {
            required: false,
            ..Self::missing(kind, text)
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "kind": self.kind,
            "ready": self.ready,
            "required": self.required,
            "text": self.text,
            "stage": self.stage,
        })
    }

    /// Whether it keeps the campaign from starting.
    pub fn stops(&self) -> bool {
        self.required && !self.ready
    }
}

// ---- what was found out over the network ----

/// How long an answer counts. The start asks again in any case.
const FRESH: Duration = Duration::from_secs(15 * 60);

struct Answer<A> {
    /// When that which was asked about changed last.
    about: DateTime<Utc>,
    at: Instant,
    said: A,
}

/// Answers of others, by what was asked about.
struct Answers<K, A>(Mutex<HashMap<K, Answer<A>>>);

impl<K, A> Default for Answers<K, A> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash, A: Clone> Answers<K, A> {
    fn set(&self, key: K, about: DateTime<Utc>, said: A) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, answer| answer.at.elapsed() < FRESH);
        let at = Instant::now();
        all.insert(key, Answer { about, at, said });
    }

    fn get(&self, key: &K, about: DateTime<Utc>) -> Option<A> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = all.get(key)?;
        let counts = answer.about == about && answer.at.elapsed() < FRESH;
        counts.then(|| answer.said.clone())
    }
}

/// What mail servers and web addresses answered last. Looking at a campaign asks nobody.
#[derive(Default)]
pub struct Asked {
    senders: Answers<Uuid, Result<&'static str, String>>,
    addresses: Answers<Uuid, Result<(), Problem>>,
}

/// Signs in at the mail server and opens the web address of a campaign.
pub async fn ask(ctx: &AppContext, c: &Campaign) -> Result<(), ApiError> {
    let sender = async {
        if let Some(id) = c.settings.sender_id {
            let sender = senders::by_id(ctx, id).await?;
            let answer = senders::attempt(ctx, &sender).await;
            let answer = answer.map_err(|e| e.to_string());
            ctx.asked.senders.set(id, sender.updated(), answer);
        }
        Ok::<_, ApiError>(())
    };
    let address = async {
        if let Some((address, updated)) = address_of(ctx, c).await? {
            let end = match address.test_scenario {
                Some(id) => siphon_db::scenarios::get(&ctx.db.pool, id).await?,
                None => None,
            };
            let end = end.and_then(|s| s.about.redirect_url);
            let answer = reach::opens(&address, end.as_deref()).await;
            ctx.asked.addresses.set(address.id, updated, answer);
        }
        Ok(())
    };
    tokio::try_join!(sender, address)?;
    Ok(())
}

async fn address_of(
    ctx: &AppContext,
    c: &Campaign,
) -> Result<Option<(WebAddress, DateTime<Utc>)>, ApiError> {
    let Some(id) = c.settings.web_address_id else {
        return Ok(None);
    };
    let row = siphon_db::web_addresses::by_id(&ctx.db.pool, id).await?;
    let open = |row: siphon_db::web_addresses::WebAddressRow| {
        let updated = row.updated;
        Ok((web_addresses::open_row(ctx, row)?, updated))
    };
    row.map(open).transpose()
}

// ---- the checks ----

fn count(n: usize, one: &str, more: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {more}"),
    }
}

pub(super) fn engagement(e: &Engagement, now: DateTime<Utc>) -> Check {
    const KIND: &str = "engagement";
    match engagements::state(e, now) {
        State::Running | State::Upcoming => {
            let dates = e.scope.starts_on.zip(e.scope.ends_on);
            let dates = dates.map_or(String::new(), |(from, to)| format!(", {from} to {to}"));
            Check::ready(KIND, format!("Engagement: signed{dates}."))
        }
        State::Stopped => Check::missing(KIND, "This engagement is stopped."),
        State::Ended => Check::missing(KIND, "This engagement is over."),
        State::Incomplete(missing) => {
            let names = missing.iter().map(|m| match *m {
                "approver" => "who approved it",
                "authorization" => "the signed authorization",
                "emergency_contact" => "an emergency contact",
                other => other,
            });
            let names = names.collect::<Vec<_>>().join(", ");
            Check::missing(
                KIND,
                format!("This engagement is not complete yet. Missing: {names}."),
            )
        }
    }
}

fn schedule(c: &Campaign, e: &Engagement, now: DateTime<Utc>) -> Option<Check> {
    const KIND: &str = "schedule";
    let (from, until) = e.scope.window()?;
    let (first, last) = e.scope.starts_on.zip(e.scope.ends_on)?;
    let begins = begins(&c.settings, e.scope.time_zone, now);
    let schedule = sending::schedule(c, e, begins, begins, 1);
    Some(if begins < from {
        let text = format!("The engagement begins on {first}. Emails can go out from then on.");
        Check::missing(KIND, text)
    } else if begins >= until {
        let text = format!("The engagement ends on {last}. Emails must go out before.");
        Check::missing(KIND, text)
    } else if schedule.as_ref().is_some_and(|s| !s.has_time()) {
        let text = "There are no working hours left before the engagement ends.";
        Check::missing(KIND, text)
    } else if schedule.is_some_and(|s| s.is_cut()) {
        let text = format!(
            "The engagement ends on {last}, so the emails go out in less time than you chose."
        );
        Check::advice(KIND, text)
    } else if begins == now {
        Check::ready(KIND, "Schedule: right after the start.")
    } else {
        let local = begins.with_timezone(&e.scope.time_zone);
        Check::ready(
            KIND,
            format!("Schedule: from {}.", local.format("%Y-%m-%d, %H:%M")),
        )
    })
}

/// The people of a campaign, apart by whether the engagement covers their address.
pub struct Recipients {
    pub inside: Vec<(Uuid, Person)>,
    pub outside: Vec<(Uuid, Person)>,
}

pub async fn recipients(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
) -> Result<Recipients, ApiError> {
    let lists = siphon_db::campaigns::lists(&ctx.db.pool, c.id).await?;
    let lists: Vec<Uuid> = lists.iter().map(|l| l.id).collect();
    let people = people::on_lists(ctx, &lists).await?;
    let (inside, outside) = people
        .into_iter()
        .partition(|(_, p)| e.allows_address(&p.email));
    Ok(Recipients { inside, outside })
}

fn people(c: &Campaign, lists: usize, all: &Recipients) -> Vec<Check> {
    let mut found = Vec::new();
    let (inside, outside) = (all.inside.len(), all.outside.len());
    if inside + outside == 0 {
        found.push(Check::missing("people", "Choose a list with people."));
        return found;
    }
    let total = if c.settings.leave_out {
        inside
    } else {
        inside + outside
    };
    let lists = count(lists, "list", "lists");
    let people = count(total, "person", "people");
    found.push(match (c.settings.leave_out, outside) {
        (true, 1..) if inside == 0 => Check::missing(
            "people",
            "Nobody is left: the engagement covers none of these addresses.",
        ),
        (true, 1..) => {
            let are = if outside == 1 { "is" } else { "are" };
            let text = format!("{people} from {lists}, {outside} {are} left out.");
            Check::ready("people", text)
        }
        _ => Check::ready("people", format!("{people} from {lists}.")),
    });
    if outside > 0 && !c.settings.leave_out {
        let mut domains: BTreeMap<String, usize> = BTreeMap::new();
        for (_, person) in &all.outside {
            let domain = person.email.rsplit('@').next().unwrap_or_default();
            *domains.entry(domain.to_lowercase()).or_default() += 1;
        }
        // The most common ones first; a list can have hundreds.
        let mut domains: Vec<(String, usize)> = domains.into_iter().collect();
        domains.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let more = domains.len().saturating_sub(5);
        let mut names: Vec<String> = domains.into_iter().take(5).map(|(d, _)| d).collect();
        if more > 0 {
            names.push(format!("{more} more"));
        }
        let have = if outside == 1 {
            "has an address"
        } else {
            "have addresses"
        };
        found.push(Check::missing(
            "domains",
            format!(
                "{} {have} at {}, which the engagement does not cover.",
                count(outside, "person", "people"),
                names.join(", "),
            ),
        ));
    }
    found
}

/// What a placeholder is called in a sentence. `None` for those that always have a value.
fn called(name: &str) -> Option<String> {
    if let Some(column) = name.strip_prefix(text::EXTRA) {
        return Some(format!("“{}”", column.replace('_', " ")));
    }
    let named = match name {
        "full_name" => "name",
        "first_name" => "first name",
        "last_name" => "last name",
        "department" => "department",
        "position" => "position",
        _ => return None,
    };
    Some(named.into())
}

/// What a place is called where a placeholder stands.
fn attachment(name: &str) -> String {
    format!("the attachment “{name}”")
}

/// Placeholders for which there is nothing to put in. `own` has the names of those in files that
/// somebody made.
fn values<'a>(
    email: Option<&Email>,
    own: &[(String, BTreeSet<String>)],
    stages: &[Stage],
    company: &Company,
    people: impl Iterator<Item = &'a (Uuid, Person)>,
) -> Vec<Check> {
    // Each placeholder with the first place that uses it.
    let mut used: BTreeMap<&str, String> = BTreeMap::new();
    let content = email.map(|e| &e.content);
    let of_email = content.into_iter();
    let of_email = of_email.flat_map(|c| [&c.subject, &c.html, &c.text]);
    let of_email = of_email.map(|part| ("the email".to_string(), part));
    let attachments = content.into_iter().flat_map(|c| &c.attachments);
    let attachments = attachments.flat_map(|a| {
        let parts = [&a.name, &a.title, &a.text, &a.button, &a.html];
        parts.map(|part| (attachment(&a.name), part))
    });
    let of_pages = stages.iter();
    let of_pages = of_pages.map(|s| (format!("the page “{}”", s.name), &s.html));
    for (file, names) in own {
        for name in names {
            used.entry(name).or_insert_with(|| attachment(file));
        }
    }
    for (place, part) in of_email.chain(attachments).chain(of_pages) {
        for (_, name) in text::placeholders(part) {
            used.entry(name).or_insert_with(|| place.clone());
        }
    }
    let mut found = Vec::new();
    if company.fields.support_address.is_empty()
        && let Some(place) = used.get("company.support_address")
    {
        let text = format!("The company has no support address, which {place} uses.");
        found.push(Check::missing("values", text));
    }
    let names: Vec<(&str, String, &String)> = used
        .iter()
        .filter_map(|(name, place)| Some((*name, called(name)?, place)))
        .collect();
    let mut without = vec![0; names.len()];
    for (_, person) in people {
        for ((name, _, _), without) in names.iter().zip(&mut without) {
            if person.value(name).is_none_or(|v| v.is_empty()) {
                *without += 1;
            }
        }
    }
    for ((_, called, place), without) in names.iter().zip(without) {
        if without > 0 {
            let have = if without == 1 { "has" } else { "have" };
            let people = count(without, "person", "people");
            let text = format!("{people} {have} no {called}, which {place} uses.");
            found.push(Check::missing("values", text));
        }
    }
    found
}

/// Phones scan QR codes, and are often in none of the networks from where pages can be opened.
fn codes(email: Option<&Email>, e: &Engagement) -> Option<Check> {
    let has_code = email.is_some_and(|email| emails::shows_code(&email.content));
    (has_code && !e.visitors.is_everybody()).then(|| {
        let text = "Only certain networks or countries can open the pages. A phone that scans the \
                    QR code is often somewhere else, and does not get to them.";
        Check::advice("qrcode", text)
    })
}

/// Rules about departments and positions that fit nobody: most likely the list has no such column.
fn ways<'a>(
    stages: &[Stage],
    people: impl Iterator<Item = &'a (Uuid, Person)> + Clone,
) -> Vec<Check> {
    if people.clone().next().is_none() {
        return Vec::new();
    }
    let rules = stages
        .iter()
        .flat_map(|s| s.rules.iter().map(move |r| (s, r)));
    let rules = rules.filter_map(|(s, rule)| Some((s, rule, rule.person()?)));
    let without = rules.filter(|(_, rule, known)| {
        let mut people = people.clone();
        !people.any(|(_, p)| rule.fits_person(p.value(known.name()).as_ref()))
    });
    let checks = without.map(|(stage, rule, known)| {
        let test = flow::test_of(&rule.test, Language::English);
        let text = format!(
            "“{}” has a rule for people whose {} {test}, but there is nobody like that.",
            stage.name,
            known.name(),
        );
        Check {
            stage: Some(stage.id),
            ..Check::advice("ways", text)
        }
    });
    checks.collect()
}

/// The first page that has a field like this.
fn asks(stages: &[Stage], handling: Handling) -> Option<&Stage> {
    let has = |s: &&Stage| s.fields.iter().any(|f| f.handling == handling);
    stages.iter().find(has)
}

/// Whether passwords are left out. Nothing is said when nobody wants that.
fn passwords(stages: &[Stage]) -> Option<Check> {
    const KIND: &str = "passwords";
    asks(stages, Handling::MaskedPassword)?;
    let Some(page) = asks(stages, Handling::Password) else {
        let text = "Passwords: not collected, only their first and last character and length.";
        return Some(Check::ready(KIND, text));
    };
    let text = format!(
        "“{}” collects whole passwords, and another page does not.",
        page.name
    );
    Some(Check {
        stage: Some(page.id),
        ..Check::advice(KIND, text)
    })
}

fn pages(email: Option<&Email>, stages: &[Stage]) -> Vec<Check> {
    let mut found = Vec::new();
    if email.is_none() {
        found.push(Check::missing("email", "This campaign has no email yet."));
    }
    for m in scenarios::missing(email, stages, &scenarios::forms(stages), false) {
        let page = stages.iter().find(|s| Some(s.id) == m.stage);
        let text = match page {
            Some(page) => format!("“{}”: {}", page.name, m.text),
            None => m.text,
        };
        found.push(Check {
            stage: m.stage,
            ..Check::missing(m.about, text)
        });
    }
    if found.is_empty() {
        let pages = count(stages.len(), "page", "pages");
        found.push(Check::ready(
            "page",
            format!("Pages and email: 1 email, {pages}."),
        ));
    }
    found
}

/// The web address, its agent, and whether everything there can be opened.
async fn address(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    stages: &[Stage],
    email: Option<&Email>,
    now: DateTime<Utc>,
) -> Result<Vec<Check>, ApiError> {
    let Some((address, updated)) = address_of(ctx, c).await? else {
        let text = "Choose the web address where the pages are.";
        return Ok(vec![Check::missing("address", text)]);
    };
    let origin = address.origin();
    let mut found = Vec::new();
    if let Some(page) = scenarios::needs_https(stages).filter(|_| !address.https) {
        found.push(Check {
            stage: Some(page.id),
            ..Check::missing("https", scenarios::https_missing(&page.name))
        });
    }

    let agent = agents::behind_address(ctx, address.agent_id).await?;
    let name = &agent.name;
    let problem = if agent.removed_at.is_some() {
        Some(format!(
            "The agent “{name}” was removed. Choose another web address."
        ))
    } else if !ctx.agents.online(agent.id) {
        Some(format!("The agent “{name}” is not connected. Start it."))
    } else if agents::ignores_campaigns(&agent) {
        Some(format!(
            "The agent “{name}” is too old for campaigns. Update it."
        ))
    } else if agents::ignores_masked(&agent) && asks(stages, Handling::MaskedPassword).is_some() {
        Some(format!(
            "The agent “{name}” is too old to leave passwords out. Update it."
        ))
    } else if agents::ignores_people(&agent) && super::asks_about_people(stages) {
        Some(agents::too_old_for_people(name))
    } else if agents::ignores_attachments(&agent)
        && email.is_some_and(|email| emails::needs_newer_agent(&email.content))
    {
        Some(agents::too_old_for_attachments(name))
    } else {
        let problem = agents::problem_at(&agent, address.id, address.port);
        problem.map(|p| format!("The agent “{name}”: {p}"))
    };
    found.push(match problem {
        Some(text) => Check::missing("agent", text),
        None => Check::ready("agent", format!("The agent “{name}” is connected.")),
    });

    if address.https {
        let certificate = web_addresses::certificate(ctx, &address).await?;
        let ends = certificate.not_after;
        let last = e.scope.window().map(|(_, until)| until);
        found.push(match (certificate.status, certificate.problem) {
            (Status::Ready, _) if ends.is_some_and(|ends| ends <= now) => Check::missing(
                "certificate",
                format!("The certificate of {origin} has ended. Renew it."),
            ),
            (Status::Ready, _) if ends < last => Check::advice(
                "certificate",
                format!("The certificate of {origin} ends before the engagement does."),
            ),
            (Status::Ready, Some(problem)) => Check::advice(
                "certificate",
                format!("The certificate of {origin}: {problem}"),
            ),
            (Status::Ready, None) => Check::ready(
                "certificate",
                format!("There is a certificate for {origin}."),
            ),
            (_, Some(problem)) => Check::missing(
                "certificate",
                format!("There is no certificate for {origin}: {problem}"),
            ),
            (_, None) => Check::missing(
                "certificate",
                format!("There is no certificate for {origin} yet."),
            ),
        });
    }

    let served = engagements::state(e, now).is_served();
    if served && !agents::confirmed(ctx, agent.id, e).await? {
        let text = "The agent has not confirmed yet who can open the pages.";
        found.push(Check::missing("visitors", text));
    }
    // Only then does it lead anywhere.
    if served && !found.iter().any(Check::stops) {
        found.push(match ctx.asked.addresses.get(&address.id, updated) {
            None => Check::missing("open", format!("{origin} is not checked yet.")),
            Some(Ok(())) => Check::ready("open", format!("{origin} leads to the agent “{name}”.")),
            Some(Err(Problem::Elsewhere)) => Check::missing(
                "open",
                format!(
                    "{origin} does not lead to the agent “{name}”: something else answers there."
                ),
            ),
            Some(Err(problem)) => Check::advice(
                "open",
                format!(
                    "The server cannot open {origin}: {problem}. Try the test link from where \
                     people will open it."
                ),
            ),
        });
    }
    Ok(found)
}

async fn sender(ctx: &AppContext, c: &Campaign) -> Result<Check, ApiError> {
    const KIND: &str = "sender";
    let Some(id) = c.settings.sender_id else {
        return Ok(Check::missing(KIND, "Choose from where it is sent."));
    };
    let sender: Sender = senders::by_id(ctx, id).await?;
    let name = sender.name();
    Ok(match ctx.asked.senders.get(&id, sender.updated()) {
        None => Check::missing(
            KIND,
            format!("The mail server of “{name}” is not checked yet."),
        ),
        Some(Ok(text)) => Check::ready(KIND, format!("“{name}”: {text}")),
        Some(Err(text)) => Check::missing(KIND, format!("“{name}”: {text}")),
    })
}

async fn test_email(ctx: &AppContext, c: &Campaign) -> Result<Check, ApiError> {
    const KIND: &str = "test_email";
    let Some(tested) = c.tested_at else {
        return Ok(Check::advice(KIND, "Send yourself a test email first."));
    };
    let copy = siphon_db::scenarios::get(&ctx.db.pool, c.scenario_id).await?;
    Ok(match copy.is_some_and(|copy| copy.updated > tested) {
        true => Check::advice(
            KIND,
            "The email or the pages changed after the last test email.",
        ),
        false if siphon_db::agent_events::tested_after(&ctx.db.pool, c.id, tested).await? => {
            Check::ready(KIND, "Test email: sent and opened.")
        }
        false => Check::ready(KIND, "Test email: sent, not opened yet."),
    })
}

/// Everything that a campaign needs, in the order in which it is shown.
pub async fn readiness(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    company: &Company,
) -> Result<Vec<Check>, ApiError> {
    Ok(examine(ctx, c, e, company).await?.0)
}

/// The same with the people who were looked at.
pub(super) async fn examine(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    company: &Company,
) -> Result<(Vec<Check>, Recipients), ApiError> {
    let pool = &ctx.db.pool;
    let now = Utc::now();
    let mut found = vec![engagement(e, now)];
    if engagements::state(e, now).is_served() {
        found.extend(schedule(c, e, now));
    }
    let lists = siphon_db::campaigns::lists(pool, c.id).await?.len();
    let all = recipients(ctx, c, e).await?;
    found.extend(people(c, lists, &all));
    let email = siphon_db::emails::of(pool, c.scenario_id).await?;
    let stages = scenarios::stages(ctx, c.scenario_id).await?;
    let (mut own, mut broken) = (Vec::new(), Vec::new());
    if let Some(email) = &email {
        for (name, names) in emails::own_files(ctx, email).await? {
            match names {
                Ok(names) => own.push((name, names)),
                Err(problem) => {
                    let text = format!("The attachment “{name}” cannot be used. {problem}");
                    broken.push(Check::missing("email", text));
                }
            }
        }
    }
    if let Some(email) = &email
        && broken.is_empty()
        && emails::missing(email).is_none()
        && let Some(problem) = emails::grown(ctx, email, company).await?
    {
        broken.push(Check::missing("email", problem));
    }
    let company = company.clone();
    let leave_out = c.settings.leave_out;
    let (stages, email, checks, all) = aside(move || {
        let outside = all.outside.iter().filter(|_| !leave_out);
        let people = all.inside.iter().chain(outside);
        let mut checks = values(email.as_ref(), &own, &stages, &company, people.clone());
        checks.extend(ways(&stages, people));
        checks.extend(pages(email.as_ref(), &stages));
        checks.extend(passwords(&stages));
        (stages, email, checks, all)
    })
    .await?;
    found.extend(checks);
    found.extend(broken);
    found.extend(codes(email.as_ref(), e));
    if let Some(reason) = ctx.agents.pages.problem(c.scenario_id) {
        let text = format!("The pages cannot be shown: {reason}");
        found.push(Check::missing("page", text));
    }
    found.extend(address(ctx, c, e, &stages, email.as_ref(), now).await?);
    found.push(sender(ctx, c).await?);
    found.push(test_email(ctx, c).await?);
    Ok((found, all))
}
