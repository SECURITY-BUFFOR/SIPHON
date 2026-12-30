//! Files of Word, Excel and PowerPoint that somebody made.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use quick_xml::events::Event;
use siphon_protocol::text::{self, escaped};
use zip::ZipWriter;

use super::super::office::{RELATED, Source, put, units};
use super::super::{Reader, excel, powerpoint, word};
use super::xml::{Changes, at_the_end, attribute, begins, gather, keeping, local, walk};
use super::{Addresses, refused, value, wrong_name};
use crate::ApiError;
use crate::code;
use crate::pages::import::{Limits, unpack};
use crate::pages::{EMAIL_FILES_SIZE_MAX, address};

const MB: usize = 1024 * 1024;
const LIMITS: Limits = Limits {
    size: EMAIL_FILES_SIZE_MAX,
    unpacked: 100 * MB,
    entries: 5000,
    hidden: true,
};
const TYPES: &str = "[Content_Types].xml";
/// Placeholders that only templates have, for what is different for everybody.
const PICTURE: &str = "{{ the picture }}";
const LINK: &str = "{{ link }}";
/// The QR code in a file of Word.
const CODE: &str = "word/media/qrcode.png";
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
/// Functions of Excel that do.
const FUNCTIONS: [&str; 5] = ["WEBSERVICE(", "IMAGE(", "RTD(", "CALL(", "REGISTER.ID("];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Word,
    Excel,
    PowerPoint,
}

impl App {
    fn name(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Excel => "Excel",
            Self::PowerPoint => "PowerPoint",
        }
    }

    /// What its main part begins with.
    fn root(self) -> &'static str {
        match self {
            Self::Word => "document",
            Self::Excel => "workbook",
            Self::PowerPoint => "presentation",
        }
    }
}

/// A file that only lacks what is different for everybody.
pub struct Template {
    /// A ZIP with everything that is the same.
    base: Vec<u8>,
    /// The other parts, with placeholders.
    parts: Vec<(String, String)>,
    has_code: bool,
}

/// Everything in a file while it is read.
struct Parts {
    app: App,
    all: BTreeMap<String, Vec<u8>>,
}

/// Where a part says what it needs.
fn needs_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// The part to which a target in the needs of `part` leads.
fn resolved(part: &str, target: &str) -> String {
    let mut path: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => part.split('/').rev().skip(1).collect(),
    };
    if !target.starts_with('/') {
        path.reverse();
    }
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => drop(path.pop()),
            step => path.push(step),
        }
    }
    path.join("/")
}

/// Something that a part needs.
struct Need {
    id: String,
    kind: String,
    target: String,
    is_elsewhere: bool,
}

fn need(e: &quick_xml::events::BytesStart<'_>) -> Option<Need> {
    if local(e.name().as_ref()) != "Relationship" {
        return None;
    }
    let kind = attribute(e, "Type")?;
    Some(Need {
        id: attribute(e, "Id")?,
        kind: kind.rsplit('/').next().unwrap_or_default().into(),
        target: attribute(e, "Target").unwrap_or_default(),
        is_elsewhere: attribute(e, "TargetMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("external")),
    })
}

impl Parts {
    fn text(&self, part: &str) -> Result<&str, ApiError> {
        let damaged = || {
            refused(format!(
                "This is no {} file, or it is damaged.",
                self.app.name()
            ))
        };
        let data = self.all.get(part).ok_or_else(damaged)?;
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        std::str::from_utf8(data).map_err(|_| damaged())
    }

    fn needs(&self, part: &str) -> Result<Vec<Need>, ApiError> {
        let name = needs_of(part);
        let mut needs = Vec::new();
        if self.all.contains_key(&name) {
            walk(self.text(&name)?, |found| {
                needs.extend(begins(found.event).and_then(need));
                Ok(())
            })?;
        }
        Ok(needs)
    }

    /// The part that `part` names with this id.
    fn named(&self, part: &str, id: &str) -> Result<String, ApiError> {
        let needs = self.needs(part)?;
        let found = needs
            .iter()
            .find(|need| need.id == id && !need.is_elsewhere);
        let found = found.map(|need| resolved(part, &need.target));
        let found = found.filter(|name| self.all.contains_key(name));
        found.ok_or_else(|| refused(format!("This {} file is damaged.", self.app.name())))
    }

    fn set(&mut self, part: &str, text: String) {
        self.all.insert(part.into(), text.into_bytes());
    }

    /// Lets a part need something. Returns the id for it.
    fn add_need(
        &mut self,
        part: &str,
        kind: &str,
        target: &str,
        is_elsewhere: bool,
    ) -> Result<String, ApiError> {
        const RELATIONS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
        let name = needs_of(part);
        let known = self.needs(part)?;
        let mut ids = (1..).map(|n| format!("rId{}", 1000 + n));
        let id = ids.find(|id| known.iter().all(|need| need.id != *id));
        let id = id.unwrap_or_default();
        let mode = if is_elsewhere {
            " TargetMode=\"External\""
        } else {
            ""
        };
        let new = format!(
            "<Relationship xmlns=\"{RELATIONS}\" Id=\"{id}\" Type=\"{RELATED}/{kind}\" \
             Target=\"{target}\"{mode}/>"
        );
        let all = match self.all.contains_key(&name) {
            true => at_the_end(self.text(&name)?, &new)?,
            false => format!("<Relationships xmlns=\"{RELATIONS}\">{new}</Relationships>"),
        };
        self.set(&name, all);
        Ok(id)
    }

    /// The names of the parts that end like this.
    fn ending(&self, end: &str) -> Vec<String> {
        let names = self.all.keys().filter(|name| name.ends_with(end));
        names.cloned().collect()
    }

    // ---- what is refused ----

    fn check_names(&self) -> Result<(), ApiError> {
        let types = self.text(TYPES)?.to_ascii_lowercase();
        let names: Vec<String> = self
            .all
            .keys()
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let any = |part: &str| names.iter().any(|name| name.contains(part));
        if types.contains("macroenabled") || any("vbaproject") || any("macrosheets/") {
            return Err(refused(
                "This file has macros, which could do something on a computer. Save it without \
                 them, and upload that.",
            ));
        }
        if any("activex/") {
            return Err(refused(
                "This file has ActiveX controls, which could do something on a computer. Take \
                 them out, and upload it again.",
            ));
        }
        let harmless = [".xlsx", ".docx", ".pptx"];
        let is_strange = |name: &&String| {
            name.contains("embeddings/") && !harmless.iter().any(|end| name.ends_with(end))
        };
        if let Some(name) = names.iter().find(is_strange) {
            let name = name.rsplit('/').next().unwrap_or_default();
            return Err(refused(format!(
                "This file has something of another program in it ({name}). Take it out, and \
                 upload the file again."
            )));
        }
        if any("externallinks/") {
            return Err(refused(
                "This file takes values from another workbook. Break these links in Excel (Data, \
                 Edit Links), and upload it again.",
            ));
        }
        if names.iter().any(|name| name.ends_with("/connections.xml")) {
            return Err(refused(
                "This workbook loads data from elsewhere. Remove its connections in Excel (Data, \
                 Queries & Connections), and upload it again.",
            ));
        }
        Ok(())
    }

    /// The main part, when this is a file of the program.
    fn main(&self) -> Result<String, ApiError> {
        let mut main = None;
        let mut is_strict = false;
        walk(self.text("_rels/.rels")?, |found| {
            let Some(e) = begins(found.event) else {
                return Ok(());
            };
            let kind = attribute(e, "Type").unwrap_or_default();
            if kind.ends_with("/officeDocument") {
                is_strict = kind.starts_with("http://purl.oclc.org/");
                main = need(e).map(|need| resolved("", &need.target));
            }
            Ok(())
        })?;
        let app = self.app.name();
        if is_strict {
            return Err(refused(format!(
                "This file is a “Strict Open XML” one. Save it as a normal {app} file, and upload \
                 that."
            )));
        }
        let wrong = || refused(format!("This is no {app} file, whatever its name says."));
        let main = main.ok_or_else(wrong)?;
        let mut root = None;
        walk(self.text(&main).map_err(|_| wrong())?, |found| {
            if found.depth == 0 && root.is_none() {
                root = begins(found.event).map(|e| local(e.name().as_ref()).to_string());
            }
            Ok(())
        })?;
        if root.as_deref() != Some(self.app.root()) {
            return Err(wrong());
        }
        Ok(main)
    }

    /// Looks for fields and formulas that load something.
    fn check_text(&self, part: &str) -> Result<(), ApiError> {
        let (mut fields, mut formula, mut within) = (String::new(), String::new(), None);
        walk(self.text(part)?, |found| {
            if let Some(e) = begins(found.event) {
                let name = e.name();
                let name = local(name.as_ref());
                if name == "fldSimple" {
                    fields += &format!(" {} ", attribute(e, "instr").unwrap_or_default());
                }
                within = match name {
                    "instrText" => Some(true),
                    "f" | "definedName" => Some(false),
                    _ => None,
                };
                if name == "p" {
                    fields.push(' ');
                }
            }
            match found.event {
                Event::Text(text) => match within {
                    Some(true) => fields.push_str(text),
                    Some(false) => formula += &format!("{} ", text.to_ascii_uppercase()),
                    None => {}
                },
                Event::End(_) => within = None,
                _ => {}
            }
            Ok(())
        })?;
        let fields = fields.to_ascii_uppercase();
        let mut words = fields.split_whitespace();
        if let Some(field) = words.find(|word| FIELDS.contains(word)) {
            return Err(refused(format!(
                "This file has a {field} field, which loads something from elsewhere or starts \
                 another program. Take it out, and upload the file again."
            )));
        }
        // A part of a longer name is another function.
        let calls = |function: &str| {
            formula.match_indices(function).any(|(at, _)| {
                let before = formula[..at].chars().next_back();
                !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                    || formula[..at].ends_with("_XLFN.")
            })
        };
        if self.app == App::Excel
            && let Some(function) = FUNCTIONS.into_iter().find(|f| calls(f))
        {
            let function = function.trim_end_matches('(');
            return Err(refused(format!(
                "This workbook uses {function}, which loads something from elsewhere. Take it out, \
                 and upload the file again."
            )));
        }
        Ok(())
    }

    // ---- what is changed ----

    /// Lets links lead to the pages, and refuses everything else that is loaded from elsewhere.
    fn change_needs(&mut self, name: &str) -> Result<(), ApiError> {
        let mut changes = Changes::default();
        let mut without = Vec::new();
        let text = self.text(name)?;
        walk(text, |found| {
            let Some(e) = begins(found.event) else {
                return Ok(());
            };
            let Some(need) = need(e).filter(|need| need.is_elsewhere) else {
                return Ok(());
            };
            let target = &need.target;
            match need.kind.as_str() {
                "hyperlink" if leads_to_pages(target) => {
                    let id = escaped(&need.id);
                    let namespace = "http://schemas.openxmlformats.org/package/2006/relationships";
                    let new = format!(
                        "<Relationship xmlns=\"{namespace}\" Id=\"{id}\" \
                         Type=\"{RELATED}/hyperlink\" Target=\"{LINK}\" TargetMode=\"External\"/>"
                    );
                    changes.add(found.place, new);
                }
                "hyperlink" if is_harmless(target) => {}
                "hyperlink" => {
                    return Err(refused(format!(
                        "A link in this file leads to “{target}”, which is no address on the web. \
                         For the link to your pages, enter {LINK} as its address."
                    )));
                }
                // Where Word looks for the template on the computer of whoever wrote the file.
                "attachedTemplate" => {
                    changes.add(found.place, String::new());
                    without.push(need.id);
                }
                "image" => {
                    return Err(refused(format!(
                        "This file loads a picture from {}. Put the picture itself into the file, \
                         and upload it again.",
                        address::host(target)
                    )));
                }
                kind => {
                    return Err(refused(format!(
                        "This file loads something from {} ({kind}). Take it out, and upload the \
                         file again.",
                        address::host(target)
                    )));
                }
            }
            Ok(())
        })?;
        if !changes.is_empty() {
            let new = changes.into(text);
            self.set(name, new);
        }
        // The part that belongs to these needs.
        let part = name.replacen("_rels/", "", 1);
        let part = part.trim_end_matches(".rels").to_string();
        if !without.is_empty() && self.all.contains_key(&part) {
            let mut changes = Changes::default();
            let text = self.text(&part)?;
            walk(text, |found| {
                if let Event::Empty(e) = found.event
                    && attribute(e, "id").is_some_and(|id| without.contains(&id))
                {
                    changes.add(found.place, String::new());
                }
                Ok(())
            })?;
            let new = changes.into(text);
            self.set(&part, new);
        }
        Ok(())
    }

    /// Puts the QR code where Word has a placeholder for it.
    fn put_code(&mut self, main: &str) -> Result<bool, ApiError> {
        let text = self.text(main)?.to_string();
        let placeholder = format!("{{{{ {} }}}}", text::QR_CODE);
        if !text.contains(&placeholder) {
            return Ok(false);
        }
        if !text.contains("xmlns:w=") {
            return Err(refused(
                "Open this file in Word and save it again. A QR code cannot be put into it as it \
                 is.",
            ));
        }
        let id = self.add_need(main, "image", &format!("/{CODE}"), false)?;
        self.know_ending("png", "image/png")?;
        let side = units(110.0);
        let mut done = String::with_capacity(text.len());
        let mut rest = text.as_str();
        let mut number = 104_900;
        while let Some(at) = rest.find(&placeholder) {
            done.push_str(&rest[..at]);
            // Text after the code looks like the text before it.
            let from = done.rfind("<w:r>").max(done.rfind("<w:r ")).unwrap_or(0);
            let run = done.split_off(from);
            let looks = run.find("<w:rPr>").zip(run.find("</w:rPr>"));
            let looks = looks.map_or("", |(from, to)| &run[from..to + "</w:rPr>".len()]);
            // It can end with a blank now.
            let tag = keeping("<w:t>").unwrap_or_default();
            done.push_str(&run.replacen("<w:t>", &tag, 1));
            let picture = word::picture(&Source::Inside(id.clone()), number, "QR code", side, side);
            let new = format!("</w:t></w:r>{picture}<w:r>{looks}<w:t xml:space=\"preserve\">");
            done.push_str(&new);
            rest = &rest[at + placeholder.len()..];
            number += 1;
        }
        done.push_str(rest);
        self.set(main, done);
        Ok(true)
    }

    /// Says what files with this ending are.
    fn know_ending(&mut self, ending: &str, kind: &str) -> Result<(), ApiError> {
        let mut is_known = false;
        walk(self.text(TYPES)?, |found| {
            let e = begins(found.event).filter(|e| local(e.name().as_ref()) == "Default");
            let known = e.and_then(|e| attribute(e, "Extension"));
            is_known |= known.is_some_and(|known| known.eq_ignore_ascii_case(ending));
            Ok(())
        })?;
        if is_known {
            return Ok(());
        }
        self.know(&format!(
            "Default Extension=\"{ending}\" ContentType=\"{kind}\""
        ))
    }

    fn know(&mut self, what: &str) -> Result<(), ApiError> {
        let (name, rest) = what.split_once(' ').unwrap_or((what, ""));
        let namespace = "http://schemas.openxmlformats.org/package/2006/content-types";
        let new = format!("<{name} xmlns=\"{namespace}\" {rest}/>");
        let all = at_the_end(self.text(TYPES)?, &new)?;
        self.set(TYPES, all);
        Ok(())
    }

    /// Puts the picture in that tells when somebody opens the file.
    fn put_teller(&mut self, main: &str) -> Result<(), ApiError> {
        match self.app {
            App::Word => {
                let id = self.add_need(main, "image", PICTURE, true)?;
                let new = word::teller(&id);
                self.put_after(main, "body", &new)
            }
            App::PowerPoint => {
                let first = self.first(main, "sldId", None)?;
                let id = self.add_need(&first, "image", PICTURE, true)?;
                let new = powerpoint::teller(&id);
                self.put_after(&first, "grpSpPr", &new)
            }
            App::Excel => {
                let shown = self.shown_sheet(main)?;
                let sheet = self.first(main, "sheet", Some(shown))?;
                let drawing = self.drawing_of(&sheet)?;
                let id = self.add_need(&drawing, "image", PICTURE, true)?;
                let new = at_the_end(self.text(&drawing)?, &excel::teller(&id))?;
                self.set(&drawing, new);
                Ok(())
            }
        }
    }

    /// Puts something behind the beginning of an element, or behind an empty one.
    fn put_after(&mut self, part: &str, name: &str, new: &str) -> Result<(), ApiError> {
        let text = self.text(part)?;
        let mut at = None;
        walk(text, |found| {
            let is_right = match found.event {
                // Only the text of a document begins after its start.
                Event::Start(e) => name == "body" && local(e.name().as_ref()) == name,
                Event::Empty(e) => local(e.name().as_ref()) == name,
                Event::End(e) => local(e.name().as_ref()) == name,
                _ => false,
            };
            if is_right && at.is_none() {
                at = Some(found.place.end);
            }
            Ok(())
        })?;
        let at = at.ok_or_else(|| refused("There is nothing in this file."))?;
        let new = format!("{}{new}{}", &text[..at], &text[at..]);
        self.set(part, new);
        Ok(())
    }

    /// The part behind the element with this name in the main part, by its number.
    fn first(&self, main: &str, name: &str, number: Option<usize>) -> Result<String, ApiError> {
        let mut ids = Vec::new();
        walk(self.text(main)?, |found| {
            if let Some(e) = begins(found.event).filter(|e| local(e.name().as_ref()) == name) {
                // A slide has a number that is called id, too.
                let mut all = e.attributes();
                let id = all
                    .with_checks(false)
                    .flatten()
                    .find(|a| a.key.as_ref().ends_with(":id"));
                ids.extend(id.map(|id| id.value.into_owned()));
            }
            Ok(())
        })?;
        let id = ids.get(number.unwrap_or(0)).or(ids.first());
        let id = id.ok_or_else(|| refused("There is nothing in this file."))?;
        self.named(main, id)
    }

    /// The number of the sheet that Excel shows first.
    fn shown_sheet(&self, main: &str) -> Result<usize, ApiError> {
        let mut shown = 0;
        walk(self.text(main)?, |found| {
            let e = begins(found.event).filter(|e| local(e.name().as_ref()) == "workbookView");
            let tab = e.and_then(|e| attribute(e, "activeTab"));
            shown = tab.and_then(|tab| tab.parse().ok()).unwrap_or(shown);
            Ok(())
        })?;
        Ok(shown)
    }

    /// The part with the drawings of a sheet. It is made when there is none.
    fn drawing_of(&mut self, sheet: &str) -> Result<String, ApiError> {
        // What comes after the drawing. Excel wants everything in its order.
        const AFTER: [&str; 10] = [
            "legacyDrawing",
            "legacyDrawingHF",
            "drawingHF",
            "picture",
            "oleObjects",
            "controls",
            "AlternateContent",
            "webPublishItems",
            "tableParts",
            "extLst",
        ];
        let text = self.text(sheet)?;
        let (mut known, mut at) = (None, None);
        walk(text, |found| {
            if found.depth == 1
                && let Some(e) = begins(found.event)
            {
                let name = e.name();
                let name = local(name.as_ref());
                if name == "drawing" {
                    known = attribute(e, "id");
                }
                if AFTER.contains(&name) && at.is_none() {
                    at = Some(found.place.start);
                }
            }
            if found.depth == 0 && matches!(found.event, Event::End(_)) && at.is_none() {
                at = Some(found.place.start);
            }
            Ok(())
        })?;
        if let Some(id) = known {
            return self.named(sheet, &id);
        }
        let at = at.ok_or_else(|| refused("There is nothing on the first sheet of this file."))?;
        let mut names = (1..).map(|n| format!("xl/drawings/drawing{}.xml", 1000 + n));
        let name = names.find(|name| !self.all.contains_key(name));
        let name = name.unwrap_or_default();
        let before = text[..at].to_string();
        let after = text[at..].to_string();
        let id = self.add_need(sheet, "drawing", &format!("/{name}"), false)?;
        let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let new = format!("<drawing xmlns=\"{main}\" xmlns:r=\"{RELATED}\" r:id=\"{id}\"/>");
        self.set(sheet, format!("{before}{new}{after}"));
        self.set(&name, excel::drawing(""));
        let kind = "application/vnd.openxmlformats-officedocument.drawing+xml";
        self.know(&format!(
            "Override PartName=\"/{name}\" ContentType=\"{kind}\""
        ))?;
        Ok(name)
    }
}

/// Whether an address has the placeholder for the link in it, however a program wrote it.
pub fn leads_to_pages(address: &str) -> bool {
    let plain = urlencoding::decode_binary(address.as_bytes());
    let plain = String::from_utf8_lossy(&plain);
    let names = text::placeholders(&plain);
    names.iter().any(|(_, name)| *name == text::LINK)
}

/// Whether an address only opens a web page or a new message.
fn is_harmless(address: &str) -> bool {
    let address = address.trim();
    let start = address
        .split([':', '/', '\\', '#', '?'])
        .next()
        .unwrap_or_default();
    let has_scheme = address[start.len()..].starts_with(':');
    let known = ["http", "https", "mailto", "tel"];
    if has_scheme {
        return known
            .iter()
            .any(|scheme| start.eq_ignore_ascii_case(scheme));
    }
    !address.starts_with("\\\\") && !address.starts_with("//")
}

impl Template {
    pub fn read(app: App, data: &[u8]) -> Result<Self, ApiError> {
        if data.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) {
            return Err(refused(format!(
                "This file is protected with a password, or of an old {}. Save it again without a \
                 password, and upload that.",
                app.name()
            )));
        }
        if !data.starts_with(b"PK") {
            return Err(refused(format!("This is no {} file.", app.name())));
        }
        let all = unpack(data, &LIMITS).map_err(|e| {
            let text = format!("This {} file cannot be read. {}", app.name(), e.message());
            refused(text)
        })?;
        let mut parts = Parts { app, all };
        parts.check_names()?;
        let main = parts.main()?;
        for name in parts.ending(".rels") {
            parts.change_needs(&name)?;
        }
        for name in parts.ending(".xml") {
            parts.check_text(&name)?;
            let text = parts.text(&name)?;
            // Almost all parts have none.
            if !text.contains('{') {
                continue;
            }
            let is_main = name == main;
            let done = gather(text, |found| {
                if let Some(wrong) = wrong_name(found) {
                    return Err(refused(wrong));
                }
                if found == text::QR_CODE && !(app == App::Word && is_main) {
                    return Err(refused(
                        "A QR code can only stand in the text of a Word file, not in its header, \
                         and not in files of Excel and PowerPoint. A link works everywhere.",
                    ));
                }
                Ok(())
            })?;
            parts.set(&name, done);
        }
        let has_code = parts.put_code(&main)?;
        parts.put_teller(&main)?;
        parts.finish(has_code)
    }

    pub fn names(&self) -> BTreeSet<String> {
        let names = self
            .parts
            .iter()
            .flat_map(|(_, part)| text::placeholders(part));
        let names = names.map(|(_, name)| name.to_string());
        let mut names: BTreeSet<String> = names.filter(|n| wrong_name(n).is_none()).collect();
        if self.has_code {
            names.insert(text::QR_CODE.into());
        }
        names
    }

    pub fn make(&self, to: &Reader<'_>, addresses: &Addresses) -> Result<Vec<u8>, ApiError> {
        let base = Cursor::new(self.base.clone());
        let mut zip = ZipWriter::new_append(base).map_err(ApiError::internal)?;
        for (name, part) in &self.parts {
            let part = text::fill(part, |name| match name {
                "the picture" => Some(addresses.picture.clone()),
                name => value(name, to, addresses),
            });
            put(&mut zip, name, part.as_bytes())?;
        }
        if self.has_code {
            put(&mut zip, CODE, &code::png(&addresses.code))?;
        }
        Ok(zip.finish().map_err(ApiError::internal)?.into_inner())
    }
}

impl Parts {
    /// Packs everything that is the same for everybody.
    fn finish(self, has_code: bool) -> Result<Template, ApiError> {
        let mut parts = Vec::new();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        // Some programs look for this one first.
        let mut all = self.all;
        let types = all.remove(TYPES).unwrap_or_default();
        put(&mut zip, TYPES, &types)?;
        for (name, data) in all {
            if has_code && name == CODE {
                continue;
            }
            let is_text = name.ends_with(".xml") || name.ends_with(".rels");
            let text = std::str::from_utf8(&data).ok().filter(|_| is_text);
            let names = text.map(text::placeholders).unwrap_or_default();
            let is_ours = |name: &str| name == "the picture" || wrong_name(name).is_none();
            match text.filter(|_| names.iter().any(|(_, name)| is_ours(name))) {
                Some(text) => parts.push((name, text.to_string())),
                None => put(&mut zip, &name, &data)?,
            }
        }
        let base = zip.finish().map_err(ApiError::internal)?.into_inner();
        Ok(Template {
            base,
            parts,
            has_code,
        })
    }
}
