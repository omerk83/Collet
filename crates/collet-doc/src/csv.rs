//! Comma-separated values (RFC 4180), as design tables are exchanged with spreadsheets.

/// The rows of `text`. Cells may be quoted, and then hold separators and line breaks; a quote
/// inside is written twice. The separator is the comma, or the semicolon or tab if the first
/// line has one of those and no comma (spreadsheets in some locales). A byte order mark and
/// empty lines are skipped.
pub fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first = text.lines().next().unwrap_or_default();
    let separator = [';', '\t']
        .into_iter()
        .find(|&c| !first.contains(',') && first.contains(c))
        .unwrap_or(',');
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                '"' => quoted = false,
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' if cell.is_empty() => quoted = true,
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == separator => row.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err("a quoted cell is not closed".to_owned());
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    for cell in rows.iter_mut().flatten() {
        // The mark [`write`] puts before what a spreadsheet would run.
        if cell.strip_prefix('\'').is_some_and(is_formula) {
            cell.remove(0);
        }
    }
    Ok(rows)
}

/// Whether a spreadsheet would run the cell. A signed number, with or without a unit
/// (`-5`, `-2.5 mm`), is not a formula.
fn is_formula(cell: &str) -> bool {
    if cell.starts_with(['=', '@', '\t', '\r']) {
        return true;
    }
    if !cell.starts_with(['+', '-']) {
        return false;
    }
    let number = cell[1..]
        .trim_end_matches(|c: char| c.is_alphabetic() || c == '\u{b0}' || c == '"')
        .trim_end();
    number.parse::<f64>().is_err()
}

/// `rows` as CSV with commas and CRLF line ends. A cell a spreadsheet would run as a formula
/// gets a `'` before it, which [`parse`] takes off again.
pub fn write(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let marked;
            let cell = if is_formula(cell) {
                marked = format!("'{cell}");
                &marked
            } else {
                cell
            };
            if cell.contains([',', '"', '\n', '\r', ';', '\t']) {
                out.push('"');
                out.push_str(&cell.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(cell);
            }
        }
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(cells: &[&[&str]]) -> Vec<Vec<String>> {
        cells
            .iter()
            .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
            .collect()
    }

    #[test]
    fn what_is_written_reads_back() {
        let table = rows(&[
            &["Configuration", "D1@Sketch1"],
            &["a, \"b\"", "10 mm\nnext"],
            &["", "x;y"],
        ]);
        assert_eq!(parse(&write(&table)), Ok(table));
    }

    #[test]
    fn nothing_is_written_as_a_formula() {
        let table = rows(&[&[
            "=2+3", "+cmd", "-1+2", "@x", "\tz", "-5", "-2.5 mm", "plain",
        ]]);
        let text = write(&table);
        assert_eq!(text, "'=2+3,'+cmd,'-1+2,'@x,\"'\tz\",-5,-2.5 mm,plain\r\n");
        assert_eq!(parse(&text), Ok(table));
    }

    #[test]
    fn spreadsheet_variants() {
        let wanted = rows(&[&["a", "b"], &["1,5", ""]]);
        assert_eq!(parse("\u{feff}a;b\r\n1,5;\r\n\r\n"), Ok(wanted));
        assert_eq!(parse("a\tb\n1\t2"), Ok(rows(&[&["a", "b"], &["1", "2"]])));
        assert!(parse("a\n\"open").is_err());
    }
}
