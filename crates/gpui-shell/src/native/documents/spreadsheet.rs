//! Excel / CSV 只读网格。只保留实际单元格，按视口创建可见元素。
mod csv;
#[cfg(test)]
mod tests;
mod viewer;
pub(super) mod xls;
pub(crate) use csv::load_csv;

use super::ooxml::*;
use gpui::{Rgba, SharedString};
use roxmltree::Node;
use std::collections::HashMap;

pub struct Workbook {
    sheets: Vec<Sheet>,
    active: usize,
}
type Position = (usize, usize);

struct Sheet {
    name: String,
    rows: Vec<f32>,
    cols: Vec<f32>,
    cells: HashMap<Position, Cell>,
    merges: Vec<(Position, Position)>,
}

#[derive(Default, Clone, Copy)]
struct Style {
    fill: Option<Rgba>,
    ink: Option<Rgba>,
    bold: bool,
    italic: bool,
    size: Option<f32>,
    align: Option<gpui::TextAlign>,
    wrap: bool,
    borders: [bool; 4],
    format: NumberFormat,
}

#[derive(Default, Clone, Copy)]
enum NumberFormat {
    #[default]
    General,
    Decimal(usize),
    Percent(usize),
    DateTime(&'static str),
}

impl NumberFormat {
    fn builtin(id: usize) -> Self {
        match id {
            1 => Self::Decimal(0),
            2 => Self::Decimal(2),
            9 => Self::Percent(0),
            10 => Self::Percent(2),
            14..=17 => Self::DateTime("%Y-%m-%d"),
            18..=21 => Self::DateTime("%H:%M:%S"),
            22 => Self::DateTime("%Y-%m-%d %H:%M"),
            _ => Self::General,
        }
    }

    fn custom(code: &str) -> Self {
        // 常见日期和时间统一为无歧义的年月日顺序。未知格式保留原始值。
        let code = code.to_ascii_lowercase().replace(['"', '\\'], "");
        match code.as_str() {
            "0%" => Self::Percent(0),
            "0.0%" => Self::Percent(1),
            "0.00%" => Self::Percent(2),
            "h:mm" | "hh:mm" => Self::DateTime("%H:%M"),
            "h:mm:ss" | "hh:mm:ss" => Self::DateTime("%H:%M:%S"),
            _ if code.contains('y') && code.contains('m') && code.contains('d') => {
                Self::DateTime(if code.contains(":s") {
                    "%Y-%m-%d %H:%M:%S"
                } else if code.contains("h:") {
                    "%Y-%m-%d %H:%M"
                } else {
                    "%Y-%m-%d"
                })
            }
            _ => Self::General,
        }
    }
}

#[derive(Default)]
struct Cell {
    text: SharedString,
    formula: Option<SharedString>,
    style: Style,
    numeric: bool,
}

fn offsets(count: usize, default: f32, custom: HashMap<usize, f32>) -> Vec<f32> {
    let mut edges = vec![0.];
    for i in 0..count {
        edges.push(edges[i] + custom.get(&i).copied().unwrap_or(default));
    }
    edges
}

fn column(mut n: usize) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            return label;
        }
        n = n / 26 - 1;
    }
}

fn position(s: &str) -> Option<Position> {
    let letters = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(1..=3).contains(&letters) {
        return None;
    }
    let col = s[..letters].bytes().fold(0usize, |n, c| {
        n * 26 + (c.to_ascii_uppercase() - b'A' + 1) as usize
    });
    let row = s[letters..].parse::<usize>().ok()?;
    if !(1..=100_000).contains(&row) || col > 16384 {
        return None;
    }
    Some((row - 1, col - 1))
}

fn children<'a, 'b>(n: Node<'a, 'b>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    n.children().filter(move |v| v.tag_name().name() == tag)
}

fn index(n: Node<'_, '_>, key: &str) -> Option<usize> {
    attr(n, key)?.parse().ok()
}

fn rgb(n: Node<'_, '_>) -> Option<Rgba> {
    let raw = attr(n, "rgb")?;
    color(if raw.len() == 8 { raw.get(2..)? } else { raw })
}

fn styles(data: &str) -> Vec<Style> {
    let Some(doc) = xml(data) else {
        return Vec::new();
    };
    let root = doc.root_element();
    let list = |name| {
        child(root, name)
            .into_iter()
            .flat_map(|v| v.children())
            .filter(Node::is_element)
            .collect::<Vec<_>>()
    };
    let fonts = list("fonts");
    let fills = list("fills");
    let borders = list("borders");
    let custom: HashMap<_, _> = list("numFmts")
        .into_iter()
        .filter_map(|n| {
            Some((
                index(n, "numFmtId")?,
                NumberFormat::custom(attr(n, "formatCode")?),
            ))
        })
        .collect();
    list("cellXfs")
        .into_iter()
        .map(|xf| {
            let font = fonts.get(index(xf, "fontId").unwrap_or(0)).copied();
            let fill = fills
                .get(index(xf, "fillId").unwrap_or(0))
                .and_then(|n| child(*n, "patternFill"))
                .and_then(|p| child(p, "fgColor"))
                .and_then(rgb);
            let border = borders.get(index(xf, "borderId").unwrap_or(0));
            let align = child(xf, "alignment");
            let id = index(xf, "numFmtId").unwrap_or_default();
            Style {
                fill,
                ink: font.and_then(|n| child(n, "color")).and_then(rgb),
                bold: font.and_then(|n| child(n, "b")).is_some_and(enabled),
                italic: font.and_then(|n| child(n, "i")).is_some_and(enabled),
                size: font
                    .and_then(|n| child(n, "sz"))
                    .and_then(|n| decimal(n, "val"))
                    .map(|v| (v * 1.2).clamp(9., 36.)),
                align: match align.and_then(|n| attr(n, "horizontal")) {
                    Some("center" | "centerContinuous") => Some(gpui::TextAlign::Center),
                    Some("right") => Some(gpui::TextAlign::Right),
                    Some("left") => Some(gpui::TextAlign::Left),
                    _ => None,
                },
                wrap: align.is_some_and(|n| matches!(attr(n, "wrapText"), Some("1" | "true"))),
                borders: ["top", "right", "bottom", "left"].map(|key| {
                    border
                        .and_then(|n| child(*n, key))
                        .and_then(|n| attr(n, "style"))
                        .is_some_and(|s| s != "none")
                }),
                format: custom
                    .get(&id)
                    .copied()
                    .unwrap_or_else(|| NumberFormat::builtin(id)),
            }
        })
        .collect()
}

fn decimal(n: Node<'_, '_>, key: &str) -> Option<f32> {
    attr(n, key)?.parse::<f32>().ok().filter(|n| n.is_finite())
}

fn rich_text(n: Node<'_, '_>) -> SharedString {
    n.descendants()
        .filter(|v| v.tag_name().name() == "t")
        .filter_map(|v| v.text())
        .collect::<String>()
        .into()
}

fn display_number(raw: &str, format: NumberFormat, epoch1904: bool) -> SharedString {
    let Ok(v) = raw.parse::<f64>() else {
        return raw.to_owned().into();
    };
    match format {
        NumberFormat::Decimal(precision) => format!("{v:.precision$}"),
        NumberFormat::Percent(precision) => format!("{:.precision$}%", 100. * v),
        NumberFormat::DateTime(pattern) if (0.0..3_000_000.).contains(&v) => {
            let base = if epoch1904 {
                (1904, 1, 1)
            } else if v < 60. {
                (1899, 12, 31)
            } else {
                (1899, 12, 30)
            };
            let Some(date) = chrono::NaiveDate::from_ymd_opt(base.0, base.1, base.2)
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .and_then(|d| {
                    d.checked_add_signed(chrono::Duration::seconds((v * 86400.).round() as i64))
                })
            else {
                return raw.to_owned().into();
            };
            date.format(pattern).to_string()
        }
        _ => raw.to_owned(),
    }
    .into()
}

fn sheet(
    name: String,
    data: &str,
    strings: &[SharedString],
    formats: &[Style],
    epoch1904: bool,
) -> Option<Sheet> {
    let doc = xml(data)?;
    let root = doc.root_element();
    let mut widths = HashMap::new();
    let mut heights = HashMap::new();
    let mut cells = HashMap::new();
    let mut merges = Vec::new();
    let (mut rows, mut cols) = (48, 20);
    let mut remaining = 32768usize;
    for c in child(root, "cols")
        .into_iter()
        .flat_map(|n| children(n, "col"))
    {
        let from = index(c, "min")?.checked_sub(1)?;
        let to = index(c, "max")?.min(16384);
        remaining = remaining.checked_sub(to.checked_sub(from)?)?;
        let w = if matches!(attr(c, "hidden"), Some("1" | "true")) {
            0.
        } else {
            (decimal(c, "width").unwrap_or(12.) * 7.5 + 5.).clamp(12., 1200.)
        };
        for i in from..to {
            widths.insert(i, w);
        }
    }
    let mut next_row = 0;
    for row in children(child(root, "sheetData")?, "row") {
        let r = index(row, "r").unwrap_or(next_row + 1).checked_sub(1)?;
        if r >= 100_000 {
            return None;
        }
        next_row = r + 1;
        if matches!(attr(row, "hidden"), Some("1" | "true")) {
            heights.insert(r, 0.);
        } else if let Some(ht) = decimal(row, "ht") {
            heights.insert(r, (ht * 4. / 3.).clamp(12., 800.));
        }
        let mut next_col = 0;
        for c in children(row, "c") {
            let pos = match attr(c, "r") {
                Some(a) => position(a)?,
                None => (r, next_col),
            };
            if pos.1 >= 16384 {
                return None;
            }
            next_col = pos.1 + 1;
            rows = rows.max(pos.0 + 1);
            cols = cols.max(next_col);
            let style = formats
                .get(index(c, "s").unwrap_or(0))
                .copied()
                .unwrap_or_default();
            let raw = child(c, "v").and_then(|v| v.text()).unwrap_or("");
            let formula = child(c, "f")
                .and_then(|v| v.text())
                .map(|f| SharedString::from(format!("={f}")));
            let kind = attr(c, "t").unwrap_or("n");
            let text = match kind {
                "inlineStr" => child(c, "is").map(rich_text).unwrap_or_default(),
                _ if raw.is_empty() => formula.clone().unwrap_or_default(),
                "s" => strings.get(raw.parse::<usize>().ok()?)?.clone(),
                "b" => {
                    if raw == "1" {
                        "TRUE".into()
                    } else {
                        "FALSE".into()
                    }
                }
                "n" => display_number(raw, style.format, epoch1904),
                _ => raw.to_owned().into(),
            };
            cells.insert(
                pos,
                Cell {
                    text,
                    style,
                    formula,
                    numeric: kind == "n" && !raw.is_empty(),
                },
            );
        }
    }
    if let Some(ranges) = child(root, "mergeCells") {
        for item in children(ranges, "mergeCell") {
            let (a, b) = attr(item, "ref")?.split_once(':')?;
            let (a, b) = (position(a)?, position(b)?);
            if b.0 < a.0 || b.1 < a.1 || merges.len() >= 4096 {
                return None;
            }
            rows = rows.max(b.0 + 1);
            cols = cols.max(b.1 + 1);
            merges.push((a, b));
        }
    }
    Some(Sheet {
        name,
        rows: offsets(rows, 25., heights),
        cols: offsets(cols, 96., widths),
        cells,
        merges,
    })
}

pub(crate) fn read(archive: &mut Archive) -> Option<Workbook> {
    let mut budget = 16 * 1024 * 1024;
    let source = part(archive, "xl/workbook.xml", &mut budget)?;
    let doc = xml(&source)?;
    let root = doc.root_element();
    let paths = links(archive, "xl/workbook.xml", &mut budget);
    let formats = styles(&part(archive, "xl/styles.xml", &mut budget).unwrap_or_default());
    let mut strings = vec![];
    if let Some(data) = part(archive, "xl/sharedStrings.xml", &mut budget) {
        let tree = xml(&data)?;
        strings.extend(children(tree.root_element(), "si").map(rich_text));
    }
    let epoch1904 = child(root, "workbookPr")
        .is_some_and(|n| matches!(attr(n, "date1904"), Some("true" | "1")));
    let selected = child(root, "bookViews")
        .and_then(|n| child(n, "workbookView"))
        .and_then(|n| index(n, "activeTab"));
    let mut sheets = Vec::new();
    let mut active = 0;
    let mut remaining = 400_000usize;
    for (i, s) in children(child(root, "sheets")?, "sheet").enumerate() {
        if matches!(attr(s, "state"), Some("hidden" | "veryHidden")) {
            continue;
        }
        let path = paths.get(attr(s, "id")?)?;
        if !path.starts_with("xl/worksheets/") {
            continue;
        }
        if sheets.len() >= 128 {
            return None;
        }
        if selected == Some(i) {
            active = sheets.len();
        }
        let data = part(archive, path, &mut budget)?;
        let tab = sheet(
            attr(s, "name")?.to_owned(),
            &data,
            &strings,
            &formats,
            epoch1904,
        )?;
        remaining = remaining.checked_sub(tab.cells.len() + tab.rows.len() + tab.cols.len())?;
        sheets.push(tab);
    }
    (!sheets.is_empty()).then_some(Workbook { sheets, active })
}
