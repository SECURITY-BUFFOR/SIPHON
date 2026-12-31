//! The tables of a file. They count and name things as the pages do.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use siphon_db::Cipher;
use siphon_db::export::{self as db, EmailRow, EventRow, TimesRow};
use siphon_db::progress::MomentRow;
use uuid::Uuid;

use super::excel::ROWS_MAX;
use super::given::{Columns, Given};
use super::{Cell, Kind, Table, Wishes};
use crate::access::CompanyAccess;
use crate::campaigns::{self, Campaign, State};
use crate::engagements::Engagement;
use crate::reports::Source;
use crate::results::choices::{self, Question};
use crate::results::departments::{self, Department};
use crate::results::marks::{Mark, Sent};
use crate::results::pace::{Moments, Pace, span};
use crate::results::progress::{self, Everybody, Step, Verdict};
use crate::results::{Origin, programs};
use crate::scenarios::aside;
use crate::{ApiError, AppContext};

/// So much text of answers fits in one file.
const TEXT_MAX: usize = 256 * 1024 * 1024;
/// So many cells of forms, which can have hundreds of columns.
pub(super) const CELLS_MAX: usize = 8_000_000;
pub(super) const DAMAGED: &str = "(damaged, cannot be read)";
/// Whom a row is about.
pub(super) const WHO: [&str; 4] = ["Last name", "First name", "Email", "Department"];
const SCANNED: &str = "Scanned a QR code";
const OPENED_A_FILE: &str = "Opened an attachment";
/// From where something was done.
pub(super) const FROM: [&str; 4] = ["IP address", "Country", "Program", "User agent"];

/// What still fits in a file. The campaigns in it share this.
pub(super) struct Room {
    text: usize,
    cells: usize,
    rows: HashMap<Kind, usize>,
    /// What there was no room for.
    pub left_out: Vec<(&'static str, usize)>,
}

impl Room {
    pub fn new() -> Self {
        Self {
            text: TEXT_MAX,
            cells: CELLS_MAX,
            rows: HashMap::new(),
            left_out: Vec::new(),
        }
    }

    pub fn rows(&mut self, kind: Kind) -> &mut usize {
        self.rows.entry(kind).or_insert(ROWS_MAX)
    }

    /// Whether another row with so many cells and so much text fits. If not, it is counted.
    pub fn takes(&mut self, kind: Kind, cells: usize, text: usize) -> bool {
        let is_form = kind == Kind::Forms;
        let fits = *self.rows(kind) > 0 && self.text >= text && (!is_form || self.cells >= cells);
        if fits {
            *self.rows(kind) -= 1;
            self.text -= text;
            self.cells -= if is_form { cells } else { 0 };
        } else {
            self.leave_out(kind, 1);
        }
        fits
    }

    pub fn leave_out(&mut self, kind: Kind, count: usize) {
        let name = match kind {
            Kind::People => "People left out, too many for a file",
            Kind::Forms => "Forms left out, too many for a file",
            Kind::Answers => "Answers left out, too many for a file",
            Kind::Passwords => "Passwords left out, too many for a file",
            Kind::Events => "Events left out, those of programs first",
            Kind::Automatic => "Visits by programs left out, too many for a file",
            _ => "Rows left out, too many for a file",
        };
        match self.left_out.iter_mut().find(|(known, _)| *known == name) {
            Some((_, sum)) => *sum += count,
            None if count > 0 => self.left_out.push((name, count)),
            None => {}
        }
    }
}

pub(super) fn table(kind: Kind, columns: &[&str], rows: Vec<Vec<Cell>>) -> Table {
    let columns = columns.iter().map(ToString::to_string).collect();
    Table {
        kind,
        columns,
        rows,
    }
}

fn people(count: usize) -> String {
    match count {
        1 => "1 person".into(),
        count => format!("{count} people"),
    }
}

/// Puts those together that are too small.
fn together(all: Vec<Department>) -> Vec<Department> {
    let sizes: Vec<Vec<usize>> = all.iter().map(|d| vec![d.people]).collect();
    let small = departments::too_small(&sizes);
    if small.is_empty() {
        return all;
    }
    let mut others = Department {
        name: Some(departments::put_together(small.len(), all.len())),
        ..Department::default()
    };
    let mut kept = Vec::new();
    for (n, d) in all.into_iter().enumerate() {
        if !small.contains(&n) {
            kept.push(d);
            continue;
        }
        others.people += d.people;
        others.sent += d.sent;
        others.clicked += d.clicked;
        others.password += d.password;
        others.real += d.real;
        others.reported += d.reported;
    }
    kept.push(others);
    kept
}

/// The cells of [`FROM`].
pub(super) fn from(origin: Option<&Origin>) -> [Cell; 4] {
    origin.map_or([const { Cell::Empty }; 4], |o| {
        [
            Cell::text(&o.ip),
            o.country.as_ref().map_or(Cell::Empty, Cell::text),
            Cell::text(programs::name(&o.user_agent)),
            Cell::text(&o.user_agent),
        ]
    })
}

/// What each table needs.
pub(super) struct Known {
    pub cipher: Cipher,
    c: Campaign,
    zone: Tz,
    pub all: Everybody,
    /// Where each participation is in `all`.
    places: HashMap<Uuid, usize>,
    moments: HashMap<Uuid, MomentRow>,
    times: Vec<TimesRow>,
}

impl Known {
    pub fn time(&self, at: DateTime<Utc>) -> Cell {
        Cell::Time(at.with_timezone(&self.zone))
    }

    fn time_of(&self, at: Option<DateTime<Utc>>) -> Cell {
        at.map_or(Cell::Empty, |at| self.time(at))
    }

    pub fn who(&self, participation: Uuid) -> [Cell; 4] {
        let person = self.places.get(&participation).map(|n| &self.all.went[*n]);
        person.map_or([const { Cell::Empty }; 4], |w| {
            let p = &w.person;
            [&p.last_name, &p.first_name, &p.email, &p.department].map(Cell::text)
        })
    }

    pub fn place(&self, participation: Uuid) -> usize {
        let place = self.places.get(&participation);
        place.copied().unwrap_or(usize::MAX)
    }

    pub fn origin(&self, sealed: Option<&[u8]>) -> Option<Origin> {
        let origin = self.cipher.dec_json::<Origin>(sealed?);
        let failed = |e| tracing::error!("where an event came from is damaged: {e}");
        origin.map_err(failed).ok()
    }

    fn departments(&self, names: bool) -> Table {
        let mut all = departments::departments(&self.all.went);
        if !names {
            all = together(all);
        }
        let row = |d: Department| {
            vec![
                Cell::text(d.name.unwrap_or_else(|| "No department".into())),
                Cell::count(d.people),
                Cell::count(d.clicked),
                Cell::count(d.password),
                Cell::count(d.real),
                Cell::count(d.reported),
                Cell::share(d.clicked, d.people),
                Cell::share(d.password, d.people),
                Cell::share(d.reported, d.people),
            ]
        };
        let columns = [
            "Department",
            "People",
            "Clicked",
            "Gave a password",
            "Real",
            "Reported",
            "Share that clicked",
            "Share that gave a password",
            "Share that reported",
        ];
        let rows = all.into_iter().map(row).collect();
        table(Kind::Departments, &columns, rows)
    }

    fn services(&self) -> Table {
        let row = |s: progress::Service| {
            vec![
                Cell::text(s.name.unwrap_or_else(|| "No service".into())),
                Cell::count(s.password),
                Cell::count(s.real),
                Cell::count(s.not_real),
                Cell::count(s.unsure),
                Cell::count(s.to_decide),
            ]
        };
        let all = progress::services(&self.all.went, &self.all.services);
        let columns = [
            "Password for",
            "People",
            "Real",
            "Not real",
            "Unsure",
            "To decide",
        ];
        table(Kind::Services, &columns, all.into_iter().map(row).collect())
    }

    fn pages(&self) -> Table {
        let row = |p: progress::PageCount| {
            let times = |of: fn(&TimesRow) -> i64| {
                Cell::Number(self.times.iter().filter(|t| t.stage == p.id).map(of).sum())
            };
            vec![
                Cell::text(&p.name),
                Cell::count(p.opened),
                p.sent.map_or(Cell::Empty, Cell::count),
                times(|t| t.opened),
                p.sent.map_or(Cell::Empty, |_| times(|t| t.sent)),
            ]
        };
        let all = progress::page_counts(&self.all.went, &self.all.pages);
        let columns = [
            "Page",
            "Opened",
            "Sent the form",
            "Times opened",
            "Times sent",
        ];
        table(Kind::Pages, &columns, all.into_iter().map(row).collect())
    }

    fn people(&self) -> Table {
        let pages = &self.all.pages;
        let steps = Step::all(&self.c, pages);
        let mut columns: Vec<String> = WHO.map(String::from).to_vec();
        let email = ["Position", "What became of the email", "Email sent"];
        columns.extend(email.map(String::from));
        let shown = steps.iter().filter(|s| **s != Step::Sent);
        columns.extend(shown.clone().map(|s| s.title(pages)));
        let has_code = progress::scanned(&self.all.went, pages).is_some();
        let has_files = progress::opened_a_file(&self.all.went, pages).is_some();
        columns.extend(has_code.then(|| SCANNED.into()));
        columns.extend(has_files.then(|| OPENED_A_FILE.into()));
        let more = [
            "Reported",
            "Furthest page",
            "Forms sent",
            "Last seen",
            "Reached the end",
            "Maybe passed on",
            "Not let in",
        ];
        columns.extend(more.map(String::from));
        let mut times: HashMap<Uuid, (i64, DateTime<Utc>)> = HashMap::new();
        for t in &self.times {
            let (sent, last) = times.entry(t.participation).or_insert((0, t.last));
            *sent += t.sent;
            *last = t.last.max(*last);
        }
        let row = |w: &progress::Went| {
            let moments = self.moments.get(&w.row.id);
            let when =
                |of: fn(&MomentRow) -> Option<DateTime<Utc>>| self.time_of(moments.and_then(of));
            let mut cells = self.who(w.row.id).to_vec();
            let email = progress::sent_line(&w.row.sending);
            cells.extend([
                Cell::text(&w.person.position),
                Cell::text(email.map_or("Not sent", |(_, text)| text)),
                when(|m| Sent::new(&m.times).first()),
            ]);
            cells.extend(shown.clone().map(|step| match step {
                Step::Clicked => when(|m| m.clicked),
                Step::Password => when(|m| m.password),
                Step::Real => w.verdict().map_or(Cell::Empty, |v| Cell::text(v.text())),
                step => Cell::yes(w.did(*step)),
            }));
            cells.extend(has_code.then(|| Cell::yes(w.row.scanned)));
            cells.extend(has_files.then(|| Cell::text(w.files(pages).join(", "))));
            let times = times.get(&w.row.id);
            cells.extend([
                self.time_of(w.row.reported),
                pages.furthest(&w.row.seen).map_or(Cell::Empty, Cell::text),
                times.map_or(Cell::Empty, |(sent, _)| Cell::Number(*sent)),
                self.time_of(times.map(|(_, last)| *last)),
                Cell::yes(w.finished()),
                Cell::yes(w.row.passed_on),
                Cell::yes(w.row.not_let_in),
            ]);
            cells
        };
        Table {
            kind: Kind::People,
            columns,
            rows: self.all.went.iter().map(row).collect(),
        }
    }

    /// What is not counted because no person did it, by the programs that did.
    fn automatic(&self, events: Vec<EventRow>) -> Table {
        struct Found {
            visits: usize,
            people: HashSet<Uuid>,
            first: DateTime<Utc>,
            last: DateTime<Utc>,
        }
        let mut all: HashMap<(String, &str), Found> = HashMap::new();
        for e in events {
            let origin = self.origin(e.details.as_deref());
            let program = origin.map_or_else(String::new, |o| programs::name(&o.user_agent));
            let why = match e.mark.as_deref().and_then(Mark::read) {
                Some(Mark::Automatic(reason)) => reason.text(),
                _ => "",
            };
            let found = all.entry((program, why)).or_insert_with(|| Found {
                visits: 0,
                people: HashSet::new(),
                first: e.at,
                last: e.at,
            });
            found.visits += 1;
            found.people.insert(e.participation);
            found.first = found.first.min(e.at);
            found.last = found.last.max(e.at);
        }
        let mut all: Vec<_> = all.into_iter().collect();
        all.sort_by(|(a, x), (b, y)| y.visits.cmp(&x.visits).then_with(|| a.cmp(b)));
        let row = |((program, why), found): ((String, &str), Found)| {
            vec![
                Cell::text(program),
                Cell::text(why),
                Cell::count(found.visits),
                Cell::count(found.people.len()),
                self.time(found.first),
                self.time(found.last),
            ]
        };
        let columns = [
            "Program",
            "Why it is not counted",
            "Visits",
            "Links of people",
            "First",
            "Last",
        ];
        let rows = all.into_iter().map(row).collect();
        table(Kind::Automatic, &columns, rows)
    }

    /// Everything that happened, in its order.
    fn events(&self, emails: Vec<EmailRow>, events: Vec<EventRow>) -> Table {
        let opened = |sealed: &Option<Vec<u8>>| {
            let text = sealed.as_ref().map(|s| self.cipher.dec_str(s));
            text.map(|t| {
                t.unwrap_or_else(|e| {
                    tracing::error!("a text about an email is damaged: {e}");
                    DAMAGED.into()
                })
            })
        };
        let line = |participation, at, what: &str, more: [Cell; 7]| {
            let mut cells = vec![self.time(at), Cell::text(what)];
            cells.extend(self.who(participation));
            cells.extend(more);
            (at, cells)
        };
        let about_email = |note: Option<String>| {
            let mut more = [const { Cell::Empty }; 7];
            more[1] = note.map_or(Cell::Empty, Cell::text);
            more
        };
        let mut all = Vec::with_capacity(events.len() + 2 * emails.len());
        for e in &emails {
            if let Some(((_, text), at)) = progress::sent_line(&e.sending).zip(e.settled_at) {
                let more = about_email(opened(&e.problem));
                all.push(line(e.participation, at, text, more));
            }
        }
        for e in events {
            let what = match e.kind.as_str() {
                "opened" => "Opened the email",
                "visited" => "Opened the page",
                "submitted" => "Sent the form",
                "refused" => "Opened the link, not let in from there",
                "active" => "Moved or typed",
                "asked_again" => "The page asked again",
                "finished" => "Reached the end",
                "scanned" if e.stage == self.c.id => "Scanned the QR code",
                "scanned" => "Scanned the QR code in the attachment",
                "attachment_opened" => "Opened the attachment",
                "attachment_followed" => "Used the link in the attachment",
                other => other,
            };
            let of_file = what.ends_with("attachment");
            let what = match of_file {
                true => format!("{what} “{}”", self.all.pages.file(e.stage)),
                false => what.into(),
            };
            let origin = self.origin(e.details.as_deref());
            let program = origin.as_ref().map_or("", |o| &o.user_agent);
            let mark = e.mark.as_deref().and_then(Mark::read);
            let text = mark.map(|m| {
                let times = self.moments.get(&e.participation).map(|m| &m.times[..]);
                m.text(program, Sent::new(times.unwrap_or_default()).until(e.at))
            });
            let text = text.map_or(Cell::Empty, Cell::text);
            let (not_counted, note) = match mark {
                Some(Mark::PassedOn) => (Cell::Empty, text),
                _ => (text, Cell::Empty),
            };
            let [ip, country, program, user_agent] = from(origin.as_ref());
            let page = match e.kind.as_str() {
                "opened" | "scanned" => Cell::Empty,
                _ if of_file => Cell::Empty,
                _ => Cell::text(self.all.pages.name(e.stage)),
            };
            let more = [page, note, not_counted, ip, country, program, user_agent];
            all.push(line(e.participation, e.at, &what, more));
        }
        for e in &emails {
            let place = self.places.get(&e.participation);
            let reported = place.and_then(|n| self.all.went[*n].row.reported);
            if let Some(at) = reported {
                let source = Source::open(&e.source, &self.cipher);
                let note = source.map_or_else(
                    |e| {
                        tracing::error!("who entered a report is damaged: {e}");
                        Some(DAMAGED.into())
                    },
                    |source| source.map(|s| s.text()),
                );
                all.push(line(
                    e.participation,
                    at,
                    "Reported the email",
                    about_email(note),
                ));
            }
        }
        all.sort_by_key(|(at, _)| *at);
        let mut columns = vec!["Time", "What"];
        columns.extend(WHO);
        columns.extend(["Page", "Note", "Not counted"]);
        columns.extend(FROM);
        let rows = all.into_iter().map(|(_, cells)| cells).collect();
        table(Kind::Events, &columns, rows)
    }
}

fn choices(found: Vec<Question>) -> Table {
    let rows = found.into_iter().flat_map(|q| {
        let page = q.stage["name"].as_str().unwrap_or_default().to_string();
        let more = [("Something else", q.other), ("Left empty", q.empty)];
        let more = more.into_iter().filter(|(_, people)| *people > 0);
        let choices = q.choices.into_iter().map(|c| (c.text, c.people));
        let all = choices.chain(more.map(|(text, people)| (text.into(), people)));
        let (label, answers) = (q.label, q.answers);
        let row = |(text, people): (String, usize)| {
            vec![
                Cell::text(&page),
                Cell::text(&label),
                Cell::text(text),
                Cell::count(people),
                Cell::share(people, answers),
            ]
        };
        all.map(row).collect::<Vec<_>>()
    });
    let columns = ["Page", "Question", "Answer", "People", "Share"];
    table(Kind::Choices, &columns, rows.collect())
}

/// What a file says about itself and the campaign as a whole.
struct About<'a> {
    access: &'a CompanyAccess,
    e: &'a Engagement,
    /// Who saves it.
    by: &'a str,
    wishes: &'a Wishes,
    is_closed: bool,
    /// Events that nobody can use, and those from agents without this campaign.
    unusable: (i64, i64),
    /// What there was no room for.
    left_out: Vec<(&'static str, usize)>,
}

fn summary(known: &Known, about: &About<'_>) -> Table {
    let (c, e, w, now) = (&known.c, about.e, about.wishes, Utc::now());
    let all = &known.all.went;
    let count = |of: &dyn Fn(&progress::Went) -> bool| all.iter().filter(|w| of(w)).count();
    let mut rows = Vec::new();
    let mut add = |name: &str, value: Cell, share: Cell| {
        rows.push(vec![Cell::text(name), value, share]);
    };
    let day = |day: Option<chrono::NaiveDate>| day.map_or(Cell::Empty, Cell::Day);
    let state = match campaigns::state(c, e, now) {
        State::Draft => "Not started",
        State::Waiting => "Waiting for its first day",
        State::Running => "Running",
        State::Paused => "Paused",
        State::Ended => "Ended",
    };
    let review = |left: usize| match (about.is_closed, left) {
        (true, 0) => "Closed".into(),
        (true, left) => format!("Closed. {} left to decide since then", people(left)),
        (false, 0) => "Open. Nothing left to decide".into(),
        (false, left) => format!("Open. {} left to decide", people(left)),
    };
    let left = count(&|w| w.verdict() == Some(Verdict::ToDecide));
    let names = if w.names { "Included" } else { "Left out" };
    for (name, value) in [
        ("Company", Cell::text(about.access.company.name())),
        ("Engagement", Cell::text(&e.name)),
        ("First day of the engagement", day(e.scope.starts_on)),
        ("Last day of the engagement", day(e.scope.ends_on)),
        ("Campaign", Cell::text(&c.settings.name)),
        ("State", Cell::text(state)),
        ("Started", known.time_of(c.started_at)),
        ("Ended", known.time_of(c.ended_at)),
        ("Time zone", Cell::text(e.scope.time_zone.name())),
        ("Saved", known.time(now)),
        ("Saved by", Cell::text(about.by)),
        ("Names", Cell::text(names)),
        (
            "Passwords",
            Cell::text(w.about_passwords(known.all.pages.passwords())),
        ),
        ("Review", Cell::text(review(left))),
    ] {
        add(name, value, Cell::Empty);
    }

    let sent = count(&|w| w.did(Step::Sent));
    add("People", Cell::count(all.len()), Cell::Empty);
    for step in Step::all(c, &known.all.pages) {
        let did = count(&|w| w.did(step));
        let title = step.title(&known.all.pages);
        add(&title, Cell::count(did), Cell::share(did, sent));
    }
    let pages = &known.all.pages;
    for (name, did) in [
        (SCANNED, progress::scanned(all, pages)),
        (OPENED_A_FILE, progress::opened_a_file(all, pages)),
    ] {
        if let Some(did) = did {
            add(name, Cell::count(did), Cell::share(did, sent));
        }
    }
    for file in progress::file_counts(all, pages) {
        for (what, did) in [("Opened", file.opened), ("Went on from", file.followed)] {
            let name = format!("{what} “{}”", file.name);
            add(&name, Cell::count(did), Cell::share(did, sent));
        }
    }
    for (name, did) in [
        ("Reported the email", count(&|w| w.row.reported.is_some())),
        ("Reached the end", count(&progress::Went::finished)),
        ("Maybe passed on", count(&|w| w.row.passed_on)),
        ("Not let in", count(&|w| w.row.not_let_in)),
    ] {
        add(name, Cell::count(did), Cell::share(did, sent));
    }
    let automatic = all.iter().map(|w| &w.row);
    let automatic = automatic.map(|r| r.visits + r.pictures + r.files).sum();
    let forms = known.times.iter().map(|t| t.sent).sum();
    add("Forms sent, all together", Cell::Number(forms), Cell::Empty);
    add(
        "Visits by programs, not counted",
        Cell::Number(automatic),
        Cell::Empty,
    );

    let moments = known.moments.values().cloned().map(Moments::from);
    let pace = Pace::of(&moments.collect::<Vec<_>>(), known.zone);
    let time =
        |seconds: Option<i64>| seconds.map_or(Cell::text("Nobody did"), |s| Cell::text(span(s)));
    for (name, seconds) in [
        ("Until the first click", pace.first_click),
        ("Until the first password", pace.first_password),
        ("Until the first report", pace.first_report),
        (
            "Half of those who clicked did so within",
            pace.half_of_clicks,
        ),
    ] {
        add(name, time(seconds), Cell::Empty);
    }
    if let Some(before) = pace.before_first_report {
        let (clicked, gave) = (before.clicked, before.password);
        add(
            "Clicked before the first report",
            Cell::count(clicked),
            Cell::share(clicked, sent),
        );
        add(
            "Gave a password before the first report",
            Cell::count(gave),
            Cell::share(gave, sent),
        );
    }
    let (broken, not_given) = about.unusable;
    for (name, count) in [
        ("Events that could not be used", broken),
        ("Events from agents without this campaign", not_given),
    ] {
        if count > 0 {
            add(name, Cell::Number(count), Cell::Empty);
        }
    }
    for (name, count) in &about.left_out {
        add(name, Cell::count(*count), Cell::Empty);
    }
    table(
        Kind::Summary,
        &["About", "Value", "Share of emails sent"],
        rows,
    )
}

/// Those tables of a campaign that somebody wants and that a file of several has as well.
pub(super) async fn details(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
    e: &Engagement,
    w: &Wishes,
    room: &mut Room,
) -> Result<(Arc<Known>, Vec<Table>), ApiError> {
    let pool = &ctx.db.pool;
    let all = progress::everybody(ctx, access, c).await?;
    let known = Arc::new(Known {
        cipher: ctx.cipher.clone(),
        c: c.clone(),
        zone: e.scope.time_zone,
        places: all.went.iter().map(|w| w.row.id).zip(0..).collect(),
        moments: siphon_db::progress::moments(pool, c.id)
            .await?
            .into_iter()
            .map(|m| (m.participation, m))
            .collect(),
        times: db::times(pool, c.id).await?,
        all,
    });

    let (k, wishes) = (known.clone(), *w);
    let mut tables = aside(move || {
        let mut tables = Vec::new();
        for kind in [Kind::Services, Kind::Pages, Kind::People] {
            tables.extend(wishes.wants(kind).then(|| match kind {
                Kind::Services => k.services(),
                Kind::Pages => k.pages(),
                _ => k.people(),
            }));
        }
        tables
    })
    .await?;

    if w.wants(Kind::Choices) {
        tables.push(choices(choices::read(ctx, &access.company, c).await?));
    }

    let typed = [Kind::Forms, Kind::Answers, Kind::Passwords];
    if typed.into_iter().any(|kind| w.wants(kind)) {
        let mut given = Given::default();
        let mut columns = Columns::of(&known.all.pages);
        let mut last = Uuid::nil();
        loop {
            let forms = db::forms(pool, c.id, last).await?;
            let Some(newest) = forms.last() else { break };
            last = newest.id;
            let ids: Vec<Uuid> = forms.iter().map(|f| f.id).collect();
            let passwords = db::passwords(pool, &ids).await?;
            let (k, wishes) = (known.clone(), *w);
            let mut left = std::mem::replace(room, Room::new());
            (given, columns, *room) = aside(move || {
                given.add(&k, &columns, forms, passwords, &wishes, &mut left);
                (given, columns, left)
            })
            .await?;
        }
        let made = aside(move || given.tables(columns)).await?;
        tables.extend(made.into_iter().filter(|t| w.wants(t.kind)));
    }

    if w.wants(Kind::Automatic) {
        let limit = i64::try_from(ROWS_MAX).map_err(ApiError::internal)?;
        let events = db::automatic(pool, c.id, limit).await?;
        if events.len() == ROWS_MAX {
            let more = db::count_automatic(pool, c.id).await? - limit;
            room.leave_out(Kind::Automatic, usize::try_from(more).unwrap_or(0));
        }
        let k = known.clone();
        tables.push(aside(move || k.automatic(events)).await?);
    }

    if w.wants(Kind::Events) {
        let emails = db::emails(pool, c.id).await?;
        // Each can be sent and reported.
        let free = room.rows(Kind::Events);
        *free = free.saturating_sub(2 * emails.len());
        let limit = i64::try_from(*free).map_err(ApiError::internal)?;
        let events = db::events(pool, c.id, limit).await?;
        *free -= events.len();
        if *free == 0 {
            let more = db::count_events(pool, c.id).await? - limit;
            room.leave_out(Kind::Events, usize::try_from(more).unwrap_or(0));
        }
        let k = known.clone();
        tables.push(aside(move || k.events(emails, events)).await?);
    }
    Ok((known, tables))
}

/// The tables of one campaign that somebody wants, in their order.
pub(super) async fn of(
    ctx: &AppContext,
    access: &CompanyAccess,
    c: &Campaign,
    e: &Engagement,
    by: &str,
    w: &Wishes,
) -> Result<Vec<Table>, ApiError> {
    let pool = &ctx.db.pool;
    let mut room = Room::new();
    let (known, mut tables) = details(ctx, access, c, e, w, &mut room).await?;
    if w.wants(Kind::Departments) {
        tables.push(known.departments(w.names));
    }
    if w.wants(Kind::Summary) {
        let steps = siphon_db::review::steps(pool, c.id).await?;
        let problems = siphon_db::progress::problems(pool, c.id).await?;
        let not_given = siphon_db::progress::not_given(pool, c.id).await?;
        let about = About {
            access,
            e,
            by,
            wishes: w,
            is_closed: steps.last().is_some_and(|s| s.step == "closed"),
            unusable: (problems.iter().map(|(_, count)| count).sum(), not_given),
            left_out: room.left_out,
        };
        tables.push(summary(&known, &about));
    }
    tables.sort_by_key(|t| t.kind);
    Ok(tables)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn department(name: &str, people: usize) -> Department {
        Department {
            name: Some(name.into()),
            people,
            clicked: people,
            ..Department::default()
        }
    }

    fn shown(all: &[(&str, usize)]) -> Vec<(String, usize)> {
        let all = all.iter().map(|(name, people)| department(name, *people));
        let rows = together(all.collect()).into_iter();
        rows.map(|d| {
            assert_eq!(d.clicked, d.people);
            (d.name.unwrap(), d.people)
        })
        .collect()
    }

    #[test]
    fn small_departments_share_a_line() {
        let two = [("A", 4), ("B", 9), ("C", 1)];
        let row = |name: &str, people| (name.to_string(), people);
        assert_eq!(shown(&two), [row("B", 9), row("2 others, put together", 5)]);
        assert_eq!(shown(&[("A", 6), ("B", 3)]), [row("All, put together", 9)]);
        assert_eq!(shown(&[("A", 5)]), [row("A", 5)]);
        assert!(shown(&[]).is_empty());
    }
}
