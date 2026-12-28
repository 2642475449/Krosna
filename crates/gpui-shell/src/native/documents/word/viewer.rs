use super::*;
use crate::{shell::symbol, Workbench};
use gpui::{App, ScrollHandle, Window};
use ui::{ButtonVariant, ControlSize};

#[derive(Default)]
struct ViewState {
    scroll: ScrollHandle,
    zoom: Option<f32>,
}

#[derive(IntoElement)]
struct Viewer {
    doc: Arc<Document>,
    available: f32,
    theme: Theme,
    hints: [String; 6],
}

impl Document {
    pub(crate) fn view(self: &Arc<Self>, id: usize, available: f32, workbench: &Workbench) -> Div {
        let hints = [
            "pdfPreviousPage",
            "pdfNextPage",
            "pdfZoomOut",
            "zoomReset",
            "pdfZoomIn",
            "zoomFit",
        ]
        .map(|key| workbench.t(key));
        div()
            .size_full()
            .child(div().id(("word", id)).size_full().child(Viewer {
                doc: self.clone(),
                available,
                theme: workbench.theme,
                hints,
            }))
    }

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
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("word-view", cx, |_, _| ViewState::default());
        let view = state.read(cx);
        let scroll = view.scroll.clone();
        let (width, scale) = self.doc.dimensions(self.available, view.zoom);
        let total = self.doc.pages.len();
        let current =
            if scroll.max_offset().y > px(0.) && -scroll.offset().y >= scroll.max_offset().y {
                total - 1
            } else {
                scroll.top_item().min(total - 1)
            };
        let theme = self.theme;

        let pages = self.doc.pages.iter().map(|page| {
            ui::row()
                .min_w(px(width + 12.))
                .w_full()
                .justify_center()
                .py(px(12.))
                .child(self.doc.sheet(page, width, scale))
        });
        let area = ui::col()
            .id("pages")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .track_scroll(&scroll)
            .children(pages);

        let mut bar = ui::row()
            .h(px(34.))
            .justify_center()
            .text_size(px(ui::tokens::TEXT_LABEL))
            .border_t_1()
            .border_color(theme.card_border)
            .bg(theme.panel)
            .text_color(theme.text);
        if total > 1 && self.available >= 300. {
            bar = bar
                .child(crate::documents::page_controls(
                    theme,
                    &self.hints,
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
            (5, self.hints[5].clone().into_any_element(), None),
        ] {
            let state = state.clone();
            let control = ui::button(
                theme,
                ("word-control", index),
                ButtonVariant::Ghost,
                ControlSize::Compact,
                label,
            )
            .px(px(6.))
            .tooltip(ui::tooltip(self.hints[index].clone(), theme))
            .on_click(move |_, _, cx| {
                state.update(cx, |view, cx| {
                    view.zoom = zoom;
                    view.scroll.scroll_to_top_of_item(current);
                    cx.notify();
                })
            });
            bar = bar.child(control);
        }
        ui::col()
            .size_full()
            .bg(ui::mix_color(theme.app, theme.muted, 0.08))
            .child(area)
            .child(bar)
    }
}
