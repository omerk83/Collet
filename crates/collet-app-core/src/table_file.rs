//! A design table as a file: CSV or an Excel workbook (`.xlsx`). The document only ever sees
//! CSV text (`configuration.table`, `configuration.import_csv`); this is the conversion at the
//! edge.

use std::path::Path;

use calamine::{Data, Reader, Xlsx, open_workbook};
use collet_doc::csv;
use rust_xlsxwriter::{Format, Workbook};

/// A larger file is not a design table.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

fn is_workbook(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xlsx"))
}

/// A cell as the text a person would have typed.
fn text(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Float(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// The table in the CSV or Excel file at `path`, as CSV text (the first sheet of a workbook).
pub fn read(path: &Path) -> Result<String, String> {
    let failed = |message: String| format!("reading `{}`: {message}", path.display());
    let size = std::fs::metadata(path)
        .map_err(|e| failed(e.to_string()))?
        .len();
    if size > MAX_BYTES {
        return Err(failed("the file is over 4 MB".to_owned()));
    }
    if !is_workbook(path) {
        return std::fs::read_to_string(path).map_err(|e| failed(e.to_string()));
    }
    let mut book: Xlsx<_> =
        open_workbook(path).map_err(|e: calamine::XlsxError| failed(e.to_string()))?;
    let range = book
        .worksheet_range_at(0)
        .ok_or_else(|| failed("the workbook has no sheet".to_owned()))?
        .map_err(|e| failed(e.to_string()))?;
    let rows: Vec<Vec<String>> = range
        .rows()
        .map(|row| row.iter().map(text).collect())
        .collect();
    Ok(csv::write(&rows))
}

fn workbook(table: &str) -> Result<Vec<u8>, String> {
    let rows = csv::parse(table)?;
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    let bold = Format::new().set_bold();
    let fail = |e: rust_xlsxwriter::XlsxError| e.to_string();
    for (r, row) in (0u32..).zip(&rows) {
        for (c, cell) in (0u16..).zip(row) {
            // Everything is written as text, so no cell is ever read as a formula.
            if r == 0 {
                sheet.write_string_with_format(r, c, cell, &bold)
            } else {
                sheet.write_string(r, c, cell)
            }
            .map_err(fail)?;
        }
    }
    sheet.autofit();
    book.save_to_buffer().map_err(fail)
}

/// Writes the table `csv_text` to `path`: an Excel workbook if it ends in `.xlsx`, else the CSV
/// as it is.
pub fn write(path: &Path, csv_text: &str) -> Result<(), String> {
    let failed = |message: String| format!("writing `{}`: {message}", path.display());
    let bytes = if is_workbook(path) {
        workbook(csv_text).map_err(failed)?
    } else {
        csv_text.as_bytes().to_vec()
    };
    std::fs::write(path, bytes).map_err(|e| failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_file_kinds_read_back() {
        let table = "Configuration,D1@Sketch1,$PRP@note\r\nLong,120 mm,\"=1+1, or so\"\r\n";
        for extension in ["csv", "xlsx"] {
            let path = std::env::temp_dir()
                .join(format!("collet-table-{}.{extension}", std::process::id()));
            write(&path, table).expect("writes");
            let back = read(&path).expect("reads");
            assert_eq!(csv::parse(&back), csv::parse(table), "{extension}");
            let _ = std::fs::remove_file(&path);
        }
    }
}
