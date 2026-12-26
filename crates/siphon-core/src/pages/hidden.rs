//! Pages that nobody can see, because a script was to show them.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;

use lol_html::html_content::Element;
use lol_html::{ElementContentHandlers, RewriteStrSettings, Selector, rewrite_str};

use super::Files;
use super::inspect::{Lines, Reading, read};

/// Boxes around everything, from the outside.
const COVERS_MAX: usize = 50;
/// Rules that hide something. More are not looked at.
const RULES_MAX: usize = 5000;

/// What to do to see a page that hides itself.
pub fn hides_itself(html: &str, files: &Files) -> Option<String> {
    let page = read(html);
    let lines = Lines::of(html);
    let covers = covers(html, &page);
    let mut left = RULES_MAX;
    let styles = page.styles.iter();
    let rules = styles.flat_map(|(at, style)| {
        let rules = hiding_rules(style).into_iter();
        rules.map(move |(place, selector)| (at + place, selector))
    });
    let what = if let Some(at) = first_for(&covers, rules, &mut left) {
        format!("the rule in line {}", lines.line(at))
    } else if let Some(c) = page
        .covers()
        .find(|c| c.style.as_deref().is_some_and(hides))
    {
        format!("“style” in line {}", lines.line(c.at))
    } else if let Some(c) = page.covers().find(|c| c.hidden) {
        format!("“hidden” in line {}", lines.line(c.at))
    } else {
        files.iter().find_map(|(path, file)| {
            if file.content_type != "text/css" {
                return None;
            }
            let style = String::from_utf8_lossy(&file.data);
            let at = first_for(&covers, hiding_rules(&style).into_iter(), &mut left)?;
            Some(format!(
                "the rule in line {} of {path}",
                Lines::of(&style).line(at)
            ))
        })?
    };
    Some(format!(
        "This page hides itself until its script runs. Remove {what} to see it."
    ))
}

/// The page with nothing but the start tags of everything that covers it, one in the other.
fn covers(html: &str, page: &Reading) -> String {
    let tag = |name: &str| {
        let mut found = page.covers().filter(|c| c.is_page);
        let of_name = |tag: &str| {
            let start = tag.get(1..=name.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(name))
        };
        // Browsers add it where it is not written.
        let found = found.find(|c| of_name(&html[c.tag.clone()]));
        found.map_or(format!("<{name}>"), |c| html[c.tag.clone()].to_string())
    };
    let boxes = page.covers().filter(|c| !c.is_page).take(COVERS_MAX);
    let boxes: String = boxes.map(|c| &html[c.tag.clone()]).collect();
    tag("html") + &tag("body") + &boxes
}

/// The place of the first rule that is about one of these elements.
fn first_for(
    covers: &str,
    rules: impl Iterator<Item = (usize, String)>,
    left: &mut usize,
) -> Option<usize> {
    let first = Cell::new(None);
    let mut settings = RewriteStrSettings::new().with_strict(false);
    for (at, selector) in rules.take(*left) {
        *left -= 1;
        // What cannot be read here is about parts of elements, or about what people do.
        let Ok(selector) = selector.replace(":root", "html").parse::<Selector>() else {
            continue;
        };
        let first = &first;
        let found = ElementContentHandlers::default().element(move |_: &mut Element<'_, '_>| {
            if first.get().is_none_or(|before| at < before) {
                first.set(Some(at));
            }
            Ok(())
        });
        settings = settings.append_element_content_handler((Cow::Owned(selector), found));
    }
    // Without it nothing is found, and nothing is said.
    let _ = rewrite_str(covers, settings);
    first.get()
}

/// The style without the text of comments and strings, everything in its place.
fn bare(style: &str) -> String {
    let mut bytes = style.as_bytes().to_vec();
    let mut at = 0;
    let mut inside: Option<u8> = None;
    while at < bytes.len() {
        let byte = bytes[at];
        let ends = match inside {
            None => {
                if byte == b'"' || byte == b'\'' {
                    inside = Some(byte);
                } else if style.as_bytes()[at..].starts_with(b"/*") {
                    inside = Some(b'*');
                    bytes[at] = b' ';
                    bytes[at + 1] = b' ';
                    at += 1;
                }
                at += 1;
                continue;
            }
            Some(b'*') => style.as_bytes()[at..].starts_with(b"*/"),
            Some(quote) => byte == quote,
        };
        if byte != b'\n' {
            bytes[at] = b' ';
        }
        if ends {
            if inside == Some(b'*') {
                bytes[at + 1] = b' ';
                at += 1;
            }
            inside = None;
        }
        at += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Every rule that hides something: where it begins, and what it is about.
fn hiding_rules(whole: &str) -> Vec<(usize, String)> {
    let style = bare(whole);
    let mut found = Vec::new();
    // Whether each block around is for paper only, or a step of an animation.
    let mut around: Vec<bool> = Vec::new();
    let mut other = 0;
    let mut start = 0;
    let mut at = 0;
    while let Some(next) = style[at..].find(['{', '}', ';']) {
        let mark = at + next;
        let before = &style[start..mark];
        let begins = mark - before.trim_start().len();
        (at, start) = (mark + 1, mark + 1);
        match style.as_bytes()[mark] {
            b'{' if before.trim_start().starts_with('@') => {
                let is_other = before.contains("print") || before.contains("keyframes");
                around.push(is_other);
                other += usize::from(is_other);
            }
            b'{' => {
                let end = style[at..].find('}').map_or(style.len(), |end| at + end);
                if other == 0 && hides(&style[at..end]) {
                    // Values in quotation marks are only in the text as it was.
                    let selector = whole.get(begins..mark).filter(|s| !s.contains("/*"));
                    let parts = selector.unwrap_or(before.trim_start()).split(',');
                    found.extend(parts.map(|part| (begins, part.trim().to_string())));
                }
                at = (end + 1).min(style.len());
                start = at;
            }
            b'}' => {
                other -= usize::from(around.pop() == Some(true));
            }
            _ => {}
        }
    }
    found
}

/// Whether these declarations make something invisible.
fn hides(declarations: &str) -> bool {
    let mut hidden = BTreeMap::new();
    for declaration in declarations.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let value = value.trim().to_lowercase();
        let value = value.split([' ', '!']).next().unwrap_or_default();
        let hides = match name.trim().to_lowercase().as_str() {
            "display" => value == "none",
            "visibility" => value == "hidden",
            "opacity" => value.trim_end_matches('%').parse() == Ok(0.0),
            _ => continue,
        };
        hidden.insert(name.trim().to_lowercase(), hides);
    }
    hidden.values().any(|hides| *hides)
}
