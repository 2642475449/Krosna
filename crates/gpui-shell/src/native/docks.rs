use super::{
    confirm::ConfirmTone,
    file_icons,
    layout::*,
    model::{self, Preview, Tab},
    shell::{session_icon, symbol, tip, Popup},
    style::Command,
    ui::{self, col, row, tokens, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, MouseButton, ScrollHandle};
use std::path::{Path, PathBuf};

pub(crate) const DEFAULT_AUX_MONITOR_WIDTH: f32 = 300.;
pub(crate) const MIN_AUX_WIDTH: f32 = 220.;
pub(crate) const MAX_AUX_WIDTH: f32 = 880.;
pub(crate) const COLLAPSE_AUX_THRESHOLD: f32 = 140.;
const MIN_MAIN_WIDTH: f32 = 480.;
const AUX_TAB_MIN_WIDTH: f32 = 96.;
const AUX_TAB_MAX_WIDTH: f32 = 180.;
const AUX_BAR_HEIGHT: f32 = 36.;
pub(crate) const AUX_FILE_ACTIONS_WIDTH: f32 = 98.;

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

type AuxGroups = Vec<Vec<(&'static str, &'static str)>>;

fn aux_groups(file: bool, temporary: bool) -> AuxGroups {
    let mut groups = vec![vec![
        ("aux-tab-close", "closeTab"),
        ("aux-tab-close-others", "closeOtherTabs"),
        ("aux-tab-close-all", "closeAllTabs"),
    ]];
    if file {
        let mut actions = Vec::new();
        if temporary {
            actions.push(("aux-tab-pin", "pin"));
        }
        actions.push(("aux-tab-move", "openInWorkspace"));
        groups.push(actions);
        groups.push(vec![
            ("aux-tab-reveal", "reveal"),
            ("aux-tab-copy-path", "copyPath"),
            ("aux-tab-associated", "openInAssociatedApp"),
        ]);
    }
    groups
}

const DIVIDER_MARGIN: f32 = 4.;
const DIVIDER_LINE: f32 = 1.;

fn aux_height(groups: &AuxGroups) -> f32 {
    crate::shell::MENU_CHROME_VERTICAL
        + groups.iter().map(Vec::len).sum::<usize>() as f32 * ui::tokens::MENU_ITEM_H
        + groups.len().saturating_sub(1) as f32 * (DIVIDER_LINE + 2. * DIVIDER_MARGIN)
}

#[test]
fn aux_geometry_and_navigation() {
    for (file, temporary, height) in [
        (false, false, 103.),
        (true, false, 245.),
        (true, true, 276.),
    ] {
        let groups = aux_groups(file, temporary);
        assert_eq!(aux_height(&groups), height);
        let keys = crate::shell::group_keys(groups, |k| k != "aux-tab-close-others");
        assert_eq!(keys[1], None);
        if file {
            assert_eq!(keys[3], None);
            assert_eq!(keys.last(), Some(&Some("aux-tab-associated")));
        }
    }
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

#[derive(Default)]
pub(super) struct Docks {
    pub monitor_filter: Option<crate::task_monitor::Filter>,
    pub jobs: Vec<super::quick_commands::Job>,
    pub serial: usize,
    pub resizing: bool,
    pub height: Option<f32>,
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
            self.height
                .unwrap_or(260.)
                .clamp(120., (h - 220.).clamp(120., 650.))
        } else {
            0.
        };
        (right, bottom)
    }

    pub fn aux_has_overflow(&self, dock_width: f32) -> bool {
        if self.aux_tabs.len() <= 1 {
            return false;
        }
        // 右侧预留 `+` 与溢出按钮的空间。
        let actions_w = match self.active_aux().map(|t| &t.content) {
            Some(AuxContent::File(tab)) if is_html(tab.path.as_deref()) => 130.,
            Some(AuxContent::File(tab)) if matches!(tab.preview, Preview::Word(_)) => AUX_FILE_ACTIONS_WIDTH + 280.,
            Some(AuxContent::File(_)) => AUX_FILE_ACTIONS_WIDTH,
            _ => 62.,
        };
        let available = (dock_width - actions_w).max(0.);
        self.aux_tabs.len() as f32 * AUX_TAB_MIN_WIDTH > available + 1.
    }
}

pub(super) fn is_html(path: Option<&Path>) -> bool {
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
    pub(super) fn browser_button(
        &self,
        id: impl Into<gpui::ElementId>,
        path: &Path,
        size: ControlSize,
    ) -> gpui::Stateful<Div> {
        let path = path.to_owned();
        ui::icon_button(self.theme, id, size, symbol("globe", 15.))
            .flex_none()
            .tooltip(tip(self.t("openInBrowser"), self.theme))
            .on_click(move |_, _, cx| cx.open_with_system(&path))
    }

    pub(crate) fn aux_label(&self, key: &str) -> String {
        self.labels["auxiliaryDock"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }

    pub(crate) fn dock_start(&mut self, i: usize, cx: &mut Context<Self>) -> usize {
        let shell_id = self.project.preferences.display.shell_id();
        let id = self
            .project
            .model
            .register_session(self.project.preferences.display.shell(), self.project.root.clone());
        if let Some(s) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
            s.shell_id = Some(shell_id);
        }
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
            crate::documents::load_side(&root, &load_path, markdown_source)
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

    pub(super) fn aux_overflow_key(&mut self, k: &gpui::Keystroke, cx: &mut Context<Self>) {
        let tabs = &self.chrome.docks.aux_tabs;
        if k.key == "escape" || tabs.is_empty() {
            self.chrome.menu = None;
            cx.notify();
            return;
        }
        let current = self.chrome.aux_menu_tab.or(self.chrome.docks.aux_active);
        let index = tabs.iter().position(|tab| Some(tab.id) == current);
        let count = tabs.len();
        let next = match k.key.as_str() {
            "home" => 0,
            "end" => count - 1,
            "up" | "down" | "tab" => {
                let back = k.key == "up" || (k.key == "tab" && k.modifiers.shift);
                if back {
                    (index.unwrap_or(0) + count - 1) % count
                } else {
                    index.map_or(0, |i| (i + 1) % count)
                }
            }
            "enter" => {
                if let Some(i) = index {
                    self.chrome.docks.activate_aux_tab(tabs[i].id);
                }
                self.chrome.menu = None;
                cx.notify();
                return;
            }
            _ => return,
        };
        self.chrome.aux_menu_tab = Some(tabs[next].id);
        self.chrome.menu_scroll.scroll_to_item(next);
        cx.notify();
    }

    pub(crate) fn aux_overflow_menu(
        &self,
        mut menu: gpui::Stateful<Div>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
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
                    .map(|s| session_icon(s))
                    .unwrap_or_else(|| symbol("sessions", 14.).into_any_element()),
            };
            menu = menu.child(
                ui::menu_item(t, ("aux-overflow-item", i))
                    .when(
                        self.chrome.aux_menu_tab.or(self.chrome.docks.aux_active) == Some(tab_id),
                        |d| d.bg(t.active),
                    )
                    .when(active, |d| {
                        d.text_color(t.accent)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .tooltip(tip(
                        match &tab.content {
                            AuxContent::File(f) => f
                                .path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| title.clone()),
                            _ => title.clone(),
                        },
                        t,
                    ))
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

    fn aux_groups_for(&self, id: usize) -> AuxGroups {
        self.chrome
            .docks
            .aux_tabs
            .iter()
            .find(|tab| tab.id == id)
            .map(|tab| {
                aux_groups(
                    matches!(&tab.content, AuxContent::File(f) if f.path.is_some()),
                    tab.temporary,
                )
            })
            .unwrap_or_default()
    }

    fn aux_enabled(&self, key: &str) -> bool {
        key != "aux-tab-close-others" || self.chrome.docks.aux_tabs.len() > 1
    }

    pub(super) fn aux_keys(&self, id: usize) -> Vec<Option<&'static str>> {
        crate::shell::group_keys(self.aux_groups_for(id), |key| self.aux_enabled(key))
    }

    pub(crate) fn aux_tab_menu_height(&self, id: usize) -> f32 {
        aux_height(&self.aux_groups_for(id))
    }

    pub(super) fn aux_tab_action(&mut self, id: usize, key: &'static str, cx: &mut Context<Self>) {
        if !matches!(self.chrome.menu, Some((Popup::AuxTab(current), ..)) if current == id) {
            return;
        }
        let keys = self.aux_keys(id);
        if !keys.is_empty() && !keys.contains(&Some(key)) {
            return;
        }
        self.chrome.menu = None;
        cx.notify();
        let tabs = &self.chrome.docks.aux_tabs;
        let Some(tab) = tabs.iter().find(|tab| tab.id == id) else {
            return;
        };
        match key {
            "aux-tab-close" => self.request_close_aux_tabs(vec![id], cx),
            "aux-tab-close-others" | "aux-tab-close-all" => {
                let ids = tabs
                    .iter()
                    .filter(|t| key == "aux-tab-close-all" || t.id != id)
                    .map(|t| t.id)
                    .collect();
                self.request_close_aux_tabs(ids, cx);
            }
            "aux-tab-pin" => {
                self.chrome.docks.pin_aux_tab(id);
            }
            "aux-tab-move" => self.move_aux_file_to_workspace(id, cx),
            _ => {
                let AuxContent::File(file) = &tab.content else {
                    return;
                };
                let Some(path) = &file.path else { return };
                match key {
                    "aux-tab-reveal" => cx.reveal_path(path),
                    "aux-tab-copy-path" => self.copy_path(path, cx),
                    "aux-tab-associated" => cx.open_with_system(path),
                    _ => {}
                }
            }
        }
    }

    pub(crate) fn aux_tab_menu(
        &self,
        mut menu: gpui::Stateful<Div>,
        id: usize,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        for (index, group) in self.aux_groups_for(id).into_iter().enumerate() {
            if index != 0 {
                menu = menu.child(
                    div()
                        .flex_shrink_0()
                        .h(px(DIVIDER_LINE))
                        .mx_2()
                        .my(px(DIVIDER_MARGIN))
                        .bg(t.border),
                );
            }
            for (key, label) in group {
                let enabled = self.aux_enabled(key);
                let text = match label {
                    "pin" | "openInWorkspace" => self.aux_label(label),
                    _ => self.t(label),
                };
                menu = menu.child(
                    ui::menu_item_with_disabled(t, key, !enabled)
                        .flex_shrink_0()
                        .child(text)
                        .when(enabled && self.chrome.menu_key == Some(key), |d| {
                            d.bg(t.hover)
                        })
                        .when(enabled, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.aux_tab_action(id, key, cx);
                            }))
                        }),
                );
            }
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
                    .map(|s| session_icon(s))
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
                    let path_assoc = path.clone();
                    bar = bar.child(
                        row()
                            .flex_none()
                            .pr_1()
                            .gap(px(2.))
                            .when(is_html(Some(&path)), |d| {
                                d.child(self.browser_button("aux-file-browser", &path, ControlSize::IconSm))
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

        bar
    }

    pub(super) fn aux_dock_view(&self, r: Rect, window: &mut gpui::Window, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let docks = &self.chrome.docks;
        let collapse_pending = docks
            .aux_drag_width
            .is_some_and(|w| w < COLLAPSE_AUX_THRESHOLD);
        let panel = div()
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

        let mut bar = self.aux_tab_bar(r, cx);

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
                    Preview::Word(document) => {
                        let (actions, body) = document.view(tab.id, r.w, true, self, window, cx);
                        bar = bar.child(actions);
                        div().flex_1().min_h_0().overflow_hidden().child(body)
                    }
                    Preview::Pdf(_) | Preview::Spreadsheet(_) | Preview::Slides(_) | Preview::Media(_) | Preview::Markdown(..) => div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(self.document_view(tab, r, cx)),
                    Preview::Text(text) | Preview::Office(text, _) => div()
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
        panel.child(bar).child(body)
    }

    pub(super) fn dock_view(&self, i: usize, r: Rect, window: &mut gpui::Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        if i == 0 {
            return self.aux_dock_view(r, window, cx).into_any_element();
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
    fn browser_action_only_for_html_paths() {
        assert!(is_html(Some(Path::new("index.html"))));
        assert!(is_html(Some(Path::new("test page.HTM"))));
        assert!(!is_html(Some(Path::new("index.html.txt"))));
        assert!(!is_html(None));
    }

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

#[test]
fn monitor_overflow_has_localized_menu() {
    let mut docks = Docks::default();
    let monitor = docks.open_task_monitor();
    docks.open_aux_session(41, AuxKind::Terminal);
    docks.open_aux_session(42, AuxKind::Terminal);
    docks.activate_aux_tab(monitor);
    assert!(docks.aux_has_overflow(docks.sizes(1600., 900.).0));
    for i in 0..crate::style::LOCALES.len() {
        assert!(crate::style::locale(i)["allTabs"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
    }
}
