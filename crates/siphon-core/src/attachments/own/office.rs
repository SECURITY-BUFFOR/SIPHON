//! Files of Word, Excel and PowerPoint that somebody made.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

use quick_xml::events::Event;
use siphon_protocol::text::{self, escaped};
use zip::ZipWriter;

use super::super::office::{RELATED, Source, put, units};
use super::super::{Reader, excel, powerpoint, word};
use super::does::{Fields, check_formula};
use super::xml::{
    Changes, at_the_end, attribute, attributes, begins, elements, gather, keeping, local, prefixed,
    text_of, walk,
};
use super::{Addresses, check_link, leads_to_pages, plain, refused, value, wrong_name};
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
/// Files in a file can have others in them, so deep and no deeper.
const DEPTH_MAX: usize = 2;
/// How a ZIP begins, and how files of old Office programs do.
const ZIP: &[u8] = b"PK";
const OLD: &[u8] = &[0xd0, 0xcf, 0x11, 0xe0];
/// The names of the drawings that Office made before 2007, and still makes for some things.
const OLD_DRAWINGS: &str = "urn:schemas-microsoft-com:vml";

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

/// What a file has that could do something on a computer.
#[derive(Clone, Copy)]
enum Wrong {
    Macros,
    Controls,
    Program,
    AddIn,
    Workbook,
    Data,
}

impl Wrong {
    /// What the kind of a part says about it, whatever the part is called.
    fn of_kind(kind: &str) -> Option<Self> {
        Some(match kind.to_ascii_lowercase().as_str() {
            "vbaproject"
            | "vbaprojectsignature"
            | "wordvbadata"
            | "xlmacrosheet"
            | "xlintlmacrosheet"
            | "attachedtoolbars" => Self::Macros,
            "control" | "activexcontrolbinary" => Self::Controls,
            "oleobject" | "afchunk" | "subdocument" => Self::Program,
            "webextension" | "webextensiontaskpanes" => Self::AddIn,
            "externallink" => Self::Workbook,
            "connections" | "querytable" => Self::Data,
            _ => return None,
        })
    }

    /// The same for what the file says about the content of a part.
    fn of_type(kind: &str) -> Option<Self> {
        let kind = kind.to_ascii_lowercase();
        let has = |part: &&str| kind.contains(part);
        if ["macroenabled", "vbaproject", "vbadata", "macrosheet"]
            .iter()
            .any(&has)
        {
            return Some(Self::Macros);
        }
        [
            ("activex", Self::Controls),
            ("webextension", Self::AddIn),
            ("externallink+xml", Self::Workbook),
            ("connections+xml", Self::Data),
        ]
        .into_iter()
        .find_map(|(part, wrong)| has(&part).then_some(wrong))
    }

    fn refuse(self) -> ApiError {
        refused(match self {
            Self::Macros => {
                "This file has macros, which could do something on a computer. Save it without \
                 them, and upload that."
            }
            Self::Controls => {
                "This file has ActiveX controls, which could do something on a computer. Take \
                 them out, and upload it again."
            }
            Self::Program => {
                "This file has something of another program in it. Take it out, and upload the \
                 file again."
            }
            Self::AddIn => {
                "This file has an add-in, which is loaded from elsewhere. Take it out, and upload \
                 the file again."
            }
            Self::Workbook => {
                "This file takes values from another workbook. Break these links in Excel (Data, \
                 Edit Links), and upload it again."
            }
            Self::Data => {
                "This workbook loads data from elsewhere. Remove its connections in Excel (Data, \
                 Queries & Connections), and upload it again."
            }
        })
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

/// The name of a part as Office reads it: without case, and `%72` is a letter.
fn same(name: &str) -> String {
    let name = urlencoding::decode_binary(name.as_bytes());
    String::from_utf8_lossy(&name).to_ascii_lowercase()
}

/// Whether a part is XML. The file can call it as it likes.
fn is_xml(name: &str, data: &[u8]) -> bool {
    let text = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    text.trim_ascii_start().starts_with(b"<") || same(name).ends_with(".xml")
}

/// A text whose letters have two bytes, as far as it can be XML.
fn wide(data: &[u8]) -> Option<String> {
    let (order, data): (fn([u8; 2]) -> u16, _) = match data {
        [0xff, 0xfe, data @ ..] => (u16::from_le_bytes, data),
        [0xfe, 0xff, data @ ..] => (u16::from_be_bytes, data),
        [b'<', 0, ..] => (u16::from_le_bytes, data),
        [0, b'<', ..] => (u16::from_be_bytes, data),
        _ => return None,
    };
    let letters = data.as_chunks::<2>().0.iter();
    let letters = char::decode_utf16(letters.map(|pair| order(*pair)));
    Some(
        letters
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
    )
}

/// Whether a part is a drawing of an old version of Office. It makes some whose elements do not
/// all end.
fn is_old_drawing(name: &str) -> bool {
    same(name).ends_with(".vml")
}

fn is_whole(xml: &str) -> bool {
    walk(xml, |_| Ok(())).is_ok()
}

/// XML as text. Office knows more letters than these, and something could hide in them.
fn readable(data: &[u8]) -> Option<&str> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let text = std::str::from_utf8(data).ok()?;
    let first = text.trim_start().strip_prefix("<?xml");
    let first = first.and_then(|rest| rest.split_once("?>"));
    let letters = first.and_then(|(first, _)| first.split_once("encoding"));
    let is_known = letters.is_none_or(|(_, letters)| {
        let letters = letters.trim_start_matches([' ', '\t', '\r', '\n', '=', '"', '\'']);
        let letters = letters.to_ascii_lowercase();
        letters.starts_with("utf-8") || letters.starts_with("us-ascii")
    });
    (is_known && !text.contains('\0')).then_some(text)
}

fn need(e: &quick_xml::events::BytesStart<'_>) -> Option<Need> {
    if local(e.name().as_ref()) != "Relationship" {
        return None;
    }
    let kind = attribute(e, "Type")?;
    let target = attribute(e, "Target").unwrap_or_default();
    let is_whole = target.contains("://") || target.starts_with("//") || target.starts_with("\\\\");
    Some(Need {
        id: attribute(e, "Id").unwrap_or_default(),
        kind: kind.rsplit('/').next().unwrap_or_default().into(),
        is_elsewhere: is_whole || attribute(e, "TargetMode").is_some_and(|m| m != "Internal"),
        target,
    })
}

impl Parts {
    /// The name that a part has in the file.
    fn find(&self, part: &str) -> Option<&str> {
        let known = self.all.get_key_value(part);
        let known = known.or_else(|| {
            let part = same(part);
            self.all.iter().find(|(name, _)| same(name) == part)
        });
        known.map(|(name, _)| name.as_str())
    }

    fn text(&self, part: &str) -> Result<&str, ApiError> {
        let damaged = || {
            refused(format!(
                "This is no {} file, or it is damaged.",
                self.app.name()
            ))
        };
        let name = self.find(part).ok_or_else(damaged)?;
        readable(&self.all[name]).ok_or_else(|| {
            refused(format!(
                "SIPHON cannot read the letters of {name} in this file. Save it again, and upload \
                 that."
            ))
        })
    }

    fn needs(&self, part: &str) -> Result<Vec<Need>, ApiError> {
        let name = needs_of(part);
        let mut needs = Vec::new();
        if self.find(&name).is_some() {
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
        let found = found.and_then(|need| self.find(&resolved(part, &need.target)));
        let found = found.map(String::from);
        found.ok_or_else(|| refused(format!("This {} file is damaged.", self.app.name())))
    }

    fn set(&mut self, part: &str, text: String) {
        let name = self.find(part).unwrap_or(part).to_string();
        self.all.insert(name, text.into_bytes());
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
        let all = match self.find(&name).is_some() {
            true => at_the_end(self.text(&name)?, &new)?,
            false => format!("<Relationships xmlns=\"{RELATIONS}\">{new}</Relationships>"),
        };
        self.set(&name, all);
        Ok(id)
    }

    /// The names of the parts that say what others need.
    fn all_needs(&self) -> Vec<String> {
        let names = self.all.keys().filter(|name| same(name).ends_with(".rels"));
        names.cloned().collect()
    }

    /// The names of all parts that are XML.
    fn texts(&self) -> Vec<String> {
        let all = self.all.iter();
        let all = all.filter(|(name, data)| is_xml(name, data) || wide(data).is_some());
        all.map(|(name, _)| name.clone()).collect()
    }

    // ---- what is refused ----

    /// What the file says about its parts, and what their names do.
    fn check_names(&self) -> Result<(), ApiError> {
        walk(self.text(TYPES)?, |found| {
            let kind = begins(found.event).and_then(|e| attribute(e, "ContentType"));
            let wrong = kind.and_then(|kind| Wrong::of_type(&kind));
            wrong.map_or(Ok(()), |wrong| Err(wrong.refuse()))
        })?;
        let names: Vec<String> = self.all.keys().map(|name| same(name)).collect();
        let mut seen = BTreeSet::new();
        if let Some(name) = names.iter().find(|name| !seen.insert(*name)) {
            return Err(refused(format!(
                "This file has the part {name} twice. Save it again, and upload that."
            )));
        }
        for (part, wrong) in [
            ("vbaproject", Wrong::Macros),
            ("macrosheets/", Wrong::Macros),
            ("activex/", Wrong::Controls),
            ("externallinks/", Wrong::Workbook),
        ] {
            if names.iter().any(|name| name.contains(part)) {
                return Err(wrong.refuse());
            }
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
        if names.iter().any(|name| name.ends_with("/connections.xml")) {
            return Err(Wrong::Data.refuse());
        }
        Ok(())
    }

    /// Looks at the content of all parts. Some are files with parts of their own.
    fn check_inside(&self, depth: usize, room: &mut usize) -> Result<(), ApiError> {
        for (name, data) in &self.all {
            if data.starts_with(OLD) {
                return Err(Wrong::Program.refuse());
            }
            if !data.starts_with(ZIP) {
                continue;
            }
            if depth == DEPTH_MAX {
                return Err(refused(
                    "This file has another file in it, which has one in it, too, and so on. Take \
                     them out, and upload it again.",
                ));
            }
            check_file(data, depth + 1, room).map_err(|e| {
                let name = name.rsplit('/').next().unwrap_or_default();
                refused(format!("{name}, which is in this file: {}", e.message()))
            })?;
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
        let main: String = main.ok_or_else(wrong)?;
        let main = self.find(&main).ok_or_else(wrong)?.to_string();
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

    /// Looks at everything that is written in a part.
    fn check_part(&self, name: &str) -> Result<(), ApiError> {
        let Some(text) = wide(&self.all[name]) else {
            let text = self.text(name)?;
            check_loads(text)?;
            return match is_old_drawing(name) && !is_whole(text) {
                true => Ok(()),
                false => self.check_text(text),
            };
        };
        // Programs that work with Excel keep things like this, and some of it is no XML at all.
        if !is_whole(&text) && !is_old_drawing(name) {
            return Ok(());
        }
        check_loads(&text)?;
        self.check_text(&text)
    }

    /// Looks for fields and formulas that load something.
    fn check_text(&self, text: &str) -> Result<(), ApiError> {
        let mut fields = Fields::default();
        let mut formulas: Vec<String> = Vec::new();
        // The element whose text is one of them, with how many others it stands in.
        let mut within: Option<(usize, bool)> = None;
        walk(text, |found| {
            if let Some((depth, is_field)) = within {
                if let Some(text) = text_of(found.event) {
                    match formulas.last_mut().filter(|_| !is_field) {
                        Some(formula) => formula.push_str(&text),
                        None => fields.text(&text),
                    }
                }
                if matches!(found.event, Event::End(_)) && found.depth == depth {
                    within = None;
                }
                return Ok(());
            }
            let Some(e) = begins(found.event) else {
                return Ok(());
            };
            let has_text = matches!(found.event, Event::Start(_));
            match local(e.name().as_ref()) {
                "fldSimple" => prefixed(e, "instr").into_iter().for_each(|f| fields.add(f)),
                "p" => fields.line(),
                "fldChar" => {
                    let kinds = prefixed(e, "fldCharType");
                    fields.mark(kinds.first().map_or("", |kind| kind.trim()));
                }
                "instrText" | "delInstrText" if has_text => within = Some((found.depth, true)),
                "f"
                | "definedName"
                | "formula"
                | "formula1"
                | "formula2"
                | "calculatedColumnFormula"
                | "totalsRowFormula"
                    if has_text =>
                {
                    formulas.push(String::new());
                    within = Some((found.depth, false));
                }
                _ => {}
            }
            Ok(())
        })?;
        fields.check()?;
        if self.app == App::Excel {
            formulas
                .iter()
                .try_for_each(|formula| check_formula(formula))?;
        }
        Ok(())
    }

    // ---- what is changed ----

    /// Lets links lead to the pages, and refuses everything else that is loaded from elsewhere. A
    /// file that `is_inside` another one stays as it is.
    fn change_needs(&mut self, name: &str, is_inside: bool) -> Result<(), ApiError> {
        let mut changes = Changes::default();
        let mut without = Vec::new();
        let text = self.text(name)?;
        walk(text, |found| {
            let Some(e) = begins(found.event) else {
                return Ok(());
            };
            let Some(need) = need(e) else {
                return Ok(());
            };
            if let Some(wrong) = Wrong::of_kind(&need.kind) {
                return Err(wrong.refuse());
            }
            if !need.is_elsewhere {
                return Ok(());
            }
            let target = &need.target;
            match need.kind.as_str() {
                "hyperlink" if is_inside && leads_to_pages(target) => {
                    return Err(refused(
                        "Its link to the pages only works in the file itself, not in one that is \
                         in it. Take the link out, and upload the file again.",
                    ));
                }
                "hyperlink" if leads_to_pages(target) => {
                    let id = escaped(&need.id);
                    let namespace = "http://schemas.openxmlformats.org/package/2006/relationships";
                    let new = format!(
                        "<Relationship xmlns=\"{namespace}\" Id=\"{id}\" \
                         Type=\"{RELATED}/hyperlink\" Target=\"{LINK}\" TargetMode=\"External\"/>"
                    );
                    changes.add(found.place, new);
                }
                "hyperlink" => check_link(target)?,
                "attachedTemplate" if is_inside => {
                    return Err(refused(
                        "It loads its template from elsewhere. In Word, choose Developer, Document \
                         Template, and attach “Normal”. Then put it in again.",
                    ));
                }
                // Where Word looks for the template on the computer of whoever wrote the file.
                "attachedTemplate" => {
                    changes.add(found.place, String::new());
                    without.push(need.id);
                }
                "image" => return Err(picture_from(target)),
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
        let part = same(name).replacen("_rels/", "", 1);
        let part = part.trim_end_matches(".rels").to_string();
        if !without.is_empty() && self.find(&part).is_some() {
            let mut changes = Changes::default();
            let text = self.text(&part)?;
            walk(text, |found| {
                if let Event::Empty(e) = found.event
                    && prefixed(e, "id").iter().any(|id| without.contains(id))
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
        let codes = |text: &str| {
            let names = text::placeholders(text);
            names
                .iter()
                .filter(|(_, name)| *name == text::QR_CODE)
                .count()
        };
        let all = codes(&text);
        if all == 0 {
            return Ok(false);
        }
        // Anywhere else, a picture would damage the file.
        let (mut in_text, mut right) = (false, 0);
        walk(&text, |found| {
            match found.event {
                Event::Start(e) => in_text = e.name().as_ref() == "w:t",
                Event::Text(part) if in_text => right += part.matches(&placeholder).count(),
                Event::Text(_) => {}
                _ => in_text = false,
            }
            Ok(())
        })?;
        if right != all {
            return Err(refused(
                "A QR code can only stand in the text of a Word file, and not in the alternative \
                 text of a picture, in a field or in a drawing.",
            ));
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
                    known = prefixed(e, "id").into_iter().next();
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

/// Looks for what old drawings load, and for where letters for many people get their names.
fn check_loads(text: &str) -> Result<(), ApiError> {
    let mut is_old = false;
    elements(text, |e| {
        let name = e.name();
        let name = local(name.as_ref());
        if name == "mailMerge" {
            return Err(refused(
                "This file is a letter for a mail merge, which takes names from elsewhere. In \
                 Word, choose Mailings, Start Mail Merge, Normal Word Document, and upload it \
                 again.",
            ));
        }
        let all = attributes(e);
        is_old |= all.iter().any(|(key, value)| {
            (key == "xmlns" || key.starts_with("xmlns:")) && value.trim() == OLD_DRAWINGS
        });
        if !is_old {
            return Ok(());
        }
        let is_picture = ["imagedata", "fill", "stroke", "image"].contains(&name);
        for (key, value) in &all {
            match local(key) {
                "href" if !is_picture => check_link(value)?,
                "href" | "src" if !plain(value).is_empty() => return Err(picture_from(value)),
                _ => {}
            }
        }
        Ok(())
    })
}

fn picture_from(address: &str) -> ApiError {
    refused(format!(
        "This file loads a picture from {}. Put the picture itself into the file, and upload it \
         again.",
        address::host(address)
    ))
}

/// Looks into a file that is in another one. `room` is how much may still come out of all of
/// them.
fn check_file(data: &[u8], depth: usize, room: &mut usize) -> Result<(), ApiError> {
    let mut parts = Parts::of(App::Word, data, room)?;
    let apps = [App::Word, App::Excel, App::PowerPoint];
    let app = apps.into_iter().find(|app| {
        parts.app = *app;
        parts.main().is_ok()
    });
    parts.app = app.ok_or_else(|| Wrong::Program.refuse())?;
    parts.check(depth, room)
}

impl Parts {
    /// Unpacks a file.
    fn of(app: App, data: &[u8], room: &mut usize) -> Result<Self, ApiError> {
        let limits = Limits {
            unpacked: *room,
            ..LIMITS
        };
        let all = unpack(data, &limits).map_err(|e| {
            let text = format!("This {} file cannot be read. {}", app.name(), e.message());
            refused(text)
        })?;
        *room = room.saturating_sub(all.values().map(Vec::len).sum());
        Ok(Self { app, all })
    }

    /// Refuses everything that would do more than show something. Links to the pages are ready
    /// then.
    fn check(&mut self, depth: usize, room: &mut usize) -> Result<(), ApiError> {
        self.check_names()?;
        self.check_inside(depth, room)?;
        for name in self.all_needs() {
            self.change_needs(&name, depth > 0)?;
        }
        for name in self.texts() {
            self.check_part(&name)?;
        }
        Ok(())
    }
}

impl Template {
    pub fn read(app: App, data: &[u8]) -> Result<Self, ApiError> {
        if data.starts_with(OLD) {
            return Err(refused(format!(
                "This file is protected with a password, or of an old {}. Save it again without a \
                 password, and upload that.",
                app.name()
            )));
        }
        if !data.starts_with(ZIP) {
            return Err(refused(format!("This is no {} file.", app.name())));
        }
        let mut room = LIMITS.unpacked;
        let mut parts = Parts::of(app, data, &mut room)?;
        parts.check(0, &mut room)?;
        let main = parts.main()?;
        for name in parts.texts() {
            // Letters of two bytes stay as they are.
            let Ok(text) = parts.text(&name) else {
                continue;
            };
            // Almost all parts have none.
            if !text.contains('{') || is_old_drawing(&name) && !is_whole(text) {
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
            let is_text = is_xml(&name, &data);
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
