use crate::{
    shell::symbol,
    ui::{self, mix_color, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, MouseButton, Rgba, Window};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmTone {
    Primary,
    Danger,
}

pub(crate) struct ConfirmAction {
    pub label: String,
    pub tone: ConfirmTone,
    pub run: Box<dyn FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>)>,
}

pub(crate) struct ConfirmDialog {
    pub title: String,
    pub detail: Option<String>,
    pub cancel: String,
    pub actions: Vec<ConfirmAction>,
    pub default_action: usize,
}

// 退出动画不保留能执行操作的 FnOnce。
pub(super) struct ConfirmView {
    title: String,
    detail: Option<String>,
    cancel: String,
    actions: Vec<(String, ConfirmTone)>,
}

impl From<&ConfirmDialog> for ConfirmView {
    fn from(dialog: &ConfirmDialog) -> Self {
        Self {
            title: dialog.title.clone(),
            detail: dialog.detail.clone(),
            cancel: dialog.cancel.clone(),
            actions: dialog.actions.iter().map(|a| (a.label.clone(), a.tone)).collect(),
        }
    }
}

fn luminance(c: Rgba) -> f32 {
    let ch = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// 实心危险确认按钮：浅色主题下为红底白字，暗色主题下自动切换深色文字以保证对比度达标。
pub(crate) fn danger_ink(danger: Rgba, panel: Rgba) -> Rgba {
    let white = gpui::white().to_rgb();
    if contrast(white, danger) >= contrast(panel, danger) {
        white
    } else {
        panel
    }
}

impl Workbench {
    pub(crate) fn show_confirm(
        &mut self,
        title: String,
        detail: Option<String>,
        cancel: String,
        confirm_label: String,
        tone: ConfirmTone,
        on_confirm: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.show_confirm_choices(
            ConfirmDialog {
                title,
                detail,
                cancel,
                actions: vec![ConfirmAction {
                    label: confirm_label,
                    tone,
                    run: Box::new(on_confirm),
                }],
                default_action: 0,
            },
            cx,
        );
    }

    pub(crate) fn show_confirm_choices(
        &mut self,
        dialog: ConfirmDialog,
        cx: &mut Context<Self>,
    ) {
        self.chrome.menu = None;
        self.chrome.confirm = Some(dialog);
        cx.notify();
    }

    pub(crate) fn resolve_confirm(
        &mut self,
        choice: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut dialog) = self.chrome.confirm.take() else {
            return;
        };
        if let Some(index) = choice {
            if index < dialog.actions.len() {
                let action = dialog.actions.remove(index);
                (action.run)(self, w, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn confirm_modal(
        &self,
        dialog: &ConfirmView,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let width = (w - 32.).clamp(300., 440.);
        let mut footer = ui::modal_footer(t)
            .justify_end()
            .child(
                ui::button(
                    t,
                    "confirm-cancel",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    dialog.cancel.clone(),
                )
                .on_click(cx.listener(|this, _, w, cx| this.resolve_confirm(None, w, cx))),
            );
        for (i, (label, tone)) in dialog.actions.iter().enumerate() {
            let btn = match tone {
                ConfirmTone::Primary => ui::button(
                    t,
                    ("confirm-action", i),
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    label.clone(),
                ),
                ConfirmTone::Danger => {
                    let fg = danger_ink(t.danger, t.panel);
                    let hover_bg = mix_color(t.danger, t.text, 0.12);
                    ui::row_gap()
                        .id(("confirm-action", i))
                        .justify_center()
                        .h(px(ui::tokens::CONTROL_H))
                        .px_4()
                        .rounded(px(ui::tokens::RADIUS_CONTROL))
                        .cursor_pointer()
                        .bg(t.danger)
                        .text_color(fg)
                        .border_1()
                        .border_color(t.danger)
                        .hover(move |s| s.bg(hover_bg).border_color(hover_bg))
                        .child(label.clone())
                }
            };
            footer = footer.child(
                btn.on_click(cx.listener(move |this, _, w, cx| {
                    this.resolve_confirm(Some(i), w, cx)
                })),
            );
        }

        let has_detail = dialog.detail.as_deref().is_some_and(|s| !s.is_empty());
        let modal = ui::modal_shell(t, width)
            .id("app-confirm-modal")
            .left(px((w - width) / 2.))
            .top(px(((h - if has_detail { 196. } else { 150. }) / 2.).max(16.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                ui::col()
                    .px_5()
                    .pt_4()
                    .pb_5()
                    .gap_2()
                    .child(
                        ui::row()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(ui::tokens::TEXT_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(dialog.title.clone()),
                            )
                            .child(
                                ui::icon_button(
                                    t,
                                    "confirm-close",
                                    ControlSize::IconSm,
                                    div().text_color(t.muted).child(symbol("close", 14.)),
                                )
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.resolve_confirm(None, w, cx)
                                })),
                            ),
                    )
                    .when_some(
                        dialog.detail.clone().filter(|s| !s.is_empty()),
                        |d, detail| {
                            d.child(
                                div()
                                    .id("confirm-detail")
                                    .max_h(px((h * 0.45).max(80.)))
                                    .overflow_y_scroll()
                                    .text_size(px(ui::tokens::TEXT_BODY))
                                    .line_height(px(20.))
                                    .text_color(t.muted)
                                    .child(detail),
                            )
                        },
                    ),
            )
            .child(footer);

        root.child(
            ui::modal_backdrop()
                .id("confirm-backdrop")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.resolve_confirm(None, w, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(modal),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::Theme;

    #[test]
    fn solid_danger_button_meets_contrast_in_all_themes() {
        for idx in 0..4 {
            let t = Theme::load(idx);
            let fg = danger_ink(t.danger, t.panel);
            assert!(
                contrast(fg, t.danger) >= 3.5,
                "theme {idx} solid danger button contrast below 3.5"
            );
        }
    }
}
