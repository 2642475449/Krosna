//! 辅助停靠栏跨项目任务监控视图（复用原版 `TaskMonitorPopover` 语义）。
use super::{
    hook_ingest::CliActivity,
    hook_ingest_core,
    model::Agent,
    shell::{agent_icon, symbol, tip},
    terminal::Status,
    terminal_sessions::SessionFeedback,
    ui::{self, col, row, ControlSize},
    Workbench,
};
use crate::ui::JoinRows;
use gpui::{div, prelude::*, px, App, Context, Div, FontWeight, Rgba};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) struct CachedTaskMeta {
    pub session_id: usize,
    pub session_uuid: String,
    pub agent: Agent,
    pub label: String,
}

#[derive(Clone, Debug)]
pub(crate) struct MonitoredTask {
    pub session_id: usize,
    pub agent: Agent,
    pub label: String,
    pub feedback: Option<SessionFeedback>,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct MonitoredProject {
    pub root: PathBuf,
    pub name: String,
    pub is_current: bool,
    pub tasks: Vec<MonitoredTask>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TaskSummary {
    pub projects: usize,
    pub running: usize,
    pub waiting: usize,
    pub completed: usize,
    pub completed_unread: usize,
    pub error: usize,
}

fn project_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

fn summarize(projects: &[MonitoredProject]) -> TaskSummary {
    let mut s = TaskSummary {
        projects: projects.len(),
        ..Default::default()
    };
    for p in projects {
        for task in &p.tasks {
            match task.feedback.map(|f| f.activity) {
                Some(CliActivity::Starting | CliActivity::Running) => s.running += 1,
                Some(CliActivity::Permission | CliActivity::WaitingInput) => s.waiting += 1,
                Some(CliActivity::Completed { unread, .. }) => {
                    s.completed += 1;
                    if unread {
                        s.completed_unread += 1;
                    }
                }
                Some(CliActivity::Error) => s.error += 1,
                None => {}
            }
        }
    }
    s
}

fn sort_projects(projects: &mut [MonitoredProject]) {
    projects.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.root.cmp(&b.root))
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Filter {
    Waiting,
    Error,
    Running,
    Completed,
}

impl Filter {
    fn of(activity: CliActivity) -> Self {
        match activity {
            CliActivity::WaitingInput | CliActivity::Permission => Self::Waiting,
            CliActivity::Error => Self::Error,
            CliActivity::Starting | CliActivity::Running => Self::Running,
            CliActivity::Completed { .. } => Self::Completed,
        }
    }

    fn apply(self, projects: &mut Vec<MonitoredProject>) {
        projects.retain_mut(|project| {
            project.tasks.retain(|task| {
                task.feedback.is_some_and(|f| Self::of(f.activity) == self)
            });
            !project.tasks.is_empty()
        });
    }
}

fn stat_pill(t: crate::style::Theme, color: Option<Rgba>, count: usize, unit: String) -> Div {
    let (bg, border, dot) = match color {
        Some(c) => (Rgba { a: 0.12, ..c }, Rgba { a: 0.28, ..c }, c),
        None => (t.hover, t.border, t.muted),
    };
    row()
        .gap(px(4.))
        .px(px(7.))
        .py(px(2.))
        .rounded(px(5.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(11.))
        .line_height(px(16.))
        .text_color(t.text)
        .when(color.is_some(), |d| d.child(div().size(px(6.)).rounded_full().bg(dot)))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(count.to_string()),
        )
        .child(div().child(unit))
}

impl Workbench {
    fn tm_label(&self, key: &str) -> String {
        self.labels["taskMonitor"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }

    pub(super) fn snapshot_current_project_tasks(&mut self, cx: &App) {
        let m = &self.project.model;
        let mut seen = HashSet::new();
        let mut list = Vec::new();
        for pane in &m.panes {
            for tab in &pane.tabs {
                let Some(sid) = tab.session else { continue };
                if !seen.insert(sid) {
                    continue;
                }
                let Some(session) = m.session(sid) else {
                    continue;
                };
                if session.archived || matches!(session.agent, Agent::PowerShell | Agent::Cmd) {
                    continue;
                }
                list.push(CachedTaskMeta {
                    session_id: sid,
                    session_uuid: session.session_uuid.clone(),
                    agent: session.agent,
                    label: session.label(),
                });
            }
        }
        let root = &self.project.root;
        list.retain(|task| {
            self.terminals
                .get(root)
                .is_some_and(|terms| terms.contains_key(&task.session_id))
                || self
                    .resolve_activity_for(root, task.session_id, &task.session_uuid, cx)
                    .is_some()
        });
        if list.is_empty() {
            self.task_snapshots.remove(&self.project.root);
        } else {
            self.task_snapshots.insert(self.project.root.clone(), list);
        }
    }

    pub(crate) fn resolve_activity_for(
        &self,
        root: &Path,
        session_id: usize,
        session_uuid: &str,
        cx: &App,
    ) -> Option<CliActivity> {
        if !session_uuid.is_empty() {
            if let Some(notice) = self.attention.get(session_uuid) {
                return Some(notice.activity());
            }
            if let Some(st) = self.session_status.get(session_uuid) {
                if let CliActivity::Completed {
                    unread: false,
                    seen_until_ms: Some(until),
                } = st.activity
                {
                    if hook_ingest_core::now_ms() < until {
                        return Some(st.activity);
                    }
                } else {
                    return Some(st.activity);
                }
            }
        }
        match self
            .terminals
            .get(root)
            .and_then(|map| map.get(&session_id))
            .map(|t| &t.read(cx).status)
        {
            Some(Status::Starting) => Some(CliActivity::Starting),
            Some(Status::Failed(_)) => Some(CliActivity::Error),
            _ => None,
        }
    }

    pub(super) fn collect_monitored_projects(&self, cx: &App) -> Vec<MonitoredProject> {
        let mut projects = self.local_monitored_projects(cx);
        for peer in self.other_workbenches(cx) {
            for mut project in peer.read(cx).local_monitored_projects(cx) {
                project.is_current = false;
                for task in &mut project.tasks {
                    task.active = false;
                }
                projects.push(project);
            }
        }
        sort_projects(&mut projects);
        projects
    }

    fn local_monitored_projects(&self, cx: &App) -> Vec<MonitoredProject> {
        let mut projects = Vec::new();
        let current_root = self.project.root.clone();
        let m = &self.project.model;
        let active_session = self.chrome.docks.focus.or(m.pane(m.active).tab().session);

        // 1. 当前项目（实时读取打开的 AI 智能体标签）
        let mut seen = HashSet::new();
        let mut current_tasks = Vec::new();
        let main_sessions = m
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().filter_map(|t| t.session));
        for sid in main_sessions.chain(self.chrome.docks.aux_sessions()) {
            if !seen.insert(sid) {
                continue;
            }
            let Some(session) = m.session(sid) else {
                continue;
            };
            if session.archived || matches!(session.agent, Agent::PowerShell | Agent::Cmd) {
                continue;
            }
            let activity = self.session_feedback(session, cx);
            current_tasks.push(MonitoredTask {
                session_id: sid,
                agent: session.agent,
                label: session.label(),
                feedback: activity.map(|a| self.feedback_for(a, &session.session_uuid)),
                active: active_session == Some(sid),
            });
        }
        projects.push(MonitoredProject {
            name: project_display_name(&current_root),
            root: current_root.clone(),
            is_current: true,
            tasks: current_tasks,
        });

        // 2. 后台项目（曾切换离开且仍有运行中终端或活跃状态的 AI 会话）
        let mut bg_roots: HashSet<PathBuf> = HashSet::new();
        for root in self.task_snapshots.keys() {
            if *root != current_root {
                bg_roots.insert(root.clone());
            }
        }
        for (root, terms) in &self.terminals {
            if *root != current_root && !terms.is_empty() {
                bg_roots.insert(root.clone());
            }
        }
        for root in bg_roots {
            let mut tasks = Vec::new();
            for meta in self.task_snapshots.get(&root).into_iter().flatten() {
                let term_running = self
                    .terminals
                    .get(&root)
                    .and_then(|map| map.get(&meta.session_id))
                    .is_some_and(|t| t.read(cx).status.running());
                let activity =
                    self.resolve_activity_for(&root, meta.session_id, &meta.session_uuid, cx);
                if term_running || activity.is_some() {
                    tasks.push(MonitoredTask {
                        session_id: meta.session_id,
                        agent: meta.agent,
                        label: meta.label.clone(),
                        feedback: activity.map(|a| self.feedback_for(a, &meta.session_uuid)),
                        active: false,
                    });
                }
            }
            // 普通终端没有智能体任务行，也要提供项目级释放入口。
            if !tasks.is_empty()
                || self
                    .terminals
                    .get(&root)
                    .is_some_and(|terms| !terms.is_empty())
            {
                projects.push(MonitoredProject {
                    name: project_display_name(&root),
                    root,
                    is_current: false,
                    tasks,
                });
            }
        }

        projects
    }

    pub(super) fn task_monitor_body(&self, embedded: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let mut projects = self.collect_monitored_projects(cx);
        let summary = summarize(&projects);
        let filter = self.chrome.docks.monitor_filter;
        let mut summary_bar = row()
            .flex_wrap()
            .flex_none()
            .gap(px(6.))
            .px_3()
            .py_2()
            .when(!embedded, |d| d.border_b_1().border_color(t.card_border));
        for (kind, count, unit, color) in [
            (None, summary.projects, "projectsUnit", None),
            (
                Some(Filter::Waiting),
                summary.waiting,
                "waitingUnit",
                Some(t.yellow),
            ),
            (
                Some(Filter::Error),
                summary.error,
                "errorUnit",
                Some(t.remove),
            ),
            (
                Some(Filter::Running),
                summary.running,
                "runningUnit",
                Some(t.accent),
            ),
            (
                Some(Filter::Completed),
                summary.completed,
                "completedUnit",
                Some(t.green),
            ),
        ] {
            if count == 0 && kind.is_some() && filter != kind {
                continue;
            }
            let selected = filter == kind;
            let hint = if kind.is_none() || selected {
                self.tm_label("showAll")
            } else {
                self.tm_label("filterBy")
                    .replace("{{status}}", &self.tm_label(unit))
            };
            summary_bar = summary_bar.child(
                stat_pill(t, color, count, self.tm_label(unit))
                    .id(unit)
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.active).border_color(t.accent))
                    .hover(move |s| s.border_color(t.accent))
                    .tooltip(tip(hint, t))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chrome.docks.monitor_filter = if selected { None } else { kind };
                        cx.notify();
                    })),
            );
        }
        if let Some(filter) = filter {
            filter.apply(&mut projects);
        }

        let mut body = col()
            .id((
                if embedded {
                    "aux-task-monitor-projects"
                } else {
                    "task-monitor-projects"
                },
                filter.map_or(0, |f| f as usize + 1),
            ))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .py_2()
            .gap_3();

        if projects.is_empty() && filter.is_some() {
            body = body.child(
                col()
                    .gap_2()
                    .p_2()
                    .child(ui::muted(t, self.tm_label("noMatches")))
                    .child(
                        ui::toggle_button(t, "monitor-reset", self.tm_label("showAll"), false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chrome.docks.monitor_filter = None;
                                cx.notify();
                            })),
                    ),
            );
        } else if projects.is_empty() {
            body = body.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(12.))
                    .text_color(t.tertiary)
                    .child(self.tm_label("noProjects")),
            );
        }

        for (pi, project) in projects.into_iter().enumerate() {
            let mut section = col().flex_none();
            let mut header = row()
                .id(("monitor-project", pi))
                .tooltip(tip(project.root.display().to_string(), t))
                .h(px(28.))
                .px_2()
                .gap_2()
                .text_size(px(12.))
                .text_color(t.muted)
                .child(symbol("files", 13.))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(project.name.clone()),
                );
            if project.is_current {
                header = header.child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(t.active)
                        .text_size(px(10.))
                        .text_color(t.accent)
                        .child(self.tm_label("current")),
                );
            }
            if self.background_owner(&project.root, cx).is_some() {
                let target = project.root.clone();
                header = header.child(
                    ui::icon_button(
                        t,
                        (
                            if embedded {
                                "aux-detach"
                            } else {
                                "monitor-detach"
                            },
                            pi,
                        ),
                        ControlSize::IconSm,
                        symbol("external", 13.),
                    )
                    .tooltip(tip(self.t("detachProject"), t))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.detach_project(target.clone(), cx);
                    })),
                );
            }
            let root = project.root.clone();
            header = header.child(
                ui::icon_button(
                    t,
                    (
                        if embedded {
                            "aux-project-close"
                        } else {
                            "monitor-project-close"
                        },
                        pi,
                    ),
                    ControlSize::IconSm,
                    symbol("close", 12.),
                )
                .tooltip(tip(self.tm_label("closeProject"), t))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.request_monitor_close(root.clone(), cx);
                })),
            );
            section = section.child(header);

            if project.tasks.is_empty() {
                section = section.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(px(12.))
                        .text_color(t.tertiary)
                        .child(self.tm_label("noTabs")),
                );
            } else {
                let active_index = project.tasks.iter().position(|t| t.active);
                for (ti, task) in project.tasks.into_iter().enumerate() {
                    let nav_root = project.root.clone();
                    let close_root = project.root.clone();
                    let sid = task.session_id;
                    let is_current = project.is_current;
                    let active = task.active;
                    let close_tip = self.tm_label("closeTask");

                    let mut right_slot = row()
                        .relative()
                        .w(px(24.))
                        .h(px(24.))
                        .justify_center()
                        .flex_none();

                    let group_name: &'static str = if embedded { "aux-tm-row" } else { "tm-row" };
                    let row_id = if embedded { "aux-tm-row" } else { "tm-row" };
                    let dot_id = if embedded { "aux-tm-dot" } else { "tm-dot" };
                    let close_id = if embedded { "aux-tm-close" } else { "tm-close" };

                    let feedback = task
                        .feedback
                        .map(|f| (f.activity, self.format_feedback_tip(task.agent, f)));
                    if let Some((activity, text)) = &feedback {
                        right_slot = right_slot.child(
                            div().group_hover(group_name, |s| s.invisible()).child(
                                ui::session_status_indicator(
                                    t,
                                    (dot_id, pi * 1000 + ti),
                                    *activity,
                                    text.clone(),
                                ),
                            ),
                        );
                    }

                    right_slot = right_slot.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(group_name, |s| s.visible())
                            .child(
                                ui::icon_button(
                                    t,
                                    (close_id, pi * 1000 + ti),
                                    ControlSize::IconSm,
                                    symbol("close", 12.),
                                )
                                .tooltip(tip(close_tip, t))
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.close_monitored_task(&close_root, sid, is_current, cx);
                                    },
                                )),
                            ),
                    );

                    section = section.child(
                        row()
                            .id((row_id, pi * 1000 + ti))
                            .when_some(feedback, |d, (_, text)| d.tooltip(tip(text, t)))
                            .join_rows(
                                group_name,
                                ti,
                                |i| (Some(i) == active_index).then_some(t.hover),
                                t.hover,
                            )
                            .min_h(px(34.))
                            .w_full()
                            .px_2()
                            .gap_2()
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(if active { t.text } else { t.muted })
                            .when(active, |d| d.bg(t.hover))
                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                            .child(agent_icon(task.agent))
                            .child(div().flex_1().truncate().child(task.label))
                            .child(right_slot)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.chrome.menu = None;
                                this.navigate_monitored_task(nav_root.clone(), sid, cx);
                            })),
                    );
                }
            }
            body = body.child(section);
        }

        col().w_full().h_full().child(summary_bar).child(body)
    }

    pub(super) fn open_notification(
        &mut self,
        target: crate::notifications::Target,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        use crate::database::projects::key;
        if key(&self.project.root) != target.project {
            let Some(root) = self
                .terminals
                .keys()
                .chain(self.task_snapshots.keys())
                .find(|root| key(root) == target.project)
                .cloned()
            else {
                return;
            };
            self.switch(root, cx);
        }
        let Some(sid) = target.session_id(&self.project.root, &self.project.model.sessions) else {
            return;
        };
        self.chrome.menu = None;
        self.navigate_monitored_task(self.project.root.clone(), sid, cx);
        self.focus.focus(w, cx);
    }

    pub(super) fn navigate_monitored_task(
        &mut self,
        root: PathBuf,
        sid: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(peer) = self.owner(&root, cx) {
            self.focus_peer(
                peer,
                move |other, cx| other.navigate_monitored_task(root, sid, cx),
                cx,
            );
            return;
        }
        if self.project.root != root {
            self.switch(root.clone(), cx);
            if self.project.root != root {
                return;
            }
        }
        self.tools.page = None;
        if self.chrome.docks.activate_session(sid) {
            self.mark_active_session_read(cx);
            cx.notify();
            return;
        }
        self.chrome.docks.detach(sid);
        self.chrome.docks.focus = None;
        self.project.model.resume(sid);
        self.mark_active_session_read(cx);
        self.changed(cx);
    }

    pub(super) fn request_monitor_close(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        if let Some(peer) = self.owner(&root, cx) {
            self.focus_peer(
                peer,
                move |other, cx| other.confirm_monitor_close(root, cx),
                cx,
            );
        } else {
            self.confirm_monitor_close(root, cx);
        }
        cx.notify();
    }

    fn confirm_monitor_close(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if !self.owns(&root)
            || crate::project_windows::opening(cx)
            || self.editors.exit.is_some()
            || self.chrome.confirm.is_some()
            || self.chrome.close_dialog.is_some()
            || self.chrome.project_open.is_some()
            || self.chrome.project_form.is_some()
            || crate::lifecycle::exiting(cx)
        {
            self.toast(ui::Toast::Warning, self.tm_label("closeProjectFailed"), cx);
            return;
        }
        if self.project.root == root && self.background_root().is_none() {
            // 即使偏好为隐藏，也允许从监控面板明确关闭项目，默认不改偏好。
            self.chrome.close_dialog = Some(false);
            cx.notify();
            return;
        }
        let detail = self
            .t("stopProjectHint")
            .replace("{{path}}", &root.display().to_string());
        self.show_confirm(
            self.tm_label("closeProject"),
            Some(detail),
            self.t("cancel"),
            self.tm_label("closeProject"),
            crate::confirm::ConfirmTone::Danger,
            move |this, w, cx| {
                if !this.owns(&root) || crate::lifecycle::exiting(cx) {
                    return;
                }
                if this.project.root == root {
                    this.editors.exit = Some(crate::editor::Exit::CloseProject);
                    if !this.drain_editors() {
                        this.editors.exit = None;
                        this.finish_monitor_close(w, cx);
                    }
                } else {
                    this.release_background(&root, cx);
                }
            },
            cx,
        );
    }

    fn background_root(&self) -> Option<PathBuf> {
        self.terminals
            .iter()
            .filter(|(_, terms)| !terms.is_empty())
            .map(|(root, _)| root)
            .chain(self.task_snapshots.keys())
            .filter(|p| **p != self.project.root)
            .min_by_key(|p| !p.is_dir())
            .cloned()
    }

    pub(super) fn finish_monitor_close(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(next) = self.background_root() else {
            self.quit_immediately(w, cx);
            return;
        };
        let root = self.project.root.clone();
        self.switch(next.clone(), cx);
        if self.project.root == next {
            self.release_background(&root, cx);
        } else {
            self.toast(ui::Toast::Error, self.tm_label("closeProjectFailed"), cx);
        }
    }

    fn release_background(&mut self, root: &Path, cx: &mut Context<Self>) {
        if root == self.project.root {
            return;
        }
        let mut uuids = HashSet::new();
        if let Some(tasks) = self.task_snapshots.remove(root) {
            uuids.extend(tasks.into_iter().map(|m| m.session_uuid));
        }
        self.runners.remove(root);
        if let Some(terms) = self.terminals.remove(root) {
            crate::persistence::wake_restore(cx);
            for term in terms.into_values() {
                uuids.insert(term.read(cx).session_uuid().to_owned());
                term.read(cx).stop();
            }
        }
        for uuid in uuids.into_iter().filter(|s| !s.is_empty()) {
            self.session_status.remove(&uuid);
            self.attention.remove(&uuid);
            if let Some(server) = &self.hook_ingest {
                server.runtime.reset_session(&uuid);
            }
        }
        cx.notify();
    }

    pub(super) fn close_monitored_task(
        &mut self,
        root: &Path,
        sid: usize,
        is_current: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(peer) = self.owner(root, cx) {
            let path = root.to_owned();
            peer.update(cx, |other, cx| {
                other.close_local_task(&path, sid, other.project.root == path, cx);
            });
            cx.notify();
            return;
        }
        self.close_local_task(root, sid, is_current, cx);
    }

    fn close_local_task(
        &mut self,
        root: &Path,
        sid: usize,
        is_current: bool,
        cx: &mut Context<Self>,
    ) {
        if is_current {
            self.remove_process(sid, false, cx);
            // 若该会话在当前窗格标签中打开，一并关闭其标签
            let target = self.project.model.panes.iter().find_map(|p| {
                p.tabs
                    .iter()
                    .position(|tab| tab.session == Some(sid))
                    .map(|idx| (p.id, idx))
            });
            if let Some((pane_id, idx)) = target {
                self.close_tab(pane_id, idx, cx);
            }
        } else {
            if let Some(map) = self.terminals.get_mut(root) {
                map.remove(&sid);
            }
            if let Some(cached) = self.task_snapshots.get_mut(root) {
                if let Some(pos) = cached.iter().position(|m| m.session_id == sid) {
                    let removed = cached.remove(pos);
                    if !removed.session_uuid.is_empty() {
                        if let Some(server) = &self.hook_ingest {
                            server.runtime.reset_session(&removed.session_uuid);
                        }
                        self.session_status.remove(&removed.session_uuid);
                    }
                }
                if cached.is_empty() {
                    self.task_snapshots.remove(root);
                }
            }
            cx.notify();
        }
    }
}

pub(crate) type TaskSnapshotMap = HashMap<PathBuf, Vec<CachedTaskMeta>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_and_sorts_cross_project_tasks() {
        let mut projects = vec![
            MonitoredProject {
                root: PathBuf::from("E:\\zeta"),
                name: "zeta".into(),
                is_current: false,
                tasks: vec![
                    MonitoredTask {
                        session_id: 1,
                        agent: Agent::Claude,
                        label: "Claude 10:00:00".into(),
                        feedback: Some(SessionFeedback {
                            activity: CliActivity::Running,
                            detail: None,
                        }),
                        active: false,
                    },
                    MonitoredTask {
                        session_id: 2,
                        agent: Agent::Codex,
                        label: "Codex 10:01:00".into(),
                        feedback: Some(SessionFeedback {
                            activity: CliActivity::Permission,
                            detail: Some("permission"),
                        }),
                        active: false,
                    },
                ],
            },
            MonitoredProject {
                root: PathBuf::from("E:\\alpha"),
                name: "Alpha".into(),
                is_current: true,
                tasks: vec![
                    MonitoredTask {
                        session_id: 3,
                        agent: Agent::Claude,
                        label: "Claude 10:02:00".into(),
                        feedback: Some(SessionFeedback {
                            activity: CliActivity::Completed {
                                unread: true,
                                seen_until_ms: None,
                            },
                            detail: None,
                        }),
                        active: true,
                    },
                    MonitoredTask {
                        session_id: 4,
                        agent: Agent::Qoder,
                        label: "Qoder 10:03:00".into(),
                        feedback: Some(SessionFeedback {
                            activity: CliActivity::Error,
                            detail: Some("error"),
                        }),
                        active: false,
                    },
                ],
            },
        ];

        sort_projects(&mut projects);
        assert_eq!(projects[0].name, "Alpha");
        assert_eq!(projects[1].name, "zeta");

        for filter in [Filter::Running, Filter::Waiting, Filter::Completed, Filter::Error] {
            let mut visible = projects.clone();
            filter.apply(&mut visible);
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].tasks.len(), 1);
            assert_eq!(Filter::of(visible[0].tasks[0].feedback.expect("feedback").activity), filter);
        }
        assert_eq!(Filter::of(CliActivity::Permission), Filter::Waiting);
        let summary = summarize(&projects);
        assert_eq!(
            summary,
            TaskSummary {
                projects: 2,
                running: 1,
                waiting: 1,
                completed: 1,
                completed_unread: 1,
                error: 1,
            }
        );
    }
}
