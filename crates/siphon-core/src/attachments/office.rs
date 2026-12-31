//! What files of Word, Excel and PowerPoint have in common: a ZIP with parts that name each other.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use chrono::SecondsFormat;
use siphon_protocol::text::escaped;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::design::Filled;
use crate::ApiError;

pub const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// In front of the names of drawings and of what belongs together.
pub const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const RELATED: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELATIONS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

/// So many units are a point, 1/72 of an inch.
pub const POINT: f64 = 12_700.0;
/// The size of a picture that nobody sees.
pub const TINY: u32 = 9525;

/// A length in points as these files write it.
pub fn units(points: f64) -> u32 {
    // No page is that large.
    (points * POINT).round().clamp(0.0, 100_000_000.0) as u32
}

/// What a part needs.
#[derive(Default)]
pub struct Relations {
    list: String,
    count: usize,
    links: BTreeMap<String, String>,
}

impl Relations {
    fn put(&mut self, kind: &str, target: &str, more: &str) -> String {
        self.count += 1;
        let id = format!("rId{}", self.count);
        let target = escaped(target);
        self.list.push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"{RELATED}/{kind}\" Target=\"{target}\"{more}/>"
        ));
        id
    }

    /// Another part, as seen from this one. Returns the id under which the part names it.
    pub fn part(&mut self, kind: &str, target: &str) -> String {
        self.put(kind, target, "")
    }

    /// An address on the web.
    pub fn web(&mut self, kind: &str, address: &str) -> String {
        self.put(kind, address, " TargetMode=\"External\"")
    }

    /// An address that people follow. The same one is there once.
    pub fn link(&mut self, address: &str) -> String {
        if let Some(id) = self.links.get(address) {
            return id.clone();
        }
        let id = self.web("hyperlink", address);
        self.links.insert(address.into(), id.clone());
        id
    }

    pub fn xml(&self) -> String {
        format!(
            "{HEAD}<Relationships xmlns=\"{RELATIONS}\">{}</Relationships>",
            self.list
        )
    }
}

/// A file while it is made.
#[derive(Default)]
pub struct Package {
    types: String,
    parts: Vec<(String, Vec<u8>)>,
}

impl Package {
    /// `kind` says what it is, after what the names of all such kinds begin with.
    pub fn add(&mut self, name: &str, kind: &str, xml: String) {
        let kind = format!("application/vnd.openxmlformats-{kind}+xml");
        let entry = format!("<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>");
        self.types.push_str(&entry);
        self.parts.push((name.into(), xml.into_bytes()));
    }

    /// Something that its ending explains.
    pub fn file(&mut self, name: &str, data: Vec<u8>) {
        self.parts.push((name.into(), data));
    }

    /// A picture in a folder. Returns its name there.
    pub fn picture(&mut self, folder: &str, name: &str, data: &[u8], is_png: bool) -> String {
        let name = format!("{name}.{}", if is_png { "png" } else { "jpeg" });
        self.file(&format!("{folder}/media/{name}"), data.to_vec());
        name
    }

    /// Everything as a file whose first part is `main`.
    pub fn finish(mut self, main: &str, filled: &Filled<'_>) -> Result<Vec<u8>, ApiError> {
        let core = "package.core-properties";
        self.add("docProps/core.xml", core, about(filled));
        let mut all = Relations::default();
        all.part("officeDocument", main);
        let whole = "<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/\
             relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>";
        all.list.push_str(whole);
        let types = format!(
            "{HEAD}<Types xmlns=\"{TYPES}\"><Default Extension=\"rels\" \
             ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Default Extension=\"png\" ContentType=\"image/png\"/>\
             <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>{}</Types>",
            self.types
        );
        let first = [
            ("[Content_Types].xml".to_string(), types.into_bytes()),
            ("_rels/.rels".to_string(), all.xml().into_bytes()),
        ];
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in first.into_iter().chain(self.parts) {
            put(&mut zip, &name, &data)?;
        }
        Ok(zip.finish().map_err(ApiError::internal)?.into_inner())
    }
}

/// Adds a part to a ZIP.
pub fn put(zip: &mut ZipWriter<Cursor<Vec<u8>>>, name: &str, data: &[u8]) -> Result<(), ApiError> {
    // Pictures are packed already. Doing it again takes long, for everybody who gets the file.
    let is_packed = [".png", ".jpeg", ".jpg"]
        .iter()
        .any(|end| name.ends_with(end));
    let method = match is_packed {
        true => CompressionMethod::Stored,
        false => CompressionMethod::Deflated,
    };
    let options = SimpleFileOptions::default()
        .compression_method(method)
        .last_modified_time(zip::DateTime::default());
    zip.start_file(name, options).map_err(ApiError::internal)?;
    zip.write_all(data).map_err(ApiError::internal)
}

/// The title of a file, and who wrote it.
fn about(filled: &Filled<'_>) -> String {
    let now = filled.now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let (title, author) = (escaped(&filled.title), escaped(&filled.author));
    format!(
        "{HEAD}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/\
         metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{title}</dc:title>\
         <dc:creator>{author}</dc:creator><cp:lastModifiedBy>{author}</cp:lastModifiedBy>\
         <dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created>\
         <dcterms:modified xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:modified>\
         </cp:coreProperties>"
    )
}

/// Where a picture comes from.
pub enum Source {
    /// It is in the file.
    Inside(String),
    /// Programs load it.
    Web(String),
}

/// How a picture stands in a drawing: its content and its size. `p` is in front of the names.
pub fn content(p: &str, source: &Source, x: u32, y: u32, width: u32, height: u32) -> String {
    let blip = match source {
        Source::Inside(id) => format!("r:embed=\"{id}\""),
        Source::Web(id) => format!("r:link=\"{id}\""),
    };
    format!(
        "<{p}:blipFill><a:blip {blip}/><a:stretch><a:fillRect/></a:stretch></{p}:blipFill>\
         <{p}:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{width}\" cy=\"{height}\"/>\
         </a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></{p}:spPr>"
    )
}
