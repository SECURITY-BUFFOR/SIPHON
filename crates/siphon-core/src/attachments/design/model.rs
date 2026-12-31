//! A design as pages with paragraphs, pictures and tables, for one person.

use std::collections::BTreeMap;

use siphon_db::emails::{Paper, PaperFont};
use siphon_protocol::text;

use super::super::picture::{self, Picture as Data};
use super::style::{Colour, Edge, LINK, Length, Line, Style, WHITE, points};
use super::tree::{Child, Node};

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub font: PaperFont,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub colour: Colour,
    /// The colour behind the letters.
    pub marked: Option<Colour>,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// `\n` begins the next line.
    pub text: String,
    pub look: Look,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Centre,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// What stands in front of a point of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub text: String,
    pub is_number: bool,
    /// Counts the lists of a file.
    pub list: usize,
}

#[derive(Clone, Debug)]
pub struct Text {
    pub runs: Vec<Run>,
    /// Of its lines, also of empty ones.
    pub look: Look,
    pub align: Align,
    /// How high a line is, as often as its text.
    pub line: f64,
    pub margin: Sides,
    pub mark: Option<Mark>,
    /// A heading stays with what follows.
    pub keeps: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Image {
    Code,
    Logo,
    /// The path of a file.
    File(String),
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub image: Image,
    pub width: Option<Length>,
    pub height: Option<f64>,
    /// How high it is for its width.
    pub ratio: f64,
    /// How wide it is when nobody says anything.
    pub natural: f64,
    /// Of the squares of a QR code.
    pub colour: Colour,
    pub alt: String,
    pub link: Option<String>,
    pub align: Align,
    pub margin: Sides,
}

/// A line from the left to the right.
#[derive(Clone, Debug)]
pub struct Rule {
    pub edge: Edge,
    pub width: Option<Length>,
    pub align: Align,
    pub margin: Sides,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub fill: Option<Colour>,
    pub edges: [Edge; 4],
    pub radius: f64,
}

impl Frame {
    pub const NONE: Self = Self {
        fill: None,
        edges: [Edge::NONE; 4],
        radius: 0.0,
    };

    pub fn is_seen(&self) -> bool {
        self.fill.is_some() || self.edges.iter().any(Edge::is_seen)
    }

    /// Whether all its lines are the same.
    pub fn is_even(&self) -> bool {
        self.edges.iter().all(|edge| *edge == self.edges[0])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Upright {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub span: usize,
    pub frame: Frame,
    pub padding: Sides,
    pub upright: Upright,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// It is at least so high.
    pub height: f64,
}

/// How wide a column is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Share {
    Fixed(Length),
    /// So many parts of what is left.
    Rest(f64),
}

/// A box, a button, columns or a table: rows with cells.
#[derive(Clone, Debug)]
pub struct Group {
    pub columns: Vec<Share>,
    pub gap: f64,
    pub rows: Vec<Row>,
    pub width: Option<Length>,
    /// It is as wide as what is in it.
    pub shrinks: bool,
    pub align: Align,
    pub margin: Sides,
    /// All of it leads there.
    pub link: Option<String>,
    /// It is a table: cells side by side share the line between them.
    pub joined: bool,
}

impl Group {
    /// One row with a cell for each of these.
    pub fn side_by_side(columns: Vec<Share>, cells: [Vec<Block>; 2]) -> Self {
        let cells = cells.into_iter().map(|blocks| Cell {
            span: 1,
            frame: Frame::NONE,
            padding: Sides::default(),
            upright: Upright::Top,
            blocks,
        });
        let row = Row {
            cells: cells.collect(),
            height: 0.0,
        };
        Self {
            columns,
            rows: vec![row],
            shrinks: false,
            ..one_cell(Vec::new())
        }
    }
}

#[derive(Clone, Debug)]
pub enum Block {
    Text(Text),
    Picture(Picture),
    Rule(Rule),
    Group(Group),
    /// It stands at one side, and the text that follows beside it.
    Side(Box<Block>, bool),
}

/// Something that stands at a place of its own, from the upper left corner of the page.
#[derive(Clone, Debug)]
pub struct Free {
    pub x: Length,
    pub y: Length,
    pub block: Block,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub free: Vec<Free>,
}

/// A picture that somebody uploaded.
#[derive(Clone, Debug)]
pub struct Stored {
    pub data: Vec<u8>,
    pub is_png: bool,
    pub width: u32,
    pub height: u32,
}

impl Stored {
    pub fn of(data: &[u8]) -> Option<Self> {
        let Data {
            is_png,
            width,
            height,
            ..
        } = picture::read(data).filter(|found| !found.is_too_large())?;
        Some(Self {
            data: data.to_vec(),
            is_png,
            width,
            height,
        })
    }
}

/// The pictures of a design, without its QR code.
#[derive(Clone, Debug, Default)]
pub struct Pictures {
    pub files: BTreeMap<String, Stored>,
    pub logo: Option<Stored>,
}

impl Pictures {
    pub fn get(&self, image: &Image) -> Option<&Stored> {
        match image {
            Image::Code => None,
            Image::Logo => self.logo.as_ref(),
            Image::File(path) => self.files.get(path),
        }
    }
}

/// What a design does not say itself.
pub struct Filling<'a> {
    /// Puts in every placeholder but the link.
    pub text: &'a dyn Fn(&str) -> String,
    pub link: &'a str,
    /// The name and the colour of the company.
    pub company: &'a str,
    pub colour: &'a str,
    pub pictures: &'a Pictures,
}

/// How an element looks when it says nothing: how large its text is, whether that is bold, how
/// high its lines are, and the space above and below it, all for the size of the text.
pub const TAGS: [(&str, f64, bool, f64, f64, f64); 11] = [
    ("p", 1.0, false, LINE, 0.0, 0.7),
    ("h1", 1.8, true, 1.2, 0.0, 0.5),
    ("h2", 1.4, true, 1.25, 0.6, 0.4),
    ("h3", 1.15, true, 1.3, 0.6, 0.4),
    ("h4", 1.0, true, 1.3, 0.6, 0.4),
    ("ul", 1.0, false, LINE, 0.0, 0.7),
    ("ol", 1.0, false, LINE, 0.0, 0.7),
    ("li", 1.0, false, LINE, 0.0, 0.2),
    ("table", 1.0, false, LINE, 0.0, 0.9),
    ("img", 1.0, false, LINE, 0.0, 0.7),
    ("hr", 1.0, false, LINE, 0.8, 0.8),
];
/// How high a line is, as often as its text.
pub const LINE: f64 = 1.35;
/// How far a list stands in from the left, for the size of its text.
pub const INDENT: f64 = 1.8;
/// The space in a cell of a table, up and down and to the sides.
pub const CELL: (f64, f64) = (0.3, 0.55);
/// Of the lines of tables and others that nobody chose.
pub const PALE: &str = "#c9ced6";
/// How wide a QR code and a logo are, in points.
pub const CODE_WIDTH: f64 = 113.4;

/// What an element takes from what is around it.
#[derive(Clone, Debug)]
struct Around {
    look: Look,
    align: Align,
    line: f64,
    /// How far everything stands in from the left.
    indent: f64,
    /// It is a heading.
    keeps: bool,
}

enum Piece {
    Run(Run),
    Block(Block),
}

pub struct Builder<'a> {
    filling: &'a Filling<'a>,
    free: Vec<Free>,
    lists: usize,
}

pub fn build(tree: &Node, paper: &Paper, filling: &Filling<'_>) -> Vec<Page> {
    let mut builder = Builder {
        filling,
        free: Vec::new(),
        lists: 0,
    };
    let around = Around {
        look: Look {
            font: paper.font,
            size: paper.text,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            colour: Colour::read(&paper.ink).unwrap_or(Colour::read("#1f2933").unwrap_or(LINK)),
            marked: None,
            link: None,
        },
        align: Align::Left,
        line: LINE,
        indent: 0.0,
        keeps: false,
    };
    let sheets = sheets(tree).into_iter();
    let pages = sheets.map(|sheet| {
        let blocks = builder.inside(&sheet.children, &around);
        let free = std::mem::take(&mut builder.free);
        Page { blocks, free }
    });
    pages.collect()
}

/// What stands on one page.
#[derive(Default)]
pub struct Sheet<'t> {
    /// `None` when nobody said that this is a page.
    pub section: Option<&'t Node>,
    pub children: Vec<&'t Child>,
}

/// Each section is a page. What stands beside them is on a page of its own. There is always one.
pub fn sheets(tree: &Node) -> Vec<Sheet<'_>> {
    let mut sheets = Vec::new();
    find_sheets(tree, &mut sheets);
    if sheets.is_empty() {
        sheets.push(Sheet::default());
    }
    sheets
}

fn find_sheets<'t>(node: &'t Node, sheets: &mut Vec<Sheet<'t>>) {
    fn end<'t>(loose: &mut Vec<&'t Child>, sheets: &mut Vec<Sheet<'t>>) {
        let children = std::mem::take(loose);
        let is_seen = |child: &&Child| match child {
            Child::Text(text) => !text.trim().is_empty(),
            Child::Node(node) => node.tag != "head",
        };
        if children.iter().any(is_seen) {
            let section = None;
            sheets.push(Sheet { section, children });
        }
    }
    let mut loose = Vec::new();
    for child in &node.children {
        match child {
            Child::Node(inner) if inner.tag == "section" => {
                end(&mut loose, sheets);
                sheets.push(Sheet {
                    section: Some(inner),
                    children: inner.children.iter().collect(),
                });
            }
            Child::Node(inner) if ["html", "body"].contains(&inner.tag.as_str()) => {
                end(&mut loose, sheets);
                find_sheets(inner, sheets);
            }
            other => loose.push(other),
        }
    }
    end(&mut loose, sheets);
}

const HEADINGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
/// Elements in a line of text.
const INLINE: [&str; 13] = [
    "a", "b", "strong", "i", "em", "u", "s", "span", "br", "img", "small", "font", "wbr",
];

/// The text of the first heading.
pub fn title(pages: &[Page]) -> String {
    fn text(block: &Block) -> Option<String> {
        match block {
            Block::Text(t) if t.keeps => {
                let all: String = t.runs.iter().map(|r| r.text.as_str()).collect();
                let all = all.replace('\n', " ");
                (!all.trim().is_empty()).then(|| all.trim().to_string())
            }
            Block::Group(g) if g.link.is_none() => {
                let cells = g.rows.iter().flat_map(|row| &row.cells);
                cells.flat_map(|cell| &cell.blocks).find_map(text)
            }
            _ => None,
        }
    }
    let blocks = pages.iter().flat_map(|page| &page.blocks);
    let found = blocks.into_iter().find_map(text);
    found.unwrap_or_default().chars().take(200).collect()
}

impl Builder<'_> {
    fn style(&self, node: &Node) -> Style {
        let text = node.attribute("style");
        Style::of(&text::fill_plain(text, |name| match name {
            "company.colour" => Some(self.filling.colour.to_string()),
            _ => None,
        }))
    }

    // ---- text ----

    /// The look of an element in this one.
    fn look(&self, look: &Look, style: &Style) -> Look {
        let mut now = look.clone();
        if let Some(font) = style.font() {
            now.font = font;
        }
        if let Some(size) = Length::read(style.get("font-size"), look.size) {
            now.size = size.of(look.size).clamp(4.0, 300.0);
        }
        match style.get("font-weight") {
            "" => {}
            "bold" | "bolder" => now.bold = true,
            weight => now.bold = weight.parse::<u32>().is_ok_and(|w| w >= 600),
        }
        match style.get("font-style") {
            "" => {}
            slanted => now.italic = slanted == "italic" || slanted == "oblique",
        }
        match style.get("text-decoration-line") {
            "" => {}
            line => {
                now.underline = line.contains("underline");
                now.strike = line.contains("line-through");
            }
        }
        if let Some(colour) = style.colour("color") {
            now.colour = colour;
        }
        now
    }

    /// What everything in this element takes from it.
    fn within(&self, around: &Around, style: &Style) -> Around {
        let look = self.look(&around.look, style);
        let align = match style.get("text-align") {
            "left" | "start" => Align::Left,
            "center" => Align::Centre,
            "right" | "end" => Align::Right,
            "justify" => Align::Both,
            _ => around.align,
        };
        let line = style.get("line-height");
        let line = match line.parse::<f64>() {
            Ok(times) if times > 0.0 => times,
            _ => match Length::read(line, look.size) {
                Some(Length::Points(high)) if high > 0.0 => high / look.size,
                Some(Length::Part(part)) if part > 0.0 => part,
                _ => around.line,
            },
        };
        Around {
            look,
            align,
            line: line.clamp(0.5, 5.0),
            indent: 0.0,
            keeps: around.keeps,
        }
    }

    fn text(&self, text: &str, look: &Look, to: &mut Vec<Piece>) {
        let mut add = |text: String, look: Look| {
            if !text.is_empty() {
                to.push(Piece::Run(Run { text, look }));
            }
        };
        let mut from = 0;
        for (place, name) in text::placeholders(text) {
            if name == text::LINK {
                add(
                    seen(&(self.filling.text)(&text[from..place.start])),
                    look.clone(),
                );
                let mut own = look.clone();
                if own.link.is_none() {
                    own.link = Some(self.filling.link.into());
                    (own.colour, own.underline) = (LINK, true);
                }
                add(self.filling.link.into(), own);
                from = place.end;
            }
        }
        add(seen(&(self.filling.text)(&text[from..])), look.clone());
    }

    /// Where a link leads, or `None` if it leads nowhere.
    fn address(&self, node: &Node) -> Option<String> {
        let address = text::fill_plain(node.attribute("href"), |name| match name {
            text::LINK => Some(self.filling.link.into()),
            _ => None,
        });
        let address = (self.filling.text)(&address).trim().to_string();
        super::is_address(&address).then_some(address)
    }

    /// What stands in a line of text. A link with a frame is a button when it stands `alone`.
    fn inline(&mut self, node: &Node, around: &Around, alone: bool, to: &mut Vec<Piece>) {
        let style = self.style(node);
        if style.get("display") == "none" {
            return;
        }
        let mut inner = around.clone();
        match node.tag.as_str() {
            "br" => {
                let look = around.look.clone();
                to.push(Piece::Run(Run {
                    text: "\n".into(),
                    look,
                }));
                return;
            }
            "img" => {
                if let Some(block) = self.picture(node, around, &style) {
                    to.push(Piece::Block(block));
                }
                return;
            }
            "b" | "strong" => inner.look.bold = true,
            "i" | "em" => inner.look.italic = true,
            "u" => inner.look.underline = true,
            "s" => inner.look.strike = true,
            "small" => inner.look.size *= 0.85,
            "a" => {
                if let Some(address) = self.address(node) {
                    inner.look.link = Some(address);
                    (inner.look.colour, inner.look.underline) = (LINK, true);
                }
                if alone && (frame(&style, &around.look).is_seen() || has_padding(&style)) {
                    if let Some(block) = self.button(node, &inner, &style) {
                        to.push(Piece::Block(block));
                    }
                    return;
                }
            }
            _ => {}
        }
        inner.look = self.look(&inner.look, &style);
        if let Some(colour) = style.colour("background-color") {
            inner.look.marked = Some(colour);
        }
        for child in &node.children {
            match child {
                Child::Text(text) => self.text(text, &inner.look, to),
                Child::Node(node) => self.inline(node, &inner, false, to),
            }
        }
    }

    fn button(&mut self, node: &Node, around: &Around, style: &Style) -> Option<Block> {
        let frame = frame(style, &around.look);
        let mut inner = around.clone();
        if let Some(fill) = frame.fill {
            inner.look.colour = fill.text();
        }
        inner = self.within(&inner, style);
        let link = inner.look.link.take();
        inner.align = match style.get("text-align") {
            "left" => Align::Left,
            "right" => Align::Right,
            _ => Align::Centre,
        };
        let mut pieces = Vec::new();
        for child in &node.children {
            match child {
                Child::Text(text) => self.text(text, &inner.look, &mut pieces),
                Child::Node(node) => self.inline(node, &inner, false, &mut pieces),
            }
        }
        let blocks = paragraphs(pieces, &inner, Sides::default());
        if blocks.is_empty() {
            return None;
        }
        let (margin, align) = place(style, around);
        let width = Length::read(style.get("width"), inner.look.size);
        let block = Block::Group(Group {
            columns: vec![Share::Rest(1.0)],
            gap: 0.0,
            rows: vec![Row {
                cells: vec![Cell {
                    span: 1,
                    frame,
                    padding: padding(style, &inner.look, (0.0, 0.0)),
                    upright: Upright::Middle,
                    blocks,
                }],
                height: points(style.get("height"), inner.look.size).unwrap_or(0.0),
            }],
            shrinks: width.is_none(),
            width,
            align: align.unwrap_or(around.align),
            margin,
            link,
            joined: false,
        });
        self.placed(block, style, around)
    }

    // ---- pictures ----

    fn picture(&mut self, node: &Node, around: &Around, style: &Style) -> Option<Block> {
        let size = around.look.size;
        let source = node.attribute("src").trim();
        let of_attribute = |name: &str| {
            let number: Option<f64> = node.attribute(name).trim().parse().ok();
            number.map(|n| n * super::style::PX)
        };
        let width = Length::read(style.get("width"), size);
        let width = width.or_else(|| of_attribute("width").map(Length::Points));
        let height = points(style.get("height"), size).filter(|_| width.is_none());
        let height = height.or_else(|| of_attribute("height").filter(|_| width.is_none()));
        let (mut margin, align) = place(style, around);
        if !style.has("margin-bottom") {
            margin.bottom = 0.7 * size;
        }
        let align = align.unwrap_or(Align::Left);
        let image = if crate::pages::inspect::is_code(source) {
            Image::Code
        } else if super::is_logo(source) {
            Image::Logo
        } else {
            Image::File(crate::pages::address::file_path(source)?)
        };
        let known = self.filling.pictures.get(&image);
        let (ratio, natural) = match (&image, known) {
            (Image::Code, _) => (1.0, CODE_WIDTH),
            (_, Some(p)) => {
                let (w, h) = (f64::from(p.width), f64::from(p.height));
                let own = w * super::style::PX;
                (
                    h / w,
                    if image == Image::Logo {
                        own.min(CODE_WIDTH)
                    } else {
                        own
                    },
                )
            }
            (Image::Logo, None) => {
                let mut look = around.look.clone();
                look.bold = true;
                look.colour = Colour::read(self.filling.colour).unwrap_or(look.colour);
                let text = self.filling.company.to_string();
                let block = Block::Text(Text {
                    runs: vec![Run {
                        text,
                        look: look.clone(),
                    }],
                    look,
                    align,
                    line: around.line,
                    margin,
                    mark: None,
                    keeps: false,
                });
                return self.placed(block, style, around);
            }
            (Image::File(_), None) => return None,
        };
        let frame = frame(style, &around.look);
        let is_framed = frame.is_seen() || has_padding(style);
        let picture = Block::Picture(Picture {
            image,
            width,
            height,
            ratio,
            natural,
            colour: style.colour("color").unwrap_or(super::style::BLACK),
            alt: node.attribute("alt").trim().into(),
            link: around.look.link.clone(),
            align: if is_framed { Align::Left } else { align },
            margin: if is_framed { Sides::default() } else { margin },
        });
        let block = if is_framed {
            Block::Group(Group {
                columns: vec![Share::Rest(1.0)],
                gap: 0.0,
                rows: vec![Row {
                    cells: vec![Cell {
                        span: 1,
                        frame,
                        padding: padding(style, &around.look, (0.0, 0.0)),
                        upright: Upright::Top,
                        blocks: vec![picture],
                    }],
                    height: 0.0,
                }],
                width: None,
                shrinks: true,
                align,
                margin,
                link: None,
                joined: false,
            })
        } else {
            picture
        };
        self.placed(block, style, around)
    }

    /// Puts a block aside if it stands free on its page.
    fn placed(&mut self, block: Block, style: &Style, around: &Around) -> Option<Block> {
        if style.is_free() {
            let at = |name: &str| {
                Length::read(style.get(name), around.look.size).unwrap_or(Length::Points(0.0))
            };
            let (x, y) = (at("left"), at("top"));
            self.free.push(Free {
                x,
                y,
                block: without_margin(block),
            });
            return None;
        }
        Some(match style.get("float") {
            "left" => Block::Side(Box::new(block), true),
            "right" => Block::Side(Box::new(block), false),
            _ => block,
        })
    }

    // ---- blocks ----

    /// What stands in a box, a cell or on a page: without space above the first thing and below
    /// the last one, unless they ask for it.
    fn inside(&mut self, children: &[&Child], around: &Around) -> Vec<Block> {
        let mut blocks = self.flow(children, around);
        let nodes = children.iter().filter_map(|child| match child {
            Child::Node(node) => Some(node),
            Child::Text(_) => None,
        });
        let nodes: Vec<&Node> = nodes.collect();
        let asks = |node: Option<&&Node>, name: &str| node.is_some_and(|n| self.style(n).has(name));
        let above = asks(nodes.first(), "margin-top");
        let below = asks(nodes.last(), "margin-bottom");
        if !above && let Some(margin) = blocks.first_mut().and_then(margin_of) {
            margin.top = 0.0;
        }
        if !below && let Some(margin) = blocks.last_mut().and_then(margin_of) {
            margin.bottom = 0.0;
        }
        blocks
    }

    fn flow(&mut self, children: &[&Child], around: &Around) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut line: Vec<Piece> = Vec::new();
        let end = |line: &mut Vec<Piece>, blocks: &mut Vec<Block>| {
            let pieces = std::mem::take(line);
            let margin = Sides {
                left: around.indent,
                ..Sides::default()
            };
            blocks.extend(paragraphs(pieces, around, margin));
        };
        for child in children {
            match child {
                Child::Text(text) => {
                    let mut look = around.look.clone();
                    look.marked = None;
                    self.text(text, &look, &mut line);
                }
                Child::Node(node) if INLINE.contains(&node.tag.as_str()) => {
                    self.inline(node, around, true, &mut line);
                }
                Child::Node(node) => {
                    end(&mut line, &mut blocks);
                    self.block(node, around, &mut blocks);
                }
            }
        }
        end(&mut line, &mut blocks);
        blocks
    }

    fn block(&mut self, node: &Node, around: &Around, blocks: &mut Vec<Block>) {
        let style = self.style(node);
        if style.get("display") == "none" {
            return;
        }
        match node.tag.as_str() {
            "hr" => {
                let (mut margin, align) = place(&style, around);
                let size = around.look.size;
                for (name, side) in [
                    ("margin-top", &mut margin.top),
                    ("margin-bottom", &mut margin.bottom),
                ] {
                    if !style.has(name) {
                        *side = 0.8 * size;
                    }
                }
                let block = Block::Rule(Rule {
                    edge: rule(&style, size),
                    width: Length::read(style.get("width"), size),
                    align: align.unwrap_or_default(),
                    margin,
                });
                blocks.extend(self.placed(block, &style, around));
            }
            "ul" | "ol" if style.is_free() || style.has("float") => {
                let around = Around {
                    indent: 0.0,
                    ..around.clone()
                };
                let mut own = Vec::new();
                self.list(node, &around, &style, &mut own);
                if let Some(margin) = own.first_mut().and_then(margin_of) {
                    margin.top = 0.0;
                }
                if let Some(margin) = own.last_mut().and_then(margin_of) {
                    margin.bottom = 0.0;
                }
                let group = Group {
                    width: Length::read(style.get("width"), around.look.size),
                    ..one_cell(own)
                };
                blocks.extend(self.placed(Block::Group(group), &style, &around));
            }
            "ul" | "ol" => self.list(node, around, &style, blocks),
            "table" => blocks.extend(self.table(node, around, &style)),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" => {
                blocks.extend(self.paragraph(node, around, &style));
            }
            "head" | "style" | "script" | "title" => {}
            "div" | "blockquote" | "center" | "header" | "footer" | "main" | "article" => {
                blocks.extend(self.boxed(node, around, &style));
            }
            // Parts of a table or a list that stand alone, and whatever else.
            _ => {
                let children: Vec<&Child> = node.children.iter().collect();
                blocks.extend(self.flow(&children, around));
            }
        }
    }

    fn paragraph(&mut self, node: &Node, around: &Around, style: &Style) -> Vec<Block> {
        let tag = match node.tag.as_str() {
            "h5" | "h6" => "h4",
            "pre" => "p",
            tag => tag,
        };
        let known = TAGS.iter().find(|(name, ..)| *name == tag);
        let (_, size, bold, line, top, bottom) = known.copied().unwrap_or(TAGS[0]);
        let mut own = around.clone();
        own.look.size *= size;
        if HEADINGS.contains(&tag) {
            own.look.bold = bold;
            (own.line, own.keeps) = (line, true);
        }
        let inner = self.within(&own, style);
        let sizes = |factor: f64| factor * inner.look.size;
        let (mut margin, align) = place(style, around);
        if !style.has("margin-top") {
            margin.top = sizes(top);
        }
        if !style.has("margin-bottom") {
            margin.bottom = sizes(bottom);
        }
        let seen = node.children.iter().filter(|child| match child {
            Child::Text(text) => !text.trim().is_empty(),
            Child::Node(_) => true,
        });
        let alone = seen.count() == 1;
        let frame = frame(style, &inner.look);
        let width = Length::read(style.get("width"), inner.look.size);
        let is_box = frame.is_seen() || has_padding(style) || width.is_some();
        let mut pieces = Vec::new();
        for child in &node.children {
            match child {
                Child::Text(text) => self.text(text, &inner.look, &mut pieces),
                Child::Node(node) => self.inline(node, &inner, alone, &mut pieces),
            }
        }
        if !is_box {
            let blocks = paragraphs(pieces, &inner, margin);
            if !style.is_free() && !style.has("float") {
                return blocks;
            }
            let group = one_cell(blocks.into_iter().map(without_margin).collect());
            return self
                .placed(Block::Group(group), style, around)
                .into_iter()
                .collect();
        }
        let blocks = paragraphs(pieces, &inner, Sides::default());
        let group = Group {
            rows: vec![Row {
                cells: vec![Cell {
                    span: 1,
                    frame,
                    padding: padding(style, &inner.look, (0.0, 0.0)),
                    upright: Upright::Top,
                    blocks,
                }],
                height: 0.0,
            }],
            width,
            shrinks: false,
            align: align.unwrap_or_default(),
            margin,
            ..one_cell(Vec::new())
        };
        self.placed(Block::Group(group), style, around)
            .into_iter()
            .collect()
    }

    fn list(&mut self, node: &Node, around: &Around, style: &Style, blocks: &mut Vec<Block>) {
        let is_number = node.tag == "ol";
        let mut inner = self.within(around, style);
        let size = inner.look.size;
        let (mut margin, _) = place(style, around);
        // A list in a point of another one belongs to it.
        if !style.has("margin-bottom") && around.indent == 0.0 {
            margin.bottom = 0.7 * size;
        }
        let indent = style.sides("padding", size)[3].unwrap_or(INDENT * size);
        inner.indent = margin.left + indent;
        self.lists += 1;
        let list = self.lists;
        let first = node.attribute("start").trim().parse().unwrap_or(1_i64);
        let mut own: Vec<Block> = Vec::new();
        for (n, item) in (first..).zip(node.nodes().filter(|n| n.tag == "li")) {
            let of_item = self.style(item);
            let mut within = self.within(&inner, &of_item);
            within.indent = inner.indent;
            let children: Vec<&Child> = item.children.iter().collect();
            let mut points = self.flow(&children, &within);
            let mark = Mark {
                text: if is_number {
                    format!("{n}.")
                } else {
                    "•".into()
                },
                is_number,
                list,
            };
            // It also stands in front of a picture, and of nothing.
            if !matches!(points.first(), Some(Block::Text(_))) {
                let look = within.look.clone();
                let runs = vec![Run {
                    text: " ".into(),
                    look,
                }];
                points.insert(0, Block::Text(plain(runs, &within)));
            }
            if let Some(Block::Text(text)) = points.first_mut() {
                text.mark = Some(mark);
            }
            if let Some(margin) = points.last_mut().and_then(margin_of) {
                margin.bottom = margin.bottom.max(0.2 * size);
            }
            own.extend(points);
        }
        if let Some(first) = own.first_mut().and_then(margin_of) {
            first.top = first.top.max(margin.top);
        }
        if let Some(last) = own.last_mut().and_then(margin_of) {
            last.bottom = last.bottom.max(margin.bottom);
        }
        blocks.extend(own);
    }

    /// A box, or columns side by side.
    fn boxed(&mut self, node: &Node, around: &Around, style: &Style) -> Vec<Block> {
        let mut inner = self.within(around, style);
        if node.tag == "center" {
            inner.align = Align::Centre;
        }
        let size = inner.look.size;
        let (margin, align) = place(style, around);
        let frame = frame(style, &inner.look);
        let width = Length::read(style.get("width"), size);
        let height = points(style.get("height"), size);
        let height = height.or_else(|| points(style.get("min-height"), size));
        let is_row = style.get("display") == "flex";
        let is_plain = !frame.is_seen()
            && !has_padding(style)
            && width.is_none()
            && height.is_none()
            && !style.is_free()
            && !style.has("float");
        if !is_row {
            let mut blocks;
            inner.indent = if is_plain { margin.left } else { 0.0 };
            let children: Vec<&Child> = node.children.iter().collect();
            if !is_plain {
                blocks = self.inside(&children, &inner);
            } else {
                blocks = self.flow(&children, &inner);
                // Only its text is different.
                if let Some(first) = blocks.first_mut().and_then(margin_of) {
                    first.top = first.top.max(margin.top);
                }
                if let Some(last) = blocks.last_mut().and_then(margin_of) {
                    last.bottom = last.bottom.max(margin.bottom);
                }
                return blocks;
            }
            let mut group = one_cell(blocks);
            if let Some(cell) = group.rows[0].cells.first_mut() {
                cell.frame = frame;
                cell.padding = padding(style, &inner.look, (0.0, 0.0));
                cell.upright = upright(style.get("vertical-align"));
            }
            group.rows[0].height = height.unwrap_or(0.0);
            (group.width, group.shrinks) = (width, false);
            (group.align, group.margin) = (align.unwrap_or_default(), margin);
            let block = self.placed(Block::Group(group), style, around);
            return block.into_iter().collect();
        }
        let gap = style.get("column-gap");
        let gap = if gap.is_empty() {
            style.get("gap")
        } else {
            gap
        };
        let gap = points(gap.split(' ').next().unwrap_or_default(), size).unwrap_or(0.0);
        let upright_of = upright(style.get("align-items"));
        let mut columns = Vec::new();
        let mut cells = Vec::new();
        for child in node.nodes() {
            let own = self.style(child);
            if own.get("display") == "none" {
                continue;
            }
            let share = Length::read(own.get("width"), size).map(Share::Fixed);
            let share = share.or_else(|| {
                let first = own.get("flex").split(' ').next()?;
                first.parse().ok().filter(|n| *n > 0.0).map(Share::Rest)
            });
            columns.push(share.unwrap_or(Share::Rest(1.0)));
            let is_column = child.tag == "div" && own.get("display") != "flex";
            let within = self.within(&inner, &own);
            let look = within.look.clone();
            let blocks = if is_column {
                self.inside(&child.children.iter().collect::<Vec<_>>(), &within)
            } else {
                let mut blocks = Vec::new();
                if INLINE.contains(&child.tag.as_str()) {
                    let mut pieces = Vec::new();
                    self.inline(child, &inner, true, &mut pieces);
                    blocks.extend(paragraphs(pieces, &inner, Sides::default()));
                } else {
                    self.block(child, &inner, &mut blocks);
                }
                blocks
            };
            cells.push(Cell {
                span: 1,
                frame: if is_column {
                    self::frame(&own, &look)
                } else {
                    Frame::NONE
                },
                padding: if is_column {
                    padding(&own, &look, (0.0, 0.0))
                } else {
                    Sides::default()
                },
                upright: upright_of,
                blocks,
            });
        }
        if cells.is_empty() {
            return Vec::new();
        }
        let row = Row {
            cells,
            height: height.unwrap_or(0.0),
        };
        let group = Group {
            columns,
            gap,
            rows: vec![row],
            width: None,
            shrinks: false,
            align: Align::Left,
            margin: Sides::default(),
            link: None,
            joined: false,
        };
        let block = framed(
            group,
            frame,
            padding(style, &inner.look, (0.0, 0.0)),
            width,
            align,
            margin,
        );
        self.placed(block, style, around).into_iter().collect()
    }

    fn table(&mut self, node: &Node, around: &Around, style: &Style) -> Option<Block> {
        let inner = self.within(around, style);
        let size = inner.look.size;
        let (mut rows, mut columns) = (Vec::new(), Vec::<Share>::new());
        for tr in rows_of(node) {
            let of_row = self.style(tr);
            let row = self.within(&inner, &of_row);
            let fill = of_row.colour("background-color");
            let mut cells = Vec::new();
            let mut at = 0;
            for td in tr.nodes().filter(|n| CELLS.contains(&n.tag.as_str())) {
                let own = self.style(td);
                let mut around = row.clone();
                around.look.bold |= td.tag == "th";
                let within = self.within(&around, &own);
                let span = span(td);
                let width = Length::read(own.get("width"), size).filter(|_| span == 1);
                columns.resize(columns.len().max(at + span), Share::Rest(1.0));
                if let (Some(width), Share::Rest(_)) = (width, columns[at]) {
                    columns[at] = Share::Fixed(width);
                }
                at += span;
                let blocks = self.inside(&td.children.iter().collect::<Vec<_>>(), &within);
                let mut frame = cell_frame(&own, &within.look, td.tag == "th");
                frame.fill = own.colour("background-color").or(fill).or(frame.fill);
                cells.push(Cell {
                    span,
                    frame,
                    padding: padding(&own, &within.look, CELL),
                    upright: upright(own.get("vertical-align")),
                    blocks,
                });
            }
            let height = points(of_row.get("height"), size).unwrap_or(0.0);
            rows.push(Row { cells, height });
        }
        rows.retain(|row| !row.cells.is_empty());
        if rows.is_empty() {
            return None;
        }
        columns.truncate(COLUMNS_MAX);
        for row in &mut rows {
            let used: usize = row.cells.iter().map(|cell| cell.span).sum();
            if used < columns.len() {
                row.cells.push(Cell {
                    span: columns.len() - used,
                    frame: Frame::NONE,
                    padding: Sides::default(),
                    upright: Upright::Top,
                    blocks: Vec::new(),
                });
            }
        }
        let (mut margin, align) = place(style, around);
        if !style.has("margin-bottom") {
            margin.bottom = 0.9 * size;
        }
        let group = Group {
            columns,
            gap: 0.0,
            rows,
            width: None,
            shrinks: false,
            align: Align::Left,
            margin: Sides::default(),
            link: None,
            joined: true,
        };
        let mut frame = frame(style, &inner.look);
        frame.radius = 0.0;
        let width = Length::read(style.get("width"), size);
        let block = framed(group, frame, Sides::default(), width, align, margin);
        self.placed(block, style, around)
    }
}

pub const CELLS: [&str; 2] = ["td", "th"];

/// The rows of a table.
pub fn rows_of(table: &Node) -> Vec<&Node> {
    let mut rows = Vec::new();
    for part in table.nodes() {
        match part.tag.as_str() {
            "tr" => rows.push(part),
            "tbody" | "thead" | "tfoot" => rows.extend(part.nodes().filter(|n| n.tag == "tr")),
            _ => {}
        }
    }
    rows
}

/// Over how many columns a cell goes, whatever somebody wrote.
fn wanted_span(cell: &Node) -> usize {
    let span = cell.attribute("colspan").trim().parse();
    span.unwrap_or(1_usize).max(1)
}

/// Over how many columns a cell goes.
pub fn span(cell: &Node) -> usize {
    wanted_span(cell).min(COLUMNS_MAX)
}

/// How many columns a table has.
pub fn columns_of(table: &Node) -> usize {
    let rows = rows_of(table).into_iter().map(|row| {
        let cells = row.nodes().filter(|n| CELLS.contains(&n.tag.as_str()));
        cells.map(wanted_span).fold(0, usize::saturating_add)
    });
    rows.max().unwrap_or(0)
}

/// More columns than Excel would show on one page.
pub const COLUMNS_MAX: usize = 26;

/// Text as browsers show it: every space, also a new line, is one blank.
fn seen(text: &str) -> String {
    let mut seen = String::with_capacity(text.len());
    for c in text.chars() {
        if c == ' ' || c.is_ascii_control() {
            if !seen.ends_with(' ') {
                seen.push(' ');
            }
        } else if !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}') {
            seen.push(c);
        }
    }
    seen
}

fn upright(word: &str) -> Upright {
    match word {
        "middle" | "center" => Upright::Middle,
        "bottom" | "flex-end" | "end" => Upright::Bottom,
        _ => Upright::Top,
    }
}

fn has_padding(style: &Style) -> bool {
    style
        .sides("padding", 1.0)
        .iter()
        .flatten()
        .any(|p| *p > 0.0)
}

fn padding(style: &Style, look: &Look, usual: (f64, f64)) -> Sides {
    let [top, right, bottom, left] = style.sides("padding", look.size);
    let (high, wide) = (usual.0 * look.size, usual.1 * look.size);
    Sides {
        top: top.unwrap_or(high),
        right: right.unwrap_or(wide),
        bottom: bottom.unwrap_or(high),
        left: left.unwrap_or(wide),
    }
}

fn frame(style: &Style, look: &Look) -> Frame {
    Frame {
        fill: style.colour("background-color"),
        edges: style.edges(look.size),
        radius: points(style.get("border-radius"), look.size).unwrap_or(0.0),
    }
}

/// The pale lines around a cell stay until somebody says something about them.
fn cell_frame(style: &Style, look: &Look, is_head: bool) -> Frame {
    let mut own = frame(style, look);
    let pale = Edge {
        width: 0.75,
        kind: Line::Solid,
        colour: Colour::read(PALE).unwrap_or(WHITE),
    };
    for (n, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
        if !style.has(&format!("border-{side}-style")) {
            own.edges[n] = pale;
        }
    }
    own.radius = 0.0;
    if is_head && !style.has("background-color") {
        own.fill = Colour::read("#f0f2f5");
    }
    own
}

fn rule(style: &Style, size: f64) -> Edge {
    let [top, ..] = style.edges(size);
    if style.has("border-top-style") {
        return top;
    }
    Edge {
        width: 0.75,
        kind: Line::Solid,
        colour: Colour::read(PALE).unwrap_or(WHITE),
    }
}

/// The space around an element, and where it stands when there is more room than it needs.
fn place(style: &Style, around: &Around) -> (Sides, Option<Align>) {
    let [top, right, bottom, left] = style.sides("margin", around.look.size);
    let margin = Sides {
        top: top.unwrap_or(0.0),
        right: right.unwrap_or(0.0),
        bottom: bottom.unwrap_or(0.0),
        left: left.unwrap_or(0.0) + around.indent,
    };
    let is_auto = |side: &str| style.get(&format!("margin-{side}")) == "auto";
    let align = match (is_auto("left"), is_auto("right")) {
        (true, true) => Some(Align::Centre),
        (true, false) => Some(Align::Right),
        (false, true) => Some(Align::Left),
        (false, false) => None,
    };
    (margin, align)
}

fn one_cell(blocks: Vec<Block>) -> Group {
    Group {
        columns: vec![Share::Rest(1.0)],
        gap: 0.0,
        rows: vec![Row {
            cells: vec![Cell {
                span: 1,
                frame: Frame::NONE,
                padding: Sides::default(),
                upright: Upright::Top,
                blocks,
            }],
            height: 0.0,
        }],
        width: None,
        shrinks: true,
        align: Align::Left,
        margin: Sides::default(),
        link: None,
        joined: false,
    }
}

/// A table or columns with a frame around them stand in a box.
fn framed(
    mut group: Group,
    frame: Frame,
    padding: Sides,
    width: Option<Length>,
    align: Option<Align>,
    margin: Sides,
) -> Block {
    if !frame.is_seen() && padding == Sides::default() {
        (group.width, group.margin) = (width, margin);
        group.align = align.unwrap_or_default();
        return Block::Group(group);
    }
    let mut outer = one_cell(vec![Block::Group(group)]);
    outer.rows[0].cells[0].frame = frame;
    outer.rows[0].cells[0].padding = padding;
    (outer.width, outer.margin, outer.shrinks) = (width, margin, false);
    outer.align = align.unwrap_or_default();
    Block::Group(outer)
}

pub fn margin_of(block: &mut Block) -> Option<&mut Sides> {
    match block {
        Block::Text(b) => Some(&mut b.margin),
        Block::Picture(b) => Some(&mut b.margin),
        Block::Rule(b) => Some(&mut b.margin),
        Block::Group(b) => Some(&mut b.margin),
        Block::Side(..) => None,
    }
}

fn without_margin(mut block: Block) -> Block {
    if let Some(margin) = margin_of(&mut block) {
        *margin = Sides::default();
    }
    block
}

fn plain(runs: Vec<Run>, around: &Around) -> Text {
    Text {
        runs,
        look: around.look.clone(),
        align: around.align,
        line: around.line,
        margin: Sides {
            left: around.indent,
            ..Sides::default()
        },
        mark: None,
        keeps: around.keeps,
    }
}

/// The lines of a paragraph, and between them whatever stands for itself.
fn paragraphs(pieces: Vec<Piece>, around: &Around, margin: Sides) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut runs = Vec::new();
    let end = |runs: &mut Vec<Run>, blocks: &mut Vec<Block>| {
        let runs = tidy(std::mem::take(runs));
        if !runs.is_empty() {
            blocks.push(Block::Text(Text {
                margin: Sides {
                    left: margin.left,
                    right: margin.right,
                    ..Sides::default()
                },
                ..plain(runs, around)
            }));
        }
    };
    for piece in pieces {
        match piece {
            Piece::Run(run) => runs.push(run),
            Piece::Block(mut block) => {
                end(&mut runs, &mut blocks);
                // In a paragraph, a picture stands where its text would.
                if let Block::Picture(picture) = &mut block
                    && around.align != Align::Left
                    && picture.align == Align::Left
                {
                    picture.align = around.align;
                }
                blocks.push(block);
            }
        }
    }
    end(&mut runs, &mut blocks);
    let count = blocks.len();
    for (n, block) in blocks.iter_mut().enumerate() {
        if let Some(own) = margin_of(block) {
            if n == 0 {
                own.top = own.top.max(margin.top);
            }
            if n + 1 == count {
                own.bottom = own.bottom.max(margin.bottom);
            }
        }
    }
    blocks
}

/// Without blanks at the ends of lines, and two in a row.
fn tidy(runs: Vec<Run>) -> Vec<Run> {
    let mut tidy: Vec<Run> = Vec::new();
    let mut blank = true;
    for mut run in runs {
        if run.text == "\n" {
            if let Some(last) = tidy.last_mut()
                && last.text.ends_with(' ')
            {
                last.text.pop();
            }
            blank = true;
        } else {
            if blank && run.text.starts_with(' ') {
                run.text.remove(0);
            }
            if run.text.is_empty() {
                continue;
            }
            blank = run.text.ends_with(' ');
        }
        match tidy.last_mut() {
            Some(last) if last.look == run.look && last.text != "\n" && run.text != "\n" => {
                last.text.push_str(&run.text);
            }
            _ => tidy.push(run),
        }
    }
    // Browsers show no line for the last line end, but one when there is nothing else.
    if tidy.last().is_some_and(|run| run.text == "\n") {
        if let [only] = tidy.as_mut_slice() {
            only.text = " ".into();
            return tidy;
        }
        tidy.pop();
    }
    if let Some(last) = tidy.last_mut()
        && last.text.ends_with(' ')
    {
        last.text.pop();
    }
    tidy.retain(|run| !run.text.is_empty());
    tidy
}
