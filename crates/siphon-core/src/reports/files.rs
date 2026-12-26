//! Files with reports: emails, ZIP files of them, and lists of who reported when.

use std::io::{Cursor, Read};
use std::sync::LazyLock;

use chrono::{DateTime, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use regex::Regex;
use serde::Serialize;
use zip::ZipArchive;

use super::outlook;
use super::recognise::{Found, Known};
use crate::pages::import::{announced, name_in_zip};
use crate::pages::mail;
use crate::people::{read_address, table};

/// All files that somebody chooses at once.
pub const UPLOAD_MAX: usize = 50 * 1024 * 1024;
/// What mail servers let through at most.
const EMAIL_MAX: usize = 25 * 1024 * 1024;
const ZIP_FILES_MAX: usize = 5_000;
/// All files of a ZIP together, unpacked.
const UNPACKED_MAX: usize = 500 * 1024 * 1024;
/// So many reasons are told. The others are only counted.
const REASONS_MAX: usize = 200;

pub struct File {
    pub name: String,
    pub data: Vec<u8>,
}

/// An email, or something that was looked at like one.
pub struct Email {
    /// Its number among all that was read.
    pub number: usize,
    pub file: String,
    pub found: Found,
}

/// A line of a list.
pub struct Row {
    pub number: usize,
    /// The file and the line in it.
    pub place: String,
    pub address: String,
    pub at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct Refused {
    #[serde(skip)]
    pub number: usize,
    pub file: String,
    pub why: String,
}

#[derive(Default)]
pub struct Contents {
    pub emails: Vec<Email>,
    pub rows: Vec<Row>,
    pub refused: Vec<Refused>,
    /// Those whose reasons did not fit, too.
    pub refused_total: usize,
    count: usize,
}

impl Contents {
    fn number(&mut self) -> usize {
        self.count += 1;
        self.count
    }

    fn refuse(&mut self, file: impl Into<String>, why: impl Into<String>) {
        let number = self.number();
        self.refuse_later(number, file, why);
    }

    /// What was read as this number is of no use.
    pub fn refuse_later(&mut self, number: usize, file: impl Into<String>, why: impl Into<String>) {
        self.refused_total += 1;
        if self.refused.len() < REASONS_MAX {
            self.refused.push(Refused {
                number,
                file: file.into(),
                why: why.into(),
            });
        }
    }
}

const NOTHING: &str = "This is neither an email nor a list.";
const EXCEL: &str = "This is an Excel file. Open it in Excel, choose Save as, and Save it as CSV.";

/// Reads everything. Times without a time zone are those of `zone`.
pub fn read(known: &Known, zone: Tz, files: Vec<File>) -> Contents {
    let mut contents = Contents::default();
    for f in files {
        if f.data.starts_with(b"PK\x03\x04") || f.data.starts_with(b"PK\x05\x06") {
            unpack(known, zone, &f, &mut contents);
        } else {
            one(known, zone, &f.name, &f.data, &mut contents);
        }
    }
    contents
}

fn one(known: &Known, zone: Tz, name: &str, data: &[u8], contents: &mut Contents) {
    let end = name.rsplit_once('.').map(|(_, end)| end.to_lowercase());
    let end = end.unwrap_or_default();
    if data.len() > EMAIL_MAX {
        return contents.refuse(name, "This is too large. One file can have up to 25 MB.");
    }
    if ["xls", "xlsx"].contains(&end.as_str()) {
        return contents.refuse(name, EXCEL);
    }
    let is_email = outlook::is_one(data) || mail::is_mail(data);
    if !is_email && ["csv", "tsv", "txt"].contains(&end.as_str()) {
        return list(zone, name, data, contents);
    }
    let found = known.look(data);
    if !is_email && found.people.is_empty() && found.tests == 0 {
        return contents.refuse(name, NOTHING);
    }
    let number = contents.number();
    contents.emails.push(Email {
        number,
        file: name.into(),
        found,
    });
}

fn unpack(known: &Known, zone: Tz, f: &File, contents: &mut Contents) {
    let damaged = "This ZIP is damaged. Pack the files again.";
    let Ok(mut zip) = ZipArchive::new(Cursor::new(&f.data)) else {
        return contents.refuse(&f.name, damaged);
    };
    let count = announced(&f.data).unwrap_or(zip.len()).max(zip.len());
    if count > ZIP_FILES_MAX {
        let why = format!("This ZIP has {count} files. It can have up to 5,000. Split it.");
        return contents.refuse(&f.name, why);
    }
    if zip.by_name("[Content_Types].xml").is_ok() {
        return contents.refuse(&f.name, EXCEL);
    }
    if zip.is_empty() {
        return contents.refuse(&f.name, "This ZIP is empty.");
    }
    let mut room = UNPACKED_MAX;
    for number in 0..zip.len() {
        let Ok(file) = zip.by_index_raw(number) else {
            contents.refuse(&f.name, damaged);
            continue;
        };
        let (locked, folder) = (file.encrypted(), file.is_dir());
        let inner = name_in_zip(file.name_raw());
        drop(file);
        let name = format!("{}: {inner}", f.name);
        // What a Mac adds is no email.
        let extra = inner
            .split(['/', '\\'])
            .any(|p| p == "__MACOSX" || p.starts_with('.'));
        if folder || extra {
            continue;
        }
        if locked {
            let why = "This file is protected with a password. Pack it again without one.";
            contents.refuse(name, why);
            continue;
        }
        let mut data = Vec::new();
        let limit = u64::try_from(EMAIL_MAX + 1).unwrap_or(u64::MAX);
        let unpacked = zip.by_index(number).map(|file| {
            let read = file.take(limit).read_to_end(&mut data);
            read.is_ok()
        });
        if !matches!(unpacked, Ok(true)) {
            contents.refuse(name, "This file is damaged.");
            continue;
        }
        let Some(left) = room.checked_sub(data.len()) else {
            let why = "The files in this ZIP have more than 500 MB together. Those from here on \
                       were not read. Split it.";
            return contents.refuse(name, why);
        };
        room = left;
        if data.starts_with(b"PK\x03\x04") {
            contents.refuse(
                name,
                "This is a ZIP in a ZIP. Unpack it, and choose what is in it.",
            );
            continue;
        }
        one(known, zone, &name, &data, contents);
    }
}

// ---- lists ----

/// Days as they are written in most of the world. "11/03/2026" can mean two of them.
const DAYS: [&str; 2] = ["%Y-%m-%d", "%d.%m.%Y"];
const HOURS: [&str; 2] = ["%H:%M:%S%.f", "%H:%M"];

static TWO_DAYS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,2}/\d{1,2}/\d{2,4}\b").expect("the pattern is right"));
/// How people call the column with the time, in English and Polish.
static NAME_OF_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)time|date|when|\bday\b|czas|\bdata\b|dzie[nń]|godzina|kiedy|zg[lł]osz")
        .expect("the pattern is right")
});

const WRITE_IT: &str = "Write it like 2026-11-03 14:05.";

/// What a cell says about a time.
enum Said {
    Moment(DateTime<Utc>),
    /// By the clocks of the client.
    There(NaiveDateTime),
    Day(NaiveDate),
    Hour(NaiveTime),
}

fn said(cell: &str) -> Option<Said> {
    if let Ok(at) = DateTime::parse_from_rfc3339(&cell.replacen(' ', "T", 1)) {
        return Some(Said::Moment(at.with_timezone(&Utc)));
    }
    let day = |text: &str| {
        let mut days = DAYS.iter();
        days.find_map(|form| NaiveDate::parse_from_str(text, form).ok())
    };
    let hour = |text: &str| {
        let mut hours = HOURS.iter();
        hours.find_map(|form| NaiveTime::parse_from_str(text, form).ok())
    };
    if let Some((a, b)) = cell.split_once([' ', 'T']) {
        let day = day(a.trim_end_matches(','))?;
        return Some(Said::There(day.and_time(hour(b.trim())?)));
    }
    day(cell)
        .map(Said::Day)
        .or_else(|| hour(cell).map(Said::Hour))
}

/// When this line says that somebody reported the email, if it does.
fn time(cells: &[String], headers: &[String], zone: Tz) -> Result<Option<DateTime<Utc>>, String> {
    let (mut day, mut hour) = (None, None);
    let mut moments = Vec::new();
    for (n, cell) in cells.iter().enumerate().filter(|(_, c)| !c.is_empty()) {
        if TWO_DAYS.is_match(cell) {
            return Err(format!("“{cell}” can mean two days. {WRITE_IT}"));
        }
        match said(cell) {
            Some(Said::Moment(at)) => moments.push(at),
            Some(Said::There(at)) => moments.push(here(at, zone)?),
            Some(Said::Day(d)) => {
                if day.replace(d).is_some() {
                    return Err("This line has several days. Leave only that of the report.".into());
                }
            }
            Some(Said::Hour(h)) => hour = Some(h),
            None if headers.get(n).is_some_and(|h| NAME_OF_TIME.is_match(h)) => {
                return Err(format!("“{cell}” is no time that can be read. {WRITE_IT}"));
            }
            None => {}
        }
    }
    match (moments.as_slice(), day, hour) {
        ([], Some(day), Some(hour)) => here(day.and_time(hour), zone).map(Some),
        ([], Some(_), None) => Err(format!("This is a day without a time. {WRITE_IT}")),
        ([], None, Some(_)) => Err(format!("This is a time without a day. {WRITE_IT}")),
        ([], None, None) => Ok(None),
        ([at], ..) => Ok(Some(*at)),
        _ => Err("This line has several times. Leave only that of the report.".into()),
    }
}

fn here(at: NaiveDateTime, zone: Tz) -> Result<DateTime<Utc>, String> {
    match zone.from_local_datetime(&at) {
        // In the hour that comes twice in autumn, the first one.
        LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => Ok(at.with_timezone(&Utc)),
        LocalResult::None => Err(format!("There was no {at}: the clocks went forward.")),
    }
}

fn list(zone: Tz, name: &str, data: &[u8], contents: &mut Contents) {
    let table = match table::read_csv(data) {
        Ok(table) => table,
        Err(why) => return contents.refuse(name, why),
    };
    for (line, cells) in table.rows {
        let place = format!("{name}, line {line}");
        let Some(address) = cells.iter().find_map(|c| read_address(c).ok()) else {
            contents.refuse(place, "There is no email address in this line.");
            continue;
        };
        match time(&cells, &table.headers, zone) {
            Ok(at) => {
                let number = contents.number();
                contents.rows.push(Row {
                    number,
                    place,
                    address,
                    at,
                });
            }
            Err(why) => contents.refuse(place, why),
        }
    }
}
