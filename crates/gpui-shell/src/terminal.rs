//! 终端的坐标单位是单元格。共享列边界只取整一次，避免在高 DPI 下累积偏移。
use crate::scene::bounds;
use gpui::{
    canvas, fill, prelude::*, px, rgba, AnyElement, App, Bounds, ContentMask, FontFeatures,
    FontStyle, FontWeight, Pixels, TextAlign, Window,
};
use krosna_lib::workspace_surface::{CellRun, TerminalFrame, TerminalGrid};
use std::sync::{Arc, OnceLock};

// 与 workspaceTerminal.ts 的 CellStyle 保持一致。
const BOLD: u16 = 1;
const ITALIC: u16 = 2;
const UNDERLINE: u16 = 4;
const STRIKE: u16 = 8;
const OVERLINE: u16 = 16;
const DIM: u16 = 32;
const WIDE: u16 = 64;
const CLUSTER: u16 = 128;
const CURSOR: u16 = 0x700;
const BAR: u16 = 0x100;
const LOW: u16 = 0x200;
const OUTLINE: u16 = 0x300;

// 诊断只记录状态位，不输出单元格或输入法内容。
pub fn diagnostics(grids: &[TerminalGrid]) -> u8 {
    let mut state = 0;
    for grid in grids {
        state |= 1
            | ((grid.alternate as u8) << 2)
            | ((grid.selected as u8) << 3)
            | ((grid.scrolled as u8) << 4)
            | ((grid.preedit.is_some() as u8) << 6);
        for run in grid.rows.iter().flatten() {
            if !run.6.is_ascii() {
                state |= 2;
            }
            if run.4 & CURSOR != 0 {
                state |= 32;
            }
            if state & 34 == 34 {
                break;
            }
        }
    }
    state
}

fn edge(length: i32, index: u16, count: u16) -> i32 {
    (length * i32::from(index) + i32::from(count) / 2) / i32::from(count)
}

fn cell(grid: &TerminalGrid, row: u16, col: u16, span: u16) -> [i32; 4] {
    let [x, y, w, h] = grid.rect;
    let rows = grid.rows.len() as u16;
    let left = edge(w, col, grid.cols);
    let top = edge(h, row, rows);
    [
        x + left,
        y + top,
        edge(w, col + span, grid.cols) - left,
        edge(h, row + 1, rows) - top,
    ]
}

fn family(text: &str, flags: u16, window: &Window) -> &'static str {
    if text
        .chars()
        .any(|c| matches!(c as u32, 0x1f000..=0x1faff | 0xfe0f))
    {
        return "Segoe UI Emoji";
    }
    if flags & WIDE != 0 && text.chars().any(|c| matches!(c as u32, 0x2e80..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60 | 0x20000..=0x323af)) {
        return "Microsoft YaHei UI";
    }
    static FAMILY: OnceLock<&str> = OnceLock::new();
    FAMILY.get_or_init(|| {
        let names = window.text_system().all_font_names();
        ["Cascadia Code", "Fira Code"]
            .into_iter()
            .find(|family| names.iter().any(|name| name == family))
            .unwrap_or("Consolas")
    })
}

fn paint_run(
    grid: &TerminalGrid,
    row: u16,
    run: &CellRun,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let CellRun(col, span, fg, bg, style, decoration, text) = run;
    let [x, y, w, h] = cell(grid, row, *col, *span);
    if w < 1 || h < 1 {
        return;
    }
    let rect = bounds([x, y, w, h], scale);
    if *bg != grid.background {
        window.paint_quad(fill(rect, rgba(*bg)));
    }
    let stroke = (scale.round() as i32).clamp(1, h.min(w));
    let mut quad = |r, color| window.paint_quad(fill(bounds(r, scale), rgba(color)));
    let mut color = *fg;
    if style & DIM != 0 {
        color = (color & !255) | 128;
    }
    // 连续水平分隔线不依赖字体两侧的留白。
    let separator = !text.is_empty() && text.chars().all(|c| c == '─');
    if separator {
        quad([x, y + h / 2, w, stroke], color);
    }
    if style & UNDERLINE != 0 {
        quad([x, y + h - stroke, w, stroke], *decoration);
    }
    if style & STRIKE != 0 {
        quad([x, y + h / 2, w, stroke], color);
    }
    if style & OVERLINE != 0 {
        quad([x, y, w, stroke], color);
    }
    if !separator && !text.is_empty() {
        let mut run = window.text_style().to_run(text.len());
        run.font = gpui::font(family(text, *style, window));
        run.font.features = FontFeatures::disable_ligatures();
        if style & BOLD != 0 {
            run.font.weight = FontWeight(700.);
        }
        if style & ITALIC != 0 {
            run.font.style = FontStyle::Italic;
        }
        run.color = rgba(color).into();
        // 组合字符、变体选择符和 ZWJ 序列一起塑形，在一个单元格范围内落笔。
        let advance = (style & CLUSTER == 0).then(|| {
            let columns = if style & WIDE != 0 { 2. } else { 1. };
            px(grid.rect[2] as f32 / scale / f32::from(grid.cols) * columns)
        });
        let line = window.text_system().shape_line(
            text.clone().into(),
            px(f32::from(grid.font) / scale),
            &[run],
            advance,
        );
        window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
            let _ = line.paint(
                rect.origin,
                rect.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        });
    }
    let mut cursor = |r| window.paint_quad(fill(bounds(r, scale), rgba(*decoration)));
    match style & CURSOR {
        BAR => cursor([x, y, stroke, h]),
        LOW => cursor([x, y + h - stroke, w, stroke]),
        OUTLINE => {
            cursor([x, y, w, stroke]);
            cursor([x, y + h - stroke, w, stroke]);
            cursor([x, y, stroke, h]);
            cursor([x + w - stroke, y, stroke, h]);
        }
        _ => {} // 实心光标已使用光标背景和反色字形。
    }
}

fn paint_preedit(grid: &TerminalGrid, scale: f32, window: &mut Window, cx: &mut App) {
    let Some((col, row, text)) = &grid.preedit else {
        return;
    };
    if text.is_empty() {
        return;
    }
    let mut rect = bounds(cell(grid, *row, *col, grid.cols - col), scale);
    let mut run = window.text_style().to_run(text.len());
    run.font = gpui::font(family(text, WIDE, window));
    run.color = rgba(grid.foreground).into();
    let line = window.text_system().shape_line(
        text.clone().into(),
        px(f32::from(grid.font) / scale),
        &[run],
        None,
    );
    rect.size.width = line.width.min(rect.size.width);
    window.paint_quad(fill(rect, rgba(grid.background)));
    let mut origin = rect.origin;
    origin.x -= line.width - rect.size.width;
    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        let _ = line.paint(origin, rect.size.height, TextAlign::Left, None, window, cx);
    });
    rect.origin.y += rect.size.height - px(1.);
    rect.size.height = px(1.);
    window.paint_quad(fill(rect, rgba(grid.foreground)));
}

pub fn render(frame: Arc<TerminalFrame>, scale: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |viewport: Bounds<Pixels>, _, window, cx| {
            if !scale.is_finite() || scale <= 0. {
                return;
            }
            for grid in &frame.grids {
                let rect = bounds(grid.rect, scale).intersect(&viewport);
                window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
                    window.paint_quad(fill(rect, rgba(grid.background)));
                    for (row, runs) in grid.rows.iter().enumerate() {
                        for run in runs {
                            paint_run(grid, row as u16, run, scale, window, cx);
                        }
                    }
                    paint_preedit(grid, scale, window, cx);
                });
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_edges_are_gapless_for_mixed_cell_widths() {
        for length in [641, 805, 1127, 1599] {
            let mut column = 0;
            let mut width = 0;
            for span in [1, 2, 1, 2, 2, 1, 71] {
                let start = edge(length, column, 80);
                assert_eq!(start, width);
                width += edge(length, column + span, 80) - start;
                column += span;
            }
            assert_eq!(width, length);
        }
    }
}
