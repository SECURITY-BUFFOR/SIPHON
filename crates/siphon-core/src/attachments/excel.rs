//! A file of Excel. A `|` in a line begins the next column.

use siphon_protocol::text::escaped;

use super::office::{
    DRAWING, HEAD, Package, RELATED, Relations, Source, TINY, code_of, content, size_of_logo, units,
};
use super::sheet::{Line, Logo, Piece, Sheet, is_empty};
use crate::ApiError;

const EXCEL: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PLACED: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const KIND: &str = "officedocument.spreadsheetml";
const COLUMNS_MAX: usize = 26;

/// How cells look, as their numbers in the styles.
#[derive(Clone, Copy)]
enum Looks {
    Plain = 0,
    Title = 1,
    Head = 2,
    Link = 3,
    Button = 4,
    Name = 5,
}

struct Cell {
    text: String,
    is_link: bool,
}

/// The cells of a line.
fn cells(line: &Line, link: &str) -> Vec<Cell> {
    let empty = || Cell {
        text: String::new(),
        is_link: false,
    };
    let mut cells = vec![empty()];
    for piece in line {
        let parts: Vec<&str> = match piece {
            Piece::Text(text) => text.split('|').collect(),
            Piece::Link => vec![link],
        };
        for (number, part) in parts.into_iter().enumerate() {
            // What is too much stays in the last one.
            if number > 0 && cells.len() < COLUMNS_MAX {
                cells.push(empty());
            }
            if let Some(cell) = cells.last_mut() {
                cell.text.push_str(part);
                cell.is_link |= *piece == Piece::Link;
            }
        }
    }
    for cell in &mut cells {
        cell.text = cell.text.trim().to_string();
    }
    cells
}

/// Whether somebody means a number, and not a telephone or something with a zero in front.
fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    all(whole) && all(part) && digits.len() <= 15 && (whole == "0" || !whole.starts_with('0'))
}

#[derive(Default)]
struct Rows {
    xml: String,
    count: usize,
    links: String,
    /// The longest text of each column.
    widths: Vec<usize>,
}

impl Rows {
    fn next(&mut self, height: Option<f64>, cells: &str) {
        self.count += 1;
        let height = height.map(|h| format!(" ht=\"{h}\" customHeight=\"1\""));
        let height = height.unwrap_or_default();
        self.xml
            .push_str(&format!("<row r=\"{}\"{height}>{cells}</row>", self.count));
    }

    /// The name of a cell in the row that comes next.
    fn place(&self, column: usize) -> String {
        let letter = u8::try_from(column).map_or('A', |n| char::from(b'A' + n));
        format!("{letter}{}", self.count + 1)
    }

    fn cell(&self, column: usize, text: &str, looks: Looks) -> String {
        let place = self.place(column);
        let looks = looks as usize;
        if text.is_empty() {
            return format!("<c r=\"{place}\" s=\"{looks}\"/>");
        }
        if is_number(text) {
            return format!("<c r=\"{place}\" s=\"{looks}\"><v>{text}</v></c>");
        }
        // Such a text is never a formula.
        let text = escaped(text);
        format!(
            "<c r=\"{place}\" s=\"{looks}\" t=\"inlineStr\"><is>\
             <t>{text}</t></is></c>"
        )
    }

    fn link(&mut self, column: usize, id: &str) {
        let place = self.place(column);
        let entry = format!("<hyperlink ref=\"{place}\" r:id=\"{id}\"/>");
        self.links.push_str(&entry);
    }

    fn wide(&mut self, column: usize, text: &str) {
        self.widths.resize(self.widths.len().max(column + 1), 0);
        self.widths[column] = self.widths[column].max(text.chars().count());
    }
}

/// A picture beside the cells. `row` is counted from 0.
fn placed(row: usize, number: u32, source: &Source, width: u32, height: u32) -> String {
    let content = content("xdr", source, 0, 0, width, height);
    format!(
        "<xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff>\
         <xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>\
         <xdr:ext cx=\"{width}\" cy=\"{height}\"/><xdr:pic><xdr:nvPicPr>\
         <xdr:cNvPr id=\"{number}\" name=\"Picture {number}\"/><xdr:cNvPicPr/></xdr:nvPicPr>\
         {content}</xdr:pic><xdr:clientData/></xdr:oneCellAnchor>"
    )
}

/// The picture that tells when somebody opens the file, for a drawing that has it under this id.
/// It brings the names along that it uses.
pub fn teller(id: &str) -> String {
    let names = format!("xmlns:xdr=\"{PLACED}\" xmlns:a=\"{DRAWING}\" xmlns:r=\"{RELATED}\"");
    let placed = placed(0, 104_857, &Source::Web(id.into()), TINY, TINY);
    placed.replacen(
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

/// A name that Excel takes for a sheet.
fn sheet_name(title: &str) -> String {
    let letters = title.chars().filter(|c| !"[]:*?/\\".contains(*c));
    let name: String = letters.take(31).collect();
    let name = name.trim_matches([' ', '\'']);
    // Excel keeps the last one for itself.
    if name.is_empty() || name.eq_ignore_ascii_case("history") {
        return "Sheet1".into();
    }
    name.into()
}

pub fn write(sheet: &Sheet<'_>) -> Result<Vec<u8>, ApiError> {
    let mut package = Package::default();
    let mut needs = Relations::default();
    let mut pictures = Relations::default();
    let link = needs.link(sheet);
    let mut placed_ones = teller(&pictures.web("image", &sheet.picture));
    let mut rows = Rows::default();

    match &sheet.logo {
        Some(Logo::Picture(logo)) => {
            let name = package.picture("xl", "logo", logo.data, logo.is_png);
            let id = pictures.part("image", &format!("../media/{name}"));
            let (width, height) = size_of_logo(logo);
            placed_ones += &placed(rows.count, 2, &Source::Inside(id), width, height);
            rows.next(Some(48.0), "");
        }
        Some(Logo::Name { name, .. }) if !name.is_empty() => {
            let cell = rows.cell(0, name, Looks::Name);
            rows.next(None, &cell);
        }
        _ => {}
    }
    if !sheet.title.is_empty() {
        let cell = rows.cell(0, &sheet.title, Looks::Title);
        rows.next(Some(27.0), &cell);
        rows.next(None, "");
    }
    let mut had_table = false;
    for line in sheet.lines() {
        if is_empty(line) {
            rows.next(None, "");
            had_table = false;
            continue;
        }
        let cells = cells(line, &sheet.link);
        let is_table = cells.len() > 1;
        let looks = if is_table && !had_table {
            Looks::Head
        } else {
            Looks::Plain
        };
        had_table = is_table;
        let mut xml = String::new();
        for (column, cell) in cells.iter().enumerate() {
            let looks = if cell.is_link { Looks::Link } else { looks };
            xml += &rows.cell(column, &cell.text, looks);
            if cell.is_link {
                rows.link(column, &link);
            }
            if is_table {
                rows.wide(column, &cell.text);
            }
        }
        rows.next(None, &xml);
    }
    if !sheet.button.is_empty() {
        rows.next(None, "");
        rows.link(0, &link);
        let cell = rows.cell(0, &sheet.button, Looks::Button);
        rows.wide(0, &sheet.button);
        rows.next(Some(24.0), &cell);
    }
    if let Some(code) = code_of(sheet) {
        rows.next(None, "");
        let name = package.picture("xl", "code", &code, true);
        let id = pictures.part("image", &format!("../media/{name}"));
        let side = units(110.0);
        placed_ones += &placed(rows.count, 3, &Source::Inside(id), side, side);
    }

    let drawing_id = needs.part("drawing", "../drawings/drawing1.xml");
    let cols: String = (1..)
        .zip(&rows.widths)
        .map(|(n, longest)| {
            let width = (longest + 3).clamp(12, 60);
            format!("<col min=\"{n}\" max=\"{n}\" width=\"{width}\" customWidth=\"1\"/>")
        })
        .collect();
    let cols = if cols.is_empty() {
        cols
    } else {
        format!("<cols>{cols}</cols>")
    };
    let links = match rows.links.as_str() {
        "" => String::new(),
        links => format!("<hyperlinks>{links}</hyperlinks>"),
    };
    let first = format!(
        "{HEAD}<worksheet xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\"><sheetViews><sheetView \
         showGridLines=\"0\" workbookViewId=\"0\"/></sheetViews>\
         <sheetFormatPr defaultRowHeight=\"15\"/>{cols}<sheetData>{}</sheetData>{links}\
         <pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" header=\"0.3\" \
         footer=\"0.3\"/><drawing r:id=\"{drawing_id}\"/></worksheet>",
        rows.xml
    );
    let mut book = Relations::default();
    let id = book.part("worksheet", "worksheets/sheet1.xml");
    book.part("styles", "styles.xml");
    let name = escaped(&sheet_name(&sheet.title));
    let workbook = format!(
        "{HEAD}<workbook xmlns=\"{EXCEL}\" xmlns:r=\"{RELATED}\"><bookViews><workbookView/>\
         </bookViews><sheets><sheet name=\"{name}\" sheetId=\"1\" r:id=\"{id}\"/></sheets>\
         </workbook>"
    );
    package.add("xl/workbook.xml", &format!("{KIND}.sheet.main"), workbook);
    package.file("xl/_rels/workbook.xml.rels", book.xml().into_bytes());
    package.add(
        "xl/worksheets/sheet1.xml",
        &format!("{KIND}.worksheet"),
        first,
    );
    let of_sheet = needs.xml().into_bytes();
    package.file("xl/worksheets/_rels/sheet1.xml.rels", of_sheet);
    let kind = "officedocument.drawing";
    package.add("xl/drawings/drawing1.xml", kind, drawing(&placed_ones));
    let of_drawing = pictures.xml().into_bytes();
    package.file("xl/drawings/_rels/drawing1.xml.rels", of_drawing);
    let styles = styles(&sheet.colour.hex(), sheet.colour.text());
    package.add("xl/styles.xml", &format!("{KIND}.styles"), styles);
    package.finish("xl/workbook.xml", sheet)
}

/// In the order of [`Looks`].
fn styles(colour: &str, on_colour: &str) -> String {
    let font = |size: u32, looks: &str, colour: &str| {
        format!(
            "<font>{looks}<sz val=\"{size}\"/><color rgb=\"FF{colour}\"/><name val=\"Calibri\"/>\
             <family val=\"2\"/></font>"
        )
    };
    let fonts = [
        font(11, "", "1F2933"),
        font(18, "<b/>", colour),
        font(11, "<b/>", "1F2933"),
        font(11, "<u/>", "0563C1"),
        font(11, "<b/>", on_colour),
        font(11, "<b/>", colour),
    ];
    let line = "<border><left/><right/><top/><bottom style=\"thin\"><color rgb=\"FF9AA5B1\"/>\
                </bottom><diagonal/></border>";
    let cell = |font: usize, fill: usize, border: usize| {
        format!(
            "<xf numFmtId=\"0\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" \
             xfId=\"0\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\"/>"
        )
    };
    let cells = [
        cell(0, 0, 0),
        cell(1, 0, 0),
        cell(2, 0, 1),
        cell(3, 0, 0),
        cell(4, 2, 0),
        cell(5, 0, 0),
    ];
    format!(
        "{HEAD}<styleSheet xmlns=\"{EXCEL}\"><fonts count=\"{}\">{}</fonts><fills count=\"3\">\
         <fill><patternFill patternType=\"none\"/></fill><fill><patternFill \
         patternType=\"gray125\"/></fill><fill><patternFill patternType=\"solid\"><fgColor \
         rgb=\"FF{colour}\"/><bgColor indexed=\"64\"/></patternFill></fill></fills>\
         <borders count=\"2\"><border><left/><right/><top/><bottom/><diagonal/></border>{line}\
         </borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" \
         borderId=\"0\"/></cellStyleXfs><cellXfs count=\"{}\">{}</cellXfs><cellStyles count=\"1\">\
         <cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
        fonts.len(),
        fonts.concat(),
        cells.len(),
        cells.concat()
    )
}
