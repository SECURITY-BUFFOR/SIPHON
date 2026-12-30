//! A page with its files as one finished text.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lol_html::html_content::{Comment, ContentType, Element, TextChunk};
use lol_html::{RewriteStrSettings, doc_comments, element, rewrite_str, text};
use siphon_crypto::hash::random_hex;
use siphon_protocol::text;

use super::address::{self, Address, Loads};
use super::inspect::{attribute, codes_in_text, few_attributes, is_code, messages};
use super::{Brand, FINISHED_MAX, Files, HTML_MAX, Kind, Once, View, megabytes};
use crate::{ApiError, code};

/// How deep styles may import each other.
const DEPTH_MAX: usize = 5;
/// How deep HTML may stand in other HTML as a text, like that for Outlook in a comment. In a
/// comment there is no other one, and in a `noscript` neither.
pub const NESTED_MAX: usize = 3;
/// Shown where a company has no logo: a transparent dot.
const NO_LOGO: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff!\xf9\x04\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x01D\0;";
/// Its name among the pictures of an email. No file of an email has a colon in its path.
const LOGO: &str = "company:logo";
const NOT_SHOWN: &str = "display:none!important";
/// A QR code that somebody wrote into the text of an email.
const CODE: &str = "<img src=\"{{ qrcode }}\" alt=\"QR code\" width=\"180\" height=\"180\">";
/// What a QR code says as long as nobody gets the email.
const SAMPLE_CODE: &str = "https://www.example.com/";

/// What a page needs, in the order of the page.
#[derive(Debug, Default)]
pub struct Needs {
    /// Files that are there.
    pub used: BTreeSet<String>,
    pub missing: Vec<String>,
    /// Addresses on other servers.
    pub elsewhere: Vec<String>,
}

/// A picture that an email brings along.
#[derive(Clone, Debug)]
pub struct Attached {
    /// The email shows it as `cid:` with this.
    pub id: String,
    pub name: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The pictures of an email, each only once.
struct Attachments {
    /// Tells them from the pictures of other emails.
    mark: String,
    /// Which address stands for which file.
    addresses: HashMap<String, String>,
    list: Vec<Attached>,
}

impl Attachments {
    fn new() -> Self {
        Self {
            mark: random_hex(8),
            addresses: HashMap::new(),
            list: Vec::new(),
        }
    }

    /// The address of a picture in the email.
    fn add(&mut self, path: &str, name: &str, content_type: &str, data: &[u8]) -> String {
        if let Some(address) = self.addresses.get(path) {
            return address.clone();
        }
        let id = format!("image{}@{}", self.list.len() + 1, self.mark);
        let address = format!("cid:{id}");
        self.addresses.insert(path.into(), address.clone());
        self.list.push(Attached {
            id,
            name: name.into(),
            content_type: content_type.into(),
            data: data.into(),
        });
        address
    }
}

/// Puts files into a page, as long as there is room.
struct Packer<'a> {
    kind: Kind,
    files: &'a Files,
    /// Files go beside the email and not into it.
    attached: Option<RefCell<Attachments>>,
    /// Only finds out what there is to do. Reads every file once.
    looks: bool,
    /// Bytes that are left.
    room: Cell<usize>,
    full: Cell<bool>,
    used: RefCell<BTreeSet<String>>,
    missing: RefCell<Once>,
    elsewhere: RefCell<Once>,
}

impl<'a> Packer<'a> {
    fn new(kind: Kind, files: &'a Files, used: usize) -> Self {
        Self {
            kind,
            files,
            attached: None,
            room: Cell::new(FINISHED_MAX.saturating_sub(used)),
            full: Cell::new(false),
            looks: false,
            used: RefCell::default(),
            missing: RefCell::default(),
            elsewhere: RefCell::default(),
        }
    }

    fn encoded(&self, content_type: &str, data: &[u8]) -> Option<String> {
        if self.looks {
            return None;
        }
        let size = data.len().div_ceil(3) * 4;
        let Some(room) = self.room.get().checked_sub(size) else {
            self.full.set(true);
            return None;
        };
        self.room.set(room);
        Some(format!(
            "data:{content_type};base64,{}",
            STANDARD.encode(data)
        ))
    }

    /// The file behind an address in a file in `folder`. `above` are the styles that import it.
    fn file(&self, address: &str, folder: &str, style: bool, above: &[&str]) -> Option<String> {
        if self.full.get() {
            return None;
        }
        let read = match self.kind {
            Kind::Page => address::read(address, folder),
            Kind::Email => address::read_in_email(address, folder),
        };
        let path = match read {
            Address::File(path) => path,
            Address::Elsewhere(address) => {
                self.elsewhere.borrow_mut().push(address);
                return None;
            }
            Address::Nothing => return None,
        };
        let Some(file) = self.files.get(&path) else {
            self.missing.borrow_mut().push(path);
            return None;
        };
        if !self.used.borrow_mut().insert(path.clone()) && self.looks {
            return None;
        }
        if !style && file.content_type != "text/css" {
            if let Some(attached) = &self.attached {
                let name = path.rsplit('/').next().unwrap_or(&path);
                let mut attached = attached.borrow_mut();
                return Some(attached.add(&path, name, &file.content_type, &file.data));
            }
            let packed = self.encoded(&file.content_type, &file.data)?;
            // A part of a drawing.
            let part = address.split_once('#').map(|(_, part)| part);
            let part = part.filter(|_| file.content_type == "image/svg+xml");
            return Some(part.map_or(packed.clone(), |part| format!("{packed}#{part}")));
        }
        if self.kind == Kind::Email {
            // No mail program would read it.
            return None;
        }
        if above.contains(&path.as_str()) || above.len() >= DEPTH_MAX {
            return None;
        }
        let text = String::from_utf8_lossy(&file.data);
        let above: Vec<&str> = above.iter().copied().chain([path.as_str()]).collect();
        let packed = self.style(&text, address::folder(&path), &above);
        let packed = packed.as_deref().unwrap_or(&text);
        self.encoded("text/css;charset=utf-8", packed.as_bytes())
    }

    fn style(&self, text: &str, folder: &str, above: &[&str]) -> Option<String> {
        address::in_style(text, |a| self.file(a, folder, is_style(a), above))
    }
}

/// Whether the address in an `@import` or `url()` is one of a style.
fn is_style(address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    path.to_lowercase().ends_with(".css")
}

/// Asks for every address that an element loads. The function also hears whether it is a style.
fn change_loads(
    e: &mut Element<'_, '_>,
    kind: Kind,
    mut change: impl FnMut(&str, bool) -> Option<String>,
) -> Result<(), ApiError> {
    let tag = e.tag_name();
    let rel = attribute(e, "rel").unwrap_or_default();
    let sheet = tag == "link" && rel.to_lowercase().contains("stylesheet");
    let names: Vec<String> = e.attributes().iter().map(|a| a.name()).collect();
    for name in names {
        let loads = match kind {
            Kind::Page => address::loads(&tag, &name, &rel),
            Kind::Email => address::loads_in_email(&tag, &name),
        };
        if loads == Loads::Nothing && name != "style" {
            continue;
        }
        let value = attribute(e, &name).unwrap_or_default();
        let new = match loads {
            Loads::One => change(&value, sheet),
            Loads::Set => address::in_set(&value, |a| change(a, false)),
            Loads::Nothing => address::in_style(&value, |a| change(a, is_style(a))),
        };
        if let Some(new) = new {
            set(e, &name, &new)?;
            // They are about the file as it was, on a server.
            for name in ["integrity", "crossorigin"] {
                if ["link", "script"].contains(&tag.as_str()) {
                    e.remove_attribute(name);
                }
            }
        }
    }
    Ok(())
}

type Change<'a> = &'a mut dyn FnMut(&str, bool) -> Option<String>;

/// Asks for every address that any program may load, in the HTML and in its styles.
pub fn change_all_loads(
    html: &str,
    mut change: impl FnMut(&str, bool) -> Option<String>,
) -> Result<String, ApiError> {
    change_nested(html, &RefCell::new(&mut change), 0)
}

/// The same page when the files with these paths are in a folder with this name, which ends with
/// a slash.
pub fn into_folder(
    html: &str,
    folder: &str,
    moved: impl Fn(&str) -> bool,
) -> Result<String, ApiError> {
    change_all_loads(html, |address, _| {
        let path = address::file_path(address).filter(|path| moved(path))?;
        let parts = path.split('/').map(urlencoding::encode);
        let path = parts.collect::<Vec<_>>().join("/");
        let rest = address.find(['?', '#']).map_or("", |at| &address[at..]);
        Some(format!("{folder}{path}{rest}"))
    })
}

fn change_nested(
    html: &str,
    change: &RefCell<Change<'_>>,
    depth: usize,
) -> Result<String, ApiError> {
    if depth > NESTED_MAX {
        return Ok(String::new());
    }
    let failed: RefCell<Option<ApiError>> = RefCell::default();
    let stop = |error| {
        *failed.borrow_mut() = Some(error);
        "stopped".into()
    };
    let (style, text) = (RefCell::new(String::new()), RefCell::new(String::new()));
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let changed = few_attributes(e);
            let changed =
                changed.and_then(|()| change_loads(e, Kind::Email, &mut *change.borrow_mut()));
            changed.map_err(stop)
        }))
        .append_element_content_handler(text!("style", |t| {
            replace_text(t, &style, |text| {
                Ok(address::in_style(text, |a| {
                    change.borrow_mut()(a, is_style(a))
                }))
            })
            .map_err(stop)
        }))
        .append_element_content_handler(text!("noscript, noembed, noframes", |t| {
            replace_text(t, &text, |html| {
                change_nested(html, change, depth + 1).map(Some)
            })
            .map_err(stop)
        }))
        .append_document_content_handler(doc_comments!(|c| {
            replace_for_outlook(c, |html| change_nested(html, change, depth + 1)).map_err(stop)
        }));
    let changed = rewrite_str(html, settings);
    match failed.take() {
        Some(error) => Err(error),
        None => changed.map_err(unreadable),
    }
}

/// Gives the whole text of an element like `<style>`, which comes in parts, to a function that
/// may change it.
fn replace_text(
    t: &mut TextChunk<'_>,
    parts: &RefCell<String>,
    change: impl FnOnce(&str) -> Result<Option<String>, ApiError>,
) -> Result<(), ApiError> {
    parts.borrow_mut().push_str(t.as_str());
    if !t.last_in_text_node() {
        t.remove();
        return Ok(());
    }
    let text = parts.take();
    let new = change(&text)?.unwrap_or(text);
    t.replace(&new, ContentType::Html);
    Ok(())
}

/// Gives the HTML in a comment that only Outlook reads to a function that changes it.
fn replace_for_outlook(
    c: &mut Comment<'_>,
    change: impl FnOnce(&str) -> Result<String, ApiError>,
) -> Result<(), ApiError> {
    let text = c.text();
    let Some(place) = address::for_outlook(&text) else {
        return Ok(());
    };
    let new = change(&text[place.clone()])?;
    let new = format!("{}{new}{}", &text[..place.start], &text[place.end..]);
    if new != text {
        // It must not end the comment.
        let new = new.replace("-->", "--&gt;").replace("--!>", "--!&gt;");
        c.set_text(&new).map_err(unreadable)?;
    }
    Ok(())
}

/// Shows the text for a picture in its place.
pub fn replace_picture(e: &mut Element<'_, '_>) {
    let text = e.get_attribute("alt").unwrap_or_default();
    e.replace(&text.replace('<', "&lt;"), ContentType::Html);
}

/// What is not here is left out of an email, so that opening it asks no server. `nested` is
/// true in the parts for Outlook.
fn leave_out(e: &mut Element<'_, '_>, nested: bool) -> Result<(), ApiError> {
    let tag = e.tag_name();
    if ["link", "base"].contains(&tag.as_str()) || refreshes(e) {
        e.remove();
        return Ok(());
    }
    if tag == "noscript" && !nested {
        // Nobody has scripts in an email. The preview has, and would not show it.
        e.remove_and_keep_content();
        return Ok(());
    }
    let mut gone = false;
    change_loads(e, Kind::Email, |address, _| {
        let there = outside(address)?;
        gone = true;
        Some(there)
    })?;
    if tag == "img" && gone {
        replace_picture(e);
    }
    Ok(())
}

/// Whether this is an instruction to open another page after a while.
fn refreshes(e: &Element<'_, '_>) -> bool {
    let name = attribute(e, "http-equiv").unwrap_or_default();
    e.tag_name() == "meta" && name.trim().eq_ignore_ascii_case("refresh")
}

/// Nothing, in place of an address that leads out of the email.
fn outside(address: &str) -> Option<String> {
    match address::read_in_email(address, "") {
        Address::Nothing => None,
        Address::File(_) | Address::Elsewhere(_) => Some(String::new()),
    }
}

pub fn unreadable(error: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request(format!("This page cannot be read: {error}."))
}

pub fn set(e: &mut Element<'_, '_>, name: &str, value: &str) -> Result<(), ApiError> {
    // Quotation marks are escaped by the library.
    let value = value.replace('&', "&amp;");
    e.set_attribute(name, &value).map_err(unreadable)
}

pub fn not_too_long(html: &str, kind: Kind) -> Result<(), ApiError> {
    if html.len() <= HTML_MAX {
        return Ok(());
    }
    Err(ApiError::bad_request(format!(
        "This {} has {} of HTML. It can have up to {}. Images in the text make it large: save \
         them as files.",
        kind.name(),
        megabytes(html.len()),
        megabytes(HTML_MAX)
    )))
}

/// What a page needs, and what its styles need.
pub fn needs(html: &str, files: &Files) -> Needs {
    needs_as(html, files, Kind::Page, View::Page)
}

/// What an email needs.
pub fn needs_of_email(html: &str, files: &Files) -> Needs {
    needs_as(html, files, Kind::Email, View::Email)
}

fn needs_as(html: &str, files: &Files, kind: Kind, view: View) -> Needs {
    let packer = Packer {
        looks: true,
        ..Packer::new(kind, files, 0)
    };
    // What it finds until something does not work is still right.
    let _ = pack(html, &packer, view, 0);
    Needs {
        used: packer.used.take(),
        missing: packer.missing.take().list,
        elsewhere: packer.elsewhere.take().list,
    }
}

/// The finished page. Placeholders about people stay, everything about the company is filled in.
pub fn render(html: &str, files: &Files, brand: &Brand, view: View) -> Result<String, ApiError> {
    let kind = match view {
        View::Email => Kind::Email,
        _ => Kind::Page,
    };
    finish(&Packer::new(kind, files, html.len()), html, brand, view)
}

/// An email as it is sent, and the pictures that go with it.
pub fn render_email(
    html: &str,
    files: &Files,
    brand: &Brand,
) -> Result<(String, Vec<Attached>), ApiError> {
    let packer = Packer {
        attached: Some(RefCell::new(Attachments::new())),
        ..Packer::new(Kind::Email, files, html.len())
    };
    let email = finish(&packer, html, brand, View::Email)?;
    let attached = packer.attached.map(|a| a.into_inner().list);
    Ok((email, attached.unwrap_or_default()))
}

/// The address under which a page shows the logo.
fn logo(packer: &Packer<'_>, brand: &Brand) -> String {
    let logo = brand.logo.as_ref();
    let (content_type, data) = match logo {
        Some(l) => (l.content_type.as_str(), l.data.as_slice()),
        None => ("image/gif", NO_LOGO),
    };
    match &packer.attached {
        Some(attached) => {
            let kind = content_type.split(['/', '+']).nth(1).unwrap_or_default();
            let name = format!("logo.{}", kind.replace("jpeg", "jpg"));
            let mut attached = attached.borrow_mut();
            attached.add(LOGO, &name, content_type, data)
        }
        None => format!("data:{content_type};base64,{}", STANDARD.encode(data)),
    }
}

fn finish(packer: &Packer<'_>, html: &str, brand: &Brand, view: View) -> Result<String, ApiError> {
    let kind = packer.kind;
    not_too_long(html, kind)?;
    let page = pack(html, packer, view, 0)?;
    let placeholders = text::placeholders(&page);
    let shows_logo = placeholders.iter().any(|(_, name)| *name == "company.logo");
    let logo = shows_logo.then(|| logo(packer, brand));
    let logo = logo.unwrap_or_default();
    let value = |name: &str| match name {
        "company.name" => Some(brand.name.as_str()),
        "company.support_address" => Some(brand.support_address.as_str()),
        "company.logo" => Some(logo.as_str()),
        "company.colour" => Some(brand.colour.as_str()),
        text::MESSAGE if view == View::Page => Some(""),
        _ => None,
    };
    let filled: usize = placeholders
        .iter()
        .filter_map(|(_, name)| value(name))
        .map(str::len)
        .sum();
    if packer.full.get() || page.len() + filled > FINISHED_MAX {
        let files = packer
            .files
            .iter()
            .map(|(path, f)| (path.as_str(), f.data.len()));
        let logo = brand.logo.iter().map(|l| ("the logo", l.data.len()));
        let largest = files.chain(logo).max_by_key(|(_, size)| *size);
        let hint = largest.map_or(String::new(), |(path, size)| {
            format!(" The largest file is {path} ({}).", megabytes(size))
        });
        return Err(ApiError::bad_request(format!(
            "With all its files, this {} has more than {}.{hint} Use smaller images, or each \
             one less often.",
            kind.name(),
            megabytes(FINISHED_MAX)
        )));
    }
    Ok(text::fill(&page, |name| value(name).map(String::from)))
}

/// Everything about a form that would send it somewhere else.
fn send_here(e: &mut Element<'_, '_>) -> Result<(), ApiError> {
    let is_form = e.tag_name() == "form";
    if is_form {
        // Agents read UTF-8, so nothing else may be asked for.
        for name in ["action", "target", "accept-charset"] {
            e.remove_attribute(name);
        }
        let method = e.get_attribute("method").unwrap_or_default();
        if !method.trim().eq_ignore_ascii_case("post") {
            set(e, "method", "post")?;
        }
    }
    for name in ["formaction", "formmethod", "formtarget"] {
        e.remove_attribute(name);
    }
    for name in ["enctype", "formenctype"] {
        let plain = e.get_attribute(name);
        if plain.is_some_and(|kind| kind.trim().eq_ignore_ascii_case("text/plain")) {
            e.remove_attribute(name);
        }
    }
    Ok(())
}

/// Whether an address runs a script.
pub fn is_script(address: &str) -> bool {
    let start: String = address.chars().filter(|c| *c > ' ').take(11).collect();
    start.eq_ignore_ascii_case("javascript:")
}

/// Takes out whatever runs or leads away. Returns whether the element itself is gone.
fn calm(e: &mut Element<'_, '_>) -> bool {
    let tag = e.tag_name();
    if ["script", "base"].contains(&tag.as_str()) || tag == "meta" && e.has_attribute("http-equiv")
    {
        e.remove();
        return true;
    }
    let names: Vec<String> = e.attributes().iter().map(|a| a.name()).collect();
    for name in names {
        if name.starts_with("on") || attribute(e, &name).is_some_and(|v| is_script(&v)) {
            e.remove_attribute(&name);
        }
    }
    false
}

/// The page without instructions to open another one after a while.
pub fn without_refresh(html: &str) -> Result<String, ApiError> {
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("meta[http-equiv]", |e| {
            if refreshes(e) {
                e.remove();
            }
            Ok(())
        }));
    rewrite_str(html, settings).map_err(unreadable)
}

/// `depth` says how often this HTML stands in other HTML.
fn pack(html: &str, packer: &Packer<'_>, view: View, depth: usize) -> Result<String, ApiError> {
    if depth > NESTED_MAX {
        return Ok(String::new());
    }
    let with_codes = match view {
        View::Email => {
            let codes = codes_in_text(html).into_iter();
            address::replaced(html, codes.map(|place| (place, CODE.into())).collect())
        }
        _ => None,
    };
    let html = with_codes.as_deref().unwrap_or(html);
    let messages = match view {
        View::Email => BTreeMap::new(),
        _ => messages(html),
    };
    let placeholder = format!("{{{{ {} }}}}", text::MESSAGE);
    // Whether the message still needs a place.
    let written = text::placeholders(html)
        .iter()
        .any(|(_, n)| *n == text::MESSAGE);
    let homeless = Cell::new(view == View::Again && messages.is_empty() && !written);
    let failed: RefCell<Option<ApiError>> = RefCell::default();
    // Positions are asked for in order, so every part of the text is counted once.
    let counted = Cell::new((0, 0));
    let change = |e: &mut Element<'_, '_>| -> Result<(), ApiError> {
        few_attributes(e)?;
        let at = e.source_location().bytes().start;
        if view == View::Design {
            if calm(e) {
                return Ok(());
            }
            let (from, units) = counted.get();
            let units = units + html[from..at].encode_utf16().count();
            counted.set((at, units));
            set(e, "data-at", &units.to_string())?;
            if e.tag_name() == "img" && attribute(e, "src").is_some_and(|src| is_code(&src)) {
                let sample = STANDARD.encode(code::png(SAMPLE_CODE));
                set(e, "src", &format!("data:image/png;base64,{sample}"))?;
            }
        }
        if view == View::Email {
            // One picture is enough: few programs choose among several.
            e.remove_attribute("srcset");
        }
        change_loads(e, packer.kind, |a, style| packer.file(a, "", style, &[]))?;
        if view == View::Email {
            return leave_out(e, depth > 0);
        }
        send_here(e)?;
        if let Some(place) = messages.get(&at) {
            match view {
                View::Page if !place.holds_form => {
                    let style = attribute(e, "style").unwrap_or_default();
                    let style = style.trim().trim_end_matches(';');
                    let apart = if style.is_empty() { "" } else { ";" };
                    set(e, "style", &format!("{style}{apart}{NOT_SHOWN}"))?;
                }
                View::Again => {
                    e.remove_attribute("hidden");
                    if place.closed && !place.holds_form {
                        e.set_inner_content(&placeholder, ContentType::Html);
                    } else {
                        e.prepend(&placeholder, ContentType::Html);
                    }
                }
                _ => {}
            }
        } else if homeless.get() && e.tag_name() == "form" {
            homeless.set(false);
            let alert = format!("<p role=\"alert\">{placeholder}</p>");
            e.prepend(&alert, ContentType::Html);
        }
        Ok(())
    };
    let stop = |error| {
        *failed.borrow_mut() = Some(error);
        "stopped".into()
    };
    let (style, text) = (RefCell::new(String::new()), RefCell::new(String::new()));
    let mut settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| change(e).map_err(stop)))
        .append_element_content_handler(text!("style", |t| {
            replace_text(t, &style, |text| {
                let new = packer.style(text, "", &[]);
                if view != View::Email {
                    return Ok(new);
                }
                let new = new.unwrap_or_else(|| text.into());
                Ok(Some(address::in_style(&new, outside).unwrap_or(new)))
            })
            .map_err(stop)
        }));
    if view == View::Email {
        settings = settings
            .append_element_content_handler(text!("noscript, noembed, noframes", |t| {
                replace_text(t, &text, |html| {
                    pack(html, packer, view, depth + 1).map(Some)
                })
                .map_err(stop)
            }))
            .append_document_content_handler(doc_comments!(|c| {
                replace_for_outlook(c, |html| pack(html, packer, view, depth + 1)).map_err(stop)
            }));
    }
    let packed = rewrite_str(html, settings);
    if let Some(error) = failed.take() {
        return Err(error);
    }
    packed.map_err(unreadable)
}
