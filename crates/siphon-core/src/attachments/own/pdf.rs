//! PDF files that somebody made. Their links lead to the pages when their address says so.

use lopdf::{Dictionary, Document, Object};

use super::super::pdf::save;
use super::office::leads_to_pages;
use super::refused;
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

/// The address to which an action leads, if it is one of the pages.
fn is_ours(dict: &Dictionary) -> bool {
    let address = dict.get(b"URI").and_then(Object::as_str);
    address.is_ok_and(|address| leads_to_pages(&String::from_utf8_lossy(address)))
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
            Ok(())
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
