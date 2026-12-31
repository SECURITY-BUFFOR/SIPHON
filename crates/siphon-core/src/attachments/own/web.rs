//! Web pages and drawings that somebody made.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lol_html::html_content::Element;
use lol_html::{RewriteStrSettings, element, rewrite_str};
use quick_xml::events::Event;
use regex::Regex;
use siphon_protocol::text;

use super::super::Reader;
use super::xml::{at_the_end, begins, local, text_of, walk};
use super::{Addresses, check_link, plain, refused, value, wrong_name};
use crate::ApiError;
use crate::code;
use crate::pages::import::decode;
use crate::pages::inspect::attribute;
use crate::pages::{
    Brand, Files, HTML_MAX, View, address, email, inspect, is_script, megabytes, needs_of_email,
    render, unreadable,
};

/// Its text with placeholders.
pub struct Template {
    text: String,
}

/// What the first line of a drawing says about its letters.
static ENCODING: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = r#"\A(\s*<\?xml\b[^>]*?)\s+encoding\s*=\s*(?:"[^"]*"|'[^']*')"#;
    Regex::new(pattern).expect("the pattern is right")
});
/// Where a drawing takes a style from.
static GOES_TO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"href\s*=\s*["']([^"']*)"#).expect("the pattern is right"));
static NOSCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i)<noscript").expect("the pattern is right"));
/// Names of elements that do more than others when they stand in a drawing.
const ELSEWHERE: [&str; 3] = [
    "http://www.w3.org/1999/xhtml",
    "http://www.w3.org/1998/Math/MathML",
    "http://www.w3.org/1999/XSL/Transform",
];

fn read(data: &[u8]) -> Result<String, ApiError> {
    if data.len() > HTML_MAX {
        let (size, max) = (megabytes(data.len()), megabytes(HTML_MAX));
        return Err(refused(format!(
            "This file has {size}. It can have up to {max}."
        )));
    }
    let text = decode(data);
    if text.contains('\0') || text.trim().is_empty() {
        return Err(refused(
            "There is no text in this file that SIPHON can read.",
        ));
    }
    Ok(text)
}

fn from_elsewhere(address: &str) -> ApiError {
    refused(format!(
        "This file loads something from {}. Put everything into the file itself, and upload it \
         again.",
        address::host(address)
    ))
}

/// Where a page goes by itself after some seconds, as in `5; url=…`. Browsers need neither `;` nor
/// `url=`.
fn goes_to(content: &str) -> Option<&str> {
    let is_time = |c: char| c.is_ascii_digit() || c == '.';
    let rest = content.trim_start().trim_start_matches(is_time);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix([';', ',']).unwrap_or(rest).trim_start();
    let named = rest.split_at_checked(3);
    let named = named.filter(|(name, _)| name.eq_ignore_ascii_case("url"));
    let named = named.and_then(|(_, rest)| rest.trim_start().strip_prefix('='));
    let is_around = |c: char| c.is_whitespace() || c == '"' || c == '\'';
    let address = named.unwrap_or(rest).trim_matches(is_around);
    (!address.is_empty()).then_some(address)
}

fn pings() -> ApiError {
    refused(
        "“ping” in this file tells another server who uses a link. Take it out, and upload it \
         again.",
    )
}

/// Refuses something that changes where a link leads after everybody looked at it.
fn check_changed(attribute: &str) -> Result<(), ApiError> {
    let name = local(attribute.trim());
    if !name.eq_ignore_ascii_case("href") {
        return Ok(());
    }
    Err(refused(
        "Something in this file changes the address (“href”) of a link while people look at it. \
         Take it out, and upload it again.",
    ))
}

/// Refuses a style that loads something.
fn check_style(style: &str) -> Result<(), ApiError> {
    let mut wrong = None;
    address::in_style(style, |address| {
        wrong = wrong.take().or(is_inside(address).err());
        None
    });
    wrong.map_or(Ok(()), Err)
}

/// Looks at everything in a page that leads somewhere.
fn check_leads(html: &str) -> Result<(), ApiError> {
    let wrong = RefCell::new(None);
    let look = |e: &Element<'_, '_>| -> Result<(), ApiError> {
        let tag = e.tag_name();
        for a in e.attributes() {
            let value = html_escape::decode_html_entities(&a.value()).into_owned();
            match a.name().as_str() {
                "href" | "xlink:href" if address::is_link(&tag) => check_link(&value)?,
                "ping" => return Err(pings()),
                "attributename" => check_changed(&value)?,
                "content" if tag == "meta" => {
                    let kind = attribute(e, "http-equiv").unwrap_or_default();
                    if kind.trim().eq_ignore_ascii_case("refresh")
                        && let Some(to) = goes_to(&value)
                    {
                        return Err(from_elsewhere(to));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    };
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            if wrong.borrow().is_none() {
                *wrong.borrow_mut() = look(e).err();
            }
            Ok(())
        }));
    rewrite_str(html, settings).map_err(unreadable)?;
    wrong.take().map_or(Ok(()), Err)
}

impl Template {
    pub fn page(data: &[u8]) -> Result<Self, ApiError> {
        let html = read(data)?;
        if inspect(&html).has_form {
            return Err(refused(
                "This page has a form. What people type into a file would not come to SIPHON, so \
                 put the form on a page of the scenario, and let the file lead there.",
            ));
        }
        let problems = email::check("-", &html, "", true);
        if let Some(problem) = problems.first() {
            return Err(refused(format!("Line {}: {}", problem.line, problem.text)));
        }
        let needs = needs_of_email(&html, &Files::new());
        if let Some(address) = needs.elsewhere.first() {
            return Err(from_elsewhere(address));
        }
        if let Some(file) = needs.missing.first() {
            return Err(refused(format!(
                "This page needs the file {file}. Save it with everything in one file, and upload \
                 that."
            )));
        }
        check_leads(&html)?;
        // Without scripts, browsers also show what stands in these.
        if html.to_ascii_lowercase().contains("<noscript") {
            check_leads(&NOSCRIPT.replace_all(&html, "<i"))?;
        }
        Ok(Self { text: html })
    }

    pub fn of_company(self, brand: &Brand) -> Result<Self, ApiError> {
        let text = render(&self.text, &Files::new(), brand, View::Email)?;
        Ok(Self { text })
    }

    pub fn drawing(data: &[u8]) -> Result<Self, ApiError> {
        // It becomes UTF-8, so it must not say anything else.
        let svg = ENCODING.replace(&read(data)?, "$1").into_owned();
        let mut is_drawing = false;
        // The styles that are open, with how many elements they stand in.
        let mut styles: Vec<(usize, String)> = Vec::new();
        walk(&svg, |found| {
            if let Event::DocType(text) = found.event
                && text.contains('[')
            {
                return Err(refused(
                    "This drawing defines names of its own. Save it without.",
                ));
            }
            if let Event::PI(more) = found.event
                && more.target().eq_ignore_ascii_case("xml-stylesheet")
            {
                let from = GOES_TO.captures(more.content()).and_then(|c| c.get(1));
                return Err(from_elsewhere(from.map_or("another file", |a| a.as_str())));
            }
            if let Some((depth, style)) = styles.last_mut() {
                // Only what stands directly in it counts for browsers.
                if found.depth == *depth + 1
                    && let Some(text) = text_of(found.event)
                {
                    style.push_str(&text);
                }
                if found.depth == *depth && matches!(found.event, Event::End(_)) {
                    check_style(style)?;
                    styles.pop();
                }
            }
            let Some(e) = begins(found.event) else {
                return Ok(());
            };
            let name = e.name();
            let name = local(name.as_ref());
            is_drawing |= found.depth == 0 && name == "svg";
            if name == "style" && matches!(found.event, Event::Start(_)) {
                styles.push((found.depth, String::new()));
            }
            if ["script", "foreignObject", "iframe", "handler"].contains(&name) {
                return Err(refused(format!(
                    "This drawing has a {name}, which could do more than show something. Take it \
                     out, and upload it again."
                )));
            }
            for a in e.attributes().with_checks(false).flatten() {
                let whole = a.key.as_ref();
                let key = local(whole);
                let value = html_escape::decode_html_entities(&*a.value);
                if (whole == "xmlns" || whole.starts_with("xmlns:"))
                    && ELSEWHERE.contains(&value.trim())
                {
                    return Err(refused(
                        "This drawing has parts of a web page in it. Take them out, and upload it \
                         again.",
                    ));
                }
                if key.to_ascii_lowercase().starts_with("on") || is_script(&value) {
                    return Err(refused(format!(
                        "“{key}” in this drawing runs a script. Take it out, and upload it again."
                    )));
                }
                match key {
                    "ping" => return Err(pings()),
                    "attributeName" => check_changed(&value)?,
                    "base" if whole != key => is_inside(&value)?,
                    "href" if name == "a" => check_link(&value)?,
                    _ => {}
                }
                if ["href", "src"].contains(&key) && name != "a" {
                    let shown = text::placeholders(&value);
                    let is_code = matches!(&shown[..], [(_, name)] if *name == text::QR_CODE);
                    if !is_code {
                        is_inside(&value)?;
                    }
                    continue;
                }
                if text::placeholders(&value)
                    .iter()
                    .any(|(_, n)| *n == text::QR_CODE)
                {
                    return Err(wrong_code());
                }
                check_style(&value)?;
                if key == "values" {
                    // Each of them is a value of its own.
                    value.split(';').try_for_each(check_style)?;
                }
            }
            Ok(())
        })?;
        if !is_drawing {
            return Err(refused("This is no drawing, whatever its name says."));
        }
        let names = text::placeholders(&svg).into_iter().map(|(_, name)| name);
        if let Some(wrong) = names.into_iter().find_map(wrong_name) {
            return Err(refused(wrong));
        }
        walk(&svg, |found| match found.event {
            Event::Text(text) if text.contains("{{") => {
                let names = text::placeholders(text);
                match names.iter().any(|(_, name)| *name == text::QR_CODE) {
                    true => Err(wrong_code()),
                    false => Ok(()),
                }
            }
            _ => Ok(()),
        })?;
        Ok(Self { text: svg })
    }

    pub fn names(&self) -> BTreeSet<String> {
        let names = text::placeholders(&self.text).into_iter();
        names.map(|(_, name)| name.to_string()).collect()
    }

    /// `teller` makes the picture that tells when somebody opens the file.
    pub fn make(
        &self,
        to: &Reader<'_>,
        addresses: &Addresses,
        teller: impl Fn(&str) -> String,
        is_page: bool,
    ) -> Vec<u8> {
        let done = text::fill(&self.text, |name| match name {
            text::QR_CODE => {
                let data = STANDARD.encode(code::png(&addresses.code));
                Some(format!("data:image/png;base64,{data}"))
            }
            name => value(name, to, addresses),
        });
        let teller = teller(&addresses.picture);
        let done = match is_page {
            // In front of everything, this says that the letters are UTF-8, whatever the page
            // says itself.
            true => format!("\u{feff}{}", with_teller(done, &teller)),
            // It could be read before, and values are only text.
            false => at_the_end(&done, &teller).unwrap_or(done),
        };
        done.into_bytes()
    }
}

/// Puts it behind everything that people see.
pub fn with_teller(mut html: String, teller: &str) -> String {
    let end = html.to_ascii_lowercase().rfind("</body");
    html.insert_str(end.unwrap_or(html.len()), teller);
    html
}

fn wrong_code() -> ApiError {
    refused(
        "“qrcode” is a picture. In a drawing it works as the whole address of one, as in <image \
         href=\"{{ qrcode }}\" width=\"180\" height=\"180\"/>.",
    )
}

/// Whether a drawing has something in it, and does not load it.
fn is_inside(address: &str) -> Result<(), ApiError> {
    let address = plain(address);
    let begins = |with: &str| {
        let start = address.get(..with.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(with))
    };
    // A style in an address could load the next one.
    let has_it = begins("data:") && !begins("data:text/");
    if address.is_empty() || address.starts_with('#') || has_it {
        return Ok(());
    }
    Err(from_elsewhere(&address))
}
