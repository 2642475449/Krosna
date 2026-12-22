use super::{
    confirm::ConfirmTone,
    file_icons,
    input::Input,
    layout::*,
    model::{self, Agent, Preview, Tab},
    search,
    shell::{agent_icon, symbol, tip, Popup},
    style::Command,
    ui::{self, col, row, tokens, ControlSize, JoinRows},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, MouseButton, ScrollHandle};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(crate) const DEFAULT_AUX_MONITOR_WIDTH: f32 = 300.;
pub(crate) const MIN_AUX_WIDTH: f32 = 220.;
pub(crate) const MAX_AUX_WIDTH: f32 = 880.;
pub(crate) const COLLAPSE_AUX_THRESHOLD: f32 = 140.;
const MIN_MAIN_WIDTH: f32 = 480.;
const AUX_TAB_MIN_WIDTH: f32 = 96.;
const AUX_TAB_MAX_WIDTH: f32 = 180.;
const AUX_BAR_HEIGHT: f32 = 36.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AuxKind {
    TaskMonitor,
    File,
    Terminal,
    Task,
}

pub(crate) enum AuxContent {
    TaskMonitor,
    File(Box<Tab>),
    Session(usize),
}

pub(crate) struct AuxTab {
    pub id: usize,
    pub kind: AuxKind,
    pub temporary: bool,
    pub content: AuxContent,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AuxWidths {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_monitor: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<f32>,
}

impl AuxWidths {
    pub fn get(&self, kind: AuxKind) -> Option<f32> {
        match kind {
            AuxKind::TaskMonitor => self.task_monitor,
            AuxKind::File => self.file,
            AuxKind::Terminal => self.terminal,
            AuxKind::Task => self.task,
        }
        .filter(|w| w.is_finite())
        .map(clamp_aux_width)
    }

    pub fn set(&mut self, kind: AuxKind, width: Option<f32>) {
        let clamped = width.filter(|w| w.is_finite()).map(clamp_aux_width);
        match kind {
            AuxKind::TaskMonitor => self.task_monitor = clamped,
            AuxKind::File => self.file = clamped,
            AuxKind::Terminal => self.terminal = clamped,
            AuxKind::Task => self.task = clamped,
        }
    }
}

pub(crate) fn clamp_aux_width(width: f32) -> f32 {
    if !width.is_finite() {
        return DEFAULT_AUX_MONITOR_WIDTH;
    }
    width.clamp(MIN_AUX_WIDTH, MAX_AUX_WIDTH)
}

pub(crate) fn default_aux_width(kind: AuxKind, window_width: f32) -> f32 {
    match kind {
        AuxKind::TaskMonitor => DEFAULT_AUX_MONITOR_WIDTH,
        AuxKind::File | AuxKind::Terminal | AuxKind::Task => {
            clamp_aux_width((window_width * 0.38).round())
        }
    }
}

/// 渲染约束：尽可能为主工作区保留 480px，小窗口至少保留 60%。不修改已保存偏好。
pub(crate) fn effective_aux_width(width: f32, window_width: f32) -> f32 {
    let available = (window_width - RAIL - INSET).max(0.);
    let main_min = MIN_MAIN_WIDTH.min(available * 0.6);
    clamp_aux_width(width).min((available - main_min).max(0.))
}

pub(crate) struct AuxFilePicker {
    pub view: AuxPickerView,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(crate) struct AuxPickerView {
    pub input: Entity<Input>,
    query: String,
    results: Arc<Vec<PathBuf>>,
    pending: bool,
    selected: usize,
    scroll: ScrollHandle,
}

impl Drop for AuxFilePicker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Docks {
    pub shell: Option<Agent>,
    pub jobs: Vec<super::quick_commands::Job>,
    pub serial: usize,
    pub resizing: bool,
    pub height: Option<f32>,
    pub maximized: bool,
    pub open: [bool; 2],
    pub session: [Option<usize>; 2],
    pub focus: Option<usize>,
    pub aux_tabs: Vec<AuxTab>,
    pub aux_active: Option<usize>,
    pub aux_serial: usize,
    pub aux_widths: AuxWidths,
    pub aux_resizing: bool,
    pub aux_drag_width: Option<f32>,
    pub aux_scroll: ScrollHandle,
    pub aux_picker: Option<AuxFilePicker>,
}

impl Docks {
    fn next_aux_id(&mut self) -> usize {
        self.aux_serial += 1;
        // 与主工作区 tab ID 分离，避免 element ID 或 pdf/picture 查找冲突。
        0x8000_0000_0000_0000usize.wrapping_add(self.aux_serial)
    }

    pub fn active_aux(&self) -> Option<&AuxTab> {
        self.aux_active
            .and_then(|id| self.aux_tabs.iter().find(|t| t.id == id))
    }

    pub fn active_aux_kind(&self) -> AuxKind {
        self.active_aux().map_or(AuxKind::TaskMonitor, |t| t.kind)
    }

    pub fn active_aux_session(&self) -> Option<usize> {
        match self.active_aux().map(|t| &t.content) {
            Some(AuxContent::Session(id)) => Some(*id),
            _ => None,
        }
    }

    pub fn aux_sessions(&self) -> impl Iterator<Item = usize> + '_ {
        self.aux_tabs.iter().filter_map(|t| match t.content {
            AuxContent::Session(id) => Some(id),
            _ => None,
        })
    }

    pub fn contains_session(&self, id: usize) -> bool {
        self.session[1] == Some(id) || self.aux_sessions().any(|s| s == id)
    }

    pub fn ensure_default_tab(&mut self) {
        if self.aux_tabs.is_empty() {
            self.open_task_monitor();
        } else if self.aux_active.is_none() {
            self.aux_active = self.aux_tabs.first().map(|t| t.id);
        }
    }

    pub fn toggle(&mut self, i: usize) {
        self.open[i] = !self.open[i];
        if i == 0 {
            if self.open[0] {
                self.ensure_default_tab();
            } else if self
                .focus
                .is_some_and(|id| self.aux_sessions().any(|s| s == id))
            {
                self.focus = None;
            }
        } else if !self.open[i] && self.focus == self.session[i] {
            self.focus = None;
        }
    }

    pub fn open_task_monitor(&mut self) -> usize {
        if let Some(tab) = self.aux_tabs.iter().find(|t| t.kind == AuxKind::TaskMonitor) {
            let id = tab.id;
            self.aux_active = Some(id);
            self.open[0] = true;
            return id;
        }
        let id = self.next_aux_id();
        self.aux_tabs.push(AuxTab {
            id,
            kind: AuxKind::TaskMonitor,
            temporary: false,
            content: AuxContent::TaskMonitor,
        });
        self.aux_active = Some(id);
        self.open[0] = true;
        id
    }

    pub fn open_aux_session(&mut self, session_id: usize, kind: AuxKind) -> usize {
        if let Some(tab) = self
            .aux_tabs
            .iter()
            .find(|t| matches!(t.content, AuxContent::Session(s) if s == session_id))
        {
            let id = tab.id;
            self.aux_active = Some(id);
            self.focus = Some(session_id);
            self.open[0] = true;
            return id;
        }
        let id = self.next_aux_id();
        self.aux_tabs.push(AuxTab {
            id,
            kind,
            temporary: false,
            content: AuxContent::Session(session_id),
        });
        self.aux_active = Some(id);
        self.focus = Some(session_id);
        self.open[0] = true;
        id
    }

    pub fn activate_session(&mut self, session_id: usize) -> bool {
        let Some(tab) = self
            .aux_tabs
            .iter()
            .find(|t| matches!(t.content, AuxContent::Session(s) if s == session_id))
        else {
            return false;
        };
        let id = tab.id;
        self.aux_active = Some(id);
        self.focus = Some(session_id);
        self.open[0] = true;
        true
    }

    pub fn open_aux_file_tab(&mut self, mut tab: Tab, preview: bool) -> usize {
        let path = tab.path.clone();
        if let Some(existing) = self.aux_tabs.iter_mut().find(|t| {
            matches!(&t.content, AuxContent::File(f) if path.is_some() && f.path == path)
        }) {
            if let AuxContent::File(f) = &mut existing.content {
                tab.id = f.id;
                **f = tab;
            }
            if !preview {
                existing.temporary = false;
            }
            let id = existing.id;
            self.aux_active = Some(id);
            self.open[0] = true;
            if self
                .focus
                .is_some_and(|s| self.aux_sessions().any(|x| x == s))
            {
                self.focus = None;
            }
            return id;
        }
        if preview {
            self.aux_tabs
                .retain(|t| !(t.kind == AuxKind::File && t.temporary));
        }
        let id = self.next_aux_id();
        tab.id = id;
        tab.temporary = preview;
        self.aux_tabs.push(AuxTab {
            id,
            kind: AuxKind::File,
            temporary: preview,
            content: AuxContent::File(Box::new(tab)),
        });
        self.aux_active = Some(id);
        self.open[0] = true;
        if self
            .focus
            .is_some_and(|s| self.aux_sessions().any(|x| x == s))
        {
            self.focus = None;
        }
        id
    }

    pub fn pin_aux_tab(&mut self, tab_id: usize) {
        if let Some(tab) = self.aux_tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.temporary = false;
            if let AuxContent::File(f) = &mut tab.content {
                f.temporary = false;
            }
        }
    }

    pub fn activate_aux_tab(&mut self, tab_id: usize) {
        let Some(pos) = self.aux_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        self.aux_active = Some(tab_id);
        self.open[0] = true;
        self.aux_scroll.scroll_to_item(pos);
        match self.aux_tabs[pos].content {
            AuxContent::Session(sid) => self.focus = Some(sid),
            _ => {
                if self
                    .focus
                    .is_some_and(|s| self.aux_sessions().any(|x| x == s))
                {
                    self.focus = None;
                }
            }
        }
    }

    pub fn close_aux_tab(&mut self, tab_id: usize) -> Option<AuxTab> {
        let index = self.aux_tabs.iter().position(|t| t.id == tab_id)?;
        let removed = self.aux_tabs.remove(index);
        if let AuxContent::Session(sid) = removed.content {
            if self.focus == Some(sid) {
                self.focus = None;
            }
        }
        if self.aux_active == Some(tab_id) {
            self.aux_active = self
                .aux_tabs
                .get(index.min(self.aux_tabs.len().saturating_sub(1)))
                .map(|t| t.id);
        }
        if self.aux_tabs.is_empty() {
            self.open[0] = false;
            self.aux_active = None;
        }
        Some(removed)
    }

    pub fn aux_file_tab_mut(&mut self, id: usize) -> Option<&mut Tab> {
        self.aux_tabs.iter_mut().find_map(|t| match &mut t.content {
            AuxContent::File(tab) if tab.id == id => Some(tab.as_mut()),
            _ => None,
        })
    }

    pub fn detach(&mut self, id: usize) {
        if self.session[1] == Some(id) {
            self.session[1] = None;
        }
        let matching: Vec<usize> = self
            .aux_tabs
            .iter()
            .filter(|t| matches!(t.content, AuxContent::Session(s) if s == id))
            .map(|t| t.id)
            .collect();
        for tab_id in matching {
            self.close_aux_tab(tab_id);
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
    }

    pub fn desired_aux_width(&self, w: f32) -> f32 {
        let kind = self.active_aux_kind();
        let saved = self.aux_widths.get(kind);
        self.aux_drag_width
            .or(saved)
            .unwrap_or_else(|| default_aux_width(kind, w))
    }

    pub fn sizes(&self, w: f32, h: f32) -> (f32, f32) {
        let right = if self.open[0] {
            effective_aux_width(self.desired_aux_width(w), w)
        } else {
            0.
        };
        let bottom = if self.open[1] {
            if self.maximized {
                (h - STATUS - TITLE).max(0.)
            } else {
                self.height
                    .unwrap_or(260.)
                    .clamp(120., (h - 220.).clamp(120., 650.))
            }
        } else {
            0.
        };
        (right, bottom)
    }

    pub fn aux_has_overflow(&self, dock_width: f32) -> bool {
        if self.aux_tabs.len() <= 1 {
            return false;
        }
        // 右侧预留 `+`、溢出按钮和收起按钮的空间。
        let actions_w = match self.active_aux().map(|t| &t.content) {
            Some(AuxContent::File(tab)) if is_html(tab.path.as_deref()) => 160.,
            Some(AuxContent::File(_)) => 128.,
            _ => 92.,
        };
        let available = (dock_width - actions_w).max(0.);
        self.aux_tabs.len() as f32 * AUX_TAB_MIN_WIDTH > available + 1.
    }
}

fn is_html(path: Option<&Path>) -> bool {
    path.and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

fn file_title(path: Option<&Path>) -> String {
    path.and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Workbench {
    pub(crate) fn aux_label(&self, key: &str) -> String {
        self.labels["auxiliaryDock"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }

    pub(crate) fn dock_start(&mut self, i: usize, cx: &mut Context<Self>) -> usize {
        let id = self
            .project
            .model
            .register_session(self.project.preferences.display.shell(), self.project.root.clone());
        if i == 0 {
            self.chrome.docks.open_aux_session(id, AuxKind::Terminal);
        } else {
            self.chrome.docks.session[i] = Some(id);
            self.chrome.docks.focus = Some(id);
            self.chrome.docks.open[i] = true;
        }
        self.launch(id, cx);
        self.changed(cx);
        id
    }

    pub(crate) fn open_aux_file_preview(
        &mut self,
        path: PathBuf,
        preview: Preview,
        temporary: bool,
        cx: &mut Context<Self>,
    ) {
        self.tools.page = None;
        let tab = Tab {
            id: 0,
            temporary,
            path: Some(path),
            preview,
            session: None,
            diff: None,
        };
        self.chrome.docks.open_aux_file_tab(tab, temporary);
        cx.notify();
    }

    pub(crate) fn open_aux_file_path(
        &mut self,
        path: PathBuf,
        temporary: bool,
        cx: &mut Context<Self>,
    ) {
        let root = self.project.root.clone();
        let Ok(safe) = model::inside(&root, &path) else {
            return;
        };
        if !safe.is_file() {
            return;
        }
        let tab = Tab {
            id: 0,
            temporary,
            path: Some(safe.clone()),
            preview: Preview::Loading,
            session: None,
            diff: None,
        };
        let tab_id = self.chrome.docks.open_aux_file_tab(tab, temporary);
        let epoch = self.epoch;
        let markdown_source = self.project.preferences.display.markdown_source;
        let load_path = safe.clone();
        let task = cx.background_spawn(async move {
            crate::documents::load(&root, &load_path, 0, markdown_source)
                .unwrap_or_else(|e| Preview::Error(e.to_string()))
        });
        cx.spawn(async move |this, cx| {
            let preview = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                if let Some(tab) = this.chrome.docks.aux_file_tab_mut(tab_id) {
                    if tab.path.as_ref() == Some(&safe) && matches!(tab.preview, Preview::Loading) {
                        tab.preview = preview;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_aux_task_launcher(&mut self, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        self.open_launcher_for_aux(cx);
    }

    pub(crate) fn open_aux_file_picker(&mut self, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        let input = cx.new(|cx| {
            let mut field = Input::new(self.theme, "", cx);
            field.borderless = true;
            field.height = Some(40.);
            field.font_size = 14.;
            field.placeholder = self.aux_label("filePlaceholder");
            field
        });
        cx.observe(&input, |this, field, cx| {
            let Some(p) = this.chrome.docks.aux_picker.as_mut() else {
                return;
            };
            let query = field.read(cx).text();
            if field != p.view.input || query == p.view.query {
                return;
            }
            p.view.query = query.clone();
            p.view.selected = 0;
            p.view.scroll = ScrollHandle::new();
            p.cancel.store(true, Ordering::Relaxed);
            p.cancel = Default::default();
            let token = p.cancel.clone();
            let needle = query.trim().to_lowercase().replace('\\', "/");
            if needle.is_empty() {
                p.view.results = Arc::new(Vec::new());
                p.view.pending = false;
                cx.notify();
                return;
            }
            p.view.pending = true;
            let root = this.project.root.clone();
            let hidden = this.project.preferences.hidden;
            let excludes = this.project.preferences.search_excludes.clone();
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(75));
            let task = cx.background_spawn(async move {
                delay.await;
                let mut rows = Vec::new();
                for entry in search::project_walker(&root, hidden, &excludes)
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    if token.load(Ordering::Relaxed) {
                        return None;
                    }
                    if entry.depth() == 0 || !entry.file_type().is_some_and(|f| f.is_file()) {
                        continue;
                    }
                    let path = entry.path();
                    if path
                        .strip_prefix(&root)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .to_lowercase()
                        .replace('\\', "/")
                        .contains(&needle)
                    {
                        rows.push(path.to_owned());
                        if rows.len() >= 80 {
                            break;
                        }
                    }
                }
                (!token.load(Ordering::Relaxed)).then_some((rows, token))
            });
            cx.spawn(async move |this, cx| {
                if let Some((rows, token)) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = &mut this.chrome.docks.aux_picker {
                            if Arc::ptr_eq(&token, &p.cancel) {
                                p.view.results = Arc::new(rows);
                                p.view.selected =
                                    p.view.selected.min(p.view.results.len().saturating_sub(1));
                                p.view.pending = false;
                                cx.notify();
                            }
                        }
                    });
                }
            })
            .detach();
            cx.notify();
        })
        .detach();
        self.chrome.docks.aux_picker = Some(AuxFilePicker {
            view: AuxPickerView {
                input,
                query: String::new(),
                results: Arc::new(Vec::new()),
                pending: false,
                selected: 0,
                scroll: ScrollHandle::new(),
            },
            cancel: Default::default(),
        });
        cx.notify();
    }

    pub(crate) fn aux_picker_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.chrome.docks.aux_picker else {
            return false;
        };
        if p.view.input.read(cx).composing() {
            return false;
        }
        let count = p.view.results.len();
        match key {
            "escape" => self.chrome.docks.aux_picker = None,
            "up" | "down" if count > 0 => {
                p.view.selected =
                    (p.view.selected + if key == "down" { 1 } else { count - 1 }) % count;
                p.view.scroll.scroll_to_item(p.view.selected);
            }
            "enter" if !p.view.pending => self.choose_aux_picker_result(cx),
            "enter" => {}
            _ => return false,
        }
        cx.notify();
        true
    }

    fn choose_aux_picker_result(&mut self, cx: &mut Context<Self>) {
        let path = self
            .chrome
            .docks
            .aux_picker
            .as_ref()
            .and_then(|p| p.view.results.get(p.view.selected).cloned());
        self.chrome.docks.aux_picker = None;
        if let Some(path) = path {
            self.open_aux_file_path(path, true, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn aux_picker_modal(
        &self,
        p: &AuxPickerView,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let box_width = 520f32.min((width - 32.).max(240.));
        let max_list_h = (height * 0.52).min(340.).max(120.);
        let mut list = col()
            .id("aux-picker-rows")
            .p(px(5.))
            .track_scroll(&p.scroll)
            .max_h(px(max_list_h))
            .overflow_y_scroll();
        if p.results.is_empty() {
            let key = if p.query.trim().is_empty() {
                "fileHint"
            } else if p.pending {
                "loading"
            } else {
                "noFiles"
            };
            let text = if key == "loading" {
                self.t("loading")
            } else {
                self.aux_label(key)
            };
            list = list.child(
                div()
                    .px(px(14.))
                    .py(px(20.))
                    .text_center()
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(text),
            );
        }
        for (i, path) in p.results.iter().enumerate() {
            let rel = path.strip_prefix(&self.project.root).unwrap_or(path);
            let parent = rel
                .parent()
                .map(|dir| dir.display().to_string())
                .unwrap_or_default();
            let active = i == p.selected;
            list = list.child(
                ui::list_row(t, ("aux-pick", i), active, 32.)
                    .join_rows(
                        "aux-pick",
                        i,
                        |j| (j == p.selected && j < p.results.len()).then_some(t.active),
                        t.hover,
                    )
                    .px_2()
                    .gap_2()
                    .child(file_icons::icon(path, false, false, t))
                    .child(
                        div()
                            .max_w(gpui::relative(0.68))
                            .truncate()
                            .text_size(px(tokens::TEXT_BODY))
                            .text_color(t.text)
                            .child(file_title(Some(path))),
                    )
                    .when(!parent.is_empty(), |d| {
                        d.child(
                            ui::mono(t, parent)
                                .flex_1()
                                .truncate()
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.chrome.docks.aux_picker {
                            if p.view.selected != i {
                                p.view.selected = i;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(p) = &mut this.chrome.docks.aux_picker {
                            p.view.selected = i;
                        }
                        this.choose_aux_picker_result(cx);
                    })),
            );
        }
        let modal = ui::modal_shell(t, box_width)
            .left(px((width - box_width) * 0.5))
            .top(px((height * 0.14).min(120.)))
            .child(
                ui::modal_header(t)
                    .px(px(14.))
                    .h(px(42.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(tokens::TEXT_TITLE))
                            .text_color(t.text)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.aux_label("openFile")),
                    )
                    .child(
                        ui::icon_button(
                            t,
                            "aux-picker-close",
                            ControlSize::IconSm,
                            symbol("close", 14.),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chrome.docks.aux_picker = None;
                            cx.notify();
                        })),
                    ),
            )
            .child(
                row()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(t.card_border)
                    .gap_2()
                    .child(div().text_color(t.muted).child(symbol("search", 14.)))
                    .child(div().flex_1().min_w_0().child(p.input.clone())),
            )
            .child(list);
        root.child(ui::modal_backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.docks.aux_picker = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(ui::motion::dialog(modal))
    }

    pub(crate) fn request_close_aux_tabs(&mut self, tab_ids: Vec<usize>, cx: &mut Context<Self>) {
        if tab_ids.is_empty() {
            return;
        }
        let has_live_process = tab_ids.iter().any(|tab_id| {
            self.chrome
                .docks
                .aux_tabs
                .iter()
                .find(|t| t.id == *tab_id)
                .is_some_and(|t| match t.content {
                    AuxContent::Session(sid) => {
                        self.terminal(sid).is_some_and(|term| term.read(cx).status.running())
                    }
                    _ => false,
                })
        });
        if !has_live_process {
            self.close_aux_tabs_now(&tab_ids, cx);
            return;
        }
        self.show_confirm(
            self.aux_label("closeProcessesTitle"),
            Some(self.aux_label("closeProcessesDescription")),
            self.t("cancel"),
            self.t("closeTab"),
            ConfirmTone::Danger,
            move |this, _, cx| this.close_aux_tabs_now(&tab_ids, cx),
            cx,
        );
    }

    fn close_aux_tabs_now(&mut self, tab_ids: &[usize], cx: &mut Context<Self>) {
        for &tab_id in tab_ids {
            if let Some(removed) = self.chrome.docks.close_aux_tab(tab_id) {
                if let AuxContent::Session(sid) = removed.content {
                    self.remove_process(sid, false, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn move_aux_file_to_workspace(&mut self, tab_id: usize, cx: &mut Context<Self>) {
        let Some(path) = self
            .chrome
            .docks
            .aux_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| match &t.content {
                AuxContent::File(f) => f.path.clone(),
                _ => None,
            })
        else {
            return;
        };
        self.file(path, cx);
        self.chrome.docks.open_task_monitor();
        self.chrome.docks.close_aux_tab(tab_id);
        cx.notify();
    }

    fn aux_tab_display(&self, tab: &AuxTab) -> (String, bool) {
        match &tab.content {
            AuxContent::TaskMonitor => (
                self.labels["taskMonitor"]["title"]
                    .as_str()
                    .unwrap_or("Task Monitor")
                    .to_owned(),
                false,
            ),
            AuxContent::File(file) => (file_title(file.path.as_deref()), tab.temporary),
            AuxContent::Session(sid) => {
                let title = self
                    .project
                    .model
                    .session(*sid)
                    .map(|s| s.label())
                    .unwrap_or_else(|| self.aux_label("terminal"));
                (title, false)
            }
        }
    }

    pub(crate) fn aux_add_menu(&self, mut menu: gpui::Stateful<Div>, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let items: [(&'static str, &'static str, String); 4] = [
            ("file", "file", self.aux_label("file")),
            ("task", "robot", self.aux_label("sideTask")),
            ("terminal", "sessions", self.aux_label("terminal")),
            (
                "task-monitor",
                "grid",
                self.labels["taskMonitor"]["title"]
                    .as_str()
                    .unwrap_or("Task Monitor")
                    .to_owned(),
            ),
        ];
        for (idx, (key, icon, label)) in items.into_iter().enumerate() {
            menu = menu.child(
                ui::menu_item(t, ("aux-add", idx))
                    .child(symbol(icon, 14.))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chrome.menu = None;
                        match key {
                            "file" => this.open_aux_file_picker(cx),
                            "task" => this.open_aux_task_launcher(cx),
                            "terminal" => {
                                this.dock_start(0, cx);
                            }
                            _ => {
                                this.chrome.docks.open_task_monitor();
                                cx.notify();
                            }
                        }
                    })),
            );
        }
        menu
    }

    pub(crate) fn aux_overflow_menu(&self, mut menu: gpui::Stateful<Div>, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        for (i, tab) in self.chrome.docks.aux_tabs.iter().enumerate() {
            let tab_id = tab.id;
            let active = self.chrome.docks.aux_active == Some(tab_id);
            let (title, italic) = self.aux_tab_display(tab);
            let icon = match &tab.content {
                AuxContent::TaskMonitor => symbol("grid", 14.).into_any_element(),
                AuxContent::File(f) => f
                    .path
                    .as_deref()
                    .map(|p| file_icons::icon(p, false, false, t).into_any_element())
                    .unwrap_or_else(|| symbol("file", 14.).into_any_element()),
                AuxContent::Session(sid) => self
                    .project
                    .model
                    .session(*sid)
                    .map(|s| agent_icon(s.agent).into_any_element())
                    .unwrap_or_else(|| symbol("sessions", 14.).into_any_element()),
            };
            menu = menu.child(
                ui::menu_item(t, ("aux-overflow-item", i))
                    .when(active, |d| d.bg(t.active))
                    .child(icon)
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .when(italic, |d| d.italic())
                            .child(title),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chrome.menu = None;
                        this.chrome.docks.activate_aux_tab(tab_id);
                        cx.notify();
                    })),
            );
        }
        menu
    }

    pub(crate) fn aux_tab_menu_height(&self, tab_id: usize) -> f32 {
        let Some(tab) = self.chrome.docks.aux_tabs.iter().find(|t| t.id == tab_id) else {
            return 42.;
        };
        let rows = match tab.kind {
            AuxKind::File => {
                let extra = if tab.temporary { 1 } else { 0 };
                8 + extra
            }
            _ => 3,
        };
        let dividers = if tab.kind == AuxKind::File { 2. * 9. } else { 0. };
        crate::shell::MENU_CHROME_VERTICAL + rows as f32 * ui::tokens::MENU_ITEM_H + dividers
    }

    pub(crate) fn aux_tab_menu(
        &self,
        mut menu: gpui::Stateful<Div>,
        tab_id: usize,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        let Some(tab) = self.chrome.docks.aux_tabs.iter().find(|t| t.id == tab_id) else {
            return menu;
        };
        let can_close_others = self.chrome.docks.aux_tabs.len() > 1;
        let file_path = match &tab.content {
            AuxContent::File(f) => f.path.clone(),
            _ => None,
        };
        let is_temp = tab.temporary;

        menu = menu
            .child(
                ui::menu_item(t, "aux-tab-close")
                    .child(self.t("closeTab"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chrome.menu = None;
                        this.request_close_aux_tabs(vec![tab_id], cx);
                    })),
            )
            .child(
                ui::menu_item_with_disabled(t, "aux-tab-close-others", !can_close_others)
                    .child(self.t("closeOtherTabs"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !can_close_others {
                            return;
                        }
                        this.chrome.menu = None;
                        let ids = this
                            .chrome
                            .docks
                            .aux_tabs
                            .iter()
                            .filter(|item| item.id != tab_id)
                            .map(|item| item.id)
                            .collect();
                        this.request_close_aux_tabs(ids, cx);
                    })),
            )
            .child(
                ui::menu_item(t, "aux-tab-close-all")
                    .child(self.t("closeAllTabs"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chrome.menu = None;
                        let ids = this
                            .chrome
                            .docks
                            .aux_tabs
                            .iter()
                            .map(|item| item.id)
                            .collect();
                        this.request_close_aux_tabs(ids, cx);
                    })),
            );

        if let Some(path) = file_path {
            let sep = || div().h(px(1.)).mx_2().my(px(4.)).bg(t.border);
            menu = menu.child(sep());
            if is_temp {
                menu = menu.child(
                    ui::menu_item(t, "aux-tab-pin")
                        .child(self.aux_label("pin"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            this.chrome.docks.pin_aux_tab(tab_id);
                            cx.notify();
                        })),
                );
            }
            let p_folder = path.clone();
            let p_copy = path.clone();
            let p_assoc = path;
            menu = menu
                .child(
                    ui::menu_item(t, "aux-tab-move")
                        .child(self.aux_label("openInWorkspace"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            this.move_aux_file_to_workspace(tab_id, cx);
                        })),
                )
                .child(sep())
                .child(
                    ui::menu_item(t, "aux-tab-reveal")
                        .child(self.t("reveal"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            cx.reveal_path(&p_folder);
                            cx.notify();
                        })),
                )
                .child(
                    ui::menu_item(t, "aux-tab-copy-path")
                        .child(self.t("copyPath"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                p_copy.to_string_lossy().to_string(),
                            ));
                            cx.notify();
                        })),
                )
                .child(
                    ui::menu_item(t, "aux-tab-associated")
                        .child(self.t("openInAssociatedApp"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            cx.open_with_system(&p_assoc);
                            cx.notify();
                        })),
                );
        }
        menu
    }

    pub(super) fn aux_resize_handle(&self, x: f32, y: f32, h: f32, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let dragging = self.chrome.docks.aux_resizing;
        let hover_color = gpui::Rgba {
            a: 0.45,
            ..t.tertiary
        };
        let drag_color = gpui::Rgba {
            a: 0.85,
            ..t.accent
        };
        let line = div()
            .w(px(if dragging { 2. } else { 1. }))
            .h_full()
            .when(dragging, |d| d.bg(drag_color))
            .when(!dragging, |d| {
                d.group_hover("aux-resize-handle", move |s| s.bg(hover_color))
            });
        div()
            .id("aux-resize-handle")
            .group("aux-resize-handle")
            .absolute()
            .left(px(x - 4.))
            .top(px(y))
            .w(px(9.))
            .h(px(h))
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .child(line)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseDownEvent, w, cx| {
                    if e.click_count == 2 {
                        let kind = this.chrome.docks.active_aux_kind();
                        this.chrome.docks.aux_widths.set(kind, None);
                        this.project.preferences.aux_widths = this.chrome.docks.aux_widths.clone();
                        this.chrome.docks.aux_resizing = false;
                        this.chrome.docks.aux_drag_width = None;
                        this.changed(cx);
                        let _ = w;
                    } else {
                        this.chrome.docks.aux_resizing = true;
                        this.chrome.docks.aux_drag_width = None;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
    }

    fn aux_empty_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let items: [(&'static str, &'static str, String); 4] = [
            ("file", "file", self.aux_label("file")),
            ("task", "robot", self.aux_label("sideTask")),
            ("terminal", "sessions", self.aux_label("terminal")),
            (
                "task-monitor",
                "grid",
                self.labels["taskMonitor"]["title"]
                    .as_str()
                    .unwrap_or("Task Monitor")
                    .to_owned(),
            ),
        ];
        let mut list = col().w_full().max_w(px(240.)).gap_1();
        for (idx, (key, icon, label)) in items.into_iter().enumerate() {
            list = list.child(
                row()
                    .id(("aux-empty-action", idx))
                    .h(px(36.))
                    .px_3()
                    .gap(px(10.))
                    .rounded(px(tokens::RADIUS_CONTROL))
                    .cursor_pointer()
                    .text_color(t.muted)
                    .hover(move |s| s.bg(t.hover).text_color(t.text))
                    .child(symbol(icon, 15.))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| match key {
                        "file" => this.open_aux_file_picker(cx),
                        "task" => this.open_aux_task_launcher(cx),
                        "terminal" => {
                            this.dock_start(0, cx);
                        }
                        _ => {
                            this.chrome.docks.open_task_monitor();
                            cx.notify();
                        }
                    })),
            );
        }
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .px_6()
            .child(list)
    }

    fn aux_tab_bar(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let docks = &self.chrome.docks;
        let active_id = docks.aux_active;
        let overflow = docks.aux_has_overflow(r.w);
        let mut strip = row()
            .id("aux-tabs-strip")
            .track_scroll(&docks.aux_scroll)
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll();
        for (idx, tab) in docks.aux_tabs.iter().enumerate() {
            let tab_id = tab.id;
            let active = active_id == Some(tab_id);
            let (title, italic) = self.aux_tab_display(tab);
            let session = match tab.content {
                AuxContent::Session(sid) => self.project.model.session(sid),
                _ => None,
            };
            let icon = match &tab.content {
                AuxContent::TaskMonitor => symbol("grid", 14.).into_any_element(),
                AuxContent::File(f) => f
                    .path
                    .as_deref()
                    .map(|p| file_icons::icon(p, false, false, t).into_any_element())
                    .unwrap_or_else(|| symbol("file", 14.).into_any_element()),
                AuxContent::Session(_) => session
                    .map(|s| agent_icon(s.agent).into_any_element())
                    .unwrap_or_else(|| symbol("sessions", 14.).into_any_element()),
            };
            let feedback = session.and_then(|s| self.session_feedback(s, cx));
            let close_btn = row()
                .id(("aux-tab-close-btn", idx))
                .size(px(20.))
                .flex_none()
                .justify_center()
                .rounded_sm()
                .text_color(t.tertiary)
                .when(!active, |d| {
                    d.invisible().group_hover("aux-tab", |s| s.visible())
                })
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .child(symbol("close", 11.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.request_close_aux_tabs(vec![tab_id], cx);
                }));
            let mut item = row()
                .id(("aux-tab", idx))
                .group("aux-tab")
                .min_w(px(AUX_TAB_MIN_WIDTH))
                .max_w(px(AUX_TAB_MAX_WIDTH))
                .h_full()
                .px_2()
                .gap(px(6.))
                .flex_none()
                .cursor_pointer()
                .border_b_2()
                .border_color(if active {
                    t.accent.into()
                } else {
                    gpui::transparent_black()
                })
                .when(active, |d| d.text_color(t.text))
                .when(!active, |d| d.text_color(t.muted))
                .hover(move |s| s.bg(t.hover))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(tokens::TEXT_LABEL))
                        .when(italic, |d| d.italic().opacity(0.75))
                        .child(title),
                );
            if let (Some(s), Some(activity)) = (session, feedback) {
                item = item.child(ui::session_status_indicator(
                    t,
                    ("aux-tab-status", idx),
                    activity,
                    self.feedback_tip(s.agent, activity, &s.session_uuid),
                ));
            }
            item = item
                .child(close_btn)
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.request_close_aux_tabs(vec![tab_id], cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.popup(
                            Popup::AuxTab(tab_id),
                            f32::from(e.position.x),
                            f32::from(e.position.y),
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        this.chrome.docks.pin_aux_tab(tab_id);
                    }
                    this.chrome.docks.activate_aux_tab(tab_id);
                    cx.notify();
                }));
            strip = strip.child(item);
        }

        let mut bar = row()
            .w_full()
            .h(px(AUX_BAR_HEIGHT))
            .flex_none()
            .border_b_1()
            .border_color(t.card_border)
            .child(strip)
            .child(
                row()
                    .flex_none()
                    .px_1()
                    .gap(px(2.))
                    .child(
                        ui::icon_button(t, "aux-add-btn", ControlSize::IconSm, symbol("plus", 14.))
                            .tooltip(tip(self.aux_label("add"), t))
                            .map(|d| {
                                self.menu_button(
                                    d,
                                    crate::shell::MenuTrigger::AuxAdd(r.y + AUX_BAR_HEIGHT + 2.),
                                    cx,
                                )
                            }),
                    )
                    .when(overflow, |d| {
                        d.child(
                            ui::icon_button(
                                t,
                                "aux-overflow-btn",
                                ControlSize::IconSm,
                                symbol("down", 12.),
                            )
                            .tooltip(tip(self.t("allTabs"), t))
                            .map(|b| {
                                self.menu_button(
                                    b,
                                    crate::shell::MenuTrigger::AuxOverflow(r.y + AUX_BAR_HEIGHT + 2.),
                                    cx,
                                )
                            }),
                        )
                    }),
            );

        if let Some(active_tab) = docks.active_aux() {
            if let AuxContent::File(file) = &active_tab.content {
                if let Some(path) = file.path.clone() {
                    let tab_id = active_tab.id;
                    let path_browser = path.clone();
                    let path_assoc = path.clone();
                    bar = bar.child(
                        row()
                            .flex_none()
                            .pr_1()
                            .gap(px(2.))
                            .when(is_html(Some(&path)), |d| {
                                d.child(
                                    ui::icon_button(
                                        t,
                                        "aux-file-browser",
                                        ControlSize::IconSm,
                                        symbol("globe", 13.),
                                    )
                                    .tooltip(tip(self.t("openInAssociatedApp"), t))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.open_with_system(&path_browser);
                                    })),
                                )
                            })
                            .child(
                                ui::icon_button(
                                    t,
                                    "aux-file-to-workspace",
                                    ControlSize::IconSm,
                                    symbol("external", 13.),
                                )
                                .tooltip(tip(self.aux_label("openInWorkspace"), t))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.move_aux_file_to_workspace(tab_id, cx);
                                })),
                            )
                            .child(
                                ui::icon_button(
                                    t,
                                    "aux-file-assoc",
                                    ControlSize::IconSm,
                                    symbol("files", 13.),
                                )
                                .tooltip(tip(self.t("openInAssociatedApp"), t))
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.open_with_system(&path_assoc);
                                })),
                            ),
                    );
                }
            }
        }

        bar.child(
            div().flex_none().pr_1().child(
                ui::icon_button(t, "close-dock-0", ControlSize::IconSm, symbol("close", 14.))
                    .tooltip(tip(self.aux_label("collapse"), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chrome.docks.toggle(0);
                        cx.notify();
                    })),
            ),
        )
    }

    pub(super) fn aux_dock_view(&self, r: Rect, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let docks = &self.chrome.docks;
        let collapse_pending = docks
            .aux_drag_width
            .is_some_and(|w| w < COLLAPSE_AUX_THRESHOLD);
        let mut panel = div()
            .id("auxiliary-dock")
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .bg(t.panel)
            .rounded_r(px(tokens::RADIUS_PANEL))
            .border_1()
            .border_color(if collapse_pending {
                t.accent
            } else {
                t.card_border
            })
            .flex()
            .flex_col()
            .overflow_hidden();

        if docks.aux_tabs.is_empty() {
            return panel.child(self.aux_empty_view(cx));
        }

        panel = panel.child(self.aux_tab_bar(r, cx));

        let Some(active) = docks.active_aux() else {
            return panel.child(self.aux_empty_view(cx));
        };

        let body = match &active.content {
            AuxContent::TaskMonitor => div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(self.task_monitor_body(true, cx)),
            AuxContent::File(tab) => {
                let inner = match &tab.preview {
                    Preview::Image(image) => div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.picture_view(tab, image, r, true, cx)),
                    Preview::Pdf(_) | Preview::Markdown(..) => div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.document_view(tab, r.w, cx)),
                    Preview::Text(text) | Preview::Office(text) => div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id(("aux-file-text", tab.id))
                                .flex_1()
                                .min_h_0()
                                .overflow_scroll()
                                .p_3()
                                .font_family(crate::style::CODE)
                                .child(text.clone()),
                        ),
                    Preview::Loading => div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.muted)
                        .child(self.t("loading")),
                    Preview::Error(msg) => div()
                        .flex_1()
                        .p_4()
                        .text_color(t.remove)
                        .child(msg.clone()),
                    _ => div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.muted)
                        .child(self.aux_label("binaryFile")),
                };
                div().flex_1().min_h_0().flex().flex_col().overflow_hidden().child(inner)
            }
            AuxContent::Session(sid) => {
                let session_id = *sid;
                if let Some(term) = self.terminal(session_id) {
                    div().flex_1().min_h_0().flex().flex_col().child(
                        crate::ui::motion::enter(
                            ("aux-terminal", session_id),
                            div()
                                .flex_1()
                                .min_h_0()
                                .p_1()
                                .overflow_hidden()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.chrome.files.focused = false;
                                        this.tools.commit_focus = false;
                                        this.chrome.docks.focus = Some(session_id);
                                        cx.notify();
                                    }),
                                )
                                .child(term.clone()),
                        ),
                    )
                } else {
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(t.muted)
                        .child(self.aux_label("sessionUnavailable"))
                }
            }
        };
        panel.child(body)
    }

    pub(super) fn dock_view(&self, i: usize, r: Rect, cx: &Context<Self>) -> gpui::AnyElement {
        if i == 0 {
            return self.aux_dock_view(r, cx).into_any_element();
        }
        let t = self.theme;
        let id = self.chrome.docks.session[i];
        let bar = self.runner_bar(r, cx);
        let mut panel = div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .bg(t.panel)
            .border_t(px(0.))
            .when(r.x > RAIL, |d| d.border_l(px(0.)))
            .border_1()
            .border_color(t.card_border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar);
        if let Some((session, term)) = id.and_then(|id| Some((id, self.terminal(id)?))) {
            panel = panel.child(crate::ui::motion::enter(
                ("runner-terminal", session),
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.chrome.files.focused = false;
                            this.tools.commit_focus = false;
                            this.chrome.docks.focus = id;
                            cx.notify();
                        }),
                    )
                    .child(term.clone()),
            ));
        } else {
            panel = panel.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .child(self.t("runnerEmpty"))
                    .child(
                        super::tools::button(
                            t,
                            ("add-dock", i),
                            self.t("commands"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.action(Command::Commands, cx);
                        })),
                    ),
            );
        }
        panel.child(
            div()
                .absolute()
                .top(px(0.))
                .h(px(5.))
                .w_full()
                .cursor(gpui::CursorStyle::ResizeUpDown)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.chrome.docks.maximized = false;
                        this.chrome.docks.resizing = true;
                        cx.stop_propagation();
                    }),
                ),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_and_restoring_dock_preserves_session() {
        let mut docks = Docks::default();
        docks.session[1] = Some(4);
        docks.focus = Some(4);
        docks.open[1] = true;
        docks.toggle(1);
        assert_eq!(docks.focus, None);
        assert_eq!(docks.sizes(1000., 720.), (0., 0.));
        docks.toggle(1);
        assert_eq!(docks.session[1], Some(4));
        docks.detach(4);
        assert_eq!(docks.session[1], None);
    }

    #[test]
    fn opening_right_dock_defaults_to_task_monitor_and_preserves_tabs() {
        let mut docks = Docks::default();
        docks.toggle(0);
        assert!(docks.open[0]);
        assert_eq!(docks.aux_tabs.len(), 1);
        assert_eq!(docks.active_aux_kind(), AuxKind::TaskMonitor);

        let term_id = docks.open_aux_session(42, AuxKind::Terminal);
        assert_eq!(docks.aux_tabs.len(), 2);
        assert_eq!(docks.active_aux_kind(), AuxKind::Terminal);
        assert_eq!(docks.focus, Some(42));
        assert!(docks.contains_session(42));

        // 折叠保留标签但释放焦点
        docks.toggle(0);
        assert!(!docks.open[0]);
        assert_eq!(docks.focus, None);
        assert_eq!(docks.aux_tabs.len(), 2);

        // 再次展开不重复创建任务监控
        docks.toggle(0);
        assert_eq!(docks.aux_tabs.len(), 2);
        assert_eq!(docks.aux_active, Some(term_id));
    }

    #[test]
    fn preview_file_tabs_replace_previous_temporary_and_pin_keeps_tab() {
        let mut docks = Docks::default();
        let make = |name: &str| Tab {
            id: 0,
            temporary: true,
            path: Some(PathBuf::from(name)),
            preview: Preview::Empty,
            session: None,
            diff: None,
        };
        let first = docks.open_aux_file_tab(make("a.rs"), true);
        let second = docks.open_aux_file_tab(make("b.rs"), true);
        assert_eq!(docks.aux_tabs.len(), 1);
        assert_eq!(docks.aux_active, Some(second));
        assert_ne!(first, second);

        docks.pin_aux_tab(second);
        let third = docks.open_aux_file_tab(make("c.rs"), true);
        assert_eq!(docks.aux_tabs.len(), 2);
        assert_eq!(docks.aux_active, Some(third));
    }

    #[test]
    fn widths_are_per_kind_and_respect_main_workspace_minimum() {
        let mut docks = Docks::default();
        docks.open_task_monitor();
        assert_eq!(default_aux_width(AuxKind::TaskMonitor, 1600.), 300.);
        assert_eq!(default_aux_width(AuxKind::File, 1600.), 608.);
        assert_eq!(docks.sizes(1600., 900.).0, 300.);

        docks.aux_widths.set(AuxKind::TaskMonitor, Some(270.));
        assert_eq!(docks.sizes(1600., 900.).0, 270.);

        let file_tab = Tab {
            id: 0,
            temporary: false,
            path: Some(PathBuf::from("README.md")),
            preview: Preview::Empty,
            session: None,
            diff: None,
        };
        docks.open_aux_file_tab(file_tab, false);
        assert_eq!(docks.sizes(1600., 900.).0, 608.);
        // 小窗口保留 60% 主工作区
        let small = docks.sizes(800., 600.).0;
        let available = 800. - RAIL - INSET;
        assert!((small - available * 0.4).abs() < 0.5);
    }

    #[test]
    fn closing_last_aux_tab_collapses_dock_and_detach_closes_session_tab() {
        let mut docks = Docks::default();
        docks.open_aux_session(9, AuxKind::Task);
        assert!(docks.open[0]);
        docks.detach(9);
        assert!(docks.aux_tabs.is_empty());
        assert!(!docks.open[0]);
        assert_eq!(docks.focus, None);
    }
}
