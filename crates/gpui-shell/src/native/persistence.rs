use super::{
    style::{locale, Theme},
    Panel, Workbench,
};
use gpui::{Context, PathPromptOptions};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

impl super::Project {
    fn restore_order(&self) -> std::collections::VecDeque<usize> {
        if !self.preferences.restore_tabs {
            return Default::default();
        }
        let m = &self.model;
        let mut seen = BTreeSet::new();
        // 与 Web 工作区保持一致：焦点、各分屏可见标签、其余已打开标签。
        std::iter::once(m.pane(m.active).tab())
            .chain(m.panes.iter().map(|p| p.tab()))
            .chain(m.panes.iter().flat_map(|p| &p.tabs))
            .filter_map(|tab| tab.session)
            .filter(|&id| seen.insert(id))
            .collect()
    }

    pub(super) fn can_restore_tab(&self, id: usize) -> bool {
        use super::model::Agent;
        let m = &self.model;
        let Some(s) = m.session(id) else { return false };
        if s.archived
            || !m
                .panes
                .iter()
                .any(|p| p.tabs.iter().any(|t| t.session == Some(id)))
        {
            return false;
        }
        if matches!(s.agent, Agent::PowerShell | Agent::Cmd) {
            return true;
        }
        // 旧版 Codex 标签没有对话绑定，按“启动终端”打开空白 CLI。
        // 未提交提示就退出时仍可能没有 ID，下次打开也应自动启动。
        if s.agent == Agent::Codex && s.agent_session_id.is_none() {
            return true;
        }
        s.can_auto_resume()
            && !(s.agent == Agent::Codex
                && m.sidebar_sessions().any(|other| {
                    other.id != id
                        && other.agent == Agent::Codex
                        && other.agent_session_id == s.agent_session_id
                }))
    }
}

const RESTORE_LIMIT: usize = 2;
#[derive(Default)]
struct RestoreScheduler {
    waiting: bool,
    scheduled: bool,
}
impl gpui::Global for RestoreScheduler {}

// 只在有队列等待且终端状态发生变化时唤醒。延迟到当前实体更新结束后再访问各窗口。
pub(super) fn wake_restore(cx: &mut gpui::App) {
    if !cx
        .try_global::<RestoreScheduler>()
        .is_some_and(|s| s.waiting && !s.scheduled)
    {
        return;
    }
    cx.global_mut::<RestoreScheduler>().scheduled = true;
    cx.defer(|cx| {
        cx.global_mut::<RestoreScheduler>().scheduled = false;
        if crate::lifecycle::exiting(cx) {
            return;
        }
        cx.global_mut::<RestoreScheduler>().waiting = false;
        let mut views = crate::project_windows::views(cx);
        views.retain(|v| !v.read(cx).restore_queue.is_empty());
        views.sort_by_key(|v| !v.read(cx).window_active);
        for view in views {
            view.update(cx, |this, cx| this.advance_restore(cx));
        }
    });
}

impl Workbench {
    fn starting_count(&self, cx: &gpui::App) -> usize {
        self.terminals
            .values()
            .flat_map(|m| m.values())
            .filter(|term| term.read(cx).status == super::terminal::Status::Starting)
            .count()
    }
    pub(super) fn advance_restore(&mut self, cx: &mut Context<Self>) {
        if self.restore_queue.is_empty() {
            return;
        }
        if !self.project.preferences.restore_tabs {
            self.restore_queue.clear();
            return;
        }
        let mut starting = self.starting_count(cx)
            + self
                .other_workbenches(cx)
                .iter()
                .map(|v| v.read(cx).starting_count(cx))
                .sum::<usize>();
        while starting < RESTORE_LIMIT {
            let Some(id) = self.restore_queue.pop_front() else {
                break;
            };
            if self.terminal(id).is_some() || !self.project.can_restore_tab(id) {
                continue;
            }
            self.launch(id, cx);
            if self.terminal(id).is_some() {
                starting += 1;
            }
        }
        if !self.restore_queue.is_empty() {
            cx.default_global::<RestoreScheduler>().waiting = true;
        }
    }

    pub(super) fn hydrate(&mut self, cx: &mut Context<Self>) {
        self.load_workspace(true, cx);
    }

    pub(super) fn hydrate_moved(&mut self, cx: &mut Context<Self>) {
        self.load_workspace(false, cx);
    }

    fn load_workspace(&mut self, resume: bool, cx: &mut Context<Self>) {
        if self.voice.busy {
            self.stop_voice(true, cx);
        }
        self.update_project_title(cx);
        self.epoch += 1;
        let project = crate::database::projects::key(&self.project.root);
        match self
            .database
            .load_attention(&project, crate::hook_ingest_core::now_ms())
        {
            Ok(mut notices) => {
                for s in &self.project.model.sessions {
                    self.attention.remove(&s.session_uuid);
                    if !s.archived {
                        if let Some(notice) = notices.remove(&s.session_uuid) {
                            self.attention.insert(s.session_uuid.clone(), notice);
                        }
                    }
                }
            }
            Err(error) => eprintln!("load session attention: {error}"),
        }
        self.history.clear();
        self.diff = None;
        self.rows.clear();
        self.drag = None;
        self.hover = None;
        self.panel = Panel::Sessions;
        self.chrome.links.clear_hover(cx);
        self.chrome = Default::default();
        self.chrome.docks = self.runners.remove(&self.project.root).unwrap_or_default();
        self.chrome.docks.height = self.project.preferences.runner_height;
        self.chrome.docks.aux_widths = self.project.preferences.aux_widths.clone();
        let first_open = self.project.is_new();
        super::database::projects::import_settings(
            &self.project.root,
            &mut self.project.preferences,
            first_open,
        );
        if let Err(e) = self
            .database
            .load_notifications(&mut self.project.preferences)
        {
            self.failure = Some(e);
        }
        self.reload_commands();
        self.theme = Theme::load(self.project.palette);
        self.tools.reset(self.theme, cx);
        self.schedule_fetch(cx);
        self.tools.split = !self.project.preferences.unified_diff;
        self.refresh_chrome(cx);
        self.labels = locale(self.project.language);
        if let Err(e) = self.database.record_open(&self.project.root) {
            self.failure = Some(e);
        }
        self.refresh_recent(cx);
        self.terminal_appearance(cx);
        if !self.project.dir.is_dir() {
            self.project.dir = self.project.root.clone();
        }
        self.navigate(self.project.dir.clone(), cx);
        let paths: BTreeSet<_> = self
            .project
            .model
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|t| t.path.clone())
            .collect();
        for path in paths {
            self.load_file(path, cx)
        }
        self.recover_image_titles(None, cx);
        self.watch_titles(cx);
        // 后台项目完成时，等对应项目重新加载后再写入它自己的快照。
        let mut activity_changed = false;
        for session in &mut self.project.model.sessions {
            if let Some(notice) = self
                .attention
                .get(&session.session_uuid)
                .filter(|n| !n.failed)
            {
                activity_changed |= session.record_activity(notice.at as u64);
            }
            if let Some(status) = self.session_status.get(&session.session_uuid) {
                if matches!(
                    status.activity,
                    crate::hook_ingest::CliActivity::Completed { .. }
                ) && status.last_event_type.as_deref() == Some("assistant_complete")
                {
                    if let Ok(at) = u64::try_from(status.updated_at) {
                        activity_changed |= session.record_activity(at);
                    }
                }
            }
        }
        if resume {
            self.restore_queue = self.project.restore_order();
            self.advance_restore(cx);
        }
        if activity_changed || (self.failure.is_none() && self.project.is_new()) {
            self.changed(cx);
        }
    }
    pub(super) fn pick(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.t("project").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = paths.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.open_project(path, cx)
                        }
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => this.failure = Some(e.to_string()),
                    Err(e) => this.failure = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn switch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.chrome.close_dialog.is_some()
            || self.chrome.confirm.is_some()
            || crate::lifecycle::exiting(cx)
        {
            return;
        }
        if self.route_project(&path, cx) {
            self.chrome.project_open = None;
            cx.notify();
            return;
        }
        self.editors.exit = Some(super::editor::Exit::Project(path.clone()));
        if self.drain_editors() {
            return;
        }
        self.editors.exit = None;
        self.save_task = None;
        if !self.flush() {
            if let Some(error) = self.failure.clone() {
                self.open_failed(error, cx);
            }
            cx.notify();
            return;
        }
        let result = dunce::canonicalize(path)
            .and_then(|path| {
                if path.is_dir() {
                    Ok(path)
                } else {
                    Err(std::io::ErrorKind::NotADirectory.into())
                }
            })
            .map_err(|e| e.to_string())
            .and_then(|path| {
                if let Some(p) = self
                    .chrome
                    .project_open
                    .as_ref()
                    .filter(|p| p.archive.is_some())
                {
                    if p.path != path {
                        return Err(self.t("archiveStale"));
                    }
                    self.database.load(&p.path)
                } else {
                    self.database.load(&path)
                }
            });
        match result {
            Ok(mut project) => {
                let archive = self
                    .chrome
                    .project_open
                    .as_ref()
                    .filter(|p| p.path == project.root)
                    .and_then(|p| p.archive.clone());
                if archive
                    .as_ref()
                    .is_some_and(|r| !project.model.session(r.id).is_some_and(|s| r.matches(s)))
                {
                    self.open_failed(self.t("archiveStale"), cx);
                    return;
                }
                if let Err(e) = self.database.apply_general(&mut project) {
                    self.open_failed(e, cx);
                    return;
                }
                self.save_placement();
                self.park_project(cx);
                self.snapshot_current_project_tasks(cx);
                self.runners.insert(
                    self.project.root.clone(),
                    std::mem::take(&mut self.chrome.docks),
                );
                self.failure = None;
                self.open_succeeded(&project.root, 1, cx);
                self.project = project;
                self.hydrate(cx);
                if let Some(record) = archive {
                    self.apply_archive(record, cx);
                }
            }
            Err(e) => self.open_failed(e, cx),
        }
        cx.notify();
    }
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        // GPUI Task 被替换时取消旧定时器；切换项目与关闭时立即提交。
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.flush();
                cx.notify();
            });
        }));
        cx.notify();
    }
    pub(super) fn flush(&mut self) -> bool {
        if self.standalone || !self.dirty {
            return true;
        }
        match self.database.save(&mut self.project) {
            Ok(()) => {
                self.dirty = false;
                self.failure = None;
                true
            }
            Err(e) => {
                self.failure = Some(e);
                false
            }
        }
    }
}
impl Drop for Workbench {
    fn drop(&mut self) {
        self.save_placement();
        if !self.flush() {
            eprintln!("GPUI_WORKSPACE_SAVE {:?}", self.failure);
        }
    }
}

#[test]
fn restore_prioritizes_focus_then_visible_then_background_tabs() {
    use super::{layout::Axis, model::Agent, Project};

    let mut project = Project::new(PathBuf::from("workspace"));
    let m = &mut project.model;
    let hidden = m.create_session(Agent::Codex, project.root.clone());
    m.sessions[0].agent_session_id = Some("exact-id".into());
    let visible = m.create_session(Agent::PowerShell, project.root.clone());
    m.split(Axis::Y);
    let focused = m.create_session(Agent::Cmd, project.root.clone());
    m.register_session(Agent::Cmd, project.root.clone());
    assert_eq!(project.restore_order(), [focused, visible, hidden]);
    for id in [focused, visible, hidden] {
        assert!(project.can_restore_tab(id));
    }
    project.model.close(project.model.active, 1);
    assert!(!project.can_restore_tab(focused));
    project.preferences.restore_tabs = false;
    assert!(project.restore_order().is_empty());
}

#[test]
fn restore_skips_ambiguous_or_missing_conversations() {
    use super::{model::Agent, Project};

    let mut project = Project::new(PathBuf::from("workspace"));
    let m = &mut project.model;
    let codex = m.create_session(Agent::Codex, project.root.clone());
    let duplicate = m.register_session(Agent::Codex, project.root.clone());
    for s in &mut m.sessions {
        s.agent_session_id = Some("same-id".into());
    }
    let grok = m.create_session(Agent::Grok, project.root.clone());
    m.sessions.last_mut().expect("Grok").launched_once = true;
    assert!(!project.can_restore_tab(grok));
    assert!(!project.can_restore_tab(codex));
    project.model.archive(duplicate);
    assert!(project.can_restore_tab(codex));
    project.model.archive(codex);
    assert!(!project.can_restore_tab(codex));
}

#[test]
fn unbound_codex_opens_without_guessing_a_conversation() {
    use super::{model::Agent, Project};
    let mut project = Project::new(PathBuf::from("workspace"));
    let id = project
        .model
        .create_session(Agent::Codex, project.root.clone());
    project.model.sessions[0].session_uuid.clear();
    assert!(project.can_restore_tab(id));
    project.model.sessions[0].launched_once = true;
    assert!(project.can_restore_tab(id));
    let session = &mut project.model.sessions[0];
    assert!(session.resume_args(session.can_resume_memory()).is_empty());
    session.agent_session_id = Some("--invalid".into());
    assert!(!project.can_restore_tab(id));
}

#[test]
#[ignore = "requires a Windows desktop and real ConPTY shells"]
fn restore_queue_in_native_window() {
    check_native_restore(false);
}

#[test]
#[ignore = "requires a Windows desktop, local Codex CLI and disposable CODEX_HOME"]
fn restore_legacy_codex_in_native_window() {
    let home = std::env::var_os("CODEX_HOME").expect("isolated CODEX_HOME");
    assert!(std::fs::read_dir(home).expect("profile").next().is_none());
    check_native_restore(true);
}

#[cfg(test)]
fn check_native_restore(legacy_codex: bool) {
    use super::{model::Agent, terminal::Status, Database, Project};
    use gpui::{AppContext, WindowOptions};

    let dir = tempfile::tempdir().expect("project");
    let root = dunce::canonicalize(dir.path()).expect("root");
    let db = Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite"))
        .expect("database");
    let mut project = Project::new(root.clone());
    let [first, closed, background, focused] =
        std::array::from_fn(|_| project.model.create_session(Agent::Cmd, root.clone()));
    if legacy_codex {
        let session = project.model.sessions.last_mut().expect("focused tab");
        session.agent = Agent::Codex;
        session.session_uuid.clear();
    }
    db.save(&mut project).expect("save workspace");
    gpui_platform::application().run(move |cx| {
        let window = cx.open_window(
            WindowOptions {
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(move |cx| {
                    let mut this = Workbench::new(root, db, w, cx);
                    assert!(this.terminal(focused).is_some() && this.terminal(first).is_some());
                    assert_eq!(this.restore_queue, [closed, background]);
                    this.close_tab(this.project.model.active, 1, cx);
                    let view = cx.entity();
                    cx.spawn(async move |_, cx| {
                        for _ in 0..240 {
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                            if view.update(cx, |this, cx| {
                                assert!(this.terminal(closed).is_none());
                                if legacy_codex
                                    && !this
                                        .terminal(focused)
                                        .is_some_and(|t| t.read(cx).contains_output("Codex"))
                                {
                                    return false;
                                }
                                [first, focused, background].iter().all(|&id| {
                                    this.terminal(id)
                                        .is_some_and(|t| t.read(cx).status == Status::Live)
                                })
                            }) {
                                let _ = cx.update(|cx| cx.quit());
                                return;
                            }
                        }
                        panic!("terminal restoration timed out");
                    })
                    .detach();
                    this
                })
            },
        );
        cx.spawn(async move |_| {
            window.await.expect("window");
        })
        .detach();
    });
}
