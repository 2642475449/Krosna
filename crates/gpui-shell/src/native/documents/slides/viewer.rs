use super::*;
use crate::{layout, style::Theme, ui, Workbench};
use gpui::{
    div, img, prelude::*, px, uniform_list, App, Div, FontWeight, UniformListScrollHandle, Window,
};

#[derive(Default)]
struct State {
    index: usize,
    thumbnails: UniformListScrollHandle,
}

#[derive(IntoElement)]
struct Viewer {
    deck: Arc<Deck>,
    area: layout::Rect,
    theme: Theme,
    hints: [String; 2],
}

impl Deck {
    pub(crate) fn view(
        self: &Arc<Self>,
        id: usize,
        area: layout::Rect,
        workbench: &Workbench,
    ) -> Div {
        div()
            .size_full()
            .child(div().id(("slides", id)).size_full().child(Viewer {
                deck: self.clone(),
                area,
                theme: workbench.theme,
                hints: [workbench.t("pdfPreviousPage"), workbench.t("pdfNextPage")],
            }))
    }
    fn canvas(&self, index: usize, scale: f32) -> Div {
        let slide = &self.slides[index];
        let elements = slide.items.iter().map(|item| {
            let rect = item.rect;
            let mut shape = ui::col()
                .absolute()
                .overflow_hidden()
                .left(px(rect.x * scale))
                .top(px(rect.y * scale))
                .w(px(rect.w * scale))
                .h(px(rect.h * scale))
                .rounded(px(item.radius * scale))
                .when_some(item.fill, |d, c| d.bg(c))
                .when_some(item.stroke, |d, c| d.border_1().border_color(c))
                .when(item.centered, |d| d.justify_center());
            if let Some(image) = &item.picture {
                shape = shape.child(
                    img(image.clone())
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill),
                );
            }
            if !item.lines.is_empty() {
                shape = shape
                    .px(px(item.inset * scale))
                    .py(px(4.8 * scale))
                    .children(item.lines.iter().map(|line| {
                        let size = (line.size * scale).max(1.);
                        div()
                            .flex_none()
                            .w_full()
                            .min_h(px(size * 1.18))
                            .text_size(px(size))
                            .line_height(px(size * 1.18))
                            .text_color(line.color)
                            .text_align(line.align)
                            .when(line.bold, |d| d.font_weight(FontWeight::BOLD))
                            .child(line.text.clone())
                    }));
            }
            shape
        });
        div()
            .relative()
            .flex_none()
            .overflow_hidden()
            .w(px(self.width * scale))
            .h(px(self.height * scale))
            .bg(slide.background)
            .children(elements)
    }
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("slide-view", cx, |_, _| State::default());
        let view = state.read(cx);
        let total = self.deck.slides.len();
        let current = view.index.min(total - 1);
        let t = self.theme;
        let rail = if self.area.w >= 560. && total > 1 {
            132.
        } else {
            0.
        };
        let mut body = div().flex().flex_1().min_h_0();
        if rail > 0. {
            let deck = self.deck.clone();
            let selection = state.clone();
            let scale = ((rail - 28.) / deck.width).min(120. / deck.height);
            let thumbnails = uniform_list("slide-thumbnails", total, move |range, _, _| {
                range
                    .map(|index| {
                        let selection = selection.clone();
                        ui::col()
                            .id(("slide", index))
                            .flex_none()
                            .w(px(rail - 1.))
                            .items_center()
                            .cursor_pointer()
                            .pt(px(10.))
                            .pb(px(4.))
                            .gap(px(4.))
                            .text_size(px(11.))
                            .text_color(if current == index { t.accent } else { t.muted })
                            .hover(move |s| s.bg(t.hover))
                            .child(
                                div()
                                    .border_2()
                                    .border_color(if current == index {
                                        t.accent
                                    } else {
                                        t.card_border
                                    })
                                    .child(deck.canvas(index, scale)),
                            )
                            .child((index + 1).to_string())
                            .on_click(move |_, _, cx| {
                                selection.update(cx, |s, cx| {
                                    s.index = index;
                                    cx.notify();
                                })
                            })
                    })
                    .collect::<Vec<_>>()
            })
            .track_scroll(&view.thumbnails)
            .size_full();
            body = body.child(
                div()
                    .flex_none()
                    .w(px(rail))
                    .bg(t.panel)
                    .border_r_1()
                    .border_color(t.card_border)
                    .child(thumbnails),
            );
        }
        let scale = ((self.area.w - rail - 34.) / self.deck.width)
            .min((self.area.h - 108.) / self.deck.height)
            .max(0.01);
        body = body.child(
            ui::col()
                .flex_1()
                .justify_center()
                .items_center()
                .overflow_hidden()
                .child(self.deck.canvas(current, scale).shadow_sm()),
        );
        let controls = crate::documents::page_controls(
            t,
            &self.hints,
            current,
            total,
            move |target, _, cx| {
                state.update(cx, |s, cx| {
                    s.index = target;
                    s.thumbnails
                        .scroll_to_item(target, gpui::ScrollStrategy::Center);
                    cx.notify();
                });
            },
        );
        ui::col()
            .size_full()
            .bg(ui::mix_color(t.app, t.muted, 0.08))
            .child(body)
            .child(
                ui::row()
                    .h(px(34.))
                    .justify_center()
                    .border_t_1()
                    .border_color(t.card_border)
                    .bg(t.panel)
                    .text_color(t.text)
                    .child(controls),
            )
    }
}
