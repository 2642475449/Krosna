//! BIFF8。按 BoundSheet8 指向的子流读取，公式仅使用保存时的缓存值。
use super::*;
use crate::documents::legacy::{rgb_bytes, u16_at as h, u32_at as u, utf16, Storage};
use windows::core::w;

fn record<'a>(bytes: &mut &'a [u8]) -> Option<(u16, &'a [u8])> {
    let kind = h(bytes, 0)?;
    let end = 4 + h(bytes, 2)? as usize;
    let data = bytes.get(4..end)?;
    *bytes = bytes.get(end..)?;
    Some((kind, data))
}

fn string(bytes: &[u8], len: usize) -> Option<String> {
    if bytes.first()? & 1 != 0 {
        Some(utf16(bytes.get(1..1 + len * 2)?))
    } else {
        Some(
            bytes
                .get(1..1 + len)?
                .iter()
                .copied()
                .map(char::from)
                .collect(),
        )
    }
}

// SST 的字符数据跨 CONTINUE 时，新记录的首字节会重新指定字符宽度。
struct Strings<'a, 'b> {
    chunk: &'a [u8],
    rest: &'b mut &'a [u8],
}
impl Strings<'_, '_> {
    fn next(&mut self) -> Option<()> {
        let (kind, data) = record(self.rest)?;
        if kind != 0x3c || data.is_empty() {
            return None;
        }
        self.chunk = data;
        Some(())
    }
    fn byte(&mut self) -> Option<u8> {
        if self.chunk.is_empty() {
            self.next()?
        }
        let (v, rest) = self.chunk.split_first()?;
        self.chunk = rest;
        Some(*v)
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }
    fn text(&mut self) -> Option<SharedString> {
        let len = self.word()? as usize;
        let flags = self.byte()?;
        let runs = if flags & 8 != 0 {
            self.word()? as usize
        } else {
            0
        };
        let extra = if flags & 4 != 0 {
            self.word()? as usize + ((self.word()? as usize) << 16)
        } else {
            0
        };
        let mut wide = flags & 1 != 0;
        let mut chars = Vec::with_capacity(len);
        for _ in 0..len {
            if self.chunk.is_empty() {
                self.next()?;
                wide = self.byte()? & 1 != 0;
            }
            chars.push(if wide {
                self.word()?
            } else {
                self.byte()? as u16
            });
        }
        let mut skip = runs * 4 + extra;
        while skip > 0 {
            if self.chunk.is_empty() {
                self.next()?;
            }
            let n = skip.min(self.chunk.len());
            self.chunk = &self.chunk[n..];
            skip -= n;
        }
        Some(String::from_utf16_lossy(&chars).into())
    }
}

fn rk(v: u32) -> f64 {
    let n = if v & 2 != 0 {
        ((v as i32) >> 2) as f64
    } else {
        f64::from_bits(((v & !3) as u64) << 32)
    };
    if v & 1 == 0 {
        n
    } else {
        n / 100.
    }
}
fn boolean(v: u8, error: bool) -> SharedString {
    if !error {
        return if v == 0 { "FALSE" } else { "TRUE" }.into();
    }
    match v {
        0 => "#NULL!",
        7 => "#DIV/0!",
        15 => "#VALUE!",
        23 => "#REF!",
        29 => "#NAME?",
        36 => "#NUM!",
        42 => "#N/A",
        _ => "#ERROR!",
    }
    .into()
}

#[derive(Default)]
struct Globals<'a> {
    strings: Vec<SharedString>,
    fonts: Vec<&'a [u8]>,
    formats: HashMap<usize, NumberFormat>,
    palette: Vec<Rgba>,
    xfs: Vec<&'a [u8]>,
    epoch: bool,
}

impl Globals<'_> {
    fn color(&self, i: u16) -> Option<Rgba> {
        if !(8..64).contains(&i) {
            return None;
        }
        let idx = i as usize - 8;
        self.palette.get(idx).copied().or_else(|| {
            [
                0x000000, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff,
                0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080,
                0x9999ff, 0x993366, 0xffffcc, 0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff,
                0x000080, 0xff00ff, 0xffff00, 0x00ffff, 0x800080, 0x800000, 0x008080, 0x0000ff,
                0x00ccff, 0xccffff, 0xccffcc, 0xffff99, 0x99ccff, 0xff99cc, 0xcc99ff, 0xffcc99,
                0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900, 0xff6600, 0x666699, 0x969696,
                0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
            ]
            .get(idx)
            .copied()
            .map(gpui::rgb)
        })
    }

    fn style(&self, xf: &[u8]) -> Option<Style> {
        let font = h(xf, 0)? as usize;
        let id = h(xf, 2)? as usize;
        let align = *xf.get(6)?;
        let edges = h(xf, 10)?;
        let mut style = Style {
            wrap: align & 8 != 0,
            align: match align & 7 {
                1 => Some(gpui::TextAlign::Left),
                2 | 6 => Some(gpui::TextAlign::Center),
                3 => Some(gpui::TextAlign::Right),
                _ => None,
            },
            borders: [8, 4, 12, 0].map(|shift| (edges >> shift) & 15 != 0),
            format: self
                .formats
                .get(&id)
                .copied()
                .unwrap_or_else(|| NumberFormat::builtin(id)),
            ..Default::default()
        };
        if xf.get(17)? >> 2 != 0 {
            style.fill = self.color(h(xf, 18)? & 127);
        }
        // BIFF 保留了字体索引 4。
        if let Some(f) = self.fonts.get(if font > 4 { font - 1 } else { font }) {
            style.size = Some((h(f, 0)? as f32 / 15.).clamp(9., 36.));
            style.italic = h(f, 2)? & 2 != 0;
            style.ink = self.color(h(f, 4)?);
            style.bold = h(f, 6)? >= 600;
        }
        Some(style)
    }
}

// Excel 将调色板之外的原始 RGB 保存在 XFExt，按 XF 索引覆盖近似色。
fn extended_colors(styles: &mut [Style], data: &[u8]) -> Option<()> {
    let style = styles.get_mut(h(data, 14)? as usize)?;
    let mut props = data.get(20..)?;
    for _ in 0..h(data, 18)? {
        let len = h(props, 2)? as usize;
        if len < 4 {
            return None;
        }
        let prop = props.get(..len)?;
        if prop.len() >= 12 && h(prop, 4)? == 2 {
            match h(prop, 0)? {
                4 => style.fill = rgb_bytes(&prop[8..]),
                13 => style.ink = rgb_bytes(&prop[8..]),
                _ => {}
            }
        }
        props = &props[len..];
    }
    Some(())
}

pub(in crate::documents) fn read(file: &Storage) -> Option<Workbook> {
    let bytes = file
        .stream(w!("Workbook"), 32)
        .or_else(|| file.stream(w!("Book"), 32))?;
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> Option<Workbook> {
    let mut rest = bytes;
    let (kind, bof) = record(&mut rest)?;
    if kind != 0x809 || h(bof, 0)? != 0x600 || h(bof, 2)? != 5 {
        return None;
    }
    let mut g = Globals::default();
    let mut extensions = Vec::new();
    let mut tabs = vec![];
    let mut selected = 0;
    let mut remaining = 400_000usize;
    loop {
        let (id, d) = record(&mut rest)?;
        remaining = remaining.checked_sub(1)?;
        match id {
            0x0a => break,
            0x2f => return None, // FilePass
            0x22 => g.epoch = h(d, 0)? != 0,
            0x3d => selected = h(d, 10)? as usize,
            0x85 => {
                if tabs.len() >= 256 {
                    return None;
                }
                tabs.push((
                    u(d, 0)? as usize,
                    h(d, 4)? == 0,
                    string(d.get(7..)?, *d.get(6)? as usize)?,
                ));
            }
            0x31 => g.fonts.push(d),
            0xe0 => g.xfs.push(d),
            0x87d => extensions.push(d),
            0x41e => {
                g.formats.insert(
                    h(d, 0)? as usize,
                    NumberFormat::custom(&string(d.get(4..)?, h(d, 2)? as usize)?),
                );
            }
            0x92 => {
                g.palette = d
                    .get(2..)?
                    .chunks_exact(4)
                    .take(56)
                    .filter_map(rgb_bytes)
                    .collect()
            }
            0xfc => {
                let count = u(d, 4)? as usize;
                if count > 150_000 || !g.strings.is_empty() {
                    return None;
                }
                let mut reader = Strings {
                    chunk: d.get(8..)?,
                    rest: &mut rest,
                };
                for _ in 0..count {
                    g.strings.push(reader.text()?);
                }
            }
            _ => {}
        }
    }
    let mut styles: Vec<_> = g
        .xfs
        .iter()
        .map(|xf| g.style(xf).unwrap_or_default())
        .collect();
    for ext in extensions {
        let _ = extended_colors(&mut styles, ext);
    }
    let mut sheets = vec![];
    let mut active = 0;
    for (i, (offset, visible, name)) in tabs.into_iter().enumerate() {
        if !visible {
            continue;
        }
        if i == selected {
            active = sheets.len()
        }
        let mut rest = bytes.get(offset..)?;
        let (kind, bof) = record(&mut rest)?;
        if kind != 0x809 || h(bof, 2)? != 0x10 {
            return None;
        }
        let mut sheet = Sheet {
            name,
            rows: vec![],
            cols: vec![],
            cells: HashMap::new(),
            merges: vec![],
        };
        let (mut rows, mut cols) = (48usize, 20usize);
        let (mut heights, mut widths) = (HashMap::new(), HashMap::new());
        let mut depth = 0usize;
        let mut pending = None;
        loop {
            let (id, d) = record(&mut rest)?;
            remaining = remaining.checked_sub(1)?;
            match id {
                0x809 => depth += 1,
                0x0a if depth == 0 => break,
                0x0a => depth -= 1,
                _ if depth > 0 => continue,
                0x208 => {
                    let r = h(d, 0)? as usize;
                    let ht = h(d, 6)? & 0x7fff;
                    if h(d, 12)? & 32 != 0 {
                        heights.insert(r, 0.);
                    } else if ht > 0 {
                        heights.insert(r, (ht as f32 / 15.).clamp(12., 800.));
                    }
                }
                0x7d => {
                    let w = if h(d, 8)? & 1 != 0 {
                        0.
                    } else {
                        (h(d, 4)? as f32 / 256. * 7.5 + 5.).clamp(12., 1200.)
                    };
                    for c in h(d, 0)?..=h(d, 2)?.min(255) {
                        widths.insert(c as usize, w);
                    }
                }
                0xe5 => {
                    for range in d.get(2..)?.chunks_exact(8) {
                        let a = (h(range, 0)? as usize, h(range, 4)? as usize);
                        let b = (h(range, 2)? as usize, h(range, 6)? as usize);
                        if a.0 > b.0 || a.1 > b.1 || b.1 > 255 || sheet.merges.len() >= 4096 {
                            return None;
                        }
                        rows = rows.max(b.0 + 1);
                        cols = cols.max(b.1 + 1);
                        sheet.merges.push((a, b));
                    }
                }
                0x207 => {
                    if let Some(key) = pending.take() {
                        sheet.cells.get_mut(&key)?.text = Strings {
                            chunk: d,
                            rest: &mut rest,
                        }
                        .text()?;
                    }
                }
                0xfd | 0x204 | 0x203 | 0x205 | 0x27e | 0xbd | 0xbe | 0x201 | 0x06 => {
                    let r = h(d, 0)? as usize;
                    let start = h(d, 2)? as usize;
                    let step = if id == 0xbe { 2 } else { 6 };
                    let count = if matches!(id, 0xbd | 0xbe) {
                        d.len().checked_sub(6)? / step
                    } else {
                        1
                    };
                    if start + count > 256 {
                        return None;
                    }
                    remaining = remaining.checked_sub(count)?;
                    rows = rows.max(r + 1);
                    cols = cols.max(start + count);
                    for k in 0..count {
                        let pos = (r, start + k);
                        let entry = d.get(4 + step * k..)?;
                        let style = styles
                            .get(h(entry, 0)? as usize)
                            .copied()
                            .unwrap_or_default();
                        let mut numeric = false;
                        let text = match id {
                            0xfd => g.strings.get(u(d, 6)? as usize)?.clone(),
                            0x204 => string(d.get(8..)?, h(d, 6)? as usize)?.into(),
                            0x205 => boolean(*d.get(6)?, *d.get(7)? != 0),
                            0x201 | 0xbe => SharedString::default(),
                            6 if h(d, 12)? == 0xffff => match *d.get(6)? {
                                0 => {
                                    pending = Some(pos);
                                    SharedString::default()
                                }
                                1 | 2 => boolean(d[8], d[6] == 2),
                                _ => SharedString::default(),
                            },
                            _ => {
                                numeric = true;
                                let v = if matches!(id, 0xbd | 0x27e) {
                                    rk(u(entry, 2)?)
                                } else {
                                    f64::from_le_bytes(d.get(6..14)?.try_into().ok()?)
                                };
                                display_number(&v.to_string(), style.format, g.epoch)
                            }
                        };
                        sheet.cells.insert(
                            pos,
                            Cell {
                                text,
                                style,
                                numeric,
                                formula: None,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        remaining = remaining.checked_sub(rows + cols)?;
        sheet.rows = offsets(rows, 25., heights);
        sheet.cols = offsets(cols, 96., widths);
        sheets.push(sheet);
    }
    (!sheets.is_empty()).then_some(Workbook { sheets, active })
}

#[test]
fn xls_continuation_merge_and_cached_numbers() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{documents::office_tests::compound, model::Preview};
    fn rec(t: u16, d: &[u8]) -> Vec<u8> {
        let mut b = t.to_le_bytes().to_vec();
        b.extend((d.len() as u16).to_le_bytes());
        b.extend(d);
        b
    }
    let mut bytes = rec(0x809, &[0, 6, 5, 0]);
    let mut xf = [0; 20];
    xf[2] = 10;
    bytes.extend(rec(0xe0, &xf));
    let mut ext = vec![0; 20];
    ext[18] = 1;
    ext.extend([
        4, 0, 20, 0, 2, 0, 0, 0, 17, 68, 96, 255, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    bytes.extend(rec(0x87d, &ext));
    bytes.extend(rec(0xfc, &[1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, b'A']));
    bytes.extend(rec(0x3c, &[1, 0x2d, 0x4e]));
    let tab = bytes.len() + 4;
    bytes.extend(rec(0x85, &[0, 0, 0, 0, 0, 0, 1, 0, b'S']));
    bytes.extend(rec(10, &[]));
    let offset = bytes.len() as u32;
    bytes[tab..tab + 4].copy_from_slice(&offset.to_le_bytes());
    bytes.extend(rec(0x809, &[0, 6, 16, 0]));
    bytes.extend(rec(0xfd, &[0; 10]));
    bytes.extend(rec(0xe5, &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0]));
    let mut cached = vec![1, 0, 0, 0, 0, 0];
    cached.extend(0.125f64.to_le_bytes());
    bytes.extend(rec(6, &cached));
    bytes.extend(rec(0x27e, &[2, 0, 0, 0, 0, 0, 103, 0, 0, 0]));
    bytes.extend(rec(10, &[]));
    let Preview::Spreadsheet(book) = compound("xls", &[("Workbook", &bytes)])? else {
        panic!("xls")
    };
    let sheet = &book.sheets[0];
    assert_eq!(sheet.name, "S");
    assert_eq!(sheet.merges, vec![((0, 0), (0, 2))]);
    assert_eq!(sheet.cells[&(0, 0)].text.as_ref(), "A中");
    assert_eq!(sheet.cells[&(0, 0)].style.fill, Some(gpui::rgb(0x114460)));
    assert_eq!(sheet.cells[&(1, 0)].text.as_ref(), "12.50%");
    assert_eq!(sheet.cells[&(2, 0)].text.as_ref(), "25.00%");
    assert!(parse(&bytes[..bytes.len() - 1]).is_none());
    Ok(())
}
