//! Reads lists of people from CSV files, as Excel and others write them.

use std::collections::HashMap;

use encoding_rs::{Encoding, WINDOWS_1250};
use serde::{Deserialize, Serialize};

use super::Person;
use crate::export::csv::plain;

/// What a column holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Email,
    FirstName,
    LastName,
    Department,
    Position,
    Extra,
    Ignore,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub headers: Vec<String>,
    /// Each with its line in the file.
    pub rows: Vec<(u64, Vec<String>)>,
}

/// A row that cannot be used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refused {
    pub line: u64,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct Read {
    pub people: Vec<Person>,
    pub refused: Vec<Refused>,
    /// The addresses in refused rows: these people are in the file all the same.
    pub refused_people: Vec<String>,
}

pub const ROWS_MAX: usize = 50_000;
pub const COLUMNS_MAX: usize = 50;
pub const VALUE_MAX: usize = 200;
const EXTRA_NAME_MAX: usize = 40;

const NO_LIST: &str = "This is not a text file. Save the list as CSV and try again.";
const EXCEL: &str = "This is an Excel file. Open it in Excel, choose Save as, and Save it as CSV.";

/// The first columns of a list that SIPHON saves. An import knows them.
pub const COLUMNS: [&str; 5] = ["email", "first name", "last name", "department", "position"];

/// How people name their columns, without spaces and signs.
const NAMES: [(Part, &[&str]); 5] = [
    (
        Part::Email,
        &[
            "email",
            "mail",
            "emailaddress",
            "mailaddress",
            "adresemail",
            "primarysmtpaddress",
        ],
    ),
    (
        Part::FirstName,
        &["firstname", "givenname", "forename", "imię", "imie"],
    ),
    (
        Part::LastName,
        &["lastname", "surname", "familyname", "nazwisko"],
    ),
    (
        Part::Department,
        &["department", "dept", "dział", "dzial", "departament"],
    ),
    (
        Part::Position,
        &["position", "jobtitle", "title", "stanowisko"],
    ),
];

/// Excel in Poland writes Windows-1250 when nobody chooses UTF-8.
fn decode(data: &[u8]) -> Result<String, String> {
    if data.starts_with(b"PK\x03\x04") || data.starts_with(b"\xd0\xcf\x11\xe0") {
        return Err(EXCEL.into());
    }
    let text = match Encoding::for_bom(data) {
        Some((encoding, _)) => encoding.decode(data).0.into_owned(),
        None if data.contains(&0) => return Err(NO_LIST.into()),
        None => match std::str::from_utf8(data) {
            Ok(text) => text.to_string(),
            Err(_) => WINDOWS_1250.decode(data).0.into_owned(),
        },
    };
    if text.contains('\0') {
        return Err(NO_LIST.into());
    }
    Ok(text)
}

/// The separator, and the line where the list begins: Excel may name the separator first.
fn separator(text: &str) -> (u8, u64) {
    let first = text.lines().next().unwrap_or_default();
    if let Some(&[byte]) = first.strip_prefix("sep=").map(str::as_bytes) {
        return (byte, 1);
    }
    let head = text.lines().find(|l| !l.trim().is_empty());
    let mut quoted = false;
    let mut found = [(b';', 0), (b'\t', 0), (b',', 0)];
    for byte in head.unwrap_or_default().bytes() {
        quoted ^= byte == b'"';
        if let Some((_, n)) = found.iter_mut().find(|(b, _)| *b == byte && !quoted) {
            *n += 1;
        }
    }
    // Of equal numbers the last one: a comma.
    let (byte, _) = found
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .unwrap_or((b',', 0));
    (byte, 0)
}

/// Counts lines up to a place in the text. The reader itself names the line of the empty ones
/// before a row.
struct Lines<'a> {
    text: &'a [u8],
    at: usize,
    line: u64,
}

impl Lines<'_> {
    fn reach(&mut self, place: u64) {
        let place = usize::try_from(place).unwrap_or(usize::MAX);
        while let Some(&byte) = self.text.get(self.at) {
            if self.at >= place && !matches!(byte, b'\r' | b'\n') {
                break;
            }
            self.line += u64::from(byte == b'\n');
            self.at += 1;
        }
    }
}

/// Whether a row ends in a cell whose quotation mark has no second one.
fn is_open(row: &[u8], separator: u8) -> bool {
    let (mut open, mut begins) = (false, true);
    let mut bytes = row.iter().peekable();
    while let Some(&byte) = bytes.next() {
        if open {
            // Two of them are one that belongs to the text.
            open = byte != b'"' || bytes.next_if_eq(&&b'"').is_some();
        } else {
            open = begins && byte == b'"';
            begins = byte == separator || matches!(byte, b'\r' | b'\n');
        }
    }
    open
}

/// Whether a cell holds whole rows, which a stray quotation mark took in.
fn holds_rows(cell: &str, separator: u8) -> bool {
    cell.split(['\r', '\n']).skip(1).any(|line| {
        line.as_bytes().contains(&separator)
            && line
                .split(char::from(separator))
                .any(|c| super::read_address(c.trim().trim_matches('"')).is_ok())
    })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn read_csv(data: &[u8]) -> Result<Table, String> {
    let text = decode(data)?;
    let (separator, skipped) = separator(&text);
    let start = if skipped > 0 {
        text.find('\n').map_or(text.len(), |n| n + 1)
    } else {
        0
    };
    let text = &text.as_bytes()[start..];
    let mut lines = Lines {
        text,
        at: 0,
        line: 1,
    };
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(separator)
        .from_reader(text);
    let mut rows = Vec::new();
    let mut last = 0;
    let swallows = |line: u64| {
        format!(
            "Line {line} has a quotation mark (\") that takes in the lines after it. Take it out, \
             or put the second one where the text ends."
        )
    };
    for record in reader.records() {
        let record = record.map_err(|_| NO_LIST)?;
        last = record.position().map_or(0, csv::Position::byte);
        lines.reach(last);
        let line = lines.line + skipped;
        if record.iter().any(|cell| holds_rows(cell, separator)) {
            return Err(swallows(line));
        }
        // A list that SIPHON saved comes back as it was.
        let cells = record.iter().map(|cell| one_line(&plain(cell)));
        let cells: Vec<String> = cells.collect();
        if cells.iter().all(String::is_empty) {
            continue;
        }
        if cells.len() > COLUMNS_MAX {
            return Err(format!("A list can have at most {COLUMNS_MAX} columns."));
        }
        // The first row may hold the names of the columns.
        if rows.len() > ROWS_MAX {
            return Err("A list can have at most 50,000 people. Split it.".into());
        }
        rows.push((line, cells));
    }
    // Only the last row can have a cell without an end.
    let last = usize::try_from(last).unwrap_or(usize::MAX);
    if is_open(text.get(last..).unwrap_or_default(), separator) {
        return Err(swallows(lines.line + skipped));
    }
    let Some((_, first)) = rows.first() else {
        return Err("This file is empty.".into());
    };
    let named = !first.iter().any(|c| super::read_address(c).is_ok());
    let headers = match named {
        true => rows.remove(0).1,
        false => (1..=first.len()).map(|n| format!("Column {n}")).collect(),
    };
    if rows.len() > ROWS_MAX {
        return Err("A list can have at most 50,000 people. Split it.".into());
    }
    Ok(Table { headers, rows })
}

/// The name of the placeholder for a column: `Office No.` becomes `office_no`.
pub fn extra_name(header: &str) -> Option<String> {
    let lower = header.to_lowercase();
    let words = lower.split(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    let name: String = words.join("_").chars().take(EXTRA_NAME_MAX).collect();
    (!name.is_empty()).then_some(name)
}

/// The text of a cell, or what is wrong with it.
pub fn check_value(text: &str) -> Result<(), &'static str> {
    if text.chars().count() > VALUE_MAX {
        Err("has more than 200 characters")
    } else if text.chars().any(char::is_control) {
        Err("has a character that cannot be shown")
    } else {
        Ok(())
    }
}

impl Table {
    /// What each column probably holds.
    pub fn guess(&self) -> Vec<Part> {
        let mut columns: Vec<Part> = Vec::new();
        for header in &self.headers {
            let letters = header.to_lowercase();
            let letters: String = letters.chars().filter(|c| c.is_alphanumeric()).collect();
            let known = NAMES
                .iter()
                .find(|(_, names)| names.contains(&letters.as_str()));
            columns.push(match known {
                Some((part, _)) if !columns.contains(part) => *part,
                _ if letters.is_empty() => Part::Ignore,
                _ => Part::Extra,
            });
        }
        if !columns.contains(&Part::Email) {
            let first = self.rows.first().map(|(_, cells)| cells.as_slice());
            let mut cells = first.unwrap_or_default().iter();
            let place = cells.position(|c| super::read_address(c).is_ok());
            if let Some(column) = place.and_then(|n| columns.get_mut(n)) {
                *column = Part::Email;
            }
        }
        columns
    }

    /// The names under which columns of the kind [`Part::Extra`] are kept.
    fn extra_names(&self, columns: &[Part]) -> Vec<Option<String>> {
        let mut used: Vec<String> = Vec::new();
        let mut names = Vec::new();
        for (n, (header, part)) in self.headers.iter().zip(columns).enumerate() {
            names.push((*part == Part::Extra).then(|| {
                let base = extra_name(header).unwrap_or_else(|| format!("column_{}", n + 1));
                let more = (2..).map(|n| format!("{base}_{n}"));
                let mut free = std::iter::once(base.clone()).chain(more);
                let name = free.find(|name| !used.contains(name)).unwrap_or(base);
                used.push(name.clone());
                name
            }));
        }
        names
    }

    pub fn people(&self, columns: &[Part]) -> Result<Read, String> {
        let (count, chosen) = (self.headers.len(), columns.len());
        if count != chosen {
            return Err(format!(
                "This file has {count} columns, but {chosen} were chosen."
            ));
        }
        for part in [
            Part::Email,
            Part::FirstName,
            Part::LastName,
            Part::Department,
            Part::Position,
        ] {
            let chosen = columns.iter().filter(|c| **c == part).count();
            if part == Part::Email && chosen == 0 {
                return Err("Choose the column with the email address.".into());
            }
            if chosen > 1 {
                return Err("Choose only one column for each kind of information.".into());
            }
        }
        let extra = self.extra_names(columns);
        let mut read = Read {
            people: Vec::new(),
            refused: Vec::new(),
            refused_people: Vec::new(),
        };
        let email = columns.iter().position(|c| *c == Part::Email);
        let mut lines: HashMap<String, u64> = HashMap::new();
        for (line, cells) in &self.rows {
            let person = self.person(cells, columns, &extra).and_then(|person| {
                match lines.insert(super::same(&person.email), *line) {
                    Some(before) => {
                        lines.insert(super::same(&person.email), before);
                        Err(format!("This address is already in line {before}."))
                    }
                    None => Ok(person),
                }
            });
            match person {
                Ok(person) => read.people.push(person),
                Err(reason) => {
                    let cell = email.and_then(|n| cells.get(n));
                    let address = cell.and_then(|c| super::read_address(c).ok());
                    read.refused_people.extend(address);
                    read.refused.push(Refused {
                        line: *line,
                        reason,
                    });
                }
            }
        }
        Ok(read)
    }

    fn person(
        &self,
        cells: &[String],
        columns: &[Part],
        extra: &[Option<String>],
    ) -> Result<Person, String> {
        if cells.iter().skip(columns.len()).any(|c| !c.is_empty()) {
            return Err("This line has more columns than the first one.".into());
        }
        let mut person = Person::default();
        for (n, part) in columns.iter().enumerate() {
            let cell = cells.get(n).map(String::as_str).unwrap_or_default();
            let target = match part {
                Part::Ignore => continue,
                Part::Email => {
                    person.email = super::read_address(cell)?;
                    continue;
                }
                Part::FirstName => &mut person.first_name,
                Part::LastName => &mut person.last_name,
                Part::Department => &mut person.department,
                Part::Position => &mut person.position,
                Part::Extra => {
                    let name = extra.get(n).cloned().flatten().unwrap_or_default();
                    person.extra.entry(name).or_default()
                }
            };
            check_value(cell).map_err(|e| format!("“{}” {e}.", self.headers[n]))?;
            *target = cell.to_string();
        }
        Ok(person)
    }
}
