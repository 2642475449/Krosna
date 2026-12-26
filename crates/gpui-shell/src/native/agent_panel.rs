use crate::{
    agents::{self, AgentCliInfo, AGENT_DEFINITIONS},
    database::Database,
    model::Agent,
    Workbench,
};
use gpui::Context;
use serde::{Deserialize, Serialize};

pub(crate) const ORDER: [Agent; 7] = [
    Agent::Claude,
    Agent::Codex,
    Agent::Antigravity,
    Agent::OpenCode,
    Agent::Qoder,
    Agent::Pi,
    Agent::Grok,
];

pub(crate) fn catalog() -> impl Iterator<Item = (&'static str, Agent)> {
    AGENT_DEFINITIONS
        .iter()
        .zip(ORDER)
        .map(|(definition, agent)| (definition.id, agent))
}

pub(crate) fn available(found: &[Agent]) -> Vec<Agent> {
    ORDER.into_iter().filter(|a| found.contains(a)).collect()
}

pub(crate) fn permission_args(a: Agent, enabled: bool) -> &'static [&'static str] {
    if !enabled {
        return &[];
    }
    match a {
        Agent::Claude | Agent::Antigravity => &["--dangerously-skip-permissions"],
        Agent::Codex => &["--dangerously-bypass-approvals-and-sandbox"],
        Agent::Qoder => &["--permission-mode", "bypass_permissions"],
        Agent::Grok => &["--always-approve"],
        _ => &[],
    }
}

pub(crate) fn configurable(a: Agent) -> bool {
    !permission_args(a, true).is_empty()
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Defaults {
    agent: Option<Agent>,
    enabled: Vec<Agent>,
    #[serde(default)]
    options: [crate::agent_options::Options; 7],
}

#[derive(Default)]
pub(crate) struct Panel {
    defaults: Defaults,
    pub rows: [Option<AgentCliInfo>; 7],
    pub versions: [crate::agent_updates::VersionCheck; 7],
    pub notify_refresh: bool,
    pub quota: [Vec<(String, u8)>; 7],
    pub meter: crate::status_usage::Meter,
    pub checked: Option<String>,
    refresh: Option<gpui::Task<()>>,
    pub pending: usize,
    pub details: Option<usize>,
    pub popup_fade: crate::ui::motion::MenuFade<(usize, bool)>,
    pub show_commands: bool,
    pub update: Option<crate::agent_updates::Update>,
    pub copied: Option<&'static str>,
    pub error: Option<String>,
}

impl Panel {
    pub fn checking(&self) -> bool {
        self.pending > 0
            || self
                .versions
                .iter()
                .any(|v| matches!(v, crate::agent_updates::VersionCheck::Checking))
    }

    pub fn load(db: &Database) -> Self {
        let mut panel = Self::default();
        match db.agent_settings().and_then(|s| {
            s.map(|s| serde_json::from_str::<Defaults>(&s).map_err(|e| e.to_string()))
                .transpose()
        }) {
            Ok(Some(d)) => panel.defaults = d,
            Ok(None) => (),
            Err(e) => panel.error = Some(e),
        }
        panel
    }
    pub fn default_agent(&self) -> Option<Agent> {
        self.defaults.agent.filter(|a| ORDER.contains(a))
    }
    pub fn effective_cli(&self, project: Agent) -> Option<usize> {
        // 显式选择优先，避免检测结果变化时把提交内容转给其他智能体。
        if let Some(agent) = self.default_agent() {
            return ORDER.iter().position(|a| *a == agent);
        }
        let available = |i: &usize| self.rows[*i].as_ref().is_none_or(|row| row.installed);
        [project, Agent::Codex]
            .into_iter()
            .find_map(|agent| ORDER.iter().position(|a| *a == agent).filter(available))
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.as_ref().is_some_and(|r| r.installed))
            })
    }
    pub fn yolo(&self, a: Agent) -> bool {
        configurable(a) && self.defaults.enabled.contains(&a)
    }
    pub fn options(&self, a: Agent) -> crate::agent_options::Options {
        ORDER
            .iter()
            .position(|v| *v == a)
            .map(|i| self.defaults.options[i].clone())
            .unwrap_or_default()
    }
    pub fn preset(&self) -> Option<bool> {
        let mut active = ORDER
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                configurable(**a) && self.rows[*i].as_ref().is_some_and(|r| r.installed)
            })
            .map(|(_, a)| self.yolo(*a));
        let first = active.next().unwrap_or_else(|| {
            ORDER
                .into_iter()
                .filter(|a| configurable(*a))
                .all(|a| self.yolo(a))
        });
        active.all(|v| v == first).then_some(first)
    }
}

fn quota(a: Agent, force: bool) -> Vec<(String, u8)> {
    crate::status_usage::read(a, force).rings()
}
enum Detection {
    Tool(AgentCliInfo),
    Quota(Vec<(String, u8)>),
}
impl Workbench {
    pub(crate) fn default_cli(&self) -> Option<Agent> {
        self.agent_panel
            .effective_cli(self.project.preferences.agent)
            .map(|i| ORDER[i])
    }
    fn store_defaults(&mut self, next: Defaults, cx: &mut Context<Self>) {
        match serde_json::to_string(&next)
            .map_err(|e| e.to_string())
            .and_then(|s| self.database.save_agent_settings(&s))
        {
            Ok(()) => {
                self.agent_panel.defaults = next;
                self.share(cx, |other, _| {
                    other.agent_panel.defaults.clone_from(&self.agent_panel.defaults);
                });
                self.agent_panel.error = None;
            }
            Err(e) => self.agent_panel.error = Some(e),
        }
        self.agent_panel.copied = None;
        cx.notify();
    }
    pub(crate) fn set_option(
        &mut self,
        i: usize,
        key: &'static str,
        value: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.agent_panel.defaults.clone();
        next.options[i].0.insert(key.into(), value.into());
        self.store_defaults(next, cx);
    }
    pub(crate) fn select_agent(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.agent_panel.rows[i]
            .as_ref()
            .is_some_and(|r| r.installed)
        {
            let mut next = self.agent_panel.defaults.clone();
            next.agent = Some(ORDER[i]);
            self.store_defaults(next, cx);
            if self.agent_panel.error.is_none() {
                let msg = self.labels["prefs"]["agents"]["defaultChanged"]
                    .as_str()
                    .unwrap_or_default()
                    .replace("{{name}}", AGENT_DEFINITIONS[i].name);
                self.toast(crate::ui::Toast::Success, msg, cx);
            }
        }
    }
    pub(crate) fn set_permissions(
        &mut self,
        only: Option<Agent>,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.agent_panel.defaults.clone();
        for a in ORDER
            .into_iter()
            .filter(|a| configurable(*a) && only.is_none_or(|id| id == *a))
        {
            next.enabled.retain(|v| *v != a);
            if value {
                next.enabled.push(a);
            }
        }
        self.store_defaults(next, cx);
    }

    pub(crate) fn scan_agents(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.tools.page == Some(crate::style::Command::Settings)
            && self.current_settings_key(cx) == "agents"
        {
            self.check_agent_versions(force, cx);
        }
        if self.agent_panel.pending != 0
            || self
                .agent_panel
                .update
                .as_ref()
                .is_some_and(|u| u.cancel.is_some())
        {
            return;
        }
        self.agent_panel.pending = ORDER.len();
        self.agent_panel.notify_refresh |= force;
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(
                crate::usage_cache::REFRESH_INTERVAL_MS as u64,
            ));
        self.agent_panel.refresh = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |this, cx| {
                if this.tools.page == Some(crate::style::Command::Settings)
                    && this.current_settings_key(cx) == "agents"
                {
                    this.scan_agents(false, cx);
                }
            });
        }));
        self.agent_panel.copied = None;
        cx.notify();
        let stamp = crate::usage_cache::now_ms();
        for (i, def) in AGENT_DEFINITIONS.into_iter().enumerate() {
            let (send, recv) = async_channel::bounded(2);
            // 进程探测可能等待超时，单独执行，避免占用 GPUI 绘制和异步任务线程。
            let work = std::thread::Builder::new()
                .name(format!("inspect-{}", def.id))
                .spawn(move || {
                    let info = agents::inspect_agent(&def, stamp);
                    let installed = info.installed;
                    if send.send_blocking(Detection::Tool(info)).is_ok() && installed {
                        let _ = send.send_blocking(Detection::Quota(quota(ORDER[i], force)));
                    }
                });
            if let Err(e) = work {
                self.agent_panel.error = Some(e.to_string());
                self.agent_panel.pending -= 1;
                continue;
            }
            cx.spawn(async move |this, cx| {
                while let Ok(event) = recv.recv().await {
                    if this
                        .update(cx, |this, cx| {
                            let panel = &mut this.agent_panel;
                            match event {
                                Detection::Tool(row) => {
                                    if !row.installed {
                                        panel.quota[i].clear();
                                    }
                                    panel.rows[i] = Some(row);
                                }
                                Detection::Quota(values) => panel.quota[i] = values,
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    let p = &mut this.agent_panel;
                    p.pending -= 1;
                    if p.pending == 0 {
                        p.checked = Some(chrono::Local::now().format("%H:%M:%S").to_string());
                        if this.onboarding.open
                            && !this.onboarding.auto_default_applied
                            && this.agent_panel.default_agent().is_none()
                        {
                            if let Some(first) = (0..ORDER.len()).find(|&idx| {
                                this.agent_panel.rows[idx]
                                    .as_ref()
                                    .is_some_and(|r| r.installed)
                            }) {
                                this.onboarding.auto_default_applied = true;
                                let mut next = this.agent_panel.defaults.clone();
                                next.agent = Some(ORDER[first]);
                                this.store_defaults(next, cx);
                            }
                        }
                        this.finish_agent_refresh(cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

#[test]
fn refresh_waits_for_both_local_and_remote_checks() {
    use crate::agent_updates::VersionCheck;
    let mut panel = Panel::default();
    assert!(!panel.checking());
    panel.pending = 1;
    assert!(panel.checking());
    panel.versions[0] = VersionCheck::Checking;
    panel.pending = 0;
    assert!(panel.checking());
    panel.versions[0] = VersionCheck::Failed;
    assert!(!panel.checking());
}

#[test]
fn effective_cli_resolves_project_and_detected_defaults() {
    let mut panel = Panel::default();
    let resolved = |p: &Panel, project| p.effective_cli(project).map(|i| ORDER[i]);
    assert_eq!(resolved(&panel, Agent::PowerShell), Some(Agent::Codex));
    assert_eq!(resolved(&panel, Agent::Pi), Some(Agent::Pi));
    for (i, d) in AGENT_DEFINITIONS.iter().enumerate() {
        panel.rows[i] = Some(AgentCliInfo {
            id: d.id,
            name: d.name,
            command: d.command,
            installed: false,
            version: None,
            executable_path: None,
            checked_at: 0,
            error: None,
        });
    }
    assert_eq!(resolved(&panel, Agent::Cmd), None);
    panel.rows[0].as_mut().expect("Claude").installed = true;
    assert_eq!(resolved(&panel, Agent::Cmd), Some(Agent::Claude));
    panel.rows[1].as_mut().expect("Codex").installed = true;
    assert_eq!(resolved(&panel, Agent::Cmd), Some(Agent::Codex));
    panel.defaults.agent = Some(Agent::Claude);
    assert_eq!(resolved(&panel, Agent::Codex), Some(Agent::Claude));
}

#[test]
fn permissions_apply_only_to_supported_agents() {
    let mut p = Panel::default();
    assert_eq!(p.preset(), Some(false));
    for (i, d) in AGENT_DEFINITIONS.into_iter().enumerate() {
        assert_eq!(
            d.command,
            [
                "claude",
                "codex",
                "agy",
                "opencode",
                "qoderclicn",
                "pi",
                "grok"
            ][i]
        );
        p.rows[i] = Some(AgentCliInfo {
            id: d.id,
            name: d.name,
            command: d.command,
            installed: true,
            version: None,
            executable_path: None,
            checked_at: 0,
            error: None,
        });
    }
    p.defaults.enabled.push(Agent::Codex);
    assert_eq!(p.preset(), None);
    p.defaults.enabled = ORDER.to_vec();
    assert_eq!(p.preset(), Some(true));
    assert!(!p.yolo(Agent::Pi) && !p.yolo(Agent::PowerShell) && !p.yolo(Agent::OpenCode));
    assert!(permission_args(Agent::Codex, false).is_empty());
}

#[test]
fn native_defaults_roundtrip() {
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("db")).expect("schema");
    let p = Panel::load(&db);
    assert!(!p.yolo(Agent::Codex));
    let d = Defaults {
        agent: Some(Agent::Claude),
        enabled: vec![Agent::Claude],
        ..Default::default()
    };
    db.save_agent_settings(&serde_json::to_string(&d).expect("json"))
        .expect("save");
    let p = Panel::load(&db);
    assert!(p.yolo(Agent::Claude));
    assert_eq!(p.default_agent(), Some(Agent::Claude));
}
