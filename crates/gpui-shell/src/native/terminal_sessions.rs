use super::{
    hook_ingest::{self, CliActivity, HookEvent, SessionRuntimeStatus},
    hook_ingest_core,
    model::{self, Agent, Session},
    shell::{sized_session_icon, symbol},
    style::CODE,
    terminal::{Event, HookEnv, Status, Terminal},
    ui::{self, ButtonVariant, ControlSize},
    Workbench,
};
use gpui::{div, prelude::*, px, App, Context, Div, Entity, FontWeight, Rgba, Window};
use std::{
    collections::{HashMap, HashSet},
    io::BufRead,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

// 详情由会话所属窗口解析，显示窗口再按自己的语言生成提示。
#[derive(Clone, Copy, Debug)]
pub(super) struct SessionFeedback {
    pub activity: CliActivity,
    pub detail: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CloseDialogSpec {
    title: &'static str,
    message: &'static str,
    action: &'static str,
    action_variant: ButtonVariant,
    show_project: bool,
}

fn should_prompt_close(live: usize) -> bool {
    live > 0
}

fn close_dialog_spec(live: usize, last_window: bool) -> CloseDialogSpec {
    match (live, last_window) {
        (0, true) => CloseDialogSpec {
            title: "closeQuitTitle",
            message: "closeLastIdle",
            action: "closeQuitIdle",
            action_variant: ButtonVariant::Secondary,
            show_project: false,
        },
        (0, false) => CloseDialogSpec {
            title: "closeTitle",
            message: "closeIdle",
            action: "closeTitle",
            action_variant: ButtonVariant::Secondary,
            show_project: true,
        },
        (1, true) => CloseDialogSpec {
            title: "closeLiveTitleOne",
            message: "closeLastOne",
            action: "closeQuitNow",
            action_variant: ButtonVariant::Danger,
            show_project: false,
        },
        (1, false) => CloseDialogSpec {
            title: "closeLiveTitleOne",
            message: "closeOne",
            action: "closeNow",
            action_variant: ButtonVariant::Danger,
            show_project: true,
        },
        (_, true) => CloseDialogSpec {
            title: "closeLiveTitleMany",
            message: "closeLastMany",
            action: "closeQuitNow",
            action_variant: ButtonVariant::Danger,
            show_project: false,
        },
        (_, false) => CloseDialogSpec {
            title: "closeLiveTitleMany",
            message: "closeMany",
            action: "closeNow",
            action_variant: ButtonVariant::Danger,
            show_project: true,
        },
    }
}

fn normalize_path_key(path: &Path) -> String {
    let canonical = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn read_codex_rollout_meta(path: &Path, cutoff: SystemTime) -> Option<(String, String)> {
    let file = std::fs::File::open(path).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if parsed.get("type").and_then(|v| v.as_str()) != Some("session_meta") {
        return None;
    }
    let payload = parsed.get("payload")?;
    // 旧对话继续输出也会更新文件修改时间，不能绑定到新标签。
    if let Some(timestamp) = payload.get("timestamp").and_then(|v| v.as_str()) {
        let created = chrono::DateTime::parse_from_rfc3339(timestamp).ok()?;
        if SystemTime::from(created) < cutoff {
            return None;
        }
    }
    let id = payload.get("id")?.as_str()?.trim();
    let cwd = payload.get("cwd")?.as_str()?.trim();
    if !model::valid_session_id(id) || cwd.is_empty() {
        return None;
    }
    Some((id.to_owned(), cwd.to_owned()))
}

fn discover_codex_session_id(
    codex_home: &Path,
    target_cwd: &Path,
    started_at: SystemTime,
    taken: &HashSet<String>,
) -> Option<String> {
    let sessions_root = codex_home.join("sessions");
    let target = normalize_path_key(target_cwd);
    let cutoff = started_at
        .checked_sub(Duration::from_secs(5))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let now = chrono::Local::now().date_naive();
    let mut best: Option<(SystemTime, String)> = None;
    for offset in [0i64, 1] {
        let Some(date) = now.checked_sub_days(chrono::Days::new(offset as u64)) else {
            continue;
        };
        let dir = sessions_root
            .join(date.format("%Y").to_string())
            .join(date.format("%m").to_string())
            .join(date.format("%d").to_string());
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
                continue;
            }
            let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if modified < cutoff {
                continue;
            }
            let Some((id, cwd)) = read_codex_rollout_meta(&path, cutoff) else {
                continue;
            };
            if taken.contains(&id) || normalize_path_key(Path::new(&cwd)) != target {
                continue;
            }
            if best.as_ref().is_none_or(|(prev, _)| modified > *prev) {
                best = Some((modified, id));
            }
        }
    }
    best.map(|(_, id)| id)
}

// 运行时句柄不进入 SQLite。项目内 ID 可以重复，必须以项目根路径隔离。
pub(super) type Registry = HashMap<PathBuf, HashMap<usize, Entity<Terminal>>>;
impl Workbench {
    pub(super) fn launch_new(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(s) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
            let mode = self.agent_panel.permission_mode(s.agent);
            let raw = self.agent_panel.extra_args(s.agent).to_owned();
            s.permission_mode = Some(mode);
            s.yolo = mode == crate::agent_options::PermissionMode::Yolo;
            s.options = self.agent_panel.options(s.agent);
            s.extra_args = crate::agent_options::tokenize_extra_args(&raw).unwrap_or_default();
            s.extra_args_raw = raw;
        }
        self.launch(id, cx);
    }
    pub(super) fn terminal(&self, id: usize) -> Option<&Entity<Terminal>> {
        self.terminals.get(&self.project.root)?.get(&id)
    }
    pub(super) fn active_terminal(&self) -> Option<&Entity<Terminal>> {
        let m = &self.project.model;
        self.terminal(self.chrome.docks.focus.or(m.pane(m.active).tab().session)?)
    }
    pub(super) fn live_count(&self, cx: &App) -> usize {
        self.terminals
            .values()
            .flat_map(|v| v.values())
            .filter(|t| t.read(cx).status.running())
            .count()
    }
    pub(super) fn launch(&mut self, id: usize, cx: &mut Context<Self>) {
        if self
            .terminal(id)
            .is_some_and(|t| t.read(cx).status.running())
        {
            return;
        }
        let Some(s) = self.project.model.session(id).filter(|s| !s.archived) else {
            return;
        };
        self.launch_term(id, s.cwd.clone(), s.agent, s.effort, None, cx)
    }
    pub(super) fn launch_term(
        &mut self,
        id: usize,
        cwd: PathBuf,
        agent: model::Agent,
        effort: usize,
        script: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let root = self.project.root.clone();
        // 恢复未绑定的旧标签时只接受该终端的 hook 回报，避免按目录和
        // 修改时间误绑同时恢复的另一个 Codex 对话。
        let needs_codex_capture = agent == Agent::Codex
            && self.project.model.session(id).is_some_and(|s| {
                !s.launched_once && !s.session_uuid.is_empty() && s.agent_session_id.is_none()
            });
        if let Some(s) = self
            .project
            .model
            .sessions
            .iter_mut()
            .find(|s| s.id == id && s.agent == agent)
        {
            if s.session_uuid.is_empty() {
                s.session_uuid = model::new_uuid();
            }
        }
        let session_uuid = self
            .project
            .model
            .session(id)
            .filter(|s| s.agent == agent)
            .map(|s| s.session_uuid.clone())
            .unwrap_or_default();
        let is_ai_agent = !matches!(agent, Agent::PowerShell | Agent::Cmd);
        let hook_env = if is_ai_agent && !session_uuid.is_empty() {
            self.hook_ingest.as_ref().map(|server| {
                server.runtime.reset_session(&session_uuid);
                self.session_status.remove(&session_uuid);
                HookEnv {
                    session_id: session_uuid.clone(),
                    project_path: root.clone(),
                    port: server.config.port,
                    token: server.config.token.clone(),
                }
            })
        } else {
            None
        };
        if is_ai_agent && !matches!(agent, Agent::OpenCode | Agent::Pi) {
            self.ensure_agent_hook_async(agent, cx);
        }
        let session_args = self
            .project
            .model
            .session(id)
            .filter(|s| s.agent == agent)
            .map(|s| {
                let resume = script.is_none() && s.can_resume_memory();
                s.resume_args(resume)
            })
            .unwrap_or_default();
        let record = is_ai_agent
            && script.is_none()
            && !session_uuid.is_empty()
            && self.project.preferences.restore_tabs;
        let started_at = SystemTime::now();
        let shell_id = self
            .project
            .model
            .session(id)
            .filter(|s| s.agent == agent)
            .and_then(|s| s.shell_id.clone());
        match Terminal::start(
            root.clone(),
            cwd.clone(),
            agent,
            effort,
            self.project.palette,
            self.labels.clone(),
            script,
            self.project
                .model
                .session(id)
                .filter(|s| s.agent == agent)
                .map(|s| {
                    let mode = s.permission_mode.unwrap_or(if s.yolo {
                        crate::agent_options::PermissionMode::Yolo
                    } else {
                        crate::agent_options::PermissionMode::Manual
                    });
                    if !s.extra_args.is_empty() {
                        crate::agent_options::resolve_launch_tokens(
                            agent,
                            mode,
                            &s.options,
                            &s.extra_args,
                            effort,
                        )
                        .args
                    } else {
                        crate::agent_options::resolve_launch(
                            agent,
                            mode,
                            &s.options,
                            &s.extra_args_raw,
                            effort,
                        )
                        .args
                    }
                })
                .unwrap_or_default(),
            session_args,
            hook_env,
            shell_id,
            &self.project.preferences,
            cx,
        ) {
            Ok(term) => {
                if let Some(s) = self
                    .project
                    .model
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == id && s.agent == agent)
                {
                    if !s.launched_once {
                        s.launched_once = true;
                        self.changed(cx);
                    }
                }
                let owner = cx.weak_entity();
                term.update(cx, |t, _| {
                    t.owner = Some(owner);
                    t.apply_display(&self.project.preferences);
                    t.set_paste_session(&session_uuid);
                    if self
                        .project
                        .model
                        .session(id)
                        .is_some_and(|s| s.needs_first_title())
                    {
                        t.capture_first_title();
                    }
                    if record {
                        t.record_history(&root, &session_uuid);
                    }
                });
                self.terminals
                    .entry(root.clone())
                    .or_default()
                    .insert(id, term.clone());
                if needs_codex_capture {
                    self.capture_codex_session(root.clone(), id, cwd.clone(), started_at, cx);
                }
                let exit_cwd = cwd;
                let exit_uuid = session_uuid;
                // 订阅跟随终端实体。拆窗后由新工作台接收事件，旧窗口销毁也不会断开。
                App::subscribe(cx, &term, move |source, event: &Event, cx| {
                    let Some(owner) = source.read(cx).owner.as_ref().and_then(|v| v.upgrade())
                    else {
                        return;
                    };
                    owner.update(cx, |this, cx| {
                        if this.terminals.get(&root).and_then(|m| m.get(&id)) != Some(&source) {
                            return;
                        }
                        if let Event::CommandFinished(duration, exit) = event {
                            if !exit_uuid.is_empty() {
                                this.notify_command(&root, id, &exit_uuid, *duration, *exit);
                            }
                            cx.notify();
                            return;
                        }
                        if let Event::Title(title) = event {
                            if this.project.root == root && this.terminal(id) == Some(&source) {
                                this.apply_first_title(id, title, cx);
                                // Codex 可能等到首条输入才创建会话文件。
                                if agent == Agent::Codex {
                                    if this
                                        .project
                                        .model
                                        .session(id)
                                        .is_some_and(|s| s.agent_session_id.is_some())
                                    {
                                        this.watch_titles(cx);
                                    } else if needs_codex_capture {
                                        this.capture_codex_session(
                                            root.clone(),
                                            id,
                                            exit_cwd.clone(),
                                            started_at,
                                            cx,
                                        );
                                    }
                                }
                            }
                            return;
                        }
                        if let Event::Input(signal) = event {
                            this.handle_terminal_input(&root, id, &source, *signal, cx);
                            return;
                        }
                        if matches!(event, Event::State) {
                            crate::persistence::wake_restore(cx);
                        }
                        if matches!(event, Event::State) && !source.read(cx).status.running() {
                            if !exit_uuid.is_empty() {
                                if let Some(server) = &this.hook_ingest {
                                    server.runtime.reset_session(&exit_uuid);
                                }
                                this.session_status.remove(&exit_uuid);
                            }
                            if this.project.root != root {
                                cx.notify();
                                return;
                            }
                            if let Some(job) = this.chrome.docks.jobs.iter().find(|job| job.id == id && !job.stopped()) {
                                let state = &source.read(cx).status;
                                let detail = match state {
                                    Status::Exited(code) => format!("{} · {code}", this.t("exited")),
                                    Status::Failed(message) => message.clone(),
                                    _ => return,
                                };
                                this.chrome.notices.job(job.label().to_owned(), detail, !matches!(state, Status::Exited(0)), id);
                                cx.notify();
                                return;
                            }
                            this.project.model.touch_session(id);
                            if needs_codex_capture
                                && this
                                    .project
                                    .model
                                    .session(id)
                                    .is_some_and(|s| s.agent_session_id.is_none())
                            {
                                this.capture_codex_session_once(
                                    root.clone(),
                                    id,
                                    exit_cwd.clone(),
                                    started_at,
                                    cx,
                                );
                            }
                            if this.project.preferences.notify_exit {
                                if let Some(s) = this.project.model.session(id) {
                                    this.toast(
                                        crate::ui::Toast::Info,
                                        format!("{} · {}", this.t("terminalEnded"), s.label()),
                                        cx,
                                    );
                                }
                            }
                            this.changed(cx);
                        }
                        if this.project.root == root && this.terminal(id) == Some(&source) {
                            if matches!(event, Event::Dropped | Event::ContextMenu(_)) {
                                this.chrome.files.focused = false;
                                this.tools.commit_focus = false;
                                let m = &mut this.project.model;
                                if let Some(pane) =
                                    m.panes.iter().find(|p| p.tab().session == Some(id))
                                {
                                    m.active = pane.id;
                                    this.chrome.docks.focus = None;
                                } else if this.chrome.docks.contains_session(id) {
                                    this.chrome.docks.focus = Some(id);
                                }
                            }
                            if let Event::Confirm {
                                title,
                                detail,
                                cancel,
                                confirm,
                                text,
                            } = event
                            {
                                let title = title.clone();
                                let detail = detail.clone();
                                let cancel = cancel.clone();
                                let confirm = confirm.clone();
                                let text = text.clone();
                                let source = source.clone();
                                this.show_confirm(
                                    title,
                                    detail,
                                    cancel,
                                    confirm,
                                    crate::confirm::ConfirmTone::Primary,
                                    move |this, _, cx| {
                                        if this.terminal(id) == Some(&source) {
                                            source.update(cx, |term, cx| term.send(text, cx));
                                        }
                                    },
                                    cx,
                                );
                            }
                            this.terminal_event(&source, event, cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(e) => self.failure = Some(format!("{} · {e}", self.t("launchError"))),
        }
        cx.notify();
    }

    fn notify_command(&mut self, root: &Path, id: usize, uuid: &str, duration: Duration, exit: Option<i32>) {
        use crate::notifications::{dispatch, format_duration, NoticeKind};
        let prefs = &self.project.preferences;
        let n = &prefs.notifications;
        let current = self.project.root == root;
        let model = &self.project.model;
        let observed = current
            && self.window_active
            && self
                .chrome
                .docks
                .focus
                .or(model.pane(model.active).tab().session)
                == Some(id);
        if observed
            || !n.terminal_completion_enabled
            || duration.as_millis() < n.terminal_completion_threshold_ms as u128
        {
            return;
        }
        let (prefix, kind) = match exit {
            Some(0) => ("success", NoticeKind::Completed),
            Some(_) => ("failure", NoticeKind::Error),
            None => ("unknown", NoticeKind::Attention),
        };
        let labels = &self.labels["prefs"]["notifications"]["terminalCompletion"];
        let session = model
            .session(id)
            .filter(|_| current)
            .map(|s| s.label())
            .unwrap_or_else(|| {
                labels["defaultSession"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            });
        let title = labels[format!("{prefix}Title")]
            .as_str()
            .unwrap_or_default()
            .replace("{{session}}", &session);
        let body = labels[format!("{prefix}Body")]
            .as_str()
            .unwrap_or_default()
            .replace(
                "{{duration}}",
                &format_duration(&self.labels, duration.as_millis() as i64, true),
            )
            .replace("{{exitCode}}", &exit.unwrap_or_default().to_string());
        if current {
            self.chrome.notices.command(title.clone(), body.clone(), exit != Some(0), uuid.to_owned());
        }
        if !prefs.system_notification {
            return;
        }
        dispatch(
            (
                self.notification_tx.clone(),
                crate::notifications::Target {
                    project: crate::database::projects::key(root),
                    uuid: uuid.to_owned(),
                },
            ),
            !self.window_active,
            prefs.sound_enabled,
            n.sound_for(kind).to_owned(),
            title,
            body,
            None,
        );
    }

    fn taken_codex_ids(&self, exclude_id: usize) -> HashSet<String> {
        self.project
            .model
            .sessions
            .iter()
            .filter(|s| s.id != exclude_id && !s.archived && s.agent == Agent::Codex)
            .filter_map(|s| s.agent_session_id.clone())
            .collect()
    }
    fn capture_codex_session_once(
        &mut self,
        root: PathBuf,
        id: usize,
        cwd: PathBuf,
        started_at: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let Ok(codex_home) = crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex)
        else {
            return;
        };
        let taken = self.taken_codex_ids(id);
        let source = self.terminal(id).cloned();
        let task = cx.background_spawn(async move {
            discover_codex_session_id(&codex_home, &cwd, started_at, &taken)
        });
        cx.spawn(async move |this, cx| {
            let Some(found) = task.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.project.root != root || this.terminal(id) != source.as_ref() {
                    return;
                }
                if this.taken_codex_ids(id).contains(&found) {
                    return;
                }
                if let Some(s) = this
                    .project
                    .model
                    .sessions
                    .iter_mut()
                    .find(|s| s.id == id && s.agent == Agent::Codex && s.agent_session_id.is_none())
                {
                    s.agent_session_id = Some(found);
                    this.watch_titles(cx);
                    this.changed(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn capture_codex_session(
        &mut self,
        root: PathBuf,
        id: usize,
        cwd: PathBuf,
        started_at: SystemTime,
        cx: &mut Context<Self>,
    ) {
        let source = self.terminal(id).map(Entity::entity_id);
        cx.spawn(async move |this, cx| {
            for wait_secs in [1u64, 2, 6, 12] {
                cx.background_executor()
                    .timer(Duration::from_secs(wait_secs))
                    .await;
                let done = this
                    .update(cx, |this, cx| {
                        if this.project.root != root
                            || this.terminal(id).map(Entity::entity_id) != source
                        {
                            return true;
                        }
                        let Some(s) = this.project.model.session(id) else {
                            return true;
                        };
                        if s.agent != Agent::Codex || s.agent_session_id.is_some() {
                            return true;
                        }
                        this.capture_codex_session_once(
                            root.clone(),
                            id,
                            cwd.clone(),
                            started_at,
                            cx,
                        );
                        false
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn park_project(&mut self, cx: &mut Context<Self>) {
        self.chrome.quick = None;
        if let Some(terms) = self.terminals.get(&self.project.root) {
            let mut jobs = Vec::with_capacity(terms.len());
            for term in terms.values() {
                jobs.push(term.update(cx, |term, _| {
                    term.park();
                    term.idle_compaction()
                }));
            }
            if !jobs.is_empty() {
                // 延迟一次，快速切回、进程已释放或输出忙时跳过，不占用 UI 线程。
                let delay = cx.background_executor().timer(Duration::from_secs(2));
                cx.background_spawn(async move {
                    delay.await;
                    for job in jobs {
                        job();
                    }
                })
                .detach();
            }
        }
    }

    pub(super) fn terminal_appearance(&self, cx: &mut Context<Self>) {
        for preview in self.history.values() {
            if let crate::terminal::recovery::Preview::Ready(view) = preview {
                view.update(cx, |t, cx| {
                    t.appearance(self.project.palette, self.labels.clone(), cx)
                });
            }
        }
        if let Some(terms) = self.terminals.get(&self.project.root) {
            for terminal in terms.values() {
                terminal.update(cx, |t, cx| {
                    t.apply_display(&self.project.preferences);
                    t.appearance(self.project.palette, self.labels.clone(), cx)
                });
            }
        }
    }
    pub(super) fn remove_process(&mut self, id: usize, archive: bool, cx: &mut Context<Self>) {
        if let Some(terms) = self.terminals.get_mut(&self.project.root) {
            terms.remove(&id);
        }
        self.restore_queue.retain(|&pending| pending != id);
        self.chrome.docks.detach(id);
        if let Some(session) = self.project.model.session(id) {
            self.session_status.remove(&session.session_uuid);
        }
        if archive && self.project.model.archive(id) {
            if let Some(session) = self.project.model.session(id) {
                let uuid = session.session_uuid.clone();
                self.set_attention(&crate::database::projects::key(&self.project.root), &uuid, None, hook_ingest_core::now_ms());
            }
            self.changed(cx);
            self.toast(ui::Toast::Success, self.t("sessionArchived"), cx);
        }
        cx.notify();
        crate::persistence::wake_restore(cx);
    }
    pub(super) fn stop_terminal(
        &mut self,
        id: usize,
        archive: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 归档会话与旧版 archiveSessionRuntime 一致，直接结束并归档（可在已归档会话中恢复）。
        if archive {
            self.remove_process(id, true, cx);
            return;
        }
        let Some(term) = self.terminal(id).filter(|t| t.read(cx).status.running()) else {
            self.remove_process(id, archive, cx);
            return;
        };
        let identity = term.entity_id();
        let title = self.t("confirmStop");
        let cancel = self.t("cancel");
        let confirm = self.t("stop");
        let _ = w;
        self.show_confirm(
            title,
            None,
            cancel,
            confirm,
            crate::confirm::ConfirmTone::Danger,
            move |this, _, cx| {
                if this.terminal(id).is_some_and(|t| t.entity_id() == identity) {
                    this.remove_process(id, archive, cx);
                }
            },
            cx,
        );
    }
    pub(crate) fn bg_label(&self, key: &str) -> String {
        self.labels["background"][key]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
    pub(super) fn hide_to_tray(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.flush() {
            self.chrome.close_dialog = None;
            cx.notify();
            return;
        }
        self.chrome.close_dialog = None;
        let show_text = self.t("trayShowAll");
        let quit_text = self.bg_label("trayQuit");
        if let Err(e) = crate::lifecycle::hide(self.view_id,&self.project.root,show_text,quit_text,cx){
            self.toast(ui::Toast::Error,format!("{} ({e})",self.t("trayUnavailable")),cx);
            return;
        }
        self.park_project(cx);
        crate::tray::hide_window(w);
        cx.notify();
    }
    pub(super) fn quit_immediately(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.prepare_quit(w, cx) {
            return;
        }
        w.remove_window();
    }
    fn prepare_quit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        use crate::confirm::{ConfirmAction, ConfirmDialog, ConfirmTone};
        if crate::lifecycle::exiting(cx) {return false;}
        self.chrome.close_dialog = None;
        self.editors.exit=Some(crate::editor::Exit::Quit);
        if self.drain_editors(){cx.notify();return false;}
        self.editors.exit=None;
        self.save_task = None;
        if self.flush() {
            if let Err(error) = self.database.remember_closed(&self.project.root) {
                eprintln!("save last closed project: {error}");
            }
            crate::lifecycle::forget(self.view_id,cx);
            self.terminals.clear();
            return true;
        }
        // 从托盘退出失败时，先恢复窗口再显示处理选项。
        self.restore_window(w,cx);
        let detail = match self.failure.as_deref() {
            Some("WORKSPACE_CONFLICT") => self.t("conflict"),
            _ => self.failure.clone().unwrap_or_default(),
        };
        self.show_confirm_choices(
            ConfirmDialog {
                title: self.t("unsaved"),
                detail: Some(format!("{detail}\n{}", self.t("quitTerminals"))),
                cancel: self.t("cancel"),
                actions: vec![
                    ConfirmAction {
                        label: self.bg_label("discardAndClose"),
                        tone: ConfirmTone::Danger,
                        run: Box::new(|this, w, cx| {
                            // 用户明确放弃时，避免 Drop 再次保存。
                            this.dirty = false;
                            this.quit_immediately(w, cx);
                        }),
                    },
                    ConfirmAction {
                        label: self.t("retry"),
                        tone: ConfirmTone::Primary,
                        run: Box::new(|this, w, cx| this.quit_immediately(w, cx)),
                    },
                ],
                default_action: 1,
                copy: None,
            },
            cx,
        );
        false
    }

    pub(super) fn confirm_quit(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.project.preferences.close_behavior {
            crate::database::CloseBehavior::Close => self.prepare_quit(w, cx),
            crate::database::CloseBehavior::Background => {
                self.hide_to_tray(w, cx);
                false
            }
            crate::database::CloseBehavior::Ask => {
                // 空闲窗口直接关闭，仅在仍有活跃本地会话时弹窗确认。
                if !should_prompt_close(self.live_count(cx)) {
                    return self.prepare_quit(w, cx);
                }
                self.chrome.close_dialog = Some(false);
                cx.notify();
                false
            }
        }
    }
    pub(super) fn close_modal(
        &self,
        remember: bool,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let width = (w - 32.).clamp(280., 500.);
        let cancel =
            |this: &mut Self, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.chrome.close_dialog = None;
                cx.notify();
            };
        let live = self.live_count(cx);
        let last = crate::project_windows::views(cx).len() == 1;
        let spec = close_dialog_spec(live, last);
        let count_text = live.to_string();
        let title = self
            .bg_label(spec.title)
            .replace("{{count}}", &count_text);
        let message = self.bg_label(spec.message);
        let project_name = self
            .project
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let header = ui::row_gap()
            .justify_between()
            .pl_5()
            .pr_4()
            .pt_4()
            .pb_2()
            .child(
                ui::row_gap()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ui::tokens::TEXT_TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(title),
                    )
                    .when(spec.show_project && !project_name.is_empty(), |d| {
                        d.child(
                            ui::muted(t, format!("· {project_name}"))
                                .min_w_0()
                                .truncate(),
                        )
                    }),
            )
            .child(
                ui::icon_button(
                    t,
                    "close-dismiss",
                    ControlSize::IconSm,
                    symbol("close", 16.),
                )
                .text_color(t.muted)
                .on_click(cx.listener(cancel)),
            );

        let remember_choice = ui::row()
            .id("close-remember")
            .gap_2()
            .items_start()
            .pt_2()
            .cursor_pointer()
            .child(div().pt(px(2.)).child(ui::checkbox(t, remember)))
            .child(
                ui::col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(ui::tokens::TEXT_BODY))
                            .line_height(px(20.))
                            .child(self.bg_label("remember")),
                    )
                    .child(
                        ui::muted(t, self.bg_label("rememberHint"))
                            .text_size(px(ui::tokens::TEXT_LABEL))
                            .line_height(px(17.)),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chrome.close_dialog = Some(!remember);
                cx.notify();
            }));
        let body = ui::col()
            .id("close-body")
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pb_5()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .line_height(px(20.))
                    .text_color(t.muted)
                    .child(message),
            )
            .child(remember_choice);

        let stop_button = ui::button(
            t,
            "close-stop-now",
            spec.action_variant,
            ControlSize::Regular,
            self.bg_label(spec.action),
        )
        .when(last, |b| b.tooltip(ui::tooltip(self.t("lastClosedHint"), t)))
        .on_click(cx.listener(move |this, _, w, cx| {
            if remember && !this.set_close_behavior(crate::database::CloseBehavior::Close, cx) {
                return;
            }
            this.quit_immediately(w, cx);
        }));
        let footer = ui::modal_footer(t)
            .flex_wrap()
            .justify_end()
            .h_auto()
            .py_3()
            .child(
                ui::button(
                    t,
                    "close-cancel",
                    ButtonVariant::Ghost,
                    ControlSize::Regular,
                    self.t("cancel"),
                )
                .on_click(cx.listener(cancel)),
            )
            .child(stop_button)
            .child(
                ui::button(
                    t,
                    "close-hide-tray",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    self.bg_label("keepRunning"),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if remember
                        && !this.set_close_behavior(crate::database::CloseBehavior::Background, cx)
                    {
                        return;
                    }
                    this.hide_to_tray(w, cx);
                })),
            );
        let modal = ui::modal_shell(t, width)
            .id("close-confirm-modal")
            .relative()
            .flex()
            .flex_col()
            .overflow_hidden()
            .max_h(px((h - 32.).max(160.)))
            .text_size(px(ui::tokens::TEXT_BODY))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
            .child(footer.flex_shrink_0());
        root.child(
            ui::modal_backdrop()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.chrome.close_dialog = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(ui::motion::dialog(modal)),
        )
    }
    pub(super) fn session_view(&self, s: &Session, pane: usize, cx: &Context<Self>) -> Div {
        let id = s.id;
        let t = self.theme;
        let mut body = div().size_full().flex().flex_col().overflow_hidden();
        let term = self.terminal(id);
        let m = &self.project.model;
        let owner = if m.pane(m.active).tab().session == Some(id) {
            m.active
        } else {
            m.panes
                .iter()
                .find(|p| p.tab().session == Some(id))
                .map_or(pane, |p| p.id)
        };
        if owner != pane {
            return body.child(s.display_name());
        }
        let status = term.map(|term| &term.read(cx).status);
        let live = status.is_some_and(Status::running);
        let can_resume = s.can_resume_memory();
        let term_label = |key: &str| {
            self.labels["links"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let status_text = match status {
            Some(Status::Failed(reason)) => format!(
                "{} · {}",
                self.t("launchError"),
                if reason == "NOT_FOUND" {
                    self.t("notFound")
                } else {
                    reason.clone()
                }
            ),
            Some(Status::Starting) => term_label("resumeConnecting"),
            Some(Status::Exited(code)) => format!("{} · {code}", self.t("exited")),
            Some(Status::Live) => s.cwd.display().to_string(),
            None if can_resume => term_label("resumeSession"),
            None => self.t("inactive"),
        };
        let cta_label = if can_resume {
            term_label("resumeSession")
        } else {
            self.t("start")
        };
        let cwd_text = s.cwd.display().to_string();
        if !live {
            let badge_bg = if can_resume {
                Rgba {
                    a: 0.12,
                    ..t.accent
                }
            } else {
                t.hover
            };
            let badge_fg = if can_resume { t.accent } else { t.muted };
            body = body.child(
                ui::row()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py(px(10.))
                    .bg(t.app)
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        ui::row()
                            .flex_1()
                            .min_w_0()
                            .gap(px(10.))
                            .child(sized_session_icon(s, 18.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(ui::tokens::TEXT_INPUT))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(s.label()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(ui::tokens::TEXT_LABEL))
                                    .text_color(t.tertiary)
                                    .child(s.display_name()),
                            )
                            .child(
                                ui::row()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(ui::tokens::RADIUS_CONTROL))
                                    .bg(badge_bg)
                                    .text_color(badge_fg)
                                    .text_size(px(ui::tokens::TEXT_LABEL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(status_text.clone()),
                            )
                            .child(
                                div()
                                    .max_w(px(320.))
                                    .truncate()
                                    .font_family(CODE)
                                    .text_size(px(ui::tokens::TEXT_LABEL))
                                    .text_color(t.tertiary)
                                    .child(cwd_text.clone()),
                            ),
                    )
                    .child(
                        ui::row_gap()
                            .child(
                                ui::button(
                                    t,
                                    "start",
                                    ButtonVariant::Primary,
                                    ControlSize::Regular,
                                    ui::row()
                                        .gap(px(6.))
                                        .child(symbol("play", 12.))
                                        .child(cta_label.clone()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| this.launch(id, cx))),
                            )
                            .child(
                                ui::button(
                                    t,
                                    "archive",
                                    ButtonVariant::Secondary,
                                    ControlSize::Regular,
                                    self.t("archive"),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.stop_terminal(id, true, w, cx)
                                })),
                            ),
                    ),
            );
        }
        if let Some(preview) = self.history.get(&id) {
            use crate::terminal::recovery::Preview;
            let hint = match preview {
                Preview::Ready(view) => {
                    body = body.child(div().flex_1().min_h_0().min_w_0().p_1()
                        .overflow_hidden().child(view.clone()));
                    Some(if live { "resumeConnecting" } else { "historyReadOnlyHint" })
                }
                Preview::Loading { .. } => Some("historyLoading"),
                Preview::Failed => Some("historyLoadFailed"),
                Preview::Missing => None,
            };
            if let Some(key) = hint {
                body = body.child(div().px_4().py_1().text_color(t.muted)
                    .text_size(px(ui::tokens::TEXT_LABEL)).child(term_label(key)));
            }
            if matches!(preview, Preview::Ready(_)) || (!live && matches!(preview, Preview::Loading { .. })) {
                return body;
            }
        }
        if let Some(term) = term {
            body.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_1()
                    .overflow_hidden()
                    .child(term.clone()),
            )
        } else {
            let desc = if can_resume {
                term_label("resumeWelcomeDesc")
            } else {
                self.t("inactive")
            };
            body.child(
                ui::col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        ui::col()
                            .w_full()
                            .max_w(px(448.))
                            .items_center()
                            .gap_4()
                            .child(
                                ui::row()
                                    .justify_center()
                                    .size(px(48.))
                                    .rounded(px(ui::tokens::RADIUS_PANEL))
                                    .bg(t.app)
                                    .border_1()
                                    .border_color(t.card_border)
                                    .child(sized_session_icon(s, 24.)),
                            )
                            .child(
                                ui::col()
                                    .w_full()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .child(s.label()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(ui::tokens::TEXT_BODY))
                                            .text_color(t.muted)
                                            .child(desc),
                                    )
                                    .child(
                                        div()
                                            .max_w_full()
                                            .truncate()
                                            .font_family(CODE)
                                            .text_size(px(ui::tokens::TEXT_LABEL))
                                            .text_color(t.tertiary)
                                            .child(cwd_text),
                                    ),
                            )
                            .child(
                                ui::col()
                                    .items_center()
                                    .gap_2()
                                    .pt_1()
                                    .child(
                                        ui::button(
                                            t,
                                            "start-empty",
                                            ButtonVariant::Primary,
                                            ControlSize::Regular,
                                            ui::row()
                                                .gap(px(6.))
                                                .child(symbol("play", 12.))
                                                .child(cta_label),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| this.launch(id, cx)),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(ui::tokens::TEXT_LABEL))
                                            .text_color(t.tertiary)
                                            .child(term_label("resumeManualHint")),
                                    ),
                            ),
                    ),
            )
        }
    }

    fn visible_session_uuids(&self) -> impl Iterator<Item = &str> {
        let model = &self.project.model;
        let docks = &self.chrome.docks;
        let visible =
            self.window_active && self.tools.page.is_none_or(|p| p == crate::Command::Search);
        let workspace = visible && !self.tools.inline_diff;
        let panes = model
            .panes
            .iter()
            .filter(move |_| workspace)
            .filter_map(|p| p.tab().session);
        let docked = (visible && docks.open[1])
            .then_some(docks.session[1])
            .flatten()
            .into_iter()
            .chain((visible && docks.open[0]).then_some(docks.active_aux_session()).flatten());
        panes
            .chain(docked)
            .filter_map(|id| model.session(id))
            .map(|s| s.session_uuid.as_str())
            .filter(|id| !id.is_empty())
    }

    fn set_attention(
        &mut self,
        project: &str,
        uuid: &str,
        notice: Option<crate::database::attention::Notice>,
        at: i64,
    ) {
        if self.attention.get(uuid).copied() == notice {
            return;
        }
        if let Some(n) = notice {
            self.attention.insert(uuid.to_owned(), n);
        } else {
            self.attention.remove(uuid);
        }
        if let Err(error) = self.database.save_attention(project, uuid, notice, at) {
            eprintln!("session attention: {error}");
        }
    }

    fn schedule_completed_expiry(
        &self,
        session_uuid: String,
        until_ms: i64,
        cx: &mut Context<Self>,
    ) {
        let delay = (until_ms - hook_ingest_core::now_ms()).max(50) as u64;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |this, cx| {
                let expired = this.session_status.get(&session_uuid).is_some_and(|st| {
                    matches!(
                        st.activity,
                        CliActivity::Completed {
                            unread: false,
                            seen_until_ms: Some(until),
                        } if hook_ingest_core::now_ms() >= until
                    )
                });
                if expired {
                    this.session_status.remove(&session_uuid);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn mark_active_session_read(&mut self, cx: &mut Context<Self>) {
        if self.attention.is_empty() {
            return;
        }
        let read = self
            .visible_session_uuids()
            .filter(|id| self.attention.get(*id).is_some_and(|n| !n.failed))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if read.is_empty() {
            return;
        }
        let project = crate::database::projects::key(&self.project.root);
        for uuid in read {
            self.set_attention(&project, &uuid, None, hook_ingest_core::now_ms());
            if self.session_status.get(&uuid).is_some_and(|st| {
                matches!(st.activity, CliActivity::Completed { unread: true, .. })
            }) {
                self.session_status.remove(&uuid);
            }
        }
        cx.notify();
    }

    pub(super) fn handle_hook_event(&mut self, event: HookEvent, cx: &mut Context<Self>) {
        let update = &event.update;
        let project = crate::database::projects::key(Path::new(&update.project_path));
        let terminal = self
            .terminals
            .iter()
            .find(|(root, _)| crate::database::projects::key(root) == project)
            .and_then(|(_, terms)| {
                terms
                    .values()
                    .find(|t| t.read(cx).session_uuid() == update.session_id)
            })
            .cloned();
        if let Some(term) = terminal.filter(|term| term.read(cx).status.running()) {
            // Codex 在后台审批前也会发 PermissionRequest。立即跟踪键盘响应，
            // 仅延后黄点和通知，避免快速审批造成误报。
            if update.agent == "codex"
                && update.event_type.as_deref() == Some("permission_request")
                && update.state == "waiting"
            {
                let Some(server) = self.hook_ingest.clone() else {
                    return;
                };
                term.read(cx)
                    .track_status(Some((CliActivity::Permission, update.revision)));
                let weak = term.downgrade();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let _ = this.update(cx, |this, cx| {
                        if !server.runtime.permission_still_pending(&event.update) {
                            return;
                        }
                        let Some(term) = weak.upgrade() else { return };
                        if term.read(cx).status.running()
                            && this
                                .terminals
                                .values()
                                .any(|terms| terms.values().any(|t| t == &term))
                        {
                            this.apply_hook_event(event, project, Some(term), cx);
                        }
                    });
                })
                .detach();
                return;
            }
            self.apply_hook_event(event, project, Some(term), cx);
        }
    }

    pub(super) fn apply_hook_event(
        &mut self,
        event: HookEvent,
        project: String,
        terminal: Option<Entity<Terminal>>,
        cx: &mut Context<Self>,
    ) {
        let update = event.update;
        let current_project = crate::database::projects::key(&self.project.root) == project;
        if self
            .session_status
            .get(&update.session_id)
            .is_some_and(|old| {
                update.revision <= old.revision || update.created_at < old.updated_at
            })
        {
            return;
        }
        let mut binding_changed = false;
        let mut activity_changed = false;
        if let Some(s) = self
            .project
            .model
            .sessions
            .iter_mut()
            .find(|s| current_project && s.session_uuid == update.session_id)
        {
            if let Some(provider_id) = update
                .agent_session_id
                .as_deref()
                .filter(|id| model::valid_session_id(id))
            {
                if s.agent_session_id.as_deref() != Some(provider_id) {
                    s.agent_session_id = Some(provider_id.to_owned());
                    binding_changed = true;
                }
            }
            let started = update.state == "running"
                && !self
                    .session_status
                    .get(&update.session_id)
                    .is_some_and(|st| st.activity == CliActivity::Running);
            let completed = update.state == "completed"
                && update.event_type.as_deref() == Some("assistant_complete");
            if started || completed {
                if let Ok(at) = u64::try_from(update.created_at) {
                    activity_changed = s.record_activity(at);
                }
            }
        }

        let now = hook_ingest_core::now_ms();
        let foreground = current_project
            && self
                .visible_session_uuids()
                .any(|id| id == update.session_id);
        match hook_ingest::status_from_update(&update, foreground, now) {
            Some(status) => {
                let activity = status.activity;
                let expiry = match activity {
                    CliActivity::Completed {
                        unread: false,
                        seen_until_ms: Some(until),
                    } => Some(until),
                    _ => None,
                };
                let uuid = update.session_id.clone();
                if let Some(term) = &terminal {
                    term.read(cx)
                        .track_status(Some((activity, status.revision)));
                }
                let notice = crate::database::attention::Notice::next(
                    self.attention.get(&uuid).copied(),
                    activity,
                    update.created_at,
                );
                self.set_attention(&project, &uuid, notice, update.created_at);
                self.session_status.insert(uuid.clone(), status);
                if let Some(until) = expiry {
                    self.schedule_completed_expiry(uuid, until, cx);
                }
                if event.emit_attention {
                    if let Some(kind) = crate::notifications::NoticeKind::from_activity(activity) {
                        let agent_name = hook_ingest_core::agent_label(&update.agent);
                        let title = format!("{agent_name} · {}", self.feedback_label(activity));
                        let session_label = self
                            .project
                            .model
                            .sessions
                            .iter()
                            .find(|s| current_project && s.session_uuid == update.session_id)
                            .map(|s| s.label())
                            .unwrap_or_else(|| update.session_name.clone());
                        let project_name = Path::new(&update.project_path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(&update.project_path);
                        let body = format!("{session_label} · {project_name}");
                        let prefs = &self.project.preferences;
                        let sound_name = prefs.notifications.sound_for(kind).to_owned();
                        let (local, remote_event) = prefs.notifications.routes(
                            activity,
                            update.duration_ms,
                            foreground,
                            prefs.system_notification,
                        );
                        let remote = remote_event.map(|event_type| {
                            let card = &self.labels["prefs"]["notifications"]["feishu"]["card"];
                            let label = |k: &str| card[k].as_str().unwrap_or(k).to_owned();
                            let field =
                                |key: &str, value: String| crate::notifications::RemoteField {
                                    label: label(key),
                                    value,
                                };
                            let mut fields = vec![
                                field("project", project_name.to_owned()),
                                field("task", session_label.clone()),
                                field("agent", agent_name.to_owned()),
                            ];
                            if let Some(ms) = update.duration_ms {
                                fields.push(field(
                                    "duration",
                                    crate::notifications::format_duration(&self.labels, ms, false),
                                ));
                            }
                            if let Some(time) =
                                chrono::DateTime::from_timestamp_millis(update.created_at)
                            {
                                let pattern = if self.project.language == 2 {
                                    "%-m/%-d/%y, %-I:%M %p"
                                } else {
                                    "%Y/%m/%d %H:%M"
                                };
                                fields.push(field(
                                    "occurredAt",
                                    time.with_timezone(&chrono::Local)
                                        .format(pattern)
                                        .to_string(),
                                ));
                            }
                            (
                                crate::notifications::RemotePayload {
                                    event_type: event_type.to_owned(),
                                    title: label(event_type),
                                    fields,
                                },
                                prefs.network_proxy.clone(),
                            )
                        });
                        crate::notifications::dispatch(
                            (
                                self.notification_tx.clone(),
                                crate::notifications::Target {
                                    project: project.clone(),
                                    uuid: update.session_id.clone(),
                                },
                            ),
                            local,
                            local && prefs.sound_enabled,
                            sound_name,
                            title,
                            body,
                            remote,
                        );
                    }
                }
            }
            None => {
                if let Some(term) = terminal {
                    term.read(cx).track_status(None);
                }
                self.session_status.remove(&update.session_id);
            }
        }
        if binding_changed {
            self.watch_titles(cx);
        }
        if binding_changed || activity_changed {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    fn handle_terminal_input(
        &mut self,
        root: &Path,
        id: usize,
        source: &Entity<Terminal>,
        signal: crate::terminal::activity::Signal,
        cx: &mut Context<Self>,
    ) {
        use crate::terminal::activity::Signal;
        let term = source.read(cx);
        let uuid = term.session_uuid().to_owned();
        if uuid.is_empty() || !term.status.running() {
            return;
        }
        let now = hook_ingest_core::now_ms();
        match signal {
            Signal::Submitted => {}
            Signal::Interrupted(rev, _) => {
                if self
                    .hook_ingest
                    .as_ref()
                    .and_then(|server| server.runtime.infer_interrupt(&uuid, Some(rev)))
                    .is_some()
                {
                    term.track_status(None);
                    self.session_status.remove(&uuid);
                    cx.notify();
                }
                return;
            }
            Signal::Response(rev, kind) => {
                let Some(revision) = self
                    .hook_ingest
                    .as_ref()
                    .and_then(|server| server.runtime.infer_user_response(&uuid, rev, kind))
                else {
                    return;
                };
                term.track_status(Some((CliActivity::Running, revision)));
                self.session_status.insert(
                    uuid.clone(),
                    SessionRuntimeStatus {
                        activity: CliActivity::Running,
                        revision,
                        last_event_type: Some("user_response".to_owned()),
                        updated_at: now,
                        duration_ms: None,
                    },
                );
                cx.notify();
            }
        }
        if self.project.root == root {
            if let Some(session) = self
                .project
                .model
                .sessions
                .iter_mut()
                .find(|s| s.id == id && s.session_uuid == uuid && !s.archived)
            {
                if session.record_activity(now as u64) {
                    self.changed(cx);
                }
            }
        }
    }

    pub(super) fn session_feedback(&self, session: &Session, cx: &App) -> Option<CliActivity> {
        if matches!(session.agent, Agent::PowerShell | Agent::Cmd) {
            return None;
        }
        self.resolve_activity_for(&self.project.root, session.id, &session.session_uuid, cx)
    }

    pub(super) fn feedback_tip(&self, agent: Agent, activity: CliActivity, uuid: &str) -> String {
        self.format_feedback_tip(agent, self.feedback_for(activity, uuid))
    }

    pub(super) fn feedback_for(&self, activity: CliActivity, uuid: &str) -> SessionFeedback {
        let detail = match activity {
            CliActivity::Permission => Some("permission"),
            CliActivity::WaitingInput => Some("input"),
            CliActivity::Error => Some(
                match self
                    .session_status
                    .get(uuid)
                    .and_then(|s| s.last_event_type.as_deref())
                {
                    Some("hook_error") => "hook",
                    None if !uuid.is_empty() && !self.attention.contains_key(uuid) => "start",
                    _ => "error",
                },
            ),
            _ => None,
        };
        SessionFeedback { activity, detail }
    }

    pub(super) fn format_feedback_tip(&self, agent: Agent, feedback: SessionFeedback) -> String {
        let label = self.feedback_label(feedback.activity);
        let Some(detail) = feedback.detail else {
            return label;
        };
        let text = self.labels["sessionDetail"][detail]
            .as_str()
            .unwrap_or_default()
            .replace("{{agent}}", agent.name());
        format!("{label}\n{text}")
    }

    pub(super) fn feedback_label(&self, activity: CliActivity) -> String {
        let key = match activity {
            CliActivity::Starting => "starting",
            CliActivity::Running => "running",
            CliActivity::Permission => "permission",
            CliActivity::WaitingInput => "waiting",
            CliActivity::Completed { unread: true, .. } => "completedUnread",
            CliActivity::Completed { unread: false, .. } => "completed",
            CliActivity::Error => "error",
        };
        self.labels["sessionFeedback"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }

    pub(super) fn ensure_agent_hook_async(&mut self, agent: Agent, cx: &mut Context<Self>) {
        if matches!(agent, Agent::PowerShell | Agent::Cmd) || !self.ensured_hooks.insert(agent) {
            return;
        }
        cx.background_spawn(async move {
            if let Err(err) = crate::agent_hooks::ensure_agent_hook(agent) {
                eprintln!("ensure_agent_hook({agent:?}): {err}");
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_prompt_skips_idle_and_avoids_solid_danger_in_all_locales() {
        assert!(!should_prompt_close(0));
        assert!(should_prompt_close(1));
        assert!(should_prompt_close(3));

        for index in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(index);
            let background = &labels["background"];
            for key in ["remember", "rememberHint", "keepRunning"] {
                let text = background[key].as_str().expect("background label");
                assert!(!text.is_empty(), "{index} {key}");
            }
            for last in [false, true] {
                for live in [0, 1, 3] {
                    let spec = close_dialog_spec(live, last);
                    assert_ne!(spec.action_variant, ButtonVariant::DangerSolid);
                    assert_eq!(spec.show_project, !last);
                    assert_eq!(
                        spec.action_variant,
                        if live > 0 {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Secondary
                        }
                    );
                    let title = background[spec.title].as_str().expect("close title");
                    let message = background[spec.message].as_str().expect("close message");
                    let action = background[spec.action].as_str().expect("close action");
                    assert!(!title.is_empty(), "{index} {}", spec.title);
                    assert!(!message.is_empty(), "{index} {}", spec.message);
                    assert!(!action.is_empty(), "{index} {}", spec.action);
                    assert_eq!(title.contains("{{count}}"), live > 0, "{index} {}", spec.title);
                    assert!(!message.contains("{{count}}"), "{index} {}", spec.message);
                }
            }
        }
    }

    #[test]
    fn notification_matches_only_live_project_and_session_identity() {
        let mut s = sample_session(Agent::Codex);
        let root = std::path::Path::new("project");
        let target = crate::notifications::Target {
            project: crate::database::projects::key(root),
            uuid: s.session_uuid.clone(),
        };
        let resolve = |s: &Session| target.session_id(root, std::slice::from_ref(s));
        assert_eq!(resolve(&s), Some(s.id));
        assert_eq!(
            target.session_id(std::path::Path::new("other"), std::slice::from_ref(&s)),
            None
        );
        s.archived = true;
        assert_eq!(resolve(&s), None);
        s.archived = false;
        s.session_uuid.push('2');
        assert_eq!(resolve(&s), None);
    }

    fn sample_session(agent: Agent) -> Session {
        Session {
            pinned: false,
            title: String::new(),
            titles: Default::default(),
            effort: 0,
            yolo: false,
            permission_mode: None,
            options: Default::default(),
            extra_args: Vec::new(),
            extra_args_raw: String::new(),
            session_uuid: "11111111-2222-4333-8444-555555555555".to_owned(),
            agent_session_id: None,
            shell_id: None,
            launched_once: false,
            id: 1,
            agent,
            archived: false,
            archived_at: None,
            last_used: 0,
            last_activity_at: None,
            created_at: 0,
            cwd: PathBuf::from(r"E:\project"),
        }
    }

    #[test]
    fn session_activity_survives_restore_and_ignores_navigation() {
        let mut session = sample_session(Agent::Codex);
        session.created_at = 100;
        session.last_used = 500;
        let json = serde_json::to_string(&session).expect("legacy session");
        assert!(!json.contains("last_activity_at"));
        let mut session: Session = serde_json::from_str(&json).expect("load");
        assert_eq!(session.last_activity_at, None);
        assert!(!session.record_activity(99));
        assert!(session.record_activity(200));
        assert!(!session.record_activity(180));
        let saved = serde_json::to_string(&session).expect("save");
        let restored: Session = serde_json::from_str(&saved).expect("reload");
        assert_eq!(restored.last_activity_at, Some(200));
    }

    #[test]
    fn auto_resume_requires_an_exact_session() {
        let mut s = sample_session(Agent::Grok);
        s.launched_once = true;
        assert!(s.can_resume_memory());
        assert!(!s.can_auto_resume());
        s.agent_session_id = Some("grok-123".into());
        assert!(s.can_auto_resume());
        s.archived = true;
        assert!(!s.can_auto_resume());
        let mut claude = sample_session(Agent::Claude);
        assert!(!claude.can_auto_resume());
        claude.launched_once = true;
        assert!(claude.can_auto_resume());
    }

    #[test]
    fn session_resume_args_match_each_agent_contract() {
        let mut claude = sample_session(Agent::Claude);
        assert!(!claude.can_resume_memory());
        assert_eq!(
            claude.resume_args(false),
            vec!["--session-id", "11111111-2222-4333-8444-555555555555"]
        );
        claude.launched_once = true;
        assert!(claude.can_resume_memory());
        assert_eq!(
            claude.resume_args(true),
            vec!["--resume", "11111111-2222-4333-8444-555555555555"]
        );

        let mut pi = sample_session(Agent::Pi);
        pi.launched_once = true;
        assert!(pi.can_resume_memory());
        assert_eq!(
            pi.resume_args(true),
            vec!["--session-id", "11111111-2222-4333-8444-555555555555"]
        );

        let mut codex = sample_session(Agent::Codex);
        codex.launched_once = true;
        assert!(!codex.can_resume_memory());
        assert!(codex.resume_args(true).is_empty());
        codex.agent_session_id = Some("019d0000-1111-7222-8333-444444444444".to_owned());
        assert!(codex.can_resume_memory());
        assert_eq!(
            codex.resume_args(true),
            vec!["resume", "019d0000-1111-7222-8333-444444444444"]
        );

        let mut agy = sample_session(Agent::Antigravity);
        agy.launched_once = true;
        assert!(agy.can_resume_memory());
        assert_eq!(agy.resume_args(true), vec!["--continue"]);
        agy.agent_session_id = Some("conv-42".to_owned());
        assert_eq!(agy.resume_args(true), vec!["--resume", "conv-42"]);

        let shell = sample_session(Agent::PowerShell);
        assert!(!shell.can_resume_memory());
        assert!(shell.resume_args(true).is_empty());
    }

    #[test]
    fn codex_rollout_discovery_matches_cwd_and_skips_bound_sessions() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let project = dir.path().join("demo");
        let other = dir.path().join("other");
        std::fs::create_dir_all(&project)?;
        std::fs::create_dir_all(&other)?;
        let today = chrono::Local::now().date_naive();
        let sessions_dir = dir
            .path()
            .join("sessions")
            .join(today.format("%Y").to_string())
            .join(today.format("%m").to_string())
            .join(today.format("%d").to_string());
        std::fs::create_dir_all(&sessions_dir)?;

        let started_at = SystemTime::now();
        let write_rollout = |name: &str, id: &str, cwd: &Path| -> std::io::Result<()> {
            let line = serde_json::json!({
                "type": "session_meta",
                "payload": { "id": id, "cwd": cwd.to_string_lossy() }
            });
            std::fs::write(sessions_dir.join(name), format!("{line}\n"))
        };
        write_rollout("rollout-1.jsonl", "bound-id", &project)?;
        write_rollout("rollout-2.jsonl", "other-project-id", &other)?;
        write_rollout("rollout-3.jsonl", "fresh-codex-id", &project)?;
        let old = serde_json::json!({
            "type": "session_meta",
            "payload": { "id": "old", "cwd": project, "timestamp": "2020-01-01T00:00:00Z" }
        });
        std::fs::write(sessions_dir.join("rollout-old.jsonl"), old.to_string())?;

        let taken = HashSet::from(["bound-id".to_owned()]);
        let found = discover_codex_session_id(dir.path(), &project, started_at, &taken);
        assert_eq!(found.as_deref(), Some("fresh-codex-id"));
        Ok(())
    }
}
