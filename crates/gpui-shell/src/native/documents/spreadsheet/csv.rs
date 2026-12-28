use super::*;
use std::{io::Read, path::Path};

pub(crate) fn load_csv(path: &Path) -> Option<Workbook> {
    const MAX: u64 = 8 * 1024 * 1024;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > MAX || data.contains(&0) {
        return None;
    }
    let source = std::str::from_utf8(&data)
        .ok()?
        .trim_start_matches('\u{feff}');
    parse(path.file_name()?.to_string_lossy().into_owned(), source)
}

fn parse(name: String, source: &str) -> Option<Workbook> {
    let mut chars = source.chars().peekable();
    let mut field = String::new();
    let mut quoted = false;
    let mut cells = HashMap::new();
    let (mut row, mut col, mut cols) = (0, 0, 0);
    let mut widths = HashMap::new();
    let mut heights = HashMap::new();
    loop {
        let ch = chars.next();
        match ch {
            Some('"') if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            Some('"') if quoted || field.is_empty() => quoted = !quoted,
            Some(c) if quoted || !matches!(c, ',' | '\r' | '\n') => field.push(c),
            None if quoted => return None,
            None if field.is_empty() && col == 0 => break,
            _ => {
                if row >= 100_000 || col >= 16384 || cells.len() >= 150_000 {
                    return None;
                }
                let lines = field.lines().count().max(1);
                if lines > 1 {
                    let h = (lines as f32 * 18. + 6.).min(360.);
                    let prev = heights.entry(row).or_insert(25f32);
                    *prev = prev.max(h);
                }
                let w = (field
                    .chars()
                    .take(30)
                    .map(|c| if c.is_ascii() { 7. } else { 14. })
                    .sum::<f32>()
                    + 16.)
                    .min(280.);
                let prev = widths.entry(col).or_insert(96f32);
                *prev = prev.max(w);
                cells.insert(
                    (row, col),
                    Cell {
                        text: std::mem::take(&mut field).into(),
                        style: Style {
                            wrap: lines > 1,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
                col += 1;
                cols = cols.max(col);
                if ch != Some(',') {
                    if ch == Some('\r') && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row += 1;
                    col = 0;
                }
                if ch.is_none() {
                    break;
                }
            }
        }
    }
    Some(Workbook {
        active: 0,
        sheets: vec![Sheet {
            name,
            cells,
            merges: vec![],
            rows: offsets(row.max(48), 25., heights),
            cols: offsets(cols.max(20), 96., widths),
        }],
    })
}

#[test]
fn csv_preserves_quotes_newlines_and_empty_columns() {
    let book = parse("a.csv".into(), "a,\"b,c\",\"d\"\"e\"\r\n1,\"two\nlines\",").expect("csv");
    let cells = &book.sheets[0].cells;
    assert_eq!(cells.len(), 6);
    assert_eq!(cells[&(0, 1)].text.as_ref(), "b,c");
    assert_eq!(cells[&(0, 2)].text.as_ref(), "d\"e");
    assert_eq!(cells[&(1, 1)].text.as_ref(), "two\nlines");
    assert!(cells[&(1, 2)].text.is_empty());
}
