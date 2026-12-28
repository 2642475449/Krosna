//! MS-PPT。按最新 UserEdit 对应的持久化目录读取当前演示文稿。
use super::*;
use crate::documents::{
    legacy::{rgb_bytes, u16_at as h, u32_at as u, utf16, Storage},
    picture::Picture,
};
use windows::core::w;

#[derive(Clone, Copy)]
struct Record<'a> {
    kind: u16,
    instance: u16,
    data: &'a [u8],
}
fn record(bytes: &[u8]) -> Option<Record<'_>> {
    Some(Record {
        kind: h(bytes, 2)?,
        instance: h(bytes, 0)? >> 4,
        data: bytes.get(8..)?.get(..u(bytes, 4)? as usize)?,
    })
}
fn records(mut data: &[u8]) -> impl Iterator<Item = Record<'_>> {
    std::iter::from_fn(move || {
        let rec = record(data)?;
        data = data.get(8 + rec.data.len()..)?;
        Some(rec)
    })
}
fn child_record(data: &[u8], kind: u16) -> Option<&[u8]> {
    Some(records(data).find(|r| r.kind == kind)?.data)
}

fn directory(data: &[u8], current: &[u8]) -> Option<(u32, HashMap<u32, usize>)> {
    let current = record(current)?;
    if current.kind != 4086 || u(current.data, 4)? != 0xe391c05f {
        return None;
    }
    let mut offset = u(current.data, 8)? as usize;
    let mut map = HashMap::new();
    let mut doc = None;
    let mut remaining = 100000usize;
    for _ in 0..512 {
        let edit = record(data.get(offset..)?)?;
        if edit.kind != 4085 || edit.data.len() != 28 {
            return None;
        }
        doc.get_or_insert(u(edit.data, 16)?);
        let block = record(data.get(u(edit.data, 12)? as usize..)?)?;
        if !matches!(block.kind, 6001 | 6002) {
            return None;
        }
        let mut d = block.data;
        while !d.is_empty() {
            let header = u(d, 0)?;
            let start = header & 0xfffff;
            let count = (header >> 20) as usize;
            if count == 0 {
                return None;
            }
            remaining = remaining.checked_sub(count)?;
            for i in 0..count {
                let pos = u(d, 4 + i * 4)? as usize;
                map.entry(start + i as u32).or_insert(pos);
            }
            d = d.get(4 + 4 * count..)?;
        }
        let prev = u(edit.data, 8)? as usize;
        if prev == 0 {
            return Some((doc?, map));
        }
        if prev >= offset {
            return None;
        }
        offset = prev;
    }
    None
}

fn pictures(doc: &[u8], stream: &[u8]) -> Vec<Option<Arc<gpui::Image>>> {
    let store = child_record(doc, 1035)
        .and_then(|v| child_record(v, 0xf000))
        .and_then(|v| child_record(v, 0xf001));
    let mut pixels = 24_000_000.;
    let mut bytes = 16 * 1024 * 1024usize;
    records(store.unwrap_or_default())
        .filter(|r| r.kind == 0xf007)
        .take(64)
        .map(|b| {
            if pixels <= 0. {
                return None;
            }
            let image = record(stream.get(u(b.data, 28)? as usize..)?)?;
            if !matches!(image.kind, 0xf01d | 0xf01e | 0xf02a) {
                return None;
            }
            let blob = image
                .data
                .get(if image.instance & 1 == 0 { 17 } else { 33 }..)?;
            bytes = bytes.checked_sub(blob.len())?;
            let pic = Picture::decode(blob, false, blob.len() as u64).ok()?;
            pixels -= pic.natural[0] * pic.natural[1];
            if pixels < 0. {
                return None;
            }
            pic.image
        })
        .collect()
}

fn bounds(data: &[u8]) -> Option<Rect> {
    let coord = |i: usize| -> Option<f32> {
        Some(
            if data.len() == 8 {
                h(data, i * 2)? as i16 as f32
            } else {
                u(data, i * 4)? as i32 as f32
            } / 6.,
        )
    };
    let (y, x, right, bottom) = (coord(0)?, coord(1)?, coord(2)?, coord(3)?);
    if [y, x, right, bottom].iter().any(|v| v.abs() > 100_000.) {
        return None;
    }
    Some(Rect {
        x,
        y,
        w: (right - x).max(1.),
        h: (bottom - y).max(1.),
    })
}

#[derive(Default, Clone, Copy)]
struct Text<'a> {
    content: Option<Record<'a>>,
    title: bool,
    style: Option<&'a [u8]>,
}
impl<'a> Text<'a> {
    fn update(&mut self, r: Record<'a>) {
        match r.kind {
            3999 => self.title = matches!(u(r.data, 0), Some(0 | 6)),
            4000 | 4008 => self.content = Some(r),
            4001 => self.style = Some(r.data),
            _ => {}
        }
    }
    fn lines(&self, bg: Rgba, budget: &mut usize) -> Option<Vec<Line>> {
        let Some(rec) = self.content else {
            return Some(vec![]);
        };
        *budget = budget.checked_sub(rec.data.len())?;
        let value = if rec.kind == 4000 {
            utf16(rec.data)
        } else {
            rec.data.iter().copied().map(char::from).collect()
        };
        let mut size = if self.title { 40. } else { 24. };
        let mut ink = gpui::black().to_rgb();
        let mut bold = self.title;
        // 无段落覆盖时，首个字符样式紧随段落计数、层级和掩码之后。
        if let Some(d) = self.style.filter(|d| u(d, 6) == Some(0) && d.len() >= 18) {
            let flags = u(d, 14)?;
            let mut pos = 18;
            if flags & 0xffff != 0 {
                bold = h(d, pos)? & 1 != 0;
                pos += 2;
            }
            if flags & 0x10000 != 0 {
                pos += 2;
            }
            if flags & 0x200000 != 0 {
                pos += 2;
            }
            if flags & 0x400000 != 0 {
                pos += 2;
            }
            if flags & 0x800000 != 0 {
                pos += 2;
            }
            if flags & 0x20000 != 0 {
                if let Some(pt) = h(d, pos) {
                    size = (pt as f32 * 4. / 3.).clamp(8., 160.);
                }
                pos += 2;
            }
            if flags & 0x40000 != 0 && d.get(pos + 3) == Some(&0xfe) {
                ink = rgb_bytes(d.get(pos..)?)?
            }
        }
        if crate::ui::button::contrast(ink, bg) < 4.5 {
            ink = crate::ui::button::contrasting_ink(bg, gpui::black().to_rgb());
        }
        let mut lines = vec![];
        for line in value.split(['\r', '\n', '\x0b']) {
            if lines.len() >= 1024 {
                return None;
            }
            lines.push(Line {
                text: line.to_owned().into(),
                size,
                color: ink,
                bold,
                align: gpui::TextAlign::Left,
            });
        }
        Some(lines)
    }
}

// 子图形使用父组的局部坐标，和顶层锚点的字段顺序、单位都不同。
fn corners(data: &[u8]) -> Option<Rect> {
    let coord = |i| u(data, i).map(|v| v as i32 as f32);
    let (x, y) = (coord(0)?, coord(4)?);
    Some(Rect {
        x,
        y,
        w: coord(8)? - x,
        h: coord(12)? - y,
    })
}
fn anchor(data: &[u8], transform: Option<(Rect, Rect)>) -> Option<Rect> {
    let Some((local, outer)) = transform else {
        return bounds(child_record(data, 0xf010)?);
    };
    let r = corners(child_record(data, 0xf00f)?)?;
    let sx = outer.w / local.w;
    let sy = outer.h / local.h;
    let rect = Rect {
        x: outer.x + (r.x - local.x) * sx,
        y: outer.y + (r.y - local.y) * sy,
        w: (r.w * sx).max(1.),
        h: (r.h * sy).max(1.),
    };
    [rect.x, rect.y, rect.w, rect.h]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 100_000.)
        .then_some(rect)
}
fn walk_group<'a>(
    data: &'a [u8],
    transform: Option<(Rect, Rect)>,
    depth: u8,
    render: &mut impl FnMut(&'a [u8], Rect) -> Option<()>,
) -> Option<()> {
    if depth >= 16 {
        return None;
    }
    for sp in records(data) {
        match sp.kind {
            0xf004 if child_record(sp.data, 0xf009).is_none() => {
                if let Some(rect) = anchor(sp.data, transform) {
                    render(sp.data, rect)?;
                }
            }
            0xf003 => {
                let Some(head) = child_record(sp.data, 0xf004) else {
                    continue;
                };
                let Some(local) = child_record(head, 0xf009).and_then(corners) else {
                    continue;
                };
                let Some(outer) = anchor(head, transform) else {
                    continue;
                };
                if local.w > 0. && local.h > 0. {
                    walk_group(sp.data, Some((local, outer)), depth + 1, render)?;
                }
            }
            _ => {}
        }
    }
    Some(())
}

fn shape<'a>(
    data: &'a [u8],
    rect: Rect,
    outline: &[Text<'a>],
    images: &[Option<Arc<gpui::Image>>],
    slide: &mut Slide,
    budget: &mut usize,
) -> Option<()> {
    let kind = records(data).find(|r| r.kind == 0xf00a).map(|r| r.instance);
    let mut item = Item {
        rect,
        inset: 8.,
        ..Default::default()
    };
    if kind == Some(3) {
        item.radius = rect.w.min(rect.h) / 2.
    }
    if let Some(props) = records(data).find(|r| r.kind == 0xf00b) {
        for p in props.data.chunks_exact(6).take(props.instance as usize) {
            let v = u(p, 2)?;
            match h(p, 0)? & 0x3fff {
                0x104 if v > 0 => item.picture = images.get(v as usize - 1).cloned().flatten(),
                0x181 if v >> 24 == 0 => item.fill = rgb_bytes(&p[2..]),
                0x1bf if v & 0x100010 == 0x100000 => item.fill = None,
                0x1c0 if v >> 24 == 0 => item.stroke = rgb_bytes(&p[2..]),
                0x1ff if v & 0x80008 == 0x80000 => item.stroke = None,
                _ => {}
            }
        }
    }
    if let Some(box_data) = child_record(data, 0xf00d) {
        let mut text = Text::default();
        for r in records(box_data) {
            if r.kind == 3998 {
                text = outline
                    .get(u(r.data, 0)? as usize)
                    .copied()
                    .unwrap_or_default();
            } else {
                text.update(r)
            }
        }
        let bg = item
            .fill
            .or_else(|| {
                slide.items.iter().rev().find_map(|s| {
                    let a = s.rect;
                    (a.x <= rect.x
                        && a.y <= rect.y
                        && a.x + a.w >= rect.x + rect.w
                        && a.y + a.h >= rect.y + rect.h)
                        .then_some(s.fill)
                        .flatten()
                })
            })
            .unwrap_or(slide.background);
        item.lines = text.lines(bg, budget)?;
    }
    if item.fill.is_some()
        || item.picture.is_some()
        || item.stroke.is_some()
        || !item.lines.is_empty()
    {
        slide.items.push(item)
    }
    Some(())
}

pub(in crate::documents) fn read(file: &Storage) -> Option<Deck> {
    let data = file.stream(w!("PowerPoint Document"), 48)?;
    let current = file.stream(w!("Current User"), 1)?;
    let pics = file.stream(w!("Pictures"), 16).unwrap_or_default();
    parse(&data, &current, &pics)
}

fn parse(data: &[u8], current: &[u8], pics: &[u8]) -> Option<Deck> {
    let (root, map) = directory(data, current)?;
    let object = |key: &u32, kind: u16| {
        let r = record(data.get(*map.get(key)?..)?)?;
        (r.kind == kind).then_some(r.data)
    };
    let doc = object(&root, 1000)?;
    let size = child_record(doc, 1001)?;
    let width = u(size, 0)? as f32 / 6.;
    let height = u(size, 4)? as f32 / 6.;
    if !(50.0..=6000.).contains(&width) || !(50.0..=6000.).contains(&height) {
        return None;
    }
    let images = pictures(doc, pics);
    let list = records(doc).find(|r| r.kind == 4080 && r.instance == 0)?;
    let mut refs: Vec<(u32, Vec<Text>)> = vec![];
    for r in records(list.data) {
        if r.kind == 1011 {
            if refs.len() >= 512 {
                return None;
            }
            refs.push((u(r.data, 0)?, vec![]));
        } else if let Some((_, outline)) = refs.last_mut() {
            if r.kind == 3999 {
                if outline.len() >= 2048 {
                    return None;
                }
                outline.push(Text::default());
            }
            if let Some(t) = outline.last_mut() {
                t.update(r);
            }
        }
    }
    let mut slides = vec![];
    let mut budget = 4 * 1024 * 1024usize;
    let mut remaining = 20000usize;
    let mut total = 48 * 1024 * 1024usize;
    for (key, outline) in refs {
        let source = object(&key, 1006)?;
        total = total.checked_sub(source.len())?;
        let mut slide = Slide {
            background: gpui::white().to_rgb(),
            items: vec![],
        };
        let drawing = child_record(source, 1036)
            .and_then(|v| child_record(v, 0xf002))
            .unwrap_or_default();
        // 顶层图形组保存幻灯片坐标，母版、备注及不可见历史对象不参与绘制。
        for group in records(drawing).filter(|r| r.kind == 0xf003) {
            walk_group(group.data, None, 0, &mut |data, rect| {
                remaining = remaining.checked_sub(1)?;
                shape(data, rect, &outline, &images, &mut slide, &mut budget)
            })?;
        }
        if slide.items.iter().all(|s| s.lines.is_empty()) {
            let mut y = height * 0.08;
            for t in outline {
                let lines = t.lines(slide.background, &mut budget)?;
                if lines.is_empty() {
                    continue;
                }
                remaining = remaining.checked_sub(1)?;
                let h = lines.iter().map(|l| l.size * 1.4).sum::<f32>() + 18.;
                slide.items.push(Item {
                    rect: Rect {
                        x: width * 0.08,
                        y,
                        w: width * 0.84,
                        h,
                    },
                    lines,
                    ..Default::default()
                });
                y += h;
            }
        }
        slides.push(slide);
    }
    (!slides.is_empty()).then_some(Deck {
        width,
        height,
        slides,
    })
}

#[test]
fn ppt_resolves_current_slide_order_and_rejects_cycles() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{documents::office_tests::compound, model::Preview};
    fn rec(kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut d = vec![0, 0];
        d.extend(kind.to_le_bytes());
        d.extend((payload.len() as u32).to_le_bytes());
        d.extend(payload);
        d
    }
    fn ints(a: &[u32]) -> Vec<u8> {
        a.iter().flat_map(|i| i.to_le_bytes()).collect()
    }
    let mut doc = rec(1001, &ints(&[5760, 3240]));
    let mut list = vec![];
    for id in [3u32, 2] {
        list.extend(rec(1011, &ints(&[id])));
        list.extend(rec(3999, &ints(&[0])));
        list.extend(rec(4008, if id == 3 { b"First" } else { b"Second" }));
    }
    doc.extend(rec(4080, &list));
    let mut data = rec(1000, &doc);
    let a = data.len() as u32;
    data.extend(rec(1006, &[]));
    let b = data.len() as u32;
    data.extend(rec(1006, &[]));
    let dir = data.len() as u32;
    data.extend(rec(6002, &ints(&[(3 << 20) + 1, 0, a, b])));
    let edit = data.len() as u32;
    data.extend(rec(4085, &ints(&[0, 0, 0, dir, 1, 4, 0])));
    let current = rec(4086, &ints(&[20, 0xe391c05f, edit]));
    let Preview::Slides(deck) = compound(
        "PPT",
        &[("Current User", &current), ("PowerPoint Document", &data)],
    )?
    else {
        panic!("ppt")
    };
    assert_eq!(deck.slides.len(), 2);
    assert_eq!(deck.slides[0].items[0].lines[0].text.as_ref(), "First");
    assert_eq!(deck.slides[1].items[0].lines[0].text.as_ref(), "Second");
    let i = edit as usize + 16;
    data[i..i + 4].copy_from_slice(&edit.to_le_bytes());
    assert!(parse(&data, &current, &[]).is_none());
    Ok(())
}
