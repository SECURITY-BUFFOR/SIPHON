//! Files that people design in SIPHON. A design is HTML with few elements and styles: those that
//! Word, Excel, PowerPoint, PDF, web pages and drawings can all show.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use model::{COLUMNS_MAX, Pictures};
use siphon_db::emails::{Attachment, AttachmentKind, Paper, PaperSize};
use siphon_protocol::text;
use style::Colour;

use crate::pages::email::unknown_in_email;
use crate::pages::inspect::{Lines, is_code};
use crate::pages::{Files, address, megabytes};
use tree::{Child, Node};

use super::fonts;

pub mod model;
pub mod style;
pub mod tree;
pub mod view;

/// A design with everything in it for one person.
pub struct Filled<'a> {
    pub paper: &'a Paper,
    pub tree: &'a Node,
    pub pages: Vec<model::Page>,
    pub filling: &'a model::Filling<'a>,
    pub title: String,
    /// Who wrote it: the company.
    pub author: String,
    /// The addresses in the QR code and of the picture that nobody sees.
    pub code: String,
    pub teller: String,
    pub now: DateTime<Utc>,
}

impl<'a> Filled<'a> {
    pub fn pictures(&self) -> &'a Pictures {
        self.filling.pictures
    }

    /// The colour of the paper.
    pub fn background(&self) -> Colour {
        Colour::read(&self.paper.colour).unwrap_or(style::WHITE)
    }

    /// The colour of the company.
    pub fn colour(&self) -> Colour {
        Colour::read(self.filling.colour).unwrap_or(style::BLACK)
    }
}

/// The longest HTML of a design, in bytes.
pub const HTML_MAX: usize = 300 * 1024;
/// Margins and text are not larger, in millimetres and points.
const MARGIN_MAX: f64 = 80.0;
const TEXT: (f64, f64) = (6.0, 72.0);

/// The width and the height of a page, in points.
pub fn size(paper: &Paper) -> (f64, f64) {
    let (width, height) = match paper.size {
        PaperSize::A4 => (595.28, 841.89),
        PaperSize::A5 => (419.53, 595.28),
        PaperSize::Letter => (612.0, 792.0),
        PaperSize::Wide => (540.0, 960.0),
        PaperSize::Slide => (540.0, 720.0),
    };
    // Slides lie on their side already.
    let is_slide = matches!(paper.size, PaperSize::Wide | PaperSize::Slide);
    if paper.sideways != is_slide {
        (height, width)
    } else {
        (width, height)
    }
}

/// The empty edge of a page, in points. There is always some room in the middle.
pub fn margin(paper: &Paper) -> f64 {
    let (width, height) = size(paper);
    (paper.margin * style::MM).clamp(0.0, width.min(height) * 0.4)
}

/// Whether browsers and Office programs may open this address from a file.
pub fn is_address(address: &str) -> bool {
    let start = address.trim_start().to_ascii_lowercase();
    let known = ["http://", "https://", "mailto:", "tel:"];
    known.iter().any(|kind| start.starts_with(kind)) && !address.contains(char::is_control)
}

/// Whether the address of a picture stands for the logo of the company.
pub fn is_logo(address: &str) -> bool {
    let name = address.trim().strip_prefix("{{");
    let name = name.and_then(|name| name.strip_suffix("}}"));
    name.is_some_and(|name| name.trim() == "company.logo")
}

/// Every element of a design that something is made of.
const KNOWN: [&str; 48] = [
    "html",
    "head",
    "body",
    "section",
    "div",
    "header",
    "footer",
    "main",
    "article",
    "center",
    "blockquote",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "ul",
    "ol",
    "li",
    "table",
    "tbody",
    "thead",
    "tfoot",
    "tr",
    "td",
    "th",
    "colgroup",
    "col",
    "caption",
    "hr",
    "img",
    "br",
    "wbr",
    "a",
    "b",
    "strong",
    "i",
    "em",
    "u",
    "s",
    "span",
    "small",
    "font",
    "meta",
    "title",
];

/// What a design has that tells about people.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Has {
    pub link: bool,
    pub code: bool,
}

pub fn has(html: &str) -> Has {
    let mut has = Has::default();
    let Ok(tree) = tree::read(html) else {
        return has;
    };
    let leads = |text: &str| {
        let mut names = text::placeholders(text).into_iter();
        names.any(|(_, name)| name == text::LINK)
    };
    tree.each(&mut |node| {
        has.link |= node.tag == "a" && leads(node.attribute("href"));
        has.code |= node.tag == "img" && is_code(node.attribute("src"));
        has.link |= node.children.iter().any(|child| match child {
            Child::Text(text) => leads(text),
            Child::Node(_) => false,
        });
    });
    has
}

/// The pictures that a design needs, as paths of files.
pub fn pictures(html: &str) -> BTreeSet<String> {
    tree::read(html).map_or_else(|_| BTreeSet::new(), |tree| pictures_in(&tree))
}

/// The same of a design that has been read.
pub fn pictures_in(tree: &Node) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    tree.each(&mut |node| {
        let source = node.attribute("src");
        if node.tag == "img" && !source.contains("{{") {
            paths.extend(address::file_path(source));
        }
    });
    paths
}

/// A design as it is stored: its paper has sizes that are possible.
pub fn tidy(a: &mut Attachment) {
    let usual = Paper::of(a.kind);
    let paper = &mut a.paper;
    let within = |value: f64, (least, most): (f64, f64), usual: f64| match value.is_finite() {
        true => (value.clamp(least, most) * 10.0).round() / 10.0,
        false => usual,
    };
    paper.margin = within(paper.margin, (0.0, MARGIN_MAX), usual.margin);
    paper.text = within(paper.text, TEXT, usual.text);
    for (colour, usual) in [
        (&mut paper.colour, usual.colour),
        (&mut paper.ink, usual.ink),
    ] {
        *colour = match style::Colour::read(colour) {
            Some(known) => format!("#{}", known.hex().to_ascii_lowercase()),
            None => usual,
        };
    }
}

/// What is wrong with a design, with the lines where that is. Without `files`, nothing is said
/// about those that it needs.
pub fn problems(a: &Attachment, files: Option<&Files>) -> Vec<(u32, String)> {
    let html = &a.html;
    if html.len() > HTML_MAX {
        let (has, max) = (megabytes(html.len()), megabytes(HTML_MAX));
        let text = format!("What stands in this file has {has}. It can have up to {max}.");
        return vec![(0, text)];
    }
    let tree = match tree::read(html) {
        Ok(tree) => tree,
        Err((at, text)) => return vec![(Lines::of(html).line(at), text)],
    };
    let mut found: Vec<(usize, String)> = Vec::new();
    wrong_text(&tree, &mut found);
    wrong_places(&tree, &a.paper, &mut found);
    for child in tree.nodes() {
        wrong_in(child, false, a.kind, files, &mut found);
    }
    let shown = shown_text(&tree);
    if a.kind == AttachmentKind::Pdf {
        let strange = fonts::missing(&shown);
        if !strange.is_empty() {
            let text = format!("A PDF cannot show these characters: {strange}. Take them out.");
            found.push((usize::MAX, text));
        }
    }
    let lines = Lines::of(html);
    let line = |at: usize| if at == usize::MAX { 0 } else { lines.line(at) };
    let mut wrong: Vec<(u32, String)> = Vec::new();
    for (at, text) in found {
        let one = (line(at), text);
        if !wrong.contains(&one) {
            wrong.push(one);
        }
    }
    wrong
}

fn shown_text(tree: &Node) -> String {
    let mut shown = String::new();
    tree.each(&mut |node| {
        for child in &node.children {
            if let Child::Text(text) = child {
                shown.push_str(text);
            }
        }
    });
    shown
}

fn wrong_in(
    node: &Node,
    in_page: bool,
    kind: AttachmentKind,
    files: Option<&Files>,
    found: &mut Vec<(usize, String)>,
) {
    let at = node.at;
    let mut say = |text: String| found.push((at, text));
    let tag = node.tag.as_str();
    if !KNOWN.contains(&tag) {
        let text = format!("<{tag}> cannot stand in a file that is made here. Take it out.");
        return say(text);
    }
    if tag == "section" && in_page {
        say("A page cannot stand in another page. Move it behind that one.".into());
    }
    wrong_text(node, found);
    if tag == "a" {
        found.extend(wrong_address(node.attribute("href")).map(|text| (at, text)));
    }
    if tag == "img" {
        let wrong = wrong_picture(node.attribute("src").trim(), kind, files);
        found.extend(wrong.map(|text| (at, text)));
    }
    if tag == "table" {
        let columns = model::columns_of(node);
        if columns > COLUMNS_MAX {
            let text =
                format!("This table has {columns} columns. It can have up to {COLUMNS_MAX}.");
            found.push((at, text));
        }
    }
    for (_, name) in text::placeholders(node.attribute("style")) {
        if name != "company.colour" {
            found.push((at, format!("“{name}” cannot stand in a style.")));
        }
    }
    for inner in node.nodes() {
        wrong_in(inner, in_page || tag == "section", kind, files, found);
    }
}

/// What stands free on its page, but beside the paper.
fn wrong_places(tree: &Node, paper: &Paper, found: &mut Vec<(usize, String)>) {
    let (width, height) = size(paper);
    tree.each(&mut |node| {
        let style = style::Style::of(node.attribute("style"));
        let beyond = |name: &str, whole: f64| {
            let at = style::Length::read(style.get(name), paper.text);
            at.is_some_and(|at| at.of(whole) > whole - 1.0)
        };
        if style.is_free() && (beyond("left", width) || beyond("top", height)) {
            let text = "This stands beside the page, where nobody sees it. Give it another place.";
            found.push((node.at, text.into()));
        }
    });
}

/// Placeholders that cannot stand in the text of an element.
fn wrong_text(node: &Node, found: &mut Vec<(usize, String)>) {
    for child in &node.children {
        let Child::Text(text) = child else { continue };
        for (_, name) in text::placeholders(text) {
            let wrong = match name {
                text::LINK => None,
                text::QR_CODE => Some(
                    "“qrcode” cannot stand in the text of a file. Add the block “QR code”.".into(),
                ),
                "company.logo" => Some(
                    "“company.logo” cannot stand in the text of a file. Add the block “Logo”."
                        .into(),
                ),
                "company.colour" => {
                    Some("“company.colour” is a colour. It cannot stand in a text.".into())
                }
                name => unknown_in_email(name),
            };
            found.extend(wrong.map(|text| (node.at, text)));
        }
    }
}

fn wrong_address(address: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() {
        return None;
    }
    let names: Vec<&str> = text::placeholders(address)
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let mut names = names.into_iter().filter(|name| *name != text::LINK);
    if let Some(name) = names.next() {
        return unknown_in_email(name).or_else(|| match name {
            text::QR_CODE | "company.logo" | "company.colour" => {
                Some(format!("“{name}” is no address. Use “link” for the link."))
            }
            _ => None,
        });
    }
    let filled = text::fill_plain(address, |_| Some("https://a.example/".into()));
    (!is_address(&filled)).then(|| {
        format!("Nothing can open the address “{address}”. Use {{{{ link }}}} or a web address.")
    })
}

fn wrong_picture(source: &str, kind: AttachmentKind, files: Option<&Files>) -> Option<String> {
    if source.is_empty() {
        let text = "This picture is still empty. Choose one for it, or take it out.";
        return Some(text.into());
    }
    if is_code(source) || is_logo(source) {
        return None;
    }
    if text::placeholders(source).is_empty()
        && let Some(path) = address::file_path(source)
    {
        let Some(file) = files?.get(&path) else {
            return Some(format!(
                "The picture “{path}” is not there. Upload it, or choose another one."
            ));
        };
        let Some(picture) = super::picture::read(&file.data) else {
            return Some(format!(
                "Only PNG and JPEG pictures can stand in a file, and “{path}” is neither."
            ));
        };
        if picture.is_too_large() {
            return Some(format!(
                "The picture “{path}” has more than 40 million dots. Make it smaller, and upload \
                 it again."
            ));
        }
        let is_wrong = kind == AttachmentKind::Pdf && !super::pdf::can_show(&file.data);
        return is_wrong.then(|| match picture.is_png {
            true => format!("The picture “{path}” is damaged. Save it again, and upload that."),
            false => format!(
                "A PDF cannot show “{path}”, which has the colours of a printer (CMYK). Save it as \
                 a normal picture (RGB), and upload that."
            ),
        });
    }
    Some("A picture has to be one of the files of the email. Upload it, then choose it.".into())
}
