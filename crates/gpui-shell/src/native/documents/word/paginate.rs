//! 未保存分页位置的 DOCX 在后台按原始纸张尺寸估算分页，缩放时保持页码稳定。
use super::*;

impl Paragraph {
    fn estimated_height(&self, width: f32) -> f32 {
        let style = self.style;
        // 拉丁字符按平均字宽估算，汉字按全角计算。最终换行和绘制由 GPUI 完成。
        let lines = if self.text.is_empty() {
            0.
        } else {
            self.text
                .split('\n')
                .map(|s| {
                    let em: f32 = s
                        .chars()
                        .map(|c| if c.is_ascii() { 0.54 } else { 1. })
                        .sum();
                    (em * style.size / width.max(1.)).ceil().max(1.)
                })
                .sum::<f32>()
        };
        let images: f32 = self
            .pictures
            .iter()
            .map(|pic| pic.height * (width / pic.width).min(1.))
            .sum();
        style.before + style.after + (style.line_height() * lines + images).max(style.line_height())
    }
}

impl Block {
    fn estimated_height(&self, width: f32) -> f32 {
        match self {
            Self::Text(p) => p.estimated_height(width),
            Self::Row(cells) => cells
                .iter()
                .map(|cell| {
                    let w = width * cell.fraction;
                    let inner = w - (w * 0.2).min(14.);
                    cell.paragraphs
                        .iter()
                        .map(|p| p.estimated_height(inner))
                        .sum::<f32>()
                })
                .fold(0., f32::max),
        }
    }
}

pub(super) fn paginate(page: Page, width: f32, height: f32) -> Vec<Page> {
    let mut pages = Vec::new();
    let mut current = Page::default();
    let mut used = 0.;
    let mut blocks = page.blocks.into_iter().peekable();
    while let Some(mut block) = blocks.next() {
        let h = block.estimated_height(width);
        let reserve = if matches!(&block, Block::Text(p) if p.style.keep_next) {
            blocks
                .peek()
                .map_or(0., |next| next.estimated_height(width))
        } else {
            0.
        };
        let needed = if h + reserve <= height {
            h + reserve
        } else {
            h
        };
        if used + needed > height && !current.blocks.is_empty() {
            // 同页相邻行共用一条边框，跨页时下一行也需要自己的上边框。
            if let (Some(Block::Row(prev)), Block::Row(next)) = (current.blocks.last(), &mut block)
            {
                for (above, below) in prev.iter().zip(next) {
                    below.borders[0] |= above.borders[2];
                }
            }
            pages.push(std::mem::take(&mut current));
            used = 0.;
        }
        current.blocks.push(block);
        used += h;
    }
    if !current.blocks.is_empty() {
        pages.push(current);
    }
    pages
}
