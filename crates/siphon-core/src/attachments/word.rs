//! A file of Word. Its text flows as Word wants it, so it is written from the design itself and
//! not from where everything stands.

use siphon_protocol::text::escaped;

use super::design::model::{
    Align, Block, Cell, Group, Image, Look, Picture, Rule, Run, Share, Text, Upright,
};
use super::design::style::{Colour, Edge, Length, Line, WHITE};
use super::design::{Filled, margin, size};
use super::fonts::{font, name};
use super::layout::{columns, height_of, place_of, size_of, width_in};
use super::office::{DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, content, units};
use super::shapes::Media;
use crate::ApiError;

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const PLACED: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const SHAPE: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const CHOICE: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const PICTURE: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const KIND: &str = "officedocument.wordprocessingml";

/// The graphic of a picture. `link` leads from it.
fn graphic(source: &Source, number: u32, width: u32, height: u32) -> String {
    let content = content("pic", source, 0, 0, width, height);
    format!(
        "<a:graphic xmlns:a=\"{DRAWING}\"><a:graphicData uri=\"{PICTURE}\">\
         <pic:pic xmlns:pic=\"{PICTURE}\"><pic:nvPicPr><pic:cNvPr id=\"{number}\" \
         name=\"Picture {number}\"/><pic:cNvPicPr/></pic:nvPicPr>{content}</pic:pic>\
         </a:graphicData></a:graphic>"
    )
}

/// The number of a drawing, what it shows, and where it leads.
fn about(number: u32, alt: &str, link: Option<&str>) -> String {
    let alt = escaped(alt);
    let link = link.map(|id| format!("<a:hlinkClick xmlns:a=\"{DRAWING}\" r:id=\"{id}\"/>"));
    format!(
        "<wp:docPr id=\"{number}\" name=\"Picture {number}\" descr=\"{alt}\">{}</wp:docPr>",
        link.unwrap_or_default()
    )
}

fn inline(source: &Source, number: u32, about: &str, width: u32, height: u32) -> String {
    let graphic = graphic(source, number, width, height);
    format!(
        "<w:r><w:drawing><wp:inline xmlns:wp=\"{PLACED}\" xmlns:r=\"{RELATED}\" distT=\"0\" \
         distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{width}\" cy=\"{height}\"/>{about}\
         <wp:cNvGraphicFramePr/>{graphic}</wp:inline></w:drawing></w:r>"
    )
}

/// A picture in a line of text.
pub fn picture(source: &Source, number: u32, alt: &str, width: u32, height: u32) -> String {
    inline(source, number, &about(number, alt, None), width, height)
}

/// A line so low that nobody sees it, with the picture that tells when somebody opens the file.
/// It can stand in any document: it brings the names along that it uses.
pub fn teller(id: &str) -> String {
    let picture = picture(&Source::Web(id.into()), 104_857, "", TINY, TINY);
    format!(
        "<w:p xmlns:w=\"{WORD}\" xmlns:r=\"{RELATED}\"><w:pPr><w:spacing w:before=\"0\" \
         w:after=\"0\" w:line=\"20\" w:lineRule=\"exact\"/></w:pPr>{picture}</w:p>"
    )
}

/// Points as Word counts them.
fn twips(points: f64) -> i64 {
    (points * 20.0).round() as i64
}

/// A line so high and empty. `more` stands in it, and takes no room.
fn spacer(height: f64, more: &str, looks: &str) -> String {
    format!(
        "<w:p><w:pPr>{looks}<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"{}\" \
         w:lineRule=\"exact\"/><w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>{more}</w:p>",
        twips(height).max(20)
    )
}

fn border(side: &str, edge: &Edge) -> String {
    if !edge.is_seen() {
        return format!("<w:{side} w:val=\"nil\"/>");
    }
    let kind = match edge.kind {
        Line::Solid => "single",
        Line::Dashed => "dashed",
        Line::Dotted => "dotted",
        Line::Double => "double",
    };
    // A double line is so thick as each of its parts.
    let parts = if edge.kind == Line::Double { 3.0 } else { 1.0 };
    let width = (edge.width / parts * 8.0).round().clamp(2.0, 96.0);
    let colour = edge.colour.hex();
    format!("<w:{side} w:val=\"{kind}\" w:sz=\"{width}\" w:space=\"0\" w:color=\"{colour}\"/>")
}

fn looks(look: &Look) -> String {
    let font = name(look.font);
    let mut xml = format!(
        "<w:rFonts w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\"/>"
    );
    for (is, tag) in [
        (look.bold, "<w:b/><w:bCs/>"),
        (look.italic, "<w:i/><w:iCs/>"),
        (look.strike, "<w:strike/>"),
    ] {
        xml += if is { tag } else { "" };
    }
    let size = (look.size * 2.0).round();
    xml += &format!(
        "<w:color w:val=\"{}\"/><w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/>",
        look.colour.hex()
    );
    if look.underline {
        xml += "<w:u w:val=\"single\"/>";
    }
    if let Some(colour) = look.marked {
        let colour = colour.hex();
        xml += &format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{colour}\"/>");
    }
    xml
}

fn aligned(align: Align) -> &'static str {
    match align {
        Align::Left => "",
        Align::Centre => "<w:jc w:val=\"center\"/>",
        Align::Right => "<w:jc w:val=\"right\"/>",
        Align::Both => "<w:jc w:val=\"both\"/>",
    }
}

/// How something stands beside the text, or free on its page.
enum Stands {
    Left,
    Right,
    /// So many units from the upper left corner.
    Free(u32, u32),
}

/// The same with a column of its own for everything that has text beside it.
fn in_columns(blocks: &[Block], room: f64) -> Vec<Block> {
    let mut done = Vec::new();
    for (n, block) in blocks.iter().enumerate() {
        match block {
            Block::Side(inner, is_left) => {
                let around = match &**inner {
                    Block::Group(g) => g.margin.left + g.margin.right,
                    Block::Picture(p) => p.margin.left + p.margin.right,
                    _ => 0.0,
                };
                let side = (width_in(inner, room) + around).min(room);
                let inner = in_columns(std::slice::from_ref(inner), side);
                let rest = in_columns(&blocks[n + 1..], room - side);
                if rest.is_empty() || side + 1.0 > room {
                    done.extend(inner);
                    done.extend(rest);
                    return done;
                }
                let own = Share::Fixed(Length::Points(side));
                let (columns, cells) = match is_left {
                    true => (vec![own, Share::Rest(1.0)], [inner, rest]),
                    false => (vec![Share::Rest(1.0), own], [rest, inner]),
                };
                done.push(Block::Group(Group::side_by_side(columns, cells)));
                return done;
            }
            Block::Group(g) => done.push(Block::Group(without_sides(g, room))),
            block => done.push(block.clone()),
        }
    }
    done
}

fn without_sides(g: &Group, room: f64) -> Group {
    let mut g = g.clone();
    let columns = columns(&g, place_of(&g, 0.0, room).1);
    let gap = g.gap;
    for row in &mut g.rows {
        let mut at = 0;
        for cell in &mut row.cells {
            let to = (at + cell.span).min(columns.len());
            let own = &columns[at.min(to)..to];
            let width = own.iter().sum::<f64>() + gap * (own.len().max(1) - 1) as f64;
            let width = (width - cell.padding.left - cell.padding.right).max(1.0);
            cell.blocks = in_columns(&cell.blocks, width);
            at = to;
        }
    }
    g
}

struct Writer<'a, 'f> {
    filled: &'a Filled<'f>,
    package: Package,
    needs: Relations,
    media: Media,
    /// Of the drawing before.
    number: u32,
    /// Each list with the text of its first point and how that looks.
    lists: Vec<(usize, String, bool, String)>,
    /// Pictures at a side of the text that follows.
    beside: String,
}

impl Writer<'_, '_> {
    fn next(&mut self) -> u32 {
        self.number += 1;
        self.number
    }

    fn run(&mut self, run: &Run, link: Option<&str>) -> String {
        let looks = looks(&run.look);
        if run.text == "\n" {
            return format!("<w:r><w:rPr>{looks}</w:rPr><w:br/></w:r>");
        }
        let text = escaped(&run.text);
        let text =
            format!("<w:r><w:rPr>{looks}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>");
        match run.look.link.as_deref().or(link) {
            Some(address) => {
                let id = self.needs.link(address);
                format!("<w:hyperlink r:id=\"{id}\">{text}</w:hyperlink>")
            }
            None => text,
        }
    }

    fn text(&mut self, text: &Text, above: f64, link: Option<&str>) -> String {
        let look = &text.look;
        let own = font(look.font, look.bold, look.italic);
        let mut start = String::new();
        if text.keeps {
            start += "<w:keepNext/><w:keepLines/>";
        }
        let mut hanging = 0;
        if let Some(mark) = &text.mark {
            let known = self.lists.iter().position(|(list, ..)| *list == mark.list);
            let number = known.unwrap_or_else(|| {
                let first = (mark.list, mark.text.clone(), mark.is_number, looks(look));
                self.lists.push(first);
                self.lists.len() - 1
            });
            start += &format!(
                "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{}\"/></w:numPr>",
                number + 1
            );
            hanging = twips(own.width(&mark.text, look.size) + 0.5 * look.size);
        }
        // Word counts in lines of the font.
        let line = (240.0 * text.line / own.line()).round().max(1.0);
        let (left, right) = (twips(text.margin.left), twips(text.margin.right));
        let runs: String = text.runs.iter().map(|run| self.run(run, link)).collect();
        let beside = std::mem::take(&mut self.beside);
        format!(
            "<w:p><w:pPr>{start}<w:spacing w:before=\"{}\" w:after=\"0\" w:line=\"{line}\" \
             w:lineRule=\"auto\"/><w:ind w:left=\"{left}\" w:right=\"{right}\" \
             w:hanging=\"{hanging}\"/>{}<w:rPr>{}</w:rPr></w:pPr>{beside}{runs}</w:p>",
            twips(above),
            aligned(text.align),
            looks(look)
        )
    }

    /// The id of a picture and its size in this room.
    fn source(&mut self, p: &Picture, room: f64) -> Option<(Source, u32, u32)> {
        let package = &mut self.package;
        let name = self
            .media
            .name(package, "word", self.filled, &p.image, p.colour)?;
        let id = self.needs.part("image", &format!("media/{name}"));
        let (width, height) = size_of(p, room);
        Some((
            Source::Inside(id),
            units(width).max(1),
            units(height).max(1),
        ))
    }

    fn about(&mut self, number: u32, p: &Picture, link: Option<&str>) -> String {
        let link = p.link.as_deref().or(link);
        let link = link.map(|address| self.needs.link(address));
        let alt = if p.image == Image::Code && p.alt.is_empty() {
            "QR code"
        } else {
            &p.alt
        };
        about(number, alt, link.as_deref())
    }

    fn picture(&mut self, p: &Picture, above: f64, room: f64, link: Option<&str>) -> String {
        let room = room - p.margin.left - p.margin.right;
        let Some((source, width, height)) = self.source(p, room.max(1.0)) else {
            return String::new();
        };
        let number = self.next();
        let about = self.about(number, p, link);
        let picture = inline(&source, number, &about, width, height);
        let beside = std::mem::take(&mut self.beside);
        format!(
            "<w:p><w:pPr><w:spacing w:before=\"{}\" w:after=\"0\" w:line=\"240\" \
             w:lineRule=\"auto\"/><w:ind w:left=\"{}\" w:right=\"{}\"/>{}</w:pPr>{beside}{picture}\
             </w:p>",
            twips(above),
            twips(p.margin.left),
            twips(p.margin.right),
            aligned(p.align)
        )
    }

    fn rule(&mut self, r: &Rule, above: f64, room: f64) -> String {
        let room = (room - r.margin.left - r.margin.right).max(1.0);
        let width = r.width.map_or(room, |width| width.of(room).min(room));
        let (before, after) = match r.align {
            Align::Left | Align::Both => (0.0, room - width),
            Align::Centre => ((room - width) / 2.0, (room - width) / 2.0),
            Align::Right => (room - width, 0.0),
        };
        let beside = std::mem::take(&mut self.beside);
        format!(
            "<w:p><w:pPr><w:pBdr>{}</w:pBdr><w:spacing w:before=\"{}\" w:after=\"0\" \
             w:line=\"20\" w:lineRule=\"exact\"/><w:ind w:left=\"{}\" w:right=\"{}\"/>\
             <w:rPr><w:sz w:val=\"2\"/></w:rPr></w:pPr>{beside}</w:p>",
            border("top", &r.edge),
            twips(above),
            twips(r.margin.left + before),
            twips(r.margin.right + after)
        )
    }

    // ---- what stands beside the text ----

    /// Puts a graphic somewhere on the page. `space` is that between it and the text.
    fn anchor(
        &mut self,
        stands: &Stands,
        size: (u32, u32),
        inner: &str,
        space: [f64; 4],
    ) -> String {
        let at = |axis: &str, from: &str, what: String| {
            format!("<wp:position{axis} relativeFrom=\"{from}\">{what}</wp:position{axis}>")
        };
        let offset = |units: u32| format!("<wp:posOffset>{units}</wp:posOffset>");
        let side = |side: &str| format!("<wp:align>{side}</wp:align>");
        let (x, y, wrap) = match stands {
            Stands::Left | Stands::Right => {
                let word = if matches!(stands, Stands::Left) {
                    "left"
                } else {
                    "right"
                };
                (
                    at("H", "column", side(word)),
                    at("V", "paragraph", offset(0)),
                    "<wp:wrapSquare wrapText=\"bothSides\"/>",
                )
            }
            Stands::Free(x, y) => (
                at("H", "page", offset(*x)),
                at("V", "page", offset(*y)),
                "<wp:wrapNone/>",
            ),
        };
        let (width, height) = size;
        let [top, right, bottom, left] = space.map(units);
        let height_in_order = 251_658_240 + self.number;
        format!(
            "<wp:anchor xmlns:wp=\"{PLACED}\" xmlns:r=\"{RELATED}\" distT=\"{top}\" \
             distB=\"{bottom}\" distL=\"{left}\" distR=\"{right}\" simplePos=\"0\" \
             relativeHeight=\"{height_in_order}\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" \
             allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/>{x}{y}<wp:extent cx=\"{width}\" \
             cy=\"{height}\"/><wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>{wrap}{inner}\
             </wp:anchor>"
        )
    }

    fn placed_picture(&mut self, p: &Picture, stands: &Stands, room: f64) -> String {
        let Some((source, width, height)) = self.source(p, room) else {
            return String::new();
        };
        let number = self.next();
        let about = self.about(number, p, None);
        let graphic = graphic(&source, number, width, height);
        let inner = format!("{about}<wp:cNvGraphicFramePr/>{graphic}");
        let m = &p.margin;
        let space = [m.top, m.right, m.bottom, m.left];
        let anchor = self.anchor(stands, (width, height), &inner, space);
        format!("<w:r><w:drawing>{anchor}</w:drawing></w:r>")
    }

    /// Anything else stands in a box that nobody sees. Word calls a file damaged when such a box
    /// has another one in it.
    fn placed(&mut self, block: &Block, stands: &Stands, room: f64) -> String {
        let (block, space) = match block {
            Block::Picture(p) => return self.placed_picture(p, stands, room),
            Block::Group(g) => {
                let space = [g.margin.top, g.margin.right, g.margin.bottom, g.margin.left];
                let mut g = g.clone();
                g.margin = Default::default();
                (Block::Group(g), space)
            }
            block => (block.clone(), [0.0; 4]),
        };
        let own = width_in(&block, room - space[1] - space[3]);
        let block = match block {
            Block::Group(g) => Block::Group(without_sides(&g, own)),
            block => block,
        };
        let blocks = std::slice::from_ref(&block);
        let height = height_of(blocks, own) + 4.0;
        // Text without anything around it needs no table.
        let blocks = match &block {
            Block::Group(g) if is_only_text(g) => &g.rows[0].cells[0].blocks,
            _ => blocks,
        };
        let outside = std::mem::take(&mut self.beside);
        let inside = self.blocks(blocks, own, None, true);
        self.beside = outside;
        let number = self.next();
        let about = about(number, "", None);
        let (width, height) = (units(own + 1.0), units(height));
        let inner = format!(
            "{about}<wp:cNvGraphicFramePr/><a:graphic xmlns:a=\"{DRAWING}\"><a:graphicData \
             uri=\"{SHAPE}\"><wps:wsp><wps:cNvSpPr txBox=\"1\"/><wps:spPr><a:xfrm><a:off x=\"0\" \
             y=\"0\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm><a:prstGeom prst=\"rect\">\
             <a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr><wps:txbx>\
             <w:txbxContent>{inside}</w:txbxContent></wps:txbx><wps:bodyPr wrap=\"square\" \
             lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" anchor=\"t\"><a:noAutofit/></wps:bodyPr>\
             </wps:wsp></a:graphicData></a:graphic>"
        );
        let anchor = self.anchor(stands, (width, height), &inner, space);
        format!(
            "<w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing>{anchor}</w:drawing>\
             </mc:Choice></mc:AlternateContent></w:r>"
        )
    }

    // ---- boxes and tables ----

    fn cell(
        &mut self,
        g: &Group,
        cell: &Cell,
        width: f64,
        link: Option<&str>,
        grows: bool,
    ) -> String {
        let wraps = if grows { "<w:noWrap/>" } else { "" };
        let [top, right, bottom, left] = &cell.frame.edges;
        let edges = [
            ("top", top),
            ("left", left),
            ("bottom", bottom),
            ("right", right),
        ];
        let edges: String = edges.map(|(side, edge)| border(side, edge)).concat();
        let fill = cell.frame.fill.map(|colour| {
            let colour = colour.hex();
            format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{colour}\"/>")
        });
        let p = &cell.padding;
        let space =
            |side: &str, wide: f64| format!("<w:{side} w:w=\"{}\" w:type=\"dxa\"/>", twips(wide));
        let margins = [
            space("top", p.top),
            space("left", p.left),
            space("bottom", p.bottom),
            space("right", p.right),
        ]
        .concat();
        let upright = match cell.upright {
            Upright::Top => "",
            Upright::Middle => "<w:vAlign w:val=\"center\"/>",
            Upright::Bottom => "<w:vAlign w:val=\"bottom\"/>",
        };
        let span = if cell.span > 1 {
            // Between two columns there may be an empty one.
            let count = if g.gap > 0.0 {
                2 * cell.span - 1
            } else {
                cell.span
            };
            format!("<w:gridSpan w:val=\"{count}\"/>")
        } else {
            String::new()
        };
        let outside = std::mem::take(&mut self.beside);
        let inside = self.blocks(&cell.blocks, width - p.left - p.right, link, true);
        self.beside = outside;
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/>{span}<w:tcBorders>{edges}\
             </w:tcBorders>{}{wraps}<w:tcMar>{margins}</w:tcMar>{upright}</w:tcPr>{inside}\
             </w:tc>",
            twips(width),
            fill.unwrap_or_default()
        )
    }

    fn group(&mut self, g: &Group, room: f64, link: Option<&str>) -> String {
        let (x, width) = place_of(g, 0.0, room);
        let columns = columns(g, width);
        let link = g.link.as_deref().or(link);
        let has_gap = g.gap > 0.0;
        let grows = g.shrinks && g.columns.len() == 1 && width + 1.0 < room;
        let mut grid = String::new();
        for (n, column) in columns.iter().enumerate() {
            if has_gap && n > 0 {
                grid += &format!("<w:gridCol w:w=\"{}\"/>", twips(g.gap));
            }
            grid += &format!("<w:gridCol w:w=\"{}\"/>", twips(*column));
        }
        let mut rows = String::new();
        for row in &g.rows {
            let height = match row.height {
                height if height > 0.0 => {
                    format!(
                        "<w:trHeight w:val=\"{}\" w:hRule=\"atLeast\"/>",
                        twips(height)
                    )
                }
                _ => String::new(),
            };
            let mut cells = String::new();
            let mut at = 0;
            for (n, cell) in row.cells.iter().enumerate() {
                if has_gap && n > 0 {
                    cells += &format!(
                        "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"dxa\"/></w:tcPr>{}</w:tc>",
                        twips(g.gap),
                        spacer(1.0, "", "")
                    );
                }
                let to = (at + cell.span).min(columns.len());
                let own = &columns[at.min(to)..to];
                let width = own.iter().sum::<f64>() + g.gap * (own.len().max(1) - 1) as f64;
                cells += &self.cell(g, cell, width, link, grows);
                at = to;
            }
            // A row that is longer than a page has to go on on the next one.
            let long = row.cells.iter().map(|cell| height_of(&cell.blocks, 200.0));
            let whole = if long.fold(0.0, f64::max) < 400.0 {
                "<w:cantSplit/>"
            } else {
                ""
            };
            rows += &format!("<w:tr><w:trPr>{whole}{height}</w:trPr>{cells}</w:tr>");
        }
        let stands = match g.align {
            Align::Centre if width < room => "<w:jc w:val=\"center\"/>".to_string(),
            Align::Right if width < room && g.margin.right == 0.0 => {
                "<w:jc w:val=\"right\"/>".to_string()
            }
            _ => format!("<w:tblInd w:w=\"{}\" w:type=\"dxa\"/>", twips(x)),
        };
        // A button becomes wider when another font has wider letters.
        let layout = if grows { "autofit" } else { "fixed" };
        format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"{}\" w:type=\"dxa\"/>{stands}<w:tblLayout \
             w:type=\"{layout}\"/><w:tblCellMar><w:top w:w=\"0\" \
             w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/><w:bottom w:w=\"0\" \
             w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr>\
             <w:tblGrid>{grid}</w:tblGrid>{rows}</w:tbl>",
            twips(width)
        )
    }

    /// Blocks below each other. In a cell and in a box, a paragraph has to be the last one.
    fn blocks(&mut self, blocks: &[Block], room: f64, link: Option<&str>, ends: bool) -> String {
        let mut xml = String::new();
        let (mut gap, mut after_table) = (0.0, false);
        for block in blocks {
            let margin = match block {
                Block::Side(inner, is_left) => {
                    let stands = if *is_left {
                        Stands::Left
                    } else {
                        Stands::Right
                    };
                    let beside = self.placed(inner, &stands, room);
                    self.beside += &beside;
                    continue;
                }
                Block::Text(b) => &b.margin,
                Block::Picture(b) => &b.margin,
                Block::Rule(b) => &b.margin,
                Block::Group(b) => &b.margin,
            };
            let above = margin.top.max(gap);
            gap = margin.bottom;
            let is_table = matches!(block, Block::Group(_));
            xml += &match block {
                Block::Text(text) => self.text(text, above, link),
                Block::Picture(p) => self.picture(p, above, room, link),
                Block::Rule(rule) => self.rule(rule, above, room),
                Block::Group(g) => {
                    // Two tables without anything between them would become one.
                    let beside = std::mem::take(&mut self.beside);
                    let needs = above > 0.0 || after_table || !beside.is_empty();
                    let apart = if needs {
                        spacer(above, &beside, "")
                    } else {
                        String::new()
                    };
                    apart + &self.group(g, room, link)
                }
                Block::Side(..) => String::new(),
            };
            after_table = is_table;
        }
        let beside = std::mem::take(&mut self.beside);
        if !beside.is_empty() || ends && (after_table || xml.is_empty()) || gap > 0.0 {
            xml += &spacer(gap, &beside, "");
        }
        xml
    }

    // ---- everything ----

    fn body(&mut self) -> String {
        let id = self.needs.web("image", &self.filled.teller);
        let mut body = teller(&id);
        let (width, height) = size(self.filled.paper);
        let room = width - 2.0 * margin(self.filled.paper);
        let filled = self.filled;
        for (n, page) in filled.pages.iter().enumerate() {
            let mut free = String::new();
            for one in &page.free {
                let (x, y) = (one.x.of(width), one.y.of(height));
                let stands = Stands::Free(units(x), units(y));
                free += &self.placed(&one.block, &stands, (width - x).max(1.0));
            }
            let turns = if n > 0 { "<w:pageBreakBefore/>" } else { "" };
            if n > 0 || !free.is_empty() {
                body += &spacer(1.0, &free, turns);
            }
            body += &self.blocks(&page.blocks, room, None, false);
        }
        body
    }

    /// The points and numbers of every list.
    fn numbering(&self) -> String {
        let mut kinds = String::new();
        let mut lists = String::new();
        for (n, (_, first, is_number, looks)) in self.lists.iter().enumerate() {
            let start = first
                .trim_end_matches('.')
                .parse::<i64>()
                .unwrap_or(1)
                .max(0);
            let (kind, shown) = if *is_number {
                ("decimal", "%1.")
            } else {
                ("bullet", "•")
            };
            kinds += &format!(
                "<w:abstractNum w:abstractNumId=\"{n}\"><w:multiLevelType \
                 w:val=\"singleLevel\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"{start}\"/><w:numFmt \
                 w:val=\"{kind}\"/><w:lvlText w:val=\"{shown}\"/><w:lvlJc w:val=\"left\"/><w:rPr>\
                 {looks}</w:rPr></w:lvl></w:abstractNum>"
            );
            lists += &format!(
                "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{n}\"/></w:num>",
                n + 1
            );
        }
        format!("{HEAD}<w:numbering xmlns:w=\"{WORD}\">{kinds}{lists}</w:numbering>")
    }
}

/// Whether nothing but text would be seen of it.
fn is_only_text(g: &Group) -> bool {
    let [row] = g.rows.as_slice() else {
        return false;
    };
    let [cell] = row.cells.as_slice() else {
        return false;
    };
    g.link.is_none() && !cell.frame.is_seen() && cell.padding == Default::default()
}

pub fn write(filled: &Filled<'_>) -> Result<Vec<u8>, ApiError> {
    let mut needs = Relations::default();
    needs.part("styles", "styles.xml");
    needs.part("settings", "settings.xml");
    let mut writer = Writer {
        filled,
        package: Package::default(),
        needs,
        media: Media::default(),
        number: 1,
        lists: Vec::new(),
        beside: String::new(),
    };
    let body = writer.body();
    if !writer.lists.is_empty() {
        writer.needs.part("numbering", "numbering.xml");
    }
    let (width, height) = size(filled.paper);
    let edge = twips(margin(filled.paper));
    let paper = filled.background();
    let paper = match paper == WHITE {
        true => String::new(),
        false => format!("<w:background w:color=\"{}\"/>", Colour::hex(paper)),
    };
    let sideways = if width > height {
        " w:orient=\"landscape\""
    } else {
        ""
    };
    let document = format!(
        "{HEAD}<w:document xmlns:w=\"{WORD}\" xmlns:r=\"{RELATED}\" xmlns:wp=\"{PLACED}\" \
         xmlns:mc=\"{CHOICE}\" xmlns:wps=\"{SHAPE}\">{paper}<w:body>{body}<w:sectPr><w:pgSz \
         w:w=\"{}\" w:h=\"{}\"{sideways}/><w:pgMar w:top=\"{edge}\" w:right=\"{edge}\" \
         w:bottom=\"{edge}\" w:left=\"{edge}\" w:header=\"0\" w:footer=\"0\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>",
        twips(width),
        twips(height)
    );
    let numbering = writer.numbering();
    let has_lists = !writer.lists.is_empty();
    let mut package = writer.package;
    let main = format!("{KIND}.document.main");
    package.add("word/document.xml", &main, document);
    let needs = writer.needs.xml().into_bytes();
    package.file("word/_rels/document.xml.rels", needs);
    package.add("word/styles.xml", &format!("{KIND}.styles"), styles(filled));
    let settings = format!(
        "{HEAD}<w:settings xmlns:w=\"{WORD}\"><w:displayBackgroundShape/><w:compat>\
         <w:compatSetting w:name=\"compatibilityMode\" \
         w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat></w:settings>"
    );
    package.add("word/settings.xml", &format!("{KIND}.settings"), settings);
    if has_lists {
        let kind = format!("{KIND}.numbering");
        package.add("word/numbering.xml", &kind, numbering);
    }
    package.finish("word/document.xml", filled)
}

fn styles(filled: &Filled<'_>) -> String {
    let (font, size) = (name(filled.paper.font), (filled.paper.text * 2.0).round());
    format!(
        "{HEAD}<w:styles xmlns:w=\"{WORD}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts \
         w:ascii=\"{font}\" w:hAnsi=\"{font}\" w:eastAsia=\"{font}\" w:cs=\"{font}\"/>\
         <w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr></w:rPrDefault><w:pPrDefault>\
         <w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\">\
         <w:name w:val=\"Default Paragraph Font\"/><w:uiPriority w:val=\"1\"/>\
         <w:semiHidden/></w:style></w:styles>"
    )
}
