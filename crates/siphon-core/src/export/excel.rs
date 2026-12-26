//! All tables in one Excel file, made in memory.

use rust_xlsxwriter::{ColNum, Format, FormatBorder, RowNum, Workbook, Worksheet, XlsxError};

use super::{Cell, Kind, Table};
use crate::ApiError;

/// So many rows fit below the names of the columns.
pub const ROWS_MAX: usize = 1_048_575;
/// The longest text of a cell, in the units of UTF-16.
const CELL_MAX: usize = 32_767;
/// By so many rows it is decided how wide the columns are.
const LOOKED_AT: usize = 1000;
const WIDEST: usize = 60;

fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The places where Excel would read `_x0041_` as a character with that number.
fn numbers(text: &str) -> Vec<usize> {
    let looks = |(at, _): &(usize, &str)| {
        let found = text.as_bytes().get(at + 2..at + 7);
        found.is_some_and(|f| f[..4].iter().all(u8::is_ascii_hexdigit) && f[4] == b'_')
    };
    text.match_indices("_x")
        .filter(looks)
        .map(|(at, _)| at)
        .collect()
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// As it has to be in the file, so that Excel shows what was typed. Text that is too long for a
/// cell is cut, and says so.
fn fitting(text: &str) -> String {
    let escaped = |text: &str, places: &[usize]| {
        let mut out = String::with_capacity(text.len() + 6 * places.len());
        let mut from = 0;
        for at in places {
            out += &text[from..*at];
            out += "_x005F";
            from = *at;
        }
        out + &text[from..]
    };
    let places = numbers(text);
    if units(text) + 6 * places.len() <= CELL_MAX {
        return escaped(text, &places);
    }
    let count = thousands(text.chars().count());
    let note = format!(" … (cut: {count} characters)");
    let room = CELL_MAX - units(&note);
    let (mut used, mut end) = (0, text.len());
    let mut next = places.iter().peekable();
    for (at, c) in text.char_indices() {
        used += c.len_utf16() + 6 * usize::from(next.next_if_eq(&&at).is_some());
        if used > room {
            end = at;
            break;
        }
    }
    let kept = &text[..end];
    escaped(kept, &numbers(kept)) + &note
}

struct Formats {
    head: Format,
    /// It stays text when somebody opens the cell and closes it again.
    text: Format,
    number: Format,
    share: Format,
    time: Format,
    day: Format,
}

impl Formats {
    fn new() -> Self {
        Self {
            head: Format::new()
                .set_bold()
                .set_border_bottom(FormatBorder::Thin),
            text: Format::new().set_quote_prefix(),
            number: Format::new().set_num_format("#,##0"),
            share: Format::new().set_num_format("0.0%"),
            time: Format::new().set_num_format("yyyy-mm-dd hh:mm:ss"),
            day: Format::new().set_num_format("yyyy-mm-dd"),
        }
    }
}

fn place(row: usize, column: usize) -> Result<(RowNum, ColNum), XlsxError> {
    let row = RowNum::try_from(row).map_err(|_| XlsxError::RowColumnLimitError)?;
    let column = ColNum::try_from(column).map_err(|_| XlsxError::RowColumnLimitError)?;
    Ok((row, column))
}

fn width(cell: &Cell) -> usize {
    match cell {
        Cell::Empty => 0,
        Cell::Text(text) => text.chars().take(WIDEST).count(),
        Cell::Number(_) | Cell::Share(_) => 8,
        Cell::Time(_) => 19,
        Cell::Day(_) => 10,
    }
}

fn fill(sheet: &mut Worksheet, table: Table, f: &Formats) -> Result<(), XlsxError> {
    sheet.set_name(table.kind.name())?;
    sheet.set_freeze_panes(1, 0)?;
    let is_list = table.kind != Kind::Summary;
    for (n, name) in table.columns.iter().enumerate() {
        let (row, column) = place(0, n)?;
        sheet.write_string_with_format(row, column, fitting(name), &f.head)?;
        let cells = table.rows.iter().take(LOOKED_AT).filter_map(|r| r.get(n));
        let widest = cells.map(width).max().unwrap_or(0);
        // A list has a button beside each name.
        let name = name.chars().count() + if is_list { 3 } else { 0 };
        let width = widest.max(name).clamp(6, WIDEST) + 2;
        sheet.set_column_width(column, u32::try_from(width).unwrap_or(10))?;
    }
    if is_list && !table.rows.is_empty() && !table.columns.is_empty() {
        let (last, column) = place(table.rows.len(), table.columns.len() - 1)?;
        sheet.autofilter(0, 0, last, column)?;
    }
    for (row, cells) in (1..).zip(table.rows) {
        for (column, cell) in cells.into_iter().enumerate() {
            let (row, column) = place(row, column)?;
            match cell {
                Cell::Empty => continue,
                Cell::Text(text) => {
                    let text = fitting(&text);
                    if text.starts_with(['=', '+', '-', '@']) {
                        sheet.write_string_with_format(row, column, text, &f.text)?
                    } else {
                        sheet.write_string(row, column, text)?
                    }
                }
                Cell::Number(n) => {
                    sheet.write_number_with_format(row, column, n as f64, &f.number)?
                }
                Cell::Share(s) => sheet.write_number_with_format(row, column, s, &f.share)?,
                Cell::Time(at) => {
                    sheet.write_datetime_with_format(row, column, at.naive_local(), &f.time)?
                }
                Cell::Day(day) => sheet.write_datetime_with_format(row, column, day, &f.day)?,
            };
        }
    }
    Ok(())
}

pub fn write(tables: Vec<Table>) -> Result<Vec<u8>, ApiError> {
    let mut book = Workbook::new();
    let formats = Formats::new();
    for table in tables {
        fill(book.add_worksheet(), table, &formats).map_err(ApiError::internal)?;
    }
    book.save_to_buffer().map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excel_shows_what_was_typed() {
        assert_eq!(fitting("plain _x text_"), "plain _x text_");
        assert_eq!(fitting("_x0041_"), "_x005F_x0041_");
        assert_eq!(fitting("a_x00e9_x0041_"), "a_x005F_x00e9_x005F_x0041_");
        assert_eq!(fitting("_x00zz_ _xł041_"), "_x00zz_ _xł041_");
    }

    #[test]
    fn long_text_is_cut_where_a_cell_ends() {
        let fits = "x".repeat(CELL_MAX);
        assert_eq!(fitting(&fits), fits);
        for long in [
            "x".repeat(CELL_MAX + 1),
            // Two units each.
            "🔑".repeat(CELL_MAX / 2 + 1),
            "_x0041_".repeat(CELL_MAX / 7),
        ] {
            let cut = fitting(&long);
            assert!(units(&cut) <= CELL_MAX, "{}", units(&cut));
            assert!(units(&cut) > CELL_MAX - 20, "{}", units(&cut));
            assert!(cut.ends_with(" characters)"));
        }
    }
}
