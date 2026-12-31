//! How far people went in a campaign: in numbers, and each of them. Everybody with a role in the
//! company may see this. It says who gave a password and whether it was real, and nothing else
//! about passwords.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Value, json};
use siphon_db::Cipher;
use siphon_db::progress::{self as db, GaveRow, WentRow};
use siphon_protocol::rules::Handling;
use siphon_protocol::text;
use uuid::Uuid;

use super::departments::{self, departments};
use super::marks::{self, Mark};
use super::review::to_decide;
use super::{Answer, Origin, by_our_clock, explained, programs};
use crate::access::{Caller, CompanyAccess};
use crate::campaigns::participants::Participant;
use crate::campaigns::{self, Campaign};
use crate::engagements::Engagement;
use crate::pages::StageField;
use crate::pagination::{Page, PageRequest};
use crate::people::Person;
use crate::scenarios::aside;
use crate::{ApiError, AppContext, reports};

/// So much is shown of what happened with one link.
const HAPPENED_MAX: i64 = 1000;

// ---- what is known ----

/// A page that a campaign has or had.
struct KnownPage {
    id: Uuid,
    name: String,
    has_form: bool,
    passwords: Passwords,
    asks_code: bool,
    /// Everything else that it asks for.
    questions: Vec<Question>,
    /// The names and labels of all its fields, in their order.
    fields: Vec<(String, String)>,
    /// People can still get to it.
    there: bool,
}

struct Question {
    name: String,
    label: String,
    /// It belongs to a sign-in, perhaps to one with a page of its own for the password.
    is_username: bool,
}

/// How pages ask for passwords.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Passwords {
    pub whole: bool,
    /// Only their ends and their length.
    pub masked: bool,
}

impl Passwords {
    fn any(self) -> bool {
        self.whole || self.masked
    }

    pub fn and(self, other: Self) -> Self {
        Self {
            whole: self.whole || other.whole,
            masked: self.masked || other.masked,
        }
    }
}

pub(crate) struct Pages {
    all: Vec<KnownPage>,
    /// Agents note the end at another website under the id of the campaign.
    end: Uuid,
    /// The attachments of its email with their names, also those from before.
    files: Vec<(Uuid, String)>,
    /// There is or was a QR code in the email.
    has_code: bool,
}

/// What became of an attachment that nobody knows any more.
const GONE: &str = "an attachment that is gone";

impl Pages {
    pub async fn of(ctx: &AppContext, c: &Campaign) -> Result<Self, ApiError> {
        let mut pages: Vec<KnownPage> = Vec::new();
        for row in db::pages(&ctx.db.pool, c.id).await? {
            let fields: Vec<StageField> = serde_json::from_value(row.fields).unwrap_or_default();
            let asks = |handling| fields.iter().any(|f| f.handling == handling);
            let passwords = Passwords {
                whole: asks(Handling::Password),
                masked: asks(Handling::MaskedPassword),
            };
            let asks_code = asks(Handling::OneTimeCode);
            let named = fields.iter().map(|f| (f.name.clone(), f.label.clone()));
            let questions = fields.iter().filter(|f| !f.handling.is_secret());
            let questions = questions.map(|f| Question {
                name: f.name.clone(),
                label: f.label.clone(),
                is_username: f.handling == Handling::Username,
            });
            // The first one is the newest. What a page asked for in the past still counts.
            if let Some(known) = pages.iter_mut().find(|p| p.id == row.id) {
                known.has_form |= !fields.is_empty();
                known.passwords = known.passwords.and(passwords);
                known.asks_code |= asks_code;
                for field in named {
                    if !known.fields.iter().any(|(name, _)| *name == field.0) {
                        known.fields.push(field);
                    }
                }
                for question in questions {
                    if !known.questions.iter().any(|q| q.name == question.name) {
                        known.questions.push(question);
                    }
                }
                continue;
            }
            pages.push(KnownPage {
                id: row.id,
                name: row.name,
                has_form: !fields.is_empty(),
                passwords,
                asks_code,
                questions: questions.collect(),
                fields: named.collect(),
                there: !row.before,
            });
        }
        let mut files: Vec<(Uuid, String)> = Vec::new();
        let mut has_code = false;
        for email in db::emails(&ctx.db.pool, c.id).await? {
            let mut names = text::placeholders(&email.html).into_iter();
            has_code |= names.any(|(_, name)| name == text::QR_CODE);
            for a in email.attachments {
                has_code |= a.qrcode;
                if !files.iter().any(|(id, _)| *id == a.id) {
                    files.push((a.id, a.name));
                }
            }
        }
        Ok(Self {
            all: pages,
            end: c.id,
            files,
            has_code,
        })
    }

    /// The name of an attachment.
    pub fn file(&self, id: Uuid) -> &str {
        let file = self.files.iter().find(|(known, _)| *known == id);
        file.map_or(GONE, |(_, name)| name)
    }

    /// All attachments, by the names that somebody typed for them.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(_, name)| &**name)
    }

    pub fn name(&self, id: Uuid) -> &str {
        if id == self.end {
            return "the website at the end";
        }
        let page = self.all.iter().find(|p| p.id == id);
        page.map_or("a page that is gone", |p| &p.name)
    }

    /// All in their order, each with the names and labels of its fields.
    pub fn fields(&self) -> impl Iterator<Item = (Uuid, &[(String, String)])> {
        self.all.iter().map(|p| (p.id, &p.fields[..]))
    }

    /// The last one of these in the order of the campaign.
    pub fn furthest(&self, seen: &[Uuid]) -> Option<&str> {
        let page = self.all.iter().rev().filter(|p| p.there);
        let gone = self.all.iter().filter(|p| !p.there);
        let mut all = page.chain(gone).filter(|p| seen.contains(&p.id));
        all.next().map(|p| &*p.name)
    }

    /// How they ask for passwords, all together.
    pub fn passwords(&self) -> Passwords {
        let all = self.all.iter().map(|p| p.passwords);
        all.fold(Passwords::default(), Passwords::and)
    }

    /// Those that ask for a one-time code.
    pub fn with_codes(&self) -> Vec<Uuid> {
        let pages = self.all.iter().filter(|p| p.asks_code);
        pages.map(|p| p.id).collect()
    }

    /// Those with questions that are not about a sign-in, and these questions.
    pub fn questionnaires(&self) -> impl Iterator<Item = (Uuid, Vec<&str>)> {
        let pages = self.all.iter().filter(|p| !p.passwords.any());
        let pages = pages.map(|p| {
            let questions = p.questions.iter().filter(|q| !q.is_username);
            (p.id, questions.map(|q| q.label.as_str()).collect())
        });
        pages.filter(|(_, questions): &(_, Vec<&str>)| !questions.is_empty())
    }

    /// The page or the attachment with which something of this kind happened.
    pub fn of_event(&self, kind: &str, id: Uuid) -> &str {
        match kind {
            // The code in the email itself has the id of the campaign.
            "scanned" if id == self.end => "",
            "scanned" | "attachment_opened" | "attachment_followed" => self.file(id),
            _ => self.name(id),
        }
    }

    fn json(&self, kind: &str, id: Uuid) -> Value {
        json!({"id": id, "name": self.of_event(kind, id)})
    }
}

/// How far somebody can get. Each one includes those after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Sent,
    Opened,
    Clicked,
    Answered(Uuid),
    Password,
    Real,
}

impl Step {
    /// Those of a campaign, in their order.
    pub fn all(c: &Campaign, pages: &Pages) -> Vec<Self> {
        let mut all = vec![Self::Sent];
        // Without the picture nobody knows.
        all.extend(c.settings.picture.then_some(Self::Opened));
        all.push(Self::Clicked);
        let asks = pages
            .all
            .iter()
            .filter(|p| p.has_form && !p.passwords.any());
        all.extend(asks.map(|p| Self::Answered(p.id)));
        all.extend([Self::Password, Self::Real]);
        all
    }

    /// For the address of a page.
    fn key(self) -> String {
        match self {
            Self::Sent => "sent".into(),
            Self::Opened => "opened".into(),
            Self::Clicked => "clicked".into(),
            Self::Answered(page) => page.to_string(),
            Self::Password => "password".into(),
            Self::Real => "real".into(),
        }
    }

    pub fn title(self, pages: &Pages) -> String {
        match self {
            Self::Sent => "Sent".into(),
            Self::Opened => "Opened".into(),
            Self::Clicked => "Clicked".into(),
            Self::Answered(page) => format!("Answered “{}”", pages.name(page)),
            Self::Password => "Gave a password".into(),
            Self::Real => "Password was real".into(),
        }
    }
}

/// What became of the passwords of one person. Of several the first one here counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Verdict {
    Real,
    ToDecide,
    Unsure,
    NotReal,
}

impl Verdict {
    pub fn text(self) -> &'static str {
        match self {
            Self::Real => "Real",
            Self::ToDecide => "To decide",
            Self::Unsure => "Unsure",
            Self::NotReal => "Not real",
        }
    }

    pub fn of(g: &GaveRow) -> Self {
        let decided = g.verdict.as_deref().zip(g.decided_at);
        if to_decide(decided, g.last) {
            return Self::ToDecide;
        }
        match g.verdict.as_deref() {
            Some("real") => Self::Real,
            Some("unsure") => Self::Unsure,
            _ => Self::NotReal,
        }
    }
}

/// One person and everything that they did.
pub(crate) struct Went {
    pub row: WentRow,
    pub person: Person,
    pub gave: Vec<GaveRow>,
}

impl Went {
    pub fn did(&self, step: Step) -> bool {
        let w = &self.row;
        match step {
            // An email whose link was opened arrived, whatever the mail server said.
            Step::Sent => w.sending == "sent" || self.did(Step::Opened) || w.not_let_in,
            Step::Opened => w.opened || w.clicked || w.scanned || self.opened_a_file(),
            Step::Clicked => w.clicked,
            Step::Answered(page) => w.sent.contains(&page),
            Step::Password => !self.gave.is_empty(),
            Step::Real => self.verdict() == Some(Verdict::Real),
        }
    }

    /// An attachment. Not all programs load the picture in it, so its link counts as well.
    pub fn opened_a_file(&self) -> bool {
        !self.row.files_opened.is_empty()
    }

    /// The names of the attachments that they opened.
    pub fn files<'a>(&self, pages: &'a Pages) -> Vec<&'a str> {
        let mut names: Vec<&str> = Vec::new();
        for id in &self.row.files_opened {
            let name = pages.file(*id);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// One real password is enough.
    pub fn verdict(&self) -> Option<Verdict> {
        self.gave.iter().map(Verdict::of).min()
    }

    /// The mail server did not say whether it takes the email, and nothing shows that it did.
    fn is_unclear(&self) -> bool {
        self.row.sending == "unclear" && !self.did(Step::Sent)
    }

    pub fn finished(&self) -> bool {
        self.row.finished && self.row.clicked
    }

    /// Without spaces that nobody sees.
    pub fn department(&self) -> String {
        let words: Vec<&str> = self.person.department.split_whitespace().collect();
        words.join(" ")
    }

    fn json(&self, steps: &[Step], pages: &Pages) -> Value {
        let (p, w) = (&self.person, &self.row);
        // Whether it was real is said beside it.
        let done = |s: &&Step| **s != Step::Real && self.did(**s);
        let reached = steps.iter().rev().find(done);
        json!({
            "id": w.id,
            "email": p.email,
            "first_name": p.first_name,
            "last_name": p.last_name,
            "department": p.department,
            "position": p.position,
            "reached": match reached {
                Some(step) => step.title(pages),
                None if self.is_unclear() => "Maybe not sent".into(),
                None => "Not sent".into(),
            },
            "verdict": self.verdict(),
            "reported": w.reported,
            "last": w.last,
        })
    }
}

struct Rows {
    went: Vec<WentRow>,
    gave: Vec<GaveRow>,
}

impl Rows {
    async fn read(ctx: &AppContext, c: &Campaign, only: Option<Uuid>) -> Result<Self, ApiError> {
        let pool = &ctx.db.pool;
        let (went, gave) =
            tokio::try_join!(db::went(pool, c.id, only), db::gave(pool, c.id, only))?;
        Ok(Self { went, gave })
    }

    /// Somebody whose data is damaged still counts.
    fn open(self, cipher: &Cipher) -> Vec<Went> {
        let mut gave: HashMap<Uuid, Vec<GaveRow>> = HashMap::new();
        for g in self.gave {
            gave.entry(g.participation).or_default().push(g);
        }
        let one = |row: WentRow| {
            let known = cipher.dec_json::<Participant>(&row.data);
            let person = known.map(|p| p.person).unwrap_or_else(|e| {
                tracing::error!("participation {} is damaged: {e}", row.id);
                Person::default()
            });
            Went {
                gave: gave.remove(&row.id).unwrap_or_default(),
                person,
                row,
            }
        };
        self.went.into_iter().map(one).collect()
    }
}

// ---- numbers ----

#[derive(Default, Serialize)]
pub(crate) struct Service {
    pub id: Option<Uuid>,
    pub name: Option<String>,
    pub password: usize,
    pub real: usize,
    pub not_real: usize,
    pub unsure: usize,
    pub to_decide: usize,
}

pub(crate) fn services(all: &[Went], names: &HashMap<Uuid, String>) -> Vec<Service> {
    let mut found: HashMap<Option<Uuid>, Service> = HashMap::new();
    for g in all.iter().flat_map(|w| &w.gave) {
        let s = found.entry(g.service).or_default();
        s.password += 1;
        *match Verdict::of(g) {
            Verdict::Real => &mut s.real,
            Verdict::NotReal => &mut s.not_real,
            Verdict::Unsure => &mut s.unsure,
            Verdict::ToDecide => &mut s.to_decide,
        } += 1;
    }
    let named = found.into_iter().map(|(id, s)| Service {
        id,
        name: id.and_then(|id| names.get(&id).cloned()),
        ..s
    });
    let mut services: Vec<Service> = named.collect();
    services.sort_by_cached_key(|s| (s.id.is_none(), s.name.clone(), s.id));
    services
}

#[derive(Serialize)]
pub(crate) struct PageCount {
    pub id: Uuid,
    pub name: String,
    pub opened: usize,
    /// `None` when it has no form.
    pub sent: Option<usize>,
}

/// Those that are there, and those that are gone but were opened.
pub(crate) fn page_counts(all: &[Went], pages: &Pages) -> Vec<PageCount> {
    let count = |of: &dyn Fn(&Went) -> bool| all.iter().filter(|w| of(w)).count();
    let shown = pages.all.iter().filter_map(|p| {
        let opened = count(&|w| w.row.seen.contains(&p.id));
        let sent = count(&|w| w.row.sent.contains(&p.id));
        let page = PageCount {
            id: p.id,
            name: p.name.clone(),
            opened,
            sent: p.has_form.then_some(sent),
        };
        (p.there || opened > 0).then_some(page)
    });
    shown.collect()
}

#[derive(Serialize)]
pub(crate) struct FileCount {
    /// `None` for all together that nobody knows any more.
    pub id: Option<Uuid>,
    pub name: String,
    pub opened: usize,
    /// Those who used the link or the QR code in it.
    pub followed: usize,
}

/// The attachments. Whoever has a link can make up as many ids as they like, so what is not known
/// is counted together.
pub(crate) fn file_counts(all: &[Went], pages: &Pages) -> Vec<FileCount> {
    let count = |id: Option<Uuid>, name: &str| {
        let is_it = |f: &Uuid| match id {
            Some(id) => *f == id,
            None => !pages.files.iter().any(|(known, _)| known == f),
        };
        let people = |of: fn(&WentRow) -> &Vec<Uuid>| {
            all.iter().filter(|w| of(&w.row).iter().any(is_it)).count()
        };
        FileCount {
            id,
            name: name.into(),
            opened: people(|w| &w.files_opened),
            followed: people(|w| &w.files_followed),
        }
    };
    let known = pages.files.iter().map(|(id, name)| count(Some(*id), name));
    let gone = Some(count(None, GONE)).filter(|c| c.opened > 0);
    known.chain(gone).collect()
}

/// How many scanned a QR code. `None` for an email that never had one.
pub(crate) fn scanned(all: &[Went], pages: &Pages) -> Option<usize> {
    let count = all.iter().filter(|w| w.row.scanned).count();
    (pages.has_code || count > 0).then_some(count)
}

/// How many opened an attachment. `None` for an email that never had one.
pub(crate) fn opened_a_file(all: &[Went], pages: &Pages) -> Option<usize> {
    let count = all.iter().filter(|w| w.opened_a_file()).count();
    (!pages.files.is_empty() || count > 0).then_some(count)
}

fn numbers(all: &[Went], c: &Campaign, pages: &Pages, names: &HashMap<Uuid, String>) -> Value {
    let count = |of: &dyn Fn(&Went) -> bool| all.iter().filter(|w| of(w)).count();
    let steps = Step::all(c, pages)
        .into_iter()
        .map(|s| json!({"key": s.key(), "title": s.title(pages), "people": count(&|w| w.did(s))}));
    json!({
        "people": all.len(),
        "steps": steps.collect::<Vec<_>>(),
        "to_decide": count(&|w| w.verdict() == Some(Verdict::ToDecide)),
        "finished": count(&Went::finished),
        "reported": count(&|w| w.row.reported.is_some()),
        "passed_on": count(&|w| w.row.passed_on),
        "not_let_in": count(&|w| w.row.not_let_in),
        "scanned": scanned(all, pages),
        "opened_a_file": count(&Went::opened_a_file),
        "attachments": file_counts(all, pages),
        "automatic": {
            "visits": all.iter().map(|w| w.row.visits).sum::<i64>(),
            "pictures": all.iter().map(|w| w.row.pictures).sum::<i64>(),
            "files": all.iter().map(|w| w.row.files).sum::<i64>(),
        },
        "pages": page_counts(all, pages),
        "departments": departments(all),
        "services": services(all, names),
    })
}

/// Everybody of a campaign, by last name, with the names of its pages and of the services.
pub(crate) struct Everybody {
    pub went: Vec<Went>,
    pub pages: Pages,
    pub services: HashMap<Uuid, String>,
}

/// Everybody of a campaign, in no order.
pub(crate) async fn went(ctx: &AppContext, c: &Campaign) -> Result<Vec<Went>, ApiError> {
    let rows = Rows::read(ctx, c, None).await?;
    let cipher = ctx.cipher.clone();
    aside(move || rows.open(&cipher)).await
}

pub(crate) async fn everybody(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
) -> Result<Everybody, ApiError> {
    let mut all = went(ctx, c).await?;
    let pages = Pages::of(ctx, c).await?;
    let names = siphon_db::services::list(&ctx.db.pool, access.company.id).await?;
    let went = aside(move || {
        all.sort_by_cached_key(|w| w.person.order());
        all
    });
    Ok(Everybody {
        went: went.await?,
        pages,
        services: names.into_iter().map(|s| (s.id, s.fields.name)).collect(),
    })
}

/// How many people got how far, by page, department and service.
pub async fn results(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
) -> Result<Value, ApiError> {
    let pool = &ctx.db.pool;
    let rows = Rows::read(ctx, c, None).await?;
    let pages = Pages::of(ctx, c).await?;
    let names = siphon_db::services::list(pool, access.company.id).await?;
    let names: HashMap<Uuid, String> = names.into_iter().map(|s| (s.id, s.fields.name)).collect();
    let problems = db::problems(pool, c.id).await?;
    let not_given = db::not_given(pool, c.id).await?;
    let (cipher, c) = (ctx.cipher.clone(), c.clone());
    let mut v = aside(move || numbers(&rows.open(&cipher), &c, &pages, &names)).await?;
    let problem = |(problem, count): &(String, i64)| json!({"problem": problem, "count": count, "text": explained(problem)});
    v["problems"] = problems.iter().map(problem).collect();
    v["not_given"] = json!(not_given);
    Ok(v)
}

// ---- people ----

/// Whom a list shows.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Every word must be somewhere in what is known of a person.
    pub search: String,
    /// One of the steps, or something else that people did.
    pub step: String,
    /// The empty one stands for people without a department.
    pub department: Option<String>,
}

type Test = Box<dyn Fn(&Went) -> bool + Send>;

fn test_for(step: &str, steps: &[Step]) -> Option<Test> {
    if let Some(step) = steps.iter().copied().find(|s| s.key() == step) {
        return Some(Box::new(move |w| w.did(step)));
    }
    Some(match step {
        "" => Box::new(|_| true),
        "not_sent" => Box::new(|w| !w.did(Step::Sent) && !w.is_unclear()),
        "unclear" => Box::new(Went::is_unclear),
        "not_clicked" => Box::new(|w| w.did(Step::Sent) && !w.did(Step::Clicked)),
        "to_decide" => Box::new(|w| w.verdict() == Some(Verdict::ToDecide)),
        "finished" => Box::new(Went::finished),
        "reported" => Box::new(|w| w.row.reported.is_some()),
        "passed_on" => Box::new(|w| w.row.passed_on),
        "not_let_in" => Box::new(|w| w.row.not_let_in),
        "scanned" => Box::new(|w| w.row.scanned),
        "opened_a_file" => Box::new(Went::opened_a_file),
        _ => return None,
    })
}

/// By last name.
pub async fn people(
    ctx: &AppContext,
    c: &Campaign,
    filter: Filter,
    page: PageRequest,
) -> Result<Page<Value>, ApiError> {
    let pages = Pages::of(ctx, c).await?;
    let steps = Step::all(c, &pages);
    let test = test_for(&filter.step, &steps);
    let test = test.ok_or_else(|| ApiError::field("step", "There is no such step."))?;
    let rows = Rows::read(ctx, c, None).await?;
    let cipher = ctx.cipher.clone();
    aside(move || {
        let mut all = rows.open(&cipher);
        let words = filter.search.to_lowercase();
        let words: Vec<&str> = words.split_whitespace().collect();
        let department = filter.department.map(|d| departments::key(&d));
        all.retain(|w| {
            department
                .as_ref()
                .is_none_or(|d| departments::key(&w.person.department) == *d)
                && test(w)
                && w.person.matches(&words)
        });
        all.sort_by_cached_key(|w| w.person.order());
        page.slice(all).map(|w| w.json(&steps, &pages))
    })
    .await
}

// ---- one person ----

pub(crate) fn sent_line(sending: &str) -> Option<(&'static str, &'static str)> {
    Some(match sending {
        "sent" => ("sent", "Email sent"),
        "refused" => ("refused", "Email refused"),
        "unclear" => (
            "unclear",
            "Email sent, but the mail server did not say whether it takes it",
        ),
        _ => return None,
    })
}

/// `page` is what [`Pages::of_event`] says, and `of_email` whether it was no file.
fn line(kind: &str, page: &str, of_email: bool) -> String {
    match kind {
        "opened" => "Email opened".into(),
        "visited" => format!("“{page}” opened"),
        "submitted" => format!("“{page}” sent"),
        "refused" => "Link opened, not let in from there".into(),
        "active" => format!("Moved or typed on “{page}”"),
        "asked_again" => format!("“{page}” asked again"),
        "finished" => "Reached the end".into(),
        "scanned" if of_email => "QR code scanned".into(),
        "scanned" => format!("QR code in the attachment “{page}” scanned"),
        "attachment_opened" => format!("Attachment “{page}” opened"),
        "attachment_followed" => format!("Link in the attachment “{page}” used"),
        other => other.into(),
    }
}

/// What somebody typed into a form, without passwords.
fn typed(f: &db::FormRow, cipher: &Cipher, pages: &Pages) -> Result<Value, ApiError> {
    let answers: Vec<Answer> = cipher.dec_json(&f.answers)?;
    let shown = answers.into_iter().map(|a| {
        let secret = a.handling.is_password();
        // Without a value something is known to have been there.
        let given = a.value.as_ref().is_none_or(|v| !v.trim().is_empty());
        json!({
            "label": if a.label.is_empty() { a.name } else { a.label },
            "handling": a.handling,
            "value": a.value.filter(|_| !secret),
            "given": given,
        })
    });
    Ok(json!({
        "at": f.at,
        "stage": pages.json("submitted", f.stage),
        "answers": shown.collect::<Vec<_>>(),
    }))
}

/// Everything about one person in a campaign.
pub(crate) async fn whole(
    ctx: &AppContext,
    c: &Campaign,
    e: &Engagement,
    access: &CompanyAccess,
    id: Uuid,
) -> Result<Value, ApiError> {
    let (pool, cipher) = (&ctx.db.pool, &ctx.cipher);
    let pages = Pages::of(ctx, c).await?;
    let went = Rows::read(ctx, c, Some(id)).await?.open(cipher).pop();
    let went = went.ok_or_else(ApiError::not_found)?;
    let email = db::email(pool, id).await?.ok_or_else(ApiError::not_found)?;

    let mut timeline = Vec::new();
    if let Some(((kind, text), at)) = sent_line(&went.row.sending).zip(email.settled_at) {
        let why = email
            .problem
            .as_ref()
            .map(|p| cipher.dec_str(p))
            .transpose()?;
        timeline.push((
            at,
            json!({"kind": kind, "text": text, "detail": why, "automatic": false}),
        ));
    }
    let sent = marks::Sent::new(&email.times);
    let happened = db::happened(pool, c.id, id, HAPPENED_MAX).await?;
    let more = happened.len() as i64 == HAPPENED_MAX;
    for h in &happened {
        let origin = h.details.as_ref().map(|d| cipher.dec_json::<Origin>(d));
        let origin = origin.transpose()?;
        let program = origin.as_ref().map_or("", |o| &o.user_agent);
        let mark = h.mark.as_deref().and_then(Mark::read);
        timeline.push((
            h.at,
            json!({
                "kind": h.kind,
                "text": match h.kind == "visited" && h.stage == c.id {
                    true => "Link opened again after the end".into(),
                    false => line(&h.kind, pages.of_event(&h.kind, h.stage), h.stage == c.id),
                },
                "stage": pages.json(&h.kind, h.stage),
                "ip": origin.as_ref().map(|o| &o.ip),
                "country": origin.as_ref().and_then(|o| o.country.as_ref()),
                "program": origin.as_ref().map(|o| programs::name(&o.user_agent)),
                "mark": mark.map(|m| {
                    m.text(program, sent.until(by_our_clock(h.at, h.clock_offset_ms)))
                }),
                "automatic": matches!(mark, Some(Mark::Automatic(_))),
            }),
        ));
    }
    let source = reports::Source::open(&email.source, cipher)?;
    let reported = went.row.reported.zip(source);
    if let Some((at, source)) = &reported {
        timeline.push((
            *at,
            json!({
                "kind": "reported",
                "text": "Reported the email",
                "detail": source.text(),
                "automatic": false,
            }),
        ));
    }
    timeline.sort_by_key(|(at, _)| *at);
    let timeline = timeline.into_iter().map(|(at, mut line)| {
        line["at"] = json!(at);
        line
    });

    let forms = db::forms(pool, id).await?;
    let given: Result<Vec<Value>, ApiError> =
        forms.iter().map(|f| typed(f, cipher, &pages)).collect();
    let services = siphon_db::services::list(pool, access.company.id).await?;
    let passwords = went.gave.iter().map(|g| {
        let service = g.service.map(|id| {
            let name = services.iter().find(|s| s.id == id).map(|s| &s.fields.name);
            json!({"id": id, "name": name})
        });
        json!({"service": service, "attempts": g.attempts, "verdict": Verdict::of(g)})
    });
    Ok(json!({
        "id": id,
        "campaign": {"id": c.id, "name": c.settings.name},
        "engagement": {"id": e.id, "name": e.name},
        "company": {
            "id": access.company.id,
            "name": access.company.name(),
            "roles": access.role_names(),
        },
        "person": went.json(&Step::all(c, &pages), &pages),
        "timeline": timeline.collect::<Vec<_>>(),
        "timeline_is_cut": more,
        "given": given?,
        "passwords": passwords.collect::<Vec<_>>(),
        "reported": reported.map(|(at, source)| source.json(at)),
    }))
}

/// The campaign of a participation, when the caller has anything to do with its company.
pub(crate) async fn reach(
    ctx: &AppContext,
    caller: &Caller,
    id: Uuid,
) -> Result<(Campaign, Engagement, CompanyAccess), ApiError> {
    let campaign = siphon_db::sending::campaign_of(&ctx.db.pool, id).await?;
    campaigns::get(ctx, caller, campaign.ok_or_else(ApiError::not_found)?).await
}

pub async fn person(ctx: &AppContext, caller: &Caller, id: Uuid) -> Result<Value, ApiError> {
    let (c, e, access) = reach(ctx, caller, id).await?;
    whole(ctx, &c, &e, &access, id).await
}
