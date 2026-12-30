//! 只读 DOCX 预览。保留文档指定的分页和列宽，允许内容撑开纸张以免裁切。
pub(super) mod doc;
mod paginate;
mod parse;
#[cfg(test)]
mod tests;
mod viewer;

use crate::{style::Theme, ui};
use gpui::{
    div, img, prelude::*, px, Div, FontWeight, HighlightStyle, Rgba, SharedString, StyledText,
};
use std::{ops::Range, sync::Arc};

pub(crate) use parse::read;

// 回退到文本预览时，排除 XML 缩进、元数据和预览附加的换行。
pub(crate) fn fallback_chars(source: &str, odf: bool) -> Option<u64> {
    let doc = super::ooxml::xml(source)?;
    let body = super::ooxml::child(doc.root_element(), "body")?;
    let mut count = 0;
    for node in body.descendants() {
        if odf && node.has_tag_name("s") {
            count += super::ooxml::attr(node, "c").unwrap_or("1").parse::<u32>().ok()? as u64;
        } else if node.is_text() {
            let visible = if odf {
                node.ancestors().any(|n| n.has_tag_name("p") || n.has_tag_name("h"))
            } else {
                node.parent()?.has_tag_name("t")
            };
            if visible {
                count += node.text()?.chars().count() as u64;
            }
        }
    }
    Some(count)
}

fn body_chars(pages: &[Page]) -> u64 {
    pages.iter().flat_map(|page| &page.blocks).map(|block| match block {
        Block::Text(p) => p.text.chars().count() as u64,
        Block::Row(cells) => cells.iter().flat_map(|cell| &cell.paragraphs)
            .map(|p| p.text.chars().count() as u64).sum(),
    }).sum()
}

pub struct Document {
    pub(crate) body_chars: u64,
    width: f32,
    height: f32,
    // 上、右、下、左页边距
    margins: [f32; 4],
    pages: Vec<Page>,
}

#[derive(Default)]
struct Page {
    header: Vec<Paragraph>,
    blocks: Vec<Block>,
    footer: Vec<Paragraph>,
}

enum Block {
    Text(Paragraph),
    Row(Vec<Cell>),
}

struct Cell {
    fraction: f32,
    fill: Option<Rgba>,
    borders: [bool; 4],
    paragraphs: Vec<Paragraph>,
}

#[derive(Default, Clone, Copy)]
struct Font {
    color: Option<Rgba>,
    bold: bool,
    italic: bool,
}

#[derive(Default, Clone, Copy)]
struct Style {
    font: Font,
    size: f32,
    line: f32,
    before: f32,
    after: f32,
    align: gpui::TextAlign,
    page_break: bool,
    keep_next: bool,
}

struct Illustration {
    image: Arc<gpui::Image>,
    width: f32,
    height: f32,
}

struct Paragraph {
    pictures: Vec<Illustration>,
    style: Style,
    text: SharedString,
    runs: Vec<(Range<usize>, Font)>,
}

impl Style {
    fn line_height(self) -> f32 {
        if self.line > 0. {
            self.line.max(self.size * 1.15)
        } else {
            self.size * 1.45
        }
    }
}

impl Paragraph {
    fn view(&self, scale: f32, paper: Theme, bg: Rgba, available: f32) -> Div {
        let style = self.style;
        let size = style.size * scale;
        let line = style.line_height() * scale;
        let text = StyledText::new(self.text.clone()).with_highlights(self.runs.iter().map(
            |(range, font)| {
                let color = font.color.unwrap_or(paper.text);
                let ink = if ui::button::contrast(color, bg) >= 4.5 {
                    color
                } else {
                    ui::button::contrasting_ink(bg, gpui::black().to_rgb())
                };
                (
                    range.clone(),
                    HighlightStyle {
                        color: Some(ink.into()),
                        font_weight: font.bold.then_some(FontWeight::BOLD),
                        font_style: font.italic.then_some(gpui::FontStyle::Italic),
                        ..Default::default()
                    },
                )
            },
        ));
        let pictures = self.pictures.iter().map(|pic| {
            let width = (pic.width * scale).min(available);
            ui::row().justify_center().child(
                img(pic.image.clone())
                    .w(px(width))
                    .h(px(width * pic.height / pic.width)),
            )
        });
        ui::col()
            .w_full()
            .flex_none()
            .pt(px(style.before * scale))
            .pb(px(style.after * scale))
            .text_align(style.align)
            .text_size(px(size))
            .line_height(px(line))
            .min_h(px(line))
            .when(!self.text.is_empty(), |d| d.child(text))
            .children(pictures)
    }
}

impl Document {
    fn sheet(&self, page: &Page, width: f32, scale: f32) -> Div {
        // 纸张与正文成对使用浅色主题，文档自身的颜色保持不变。
        static PAPER: std::sync::LazyLock<Theme> = std::sync::LazyLock::new(|| Theme::load(2));
        let paper = *PAPER;
        let [top, mut right, bottom, mut left] = self.margins.map(|m| m * scale);
        // 窄栏先收窄页边距，保留可读字号，单元格内的正文可自然换行。
        let room =
            (width - (self.width - self.margins[1] - self.margins[3]) * scale).max(width * 0.08);
        let ratio = (room / (left + right).max(1.)).min(1.);
        left *= ratio;
        right *= ratio;
        let inner = width - left - right;
        let paragraphs = |p: &Paragraph| p.view(scale, paper, paper.panel, inner);

        let blocks = page.blocks.iter().map(|block| match block {
            Block::Text(p) => paragraphs(p),
            Block::Row(cells) => ui::row().items_stretch().children(cells.iter().map(|cell| {
                let width = inner * cell.fraction;
                let padding = (width * 0.1).min(7. * scale);
                let bg = cell.fill.unwrap_or(paper.panel);
                let [top, right, bottom, left] = cell.borders;
                ui::col()
                    .flex_none()
                    .justify_center()
                    .w(px(width))
                    .px(px(padding))
                    .bg(bg)
                    .border_color(ui::mix_color(bg, paper.text, 0.35))
                    .when(top, |d| d.border_t_1())
                    .when(right, |d| d.border_r_1())
                    .when(bottom, |d| d.border_b_1())
                    .when(left, |d| d.border_l_1())
                    .children(
                        cell.paragraphs
                            .iter()
                            .map(|p| p.view(scale, paper, bg, width - padding * 2.)),
                    )
            })),
        });
        ui::col()
            .flex_none()
            .w(px(width))
            .min_h(px(self.height * scale))
            .pl(px(left))
            .pr(px(right))
            .bg(paper.panel)
            .text_color(paper.text)
            .shadow_sm()
            .child(
                ui::col()
                    .flex_none()
                    .min_h(px(top))
                    .justify_center()
                    .children(page.header.iter().map(paragraphs)),
            )
            .children(blocks)
            .child(div().flex_1())
            .child(
                ui::col()
                    .flex_none()
                    .min_h(px(bottom))
                    .justify_center()
                    .children(page.footer.iter().map(paragraphs)),
            )
    }
}
