//! Web pages and drawings that somebody made.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use quick_xml::events::Event;
use regex::Regex;
use siphon_protocol::text;

use super::super::Reader;
use super::xml::{at_the_end, begins, local, walk};
use super::{Addresses, refused, value, wrong_name};
use crate::ApiError;
use crate::code;
use crate::pages::import::decode;
use crate::pages::{
    Brand, Files, HTML_MAX, View, address, email, inspect, is_script, megabytes, needs_of_email,
    render,
};

/// Its text with placeholders.
pub struct Template {
    text: String,
}

/// An address in a style that is loaded.
static LOADED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:url\(\s*|@import\s+)["']?([^"')\s;]+)"#).expect("the pattern is right")
});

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
        Ok(Self { text: html })
    }

    pub fn of_company(self, brand: &Brand) -> Result<Self, ApiError> {
        let text = render(&self.text, &Files::new(), brand, View::Email)?;
        Ok(Self { text })
    }

    pub fn drawing(data: &[u8]) -> Result<Self, ApiError> {
        let svg = read(data)?;
        let mut is_drawing = false;
        let mut in_style = false;
        walk(&svg, |found| {
            if let Event::DocType(text) = found.event
                && text.contains('[')
            {
                return Err(refused(
                    "This drawing defines names of its own. Save it without.",
                ));
            }
            if let Event::Text(text) = found.event
                && in_style
            {
                let loaded = LOADED.captures_iter(text).filter_map(|c| c.get(1));
                for address in loaded.map(|a| a.as_str()) {
                    is_inside(address)?;
                }
            }
            let Some(e) = begins(found.event) else {
                in_style &= !matches!(found.event, Event::End(_));
                return Ok(());
            };
            let name = e.name();
            let name = local(name.as_ref());
            is_drawing |= found.depth == 0 && name == "svg";
            in_style = name == "style";
            if ["script", "foreignObject", "iframe", "handler"].contains(&name) {
                return Err(refused(format!(
                    "This drawing has a {name}, which could do more than show something. Take it \
                     out, and upload it again."
                )));
            }
            for a in e.attributes().with_checks(false).flatten() {
                let key = local(a.key.as_ref());
                let value = html_escape::decode_html_entities(&*a.value);
                if key.to_ascii_lowercase().starts_with("on") || is_script(&value) {
                    return Err(refused(format!(
                        "“{key}” in this drawing runs a script. Take it out, and upload it again."
                    )));
                }
                if key == "href" && name != "a" {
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
                for address in LOADED.captures_iter(&value).filter_map(|c| c.get(1)) {
                    is_inside(address.as_str())?;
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
            true => with_teller(done, &teller),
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
    let address = address.trim();
    let start = address.get(..5).unwrap_or_default();
    if address.is_empty() || address.starts_with('#') || start.eq_ignore_ascii_case("data:") {
        return Ok(());
    }
    Err(from_elsewhere(address))
}
