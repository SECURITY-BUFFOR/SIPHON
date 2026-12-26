//! Makes a page work without its scripts: takes them out, and lets its forms send by themselves.
//! Everything else stays as it is.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use lol_html::html_content::Element;
use lol_html::{RewriteStrSettings, element, rewrite_str, text};
use regex::{Captures, Regex};

use super::address::{self, Address};
use super::import::Script;
use super::inspect::{Button, ButtonKind, Reading, attribute, few_attributes, read, tidy};
use super::render::{is_script, not_too_long, set, unreadable};
use super::{HTML_MAX, Kind, Once};
use crate::ApiError;

pub struct Cleaned {
    pub html: String,
    /// One sentence for each change.
    pub changed: Vec<String>,
    pub scripts: Vec<Script>,
}

/// The page without its scripts, and without anything else that people do not see.
pub fn without_scripts(html: &str) -> Result<Cleaned, ApiError> {
    let mut page = Cleaned {
        html: html.into(),
        changed: Vec::new(),
        scripts: Vec::new(),
    };
    page.take_out_scripts()?;
    Ok(page)
}

pub fn clean(html: &str) -> Result<Cleaned, ApiError> {
    let mut page = without_scripts(html)?;
    not_too_long(&page.html, Kind::Page)?;
    let mut unknown = Once::default();
    page.html = take_over_placeholders(&page.html, Kind::Page, &mut unknown);
    page.changed.extend(nothing_for(&unknown));
    page.name_inputs()?;
    page.put_into_forms()?;
    page.let_forms_send()?;
    let after = read(&page.html);
    if !page.scripts.is_empty() && !after.has_text && after.inputs.is_empty() {
        page.changed.push(
            "This page is empty without its script. Open it in a browser, save it as “Web page, \
             complete”, and import that."
                .into(),
        );
    }
    Ok(page)
}

fn quoted(names: &BTreeSet<String>) -> String {
    let names: Vec<String> = names.iter().map(|n| format!("“{n}”")).collect();
    names.join(", ")
}

/// Changes elements. The function gets each of them with its position.
pub fn edit(
    html: &str,
    change: impl Fn(usize, &mut Element<'_, '_>) -> Result<(), ApiError>,
) -> Result<String, ApiError> {
    let failed: RefCell<Option<ApiError>> = RefCell::default();
    let settings = RewriteStrSettings::new()
        .with_strict(false)
        .append_element_content_handler(element!("*", |e| {
            let changed = few_attributes(e);
            let changed = changed.and_then(|()| change(e.source_location().bytes().start, e));
            changed.map_err(|error| {
                *failed.borrow_mut() = Some(error);
                "stopped".into()
            })
        }));
    let edited = rewrite_str(html, settings);
    match failed.take() {
        Some(error) => Err(error),
        None => edited.map_err(unreadable),
    }
}

/// What was taken out or changed.
#[derive(Default)]
struct Taken {
    attributes: BTreeSet<String>,
    frames: usize,
    /// Names of settings in `meta`.
    settings: BTreeSet<String>,
    base: Option<String>,
    hosts: BTreeSet<String>,
    switched_on: usize,
    styles: usize,
    links: usize,
}

impl Taken {
    /// Takes out an element. Returns whether it was one of those.
    fn element(&mut self, e: &mut Element<'_, '_>, tag: &str) -> bool {
        match tag {
            "script" => {}
            "base" => self.base = attribute(e, "href"),
            "iframe" | "frame" | "embed" | "param" => {
                self.frames += usize::from(tag != "param");
            }
            // What stands in it is for browsers that cannot show it.
            "object" => {
                self.frames += 1;
                e.remove_and_keep_content();
                return true;
            }
            "meta" => {
                let name = attribute(e, "http-equiv").unwrap_or_default();
                let name = name.trim().to_lowercase();
                let known = ["refresh", "set-cookie", "x-frame-options"].contains(&name.as_str());
                if !known && !name.starts_with("content-security-policy") {
                    return false;
                }
                self.settings.insert(name);
            }
            "link" => {
                let rel = attribute(e, "rel").unwrap_or_default().to_lowercase();
                let runs = attribute(e, "onload").unwrap_or_default();
                if rel.contains("stylesheet") || runs.contains("stylesheet") {
                    return false;
                }
                let mut hints = rel.split_whitespace();
                if !hints
                    .any(|r| r.starts_with("pre") || r == "dns-prefetch" || r == "modulepreload")
                {
                    return false;
                }
                self.links += 1;
            }
            _ => return false,
        }
        e.remove();
        true
    }

    fn attributes(&mut self, e: &mut Element<'_, '_>, tag: &str) -> Result<(), ApiError> {
        let runs = attribute(e, "onload").unwrap_or_default();
        if tag == "link" && runs.contains("stylesheet") {
            set(e, "rel", "stylesheet")?;
            e.remove_attribute("as");
            self.styles += 1;
        } else if tag == "link" && runs.contains("media") {
            e.remove_attribute("media");
            self.styles += 1;
        }
        let names: Vec<String> = e.attributes().iter().map(|a| a.name()).collect();
        let mut unlocks = false;
        for name in names {
            let value = attribute(e, &name).unwrap_or_default();
            if name.starts_with("on") {
                unlocks |= value.to_lowercase().contains("readonly");
                e.remove_attribute(&name);
                self.attributes.insert(name);
            } else if is_script(&value) {
                if name == "href" {
                    set(e, &name, "#")?;
                } else {
                    e.remove_attribute(&name);
                }
            } else if (name == "action" || name == "formaction")
                && let Address::Elsewhere(address) = address::read(&value, "")
            {
                self.hosts.insert(address::host(&address).into());
                e.remove_attribute(&name);
            }
        }
        if !["input", "select", "textarea", "button", "fieldset"].contains(&tag) {
            return Ok(());
        }
        for (name, off) in [("disabled", true), ("readonly", unlocks)] {
            if off && e.has_attribute(name) {
                e.remove_attribute(name);
                self.switched_on += 1;
            }
        }
        Ok(())
    }

    fn sentences(self) -> Vec<String> {
        let mut said = Vec::new();
        if !self.attributes.is_empty() {
            let names = quoted(&self.attributes);
            said.push(format!(
                "Attributes that run a script were taken out: {names}."
            ));
        }
        for host in &self.hosts {
            said.push(format!(
                "The form sent its answers to {host}. Now they come to SIPHON."
            ));
        }
        if self.frames > 0 {
            said.push(format!(
                "Embedded frames and objects were taken out: {}.",
                self.frames
            ));
        }
        if !self.settings.is_empty() {
            let names = quoted(&self.settings);
            said.push(format!("Settings for the browser were taken out: {names}."));
        }
        if let Some(base) = &self.base {
            said.push(format!(
                "The page took its files from {base}. Now it takes them from the files of the page."
            ));
        }
        if self.links > 0 {
            said.push(format!(
                "Hints to load something in advance were taken out: {}.",
                self.links
            ));
        }
        if self.styles > 0 {
            said.push("Styles that waited for a script are on now.".into());
        }
        if self.switched_on > 0 {
            said.push(format!(
                "Inputs and buttons that were switched off until a script runs are on now: {}.",
                self.switched_on
            ));
        }
        said
    }
}

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{-?\s*\.(\w+)\s*-?\}\}").expect("the pattern is right"));

/// Takes over placeholders as Gophish writes them, and collects those that have no other name here.
pub fn take_over_placeholders(text: &str, kind: Kind, unknown: &mut Once) -> String {
    let text = PLACEHOLDER.replace_all(text, |found: &Captures<'_>| {
        let name = match (&found[1], kind) {
            ("FirstName", _) => "first_name",
            ("LastName", _) => "last_name",
            ("Email", _) => "email",
            ("Position", _) => "position",
            ("URL", Kind::Email) => "link",
            // A picture that watches. Nothing here does that.
            ("Tracker", Kind::Email) => return String::new(),
            _ => {
                unknown.push(found[0].to_string());
                return found[0].to_string();
            }
        };
        format!("{{{{ {name} }}}}")
    });
    text.into_owned()
}

pub fn nothing_for(unknown: &Once) -> Option<String> {
    let list = unknown.list.join(", ");
    (!list.is_empty())
        .then(|| format!("SIPHON has nothing for these placeholders, so take them out: {list}."))
}

impl Cleaned {
    fn take_out_scripts(&mut self) -> Result<(), ApiError> {
        // Their text first: afterwards it is gone.
        let scripts = RefCell::new(Vec::new());
        let code = RefCell::new(String::new());
        let settings = RewriteStrSettings::new()
            .with_strict(false)
            .append_element_content_handler(element!("script[src]", |e| {
                let address = attribute(e, "src").unwrap_or_default();
                scripts.borrow_mut().push(Script::Address(address));
                Ok(())
            }))
            .append_element_content_handler(text!("script:not([src])", |t| {
                let mut code = code.borrow_mut();
                code.push_str(t.as_str());
                if t.last_in_text_node() {
                    let code = std::mem::take(&mut *code);
                    if !code.trim().is_empty() {
                        scripts.borrow_mut().push(Script::Code(code));
                    }
                }
                Ok(())
            }));
        rewrite_str(&self.html, settings).map_err(unreadable)?;
        self.scripts = scripts.take();

        let taken = RefCell::new(Taken::default());
        self.html = edit(&self.html, |_, e| {
            let tag = e.tag_name();
            let mut taken = taken.borrow_mut();
            if taken.element(e, &tag) {
                return Ok(());
            }
            taken.attributes(e, &tag)
        })?;
        self.changed.extend(taken.take().sentences());
        let size = self.scripts.iter().map(|s| match s {
            Script::Code(text) | Script::Address(text) => text.len(),
        });
        if size.sum::<usize>() > HTML_MAX {
            self.scripts.clear();
            self.changed
                .push("The scripts were too large to keep. They are gone.".into());
        }
        Ok(())
    }

    fn name_inputs(&mut self) -> Result<(), ApiError> {
        let page = read(&self.html);
        let mut taken: HashSet<String> = page.inputs.iter().map(|i| i.name.clone()).collect();
        let mut names = BTreeMap::new();
        let mut number = 1;
        for input in &page.inputs {
            if !input.name.trim().is_empty() {
                continue;
            }
            let id = input.id.as_deref().map(str::trim);
            let name = match id.filter(|id| !id.is_empty()) {
                Some(id) => {
                    let more = (2..).map(|n| format!("{id}_{n}"));
                    std::iter::once(id.to_string())
                        .chain(more)
                        .find(|n| !taken.contains(n))
                }
                None => {
                    let name = (number..).map(|n| (n, format!("field_{n}")));
                    let name = name.into_iter().find(|(_, n)| !taken.contains(n));
                    name.map(|(n, name)| {
                        number = n + 1;
                        name
                    })
                }
            };
            let Some(name) = name else { continue };
            let label = page.label_of(input, true);
            let who = if label.is_empty() {
                "An input".into()
            } else {
                format!("The input “{label}”")
            };
            self.changed
                .push(format!("{who} had no name. It is called “{name}” now."));
            taken.insert(name.clone());
            names.insert(input.at, name);
        }
        if !names.is_empty() {
            self.html = edit(&self.html, |at, e| match names.get(&at) {
                Some(name) => set(e, "name", name),
                None => Ok(()),
            })?;
        }
        Ok(())
    }

    /// Inputs in no form are not sent.
    fn put_into_forms(&mut self) -> Result<(), ApiError> {
        let page = read(&self.html);
        let inputs = page.inputs.iter().filter(|i| page.form_of(i).is_none());
        let inputs: HashSet<usize> = inputs.map(|i| i.at).collect();
        if inputs.is_empty() {
            return Ok(());
        }
        let end = page.frame.end.unwrap_or(self.html.len());
        if page.forms.is_empty() {
            let start = page.frame.body.unwrap_or(page.frame.head);
            self.html.insert_str(end.max(start), "</form>");
            self.html.insert_str(start, "<form method=\"post\">");
            // They named one that does not exist.
            self.html = edit(&self.html, |_, e| {
                if e.has_attribute("form") {
                    e.remove_attribute("form");
                }
                Ok(())
            })?;
            self.changed
                .push("The inputs were in no form. Now there is one around the whole page.".into());
            return Ok(());
        }
        let buttons = page
            .buttons
            .iter()
            .filter(|b| b.kind >= ButtonKind::Button && page.form_of_button(b).is_none());
        let all: HashSet<usize> = buttons.map(|b| b.at).chain(inputs).collect();
        let ids: HashSet<&String> = page.forms.iter().flat_map(|f| &f.id).collect();
        let id = (1..)
            .map(|n| format!("form_{n}"))
            .find(|id| !ids.contains(id));
        let id = id.unwrap_or_default();
        self.html
            .insert_str(end, &format!("<form id=\"{id}\" method=\"post\"></form>"));
        self.html = edit(&self.html, |at, e| {
            if all.contains(&at) {
                set(e, "form", &id)?;
            }
            Ok(())
        })?;
        self.changed
            .push("Some inputs were in no form. They belong to a new one now.".into());
        Ok(())
    }

    /// Without a script, a form needs a button that sends it.
    fn let_forms_send(&mut self) -> Result<(), ApiError> {
        let page = read(&self.html);
        let holding: HashSet<usize> = page.inputs.iter().filter_map(|i| i.form).collect();
        let mut buttons: HashMap<Option<usize>, Vec<&Button>> = HashMap::new();
        for button in &page.buttons {
            let of_form = buttons.entry(page.form_of_button(button)).or_default();
            of_form.push(button);
        }
        let mut senders = BTreeMap::new();
        for (number, last) in without_button(&page) {
            // The form that was added holds nothing. What is in no form can be its button.
            let form = &page.forms[number];
            let id = form.id.as_ref().filter(|_| !holding.contains(&number));
            let free = buttons.get(&None).filter(|_| id.is_some());
            let own = buttons.get(&Some(number)).into_iter().chain(free);
            let button = own.flatten().max_by_key(|b| (b.at > last, b.kind, b.at));
            let Some(button) = button else {
                continue;
            };
            senders.insert(button.at, id);
            let text = tidy(&button.text);
            let text = if text.is_empty() { "…" } else { &text };
            self.changed
                .push(format!("The button “{text}” sends the form now."));
        }
        let edited = edit(&self.html, |at, e| {
            let Some(form) = senders.get(&at) else {
                return Ok(());
            };
            if !["button", "input"].contains(&e.tag_name().as_str()) {
                e.set_tag_name("button").map_err(unreadable)?;
                for name in ["href", "role", "target", "rel"] {
                    e.remove_attribute(name);
                }
            }
            set(e, "type", "submit")?;
            form.map_or(Ok(()), |id| set(e, "form", id))
        });
        self.html = edited?;

        let page = read(&self.html);
        let left = without_button(&page).into_iter();
        let mut ends: Vec<_> = left.map(|(number, _)| page.forms[number].end).collect();
        ends.sort_unstable();
        // From the end, so that the other positions stay right. An open form ends with the page.
        for end in ends.into_iter().rev() {
            let end = end.unwrap_or(self.html.len());
            self.html
                .insert_str(end, "<button type=\"submit\">Send</button>");
            self.changed
                .push("The form had no button. It has the button “Send” now.".into());
        }
        Ok(())
    }
}

/// The forms with inputs that nothing sends, and where their last input is.
fn without_button(page: &Reading) -> Vec<(usize, usize)> {
    let senders = page.buttons.iter().filter(|b| b.kind == ButtonKind::Submit);
    let sent: HashSet<usize> = senders.filter_map(|b| page.form_of_button(b)).collect();
    let mut last = BTreeMap::new();
    for input in &page.inputs {
        if let Some(form) = page.form_of(input).filter(|form| !sent.contains(form)) {
            last.insert(form, input.at);
        }
    }
    last.into_iter().collect()
}
