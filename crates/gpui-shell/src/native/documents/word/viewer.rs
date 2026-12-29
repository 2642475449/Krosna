use super::*;
use crate::{shell::symbol, Workbench};
use gpui::{App, ScrollHandle, Window};
use ui::{ButtonVariant, ControlSize};

#[derive(Default)]
struct ViewState {
    scroll: ScrollHandle,
    zoom: Option<f32>,
}

impl Document {
    fn dimensions(&self, available: f32, zoom: Option<f32>) -> (f32, f32) {
        if let Some(scale) = zoom {
            return (self.width * scale, scale);
        }
        let width = (available - if available < 650. { 18. } else { 34. }).clamp(1., self.width);
        let body = self.width - self.margins[1] - self.margins[3];
        let scale = (width / self.width)
            .max((width * 0.92 / body).min(0.8))
            .clamp(0.72, 1.);
        (width, scale)
    }

    // 标签栏和正文共享当前标签的滚动、缩放状态，操作区不参与标签拖放排序。
    pub(crate) fn view(
        &self,
        id: usize,
        available: f32,
        auxiliary: bool,
        workbench: &Workbench,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::Stateful<Div>, Div) {
        let hints = [
            "pdfPreviousPage",
            "pdfNextPage",
            "pdfZoomOut",
            "zoomReset",
            "pdfZoomIn",
            "zoomFit",
        ]
        .map(|key| workbench.t(key));
        let key = if auxiliary {
            "aux-word-view"
        } else {
            "word-view"
        };
        let state = window.use_keyed_state((key, id), cx, |_, _| ViewState::default());
        let view = state.read(cx);
        let scroll = view.scroll.clone();
        let (width, scale) = self.dimensions(available, view.zoom);
        let total = self.pages.len();
        let current =
            if scroll.max_offset().y > px(0.) && -scroll.offset().y >= scroll.max_offset().y {
                total - 1
            } else {
                scroll.top_item().min(total - 1)
            };
        let theme = workbench.theme;

        let pages = self.pages.iter().map(|page| {
            ui::row()
                .min_w(px(width + 12.))
                .w_full()
                .justify_center()
                .py(px(12.))
                .child(self.sheet(page, width, scale))
        });
        let area = ui::col()
            .id(("word-pages", id))
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&scroll)
            .children(pages);

        let space = (available
            - if auxiliary {
                crate::docks::AUX_FILE_ACTIONS_WIDTH
            } else {
                0.
            })
        .max(0.);
        let compact = space < 480.;
        let mut bar = ui::row()
            .id(("word-actions", id))
            .max_w(px((space - 72.).max(42.)))
            .overflow_x_scroll()
            .mx(px(4.))
            .text_size(px(ui::tokens::TEXT_LABEL))
            .text_color(theme.text);
        if total > 1 {
            bar = bar
                .child(crate::documents::page_controls(
                    theme,
                    &hints,
                    current,
                    total,
                    move |target, w, _| {
                        scroll.scroll_to_top_of_item(target);
                        w.refresh();
                        w.on_next_frame(|w, _| w.refresh());
                    },
                ))
                .child(div().mx_2().w(px(1.)).h(px(14.)).bg(theme.card_border));
        }
        for (index, label, zoom) in [
            (
                2,
                symbol("min", 14.).into_any_element(),
                Some((scale / 1.2).max(0.4)),
            ),
            (
                3,
                format!("{:.0}%", scale * 100.).into_any_element(),
                Some(1.),
            ),
            (
                4,
                symbol("plus", 14.).into_any_element(),
                Some((scale * 1.2).min(3.)),
            ),
            (
                5,
                if compact {
                    symbol("compress", 14.).into_any_element()
                } else {
                    hints[5].clone().into_any_element()
                },
                None,
            ),
        ] {
            let state = state.clone();
            let control = ui::button(
                theme,
                ("word-control", index),
                ButtonVariant::Ghost,
                ControlSize::Compact,
                label,
            )
            .flex_shrink_0()
            .px(px(if compact { 4. } else { 6. }))
            .tooltip(ui::tooltip(hints[index].clone(), theme))
            .on_click(move |_, _, cx| {
                state.update(cx, |view, cx| {
                    view.zoom = zoom;
                    view.scroll.scroll_to_top_of_item(current);
                    cx.notify();
                })
            });
            bar = bar.child(control);
        }
        let body = ui::col()
            .size_full()
            .bg(ui::mix_color(theme.app, theme.muted, 0.08))
            .child(area);
        (bar, body)
    }
}
