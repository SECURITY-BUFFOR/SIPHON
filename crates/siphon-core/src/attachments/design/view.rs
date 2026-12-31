//! A design as HTML that looks like the finished file: in the editor, and as a web page.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use siphon_db::emails::Paper;
use siphon_protocol::text::{self, escaped};

use super::model::{
    CELL, CELLS, Filling, INDENT, Image, LINE, PALE, Pictures, Stored, TAGS, rows_of, sheets, span,
};
use super::style::{Colour, LINK, Length, Style};
use super::tree::{Child, Node};
use super::{is_address, is_logo, margin, size};
use crate::attachments::fonts;
use crate::code;
use crate::pages::address;
use crate::pages::inspect::is_code;

/// For whom this is.
pub enum Use<'a> {
    /// Each element says where it begins in the HTML, in the units that browsers count in.
    /// Placeholders stay as they are.
    Editor { html: &'a str, code: &'a str },
    /// The finished page of one person. The second one is the address in the QR code.
    Page(&'a Filling<'a>, &'a str),
}

pub struct View<'a> {
    pub paper: &'a Paper,
    pub pictures: &'a Pictures,
    /// Of the company.
    pub colour: &'a str,
    pub company: &'a str,
    pub using: Use<'a>,
}

/// What an element takes from those around it.
#[derive(Clone, Copy)]
struct Around {
    align: &'static str,
    /// It is the first or the last thing in a box, so there is no space above or below it.
    begins: bool,
    ends: bool,
    /// It stands in a line of text, and not alone.
    beside_text: bool,
    in_flex: bool,
}

fn as_address(content_type: &str, data: &[u8]) -> String {
    format!("data:{content_type};base64,{}", STANDARD.encode(data))
}

fn length(length: Length) -> String {
    match length {
        Length::Points(points) => format!("{}pt", rounded(points)),
        Length::Part(part) => format!("{}%", rounded(part * 100.0)),
    }
}

fn rounded(number: f64) -> f64 {
    (number * 100.0).round() / 100.0
}

/// How everything looks that says nothing about it. The numbers are those of the other files.
pub fn base(paper: &Paper) -> String {
    let mut css = String::new();
    for (tag, size, bold, line, top, bottom) in TAGS {
        css += &format!(
            "{tag} {{ margin: {top}em 0 {bottom}em; font-size: {size}em; line-height: {line}; {}}}\n",
            if bold { "font-weight: bold; " } else { "" }
        );
    }
    let font = fonts::for_browsers(paper.font);
    let (text, ink) = (paper.text, escaped(&paper.ink));
    let (up, side) = CELL;
    css + &format!(
        "* {{ box-sizing: border-box; }}\n\
         section {{ font-family: {font}; font-size: {text}pt; line-height: {LINE}; color: {ink}; \
         overflow-wrap: anywhere; }}\n\
         h1, h2, h3, h4, p, li, div, td, th, table {{ font-family: inherit; }}\n\
         h1, h2, h3, h4, p, li, div, td, th {{ overflow-wrap: anywhere; }}\n\
         ul, ol, li, table, img, hr {{ line-height: inherit; }}\n\
         ul, ol {{ padding: 0 0 0 {INDENT}em; }}\n\
         li > ul, li > ol {{ margin-bottom: 0; }}\n\
         img {{ display: block; max-width: 100%; clear: both; }}\n\
         div, table, hr {{ clear: both; }}\n\
         table {{ width: 100%; table-layout: fixed; border-collapse: collapse; color: inherit; }}\n\
         td, th {{ padding: calc({up}em - 0.375pt) calc({side}em - 0.375pt); \
         border: 0.75pt solid {PALE}; vertical-align: top; \
         text-align: inherit; font-size: 1em; font-weight: inherit; }}\n\
         th {{ font-weight: bold; background-color: #f0f2f5; }}\n\
         hr {{ height: 0; border: 0; border-top: 0.75pt solid {PALE}; }}\n\
         a {{ color: #{}; text-decoration: underline; }}\n",
        LINK.hex()
    )
}

/// Stands for a picture that nobody has chosen yet.
const EMPTY: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 80 50' \
                     width='80' height='50'%3E%3Cpath d='M1 1h78v48H1z' fill='%23f0f2f5' \
                     stroke='%23c9ced6' stroke-dasharray='3 2'/%3E%3Cpath \
                     d='M26 34l9-12 7 9 4-5 8 8z' fill='%23c9ced6'/%3E%3C/svg%3E";
const LINES: [&str; 4] = ["solid", "dashed", "dotted", "double"];

impl View<'_> {
    fn style(&self, node: &Node) -> Style {
        let style = node.attribute("style");
        Style::of(&text::fill_plain(style, |name| match name {
            "company.colour" => Some(self.colour.to_string()),
            _ => None,
        }))
    }

    /// The pages below each other, each in the size of its paper.
    pub fn write(&self, tree: &Node) -> String {
        let (width, height) = size(self.paper);
        let margin = margin(self.paper);
        let colour = Colour::read(&self.paper.colour).unwrap_or(super::style::WHITE);
        let look = format!(
            "position: relative; display: flow-root; width: {}pt; min-height: {}pt; \
             padding: {}pt; background-color: #{}",
            rounded(width),
            rounded(height),
            rounded(margin),
            colour.hex()
        );
        let around = Around {
            align: "left",
            begins: true,
            ends: true,
            beside_text: false,
            in_flex: false,
        };
        let pages = sheets(tree).into_iter().map(|sheet| {
            let place = sheet.section.map(|section| self.place(section));
            let children = sheet.children.iter().copied();
            let inside = self.children(children, around);
            let place = place.unwrap_or_default();
            format!("<section{place} style=\"{look}\">{inside}</section>\n")
        });
        pages.collect()
    }

    fn place(&self, node: &Node) -> String {
        match &self.using {
            Use::Editor { html, .. } => {
                let before = html.get(..node.at).unwrap_or_default();
                format!(" data-at=\"{}\"", before.encode_utf16().count())
            }
            Use::Page(..) => String::new(),
        }
    }

    fn text(&self, text: &str) -> String {
        let Use::Page(filling, _) = &self.using else {
            return escaped(text);
        };
        let link = escaped(filling.link);
        let (mut shown, mut from) = (String::new(), 0);
        for (place, name) in text::placeholders(text) {
            if name == text::LINK {
                shown += &escaped(&(filling.text)(&text[from..place.start]));
                shown += &format!("<a href=\"{link}\">{link}</a>");
                from = place.end;
            }
        }
        shown + &escaped(&(filling.text)(&text[from..]))
    }

    fn children<'t>(&self, all: impl Iterator<Item = &'t Child>, around: Around) -> String {
        let all: Vec<&Child> = all.collect();
        let is_seen = |child: &&&Child| match child {
            Child::Text(text) => !text.trim().is_empty(),
            Child::Node(_) => true,
        };
        let first = all.iter().position(|child| is_seen(&child));
        let last = all.iter().rposition(|child| is_seen(&child));
        let shown = all.iter().enumerate().map(|(n, child)| match child {
            Child::Text(text) => self.text(text),
            Child::Node(node) => {
                let inner = Around {
                    begins: around.begins && Some(n) == first,
                    ends: around.ends && Some(n) == last,
                    ..around
                };
                self.node(node, inner)
            }
        });
        shown.collect()
    }

    fn node(&self, node: &Node, around: Around) -> String {
        let tag = match node.tag.as_str() {
            "h5" | "h6" => "h4",
            "header" | "footer" | "main" | "article" | "blockquote" | "center" => "div",
            "font" | "small" => "span",
            "pre" => "p",
            tag => tag,
        };
        let style = self.style(node);
        let place = self.place(node);
        let mut inner = Around {
            align: match style.get("text-align") {
                "left" | "start" => "left",
                "center" => "center",
                "right" | "end" => "right",
                "justify" => "justify",
                _ if node.tag == "center" => "center",
                _ => around.align,
            },
            begins: false,
            ends: false,
            beside_text: false,
            in_flex: false,
        };
        match tag {
            "head" | "style" | "script" | "title" | "meta" | "col" | "colgroup" | "caption" => {
                String::new()
            }
            "br" | "wbr" => format!("<{tag}>"),
            "img" => self.picture(node, &style, around, &place),
            "hr" => {
                let look = self.look(&style, tag, around);
                format!("<hr{place}{look}>")
            }
            // Only the elements in these stand somewhere.
            "html" | "body" | "section" => self.children(node.children.iter(), inner),
            "tbody" | "thead" | "tfoot" => {
                let inside = self.children(node.children.iter(), inner);
                format!("<{tag}{place}>{inside}</{tag}>")
            }
            "a" => {
                let look = self.link(&style, around);
                let inside = self.children(
                    node.children.iter(),
                    Around {
                        beside_text: true,
                        ..inner
                    },
                );
                format!("<a{place}{}{look}>{inside}</a>", self.address(node))
            }
            tag => {
                let seen = node.children.iter().filter(|child| match child {
                    Child::Text(text) => !text.trim().is_empty(),
                    Child::Node(_) => true,
                });
                let is_text = ["p", "h1", "h2", "h3", "h4"].contains(&tag);
                let is_inline = ["b", "strong", "i", "em", "u", "s", "span"].contains(&tag);
                inner.beside_text = is_inline || is_text && seen.count() > 1;
                inner.in_flex = tag == "div" && style.get("display") == "flex";
                let is_box = tag == "td"
                    || tag == "th"
                    || tag == "div" && (around.in_flex || !self.is_plain(&style));
                inner.begins = is_box || around.begins;
                inner.ends = is_box || around.ends;
                let look = self.look(&style, tag, around);
                let span = match node.attribute("colspan").trim().parse::<usize>() {
                    Ok(span) if span > 1 && ["td", "th"].contains(&tag) => {
                        format!(" colspan=\"{span}\"")
                    }
                    _ => String::new(),
                };
                let start = match node.attribute("start").trim().parse::<i64>() {
                    Ok(start) if tag == "ol" => format!(" start=\"{start}\""),
                    _ => String::new(),
                };
                let inside = self.children(node.children.iter(), inner);
                let columns = match tag {
                    "table" => self.columns(node),
                    _ => String::new(),
                };
                format!("<{tag}{place}{span}{start}{look}>{columns}{inside}</{tag}>")
            }
        }
    }

    /// How wide the columns of a table are: as its first cell that says so. Browsers would only
    /// look at the first row.
    fn columns(&self, table: &Node) -> String {
        let mut widths: Vec<Option<Length>> = Vec::new();
        for row in rows_of(table) {
            let mut at = 0;
            for cell in row.nodes().filter(|n| CELLS.contains(&n.tag.as_str())) {
                let span = span(cell);
                widths.resize(widths.len().max(at + span), None);
                if span == 1 && widths[at].is_none() {
                    widths[at] = Length::read(self.style(cell).get("width"), self.paper.text);
                }
                at += span;
            }
        }
        if widths.iter().all(Option::is_none) {
            return String::new();
        }
        let columns = widths.into_iter().map(|width| match width {
            Some(width) => format!("<col style=\"width: {}\">", length(width)),
            None => "<col>".into(),
        });
        format!("<colgroup>{}</colgroup>", columns.collect::<String>())
    }

    /// Whether a box only changes the text in it.
    fn is_plain(&self, style: &Style) -> bool {
        let is_seen = style.has("background-color")
            || style.edges(12.0).iter().any(super::style::Edge::is_seen)
            || style
                .sides("padding", 12.0)
                .iter()
                .flatten()
                .any(|p| *p > 0.0);
        let names = ["width", "height", "min-height", "float"];
        !is_seen && !style.is_free() && !names.iter().any(|name| style.has(name))
    }

    fn address(&self, node: &Node) -> String {
        let address = match &self.using {
            Use::Page(filling, _) => {
                let address = text::fill_plain(node.attribute("href"), |name| match name {
                    text::LINK => Some(filling.link.into()),
                    _ => None,
                });
                (filling.text)(&address)
            }
            // Nobody leaves the editor.
            Use::Editor { .. } => return " href=\"#\"".into(),
        };
        match is_address(&address) {
            true => format!(" href=\"{}\"", escaped(address.trim())),
            false => String::new(),
        }
    }

    // ---- styles ----

    /// The styles that every kind of file can show, as an attribute.
    fn look(&self, style: &Style, tag: &str, around: Around) -> String {
        let mut css = self.of_text(style);
        css += &self.of_box(style, tag, around);
        match css.is_empty() {
            true => css,
            false => format!(" style=\"{}\"", escaped(css.trim_end_matches("; "))),
        }
    }

    fn of_text(&self, style: &Style) -> String {
        let mut css = String::new();
        if let Some(font) = style.font() {
            css += &format!("font-family: {}; ", fonts::for_browsers(font));
        }
        // How large it is depends on the text around, and browsers know that.
        if let Some(size) = Length::read(style.get("font-size"), 1.0) {
            let is_relative = style.get("font-size").trim().ends_with("em");
            css += &match (size, is_relative) {
                (Length::Points(times), true) => format!("font-size: {times}em; "),
                (size, _) => format!("font-size: {}; ", length(size)),
            };
        }
        match style.get("font-weight") {
            "" => {}
            "bold" | "bolder" => css += "font-weight: bold; ",
            weight => {
                let is_bold = weight.parse::<u32>().is_ok_and(|w| w >= 600);
                css += if is_bold {
                    "font-weight: bold; "
                } else {
                    "font-weight: normal; "
                };
            }
        }
        match style.get("font-style") {
            "" => {}
            "italic" | "oblique" => css += "font-style: italic; ",
            _ => css += "font-style: normal; ",
        }
        match style.get("text-decoration-line") {
            "" => {}
            line => {
                let known = ["underline", "line-through"];
                let known: Vec<&str> = known.into_iter().filter(|l| line.contains(l)).collect();
                let known = if known.is_empty() {
                    "none".into()
                } else {
                    known.join(" ")
                };
                css += &format!("text-decoration: {known}; ");
            }
        }
        if let Some(colour) = style.colour("color") {
            css += &format!("color: #{}; ", colour.hex());
        }
        if let Some(colour) = style.colour("background-color") {
            css += &format!("background-color: #{}; ", colour.hex());
        }
        css
    }

    fn of_frame(&self, style: &Style, tag: &str) -> String {
        let mut css = String::new();
        for side in ["top", "right", "bottom", "left"] {
            let padding = style.get(&format!("padding-{side}"));
            if let Some(padding) = Length::read(padding, 1.0) {
                let is_relative = padding != Length::Points(0.0)
                    && style.get(&format!("padding-{side}")).trim().ends_with("em");
                css += &match padding {
                    Length::Points(times) if is_relative => format!("padding-{side}: {times}em; "),
                    padding => format!("padding-{side}: {}; ", length(padding)),
                };
            }
        }
        let edges = style.edges(12.0);
        for (edge, side) in edges.iter().zip(["top", "right", "bottom", "left"]) {
            let kind = style.get(&format!("border-{side}-style"));
            if LINES.contains(&kind) {
                let (width, colour) = (rounded(edge.width), edge.colour.hex());
                css += &format!("border-{side}: {width}pt {kind} #{colour}; ");
            } else if !kind.is_empty() {
                css += &format!("border-{side}: none; ");
            }
        }
        let is_square = ["td", "th", "table", "hr"].contains(&tag);
        if let Some(radius) = Length::read(style.get("border-radius"), 1.0)
            && !is_square
        {
            css += &format!("border-radius: {}; ", length(radius));
        }
        css
    }

    fn of_place(&self, style: &Style, around: Around) -> String {
        let mut css = String::new();
        let read = |name: &str| Length::read(style.get(name), 1.0);
        if style.is_free() {
            let at = |name: &str| length(read(name).unwrap_or(Length::Points(0.0)));
            css += &format!(
                "position: absolute; left: {}; top: {}; margin: 0; ",
                at("left"),
                at("top")
            );
        } else {
            for side in ["top", "right", "bottom", "left"] {
                let name = format!("margin-{side}");
                let value = style.get(&name);
                if value == "auto" {
                    css += &format!("{name}: auto; ");
                } else if let Some(space) = read(&name) {
                    let is_relative = value.trim().ends_with("em");
                    css += &match space {
                        Length::Points(times) if is_relative => format!("{name}: {times}em; "),
                        Length::Points(_) => format!("{name}: {}; ", length(space)),
                        Length::Part(_) => String::new(),
                    };
                }
            }
            if around.begins && !style.has("margin-top") {
                css += "margin-top: 0; ";
            }
            if around.ends && !style.has("margin-bottom") {
                css += "margin-bottom: 0; ";
            }
            let side = style.get("float");
            if ["left", "right"].contains(&side) {
                css += &format!("float: {side}; clear: {side}; ");
            }
        }
        css
    }

    fn of_box(&self, style: &Style, tag: &str, around: Around) -> String {
        const INLINE: [&str; 7] = ["b", "strong", "i", "em", "u", "s", "span"];
        if INLINE.contains(&tag) {
            return String::new();
        }
        let mut css = String::new();
        let align = style.get("text-align");
        if ["left", "center", "right", "justify"].contains(&align) {
            css += &format!("text-align: {align}; ");
        }
        let line = style.get("line-height");
        if line.parse::<f64>().is_ok_and(|times| times > 0.0) {
            css += &format!("line-height: {line}; ");
        } else if let Some(line) = Length::read(line, 12.0) {
            css += &format!("line-height: {}; ", length(line));
        }
        if tag == "li" {
            return css;
        }
        css += &self.of_frame(style, tag);
        let width = Length::read(style.get("width"), 12.0);
        let is_cell = ["td", "th"].contains(&tag);
        if is_cell || tag == "tr" {
            css += &width.map_or(String::new(), |w| format!("width: {}; ", length(w)));
        } else {
            css += &self.of_place(style, around);
            if !around.in_flex {
                css += &width.map_or(String::new(), |w| format!("width: {}; ", length(w)));
            }
        }
        for name in ["height", "min-height"] {
            if let Some(Length::Points(height)) = Length::read(style.get(name), 12.0)
                && ["div", "tr", "a"].contains(&tag)
            {
                css += &format!("min-height: {0}pt; height: auto; ", rounded(height));
            }
        }
        if is_cell || tag == "div" {
            match style.get("vertical-align") {
                align @ ("top" | "middle" | "bottom") if is_cell => {
                    css += &format!("vertical-align: {align}; ");
                }
                _ => {}
            }
        }
        if tag == "div" && style.get("display") == "flex" {
            css += "display: flex; ";
            let gap = style.get("column-gap");
            let gap = if gap.is_empty() {
                style.get("gap")
            } else {
                gap
            };
            let gap = Length::read(gap.split(' ').next().unwrap_or_default(), 12.0);
            css += &gap.map_or(String::new(), |gap| {
                format!("column-gap: {}; ", length(gap))
            });
            css += match style.get("align-items") {
                "center" => "align-items: center; ",
                "flex-end" | "end" => "align-items: flex-end; ",
                "flex-start" | "start" => "align-items: flex-start; ",
                _ => "",
            };
        } else if tag == "div" && !self.is_plain(style) {
            css += "display: flow-root; ";
        }
        if around.in_flex {
            css += &match width {
                Some(width) => format!("flex: 0 1 {}; min-width: 0; ", length(width)),
                None => {
                    let share = style.get("flex").split(' ').next().unwrap_or_default();
                    let share = share.parse::<f64>().ok().filter(|n| *n > 0.0);
                    let share = share.unwrap_or(1.0);
                    format!("flex: {share} {share} 0; min-width: 0; margin: 0; ")
                }
            };
        }
        css
    }

    fn link(&self, style: &Style, around: Around) -> String {
        let is_seen = style.has("background-color")
            || style.edges(12.0).iter().any(super::style::Edge::is_seen)
            || style
                .sides("padding", 12.0)
                .iter()
                .flatten()
                .any(|p| *p > 0.0);
        let mut css = String::new();
        if is_seen && !around.beside_text {
            // It is a button. A text of its own colour could not be read on some.
            if let Some(fill) = style.colour("background-color")
                && !style.has("color")
            {
                css += &format!("color: #{}; ", fill.text().hex());
            }
            css += &self.of_text(style);
            if !style.has("text-align") {
                css += "text-align: center; ";
            }
            css += &self.of_box(style, "a", around);
            let is_wide = style.has("width");
            css += "display: table; max-width: 100%; ";
            if !style.is_free() && !style.has("float") {
                css += "clear: both; ";
                css += in_the_middle(style, around.align);
            }
            if !is_wide {
                css += "width: fit-content; ";
            }
        } else {
            css += &self.of_text(style);
        }
        match css.is_empty() {
            true => css,
            false => format!(" style=\"{}\"", escaped(css.trim_end_matches("; "))),
        }
    }

    // ---- pictures ----

    fn picture(&self, node: &Node, style: &Style, around: Around, place: &str) -> String {
        let source = node.attribute("src").trim();
        if source.is_empty() && matches!(self.using, Use::Editor { .. }) {
            let css = self.of_box(style, "img", around);
            let width = if style.has("width") {
                ""
            } else {
                "width: 40mm; "
            };
            return format!(
                "<img{place} src=\"{EMPTY}\" alt=\"{}\" style=\"{}\">",
                escaped(node.attribute("alt")),
                escaped(format!("{css}{width}").trim_end_matches("; "))
            );
        }
        let image = if is_code(source) {
            Image::Code
        } else if is_logo(source) {
            Image::Logo
        } else {
            match address::file_path(source) {
                Some(path) => Image::File(path),
                None => return String::new(),
            }
        };
        let address = match (&image, self.pictures.get(&image)) {
            (Image::Code, _) => {
                let to = match &self.using {
                    Use::Editor { code, .. } => code,
                    Use::Page(_, code) => code,
                };
                let colour = style.colour("color").unwrap_or(super::style::BLACK);
                as_address("image/png", &code::picture(to, colour.bytes()))
            }
            (_, Some(Stored { data, is_png, .. })) => {
                as_address(if *is_png { "image/png" } else { "image/jpeg" }, data)
            }
            (Image::Logo, None) => return self.name_of_company(style, around, place),
            (Image::File(path), None) => match &self.using {
                Use::Editor { .. } => {
                    return format!(
                        "<img{place} alt=\"{}\" style=\"width: 40mm\">",
                        escaped(path)
                    );
                }
                Use::Page(..) => return String::new(),
            },
        };
        let mut css = self.of_box(style, "img", around);
        if image == Image::Code {
            // Nothing shows it here, but the editor tells it.
            let colour = style.colour("color").unwrap_or(super::style::BLACK);
            css += &format!("color: #{}; ", colour.hex());
        }
        if style.has("background-color") {
            let colour = style.colour("background-color").map(Colour::hex);
            css += &colour.map_or(String::new(), |c| format!("background-color: #{c}; "));
        }
        let of_attribute = |name: &str| {
            let number: Option<f64> = node.attribute(name).trim().parse().ok();
            number.map(|n| rounded(n * super::style::PX))
        };
        if !style.has("width") {
            let height = Length::read(style.get("height"), 12.0);
            css += &match (
                of_attribute("width"),
                height,
                of_attribute("height"),
                &image,
            ) {
                (Some(width), ..) => format!("width: {width}pt; "),
                (None, Some(Length::Points(height)), ..) => format!("height: {height}pt; "),
                (None, _, Some(height), _) => format!("height: {height}pt; "),
                (.., Image::Code) => format!("width: {}pt; ", super::model::CODE_WIDTH),
                (.., Image::Logo) => {
                    format!("max-width: min(100%, {}pt); ", super::model::CODE_WIDTH)
                }
                _ => String::new(),
            };
        }
        if !style.is_free() && !style.has("float") {
            css += in_the_middle(style, around.align);
        }
        format!(
            "<img{place} src=\"{address}\" alt=\"{}\" style=\"{}\">",
            escaped(node.attribute("alt")),
            escaped(css.trim_end_matches("; "))
        )
    }

    /// It stands for a logo that there is not.
    fn name_of_company(&self, style: &Style, around: Around, place: &str) -> String {
        let colour = Colour::read(self.colour)
            .map(Colour::hex)
            .unwrap_or_default();
        let look = self.of_place(style, around);
        let says = |side: &str| style.get(&format!("margin-{side}")) == "auto";
        let align = match (says("left"), says("right")) {
            (true, true) => "center",
            (true, false) => "right",
            _ => around.align,
        };
        let name = escaped(self.company);
        format!(
            "<p{place} style=\"{}\">{name}</p>",
            escaped(&format!(
                "text-align: {align}; font-weight: bold; color: #{colour}; {look}"
            ))
        )
    }
}

/// Pictures and buttons stand where the text around them would, unless they say something else.
fn in_the_middle(style: &Style, align: &str) -> &'static str {
    let says = |side: &str| style.get(&format!("margin-{side}")) == "auto";
    match align {
        _ if says("left") || says("right") => "",
        "center" => "margin-left: auto; margin-right: auto; ",
        "right" => "margin-left: auto; ",
        _ => "",
    }
}
