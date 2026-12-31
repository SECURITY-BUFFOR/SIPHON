//! What the results of an engagement say, as findings for a report in AXIOM. Whoever runs AXIOM can
//! read all of it, so there is nothing in it about a single person: no names, no answers and nothing
//! of a password, and small departments are put together.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::counting::{self, Collected, Given, One, Someone};
use super::language::{Language, Words};
use super::markdown;
use super::numbers::{Campaign, Department, Numbers, People, Scenario, Service};
use super::scenarios;
use super::texts::{self, About, Filled, Values, percent, some};
use crate::access::Caller;
use crate::results::departments;
use crate::results::progress::Verdict;
use crate::scenarios::aside;
use crate::{ApiError, AppContext, engagements};

/// More are too many for one finding.
const CAMPAIGNS_MAX: usize = 12;
/// Passwords of fewer people are neither compared nor measured.
const ENOUGH: usize = 5;
/// Passwords with fewer characters are short.
const SHORT: usize = 12;
/// And those are very short.
const VERY_SHORT: usize = 8;
/// So many departments have a line of their own, the largest ones.
const DEPARTMENTS_MAX: usize = 20;

#[derive(Serialize)]
pub struct Offer {
    pub findings: Vec<Finding>,
    /// Why something is not among them.
    pub notes: Vec<String>,
    /// Passwords that no reviewer has decided on yet.
    pub to_decide: usize,
    /// For the fields of the report.
    pub report: Numbers,
}

#[derive(Serialize)]
pub struct Finding {
    pub key: String,
    /// Of templates in AXIOM.
    pub tag: String,
    pub title: String,
    /// The numbers in a few words.
    pub line: String,
    /// Whether it is worth being in a report.
    pub chosen: bool,
    pub data: Data,
    pub values: Values,
}

/// The fields of a finding in AXIOM.
#[derive(Serialize)]
pub struct Data {
    pub title: String,
    pub summary: String,
    pub short_recommendation: String,
    pub description: String,
    pub impact: String,
    pub recommendation: String,
    pub affected_components: Vec<String>,
    pub references: &'static [&'static str],
}

// ---- saying it ----

struct Said<'a> {
    all: &'a Collected,
    company: &'a str,
    engagement: &'a str,
    services: &'a HashMap<Uuid, String>,
    scenarios: &'a [Scenario],
    /// The names of the attachments, for nobody in particular.
    files: &'a [String],
    language: Language,
}

/// "7 (29%)". In one cell, because AXIOM breaks words in tables with many columns.
fn with_share(part: usize, whole: usize) -> String {
    format!("{part} ({})", percent(part, whole))
}

/// A department.
struct Row<'a> {
    /// How many people have it written like this.
    names: HashMap<&'a str, usize>,
    sent: usize,
    clicked: usize,
    gave: usize,
    did: usize,
    /// How many of them were in each campaign.
    sizes: Vec<usize>,
}

impl Row<'_> {
    /// As most of them have it.
    fn name(&self) -> Option<&str> {
        let names = self.names.iter().map(|(name, n)| (*n, Reverse(*name)));
        let (_, Reverse(name)) = names.max()?;
        (!name.trim().is_empty()).then_some(name)
    }
}

/// A department that is large enough, or all others together.
struct Group {
    /// As somebody typed it. `None` for those who have none.
    name: Option<String>,
    /// Words of our own in place of names.
    others: Option<String>,
    sent: usize,
    clicked: usize,
    gave: usize,
    did: usize,
}

/// The numbers of one finding.
struct Counted {
    people: usize,
    of: usize,
    line: String,
    table: String,
    departments: Option<String>,
}

impl Said<'_> {
    fn words(&self) -> &'static Words {
        self.language.words()
    }

    fn started(&self, c: &One) -> String {
        let day = c.started.map(|day| self.language.day(day));
        day.unwrap_or_default()
    }

    fn service(&self, id: Option<Uuid>) -> &str {
        let name = id.and_then(|id| self.services.get(&id));
        name.map_or(self.words().service, String::as_str)
    }

    /// A line for each campaign: its name and first day, and then these cells.
    fn by_campaign(&self, columns: &[&str], cells: impl Fn(&One) -> Vec<String>) -> String {
        let row = |c: &One| {
            let mut row = vec![markdown::name(&c.name), self.started(c)];
            row.extend(cells(c));
            row
        };
        let rows: Vec<Vec<String>> = self.all.campaigns.iter().map(row).collect();
        let columns = [&[self.words().campaign, self.words().started], columns].concat();
        markdown::table(&columns, 2, &rows)
    }

    /// How many people did something, for each campaign.
    fn did(&self, what: &str, of: impl Fn(&One) -> usize) -> String {
        self.by_campaign(&[self.words().emails_sent, what], |c| {
            vec![c.sent.to_string(), with_share(of(c), c.sent)]
        })
    }

    /// The departments that are large enough, and the others together. Empty when that says nothing.
    fn groups(&self, did: impl Fn(&Someone) -> bool) -> Vec<Group> {
        let mut found: BTreeMap<String, Row> = BTreeMap::new();
        for p in self.all.people.values().filter(|p| p.was_sent()) {
            let row = found.entry(departments::key(&p.department));
            let row = row.or_insert_with(|| Row {
                names: HashMap::new(),
                sent: 0,
                clicked: 0,
                gave: 0,
                did: 0,
                sizes: vec![0; self.all.campaigns.len()],
            });
            *row.names.entry(&p.department).or_default() += 1;
            row.sent += 1;
            row.clicked += usize::from(p.clicked);
            row.gave += usize::from(!p.gave.is_empty());
            row.did += usize::from(did(p));
            for campaign in &p.sent_in {
                row.sizes[*campaign] += 1;
            }
        }
        let without = found.remove_entry("");
        let rows: Vec<Row> = found.into_iter().chain(without).map(|(_, r)| r).collect();
        // Few people in one campaign are few, too: whoever sees the numbers with and without that
        // campaign knows what they did.
        let sizes: Vec<Vec<usize>> = rows.iter().map(|row| row.sizes.clone()).collect();
        let mut together: HashSet<usize> = departments::too_small(&sizes).into_iter().collect();
        let mut large: Vec<usize> = (0..rows.len()).filter(|n| !together.contains(n)).collect();
        large.sort_by_key(|n| Reverse(rows[*n].sent));
        together.extend(large.into_iter().skip(DEPARTMENTS_MAX));

        let apart = rows.iter().enumerate();
        let apart = apart.filter(|(n, _)| !together.contains(n));
        let mut groups: Vec<Group> = apart
            .map(|(_, row)| Group {
                name: row.name().map(String::from),
                others: None,
                sent: row.sent,
                clicked: row.clicked,
                gave: row.gave,
                did: row.did,
            })
            .collect();
        if !together.is_empty() {
            let sum = |of: fn(&Row) -> usize| together.iter().map(|n| of(&rows[*n])).sum();
            groups.push(Group {
                name: None,
                others: Some(self.language.put_together(together.len(), rows.len())),
                sent: sum(|r| r.sent),
                clicked: sum(|r| r.clicked),
                gave: sum(|r| r.gave),
                did: sum(|r| r.did),
            });
        }
        if groups.len() < 2 {
            groups.clear();
        }
        groups
    }

    fn group_name(&self, group: &Group, name: fn(&str) -> String) -> String {
        match (&group.others, &group.name) {
            (Some(others), _) => others.clone(),
            (None, Some(typed)) => name(typed),
            (None, None) => self.words().no_department.into(),
        }
    }

    /// How many people did something, for each department. `None` when that says nothing.
    fn departments(&self, what: &str, did: impl Fn(&Someone) -> bool) -> Option<String> {
        let line = |g: &Group| {
            let name = self.group_name(g, markdown::name);
            vec![name, g.sent.to_string(), with_share(g.did, g.sent)]
        };
        let lines: Vec<Vec<String>> = self.groups(did).iter().map(line).collect();
        let columns = [self.words().department, self.words().people, what];
        (!lines.is_empty()).then(|| markdown::table(&columns, 1, &lines))
    }

    fn counted(&self, what: &str, did: fn(&Someone) -> bool, of: fn(&One) -> usize) -> Counted {
        let (people, sent) = (self.all.count(did), self.all.count(Someone::was_sent));
        Counted {
            people,
            of: sent,
            line: format!("{people} of {sent} people"),
            table: self.did(what, of),
            departments: self.departments(what, did),
        }
    }

    fn passwords(&self, service: Option<Uuid>) -> (Counted, Given) {
        let gave = |p: &Someone| p.verdict(service).is_some();
        let with = |verdict| self.all.count(|p| p.verdict(service) == Some(verdict));
        let (people, sent) = (self.all.count(gave), self.all.count(Someone::was_sent));
        let (real, to_decide) = (with(Verdict::Real), with(Verdict::ToDecide));
        let unsure = with(Verdict::Unsure);
        let mut line = format!("{people} of {sent} people, {} real", some(real, "password"));
        if unsure > 0 {
            line += &format!(", {unsure} unsure");
        }
        if to_decide > 0 {
            line += &format!(", {to_decide} to decide");
        }
        let words = self.words();
        let columns = [words.emails_sent, words.gave_password, words.was_real];
        let table = self.by_campaign(&columns, |c| {
            let here = c.services.get(&service).copied().unwrap_or_default();
            vec![
                c.sent.to_string(),
                with_share(here.gave, c.sent),
                here.real.to_string(),
            ]
        });
        let counted = Counted {
            people,
            of: sent,
            line,
            table,
            departments: self.departments(words.gave_password, gave),
        };
        let given = Given {
            gave: people,
            real,
            unsure,
            to_decide,
        };
        (counted, given)
    }

    /// Something about the people whose password was real.
    fn among_real(&self, rows: &[(&str, usize)]) -> Counted {
        let (people, of) = (rows[0].1, self.all.count(Someone::was_real));
        let words = self.words();
        let all = [(words.was_real, of)];
        let rows = all.iter().chain(rows).filter(|(_, count)| *count > 0);
        let rows: Vec<Vec<String>> = rows
            .map(|(what, n)| vec![what.to_string(), n.to_string()])
            .collect();
        Counted {
            people,
            of,
            line: format!("{people} of {of} people whose password was real"),
            table: markdown::table(&[words.people, words.number], 1, &rows),
            departments: None,
        }
    }

    /// `None` when nobody opened one.
    fn attachments(&self) -> Option<Counted> {
        let did = |p: &Someone| p.attachment;
        let (people, of) = (self.all.count(did), self.all.count(|p| p.got_file));
        let what = self.words().opened_attachment;
        let table = self.by_campaign(&[self.words().emails_sent, what], |c| {
            let opened = c.attachment.map(|count| with_share(count, c.sent));
            vec![c.sent.to_string(), opened.unwrap_or_else(|| "–".into())]
        });
        // Departments are counted with everybody, also with those whose email had none.
        let with_files = |c: &One| c.attachment.is_some();
        let departments = match self.all.campaigns.iter().all(with_files) {
            true => self.departments(what, did),
            false => None,
        };
        (people > 0).then(|| Counted {
            people,
            of,
            line: format!("{people} of {of} people"),
            table,
            departments,
        })
    }

    fn reporting(&self) -> Counted {
        let people = self.all.count(|p| p.reported);
        let of = self.all.count(|p| p.heard);
        let words = self.words();
        let columns = [
            words.first_password,
            words.first_report,
            words.before_report,
            words.reported,
        ];
        let span = |seconds| self.language.span(seconds);
        let time = |seconds: Option<i64>| seconds.map_or("–".to_string(), span);
        let table = self.by_campaign(&columns, |c| {
            let password = time(c.pace.first_password);
            match c.reported {
                Some(count) => vec![
                    password,
                    time(c.pace.first_report),
                    c.too_early().to_string(),
                    count.to_string(),
                ],
                None => vec![password, words.not_recorded.into(), "–".into(), "–".into()],
            }
        });
        let who = match people {
            0 => "nobody".into(),
            n => n.to_string(),
        };
        Counted {
            people,
            of,
            line: format!("{who} of {of} people reported it"),
            table,
            departments: None,
        }
    }

    /// A time of each campaign that is a part of this finding.
    fn times(&self, of: impl Fn(&One) -> String) -> Filled {
        let late: Vec<&One> = self.all.campaigns.iter().filter(|c| c.is_late()).collect();
        match late[..] {
            [only] => Filled::words(of(only)),
            _ => {
                let time = |name: String, c: &One| format!("{name}: {}", of(c));
                let plain = late.iter().map(|c| time(markdown::plain(&c.name), c));
                let marked = late.iter().map(|c| time(markdown::name(&c.name), c));
                Filled {
                    text: Some(plain.collect::<Vec<_>>().join(", ")),
                    markdown: marked.collect::<Vec<_>>().join(", "),
                }
            }
        }
    }

    /// What every finding can say.
    fn values(&self, counted: &Counted, given: Given) -> Values {
        let all = self.all;
        let campaigns = || all.campaigns.iter();
        let named = |name: fn(&str) -> String| {
            let one = |c: &One| format!("{} ({})", name(&c.name), self.started(c));
            campaigns().map(one).collect::<Vec<_>>().join(", ")
        };
        let number = |count: usize| Filled::words(count);
        let no_departments = self.words().no_departments;
        let departments = counted.departments.clone();
        let mut values = Values::from([
            ("company", Filled::name(self.company)),
            ("engagement", Filled::name(self.engagement)),
            (
                "campaigns",
                Filled {
                    text: Some(named(markdown::plain)),
                    markdown: named(markdown::name),
                },
            ),
            ("people", number(counted.people)),
            ("of", number(counted.of)),
            ("share", Filled::words(percent(counted.people, counted.of))),
            ("sent", number(all.count(Someone::was_sent))),
            ("clicked", number(all.count(|p| p.clicked))),
            ("gave", number(given.gave)),
            ("real", number(given.real)),
            ("unsure", number(given.unsure)),
            ("to_decide", number(given.to_decide)),
            ("table", Filled::block(counted.table.clone())),
            (
                "departments",
                Filled::block(departments.unwrap_or_else(|| no_departments.into())),
            ),
        ]);
        // "0" would be wrong when nobody knows.
        if campaigns().all(|c| c.reported.is_some()) {
            values.insert("reported", number(all.count(|p| p.reported)));
        }
        values
    }

    fn finding(&self, about: About, counted: Counted, given: Given, values: Values) -> Finding {
        let (language, words) = (self.language, self.words());
        let t = texts::of(about, language);
        let line = |text| texts::fill(text, &values, false);
        let text = |text| texts::fill(text, &values, true);
        let more = match about {
            About::Service(_) => texts::verdict(given, language),
            About::Reuse | About::Short => texts::undecided(given.to_decide, language),
            _ => String::new(),
        };
        let late = self.all.campaigns.iter().filter(|c| c.is_late()).count();
        let before = match about {
            About::Reporting => texts::too_late(late, self.all.campaigns.len(), language),
            _ => String::new(),
        };
        let summary = format!("{before} {} {more}", text(t.summary));
        let mut description = text(t.description);
        if let Some(departments) = &counted.departments {
            description += &format!("\n\n{}\n\n{departments}", words.by_department);
        }
        let affected = match about {
            About::Service(Some(_)) => line("%service%"),
            _ => line(words.affected),
        };
        Finding {
            key: about.to_string(),
            tag: format!("siphon:{}", about.tag()),
            title: line(t.title),
            line: counted.line,
            chosen: !matches!(about, About::Service(_))
                || given.real + given.unsure + given.to_decide > 0,
            data: Data {
                title: line(t.title),
                summary: summary.trim().into(),
                short_recommendation: line(t.short_recommendation),
                description,
                impact: text(t.impact),
                recommendation: text(t.recommendation),
                affected_components: vec![affected],
                references: t.references,
            },
            values,
        }
    }

    fn numbers(&self, given: Given) -> Numbers {
        let all = self.all;
        let service = |id: Option<Uuid>| {
            let with = |did: fn(Verdict) -> bool| all.count(|p| p.verdict(id).is_some_and(did));
            Service {
                name: markdown::plain(self.service(id)),
                gave: with(|_| true),
                real: with(|v| v == Verdict::Real),
            }
        };
        let campaign = |c: &One| Campaign {
            name: markdown::plain(&c.name),
            started: c.started,
            ended: c.ended,
            sent: c.sent,
            clicked: c.clicked,
            scanned: c.scanned,
            attachment: c.attachment,
            answered: c.answered,
            codes: c.codes,
            gave: c.gave,
            real: c.real,
            reported: c.reported,
            first_password: c.pace.first_password.map(|s| self.language.span(s)),
            first_report: (c.reported.and(c.pace.first_report)).map(|s| self.language.span(s)),
            before_report: c.reported.map(|_| c.too_early()),
        };
        let department = |g: &Group| Department {
            name: self.group_name(g, markdown::plain),
            sent: g.sent,
            clicked: g.clicked,
            gave: g.gave,
        };
        let is_known = all.campaigns.iter().all(|c| c.reported.is_some());
        let any = |of: fn(&One) -> bool| all.campaigns.iter().any(of);
        let had_code = any(|c| c.scanned.is_some());
        let had_file = any(|c| c.attachment.is_some());
        Numbers {
            siphon_people: People {
                sent: all.count(Someone::was_sent),
                clicked: all.count(|p| p.clicked),
                scanned: had_code.then(|| all.count(|p| p.scanned)),
                attachment: had_file.then(|| all.count(|p| p.attachment)),
                answered: all.count(|p| p.answered),
                codes: all.count(|p| p.code),
                gave: given.gave,
                real: given.real,
                unsure: given.unsure,
                to_decide: given.to_decide,
                reported: is_known.then(|| all.count(|p| p.reported)),
            },
            siphon_campaigns: all.campaigns.iter().map(campaign).collect(),
            siphon_services: self.services_in_order().into_iter().map(service).collect(),
            siphon_departments: self.groups(|_| false).iter().map(department).collect(),
            siphon_scenarios: self.scenarios.to_vec(),
        }
    }

    fn all(&self) -> Offer {
        let all = self.all;
        let words = self.words();
        let waits = |p: &Someone| {
            let verdicts = p.gave.values();
            verdicts.filter(|v| **v == Verdict::ToDecide).count()
        };
        let gave = Given {
            gave: all.count(|p| !p.gave.is_empty()),
            real: all.count(Someone::was_real),
            unsure: all.count(|p| p.best() == Some(Verdict::Unsure)),
            to_decide: all.people.values().map(waits).sum(),
        };
        let mut offer = Offer {
            findings: Vec::new(),
            notes: Vec::new(),
            to_decide: gave.to_decide,
            report: self.numbers(gave),
        };
        let clicked = self.counted(words.opened, |p| p.clicked, |c| c.clicked);
        let files = self.attachments();
        let nobody_clicked = clicked.people == 0;
        if nobody_clicked {
            let rest = if files.is_none() {
                ", so there is nothing to report"
            } else {
                ""
            };
            let text = format!("Nobody opened the link in an email{rest}.");
            offer.notes.push(text);
        }
        if nobody_clicked && files.is_none() {
            return offer;
        }
        let mut say = |about, counted: Counted, given, more: Vec<(&'static str, Filled)>| {
            let mut values = self.values(&counted, given);
            values.extend(more);
            offer
                .findings
                .push(self.finding(about, counted, given, values));
        };
        if !nobody_clicked {
            say(About::Clicked, clicked, gave, vec![]);
        }
        if let Some(counted) = files {
            let names = Filled::names(self.files.iter().map(String::as_str));
            say(
                About::Attachment,
                counted,
                gave,
                vec![("attachments", names)],
            );
        }
        for service in self.services_in_order() {
            let (counted, given) = self.passwords(service);
            let name = Filled::name(self.service(service));
            say(
                About::Service(service),
                counted,
                given,
                vec![("service", name)],
            );
        }
        let codes = self.counted(words.gave_code, |p| p.code, |c| c.codes);
        if codes.people > 0 {
            say(About::Codes, codes, gave, vec![]);
        }
        // Fewer in one campaign are too few: see the departments.
        let few = |c: &One| (1..ENOUGH).contains(&c.real);
        let is_enough = gave.real >= ENOUGH && !all.campaigns.iter().any(few);
        if is_enough {
            if let Some((counted, services)) = self.reuse() {
                say(About::Reuse, counted, gave, vec![("services", services)]);
            }
            if let Some(counted) = self.short() {
                say(About::Short, counted, gave, vec![]);
            }
        }
        let data = self.counted(words.sent_answers, |p| p.answered, |c| c.answered);
        if data.people > 0 {
            let questions = Filled::names(all.questions.iter().map(String::as_str));
            say(About::Data, data, gave, vec![("questions", questions)]);
        }
        let is_late = all.campaigns.iter().any(One::is_late);
        if is_late {
            let span = |seconds| self.language.span(seconds);
            let password = |c: &One| c.pace.first_password.map_or_else(String::new, span);
            let report = |c: &One| c.pace.first_report.map_or(words.never.into(), span);
            let more = vec![
                ("first_password", self.times(password)),
                ("first_report", self.times(report)),
                ("before_report", self.times(|c| c.too_early().to_string())),
                ("reported", Filled::words(all.count(|p| p.reported))),
            ];
            say(About::Reporting, self.reporting(), gave, more);
        }

        if gave.gave > 0 && !is_enough {
            let text = "Not offered: how long passwords are and whether people use them again. For that at least 5 people must have given a real one, in each campaign in which somebody did.";
            offer.notes.push(text.into());
        }
        if gave.gave > 0 && !is_late {
            let mut campaigns = all.campaigns.iter().filter(|c| c.gave > 0);
            let known = campaigns.any(|c| c.reported.is_some());
            let why = match known {
                true => "the first report came before the first password",
                false => "no reports were entered",
            };
            let text = format!("Not offered: how emails are reported, because {why}.");
            offer.notes.push(text);
        }
        offer
    }

    /// `None` when nobody used a password again.
    fn reuse(&self) -> Option<(Counted, Filled)> {
        let services = self.all.people.values().flat_map(Someone::reused);
        let services: HashSet<Uuid> = services.collect();
        let mut names: Vec<&str> = services.iter().map(|id| self.service(Some(*id))).collect();
        names.sort_unstable();
        let people = self.all.count(|p| !p.reused().is_empty());
        let counted = self.among_real(&[(self.words().same_password, people)]);
        (people > 0).then(|| (counted, Filled::names(names.into_iter())))
    }

    /// `None` when all passwords are long enough.
    fn short(&self) -> Option<Counted> {
        let short = |length| self.all.count(|p| p.shorter_than(length));
        let counted = self.among_real(&[
            (self.words().fewer_than_12, short(SHORT)),
            (self.words().fewer_than_8, short(VERY_SHORT)),
        ]);
        (counted.people > 0).then_some(counted)
    }

    /// Those for which somebody gave a password, by name.
    fn services_in_order(&self) -> Vec<Option<Uuid>> {
        let all = self
            .all
            .people
            .values()
            .flat_map(|p| p.gave.keys().copied());
        let all: HashSet<Option<Uuid>> = all.collect();
        let mut all: Vec<Option<Uuid>> = all.into_iter().collect();
        all.sort_by_cached_key(|id| (id.is_none(), self.service(*id).to_lowercase(), *id));
        all
    }
}

// ---- asking ----

/// Every engagement with a started campaign in which the caller has a role, the newest first.
pub async fn engagements(ctx: &AppContext, caller: &Caller) -> Result<Value, ApiError> {
    let pool = &ctx.db.pool;
    let campaigns = siphon_db::campaigns::started_for(pool, caller.id()).await?;
    let mut order: Vec<Uuid> = Vec::new();
    let mut of: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for c in &campaigns {
        let mine = of.entry(c.engagement_id).or_insert_with(|| {
            order.push(c.engagement_id);
            Vec::new()
        });
        mine.push(json!({
            "id": c.id,
            "name": c.settings.name,
            "started_at": c.started_at,
            "ended_at": c.ended_at,
        }));
    }
    let known = engagements::by_id(ctx, &order).await?;
    let companies = siphon_db::companies::memberships(pool, caller.id()).await?;
    let companies: HashMap<Uuid, String> = companies
        .into_iter()
        .map(|m| (m.company_id, m.name))
        .collect();
    let engagement = |id: Uuid| {
        let e = known.get(&id)?;
        Some(json!({
            "id": id,
            "name": e.name,
            "company": {"id": e.company_id, "name": companies.get(&e.company_id)?},
            "campaigns": of.remove(&id),
        }))
    };
    Ok(order.into_iter().filter_map(engagement).collect())
}

/// The findings of these campaigns of an engagement, or of its last ones, in the language of a report.
pub async fn of(
    ctx: &AppContext,
    caller: &Caller,
    engagement: Uuid,
    chosen: Option<Vec<Uuid>>,
    language: Language,
) -> Result<Offer, ApiError> {
    let (e, access) = engagements::get(ctx, caller, engagement).await?;
    let pool = &ctx.db.pool;
    let mut campaigns = siphon_db::campaigns::list(pool, e.id).await?;
    campaigns.retain(|c| c.started_at.is_some());
    campaigns.sort_by_key(|c| c.started_at);
    if let Some(chosen) = &chosen {
        if chosen
            .iter()
            .any(|id| !campaigns.iter().any(|c| c.id == *id))
        {
            return Err(ApiError::not_found());
        }
        campaigns.retain(|c| chosen.contains(&c.id));
        if campaigns.len() > CAMPAIGNS_MAX {
            return Err(ApiError::field("campaigns", "Choose at most 12 campaigns."));
        }
    }
    let too_many = campaigns.len().saturating_sub(CAMPAIGNS_MAX);
    campaigns.drain(..too_many);
    let zone = e.scope.time_zone;
    let scenarios = scenarios::read(ctx, &access.company, &campaigns, language).await?;
    let all = counting::collect(ctx, zone, campaigns).await?;
    let services = siphon_db::services::list(pool, access.company.id).await?;
    let services: HashMap<Uuid, String> = services
        .into_iter()
        .map(|s| (s.id, s.fields.name))
        .collect();
    aside(move || {
        let mut files: Vec<String> = Vec::new();
        for name in &all.files {
            let name = scenarios::filled(name, &access.company, language);
            if !files.contains(&name) {
                files.push(name);
            }
        }
        let said = Said {
            all: &all,
            company: access.company.name(),
            engagement: &e.name,
            services: &services,
            scenarios: &scenarios,
            files: &files,
            language,
        };
        said.all()
    })
    .await
}
