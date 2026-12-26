//! The campaigns of a company side by side: how many people did what, by department, and who gave
//! a password more than once. Shares are of the people whose email was sent.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::departments::{self, Department};
use super::pace::{Moments, Pace};
use super::progress::{self, Step, Verdict, Went};
use crate::access::CompanyAccess;
use crate::campaigns::Campaign;
use crate::engagements::{self, Engagement};
use crate::people::Person;
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

/// More do not fit beside each other.
const CAMPAIGNS_MAX: usize = 12;
/// So many of the last ones are shown when nobody chose any.
const LAST: usize = 6;
/// So many people are on the page. A file has all.
const PEOPLE_MAX: usize = 200;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub(crate) struct Numbers {
    pub sent: usize,
    pub clicked: usize,
    pub password: usize,
    pub real: usize,
    pub reported: usize,
}

impl Numbers {
    pub fn add(&mut self, more: Self) {
        self.sent += more.sent;
        self.clicked += more.clicked;
        self.password += more.password;
        self.real += more.real;
        self.reported += more.reported;
    }
}

impl From<&Department> for Numbers {
    fn from(d: &Department) -> Self {
        Self {
            sent: d.sent,
            clicked: d.clicked,
            password: d.password,
            real: d.real,
            reported: d.reported,
        }
    }
}

/// One of the campaigns.
pub(crate) struct Compared {
    /// Its name, and the day it started when another one has the same name.
    pub label: String,
    pub c: Campaign,
    pub e: Engagement,
    pub numbers: Numbers,
    /// Seconds after the first email.
    pub first_report: Option<i64>,
    pub to_decide: usize,
}

/// A department in each of the campaigns. `None` where it got no email.
pub(crate) struct Row {
    pub name: Option<String>,
    pub campaigns: Vec<Option<Numbers>>,
}

/// Somebody who gave a password in more than one of the campaigns.
pub(crate) struct Again {
    /// As the last campaign knows them.
    pub person: Person,
    /// Which of the campaigns, and their participation there.
    pub gave: Vec<(usize, Uuid)>,
    /// In so many of the campaigns they got an email.
    pub of: usize,
}

pub struct Comparison {
    /// Every started campaign of the company, the newest first.
    available: Vec<(Campaign, String)>,
    /// The first one was first.
    pub(crate) campaigns: Vec<Compared>,
    pub(crate) departments: Vec<Row>,
    pub(crate) again: Vec<Again>,
}

#[derive(Default)]
struct Known {
    person: Person,
    gave: Vec<(usize, Uuid)>,
    of: usize,
}

/// What is collected from one campaign after the other, because each can be large.
#[derive(Default)]
struct Collected {
    departments: BTreeMap<String, Row>,
    /// By their address.
    people: HashMap<String, Known>,
}

impl Collected {
    /// Adds the campaign at `place`, whose people these are.
    fn add(&mut self, place: usize, all: Vec<Went>) -> (Numbers, usize) {
        let mut numbers = Numbers::default();
        for d in departments::departments(&all) {
            let mine = Numbers::from(&d);
            numbers.add(mine);
            if d.sent == 0 {
                continue;
            }
            let key = departments::key(d.name.as_deref().unwrap_or_default());
            let row = self.departments.entry(key).or_insert_with(|| Row {
                name: None,
                campaigns: Vec::new(),
            });
            // As the newest campaign writes it.
            row.name = d.name;
            row.campaigns.resize(place, None);
            row.campaigns.push(Some(mine));
        }
        let left = all
            .iter()
            .filter(|w| w.verdict() == Some(Verdict::ToDecide));
        let to_decide = left.count();
        for w in all {
            // Whose data is damaged has no address.
            if w.person.email.is_empty() || !w.did(Step::Sent) {
                continue;
            }
            let known = self
                .people
                .entry(w.person.email.to_lowercase())
                .or_default();
            known.of += 1;
            if w.did(Step::Password) {
                known.gave.push((place, w.row.id));
            }
            known.person = w.person;
        }
        (numbers, to_decide)
    }

    fn finish(mut self, campaigns: usize) -> (Vec<Row>, Vec<Again>) {
        let without = self.departments.remove("");
        let mut rows: Vec<Row> = self.departments.into_values().chain(without).collect();
        for row in &mut rows {
            row.campaigns.resize(campaigns, None);
        }
        let again = self.people.into_values().filter(|k| k.gave.len() > 1);
        let again = again.map(|k| Again {
            person: k.person,
            gave: k.gave,
            of: k.of,
        });
        let mut again: Vec<Again> = again.collect();
        again.sort_by_cached_key(|a| (usize::MAX - a.gave.len(), a.person.order()));
        (rows, again)
    }
}

/// The chosen ones of these campaigns.
fn chosen(
    all: &[(Campaign, String)],
    wish: Option<Vec<String>>,
) -> Result<HashSet<Uuid>, ApiError> {
    let wrong = |why: &str| ApiError::field("campaigns", why);
    let wish = wish.unwrap_or_default();
    if wish.is_empty() {
        return Ok(all.iter().take(LAST).map(|(c, _)| c.id).collect());
    }
    let ids: Option<HashSet<Uuid>> = wish.iter().map(|id| id.trim().parse().ok()).collect();
    let ids = ids.ok_or_else(|| wrong("Choose campaigns from the list."))?;
    if ids.len() > CAMPAIGNS_MAX {
        return Err(wrong("Choose at most 12 campaigns."));
    }
    let known: HashSet<Uuid> = all.iter().map(|(c, _)| c.id).collect();
    if !ids.is_subset(&known) {
        return Err(wrong(
            "One of these campaigns has not started yet or is not of this company. Choose again.",
        ));
    }
    Ok(ids)
}

/// Compares these campaigns of a company, or the last ones.
pub async fn compare(
    ctx: &AppContext,
    access: &CompanyAccess,
    campaigns: Option<Vec<String>>,
) -> Result<Comparison, ApiError> {
    let pool = &ctx.db.pool;
    let rows = siphon_db::campaigns::started(pool, access.company.id).await?;
    let ids: Vec<Uuid> = rows.iter().map(|c| c.engagement_id).collect();
    let engagements = engagements::by_id(ctx, &ids).await?;
    let named = rows.into_iter().filter_map(|c| {
        let name = engagements.get(&c.engagement_id)?.name.clone();
        Some((c, name))
    });
    let available: Vec<(Campaign, String)> = named.collect();
    let chosen = chosen(&available, campaigns)?;
    let mut collected = Collected::default();
    let mut compared = Vec::with_capacity(chosen.len());
    let from_first = available
        .iter()
        .rev()
        .filter(|(c, _)| chosen.contains(&c.id));
    for (place, (c, _)) in from_first.enumerate() {
        let Some(e) = engagements.get(&c.engagement_id) else {
            continue;
        };
        let (went, moments) = tokio::try_join!(progress::went(ctx, c), async {
            Ok(siphon_db::progress::moments(pool, c.id).await?)
        })?;
        let zone = e.scope.time_zone;
        let first_report = aside(move || {
            let moments = moments.into_iter().map(Moments::from);
            Pace::of(&moments.collect::<Vec<_>>(), zone).first_report
        });
        let first_report = first_report.await?;
        let (numbers, to_decide);
        (collected, numbers, to_decide) = aside(move || {
            let (numbers, to_decide) = collected.add(place, went);
            (collected, numbers, to_decide)
        })
        .await?;
        let name = &c.settings.name;
        let same = available
            .iter()
            .filter(|(other, _)| chosen.contains(&other.id) && other.settings.name == *name);
        // Whoever tries something gives several the same name on one day.
        let day = |c: &Campaign| c.started_at.map(|at| at.with_timezone(&zone).date_naive());
        let days: Vec<_> = same.map(|(other, _)| day(other)).collect();
        let label = match c.started_at.map(|at| at.with_timezone(&zone)) {
            Some(at) if days.iter().filter(|d| **d == day(c)).count() > 1 => {
                format!("{name} ({})", at.format("%-d %B %Y, %H:%M"))
            }
            Some(at) if days.len() > 1 => format!("{name} ({})", at.format("%-d %B %Y")),
            _ => name.clone(),
        };
        compared.push(Compared {
            label,
            c: c.clone(),
            e: e.clone(),
            numbers,
            first_report,
            to_decide,
        });
    }
    let count = compared.len();
    let (departments, again) = aside(move || collected.finish(count)).await?;
    Ok(Comparison {
        available,
        campaigns: compared,
        departments,
        again,
    })
}

fn started(c: &Campaign, engagement: &str) -> Value {
    let at: Option<DateTime<Utc>> = c.started_at;
    json!({
        "id": c.id,
        "name": c.settings.name,
        "engagement": {"id": c.engagement_id, "name": engagement},
        "started_at": at,
    })
}

impl Comparison {
    pub fn json(&self) -> Value {
        let campaigns = self.campaigns.iter().map(|x| {
            let mut v = started(&x.c, &x.e.name);
            v["label"] = json!(x.label);
            v["first_report"] = json!(x.first_report);
            v["to_decide"] = json!(x.to_decide);
            if let (Some(v), Value::Object(numbers)) = (v.as_object_mut(), json!(x.numbers)) {
                v.extend(numbers);
            }
            v
        });
        let departments = self.departments.iter();
        let departments = departments.map(|d| json!({"name": d.name, "campaigns": d.campaigns}));
        let again = self.again.iter().take(PEOPLE_MAX).map(|a| {
            let gave = a.gave.iter().map(|(place, participation)| {
                let x = &self.campaigns[*place];
                json!({"id": x.c.id, "label": x.label, "participation": participation})
            });
            json!({
                "email": a.person.email,
                "first_name": a.person.first_name,
                "last_name": a.person.last_name,
                "department": a.person.department,
                "of": a.of,
                "campaigns": gave.collect::<Vec<_>>(),
            })
        });
        let available = self.available.iter().map(|(c, e)| started(c, e));
        json!({
            "available": available.collect::<Vec<_>>(),
            "campaigns": campaigns.collect::<Vec<_>>(),
            "departments": departments.collect::<Vec<_>>(),
            "again": {"total": self.again.len(), "people": again.collect::<Vec<_>>()},
        })
    }
}
