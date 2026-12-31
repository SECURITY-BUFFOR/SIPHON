//! Changes in XML that leave everything else as it is, letter by letter.

use std::borrow::Cow;
use std::ops::Range;

use html_escape::decode_html_entities;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use siphon_protocol::text::{escaped, placeholders};

use super::refused;
use crate::ApiError;

/// A name without what stands in front of it.
pub fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, name)| name)
}

/// A part of a document, with how many elements it stands in.
pub struct Found<'a, 'x> {
    pub event: &'a Event<'x>,
    pub place: Range<usize>,
    pub depth: usize,
}

fn broken() -> ApiError {
    refused("This file is damaged. Save it again, and upload that.")
}

/// Goes through a document.
pub fn walk(
    xml: &str,
    mut look: impl FnMut(Found<'_, '_>) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let mut reader = Reader::from_str(xml);
    let (mut from, mut depth) = (0, 0usize);
    loop {
        let event = reader.read_event().map_err(|_| broken())?;
        let to = usize::try_from(reader.buffer_position()).map_err(|_| broken())?;
        if matches!(event, Event::Eof) {
            return if depth == 0 { Ok(()) } else { Err(broken()) };
        }
        if matches!(event, Event::End(_)) {
            depth = depth.checked_sub(1).ok_or_else(broken)?;
        }
        let place = from..to;
        look(Found {
            event: &event,
            place,
            depth,
        })?;
        if matches!(event, Event::Start(_)) {
            depth += 1;
        }
        from = to;
    }
}

/// All attributes with their whole names.
pub fn attributes(e: &BytesStart<'_>) -> Vec<(String, String)> {
    let mut all = e.attributes();
    let all = all.with_checks(false).flatten();
    all.map(|a| {
        let value = decode_html_entities(&*a.value).into_owned();
        (a.key.as_ref().to_string(), value)
    })
    .collect()
}

/// The value of the attribute with this name. With a prefix it is another one.
pub fn attribute(e: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut all = attributes(e).into_iter();
    all.find(|(key, _)| key == name).map(|(_, value)| value)
}

/// The values of all attributes with this name, whatever stands in front of it.
pub fn prefixed(e: &BytesStart<'_>, name: &str) -> Vec<String> {
    let all = attributes(e).into_iter();
    all.filter(|(key, _)| local(key) == name)
        .map(|(_, value)| value)
        .collect()
}

/// Shows every element that begins, also in a document whose elements do not all end. Office writes
/// such ones for the drawings of its old versions.
pub fn elements(
    xml: &str,
    mut look: impl FnMut(&BytesStart<'_>) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let mut reader = Reader::from_str(xml);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    loop {
        let event = reader.read_event();
        let event = event.map_err(|_| broken())?;
        if matches!(event, Event::Eof) {
            return Ok(());
        }
        begins(&event).map_or(Ok(()), &mut look)?;
    }
}

/// What an event adds to the text of its element. Letters can also stand in it as `&#80;` or in
/// `<![CDATA[…]]>`, and every program that reads the file sees the same.
pub fn text_of<'a>(event: &'a Event<'_>) -> Option<Cow<'a, str>> {
    match event {
        Event::Text(text) => Some(decode_html_entities(&**text)),
        Event::CData(text) => Some(Cow::Borrowed(text)),
        Event::GeneralRef(name) => {
            let whole = format!("&{};", &**name);
            Some(Cow::Owned(decode_html_entities(&whole).into_owned()))
        }
        _ => None,
    }
}

/// An element that begins, whether or not something stands in it.
pub fn begins<'a, 'x>(event: &'a Event<'x>) -> Option<&'a BytesStart<'x>> {
    match event {
        Event::Start(e) | Event::Empty(e) => Some(e),
        _ => None,
    }
}

/// Changes at places that come one after the other.
#[derive(Default)]
pub struct Changes {
    list: Vec<(Range<usize>, String)>,
}

impl Changes {
    pub fn add(&mut self, place: Range<usize>, new: String) {
        self.list.push((place, new));
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn into(mut self, xml: &str) -> String {
        self.list.sort_by_key(|(place, _)| (place.start, place.end));
        let mut done = String::with_capacity(xml.len());
        let mut from = 0;
        for (place, new) in self.list {
            done.push_str(&xml[from..place.start]);
            done.push_str(&new);
            from = place.end;
        }
        done.push_str(&xml[from..]);
        done
    }
}

/// Puts something at the end of the whole document.
pub fn at_the_end(xml: &str, new: &str) -> Result<String, ApiError> {
    let mut changes = Changes::default();
    walk(xml, |found| {
        if found.depth > 0 {
            return Ok(());
        }
        match found.event {
            Event::End(_) => {
                let at = found.place.start;
                changes.add(at..at, new.into());
            }
            Event::Empty(e) => {
                let name = e.name();
                let start = xml[found.place.clone()].trim_end_matches("/>");
                let whole = format!("{start}>{new}</{}>", name.as_ref());
                changes.add(found.place, whole);
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(changes.into(xml))
}

/// Office programs cut a text into pieces wherever somebody stopped typing. This puts every
/// placeholder into one of them, as `{{ name }}`, and gives each to `look`.
pub fn gather(
    xml: &str,
    mut look: impl FnMut(&str) -> Result<(), ApiError>,
) -> Result<String, ApiError> {
    let mut paragraphs: Vec<Vec<Piece>> = Vec::new();
    let mut tag = None;
    let mut changes = Changes::default();
    walk(xml, |found| {
        match found.event {
            Event::Start(e) => match local(e.name().as_ref()) {
                "p" | "si" | "is" => paragraphs.push(Vec::new()),
                "t" => tag = Some(found.place),
                _ => {}
            },
            Event::End(e) => match local(e.name().as_ref()) {
                "p" | "si" | "is" => {
                    let pieces = paragraphs.pop().unwrap_or_default();
                    join(xml, &pieces, &mut changes, &mut look)?;
                }
                "t" => {
                    if let (Some(tag), Some(last)) = (tag.take(), paragraphs.last_mut()) {
                        let place = tag.end..found.place.start;
                        let text = decode_html_entities(&xml[place.clone()]).into_owned();
                        last.push(Piece { tag, place, text });
                    }
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    })?;
    if changes.is_empty() {
        return Ok(xml.into());
    }
    Ok(changes.into(xml))
}

/// A piece of a paragraph.
struct Piece {
    /// Where it begins.
    tag: Range<usize>,
    place: Range<usize>,
    text: String,
}

/// The beginning of a text whose blanks at the edges shall stay, if it does not say so yet.
/// Only PowerPoint always keeps them.
pub fn keeping(tag: &str) -> Option<String> {
    let says = tag.contains("xml:space") || tag.starts_with("<a:");
    let tag = tag.strip_suffix('>').filter(|_| !says)?;
    Some(format!("{tag} xml:space=\"preserve\">"))
}

/// Finds the placeholders in the pieces of a paragraph.
fn join(
    xml: &str,
    pieces: &[Piece],
    changes: &mut Changes,
    look: &mut impl FnMut(&str) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let whole: String = pieces.iter().map(|p| p.text.as_str()).collect();
    let names = placeholders(&whole);
    if names.is_empty() {
        return Ok(());
    }
    for (_, name) in &names {
        look(name)?;
    }
    let mut start = 0;
    for piece in pieces {
        let end = start + piece.text.len();
        let mut new = String::new();
        let mut from = start;
        let mut is_new = false;
        for (at, name) in &names {
            if at.end <= start || at.start >= end {
                continue;
            }
            is_new = true;
            if at.start >= start {
                // It begins here, so all of it goes here.
                new.push_str(&escaped(&whole[from..at.start]));
                new.push_str(&format!("{{{{ {name} }}}}"));
            }
            from = at.end.min(end);
        }
        if is_new {
            new.push_str(&escaped(&whole[from..end]));
            let has_edge = new.starts_with(' ') || new.ends_with(' ');
            let tag = has_edge.then(|| keeping(&xml[piece.tag.clone()]));
            if let Some(tag) = tag.flatten() {
                changes.add(piece.tag.clone(), tag);
            }
            changes.add(piece.place.clone(), new);
        }
        start = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gathered(xml: &str) -> (String, Vec<String>) {
        let mut names = Vec::new();
        let done = gather(xml, |name| {
            names.push(name.into());
            Ok(())
        });
        (done.unwrap(), names)
    }

    #[test]
    fn a_placeholder_can_stand_in_many_pieces() {
        for (xml, expected) in [
            (
                "<p><t>a{{x</t><u/><t>}}b{{ y}}{{</t><t>z</t><t> }}c&lt;</t></p>",
                "<p><t>a{{ x }}</t><u/><t>b{{ y }}{{ z }}</t><t></t><t>c&lt;</t></p>",
            ),
            // Word drops blanks at the edges of a text that does not ask to keep them.
            (
                "<w:p><w:t>{{ a</w:t><w:t>}} b</w:t></w:p>",
                "<w:p><w:t>{{ a }}</w:t><w:t xml:space=\"preserve\"> b</w:t></w:p>",
            ),
            (
                "<a:p><a:t>{{ a</a:t><a:t>}} b</a:t></a:p>",
                "<a:p><a:t>{{ a }}</a:t><a:t> b</a:t></a:p>",
            ),
            // One text in another one, as in a text box.
            (
                "<w:p><w:t>{{ a</w:t><w:p><w:t>{{ b }}</w:t></w:p><w:t> }}</w:t></w:p>",
                "<w:p><w:t>{{ a }}</w:t><w:p><w:t>{{ b }}</w:t></w:p><w:t></w:t></w:p>",
            ),
            (
                "<p><t>a { b } }}</t><t/></p>",
                "<p><t>a { b } }}</t><t/></p>",
            ),
            (
                "<p><t>{{</t></p><p><t>x }}</t></p>",
                "<p><t>{{</t></p><p><t>x }}</t></p>",
            ),
        ] {
            assert_eq!(gathered(xml).0, expected);
        }
        let (_, names) = gathered("<si><t>{{ a }}{{</t><t>b}}</t></si>");
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn something_comes_to_the_end() {
        let end = |xml: &str| at_the_end(xml, "<n/>").unwrap();
        assert_eq!(end("<?xml?><a><b/></a>\n"), "<?xml?><a><b/><n/></a>\n");
        assert_eq!(end("<x:a b=\"1\"/>"), "<x:a b=\"1\"><n/></x:a>");
        assert!(at_the_end("<a><b></a>", "").is_err());
        assert!(at_the_end("<a>", "").is_err());
    }
}
