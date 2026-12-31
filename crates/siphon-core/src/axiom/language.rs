//! The languages in which findings are written: that of the project in AXIOM, if SIPHON knows it.

use chrono::{Datelike, NaiveDate};

use crate::results::departments;
use crate::results::pace;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Polish,
}

/// The words in tables, and those that stand in for a value.
pub struct Words {
    pub campaign: &'static str,
    pub started: &'static str,
    pub emails_sent: &'static str,
    pub opened: &'static str,
    pub opened_attachment: &'static str,
    pub gave_password: &'static str,
    pub was_real: &'static str,
    pub gave_code: &'static str,
    pub sent_answers: &'static str,
    pub department: &'static str,
    pub no_department: &'static str,
    pub people: &'static str,
    pub number: &'static str,
    pub same_password: &'static str,
    pub fewer_than_12: &'static str,
    pub fewer_than_8: &'static str,
    pub first_password: &'static str,
    pub first_report: &'static str,
    pub before_report: &'static str,
    pub reported: &'static str,
    pub not_recorded: &'static str,
    pub never: &'static str,
    /// When a page did not say for which service it wants a password.
    pub service: &'static str,
    pub by_department: &'static str,
    pub no_departments: &'static str,
    /// The people that a finding is about.
    pub affected: &'static str,
}

const ENGLISH: Words = Words {
    campaign: "Campaign",
    started: "Started",
    emails_sent: "Emails sent",
    opened: "Opened the link",
    opened_attachment: "Opened an attachment",
    gave_password: "Gave a password",
    was_real: "Password was real",
    gave_code: "Gave a code",
    sent_answers: "Sent answers",
    department: "Department",
    no_department: "No department",
    people: "People",
    number: "Number",
    same_password: "The same one for several services",
    fewer_than_12: "Fewer than 12 characters",
    fewer_than_8: "Fewer than 8 characters",
    first_password: "First password after",
    first_report: "First report after",
    before_report: "Passwords before it",
    reported: "People who reported",
    not_recorded: "not recorded",
    never: "never",
    service: "the service",
    by_department: "By department:",
    no_departments: "There are no numbers by department.",
    affected: "Employees of %company%",
};

const POLISH: Words = Words {
    campaign: "Kampania",
    started: "Początek",
    emails_sent: "Wysłane e-maile",
    opened: "Otworzyło link",
    opened_attachment: "Otworzyło załącznik",
    gave_password: "Podało hasło",
    was_real: "Hasło prawdziwe",
    gave_code: "Podało kod",
    sent_answers: "Wysłało odpowiedzi",
    department: "Dział",
    no_department: "Bez działu",
    people: "Osoby",
    number: "Liczba",
    same_password: "To samo do kilku usług",
    fewer_than_12: "Mniej niż 12 znaków",
    fewer_than_8: "Mniej niż 8 znaków",
    first_password: "Pierwsze hasło po",
    first_report: "Pierwsze zgłoszenie po",
    before_report: "Hasła przed zgłoszeniem",
    reported: "Zgłosiło",
    not_recorded: "brak danych",
    never: "nigdy",
    service: "firmowa",
    by_department: "Według działów:",
    no_departments: "Brak danych według działów.",
    affected: "Pracownicy: %company%",
};

const MONTHS: [&str; 12] = [
    "stycznia",
    "lutego",
    "marca",
    "kwietnia",
    "maja",
    "czerwca",
    "lipca",
    "sierpnia",
    "września",
    "października",
    "listopada",
    "grudnia",
];

/// "1 minuta", "2 minuty", "5 minut".
fn some(n: i64, [one, few, many]: [&str; 3]) -> String {
    let form = match (n, n % 10, n % 100) {
        (1, _, _) => one,
        (_, _, 12..=14) => many,
        (_, 2..=4, _) => few,
        _ => many,
    };
    format!("{n} {form}")
}

/// As `pace::span`, in Polish.
fn polish_span(seconds: i64) -> String {
    const SECONDS: [&str; 3] = ["sekunda", "sekundy", "sekund"];
    const MINUTES: [&str; 3] = ["minuta", "minuty", "minut"];
    const HOURS: [&str; 3] = ["godzina", "godziny", "godzin"];
    const DAYS: [&str; 3] = ["dzień", "dni", "dni"];
    let parts = |big: i64, forms, short: &str, small: i64, rest: &str| {
        let (whole, more) = (seconds / big, seconds % big / small);
        match more {
            0 => some(whole, forms),
            more => format!("{whole} {short} {more} {rest}"),
        }
    };
    match seconds {
        ..60 => some(seconds, SECONDS),
        60..600 => parts(60, MINUTES, "min", 1, "s"),
        600..3600 => some(seconds / 60, MINUTES),
        3600..86_400 => parts(3600, HOURS, "godz.", 60, "min"),
        86_400..172_800 => parts(86_400, DAYS, "dzień", 3600, "godz."),
        _ => parts(86_400, DAYS, "dni", 3600, "godz."),
    }
}

impl Language {
    /// Reads what AXIOM says of a project, such as `pl-PL`.
    pub fn of(tag: &str) -> Self {
        let main = tag.split(['-', '_']).next().unwrap_or_default();
        match main.eq_ignore_ascii_case("pl") {
            true => Self::Polish,
            false => Self::English,
        }
    }

    pub fn words(self) -> &'static Words {
        match self {
            Self::English => &ENGLISH,
            Self::Polish => &POLISH,
        }
    }

    /// So many of something, by its forms for one, a few and many.
    pub fn some(self, n: usize, forms: [&str; 3]) -> String {
        match self {
            Self::English => format!("{n} {}", if n == 1 { forms[0] } else { forms[2] }),
            Self::Polish => some(i64::try_from(n).unwrap_or(i64::MAX), forms),
        }
    }

    pub fn day(self, day: NaiveDate) -> String {
        match self {
            Self::English => day.format("%-d %B %Y").to_string(),
            Self::Polish => {
                let month = MONTHS[day.month0() as usize];
                format!("{} {month} {}", day.day(), day.year())
            }
        }
    }

    /// A length of time.
    pub fn span(self, seconds: i64) -> String {
        match self {
            Self::English => pace::span(seconds),
            Self::Polish => polish_span(seconds),
        }
    }

    /// What is said of `count` departments in place of their names.
    pub fn put_together(self, count: usize, all: usize) -> String {
        match self {
            Self::English => departments::put_together(count, all),
            Self::Polish if count == all => "Wszystkie razem".into(),
            Self::Polish => format!("Pozostałe działy ({count})"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_is_known_by_its_first_part() {
        for (tag, expected) in [
            ("pl-PL", Language::Polish),
            ("pl", Language::Polish),
            ("PL_pl", Language::Polish),
            ("en-US", Language::English),
            ("plt-MG", Language::English),
            ("", Language::English),
        ] {
            assert_eq!(Language::of(tag), expected, "{tag}");
        }
    }

    #[test]
    fn days_and_times_in_polish() {
        let day = NaiveDate::from_ymd_opt(2026, 10, 3).unwrap();
        assert_eq!(Language::Polish.day(day), "3 października 2026");
        assert_eq!(Language::English.day(day), "3 October 2026");
        for (seconds, expected) in [
            (0, "0 sekund"),
            (1, "1 sekunda"),
            (42, "42 sekundy"),
            (60, "1 minuta"),
            (125, "2 min 5 s"),
            (660, "11 minut"),
            (720, "12 minut"),
            (1320, "22 minuty"),
            (3600, "1 godzina"),
            (18_000, "5 godzin"),
            (7260, "2 godz. 1 min"),
            (86_400, "1 dzień"),
            (90_000, "1 dzień 1 godz."),
            (180_000, "2 dni 2 godz."),
        ] {
            assert_eq!(Language::Polish.span(seconds), expected);
        }
    }
}
