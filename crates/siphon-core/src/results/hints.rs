//! What can be said about a password without showing it, so that reviewers find out sooner whether
//! it is a real one.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use siphon_db::services::ServiceFields;
use siphon_protocol::masked::Masked;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

use crate::people::Person;

/// Kinds of characters in a password.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kinds {
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub others: bool,
}

/// All that is written down of a password beside itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Looks {
    /// In characters.
    pub length: usize,
    pub kinds: Kinds,
    /// All that there is of it, when the page leaves passwords out. Nobody knows its kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked: Option<Masked>,
}

impl Looks {
    pub fn of_masked(masked: Masked) -> Self {
        Self {
            length: masked.length,
            masked: Some(masked),
            ..Self::default()
        }
    }

    pub fn of(password: &str) -> Self {
        let any = |test: fn(char) -> bool| password.chars().any(test);
        Self {
            length: password.chars().count(),
            kinds: Kinds {
                lower: any(char::is_lowercase),
                upper: any(char::is_uppercase),
                digits: any(char::is_numeric),
                others: any(|c| !c.is_alphanumeric()),
            },
            masked: None,
        }
    }
}

/// One password that somebody typed.
#[derive(Clone, Debug)]
pub struct Attempt {
    pub service: Option<Uuid>,
    /// What they typed as their username with it.
    pub username: Option<String>,
    /// The same for equal passwords of this person.
    pub same: Uuid,
    pub looks: Looks,
}

/// How often each password was typed, for each service.
#[derive(Default)]
pub struct Often(HashMap<Uuid, HashMap<Option<Uuid>, usize>>);

impl Often {
    /// Equal passwords of one person are the `same`.
    pub fn count(&mut self, same: Uuid, service: Option<Uuid>) {
        let services = self.0.entry(same).or_default();
        *services.entry(service).or_default() += 1;
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Hints {
    /// Whether the username belongs to this person; `None` when nobody can tell.
    pub fits_person: Option<bool>,
    pub length: usize,
    /// `None` when only the ends of the password are known.
    pub kinds: Option<Kinds>,
    /// They typed it more than once for this service, as far as anybody can see.
    pub typed_again: bool,
    /// They typed it for another service, too, as far as anybody can see.
    pub used_elsewhere: bool,
    /// Shorter than this service allows.
    pub too_short: bool,
}

impl Hints {
    /// This attempt is counted in `often`.
    pub fn of(
        attempt: &Attempt,
        often: &Often,
        person: &Person,
        service: Option<&ServiceFields>,
    ) -> Self {
        let services = often.0.get(&attempt.same);
        let here = services.and_then(|s| s.get(&attempt.service));
        let pattern = service.map_or("", |s| &s.username_pattern);
        let least = service.and_then(|s| s.min_password_length).unwrap_or(0);
        let Looks {
            length,
            kinds,
            masked,
        } = attempt.looks;
        let username = attempt.username.as_deref();
        Self {
            fits_person: username.and_then(|u| fits(u, person, pattern)),
            length,
            kinds: masked.is_none().then_some(kinds),
            typed_again: here.is_some_and(|count| *count > 1),
            used_elsewhere: services.is_some_and(|s| s.keys().any(|k| *k != attempt.service)),
            too_short: i32::try_from(length).is_ok_and(|length| length < least),
        }
    }
}

/// Letters without their marks, digits, and what joins the parts of a username.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    for c in text.trim().to_lowercase().nfd() {
        match c {
            'ł' => plain.push('l'),
            'ß' => plain.push_str("ss"),
            'ø' => plain.push('o'),
            'đ' => plain.push('d'),
            'æ' => plain.push_str("ae"),
            'œ' => plain.push_str("oe"),
            '\u{300}'..='\u{36f}' => {}
            c if c.is_alphanumeric() || ".-_@+".contains(c) => plain.push(c),
            _ => plain.push(' '),
        }
    }
    plain
}

/// The ways in which a name with several parts is written: "Nowak-Lis" as one word, with its
/// hyphen, or only one of its parts.
fn ways(name: &str) -> BTreeSet<String> {
    let name = plain(name);
    let parts = name.split([' ', '-']).filter(|p| !p.is_empty());
    let mut ways: BTreeSet<String> = parts.clone().map(String::from).collect();
    ways.insert(parts.clone().collect());
    ways.insert(parts.collect::<Vec<_>>().join("-"));
    ways.remove("");
    ways
}

/// What usernames of this person look like by the pattern of a service.
fn expected(pattern: &str, person: &Person) -> Vec<String> {
    let email = plain(&person.email);
    let local = email.split('@').next().unwrap_or_default();
    let first_letter = |name: &String| name.chars().next().map(String::from).unwrap_or_default();
    let mut all = Vec::new();
    for first in ways(&person.first_name).iter().chain([&String::new()]) {
        for last in ways(&person.last_name).iter().chain([&String::new()]) {
            let needs = |names: [&str; 2], name: &str| {
                name.is_empty() && names.iter().any(|p| pattern.contains(p))
            };
            // Without the name nobody can tell.
            if needs(["{first}", "{f}"], first) || needs(["{last}", "{l}"], last) {
                continue;
            }
            let username = plain(
                pattern_with(pattern, |part| match part {
                    "first" => first.clone(),
                    "last" => last.clone(),
                    "f" => first_letter(first),
                    "l" => first_letter(last),
                    "email" => email.clone(),
                    _ => local.to_string(),
                })
                .as_str(),
            );
            all.push(username);
        }
    }
    all.retain(|u| !u.is_empty());
    all
}

/// Puts something in place of each placeholder. The pattern was checked when it was saved.
fn pattern_with(pattern: &str, value: impl Fn(&str) -> String) -> String {
    let mut text = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, after) = after.split_once('}').unwrap_or((after, ""));
        text += before;
        text += &value(name);
        rest = after;
    }
    text + rest
}

/// Whether this is how the person would sign in. Without a pattern only a username that is clearly
/// theirs can be recognised.
pub fn fits(username: &str, person: &Person, pattern: &str) -> Option<bool> {
    // As in ACME\\jnowak.
    let typed = plain(username.rsplit('\\').next().unwrap_or_default());
    if typed.is_empty() {
        return None;
    }
    let email = plain(&person.email);
    let own = |address: &str| address.split('@').next().unwrap_or_default().to_string();
    let name = own(&typed);
    let mut theirs = expected(pattern, person);
    theirs.extend([email.clone(), own(&email)]);
    theirs.retain(|t| !t.is_empty());
    // Whoever is not the first of their name often gets a number.
    let numbered = |t: &String| {
        let rest = name.strip_prefix(t.as_str());
        rest.is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
    };
    if theirs.iter().any(|t| *t == typed || numbered(t)) {
        return Some(true);
    }
    if !pattern.is_empty() {
        return Some(false);
    }
    let last_name = ways(&person.last_name);
    let has_name = last_name
        .iter()
        .any(|n| n.chars().count() > 2 && name.contains(n));
    has_name.then_some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(first: &str, last: &str, email: &str) -> Person {
        Person {
            email: email.into(),
            first_name: first.into(),
            last_name: last.into(),
            ..Person::default()
        }
    }

    #[test]
    fn a_username_fits_its_person() {
        let jan = person("Jan", "Nowak", "jan.nowak@acme.com");
        let known = |username: &str, pattern: &str| fits(username, &jan, pattern);
        for (username, pattern) in [
            ("jnowak", "{f}{last}"),
            ("JNowak ", "{f}{last}"),
            ("ACME\\jnowak", "{f}{last}"),
            ("jnowak@acme.com", "{f}{last}"),
            ("jnowak2", "{f}{last}"),
            ("jan.nowak@acme.com", "{f}{last}"),
            ("jan.nowak", "{f}{last}"),
            ("nowakj", "{last}{f}"),
            ("x-jan-n", "x-{first}-{l}"),
            ("jan.nowak", "{local}"),
            ("jan.nowak@acme.com", "{email}"),
            // Nobody said how usernames look there.
            ("jan.nowak", ""),
            ("nowak.j", ""),
        ] {
            assert_eq!(
                known(username, pattern),
                Some(true),
                "{username}, {pattern}"
            );
        }
        for username in ["test", "akowalska", "nowak", "jnowakowski"] {
            assert_eq!(known(username, "{f}{last}"), Some(false), "{username}");
        }
        assert_eq!(known("test", ""), None);
        assert_eq!(known("  ", "{f}{last}"), None);
    }

    #[test]
    fn names_are_written_in_many_ways() {
        let piotr = person("Piotr", "Wójcik", "p.wojcik@acme.com");
        assert_eq!(fits("pwojcik", &piotr, "{f}{last}"), Some(true));
        assert_eq!(fits("pwójcik", &piotr, "{f}{last}"), Some(true));
        let lukasz = person("Łukasz", "Żółć", "");
        assert_eq!(fits("lukasz.zolc", &lukasz, "{first}.{last}"), Some(true));
        let two = person("Anna Maria", "Nowak-Lis", "");
        for username in ["anowak", "alis", "anowaklis", "anowak-lis"] {
            assert_eq!(fits(username, &two, "{f}{last}"), Some(true), "{username}");
        }
        // A list without names.
        let nameless = person("", "", "k7@acme.com");
        assert_eq!(fits("k7", &nameless, "{f}{last}"), Some(true));
        assert_eq!(fits("x", &nameless, "{f}{last}"), Some(false));
        assert_eq!(fits("7", &nameless, ""), None);
    }

    #[test]
    fn a_password_is_described_without_it() {
        let kinds = |lower, upper, digits, others| Kinds {
            lower,
            upper,
            digits,
            others,
        };
        for (password, length, expected) in [
            ("example", 7, kinds(true, false, false, false)),
            ("Example 1", 9, kinds(true, true, true, true)),
            ("żółć", 4, kinds(true, false, false, false)),
            ("1234", 4, kinds(false, false, true, false)),
        ] {
            let looks = Looks::of(password);
            assert_eq!((looks.length, looks.kinds), (length, expected));
        }
    }

    #[test]
    fn attempts_are_compared() {
        let jan = person("Jan", "Nowak", "jan.nowak@acme.com");
        let [vpn, mail] = [Uuid::new_v4(), Uuid::new_v4()];
        let [a, b, c] = [(); 3].map(|()| Uuid::new_v4());
        let attempt = |service, same, password: &str| Attempt {
            service: Some(service),
            username: Some("jnowak".into()),
            same,
            looks: Looks::of(password),
        };
        let all = [
            attempt(vpn, a, "example-1"),
            attempt(vpn, a, "example-1"),
            attempt(vpn, b, "ex"),
            attempt(mail, b, "ex"),
            attempt(mail, c, "example-3"),
        ];
        let mut often = Often::default();
        for a in &all {
            often.count(a.same, a.service);
        }
        let service = ServiceFields {
            username_pattern: "{f}{last}".into(),
            min_password_length: Some(9),
            ..ServiceFields::default()
        };
        let hints = |n: usize| {
            let h = Hints::of(&all[n], &often, &jan, Some(&service));
            assert_eq!(h.fits_person, Some(true));
            (h.typed_again, h.used_elsewhere, h.too_short)
        };
        assert_eq!(hints(0), (true, false, false));
        assert_eq!(hints(1), (true, false, false));
        assert_eq!(hints(2), (false, true, true));
        assert_eq!(hints(3), (false, true, true));
        assert_eq!(hints(4), (false, false, false));
        let unknown = Hints::of(&all[2], &often, &jan, None);
        assert!(!unknown.too_short);
    }
}
