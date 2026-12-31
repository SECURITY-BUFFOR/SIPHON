//! What fields of Word and formulas of Excel do.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use siphon_protocol::text;

use super::{check_link, plain, refused, wrong_name};
use crate::ApiError;

/// Fields of Word that load something or start another program.
const FIELDS: [&str; 9] = [
    "DDE",
    "DDEAUTO",
    "INCLUDEPICTURE",
    "INCLUDETEXT",
    "LINK",
    "IMPORT",
    "DATABASE",
    "MACROBUTTON",
    "INCLUDE",
];
/// Stands in a field where another one stands in it. Nobody knows what that one will say.
const NESTED: &str = "{…}";
/// What stands in front of a function of Excel. A part of a longer name is another one.
const BEFORE: &str = r"(?:^|[^A-Z0-9_.]|_XLFN\.|_XLWS\.)";
/// Functions of Excel that load something.
static FUNCTIONS: LazyLock<Regex> = LazyLock::new(|| {
    let names = r"(WEBSERVICE|IMAGE|RTD|CALL|REGISTER\.ID)";
    Regex::new(&format!(r"(?i){BEFORE}{names}\s*\(")).expect("the pattern is right")
});
/// The one that opens an address.
static OPENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i){BEFORE}HYPERLINK\s*\(")).expect("the pattern is right")
});
/// Texts in a formula, and names of sheets in quotation marks.
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'"#).expect("the pattern is right"));

/// The fields of a text while it is read. Each can have others in it, and go on in the next
/// paragraph.
#[derive(Default)]
pub struct Fields {
    done: Vec<String>,
    /// Those that have not ended, and whether it still says what they do. Then comes what they show.
    open: Vec<(String, bool)>,
    /// What stands in no field.
    outside: String,
}

impl Fields {
    /// A field that is an element of its own.
    pub fn add(&mut self, field: String) {
        self.done.push(field);
    }

    /// Goes on with what the last field does.
    pub fn text(&mut self, text: &str) {
        match self.open.last_mut() {
            Some((field, true)) => field.push_str(text),
            _ => self.outside.push_str(text),
        }
    }

    /// The next paragraph.
    pub fn line(&mut self) {
        self.outside.push('\n');
        if let Some((field, true)) = self.open.last_mut() {
            field.push(' ');
        }
    }

    /// Where a field begins or ends, or begins to show something.
    pub fn mark(&mut self, kind: &str) {
        self.outside.push('\n');
        match kind {
            "begin" => self.open.push((String::new(), true)),
            "separate" => {
                if let Some((_, says)) = self.open.last_mut() {
                    *says = false;
                }
            }
            "end" => {
                self.done.extend(self.open.pop().map(|(field, _)| field));
                if let Some((field, true)) = self.open.last_mut() {
                    field.push_str(NESTED);
                }
            }
            _ => {}
        }
    }

    pub fn check(self) -> Result<(), ApiError> {
        let open = self.open.iter().map(|(field, _)| field.as_str());
        let all = self.done.iter().map(String::as_str).chain(open);
        all.chain(self.outside.lines()).try_for_each(check_field)
    }
}

/// A part of a field.
#[derive(Debug, PartialEq, Eq)]
enum Word {
    /// As `\h`.
    Switch(char),
    Quoted(String),
    Bare(String),
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201c}' | '\u{201d}' | '\u{201e}')
}

/// The parts of a field as Word reads them. A quotation mark or a switch ends a word, too.
fn words(field: &str) -> Vec<Word> {
    // These are read as a whole, whatever stands in them.
    let known = text::placeholders(field).into_iter();
    let known = known.filter(|(_, name)| wrong_name(name).is_none());
    let known: Vec<Range<usize>> = known.map(|(place, _)| place).collect();
    let next = |at: usize| field[at..].chars().next();
    let mut words = Vec::new();
    let mut at = 0;
    while let Some(first) = next(at) {
        if first.is_whitespace() {
            at += first.len_utf8();
            continue;
        }
        if first == '\\' && next(at + 1) != Some('\\') {
            let letter = next(at + 1);
            at += 1 + letter.map_or(0, char::len_utf8);
            words.extend(letter.map(|c| Word::Switch(c.to_ascii_lowercase())));
            continue;
        }
        let quoted = is_quote(first);
        if quoted {
            at += first.len_utf8();
        }
        let mut word = String::new();
        while let Some(c) = next(at) {
            if let Some(place) = known.iter().find(|place| place.start == at) {
                word.push_str(&field[place.clone()]);
                at = place.end;
                continue;
            }
            if is_quote(c) {
                at += if quoted { c.len_utf8() } else { 0 };
                break;
            }
            if !quoted && c.is_whitespace() {
                break;
            }
            if c == '\\' {
                // Word writes each of these twice, and one before a quotation mark in a text.
                match next(at + 1) {
                    Some(c) if c == '\\' || quoted && is_quote(c) => {
                        word.push(c);
                        at += 1 + c.len_utf8();
                        continue;
                    }
                    _ if !quoted => break,
                    _ => {}
                }
            }
            word.push(c);
            at += c.len_utf8();
        }
        words.push(match quoted {
            true => Word::Quoted(word),
            false => Word::Bare(word),
        });
    }
    words
}

/// The letters with which a text begins.
fn name_in(text: &str) -> &str {
    let is_in = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let text = text.trim_start_matches(|c| !is_in(c));
    let end = text.find(|c| !is_in(c));
    &text[..end.unwrap_or(text.len())]
}

/// Refuses a field that loads something, or opens something else than a web page.
fn check_field(field: &str) -> Result<(), ApiError> {
    let words = words(field);
    let name = |(number, word): (usize, &Word)| {
        let text = match word {
            Word::Bare(text) => text,
            // The first word says what a field does, however it is written.
            Word::Quoted(text) if number == 0 => text,
            _ => return None,
        };
        let text = text.replace(NESTED, "").to_ascii_uppercase();
        Some(match number {
            0 if !text.starts_with("{{") => name_in(&text).to_string(),
            _ => text,
        })
    };
    let mut names = words.iter().enumerate().map(name);
    if let Some(name) = names
        .clone()
        .flatten()
        .find(|name| FIELDS.contains(&&**name))
    {
        return Err(refused(format!(
            "This file has a {name} field, which loads something from elsewhere or starts another \
             program. Take it out, and upload the file again."
        )));
    }
    let Some(at) = names.position(|name| name.as_deref() == Some("HYPERLINK")) else {
        return Ok(());
    };
    let mut rest = words[at + 1..].iter().peekable();
    while let Some(word) = rest.next() {
        match word {
            // A place in the file, a tip, and where it opens. What they say follows.
            Word::Switch('l' | 'o' | 't' | 's') => {
                rest.next_if(|word| !matches!(word, Word::Switch(_)));
            }
            Word::Switch(_) => {}
            Word::Bare(address) | Word::Quoted(address) => check_link(address)?,
        }
    }
    Ok(())
}

/// Refuses a formula that loads something, or opens something else than a web page.
pub fn check_formula(formula: &str) -> Result<(), ApiError> {
    // Without the texts, and everything else stays at its place.
    let outside = QUOTED.replace_all(formula, |text: &regex::Captures<'_>| {
        "'".repeat(text[0].len())
    });
    let name = FUNCTIONS.captures(&outside).and_then(|c| c.get(1));
    // As in cmd|'/c calc'!A0, which starts a program.
    let name = name.map(|name| name.as_str().to_ascii_uppercase());
    let name = name.or(outside.contains('|').then(|| "DDE".into()));
    if let Some(name) = name {
        return Err(refused(format!(
            "This workbook uses {name}, which loads something from elsewhere. Take it out, and \
             upload the file again."
        )));
    }
    let mut opens = OPENS.find_iter(&outside);
    opens.try_for_each(|found| check_link(&opened(&formula[found.end()..])?))
}

/// The address that HYPERLINK opens, or its beginning when that already decides what it opens.
fn opened(formula: &str) -> Result<String, ApiError> {
    let unknown = || {
        refused(
            "This workbook has a HYPERLINK whose address is only known when somebody opens it. \
             Write the address into the formula, as in HYPERLINK(\"{{ link }}\",\"Open\"), and \
             upload the file again.",
        )
    };
    let text = formula.trim_start().strip_prefix('"').ok_or_else(unknown)?;
    let mut address = String::new();
    let mut rest = text;
    loop {
        let (part, more) = rest.split_once('"').ok_or_else(unknown)?;
        address.push_str(part);
        // Two of them are one that belongs to the text.
        match more.strip_prefix('"') {
            Some(more) => {
                address.push('"');
                rest = more;
            }
            None => {
                rest = more.trim_start();
                break;
            }
        }
    }
    let is_whole = rest.starts_with([',', ')']);
    // What is put behind such a beginning does not change what opens.
    let is_begun = || !plain(&address).is_empty() && check_link(&address).is_ok();
    if is_whole || rest.starts_with('&') && is_begun() {
        return Ok(address);
    }
    Err(unknown())
}
