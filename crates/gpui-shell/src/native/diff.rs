use super::{
    editor, file_icons, git,
    layout::Rect,
    shell::{symbol, MenuTrigger, Popup},
    style::CODE,
    ui::{self, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, FontWeight, MouseButton, Window};
use krosna_native_editor::native::{
    control, run_diff, DiffPlan, EmbeddedAction as Action, EmbeddedEvent as Event,
};
use parking_lot::Mutex;
use std::{path::{Path, PathBuf}, sync::Arc};

const TOOLBAR_H: f32 = 38.;
const TAB_BAR_OFFSET: f32 = 38.;

type Snapshot = Arc<git::content::GitDiffContentResult>;
type Undo = (Snapshot, [usize; 4]);
#[derive(Default)]
struct Children([Option<isize>; 2]);
impl Drop for Children {
    fn drop(&mut self) {
        for h in self.0.iter().flatten() {
            let _ = control(*h, Action::Discard);
        }
    }
}
pub(super) struct Position {
    index: usize,
    split: bool,
    collapse: bool,
    undo: Option<Undo>,
}
#[derive(PartialEq)]
struct DiffBounds {
    width: i32,
    height: i32,
    y: i32,
    left: i32,
    visible: bool,
    regions: editor::overlays::Regions,
}

pub(super) struct Diff {
    tab: usize,
    pub(super) root: PathBuf,
    pub(super) change: git::Change,
    split: bool,
    collapse: bool,
    images: Option<[Option<Arc<gpui::Image>>; 2]>,
    source: Option<Snapshot>,
    plan: Option<DiffPlan>,
    children: Arc<Mutex<Children>>,
    bounds: Option<DiffBounds>,
    index: usize,
    error: Option<String>,
    undo: Option<Undo>,
}
impl Diff {
    fn jump(&mut self, forward: bool) {
        let Some(p) = &self.plan else { return };
        if p.count == 0 {
            return;
        }
        self.index = (self.index + if forward { 1 } else { p.count - 1 }) % p.count;
        for h in self.children.lock().0.iter().flatten() {
            let _ = control(*h, Action::DiffJump(self.index));
        }
    }
}
impl Workbench {
    pub(super) fn close_diff(&mut self, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let m = &mut self.project.model;
        let p = m.pane(m.active);
        if p.tab().diff.is_some() {
            m.close(m.active, p.selected);
            self.changed(cx);
        }
        self.diff = None;
        self.tools.inline_diff = false;
        self.git_run(git::Action::Refresh, cx);
        cx.notify()
    }
    pub(crate) fn open_diff(&mut self, change: git::Change, cx: &mut Context<Self>) {
        self.tools.inline_diff = false;
        self.tools.page = None;
        self.project.model.open_diff(change.clone());
        self.changed(cx);
        self.sync_diff(cx);
    }
    pub(super) fn sync_diff(&mut self, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let active = m.pane(m.active).tab();
        let wanted = active.diff.clone();
        let id = active.id;
        self.chrome.diff_state.retain(|id, _| {
            m.panes
                .iter()
                .any(|p| p.tabs.iter().any(|t| t.id == *id && t.diff.is_some()))
        });
        if self
            .diff
            .as_ref()
            .is_some_and(|d| d.tab != id || Some(&d.change) != wanted.as_ref())
        {
            if let Some(d) = self.diff.take() {
                self.chrome.diff_state.insert(
                    d.tab,
                    Position {
                        index: d.index,
                        split: d.split,
                        collapse: d.collapse,
                        undo: d.undo,
                    },
                );
            }
        }
        if self.diff.is_none() {
            if let Some(c) = wanted {
                self.start_diff(c, cx)
            }
        }
    }
    fn start_diff(&mut self, change: git::Change, cx: &mut Context<Self>) {
        let Some(repo) = self.tools.git.as_ref() else {
            return;
        };
        let m = &self.project.model;
        let tab = m.pane(m.active).tab().id;
        let state = self.chrome.diff_state.remove(&tab).unwrap_or(Position {
            index: 0,
            split: !self.project.preferences.unified_diff,
            collapse: true,
            undo: None,
        });
        self.diff = Some(Diff {
            tab,
            root: repo.root.clone(),
            change,
            split: state.split,
            collapse: state.collapse,
            images: None,
            source: None,
            plan: None,
            children: Default::default(),
            bounds: None,
            index: state.index,
            error: None,
            undo: state.undo,
        });
        self.watch_files(cx);
        self.reload_diff(cx);
    }
    pub(super) fn reload_diff(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.diff.as_mut() else { return };
        d.children = Default::default();
        d.bounds = None;
        d.error = None;
        d.images = None;
        d.source = None;
        d.plan = None;
        let guard = Arc::downgrade(&d.children);
        let (root, change, split) = (d.root.clone(), d.change.clone(), d.split);
        let task = cx.background_spawn(async move {
            let s = git::snapshot(&root, &change)?;
            if s.content_kind.as_deref() == Some("image") {
                let pictures = [
                    picture(s.original_image.as_deref())?,
                    picture(s.modified_image.as_deref())?,
                ];
                return Ok((Arc::new(s), None, Some(pictures)));
            }
            if s.is_binary || s.content_kind.as_deref() != Some("text") {
                return Err("unsupported".to_owned());
            }
            let plan = DiffPlan::compare(
                s.original_content.clone(),
                s.modified_content.clone(),
                split,
                false,
            )?;
            Ok((Arc::new(s), Some(plan), None))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let unsupported = this.t("unsupported");
                let Some(d) = &mut this.diff else { return };
                if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                    return;
                }
                match result {
                    Ok((source, plan, images)) => {
                        d.images = images;
                        if let Some(plan) = &plan {
                            d.index = d.index.min(plan.count.saturating_sub(1));
                        }
                        d.source = Some(source);
                        d.plan = plan;
                    }
                    Err(e) => d.error = Some(if e == "unsupported" { unsupported } else { e }),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn apply_diff(&mut self, op: &'static str, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let Some(d) = &self.diff else { return };
        let (s, range) = if op == "undo" {
            let Some(last) = d.undo.clone() else { return };
            last
        } else {
            let Some(range) = d.plan.as_ref().and_then(|p| p.ranges.get(d.index)) else {
                return;
            };
            let Some(s) = d.source.clone() else { return };
            (s, *range)
        };
        let undo = (op == "revert").then(|| (s.clone(), range));
        let root = d.root.clone();
        let guard = Arc::downgrade(&d.children);
        let epoch = self.epoch;
        self.tools.git_busy = true;
        self.tools.git_active = None;
        let task = cx.background_spawn(async move {
            let repo = git2::Repository::open(root).map_err(|e| e.to_string())?;
            git::ranges::apply(
                &repo,
                &s.file_path,
                op,
                &s.original_content,
                &s.modified_content,
                range,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.git_busy = false;
                this.tools.git_active = None;
                if result.is_ok() {
                    this.refresh_chrome(cx);
                }
                let Some(d) = &mut this.diff else { return };
                if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                    return;
                }
                match result {
                    Ok(_) => {
                        d.undo = undo;
                        this.refresh_project_files(cx);
                        this.reload_diff(cx)
                    }
                    Err(e) => d.error = Some(e),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn mount_diff(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .diff
            .as_ref()
            .and_then(|d| d.plan.as_ref())
            .is_some_and(|p| !p.sides.is_empty())
        {
            return;
        }
        let Some((parent, config)) = self.child_config(w, 1) else {
            return;
        };
        let Some(d) = &mut self.diff else { return };
        let Some(plan) = &mut d.plan else { return };
        for (i, mut side) in plan.sides.drain(..).enumerate() {
            side.actions = (d.change.code == 'M').then_some(d.change.staged);
            side.fold_unchanged = d.collapse;
            let config = config.clone();
            let path = d.root.join(&d.change.path);
            let weak = Arc::downgrade(&d.children);
            let guard = weak.clone();
            let (tx, rx) = async_channel::unbounded();
            let worker = std::thread::Builder::new()
                .name(format!("gpui-diff-{i}"))
                .spawn(move || {
                    let send = tx.clone();
                    let result = run_diff(
                        path,
                        config,
                        parent,
                        move |event| {
                            let Some(children) = weak.upgrade() else {
                                if let Event::Ready { hwnd } = event {
                                    let _ = control(hwnd, Action::Discard);
                                }
                                return;
                            };
                            match event {
                                Event::Ready { hwnd } => {
                                    if let Err(e) = editor::prepare_child(hwnd) {
                                        let _ = control(hwnd, Action::Discard);
                                        let _ = send.try_send(Event::Error(e.to_string()));
                                        return;
                                    }
                                    children.lock().0[i] = Some(hwnd);
                                }
                                Event::DiffScroll(v) => {
                                    if let Some(h) = children.lock().0[1 - i] {
                                        let _ = control(h, Action::DiffScroll(v));
                                    }
                                    return;
                                }
                                Event::DiffUnfoldGap(gap) => {
                                    if let Some(h) = children.lock().0[1 - i] {
                                        let _ = control(h, Action::DiffUnfoldGap(gap));
                                    }
                                    return;
                                }
                                Event::Closed => children.lock().0[i] = None,
                                _ => {}
                            }
                            let _ = send.try_send(event);
                        },
                        side,
                    );
                    if let Err(e) = result {
                        let _ = tx.try_send(Event::Error(e));
                    }
                });
            if let Err(e) = worker {
                d.error = Some(e.to_string());
                continue;
            }
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(event) = rx.recv().await {
                    if this
                        .update_in(cx, |this, w, cx| {
                            let Some(d) = &mut this.diff else { return };
                            if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                                return;
                            }
                            match event {
                                Event::PointerDown => this.dismiss_editor_menus(cx),
                                Event::DiffFailed(e) | Event::Error(e) => d.error = Some(e),
                                Event::Closed => this.close_diff(cx),
                                Event::DiffStep(forward) => d.jump(forward),
                                Event::DiffAction { index, action, .. } => {
                                    d.index = index;
                                    this.diff_prompt(&action, w, cx);
                                }
                                _ => {}
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach()
        }
    }
    fn diff_prompt(&mut self, action: &str, _w: &mut Window, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let Some(d) = &self.diff else { return };
        let op = if d.change.staged { "unstage" } else { "stage" };
        if action == op {
            return self.apply_diff(op, cx);
        }
        if !matches!(action, "menu" | "revert") {
            return;
        }
        let mut choices = vec!["cancel"];
        if action == "menu" {
            choices.push(op)
        }
        if !d.change.staged {
            choices.push("revert")
        }
        let labels: Vec<_> = choices
            .iter()
            .map(|k| {
                if *k == "cancel" {
                    self.labels["cancel"].as_str().unwrap_or_default()
                } else {
                    self.labels["diffTools"][k].as_str().unwrap_or_default()
                }
            })
            .collect();
        let detail = format!("{}  #{}", d.change.path, d.index + 1);
        let cancel = self.labels["cancel"].as_str().unwrap_or_default().to_owned();
        let guard = Arc::downgrade(&d.children);
        let index = d.index;
        let actions: Vec<_> = choices
            .iter()
            .skip(1)
            .zip(labels.iter().skip(1))
            .map(|(&op_key, label_text)| {
                let guard = guard.clone();
                let tone = if op_key == "revert" {
                    crate::confirm::ConfirmTone::Danger
                } else {
                    crate::confirm::ConfirmTone::Primary
                };
                crate::confirm::ConfirmAction {
                    label: (*label_text).to_owned(),
                    tone,
                    run: Box::new(move |this, _, cx| {
                        if this.diff.as_ref().is_some_and(|d| {
                            d.index == index && guard.ptr_eq(&Arc::downgrade(&d.children))
                        }) {
                            this.apply_diff(op_key, cx)
                        }
                    }),
                }
            })
            .collect();
        let default_action = actions.len().saturating_sub(1);
        self.show_confirm_choices(
            crate::confirm::ConfirmDialog {
                title: detail,
                detail: None,
                cancel,
                actions,
                default_action,
                copy: None,
            },
            cx,
        );
    }

    fn diff_label(&self, key: &str) -> String {
        self.labels["diffTools"][key]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| self.labels[key].as_str().unwrap_or(key).to_owned())
    }

    pub(super) fn diff_menu_groups(&self) -> Vec<Vec<(&'static str, &'static str)>> {
        let Some(d) = self.diff.as_ref() else {
            return Vec::new();
        };
        let mut groups = Vec::new();
        let has_hunks = d.plan.as_ref().is_some_and(|p| p.count > 0);
        let mut primary = Vec::new();
        if has_hunks && d.change.code == 'M' {
            if d.change.staged {
                primary.push(("unstage", "min"));
            } else {
                primary.push(("stage", "plus"));
                primary.push(("revert", "trash"));
            }
        }
        if d.undo.is_some() {
            primary.push(("undo", "undo"));
        }
        if !primary.is_empty() {
            groups.push(primary);
        }
        let mut utils = Vec::new();
        if has_hunks && d.source.is_some() {
            utils.push(("copyHunk", "copy"));
        }
        utils.push(("copy", "file"));
        if !(!d.change.staged && d.change.code == 'D') {
            utils.push(("openFile", "external"));
        }
        groups.push(utils);
        groups
    }

    pub(super) fn diff_more_menu(&self, mut menu: gpui::Stateful<Div>, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let busy = self.tools.git_busy;
        let hunk_num = self.diff.as_ref().map_or(1, |d| d.index + 1);
        let multi = self
            .diff
            .as_ref()
            .and_then(|d| d.plan.as_ref())
            .is_some_and(|p| p.count > 1);
        for (gi, group) in self.diff_menu_groups().into_iter().enumerate() {
            if gi > 0 {
                menu = menu.child(div().h(px(1.)).mx(px(8.)).my(px(4.)).bg(t.card_border));
            }
            for (key, icon) in group {
                let danger = key == "revert";
                let disabled = busy && matches!(key, "stage" | "unstage" | "revert" | "undo");
                let mut label = self.diff_label(key);
                if multi && matches!(key, "stage" | "unstage" | "revert" | "copyHunk") {
                    label = format!("{label} #{hunk_num}");
                }
                let row = if danger {
                    ui::danger_menu_item(t, key)
                } else {
                    ui::menu_item(t, key)
                };
                let mut item_el = row
                    .flex_shrink_0()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .when(!disabled && self.chrome.menu_key == Some(key), |d| d.bg(t.hover))
                    .when(disabled, |d| d.text_color(t.tertiary).cursor_default())
                    .on_mouse_move(cx.listener(|this, _, _, cx| {
                        if this.chrome.menu_key.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .text_color(if disabled {
                                t.tertiary
                            } else if danger {
                                ui::button::danger_outline(t)
                            } else {
                                t.muted
                            })
                            .child(symbol(icon, 14.)),
                    )
                    .child(div().flex_1().truncate().child(label));
                if !disabled {
                    item_el = item_el.on_click(cx.listener(move |this, _, w, cx| {
                        this.diff_menu_action(key, w, cx);
                    }));
                }
                menu = menu.child(item_el);
            }
        }
        menu
    }

    pub(super) fn diff_menu_action(&mut self, key: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        if self.tools.git_busy && matches!(key, "stage" | "unstage" | "revert" | "undo") {
            return;
        }
        match key {
            "stage" | "unstage" | "undo" => self.apply_diff(key, cx),
            "revert" => self.diff_prompt(key, w, cx),
            "copy" => {
                if let Some(d) = self.diff.as_ref() {
                    self.copy_path(Path::new(&d.change.path), cx);
                }
            }
            "copyHunk" => {
                if let Some(patch) = self.diff.as_ref().and_then(format_current_hunk) {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(patch));
                    self.toast_copied(cx);
                }
            }
            "openFile" => {
                if let Some(path) = self
                    .diff
                    .as_ref()
                    .map(|d| crate::tools::git_panel::repo_entry_path(&d.root, &d.change.path))
                {
                    if path.exists() {
                        self.file(path, cx);
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn place_diff(&mut self, r: Rect, scale: f32) {
        let left = ((r.x + 1.) * scale).round() as i32;
        let y = ((r.y + TAB_BAR_OFFSET + TOOLBAR_H) * scale).round() as i32;
        let width = ((r.x + r.w - 1.) * scale).round() as i32 - left;
        let height = ((r.y + r.h - 2.) * scale).round() as i32 - y;
        let visible = self.editor_children_visible();
        let Some(d) = self.diff.as_mut() else { return };
        let bounds = DiffBounds {
            width, height, y, left, visible, regions: self.editors.regions.clone(),
        };
        let handles = d.children.lock().0;
        let count = if d.split { 2 } else { 1 };
        if handles[..count].iter().all(Option::is_some)
            && d.bounds.as_ref() != Some(&bounds)
        {
            for (i, h) in handles.into_iter().flatten().enumerate() {
                let x = width * i as i32 / count as i32;
                let end = width * (i as i32 + 1) / count as i32;
                editor::place(h, (
                    left + x, y, (end - x).max(1), height.max(1),
                    visible && height > 0 && end > x,
                ), &bounds.regions);
                if d.bounds.is_none() && d.plan.as_ref().is_some_and(|p| p.count > 0) {
                    let _ = control(h, Action::DiffJump(d.index));
                }
            }
            d.bounds = Some(bounds);
        }
    }

    pub(super) fn diff_view(&mut self, r: Rect, w: &mut Window, cx: &mut Context<Self>) -> Div {
        self.mount_diff(w, cx);
        let t = self.theme;
        let d = self.diff.as_ref().expect("diff");
        let change_path = d.change.path.clone();
        let is_modified = d.change.code == 'M';
        let is_staged = d.change.staged;
        let split = d.split;
        let collapse = d.collapse;
        let hunk_index = d.index;
        let has_undo = d.undo.is_some();
        let loading = d.plan.is_none() && d.error.is_none() && d.images.is_none();
        let error = d.error.clone();
        let plan_stats = d.plan.as_ref().map(|p| (p.added, p.removed, p.count));
        let pair_labels = d
            .source
            .as_ref()
            .filter(|s| !s.original_label.is_empty() || !s.modified_label.is_empty())
            .map(|s| (s.original_label.clone(), s.modified_label.clone()));
        let images_pair = d.images.clone().zip(d.source.clone());

        let (dir_part, file_name) = split_rel_path(&change_path);
        let dir_part = dir_part.to_owned();
        let file_name = file_name.to_owned();
        let wide_actions = r.w >= 900.;
        let show_dir = r.w >= 920.;
        let show_pair = r.w >= 680.;
        let show_seg_labels = r.w >= 760.;

        let tabular = gpui::FontFeatures(vec![("tnum".into(), 1)].into());
        let bar_bg = ui::mix_color(t.panel, t.app, 0.45);
        let mut left_info = ui::row()
            .flex_1()
            .min_w_0()
            .gap(px(7.))
            .overflow_hidden()
            .child(div().flex_none().child(file_icons::icon(Path::new(&change_path), false, false, t)));

        if let Some(err) = error {
            left_info = left_info
                .child(div().flex_none().text_color(ui::button::danger_outline(t)).child(symbol("warning", 14.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .text_color(ui::button::danger_outline(t))
                        .child(err),
                );
        } else {
            left_info = left_info.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(file_name),
            );
            if show_dir && !dir_part.is_empty() {
                left_info = left_info.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(CODE)
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .text_color(t.tertiary)
                        .child(dir_part),
                );
            }
            if show_pair {
                if let Some((orig, modified)) = pair_labels {
                    left_info = left_info.child(
                        ui::row()
                            .flex_none()
                            .h(px(20.))
                            .px(px(6.))
                            .rounded(px(ui::tokens::RADIUS_SEGMENT))
                            .bg(t.app)
                            .border_1()
                            .border_color(t.card_border)
                            .font_family(CODE)
                            .text_size(px(ui::tokens::TEXT_MICRO))
                            .text_color(t.muted)
                            .whitespace_nowrap()
                            .child(format!("{orig} → {modified}")),
                    );
                }
            }
            if let Some((added, removed, _)) = plan_stats {
                left_info = left_info.child(
                    ui::row()
                        .flex_none()
                        .gap(px(6.))
                        .font_family(CODE)
                        .font_features(tabular.clone())
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_nowrap()
                        .child(div().text_color(t.diff_stat_add).child(format!("+{added}")))
                        .child(div().text_color(t.diff_stat_del).child(format!("−{removed}"))),
                );
            } else if loading {
                left_info = left_info.child(
                    div()
                        .flex_none()
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .text_color(t.muted)
                        .child(self.labels["loading"].as_str().unwrap_or_default().to_owned()),
                );
            }
        }

        let sep = || div().flex_none().w(px(1.)).h(px(14.)).mx(px(4.)).bg(t.card_border);
        let mut right_tools = ui::row().flex_none().gap(px(4.));

        // 组 1｜差异块导航与当前块操作
        if let Some((_, _, count)) = plan_stats {
            if count > 0 {
                let nav = ui::row()
                    .flex_none()
                    .gap(px(2.))
                    .child(
                        ui::icon_button(t, "diff-prev", ControlSize::IconSm, symbol("arrow-up", 13.))
                            .text_color(t.muted)
                            .hover(move |s| s.text_color(t.text))
                            .tooltip(super::shell::tip(self.t("gitPreviousChange"), t))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.diff {
                                    d.jump(false);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div()
                            .min_w(px(34.))
                            .px(px(2.))
                            .text_center()
                            .font_family(CODE)
                            .font_features(tabular)
                            .text_size(px(ui::tokens::TEXT_LABEL))
                            .text_color(t.muted)
                            .whitespace_nowrap()
                            .child(format!("{}/{}", (hunk_index + 1).min(count), count)),
                    )
                    .child(
                        ui::icon_button(t, "diff-next", ControlSize::IconSm, symbol("arrow-down", 13.))
                            .text_color(t.muted)
                            .hover(move |s| s.text_color(t.text))
                            .tooltip(super::shell::tip(self.t("gitNextChange"), t))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(d) = &mut this.diff {
                                    d.jump(true);
                                    cx.notify();
                                }
                            })),
                    );
                right_tools = right_tools.child(nav);
            }
            if wide_actions && ((count > 0 && is_modified) || has_undo) {
                let mut actions = ui::row().flex_none().gap(px(2.)).ml(px(4.));
                let tag = if count > 1 {
                    format!(" #{}", hunk_index + 1)
                } else {
                    String::new()
                };
                if count > 0 && is_modified {
                    let (op, short_key, icon_key) = if is_staged {
                        ("unstage", "unstageShort", "min")
                    } else {
                        ("stage", "stageShort", "plus")
                    };
                    let tip_label = format!("{} #{}", self.diff_label(op), hunk_index + 1);
                    let accent_bg = ui::mix_color(t.panel, t.accent, 0.09);
                    let accent_border = ui::mix_color(t.panel, t.accent, 0.28);
                    let accent_hover_bg = ui::mix_color(t.panel, t.accent, 0.16);
                    let accent_hover_border = ui::mix_color(t.panel, t.accent, 0.45);
                    actions = actions.child(
                        ui::row()
                            .id(op)
                            .h(px(ControlSize::IconSm.height()))
                            .px(px(8.))
                            .gap(px(4.))
                            .rounded(px(ui::tokens::RADIUS_CONTROL))
                            .cursor_pointer()
                            .bg(accent_bg)
                            .border_1()
                            .border_color(accent_border)
                            .text_size(px(ui::tokens::TEXT_LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .whitespace_nowrap()
                            .hover(move |s| s.bg(accent_hover_bg).border_color(accent_hover_border))
                            .tooltip(super::shell::tip(tip_label, t))
                            .child(div().flex_none().text_color(t.accent).child(symbol(icon_key, 12.)))
                            .child(format!("{}{tag}", self.diff_label(short_key)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_diff(op, cx);
                                cx.notify();
                            })),
                    );
                    if !is_staged {
                        let danger_bg = ui::mix_color(bar_bg, t.danger, 0.10);
                        let danger_ink = danger_ink_on(t, danger_bg);
                        let tip_label = format!("{} #{} · Ctrl+Alt+Z", self.diff_label("revert"), hunk_index + 1);
                        actions = actions.child(
                            ui::row()
                                .id("diff-revert")
                                .h(px(ControlSize::IconSm.height()))
                                .px(px(8.))
                                .rounded(px(ui::tokens::RADIUS_CONTROL))
                                .cursor_pointer()
                                .text_size(px(ui::tokens::TEXT_LABEL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.muted)
                                .whitespace_nowrap()
                                .hover(move |s| s.bg(danger_bg).text_color(danger_ink))
                                .tooltip(super::shell::tip(tip_label, t))
                                .child(self.diff_label("revertShort"))
                                .on_click(cx.listener(|this, _, w, cx| {
                                    this.diff_prompt("revert", w, cx);
                                    cx.notify();
                                })),
                        );
                    }
                }
                if has_undo {
                    actions = actions.child(
                        ui::button(
                            t,
                            "diff-undo",
                            ButtonVariant::Secondary,
                            ControlSize::IconSm,
                            ui::row()
                                .gap(px(4.))
                                .text_size(px(ui::tokens::TEXT_LABEL))
                                .child(symbol("undo", 12.))
                                .child(self.diff_label("undoShort")),
                        )
                        .px(px(8.))
                        .tooltip(super::shell::tip(self.diff_label("undo"), t))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.apply_diff("undo", cx);
                            cx.notify();
                        })),
                    );
                }
                right_tools = right_tools.child(actions);
            }
            if count > 0 || (wide_actions && has_undo) {
                right_tools = right_tools.child(sep());
            }

            // 组 2｜视图模式（折叠未改动行 + 并排/单栏分段器）
            let active_bg = ui::mix_color(t.panel, t.accent, 0.12);
            right_tools = right_tools
                .child(
                    ui::icon_button(t, "diff-collapse", ControlSize::IconSm, symbol("fold-unchanged", 14.))
                        .when(collapse, |b| b.bg(active_bg).text_color(t.accent))
                        .when(!collapse, |b| b.text_color(t.muted).hover(move |s| s.text_color(t.text)))
                        .tooltip(super::shell::tip(self.diff_label("collapse"), t))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(d) = &mut this.diff {
                                d.collapse = !d.collapse;
                                let next = d.collapse;
                                for h in d.children.lock().0.iter().flatten() {
                                    let _ = control(*h, Action::DiffFold(next));
                                }
                                cx.notify();
                            }
                        })),
                )
                .child(
                    ui::segmented_strip(t)
                        .h(px(ControlSize::IconSm.height()))
                        .p(px(2.))
                        .gap(px(1.))
                        .border_1()
                        .border_color(t.card_border)
                        .child(
                            ui::segment_base(t, "diff-split", split)
                                .h(px(20.))
                                .px(px(if show_seg_labels { 7. } else { 5. }))
                                .gap(px(4.))
                                .text_size(px(11.5))
                                .tooltip(super::shell::tip(self.diff_label("split"), t))
                                .child(symbol("diff-split", 13.))
                                .when(show_seg_labels, |s| s.child(self.diff_label("splitShort")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.tools.git_busy {
                                        return;
                                    }
                                    if let Some(d) = &mut this.diff {
                                        if !d.split {
                                            d.split = true;
                                            this.reload_diff(cx);
                                        }
                                    }
                                })),
                        )
                        .child(
                            ui::segment_base(t, "diff-unified", !split)
                                .h(px(20.))
                                .px(px(if show_seg_labels { 7. } else { 5. }))
                                .gap(px(4.))
                                .text_size(px(11.5))
                                .tooltip(super::shell::tip(self.diff_label("unified"), t))
                                .child(symbol("diff-unified", 13.))
                                .when(show_seg_labels, |s| s.child(self.diff_label("unifiedShort")))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.tools.git_busy {
                                        return;
                                    }
                                    if let Some(d) = &mut this.diff {
                                        if d.split {
                                            d.split = false;
                                            this.reload_diff(cx);
                                        }
                                    }
                                })),
                        ),
                )
                .child(sep());
        }

        // 组 3｜辅助工具（查找、刷新、更多操作）
        let more_open = matches!(self.chrome.menu, Some((Popup::DiffMore, ..)));
        let menu_w = if self.project.language == 1 { 204. } else { 236. };
        let menu_left = (r.x + r.w - menu_w - 8.).max(4.);
        let menu_top = r.y + TAB_BAR_OFFSET + TOOLBAR_H + 4.;
        let mut util_group = ui::row().flex_none().gap(px(2.));
        if plan_stats.is_some() {
            util_group = util_group.child(
                ui::icon_button(t, "diff-find", ControlSize::IconSm, symbol("search", 14.))
                    .text_color(t.muted)
                    .hover(move |s| s.text_color(t.text))
                    .tooltip(super::shell::tip(format!("{} · Ctrl+F", self.diff_label("find")), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(d) = &this.diff {
                            if let Some(h) = d.children.lock().0.into_iter().flatten().last() {
                                let _ = control(h, Action::DiffFind);
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        let more_btn = ui::icon_button(t, "diff-more", ControlSize::IconSm, symbol("more", 14.))
            .when(more_open, |b| b.bg(t.hover).text_color(t.text))
            .when(!more_open, |b| b.text_color(t.muted).hover(move |s| s.text_color(t.text)))
            .tooltip(super::shell::tip(self.diff_label("more"), t));
        util_group = util_group
            .child(
                ui::icon_button(t, "diff-refresh", ControlSize::IconSm, symbol("reload", 14.))
                    .text_color(t.muted)
                    .hover(move |s| s.text_color(t.text))
                    .tooltip(super::shell::tip(self.diff_label("refresh"), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.tools.git_busy {
                            this.reload_diff(cx);
                        }
                    })),
            )
            .child(self.menu_button(more_btn, MenuTrigger::DiffMore(menu_left, menu_top), cx));
        right_tools = right_tools.child(util_group);

        let bar = ui::row()
            .w_full()
            .h(px(TOOLBAR_H))
            .flex_none()
            .gap(px(6.))
            .pl(px(12.))
            .pr(px(10.))
            .bg(bar_bg)
            .border_b_1()
            .border_color(t.card_border)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(left_info)
            .child(right_tools);

        let mut body = div()
            .absolute()
            .left(px(r.x + 1.))
            .top(px(r.y + TAB_BAR_OFFSET))
            .w(px((r.w - 2.).max(0.)))
            .h(px((r.h - 40.).max(0.)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.panel)
            .child(bar);
        if let Some((images, source)) = images_pair {
            let mut cols = div().flex().flex_1().min_h_0();
            for (image, label) in images
                .iter()
                .zip([&source.original_label, &source.modified_label])
            {
                let mut col = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p_2()
                    .gap_2()
                    .border_l_1()
                    .border_color(t.border)
                    .child(label.clone());
                if let Some(image) = image {
                    col = col.child(
                        gpui::img(image.clone())
                            .object_fit(gpui::ObjectFit::Contain)
                            .w_full()
                            .flex_1()
                            .min_h_0(),
                    )
                } else {
                    col = col.child("—")
                }
                cols = cols.child(col);
            }
            body = body.child(cols)
        }
        body
    }
}
fn danger_ink_on(t: crate::style::Theme, background: gpui::Rgba) -> gpui::Rgba {
    (0..=100)
        .map(|i| ui::mix_color(t.danger, t.text, i as f32 / 100.))
        .find(|ink| ui::button::contrast(*ink, background) >= 4.5)
        .unwrap_or(t.text)
}

fn split_rel_path(path: &str) -> (&str, &str) {
    match path.rsplit_once(['/', '\\']) {
        Some((_, name)) => (&path[..path.len() - name.len()], name),
        None => ("", path),
    }
}

fn format_current_hunk(d: &Diff) -> Option<String> {
    let source = d.source.as_ref()?;
    let range = *d.plan.as_ref()?.ranges.get(d.index)?;
    let [old_start, old_len, new_start, new_len] = range;
    let old: Vec<&str> = source.original_content.lines().collect();
    let new: Vec<&str> = source.modified_content.lines().collect();
    let old_h = if old_len == 0 { old_start } else { old_start + 1 };
    let new_h = if new_len == 0 { new_start } else { new_start + 1 };
    let mut out = format!("@@ -{old_h},{old_len} +{new_h},{new_len} @@\n");
    for line in old.iter().skip(old_start).take(old_len) {
        out.push('-');
        out.push_str(line);
        out.push('\n');
    }
    for line in new.iter().skip(new_start).take(new_len) {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    Some(out)
}

fn picture(url: Option<&str>) -> Result<Option<Arc<gpui::Image>>, String> {
    use base64::Engine;
    use gpui::ImageFormat::*;
    let Some(url) = url else { return Ok(None) };
    let (prefix, data) = url.split_once(',').ok_or("unsupported")?;
    let format = match prefix {
        "data:image/png;base64" => Png,
        "data:image/jpeg;base64" => Jpeg,
        "data:image/gif;base64" => Gif,
        "data:image/webp;base64" => Webp,
        "data:image/svg+xml;base64" => Svg,
        _ => return Err("unsupported".into()),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "unsupported")?;
    Ok(Some(Arc::new(gpui::Image::from_bytes(format, bytes))))
}
pub(super) fn open_smoke_diff(
    view: &gpui::Entity<Workbench>,
    cx: &mut gpui::AsyncApp,
) -> Result<tempfile::TempDir, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("diff.txt");
    std::fs::write(&path, "before\n").map_err(|e| e.to_string())?;
    git2::Repository::init(dir.path()).map_err(|e| e.to_string())?;
    let repo = git::inspect(dir.path())?;
    view.update(cx, |this, cx| {
        this.switch(dir.path().to_owned(), cx);
        this.tools.git = Some(repo);
        this.open_diff(
            git::Change {
                path: "diff.txt".into(),
                staged: false,
                code: 'A',
            },
            cx,
        );
    });
    Ok(dir)
}

impl Diff {
    pub(super) fn check_overlay(&self, menu_count: usize) {
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindowVisible};
        let bounds = self.bounds.as_ref().expect("mounted diff");
        assert_eq!(bounds.regions.len(), menu_count);
        assert!(self.plan.as_ref().is_some_and(|p| p.added == 1));
        for handle in self.children.lock().0 {
            assert!(unsafe { IsWindowVisible(HWND(handle.expect("diff child") as _)).as_bool() });
        }
    }
}

// 仅在独立的临时仓库中验证窗口挂载和两种布局。
pub(super) async fn smoke(
    view: &gpui::Entity<Workbench>,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    let dir = open_smoke_diff(view, cx)?;
    // 反复重建双栏和统一视图，逐一验证子窗口能响应辅助功能查询。
    const CYCLES: usize = 6;
    for step in 0..CYCLES * 2 {
        let split = step % 2 == 0;
        let mut ready = false;
        for _ in 0..100 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            ready = view.update(cx, |this, _| {
                let d = this.diff.as_ref().ok_or("closed")?;
                if let Some(e) = &d.error {
                    return Err(e.clone());
                }
                Ok::<_, String>(
                    d.split == split
                        && d.bounds.is_some()
                        && d.plan.as_ref().is_some_and(|p| p.added == 1),
                )
            })?;
            if ready {
                break;
            }
        }
        if !ready {
            return Err("diff startup timeout".into());
        }
        let handles = view
            .update(cx, |this, _| {
                this.diff.as_ref().map(|d| d.children.lock().0)
            })
            .ok_or("diff closed")?;
        cx.background_executor()
            .spawn(async move {
                use windows::Win32::{
                    Foundation::{HWND, LPARAM, WPARAM},
                    UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_BLOCK, WM_GETOBJECT},
                };
                for h in handles.into_iter().take(if split { 2 } else { 1 }) {
                    let hwnd = HWND(h.ok_or("missing diff window")? as _);
                    // 先释放 children 锁，等待期间宿主仍可处理来自子窗口的消息。
                    if unsafe {
                        SendMessageTimeoutW(
                            hwnd,
                            WM_GETOBJECT,
                            WPARAM(0),
                            LPARAM(-4),
                            SMTO_BLOCK,
                            2000,
                            None,
                        )
                    }
                    .0 == 0
                    {
                        return Err("diff accessibility query timed out".to_owned());
                    }
                }
                Ok::<(), String>(())
            })
            .await?;
        view.update(cx, |this, cx| {
            if step + 1 < CYCLES * 2 {
                if let Some(d) = &mut this.diff {
                    d.split = !split
                }
                this.reload_diff(cx)
            } else {
                this.project.model.open(None);
                this.changed(cx);
            }
        });
    }
    println!(
        "DIFF_ACCESSIBILITY_OK cycles={CYCLES} windows={}",
        CYCLES * 3
    );
    cx.background_executor()
        .timer(std::time::Duration::from_millis(150))
        .await;
    view.update(cx, |this, cx| {
        assert!(this.diff.is_none(), "old child survived switching away");
        let m = &mut this.project.model;
        m.select(m.active, 0);
        this.changed(cx);
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| {
            this.diff
                .as_ref()
                .is_some_and(|d| !d.split && d.bounds.is_some())
        }) {
            break;
        }
    }
    if !view.update(cx, |this, _| {
        this.diff
            .as_ref()
            .is_some_and(|d| !d.split && d.bounds.is_some())
    }) {
        return Err("diff tab did not restore".into());
    }
    let image = dir.path().join("preview.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 128, 0, 255]))
        .save(&image)
        .map_err(|e| e.to_string())?;
    let repo = git2::Repository::open(dir.path()).map_err(|e| e.to_string())?;
    let mut index = repo.index().map_err(|e| e.to_string())?;
    index
        .add_path(std::path::Path::new("preview.png"))
        .map_err(|e| e.to_string())?;
    index.write().map_err(|e| e.to_string())?;
    image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 128, 255]))
        .save(&image)
        .map_err(|e| e.to_string())?;
    view.update(cx, |this, cx| {
        this.open_diff(
            git::Change {
                path: "preview.png".into(),
                code: 'M',
                staged: false,
            },
            cx,
        )
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(50))
            .await;
        if view.update(cx, |this, _| {
            this.diff
                .as_ref()
                .and_then(|d| d.images.as_ref())
                .is_some_and(|a| matches!(a,[Some(l),Some(r)] if l.id()!=r.id()))
        }) {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            return Ok(());
        }
    }
    Err("image diff timeout".into())
}

#[test]
fn diff_child_hides_for_confirm_and_modal_overlays() {
    let diff_child_visible = |chrome: &super::shell::Chrome, page, inline| {
        editor::editor_children_visible(chrome, page, inline, false)
    };
    let mut chrome = super::shell::Chrome::default();
    assert!(diff_child_visible(&chrome, false, false));
    chrome.menu = Some((crate::shell::Popup::Status(crate::status_bar::Menu::Notices), 0., 0.));
    assert!(diff_child_visible(&chrome, false, false));
    chrome.menu = None;
    assert!(!diff_child_visible(&chrome, true, false));
    assert!(!diff_child_visible(&chrome, false, true));

    chrome.confirm = Some(crate::confirm::ConfirmDialog {
        title: "gitSyncChanges".into(),
        detail: None,
        cancel: "cancel".into(),
        actions: vec![],
        default_action: 0,
        copy: None,
    });
    assert!(!diff_child_visible(&chrome, false, false));
    chrome.confirm = None;

    chrome.close_dialog = Some(false);
    assert!(!diff_child_visible(&chrome, false, false));
    chrome.close_dialog = None;

    chrome.project_open = Some(crate::project_windows::OpenPrompt {
        archive: None,
        path: PathBuf::from("demo"),
        remember: false,
        busy: false,
        visible: true,
        error: None,
    });
    assert!(!diff_child_visible(&chrome, false, false));
    chrome.project_open = None;

    assert!(diff_child_visible(&chrome, false, false));
}

#[test]
fn native_plan_stages_only_selected_range() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let repo = git2::Repository::init(root)?;
    repo.config()?.set_bool("core.autocrlf", false)?;
    let name = "sample.txt";
    let long = "x".repeat(1800);
    let original = format!("first\nmiddle\n{long}last\n");
    let modified = format!("FIRST\nmiddle\n{long}LAST\n");
    std::fs::write(root.join(name), &original)?;
    let mut index = repo.index()?;
    index.add_path(std::path::Path::new(name))?;
    index.write()?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let who = git2::Signature::now("Test", "test@example.invalid")?;
    repo.commit(Some("HEAD"), &who, &who, "base", &tree, &[])?;
    std::fs::write(root.join(name), &modified)?;
    let mut c = git::Change {
        path: name.into(),
        staged: false,
        code: 'M',
    };
    let s = git::snapshot(root, &c)?;
    let plan = DiffPlan::compare(
        s.original_content.clone(),
        s.modified_content.clone(),
        true,
        false,
    )?;
    assert_eq!(plan.ranges.len(), 2);
    git::ranges::apply(
        &repo,
        name,
        "stage",
        &s.original_content,
        &s.modified_content,
        plan.ranges[0],
    )?;
    let remaining = git::snapshot(root, &c)?;
    assert_eq!(
        remaining.original_content,
        format!("FIRST\nmiddle\n{long}last\n")
    );
    assert_eq!(remaining.modified_content, modified);
    c.staged = true;
    let staged = git::snapshot(root, &c)?;
    assert_eq!(staged.original_content, original);
    assert_eq!(staged.modified_content, remaining.original_content);
    Ok(())
}

#[test]
fn split_rel_path_and_hunk_formatting() {
    assert_eq!(
        split_rel_path("crates/gpui-shell/src/native/model.rs"),
        ("crates/gpui-shell/src/native/", "model.rs")
    );
    assert_eq!(split_rel_path("src\\main.rs"), ("src\\", "main.rs"));
    assert_eq!(split_rel_path("README.md"), ("", "README.md"));

    let source = Arc::new(git::content::GitDiffContentResult {
        file_path: "demo.rs".into(),
        original_content: "a\nold\nc\n".into(),
        modified_content: "a\nnew\nnew2\nc\n".into(),
        is_binary: false,
        content_kind: Some("text".into()),
        original_image: None,
        modified_image: None,
        original_label: "HEAD".into(),
        modified_label: "index".into(),
    });
    let plan = DiffPlan::compare(
        source.original_content.clone(),
        source.modified_content.clone(),
        true,
        false,
    )
    .expect("plan");
    let diff = Diff {
        tab: 1,
        root: PathBuf::from("."),
        change: git::Change {
            path: "demo.rs".into(),
            staged: false,
            code: 'M',
        },
        split: true,
        collapse: true,
        images: None,
        source: Some(source),
        plan: Some(plan),
        children: Default::default(),
        bounds: None,
        index: 0,
        error: None,
        undo: None,
    };
    let patch = format_current_hunk(&diff).expect("hunk");
    assert_eq!(patch, "@@ -2,1 +2,2 @@\n-old\n+new\n+new2\n");
}

#[test]
fn diff_toolbar_contrast_and_locale_keys_hold_across_themes() {
    for idx in 0..crate::style::THEMES.len() {
        let t = crate::style::Theme::load(idx);
        let bar_bg = ui::mix_color(t.panel, t.app, 0.45);
        assert!(
            ui::button::contrast(t.text, bar_bg) >= 4.5,
            "theme {idx} text on bar_bg"
        );
        assert!(
            ui::button::contrast(t.muted, bar_bg) >= 4.5,
            "theme {idx} muted on bar_bg"
        );
        assert!(
            ui::button::contrast(t.tertiary, bar_bg) >= 4.5,
            "theme {idx} tertiary on bar_bg"
        );
        assert!(
            ui::button::contrast(t.diff_stat_add, bar_bg) >= 4.5,
            "theme {idx} diff_stat_add on bar_bg"
        );
        assert!(
            ui::button::contrast(t.diff_stat_del, bar_bg) >= 4.5,
            "theme {idx} diff_stat_del on bar_bg"
        );
        let accent_bg = ui::mix_color(t.panel, t.accent, 0.09);
        assert!(
            ui::button::contrast(t.text, accent_bg) >= 4.5,
            "theme {idx} text on accent_bg"
        );
        let danger_bg = ui::mix_color(bar_bg, t.danger, 0.10);
        let danger_ink = danger_ink_on(t, danger_bg);
        assert!(
            ui::button::contrast(danger_ink, danger_bg) >= 4.5,
            "theme {idx} danger_ink on danger_bg"
        );
    }

    let required = [
        "stage",
        "stageShort",
        "unstage",
        "unstageShort",
        "revert",
        "revertShort",
        "undo",
        "undoShort",
        "split",
        "splitShort",
        "unified",
        "unifiedShort",
        "collapse",
        "find",
        "refresh",
        "more",
        "copyHunk",
        "copy",
        "openFile",
    ];
    for lang in 0..crate::style::LOCALES.len() {
        let labels = crate::style::locale(lang);
        for key in required {
            let value = labels["diffTools"][key].as_str().unwrap_or_default();
            assert!(!value.is_empty(), "locale {lang} missing diffTools.{key}");
        }
    }
}
