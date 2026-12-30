//! MS-DOC。按 CLX 中的文本顺序取主文档，避免混入历史版本、批注和域指令。
use super::*;
use crate::documents::legacy::{rgb_bytes, u16_at as h, u32_at as u, Storage};
use std::collections::BTreeMap;
use windows::core::w;

pub(in crate::documents) fn read(file: &Storage) -> Option<Document> {
    let word = file.stream(w!("WordDocument"), 32)?;
    let flags = h(&word, 10)?;
    if h(&word, 0)? != 0xa5ec || h(&word, 2)? < 0xc1 || flags & 0x8100 != 0 {
        return None;
    }
    let table = file.stream(
        if flags & 0x200 != 0 {
            w!("1Table")
        } else {
            w!("0Table")
        },
        16,
    )?;
    parse(&word, &table)
}

fn entry<'a>(word: &[u8], table: &'a [u8], index: usize) -> Option<&'a [u8]> {
    let pos = 154 + index * 8;
    let start = u(word, pos)? as usize;
    table.get(start..)?.get(..u(word, pos + 4)? as usize)
}

#[derive(Default, Copy, Clone)]
struct Format<'a> {
    font: Font,
    size: f32,
    in_table: bool,
    row_end: bool,
    columns: &'a [u8],
    hidden: bool,
}

fn properties(mut data: &[u8]) -> Format<'_> {
    let mut fmt = Format::default();
    while let Some(key) = h(data, 0) {
        data = &data[2..];
        let len = match key >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            6 if key == 0xd608 => h(data, 0).unwrap_or_default() as usize + 1,
            6 => data.first().copied().unwrap_or_default() as usize + 1,
            _ => 3,
        };
        let Some(value) = data.get(..len) else { break };
        let set = matches!(value[0], 1 | 129);
        match key {
            0x2416 => fmt.in_table = set,
            0x2417 => fmt.row_end = set,
            0xd608 if value.len() >= 3 => {
                let end = 3 + (value[2] as usize + 1) * 2;
                fmt.columns = value.get(3..end).unwrap_or_default();
            }
            0x0835 => fmt.font.bold = set,
            0x0836 => fmt.font.italic = set,
            0x083c => fmt.hidden = set,
            0x4a43 => fmt.size = (h(value, 0).unwrap_or_default() as f32 * 2. / 3.).clamp(8., 96.),
            0x6870 if value[3] == 0 => fmt.font.color = rgb_bytes(value),
            _ => {}
        }
        data = &data[len..];
    }
    fmt
}

type Runs<'a> = BTreeMap<usize, (usize, Format<'a>)>;
// 字符及段落格式页以文件位置索引，正文可能跨越多个不连续的片段。
fn formats<'a>(word: &'a [u8], table: &[u8], paragraph: bool) -> Option<Runs<'a>> {
    let refs = entry(word, table, if paragraph { 13 } else { 12 })?;
    let count = refs.len().checked_sub(4)? / 8;
    if count > 4096 {
        return None;
    }
    let mut runs = Runs::new();
    for i in 0..count {
        let offset = u(refs, (count + 1 + i) * 4)? as usize * 512;
        let page = word.get(offset..offset + 512)?;
        let n = page[511] as usize;
        let step = if paragraph { 13 } else { 1 };
        for j in 0..n {
            let start = u(page, 4 * j)? as usize;
            let end = u(page, 4 * j + 4)? as usize;
            let mut pos = *page.get(4 * (n + 1) + j * step)? as usize * 2;
            if pos == 0 {
                continue;
            }
            let mut len = *page.get(pos)? as usize;
            pos += 1;
            if paragraph {
                if len == 0 {
                    len = *page.get(pos)? as usize * 2;
                    pos += 1;
                } else {
                    len = len * 2 - 1;
                }
                pos += 2;
                len = len.checked_sub(2)?;
            }
            let Some(data) = page.get(pos..pos + len) else {
                continue;
            };
            runs.insert(start, (end, properties(data)));
            if runs.len() > 60000 {
                return None;
            }
        }
    }
    Some(runs)
}

fn at<'a>(runs: &Runs<'a>, pos: usize) -> Format<'a> {
    runs.range(..=pos)
        .next_back()
        .filter(|(_, v)| pos < v.0)
        .map(|(_, v)| v.1)
        .unwrap_or_default()
}

#[derive(Default)]
struct Body {
    pages: Vec<Page>,
    page: Page,
    row: Vec<Cell>,
    cell: Vec<Paragraph>,
    text: String,
    runs: Vec<(Range<usize>, Font)>,
    size: f32,
    fields: Vec<bool>,
    blocks: usize,
}

impl Body {
    fn paragraph(&mut self) -> Paragraph {
        let size = std::mem::take(&mut self.size);
        Paragraph {
            style: Style {
                size: if size > 0. { size } else { 16. },
                after: 5.,
                ..Default::default()
            },
            text: std::mem::take(&mut self.text).into(),
            runs: std::mem::take(&mut self.runs),
            pictures: vec![],
        }
    }
    fn flush_row(&mut self, columns: &[u8]) {
        if !self.cell.is_empty() {
            self.row.push(Cell {
                fraction: 1.,
                fill: None,
                borders: [true; 4],
                paragraphs: std::mem::take(&mut self.cell),
            });
        }
        if !self.row.is_empty() {
            let edges: Vec<_> = columns
                .chunks_exact(2)
                .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32)
                .collect();
            let n = self.row.len();
            let valid = edges.len() == n + 1 && edges.windows(2).all(|pair| pair[1] > pair[0]);
            for (i, cell) in self.row.iter_mut().enumerate() {
                cell.fraction = if valid {
                    (edges[i + 1] - edges[i]) / (edges[n] - edges[0])
                } else {
                    1. / n as f32
                };
            }
            self.page
                .blocks
                .push(Block::Row(std::mem::take(&mut self.row)));
        }
    }
    fn finish_page(&mut self) -> Option<()> {
        self.flush_row(&[]);
        if !self.text.is_empty() {
            let p = self.paragraph();
            self.page.blocks.push(Block::Text(p));
        }
        self.pages.extend(paginate::paginate(
            std::mem::take(&mut self.page),
            650.,
            962.,
        ));
        (self.pages.len() <= 200).then_some(())
    }

    fn push(&mut self, c: char, fmt: Format, p: Format, has_paragraphs: bool) -> Option<()> {
        match c {
            '\x13' => {
                if self.fields.len() > 64 {
                    return None;
                }
                self.fields.push(false);
                return Some(());
            }
            '\x14' => {
                if let Some(f) = self.fields.last_mut() {
                    *f = true
                }
                return Some(());
            }
            '\x15' => {
                self.fields.pop();
                return Some(());
            }
            _ if self.fields.contains(&false) => return Some(()),
            '\x0c' => return self.finish_page(),
            '\x07' | '\r' => {
                self.blocks += 1;
                if self.blocks > 6000 {
                    return None;
                }
                if c == '\x07'
                    && (p.row_end
                        || (!has_paragraphs && self.text.is_empty() && !self.row.is_empty()))
                {
                    self.flush_row(p.columns);
                } else if c == '\x07' || p.in_table {
                    let par = self.paragraph();
                    self.cell.push(par);
                    if c == '\x07' {
                        if self.row.len() >= 128 {
                            return None;
                        }
                        self.row.push(Cell {
                            fraction: 0.,
                            fill: None,
                            borders: [true; 4],
                            paragraphs: std::mem::take(&mut self.cell),
                        });
                    }
                } else {
                    self.flush_row(&[]);
                    let par = self.paragraph();
                    self.page.blocks.push(Block::Text(par));
                }
                return Some(());
            }
            _ if fmt.hidden => return Some(()),
            _ => {}
        }
        let c = match c {
            '\x0b' => '\n',
            '\x1e' => '-',
            '\t' => '\t',
            c if c.is_control() => return Some(()),
            _ => c,
        };
        let start = self.text.len();
        self.text.push(c);
        self.size = self.size.max(fmt.size);
        if let Some((range, font)) = self.runs.last_mut() {
            if font.bold == fmt.font.bold
                && font.italic == fmt.font.italic
                && font.color == fmt.font.color
            {
                range.end = self.text.len();
                return Some(());
            }
        }
        self.runs.push((start..self.text.len(), fmt.font));
        Some(())
    }
}

fn parse(word: &[u8], table: &[u8]) -> Option<Document> {
    let total = u(word, 76)? as usize;
    if total == 0 || total > 1_000_000 {
        return None;
    }
    let mut clx = entry(word, table, 33)?;
    while clx.first() == Some(&1) {
        clx = clx.get(3 + h(clx, 1)? as usize..)?;
    }
    if clx.first() != Some(&2) {
        return None;
    }
    let pieces = clx.get(5..)?.get(..u(clx, 1)? as usize)?;
    let count = pieces.len().checked_sub(4)? / 12;
    if count > 60000 || u(pieces, 0)? != 0 {
        return None;
    }
    let chars = formats(word, table, false).unwrap_or_default();
    let paragraphs = formats(word, table, true).unwrap_or_default();
    let mut body = Body::default();
    let mut cp = 0;
    for i in 0..count {
        let end = (u(pieces, 4 * (i + 1))? as usize).min(total);
        let fc = u(pieces, 4 * (count + 1) + 8 * i + 2)?;
        let compressed = fc & 0x40000000 != 0;
        let width = if compressed { 1 } else { 2 };
        let start = (fc & 0x3fffffff) as usize * width / 2;
        let data = word.get(start..)?.get(..end.checked_sub(cp)? * width)?;
        let text = if compressed {
            encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(data)
                .0
                .into_owned()
        } else {
            crate::documents::legacy::utf16(data)
        };
        let mut pos = start;
        for c in text.chars() {
            let p = if matches!(c, '\x07' | '\r') {
                at(&paragraphs, pos)
            } else {
                Format::default()
            };
            body.push(c, at(&chars, pos), p, !paragraphs.is_empty())?;
            pos += c.len_utf16() * width;
        }
        cp = end;
        if cp == total {
            break;
        }
    }
    if cp != total {
        return None;
    }
    body.finish_page()?;
    (!body.pages.is_empty()).then_some(Document {
        body_chars: super::body_chars(&body.pages),
        width: 794.,
        height: 1122.,
        margins: [80., 72., 80., 72.],
        pages: body.pages,
    })
}

#[test]
fn doc_reads_mixed_pieces_and_only_the_main_story() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{documents::office_tests::compound, model::Preview};
    let mut word = vec![0u8; 1024];
    word[..4].copy_from_slice(&[0xec, 0xa5, 0xc1, 0]);
    let first = b"R\xe9sum\xe9\r";
    let body = "阶段\x07进度\x07\x07\x0c第二页\r";
    let total = first.len() + body.encode_utf16().count();
    word[76..80].copy_from_slice(&(total as u32).to_le_bytes());
    word[800..800 + first.len()].copy_from_slice(first);
    let text = format!("{body}批注")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    word[512..512 + text.len()].copy_from_slice(&text);
    let mut table = vec![2, 28, 0, 0, 0];
    table.extend(
        [0, first.len() as u32, total as u32 + 2]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    for offset in [0x40000000u32 + 1600, 512] {
        table.extend([0, 0]);
        table.extend(offset.to_le_bytes());
        table.extend([0, 0]);
    }
    word[422..426].copy_from_slice(&(table.len() as u32).to_le_bytes());
    let Preview::Word(doc) = compound("DOC", &[("WordDocument", &word), ("0Table", &table)])?
    else {
        panic!("doc")
    };
    assert_eq!(doc.pages.len(), 2);
    assert!(matches!(&doc.pages[0].blocks[0],Block::Text(p) if p.text.as_ref()=="Résumé"));
    assert!(matches!(&doc.pages[0].blocks[1],Block::Row(cells) if cells.len()==2));
    assert!(matches!(&doc.pages[1].blocks[..],[Block::Text(p)] if p.text.as_ref()=="第二页"));
    word[10] = 0;
    word[11] = 1;
    assert!(matches!(
        compound("doc", &[("WordDocument", &word), ("0Table", &table)])?,
        Preview::Unsupported
    ));
    Ok(())
}
