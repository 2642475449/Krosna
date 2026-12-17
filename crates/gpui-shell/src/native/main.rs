#[allow(dead_code)]
#[path = "../../../../src-tauri/src/agent_paths.rs"]
mod agent_paths;
mod database;
mod docks;
mod documents;
mod editor;
mod file_icons;
mod git;
mod home;
#[path = "../icons.rs"]
mod icons;
mod input;
mod launch;
#[allow(dead_code)]
#[path = "../../../../src-tauri/src/path_utils.rs"]
mod path_utils;
mod persistence;
mod projects;
mod quick_find;
mod search;
mod shell;
mod terminal;
mod terminal_sessions;
mod tools;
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
    usage: database::usage::Usage,
    refreshing: bool,
    usage_checked: Option<std::time::Instant>,
    models: bool,
    chrome: shell::Chrome,
    editor: Option<editor::Editor>,
    tools: tools::Tools,
    terminals: terminal_sessions::Registry,
    project: Project,
    database: Database,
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
    labels: serde_json::Value,
}
impl Workbench {
    fn new(root: PathBuf, database: Database, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let project = database.load(&root);
        let failure = project.as_ref().err().cloned();
        let project = project.unwrap_or_else(|_| Project::new(root));
        let mut this = Self {
            usage: Default::default(),
            refreshing: false,
            usage_checked: None,
            models: false,
            chrome: Default::default(),
            editor: None,
            tools: tools::Tools::new(Theme::load(project.palette), cx),
            theme: Theme::load(project.palette),
            labels: style::locale(project.language),
            project,
            terminals: Default::default(),
            database,
            panel: Panel::Files,
            recent: vec![],
            projects: Default::default(),
            dirty: false,
            save_task: None,
            failure,
            epoch: 0,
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
                    if let Some(editor) = &mut this.editor {
                        editor.quit = true;
                        this.close_editor(cx);
                        if this.editor.is_some() {
                            return false;
                        }
                    }
                    let notified = this.failure.is_some();
                    if !this.flush() && !notified {
                        cx.notify();
                        return false;
                    }
                    this.confirm_quit(w, cx)
                })
                .unwrap_or(true)
        });
        this.hydrate(cx);
        this.watch_usage(w, cx);
        this
    }
    fn t(&self, key: &str) -> String {
        self.labels[key].as_str().expect("translation").to_owned()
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
        let expanded = self.chrome.expanded.clone();
        let hidden = self.project.preferences.hidden;
        self.listing = Some(String::new());
        self.request += 1;
        let request = self.request;
        let root = self.project.root.clone();
        let task = cx.background_spawn(async move { model::tree_rows(&root, &expanded, hidden) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.request != request {
                    return;
                }
                match result {
                    Ok(rows) => {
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
        self.chrome.docks.focus = None;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        self.tools.page = None;
        if self.project.model.open(Some(path.clone())) {
            self.load_file(path, cx);
        }
        self.changed(cx);
    }
    fn load_file(&self, path: PathBuf, cx: &mut Context<Self>) {
        let source = path.clone();
        let root = self.project.root.clone();
        let epoch = self.epoch;
        let task =
            cx.background_spawn(async move { documents::load(&model::inside(&root, &source)?, 0) });
        cx.spawn(async move |this, cx| {
            let preview = task.await.unwrap_or_else(|e| Preview::Error(e.to_string()));
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                for tab in this
                    .project
                    .model
                    .panes
                    .iter_mut()
                    .flat_map(|p| &mut p.tabs)
                {
                    if tab.path.as_ref() == Some(&path) && matches!(tab.preview, Preview::Loading) {
                        tab.preview = preview.clone();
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
                let agent = self.project.preferences.agent;
                let cwd = if matches!(agent, model::Agent::Cmd | model::Agent::PowerShell) {
                    self.project.dir.clone()
                } else {
                    self.project.root.clone()
                };
                let id = m.create_session(agent, cwd);
                self.launch(id, cx);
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
            Command::Close => m.close(id, m.pane(id).selected),
            Command::Next => {
                let p = m.pane(id);
                m.select(id, (p.selected + 1) % p.tabs.len());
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
                self.project.palette = (self.project.palette + 1) % THEMES.len();
                self.theme = Theme::load(self.project.palette);
            }
            Command::Language => {
                self.project.language = (self.project.language + 1) % LOCALES.len();
                self.labels = style::locale(self.project.language);
            }
            Command::Reset => {
                m.width = 248.;
                m.tree.reset();
            }
        }
        if matches!(cmd, Command::Theme | Command::Language) {
            self.terminal_appearance(cx);
        }
        self.changed(cx);
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if self.editor.is_some() {
            if k.modifiers.control && k.key == "w" {
                self.close_editor(cx);
            }
            return;
        }
        if let Some(form) = &self.chrome.project_form {
            if !form.busy
                && !form.input.read(cx).composing()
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
        if let Some(l) = &self.chrome.launch {
            if !l.input.read(cx).composing() && matches!(k.key.as_str(), "enter" | "escape") {
                if k.key == "escape" {
                    self.chrome.launch = None;
                    cx.notify();
                } else {
                    self.create_named(cx);
                }
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.chrome.quick.is_some() {
            if self.quick_key(&k.key, w, cx) {
                cx.stop_propagation();
                w.prevent_default();
            }
            return;
        }
        if self.tools.page.is_none() && self.chrome.menu.is_none() && !w.has_active_prompt() {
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
            if self.tools.inline_diff && (k.key == "escape" || k.modifiers.control && k.key == "w")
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
            if matches!(tab.preview, Preview::Text(_) | Preview::Markdown(..)) {
                if let Some(path) = tab.path.clone() {
                    self.edit(path, 1, w, cx);
                }
            }
            return;
        }
        if self.chrome.menu.is_some() && !w.has_active_prompt() {
            if k.key == "escape" {
                self.chrome.menu = None;
                cx.notify();
            }
            cx.stop_propagation();
            w.prevent_default();
            return;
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
                if let Some(&(cmd, _, _, _)) = COMMANDS.iter().find(|item| item.2 == k.key) {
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
            if let Some(&(cmd, _, _, _)) = COMMANDS.iter().find(|item| item.2 == k.key) {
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
    let root = std::path::absolute(
        if temporary { args.next() } else { first }.unwrap_or_else(|| ".".into()),
    )?;
    if !root.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    let root = dunce::canonicalize(root)?;
    let database = if temporary {
        rusqlite::Connection::open_in_memory()
            .map_err(|e| e.to_string())
            .and_then(Database::connect)
    } else {
        Database::open()
    }
    .map_err(std::io::Error::other)?;
    gpui_platform::application().run(move |cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1220.), px(780.)), cx);
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(820.), px(540.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Krosna GPUI".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                focus: !smoke,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(move |cx| {
                    let mut this = Workbench::new(root, database, w, cx);
                    if demo {
                        this.project.model.sidebar = false;
                        this.action(Command::NewTerminal, cx);
                    }
                    if smoke {
                        smoke::run(w, cx.entity());
                    }
                    this
                })
            },
        );
        cx.spawn(async move |_| {
            if let Err(e) = task.await {
                eprintln!("{e}");
                std::process::exit(1)
            }
        })
        .detach();
        if !smoke {
            cx.activate(true);
        }
    });
    Ok(())
}

mod smoke;
