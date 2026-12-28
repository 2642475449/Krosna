//! PowerPoint 的静态画布。按演示文稿关系顺序读取，坐标从 EMU 转换为逻辑像素。
pub(super) mod ppt;
#[cfg(test)]
mod tests;
mod viewer;
use super::ooxml::*;
use gpui::{Rgba, SharedString};
use roxmltree::Node;
use std::{collections::HashMap, sync::Arc};

pub struct Deck {
    width: f32,
    height: f32,
    slides: Vec<Slide>,
}
struct Slide {
    background: Rgba,
    items: Vec<Item>,
}
#[derive(Clone, Copy, Default)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Default)]
struct Item {
    rect: Rect,
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    radius: f32,
    picture: Option<Arc<gpui::Image>>,
    lines: Vec<Line>,
    centered: bool,
    inset: f32,
}
struct Line {
    text: SharedString,
    size: f32,
    color: Rgba,
    bold: bool,
    align: gpui::TextAlign,
}
type Palette = HashMap<String, Rgba>;
type Paths = HashMap<String, String>;

fn metric(n: Node<'_, '_>, key: &str) -> Option<f32> {
    Some((attr(n, key)?.parse::<i64>().ok()? as f32 / 9525.).clamp(-100000., 100000.))
}
fn geometry(n: Node<'_, '_>) -> Option<Rect> {
    let off = child(n, "off")?;
    let ext = child(n, "ext")?;
    Some(Rect {
        x: metric(off, "x")?,
        y: metric(off, "y")?,
        w: metric(ext, "cx")?,
        h: metric(ext, "cy")?,
    })
}

fn palette(source: &str) -> Palette {
    let mut map = Palette::new();
    if let Some(tree) = xml(source) {
        if let Some(scheme) = tree
            .descendants()
            .find(|n| n.tag_name().name() == "clrScheme")
        {
            for token in scheme.children().filter(Node::is_element) {
                if let Some(c) = value(token, "srgbClr")
                    .or_else(|| child(token, "sysClr").and_then(|v| attr(v, "lastClr")))
                    .and_then(color)
                {
                    map.insert(token.tag_name().name().into(), c);
                }
            }
        }
    }
    map
}

fn fill(n: Node<'_, '_>, theme: &Palette) -> Option<Rgba> {
    theme_color(child(n, "solidFill")?, theme)
}

fn theme_color(solid: Node<'_, '_>, theme: &Palette) -> Option<Rgba> {
    if let Some(raw) = value(solid, "srgbClr") {
        return color(raw);
    }
    let id = match value(solid, "schemeClr")? {
        "tx1" => "dk1",
        "bg1" => "lt1",
        "tx2" => "dk2",
        "bg2" => "lt2",
        other => other,
    };
    theme.get(id).copied()
}

fn placeholder<'a, 'b>(n: Node<'a, 'b>) -> Option<Node<'a, 'b>> {
    child(child(child(n, "nvSpPr")?, "nvPr")?, "ph")
}

#[derive(Default)]
struct Layout {
    slots: HashMap<String, Rect>,
    background: Option<Rgba>,
}

fn layout(data: &str, theme: &Palette) -> Layout {
    let mut result = Layout::default();
    let Some(tree) = xml(data) else { return result };
    result.background = background(tree.root_element(), theme);
    for shape in tree.descendants().filter(|n| n.tag_name().name() == "sp") {
        let Some(ph) = placeholder(shape) else {
            continue;
        };
        if let Some(rect) = child(shape, "spPr")
            .and_then(|p| child(p, "xfrm"))
            .and_then(geometry)
        {
            result
                .slots
                .insert(attr(ph, "idx").unwrap_or("0").to_owned(), rect);
        }
    }
    result
}

fn background(root: Node<'_, '_>, theme: &Palette) -> Option<Rgba> {
    fill(child(child(child(root, "cSld")?, "bg")?, "bgPr")?, theme)
}

fn text_lines(body: Node<'_, '_>, theme: &Palette, title: bool, bg: Rgba) -> Vec<Line> {
    let mut lines = Vec::new();
    for p in body.children().filter(|v| v.tag_name().name() == "p") {
        let mut text = String::new();
        for node in p.descendants().filter(Node::is_element) {
            match node.tag_name().name() {
                "t" => text.push_str(node.text().unwrap_or_default()),
                "br" => text.push('\n'),
                _ => {}
            }
        }
        let props = child(p, "pPr");
        let style = child(p, "r")
            .and_then(|n| child(n, "rPr"))
            .or_else(|| props.and_then(|n| child(n, "defRPr")));
        let size = style
            .and_then(|n| number(n, "sz"))
            .map(|v| (v / 75.).clamp(6., 240.))
            .unwrap_or(if title { 48. } else { 24. });
        let mut ink = style
            .and_then(|n| fill(n, theme))
            .or_else(|| theme.get("dk1").copied())
            .unwrap_or(gpui::black().to_rgb());
        if crate::ui::button::contrast(ink, bg) < 4.5 {
            ink = crate::ui::button::contrasting_ink(bg, gpui::black().to_rgb());
        }
        let align = match props.and_then(|n| attr(n, "algn")) {
            Some("ctr") => gpui::TextAlign::Center,
            Some("r") => gpui::TextAlign::Right,
            _ => gpui::TextAlign::Left,
        };
        if props.is_some_and(|v| child(v, "buChar").is_some()) {
            text.insert_str(0, "• ");
        }
        lines.push(Line {
            text: text.into(),
            size,
            color: ink,
            bold: style.is_some_and(|n| matches!(attr(n, "b"), Some("1" | "true"))),
            align,
        });
    }
    lines
}

struct Reader<'a> {
    archive: &'a mut Archive,
    media: Media,
    theme: Palette,
    width: f32,
    height: f32,
    remaining: usize,
}

impl Reader<'_> {
    fn slide(&mut self, source: &str, layout: &Layout, paths: &Paths) -> Option<Slide> {
        let tree = xml(source)?;
        let root = tree.root_element();
        let bg = background(root, &self.theme)
            .or(layout.background)
            .unwrap_or(gpui::white().to_rgb());
        let mut items = vec![];
        let shapes = child(child(root, "cSld")?, "spTree")?;
        for n in shapes
            .descendants()
            .filter(|n| matches!(n.tag_name().name(), "sp" | "pic" | "graphicFrame" | "cxnSp"))
        {
            let props = child(n, "spPr");
            let ph = placeholder(n);
            let kind = ph.and_then(|v| attr(v, "type"));
            let title = matches!(kind, Some("title" | "ctrTitle"));
            let mut rect = props
                .and_then(|p| child(p, "xfrm"))
                .or_else(|| child(n, "xfrm"))
                .and_then(geometry)
                .or_else(|| {
                    ph.and_then(|v| layout.slots.get(attr(v, "idx").unwrap_or("0")).copied())
                })
                .unwrap_or(Rect {
                    x: self.width * 0.06,
                    y: self.height * if title { 0.05 } else { 0.23 },
                    w: self.width * 0.88,
                    h: self.height * if title { 0.18 } else { 0.7 },
                });
            for group in n
                .ancestors()
                .skip(1)
                .take_while(|g| g.tag_name().name() == "grpSp")
                .take(12)
            {
                let Some(xf) = child(group, "grpSpPr").and_then(|v| child(v, "xfrm")) else {
                    continue;
                };
                let (Some(parent), Some(off), Some(ext)) =
                    (geometry(xf), child(xf, "chOff"), child(xf, "chExt"))
                else {
                    continue;
                };
                let (sx, sy) = (
                    parent.w / metric(ext, "cx")?.max(0.01),
                    parent.h / metric(ext, "cy")?.max(0.01),
                );
                rect = Rect {
                    x: parent.x + (rect.x - metric(off, "x")?) * sx,
                    y: parent.y + (rect.y - metric(off, "y")?) * sy,
                    w: rect.w * sx,
                    h: rect.h * sy,
                };
            }
            if [rect.x, rect.y, rect.w, rect.h]
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 100_000.)
            {
                continue;
            }
            if n.tag_name().name() == "graphicFrame" {
                if let Some(tbl) = n.descendants().find(|v| v.tag_name().name() == "tbl") {
                    self.table(tbl, rect, bg, &mut items)?;
                }
                continue;
            }
            self.remaining = self.remaining.checked_sub(1)?;
            let shape = props
                .and_then(|p| child(p, "prstGeom"))
                .and_then(|v| attr(v, "prst"));
            let mut item = Item {
                rect,
                fill: props.and_then(|p| {
                    if child(p, "noFill").is_some() {
                        return None;
                    }
                    fill(p, &self.theme).or_else(|| {
                        let reference = child(child(n, "style")?, "fillRef")?;
                        if attr(reference, "idx")? == "0" {
                            return None;
                        }
                        theme_color(reference, &self.theme)
                    })
                }),
                stroke: props
                    .and_then(|p| child(p, "ln"))
                    .and_then(|v| fill(v, &self.theme)),
                ..Default::default()
            };
            item.radius = match shape {
                Some("ellipse") => rect.w.min(rect.h) / 2.,
                Some("roundRect") => rect.w.min(rect.h) * 0.12,
                _ => 0.,
            };
            if n.tag_name().name() == "cxnSp" {
                item.rect.w = rect.w.max(1.);
                item.rect.h = rect.h.max(1.);
                if rect.w > 1. && rect.h > 1. {
                    continue;
                }
                item.fill = item.stroke;
            }
            if let Some(id) = child(n, "blipFill")
                .and_then(|v| child(v, "blip"))
                .and_then(|v| attr(v, "embed"))
            {
                item.picture = paths
                    .get(id)
                    .filter(|s| s.starts_with("ppt/media/"))
                    .and_then(|path| self.media.load(self.archive, path))
                    .and_then(|p| p.image);
            }
            if let Some(body) = child(n, "txBody") {
                let pr = child(body, "bodyPr");
                item.inset = pr
                    .and_then(|v| metric(v, "lIns"))
                    .unwrap_or(9.6)
                    .clamp(0., rect.w.max(0.) / 2.);
                item.centered = pr.and_then(|v| attr(v, "anchor")) == Some("ctr") || title;
                // 透明文本框常叠在通栏色块上，按实际底色选择可读的前景色。
                let backdrop = item
                    .fill
                    .or_else(|| {
                        items.iter().rev().find_map(|v| {
                            let r = v.rect;
                            (r.x <= rect.x
                                && r.y <= rect.y
                                && r.x + r.w >= rect.x + rect.w
                                && r.y + r.h >= rect.y + rect.h)
                                .then_some(v.fill)
                                .flatten()
                        })
                    })
                    .unwrap_or(bg);
                item.lines = text_lines(body, &self.theme, title, backdrop);
                self.remaining = self.remaining.checked_sub(item.lines.len())?;
            }
            if item.rect.w > 0. && item.rect.h > 0. {
                items.push(item);
            }
        }
        Some(Slide {
            background: bg,
            items,
        })
    }

    fn table(
        &mut self,
        tbl: Node<'_, '_>,
        rect: Rect,
        bg: Rgba,
        items: &mut Vec<Item>,
    ) -> Option<()> {
        let cols: Vec<_> = child(tbl, "tblGrid")?
            .children()
            .filter_map(|c| metric(c, "w"))
            .collect();
        let scale = rect.w / cols.iter().sum::<f32>().max(1.);
        let mut y = rect.y;
        for row in tbl.children().filter(|n| n.tag_name().name() == "tr") {
            let h = metric(row, "h")?.clamp(1., self.height);
            let mut x = rect.x;
            for (cell, width) in row
                .children()
                .filter(|n| n.tag_name().name() == "tc")
                .zip(&cols)
            {
                self.remaining = self.remaining.checked_sub(1)?;
                let w = (*width * scale).clamp(1., self.width);
                let fill = child(cell, "tcPr")
                    .and_then(|v| fill(v, &self.theme))
                    .unwrap_or(bg);
                let lines = child(cell, "txBody")
                    .map(|n| text_lines(n, &self.theme, false, fill))
                    .unwrap_or_default();
                self.remaining = self.remaining.checked_sub(lines.len())?;
                items.push(Item {
                    rect: Rect { x, y, w, h },
                    fill: Some(fill),
                    stroke: Some(crate::ui::mix_color(fill, gpui::black().to_rgb(), 0.2)),
                    inset: 5.,
                    centered: true,
                    lines,
                    ..Default::default()
                });
                x += w;
            }
            y += h;
        }
        Some(())
    }
}

pub(crate) fn read(archive: &mut Archive) -> Option<Deck> {
    let mut budget = 16 * 1024 * 1024;
    let src = part(archive, "ppt/presentation.xml", &mut budget)?;
    let tree = xml(&src)?;
    let root = tree.root_element();
    let size = child(root, "sldSz")?;
    let width = metric(size, "cx")?;
    let height = metric(size, "cy")?;
    if !(50.0..=6000.).contains(&width) || !(50.0..=6000.).contains(&height) {
        return None;
    }
    let targets = links(archive, "ppt/presentation.xml", &mut budget);
    let theme = palette(&part(archive, "ppt/theme/theme1.xml", &mut budget).unwrap_or_default());
    let mut reader = Reader {
        archive,
        media: Media::new(),
        theme,
        width,
        height,
        remaining: 20000,
    };
    let mut slides = vec![];
    let mut layouts = HashMap::new();
    let empty = Layout::default();
    for s in child(root, "sldIdLst")?
        .children()
        .filter(|s| s.tag_name().name() == "sldId")
    {
        if slides.len() >= 512 {
            return None;
        }
        let path = s
            .attributes()
            .filter(|a| a.name() == "id")
            .find_map(|a| targets.get(a.value()))?;
        if !path.starts_with("ppt/slides/") {
            return None;
        }
        let data = part(reader.archive, path, &mut budget)?;
        let paths = links(reader.archive, path, &mut budget);
        let template =
            if let Some(path) = paths.values().find(|s| s.starts_with("ppt/slideLayouts/")) {
                layouts.entry(path.clone()).or_insert_with(|| {
                    layout(
                        &part(reader.archive, path, &mut budget).unwrap_or_default(),
                        &reader.theme,
                    )
                })
            } else {
                &empty
            };
        slides.push(reader.slide(&data, template, &paths)?);
    }
    (!slides.is_empty()).then_some(Deck {
        width,
        height,
        slides,
    })
}
