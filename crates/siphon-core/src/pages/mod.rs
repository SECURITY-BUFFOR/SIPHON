//! Pages of scenarios: text in, text out. Nothing here reads a database or the network.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use siphon_protocol::rules::Handling;

use crate::attachments;

pub(crate) mod address;
pub mod bundle;
mod clean;
pub mod email;
mod hidden;
pub(crate) mod import;
pub(crate) mod inspect;
pub(crate) mod mail;
pub mod mentions;
mod render;

pub use address::file_path;
pub(crate) use clean::without_scripts;
pub use import::{Imported, Report, Script, ZIP_MAX, file, import};
pub use inspect::{check, inspect, suggested};
pub use render::{Attached, Needs, needs, needs_of_email, render, render_email, without_refresh};
pub(crate) use render::{into_folder, is_script, not_too_long, unreadable};

/// Pages in a scenario.
pub const STAGES_MAX: usize = 20;
/// HTML of a page, in bytes.
pub const HTML_MAX: usize = MB;
/// One file of a page, in bytes.
pub const FILE_MAX: usize = 2 * MB;
/// Files of a page.
pub const FILES_MAX: usize = 200;
/// All files of a page together, in bytes.
pub const FILES_SIZE_MAX: usize = 10 * MB;
/// All files of an email together, in bytes. Mail servers often refuse emails over 10 MB.
pub const EMAIL_FILES_SIZE_MAX: usize = 5 * MB;
/// A whole email as mail servers get it, in bytes.
pub const EMAIL_MAX: usize = 10 * MB;
/// A page with everything in it, in bytes.
pub const FINISHED_MAX: usize = 10 * MB;
/// Fields and rules of a page.
pub const FIELDS_MAX: usize = 100;
pub const RULES_MAX: usize = 20;
/// Attributes of one element. Each is looked for among all the others.
const ATTRIBUTES_MAX: usize = 200;

const MB: usize = 1024 * 1024;

/// A size as people read it, such as `1.5 MB`.
pub fn megabytes(bytes: usize) -> String {
    let text = format!("{:.1}", bytes as f64 / MB as f64);
    format!("{} MB", text.strip_suffix(".0").unwrap_or(&text))
}

/// What somebody writes. Emails are pages with rules of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Email,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Email => "email",
        }
    }

    /// One file with this path, in bytes. Those that somebody made for an attachment are larger
    /// than pictures.
    pub fn file_max(self, path: &str) -> usize {
        match self {
            Self::Email if attachments::is_own(path) => EMAIL_FILES_SIZE_MAX,
            _ => FILE_MAX,
        }
    }

    /// All files together, in bytes.
    pub fn files_size_max(self) -> usize {
        match self {
            Self::Page => FILES_SIZE_MAX,
            Self::Email => EMAIL_FILES_SIZE_MAX,
        }
    }
}

/// Things in the order in which they came, each only once.
#[derive(Clone, Debug, Default)]
pub struct Once {
    seen: HashSet<String>,
    list: Vec<String>,
}

impl Once {
    fn push(&mut self, value: String) {
        if !self.seen.contains(&value) {
            self.seen.insert(value.clone());
            self.list.push(value);
        }
    }
}

/// What happens with the answers to one question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageField {
    /// As in the form.
    pub name: String,
    /// For people.
    pub label: String,
    pub handling: Handling,
}

/// A page that leaves one password out leaves all of them out, so that none is forgotten.
pub(crate) fn all_or_none(fields: &mut [StageField]) {
    if fields
        .iter()
        .any(|f| f.handling == Handling::MaskedPassword)
    {
        for field in fields.iter_mut().filter(|f| f.handling.is_password()) {
            field.handling = Handling::MaskedPassword;
        }
    }
}

/// Something that people can fill in. There is one for each name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Input {
    pub name: String,
    pub kind: String,
    pub label: String,
    /// A suggestion.
    pub handling: Handling,
    pub line: u32,
    /// What can be chosen, when people cannot write something themselves.
    #[serde(skip)]
    pub options: Vec<Choice>,
}

/// One of the answers that a page offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// What a browser sends.
    pub value: String,
    /// What people see.
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// 0 when it is about the whole page.
    pub line: u32,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Inspection {
    pub inputs: Vec<Input>,
    /// Nobody can save a page with one of these. Of very many only the first.
    pub problems: Vec<Problem>,
    pub has_form: bool,
    /// What browsers would load from other servers.
    pub elsewhere: Vec<String>,
    /// The files that the page needs, as paths from the page.
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The files of a page by their path from it, such as `img/logo.png`.
pub type Files = BTreeMap<String, File>;

/// The company as its pages show it.
#[derive(Clone, Debug)]
pub struct Brand {
    pub name: String,
    pub support_address: String,
    pub colour: String,
    pub logo: Option<File>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// As people open it.
    Page,
    /// With a place for the message of a rule that asks again.
    Again,
    /// An email as people get it: nothing in it comes from another server.
    Email,
    /// For the editor: every element knows its place in the text, and nothing runs.
    Design,
}
