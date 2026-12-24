use crate::{
    shell::symbol,
    ui::{self, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, Context, Div, MouseButton, Window};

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
            actions: dialog
                .actions
                .iter()
                .map(|a| (a.label.clone(), a.tone))
                .collect(),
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
            },
            cx,
        );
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

        let close = ui::icon_button(
            t,
            "confirm-close",
            ControlSize::IconSm,
            div().text_color(t.muted).child(symbol("close", 14.)),
        )
        .on_click(cx.listener(|this, _, w, cx| this.resolve_confirm(None, w, cx)));
        let modal = ui::confirm_content(
            t,
            width,
            h,
            dialog.title.clone(),
            dialog.detail.clone(),
            None,
            close,
            footer,
        )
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
}
