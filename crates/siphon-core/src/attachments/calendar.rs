//! An invitation that calendars can open.

use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use siphon_db::emails::Attachment;
use siphon_protocol::text::escaped;

use super::Reader;
use super::sheet::{Line, Piece, Sheet};
use crate::ApiError;
use siphon_crypto::hash::random_hex;

/// Reads a time such as `10:00`.
pub fn time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text, "%H:%M").ok()
}

fn is_free(day: NaiveDate) -> bool {
    [Weekday::Sat, Weekday::Sun].contains(&day.weekday())
}

fn next(mut day: NaiveDate) -> NaiveDate {
    loop {
        day = day.checked_add_days(Days::new(1)).unwrap_or(day);
        if !is_free(day) {
            return day;
        }
    }
}

/// When it begins: at this time, so many working days after `now`.
fn begins(now: DateTime<Utc>, zone: Tz, days: u16, time: NaiveTime) -> DateTime<Utc> {
    let mut day = now.with_timezone(&zone).date_naive();
    for _ in 0..days {
        day = next(day);
    }
    if is_free(day) {
        day = next(day);
    }
    let at = |day: NaiveDate| {
        let local = day.and_time(time);
        // An hour that does not exist in this night begins after it.
        let later = || zone.from_local_datetime(&(local + Duration::hours(1)));
        let found = zone.from_local_datetime(&local).earliest();
        let found = found.or_else(|| later().earliest());
        found.map_or_else(|| local.and_utc(), |t| t.with_timezone(&Utc))
    };
    let begins = at(day);
    if begins > now { begins } else { at(next(day)) }
}

/// A text as the value of a line.
fn value(text: &str) -> String {
    let mut value = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | ';' | ',' => value.extend(['\\', c]),
            '\n' => value.push_str("\\n"),
            c => value.push(c),
        }
    }
    value
}

/// Lines are at most 75 bytes long. The rest follows after a blank.
fn add(to: &mut String, line: &str) {
    let mut room = 75;
    for c in line.chars() {
        if c.len_utf8() > room {
            to.push_str("\r\n ");
            room = 74;
        }
        to.push(c);
        room -= c.len_utf8();
    }
    to.push_str("\r\n");
}

fn joined(lines: &[Line], text: impl Fn(&str) -> String, link: &str, end: &str) -> String {
    let lines = lines.iter().map(|line| {
        let pieces = line.iter().map(|piece| match piece {
            Piece::Text(part) => text(part),
            Piece::Link => link.to_string(),
        });
        pieces.collect::<String>()
    });
    lines.collect::<Vec<_>>().join(end)
}

pub fn write(sheet: &Sheet<'_>, a: &Attachment, to: &Reader<'_>) -> Result<String, ApiError> {
    let time = time(&a.time).ok_or_else(|| ApiError::internal("an invitation without a time"))?;
    let begins = begins(to.now, to.zone, a.days, time);
    let ends = begins + Duration::minutes(a.minutes.into());
    let stamp = |time: DateTime<Utc>| time.format("%Y%m%dT%H%M%SZ").to_string();
    let link = &sheet.link;

    // The link is always there: it is all that tells whether somebody came.
    let mut text = joined(sheet.lines(), str::to_string, link, "\n");
    let shown = format!("<a href=\"{0}\">{0}</a>", escaped(link));
    let mut html = joined(sheet.lines(), escaped, &shown, "<br>");
    let (before, before_html) = if text.is_empty() {
        ("", "")
    } else {
        ("\n\n", "<br><br>")
    };
    if sheet.button.is_empty() {
        text += &format!("{before}{link}");
        html += &format!("{before_html}{shown}");
    } else {
        let name = escaped(&sheet.button);
        text += &format!("{before}{}: {link}", sheet.button);
        html += &format!("{before_html}<a href=\"{}\">{name}</a>", escaped(link));
    }

    let (name, address) = &to.from;
    // Nothing can stand for a quotation mark in a name.
    let name: String = name
        .chars()
        .filter(|c| *c != '"' && !c.is_control())
        .collect();
    let named = if name.is_empty() {
        String::new()
    } else {
        format!(";CN=\"{name}\"")
    };
    let domain = address.rsplit('@').next().unwrap_or_default();
    let html = format!("<html><body>{html}</body></html>");
    let lines = [
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        format!("PRODID:-//{}//Calendar//EN", value(&sheet.author)),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{}@{domain}", random_hex(16)),
        format!("DTSTAMP:{}", stamp(to.now)),
        format!("DTSTART:{}", stamp(begins)),
        format!("DTEND:{}", stamp(ends)),
        format!("SUMMARY:{}", value(&sheet.title)),
        format!("DESCRIPTION:{}", value(&text)),
        format!("X-ALT-DESC;FMTTYPE=text/html:{}", value(&html)),
        format!("ORGANIZER{named}:mailto:{address}"),
        format!("URL:{link}"),
        "SEQUENCE:0".into(),
        "STATUS:CONFIRMED".into(),
        "TRANSP:OPAQUE".into(),
        "BEGIN:VALARM".into(),
        "ACTION:DISPLAY".into(),
        format!("DESCRIPTION:{}", value(&sheet.title)),
        "TRIGGER:-PT15M".into(),
        "END:VALARM".into(),
        "END:VEVENT".into(),
        "END:VCALENDAR".into(),
    ];
    let mut written = String::new();
    for line in &lines {
        add(&mut written, line);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meetings_are_on_working_days_in_the_future() {
        let zone = chrono_tz::Europe::Warsaw;
        let begins = |now: &str, days: u16, at: &str| {
            let now = now.parse().unwrap();
            begins(now, zone, days, time(at).unwrap()).to_rfc3339()
        };
        for (now, days, at, expected) in [
            // The same day, and the next one when it is too late.
            (
                "2027-01-07T07:00:00Z",
                0,
                "10:00",
                "2027-01-07T09:00:00+00:00",
            ),
            (
                "2027-01-07T09:00:00Z",
                0,
                "10:00",
                "2027-01-08T09:00:00+00:00",
            ),
            (
                "2027-01-08T12:00:00Z",
                0,
                "10:00",
                "2027-01-11T09:00:00+00:00",
            ),
            (
                "2027-01-09T12:00:00Z",
                0,
                "10:00",
                "2027-01-11T09:00:00+00:00",
            ),
            (
                "2027-01-09T12:00:00Z",
                1,
                "10:00",
                "2027-01-11T09:00:00+00:00",
            ),
            (
                "2027-01-07T07:00:00Z",
                6,
                "10:00",
                "2027-01-15T09:00:00+00:00",
            ),
            // It is tomorrow in Warsaw already.
            (
                "2027-01-06T23:30:00Z",
                0,
                "10:00",
                "2027-01-07T09:00:00+00:00",
            ),
        ] {
            assert_eq!(begins(now, days, at), expected, "{now} {days}");
        }
    }

    #[test]
    fn long_lines_go_on_after_a_blank() {
        let mut to = String::new();
        add(&mut to, &format!("X:{}", "ż".repeat(100)));
        let lines: Vec<&str> = to.split("\r\n").collect();
        assert_eq!(lines[0].len(), 74);
        assert!(lines[1].starts_with(" ż") && lines[1].len() == 75);
        assert_eq!(
            to.replace("\r\n ", "").trim_end(),
            format!("X:{}", "ż".repeat(100))
        );
    }
}
