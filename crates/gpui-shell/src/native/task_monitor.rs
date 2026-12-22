//! 标题栏跨项目任务监控按钮与弹层（对齐原版 `TaskMonitorPopover`）。
use crate::ui::JoinRows;
use super::{
    hook_ingest::CliActivity,
    hook_ingest_core,
    model::Agent,
    shell::{agent_icon, symbol, tip, Popup},
    terminal::Status,
    ui::{self, col, row, tokens, ControlSize},
    Workbench,
};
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
    pub activity: Option<CliActivity>,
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
            match task.activity {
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

fn stat_pill(t: crate::style::Theme, color: Option<Rgba>, count: usize, unit: String) -> Div {
    let (bg, border, fg) = match color {
        Some(c) => (
            Rgba { a: 0.12, ..c },
            Rgba { a: 0.28, ..c },
            c,
        ),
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
        .text_color(fg)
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

    pub(super) fn snapshot_current_project_tasks(&mut self) {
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
        let mut projects = Vec::new();
        let current_root = self.project.root.clone();
        let m = &self.project.model;
        let active_session = self.chrome.docks.focus.or(m.pane(m.active).tab().session);

        // 1. 当前项目（实时读取打开的 AI 智能体标签）
        let mut seen = HashSet::new();
        let mut current_tasks = Vec::new();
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
                let activity = self.session_feedback(session, cx);
                current_tasks.push(MonitoredTask {
                    session_id: sid,
                    agent: session.agent,
                    label: session.label(),
                    activity,
                    active: active_session == Some(sid),
                });
            }
        }
        for sid in self.chrome.docks.aux_sessions() {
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
                activity,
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
            if *root != current_root && terms.values().any(|t| t.read(cx).status.running()) {
                bg_roots.insert(root.clone());
            }
        }
        for root in bg_roots {
            let Some(cached) = self.task_snapshots.get(&root) else {
                continue;
            };
            let mut tasks = Vec::new();
            for meta in cached {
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
                        activity,
                        active: false,
                    });
                }
            }
            if !tasks.is_empty() {
                projects.push(MonitoredProject {
                    name: project_display_name(&root),
                    root,
                    is_current: false,
                    tasks,
                });
            }
        }

        sort_projects(&mut projects);
        projects
    }

    pub(super) fn task_monitor_header(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        let open = matches!(self.chrome.menu, Some((Popup::TaskMonitor, ..)));
        let projects = self.collect_monitored_projects(cx);
        let summary = summarize(&projects);
        let badge = if summary.error > 0 {
            Some((t.remove, summary.error))
        } else if summary.waiting > 0 {
            Some((t.yellow, summary.waiting))
        } else if summary.running > 0 {
            Some((t.accent, summary.running))
        } else if summary.completed_unread > 0 {
            Some((t.green, summary.completed_unread))
        } else {
            None
        };

        let mut trigger = row()
            .id("task-monitor-trigger")
            .h(px(28.))
            .px(px(8.))
            .gap(px(5.))
            .rounded(px(tokens::RADIUS_CONTROL))
            .cursor_pointer()
            .text_color(if open { t.accent } else { t.muted })
            .when(open, |d| d.bg(t.active))
            .hover(move |s| s.bg(t.hover).text_color(t.text))
            .when(!open, |d| d.tooltip(tip(self.tm_label("title"), t)))
            .child(symbol("grid", 14.));

        if let Some((color, count)) = badge {
            trigger = trigger.child(
                row()
                    .gap(px(3.))
                    .child(div().size(px(6.)).rounded_full().bg(color))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color)
                            .child(count.to_string()),
                    ),
            );
        }

        self.menu_button(trigger, crate::shell::MenuTrigger::Monitor, cx)
    }

    pub(super) fn task_monitor_menu(&self, cx: &Context<Self>) -> Div {
        self.task_monitor_body(false, cx)
    }

    pub(super) fn task_monitor_body(&self, embedded: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let projects = self.collect_monitored_projects(cx);
        let summary = summarize(&projects);

        let mut summary_bar = row()
            .flex_wrap()
            .gap(px(6.))
            .px_3()
            .py_2()
            .when(!embedded, |d| d.border_b_1().border_color(t.card_border))
            .child(stat_pill(
                t,
                None,
                summary.projects,
                self.tm_label("projectsUnit"),
            ));
        if summary.running > 0 {
            summary_bar = summary_bar.child(stat_pill(
                t,
                Some(t.accent),
                summary.running,
                self.tm_label("runningUnit"),
            ));
        }
        if summary.waiting > 0 {
            summary_bar = summary_bar.child(stat_pill(
                t,
                Some(t.yellow),
                summary.waiting,
                self.tm_label("waitingUnit"),
            ));
        }
        if summary.error > 0 {
            summary_bar = summary_bar.child(stat_pill(
                t,
                Some(t.remove),
                summary.error,
                self.tm_label("errorUnit"),
            ));
        }
        if summary.completed > 0 {
            summary_bar = summary_bar.child(stat_pill(
                t,
                Some(t.green),
                summary.completed,
                self.tm_label("completedUnit"),
            ));
        }

        let mut body = col()
            .id(if embedded {
                "aux-task-monitor-projects"
            } else {
                "task-monitor-projects"
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .py_2()
            .gap_3();

        if projects.is_empty() {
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
            let mut section = col();
            let mut header = row()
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

                    if let Some(activity) = task.activity {
                        right_slot = right_slot.child(
                            div()
                                .group_hover(group_name, |s| s.invisible())
                                .child(ui::session_status_indicator(
                                    t,
                                    (dot_id, pi * 1000 + ti),
                                    activity,
                                    self.feedback_tip(task.agent, activity, ""),
                                )),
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
                                    move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.close_monitored_task(
                                            &close_root,
                                            sid,
                                            is_current,
                                            w,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    );

                    section = section.child(
                        row()
                            .id((row_id, pi * 1000 + ti))
                            .when_some(task.activity, |d, state| {
                                d.tooltip(tip(self.feedback_tip(task.agent, state, ""), t))
                            })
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

    fn navigate_monitored_task(&mut self, root: PathBuf, sid: usize, cx: &mut Context<Self>) {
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

    fn close_monitored_task(
        &mut self,
        root: &Path,
        sid: usize,
        is_current: bool,
        _w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if is_current {
            self.remove_process(sid, false, cx);
            // 若该会话在当前窗格标签中打开，一并关闭其标签
            let target = self
                .project
                .model
                .panes
                .iter()
                .find_map(|p| {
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
                        activity: Some(CliActivity::Running),
                        active: false,
                    },
                    MonitoredTask {
                        session_id: 2,
                        agent: Agent::Codex,
                        label: "Codex 10:01:00".into(),
                        activity: Some(CliActivity::Permission),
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
                        activity: Some(CliActivity::Completed {
                            unread: true,
                            seen_until_ms: None,
                        }),
                        active: true,
                    },
                    MonitoredTask {
                        session_id: 4,
                        agent: Agent::Qoder,
                        label: "Qoder 10:03:00".into(),
                        activity: Some(CliActivity::Error),
                        active: false,
                    },
                ],
            },
        ];

        sort_projects(&mut projects);
        assert_eq!(projects[0].name, "Alpha");
        assert_eq!(projects[1].name, "zeta");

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
