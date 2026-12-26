//! What becomes of the answers in a form, and which page follows. The agent decides with it for
//! people, the server for the preview.

use std::collections::{HashMap, HashSet};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::masked::mask;

/// Longest pattern, in characters.
pub const PATTERN_MAX: usize = 200;
/// Largest size of a pattern in memory, so that nobody can write one that needs all of it.
const PATTERN_SIZE: usize = 256 * 1024;
/// Longest message of a rule, in characters.
pub const MESSAGE_MAX: usize = 300;

/// Most answers in one form. A page cannot have more fields that give one.
pub const ANSWERS_MAX: usize = 2000;
/// Most answers in one form to the same secret question.
pub const REPEATS_MAX: usize = 10;

/// What is stored of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handling {
    /// The answer.
    Keep,
    /// That it was filled in.
    RecordOnly,
    /// The value, for the review.
    Username,
    /// The value, locked for reviewers.
    Password,
    /// A password that nobody wants: only what [`crate::masked`] leaves of it.
    MaskedPassword,
    /// That a code was given.
    OneTimeCode,
}

impl Handling {
    pub fn keeps_value(self) -> bool {
        !matches!(self, Self::RecordOnly | Self::OneTimeCode)
    }

    pub fn is_password(self) -> bool {
        matches!(self, Self::Password | Self::MaskedPassword)
    }

    /// Rules may only ask whether something was typed.
    pub fn is_secret(self) -> bool {
        self.is_password() || self == Self::OneTimeCode
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "WrittenField")]
pub struct Field {
    /// As in the form.
    pub name: String,
    pub handling: Handling,
}

/// States from before protocol 2 have only names. An updated agent goes on with the one it has.
#[derive(Deserialize)]
#[serde(untagged)]
enum WrittenField {
    Name(String),
    Whole { name: String, handling: Handling },
}

impl From<WrittenField> for Field {
    fn from(f: WrittenField) -> Self {
        let (name, handling) = match f {
            WrittenField::Name(name) => (name, Handling::Keep),
            WrittenField::Whole { name, handling } => (name, handling),
        };
        Self { name, handling }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", content = "value", rename_all = "snake_case")]
pub enum Test {
    Empty,
    NotEmpty,
    Equals(String),
    Contains(String),
    /// A regular expression.
    Matches(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Then {
    GoTo {
        stage: Uuid,
    },
    /// Shows the same page with this message.
    AskAgain {
        message: String,
    },
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub field: String,
    pub test: Test,
    pub then: Then,
}

/// A page as far as the way through the pages is concerned.
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    pub id: Uuid,
    pub rules: &'a [Rule],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    Stage(Uuid),
    /// The same page with this message.
    AskAgain(&'a str),
    /// The end is somewhere else.
    Redirect(&'a str),
}

fn pattern(text: &str) -> Option<Regex> {
    RegexBuilder::new(text)
        .size_limit(PATTERN_SIZE)
        .build()
        .ok()
}

impl Test {
    /// Whether the answers to one question fit; checkboxes give several.
    fn fits<'a>(&self, mut answers: impl Iterator<Item = &'a str>) -> bool {
        let plain = |text: &str| text.trim().to_lowercase();
        match self {
            Self::Empty => answers.all(|a| a.trim().is_empty()),
            Self::NotEmpty => answers.any(|a| !a.trim().is_empty()),
            Self::Equals(value) => answers.any(|a| plain(a) == plain(value)),
            Self::Contains(value) => answers.any(|a| plain(a).contains(&plain(value))),
            Self::Matches(text) => {
                pattern(text).is_some_and(|p| answers.any(|a| p.is_match(a.trim())))
            }
        }
    }
}

/// Where the form of the page `at` leads. `None` when there is no such page.
pub fn next<'a>(
    steps: &[Step<'a>],
    redirect: Option<&'a str>,
    at: Uuid,
    answers: &[(String, String)],
) -> Option<Next<'a>> {
    let number = steps.iter().position(|s| s.id == at)?;
    let end = || match redirect {
        Some(url) => Next::Redirect(url),
        None => Next::Stage(steps[steps.len() - 1].id),
    };
    for rule in steps[number].rules {
        let given = answers.iter().filter(|(name, _)| *name == rule.field);
        if !rule.test.fits(given.map(|(_, value)| value.as_str())) {
            continue;
        }
        match &rule.then {
            Then::GoTo { stage } if steps.iter().any(|s| s.id == *stage) => {
                return Some(Next::Stage(*stage));
            }
            // The page is gone; the next rule may help.
            Then::GoTo { .. } => {}
            Then::AskAgain { message } => return Some(Next::AskAgain(message)),
            Then::Finish => return Some(end()),
        }
    }
    Some(
        steps
            .get(number + 1)
            .map_or_else(end, |s| Next::Stage(s.id)),
    )
}

/// How people get to a page, and on from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Way {
    /// Somebody can get here from the first page.
    pub reached: bool,
    /// Its form can lead to the next page, or behind the last one, without a rule.
    pub leads_on: bool,
}

/// The ways through these pages. `forms` says which of them have a form to send. With `redirect` the
/// end is somewhere else.
pub fn ways(steps: &[Step<'_>], forms: &[bool], redirect: Option<&str>) -> Vec<Way> {
    let mut ways = vec![Way::default(); steps.len()];
    let place = |id: Uuid| steps.iter().position(|s| s.id == id);
    let mut open = Vec::from_iter((!steps.is_empty()).then_some(0));
    let mut to: Vec<Vec<usize>> = Vec::new();
    for (number, step) in steps.iter().enumerate() {
        let mut to_here = Vec::new();
        let mut on = forms.get(number).is_some_and(|form| *form);
        // Fields for which one half of the answers leads elsewhere already.
        let (mut empty, mut filled) = (HashSet::new(), HashSet::new());
        for rule in step.rules {
            if !on {
                break;
            }
            match &rule.then {
                Then::GoTo { stage } => match place(*stage) {
                    Some(page) => to_here.push(page),
                    None => continue,
                },
                Then::AskAgain { .. } => {}
                Then::Finish if redirect.is_some() => {}
                Then::Finish => to_here.push(steps.len() - 1),
            }
            match rule.test {
                Test::Empty => empty.insert(&rule.field),
                Test::NotEmpty => filled.insert(&rule.field),
                _ => false,
            };
            on = !(empty.contains(&rule.field) && filled.contains(&rule.field));
        }
        ways[number].leads_on = on;
        if on && number + 1 < steps.len() {
            to_here.push(number + 1);
        }
        to.push(to_here);
    }
    while let Some(page) = open.pop() {
        if !std::mem::replace(&mut ways[page].reached, true) {
            open.extend(&to[page]);
        }
    }
    ways
}

/// The answers that a page with these fields can have asked for. Whoever writes a form of their own
/// can send anything, and any of it as often as they like.
pub fn asked_for(fields: &[Field], answers: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut secrets: HashMap<&str, usize> = HashMap::new();
    let fits = |(name, _): &(String, String)| {
        let Some(field) = fields.iter().find(|f| f.name == *name) else {
            return false;
        };
        if !field.handling.is_secret() {
            return true;
        }
        let count = secrets.entry(&field.name).or_default();
        *count += 1;
        *count <= REPEATS_MAX
    };
    answers.into_iter().filter(fits).take(ANSWERS_MAX).collect()
}

/// What is written down of the answers: the value where it is kept, else that something was
/// typed. Without `values` never a value. Unknown fields are left out.
pub fn kept(
    fields: &[Field],
    answers: &[(String, String)],
    values: bool,
) -> Vec<(String, Option<String>)> {
    let kept = answers.iter().filter_map(|(name, value)| {
        let field = fields.iter().find(|f| f.name == *name)?;
        if field.handling.keeps_value() && values {
            let value = match field.handling {
                Handling::MaskedPassword => mask(value),
                _ => value.clone(),
            };
            return Some((name.clone(), Some(value)));
        }
        (!value.trim().is_empty()).then(|| (name.clone(), None))
    });
    kept.collect()
}

/// Why a rule cannot work, for the person who writes it.
pub fn problem(rule: &Rule, fields: &[Field], stages: &[Uuid]) -> Option<String> {
    let name = &rule.field;
    let Some(field) = fields.iter().find(|f| f.name == *name) else {
        return Some(format!("The page has no field “{name}”."));
    };
    let value = match &rule.test {
        Test::Empty | Test::NotEmpty => None,
        Test::Equals(v) | Test::Contains(v) | Test::Matches(v) => Some(v),
    };
    if value.is_some() && field.handling.is_secret() {
        return Some(format!(
            "“{name}” is secret: a rule can only ask whether it was filled in."
        ));
    }
    if value.is_some_and(|v| v.trim().is_empty()) {
        return Some(format!("Enter a value to compare “{name}” with."));
    }
    if let Test::Matches(text) = &rule.test {
        if text.chars().count() > PATTERN_MAX {
            return Some(format!("A pattern has up to {PATTERN_MAX} characters."));
        }
        if pattern(text).is_none() {
            return Some(format!("“{text}” is not a pattern that can be used."));
        }
    }
    match &rule.then {
        Then::GoTo { stage } if !stages.contains(stage) => {
            Some("The page that it leads to does not exist.".into())
        }
        Then::AskAgain { message } if message.trim().is_empty() => {
            Some("Enter the message that people see when the page asks again.".into())
        }
        Then::AskAgain { message } if message.chars().count() > MESSAGE_MAX => {
            Some(format!("A message has up to {MESSAGE_MAX} characters."))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(field: &str, test: Test, then: Then) -> Rule {
        Rule {
            field: field.into(),
            test,
            then,
        }
    }

    fn again(message: &str) -> Then {
        Then::AskAgain {
            message: message.into(),
        }
    }

    fn answers(list: &[(&str, &str)]) -> Vec<(String, String)> {
        let list = list.iter();
        list.map(|(n, v)| (n.to_string(), v.to_string())).collect()
    }

    /// Whether the test fits these answers to the field `f`.
    fn fits(test: Test, values: &[&str]) -> bool {
        let id = Uuid::new_v4();
        let rules = [rule("f", test, again("fits"))];
        let steps = [Step { id, rules: &rules }];
        let list: Vec<_> = values.iter().map(|v| ("f", *v)).collect();
        next(&steps, None, id, &answers(&list)) == Some(Next::AskAgain("fits"))
    }

    #[test]
    fn the_first_rule_that_fits_counts() {
        let [a, b, c] = [(); 3].map(|()| Uuid::new_v4());
        let rules = [
            rule("vpn", Test::Equals("no".into()), Then::GoTo { stage: c }),
            rule("vpn", Test::NotEmpty, again("later")),
        ];
        let steps = [(a, &rules[..]), (b, &[]), (c, &[])].map(|(id, rules)| Step { id, rules });
        let go = |at, given: &[(&str, &str)]| next(&steps, None, at, &answers(given));
        assert_eq!(go(a, &[("vpn", "no")]), Some(Next::Stage(c)));
        assert_eq!(go(a, &[("vpn", "yes")]), Some(Next::AskAgain("later")));
        assert_eq!(go(a, &[]), Some(Next::Stage(b)));
        assert_eq!(go(b, &[]), Some(Next::Stage(c)));
        assert_eq!(go(c, &[]), Some(Next::Stage(c)));
        let to = Some("https://acme.com");
        assert_eq!(
            next(&steps, to, c, &[]),
            Some(Next::Redirect("https://acme.com"))
        );
        assert_eq!(next(&steps, to, b, &[]), Some(Next::Stage(c)));
        assert_eq!(go(Uuid::new_v4(), &[]), None);
    }

    #[test]
    fn finish_leads_to_the_end() {
        let [a, b, c] = [(); 3].map(|()| Uuid::new_v4());
        let rules = [rule("x", Test::Empty, Then::Finish)];
        let steps = [(a, &rules[..]), (b, &[]), (c, &[])].map(|(id, rules)| Step { id, rules });
        assert_eq!(next(&steps, None, a, &[]), Some(Next::Stage(c)));
        let to = Some("https://acme.com");
        assert_eq!(
            next(&steps, to, a, &[]),
            Some(Next::Redirect("https://acme.com"))
        );
    }

    #[test]
    fn pages_that_nobody_gets_to_are_known() {
        let [a, b, c, d] = [(); 4].map(|()| Uuid::new_v4());
        let to = |stage| Then::GoTo { stage };
        let to_end = |rules: [Vec<Rule>; 4], forms: [bool; 4], redirect: Option<&str>| {
            let ids = [a, b, c, d].into_iter().zip(&rules);
            let steps: Vec<_> = ids.map(|(id, rules)| Step { id, rules }).collect();
            let ways = ways(&steps, &forms, redirect);
            let marks = |of: fn(&Way) -> bool| -> String {
                let marks = ways.iter().map(|w| if of(w) { 'x' } else { '-' });
                marks.collect()
            };
            (marks(|w| w.reached), marks(|w| w.leads_on))
        };
        let look = |rules, forms| to_end(rules, forms, None);
        let none = || [const { Vec::new() }; 4];
        let all = |reached: &str, leads_on: &str| (reached.to_string(), leads_on.to_string());
        assert_eq!(look(none(), [true; 4]), all("xxxx", "xxxx"));
        // Without a form nobody gets on, whatever its rules say.
        let mut rules = none();
        rules[1] = vec![rule("x", Test::Empty, to(d))];
        assert_eq!(
            look(rules.clone(), [true, false, true, true]),
            all("xx--", "x-xx")
        );
        assert_eq!(look(rules, [true; 4]), all("xxxx", "xxxx"));
        // Whoever fills it in and whoever does not go somewhere else.
        let both = |first, second| {
            let mut rules = none();
            rules[1] = vec![
                rule("x", Test::Equals("1".into()), again("no")),
                rule("x", Test::NotEmpty, first),
                rule("x", Test::Empty, second),
                // Nobody is left for this one.
                rule("y", Test::Empty, to(c)),
            ];
            look(rules, [true; 4])
        };
        assert_eq!(both(to(d), to(a)), all("xx-x", "x-xx"));
        assert_eq!(both(to(d), again("x")), all("xx-x", "x-xx"));
        // Without an address the end is the last page.
        assert_eq!(both(Then::Finish, Then::Finish), all("xx-x", "x-xx"));
        // With one nobody sees that page any more who finishes before it.
        let mut rules = none();
        rules[1] = vec![
            rule("x", Test::Empty, again("no")),
            rule("x", Test::NotEmpty, Then::Finish),
        ];
        let address = Some("https://www.example.com/");
        assert_eq!(
            to_end(rules.clone(), [true; 4], address),
            all("xx--", "x-xx")
        );
        assert_eq!(look(rules, [true; 4]), all("xx-x", "x-xx"));
        assert_eq!(to_end(none(), [true; 4], address), all("xxxx", "xxxx"));
        // A rule to a page that is gone does nothing.
        assert_eq!(both(to(Uuid::new_v4()), to(d)), all("xxxx", "xxxx"));
        // Two fields say nothing about each other.
        let mut rules = none();
        rules[0] = vec![
            rule("x", Test::Empty, to(d)),
            rule("y", Test::NotEmpty, to(d)),
        ];
        assert_eq!(look(rules, [true; 4]), all("xxxx", "xxxx"));
        // Only a page that nobody gets to leads to the third one.
        let mut rules = none();
        rules[0] = vec![
            rule("x", Test::Empty, to(d)),
            rule("x", Test::NotEmpty, to(d)),
        ];
        assert_eq!(look(rules, [true; 4]), all("x--x", "-xxx"));
        assert_eq!(ways(&[], &[], None), []);
    }

    #[test]
    fn answers_are_compared_as_people_mean_them() {
        assert!(fits(Test::Equals("Tak".into()), &[" tak "]));
        assert!(fits(Test::Equals("ŻÓŁW".into()), &["żółw"]));
        assert!(!fits(Test::Equals("Tak".into()), &["takk"]));
        assert!(fits(Test::Equals("b".into()), &["a", "b"]));
        assert!(fits(Test::Contains("Acme".into()), &["work at ACME."]));
        assert!(!fits(Test::Contains("Acme".into()), &[]));
        for nothing in [&[][..], &[""], &["  "], &["", " "]] {
            assert!(fits(Test::Empty, nothing) && !fits(Test::NotEmpty, nothing));
        }
        assert!(fits(Test::NotEmpty, &["", "x"]) && !fits(Test::Empty, &["", "x"]));
        assert!(fits(Test::Matches("^PL[0-9]+$".into()), &["PL123 "]));
        assert!(!fits(Test::Matches("^PL[0-9]+$".into()), &["pl123"]));
        assert!(fits(Test::Matches("(?i)^pl".into()), &["PL1"]));
        assert!(!fits(Test::Matches("(".into()), &["("]));
    }

    #[test]
    fn secrets_are_only_tested_for_being_there() {
        let text = || "x".to_string();
        let all = [
            Handling::Password,
            Handling::MaskedPassword,
            Handling::OneTimeCode,
        ];
        for handling in all {
            let fields = [Field {
                name: "f".into(),
                handling,
            }];
            let check = |test| problem(&rule("f", test, Then::Finish), &fields, &[]);
            for refused in [
                Test::Equals(text()),
                Test::Contains(text()),
                Test::Matches(text()),
            ] {
                let said = check(refused).unwrap();
                assert!(said.contains("filled in"), "{said}");
            }
            assert_eq!(check(Test::Empty), None);
            assert_eq!(check(Test::NotEmpty), None);
        }
    }

    #[test]
    fn a_password_that_nobody_wants_is_not_written_down() {
        let fields = [Field {
            name: "password".into(),
            handling: Handling::MaskedPassword,
        }];
        let typed = ["Summer2024!", "S***!***11", "abc", ""].map(|p| ("password", p));
        let written: Vec<Option<String>> = kept(&fields, &answers(&typed), true)
            .into_iter()
            .map(|(_, value)| value)
            .collect();
        let expected = ["S***!***11", "S***!***11", "******3", ""];
        assert_eq!(written, expected.map(|p| Some(p.to_string())));
        // Of somebody who only tries the pages out.
        let none = kept(&fields, &answers(&typed[..1]), false);
        assert_eq!(none, [("password".to_string(), None)]);
        let name = serde_json::to_value(Handling::MaskedPassword).unwrap();
        assert_eq!(name, "masked_password");
    }

    #[test]
    fn rules_that_cannot_work_are_named() {
        let fields = [Field {
            name: "f".into(),
            handling: Handling::Keep,
        }];
        let stage = Uuid::new_v4();
        let check = |field: &str, test, then| problem(&rule(field, test, then), &fields, &[stage]);
        let finish = |test| check("f", test, Then::Finish);
        for (said, part) in [
            (check("g", Test::Empty, Then::Finish), "“g”"),
            (
                check(
                    "f",
                    Test::Empty,
                    Then::GoTo {
                        stage: Uuid::new_v4(),
                    },
                ),
                "page",
            ),
            (check("f", Test::Empty, again(" ")), "message"),
            (check("f", Test::Empty, again(&"x".repeat(301))), "300"),
            (finish(Test::Matches("(".into())), "pattern"),
            (finish(Test::Matches("x".repeat(201))), "200"),
            (finish(Test::Equals(" ".into())), "value"),
            (finish(Test::Contains(String::new())), "value"),
        ] {
            let said = said.expect(part);
            assert!(said.contains(part), "{said} lacks {part}");
        }
        assert_eq!(check("f", Test::Empty, Then::GoTo { stage }), None);
        assert_eq!(check("f", Test::Empty, again(&"ż".repeat(300))), None);
        for usual in [
            r"^[\w.+-]+@(acme|example)\.(com|pl)$",
            r"^\d{6}$",
            r"(?i)^(anna|jan)\.\w+$",
        ] {
            assert_eq!(finish(Test::Matches(usual.into())), None, "{usual}");
        }
        assert!(finish(Test::Matches(r"(\w{100}){100}".into())).is_some());
    }

    #[test]
    fn a_rule_reads_well_as_json() {
        let text = r#"{"field":"vpn","test":{"is":"equals","value":"no"},"then":{"do":"ask_again","message":"Sure?"}}"#;
        let expected = rule("vpn", Test::Equals("no".into()), again("Sure?"));
        assert_eq!(serde_json::from_str::<Rule>(text).unwrap(), expected);
        assert_eq!(serde_json::to_string(&expected).unwrap(), text);
        let short = r#"{"field":"vpn","test":{"is":"empty"},"then":{"do":"finish"}}"#;
        let expected = rule("vpn", Test::Empty, Then::Finish);
        assert_eq!(serde_json::from_str::<Rule>(short).unwrap(), expected);
    }
}
