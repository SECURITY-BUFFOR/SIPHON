//! Files that come with an email. Everybody gets one of their own, with their link in it, so that
//! the results say who opened it. The files load a picture or open a link and do nothing else.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use siphon_db::emails::{Attachment, AttachmentKind, Paper};
use siphon_protocol::link::Attached;
use siphon_protocol::text;
use uuid::Uuid;

use crate::ApiError;
use crate::emails::{Links, Values};
use crate::pages::email::{Part, Problem, SUBJECT_MAX, unknown_in_email};
use crate::pages::{self, Brand, Files};
use design::model::{Filling, Image, Pictures, Stored};
pub(crate) use design::pictures as pictures_in;
use design::tree::Node;
use design::view::{Use, View};
use design::{Filled, model};
pub use fonts::file as font_file;
use own::{Addresses, Own};
pub use own::{Tells, look_into};
use sheet::Sheet;

mod calendar;
mod design;
mod draw;
mod excel;
mod fonts;
mod layout;
mod office;
mod own;
mod pdf;
mod picture;
mod powerpoint;
mod shapes;
mod sheet;
mod web;
mod word;

/// So many files can come with one email.
pub const ATTACHMENTS_MAX: usize = 5;
/// Longest text of a file, in characters.
const TEXT_MAX: usize = 20_000;
/// Longest name of a file without its ending, in characters.
const NAME_MAX: usize = 120;
/// So many working days after the email an invitation can be.
const DAYS_MAX: u16 = 60;
/// Longest meeting, in minutes.
const MINUTES_MAX: u16 = 24 * 60;

/// For whom a file is made, by whom and when.
pub struct Reader<'a> {
    pub values: &'a Values<'a>,
    pub brand: &'a Brand,
    /// The name and the address of the sender. The name can be empty.
    pub from: (String, String),
    pub now: DateTime<Utc>,
    pub zone: Tz,
}

/// A file as one person gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub name: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

/// How the name of such a file ends.
fn ending(a: &Attachment) -> &str {
    match a.kind {
        AttachmentKind::Docx => "docx",
        AttachmentKind::Xlsx => "xlsx",
        AttachmentKind::Pptx => "pptx",
        AttachmentKind::Pdf => "pdf",
        AttachmentKind::Html => "html",
        AttachmentKind::Svg => "svg",
        AttachmentKind::Ics => "ics",
        AttachmentKind::Own => a.file.rsplit_once('.').map_or("", |(_, ending)| ending),
    }
}

fn content_type(ending: &str) -> &'static str {
    match ending {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "svg" => "image/svg+xml",
        "ics" => "text/calendar; charset=utf-8; method=PUBLISH",
        _ => "application/octet-stream",
    }
}

/// Letters that turn the direction of a text, so that a name looks as if it ended differently.
fn turns(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A name that every computer can store, with this ending.
fn file_name(name: &str, ending: &str) -> String {
    let end = format!(".{ending}");
    let cut = name.len().checked_sub(end.len());
    let cut = cut.filter(|at| {
        name.get(*at..)
            .is_some_and(|e| e.eq_ignore_ascii_case(&end))
    });
    let (stem, end) = match cut {
        Some(at) => name.split_at(at),
        None => (name, end.as_str()),
    };
    let letters = stem.chars().filter(|c| !c.is_control() && !turns(*c));
    let letters = letters.map(|c| match c {
        '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
        c => c,
    });
    let stem: String = letters.collect();
    let stem: String = stem
        .trim_matches([' ', '.'])
        .chars()
        .take(NAME_MAX)
        .collect();
    match stem.trim_end_matches([' ', '.']) {
        "" => format!("Attachment{end}"),
        stem => format!("{stem}{end}"),
    }
}

/// An attachment as it is stored: its name has its ending, and it has only what its kind needs.
pub(crate) fn tidy(mut a: Attachment) -> Attachment {
    a.name = a.name.trim().to_string();
    if a.kind != AttachmentKind::Own {
        a.file.clear();
    }
    if a.kind != AttachmentKind::Ics {
        for text in [&mut a.title, &mut a.text, &mut a.button, &mut a.time] {
            text.clear();
        }
        (a.days, a.minutes) = (0, 0);
    }
    if a.kind.is_designed() {
        design::tidy(&mut a);
    } else {
        a.html.clear();
        a.paper = Paper::default();
    }
    let end = format!(".{}", ending(&a));
    if !a.name.is_empty() && end != "." && !a.name.to_lowercase().ends_with(&end) {
        a.name += &end;
    }
    a
}

/// Where a file is stored that somebody made for an attachment, with an id as its name.
const FOLDER: &str = "attachments/";

/// Whether a file of an email is one that somebody made for an attachment.
pub(crate) fn is_own(path: &str) -> bool {
    let name = path.strip_prefix(FOLDER);
    let name = name.and_then(|name| name.rsplit_once('.'));
    name.is_some_and(|(id, _)| id.parse::<Uuid>().is_ok())
}

/// The files that somebody made for these.
pub(crate) fn own_files(all: &[Attachment]) -> BTreeSet<&str> {
    let own = all.iter().filter(|a| a.kind == AttachmentKind::Own);
    own.map(|a| a.file.as_str()).collect()
}

/// The pictures in those that people design here. They are files of the email, too.
fn pictures(all: &[Attachment]) -> BTreeSet<String> {
    all.iter().flat_map(|a| pictures_in(&a.html)).collect()
}

/// Brings the files that these need to the files of another email. A picture of that email may have
/// the name of one of theirs: then theirs moves into a folder.
pub(crate) fn bring_files(
    all: &mut [Attachment],
    mut files: Files,
    to: &mut Files,
) -> Result<(), ApiError> {
    let own = own_files(all);
    let own: BTreeSet<String> = own.into_iter().map(String::from).collect();
    let pictures = pictures(all);
    files.retain(|path, _| own.contains(path) || pictures.contains(path));
    let taken = |path: &str| {
        to.get(path)
            .is_some_and(|file| file.data != files[path].data)
    };
    let moved: BTreeSet<String> = pictures
        .into_iter()
        .filter(|path| files.contains_key(path) && taken(path))
        .collect();
    let folders = (1..).map(|n| match n {
        1 => FOLDER.to_string(),
        n => format!("attachments-{n}/"),
    });
    let is_free = |folder: &String| {
        let mut paths = moved.iter().map(|path| format!("{folder}{path}"));
        paths.all(|path| !to.contains_key(&path) && !files.contains_key(&path))
    };
    let folder = folders.into_iter().find(is_free).unwrap_or_default();
    if !moved.is_empty() {
        for a in all.iter_mut().filter(|a| a.kind.is_designed()) {
            a.html = pages::into_folder(&a.html, &folder, |path| moved.contains(path))?;
        }
    }
    to.extend(
        files
            .into_iter()
            .map(|(path, file)| match moved.contains(&path) {
                true => (format!("{folder}{path}"), file),
                false => (path, file),
            }),
    );
    Ok(())
}

/// Leaves out files that somebody made for an attachment that was never saved.
pub(crate) fn drop_unused(all: &[Attachment], files: &mut Files) {
    let own = own_files(all);
    files.retain(|path, _| !is_own(path) || own.contains(path.as_str()));
}

/// Gives attachments and their files other ids.
pub(crate) fn with_ids(
    all: &mut [Attachment],
    files: &mut Files,
    ids: impl IntoIterator<Item = Uuid>,
) {
    let (own, rest): (Files, Files) = std::mem::take(files)
        .into_iter()
        .partition(|(path, _)| is_own(path));
    *files = rest;
    for (a, id) in all.iter_mut().zip(ids) {
        a.id = id;
        if a.kind == AttachmentKind::Own {
            let new = format!("{FOLDER}{id}.{}", ending(a));
            if let Some(file) = own.get(&a.file) {
                files.insert(new.clone(), file.clone());
            }
            a.file = new;
        }
    }
}

/// What an attachment tells about whoever has it.
pub(crate) fn tells(a: &Attachment, files: &Files) -> Option<Tells> {
    if a.kind == AttachmentKind::Own {
        let own = own::of_file(&a.file, files.get(&a.file)).ok()?;
        return Some(own.tells());
    }
    let has = design::has(&a.html);
    Some(Tells {
        opened: !matches!(a.kind, AttachmentKind::Pdf | AttachmentKind::Ics),
        // An invitation always has it.
        link: has.link || a.kind == AttachmentKind::Ics,
        code: has.code,
    })
}

/// The names of the placeholders in a file that somebody made, or what is wrong with it.
pub(crate) fn names_in(a: &Attachment, files: &Files) -> Result<BTreeSet<String>, String> {
    let own = own::of_file(&a.file, files.get(&a.file));
    own.map(|own| own.names()).map_err(|e| e.message())
}

/// Notes which files have a QR code.
pub(crate) fn note_codes(all: &mut [Attachment], files: &Files) {
    for a in all.iter_mut() {
        a.qrcode = tells(a, files).is_some_and(|tells| tells.code);
    }
}

// ---- making them ----

/// An attachment that only lacks what is different for everybody. It is made once.
pub struct Ready {
    a: Attachment,
    /// What people design here, and the pictures in it.
    design: Option<Node>,
    pictures: Pictures,
    /// The same pictures for a PDF, as soon as somebody needs one.
    dots: OnceLock<BTreeMap<Image, pdf::Dots>>,
    /// What somebody made themselves.
    own: Option<Own>,
}

impl Ready {
    pub fn of(a: Attachment, files: &Files, brand: &Brand) -> Result<Self, ApiError> {
        let own = (a.kind == AttachmentKind::Own)
            .then(|| own::of_file(&a.file, files.get(&a.file))?.of_company(brand));
        let design = a.kind.is_designed().then(|| design::tree::read(&a.html));
        let design = design.transpose();
        let design = design.map_err(|(_, text)| ApiError::bad_request(text))?;
        let mut pictures = match &design {
            Some(tree) => pictures_of(tree, files, brand),
            None => Pictures::default(),
        };
        if a.kind == AttachmentKind::Pdf {
            // The name of the company stands there instead.
            pictures.logo = pictures.logo.filter(|logo| pdf::can_show(&logo.data));
        }
        Ok(Self {
            design,
            pictures,
            dots: OnceLock::new(),
            own: own.transpose()?,
            a,
        })
    }

    /// The pictures as a PDF has them. That takes a while, so it happens once for everybody.
    fn dots(&self) -> &BTreeMap<Image, pdf::Dots> {
        self.dots.get_or_init(|| {
            let files = self.pictures.files.iter();
            let files = files.map(|(path, stored)| (Image::File(path.clone()), stored));
            let logo = self.pictures.logo.iter();
            let all = files.chain(logo.map(|stored| (Image::Logo, stored)));
            all.filter_map(|(image, s)| Some((image, pdf::Dots::of(&s.data)?)))
                .collect()
        })
    }

    /// The names of all placeholders in it.
    pub fn names(&self) -> BTreeSet<String> {
        let mut names = placeholders(std::slice::from_ref(&self.a));
        names.extend(self.own.iter().flat_map(Own::names));
        names
    }

    /// The file for one person.
    pub fn make(&self, to: &Reader<'_>) -> Result<Made, ApiError> {
        let a = &self.a;
        let fill = |text: &str| text::fill_plain(text, |name| value(name, to.values, to.brand));
        let links = to.values.links;
        let ending = ending(a);
        let made = |data| Made {
            name: name_for(a, to.values, to.brand),
            content_type: content_type(&ending.to_ascii_lowercase()).into(),
            data,
        };
        if let Some(own) = &self.own {
            let addresses = Addresses {
                link: links.attached(Attached::Link(a.id)),
                picture: links.attached(Attached::Picture(a.id)),
                code: links.attached(Attached::Code(a.id)),
            };
            return own.make(to, &addresses).map(made);
        }
        if a.kind == AttachmentKind::Ics {
            let sheet = Sheet {
                title: sheet::clean(&fill(&a.title)),
                text: sheet::lines(&a.text, fill),
                button: sheet::clean(&fill(&a.button)),
                link: links.attached(Attached::Link(a.id)),
                author: sheet::clean(&to.brand.name),
            };
            return calendar::write(&sheet, a, to).map(|text| made(text.into_bytes()));
        }
        self.filled(to, |filled| {
            Ok(match a.kind {
                AttachmentKind::Docx => word::write(filled)?,
                AttachmentKind::Xlsx => excel::write(filled)?,
                AttachmentKind::Pptx => powerpoint::write(filled)?,
                AttachmentKind::Pdf => pdf::write(filled, self.dots())?,
                AttachmentKind::Html => web::page(filled).into_bytes(),
                _ => web::drawing(filled).into_bytes(),
            })
        })
        .map(made)
    }

    /// The pages as one person will see them, as a web page that tells nobody anything.
    pub fn preview(&self, to: &Reader<'_>) -> Result<String, ApiError> {
        let kind = self.a.kind;
        self.filled(to, |filled| {
            Ok(match kind {
                AttachmentKind::Html => {
                    let teller = web::teller(&filled.teller);
                    web::page(filled).replacen(&teller, "", 1)
                }
                kind => web::preview(filled, kind == AttachmentKind::Xlsx),
            })
        })
    }

    /// The pages as their editor shows them: placeholders stay, and each element says where it
    /// begins in the HTML.
    pub(crate) fn view(&self, brand: &Brand) -> Option<String> {
        let links = Links::sample();
        let view = View {
            paper: &self.a.paper,
            pictures: &self.pictures,
            colour: &brand.colour,
            company: &brand.name,
            using: Use::Editor {
                html: &self.a.html,
                code: &links.attached(Attached::Code(self.a.id)),
            },
        };
        let is_endless = self.a.kind == AttachmentKind::Xlsx;
        let tree = self.design.as_ref()?;
        Some(web::editor(&view, tree, is_endless))
    }

    /// Gives `then` the design with everything in it for one person.
    fn filled<T>(
        &self,
        to: &Reader<'_>,
        then: impl FnOnce(&Filled<'_>) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let tree = self.design.as_ref();
        let tree = tree.ok_or_else(|| ApiError::internal("the file was not read"))?;
        let (id, links, brand) = (self.a.id, to.values.links, to.brand);
        let fill = |text: &str| text::fill_plain(text, |name| value(name, to.values, brand));
        let link = links.attached(Attached::Link(id));
        let company = sheet::clean(&brand.name);
        let filling = Filling {
            text: &fill,
            link: &link,
            company: &company,
            colour: &brand.colour,
            pictures: &self.pictures,
        };
        let pages = model::build(tree, &self.a.paper, &filling);
        let title = match model::title(&pages) {
            // The name of the file says what it is, if nothing in it does.
            title if title.is_empty() => {
                let name = name_for(&self.a, to.values, brand);
                let stem = name
                    .rsplit_once('.')
                    .map_or(name.as_str(), |(stem, _)| stem);
                stem.to_string()
            }
            title => title,
        };
        then(&Filled {
            paper: &self.a.paper,
            tree,
            pages,
            filling: &filling,
            title,
            author: company.clone(),
            code: links.attached(Attached::Code(id)),
            teller: links.attached(Attached::Picture(id)),
            now: to.now,
        })
    }
}

/// The pictures that a design needs, as far as Office programs know them.
fn pictures_of(tree: &Node, files: &Files, brand: &Brand) -> Pictures {
    let paths = design::pictures_in(tree).into_iter();
    let known = paths.filter_map(|path| {
        let stored = Stored::of(&files.get(&path)?.data)?;
        Some((path, stored))
    });
    Pictures {
        files: known.collect(),
        logo: brand.logo.as_ref().and_then(|file| Stored::of(&file.data)),
    }
}

/// What a placeholder stands for, other than the link.
fn value(name: &str, values: &Values<'_>, brand: &Brand) -> Option<String> {
    match name {
        "company.name" => Some(brand.name.clone()),
        "company.support_address" => Some(brand.support_address.clone()),
        name => values.person.get(name).cloned(),
    }
}

/// What the file of an attachment is called for one person.
pub(crate) fn name_for(a: &Attachment, values: &Values<'_>, brand: &Brand) -> String {
    let name = text::fill_plain(&a.name, |name| value(name, values, brand));
    file_name(&name, ending(a))
}

/// The names of all placeholders in these.
pub(crate) fn placeholders(all: &[Attachment]) -> BTreeSet<String> {
    let parts = all
        .iter()
        .flat_map(|a| [&a.name, &a.title, &a.text, &a.button, &a.html]);
    let names = parts.flat_map(|part| text::placeholders(part));
    names.map(|(_, name)| name.to_string()).collect()
}

// ---- problems ----

/// Everything that stops somebody from saving an email with these attachments. Without the `files`
/// of the email, nothing is said about what is in them.
pub fn check(all: &[Attachment], files: Option<&Files>) -> Vec<Problem> {
    let mut found = Vec::new();
    let mut about = |a: Option<&Attachment>, (line, text): (u32, String)| {
        found.push(Problem {
            part: Part::Attachment,
            line,
            text,
            attachment: a.map(|a| a.id),
        });
    };
    if all.len() > ATTACHMENTS_MAX {
        let text = format!(
            "An email can have up to {ATTACHMENTS_MAX} attachments. This one has {}.",
            all.len()
        );
        about(None, (0, text));
    }
    let (mut ids, mut names) = (HashSet::new(), HashSet::new());
    for a in all {
        for wrong in wrong_in(a, files) {
            about(Some(a), wrong);
        }
        let name = file_name(&a.name, ending(a)).to_lowercase();
        if !ids.insert(a.id) {
            about(
                Some(a),
                (
                    0,
                    "This attachment is there twice. Remove one of them.".into(),
                ),
            );
        } else if !a.name.trim().is_empty() && !names.insert(name) {
            about(
                Some(a),
                (
                    0,
                    "Another attachment has the same name. Give this one a name of its own.".into(),
                ),
            );
        }
    }
    found
}

/// What is wrong with a text of an attachment, which people know as the `part`.
fn wrong_in_text(part: &str, text: &str, max: usize) -> Option<String> {
    let one_line = part != "text";
    if text.chars().count() > max {
        return Some(format!("The {part} can have up to {max} characters."));
    }
    if one_line && text.contains(['\n', '\r']) {
        return Some(format!("The {part} has to be one line."));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !"\n\r\t".contains(c))
    {
        return Some(format!(
            "The {part} has characters that nobody can see. Type it again."
        ));
    }
    let names = text::placeholders(text).into_iter().map(|(_, name)| name);
    names.into_iter().find_map(|name| match name {
        text::LINK if !one_line => None,
        text::LINK => Some(format!(
            "“link” cannot stand in the {part}. It works in the text."
        )),
        text::QR_CODE => Some(format!("A QR code cannot stand in the {part}.")),
        "company.logo" | "company.colour" => {
            Some(format!("“{name}” cannot stand in the {part} of a file."))
        }
        name => unknown_in_email(name),
    })
}

/// Everything that is wrong with an attachment, with the lines of its design where that is.
fn wrong_in(a: &Attachment, files: Option<&Files>) -> Vec<(u32, String)> {
    let all = wrong_around(a, files).into_iter().map(|text| (0, text));
    let mut all: Vec<(u32, String)> = all.collect();
    if !a.kind.is_designed() {
        return all;
    }
    let found = design::problems(a, files);
    let has = design::has(&a.html);
    if a.kind == AttachmentKind::Pdf && found.is_empty() && !has.link && !has.code {
        let text = "Nobody would know whether somebody opened this file. A PDF only tells when its \
                    link is used or its QR code is scanned, so give it one of them.";
        all.push((0, text.into()));
    }
    all.extend(found);
    all
}

/// The same without its design.
fn wrong_around(a: &Attachment, files: Option<&Files>) -> Vec<String> {
    let mut wrong = Vec::new();
    if a.name.trim().is_empty() {
        wrong.push("Enter a name for the file.".into());
    }
    wrong.extend(wrong_in_text("name", &a.name, SUBJECT_MAX));
    if a.kind == AttachmentKind::Own {
        if a.file.is_empty() {
            wrong.push("Upload the file.".into());
        } else if let Some(files) = files
            && let Err(e) = own::of_file(&a.file, files.get(&a.file))
        {
            wrong.push(e.message());
        }
        return wrong;
    }
    if a.kind.is_designed() {
        return wrong;
    }
    wrong.extend(wrong_in_text("title", &a.title, SUBJECT_MAX));
    wrong.extend(wrong_in_text("text", &a.text, TEXT_MAX));
    wrong.extend(wrong_in_text("name of the link", &a.button, SUBJECT_MAX));
    if a.kind == AttachmentKind::Ics {
        if calendar::time(&a.time).is_none() {
            wrong.push("Enter the time when the meeting begins, as in 10:00.".into());
        }
        if !(1..=MINUTES_MAX).contains(&a.minutes) {
            let text = "Enter how long the meeting is: from 1 minute to 24 hours.";
            wrong.push(text.into());
        }
        if a.days > DAYS_MAX {
            let text = format!("The meeting can be up to {DAYS_MAX} working days after the email.");
            wrong.push(text);
        }
    }
    wrong
}
