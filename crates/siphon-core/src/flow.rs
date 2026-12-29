//! What a scenario does, in words.

use siphon_protocol::rules::{About, Handling, Known, Rule, Test};

use crate::axiom::language::Language;
use crate::pages::StageField;

/// "“HR”, “IT” or “Sales”". The end of a long list is only counted.
fn any_of(values: &[String], language: Language) -> String {
    let shown = if values.len() > 5 { 4 } else { 5 };
    let quoted = values.iter().take(shown).map(|v| quote(v, language));
    let mut quoted: Vec<String> = quoted.collect();
    let left = values.len() - quoted.len();
    if left > 0 {
        quoted.push(match language {
            Language::English => format!("{left} more"),
            Language::Polish => language.some(left, ["inny", "inne", "innych"]),
        });
    }
    let or = match language {
        Language::English => "or",
        Language::Polish => "lub",
    };
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} {or} {last}", first.join(", ")),
        None => String::new(),
    }
}

pub(crate) fn quote(text: &str, language: Language) -> String {
    match language {
        Language::English => format!("“{text}”"),
        Language::Polish => format!("„{text}”"),
    }
}

/// When a rule fits, without what it looks at: "is “HR” or “IT”".
pub(crate) fn test_of(test: &Test, language: Language) -> String {
    let english = language == Language::English;
    let quoted = |text: &str| quote(text, language);
    match test {
        Test::Empty => if english { "is empty" } else { "jest puste" }.into(),
        Test::NotEmpty => if english {
            "is filled in"
        } else {
            "jest wypełnione"
        }
        .into(),
        Test::Equals(v) => format!("{} {}", if english { "is" } else { "to" }, quoted(v)),
        Test::Contains(v) => {
            let contains = if english { "contains" } else { "zawiera" };
            format!("{contains} {}", quoted(v))
        }
        Test::Matches(v) => {
            let matches = if english { "matches" } else { "pasuje do" };
            format!("{matches} {}", quoted(v))
        }
        Test::OneOf(all) => {
            format!(
                "{} {}",
                if english { "is" } else { "to" },
                any_of(all, language)
            )
        }
    }
}

/// When a rule fits, without a value that could be the user name of somebody: "“VPN” is “no”".
pub(crate) fn rule_of(rule: &Rule, fields: &[StageField], language: Language) -> String {
    let english = language == Language::English;
    let field = match &rule.about {
        About::Person { person } => {
            let name = match person {
                Known::Department if english => "Department",
                Known::Department => "Dział",
                Known::Position if english => "Position",
                Known::Position => "Stanowisko",
            };
            return format!("{name} {}", test_of(&rule.test, language));
        }
        About::Field { field } => field,
    };
    let known = fields.iter().find(|f| f.name == *field);
    let label = quote(known.map_or(field, |f| &f.label), language);
    let hidden = || "…".to_string();
    let test = match &rule.test {
        test if known.is_none_or(|f| f.handling == Handling::Username) => match test {
            Test::Equals(_) => Test::Equals(hidden()),
            Test::Contains(_) => Test::Contains(hidden()),
            Test::Matches(_) => Test::Matches(hidden()),
            test => test.clone(),
        },
        test => test.clone(),
    };
    format!("{label} {}", test_of(&test, language))
}

/// What a page asks for: "Username, password, 2 more fields".
pub(crate) fn asks(fields: &[StageField], language: Language) -> String {
    let english = language == Language::English;
    let known = [
        (Handling::Username, "username", "nazwa użytkownika"),
        (Handling::Password, "password", "hasło"),
        (
            Handling::MaskedPassword,
            "password (not collected)",
            "hasło (niezbierane)",
        ),
        (Handling::OneTimeCode, "one-time code", "kod jednorazowy"),
    ];
    let there = known
        .iter()
        .filter(|(h, _, _)| fields.iter().any(|f| f.handling == *h));
    let named = there.map(|(_, one, other)| if english { *one } else { *other });
    let mut all: Vec<String> = named.map(String::from).collect();
    let is_other = |f: &&StageField| !known.iter().any(|(h, _, _)| *h == f.handling);
    let others = fields.iter().filter(is_other).count();
    if others > 0 {
        let forms = match (language, all.is_empty()) {
            (Language::English, true) => ["field", "fields", "fields"],
            (Language::English, false) => ["more field", "more fields", "more fields"],
            (Language::Polish, true) => ["pole", "pola", "pól"],
            (Language::Polish, false) => ["inne pole", "inne pola", "innych pól"],
        };
        all.push(language.some(others, forms));
    }
    let all = all.join(", ");
    let mut letters = all.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// What is stored of an answer.
pub(crate) fn kept(handling: Handling, language: Language) -> &'static str {
    let (english, polish) = match handling {
        Handling::Keep => ("The answer", "Odpowiedź"),
        Handling::RecordOnly => (
            "Only that it was filled in",
            "Tylko informacja, że pole wypełniono",
        ),
        Handling::Username => ("The username", "Nazwa użytkownika"),
        Handling::Password => ("The password, encrypted", "Hasło, zaszyfrowane"),
        Handling::MaskedPassword => (
            "Only the first and the last character of the password, and its length",
            "Tylko pierwszy i ostatni znak hasła oraz jego długość",
        ),
        Handling::OneTimeCode => (
            "Only that a code was entered",
            "Tylko informacja, że podano kod",
        ),
    };
    match language {
        Language::English => english,
        Language::Polish => polish,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_said_in_both_languages() {
        let of = |names: &[&str]| Test::OneOf(names.iter().map(ToString::to_string).collect());
        for (test, english, polish) in [
            (Test::Empty, "is empty", "jest puste"),
            (Test::Equals("no".into()), "is “no”", "to „no”"),
            (
                Test::Contains("Director".into()),
                "contains “Director”",
                "zawiera „Director”",
            ),
            (of(&["HR"]), "is “HR”", "to „HR”"),
            (of(&["HR", "IT"]), "is “HR” or “IT”", "to „HR” lub „IT”"),
            (
                of(&["HR", "IT", "Sales"]),
                "is “HR”, “IT” or “Sales”",
                "to „HR”, „IT” lub „Sales”",
            ),
            (
                of(&["A", "B", "C", "D", "E"]),
                "is “A”, “B”, “C”, “D” or “E”",
                "to „A”, „B”, „C”, „D” lub „E”",
            ),
            // The end of a long list is only counted.
            (
                of(&["A", "B", "C", "D", "E", "F"]),
                "is “A”, “B”, “C”, “D” or 2 more",
                "to „A”, „B”, „C”, „D” lub 2 inne",
            ),
            (
                of(&["A", "B", "C", "D", "E", "F", "G", "H", "I"]),
                "is “A”, “B”, “C”, “D” or 5 more",
                "to „A”, „B”, „C”, „D” lub 5 innych",
            ),
        ] {
            assert_eq!(test_of(&test, Language::English), english);
            assert_eq!(test_of(&test, Language::Polish), polish);
        }
    }

    #[test]
    fn a_page_says_what_it_asks_for() {
        use Handling::{Keep, OneTimeCode, Password, RecordOnly, Username};
        for (handlings, english, polish) in [
            (&[][..], "", ""),
            (&[Keep], "1 field", "1 pole"),
            (&[Keep, RecordOnly], "2 fields", "2 pola"),
            (
                &[Password, Username],
                "Username, password",
                "Nazwa użytkownika, hasło",
            ),
            (
                &[OneTimeCode, Keep],
                "One-time code, 1 more field",
                "Kod jednorazowy, 1 inne pole",
            ),
        ] {
            let field = |handling: &Handling| StageField {
                name: "a".into(),
                label: "A".into(),
                handling: *handling,
            };
            let fields: Vec<StageField> = handlings.iter().map(field).collect();
            assert_eq!(asks(&fields, Language::English), english);
            assert_eq!(asks(&fields, Language::Polish), polish);
        }
    }
}
