use super::*;
use crate::database::archives::Identity;
use crate::{
    database::projects::key,
    hook_ingest::HookIngestServer,
    ui::{ButtonVariant, ControlSize},
};
use gpui::{App, Entity, Global, WeakEntity};
use std::{collections::HashSet, path::Path};

#[derive(Clone)]
pub(super) struct OpenPrompt {
    pub archive: Option<Identity>,
    pub path: PathBuf,
    pub remember: bool,
    pub busy: bool,
    pub visible: bool,
    pub error: Option<String>,
}

fn ask_before_open(mode: usize, running: usize, dirty: usize) -> bool {
    mode == 0 || (mode == 1 && (running > 0 || dirty > 0))
}

#[derive(Default)]
struct Windows {
    views: Vec<WeakEntity<Workbench>>,
    pending: HashSet<String>,
    hooks: Option<HookIngestServer>,
}
impl Global for Windows {}

pub(super) fn register(w: &mut Window, cx: &mut Context<Workbench>) -> Option<HookIngestServer> {
    if !cx.has_global::<Windows>() {
        let mut registry = Windows::default();
        match HookIngestServer::start() {
            Ok((server, rx)) => {
                registry.hooks = Some(server);
                cx.spawn(async move |_, cx| {
                    while let Ok(event) = rx.recv().await {
                        cx.update(|cx| {
                            let project = key(Path::new(&event.update.project_path));
                            let owner = cx
                                .global::<Windows>()
                                .views
                                .iter()
                                .filter_map(WeakEntity::upgrade)
                                .find(|v| {
                                    v.read(cx).terminals.iter().any(|(root, terms)| {
                                        !terms.is_empty() && key(root) == project
                                    })
                                });
                            if let Some(view) = owner {
                                view.update(cx, |this, cx| this.handle_hook_event(event, cx));
                            }
                        });
                    }
                })
                .detach();
            }
            Err(e) => eprintln!("hook ingest startup failed: {e}"),
        }
        cx.set_global(registry);
    }
    let weak = cx.weak_entity();
    cx.global_mut::<Windows>().views.push(weak.clone());
    cx.on_release(move |_, cx| {
        crate::lifecycle::released(weak.entity_id(), cx);
        if cx.has_global::<Windows>() {
            cx.global_mut::<Windows>().views.retain(|v| v != &weak);
            invalidate_peers(cx);
            crate::persistence::wake_restore(cx);
        }
    })
    .detach();
    cx.observe_window_bounds(w, |this, w, cx| {
        this.placement = Placement::capture(w, cx);
    })
    .detach();
    // GPUI tracks peer reads while rendering the monitor. Only membership changes
    // need explicit invalidation, so idle windows do not need polling timers.
    invalidate_peers(cx);
    cx.global::<Windows>().hooks.clone()
}

pub(super) fn views(cx: &App) -> Vec<Entity<Workbench>> {
    cx.try_global::<Windows>()
        .map(|g| g.views.iter().filter_map(WeakEntity::upgrade).collect())
        .unwrap_or_default()
}
pub(super) fn opening(cx: &App) -> bool {
    cx.try_global::<Windows>()
        .is_some_and(|g| !g.pending.is_empty())
}

// 外部打开不覆盖当前工作区。已有项目交给持有终端的窗口；单文件优先复用独立轻编辑窗口。
pub(super) fn external_open(path: Option<PathBuf>, cx: &mut App) {
    let workspaces = views(cx);
    let Some(first) = workspaces.first() else {
        crate::project_startup::forward(path, cx);
        return;
    };
    let Some(path) = path else {
        crate::lifecycle::show_all(cx);
        return;
    };
    if path.is_file() {
        if let Some(peer) = workspaces.iter().find(|v| v.read(cx).standalone) {
            let handle = peer.read(cx).window;
            let _ = handle.update(cx, |other, w, cx| {
                other.restore_window(w, cx);
                other.open_standalone_file(path, cx);
            });
            return;
        }
        let Some(parent) = path.parent().map(Path::to_path_buf) else {
            return;
        };
        let db = first.read(cx).database.clone();
        let handle = first.read(cx).window;
        let opts = standalone_options(cx);
        let task = cx.open_window(opts, move |w, cx| {
            cx.new(|cx| {
                let mut this =
                    Workbench::from_project(Project::new(parent), db, None, w, cx);
                this.standalone = true;
                this.onboarding.hydrate(true);
                this.project.model.sidebar = false;
                this.open_standalone_file(path, cx);
                this
            })
        });
        cx.spawn(async move |cx| {
            if let Err(e) = task.await {
                let _ = handle.update(cx, |this, w, cx| {
                    this.restore_window(w, cx);
                    this.toast(ui::Toast::Error, e.to_string(), cx);
                });
            }
        })
        .detach();
        return;
    }
    if cx.global::<Windows>().pending.contains(&key(&path)) {
        return;
    }
    if let Some(peer) = workspaces.iter().find(|v| v.read(cx).owns(&path)) {
        let handle = peer.read(cx).window;
        let _ = handle.update(cx, |other, w, cx| {
            other.restore_window(w, cx);
            if other.project.root != path
                && other.editors.exit.is_none()
                && other.chrome.project_open.is_none()
            {
                other.switch(path, cx);
            }
        });
        return;
    }
    let db = first.read(cx).database.clone();
    let handle = first.read(cx).window;
    let project = match db.load(&path) {
        Ok(project) => project,
        Err(error) => {
            let _ = handle.update(cx, |this, w, cx| {
                this.restore_window(w, cx);
                this.toast(ui::Toast::Error, error, cx);
            });
            return;
        }
    };
    let id = key(&path);
    cx.global_mut::<Windows>().pending.insert(id.clone());
    let opts = options(&path, &db, false, cx);
    let task = cx.open_window(opts, move |w, cx| {
        cx.new(|cx| Workbench::from_project(project, db, None, w, cx))
    });
    cx.spawn(async move |cx| {
        let result = task.await;
        cx.update(|cx| {
            cx.global_mut::<Windows>().pending.remove(&id);
            if let Err(e) = result {
                let _ = handle.update(cx, |this, w, cx| {
                    this.restore_window(w, cx);
                    this.toast(ui::Toast::Error, e.to_string(), cx);
                });
            }
        });
    })
    .detach();
}

fn invalidate_peers(cx: &mut App) {
    let views = cx.global::<Windows>().views.clone();
    for view in views {
        cx.notify(view.entity_id());
    }
}

impl Workbench {
    pub(super) fn other_workbenches(&self, cx: &App) -> Vec<Entity<Self>> {
        cx.global::<Windows>()
            .views
            .iter()
            .filter(|v| v.entity_id() != self.view_id)
            .filter_map(|v| v.upgrade())
            .collect()
    }
    pub(super) fn owns(&self, path: &Path) -> bool {
        if self.standalone {
            return false;
        }
        self.project.root == path
            || self.terminals.get(path).is_some_and(|t| !t.is_empty())
            || self.task_snapshots.contains_key(path)
    }
    pub(super) fn background_owner(&self, path: &Path, cx: &App) -> Option<Entity<Self>> {
        if self.project.root == path {
            return None;
        }
        if self.owns(path) {
            return views(cx)
                .into_iter()
                .find(|v| v.entity_id() == self.view_id);
        }
        self.owner(path, cx)
            .filter(|v| v.read(cx).project.root != path)
    }

    pub(super) fn detach_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(source) = self.background_owner(&path, cx) else {
            return;
        };
        let local = source.entity_id() == self.view_id;
        let owner = if local { &*self } else { source.read(cx) };
        if crate::lifecycle::exiting(cx)
            || owner.chrome.confirm.is_some()
            || owner.chrome.close_dialog.is_some()
            || owner.editors.exit.is_some()
            || owner.chrome.project_open.is_some()
            || !path.is_dir()
        {
            self.toast(ui::Toast::Warning, self.t("detachFailed"), cx);
            return;
        }
        let id = key(&path);
        if cx.global::<Windows>().pending.contains(&id) {
            return;
        }
        let db = self.database.clone();
        let project = match db.load(&path) {
            Ok(p) => p,
            Err(e) => {
                self.toast(
                    ui::Toast::Error,
                    format!("{} · {}", self.t("detachFailed"), e),
                    cx,
                );
                return;
            }
        };
        self.chrome.menu = None;
        cx.global_mut::<Windows>().pending.insert(id.clone());
        let opts = options(&path, &db, false, cx);
        // GPUI 成功创建系统窗口后才构造根视图。在此之前原窗口完整持有所有进程。
        let task = cx.open_window(opts, move |w, cx| {
            cx.new(|cx| Workbench::build_project(project, db, None, Some(source), w, cx))
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            cx.update(|cx| {
                cx.global_mut::<Windows>().pending.remove(&id);
                invalidate_peers(cx);
            });
            if let Err(e) = result {
                let _ = view.update(cx, |this, cx| {
                    this.toast(
                        ui::Toast::Error,
                        format!("{} · {}", this.t("detachFailed"), e),
                        cx,
                    )
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn take_background(&mut self, source: Entity<Self>, cx: &mut Context<Self>) {
        let root = &self.project.root;
        let owner = cx.weak_entity();
        source.update(cx, |old, cx| {
            let mut uuids: HashSet<_> = self
                .project
                .model
                .sessions
                .iter()
                .map(|s| s.session_uuid.clone())
                .collect();
            if let Some(tasks) = old.task_snapshots.remove(root) {
                uuids.extend(tasks.into_iter().map(|m| m.session_uuid));
            }
            if let Some(terms) = old.terminals.remove(root) {
                for term in terms.values() {
                    term.update(cx, |term, _| {
                        term.park();
                        term.owner = Some(owner.clone());
                        uuids.insert(term.session_uuid().to_owned());
                    });
                }
                self.terminals.insert(root.clone(), terms);
            }
            if let Some(docks) = old.runners.remove(root) {
                self.runners.insert(root.clone(), docks);
            }
            for uuid in uuids.into_iter().filter(|u| !u.is_empty()) {
                if let Some(status) = old.session_status.remove(&uuid) {
                    self.session_status.insert(uuid.clone(), status);
                }
                if let Some(notice) = old.attention.remove(&uuid) {
                    self.attention.insert(uuid, notice);
                }
            }
            cx.notify();
        });
    }

    pub(super) fn owner(&self, path: &Path, cx: &App) -> Option<Entity<Self>> {
        self.other_workbenches(cx)
            .into_iter()
            .find(|peer| peer.read(cx).owns(path))
    }
    pub(super) fn focus_peer(
        &self,
        peer: Entity<Self>,
        action: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let handle = peer.read(cx).window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |other, w, cx| {
                other.restore_window(w, cx);
                action(other, cx);
                cx.notify();
            });
        });
    }
    pub(super) fn route_project(&self, path: &Path, cx: &mut Context<Self>) -> bool {
        if path == self.project.root || cx.global::<Windows>().pending.contains(&key(path)) {
            return true;
        }
        if let Some(peer) = self.owner(path, cx) {
            let path = path.to_owned();
            self.focus_peer(peer, move |other, cx| other.switch(path, cx), cx);
            return true;
        }
        false
    }
    fn project_risks(&self, cx: &App) -> (usize, usize) {
        use crate::hook_ingest::CliActivity;
        let running = self
            .project
            .model
            .sessions
            .iter()
            .filter(|s| {
                !s.archived
                    && matches!(
                        self.session_feedback(s, cx),
                        Some(CliActivity::Starting | CliActivity::Running)
                    )
            })
            .count();
        let dirty = self.editors.open.values().filter(|ed| ed.dirty).count();
        (running, dirty)
    }

    pub(super) fn open_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_with_archive(path, None, cx);
    }

    pub(crate) fn restore_archive(
        &mut self,
        path: PathBuf,
        record: Identity,
        cx: &mut Context<Self>,
    ) {
        if crate::lifecycle::exiting(cx)
            || self.chrome.project_open.is_some()
            || self.editors.exit.is_some()
            || self.chrome.close_dialog.is_some()
            || self.chrome.confirm.is_some()
            || cx.global::<Windows>().pending.contains(&key(&path))
        {
            self.toast(ui::Toast::Warning, self.t("archiveBusy"), cx);
            return;
        }
        if self.project.root == path {
            self.apply_archive(record, cx);
        } else if let Some(peer) = self.owner(&path, cx) {
            self.focus_peer(
                peer,
                move |other, cx| other.restore_archive(path, record, cx),
                cx,
            );
        } else if !path.is_dir() || dunce::canonicalize(&path).is_ok_and(|p| p != path) {
            self.toast(ui::Toast::Error, self.t("projectUnavailable"), cx);
        } else {
            self.tools.page = None;
            self.open_with_archive(path, Some(record), cx);
        }
    }
    pub(super) fn apply_archive(&mut self, record: Identity, cx: &mut Context<Self>) {
        let id = record.id;
        if !self
            .project
            .model
            .session(id)
            .is_some_and(|s| record.matches(s))
        {
            self.toast(ui::Toast::Warning, self.t("archiveStale"), cx);
            return;
        }
        self.chrome.docks.detach(id);
        self.chrome.docks.focus = None;
        self.project.model.resume(id);
        self.tools.page = None;
        self.changed(cx);
    }
    fn open_with_archive(
        &mut self,
        path: PathBuf,
        archive: Option<Identity>,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.project_open.is_some() || crate::lifecycle::exiting(cx) {
            return;
        }
        let path = if archive.is_some() {
            path
        } else {
            dunce::canonicalize(&path).unwrap_or(path)
        };
        if self.route_project(&path, cx) {
            return;
        }
        let mode = self.database.open_mode();
        let (running, dirty) = self.project_risks(cx);
        let local = self.owns(&path);
        let visible = !local && ask_before_open(mode, running, dirty);
        self.chrome.menu = None;
        self.chrome.project_open = Some(OpenPrompt {
            archive,
            visible,
            path: path.clone(),
            remember: false,
            busy: false,
            error: None,
        });
        if !visible {
            self.open_key(if mode == 2 && !local { "w" } else { "t" }, cx);
        }
        cx.notify();
    }

    pub(super) fn open_key(&mut self, key_name: &str, cx: &mut Context<Self>) {
        let Some(prompt) = self.chrome.project_open.as_mut() else {
            return;
        };
        if prompt.busy {
            return;
        }
        let separate = match key_name {
            "escape" => {
                self.chrome.project_open = None;
                cx.notify();
                return;
            }
            "d" => {
                prompt.remember = !prompt.remember;
                cx.notify();
                return;
            }
            "w" => true,
            "t" | "enter" => false,
            _ => return,
        };
        let path = match dunce::canonicalize(&prompt.path).and_then(|p| {
            if p.is_dir() {
                Ok(p)
            } else {
                Err(std::io::ErrorKind::NotADirectory.into())
            }
        }) {
            Ok(path) => path,
            Err(e) => {
                prompt.visible = true;
                prompt.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let archive = prompt.archive.clone();
        if archive.is_some() && prompt.path != path {
            self.open_failed(self.t("archiveStale"), cx);
            return;
        }
        // 已验证目录一致，归档恢复保留数据库原始路径（Windows 混合分隔符）。
        let path = if archive.is_some() {
            prompt.path.clone()
        } else {
            path
        };
        prompt.path = path.clone();
        prompt.busy = true;
        prompt.error = None;
        cx.notify();
        if let Some(record) = archive.clone() {
            if self.owner(&path, cx).is_some()
                || self.project.root == path
                || cx.global::<Windows>().pending.contains(&key(&path))
            {
                self.chrome.project_open = None;
                self.restore_archive(path, record, cx);
                return;
            }
        }
        if self.route_project(&path, cx) {
            self.chrome.project_open = None;
            return;
        }
        if !separate || self.owns(&path) {
            self.switch(path, cx);
            return;
        }
        let project = match self.database.load(&path) {
            Ok(p)
                if archive
                    .as_ref()
                    .is_some_and(|r| !p.model.session(r.id).is_some_and(|s| r.matches(s))) =>
            {
                self.open_failed(self.t("archiveStale"), cx);
                return;
            }
            Ok(p) => p,
            Err(e) => {
                self.open_failed(e, cx);
                return;
            }
        };
        let id = key(&path);
        cx.global_mut::<Windows>().pending.insert(id.clone());
        let db = self.database.clone();
        let opts = options(&path, &db, false, cx);
        let task = cx.open_window(opts, move |w, cx| {
            cx.new(|cx| {
                let mut this = Workbench::from_project(project, db, None, w, cx);
                if let Some(record) = archive {
                    this.apply_archive(record, cx);
                }
                this
            })
        });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            cx.update(|cx| {
                cx.global_mut::<Windows>().pending.remove(&id);
                let _ = view.update(cx, |this, cx| {
                    if !this
                        .chrome
                        .project_open
                        .as_ref()
                        .is_some_and(|p| p.busy && p.path == path)
                    {
                        return;
                    }
                    match result {
                        Ok(_) => this.open_succeeded(&path, 2, cx),
                        Err(e) => this.open_failed(e.to_string(), cx),
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn open_failed(&mut self, error: String, cx: &mut Context<Self>) {
        if let Some(p) = self.chrome.project_open.as_mut() {
            p.busy = false;
            p.visible = true;
            p.error = Some(error);
        } else {
            self.failure = Some(error);
        }
        cx.notify();
    }
    pub(super) fn open_succeeded(&mut self, path: &Path, mode: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.chrome.project_open.take() {
            if p.path == path && p.remember {
                self.save_open_mode(mode, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn open_modal(
        &self,
        p: &OpenPrompt,
        root: gpui::Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> gpui::Div {
        use gpui::{div, MouseButton};
        let t = self.theme;
        use crate::shell::symbol;
        let width = (w - 32.).clamp(280., 520.);
        let label = |key: &str| {
            self.labels["projectLauncher"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let name = p
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (running, dirty) = self.project_risks(cx);
        let mut body = ui::col()
            .id("project-open-description")
            .max_h(px((h - 144.).max(60.)))
            .overflow_y_scroll()
            .gap_2()
            .px_5()
            .pb_5();
        let has_risk = running > 0 || dirty > 0;
        if !has_risk && p.error.is_none() {
            body = body.child(
                div()
                    .id("open-target")
                    .min_w_0()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .line_height(px(20.))
                    .text_color(t.muted)
                    .child(label("openProjectQuestion").replace("{{name}}", &name))
                    .tooltip(ui::tooltip(p.path.display().to_string(), t)),
            );
        }
        for (count, key, hint) in [
            (running, "openProjectRunningSessions", "switchKeepsTasks"),
            (dirty, "openProjectUnsavedFiles", "switchDirtyEditors"),
        ] {
            if count > 0 {
                body = body.child(
                    ui::row_gap()
                        .items_start()
                        .text_size(px(ui::tokens::TEXT_BODY))
                        .line_height(px(20.))
                        .child(
                            ui::row()
                                .h(px(20.))
                                .text_color(t.yellow)
                                .child(symbol("warning", 15.)),
                        )
                        .child(div().flex_1().min_w_0().child(format!(
                            "{} {}",
                            label(key).replace("{{count}}", &count.to_string()),
                            self.t(hint)
                        ))),
                );
            }
        }
        if let Some(error) = &p.error {
            body = body.child(
                div()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .line_height(px(20.))
                    .text_color(t.text)
                    .child(error.clone()),
            );
        }
        let remember = ui::row_gap()
            .id("open-remember")
            .cursor_pointer()
            .h(px(22.))
            .text_size(px(ui::tokens::TEXT_BODY))
            .child(ui::checkbox(t, p.remember))
            .child(label("rememberOpenChoice"))
            .on_click(cx.listener(|this, _, _, cx| this.open_key("d", cx)));
        let mut footer = ui::modal_footer(t)
            .justify_end()
            .flex_wrap()
            .h_auto()
            .py_3();
        for (action, text, variant) in [
            ("t", label("openInCurrentWindow"), ButtonVariant::Primary),
            ("w", label("openInNewWindow"), ButtonVariant::Secondary),
            ("escape", self.t("cancel"), ButtonVariant::Secondary),
        ] {
            footer = footer.child(
                ui::button_state(t, action, variant, ControlSize::Regular, p.busy, text)
                    .px_4()
                    .min_w(px(64.))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_key(action, cx))),
            );
        }
        let modal = ui::modal_shell(t, width)
            .id("open-project-modal")
            .relative()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                ui::row_gap()
                    .justify_between()
                    .pl_5()
                    .pr_4()
                    .pt_4()
                    .pb_2()
                    .child(
                        ui::heading(label("openProjectTitle"))
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        ui::icon_button(t, "open-close", ControlSize::IconSm, symbol("close", 18.))
                            .text_color(t.muted)
                            .on_click(cx.listener(|this, _, _, cx| this.open_key("escape", cx))),
                    ),
            )
            .child(body.child(ui::row().child(remember)))
            .child(footer);
        root.child(
            ui::modal_backdrop()
                .id("open-project-backdrop")
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.open_key("escape", cx);
                        cx.stop_propagation();
                    }),
                )
                .child(modal),
        )
    }
    pub(super) fn update_project_title(&self, cx: &mut Context<Self>) {
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |this, w, _| {
                if this.standalone {
                    let title = this
                        .project
                        .model
                        .pane(this.project.model.active)
                        .tab()
                        .path
                        .as_deref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned());
                    w.set_window_title(&match title {
                        Some(name) => format!("{name} - Krosna"),
                        None => "Krosna".to_owned(),
                    });
                    return;
                }
                w.set_window_title(&format!(
                    "{} - Krosna",
                    this.project
                        .root
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ));
            });
        });
    }
    pub(super) fn save_placement(&self) {
        if self.standalone {
            return;
        }
        if let Some(value) = self
            .placement
            .as_ref()
            .and_then(|p| serde_json::to_string(p).ok())
        {
            if let Err(e) = self
                .database
                .save_window_value(&key(&self.project.root), &value)
            {
                eprintln!("window placement: {e}");
            }
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Placement {
    display: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}
impl Placement {
    pub(super) fn capture(w: &Window, cx: &App) -> Option<Self> {
        let display = w.display(cx)?;
        let bounds = w.window_bounds();
        let b = bounds.get_bounds();
        let origin = display.visible_bounds().origin;
        Some(Self {
            display: display.uuid().ok()?.to_string(),
            x: (b.origin.x - origin.x).into(),
            y: (b.origin.y - origin.y).into(),
            width: b.size.width.into(),
            height: b.size.height.into(),
            maximized: matches!(bounds, WindowBounds::Maximized(_)),
        })
    }
    fn restore(&self, screen: Bounds<gpui::Pixels>) -> WindowBounds {
        let width = px(self.width.max(820.)).min(screen.size.width);
        let height = px(self.height.max(540.)).min(screen.size.height);
        let origin = screen.origin
            + gpui::point(
                px(self.x).clamp(px(0.), screen.size.width - width),
                px(self.y).clamp(px(0.), screen.size.height - height),
            );
        let b = Bounds::new(origin, size(width, height));
        if self.maximized {
            WindowBounds::Maximized(b)
        } else {
            WindowBounds::Windowed(b)
        }
    }
}

pub(super) fn standalone_options(cx: &App) -> WindowOptions {
    WindowOptions {
        display_id: None,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1040.), px(720.)),
            cx,
        ))),
        window_min_size: Some(size(px(680.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Krosna GPUI".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: true,
        ..Default::default()
    }
}

pub(super) fn options(root: &Path, db: &Database, smoke: bool, cx: &App) -> WindowOptions {
    let saved = db
        .window_value(&key(root))
        .and_then(|v| serde_json::from_str::<Placement>(&v).ok());
    let placement = saved.and_then(|p| {
        cx.displays()
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|id| id.to_string() == p.display))
            .map(|d| (Some(d.id()), p.restore(d.visible_bounds())))
    });
    let (display_id, bounds) = placement.unwrap_or_else(|| {
        (
            None,
            WindowBounds::Windowed(Bounds::centered(None, size(px(1220.), px(780.)), cx)),
        )
    });
    WindowOptions {
        display_id,
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(820.), px(540.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Krosna GPUI".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: !smoke,
        ..Default::default()
    }
}

pub(super) fn smoke(view: Entity<Workbench>, target: PathBuf, cx: &mut App) {
    use std::time::Duration;
    let first = view.read(cx).window;
    let root = view.read(cx).project.root.clone();
    assert_ne!(root, target);
    cx.spawn(async move |cx| {
        let pause = Duration::from_secs(2);
        eprintln!("WINDOW_SMOKE one {}", std::process::id());
        cx.background_executor().timer(pause).await;
        first
            .update(cx, |this, _, cx| {
                this.open_project(target.join("missing-project"), cx);
                this.open_key("d", cx);
                this.open_key("t", cx);
                assert!(this
                    .chrome
                    .project_open
                    .as_ref()
                    .is_some_and(|p| p.error.is_some()));
                this.open_key("escape", cx);
                assert_eq!(this.database.open_mode(), 0);
                this.open_project(target.clone(), cx);
                assert!(this.chrome.project_open.is_some());
                this.open_key("escape", cx);
                assert_eq!(this.project.root, root);
                this.open_project(target.clone(), cx);
            })
            .expect("ask");
        cx.background_executor()
            .timer(Duration::from_millis(500))
            .await;
        cx.update(|cx| {
            first
                .update(cx, |this, w, cx| {
                    assert!(this.chrome.project_open.is_some());
                    w.defer(cx, |w, cx| crate::smoke::keys(w, cx, &["d", "w", "w"]));
                })
                .expect("open");
        });
        cx.background_executor().timer(pause).await;
        let second = first
            .update(cx, |this, _, cx| {
                assert_eq!(this.other_workbenches(cx).len(), 1);
                assert_eq!(this.database.open_mode(), 2);
                assert!(this.chrome.project_open.is_none());
                let peer = this.owner(&target, cx).expect("second");
                assert!(std::rc::Rc::ptr_eq(&this.database, &peer.read(cx).database));
                assert!(std::sync::Arc::ptr_eq(&this.labels, &peer.read(cx).labels));
                this.chrome.docks.open_task_monitor();
                this.chrome.docks.open[0] = true;
                this.open_project(target.clone(), cx);
                cx.notify();
                peer.read(cx).window
            })
            .expect("reuse");
        eprintln!("WINDOW_SMOKE two");
        cx.background_executor().timer(pause).await;
        let sid = second
            .update(cx, |other, _, cx| {
                let id = other
                    .project
                    .model
                    .create_session(model::Agent::Codex, target.clone());
                let uuid = other
                    .project
                    .model
                    .session(id)
                    .expect("session")
                    .session_uuid
                    .clone();
                other.session_status.insert(
                    uuid,
                    crate::hook_ingest::SessionRuntimeStatus {
                        activity: crate::hook_ingest::CliActivity::Error,
                        revision: 1,
                        last_event_type: Some("hook_error".into()),
                        updated_at: crate::hook_ingest_core::now_ms(),
                        duration_ms: None,
                    },
                );
                cx.notify();
                id
            })
            .expect("session");
        first
            .update(cx, |this, _, cx| {
                let tasks = this.collect_monitored_projects(cx);
                assert_eq!(tasks.len(), 2);
                let task = tasks
                    .iter()
                    .find(|p| p.root == target)
                    .and_then(|p| p.tasks.iter().find(|t| t.session_id == sid))
                    .expect("remote task");
                let feedback = task.feedback.expect("remote feedback");
                assert_eq!(feedback.detail, Some("hook"));
                let expected = this.labels["sessionDetail"]["hook"]
                    .as_str()
                    .expect("hook label")
                    .replace("{{agent}}", task.agent.name());
                assert!(this
                    .format_feedback_tip(task.agent, feedback)
                    .ends_with(&expected));
                this.navigate_monitored_task(target.clone(), sid, cx);
                assert_eq!(this.project.root, root);
            })
            .expect("monitor");
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        first
            .update(cx, |this, _, cx| {
                this.close_monitored_task(&target, sid, false, cx);
            })
            .expect("close remote task");
        second
            .update(cx, |other, w, cx| {
                assert_eq!(other.project.root, target);
                assert!(other
                    .project
                    .model
                    .panes
                    .iter()
                    .all(|p| p.tabs.iter().all(|t| t.session != Some(sid))));
                other.quit_immediately(w, cx);
            })
            .expect("close");
        eprintln!("WINDOW_SMOKE closed");
        cx.background_executor().timer(pause).await;
        first
            .update(cx, |this, _, cx| {
                assert!(this.other_workbenches(cx).is_empty());
                this.chrome.docks.open[0] = false;
                assert!(this.database.window_value(&key(&target)).is_some());
                assert_eq!(
                    this.database.window_value("last_closed").map(PathBuf::from),
                    Some(target.clone())
                );
                this.database.set_open_mode(0).expect("preference");
                this.open_project(target.clone(), cx);
                this.open_key("d", cx);
                this.open_key("t", cx);
                assert_eq!(this.database.open_mode(), 1);
                assert_eq!(this.project.root, target);
                // An idle tab without a terminal must not pin the project to this window.
                this.project
                    .model
                    .create_session(model::Agent::Codex, target.clone());
                this.switch(root.clone(), cx);
                assert_eq!(this.project.root, root);
                this.database.set_open_mode(2).expect("preference");
                assert!(
                    !this.owns(&target),
                    "unexpected owner: snapshots={} terminals={}",
                    this.task_snapshots.contains_key(&target),
                    this.terminals.get(&target).map_or(0, |t| t.len())
                );
                this.open_project(target, cx);
                assert!(this.chrome.project_open.as_ref().is_some_and(|p| p.busy));
                assert_eq!(this.project.root, root);
            })
            .expect("current");
        cx.background_executor().timer(pause).await;
        first
            .update(cx, |this, _, cx| {
                assert_eq!(this.other_workbenches(cx).len(), 1);
                assert_eq!(this.project.root, root);
            })
            .expect("new");
        eprintln!("WINDOW_SMOKE passed");
        cx.update(|cx| cx.quit());
    })
    .detach();
}

#[test]
fn current_window_requires_confirmation_when_work_is_at_risk() {
    assert!(ask_before_open(0, 0, 0));
    assert!(!ask_before_open(1, 0, 0));
    assert!(ask_before_open(1, 1, 0));
    assert!(ask_before_open(1, 0, 1));
    assert!(!ask_before_open(2, 1, 1));
}

#[test]
fn placement_stays_on_resized_screen() {
    let p = Placement {
        display: String::new(),
        x: 2400.,
        y: -20.,
        width: 1200.,
        height: 900.,
        maximized: false,
    };
    let screen = Bounds::new(gpui::point(px(-1280.), px(0.)), size(px(1280.), px(720.)));
    let b = p.restore(screen).get_bounds();
    assert_eq!(b.origin, gpui::point(px(-1200.), px(0.)));
    assert_eq!(b.size, size(px(1200.), px(720.)));
}

#[test]
fn project_mode_and_placement_are_independent() {
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite")).expect("db");
    assert_eq!(db.open_mode(), 0);
    for mode in [1, 2, 0] {
        db.set_open_mode(mode).expect("write");
        db.save_window_value("project", "bounds").expect("write");
        assert_eq!(db.open_mode(), mode);
    }
    assert_eq!(db.window_value("project").as_deref(), Some("bounds"));
}
