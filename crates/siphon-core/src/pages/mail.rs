//! Emails and pages in one file, as mail programs (`.eml`) and browsers (`.mhtml`) save them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use encoding_rs::{Encoding, UTF_8};
use mail_parser::decoders::base64::base64_decode;
use mail_parser::decoders::quoted_printable::quoted_printable_decode;
use mail_parser::{
    Encoding as Transfer, Message, MessageParser, MessagePart, MimeHeaders, PartType,
};
use regex::bytes::Regex;
use reqwest::Url;
use unicode_normalization::UnicodeNormalization;

use super::import::{content_type, decode, file};
use super::render::change_all_loads;
use super::{File, Files, address};
use crate::ApiError;

/// Longest name of a file, in characters.
const NAME_MAX: usize = 60;

#[derive(Default)]
pub struct Mail {
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
    /// What belongs to the HTML, which already refers to it by these paths.
    pub files: Files,
    /// The names of all other files in it.
    pub attached: Vec<String>,
}

/// Lines with a name in front, as every email begins, one of them well known.
static HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i-u)\A(?:From .*\n)?(?:[!-9;-~]+:.*\n(?:[ \t].*\n)*){0,200}?(?:subject|from|mime-version|content-type|received|message-id):",
    )
    .expect("the pattern is right")
});

pub fn is_mail(data: &[u8]) -> bool {
    HEAD.is_match(&data[..data.len().min(64 * 1024)])
}

/// Something else in the same file as the HTML.
struct Part {
    path: String,
    file: File,
    /// Its address, for the addresses in it.
    base: Option<Url>,
}

/// An email that may hold others, which may hold others. Letting go of them one in the other
/// would need more and more room on the stack, until the program ends.
pub(crate) struct Parsed<'a>(pub Message<'a>);

impl Drop for Parsed<'_> {
    fn drop(&mut self) {
        let mut parts = std::mem::take(&mut self.0.parts);
        while let Some(part) = parts.pop() {
            if let PartType::Message(mut inner) = part.body {
                parts.append(&mut inner.parts);
            }
        }
    }
}

pub(crate) fn parse(data: &[u8]) -> Option<Parsed<'_>> {
    // Some programs put a line in front that belongs to a mailbox and not to the email.
    let data = match data.iter().position(|b| *b == b'\n') {
        Some(end) if data.starts_with(b"From ") => &data[end + 1..],
        _ => data,
    };
    MessageParser::default().parse(data).map(Parsed)
}

/// `None` when nothing in it can be read.
pub fn read(data: &[u8]) -> Result<Option<Mail>, ApiError> {
    let Some(parsed) = parse(data) else {
        return Ok(None);
    };
    let mail = &parsed.0;
    let chosen = |ids: &[u32], wanted: fn(&PartType<'_>) -> bool| {
        let mut ids = ids.iter().copied();
        ids.find(|id| mail.part(*id).is_some_and(|p| wanted(&p.body)))
    };
    let html_id = chosen(&mail.html_body, |p| matches!(p, PartType::Html(_)));
    let text_id = chosen(&mail.text_body, |p| matches!(p, PartType::Text(_)));
    let mut found = Mail {
        subject: mail.subject().unwrap_or_default().into(),
        text: text_id
            .and_then(|id| mail.part(id))
            .map(|p| text_of(mail, p).replace("\r\n", "\n"))
            .filter(|text| !text.trim().is_empty()),
        ..Mail::default()
    };
    let rest = (0u32..).zip(&mail.parts).filter(|(id, part)| {
        let holds = matches!(part.body, PartType::Multipart(_));
        !holds && ![html_id, text_id].contains(&Some(*id))
    });
    let Some(html) = html_id.and_then(|id| mail.part(id)) else {
        found.attached = rest.filter_map(|(_, p)| given_name(p)).collect();
        return Ok(found.text.is_some().then_some(found));
    };

    let base = html.content_location().and_then(|l| Url::parse(l).ok());
    let mut by_address: HashMap<String, usize> = HashMap::new();
    let mut parts: Vec<Part> = Vec::new();
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    let mut given = Vec::new();
    for (_, part) in rest {
        let number = parts.len();
        if let Some(id) = part.content_id() {
            by_address.entry(format!("cid:{id}")).or_insert(number);
        }
        let location = part.content_location();
        let full = location.and_then(|l| resolve(base.as_ref(), l));
        for address in location.map(String::from).into_iter().chain(full.clone()) {
            by_address.entry(address).or_insert(number);
        }
        let data = match &part.body {
            PartType::Text(_) | PartType::Html(_) => text_of(mail, part).into_bytes(),
            _ => part.contents().to_vec(),
        };
        let path = free_name(&mut names, plain_name(part, &data));
        let full = full.and_then(|l| Url::parse(&l).ok());
        parts.push(Part {
            file: file(&path, data),
            path,
            base: full.filter(|l| l.scheme() != "cid"),
        });
        given.push(given_name(part));
    }

    let mut used = vec![false; parts.len()];
    let mut find = |address: &str, base: Option<&Url>| {
        let (address, place) = match address.split_once('#') {
            Some((address, place)) => (address, Some(place)),
            None => (address, None),
        };
        let number = by_address.get(&resolve(base, address)?)?;
        used[*number] = true;
        let path = &parts[*number].path;
        Some(place.map_or(path.clone(), |place| format!("{path}#{place}")))
    };
    let text = text_of(mail, html);
    let text = change_all_loads(&text, |address, _| find(address, base.as_ref()))?;
    let mut styles = HashMap::new();
    for (number, part) in parts.iter().enumerate() {
        if part.file.content_type != "text/css" {
            continue;
        }
        let style = String::from_utf8_lossy(&part.file.data);
        let base = part.base.as_ref().or(base.as_ref());
        if let Some(new) = address::in_style(&style, |address| find(address, base)) {
            styles.insert(number, new.into_bytes());
        }
    }
    found.html = Some(text);
    for (number, mut part) in parts.into_iter().enumerate() {
        if let Some(style) = styles.remove(&number) {
            part.file.data = style;
        }
        if used[number] {
            found.files.insert(part.path, part.file);
        } else {
            found.attached.extend(given[number].take());
        }
    }
    Ok(Some(found))
}

/// The address of a part as the others name it.
fn resolve(base: Option<&Url>, address: &str) -> Option<String> {
    let address = address.trim();
    if address
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("cid:"))
    {
        let id = urlencoding::decode(&address[4..]);
        let id = id.map_or_else(|_| address[4..].into(), Cow::into_owned);
        return Some(format!("cid:{id}"));
    }
    if address.is_empty() {
        return None;
    }
    let full = match base {
        Some(base) => base.join(address),
        None => Url::parse(address),
    };
    Some(full.map_or_else(|_| address.into(), String::from))
}

/// The text of a part. Many programs do not say how it is written, or say it wrongly.
fn text_of(mail: &Message<'_>, part: &MessagePart<'_>) -> String {
    let place = part.offset_body as usize..part.offset_end as usize;
    let raw = mail.raw_message.get(place).unwrap_or_default();
    let data = match part.encoding {
        Transfer::None => Some(raw.to_vec()),
        Transfer::QuotedPrintable => quoted_printable_decode(raw),
        Transfer::Base64 => base64_decode(raw),
    };
    let data = data.unwrap_or_else(|| part.contents().to_vec());
    let named = part.content_type().and_then(|t| t.attribute("charset"));
    let named = named.and_then(|name| Encoding::for_label_no_replacement(name.trim().as_bytes()));
    let text = match named.filter(|e| *e != UTF_8) {
        Some(encoding) => encoding.decode(&data).0.into_owned(),
        None => decode(&data),
    };
    text.replace('\0', "")
}

/// As the email calls it.
fn given_name(part: &MessagePart<'_>) -> Option<String> {
    let name = part.attachment_name()?;
    let shown: String = name.chars().filter(|c| !c.is_control()).collect();
    (!shown.trim().is_empty()).then(|| shown.trim().chars().take(NAME_MAX).collect())
}

/// A name for a part that can stand in an address as it is.
fn plain_name(part: &MessagePart<'_>, data: &[u8]) -> String {
    let location = part.content_location().and_then(|l| {
        let url = Url::parse(l).ok().filter(|u| u.scheme() != "cid");
        let path = url.map_or_else(|| l.to_string(), |u| u.path().to_string());
        let path = (!l.starts_with("cid:")).then_some(path)?;
        let name = urlencoding::decode(&path).map_or(path.clone(), Cow::into_owned);
        Some(name)
    });
    let name = part.attachment_name().map(String::from).or(location);
    let name = name.unwrap_or_default();
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let plain = |c: char| c.is_alphanumeric() || "._-".contains(c);
    let name: String = name.nfc().map(|c| if plain(c) { c } else { '-' }).collect();
    let name: String = name
        .trim_matches(['.', '-'])
        .chars()
        .take(NAME_MAX)
        .collect();

    let kind = part.content_type();
    let kind = kind.map(|t| (t.ctype(), t.subtype().unwrap_or_default()));
    let (stem, end) = match kind {
        Some(("text", "css")) => ("style", "css"),
        Some(("image", "jpeg")) => ("image", "jpg"),
        Some(("image", "svg+xml")) => ("image", "svg"),
        Some(("image", end @ ("png" | "gif" | "webp" | "bmp"))) => ("image", end),
        _ => ("file", ""),
    };
    let stem = if name.is_empty() { stem } else { &name };
    if end.is_empty()
        || content_type(stem, data) != "application/octet-stream" && name.contains('.')
    {
        return stem.into();
    }
    format!("{stem}.{end}")
}

/// The name, or one with a number when it is taken.
fn free_name(taken: &mut BTreeMap<String, usize>, name: String) -> String {
    let count = taken.entry(name.to_lowercase()).or_default();
    *count += 1;
    if *count == 1 {
        return name;
    }
    let number = *count;
    let next = match name.rsplit_once('.') {
        Some((stem, end)) => format!("{stem}-{number}.{end}"),
        None => format!("{name}-{number}"),
    };
    free_name(taken, next)
}
