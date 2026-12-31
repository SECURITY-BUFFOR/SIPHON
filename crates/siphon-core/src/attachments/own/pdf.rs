//! PDF files that somebody made. Their links lead to the pages when their address says so.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::super::pdf::save;
use super::{check_link, leads_to_pages, refused};
use crate::ApiError;

/// Actions that do more than open a web page or turn to another one.
const ACTIONS: [&[u8]; 9] = [
    b"JavaScript",
    b"Launch",
    b"SubmitForm",
    b"ImportData",
    b"GoToR",
    b"GoToE",
    b"Rendition",
    b"RichMediaExecute",
    b"Movie",
];

pub struct Template {
    pdf: Document,
}

/// Shows every dictionary in a part of a PDF.
fn look(
    object: &mut Object,
    seen: &mut impl FnMut(&mut Dictionary) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    match object {
        Object::Array(all) => {
            for object in all {
                look(object, seen)?;
            }
        }
        Object::Dictionary(dict) => of_dictionary(dict, seen)?,
        Object::Stream(stream) => of_dictionary(&mut stream.dict, seen)?,
        _ => {}
    }
    Ok(())
}

fn of_dictionary(
    dict: &mut Dictionary,
    seen: &mut impl FnMut(&mut Dictionary) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    seen(dict)?;
    for (_, value) in dict.iter_mut() {
        look(value, seen)?;
    }
    Ok(())
}

/// The address to which an action leads.
fn address(dict: &Dictionary) -> Option<String> {
    let address = dict.get(b"URI").and_then(Object::as_str).ok()?;
    Some(String::from_utf8_lossy(address).into_owned())
}

/// Whether an action leads to the pages.
fn is_ours(dict: &Dictionary) -> bool {
    address(dict).is_some_and(|address| leads_to_pages(&address))
}

/// What says what an action does.
const SAYS: [&[u8]; 3] = [b"S", b"URI", b"FS"];

/// The kind of an action and its address can be objects of their own. This writes them where
/// they are used, so that nothing hides behind them.
fn write_out(pdf: &mut Document) -> Result<(), ApiError> {
    let plain = |object: &Object| {
        matches!(
            object,
            Object::Name(_) | Object::String(..) | Object::Reference(_)
        )
    };
    let known: BTreeMap<ObjectId, Object> = pdf
        .objects
        .iter()
        .filter(|(_, object)| plain(object))
        .map(|(id, object)| (*id, object.clone()))
        .collect();
    let mut change = |dict: &mut Dictionary| {
        for key in SAYS {
            let Ok(mut id) = dict.get(key).and_then(Object::as_reference) else {
                continue;
            };
            // One can lead to the next one, and so on, but not in a circle.
            for _ in 0..=known.len() {
                match known.get(&id) {
                    Some(Object::Reference(next)) => id = *next,
                    Some(object) => {
                        dict.set(key, object.clone());
                        break;
                    }
                    None => break,
                }
            }
        }
        Ok(())
    };
    for object in pdf.objects.values_mut() {
        look(object, &mut change)?;
    }
    Ok(())
}

impl Template {
    pub fn read(data: &[u8]) -> Result<Self, ApiError> {
        let broken =
            || refused("This is no PDF, or it is damaged. Save it again, and upload that.");
        let mut pdf = Document::load_mem(data).map_err(|_| broken())?;
        if pdf.is_encrypted() || pdf.was_encrypted() {
            return Err(refused(
                "This PDF is protected with a password. Save it without one, and upload that.",
            ));
        }
        if pdf.get_pages().is_empty() {
            return Err(broken());
        }
        write_out(&mut pdf)?;
        let mut links = 0;
        let mut check = |dict: &mut Dictionary| {
            let action = dict.get(b"S").and_then(Object::as_name).unwrap_or_default();
            let action = ACTIONS.iter().find(|name| **name == action);
            let keys: [(&[u8], &str); 4] = [
                (b"JS", "JavaScript"),
                (b"XFA", "a form that runs scripts"),
                (b"EF", "another file"),
                (b"RichMediaContent", "a film or a program"),
            ];
            let key = keys
                .iter()
                .find(|(key, _)| dict.has(key))
                .map(|(_, name)| *name);
            let from = dict.get(b"FS").and_then(Object::as_name);
            let key = key.or(from
                .is_ok_and(|from| from == b"URL")
                .then_some("a file on the web"));
            let more = action
                .and_then(|name| std::str::from_utf8(name).ok())
                .or(key);
            if let Some(more) = more {
                return Err(refused(format!(
                    "This PDF does more than show something: it has {more}. Print it into a new \
                     PDF, and upload that."
                )));
            }
            links += usize::from(is_ours(dict));
            address(dict).map_or(Ok(()), |address| check_link(&address))
        };
        for object in pdf.objects.values_mut() {
            look(object, &mut check)?;
        }
        if links == 0 {
            return Err(refused(
                "Nobody would know whether somebody opened this file: a PDF only tells when its \
                 link is used. Make a link in it whose address is {{ link }}, and upload it \
                 again.",
            ));
        }
        Ok(Self { pdf })
    }

    pub fn make(&self, link: &str) -> Result<Vec<u8>, ApiError> {
        let mut pdf = self.pdf.clone();
        let mut change = |dict: &mut Dictionary| {
            if is_ours(dict) {
                dict.set("URI", Object::string_literal(link));
            }
            Ok(())
        };
        for object in pdf.objects.values_mut() {
            look(object, &mut change)?;
        }
        save(&mut pdf)
    }
}
