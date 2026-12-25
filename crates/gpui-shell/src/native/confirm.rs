use crate::{
    shell::{symbol, tip},
    style::CODE,
    ui::{self, tokens, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, MouseButton, Rgba, Window};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum CopyConflictPolicy {
    #[default]
    KeepBoth,
    Overwrite,
    Skip,
}

#[derive(Clone)]
pub(crate) struct CopyConfirmItem {
    pub name: String,
    pub parent: String,
    pub size_label: String,
    pub is_dir: bool,
    pub conflict: bool,
}

pub(crate) struct CopyConfirm {
    pub title: String,
    pub subtitle: String,
    pub items: Vec<CopyConfirmItem>,
    pub total_count: usize,
    pub conflict_count: usize,
    pub total_size_label: Option<String>,
    pub dest_display: String,
    pub dest_full: String,
    pub policy: Rc<Cell<CopyConflictPolicy>>,
}

#[derive(Clone)]
pub(super) struct CopyConfirmView {
    title: String,
    subtitle: String,
    items: Vec<CopyConfirmItem>,
    total_count: usize,
    conflict_count: usize,
    total_size_label: Option<String>,
    dest_display: String,
    dest_full: String,
    policy: CopyConflictPolicy,
}

impl From<&CopyConfirm> for CopyConfirmView {
    fn from(copy: &CopyConfirm) -> Self {
        Self {
            title: copy.title.clone(),
            subtitle: copy.subtitle.clone(),
            items: copy.items.clone(),
            total_count: copy.total_count,
            conflict_count: copy.conflict_count,
            total_size_label: copy.total_size_label.clone(),
            dest_display: copy.dest_display.clone(),
            dest_full: copy.dest_full.clone(),
            policy: copy.policy.get(),
        }
    }
}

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
    pub copy: Option<CopyConfirm>,
}

// 退出动画不保留能执行操作的 FnOnce。
pub(super) struct ConfirmView {
    title: String,
    detail: Option<String>,
    cancel: String,
    actions: Vec<(String, ConfirmTone)>,
    copy: Option<CopyConfirmView>,
}

impl From<&ConfirmDialog> for ConfirmView {
    fn from(dialog: &ConfirmDialog) -> Self {
        Self {
            title: dialog.title.clone(),
            detail: dialog.detail.clone(),
            cancel: dialog.cancel.clone(),
            actions: dialog
                .actions
                .iter()
                .map(|a| (a.label.clone(), a.tone))
                .collect(),
            copy: dialog.copy.as_ref().map(Into::into),
        }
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
                copy: None,
            },
            cx,
        );
    }

    pub(crate) fn show_copy_confirm(
        &mut self,
        copy: CopyConfirm,
        cancel: String,
        confirm_label: String,
        on_confirm: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let title = copy.title.clone();
        self.show_confirm_choices(
            ConfirmDialog {
                title,
                detail: None,
                cancel,
                actions: vec![ConfirmAction {
                    label: confirm_label,
                    tone: ConfirmTone::Primary,
                    run: Box::new(on_confirm),
                }],
                default_action: 0,
                copy: Some(copy),
            },
            cx,
        );
    }

    fn set_copy_policy(&mut self, policy: CopyConflictPolicy, cx: &mut Context<Self>) {
        if let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|dialog| dialog.copy.as_ref())
        {
            copy.policy.set(policy);
            cx.notify();
        }
    }

    pub(crate) fn show_confirm_choices(&mut self, dialog: ConfirmDialog, cx: &mut Context<Self>) {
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
        let mut footer = ui::modal_footer(t).justify_end().child(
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
            let variant = match tone {
                ConfirmTone::Primary => ButtonVariant::Primary,
                ConfirmTone::Danger => ButtonVariant::DangerSolid,
            };
            let btn = ui::button(
                t,
                ("confirm-action", i),
                variant,
                ControlSize::Regular,
                label.clone(),
            );
            footer =
                footer.child(btn.on_click(
                    cx.listener(move |this, _, w, cx| this.resolve_confirm(Some(i), w, cx)),
                ));
        }

        let modal = if let Some(copy) = &dialog.copy {
            self.copy_confirm_modal(copy, width, h, footer, cx)
        } else {
            let close = ui::icon_button(
                t,
                "confirm-close",
                ControlSize::IconSm,
                div().text_color(t.muted).child(symbol("close", 14.)),
            )
            .on_click(cx.listener(|this, _, w, cx| this.resolve_confirm(None, w, cx)));
            ui::confirm_content(
                t,
                width,
                h,
                dialog.title.clone(),
                dialog.detail.clone(),
                None,
                close,
                footer,
            )
        }
        .id("app-confirm-modal")
        .relative();

        root.child(
            ui::modal_backdrop()
                .id("confirm-backdrop")
                .flex()
                .items_center()
                .justify_center()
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

    fn copy_confirm_modal(
        &self,
        copy: &CopyConfirmView,
        width: f32,
        height: f32,
        footer: Div,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let label = |key: &str| {
            self.labels["fileCopyConfirm"][key]
                .as_str()
                .unwrap_or(key)
                .to_owned()
        };
        let accent_soft = Rgba {
            a: 0.14,
            ..t.accent
        };
        let subtle_bg = Rgba {
            a: if t.is_light() { 0.55 } else { 0.45 },
            ..t.app
        };
        let warn_bg = Rgba {
            a: if t.is_light() { 0.12 } else { 0.14 },
            ..t.yellow
        };
        let warn_border = Rgba {
            a: if t.is_light() { 0.45 } else { 0.40 },
            ..t.yellow
        };

        let mut list = ui::col()
            .w_full()
            .rounded(px(tokens::RADIUS_PANEL))
            .border_1()
            .border_color(t.card_border)
            .bg(subtle_bg)
            .overflow_hidden();

        for (i, item) in copy.items.iter().enumerate() {
            let icon_bg = if item.conflict { warn_bg } else { t.panel };
            let icon_border = if item.conflict {
                warn_border
            } else {
                t.card_border
            };
            let icon_color = if item.conflict { t.yellow } else { t.muted };
            let icon_name = if item.is_dir { "folder" } else { "file" };
            list = list.child(
                ui::row()
                    .w_full()
                    .gap(px(10.))
                    .px_3()
                    .py(px(10.))
                    .when(i > 0, |d| d.border_t_1().border_color(t.card_border))
                    .child(
                        div()
                            .size(px(30.))
                            .flex_shrink_0()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(icon_border)
                            .bg(icon_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(icon_color)
                            .child(symbol(icon_name, 14.)),
                    )
                    .child(
                        ui::col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(tokens::TEXT_BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(item.name.clone()),
                            )
                            .when(!item.parent.is_empty(), |d| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(CODE)
                                        .text_size(px(tokens::TEXT_MICRO))
                                        .text_color(t.tertiary)
                                        .child(item.parent.clone()),
                                )
                            }),
                    )
                    .child(
                        ui::mono(t, item.size_label.clone())
                            .flex_shrink_0()
                            .text_size(px(tokens::TEXT_MICRO))
                            .text_color(t.tertiary),
                    ),
            );
        }

        let remaining = copy.total_count.saturating_sub(copy.items.len());
        if remaining > 0 {
            list = list.child(
                ui::row()
                    .w_full()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py(px(7.))
                    .border_t_1()
                    .border_color(t.card_border)
                    .text_size(px(tokens::TEXT_MICRO))
                    .text_color(t.tertiary)
                    .child(label("moreItems").replace("{{count}}", &remaining.to_string()))
                    .when_some(copy.total_size_label.clone(), |d, total| {
                        d.child(
                            ui::mono(t, label("totalSize").replace("{{size}}", &total))
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                        )
                    }),
            );
        }

        let mut body = ui::col()
            .id("copy-confirm-body")
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pt(px(18.))
            .pb_4()
            .gap(px(12.))
            .child(
                ui::row()
                    .w_full()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(30.))
                            .flex_shrink_0()
                            .rounded(px(tokens::RADIUS_OVERLAY))
                            .bg(accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.accent)
                            .child(symbol("copy", 15.)),
                    )
                    .child(
                        ui::col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(tokens::TEXT_TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(px(20.))
                                    .text_color(t.text)
                                    .child(copy.title.clone()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(tokens::TEXT_LABEL))
                                    .line_height(px(17.))
                                    .text_color(t.tertiary)
                                    .child(copy.subtitle.clone()),
                            ),
                    ),
            )
            .child(list);

        if copy.conflict_count > 0 {
            let conflict_title = if copy.conflict_count == 1 {
                label("conflictTitleSingle")
            } else {
                label("conflictTitleMultiple")
                    .replace("{{count}}", &copy.conflict_count.to_string())
            };
            let mut pills = ui::row().w_full().gap(px(6.));
            for (policy, key) in [
                (CopyConflictPolicy::KeepBoth, "policyKeepBoth"),
                (CopyConflictPolicy::Overwrite, "policyOverwrite"),
                (CopyConflictPolicy::Skip, "policySkip"),
            ] {
                let active = copy.policy == policy;
                pills = pills.child(
                    div()
                        .id(("copy-conflict-policy", policy as usize))
                        .flex_1()
                        .min_w_0()
                        .h(px(28.))
                        .px_2()
                        .rounded(px(tokens::RADIUS_CONTROL))
                        .border_1()
                        .border_color(if active { t.yellow } else { warn_border })
                        .bg(if active { warn_bg } else { t.panel })
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(tokens::TEXT_LABEL))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(t.text)
                        .child(label(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_copy_policy(policy, cx);
                        })),
                );
            }
            body = body.child(
                ui::col()
                    .w_full()
                    .gap(px(8.))
                    .px_3()
                    .py(px(10.))
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .border_1()
                    .border_color(warn_border)
                    .bg(warn_bg)
                    .child(
                        ui::row()
                            .gap(px(6.))
                            .items_center()
                            .text_color(t.yellow)
                            .child(symbol("warning", 14.))
                            .child(
                                div()
                                    .text_size(px(tokens::TEXT_LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(conflict_title),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .line_height(px(17.))
                            .text_color(t.muted)
                            .child(label("conflictDescription")),
                    )
                    .child(pills),
            );
        }

        body = body.child(
            ui::row()
                .id("copy-confirm-dest")
                .w_full()
                .justify_between()
                .gap(px(10.))
                .px_3()
                .py(px(8.))
                .rounded(px(tokens::RADIUS_OVERLAY))
                .border_1()
                .border_color(t.border)
                .tooltip(tip(copy.dest_full.clone(), t))
                .child(
                    ui::row()
                        .flex_shrink_0()
                        .gap(px(6.))
                        .text_size(px(tokens::TEXT_LABEL))
                        .text_color(t.tertiary)
                        .child(symbol("right", 12.))
                        .child(label("destination")),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(CODE)
                        .text_size(px(tokens::TEXT_LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(copy.dest_display.clone()),
                ),
        );

        ui::modal_shell(t, width)
            .flex()
            .flex_col()
            .max_h(px((height - 32.).max(160.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(body)
            .child(footer.flex_shrink_0())
    }
}
