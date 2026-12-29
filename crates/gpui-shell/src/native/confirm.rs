use crate::{
    input::Input,
    path_utils::normalize_input_path,
    shell::symbol,
    ui::{self, mix_color, tokens, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{
    div, prelude::*, px, Context, Div, Entity, FontWeight, MouseButton, PathPromptOptions, Window,
};
use std::path::{Path, PathBuf};

pub(crate) fn base_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyKind {
    File,
    Folder,
    Multiple,
}

impl CopyKind {
    pub(crate) fn detect(paths: &[PathBuf]) -> std::io::Result<Self> {
        match paths {
            [path] => {
                let metadata = std::fs::symlink_metadata(path)?;
                if metadata.is_dir() {
                    return Ok(Self::Folder);
                }
                if metadata.is_file() {
                    return Ok(Self::File);
                }
                Err(std::io::ErrorKind::Unsupported.into())
            }
            _ => Ok(Self::Multiple),
        }
    }

    pub(crate) fn selection_end(self, name: &str) -> usize {
        match self {
            Self::File => Path::new(name).file_stem().map_or(name.len(), |s| s.len()),
            Self::Folder => name.len(),
            Self::Multiple => 0,
        }
    }
}

pub(crate) fn is_invalid_entry_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.is_empty()
        || matches!(trimmed, "." | "..")
        || trimmed
            .chars()
            .any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

pub(crate) fn is_explicit_rename(source_paths: &[PathBuf], new_name: &str) -> bool {
    source_paths.len() == 1 && new_name.trim() != base_name(&source_paths[0])
}

pub(crate) fn is_path_inside_root(root: &Path, dest: &str) -> bool {
    let trimmed = dest.trim();
    if trimmed.is_empty() {
        return false;
    }
    let root_norm = normalize_input_path(&root.to_string_lossy());
    let dest_norm = normalize_input_path(trimmed);
    dest_norm.starts_with(&root_norm)
}

pub(crate) fn external_copy_conflict_names(
    source_paths: &[PathBuf],
    new_name: &str,
    dest_dir: &str,
) -> Vec<String> {
    let trimmed_dest = dest_dir.trim();
    let trimmed_name = new_name.trim();
    if trimmed_dest.is_empty()
        || !is_explicit_rename(source_paths, trimmed_name)
        || is_invalid_entry_name(trimmed_name)
    {
        return Vec::new();
    }
    let target = Path::new(trimmed_dest).join(trimmed_name);
    if std::fs::symlink_metadata(target).is_ok() {
        vec![trimmed_name.to_owned()]
    } else {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyValidation {
    Ready,
    BlankDest,
    BlankName,
    InvalidName,
    Conflict,
}

pub(crate) fn evaluate_copy_validation(
    is_single: bool,
    name_text: &str,
    dest_text: &str,
    conflict_names: &[String],
) -> CopyValidation {
    if dest_text.trim().is_empty() {
        return CopyValidation::BlankDest;
    }
    if is_single {
        let trimmed = name_text.trim();
        if trimmed.is_empty() {
            return CopyValidation::BlankName;
        }
        if is_invalid_entry_name(trimmed) {
            return CopyValidation::InvalidName;
        }
    }
    if !conflict_names.is_empty() {
        return CopyValidation::Conflict;
    }
    CopyValidation::Ready
}

pub(crate) struct CopyConfirm {
    pub title: String,
    pub source_paths: Vec<PathBuf>,
    pub name_input: Entity<Input>,
    pub dest_input: Entity<Input>,
    pub open_after_copy: bool,
    pub dest_inside_project: bool,
    pub kind: CopyKind,
    pub has_blank_name: bool,
    pub has_invalid_name: bool,
    pub dest_blank: bool,
    pub conflict_names: Vec<String>,
    pub submitting: bool,
    pub error: Option<String>,
}

impl CopyConfirm {
    pub(crate) fn is_composing(&self, cx: &gpui::App) -> bool {
        self.name_input.read(cx).composing() || self.dest_input.read(cx).composing()
    }
}

#[derive(Clone)]
pub(super) struct CopyConfirmView {
    title: String,
    source_paths: Vec<PathBuf>,
    name_input: Entity<Input>,
    dest_input: Entity<Input>,
    open_after_copy: bool,
    dest_inside_project: bool,
    kind: CopyKind,
    has_blank_name: bool,
    has_invalid_name: bool,
    dest_blank: bool,
    conflict_names: Vec<String>,
    submitting: bool,
    error: Option<String>,
}

impl CopyConfirmView {
    fn can_submit(&self) -> bool {
        !self.submitting
            && !self.dest_blank
            && !self.has_blank_name
            && !self.has_invalid_name
            && self.conflict_names.is_empty()
    }
}

impl From<&CopyConfirm> for CopyConfirmView {
    fn from(copy: &CopyConfirm) -> Self {
        Self {
            title: copy.title.clone(),
            source_paths: copy.source_paths.clone(),
            name_input: copy.name_input.clone(),
            dest_input: copy.dest_input.clone(),
            open_after_copy: copy.open_after_copy,
            dest_inside_project: copy.dest_inside_project,
            kind: copy.kind,
            has_blank_name: copy.has_blank_name,
            has_invalid_name: copy.has_invalid_name,
            dest_blank: copy.dest_blank,
            conflict_names: copy.conflict_names.clone(),
            submitting: copy.submitting,
            error: copy.error.clone(),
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
                    run: Box::new(|_, _, _| {}),
                }],
                default_action: 0,
                copy: Some(copy),
            },
            cx,
        );
    }

    pub(crate) fn sync_copy_confirm_validation(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|dialog| dialog.copy.as_ref())
        else {
            return;
        };
        let name_input = copy.name_input.clone();
        let dest_input = copy.dest_input.clone();
        let source_paths = copy.source_paths.clone();
        let name_text = name_input.read(cx).text();
        let dest_text = dest_input.read(cx).text();
        let is_single = source_paths.len() == 1;
        let trimmed_name = name_text.trim();
        let has_blank_name = is_single && trimmed_name.is_empty();
        let has_invalid_name = is_single && !has_blank_name && is_invalid_entry_name(trimmed_name);
        let dest_blank = dest_text.trim().is_empty();
        let dest_inside_project = is_path_inside_root(&self.project.root, &dest_text);
        let conflict_names = if has_blank_name || has_invalid_name {
            Vec::new()
        } else {
            external_copy_conflict_names(&source_paths, trimmed_name, &dest_text)
        };
        let invalid_field = has_invalid_name || !conflict_names.is_empty();
        if let Some(copy) = self
            .chrome
            .confirm
            .as_mut()
            .and_then(|dialog| dialog.copy.as_mut())
        {
            copy.has_blank_name = has_blank_name;
            copy.has_invalid_name = has_invalid_name;
            copy.dest_blank = dest_blank;
            copy.dest_inside_project = dest_inside_project;
            copy.conflict_names = conflict_names;
            copy.error = None;
        }
        if name_input.read(cx).invalid != invalid_field {
            name_input.update(cx, |input, cx| {
                input.invalid = invalid_field;
                cx.notify();
            });
        }
        cx.notify();
    }

    fn toggle_copy_open_after(&mut self, cx: &mut Context<Self>) {
        if let Some(copy) = self
            .chrome
            .confirm
            .as_mut()
            .and_then(|dialog| dialog.copy.as_mut())
        {
            if copy.submitting
                || copy.source_paths.len() != 1
                || !copy.dest_inside_project
            {
                return;
            }
            copy.open_after_copy = !copy.open_after_copy;
            cx.notify();
        }
    }

    fn browse_copy_destination(&mut self, cx: &mut Context<Self>) {
        let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|dialog| dialog.copy.as_ref())
        else {
            return;
        };
        if copy.submitting {
            return;
        }
        let dest_input = copy.dest_input.clone();
        let prompt = self.copy_confirm_label("chooseDirectory");
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = picker.await {
                if let Some(path) = paths.pop() {
                    let _ = this.update(cx, |this, cx| {
                        let same_dialog = this
                            .chrome
                            .confirm
                            .as_ref()
                            .and_then(|d| d.copy.as_ref())
                            .is_some_and(|c| c.dest_input == dest_input && !c.submitting);
                        if !same_dialog {
                            return;
                        }
                        let text = crate::path_utils::display_path(&path);
                        dest_input.update(cx, |input, cx| input.set(&text, cx));
                        this.sync_copy_confirm_validation(cx);
                    });
                }
            }
        })
        .detach();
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
        if self
            .chrome
            .confirm
            .as_ref()
            .is_some_and(|dialog| dialog.copy.is_some())
        {
            let submitting = self
                .chrome
                .confirm
                .as_ref()
                .and_then(|dialog| dialog.copy.as_ref())
                .is_some_and(|copy| copy.submitting);
            if choice.is_none() {
                if !submitting {
                    self.chrome.confirm = None;
                    cx.notify();
                }
            } else if choice == Some(0) {
                self.submit_copy_confirm(cx);
            }
            return;
        }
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
        let is_copy = dialog.copy.is_some();
        let width = if is_copy {
            (w - 32.).clamp(300., 680.)
        } else {
            (w - 32.).clamp(300., 440.)
        };
        let copy_submitting = dialog.copy.as_ref().is_some_and(|copy| copy.submitting);
        let copy_can_submit = dialog.copy.as_ref().is_none_or(CopyConfirmView::can_submit);
        let cancel_btn = ui::button_state(
            t,
            "confirm-cancel",
            ButtonVariant::Secondary,
            ControlSize::Regular,
            copy_submitting,
            dialog.cancel.clone(),
        );
        let mut footer = ui::modal_footer(t).justify_end().child(if copy_submitting {
            cancel_btn
        } else {
            cancel_btn.on_click(cx.listener(|this, _, w, cx| this.resolve_confirm(None, w, cx)))
        });
        for (i, (label, tone)) in dialog.actions.iter().enumerate() {
            let variant = match tone {
                ConfirmTone::Primary => ButtonVariant::Primary,
                ConfirmTone::Danger => ButtonVariant::DangerSolid,
            };
            let disabled = is_copy && i == 0 && !copy_can_submit;
            let btn = ui::button_state(
                t,
                ("confirm-action", i),
                variant,
                ControlSize::Regular,
                disabled,
                label.clone(),
            );
            footer = footer.child(if disabled {
                btn
            } else {
                btn.on_click(
                    cx.listener(move |this, _, w, cx| this.resolve_confirm(Some(i), w, cx)),
                )
            });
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
        let label = |key: &str| self.copy_confirm_label(key);
        let is_single = copy.source_paths.len() == 1;
        let source_summary = if is_single {
            copy.source_paths[0].display().to_string()
        } else {
            label("sourceSummary").replace("{{count}}", &copy.source_paths.len().to_string())
        };
        let disabled_field = |text: String, invalid: bool| {
            div()
                .w_full()
                .h(px(tokens::CONTROL_H))
                .px_3()
                .rounded_md()
                .border_1()
                .border_color(if invalid { t.danger } else { t.border })
                .bg(t.hover)
                .flex()
                .items_center()
                .min_w_0()
                .truncate()
                .text_size(px(tokens::TEXT_BODY))
                .text_color(t.tertiary)
                .child(text)
        };
        let name_disabled = copy.submitting;
        let name_invalid = copy.has_invalid_name || !copy.conflict_names.is_empty();
        let name_value = copy.name_input.read(cx).text();
        let dest_value = copy.dest_input.read(cx).text();

        let header = ui::modal_header(t)
            .py(px(14.))
            .justify_between()
            .items_start()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(px(tokens::TEXT_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(22.))
                    .text_color(t.text)
                    .child(copy.title.clone()),
            )
            .child(
                ui::icon_button(
                    t,
                    "confirm-close",
                    ControlSize::IconSm,
                    div()
                        .text_color(if copy.submitting {
                            t.tertiary
                        } else {
                            t.muted
                        })
                        .child(symbol("close", 14.)),
                )
                .when(copy.submitting, |d| d.cursor_default().opacity(0.5))
                .when(!copy.submitting, |d| {
                    d.on_click(cx.listener(|this, _, w, cx| this.resolve_confirm(None, w, cx)))
                }),
            );

        let checkbox_disabled = copy.submitting;
        let source_icon = match copy.kind {
            CopyKind::Multiple => symbol("files", 16.).into_any_element(),
            kind => {
                crate::file_icons::icon(&copy.source_paths[0], kind == CopyKind::Folder, false, t)
                    .into_any_element()
            }
        };
        let mut body = ui::col()
            .id("copy-confirm-body")
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pt_4()
            .pb_5()
            .gap_4()
            .child(
                ui::row()
                    .gap_2()
                    .items_center()
                    .w_full()
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .px_3()
                    .py_2()
                    .bg(mix_color(t.panel, t.hover, 0.78))
                    .text_size(px(tokens::TEXT_LABEL))
                    .line_height(px(18.))
                    .text_color(t.muted)
                    .whitespace_normal()
                    .min_w_0()
                    .child(source_icon)
                    .child(div().flex_1().min_w_0().child(source_summary)),
            )
            .when(is_single, |d| {
                d.child(
                    ui::col()
                        .w_full()
                        .gap_2()
                        .child(
                            ui::row()
                                .w_full()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(88.))
                                        .flex_none()
                                        .text_size(px(tokens::TEXT_BODY))
                                        .text_color(t.muted)
                                        .child(label(if copy.kind == CopyKind::Folder {
                                            "folderName"
                                        } else {
                                            "newName"
                                        })),
                                )
                                .child(div().flex_1().min_w_0().child(if name_disabled {
                                    disabled_field(name_value, name_invalid).into_any_element()
                                } else {
                                    copy.name_input.clone().into_any_element()
                                })),
                        )
                        .when(copy.has_invalid_name, |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .pl(px(100.))
                                    .child(ui::form_error(t, label("invalidName"))),
                            )
                        })
                        .when(!copy.conflict_names.is_empty(), |d| {
                            d.child(
                                div()
                                    .w_full()
                                    .pl(px(100.))
                                    .child(ui::form_error(t, label("nameExists"))),
                            )
                        }),
                )
            })
            .child(
                ui::row()
                    .w_full()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .w(px(88.))
                            .flex_none()
                            .pt(px(7.))
                            .text_size(px(tokens::TEXT_BODY))
                            .text_color(t.muted)
                            .child(label("destinationLabel")),
                    )
                    .child(
                        ui::col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                ui::row()
                                    .w_full()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().child(if copy.submitting {
                                        disabled_field(dest_value, false).into_any_element()
                                    } else {
                                        copy.dest_input.clone().into_any_element()
                                    }))
                                    .child(
                                        ui::button_state(
                                            t,
                                            "copy-browse-dest",
                                            ButtonVariant::Secondary,
                                            ControlSize::Regular,
                                            copy.submitting,
                                            symbol("files", 15.),
                                        )
                                        .when(
                                            !copy.submitting,
                                            |d| {
                                                d.on_click(cx.listener(|this, _, _, cx| {
                                                    this.browse_copy_destination(cx);
                                                }))
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(t.tertiary)
                                    .child(label("pathHint")),
                            ),
                    ),
            )
            .when(is_single && copy.dest_inside_project, |d| {
                d.child(
                    ui::row()
                        .id("copy-open-after")
                        .self_start()
                        .gap_2()
                        .items_center()
                        .when(checkbox_disabled, |d| d.cursor_default().opacity(0.55))
                        .when(!checkbox_disabled, |d| {
                            d.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_copy_open_after(cx);
                            }))
                        })
                        .child(ui::checkbox(t, copy.open_after_copy))
                        .child(
                            div()
                                .text_size(px(tokens::TEXT_BODY))
                                .text_color(if checkbox_disabled {
                                    t.tertiary
                                } else {
                                    t.text
                                })
                                .child(label(if copy.kind == CopyKind::Folder {
                                    "expandAfterCopy"
                                } else {
                                    "openAfterCopy"
                                })),
                        ),
                )
            });

        if let Some(error) = &copy.error {
            body = body.child(ui::form_error(t, error.clone()));
        }

        ui::modal_shell(t, width)
            .flex()
            .flex_col()
            .max_h(px((height - 32.).max(160.)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
            .child(footer.flex_shrink_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_kind_uses_source_metadata_and_selects_only_file_stems() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let folder = tmp.path().join("3.图片");
        let file = tmp.path().join("README");
        std::fs::create_dir(&folder)?;
        std::fs::write(&file, b"test")?;
        let dir_kind = CopyKind::detect(std::slice::from_ref(&folder))?;
        let file_kind = CopyKind::detect(std::slice::from_ref(&file))?;
        assert_eq!(dir_kind, CopyKind::Folder);
        assert_eq!(file_kind, CopyKind::File);
        assert_eq!(dir_kind.selection_end("3.图片"), "3.图片".len());
        assert_eq!(file_kind.selection_end("README"), 6);
        assert_eq!(file_kind.selection_end("说明.tar.gz"), "说明.tar".len());
        assert_eq!(file_kind.selection_end(".env"), 4);
        assert_eq!(CopyKind::detect(&[folder, file])?, CopyKind::Multiple);
        assert!(CopyKind::detect(&[tmp.path().join("missing")]).is_err());
        Ok(())
    }

    #[test]
    fn copy_form_validation_helpers_match_old_rules() {
        assert!(is_invalid_entry_name(""));
        assert!(is_invalid_entry_name("   "));
        assert!(is_invalid_entry_name("."));
        assert!(is_invalid_entry_name(".."));
        assert!(is_invalid_entry_name("a/b.txt"));
        assert!(is_invalid_entry_name(r"a\b.txt"));
        assert!(is_invalid_entry_name("bad:name.txt"));
        assert!(is_invalid_entry_name("bad?.txt"));
        assert!(!is_invalid_entry_name("宣传PPT(1).pptx"));

        let single = vec![PathBuf::from(r"C:\src\demo.txt")];
        assert!(!is_explicit_rename(&single, "demo.txt"));
        assert!(!is_explicit_rename(&single, "  demo.txt  "));
        assert!(is_explicit_rename(&single, "renamed.txt"));
        assert!(!is_explicit_rename(
            &[PathBuf::from(r"C:\src\a.txt"), PathBuf::from(r"C:\src\b.txt")],
            "renamed.txt"
        ));

        assert_eq!(
            evaluate_copy_validation(true, "demo.txt", "", &[]),
            CopyValidation::BlankDest
        );
        assert_eq!(
            evaluate_copy_validation(true, "   ", r"C:\dest", &[]),
            CopyValidation::BlankName
        );
        assert_eq!(
            evaluate_copy_validation(true, "bad/name", r"C:\dest", &[]),
            CopyValidation::InvalidName
        );
        assert_eq!(
            evaluate_copy_validation(true, "renamed.txt", r"C:\dest", &["renamed.txt".into()]),
            CopyValidation::Conflict
        );
        assert_eq!(
            evaluate_copy_validation(true, "demo.txt", r"C:\dest", &[]),
            CopyValidation::Ready
        );
        assert_eq!(
            evaluate_copy_validation(false, "", r"C:\dest", &[]),
            CopyValidation::Ready
        );

        let base = std::env::temp_dir().join(format!("krosna-copy-form-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("taken.txt"), "old").unwrap();
        assert!(external_copy_conflict_names(&single, "demo.txt", &base.display().to_string()).is_empty());
        assert!(external_copy_conflict_names(&single, "free.txt", &base.display().to_string()).is_empty());
        assert_eq!(
            external_copy_conflict_names(&single, "taken.txt", &base.display().to_string()),
            vec!["taken.txt".to_string()]
        );
        assert!(is_path_inside_root(&base, &base.display().to_string()));
        let child = base.join("sub");
        std::fs::create_dir_all(&child).unwrap();
        assert!(is_path_inside_root(&base, &child.display().to_string()));
        assert!(!is_path_inside_root(&child, &base.display().to_string()));
        let _ = std::fs::remove_dir_all(&base);
    }
}
