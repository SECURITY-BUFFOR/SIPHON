//! Pages from a file: an HTML file, a page that a browser saved in one file, or a ZIP with a page
//! and what belongs to it.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::LazyLock;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1250};
use regex::bytes::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use unicode_normalization::UnicodeNormalization;
use zip::ZipArchive;

use super::address::{self, Address};
use super::clean::clean;
use super::hidden::hides_itself;
use super::inspect::{read, suggested, tidy};
use super::render::not_too_long;
use super::{FILES_MAX, File, Files, HTML_MAX, Kind, StageField, mail, megabytes, needs};
use crate::ApiError;

/// A ZIP, in bytes.
pub const ZIP_MAX: usize = 20 * 1024 * 1024;

/// What a ZIP may bring.
pub struct Limits {
    /// The ZIP itself, in bytes.
    pub size: usize,
    /// Everything in it, in bytes.
    pub unpacked: usize,
    pub entries: usize,
    /// Keeps files that begin with a dot.
    pub hidden: bool,
}

const OF_PAGE: Limits = Limits {
    size: ZIP_MAX,
    unpacked: 2 * ZIP_MAX,
    // Pages saved by a browser bring many that are not needed.
    entries: 2000,
    hidden: false,
};

/// A page with its scripts, in bytes.
const WITH_SCRIPTS_MAX: usize = 4 * HTML_MAX;

/// How people get something that can be imported.
fn how_to_save(kind: Kind) -> &'static str {
    match kind {
        Kind::Page => {
            "In the browser, save the page as “Web page, complete”, put the file and its folder \
             into one ZIP, and upload that."
        }
        Kind::Email => {
            "In the mail program, save the email as a file that ends with .eml, and upload that. \
             An HTML file works, too, and a ZIP with one and its pictures."
        }
    }
}

#[derive(Clone, Debug)]
pub struct Imported {
    pub name: String,
    pub html: String,
    pub files: Files,
    /// Every input with a suggestion.
    pub fields: Vec<StageField>,
    pub report: Report,
}

/// What an operator should know after an import.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// One sentence for each change.
    pub changed: Vec<String>,
    /// Files that the page needs, and that were not there.
    pub missing: Vec<String>,
    /// What browsers would load from other servers.
    pub elsewhere: Vec<String>,
    /// What was taken out, so that somebody can put it back.
    pub scripts: Vec<Script>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Script {
    Code(String),
    Address(String),
}

/// Makes a page of a file that somebody uploads. `page` chooses one of several in a ZIP.
pub fn import(file_name: &str, data: &[u8], page: Option<&str>) -> Result<Imported, ApiError> {
    if data.iter().all(u8::is_ascii_whitespace) {
        return Err(ApiError::bad_request("This file is empty."));
    }
    let (path, html, files) = if mail::is_mail(data) {
        let saved = mail::read(data)?;
        let html = saved.and_then(|mail| Some((mail.html?, mail.files)));
        let (html, files) = html.ok_or_else(|| {
            ApiError::bad_request(format!(
                "There is no page in this file. Perhaps it was not saved to the end. {}",
                how_to_save(Kind::Page)
            ))
        })?;
        (file_name.to_string(), html, files)
    } else {
        from_files(file_name, data, page, Kind::Page)?
    };
    let title = read(&html).title.map(|title| tidy(&title));
    let name = title.filter(|title| !title.is_empty());
    let name = name.unwrap_or_else(|| {
        let name = path.rsplit('/').next().unwrap_or(&path);
        tidy(name.rsplit_once('.').map_or(name, |(name, _)| name))
    });

    page_of(name, &html, files, false)
}

/// Makes a page of HTML from anybody. Files that it does not need are left out, or kept with
/// `all`.
pub fn page_of(name: String, html: &str, files: Files, all: bool) -> Result<Imported, ApiError> {
    let cleaned = clean(html)?;
    let (html, mut changed) = (cleaned.html, cleaned.changed);
    not_too_long(&html, Kind::Page)?;
    let needs = needs(&html, &files);
    let scripts = cleaned.scripts.iter().filter_map(|script| match script {
        Script::Address(address) => match address::read(address, "") {
            Address::File(path) => Some(path),
            _ => None,
        },
        Script::Code(_) => None,
    });
    let scripts: Vec<String> = scripts.collect();
    let files = files.into_iter();
    let files: Files = files
        .filter(|(path, _)| all || needs.used.contains(path) || scripts.contains(path))
        .collect();
    fit(sizes(&files), Kind::Page)?;
    changed.extend(hides_itself(&html, &files));
    Ok(Imported {
        fields: suggested(&html),
        name,
        html,
        files,
        report: Report {
            changed,
            missing: needs.missing,
            elsewhere: needs.elsewhere,
            scripts: cleaned.scripts,
        },
    })
}

/// The name of an HTML file or of one in a ZIP, its text, and the files beside it.
pub fn from_files(
    file_name: &str,
    data: &[u8],
    page: Option<&str>,
    kind: Kind,
) -> Result<(String, String, Files), ApiError> {
    let (path, page, files) = if data.starts_with(b"PK") {
        from_zip(data, page, kind)?
    } else {
        (file_name.to_string(), data.to_vec(), Files::new())
    };
    let html = page_text(&page, kind)?;
    Ok((path, html, files))
}

pub fn sizes(files: &Files) -> impl Iterator<Item = (String, usize)> {
    files.iter().map(|(path, f)| (path.clone(), f.data.len()))
}

/// Refuses more files than a page or an email can have.
pub fn fit(files: impl Iterator<Item = (String, usize)>, kind: Kind) -> Result<(), ApiError> {
    let (mut count, mut all) = (0, 0);
    for (path, size) in files {
        let max = kind.file_max(&path);
        if size > max {
            return Err(ApiError::bad_request(format!(
                "{path} has {}. A file can have up to {}: make it smaller.",
                megabytes(size),
                megabytes(max)
            )));
        }
        count += 1;
        all += size;
    }
    if count > FILES_MAX {
        return Err(ApiError::bad_request(format!(
            "This {} needs {count} files. It can have up to {FILES_MAX}.",
            kind.name(),
        )));
    }
    if all > kind.files_size_max() {
        return Err(ApiError::bad_request(format!(
            "The files of this {} have {} together. They can have up to {}: make them smaller.",
            kind.name(),
            megabytes(all),
            megabytes(kind.files_size_max())
        )));
    }
    Ok(())
}

/// The text of an HTML file, or advice when it is something else.
fn page_text(data: &[u8], kind: Kind) -> Result<String, ApiError> {
    if data.len() > WITH_SCRIPTS_MAX {
        return Err(ApiError::bad_request(format!(
            "This {} has {}. It can have up to {}, or {} with its scripts.",
            kind.name(),
            megabytes(data.len()),
            megabytes(HTML_MAX),
            megabytes(WITH_SCRIPTS_MAX)
        )));
    }
    let text = decode(data);
    let mut tags = text.split('<').skip(1);
    let has_tags = tags.any(|t| t.starts_with(|c: char| c.is_ascii_alphabetic()));
    if !has_tags || text.contains('\0') || data.starts_with(b"%PDF") {
        let what = match kind {
            Kind::Page => "an HTML page",
            Kind::Email => "an email",
        };
        let how = how_to_save(kind);
        return Err(ApiError::bad_request(format!("This is not {what}. {how}")));
    }
    Ok(text)
}

/// Where a page or a style names its encoding.
static CHARSET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i-u)(?:charset|^\s*<\?xml[^>]*\sencoding)[\s=]*["']?\s*([a-z0-9_:-]+)"#)
        .expect("the pattern is right")
});

/// Text of a page or a style. Many old pages do not say how they are written, or say it wrongly.
pub fn decode(data: &[u8]) -> String {
    if let Some((encoding, _)) = Encoding::for_bom(data) {
        return encoding.decode(data).0.into_owned();
    }
    if let Ok(text) = std::str::from_utf8(data) {
        return text.into();
    }
    let start = &data[..data.len().min(4096)];
    let named = CHARSET.captures(start).and_then(|found| {
        let name = found.get(1)?.as_bytes();
        Encoding::for_label_no_replacement(name)
    });
    let named = named.filter(|e| *e != UTF_8);
    if named.is_none() {
        let text = String::from_utf8_lossy(data);
        let broken = text.matches(char::REPLACEMENT_CHARACTER).count();
        // A few broken letters in UTF-8. In any other encoding hardly one would be right.
        if text.chars().filter(|c| !c.is_ascii()).count() > 2 * broken {
            return text.into_owned();
        }
    }
    // It is not UTF-8, whatever it says. Most such pages here are from a Polish Windows.
    let encoding = named.unwrap_or(WINDOWS_1250);
    encoding.decode_without_bom_handling(data).0.into_owned()
}

/// What a file is, by its name and else by its first bytes.
pub fn content_type(path: &str, data: &[u8]) -> &'static str {
    let path = path.to_lowercase();
    // Browsers save "app.js" as "app.js.download".
    let path = path.strip_suffix(".download").unwrap_or(&path);
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rsplit_once('.').map_or("", |(_, end)| end) {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "ico" | "cur" => "image/x-icon",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "json" | "webmanifest" => "application/json",
        _ => match data {
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [0xff, 0xd8, 0xff, ..] => "image/jpeg",
            [b'G', b'I', b'F', b'8', ..] => "image/gif",
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => "image/webp",
            [0, 0, 1, 0, ..] => "image/x-icon",
            [b'w', b'O', b'F', b'F', ..] => "font/woff",
            [b'w', b'O', b'F', b'2', ..] => "font/woff2",
            _ if data[..data.len().min(500)].windows(4).any(|w| w == b"<svg") => "image/svg+xml",
            _ => "application/octet-stream",
        },
    }
}

/// A file as a page keeps it: styles in UTF-8, everything else as it is.
pub fn file(path: &str, data: Vec<u8>) -> File {
    let content_type = content_type(path, &data);
    let data = if content_type == "text/css" {
        decode(&data).into_bytes()
    } else {
        data
    };
    File {
        content_type: content_type.into(),
        data,
    }
}

fn damaged(_: impl std::fmt::Display) -> ApiError {
    ApiError::bad_request(
        "This ZIP is damaged or of an unusual kind. Pack the files again, and upload that.",
    )
}

/// The name of a file as its ZIP has it.
pub(crate) fn name_in_zip(raw: &[u8]) -> String {
    if let Ok(name) = std::str::from_utf8(raw) {
        // A Mac writes "ż" as a "z" and a dot. The page does not.
        return name.nfc().collect();
    }
    // Windows packs names in the code page of its command line, here 852.
    let letters = raw.iter().map(|byte| match byte {
        0x00..=0x7f => char::from(*byte),
        0xa5 => 'ą',
        0x86 => 'ć',
        0xa9 => 'ę',
        0x88 => 'ł',
        0xe4 => 'ń',
        0xa2 => 'ó',
        0x98 => 'ś',
        0xab => 'ź',
        0xbe => 'ż',
        0xa4 => 'Ą',
        0x8f => 'Ć',
        0xa8 => 'Ę',
        0x9d => 'Ł',
        0xe3 => 'Ń',
        0xe0 => 'Ó',
        0x97 => 'Ś',
        0x8d => 'Ź',
        0xbd => 'Ż',
        0x84 => 'ä',
        0x94 => 'ö',
        0x81 => 'ü',
        0x8e => 'Ä',
        0x99 => 'Ö',
        0x9a => 'Ü',
        0xe1 => 'ß',
        0x82 => 'é',
        _ => '_',
    });
    letters.collect()
}

/// A path without detours, or `None` if it leads out of the ZIP.
fn safe_path(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let drive = name.as_bytes().get(1) == Some(&b':');
    if name.starts_with('/') || drive || name.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !["", "."].contains(p)).collect();
    (!parts.contains(&"..")).then(|| parts.join("/"))
}

/// How many files the end of a ZIP announces. Its reader shows only one of two with one name.
pub(crate) fn announced(data: &[u8]) -> Option<usize> {
    let end = data.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let count = data.get(end + 10..end + 12)?;
    Some(u16::from_le_bytes([count[0], count[1]]).into())
}

pub fn unpack(data: &[u8], limits: &Limits) -> Result<BTreeMap<String, Vec<u8>>, ApiError> {
    if data.len() > limits.size {
        return Err(ApiError::bad_request(format!(
            "This ZIP is too large. It can have up to {}.",
            megabytes(limits.size)
        )));
    }
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(damaged)?;
    let count = announced(data).unwrap_or(zip.len()).max(zip.len());
    if count > limits.entries {
        return Err(ApiError::bad_request(format!(
            "This ZIP has {count} files. It can have up to {}.",
            limits.entries
        )));
    }
    if count > zip.len() {
        return Err(ApiError::bad_request(
            "This ZIP has two files with one name twice. Pack the files again, and upload that.",
        ));
    }
    let mut files = BTreeMap::new();
    let mut room = limits.unpacked;
    for number in 0..zip.len() {
        let file = zip.by_index_raw(number).map_err(damaged)?;
        let (locked, folder) = (file.encrypted(), file.is_dir());
        let name = name_in_zip(file.name_raw());
        drop(file);
        if locked {
            return Err(ApiError::bad_request(
                "This ZIP is protected with a password. Pack the files again without one.",
            ));
        }
        let path = safe_path(&name).ok_or_else(|| {
            ApiError::bad_request(format!(
                "This ZIP has a file that belongs somewhere else: {name}. Nothing was imported."
            ))
        })?;
        let mut parts = path.split('/');
        let hidden = parts.any(|p| {
            // What a Mac adds is no part of anything.
            ["__MACOSX", ".DS_Store"].contains(&p) || p.starts_with('.') && !limits.hidden
        });
        if folder || hidden || path.is_empty() {
            continue;
        }
        let file = zip.by_index(number).map_err(damaged)?;
        let mut content = Vec::new();
        let limit = u64::try_from(room + 1).unwrap_or(u64::MAX);
        file.take(limit)
            .read_to_end(&mut content)
            .map_err(damaged)?;
        room = room.checked_sub(content.len()).ok_or_else(|| {
            ApiError::bad_request(format!(
                "The files in this ZIP have more than {} together.",
                megabytes(limits.unpacked)
            ))
        })?;
        if files.insert(path, content).is_some() {
            return Err(ApiError::bad_request(format!(
                "This ZIP has the file {name} twice. Pack the files again, and upload that."
            )));
        }
    }
    Ok(files)
}

/// The path of a page in a ZIP, its content, and all other files by their path from it.
fn from_zip(
    data: &[u8],
    wanted: Option<&str>,
    kind: Kind,
) -> Result<(String, Vec<u8>, Files), ApiError> {
    let mut unpacked = unpack(data, &OF_PAGE)?;
    let is_page = |path: &&String| {
        let end = path.rsplit_once('.').map(|(_, end)| end.to_lowercase());
        end.is_some_and(|end| ["html", "htm", "xhtml"].contains(&end.as_str()))
    };
    let all: Vec<&String> = unpacked.keys().filter(is_page).collect();
    // "Sign in_files/ad.html" belongs to "Sign in.html".
    let belongs = |path: &String| {
        all.iter().any(|page| {
            let stem = page
                .rsplit_once('.')
                .map_or(page.as_str(), |(stem, _)| stem);
            let rest = path.strip_prefix(stem);
            rest.is_some_and(|rest| rest.starts_with('_') && rest.contains('/'))
        })
    };
    let pages: Vec<&String> = all.iter().filter(|p| !belongs(p)).copied().collect();
    let path = match (pages.as_slice(), wanted) {
        (_, Some(wanted)) => {
            let found = all.iter().find(|path| path.as_str() == wanted);
            found.ok_or_else(|| {
                ApiError::bad_request(format!("There is no page {wanted} in this ZIP."))
            })?
        }
        ([], None) => {
            return Err(ApiError::bad_request(format!(
                "There is no page in this ZIP. {}",
                how_to_save(kind)
            )));
        }
        ([page], None) => page,
        (pages, None) => {
            let body = json!({
                "detail": "This ZIP has several pages. Choose one of them.",
                "code": "choose_page",
                "pages": pages,
            });
            return Err(ApiError::with_body(400, body));
        }
    };
    let path = path.to_string();
    let page = unpacked.remove(&path).unwrap_or_default();
    let folder: Vec<&str> = address::folder(&path)
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    let mut files: Vec<(usize, String, Vec<u8>)> = Vec::new();
    for (path, content) in unpacked {
        // As "../img/a.png" from the page: addresses cannot leave the top, so the dots do not count.
        let parts: Vec<&str> = path.split('/').collect();
        let same = parts
            .iter()
            .zip(&folder)
            .take_while(|(a, b)| a == b)
            .count();
        files.push((same, parts[same..].join("/"), content));
    }
    // Those that are nearer to the page come last, and win.
    files.sort_by_key(|(same, ..)| *same);
    let files = files.into_iter().map(|(_, path, content)| {
        let content = file(&path, content);
        (path, content)
    });
    let files = files.collect();
    Ok((path, page, files))
}
