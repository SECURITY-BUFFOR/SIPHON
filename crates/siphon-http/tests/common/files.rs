//! Reads the files that SIPHON makes of results.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use calamine::{Data, Reader, Xlsx};

/// Every cell of every sheet, as text, by the name of the sheet.
pub struct Book {
    pub sheets: HashMap<String, Vec<Vec<Data>>>,
    /// The parts of the file, unpacked.
    pub raw: String,
}

impl Book {
    pub fn of(data: &[u8]) -> Self {
        let mut book: Xlsx<_> = calamine::open_workbook_from_rs(Cursor::new(data)).unwrap();
        let sheets = book.worksheets().into_iter();
        let rows = |r: calamine::Range<Data>| r.rows().map(<[Data]>::to_vec).collect();
        let sheets = sheets.map(|(name, range)| (name, rows(range))).collect();
        let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
        let mut raw = String::new();
        for n in 0..zip.len() {
            zip.by_index(n).unwrap().read_to_string(&mut raw).unwrap();
        }
        Self { sheets, raw }
    }

    pub fn rows(&self, sheet: &str) -> &[Vec<Data>] {
        let rows = self.sheets.get(sheet);
        rows.unwrap_or_else(|| panic!("no sheet {sheet}: {:?}", self.sheets.keys()))
    }

    /// The rows below the names of the columns, each with its cells by the name of the column.
    pub fn table(&self, sheet: &str) -> Vec<HashMap<String, Data>> {
        let (names, rows) = self.rows(sheet).split_first().unwrap();
        let row = |r: &Vec<Data>| {
            let cells = names.iter().map(ToString::to_string).zip(r.iter().cloned());
            cells.collect()
        };
        rows.iter().map(row).collect()
    }

    /// The value beside this name in the summary.
    pub fn says(&self, name: &str) -> String {
        let mut all = self.rows("Summary").iter();
        let row = all.find(|r| r[0] == *name);
        row.unwrap_or_else(|| panic!("no {name}"))[1].to_string()
    }
}

pub fn number(cell: &Data) -> f64 {
    use calamine::DataType;
    cell.as_f64()
        .unwrap_or_else(|| panic!("no number: {cell:?}"))
}
