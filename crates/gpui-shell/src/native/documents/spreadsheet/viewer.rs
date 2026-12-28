use super::*;
use crate::{style::Theme, ui};
use gpui::{div, prelude::*, px, App, Div, FontWeight, ScrollHandle, Window};
use std::sync::Arc;

#[derive(Default)]
struct State {
    sheet: usize,
    selected: Position,
    scroll: ScrollHandle,
}

#[derive(IntoElement)]
struct Viewer(Arc<Workbook>, Theme);

impl Workbook {
    pub(crate) fn view(self: &Arc<Self>, id: usize, theme: Theme) -> Div {
        div().size_full().child(
            div()
                .id(("workbook", id))
                .size_full()
                .child(Viewer(self.clone(), theme)),
        )
    }
}

const LEFT: f32 = 48.;
const TOP: f32 = 26.;

fn visible(edges: &[f32], start: f32, span: f32) -> Vec<usize> {
    let first = edges.partition_point(|&v| v <= start).saturating_sub(1);
    let end = edges.partition_point(|&v| v < start + span);
    (first.saturating_sub(1)..(end + 1).min(edges.len() - 1))
        .filter(|&i| edges[i + 1] > edges[i])
        .collect()
}

fn address((r, c): Position) -> String {
    format!("{}{}", column(c), r + 1)
}

fn header(t: Theme, selected: bool, text: String) -> Div {
    ui::row()
        .justify_center()
        .overflow_hidden()
        .bg(if selected { t.active } else { t.app })
        .text_color(if selected { t.accent } else { t.muted })
        .text_size(px(11.))
        .border_r_1()
        .border_b_1()
        .border_color(t.card_border)
        .child(text)
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self(book, t) = self;
        let state = window.use_keyed_state("grid", cx, |_, _| State {
            sheet: book.active,
            ..Default::default()
        });
        let view = state.read(cx);
        let active = view.sheet.min(book.sheets.len() - 1);
        let sheet = &book.sheets[active];
        let sel = view.selected;
        let scroll = view.scroll.clone();
        let offset = scroll.offset();
        let (x, y) = (f32::from(-offset.x), f32::from(-offset.y));
        let size = scroll.bounds().size;
        let viewport = window.viewport_size();
        let w = f32::from(if size.width > px(0.) {
            size.width
        } else {
            viewport.width
        });
        let h = f32::from(if size.height > px(0.) {
            size.height
        } else {
            viewport.height
        });
        let rows = visible(&sheet.rows, y, h);
        let cols = visible(&sheet.cols, x, w);
        let mut grid = div()
            .relative()
            .flex_none()
            .w(px(LEFT + sheet.cols.last().copied().unwrap_or_default()))
            .h(px(TOP + sheet.rows.last().copied().unwrap_or_default()));
        let mut covered = std::collections::HashSet::new();
        let mut regions = Vec::new();
        for &(a, b) in &sheet.merges {
            if sheet.rows[b.0 + 1] < y
                || sheet.rows[a.0] > y + h
                || sheet.cols[b.1 + 1] < x
                || sheet.cols[a.1] > x + w
            {
                continue;
            }
            for &r in rows.iter().filter(|&&r| (a.0..=b.0).contains(&r)) {
                for &c in cols.iter().filter(|&&c| (a.1..=b.1).contains(&c)) {
                    covered.insert((r, c));
                }
            }
            regions.push((a, b));
        }
        for &r in &rows {
            for &c in &cols {
                if !covered.contains(&(r, c)) {
                    regions.push(((r, c), (r, c)));
                }
            }
        }
        for (pos, end) in regions {
            let (r, c) = pos;
            let width = sheet.cols[end.1 + 1] - sheet.cols[c];
            let height = sheet.rows[end.0 + 1] - sheet.rows[r];
            if width <= 0. || height <= 0. {
                continue;
            }
            let cell = sheet.cells.get(&pos);
            let style = cell.map(|v| v.style).unwrap_or_default();
            let bg = style.fill.unwrap_or(t.panel);
            let mut ink = style.ink.unwrap_or(t.text);
            if ui::button::contrast(ink, bg) < 4.5 {
                ink = ui::button::contrasting_ink(bg, gpui::black().to_rgb());
            }
            let [top, _, _, left] = style.borders;
            let border = if pos == sel {
                t.accent
            } else if style.borders.iter().any(|&v| v) {
                ui::mix_color(bg, ink, 0.5)
            } else {
                t.card_border
            };
            let state = state.clone();
            let tile = ui::row()
                .id(("cell", r * 16384 + c))
                .absolute()
                .left(px(LEFT + sheet.cols[c]))
                .top(px(TOP + sheet.rows[r]))
                .w(px(width))
                .h(px(height))
                .overflow_hidden()
                .px(px(5.))
                .bg(bg)
                .text_color(ink)
                .border_r_1()
                .border_b_1()
                .border_color(border)
                .when(top, |d| d.border_t_1())
                .when(left, |d| d.border_l_1())
                .when(pos == sel, |d| d.border_2())
                .when_some(cell, |d, cell| {
                    let size = style.size.unwrap_or(13.);
                    let align = style.align.unwrap_or(if cell.numeric {
                        gpui::TextAlign::Right
                    } else {
                        gpui::TextAlign::Left
                    });
                    d.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .text_align(align)
                            .text_size(px(size))
                            .line_height(px(size * 1.28))
                            .when(!style.wrap, |d| d.truncate())
                            .when(style.bold, |d| d.font_weight(FontWeight::BOLD))
                            .when(style.italic, |d| d.italic())
                            .child(cell.text.clone()),
                    )
                })
                .on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.selected = pos;
                        cx.notify()
                    })
                });
            grid = grid.child(tile);
        }
        for c in cols {
            grid = grid.child(
                header(t, c == sel.1, column(c))
                    .absolute()
                    .top(px(y))
                    .left(px(LEFT + sheet.cols[c]))
                    .w(px(sheet.cols[c + 1] - sheet.cols[c]))
                    .h(px(TOP)),
            );
        }
        for r in rows {
            grid = grid.child(
                header(t, r == sel.0, (r + 1).to_string())
                    .absolute()
                    .left(px(x))
                    .top(px(TOP + sheet.rows[r]))
                    .w(px(LEFT))
                    .h(px(sheet.rows[r + 1] - sheet.rows[r])),
            );
        }
        grid = grid.child(
            header(t, false, String::new())
                .absolute()
                .top(px(y))
                .left(px(x))
                .w(px(LEFT))
                .h(px(TOP)),
        );
        let value = sheet
            .cells
            .get(&sel)
            .map(|c| c.formula.as_ref().unwrap_or(&c.text).clone())
            .unwrap_or_default();
        let bar = ui::row()
            .h(px(32.))
            .border_b_1()
            .border_color(t.card_border)
            .child(
                ui::mono(t, address(sel))
                    .w(px(72.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(t.accent),
            )
            .child(div().h(px(16.)).w(px(1.)).bg(t.border))
            .child(div().px_3().flex_1().min_w_0().truncate().child(value));
        let tabs = book.sheets.iter().enumerate().map(|(i, s)| {
            let state = state.clone();
            ui::segment(t, ("sheet", i), s.name.clone(), i == active)
                .text_size(px(12.))
                .when(i != active, |d| {
                    d.on_click(move |_, _, cx| {
                        state.update(cx, |s, cx| {
                            *s = State {
                                sheet: i,
                                ..Default::default()
                            };
                            cx.notify();
                        })
                    })
                })
        });
        ui::col()
            .size_full()
            .bg(t.panel)
            .text_color(t.text)
            .child(bar)
            .child(
                div()
                    .id(("grid-body", active))
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_scroll()
                    .track_scroll(&scroll)
                    .child(grid),
            )
            .child(
                ui::row()
                    .id("sheet-tabs")
                    .h(px(35.))
                    .px_1()
                    .gap_1()
                    .bg(t.app)
                    .border_t_1()
                    .border_color(t.card_border)
                    .overflow_x_scroll()
                    .children(tabs),
            )
    }
}
