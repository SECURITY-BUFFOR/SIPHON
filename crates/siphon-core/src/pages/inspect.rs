//! What a page asks people, what it needs, and what is wrong with it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use html_escape::decode_html_entities;
use lol_html::html_content::{Element, TextType};
use lol_html::{
    RewriteStrSettings, doc_comments, doc_text, doctype, element, end_tag, rewrite_str,
};
use siphon_protocol::rules::Handling;
use siphon_protocol::text;

use super::address::{self, Address, Loads};
use super::{
    ATTRIBUTES_MAX, Choice, FIELDS_MAX, Input, Inspection, Kind, Once, Problem, StageField,
};
use crate::ApiError;
use crate::people::table::extra_name;

/// More inputs are not looked at. A page with so many cannot be saved anyway.
const INPUTS_MAX: usize = 20 * FIELDS_MAX;
/// Longest label, in characters.
const LABEL_MAX: usize = 100;
/// More text than this is not kept of a label, a button or an option.
const TEXT_MAX: usize = 10 * LABEL_MAX;
/// More answers to choose from are not looked at.
const OPTIONS_MAX: usize = 5000;
/// Nobody reads more.
pub const PROBLEMS_MAX: usize = 100;

/// Kinds of `<input>` that people cannot fill in.
const NOT_FILLED_IN: [&str; 5] = ["hidden", "submit", "button", "reset", "image"];
const KINDS: [&str; 16] = [
    "checkbox",
    "color",
    "date",
    "datetime-local",
    "email",
    "file",
    "month",
    "number",
    "password",
    "radio",
    "range",
    "search",
    "tel",
    "time",
    "url",
    "week",
];

/// An input as it stands in the page.
pub struct Found {
    pub name: String,
    kind: String,
    pub id: Option<String>,
    /// The label around it, and its text up to here.
    around: Option<(usize, String)>,
    legend: Option<usize>,
    /// `aria-label`, else `placeholder`.
    own_label: String,
    autocomplete: String,
    longest: Option<usize>,
    /// The form around it.
    pub form: Option<usize>,
    /// The id in its own `form` attribute.
    wanted: Option<String>,
    pub at: usize,
    /// The `value` of a box to tick.
    value: Option<String>,
}

/// An `<option>`.
struct Offered {
    /// The number of its input.
    select: usize,
    value: Option<String>,
    label: Option<String>,
    text: String,
}

impl Found {
    fn is_ticked(&self) -> bool {
        ["radio", "checkbox"].contains(&self.kind.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ButtonKind {
    Link,
    /// A link that looks like a button.
    ButtonLink,
    /// Something with `role="button"`.
    Role,
    /// A button that needs a script.
    Button,
    /// It sends its form.
    Submit,
}

pub struct Button {
    pub kind: ButtonKind,
    /// Its attributes that say something, and then what stands in it.
    pub text: String,
    /// Where the second begins.
    content: usize,
    /// What it sends when it is pressed: its name and value. Not for a picture, which sends the
    /// place where somebody pressed.
    sends: Option<(String, String)>,
    legend: Option<usize>,
    form: Option<usize>,
    wanted: Option<String>,
    pub at: usize,
}

pub struct Form {
    pub id: Option<String>,
    /// Where its content ends.
    pub end: Option<usize>,
}

/// Where the parts of a page begin and end.
#[derive(Default)]
pub struct Frame {
    /// Behind the last thing that has to stand before the content.
    pub head: usize,
    pub body: Option<usize>,
    pub end: Option<usize>,
}

/// The place for the message of a rule.
#[derive(Clone, Copy, Debug, Default)]
pub struct MessagePlace {
    /// It has an end tag, so its content can be replaced.
    pub closed: bool,
    pub holds_form: bool,
}

/// `html`, `body`, or a box that began before anything that people can see.
pub struct Cover {
    pub at: usize,
    /// Its start tag.
    pub tag: Range<usize>,
    pub is_page: bool,
    pub style: Option<String>,
    pub hidden: bool,
    /// How much there was to see when it ended.
    end: Option<usize>,
}

#[derive(Default)]
pub struct Reading {
    pub title: Option<String>,
    in_title: bool,
    /// Whether there is anything to read.
    pub has_text: bool,
    pub frame: Frame,
    pub inputs: Vec<Found>,
    options: Vec<Offered>,
    /// The list around, by the number of its input.
    select: Option<usize>,
    in_option: bool,
    pub buttons: Vec<Button>,
    open_button: Option<usize>,
    pub forms: Vec<Form>,
    /// Where each `id` of a form is.
    form_ids: HashMap<String, usize>,
    /// Styles in the page with their place.
    pub styles: Vec<(usize, String)>,
    covers: Vec<Cover>,
    /// How much there is to see up to here: texts, pictures and inputs.
    visible: usize,
    /// The element around that browsers with scripts do not show.
    without_scripts: Option<usize>,
    /// What each label is for, and its text.
    labels: Vec<(Option<String>, String)>,
    /// The first label with a text for each `id`.
    label_for: HashMap<String, String>,
    legends: Vec<String>,
    label: Option<usize>,
    legend: Option<usize>,
    in_legend: bool,
    /// In an element whose text belongs to no label.
    quiet: bool,
    form: Option<usize>,
    messages: BTreeMap<usize, MessagePlace>,
    open_messages: HashSet<usize>,
    /// Those that began after the last form, and whether they are paragraphs.
    new_messages: Vec<(usize, bool)>,
    /// The element whose text is a style or a script, and where that text is.
    raw: Option<&'static str>,
    raw_places: Vec<(&'static str, Range<usize>)>,
    style: String,
    comments: Vec<((), Range<usize>)>,
    /// Attributes whose placeholders are no text for people: name and place.
    bare: Vec<(String, Range<usize>)>,
    /// The attributes that load something in an email.
    loading: Vec<(String, Range<usize>)>,
    /// The addresses of links, and whether they begin with something else than `{{ link }}`.
    links: Vec<(bool, Range<usize>)>,
    /// The addresses of pictures that are a QR code and nothing else.
    codes: Vec<((), Range<usize>)>,
    /// Start tags with placeholders, and the values in them that have quotation marks.
    tags: Vec<((), Range<usize>)>,
    quoted: Vec<((), Range<usize>)>,
    elsewhere: Once,
    files: Once,
    problems: Vec<(usize, String)>,
}

pub fn attribute(e: &Element<'_, '_>, name: &str) -> Option<String> {
    let value = e.get_attribute(name)?;
    // Browsers do the same with it, and the database takes none.
    Some(decode_html_entities(&value).replace('\0', "\u{fffd}"))
}

/// An element with more attributes would take very long, and no page needs one.
pub fn few_attributes(e: &Element<'_, '_>) -> Result<(), ApiError> {
    let count = e.attributes().len();
    if count <= ATTRIBUTES_MAX {
        return Ok(());
    }
    Err(ApiError::bad_request(format!(
        "This page has an element with {count} attributes. It can have up to {ATTRIBUTES_MAX}."
    )))
}

impl Reading {
    fn load(&mut self, address: &str) {
        match address::read(address, "") {
            Address::File(path) => self.files.push(path),
            Address::Elsewhere(address) => self.elsewhere.push(address),
            Address::Nothing => {}
        }
    }

    /// What this element adds to what people see, and whether everything they see is in it.
    fn cover(&mut self, e: &Element<'_, '_>, tag: &str, place: Range<usize>) {
        if ["noscript", "template"].contains(&tag) && self.without_scripts.is_none() {
            self.without_scripts = Some(place.start);
        }
        let is_page = ["html", "body"].contains(&tag);
        if is_page || self.visible == 0 && e.can_have_content() {
            self.covers.push(Cover {
                at: place.start,
                tag: place,
                is_page,
                style: attribute(e, "style"),
                hidden: e.has_attribute("hidden"),
                end: None,
            });
        }
        let shows = match tag {
            "img" | "video" | "select" | "textarea" | "button" => true,
            "input" => !attribute(e, "type").is_some_and(|t| t.eq_ignore_ascii_case("hidden")),
            _ => false,
        };
        self.visible += usize::from(shows && self.without_scripts.is_none());
    }

    /// The page, and every box that holds all there is to see.
    pub fn covers(&self) -> impl Iterator<Item = &Cover> {
        let all = |c: &&Cover| {
            c.is_page || self.visible > 0 && c.end.is_none_or(|seen| seen == self.visible)
        };
        self.covers.iter().filter(all)
    }

    fn start(&mut self, html: &str, e: &Element<'_, '_>, tag: &str) {
        let place = e.source_location().bytes();
        let at = place.start;
        self.cover(e, tag, place.clone());
        if let Err(too_many) = few_attributes(e) {
            self.problems.push((at, too_many.message().to_string()));
        }
        if html[place.clone()].contains("{{") {
            self.tags.push(((), place.clone()));
        }
        let rel = attribute(e, "rel").unwrap_or_default();
        for a in e.attributes() {
            let name = a.name();
            let place = a
                .value_source_location()
                .map_or(place.clone(), |l| l.bytes());
            let before = place.start.checked_sub(1).map(|at| html.as_bytes()[at]);
            if matches!(before, Some(b'"' | b'\'')) {
                self.quoted.push(((), place.clone()));
            }
            let value = a.value();
            let value = decode_html_entities(&value);
            if name.starts_with("on")
                || ["href", "src", "srcdoc", "srcset", "style"].contains(&name.as_str())
            {
                self.bare.push((name.clone(), place.clone()));
            }
            if address::loads_in_email(tag, &name) != Loads::Nothing {
                self.loading.push((name.clone(), place.clone()));
            }
            if name == "href" && address::is_link(tag) {
                let name = value.trim_start().strip_prefix("{{");
                let whole = name.is_some_and(|name| name.trim_start().starts_with(text::LINK));
                self.links.push((!whole, place.clone()));
            }
            if tag == "img" && name == "src" && is_code(&value) {
                self.codes.push(((), place.clone()));
            }
            let load = address::loads(tag, &name, &rel);
            match (load, address::read(&value, "")) {
                (Loads::One, Address::Elsewhere(a)) if tag == "script" => {
                    let host = address::host(&a);
                    let text = format!(
                        "This script comes from {host}. Remove it, or upload it as a file."
                    );
                    self.problems.push((place.start, text));
                }
                (Loads::One, _) => self.load(&value),
                (Loads::Set, _) => {
                    address::in_set(&value, |a| {
                        self.load(a);
                        None
                    });
                }
                (Loads::Nothing, Address::Elsewhere(a))
                    if (tag == "form" && name == "action") || name == "formaction" =>
                {
                    let host = address::host(&a);
                    let text = format!(
                        "This would send the answers to {host}. Remove “{name}”: they come to \
                         SIPHON without it."
                    );
                    self.problems.push((place.start, text));
                }
                _ => {}
            }
            if name == "style" {
                address::in_style(&value, |a| {
                    self.load(a);
                    None
                });
            }
        }
        if e.has_attribute("data-message") {
            self.messages.insert(at, MessagePlace::default());
        }
        match tag {
            "form" => {
                // A form in a form is none.
                if self.form.is_none() {
                    self.form = Some(self.forms.len());
                    let id = attribute(e, "id");
                    if let Some(id) = id.clone() {
                        self.form_ids.entry(id).or_insert(self.forms.len());
                    }
                    self.forms.push(Form { id, end: None });
                }
                for (open, is_paragraph) in std::mem::take(&mut self.new_messages) {
                    if is_paragraph {
                        // Browsers end it here, even when its end tag comes later.
                        self.open_messages.remove(&open);
                    } else if self.open_messages.contains(&open) {
                        self.messages.entry(open).or_default().holds_form = true;
                    }
                }
            }
            "label" => {
                self.label = Some(self.labels.len());
                self.labels.push((attribute(e, "for"), String::new()));
                self.quiet = false;
            }
            "fieldset" => self.legend = None,
            "legend" => {
                self.legend = Some(self.legends.len());
                self.legends.push(String::new());
                (self.in_legend, self.quiet) = (true, false);
            }
            "datalist" => self.quiet = true,
            "title" if self.title.is_none() => {
                (self.title, self.in_title) = (Some(String::new()), true);
            }
            "html" | "body" => {
                self.frame.head = self.frame.head.max(place.end);
                if tag == "body" {
                    self.frame.body = Some(place.end);
                }
            }
            "input" | "select" | "textarea" => {
                let before = self.inputs.len();
                self.input(e, tag, at);
                self.quiet = tag == "select";
                self.select = Some(before).filter(|b| self.quiet && *b < self.inputs.len());
                self.in_option = false;
            }
            // Often without an end tag.
            "optgroup" => self.in_option = false,
            "option" => self.option(e),
            _ => {}
        }
        if let Some(kind) = button_kind(e, tag) {
            if tag == "button" {
                self.quiet = true;
            }
            if e.can_have_content() {
                self.open_button = Some(self.buttons.len());
            }
            let text = ["aria-label", "value", "alt", "title"];
            let is_picture =
                attribute(e, "type").is_some_and(|t| t.trim().eq_ignore_ascii_case("image"));
            let name = attribute(e, "name").filter(|name| !name.trim().is_empty());
            let name = name.filter(|_| kind == ButtonKind::Submit && !is_picture);
            let text = text.into_iter().find_map(|name| attribute(e, name));
            let text = text.unwrap_or_default();
            self.buttons.push(Button {
                content: text.len(),
                sends: name.map(|name| (name, attribute(e, "value").unwrap_or_default())),
                legend: self.legend,
                kind,
                text,
                form: self.form,
                wanted: attribute(e, "form"),
                at,
            });
        }
    }

    /// The form that something belongs to.
    fn owner(&self, form: Option<usize>, wanted: Option<&String>) -> Option<usize> {
        match wanted {
            Some(id) => self.form_ids.get(id).copied(),
            None => form,
        }
    }

    pub fn form_of(&self, input: &Found) -> Option<usize> {
        self.owner(input.form, input.wanted.as_ref())
    }

    pub fn form_of_button(&self, button: &Button) -> Option<usize> {
        self.owner(button.form, button.wanted.as_ref())
    }

    fn input(&mut self, e: &Element<'_, '_>, tag: &str, at: usize) {
        if self.inputs.len() >= INPUTS_MAX {
            return;
        }
        let kind = match tag {
            "select" if e.has_attribute("multiple") => "select-multiple".into(),
            "input" => {
                let kind = attribute(e, "type")
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                if NOT_FILLED_IN.contains(&kind.as_str()) {
                    return;
                }
                let known = KINDS.contains(&kind.as_str());
                if known { kind } else { "text".into() }
            }
            tag => tag.to_string(),
        };
        let own_label = ["aria-label", "placeholder"].map(|name| attribute(e, name));
        let own_label = own_label.into_iter().flatten().map(|l| tidy(&l));
        self.inputs.push(Found {
            name: attribute(e, "name").unwrap_or_default(),
            kind,
            id: attribute(e, "id"),
            around: self.label.map(|l| (l, self.labels[l].1.clone())),
            legend: self.legend,
            own_label: own_label
                .into_iter()
                .find(|l| !l.is_empty())
                .unwrap_or_default(),
            autocomplete: attribute(e, "autocomplete")
                .unwrap_or_default()
                .to_lowercase(),
            longest: attribute(e, "maxlength").and_then(|m| m.trim().parse().ok()),
            form: self.form,
            wanted: attribute(e, "form"),
            at,
            value: attribute(e, "value"),
        });
    }

    fn option(&mut self, e: &Element<'_, '_>) {
        let list = self.select.filter(|_| self.options.len() < OPTIONS_MAX);
        let list = list.filter(|_| !e.has_attribute("disabled"));
        self.in_option = list.is_some();
        self.options.extend(list.map(|select| Offered {
            select,
            value: attribute(e, "value"),
            label: attribute(e, "label"),
            text: String::new(),
        }));
    }

    /// An element ends, by its own end tag or by the one of another element, which is at `place`.
    fn end(&mut self, tag: &str, at: usize, itself: bool, place: Range<usize>) {
        if self.open_messages.remove(&at) {
            self.messages.entry(at).or_default().closed = itself;
        }
        if let Ok(cover) = self.covers.binary_search_by_key(&at, |c| c.at) {
            self.covers[cover].end = Some(self.visible);
        }
        if self.without_scripts == Some(at) {
            self.without_scripts = None;
        }
        match tag {
            // Its end inside another element does not count for browsers.
            "form" => {
                if let Some(form) = self.form.and_then(|f| self.forms.get_mut(f)) {
                    form.end.get_or_insert(place.start);
                }
                if itself {
                    self.form = None;
                }
            }
            "head" => self.frame.head = self.frame.head.max(place.end),
            "body" | "html" => {
                self.frame.end.get_or_insert(place.start);
            }
            "title" => self.in_title = false,
            "label" => self.label = None,
            "legend" => self.in_legend = false,
            "fieldset" => self.legend = None,
            "option" => self.in_option = false,
            "select" => (self.quiet, self.in_option, self.select) = (false, false, None),
            "button" | "datalist" => self.quiet = false,
            "style" | "script" => {
                self.raw = None;
                if tag == "style" {
                    let style = std::mem::take(&mut self.style);
                    address::in_style(&style, |a| {
                        self.load(a);
                        None
                    });
                    let start = place.start.saturating_sub(style.len());
                    self.styles.push((start, style));
                }
            }
            _ => {}
        }
        if self.open_button.is_some_and(|b| self.buttons[b].at == at) {
            self.open_button = None;
        }
    }

    fn text(&mut self, text: &str, kind: TextType, place: Range<usize>) {
        if let Some(raw) = self.raw {
            if raw == "style" {
                self.style.push_str(text);
            }
            self.raw_places.push((raw, place));
            return;
        }
        if self.in_title
            && let Some(title) = &mut self.title
        {
            title.push_str(text);
        }
        if kind != TextType::Data {
            return;
        }
        let shows = !text.trim().is_empty();
        self.has_text |= shows;
        self.visible += usize::from(shows && self.without_scripts.is_none());
        if let Some(button) = self.open_button {
            let to = &mut self.buttons[button].text;
            if to.len() < TEXT_MAX {
                to.push_str(text);
            }
        }
        if let Some(option) = self.options.last_mut().filter(|_| self.in_option)
            && option.text.len() < TEXT_MAX
        {
            option.text.push_str(text);
        }
        if self.quiet {
            return;
        }
        let to = match (self.in_legend, self.legend, self.label) {
            (true, Some(legend), _) => &mut self.legends[legend],
            (_, _, Some(label)) => &mut self.labels[label].1,
            _ => return,
        };
        // Enough for a label, also when nobody closed it.
        if to.len() < TEXT_MAX {
            to.push_str(text);
        }
    }

    /// Buttons that are the answer themselves, such as “Yes” and “No”: the first one of each name.
    /// A button that everybody has to press says nothing, so there must be another one with the
    /// same name and another value.
    fn answers(&self) -> Vec<(&String, &Button)> {
        let sent = self.buttons.iter().filter_map(|b| {
            let (name, value) = b.sends.as_ref()?;
            self.form_of_button(b).map(|_| (name, value, b))
        });
        let mut first: HashMap<&String, (&String, &Button)> = HashMap::new();
        let mut found = BTreeMap::new();
        for (name, value, button) in sent {
            let (other, first) = *first.entry(name).or_insert((value, button));
            if other != value {
                found.entry(first.at).or_insert((name, first));
            }
        }
        found.into_values().collect()
    }

    /// What stands beside an input, if anything.
    fn beside(&self, input: &Found) -> Option<String> {
        let ticked = input.is_ticked();
        let named = input.id.as_ref().and_then(|id| self.label_for.get(id));
        let around = input.around.iter().flat_map(|(label, before)| {
            let whole = &self.labels[*label].1;
            // Behind a text field there are only hints.
            if ticked {
                [whole, whole]
            } else {
                [before, whole]
            }
        });
        let around = around.map(|text| tidy(text));
        let own = named.cloned().into_iter().chain(around);
        let mut own = own.chain([input.own_label.clone()]);
        own.find(|text| !text.is_empty())
    }

    pub fn label_of(&self, input: &Found, alone: bool) -> String {
        // One of several answers names itself, not the question.
        let label = if input.is_ticked() && !alone {
            let legend = input.legend.map(|l| tidy(&self.legends[l]));
            legend.filter(|text| !text.is_empty())
        } else {
            self.beside(input)
        };
        label.unwrap_or_else(|| tidy(&input.name))
    }

    /// What people can choose, by the name of the question. Nothing chosen is no choice.
    fn choices(&self) -> HashMap<&str, Vec<Choice>> {
        let options = self.options.iter().map(|o| {
            let shown = tidy(&o.text);
            let label = o.label.as_ref().map(|l| tidy(l));
            let value = o.value.clone().unwrap_or_else(|| in_one_line(&o.text));
            let text = label.filter(|l| !l.is_empty()).unwrap_or(shown);
            (self.inputs[o.select].name.as_str(), value, text)
        });
        let boxes = self.inputs.iter().filter(|i| i.is_ticked()).map(|i| {
            let value = i.value.clone().unwrap_or_else(|| "on".into());
            (i.name.as_str(), value, self.beside(i).unwrap_or_default())
        });
        let buttons = self.buttons.iter().filter_map(|b| {
            let (name, value) = b.sends.as_ref()?;
            Some((name.as_str(), value.clone(), tidy(&b.text[b.content..])))
        });
        let mut all: HashMap<&str, Vec<Choice>> = HashMap::new();
        for (name, value, text) in options.chain(boxes).chain(buttons) {
            if value.trim().is_empty() {
                continue;
            }
            let text = if text.is_empty() { tidy(&value) } else { text };
            all.entry(name).or_default().push(Choice { value, text });
        }
        all
    }

    fn suggest(&self, number: usize) -> Handling {
        let input = &self.inputs[number];
        let hint = |hint: &str| input.autocomplete.split_whitespace().any(|w| w == hint);
        let name = input.name.to_lowercase();
        let short = input.longest.is_some_and(|longest| longest <= 8);
        let named = |words: &[&str]| words.iter().any(|word| name.contains(word));
        let code = named(&["otp", "2fa"]) && (short || input.longest.is_none())
            || named(&["token", "kod"]) && short && !named(&["poczt"]);
        if hint("one-time-code")
            || code && ["text", "tel", "number", "password"].contains(&input.kind.as_str())
        {
            return Handling::OneTimeCode;
        }
        if input.kind == "password" {
            return Handling::Password;
        }
        let typed = |i: &Found| ["text", "email", "tel"].contains(&i.kind.as_str());
        let form = self.form_of(input);
        let later = self.inputs[number + 1..].iter();
        let same_form = later.filter(|i| self.form_of(i) == form);
        let mut next = same_form.filter(|i| typed(i) || i.kind == "password");
        let before_password = typed(input) && next.next().is_some_and(|i| i.kind == "password");
        if hint("username") || before_password {
            return Handling::Username;
        }
        Handling::Keep
    }
}

/// Whether something is there to be pressed.
fn button_kind(e: &Element<'_, '_>, tag: &str) -> Option<ButtonKind> {
    let kind = attribute(e, "type")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    match (tag, kind.as_str()) {
        ("button", "reset") => return None,
        ("button" | "input", "button") => return Some(ButtonKind::Button),
        ("button", _) | ("input", "submit" | "image") => return Some(ButtonKind::Submit),
        ("input", _) => return None,
        _ => {}
    }
    if attribute(e, "role").is_some_and(|r| r.trim().eq_ignore_ascii_case("button")) {
        return Some(ButtonKind::Role);
    }
    let goes = attribute(e, "href").is_some_and(|to| !to.is_empty() && !to.starts_with('#'));
    if tag != "a" || goes {
        return None;
    }
    let class = attribute(e, "class").unwrap_or_default().to_lowercase();
    let button = class.contains("btn") || class.contains("button");
    Some(if button {
        ButtonKind::ButtonLink
    } else {
        ButtonKind::Link
    })
}

/// Text as a browser shows it, and as it sends that of an option.
fn in_one_line(text: &str) -> String {
    let text = decode_html_entities(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ")
}

/// The text of a label in one line, without the marks around it.
pub fn tidy(text: &str) -> String {
    let line = in_one_line(text);
    let line = line.trim_end_matches(['*', ':', ' ']);
    let shown = line.chars().filter(|c| !c.is_control());
    shown.take(LABEL_MAX).collect()
}

/// Turns positions into lines. They may come in any order.
pub struct Lines(Vec<usize>);

impl Lines {
    pub fn of(html: &str) -> Self {
        Self(html.match_indices('\n').map(|(at, _)| at).collect())
    }

    pub fn line(&self, at: usize) -> u32 {
        let before = self.0.partition_point(|newline| *newline < at);
        u32::try_from(before + 1).unwrap_or(u32::MAX)
    }
}

pub fn read(html: &str) -> Reading {
    let reading = Rc::new(RefCell::new(Reading::default()));
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let tag = e.tag_name();
            let at = e.source_location().bytes().start;
            let mut r = reading.borrow_mut();
            r.start(html, e, &tag);
            if !e.can_have_content() {
                return Ok(());
            }
            if e.has_attribute("data-message") {
                r.open_messages.insert(at);
                r.new_messages.push((at, tag == "p"));
            }
            r.raw = match tag.as_str() {
                "style" => Some("style"),
                "script" => Some("script"),
                _ => None,
            };
            let reading = reading.clone();
            e.on_end_tag(end_tag!(move |end| {
                let place = end.source_location().bytes();
                reading.borrow_mut().end(&tag, at, end.name() == tag, place);
                Ok(())
            }))?;
            Ok(())
        }))
        .append_document_content_handler(doc_text!(|t| {
            let place = t.source_location().bytes();
            reading.borrow_mut().text(t.as_str(), t.text_type(), place);
            Ok(())
        }))
        .append_document_content_handler(doctype!(|d| {
            let end = d.source_location().bytes().end;
            reading.borrow_mut().frame.head = end;
            Ok(())
        }))
        .append_document_content_handler(doc_comments!(|c| {
            let place = c.source_location().bytes();
            reading.borrow_mut().comments.push(((), place));
            Ok(())
        }));
    let read = rewrite_str(html, settings);
    let mut reading = reading.take();
    if let Err(e) = read {
        let text = format!("This page cannot be read: {e}.");
        reading.problems.push((0, text));
    }
    for (id, text) in &reading.labels {
        let Some(id) = id else { continue };
        let text = tidy(text);
        if !text.is_empty() && !reading.label_for.contains_key(id) {
            reading.label_for.insert(id.clone(), text);
        }
    }
    reading
}

/// Every element that shows a message, by its position.
pub fn messages(html: &str) -> BTreeMap<usize, MessagePlace> {
    read(html).messages
}

/// What holds this place. The list is in the order of the page.
fn around<'a, T>(list: &'a [(T, Range<usize>)], place: &Range<usize>) -> Option<&'a T> {
    let before = list.partition_point(|(_, of)| of.start <= place.start);
    let (what, of) = list.get(before.checked_sub(1)?)?;
    (place.end <= of.end).then_some(what)
}

/// Whether the address of a picture stands for the QR code of a person.
pub fn is_code(address: &str) -> bool {
    let name = address.trim().strip_prefix("{{");
    let name = name.and_then(|name| name.strip_suffix("}}"));
    name.is_some_and(|name| name.trim() == text::QR_CODE)
}

/// Where a QR code stands in the text, and not as the address of a picture.
pub fn codes_in_text(html: &str) -> Vec<Range<usize>> {
    let all = text::placeholders(html).into_iter();
    let codes: Vec<_> = all.filter(|(_, name)| *name == text::QR_CODE).collect();
    if codes.is_empty() {
        return Vec::new();
    }
    let r = read(html);
    let places = codes.into_iter().map(|(place, _)| place);
    places
        .filter(|place| {
            around(&r.tags, place).is_none()
                && around(&r.raw_places, place).is_none()
                && around(&r.comments, place).is_none()
        })
        .collect()
}

pub fn known(name: &str, kind: Kind) -> bool {
    let extra = |name: &str| extra_name(name).is_some_and(|plain| plain == name);
    text::PERSON.contains(&name)
        || text::COMPANY.contains(&name)
        || match kind {
            Kind::Page => name == text::MESSAGE,
            Kind::Email => {
                [text::LINK, text::QR_CODE].contains(&name)
                    || name.strip_prefix(text::EXTRA).is_some_and(extra)
            }
        }
}

/// Every input of a page with a suggestion for what happens with it.
pub fn suggested(html: &str) -> Vec<StageField> {
    let inputs = inspect(html).inputs.into_iter();
    let fields = inputs.map(|i| StageField {
        name: i.name,
        label: i.label,
        handling: i.handling,
    });
    fields.collect()
}

/// The names of all placeholders outside of comments.
pub fn names<'a>(r: &Reading, html: &'a str) -> Vec<&'a str> {
    let all = text::placeholders(html).into_iter();
    let shown = all.filter(|(place, _)| around(&r.comments, place).is_none());
    shown.map(|(_, name)| name).collect()
}

/// Placeholders that would not be filled in, or not safely.
pub fn wrong_placeholders(r: &Reading, html: &str, kind: Kind) -> Vec<(usize, String)> {
    let mut wrong = Vec::new();
    for (place, name) in text::placeholders(html) {
        if around(&r.tags, &place).is_some() && around(&r.quoted, &place).is_none() {
            let text = format!(
                "“{name}” needs quotation marks around it, as in title=\"{{{{ {name} }}}}\"."
            );
            wrong.push((place.start, text));
            continue;
        }
        if around(&r.comments, &place).is_some() {
            continue;
        }
        let raw = around(&r.raw_places, &place).map(|tag| format!("a {tag}"));
        let mut bare = around(&r.bare, &place);
        if kind == Kind::Email {
            bare = bare.or_else(|| around(&r.loading, &place));
        }
        let bare = raw.or_else(|| bare.map(|name| format!("“{name}”")));
        if kind == Kind::Email && name == text::LINK {
            let bare = bare.or_else(|| {
                let tag = around(&r.tags, &place);
                tag.map(|()| "an attribute".to_string())
            });
            let text = match (around(&r.links, &place), bare) {
                (None, Some(bare)) => format!(
                    "“link” cannot stand in {bare}. It works in text and in the address of a \
                     link, as in href=\"{{{{ link }}}}\"."
                ),
                (Some(true), _) => "“link” is a whole address, so it has to stand at the \
                                    beginning, as in href=\"{{ link }}\"."
                    .into(),
                _ => continue,
            };
            wrong.push((place.start, text));
            continue;
        }
        if kind == Kind::Email && name == text::QR_CODE {
            let is_right = around(&r.codes, &place).is_some()
                || (bare.is_none() && around(&r.tags, &place).is_none());
            if !is_right {
                let text = "“qrcode” is a picture. It works in text and as the whole address of \
                            a picture, as in <img src=\"{{ qrcode }}\">.";
                wrong.push((place.start, text.into()));
            }
            continue;
        }
        let company = text::COMPANY.contains(&name);
        let text = match bare {
            Some(bare) if known(name, kind) && !company => format!(
                "“{name}” cannot stand in {bare}. Placeholders about people work only in text."
            ),
            // Scripts have their own double braces.
            Some(bare) if bare.starts_with('a') => continue,
            _ if known(name, kind) => continue,
            _ => unknown(name, kind),
        };
        wrong.push((place.start, text));
    }
    wrong
}

pub fn unknown(name: &str, kind: Kind) -> String {
    let more = match kind {
        Kind::Page => "",
        Kind::Email => ", and link and qrcode, and extra.… for any other column of a list",
    };
    format!(
        "The placeholder “{name}” is not known. There are {} and {}{more}.",
        text::PERSON.join(", "),
        text::COMPANY.join(", ")
    )
}

pub fn inspect(html: &str) -> Inspection {
    let mut r = read(html);
    for input in &r.inputs {
        if input.name.trim().is_empty() {
            let text = "This input has no name, so nothing typed in it arrives. Add name=\"…\".";
            r.problems.push((input.at, text.into()));
        } else if r.form_of(input).is_none() {
            let text = format!(
                "“{}” is in no form, so nothing typed in it arrives. Put it into one.",
                input.name
            );
            r.problems.push((input.at, text));
        }
    }
    let wrong = wrong_placeholders(&r, html, Kind::Page);
    r.problems.extend(wrong);
    let lines = Lines::of(html);
    let mut choices = r.choices();
    let mut names = BTreeSet::new();
    let mut inputs = Vec::new();
    for (number, input) in r.inputs.iter().enumerate() {
        if input.name.trim().is_empty() || !names.insert(&input.name) {
            continue;
        }
        let same = r.inputs.iter().filter(|i| i.name == input.name).count();
        let found = Input {
            name: input.name.clone(),
            kind: input.kind.clone(),
            label: r.label_of(input, same == 1),
            handling: r.suggest(number),
            line: lines.line(input.at),
            options: choices.remove(input.name.as_str()).unwrap_or_default(),
        };
        inputs.push((input.at, found));
    }
    for (name, button) in r.answers() {
        if !names.insert(name) {
            continue;
        }
        let legend = button.legend.map(|l| tidy(&r.legends[l]));
        let found = Input {
            name: name.clone(),
            kind: "button".into(),
            label: legend
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| tidy(name)),
            handling: Handling::Keep,
            line: lines.line(button.at),
            options: choices.remove(name.as_str()).unwrap_or_default(),
        };
        inputs.push((button.at, found));
    }
    inputs.sort_by_key(|(at, _)| *at);
    let inputs = inputs.into_iter().map(|(_, input)| input).collect();
    r.problems.sort_by_key(|(at, _)| *at);
    let problems = r.problems.into_iter().take(PROBLEMS_MAX);
    let problems = problems.map(|(at, text)| Problem {
        line: lines.line(at),
        text,
    });
    Inspection {
        problems: problems.collect(),
        inputs,
        has_form: !r.forms.is_empty(),
        elsewhere: r.elsewhere.list,
        files: r.files.list,
    }
}

/// Everything that stops somebody from saving this page with these fields.
pub fn check(html: &str, fields: &[StageField]) -> Vec<Problem> {
    let Inspection {
        inputs,
        mut problems,
        ..
    } = inspect(html);
    let mut about = |line, text| problems.push(Problem { line, text });
    if inputs.len().max(fields.len()) > FIELDS_MAX {
        let text = format!("A page can have up to {FIELDS_MAX} fields.");
        about(0, text);
    }
    let decided: HashSet<&String> = fields.iter().map(|f| &f.name).collect();
    for input in &inputs {
        if !decided.contains(&input.name) {
            let text = format!(
                "Say what happens with “{}”: it is not among the fields.",
                input.name
            );
            about(input.line, text);
        }
    }
    let asked: HashSet<&String> = inputs.iter().map(|i| &i.name).collect();
    let mut seen = HashSet::new();
    for field in fields {
        let name = &field.name;
        if !seen.insert(name) {
            about(0, format!("The field “{name}” is there twice."));
        } else if !asked.contains(name) {
            about(0, format!("The page has no input for the field “{name}”."));
        }
    }
    problems.truncate(PROBLEMS_MAX);
    problems
}
