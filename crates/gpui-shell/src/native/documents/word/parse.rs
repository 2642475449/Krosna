use super::*;
use crate::documents::ooxml::*;
use crate::documents::picture::Picture;
use roxmltree::Node;
use std::collections::HashMap;
type Styles = HashMap<String, Style>;

impl Style {
    fn apply(&mut self, n: Node<'_, '_>) {
        // Word 字号为半磅，页边距和行距为二十分之一磅，均换算至 96 DPI。
        if let Some(r) = child(n, "rPr") {
            if let Some(size) = child(r, "sz").and_then(|s| number(s, "val")) {
                self.size = (size / 1.5).clamp(8., 120.);
            }
            if let Some(c) = value(r, "color") {
                self.font.color = color(c);
            }
            if let Some(b) = child(r, "b") {
                self.font.bold = enabled(b);
            }
            if let Some(i) = child(r, "i") {
                self.font.italic = enabled(i);
            }
        }
        let Some(p) = child(n, "pPr") else { return };
        if let Some(s) = child(p, "spacing") {
            if let Some(v) = number(s, "before") {
                self.before = (v / 15.).min(240.);
            }
            if let Some(v) = number(s, "after") {
                self.after = (v / 15.).min(240.);
            }
            if let Some(v) = number(s, "line") {
                self.line = if matches!(attr(s, "lineRule"), Some("exact" | "atLeast")) {
                    v / 15.
                } else {
                    self.size * 1.25 * v / 240.
                }
                .min(240.);
            }
        }
        if let Some(align) = value(p, "jc") {
            self.align = match align {
                "center" => gpui::TextAlign::Center,
                "right" | "end" => gpui::TextAlign::Right,
                _ => gpui::TextAlign::Left,
            };
        }
        if let Some(b) = child(p, "pageBreakBefore") {
            self.page_break = enabled(b);
        }
        if let Some(b) = child(p, "keepNext") {
            self.keep_next = enabled(b);
        }
    }
}

fn styles(source: &str) -> Styles {
    let mut out = Styles::new();
    let Some(tree) = xml(source) else { return out };
    let definitions: HashMap<_, _> = tree
        .root_element()
        .children()
        .filter(|n| attr(*n, "type") == Some("paragraph"))
        .filter_map(|n| Some((attr(n, "styleId")?, n)))
        .collect();
    for (&id, &node) in &definitions {
        // 限制样式继承深度，防止循环引用。
        let mut chain = Vec::new();
        let mut current = Some(node);
        while let Some(n) = current {
            if chain.len() >= 12 || chain.contains(&n) {
                break;
            }
            chain.push(n);
            current = value(n, "basedOn").and_then(|id| definitions.get(id).copied());
        }
        let mut style = Style {
            size: 14.67,
            ..Default::default()
        };
        for n in chain.into_iter().rev() {
            style.apply(n);
        }
        out.insert(id.to_owned(), style);
        if attr(node, "default") == Some("1") {
            out.insert(String::new(), style);
        }
    }
    out
}

fn paragraphs(
    p: Node<'_, '_>,
    styles: &Styles,
    images: &HashMap<String, Picture>,
    page: Option<(usize, usize)>,
) -> Vec<Paragraph> {
    let id = child(p, "pPr")
        .and_then(|pr| value(pr, "pStyle"))
        .unwrap_or_default();
    let mut style = styles
        .get(id)
        .or_else(|| styles.get(""))
        .copied()
        .unwrap_or(Style {
            size: 14.67,
            ..Default::default()
        });
    style.apply(p);
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut font = style;
    let mut parts = Vec::new();
    let mut pictures = Vec::new();
    let mut current = style;
    // 页码域可能带有 Word 上次保存的结果。用当前页码替换并跳过旧结果。
    let field_number = |instruction: &str| {
        let (index, total) = page?;
        match instruction.split_whitespace().next()? {
            "PAGE" => Some(index),
            "NUMPAGES" => Some(total),
            _ => None,
        }
    };
    let mut skip_result = false;
    let mut end_of_simple_field = 0;
    for n in p.descendants().filter(Node::is_element) {
        if n.range().start < end_of_simple_field {
            continue;
        }
        if skip_result {
            if n.tag_name().name() == "fldChar" && attr(n, "fldCharType") == Some("end") {
                skip_result = false;
            }
            continue;
        }
        let start = text.len();
        match n.tag_name().name() {
            "r" => {
                font = style;
                font.apply(n);
            }
            "t" => text.push_str(n.text().unwrap_or_default()),
            "tab" | "ptab" => text.push_str("    "),
            "drawing" => pictures.extend(drawing(n, images)),
            "lastRenderedPageBreak" | "br"
                if n.tag_name().name() == "lastRenderedPageBreak"
                    || attr(n, "type") == Some("page") =>
            {
                if !text.is_empty() || !pictures.is_empty() {
                    parts.push(Paragraph {
                        style: current,
                        text: std::mem::take(&mut text).into(),
                        runs: std::mem::take(&mut runs),
                        pictures: std::mem::take(&mut pictures),
                    });
                }
                current = style;
                current.page_break = true;
            }
            "br" | "cr" => text.push('\n'),
            "fldSimple" => {
                if let Some(number) = attr(n, "instr").and_then(field_number) {
                    text.push_str(&number.to_string());
                    end_of_simple_field = n.range().end;
                }
            }
            "instrText" => {
                if let Some(number) = n.text().and_then(field_number) {
                    text.push_str(&number.to_string());
                    skip_result = true;
                }
            }
            _ => continue,
        }
        if text.len() > start {
            if runs.is_empty() {
                current.size = font.size;
            }
            runs.push((start..text.len(), font.font));
        }
    }
    parts.push(Paragraph {
        style: current,
        text: text.into(),
        runs,
        pictures,
    });
    parts
}

fn has_edge(borders: Option<Node<'_, '_>>, edge: &str) -> Option<bool> {
    let kind = value(borders?, edge)?;
    Some(!matches!(kind, "nil" | "none"))
}

fn table(
    tbl: Node<'_, '_>,
    styles: &Styles,
    images: &HashMap<String, Picture>,
    blocks: &mut Vec<Block>,
) -> Option<()> {
    let table_props = child(tbl, "tblPr");
    let borders = table_props.and_then(|p| child(p, "tblBorders"));
    let grid_style = table_props.and_then(|p| value(p, "tblStyle")) == Some("TableGrid");
    let edge = |key| has_edge(borders, key).unwrap_or(grid_style);
    let grid: Vec<_> = child(tbl, "tblGrid")
        .into_iter()
        .flat_map(|g| g.children())
        .filter_map(|n| number(n, "w"))
        .collect();
    let rows: Vec<_> = tbl
        .children()
        .filter(|n| n.tag_name().name() == "tr")
        .collect();
    for (i, &tr) in rows.iter().enumerate() {
        let mut cells = Vec::new();
        let mut col = 0;
        let columns: Vec<_> = tr
            .children()
            .filter(|n| n.tag_name().name() == "tc")
            .collect();
        if columns.len() > 64 {
            return None;
        }
        for (j, &tc) in columns.iter().enumerate() {
            let props = child(tc, "tcPr");
            // 内框线只画一遍，单元格指定的边框优先于整表样式。
            let own = props.and_then(|p| child(p, "tcBorders"));
            let borders = [
                has_edge(own, "top").unwrap_or(i == 0 && edge("top")),
                has_edge(own, "right").unwrap_or_else(|| {
                    edge(if j + 1 == columns.len() {
                        "right"
                    } else {
                        "insideV"
                    })
                }),
                has_edge(own, "bottom").unwrap_or_else(|| {
                    edge(if i + 1 == rows.len() {
                        "bottom"
                    } else {
                        "insideH"
                    })
                }),
                has_edge(own, "left").unwrap_or(j == 0 && edge("left")),
            ];
            if child(tc, "tbl").is_some() {
                return None;
            }
            let span = props
                .and_then(|n| value(n, "gridSpan"))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1)
                .clamp(1, 64);
            let width = grid
                .get(col..col + span)
                .map(|g| g.iter().sum::<f32>())
                .or_else(|| {
                    props
                        .and_then(|n| child(n, "tcW"))
                        .and_then(|n| number(n, "w"))
                })
                .filter(|w| *w > 0.)
                .unwrap_or(span as f32);
            col += span;
            let fill = props
                .and_then(|n| child(n, "shd"))
                .and_then(|n| attr(n, "fill"))
                .and_then(color);
            let paragraphs = tc
                .children()
                .filter(|p| p.tag_name().name() == "p")
                .flat_map(|p| paragraphs(p, styles, images, None))
                .collect();
            cells.push(Cell {
                fraction: width,
                fill,
                borders,
                paragraphs,
            });
        }
        let sum: f32 = cells.iter().map(|c| c.fraction).sum();
        for cell in &mut cells {
            cell.fraction /= sum;
        }
        blocks.push(Block::Row(cells));
    }
    Some(())
}

fn pictures(
    archive: &mut Archive,
    body: Node<'_, '_>,
    links: &HashMap<String, String>,
) -> HashMap<String, Picture> {
    let mut images = HashMap::new();
    let mut media = Media::new();
    for id in body
        .descendants()
        .filter(|n| n.tag_name().name() == "blip")
        .filter_map(|n| attr(n, "embed"))
    {
        let Some(path) = links.get(id).filter(|s| s.starts_with("word/media/")) else {
            continue;
        };
        if images.contains_key(id) {
            continue;
        }
        if let Some(pic) = media.load(archive, path) {
            images.insert(id.to_owned(), pic);
        }
    }
    images
}

fn drawing(n: Node<'_, '_>, images: &HashMap<String, Picture>) -> Option<Illustration> {
    let blip = n.descendants().find(|n| n.tag_name().name() == "blip")?;
    let pic = images.get(attr(blip, "embed")?)?;
    let mut size = pic.natural;
    if let Some(ext) = n.descendants().find(|n| n.tag_name().name() == "extent") {
        size = [number(ext, "cx")? / 9525., number(ext, "cy")? / 9525.];
    }
    let [w, h] = size;
    (w > 0. && h > 0. && h <= 4096. && h / w < 50.).then_some(Illustration {
        image: pic.image.clone()?,
        width: w,
        height: h,
    })
}

pub(crate) fn read(archive: &mut Archive) -> Option<Document> {
    let mut budget = 10 * 1024 * 1024;
    let source = part(archive, "word/document.xml", &mut budget)?;
    let doc = xml(&source)?;
    let body = child(doc.root_element(), "body")?;
    let section = child(body, "sectPr");
    let size = section.and_then(|s| child(s, "pgSz"));
    let width = (size.and_then(|s| number(s, "w")).unwrap_or(11906.) / 15.).clamp(320., 2000.);
    let height = (size.and_then(|s| number(s, "h")).unwrap_or(16838.) / 15.).clamp(320., 2400.);
    let margins = ["top", "right", "bottom", "left"].map(|key| {
        (section
            .and_then(|s| child(s, "pgMar"))
            .and_then(|m| number(m, key))
            .unwrap_or(1080.)
            / 15.)
            .min(width / 4.)
    });
    // 超大文档走原有文本预览，避免每次重绘创建过多 GPUI 元素。
    if body
        .descendants()
        .filter(|n| {
            matches!(
                n.tag_name().name(),
                "p" | "tc" | "drawing" | "tr" | "br" | "lastRenderedPageBreak"
            )
        })
        .count()
        > 3000
    {
        return None;
    }
    let styles = styles(&part(archive, "word/styles.xml", &mut budget).unwrap_or_default());
    let links = links(archive, "word/document.xml", &mut budget);
    let images = pictures(archive, body, &links);
    let mut pages = Vec::new();
    let mut page = Page::default();
    for n in body.children().filter(Node::is_element) {
        match n.tag_name().name() {
            "p" => {
                for p in paragraphs(n, &styles, &images, None) {
                    if p.style.page_break {
                        if !page.blocks.is_empty() {
                            pages.push(std::mem::take(&mut page));
                        }
                        if p.text.is_empty() && p.pictures.is_empty() {
                            continue;
                        }
                    }
                    page.blocks.push(Block::Text(p));
                }
            }
            "tbl" => table(n, &styles, &images, &mut page.blocks)?,
            "sectPr" => {}
            _ if n.descendants().any(|v| v.tag_name().name() == "t") => return None,
            _ => {}
        }
    }
    if pages.is_empty() {
        pages = paginate::paginate(
            page,
            width - margins[1] - margins[3],
            height - margins[0] - margins[2],
        );
    } else if !page.blocks.is_empty() {
        pages.push(page);
    }
    let total = pages.len();
    if total == 0 || total > 200 {
        return None;
    }
    for tag in ["headerReference", "footerReference"] {
        let Some(path) = section
            .and_then(|s| child(s, tag))
            .and_then(|n| attr(n, "id"))
            .and_then(|id| links.get(id))
        else {
            continue;
        };
        let Some(data) = part(archive, path, &mut budget) else {
            continue;
        };
        if data.len() * total > 2 * 1024 * 1024 {
            continue;
        }
        let Some(tree) = xml(&data) else { continue };
        for (i, page) in pages.iter_mut().enumerate() {
            let lines = tree
                .root_element()
                .children()
                .filter(|p| p.tag_name().name() == "p")
                .take(12)
                .flat_map(|p| paragraphs(p, &styles, &HashMap::new(), Some((i + 1, total))))
                .collect();
            if tag == "headerReference" {
                page.header = lines;
            } else {
                page.footer = lines;
            }
        }
    }
    Some(Document {
        body_chars: super::body_chars(&pages),
        width,
        height,
        margins,
        pages,
    })
}
