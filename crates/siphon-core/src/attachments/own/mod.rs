//! Files that somebody made themselves. SIPHON puts everybody's link into them, and refuses those
//! that would do more than show something.

use std::collections::BTreeSet;

use serde::Serialize;
use siphon_protocol::text;

use super::Reader;
use crate::ApiError;
use crate::pages::email::unknown_in_email;
use crate::pages::{Brand, File};

mod office;
mod pdf;
mod web;
mod xml;

/// What somebody made, as far as it is the same for everybody.
pub enum Own {
    Office(Box<office::Template>),
    Pdf(Box<pdf::Template>),
    Page(web::Template),
    Drawing(web::Template),
}

/// What such a file tells about whoever has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Tells {
    /// That somebody opened it.
    pub opened: bool,
    /// That somebody used its link.
    pub link: bool,
    /// That somebody scanned its QR code.
    pub code: bool,
}

fn refused(text: impl Into<String>) -> ApiError {
    ApiError::bad_request(text)
}

/// Whether an address only opens a web page or a new message.
fn is_harmless(address: &str) -> bool {
    // Browsers leave these out, wherever they stand.
    let address = address.trim().replace(['\n', '\r', '\t'], "");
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
    // From a file on a computer, two of them lead to a folder in the network.
    !address.starts_with(|c| "/\\".contains(c)) || !address[1..].starts_with(|c| "/\\".contains(c))
}

/// Whether an address has the placeholder for the link in it, however a program wrote it.
fn leads_to_pages(address: &str) -> bool {
    let plain = urlencoding::decode_binary(address.as_bytes());
    let plain = String::from_utf8_lossy(&plain);
    let names = text::placeholders(&plain);
    names.iter().any(|(_, name)| *name == text::LINK)
}

/// Refuses a link that would open something else than a web page.
fn check_link(address: &str) -> Result<(), ApiError> {
    if is_harmless(address) || leads_to_pages(address) {
        return Ok(());
    }
    Err(refused(format!(
        "A link in this file leads to “{address}”, which is no address on the web. For the link to \
         your pages, enter {{{{ link }}}} as its address."
    )))
}

/// Names of placeholders that a file cannot have.
fn wrong_name(name: &str) -> Option<String> {
    match name {
        "company.logo" | "company.colour" => Some(format!("“{name}” cannot stand in a file.")),
        name => unknown_in_email(name),
    }
}

impl Own {
    /// Reads a file whose kind its name tells.
    pub fn read(name: &str, data: &[u8]) -> Result<Self, ApiError> {
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        match ending.to_ascii_lowercase().as_str() {
            "docx" => office::Template::read(office::App::Word, data).map(Box::new),
            "xlsx" => office::Template::read(office::App::Excel, data).map(Box::new),
            "pptx" => office::Template::read(office::App::PowerPoint, data).map(Box::new),
            "pdf" => return pdf::Template::read(data).map(Box::new).map(Self::Pdf),
            "html" | "htm" => return web::Template::page(data).map(Self::Page),
            "svg" => return web::Template::drawing(data).map(Self::Drawing),
            "docm" | "dotm" | "xlsm" | "xltm" | "xlsb" | "xlam" | "pptm" | "potm" | "ppsm" => {
                return Err(refused(
                    "Files with macros are not possible: they could do something on a computer. \
                     Save it without them, as .docx, .xlsx or .pptx.",
                ));
            }
            "doc" | "xls" | "ppt" | "dot" | "rtf" | "odt" | "ods" | "odp" => {
                return Err(refused(
                    "Save this file as .docx, .xlsx or .pptx, and upload that.",
                ));
            }
            _ => {
                return Err(refused(
                    "Upload a file of Word, Excel or PowerPoint (.docx, .xlsx, .pptx), a PDF, a \
                     web page (.html) or a drawing (.svg).",
                ));
            }
        }
        .map(Self::Office)
    }

    pub fn tells(&self) -> Tells {
        let names = self.names();
        let has = |name: &str| names.contains(name);
        match self {
            Self::Pdf(_) => Tells {
                opened: false,
                link: true,
                code: false,
            },
            _ => Tells {
                opened: true,
                link: has(text::LINK),
                code: has(text::QR_CODE),
            },
        }
    }

    /// The names of the placeholders in it.
    pub fn names(&self) -> BTreeSet<String> {
        match self {
            Self::Office(template) => template.names(),
            Self::Pdf(_) => BTreeSet::from([text::LINK.to_string()]),
            Self::Page(template) | Self::Drawing(template) => template.names(),
        }
    }

    /// Puts in what the company is known for.
    pub fn of_company(self, brand: &Brand) -> Result<Self, ApiError> {
        match self {
            Self::Page(template) => Ok(Self::Page(template.of_company(brand)?)),
            other => Ok(other),
        }
    }

    pub fn make(&self, to: &Reader<'_>, addresses: &Addresses) -> Result<Vec<u8>, ApiError> {
        match self {
            Self::Office(template) => template.make(to, addresses),
            Self::Pdf(template) => template.make(&addresses.link),
            Self::Page(template) => Ok(template.make(to, addresses, super::web::teller, true)),
            Self::Drawing(template) => {
                let teller = super::web::teller_of_drawing;
                Ok(template.make(to, addresses, teller, false))
            }
        }
    }
}

/// Where everything in a file leads.
pub struct Addresses {
    pub link: String,
    pub picture: String,
    pub code: String,
}

/// The value of a placeholder that is only text.
fn value(name: &str, to: &Reader<'_>, addresses: &Addresses) -> Option<String> {
    match name {
        text::LINK => Some(addresses.link.clone()),
        name => super::value(name, to.values, to.brand),
    }
}

/// Looks into a file that somebody uploads.
pub fn look_into(name: &str, data: &[u8]) -> Result<Tells, ApiError> {
    Own::read(name, data).map(|own| own.tells())
}

/// The file of an attachment.
pub fn of_file(path: &str, file: Option<&File>) -> Result<Own, ApiError> {
    let file = file.ok_or_else(|| refused("The file is not there any more. Upload it again."))?;
    Own::read(path, &file.data)
}
