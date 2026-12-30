//! Emails of scenarios: text in, text out, like the pages.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::LazyLock;

use html_escape::decode_html_entities;
use lol_html::html_content::{ContentType, Element, TextType};
use lol_html::{RewriteStrSettings, doc_comments, doc_text, element, end_tag, rewrite_str};
use regex::{Captures, Regex};
use serde::Serialize;
use siphon_protocol::text;
use uuid::Uuid;

use super::address::{self, Address};
use super::clean::{edit, nothing_for, take_over_placeholders, without_scripts};
use super::import::{fit, from_files, sizes};
use super::inspect::{
    self, Lines, PROBLEMS_MAX, attribute, few_attributes, known, read, tidy, unknown,
    wrong_placeholders,
};
use super::mail::{self, Mail};
use super::render::{
    NESTED_MAX, change_all_loads, is_script, not_too_long, replace_picture, unreadable,
};
use super::{Files, Kind, Once, Report, needs_of_email};
use crate::ApiError;

/// Longest subject, in characters.
pub const SUBJECT_MAX: usize = 200;

#[derive(Clone, Debug)]
pub struct Imported {
    /// Empty when the file has none.
    pub subject: String,
    pub html: String,
    /// Empty when the file has none. Then it is made from the HTML.
    pub text: String,
    pub files: Files,
    pub report: Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Subject,
    Html,
    Text,
    Attachment,
}

/// Something with which an email cannot be saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub part: Part,
    /// 0 when it is about the whole part.
    pub line: u32,
    pub text: String,
    /// The one that it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Link {
    pub line: u32,
    /// What people see of it.
    pub text: String,
    pub address: String,
}

fn count(names: &BTreeSet<String>) -> String {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    names.join(", ")
}

// ---- import ----

/// Makes an email of a file that somebody uploads. `page` chooses one of several in a ZIP.
pub fn import(file_name: &str, data: &[u8], page: Option<&str>) -> Result<Imported, ApiError> {
    if data.iter().all(u8::is_ascii_whitespace) {
        return Err(ApiError::bad_request("This file is empty."));
    }
    if data.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
        return Err(ApiError::bad_request(
            "This is an email as Outlook for Windows saves it (.msg), which SIPHON cannot read. \
             Send it to yourself, open it in Outlook on the web or in Thunderbird, save it there \
             as a file that ends with .eml, and upload that.",
        ));
    }
    let mail = if mail::is_mail(data) {
        mail::read(data)?.ok_or_else(|| {
            ApiError::bad_request(
                "There is no text in this email that SIPHON can read. Perhaps it is encrypted, \
                 or was not saved to the end.",
            )
        })?
    } else {
        let (_, html, files) = from_files(file_name, data, page, Kind::Email)?;
        Mail {
            html: Some(html),
            files,
            ..Mail::default()
        }
    };
    email_of(mail, false)
}

/// Makes an email of one from anybody. Files that it does not need are left out, or kept with
/// `all`.
pub fn email_of(mail: Mail, all: bool) -> Result<Imported, ApiError> {
    let mut changed = Vec::new();
    let mut unknown = Once::default();
    let mut plain = |text: &str| take_over_placeholders(text, Kind::Email, &mut unknown);
    let subject = tidy_subject(&plain(&mail.subject));
    let text = mail.text.as_deref().map(&mut plain).unwrap_or_default();
    let html = match &mail.html {
        Some(html) => clean(html, &mail.files, &mut changed)?,
        None => html_of(&text),
    };
    let html = take_over_placeholders(&html, Kind::Email, &mut unknown);
    changed.extend(nothing_for(&unknown));
    not_too_long(&html, Kind::Email)?;

    let needs = needs_of_email(&html, &mail.files);
    let files = mail.files.into_iter();
    let files: Files = files
        .filter(|(path, _)| all || needs.used.contains(path))
        .collect();
    fit(sizes(&files), Kind::Email)?;
    if !mail.attached.is_empty() {
        let names = mail.attached.join(", ");
        changed.push(format!("Attachments were left out: {names}."));
    }
    Ok(Imported {
        subject,
        html,
        text,
        files,
        report: Report {
            changed,
            missing: needs.missing,
            elsewhere: needs.elsewhere,
            scripts: Vec::new(),
        },
    })
}

/// A subject in one line.
pub fn tidy_subject(subject: &str) -> String {
    let words: Vec<&str> = subject.split_whitespace().collect();
    let line = words.join(" ");
    line.chars()
        .filter(|c| !c.is_control())
        .take(SUBJECT_MAX)
        .collect()
}

/// Takes out what does not work in emails, and what watches those who read them.
fn clean(html: &str, files: &Files, changed: &mut Vec<String>) -> Result<String, ApiError> {
    // Some templates have a button in a link. Without a form it is only a box. And nobody has
    // scripts in an email, so what is there for people without them is for everybody.
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("noscript", |e| {
            e.remove_and_keep_content();
            Ok(())
        }))
        .append_element_content_handler(element!("a button", |e| Ok(e.set_tag_name("span")?)));
    let html = rewrite_str(html, settings).map_err(unreadable)?;

    let (asks, watches) = (Cell::new(false), Cell::new(false));
    let hosts = RefCell::new(BTreeSet::new());
    let styles = RefCell::new(BTreeSet::new());
    let html = edit(&html, |_, e| {
        match e.tag_name().as_str() {
            "form" | "fieldset" => {
                e.remove_and_keep_content();
                asks.set(true);
            }
            "input" | "select" | "textarea" | "button" | "datalist" => {
                e.remove();
                asks.set(true);
            }
            "img" => {
                let address = attribute(e, "src").unwrap_or_default();
                if address.contains(".TrackingURL") {
                    watches.set(true);
                    e.remove();
                } else if let Address::Elsewhere(address) = address::read_in_email(&address, "")
                    && unseen(e)
                {
                    watches.set(true);
                    hosts.borrow_mut().insert(address::host(&address).into());
                    e.remove();
                }
            }
            "link" => {
                let rel = attribute(e, "rel").unwrap_or_default().to_lowercase();
                if rel.contains("stylesheet") {
                    let address = attribute(e, "href").unwrap_or_default();
                    if let Some(style) = style_of(&address, files) {
                        e.replace(&format!("<style>{style}</style>"), ContentType::Html);
                    } else {
                        styles.borrow_mut().insert(address);
                        e.remove();
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if asks.get() {
        changed.push("The form was taken out: people answer on a page, not in the email.".into());
    }
    if watches.get() {
        let mut said = "Pictures that watch who opens the email were taken out.".to_string();
        if !hosts.borrow().is_empty() {
            said += &format!(" They came from {}.", count(&hosts.borrow()));
        }
        changed.push(said);
    }
    if !styles.borrow().is_empty() {
        changed.push(format!(
            "Linked styles were taken out, because they are not in the file: {}.",
            count(&styles.borrow())
        ));
    }
    let done = without_scripts(&html)?;
    if !done.scripts.is_empty() {
        let count = done.scripts.len();
        changed.push(format!(
            "Scripts were taken out: {count}. They do not run in emails."
        ));
    }
    changed.extend(done.changed);
    Ok(done.html)
}

/// Whether a picture is too small to be seen, or hidden.
fn unseen(e: &Element<'_, '_>) -> bool {
    let style = attribute(e, "style").unwrap_or_default().to_lowercase();
    let style: String = style.chars().filter(|c| !c.is_whitespace()).collect();
    if e.has_attribute("hidden")
        || style.contains("display:none")
        || style.contains("visibility:hidden")
    {
        return true;
    }
    let size = |name: &str| {
        let mut styles = style.split(';');
        let styled = styles.find_map(|s| s.strip_prefix(name)?.strip_prefix(':').map(String::from));
        let value = styled.or_else(|| attribute(e, name))?;
        let value = value.trim().trim_end_matches("!important");
        value.trim_end_matches("px").trim().parse::<f32>().ok()
    };
    let mut sizes = [size("width"), size("height")].into_iter().flatten();
    let first = sizes.next();
    first.is_some_and(|first| first <= 1.0) && sizes.all(|size| size <= 1.0)
}

/// A linked style as text that can stand in the email.
fn style_of(address: &str, files: &Files) -> Option<String> {
    let Address::File(path) = address::read(address, "") else {
        return None;
    };
    let style = String::from_utf8_lossy(&files.get(&path)?.data).into_owned();
    let folder = address::folder(&path);
    let moved = address::in_style(&style, |address| match address::read(address, folder) {
        Address::File(path) if !folder.is_empty() => Some(path),
        _ => None,
    });
    Some(moved.unwrap_or(style).replace("</", "<\\/"))
}

/// Web addresses in a text, and the placeholder for one.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\bhttps?://[^\s<>"]*[^\s<>".,;:!?')\]]|\{\{\s*link\s*\}\}"#)
        .expect("the pattern is right")
});

/// An email for a text that came without HTML.
fn html_of(text: &str) -> String {
    let escaped = |text: &str| {
        let text = text.replace('&', "&amp;").replace('<', "&lt;");
        text.replace('>', "&gt;").replace('"', "&quot;")
    };
    let mut html = String::from("<!DOCTYPE html>\n<html>\n<body>\n");
    for part in text.replace("\r\n", "\n").split("\n\n") {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        html.push_str("<p>");
        let mut from = 0;
        for found in ADDRESS.find_iter(part) {
            html.push_str(&escaped(&part[from..found.start()]).replace('\n', "<br>\n"));
            let address = escaped(found.as_str());
            html.push_str(&format!("<a href=\"{address}\">{address}</a>"));
            from = found.end();
        }
        html.push_str(&escaped(&part[from..]).replace('\n', "<br>\n"));
        html.push_str("</p>\n");
    }
    html + "</body>\n</html>\n"
}

// ---- problems ----

/// Everything that stops somebody from saving this email. `files` says whether some come with it:
/// they have the link in them.
pub fn check(subject: &str, html: &str, text: &str, files: bool) -> Vec<Problem> {
    let mut found = Vec::new();
    let mut about = |part, line, text| {
        found.push(Problem {
            part,
            line,
            text,
            attachment: None,
        });
    };
    if subject.trim().is_empty() {
        about(Part::Subject, 0, "Enter a subject.".into());
    }
    for text in wrong_in_text(subject, true) {
        about(Part::Subject, 0, text);
    }
    let lines = Lines::of(html);
    let wrong = wrong_in_html(html, 0);
    let leads = |name: &str| [text::LINK, text::QR_CODE].contains(&name);
    let shown = inspect::names(&read(html), html);
    if !files && !shown.into_iter().any(leads) {
        let text = "There is no link to the pages. Put {{ link }} into the address of a link, as \
                    in <a href=\"{{ link }}\">, or {{ qrcode }} into the text for a QR code.";
        about(Part::Html, 0, text.into());
    }
    for (at, text) in wrong.into_iter().take(PROBLEMS_MAX) {
        about(Part::Html, lines.line(at), text);
    }
    if !text.trim().is_empty() {
        if !files && !names(text).any(leads) {
            let text = "There is no link to the pages. Put {{ link }} in, or leave the text \
                        empty: then it is made from the HTML. {{ qrcode }} becomes the link, too.";
            about(Part::Text, 0, text.into());
        }
        for text in wrong_in_text(text, false) {
            about(Part::Text, 0, text);
        }
    }
    found.truncate(PROBLEMS_MAX);
    found
}

/// Whether a `<link>` with this `rel` is one to a style.
fn names_style(rel: &str) -> bool {
    rel.to_lowercase().contains("stylesheet")
}

fn names(text: &str) -> impl Iterator<Item = &str> {
    text::placeholders(text).into_iter().map(|(_, name)| name)
}

/// What is wrong with a placeholder that an email does not know.
pub(crate) fn unknown_in_email(name: &str) -> Option<String> {
    (!known(name, Kind::Email)).then(|| unknown(name, Kind::Email))
}

/// Placeholders that cannot stand in text that is no HTML.
fn wrong_in_text(text: &str, subject: bool) -> Vec<String> {
    let names: BTreeSet<&str> = names(text).collect();
    let wrong = names.into_iter().filter_map(|name| match name {
        "company.logo" | "company.colour" => {
            Some(format!("“{name}” cannot stand in text without HTML."))
        }
        text::LINK | text::QR_CODE if subject => {
            Some(format!("“{name}” cannot stand in the subject."))
        }
        name if known(name, Kind::Email) => None,
        name => Some(unknown(name, Kind::Email)),
    });
    wrong.collect()
}

/// What is wrong with HTML that stands in other HTML so many times, with its place.
fn wrong_in_html(html: &str, depth: usize) -> Vec<(usize, String)> {
    let mut wrong = wrong_placeholders(&read(html), html, Kind::Email);
    // More HTML in it: for Outlook in comments, and for programs without scripts.
    let nested: Rc<RefCell<Vec<Range<usize>>>> = Rc::default();
    let found = RefCell::new(Vec::new());
    let asks = Cell::new(false);
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let at = e.source_location().bytes().start;
            let mut found = found.borrow_mut();
            let tag = e.tag_name();
            match tag.as_str() {
                "script" => found.push((
                    at,
                    "Scripts do not run in emails, and mail servers refuse them. Take this script \
                     out."
                        .to_string(),
                )),
                "iframe" | "frame" | "object" | "embed" => {
                    found.push((at, format!("“{tag}” does not work in emails. Take it out.")));
                }
                "link" if attribute(e, "rel").is_some_and(|rel| names_style(&rel)) => found.push((
                    at,
                    "Mail programs do not read linked styles. Put them into a <style> element."
                        .into(),
                )),
                "form" | "input" | "select" | "textarea" | "button" if !asks.replace(true) => {
                    let text = "An email cannot have a form or its inputs. Take them out, and ask \
                                on a page.";
                    found.push((at, text.into()));
                }
                "noscript" | "noembed" | "noframes" => {
                    let (nested, from) = (nested.clone(), e.source_location().bytes().end);
                    e.on_end_tag(end_tag!(move |end| {
                        let to = end.source_location().bytes().start;
                        nested.borrow_mut().push(from..to);
                        Ok(())
                    }))?;
                }
                _ => {}
            }
            if let Err(e) = few_attributes(e) {
                found.push((at, e.message().to_string()));
                return Ok(());
            }
            for a in e.attributes() {
                let name = a.name();
                if name.starts_with("on") || is_script(&decode_html_entities(&a.value())) {
                    let text = format!(
                        "“{name}” runs a script, which does not work in emails. Take it out."
                    );
                    found.push((at, text));
                }
            }
            Ok(())
        }))
        .append_document_content_handler(doc_comments!(|c| {
            if let Some(place) = address::for_outlook(&c.text()) {
                let from = c.source_location().bytes().start + COMMENT.len();
                nested
                    .borrow_mut()
                    .push(from + place.start..from + place.end);
            }
            Ok(())
        }));
    if let Err(e) = rewrite_str(html, settings) {
        found.borrow_mut().push((0, unreadable(e).message()));
    }
    wrong.extend(found.take());
    for place in nested.take() {
        if depth == NESTED_MAX || wrong.len() > PROBLEMS_MAX {
            break;
        }
        let more = wrong_in_html(&html[place.clone()], depth + 1);
        wrong.extend(more.into_iter().map(|(at, text)| (at + place.start, text)));
    }
    wrong.sort();
    wrong.dedup();
    wrong
}

// ---- links ----

/// How a comment begins.
pub const COMMENT: &str = "<!--";

/// A link with the place of its address in the HTML.
struct Found {
    place: Range<usize>,
    /// Whether the address stands in quotation marks.
    quoted: bool,
    link: Link,
}

fn find_links(html: &str) -> Vec<Found> {
    let mut found = links_in(html, 0);
    for f in &mut found {
        f.link.text = tidy(&f.link.text);
    }
    found
}

/// The links of HTML that stands in other HTML so many times.
fn links_in(html: &str, depth: usize) -> Vec<Found> {
    let lines = Lines::of(html);
    let found: RefCell<Vec<Found>> = RefCell::default();
    // The link whose text comes now.
    let open: Rc<Cell<Option<usize>>> = Rc::default();
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            if !address::is_link(&e.tag_name()) {
                return Ok(());
            }
            open.set(None);
            let attributes = e.attributes().iter();
            let Some(a) = attributes.into_iter().find(|a| a.name() == "href") else {
                return Ok(());
            };
            let Some(place) = a.value_source_location().map(|l| l.bytes()) else {
                return Ok(());
            };
            let before = place.start.checked_sub(1).map(|at| html.as_bytes()[at]);
            let mut found = found.borrow_mut();
            let (number, is_text) = (found.len(), e.tag_name() == "a");
            found.push(Found {
                quoted: matches!(before, Some(b'"' | b'\'')),
                link: Link {
                    line: lines.line(place.start),
                    text: String::new(),
                    address: decode_html_entities(&a.value()).trim().into(),
                },
                place,
            });
            if is_text {
                open.set(Some(number));
                let open = open.clone();
                e.on_end_tag(end_tag!(move |_| {
                    if open.get() == Some(number) {
                        open.set(None);
                    }
                    Ok(())
                }))?;
            }
            Ok(())
        }))
        .append_document_content_handler(doc_text!(|t| {
            if t.text_type() == TextType::Data
                && let Some(link) = open.get()
            {
                let text = &mut found.borrow_mut()[link].link.text;
                if text.len() < 1000 {
                    text.push_str(t.as_str());
                }
            }
            Ok(())
        }))
        .append_document_content_handler(doc_comments!(|c| {
            let text = c.text();
            let Some(place) = address::for_outlook(&text).filter(|_| depth < NESTED_MAX) else {
                return Ok(());
            };
            let from = c.source_location().bytes().start + COMMENT.len() + place.start;
            let before = lines.line(from) - 1;
            for mut f in links_in(&text[place], depth + 1) {
                f.place = f.place.start + from..f.place.end + from;
                f.link.line += before;
                found.borrow_mut().push(f);
            }
            Ok(())
        }));
    // What it finds until something cannot be read is still right.
    let _ = rewrite_str(html, settings);
    found.take()
}

/// Where the links of an email lead, without those that stay in it.
pub fn links(html: &str) -> Vec<Link> {
    let links = find_links(html).into_iter().map(|f| f.link);
    links
        .filter(|l| !l.address.is_empty() && !l.address.starts_with('#'))
        .collect()
}

/// Lets every link to a web page lead to the pages of the campaign. Nothing else changes.
pub fn point_links(html: &str) -> String {
    let found = find_links(html).into_iter().filter_map(|f| {
        if address::read(&f.link.address, "") == Address::Nothing {
            return None;
        }
        let new = if f.quoted {
            "{{ link }}"
        } else {
            "\"{{ link }}\""
        };
        Some((f.place, new.to_string()))
    });
    address::replaced(html, found.collect()).unwrap_or_else(|| html.into())
}

/// The same for a text without HTML.
pub fn point_text(text: &str) -> String {
    let new = ADDRESS.replace_all(text, |found: &Captures<'_>| {
        if found[0].starts_with('{') {
            found[0].to_string()
        } else {
            "{{ link }}".into()
        }
    });
    new.into_owned()
}

// ---- without HTML, without pictures ----

/// Collects words, and the lines between them.
#[derive(Default)]
struct Writer {
    out: String,
    /// Line ends before the next word.
    lines: usize,
    space: bool,
    /// Something like "- " was just written.
    begun: bool,
    /// The address of the link around, and where its text begins.
    link: Option<(String, usize)>,
}

impl Writer {
    fn lines(&mut self, count: usize) {
        if !self.begun {
            self.lines = self.lines.max(count);
        }
        self.space = false;
    }

    fn put(&mut self, word: &str) {
        if !self.out.is_empty() && !self.begun {
            if self.lines > 0 {
                self.out.push_str(&"\n".repeat(self.lines));
            } else if self.space {
                self.out.push(' ');
            }
        }
        self.out.push_str(word);
        (self.lines, self.space, self.begun) = (0, false, false);
    }

    fn text(&mut self, text: &str) {
        let text = decode_html_entities(text);
        self.space |= text.starts_with(char::is_whitespace);
        for word in text.split_whitespace() {
            self.put(word);
            self.space = true;
        }
        if !text.is_empty() && !text.ends_with(char::is_whitespace) {
            self.space = false;
        }
    }

    fn start(&mut self, e: &Element<'_, '_>, tag: &str) {
        match tag {
            "br" => {
                self.lines = (self.lines + 1).min(2);
                self.space = false;
            }
            "li" => {
                self.lines(1);
                self.put("- ");
                self.begun = true;
            }
            "td" | "th" => self.space = true,
            "a" => {
                self.end_link();
                let address = attribute(e, "href").unwrap_or_default();
                let web = address.contains("{{")
                    || matches!(address::read(&address, ""), Address::Elsewhere(_));
                if web {
                    self.link = Some((address.trim().into(), self.out.len()));
                }
            }
            "img" if attribute(e, "src").is_some_and(|src| inspect::is_code(&src)) => {
                // Without pictures the link has to do.
                let link = format!("{{{{ {} }}}}", text::LINK);
                if self
                    .link
                    .as_ref()
                    .is_none_or(|(address, _)| *address != link)
                {
                    self.put(&link);
                }
            }
            // A picture says something only as a link.
            "img" if self.link.is_some() => {
                self.text(&attribute(e, "alt").unwrap_or_default());
            }
            tag if gap(tag) > 0 => self.lines(gap(tag)),
            _ => {}
        }
    }

    fn end_link(&mut self) {
        let Some((address, start)) = self.link.take() else {
            return;
        };
        let text = self.out[start..].trim();
        if text == address {
            return;
        }
        if text.is_empty() {
            self.put(&address);
        } else {
            let space = std::mem::take(&mut self.space);
            self.out.push_str(": ");
            self.out.push_str(&address);
            self.space = space;
        }
    }
}

/// Line ends before and after an element.
fn gap(tag: &str) -> usize {
    match tag {
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "table" | "blockquote"
        | "hr" | "pre" => 2,
        "div" | "tr" | "li" | "section" | "header" | "footer" | "center" => 1,
        _ => 0,
    }
}

/// The email for those who read it without HTML.
pub fn as_text(html: &str) -> String {
    let writer: Rc<RefCell<Writer>> = Rc::default();
    let text = RefCell::new(String::new());
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let tag = e.tag_name();
            writer.borrow_mut().start(e, &tag);
            if (tag == "a" || gap(&tag) > 0) && e.can_have_content() {
                let writer = writer.clone();
                e.on_end_tag(end_tag!(move |_| {
                    let mut writer = writer.borrow_mut();
                    match tag.as_str() {
                        "a" => writer.end_link(),
                        tag => writer.lines(gap(tag)),
                    }
                    Ok(())
                }))?;
            }
            Ok(())
        }))
        .append_document_content_handler(doc_text!(|t| {
            if t.text_type() != TextType::Data {
                return Ok(());
            }
            let mut text = text.borrow_mut();
            text.push_str(t.as_str());
            if t.last_in_text_node() {
                writer.borrow_mut().text(&text);
                text.clear();
            }
            Ok(())
        }));
    // What was written until something cannot be read is still right.
    let _ = rewrite_str(html, settings);
    let mut writer = writer.take();
    writer.end_link();
    writer.out.trim().into()
}

/// The email as programs show it that do not load pictures.
pub fn without_pictures(html: &str) -> Result<String, ApiError> {
    let html = edit(html, |_, e| {
        if e.tag_name() == "img" {
            replace_picture(e);
        }
        Ok(())
    })?;
    change_all_loads(&html, |_, _| Some(String::new()))
}
