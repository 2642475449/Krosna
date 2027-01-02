#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../../shared/agent_paths.rs"]
mod agent_paths;
#[allow(dead_code)]
#[path = "../../shared/commands/agents.rs"]
pub(crate) mod agents;
#[allow(dead_code)]
#[path = "../../shared/antigravity_usage.rs"]
mod antigravity_usage;
#[allow(dead_code)]
#[path = "../../shared/codex_rate_limits.rs"]
mod codex_rate_limits;
#[allow(dead_code)]
#[path = "../../shared/grok_usage.rs"]
mod grok_usage;
#[allow(dead_code)]
#[path = "../../shared/qoder_config.rs"]
mod qoder_config;
#[allow(dead_code)]
#[path = "../../shared/qoder_usage.rs"]
mod qoder_usage;
#[allow(dead_code)]
#[path = "../../shared/usage_cache.rs"]
mod usage_cache;
#[allow(dead_code)]
#[path = "../../shared/usage_process.rs"]
mod usage_process;
#[allow(dead_code)]
#[path = "../../shared/usage_quota.rs"]
mod usage_quota;
#[path = "../../shared/commands/agent_runner.rs"]
pub(crate) mod agent_runner;
mod commands {
    pub(crate) use crate::agent_runner;
    pub(crate) use crate::agents;
}
mod agent_hooks;
#[allow(dead_code)]
#[path = "../../shared/commands/skill_editor.rs"]
mod skill_editor;
#[allow(dead_code)]
#[path = "../../shared/commands/skills.rs"]
mod skills;
mod agent_options;
mod agent_panel;
mod onboarding;
mod status_bar;
mod status_usage;
#[path = "../../shared/opencode_usage_core.rs"]
mod opencode_usage;
mod agent_updates;
mod claude_meter;
mod confirm;
mod database;
mod diff;
mod docks;
mod documents;
mod editor;
mod explorer;
mod file_icons;
mod branch_picker;
mod git;
mod git_log;
mod file_history;
#[allow(dead_code)]
#[path = "../../shared/hook_ingest_core.rs"]
mod hook_ingest_core;
mod hook_ingest;
mod home;
#[path = "../icons.rs"]
mod icons;
mod input;
mod instance;
mod lifecycle;
mod launch;
mod log_limit;
mod network_proxy;
mod notifications;
// 共享 PowerShell 脚本所需的会话类型，原生版不启动 Tauri 的输出服务。
mod runtime_output {
    #[allow(dead_code)]
    pub enum TerminalKind { Terminal, Runner, Agent }
}
#[path = "../../shared/powershell_integration.rs"]
mod powershell_integration;
#[allow(dead_code)]
#[path = "../../shared/path_utils.rs"]
mod path_utils;
mod persistence;
mod projects;
mod recent;
mod project_windows;
mod project_startup;
mod quick_commands;
mod quick_find;
mod quick_settings;
mod search;
mod search_index;
mod shell;
mod shells;
mod shared_settings;
mod shortcuts;
mod voice;
mod session_menu;
mod tab_menu;
mod task_monitor;
mod terminal;
mod terminal_sessions;
mod session_titles;
mod terminal_links;
#[path = "../../shared/commands/explorer_context_menu.rs"]
mod explorer_context_menu;
#[cfg(test)]
mod explorer_menu_tests;
mod tools;
mod tray;
#[path = "../../shared/commands/agent_upgrade_core.rs"]
mod upgrade_core;
use database::{Database, Project};
#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Files,
    Git,
    Sessions,
}

mod layout;
mod model;
mod style;
mod ui;
mod view;

use gpui::{
    prelude::*, px, size, Bounds, Context, FocusHandle, KeyDownEvent, TitlebarOptions, Window,
    WindowBounds, WindowOptions,
};
use layout::Handle;
use model::Preview;
use std::path::PathBuf;
use style::{Command, Theme, COMMANDS, LOCALES, THEMES};

struct Workbench {
    view_id: gpui::EntityId,
    window: gpui::WindowHandle<Self>,
    placement: Option<project_windows::Placement>,
    toasts: gpui::Entity<ui::Toasts>,
    voice: voice::Voice,
    bindings: shortcuts::Bindings,
    agent_panel: agent_panel::Panel,
    onboarding: onboarding::OnboardingState,
    runners: std::collections::HashMap<PathBuf, docks::Docks>,
    usage: database::usage::Usage,
    chart_entry: [home::ChartEntry; 2],
    chart_tips: [ui::motion::ChartTips; 2],
    copy_feedback: Option<(String, gpui::Task<()>)>,
    refreshing: bool,
    usage_checked: Option<std::time::Instant>,
    models: bool,
    model_range: database::usage::ModelRange,
    hidden_models: std::collections::BTreeSet<String>,
    chrome: shell::Chrome,
    editors: editor::Editors,
    diff: Option<diff::Diff>,
    tools: tools::Tools,
    restore_queue: std::collections::VecDeque<usize>,
    title_busy: bool,
    title_task: Option<gpui::Task<()>>,
    terminals: terminal_sessions::Registry,
    history: std::collections::HashMap<usize, terminal::recovery::Preview>,
    hook_ingest: Option<hook_ingest::HookIngestServer>,
    session_status: std::collections::HashMap<String, hook_ingest::SessionRuntimeStatus>,
    attention: std::collections::HashMap<String, database::attention::Notice>,
    task_snapshots: task_monitor::TaskSnapshotMap,
    ensured_hooks: std::collections::HashSet<model::Agent>,
    window_active: bool,
    notification_tx: async_channel::Sender<notifications::Target>,
    project: Project,
    standalone: bool,
    database: std::rc::Rc<Database>,
    panel: Panel,
    recent: Vec<PathBuf>,
    projects: projects::Switcher,
    dirty: bool,
    save_task: Option<gpui::Task<()>>,
    failure: Option<String>,
    epoch: usize,
    focus: FocusHandle,
    drag: Option<Handle>,
    hover: Option<String>,
    rows: Vec<(PathBuf, bool)>,
    listing: Option<String>,
    request: usize,
    theme: Theme,
    labels: std::sync::Arc<serde_json::Value>,
}
impl Workbench {
    fn new(root: PathBuf, database: impl Into<std::rc::Rc<Database>>, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let database = database.into();
        let loaded = database.load(&root);
        let failure = loaded.as_ref().err().cloned();
        Self::from_project(loaded.unwrap_or_else(|_| Project::new(root)), database, failure, w, cx)
    }

    fn from_project(
        project: Project,
        database: std::rc::Rc<Database>,
        failure: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build_project(project, database, failure, None, w, cx)
    }

    fn build_project(
        mut project: Project,
        database: std::rc::Rc<Database>,
        failure: Option<String>,
        source: Option<gpui::Entity<Self>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let failure = failure.or(database.apply_general(&mut project).err());
        if source.is_none() {
            project.apply_startup_preferences();
        }
        cx.observe_window_activation(w, |this, w, cx| {
            this.window_active = w.is_window_active();
            if !this.window_active {
                this.bindings.cancel();
            } else {
                lifecycle::activated(this.view_id, cx);
                this.mark_active_session_read(cx);
            }
            cx.notify();
        })
        .detach();
        let hook_ingest = project_windows::register(w, cx);
        let (notification_tx, rx) = async_channel::unbounded();
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(target) = rx.recv().await {
                if this
                    .update_in(cx, |this, w, cx| {
                        this.restore_window(w, cx);
                        this.open_notification(target, w, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut onboarding = onboarding::OnboardingState::default();
        if source.is_none() {
            let completed = database.onboarding_completed().unwrap_or(true);
            onboarding.hydrate(completed);
        } else {
            onboarding.hydrate(true);
        }
        let mut this = Self {
            view_id: cx.entity_id(),
            window: w.window_handle().downcast().expect("workbench window"),
            placement: project_windows::Placement::capture(w, cx),
            notification_tx,
            toasts: cx.new(|_| ui::Toasts::default()),
            voice: voice::Voice::new(&database, Theme::load(project.palette), cx),
            bindings: shortcuts::Bindings::load(&database).unwrap_or_else(|e| {
                eprintln!("shortcut settings: {e}");
                Default::default()
            }),
            agent_panel: agent_panel::Panel::load(&database),
            onboarding,
            usage: Default::default(),
            chart_entry: Default::default(),
            chart_tips: Default::default(),
            copy_feedback: None,
            refreshing: false,
            usage_checked: None,
            models: false,
            model_range: Default::default(),
            hidden_models: Default::default(),
            chrome: Default::default(),
            editors: Default::default(),
            diff: None,
            tools: tools::Tools::new(Theme::load(project.palette), cx),
            theme: Theme::load(project.palette),
            labels: style::locale(project.language),
            project,
            standalone: false,
            restore_queue: Default::default(),
            title_busy: false,
            title_task: None,
            terminals: Default::default(),
            history: Default::default(),
            hook_ingest,
            session_status: Default::default(),
            attention: Default::default(),
            task_snapshots: Default::default(),
            ensured_hooks: Default::default(),
            window_active: w.is_window_active(),
            database,
            panel: Panel::Files,
            recent: vec![],
            projects: Default::default(),
            dirty: false,
            save_task: None,
            failure,
            epoch: 0,
            runners: Default::default(),
            focus,
            hover: None,
            drag: None,
            rows: vec![],
            listing: None,
            request: 0,
        };
        let entity = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            entity
                .update(cx, |this, cx| {
                    if lifecycle::exiting(cx)
                        || project_windows::opening(cx)
                        || this.editors.exit.is_some()
                        || this.chrome.confirm.is_some()
                        || this.chrome.project_open.is_some()
                    {
                        return false;
                    }
                    this.confirm_quit(w, cx)
                })
                .unwrap_or(true)
        });
        w.observe_window_appearance(|w, _| w.refresh()).detach();
        if this.window_active {
            lifecycle::activated(this.view_id, cx);
        }
        if let Some(source) = source {
            this.take_background(source, cx);
            this.hydrate_moved(cx);
        } else {
            this.hydrate(cx);
        }
        this.watch_usage(w, cx);
        this
    }

    fn t(&self, key: &str) -> String {
        self.labels[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                eprintln!("Missing native translation: {key}");
                style::locale(1)[key].as_str().unwrap_or(key).to_owned()
            })
    }
    fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !path.starts_with(&self.project.root) {
            return;
        }
        if self.project.dir != path {
            self.project.dir = path.clone();
            self.changed(cx);
        }
        self.chrome.expanded.extend(
            path.ancestors()
                .take_while(|p| *p != self.project.root)
                .map(PathBuf::from),
        );
        self.watch_files(cx);
        let expanded = self.chrome.expanded.clone();
        let hidden = self.project.preferences.hidden;
        let reveal = self.chrome.reveal.take();
        self.listing = Some(String::new());
        self.request += 1;
        let request = self.request;
        let root = self.project.root.clone();
        let task = cx.background_spawn(async move {
            let (rows, ignored) = model::tree_listing(&root, &expanded, hidden, reveal.as_deref())?;
            Ok::<_, std::io::Error>((rows, ignored, reveal))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                match result {
                    Ok((rows, ignored, reveal)) => {
                        this.chrome.ignored = ignored;
                        if let Some(path) = reveal {
                            if let Some(i) = rows.iter().position(|(p, _)| p == &path) {
                                this.chrome
                                    .tree_scroll
                                    .scroll_to_item(i, gpui::ScrollStrategy::Center);
                            }
                        }
                        let visible: std::collections::HashSet<_> =
                            rows.iter().map(|r| &r.0).collect();
                        this.chrome.files.selected.retain(|p| visible.contains(p));
                        this.rows = rows;
                        this.listing = None;
                    }
                    Err(e) => this.listing = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.show_file(path, false, cx);
    }
    pub(crate) fn open_standalone_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.file(path, cx);
        self.update_project_title(cx);
    }
    fn show_file(&mut self, path: PathBuf, temporary: bool, cx: &mut Context<Self>) {
        self.chrome.files.pending = None;
        self.chrome.docks.focus = None;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        self.tools.page = None;
        let load = if temporary {
            self.project.model.preview_file(path.clone())
        } else {
            self.project.model.open(Some(path.clone()))
        };
        if load {
            self.watch_files(cx);
            self.load_file(path.clone(), cx);
        }
        self.record_recent_file(&path);
        self.changed(cx);
    }
    fn load_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // 连续保存可能产生多个并发读取，只接收最后一次请求的快照。
        let ticket = std::sync::Arc::new(());
        self.chrome
            .files
            .loading
            .insert(path.clone(), ticket.clone());
        let source = path.clone();
        let root = self.editor_file_root(&path);
        let epoch = self.epoch;
        let markdown_source = self.project.preferences.display.markdown_source;
        let task = cx.background_spawn(async move { documents::load(&root, &source, 0, markdown_source) });
        cx.spawn(async move |this, cx| {
            let preview = task.await.unwrap_or_else(|e| Preview::Error(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                if !this
                    .chrome
                    .files
                    .loading
                    .get(&path)
                    .is_some_and(|current| std::sync::Arc::ptr_eq(current, &ticket))
                {
                    return;
                }
                this.chrome.files.loading.remove(&path);
                for tab in this
                    .project
                    .model
                    .panes
                    .iter_mut()
                    .flat_map(|p| &mut p.tabs)
                {
                    if tab.path.as_ref() == Some(&path) {
                        let mut next = preview.clone();
                        if let (Preview::Image(old), Preview::Image(new)) = (&tab.preview, &mut next) {
                            new.retain_view(old);
                        }
                        if let Preview::Markdown(_, blocks, _) = &next {
                            let state = this.tools.markdown.entry(tab.id).or_default();
                            if this.tools.markdown_anchor.get_mut().as_ref().is_some_and(|(target, _)| target == &path) {
                                if let Some((_, anchor)) = this.tools.markdown_anchor.get_mut().take() {
                                    state.restore_anchor(blocks, &anchor);
                                }
                            } else if let Some(line) = this.project.model.markdown_locations.get(&path) {
                                state.restore_location(blocks, *line);
                            }
                        }
                        tab.preview = next;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn action(&mut self, cmd: Command, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        self.tools.commit_focus = false;
        self.tools.inline_diff = false;
        self.chrome.docks.focus = None;
        self.drag = None;
        if cmd == Command::Commands {
            self.show_commands(cx);
            return;
        }
        if tools::PAGES.contains(&cmd) {
            self.open_page(cmd, cx);
            return;
        }
        self.tools.page = None;
        let m = &mut self.project.model;
        let id = m.active;
        match cmd {
            Command::Git | Command::Search | Command::Settings | Command::Commands => {
                unreachable!()
            }
            Command::NewTerminal => {
                let agent = self
                    .agent_panel
                    .default_agent()
                    .unwrap_or(self.project.preferences.agent);
                let cwd = if matches!(agent, model::Agent::Cmd | model::Agent::PowerShell) {
                    self.project.dir.clone()
                } else {
                    self.project.root.clone()
                };
                let id = m.create_session(agent, cwd);
                self.launch_new(id, cx);
            }
            Command::OpenProject => {
                self.pick(cx);
                return;
            }
            Command::Projects => {
                self.popup(shell::Popup::Projects, 108., layout::TITLE, cx);
                return;
            }
            Command::Sessions => {
                self.open_launcher(cx);
                return;
            }
            Command::New => {
                m.open(None);
            }
            Command::Close => {
                let index = m.pane(id).selected;
                self.close_tab(id, index, cx);
                return;
            }
            Command::Next => {
                let p = m.pane(id);
                let next = (p.selected + 1) % p.tabs.len();
                m.select(id, next);
                if let Some(path) = m.pane(id).tabs.get(next).and_then(|t| t.path.clone()) {
                    self.record_recent_file(&path);
                }
            }
            Command::Pane => {
                let i = m.panes.iter().position(|p| p.id == id).expect("active");
                m.active = m.panes[(i + 1) % m.panes.len()].id;
            }
            Command::Sidebar => m.sidebar = !m.sidebar,
            Command::Split(axis) => {
                let old = m.active;
                m.split(axis);
                if old != m.active {
                    // 一个 PTY 只能拥有一个可见网格和一套尺寸。
                    if let Some(p) = m.panes.last_mut() {
                        p.tabs[0].session = None;
                    }
                }
            }
            Command::Theme => {
                self.project.preferences.follow_system = false;
                self.project.palette = (self.project.palette + 1) % THEMES.len();
            }
            Command::Language => {
                self.project.language = (self.project.language + 1) % LOCALES.len();
            }
            Command::Reset => {
                m.width = 248.;
                m.tree.reset();
            }
        }
        if matches!(cmd, Command::Theme | Command::Language) {
            self.update_theme(cx);
            return;
        }
        self.changed(cx);
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if e.keystroke.key == "escape" && (cx.stop_active_drag(w) || self.cancel_tree_drag(cx)) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.onboarding.open {
            if e.keystroke.key == "escape" {
                self.skip_onboarding(cx);
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.chrome.close_dialog.is_some() {
            if e.keystroke.key == "escape" {
                self.chrome.close_dialog = None;
                cx.notify();
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.voice.busy && e.keystroke.key=="escape" {self.stop_voice(true,cx);cx.stop_propagation();return;}
        if self.chrome.confirm.is_some() {
            if let Some(copy) = self
                .chrome
                .confirm
                .as_ref()
                .and_then(|d| d.copy.as_ref())
            {
                if copy.is_composing(cx) {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "escape" => {
                        self.resolve_confirm(None, w, cx);
                        cx.stop_propagation();
                        w.prevent_default();
                    }
                    "enter" if e.is_held => {
                        cx.stop_propagation();
                        w.prevent_default();
                    }
                    "enter" => {
                        self.resolve_confirm(Some(0), w, cx);
                        cx.stop_propagation();
                        w.prevent_default();
                    }
                    _ => {}
                }
                return;
            }
            match e.keystroke.key.as_str() {
                "escape" => {
                    self.resolve_confirm(None, w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
                "enter" if e.is_held || (self.chrome.links.question.is_some() && e.keystroke.modifiers.control) => {
                    cx.stop_propagation();
                    w.prevent_default();
                }
                "enter" => {
                    let default = self.chrome.confirm.as_ref().map(|d| d.default_action);
                    self.resolve_confirm(default, w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
                _ => {}
            }
            return;
        }
        if self.tools.remote_form.is_some() {
            if self.remote_key(&e.keystroke.key, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.chrome.project_open.is_some() {
            let k = &e.keystroke;
            if !k.modifiers.control && !k.modifiers.alt && !k.modifiers.platform {
                self.open_key(&k.key, cx);
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.chrome.links.question.is_some() {
            self.question_key(e, w, cx);
            return;
        }
        if matches!(self.chrome.menu, Some((shell::Popup::Branches { .. }, ..))) {
            self.branch_picker_key(e, w, cx);
            return;
        }
        if self.terminal_context_key(e, w, cx) {
            return;
        }
        if self.shortcut_key(e, w, cx) { return; }
        if self.link_key(e, cx) {
            return;
        }
        if self.chrome.commands.popup.is_some() {
            self.command_key(e, w, cx);
            return;
        }
        let k = &e.keystroke;
        if let Some(form) = &self.chrome.project_form {
            if !form.busy
                && !form.composing(cx)
                && matches!(k.key.as_str(), "escape" | "enter")
            {
                if k.key == "escape" {
                    self.chrome.project_form = None;
                    cx.notify();
                } else {
                    self.submit_project(cx);
                }
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.chrome.launch.is_some() {
            if self.launcher_key(k, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.chrome.quick.is_some() {
            if self.quick_key(&k.key, k.modifiers.shift, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if let Some((shell::Popup::Prefs(menu), ..)) = self.chrome.menu {
            self.quick_settings_key(menu, &k.key, w, cx);
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if k.key == "escape"
            && self.chrome.menu.is_none()
            && !w.has_active_prompt()
            && self.dismiss_meter(cx)
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.tools.page.is_none() && self.chrome.menu.is_none() && !w.has_active_prompt() {
            if self.focus.is_focused(w) && !self.chrome.files.focused
                && e.keystroke.key == "f" && e.keystroke.modifiers.control
                && !e.keystroke.modifiers.alt && !e.keystroke.modifiers.shift
            {
                let model = &self.project.model;
                let tab = model.pane(model.active).tab();
                if matches!(tab.preview, Preview::Markdown(..)) {
                    self.markdown_toggle_search(tab.id,w,cx);
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
            }
            if self.focus.is_focused(w) && !self.chrome.files.focused && self.markdown_key(e, cx) {
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if self.history_key(k, w, cx) || self.git_log_key(k, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if self.explorer_key(k, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
                cx.notify();
                return;
            }
            if self.tools.commit_focus {
                if self.commit_input().read(cx).composing() {
                    return;
                }
                if k.key == "escape" {
                    self.tools.commit_focus = false;
                    cx.notify()
                } else if k.modifiers.control && k.key == "enter" {
                    self.sidebar_commit(w, cx)
                } else {
                    return;
                }
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if self.tools.inline_diff && k.key == "escape"
            {
                self.tools.inline_diff = false;
                cx.stop_propagation();
                w.prevent_default();
                cx.notify();
                return;
            }
        }
        if !self.tools.inline_diff
            && self.tools.page.is_none()
            && k.key == "f2"
            && self.active_terminal().is_none()
        {
            let m = &self.project.model;
            let tab = m.pane(m.active).tab();
            if matches!(
                tab.preview,
                Preview::NativeText | Preview::Text(_) | Preview::Markdown(..)
            ) {
                if let Some(path) = tab.path.clone() {
                    self.edit(path, 1, w, cx);
                }
            }
            return;
        }
        if let Some((kind, ..)) = self.chrome.menu {
            if !w.has_active_prompt() {
                if matches!(kind, shell::Popup::Session(_) | shell::Popup::Tab(..) | shell::Popup::File | shell::Popup::GitFile | shell::Popup::GitMore | shell::Popup::GitActions | shell::Popup::AuxTab(_)) {
                    self.context_menu_key(kind, k, w, cx);
                } else if kind == shell::Popup::AuxOverflow {
                    self.aux_overflow_key(k, cx);
                } else if kind == shell::Popup::Projects {
                    self.project_menu_key(&k.key, cx);
                } else if k.key == "escape" {
                    self.chrome.menu = None;
                    cx.notify();
                }
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
        }
        if self.tools.page.is_some() && !w.has_active_prompt() {
            if self.page_key(e, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self
            .active_terminal()
            .is_some_and(|t| gpui::Focusable::focus_handle(t, cx).is_focused(w))
        {
            if k.modifiers.control && !k.modifiers.alt && (k.modifiers.shift || k.key == "tab") {
                if let Some(&(cmd, _, _, _)) = COMMANDS.iter().find(|item| item.2 == k.key && item.0 != Command::Search && shortcuts::legacy(item.0)) {
                    self.action(cmd, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }
            return;
        }
        if k.key == "escape" {
            self.drag = None;

            cx.notify();
            return;
        }
        if k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && !k.modifiers.platform {
            if let Some(&(cmd, _, _, _)) = COMMANDS.iter().find(|item| item.2 == k.key && shortcuts::legacy(item.0)) {
                self.action(cmd, cx);
                cx.stop_propagation();
            }
        }
    }
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let smoke = first.as_deref() == Some(std::ffi::OsStr::new("--smoke"));
    let demo = first.as_deref() == Some(std::ffi::OsStr::new("--terminal-preview"));
    let temporary = demo || smoke || first.as_deref() == Some(std::ffi::OsStr::new("--temporary"));
    let requested = if temporary { args.next() } else { first }.map(PathBuf::from);
    let instance = if temporary {
        None
    } else {
        let Some(primary) = instance::acquire(requested.as_deref())? else { return Ok(()); };
        Some(primary)
    };
    let database = if temporary {
        rusqlite::Connection::open_in_memory()
            .map_err(|e| e.to_string())
            .and_then(Database::connect)
    } else {
        Database::open()
    }
    .map_err(std::io::Error::other)?;
    let standalone_file = if !temporary {
        requested
            .as_deref()
            .and_then(|p| dunce::canonicalize(p).ok())
            .filter(|p| p.is_file())
    } else {
        None
    };
    let root = if let Some(file) = &standalone_file {
        file.parent().map(std::path::Path::to_path_buf)
    } else {
        project_startup::resolve(&database, requested, temporary)?
    };
    let mut initial_files = Vec::new();
    if let Some(root) = root.as_ref().filter(|_| temporary && !demo && !smoke) {
        for file in args {
            let path = model::inside(root, &root.join(file))?;
            if path.is_file() {
                initial_files.push(path)
            }
        }
    }
    gpui_platform::application().run(move |cx| {
        cx.on_window_closed(|cx, closed_id| {
            let overlay = cx
                .try_global::<voice::VoiceOverlaySlot>()
                .and_then(|s| s.0);
            if let Some(handle) = overlay {
                if handle.window_id() == closed_id {
                    cx.set_global(voice::VoiceOverlaySlot(None));
                } else if cx
                    .windows()
                    .iter()
                    .all(|w| w.window_id() == handle.window_id())
                {
                    let _ = handle.update(cx, |_, w, _| w.remove_window());
                    cx.set_global(voice::VoiceOverlaySlot(None));
                    cx.quit();
                    return;
                }
            }
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let Some(root) = root else {
            project_startup::launch(database, instance, cx);
            return;
        };
        let options = if standalone_file.is_some() {
            project_windows::standalone_options(cx)
        } else {
            project_windows::options(&root, &database, smoke, cx)
        };
        let task = cx.open_window(
            options,
            move |w, cx| {
                cx.new(move |cx| {
                    let mut this = if standalone_file.is_some() {
                        Workbench::from_project(Project::new(root), database.into(), None, w, cx)
                    } else {
                        Workbench::new(root, database, w, cx)
                    };
                    if let Some(file) = standalone_file {
                        // 独立单文件窗口不载入/写入父目录项目历史，也不展示侧栏和首次引导。
                        this.standalone = true;
                        this.onboarding.hydrate(true);
                        this.project.model.sidebar = false;
                        this.open_standalone_file(file, cx);
                    } else if !initial_files.is_empty() {
                        // 指定文件的临时预览直接进入编辑器，不影响正式库的首次引导。
                        this.onboarding.hydrate(true);
                        this.project.model.sidebar = false;
                        for path in initial_files {
                            this.file(path, cx);
                        }
                    }
                    if demo {
                        this.project.model.sidebar = false;
                        this.action(Command::NewTerminal, cx);
                    }
                    if smoke {
                        // 临时库的首次引导会拦截快捷命令和语音测试的键鼠事件。
                        if std::env::var_os("KROSNA_SMOKE_PROJECT_MENU").is_some()
                            || std::env::var_os("KROSNA_SMOKE_IMPORT").is_some()
                            || std::env::var_os("KROSNA_SMOKE_COMMANDS").is_some()
                            || std::env::var_os("KROSNA_SMOKE_VOICE").is_some()
                        {
                            this.onboarding.hydrate(true);
                        }
                        smoke::run(w, cx.entity());
                    }
                    this
                })
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = task.await {
                eprintln!("{e}");
                std::process::exit(1)
            }
            if let Some(primary) = instance {
                cx.update(|cx|primary.listen(cx));
            }
        })
        .detach();
        if !smoke {
            cx.activate(true);
        }
    });
    claude_meter::cleanup();
    Ok(())
}

mod smoke;
