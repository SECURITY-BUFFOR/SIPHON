//! A file of Excel. Text, tables and boxes stand in cells, so that people can sort and copy them.
//! Everything that has a place of its own lies above the cells.

use std::collections::{BTreeMap, BTreeSet};

use siphon_db::emails::PaperSize;
use siphon_protocol::text::escaped;

use super::design::model::{Align, Look, Page, title};
use super::design::style::{Colour, Edge, Line, WHITE};
use super::design::{Filled, size};
use super::fonts::{font, name};
use super::layout::{Item, Lines, Place, RoomFor, What, lay_page};
use super::office::{DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, content, units};
use super::shapes::{Media, Shapes};
use crate::ApiError;

const EXCEL: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PLACED: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const KIND: &str = "officedocument.spreadsheetml";
/// Rows and columns are not larger, in points.
const HIGHEST: f64 = 400.0;
const WIDEST: f64 = 1200.0;
/// What is closer together than this stands at the same place.
const CLOSE: f64 = 2.0;
/// Smaller spaces at the sides of a text make no columns of their own.
const SMALL: f64 = 20.0;

/// Whether somebody means a number, and not a telephone or something with a zero in front.
fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    all(whole) && all(part) && digits.len() <= 15 && (whole == "0" || !whole.starts_with('0'))
}

/// How many decimals a number needs so that Excel shows the last nought, too. 0 is for those that
/// it shows as they are.
fn decimals(number: &str) -> usize {
    match number.split_once('.') {
        Some((_, part)) if part.ends_with('0') => part.len(),
        _ => 0,
    }
}

// ---- drawings ----

/// Something above the cells, `from` which it hangs: the column, the row, and how far in them.
fn anchored(from: ((usize, u32), (usize, u32)), width: u32, height: u32, shape: &str) -> String {
    let ((col, right), (row, down)) = from;
    format!(
        "<xdr:oneCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{right}</xdr:colOff>\
         <xdr:row>{row}</xdr:row><xdr:rowOff>{down}</xdr:rowOff></xdr:from>\
         <xdr:ext cx=\"{width}\" cy=\"{height}\"/>{shape}<xdr:clientData/></xdr:oneCellAnchor>"
    )
}

fn unnamed_teller(id: &str) -> String {
    let content = content("xdr", &Source::Web(id.into()), 0, 0, TINY, TINY);
    let picture = format!(
        "<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"104857\" name=\"Picture 104857\"/><xdr:cNvPicPr/>\
         </xdr:nvPicPr>{content}</xdr:pic>"
    );
    anchored(((0, 0), (0, 0)), TINY, TINY, &picture)
}

/// The picture that tells when somebody opens the file, for a drawing that has it under this id.
/// It brings the names along that it uses.
pub fn teller(id: &str) -> String {
    let names = format!("xmlns:xdr=\"{PLACED}\" xmlns:a=\"{DRAWING}\" xmlns:r=\"{RELATED}\"");
    unnamed_teller(id).replacen(
        "<xdr:oneCellAnchor>",
        &format!("<xdr:oneCellAnchor {names}>"),
        1,
    )
}

/// A drawing with these pictures.
pub fn drawing(pictures: &str) -> String {
    format!(
        "{HEAD}<xdr:wsDr xmlns:xdr=\"{PLACED}\" xmlns:a=\"{DRAWING}\" \
         xmlns:r=\"{RELATED}\">{pictures}</xdr:wsDr>"
    )
}

// ---- how cells look ----

/// Every look once, as Excel stores them.
#[derive(Default)]
struct Looks {
    fonts: Vec<String>,
    fills: Vec<String>,
    borders: Vec<String>,
    /// So many decimals are shown somewhere.
    decimals: BTreeSet<usize>,
    cells: Vec<String>,
}

/// Those before are the ones of Excel.
fn format_of(decimals: usize) -> usize {
    match decimals {
        0 => 0,
        decimals => 163 + decimals,
    }
}

fn number_of(all: &mut Vec<String>, one: String) -> usize {
    all.iter()
        .position(|known| *known == one)
        .unwrap_or_else(|| {
            all.push(one);
            all.len() - 1
        })
}

/// The parts of a font. `tag` is what its name stands in.
fn letters(look: &Look, tag: &str) -> String {
    let mut xml = String::new();
    for (is, part) in [
        (look.bold, "<b/>"),
        (look.italic, "<i/>"),
        (look.strike, "<strike/>"),
        (look.underline, "<u/>"),
    ] {
        xml += if is { part } else { "" };
    }
    let size = (look.size * 4.0).round() / 4.0;
    let (colour, name) = (look.colour.hex(), name(look.font));
    xml + &format!("<sz val=\"{size}\"/><color rgb=\"FF{colour}\"/><{tag} val=\"{name}\"/>")
}

fn border(edge: &Edge) -> String {
    if !edge.is_seen() {
        return String::new();
    }
    let kind = match (edge.kind, edge.width) {
        (Line::Double, _) => "double",
        (Line::Dashed, ..=1.0) => "dashed",
        (Line::Dashed, _) => "mediumDashed",
        (Line::Dotted, _) => "dotted",
        (Line::Solid, ..=1.0) => "thin",
        (Line::Solid, ..=2.0) => "medium",
        (Line::Solid, _) => "thick",
    };
    let colour = edge.colour.hex();
    format!("{kind}\"><color rgb=\"FF{colour}\"/>")
}

/// Where a text stands in its cells.
#[derive(Clone, Copy, PartialEq)]
struct Stands {
    across: Align,
    upright: &'static str,
    indent: usize,
}

/// One cell of the grid.
#[derive(Clone, Default)]
struct Square {
    fill: Option<Colour>,
    edges: [Option<Edge>; 4],
}

impl Looks {
    fn new(filled: &Filled<'_>) -> Self {
        let (font, size) = (name(filled.paper.font), filled.paper.text);
        let ink = Colour::read(&filled.paper.ink).unwrap_or(super::design::style::BLACK);
        let first = format!(
            "<sz val=\"{size}\"/><color rgb=\"FF{}\"/><name val=\"{font}\"/>",
            ink.hex()
        );
        let mut looks = Self {
            fonts: vec![first],
            // Excel takes these two for itself.
            fills: vec![
                "<patternFill patternType=\"none\"/>".into(),
                "<patternFill patternType=\"gray125\"/>".into(),
            ],
            ..Self::default()
        };
        looks.cell(None, &Square::default(), None, 0);
        looks
    }

    /// The number of a look.
    fn cell(
        &mut self,
        look: Option<&Look>,
        square: &Square,
        stands: Option<Stands>,
        decimals: usize,
    ) -> usize {
        let font = look.map_or(0, |look| number_of(&mut self.fonts, letters(look, "name")));
        let fill = square.fill.map_or(0, |colour| {
            let fill = format!(
                "<patternFill patternType=\"solid\"><fgColor rgb=\"FF{}\"/><bgColor \
                 indexed=\"64\"/></patternFill>",
                colour.hex()
            );
            number_of(&mut self.fills, fill)
        });
        let [top, right, bottom, left] = square
            .edges
            .map(|e| e.map_or(String::new(), |e| border(&e)));
        let sides = [
            ("left", left),
            ("right", right),
            ("top", top),
            ("bottom", bottom),
        ];
        let sides = sides.map(|(side, line)| match line.as_str() {
            "" => format!("<{side}/>"),
            line => format!("<{side} style=\"{line}</{side}>"),
        });
        let sides = sides.concat() + "<diagonal/>";
        let border = number_of(&mut self.borders, sides);
        let stands = stands.map_or(String::new(), |stands| {
            let across = match stands.across {
                Align::Left => "left",
                Align::Centre => "center",
                Align::Right => "right",
                Align::Both => "justify",
            };
            let indent = match stands.indent {
                0 => String::new(),
                indent => format!(" indent=\"{indent}\""),
            };
            format!(
                "<alignment horizontal=\"{across}\" vertical=\"{}\" wrapText=\"1\"{indent}/>",
                stands.upright
            )
        });
        if decimals > 0 {
            self.decimals.insert(decimals);
        }
        let cell = format!(
            "<xf numFmtId=\"{}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" \
             xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" \
             applyBorder=\"1\" applyAlignment=\"1\">{stands}</xf>",
            format_of(decimals)
        );
        number_of(&mut self.cells, cell)
    }

    fn xml(&self) -> String {
        let all = |tag: &str, one: &str, list: &[String]| {
            let inside = list.iter().map(|xml| match one {
                "" => xml.clone(),
                one => format!("<{one}>{xml}</{one}>"),
            });
            let inside: String = inside.collect();
            format!("<{tag} count=\"{}\">{inside}</{tag}>", list.len())
        };
        let formats = self.decimals.iter().map(|decimals| {
            let (id, noughts) = (format_of(*decimals), "0".repeat(*decimals));
            format!("<numFmt numFmtId=\"{id}\" formatCode=\"0.{noughts}\"/>")
        });
        let formats = match self.decimals.is_empty() {
            true => String::new(),
            false => all("numFmts", "", &formats.collect::<Vec<_>>()),
        };
        format!(
            "{HEAD}<styleSheet xmlns=\"{EXCEL}\">{formats}{}{}{}<cellStyleXfs count=\"1\"><xf \
             numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>{}\
             <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/>\
             </cellStyles></styleSheet>",
            all("fonts", "font", &self.fonts),
            all("fills", "fill", &self.fills),
            all("borders", "border", &self.borders),
            all("cellXfs", "", &self.cells)
        )
    }
}

// ---- the grid ----

/// Where columns or rows begin.
struct Cuts(Vec<f64>);

impl Cuts {
    fn of(places: impl Iterator<Item = f64>, largest: f64) -> Self {
        let mut all: Vec<f64> = places.filter(|p| *p > CLOSE).collect();
        all.sort_by(f64::total_cmp);
        let mut cuts = vec![0.0];
        for place in all {
            let last = cuts.last().copied().unwrap_or_default();
            if place - last < CLOSE {
                continue;
            }
            let parts = ((place - last) / largest).ceil().max(1.0);
            let each = (place - last) / parts;
            cuts.extend((1..parts as usize).map(|n| last + n as f64 * each));
            cuts.push(place);
        }
        Self(cuts)
    }

    /// The number of the column that begins closest to this place.
    fn closest(&self, place: f64) -> usize {
        let after = self.0.partition_point(|cut| *cut < place);
        let before = after.saturating_sub(1);
        match self.0.get(after) {
            Some(next) if next - place < place - self.0[before] => after,
            _ => before,
        }
    }

    /// The column in which this place is, and how far in it.
    fn hold(&self, place: f64) -> (usize, u32) {
        let at = self
            .0
            .partition_point(|cut| *cut <= place)
            .saturating_sub(1);
        (at, units(place - self.0[at]))
    }

    fn sizes(&self) -> impl Iterator<Item = f64> {
        self.0.windows(2).map(|pair| pair[1] - pair[0])
    }
}

/// The letters of a column, as in `AB`.
fn letters_of(column: usize) -> String {
    let (mut name, mut rest) = (String::new(), column + 1);
    while rest > 0 {
        let letter = u8::try_from((rest - 1) % 26).unwrap_or_default();
        name.insert(0, char::from(b'A' + letter));
        rest = (rest - 1) / 26;
    }
    name
}

/// Cells from the first to before the last one, as columns and rows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    columns: (usize, usize),
    rows: (usize, usize),
}

impl Range {
    fn of(place: &Place, columns: &Cuts, rows: &Cuts) -> Self {
        let both = |cuts: &Cuts, from: f64, to: f64| {
            let from = cuts.closest(from);
            (from, cuts.closest(to).max(from + 1))
        };
        Self {
            columns: both(columns, place.x, place.right()),
            rows: both(rows, place.y, place.bottom()),
        }
    }

    fn meets(&self, other: &Self) -> bool {
        let both = |a: (usize, usize), b: (usize, usize)| a.0 < b.1 && b.0 < a.1;
        both(self.columns, other.columns) && both(self.rows, other.rows)
    }

    fn name(&self) -> String {
        let first = format!("{}{}", letters_of(self.columns.0), self.rows.0 + 1);
        let last = format!("{}{}", letters_of(self.columns.1 - 1), self.rows.1);
        if first == last {
            first
        } else {
            format!("{first}:{last}")
        }
    }
}

/// A text with the place that it has for itself.
struct Words<'d> {
    lines: Lines<'d>,
    place: Place,
    /// The box or the cell around it, or the page.
    around: Place,
    alone: bool,
}

fn holds(outer: &Place, inner: &Place) -> bool {
    let off = 0.5;
    outer.x <= inner.x + off
        && outer.y <= inner.y + off
        && outer.right() >= inner.right() - off
        && outer.bottom() >= inner.bottom() - off
}

/// The texts among the cells. Each has its whole cell when nothing else stands in it.
fn words<'d>(items: &[Item<'d>], page: &Place) -> Vec<Words<'d>> {
    let shapes = items
        .iter()
        .filter(|item| matches!(item.what, What::Shape { .. }));
    let shapes: Vec<Place> = shapes.map(|item| item.place).collect();
    let texts = items.iter().filter_map(|item| match &item.what {
        What::Text(lines) => Some((item.place, lines)),
        _ => None,
    });
    let texts: Vec<(Place, &Lines<'d>)> = texts.collect();
    let words = texts.iter().map(|(place, lines)| {
        // The last one is the innermost.
        let around = shapes.iter().rfind(|shape| holds(shape, place));
        let around = around.copied().unwrap_or(*page);
        let others = items.iter().filter(|item| holds(&around, &item.place));
        let alone = around != *page && others.count() <= 2;
        Words {
            lines: (*lines).clone(),
            place: *place,
            around,
            alone,
        }
    });
    words.collect()
}

/// Programs leave out blanks at the ends of a text, unless it asks for them.
fn kept(text: &str) -> &'static str {
    let is_inside = text.trim().len() == text.len() && !text.contains('\n');
    if is_inside {
        ""
    } else {
        " xml:space=\"preserve\""
    }
}

impl Words<'_> {
    /// The place of the cells that it stands in.
    fn cells(&self) -> Place {
        if self.alone {
            return self.around;
        }
        // Beside a picture it has only the room that is left there.
        let indent = self.lines.text.margin.left;
        let is_far = self.place.x - indent - self.around.x > SMALL;
        let left = if is_far {
            self.place.x - indent
        } else {
            self.around.x
        };
        let end = self.around.right();
        let right = if end - self.place.right() > SMALL {
            self.place.right()
        } else {
            end
        };
        Place {
            x: left,
            width: right - left,
            ..self.place
        }
    }

    fn stands(&self) -> Stands {
        let look = &self.lines.text.look;
        let cells = self.cells();
        let left = self.place.x - cells.x;
        let of_mark = self.lines.text.mark.as_ref().map_or(0.0, |mark| {
            let letters = font(look.font, look.bold, look.italic);
            letters.width(&mark.text, look.size) + 0.5 * look.size
        });
        let above = self.place.y - self.around.y;
        let below = self.around.bottom() - self.place.bottom();
        let align = self.lines.text.align;
        let right = cells.right() - self.place.right();
        let space = match align {
            Align::Left | Align::Both => left - of_mark,
            Align::Right => right,
            Align::Centre => 0.0,
        };
        Stands {
            across: align,
            upright: match self.alone {
                true if (above - below).abs() < CLOSE => "center",
                true if below < above => "bottom",
                _ => "top",
            },
            indent: (space / 6.75).round().clamp(0.0, 200.0) as usize,
        }
    }

    /// Its text as Excel has it. For a number, also how many decimals it needs.
    fn content(&self) -> (String, Option<usize>) {
        let mut text = String::new();
        let mut runs = String::new();
        let mark = self.lines.text.mark.as_ref().filter(|_| self.lines.begins);
        let mark = mark.map(|mark| (format!("{} ", mark.text), &self.lines.text.look));
        let mut looks: Vec<(String, &Look)> = mark.into_iter().collect();
        let count = self.lines.list.len();
        for (n, line) in self.lines.list.iter().enumerate() {
            for piece in &line.pieces {
                looks.push((piece.text.clone(), piece.look));
            }
            // Excel breaks the others itself.
            if line.ends && n + 1 < count {
                looks.push(("\n".into(), &self.lines.text.look));
            }
        }
        let is_one = looks.iter().all(|(_, look)| *look == looks[0].1);
        for (part, look) in &looks {
            text += part;
            let part = escaped(part);
            runs += &format!(
                "<r><rPr>{}</rPr><t{}>{part}</t></r>",
                letters(look, "rFont"),
                kept(&part)
            );
        }
        if is_one && is_number(text.trim()) {
            let number = text.trim();
            return (format!("<v>{number}</v>"), Some(decimals(number)));
        }
        if is_one {
            // Such a text is never a formula.
            let text = escaped(text.trim_end());
            return (format!("<is><t{}>{text}</t></is>", kept(&text)), None);
        }
        (format!("<is>{runs}</is>"), None)
    }

    fn look(&self) -> &Look {
        let mut pieces = self.lines.list.iter().flat_map(|line| &line.pieces);
        let first = pieces.next().map(|piece| piece.look);
        first.unwrap_or(&self.lines.text.look)
    }

    fn link(&self) -> Option<&str> {
        let mut pieces = self.lines.list.iter().flat_map(|line| &line.pieces);
        pieces.find_map(|piece| piece.look.link.as_deref())
    }
}

/// The cells of a page, as they stand in its file.
#[derive(Default)]
struct Grid {
    cols: String,
    rows: String,
    merged: Vec<String>,
    links: String,
}

/// A sheet of Excel begins a little before the text and not at the edge of the paper.
fn grid(
    items: &[Item<'_>],
    page: &Place,
    paper: Colour,
    looks: &mut Looks,
    needs: &mut Relations,
) -> (Grid, Cuts, Cuts) {
    let words = words(items, page);
    let mut across = vec![page.x, page.right()];
    let mut down = vec![page.y];
    for item in items {
        let place = &item.place;
        match &item.what {
            What::Shape { frame, joined, .. } if frame.is_seen() || *joined => {
                across.extend([place.x, place.right()]);
                down.extend([place.y, place.bottom()]);
            }
            What::Rule(_) => {
                across.extend([place.x, place.right()]);
                down.push(place.y);
            }
            _ => {}
        }
    }
    for one in &words {
        let place = one.cells();
        across.extend([place.x, place.right()]);
        down.extend([place.y, place.bottom()]);
    }
    let columns = Cuts::of(across.into_iter(), WIDEST);
    let rows = Cuts::of(down.into_iter(), HIGHEST);
    let mut squares: BTreeMap<(usize, usize), Square> = BTreeMap::new();
    for item in items {
        let (frame, place) = match &item.what {
            What::Shape { frame, .. } if frame.is_seen() => (*frame, item.place),
            _ => continue,
        };
        let range = Range::of(&place, &columns, &rows);
        for row in range.rows.0..range.rows.1 {
            for column in range.columns.0..range.columns.1 {
                let square = squares.entry((row, column)).or_default();
                square.fill = frame.fill.or(square.fill);
                let sides = [
                    row == range.rows.0,
                    column + 1 == range.columns.1,
                    row + 1 == range.rows.1,
                    column == range.columns.0,
                ];
                for (n, edge) in frame.edges.iter().enumerate() {
                    if sides[n] && edge.is_seen() {
                        square.edges[n] = Some(*edge);
                    }
                }
            }
        }
    }
    for item in items {
        if let What::Rule(edge) = &item.what {
            let range = Range::of(&item.place, &columns, &rows);
            for column in range.columns.0..range.columns.1 {
                let square = squares.entry((range.rows.0, column)).or_default();
                square.edges[0] = Some(*edge);
            }
        }
    }

    let mut grid = Grid::default();
    // The texts by their first cells, and the look of all cells that they stand in.
    let mut texts: BTreeMap<(usize, usize), (&Words<'_>, Stands)> = BTreeMap::new();
    let mut taken: Vec<Range> = Vec::new();
    for one in &words {
        let mut range = Range::of(&one.cells(), &columns, &rows);
        if taken.iter().any(|other| other.meets(&range)) {
            // Two texts cannot be in one cell. This one takes only the place that it needs.
            range = Range::of(&one.place, &columns, &rows);
            if taken.iter().any(|other| other.meets(&range)) {
                continue;
            }
        }
        taken.push(range);
        if range.columns.1 - range.columns.0 > 1 || range.rows.1 - range.rows.0 > 1 {
            grid.merged.push(range.name());
        }
        if let Some(address) = one.link() {
            let (id, name) = (needs.link(address), range.name());
            grid.links += &format!("<hyperlink ref=\"{name}\" r:id=\"{id}\"/>");
        }
        let first = (range.rows.0, range.columns.0);
        texts.insert(first, (one, one.stands()));
        for row in range.rows.0..range.rows.1 {
            for column in range.columns.0..range.columns.1 {
                squares.entry((row, column)).or_default();
            }
        }
    }

    let own = if paper == WHITE { None } else { Some(paper) };
    let plain = Square {
        fill: own,
        ..Square::default()
    };
    let plain_look = looks.cell(None, &plain, None, 0);
    let count = columns.0.len() - 1;
    for (n, width) in (1..).zip(columns.sizes()) {
        // Excel counts in digits, and each of them is seven dots wide.
        let width = (width / 0.75 / 7.0 * 256.0).round() / 256.0;
        grid.cols += &format!(
            "<col min=\"{n}\" max=\"{n}\" width=\"{width}\" style=\"{plain_look}\" \
             customWidth=\"1\"/>"
        );
    }
    if own.is_some() {
        grid.cols += &format!(
            "<col min=\"{}\" max=\"16384\" width=\"9.140625\" style=\"{plain_look}\"/>",
            count + 1
        );
    }
    for (row, height) in rows.sizes().enumerate() {
        let mut cells = String::new();
        let from = (row, 0);
        for ((_, column), square) in squares.range(from..=(row, usize::MAX)) {
            let mut square = square.clone();
            square.fill = square.fill.or(own);
            let name = format!("{}{}", letters_of(*column), row + 1);
            match texts.get(&(row, *column)) {
                Some((words, stands)) => {
                    let (content, number) = words.content();
                    let kind = number.map_or(" t=\"inlineStr\"", |_| "");
                    let decimals = number.unwrap_or(0);
                    let look = looks.cell(Some(words.look()), &square, Some(*stands), decimals);
                    cells += &format!("<c r=\"{name}\" s=\"{look}\"{kind}>{content}</c>");
                }
                None => {
                    let look = looks.cell(None, &square, None, 0);
                    cells += &format!("<c r=\"{name}\" s=\"{look}\"/>");
                }
            }
        }
        let height = (height * 100.0).round() / 100.0;
        grid.rows += &format!(
            "<row r=\"{}\" ht=\"{height}\" customHeight=\"1\">{cells}</row>",
            row + 1
        );
    }
    (grid, columns, rows)
}

// ---- everything ----

/// A name that Excel takes for a sheet, and that no other sheet has.
fn sheet_name(title: &str, number: usize, known: &[String]) -> String {
    let letters = title.chars().filter(|c| !"[]:*?/\\".contains(*c));
    let name: String = letters.take(31).collect();
    let name = name.trim_matches([' ', '\'']);
    let is_known = |name: &str| {
        let name = name.to_lowercase();
        known.iter().any(|k| k.to_lowercase() == name)
    };
    // Excel keeps the last one for itself.
    if name.is_empty() || is_known(name) || name.eq_ignore_ascii_case("history") {
        let mut others = (number..).map(|number| format!("Sheet{number}"));
        return others.find(|name| !is_known(name)).unwrap_or_default();
    }
    name.into()
}

fn paper_of(filled: &Filled<'_>) -> String {
    let size = match filled.paper.size {
        PaperSize::A4 => " paperSize=\"9\"",
        PaperSize::A5 => " paperSize=\"11\"",
        PaperSize::Letter => " paperSize=\"1\"",
        PaperSize::Wide | PaperSize::Slide => "",
    };
    let (width, height) = super::design::size(filled.paper);
    let way = if width > height {
        "landscape"
    } else {
        "portrait"
    };
    format!("<pageSetup{size} orientation=\"{way}\" fitToHeight=\"0\"/>")
}

fn worksheet(
    filled: &Filled<'_>,
    (number, page): (usize, &Page),
    package: &mut Package,
    media: &mut Media,
    looks: &mut Looks,
) -> (String, Relations, String, Relations) {
    let (mut needs, mut of_drawing) = (Relations::default(), Relations::default());
    let mut placed = String::new();
    if number == 1 {
        placed += &unnamed_teller(&of_drawing.web("image", &filled.teller));
    }
    let edge = super::design::margin(filled.paper);
    let whole = Place {
        x: edge,
        y: edge,
        width: size(filled.paper).0 - 2.0 * edge,
        height: f64::MAX / 4.0,
    };
    let sheets = lay_page(page, filled.paper, true, RoomFor::CELLS);
    let items: Vec<Item<'_>> = sheets.into_iter().flat_map(|sheet| sheet.items).collect();
    // A button is as large as its name, so it would tear the columns apart.
    let is_above = |item: &Item<'_>| {
        item.free
            || match &item.what {
                What::Shape { link, .. } => link.is_some(),
                What::Text(lines) => lines.link.is_some(),
                What::Picture(_) => true,
                What::Rule(_) => false,
            }
    };
    let (above, cells): (Vec<_>, Vec<_>) = items.into_iter().partition(is_above);
    let (grid, columns, rows) = grid(&cells, &whole, filled.background(), looks, &mut needs);
    let mut shapes = Shapes {
        p: "xdr",
        folder: "xl",
        filled,
        package,
        needs: &mut of_drawing,
        media,
        number: 1,
    };
    for item in &above {
        for (place, shape) in shapes.item(item) {
            let from = (columns.hold(place.x), rows.hold(place.y));
            placed += &anchored(from, units(place.width), units(place.height), &shape);
        }
    }
    let mut below = String::new();
    if !grid.merged.is_empty() {
        let merged = grid.merged.iter();
        let merged: String = merged
            .map(|m| format!("<mergeCell ref=\"{m}\"/>"))
            .collect();
        let count = grid.merged.len();
        below += &format!("<mergeCells count=\"{count}\">{merged}</mergeCells>");
    }
    if !grid.links.is_empty() {
        below += &format!("<hyperlinks>{}</hyperlinks>", grid.links);
    }
    below += "<pageMargins left=\"0.25\" right=\"0.25\" top=\"0.4\" bottom=\"0.4\" header=\"0.2\" \
              footer=\"0.2\"/>";
    below += &paper_of(filled);
    if !placed.is_empty() {
        let id = needs.part("drawing", &format!("../drawings/drawing{number}.xml"));
        below += &format!("<drawing r:id=\"{id}\"/>");
    }
    let xml = format!(
        "{HEAD}<worksheet xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\"><sheetPr><pageSetUpPr \
         fitToPage=\"1\"/></sheetPr><sheetViews><sheetView showGridLines=\"0\" \
         workbookViewId=\"0\"/></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><cols>{}\
         </cols><sheetData>{}</sheetData>{below}</worksheet>",
        grid.cols, grid.rows
    );
    (xml, needs, placed, of_drawing)
}

pub fn write(filled: &Filled<'_>) -> Result<Vec<u8>, ApiError> {
    let (mut package, mut media) = (Package::default(), Media::default());
    let mut looks = Looks::new(filled);
    let mut book = Relations::default();
    let (mut names, mut sheets) = (Vec::new(), String::new());
    for (n, page) in (1..).zip(&filled.pages) {
        let (xml, needs, placed, of_drawing) =
            worksheet(filled, (n, page), &mut package, &mut media, &mut looks);
        let kind = format!("{KIND}.worksheet");
        package.add(&format!("xl/worksheets/sheet{n}.xml"), &kind, xml);
        let name = format!("xl/worksheets/_rels/sheet{n}.xml.rels");
        package.file(&name, needs.xml().into_bytes());
        if !placed.is_empty() {
            let (name, kind) = (format!("drawing{n}.xml"), "officedocument.drawing");
            package.add(&format!("xl/drawings/{name}"), kind, drawing(&placed));
            let needs = of_drawing.xml().into_bytes();
            package.file(&format!("xl/drawings/_rels/{name}.rels"), needs);
        }
        let own = title(std::slice::from_ref(page));
        let own = if own.is_empty() && n == 1 {
            filled.title.clone()
        } else {
            own
        };
        let name = sheet_name(&own, n, &names);
        let id = book.part("worksheet", &format!("worksheets/sheet{n}.xml"));
        let shown = escaped(&name);
        sheets += &format!("<sheet name=\"{shown}\" sheetId=\"{n}\" r:id=\"{id}\"/>");
        names.push(name);
    }
    book.part("styles", "styles.xml");
    let workbook = format!(
        "{HEAD}<workbook xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\"><bookViews><workbookView/>\
         </bookViews><sheets>{sheets}</sheets></workbook>"
    );
    package.add("xl/workbook.xml", &format!("{KIND}.sheet.main"), workbook);
    package.file("xl/_rels/workbook.xml.rels", book.xml().into_bytes());
    package.add("xl/styles.xml", &format!("{KIND}.styles"), looks.xml());
    package.finish("xl/workbook.xml", filled)
}
