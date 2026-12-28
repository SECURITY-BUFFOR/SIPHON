//! What becomes of the answers in a form, and which page follows. The agent decides with it for
//! people, the server for the preview.

use std::collections::{BTreeMap, HashMap, HashSet};

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::masked::mask;
use crate::text::same_name;

/// Longest pattern, in characters.
pub const PATTERN_MAX: usize = 200;
/// Largest size of a pattern in memory, so that nobody can write one that needs all of it.
const PATTERN_SIZE: usize = 256 * 1024;
/// Longest message of a rule, in characters.
pub const MESSAGE_MAX: usize = 300;
/// Most departments or positions in one rule.
pub const VALUES_MAX: usize = 100;
/// Longest one, in characters.
pub const VALUE_MAX: usize = 200;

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
    /// For what is known of a person.
    OneOf(Vec<String>),
}

/// What the list of people says about somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Known {
    Department,
    Position,
}

impl Known {
    /// As in [`crate::text::PERSON`].
    pub fn name(self) -> &'static str {
        match self {
            Self::Department => "department",
            Self::Position => "position",
        }
    }
}

/// What a rule looks at.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum About {
    /// The answers to a question, by its name in the form.
    Field {
        field: String,
    },
    Person {
        person: Known,
    },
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
    #[serde(flatten)]
    pub about: About,
    pub test: Test,
    pub then: Then,
}

impl Rule {
    /// What must be known of people to follow it.
    pub fn person(&self) -> Option<Known> {
        match self.about {
            About::Person { person } => Some(person),
            About::Field { .. } => None,
        }
    }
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
            Self::OneOf(values) => {
                answers.any(|a| values.iter().any(|v| same_name(a) == same_name(v)))
            }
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

impl Rule {
    /// Whether it fits somebody of whom this is known. Never for a rule about a field.
    pub fn fits_person(&self, value: Option<&String>) -> bool {
        let value = value.map(String::as_str);
        self.person().is_some() && self.test.fits(value.into_iter())
    }
}

/// Where the form of the page `at` leads somebody of whom `person` is known, by the names in
/// [`crate::text::PERSON`]. `None` when there is no such page.
pub fn next<'a>(
    steps: &[Step<'a>],
    redirect: Option<&'a str>,
    at: Uuid,
    answers: &[(String, String)],
    person: &BTreeMap<String, String>,
) -> Option<Next<'a>> {
    let number = steps.iter().position(|s| s.id == at)?;
    let end = || match redirect {
        Some(url) => Next::Redirect(url),
        None => Next::Stage(steps[steps.len() - 1].id),
    };
    for rule in steps[number].rules {
        let fits = match &rule.about {
            About::Field { field } => {
                let given = answers.iter().filter(|(name, _)| name == field);
                rule.test.fits(given.map(|(_, value)| value.as_str()))
            }
            About::Person { person: known } => rule.fits_person(person.get(known.name())),
        };
        if !fits {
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
        // What one half of the people says, or is, when it leads them elsewhere already.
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
                Test::Empty => empty.insert(&rule.about),
                Test::NotEmpty => filled.insert(&rule.about),
                _ => false,
            };
            on = !(empty.contains(&rule.about) && filled.contains(&rule.about));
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
    let of_test = match &rule.about {
        About::Field { field } => problem_with_field(field, &rule.test, fields),
        About::Person { person } => problem_with_person(*person, &rule.test),
    };
    if of_test.is_some() {
        return of_test;
    }
    match &rule.then {
        Then::GoTo { stage } if !stages.contains(stage) => {
            Some("The page that it leads to does not exist.".into())
        }
        Then::AskAgain { .. } if rule.person().is_some() => Some(
            "A rule about people cannot ask again: they would never get on. Lead them to a page \
             instead."
                .into(),
        ),
        Then::AskAgain { message } if message.trim().is_empty() => {
            Some("Enter the message that people see when the page asks again.".into())
        }
        Then::AskAgain { message } if message.chars().count() > MESSAGE_MAX => {
            Some(format!("A message has up to {MESSAGE_MAX} characters."))
        }
        _ => None,
    }
}

fn problem_with_person(person: Known, test: &Test) -> Option<String> {
    let name = person.name();
    let values = match test {
        Test::Empty | Test::NotEmpty => return None,
        Test::OneOf(values) => values.as_slice(),
        Test::Contains(value) => std::slice::from_ref(value),
        Test::Equals(_) | Test::Matches(_) => {
            return Some(format!(
                "A rule about the {name} can only say which ones it is for, or what is in its name."
            ));
        }
    };
    if values.is_empty() || values.iter().any(|v| v.trim().is_empty()) {
        return Some(format!("Say for which {name} the rule is."));
    }
    if values.len() > VALUES_MAX {
        return Some(format!("A rule is for up to {VALUES_MAX} {name}s."));
    }
    let is_long = |v: &String| v.chars().count() > VALUE_MAX;
    let long = values.iter().any(is_long);
    long.then(|| format!("The name of a {name} has up to {VALUE_MAX} characters."))
}

fn problem_with_field(name: &str, test: &Test, fields: &[Field]) -> Option<String> {
    let Some(field) = fields.iter().find(|f| f.name == name) else {
        return Some(format!("The page has no field “{name}”."));
    };
    let value = match test {
        Test::Empty | Test::NotEmpty => None,
        Test::Equals(v) | Test::Contains(v) | Test::Matches(v) => Some(v),
        Test::OneOf(_) => {
            return Some(format!("“{name}” can only be compared with one value."));
        }
    };
    if value.is_some() && field.handling.is_secret() {
        return Some(format!(
            "“{name}” is secret: a rule can only ask whether it was filled in."
        ));
    }
    if value.is_some_and(|v| v.trim().is_empty()) {
        return Some(format!("Enter a value to compare “{name}” with."));
    }
    if let Test::Matches(text) = test {
        if text.chars().count() > PATTERN_MAX {
            return Some(format!("A pattern has up to {PATTERN_MAX} characters."));
        }
        if pattern(text).is_none() {
            return Some(format!("“{text}” is not a pattern that can be used."));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(field: &str, test: Test, then: Then) -> Rule {
        Rule {
            about: About::Field {
                field: field.into(),
            },
            test,
            then,
        }
    }

    fn of_person(person: Known, test: Test, then: Then) -> Rule {
        let about = About::Person { person };
        Rule { about, test, then }
    }

    fn one_of(values: &[&str]) -> Test {
        Test::OneOf(values.iter().map(|v| v.to_string()).collect())
    }

    /// The way on for somebody of whom only this is known.
    fn next<'a>(
        steps: &[Step<'a>],
        redirect: Option<&'a str>,
        at: Uuid,
        answers: &[(String, String)],
    ) -> Option<Next<'a>> {
        super::next(steps, redirect, at, answers, &BTreeMap::new())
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

    /// Whether a rule about this fits a person with these values.
    fn fits_person(person: Known, test: Test, values: &[(&str, &str)]) -> bool {
        let [a, b] = [(); 2].map(|()| Uuid::new_v4());
        let rules = [of_person(person, test, Then::GoTo { stage: a })];
        let steps = [(a, &rules[..]), (b, &[])].map(|(id, rules)| Step { id, rules });
        let values = values.iter();
        let values = values
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        super::next(&steps, None, a, &[], &values) == Some(Next::Stage(a))
    }

    #[test]
    fn departments_and_positions_decide_on_the_way() {
        use Known::{Department, Position};
        let hr = &[("department", "HR"), ("position", "HR Director")][..];
        let it = &[("department", " it  security "), ("position", "")][..];
        assert!(fits_person(Department, one_of(&["Sales", "hr"]), hr));
        assert!(!fits_person(Department, one_of(&["Sales", "hr"]), it));
        assert!(!fits_person(Department, one_of(&["Sales", "hr"]), &[]));
        // As in the results, where these are one department.
        assert!(fits_person(Department, one_of(&["IT Security"]), it));
        // "HR" is not a part of a word somewhere, but the whole department.
        assert!(!fits_person(Position, one_of(&["Director"]), hr));
        assert!(fits_person(Position, Test::Contains("director".into()), hr));
        assert!(!fits_person(
            Position,
            Test::Contains("director".into()),
            it
        ));
        assert!(fits_person(Position, Test::Empty, it) && fits_person(Position, Test::Empty, &[]));
        assert!(!fits_person(Position, Test::Empty, hr));
        assert!(fits_person(Position, Test::NotEmpty, hr));
        assert!(!fits_person(Position, Test::NotEmpty, it));
        // What somebody types into a field of that name does not count.
        let id = Uuid::new_v4();
        let rules = [of_person(Department, one_of(&["HR"]), Then::Finish)];
        let steps = [(id, &rules[..]), (Uuid::new_v4(), &[])];
        let steps = steps.map(|(id, rules)| Step { id, rules });
        let to = Some("https://acme.com");
        let typed = answers(&[("department", "HR")]);
        assert_eq!(next(&steps, to, id, &typed), Some(Next::Stage(steps[1].id)));
    }

    #[test]
    fn rules_about_people_that_cannot_work_are_named() {
        let stage = Uuid::new_v4();
        let fields = [Field {
            name: "f".into(),
            handling: Handling::Keep,
        }];
        let to = || Then::GoTo { stage };
        let about = |test, then| of_person(Known::Department, test, then);
        let many: Vec<String> = (0..=VALUES_MAX).map(|n| n.to_string()).collect();
        for (rule, part) in [
            (about(one_of(&[]), to()), "department"),
            (about(one_of(&["HR", " "]), to()), "department"),
            (about(Test::OneOf(many), to()), "100"),
            (about(one_of(&["x".repeat(201).as_str()]), to()), "200"),
            (about(Test::Contains(" ".into()), to()), "department"),
            (about(Test::Equals("HR".into()), to()), "department"),
            (about(Test::Matches("HR".into()), to()), "department"),
            // It would never let them go on.
            (about(one_of(&["HR"]), again("No")), "ask again"),
            (rule("f", one_of(&["x"]), to()), "“f”"),
        ] {
            let said = problem(&rule, &fields, &[stage]).expect(part);
            assert!(said.contains(part), "{said} lacks {part}");
        }
        for test in [
            one_of(&["HR", "IT"]),
            Test::Contains("Dir".into()),
            Test::Empty,
            Test::NotEmpty,
        ] {
            assert_eq!(problem(&about(test.clone(), to()), &[], &[stage]), None);
            assert_eq!(problem(&about(test, Then::Finish), &[], &[stage]), None);
        }
    }

    #[test]
    fn a_rule_about_people_leaves_the_way_on_open() {
        let [a, b, c] = [(); 3].map(|()| Uuid::new_v4());
        let to = |stage| Then::GoTo { stage };
        let about = |person, test, then| of_person(person, test, then);
        let look = |rules: &[Rule]| {
            let steps = [(a, rules), (b, &[]), (c, &[])].map(|(id, rules)| Step { id, rules });
            ways(&steps, &[true; 3], None)
        };
        let ways = look(&[about(Known::Department, one_of(&["HR"]), to(c))]);
        assert!(ways.iter().all(|w| w.reached) && ways[0].leads_on);
        // Those with a department and those without one are all.
        let ways = look(&[
            about(Known::Department, Test::Empty, to(c)),
            about(Known::Department, Test::NotEmpty, to(c)),
        ]);
        assert!(!ways[0].leads_on && !ways[1].reached);
        let ways = look(&[
            about(Known::Department, Test::Empty, to(c)),
            about(Known::Position, Test::NotEmpty, to(c)),
        ]);
        assert!(ways[0].leads_on && ways[1].reached);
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
        let person = r#"{"person":"department","test":{"is":"one_of","value":["HR","IT"]},"then":{"do":"finish"}}"#;
        let expected = of_person(Known::Department, one_of(&["HR", "IT"]), Then::Finish);
        assert_eq!(serde_json::from_str::<Rule>(person).unwrap(), expected);
        assert_eq!(serde_json::to_string(&expected).unwrap(), person);
        let nobody = r#"{"person":"shoe_size","test":{"is":"empty"},"then":{"do":"finish"}}"#;
        assert!(serde_json::from_str::<Rule>(nobody).is_err());
    }
}
