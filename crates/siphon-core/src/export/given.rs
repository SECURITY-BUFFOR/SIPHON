//! What people typed, in three tables: a row for each form with a column for each question, a row
//! for each answer, and a row for each password.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use siphon_db::export::{FormRow, PasswordRow};
use siphon_protocol::masked::Masked;
use siphon_protocol::rules::Handling;
use uuid::Uuid;

use super::tables::{DAMAGED, FROM, Known, Room, WHO, from};
use super::{Cell, Kind, Table, Wishes, masked};
use crate::results::Answer;
use crate::results::progress::{Pages, Verdict};

/// More columns make a table that nobody can read.
const COLUMNS_MAX: usize = 1000;
/// Before the questions, after whom the row is about.
const FORM: [&str; 3] = ["Time", "Page", "Service"];
/// Fields that no page has. Whoever changes a page in their browser can send them.
const OTHERS: &str = "Other fields";

/// Where the answer to each question stands in the table of forms.
pub(super) struct Columns {
    names: Vec<String>,
    /// By the page and the name of the field.
    places: HashMap<(Uuid, String), usize>,
}

impl Columns {
    pub fn of(pages: &Pages) -> Self {
        Self::new(pages.fields())
    }

    /// The same question on two pages has one column: each row says of which page it is.
    fn new<'a>(pages: impl Iterator<Item = (Uuid, &'a [(String, String)])>) -> Self {
        let mut taken: HashSet<&str> = [WHO.as_slice(), &FORM, &FROM]
            .concat()
            .into_iter()
            .collect();
        taken.extend([OTHERS, "Campaign", "Engagement"]);
        let mut all = Self {
            names: Vec::new(),
            places: HashMap::new(),
        };
        let mut known: HashMap<String, usize> = HashMap::new();
        for (page, fields) in pages {
            let mut here = HashSet::new();
            for (name, label) in fields {
                let label = match label.trim() {
                    "" => name.trim(),
                    label => label,
                };
                let label = match taken.contains(label) {
                    true => format!("{label} (typed)"),
                    false => label.into(),
                };
                // Two questions of one page can have the same words.
                let mut column = label.clone();
                let mut number = 1;
                while !here.insert(column.clone()) {
                    number += 1;
                    column = format!("{label} {number}");
                }
                let next = all.names.len();
                if next == COLUMNS_MAX && !known.contains_key(&column) {
                    continue;
                }
                let place = *known.entry(column.clone()).or_insert(next);
                if place == next {
                    all.names.push(column);
                }
                all.places.insert((page, name.clone()), place);
            }
        }
        all
    }
}

/// By the place of a person, and then by the time and the number of what they sent.
type Order = (usize, DateTime<Utc>, i64);
type Rows = Vec<(Order, Vec<Cell>)>;

#[derive(Default)]
pub(super) struct Given {
    forms: Rows,
    answers: Rows,
    passwords: Rows,
}

/// A password that somebody typed.
struct Typed {
    /// The number of its answer in the form.
    position: i32,
    /// `None` when it is damaged.
    password: Option<Password>,
}

struct Password {
    masked: Masked,
    /// `None` when the page leaves passwords out.
    whole: Option<String>,
}

impl Password {
    fn of(kept: String, a: Option<&Answer>) -> Self {
        match a.map(|a| a.handling) {
            Some(Handling::MaskedPassword) => Self {
                masked: Masked::known(&kept),
                whole: None,
            },
            _ => Self {
                masked: Masked::of(&kept),
                whole: Some(kept),
            },
        }
    }
}

impl Typed {
    /// The whole password, if somebody wants that and it was collected.
    fn whole(&self, whole: bool) -> Option<&str> {
        let password = self.password.as_ref().filter(|_| whole)?;
        password.whole.as_deref()
    }

    fn text(&self, whole: bool) -> String {
        match (&self.password, self.whole(whole)) {
            (None, _) => DAMAGED.into(),
            (_, Some(password)) => password.into(),
            (Some(password), None) => masked(password.masked),
        }
    }

    /// Beside other answers, where no column says how long it is.
    fn answer(&self, whole: bool) -> String {
        let text = self.text(whole);
        match self.length().filter(|_| self.whole(whole).is_none()) {
            Some(1) => format!("{text} (1 character)"),
            Some(length) => format!("{text} ({length} characters)"),
            None => text,
        }
    }

    fn length(&self) -> Option<usize> {
        self.password.as_ref().map(|p| p.masked.length)
    }
}

/// What somebody wrote in one field.
fn answered(a: &Answer) -> Cell {
    let is_empty = a.value.as_ref().is_some_and(|v| v.trim().is_empty());
    match (&a.value, a.handling) {
        _ if is_empty => Cell::Empty,
        (_, handling) if handling.is_password() => Cell::text("(a password)"),
        (None, _) => Cell::text("(filled in, not kept)"),
        (Some(value), _) => Cell::text(value),
    }
}

/// Somebody can choose several answers to one question.
fn put(cell: &mut Cell, more: Cell) {
    match (&mut *cell, more) {
        (_, Cell::Empty) => {}
        (Cell::Text(text), Cell::Text(more)) => {
            text.push_str("; ");
            text.push_str(&more);
        }
        (cell, more) => *cell = more,
    }
}

fn size(cells: &[Cell]) -> usize {
    let text = |cell: &Cell| match cell {
        Cell::Text(text) => text.len(),
        _ => 0,
    };
    cells.iter().map(text).sum()
}

impl Given {
    pub fn add(
        &mut self,
        known: &Known,
        columns: &Columns,
        forms: Vec<FormRow>,
        passwords: Vec<PasswordRow>,
        w: &Wishes,
        room: &mut Room,
    ) {
        let mut typed: HashMap<Uuid, Vec<(i32, Option<String>)>> = HashMap::new();
        for p in passwords {
            let password = known.cipher.dec_str(&p.password).map_err(|e| {
                tracing::error!("a password of the form {} is damaged: {e}", p.form);
            });
            let typed = typed.entry(p.form).or_default();
            typed.push((p.position, password.ok()));
        }
        for f in forms {
            let answers = known.cipher.dec_json::<Vec<Answer>>(&f.answers);
            let answers = answers.unwrap_or_else(|e| {
                tracing::error!("the form {} is damaged: {e}", f.id);
                Vec::new()
            });
            let typed = typed.remove(&f.id).unwrap_or_default().into_iter();
            let typed = typed.map(|(position, kept)| {
                let number = usize::try_from(position).ok();
                let answer = number.and_then(|n| answers.get(n));
                let password = kept.map(|kept| Password::of(kept, answer));
                Typed { position, password }
            });
            let typed: Vec<Typed> = typed.collect();
            let shown = |(n, a): (i32, &Answer)| {
                let password = typed.iter().find(|p| p.position == n);
                password.map_or_else(|| answered(a), |p| Cell::text(p.answer(w.whole)))
            };
            let shown: Vec<Cell> = (0..).zip(&answers).map(shown).collect();
            if w.wants(Kind::Forms) {
                self.form(known, columns, &f, &answers, &shown, room);
            }
            if w.wants(Kind::Answers) {
                self.answers(known, &f, &answers, shown, room);
            }
            if w.wants(Kind::Passwords) {
                self.passwords(known, &f, &answers, &typed, w.whole, room);
            }
        }
    }

    fn form(
        &mut self,
        known: &Known,
        columns: &Columns,
        f: &FormRow,
        answers: &[Answer],
        shown: &[Cell],
        room: &mut Room,
    ) {
        let mut asked = vec![Cell::Empty; columns.names.len()];
        let mut others = Cell::Empty;
        for (a, cell) in answers.iter().zip(shown) {
            // It is part of what makes this row, which has to be found by its name.
            match (columns.places.get(&(f.stage, a.name.clone())), cell) {
                (Some(place), cell) => put(&mut asked[*place], cell.clone()),
                (None, Cell::Text(text)) => {
                    put(&mut others, Cell::text(format!("{}: {text}", a.name)));
                }
                _ => {}
            }
        }
        let mut cells = known.who(f.participation).to_vec();
        let service = f.service.and_then(|id| known.all.services.get(&id));
        cells.extend([
            known.time(f.at),
            Cell::text(known.all.pages.name(f.stage)),
            service.map_or(Cell::Empty, Cell::text),
        ]);
        cells.extend(asked);
        cells.push(others);
        cells.extend(from(known.origin(f.details.as_deref()).as_ref()));
        if room.takes(Kind::Forms, cells.len(), size(&cells)) {
            self.forms.push((order(known, f), cells));
        }
    }

    fn answers(
        &mut self,
        known: &Known,
        f: &FormRow,
        answers: &[Answer],
        shown: Vec<Cell>,
        room: &mut Room,
    ) {
        let who = known.who(f.participation);
        for (a, answer) in answers.iter().zip(shown) {
            let question = match a.label.is_empty() {
                true => &a.name,
                false => &a.label,
            };
            let mut cells = who.to_vec();
            cells.extend([
                known.time(f.at),
                Cell::text(known.all.pages.name(f.stage)),
                Cell::text(question),
                answer,
            ]);
            if room.takes(Kind::Answers, cells.len(), size(&cells[7..])) {
                self.answers.push((order(known, f), cells));
            }
        }
    }

    fn passwords(
        &mut self,
        known: &Known,
        f: &FormRow,
        answers: &[Answer],
        typed: &[Typed],
        whole: bool,
        room: &mut Room,
    ) {
        let mut names = answers.iter();
        let name = names.find(|a| a.handling == Handling::Username && a.value.is_some());
        let name = name.and_then(|a| a.value.as_deref()).unwrap_or_default();
        let service = match f.service {
            Some(id) => known.all.services.get(&id).map_or("", String::as_str),
            None => "No service",
        };
        let order = order(known, f);
        let person = known.all.went.get(order.0);
        let verdict = person.and_then(|p| p.gave.iter().find(|g| g.service == f.service));
        // Whoever sent it a moment ago is not counted yet.
        let verdict = verdict.map_or(Verdict::ToDecide, Verdict::of);
        for p in typed {
            let mut cells = known.who(f.participation).to_vec();
            cells.extend([
                Cell::text(service),
                Cell::text(name),
                known.time(f.at),
                Cell::text(p.text(whole)),
                p.length().map_or(Cell::Empty, Cell::count),
                Cell::text(verdict.text()),
            ]);
            if room.takes(Kind::Passwords, cells.len(), 0) {
                self.passwords.push((order, cells));
            }
        }
    }

    pub fn tables(self, columns: Columns) -> [Table; 3] {
        let rows = |mut all: Rows| {
            all.sort_by_key(|(order, _)| *order);
            all.into_iter().map(|(_, cells)| cells).collect()
        };
        let named = |more: &[&str]| WHO.iter().chain(more).map(ToString::to_string).collect();
        let mut names: Vec<String> = named(&FORM);
        names.extend(columns.names);
        let others = names.len();
        names.push(OTHERS.into());
        names.extend(FROM.map(String::from));
        let mut forms: Vec<Vec<Cell>> = rows(self.forms);
        if forms.iter().all(|row| row[others] == Cell::Empty) {
            names.remove(others);
            for row in &mut forms {
                row.remove(others);
            }
        }
        [
            Table {
                kind: Kind::Forms,
                columns: names,
                rows: forms,
            },
            Table {
                kind: Kind::Answers,
                columns: named(&["Time", "Page", "Question", "Answer"]),
                rows: rows(self.answers),
            },
            Table {
                kind: Kind::Passwords,
                columns: named(&[
                    "Service", "Username", "Time", "Password", "Length", "Verdict",
                ]),
                rows: rows(self.passwords),
            },
        ]
    }
}

fn order(known: &Known, f: &FormRow) -> Order {
    (known.place(f.participation), f.at, f.number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(pages: &[&[(&str, &str)]]) -> (Columns, Vec<Uuid>) {
        let ids: Vec<Uuid> = pages.iter().map(|_| Uuid::new_v4()).collect();
        let owned = |fields: &&[(&str, &str)]| -> Vec<(String, String)> {
            let fields = fields.iter();
            fields
                .map(|(n, l)| (n.to_string(), l.to_string()))
                .collect()
        };
        let pages: Vec<_> = pages.iter().map(owned).collect();
        let all = ids.iter().copied().zip(pages.iter().map(|p| &p[..]));
        (Columns::new(all), ids)
    }

    #[test]
    fn each_question_has_a_column() {
        let (all, ids) = columns(&[
            &[("days", "How many days?"), ("mail", "Email"), ("x", " ")],
            &[("user", "User name"), ("password", "Password")],
            &[("login", "User name"), ("pin", "Password")],
        ]);
        let names = [
            "How many days?",
            "Email (typed)",
            "x",
            "User name",
            "Password",
        ];
        assert_eq!(all.names, names);
        let place = |page: usize, name: &str| all.places[&(ids[page], name.to_string())];
        assert_eq!(place(1, "user"), place(2, "login"));
        assert_eq!(place(2, "pin"), 4);
    }

    #[test]
    fn two_questions_of_one_page_never_share_a_column() {
        let (all, _) = columns(&[&[("a", "Code"), ("b", "Code"), ("c", "Code 2"), ("d", "Code")]]);
        assert_eq!(all.names, ["Code", "Code 2", "Code 2 2", "Code 3"]);
        assert_eq!(all.places.values().collect::<HashSet<_>>().len(), 4);
    }

    #[test]
    fn too_many_questions_do_not_break_the_file() {
        let many: Vec<String> = (0..COLUMNS_MAX + 5)
            .map(|n| format!("Question {n}"))
            .collect();
        let many: Vec<(&str, &str)> = many.iter().map(|q| (&**q, &**q)).collect();
        let (all, ids) = columns(&[&many, &[("again", "Question 3")]]);
        assert_eq!(all.names.len(), COLUMNS_MAX);
        assert_eq!(all.places[&(ids[1], "again".into())], 3);
        assert_eq!(all.places.len(), COLUMNS_MAX + 1);
    }

    #[test]
    fn several_answers_stand_side_by_side() {
        let mut cell = Cell::Empty;
        for more in ["Mail", "", "Files"] {
            put(&mut cell, Cell::text(more));
        }
        assert_eq!(cell, Cell::text("Mail; Files"));
    }

    #[test]
    fn a_password_says_how_long_it_is() {
        let typed = |password: &str| Typed {
            position: 0,
            password: Some(Password::of(password.into(), None)),
        };
        assert_eq!(typed("Zażółć!").answer(false), "Z•••••! (7 characters)");
        assert_eq!(typed("x").answer(false), "• (1 character)");
        assert_eq!(typed("Zażółć!").answer(true), "Zażółć!");
        let damaged = Typed {
            position: 0,
            password: None,
        };
        assert_eq!(damaged.answer(false), DAMAGED);
    }
}
