//! A scenario as one file, to keep it or to give it to others: a ZIP with `scenario.json`, and the
//! email and the pages as HTML with their files beside them.

use std::collections::{BTreeMap, HashSet};
use std::io::{Cursor, Write};

use serde::{Deserialize, Serialize};
use siphon_db::emails::Attachment;
use siphon_protocol::rules::{About, Handling, Rule, Test, Then};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::import::{Limits, decode, fit, page_of, unpack};
use super::mail::Mail;
use super::{
    FIELDS_MAX, File, Files, HTML_MAX, Kind, RULES_MAX, Report, STAGES_MAX, StageField,
    all_or_none, email, file, megabytes,
};
use crate::ApiError;
use crate::attachments::{self, ATTACHMENTS_MAX};
use crate::services::KINDS;

/// Everything in the file, in bytes, packed or not.
pub const BUNDLE_MAX: usize = 100 * 1024 * 1024;
const LIMITS: Limits = Limits {
    // The names of the files need some room, too.
    size: BUNDLE_MAX + 1024 * 1024,
    unpacked: BUNDLE_MAX,
    entries: 5000,
    // A page can have such files.
    hidden: true,
};
/// The part that says what the scenario consists of.
const INDEX: &str = "scenario.json";
/// Longest one, in bytes. Everything in it is shown whenever somebody opens the scenario.
const INDEX_MAX: usize = 4 * 1024 * 1024;
/// How it is written now. Any change that an older SIPHON would read wrongly needs another number.
///
/// 2: rules about departments and positions. 3: attachments. Without any of these it is still the
/// first version.
const VERSION: u64 = 3;
const VERSION_PEOPLE: u64 = 2;
const VERSION_FIRST: u64 = 1;
/// Longest name of a page, in characters.
const NAME_MAX: usize = 200;

#[derive(Clone, Debug, Default)]
pub struct Bundle {
    pub name: String,
    pub description: String,
    pub language: String,
    pub tags: Vec<String>,
    pub redirect_url: Option<String>,
    pub email: Option<Email>,
    pub pages: Vec<Page>,
}

#[derive(Clone, Debug, Default)]
pub struct Email {
    pub subject: String,
    pub html: String,
    /// Empty when it is made from the HTML.
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub files: Files,
    /// What was changed while it was read. It is not written.
    pub report: Report,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    /// Rules lead to it. The file has numbers instead.
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub html: String,
    pub service_kind: Option<String>,
    pub fields: Vec<StageField>,
    pub rules: Vec<Rule>,
    pub files: Files,
    /// What was changed while it was read. It is not written.
    pub report: Report,
}

// ---- scenario.json ----

/// All that is certain about a file of another SIPHON.
#[derive(Deserialize)]
struct Written {
    siphon_scenario: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Index {
    siphon_scenario: u64,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    redirect_url: Option<String>,
    #[serde(default)]
    email: Option<EmailEntry>,
    #[serde(default)]
    pages: Vec<PageEntry>,
}

#[derive(Serialize, Deserialize)]
struct EmailEntry {
    subject: String,
    /// Its place in the ZIP. Its files are in the same folder.
    html: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<Attachment>,
}

#[derive(Serialize, Deserialize)]
struct PageEntry {
    name: String,
    slug: String,
    html: String,
    #[serde(default)]
    service_kind: Option<String>,
    #[serde(default)]
    fields: Vec<StageField>,
    #[serde(default)]
    rules: Vec<RuleEntry>,
}

#[derive(Serialize, Deserialize)]
struct RuleEntry {
    #[serde(flatten)]
    about: About,
    test: Test,
    then: ThenEntry,
}

/// [`Then`] with the number of a page, counted from 1.
#[derive(Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum ThenEntry {
    GoTo { page: usize },
    AskAgain { message: String },
    Finish,
}

// ---- writing ----

/// A name for the HTML beside these files.
fn free_name(name: &str, files: &Files) -> String {
    let taken = |name: &String| files.keys().any(|path| path.eq_ignore_ascii_case(name));
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
    let more = (2..).map(|n| format!("{stem}-{n}.{end}"));
    let mut names = std::iter::once(name.to_string()).chain(more);
    names.find(|name| !taken(name)).unwrap_or_default()
}

/// What goes into the ZIP, with its place there.
#[derive(Default)]
struct Entries<'a> {
    list: Vec<(String, &'a [u8], bool)>,
}

impl<'a> Entries<'a> {
    fn add(&mut self, folder: &str, name: &str, data: &'a [u8]) -> String {
        let place = format!("{folder}/{name}");
        self.list.push((place.clone(), data, true));
        place
    }

    fn files(&mut self, folder: &str, files: &'a Files) {
        for (path, file) in files {
            let kind = file.content_type.as_str();
            // These are packed already.
            let packed = kind.starts_with("image/") && kind != "image/svg+xml"
                || kind.starts_with("video/")
                || kind.starts_with("font/woff");
            let place = format!("{folder}/{path}");
            self.list.push((place, &file.data, !packed));
        }
    }
}

/// The scenario as a file. The same scenario always gives the same bytes.
pub fn write(b: &Bundle) -> Result<Vec<u8>, ApiError> {
    let mut entries = Entries::default();
    let mut email = b.email.clone();
    if let Some(Email {
        attachments, files, ..
    }) = &mut email
    {
        // Their own ids would say from where they come.
        attachments::with_ids(attachments, files, (1..).map(Uuid::from_u128));
    }
    let has_attachments = email.as_ref().is_some_and(|e| !e.attachments.is_empty());
    let email = email.as_ref().map(|email| {
        let name = free_name("email.html", &email.files);
        let html = entries.add("email", &name, email.html.as_bytes());
        let text = (!email.text.is_empty()).then(|| {
            let name = free_name("email.txt", &email.files);
            entries.add("email", &name, email.text.as_bytes())
        });
        entries.files("email", &email.files);
        EmailEntry {
            subject: email.subject.clone(),
            html,
            text,
            attachments: email.attachments.clone(),
        }
    });
    let mut pages = Vec::new();
    for (number, page) in (1..).zip(&b.pages) {
        let folder = format!("pages/{number:02}-{}", page.slug);
        let name = free_name("page.html", &page.files);
        let html = entries.add(&folder, &name, page.html.as_bytes());
        entries.files(&folder, &page.files);
        let rules = page.rules.iter().map(|rule| written(rule, page, &b.pages));
        pages.push(PageEntry {
            name: page.name.clone(),
            slug: page.slug.clone(),
            html,
            service_kind: page.service_kind.clone(),
            fields: page.fields.clone(),
            rules: rules.collect::<Result<_, _>>()?,
        });
    }
    let mut rules = b.pages.iter().flat_map(|page| &page.rules);
    let about_people = rules.any(|rule| rule.person().is_some());
    let index = Index {
        // The oldest version that knows everything in it.
        siphon_scenario: match (has_attachments, about_people) {
            (true, _) => VERSION,
            (false, true) => VERSION_PEOPLE,
            (false, false) => VERSION_FIRST,
        },
        name: b.name.clone(),
        description: b.description.clone(),
        language: b.language.clone(),
        tags: b.tags.clone(),
        redirect_url: b.redirect_url.clone(),
        email,
        pages,
    };
    let index = serde_json::to_vec_pretty(&index).map_err(ApiError::internal)?;
    if index.len() > INDEX_MAX {
        return Err(ApiError::bad_request(
            "The names of fields and the rules of this scenario are too long for one file. \
             Make their texts shorter.",
        ));
    }
    let size = index.len() + entries.list.iter().map(|(_, d, _)| d.len()).sum::<usize>();
    if size > BUNDLE_MAX {
        return Err(too_large());
    }
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let first = [(INDEX.to_string(), index.as_slice(), true)];
    for (place, data, pack) in first.into_iter().chain(entries.list) {
        let method = if pack {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        // Without the time, which would say when somebody worked on it.
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(zip::DateTime::default());
        zip.start_file(place, options).map_err(ApiError::internal)?;
        zip.write_all(data).map_err(ApiError::internal)?;
    }
    let done = zip.finish().map_err(ApiError::internal)?;
    Ok(done.into_inner())
}

pub(crate) fn too_large() -> ApiError {
    ApiError::bad_request(format!(
        "The pages and files of this scenario have more than {} together, which is too much for \
         one file. Make images smaller.",
        megabytes(BUNDLE_MAX)
    ))
}

fn written(rule: &Rule, of: &Page, pages: &[Page]) -> Result<RuleEntry, ApiError> {
    let then = match &rule.then {
        Then::GoTo { stage } => {
            let place = pages.iter().position(|page| page.id == *stage);
            let place = place.ok_or_else(|| {
                ApiError::bad_request(format!(
                    "A rule of the page “{}” leads to a page that is gone. Correct it first.",
                    of.name
                ))
            })?;
            ThenEntry::GoTo { page: place + 1 }
        }
        Then::AskAgain { message } => ThenEntry::AskAgain {
            message: message.clone(),
        },
        Then::Finish => ThenEntry::Finish,
    };
    Ok(RuleEntry {
        about: rule.about.clone(),
        test: rule.test.clone(),
        then,
    })
}

// ---- reading ----

fn wrong(text: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request(format!("This file cannot be used: {text}"))
}

/// Reads a file that anybody can have written: every page is cleaned and checked like an uploaded
/// one.
pub fn read(data: &[u8]) -> Result<Bundle, ApiError> {
    if !data.starts_with(b"PK") {
        return Err(ApiError::bad_request(
            "This is not a scenario. Upload a ZIP that SIPHON has saved.",
        ));
    }
    let mut all = unpack(data, &LIMITS)?;
    // Somebody may have packed the folder instead of what is in it.
    let index = match all.remove(INDEX) {
        Some(index) => index,
        None => {
            let folders = all.keys().filter_map(|path| path.strip_suffix(INDEX));
            let mut folders = folders.filter(|f| f.ends_with('/') && f.matches('/').count() == 1);
            let folder = folders.next().map(String::from).ok_or_else(|| {
                ApiError::bad_request(
                    "This ZIP has no scenario.json, so it is not a scenario. To use a page of it, \
                     open a scenario and import the page there.",
                )
            })?;
            let inside = |(path, data): (String, Vec<u8>)| {
                Some((path.strip_prefix(&folder)?.to_string(), data))
            };
            all = all.into_iter().filter_map(inside).collect();
            all.remove(INDEX).unwrap_or_default()
        }
    };
    let index = read_index(&index)?;
    if index.pages.len() > STAGES_MAX {
        return Err(wrong(format!(
            "it has {} pages. A scenario can have up to {STAGES_MAX} pages.",
            index.pages.len()
        )));
    }
    let mut room = BUNDLE_MAX;
    let email = index.email.map(|entry| read_email(&all, entry, &mut room));
    let email = email.transpose()?;
    let ids: Vec<Uuid> = index.pages.iter().map(|_| Uuid::new_v4()).collect();
    let mut slugs = HashSet::new();
    let mut pages = Vec::new();
    for (entry, id) in index.pages.into_iter().zip(&ids) {
        if !slugs.insert(entry.slug.clone()) {
            let text = format!("two pages have the same address “{}”.", entry.slug);
            return Err(wrong(text));
        }
        let name = entry.name.clone();
        let page = read_page(&all, entry, *id, &ids, &mut room);
        pages.push(page.map_err(|e| about(&name, &e))?);
    }
    Ok(Bundle {
        name: index.name,
        description: index.description,
        language: index.language,
        tags: index.tags,
        redirect_url: index.redirect_url,
        email,
        pages,
    })
}

/// The same error with the page that it is about.
pub(crate) fn about(page: &str, e: &ApiError) -> ApiError {
    let name: String = page.chars().take(50).collect();
    ApiError::bad_request(format!("The page “{name}”: {}", e.message()))
}

fn read_index(data: &[u8]) -> Result<Index, ApiError> {
    let unclear = |e: serde_json::Error| {
        let reason: String = e.to_string().chars().take(150).collect();
        wrong(format!("{INDEX} is not as SIPHON writes it ({reason})."))
    };
    if data.len() > INDEX_MAX {
        let size = megabytes(data.len());
        return Err(wrong(format!("{INDEX} has {size}, which is too much.")));
    }
    // Never as a `Value`: that can take a hundred times as much memory as the text.
    let written: Written = serde_json::from_slice(data).map_err(unclear)?;
    let version = written.siphon_scenario;
    if version.is_some_and(|version| version > VERSION) {
        return Err(ApiError::bad_request(
            "This file was saved by a newer SIPHON. Update this one, then upload it again.",
        ));
    }
    if version.is_none_or(|version| version < VERSION_FIRST) {
        return Err(wrong(format!("{INDEX} does not say how it is written.")));
    }
    if has_zero(data) {
        return Err(zero(INDEX));
    }
    serde_json::from_slice(data).map_err(unclear)
}

/// Whether a text in this JSON has the character with the number 0, which the database cannot
/// keep. JSON has only one way to write it.
fn has_zero(json: &[u8]) -> bool {
    let mut at = 0;
    while let Some(byte) = json.get(at) {
        if json[at..].starts_with(b"\\u0000") {
            return true;
        }
        // What follows belongs to it, also another backslash.
        at += if *byte == b'\\' { 2 } else { 1 };
    }
    false
}

fn zero(place: &str) -> ApiError {
    wrong(format!("{place} has the character with the number 0."))
}

type Unpacked = BTreeMap<String, Vec<u8>>;

fn read_text(all: &Unpacked, place: &str) -> Result<String, ApiError> {
    let short: String = place.chars().take(100).collect();
    let data = all
        .get(place)
        .ok_or_else(|| wrong(format!("{short} is missing in it.")))?;
    // With scripts, which are taken out.
    if data.len() > 4 * HTML_MAX {
        let size = megabytes(data.len());
        return Err(wrong(format!("{short} has {size}, which is too much.")));
    }
    let text = decode(data);
    if text.contains('\0') {
        return Err(zero(&short));
    }
    Ok(text)
}

/// The files in the folder of an HTML file. Several pages can have one folder, but there is only so
/// much `room` for the files of all.
fn beside(
    all: &Unpacked,
    html: &str,
    text: Option<&str>,
    kind: Kind,
    room: &mut usize,
) -> Result<Files, ApiError> {
    let folder = html.rfind('/').map_or("", |at| &html[..=at]);
    let own = |path: &&String| path.as_str() != html && Some(path.as_str()) != text;
    let paths = all.keys().filter(|path| path.starts_with(folder));
    let paths: Vec<&String> = paths.filter(own).collect();
    // Before anything of them is copied.
    let sizes = paths
        .iter()
        .map(|path| (path[folder.len()..].to_string(), all[*path].len()));
    fit(sizes, kind)?;
    let size = paths.iter().map(|path| all[*path].len()).sum();
    *room = room.checked_sub(size).ok_or_else(too_large)?;
    let files = paths.into_iter().map(|path| {
        let file: File = file(path, all[path].clone());
        (path[folder.len()..].to_string(), file)
    });
    Ok(files.collect())
}

fn read_email(all: &Unpacked, entry: EmailEntry, room: &mut usize) -> Result<Email, ApiError> {
    let html = read_text(all, &entry.html)?;
    let text = entry.text.as_deref();
    let mail = Mail {
        subject: entry.subject,
        html: Some(html),
        text: text.map(|place| read_text(all, place)).transpose()?,
        files: beside(all, &entry.html, text, Kind::Email, room)?,
        attached: Vec::new(),
    };
    let mut made = email::email_of(mail, true)?;
    let mut attachments = entry.attachments;
    if attachments.len() > ATTACHMENTS_MAX {
        let text = format!("An email can have up to {ATTACHMENTS_MAX} attachments.");
        return Err(ApiError::bad_request(text));
    }
    let ids = std::iter::repeat_with(Uuid::new_v4);
    attachments::with_ids(&mut attachments, &mut made.files, ids);
    Ok(Email {
        subject: made.subject,
        html: made.html,
        text: made.text,
        attachments,
        files: made.files,
        report: made.report,
    })
}

fn read_page(
    all: &Unpacked,
    entry: PageEntry,
    id: Uuid,
    ids: &[Uuid],
    room: &mut usize,
) -> Result<Page, ApiError> {
    if entry.rules.len() > RULES_MAX || entry.fields.len() > FIELDS_MAX {
        let text = format!("A page can have up to {FIELDS_MAX} fields and {RULES_MAX} rules.");
        return Err(ApiError::bad_request(text));
    }
    if let Some(kind) = entry.service_kind.as_ref()
        && !KINDS.contains(&kind.as_str())
    {
        let kind: String = kind.chars().take(50).collect();
        let kinds = KINDS.join(", ");
        let text = format!("There is no kind of service “{kind}”. There are {kinds}.");
        return Err(ApiError::bad_request(text));
    }
    let html = read_text(all, &entry.html)?;
    let files = beside(all, &entry.html, None, Kind::Page, room)?;
    let mut made = page_of(String::new(), &html, files, true)?;
    for field in &mut made.fields {
        let Some(given) = entry.fields.iter().find(|f| f.name == field.name) else {
            continue;
        };
        let label = given.label.chars().filter(|c| !c.is_control());
        let label: String = label.take(NAME_MAX).collect();
        if !label.trim().is_empty() {
            field.label = label.trim().into();
        }
        // Nobody notices in a file that a password would not be locked.
        let open = matches!(given.handling, Handling::Keep | Handling::Username);
        if field.handling.is_secret() && open {
            made.report.changed.push(format!(
                "The answer to “{}” would have been open to everybody. It is locked now.",
                field.label
            ));
        } else {
            field.handling = given.handling;
        }
    }
    all_or_none(&mut made.fields);
    let rules = entry.rules.into_iter().map(|rule| {
        let then = match rule.then {
            ThenEntry::GoTo { page } => {
                let stage = page.checked_sub(1).and_then(|at| ids.get(at));
                let stage = *stage.ok_or_else(|| {
                    let text = format!("A rule leads to page {page}, which is not there.");
                    ApiError::bad_request(text)
                })?;
                Then::GoTo { stage }
            }
            ThenEntry::AskAgain { message } => Then::AskAgain { message },
            ThenEntry::Finish => Then::Finish,
        };
        Ok(Rule {
            about: rule.about,
            test: rule.test,
            then,
        })
    });
    Ok(Page {
        id,
        name: entry.name,
        slug: entry.slug,
        html: made.html,
        service_kind: entry.service_kind,
        fields: made.fields,
        rules: rules.collect::<Result<_, ApiError>>()?,
        files: made.files,
        report: made.report,
    })
}
