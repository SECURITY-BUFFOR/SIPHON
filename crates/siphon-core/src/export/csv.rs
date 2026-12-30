//! One table for other programs.

use chrono::SecondsFormat;

use super::{Cell, Table};
use crate::ApiError;

/// Spreadsheets run a cell that begins with one of these signs, also in the wide letters of East
/// Asian keyboards. With an apostrophe before it they show it. Where `;` or a tab separates cells,
/// one of them can begin in the middle of a text.
fn harmless(text: &str) -> String {
    let mut done = String::with_capacity(text.len() + 1);
    let mut begins = true;
    for (place, c) in text.char_indices() {
        let sign = matches!(c, '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠');
        let first = place == 0 && matches!(c, '\t' | '\r' | '\n');
        if first || begins && sign {
            done.push('\'');
        }
        done.push(c);
        let separates = matches!(c, ';' | '\t' | '\r' | '\n');
        begins = separates || begins && (c == '"' || c.is_whitespace());
    }
    done
}

/// Takes back what [`harmless`] has put into a cell.
pub fn plain(text: &str) -> String {
    let mut done = String::with_capacity(text.len());
    let mut begins = true;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let sign = |c: &char| matches!(c, '=' | '+' | '-' | '@' | '＝' | '＋' | '－' | '＠');
        if begins && c == '\'' && rest.peek().is_some_and(sign) {
            continue;
        }
        done.push(c);
        let separates = matches!(c, ';' | '\t' | '\r' | '\n');
        begins = separates || begins && (c == '"' || c.is_whitespace());
    }
    done
}

fn cell(cell: &Cell) -> String {
    match cell {
        Cell::Empty => String::new(),
        Cell::Text(text) => harmless(text),
        Cell::Number(n) => n.to_string(),
        Cell::Share(share) => format!("{share:.4}"),
        Cell::Time(at) => at.to_rfc3339_opts(SecondsFormat::Secs, false),
        Cell::Day(day) => day.to_string(),
    }
}

/// With the mark by which Excel knows that this is UTF-8.
pub fn write(table: &Table) -> Result<Vec<u8>, ApiError> {
    lines(&table.columns, &table.rows, b',')
}

pub fn lines(columns: &[String], rows: &[Vec<Cell>], separator: u8) -> Result<Vec<u8>, ApiError> {
    let mut writer = ::csv::WriterBuilder::new()
        .delimiter(separator)
        .terminator(::csv::Terminator::CRLF)
        .from_writer("\u{feff}".as_bytes().to_vec());
    let columns = columns.iter().map(|c| harmless(c));
    writer.write_record(columns).map_err(ApiError::internal)?;
    for row in rows {
        let row = row.iter().map(cell);
        writer.write_record(row).map_err(ApiError::internal)?;
    }
    writer.into_inner().map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::Kind;

    #[test]
    fn programs_read_each_cell_as_what_it_is() {
        let at = "2026-07-01T10:00:00Z".parse::<chrono::DateTime<chrono::Utc>>();
        let at = at.unwrap().with_timezone(&chrono_tz::Europe::Warsaw);
        let row = vec![
            Cell::Text("a, \"b\"".into()),
            Cell::Number(-3),
            Cell::Share(1.0 / 3.0),
            Cell::Time(at),
            Cell::Empty,
            Cell::Text("＝1".into()),
        ];
        let table = Table {
            kind: Kind::People,
            columns: vec![
                "-x".into(),
                "b".into(),
                "c".into(),
                "d".into(),
                "e".into(),
                "f".into(),
            ],
            rows: vec![row],
        };
        let text = String::from_utf8(write(&table).unwrap()).unwrap();
        let expected = "\u{feff}'-x,b,c,d,e,f\r\n\
             \"a, \"\"b\"\"\",-3,0.3333,2026-07-01T12:00:00+02:00,,'＝1\r\n";
        assert_eq!(text, expected);
    }

    /// In many countries `;` separates cells, and there a quote in the middle of one means nothing.
    #[test]
    fn nothing_runs_when_a_program_separates_cells_elsewhere() {
        for (typed, shown) in [
            ("=1", "'=1"),
            ("ok;=1+1", "ok;'=1+1"),
            ("ok\n=1+1;", "ok\n'=1+1;"),
            ("ok\r\n@x", "ok\r\n'@x"),
            ("a\t+1;-2", "a\t'+1;'-2"),
            ("a; \"=1", "a; \"'=1"),
            (" \"=1", " \"'=1"),
            ("a;\u{a0}＝1", "a;\u{a0}'＝1"),
            ("\t=1", "'\t'=1"),
            // Nothing begins here.
            ("1 = 1, -2 and a@b.c", "1 = 1, -2 and a@b.c"),
            ("yes; no", "yes; no"),
            ("'tis; 'ok'", "'tis; 'ok'"),
            ("", ""),
        ] {
            assert_eq!(harmless(typed), shown, "{typed:?}");
            // Except for the tab, which no cell of an import has.
            if !typed.starts_with('\t') {
                assert_eq!(plain(shown), typed, "{shown:?}");
            }
        }
    }
}
