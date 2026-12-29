use crate::{
    agent_options::{
        self, builtin_presets, tokenize_extra_args, LaunchPreset, Options, PermissionMode,
    },
    agents::{self, AgentCliInfo, AGENT_DEFINITIONS},
    database::Database,
    input::Input,
    model::Agent,
    Workbench,
};
use gpui::{AppContext, Context, Entity, Subscription};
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

#[cfg(test)]
pub(crate) fn permission_args(a: Agent, enabled: bool) -> &'static [&'static str] {
    if !enabled {
        return &[];
    }
    agent_options::permission_mode_args(a, PermissionMode::Yolo)
}

pub(crate) fn configurable(a: Agent) -> bool {
    agent_options::supports_yolo(a)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DetailTab {
    #[default]
    Config,
    Details,
}

impl DetailTab {
    pub(crate) fn default_for(installed: bool, configurable: bool) -> Self {
        if installed && configurable {
            Self::Config
        } else {
            Self::Details
        }
    }
}

pub(crate) fn extra_args_placeholder(labels: &serde_json::Value, agent: Agent) -> String {
    let key = match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::OpenCode => "opencode",
        _ => "generic",
    };
    let map = &labels["prefs"]["agents"]["popover"]["extraArgsPlaceholders"];
    if let Some(s) = map[key].as_str() {
        return s.to_owned();
    }
    if agent == Agent::Codex {
        if let Some(s) = labels["options"]["extraArgsPlaceholder"].as_str() {
            return s.to_owned();
        }
        return "-c model_reasoning_effort=persistent --enable prevent_idle_sleep".to_owned();
    }
    match agent {
        Agent::Claude => "--verbose --chrome".to_owned(),
        Agent::OpenCode => "--print-logs".to_owned(),
        _ => String::new(),
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Defaults {
    agent: Option<Agent>,
    enabled: Vec<Agent>,
    #[serde(default)]
    options: [Options; 7],
    #[serde(default)]
    permission_modes: [Option<PermissionMode>; 7],
    #[serde(default)]
    extra_args: [String; 7],
    #[serde(default)]
    active_preset: [Option<String>; 7],
    #[serde(default)]
    custom_presets: [Vec<LaunchPreset>; 7],
}

#[derive(Default)]
pub(crate) struct Panel {
    defaults: Defaults,
    pub rows: [Option<AgentCliInfo>; 7],
    pub versions: [crate::agent_updates::VersionCheck; 7],
    pub notify_refresh: bool,
    pub quota: [Vec<(String, u8)>; 7],
    pub version_agent: Option<crate::model::Agent>,
    pub checked: Option<String>,
    refresh: Option<gpui::Task<()>>,
    pub pending: usize,
    pub details: Option<usize>,
    pub popup_fade: crate::ui::motion::MenuFade<(usize, bool)>,
    pub detail_tab: DetailTab,
    pub show_extra: bool,
    pub show_breakdown: bool,
    pub adding_preset: bool,
    pub extra_input: Option<Entity<Input>>,
    pub extra_input_index: Option<usize>,
    pub extra_input_sub: Option<Subscription>,
    pub preset_name_input: Option<Entity<Input>>,
    pub update: Option<crate::agent_updates::Update>,
    pub error: Option<String>,
}

fn agent_index(a: Agent) -> Option<usize> {
    ORDER.iter().position(|v| *v == a)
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
            return agent_index(agent);
        }
        let available = |i: &usize| self.rows[*i].as_ref().is_none_or(|row| row.installed);
        [project, Agent::Codex]
            .into_iter()
            .find_map(|agent| agent_index(agent).filter(available))
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.as_ref().is_some_and(|r| r.installed))
            })
    }

    pub fn permission_mode(&self, a: Agent) -> PermissionMode {
        let modes = agent_options::available_modes(a);
        if let Some(i) = agent_index(a) {
            if let Some(mode) = self.defaults.permission_modes[i] {
                if modes.contains(&mode) {
                    return mode;
                }
            }
        }
        if configurable(a) {
            if self.defaults.enabled.contains(&a) {
                PermissionMode::Yolo
            } else {
                PermissionMode::Manual
            }
        } else {
            PermissionMode::Custom
        }
    }

    pub fn yolo(&self, a: Agent) -> bool {
        configurable(a) && self.permission_mode(a) == PermissionMode::Yolo
    }

    pub fn options(&self, a: Agent) -> Options {
        agent_index(a)
            .map(|i| self.defaults.options[i].clone())
            .unwrap_or_default()
    }

    pub fn extra_args(&self, a: Agent) -> &str {
        agent_index(a)
            .map(|i| self.defaults.extra_args[i].as_str())
            .unwrap_or("")
    }

    pub fn active_preset(&self, a: Agent) -> Option<&str> {
        agent_index(a).and_then(|i| self.defaults.active_preset[i].as_deref())
    }

    pub fn all_presets(&self, a: Agent) -> Vec<LaunchPreset> {
        let mut list = builtin_presets(a);
        if let Some(i) = agent_index(a) {
            list.extend(self.defaults.custom_presets[i].iter().cloned());
        }
        list
    }

    pub fn custom_preset(&self, a: Agent, id: &str) -> Option<&LaunchPreset> {
        agent_index(a).and_then(|i| {
            self.defaults.custom_presets[i]
                .iter()
                .find(|p| p.id == id && !p.builtin)
        })
    }

    pub fn is_preset_dirty(&self, a: Agent, mode: PermissionMode, opts: &Options, extra_raw: &str) -> bool {
        let Some(id) = self.active_preset(a) else {
            return false;
        };
        let Some(p) = self.all_presets(a).into_iter().find(|p| p.id == id) else {
            return false;
        };
        p.permission != mode
            || p.options != *opts
            || p.extra_args_raw.trim() != extra_raw.trim()
    }

    pub fn preset(&self) -> Option<bool> {
        let mut active = ORDER
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                configurable(**a) && self.rows[*i].as_ref().is_some_and(|r| r.installed)
            })
            .map(|(_, a)| self.permission_mode(*a));
        let first = active.next().unwrap_or_else(|| {
            let mut all = ORDER
                .into_iter()
                .filter(|a| configurable(*a))
                .map(|a| self.permission_mode(a));
            let head = all.next().unwrap_or(PermissionMode::Manual);
            if all.all(|m| m == head) {
                head
            } else {
                PermissionMode::Custom
            }
        });
        let uniform = active.all(|v| v == first);
        if !uniform {
            return None;
        }
        match first {
            PermissionMode::Yolo => Some(true),
            PermissionMode::Manual => Some(false),
            PermissionMode::Auto | PermissionMode::Custom => None,
        }
    }
}

enum Detection {
    Tool(AgentCliInfo),
    Quota(crate::status_usage::Snapshot),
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
                    other
                        .agent_panel
                        .defaults
                        .clone_from(&self.agent_panel.defaults);
                });
                self.agent_panel.error = None;
            }
            Err(e) => self.agent_panel.error = Some(e),
        }
        cx.notify();
    }
    pub(crate) fn open_agent_details(
        &mut self,
        i: usize,
        tab: Option<DetailTab>,
        cx: &mut Context<Self>,
    ) {
        let installed = self.agent_panel.rows[i]
            .as_ref()
            .is_some_and(|r| r.installed);
        self.tools.pref_menu = None;
        self.agent_panel.details = Some(i);
        self.agent_panel.detail_tab =
            tab.unwrap_or_else(|| DetailTab::default_for(installed, configurable(ORDER[i])));
        self.agent_panel.show_extra = false;
        self.agent_panel.show_breakdown = false;
        self.sync_agent_detail_inputs(i, cx);
        cx.notify();
    }
    pub(crate) fn close_agent_details(
        &mut self,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.agent_panel.details = None;
        self.agent_panel.adding_preset = false;
        self.agent_panel.preset_name_input = None;
        self.tools.pref_menu = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
    pub(crate) fn sync_agent_detail_inputs(&mut self, i: usize, cx: &mut Context<Self>) {
        let text = self.agent_panel.defaults.extra_args[i].clone();
        let theme = self.theme;
        let placeholder = extra_args_placeholder(&self.labels, ORDER[i]);
        if let Some(input) = &self.agent_panel.extra_input {
            if self.agent_panel.extra_input_index == Some(i) {
                input.update(cx, |inp, cx| {
                    inp.theme = theme;
                    inp.placeholder = placeholder;
                    if inp.text() != text {
                        inp.set(&text, cx);
                    }
                });
                return;
            }
        }
        let input = cx.new(|cx| {
            let mut inp = Input::multiline(theme, &text, cx);
            inp.monospace = true;
            inp.font_size = 12.;
            inp.auto_rows = Some((2, 4));
            inp.set_max_len(Some(1024));
            inp.placeholder = placeholder;
            inp
        });
        let sub = cx.observe(&input, move |this, entity, cx| {
            if this.agent_panel.extra_input_index != Some(i) {
                return;
            }
            let raw = entity.read(cx).text();
            if tokenize_extra_args(&raw).is_ok() && this.agent_panel.defaults.extra_args[i] != raw {
                let mut next = this.agent_panel.defaults.clone();
                next.extra_args[i] = raw;
                this.store_defaults(next, cx);
            } else {
                cx.notify();
            }
        });
        self.agent_panel.extra_input = Some(input);
        self.agent_panel.extra_input_index = Some(i);
        self.agent_panel.extra_input_sub = Some(sub);
        self.agent_panel.adding_preset = false;
        self.agent_panel.preset_name_input = None;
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
    pub(crate) fn set_extra_args(&mut self, i: usize, raw: String, cx: &mut Context<Self>) {
        if let Some(input) = self
            .agent_panel
            .extra_input
            .clone()
            .filter(|_| self.agent_panel.extra_input_index == Some(i))
        {
            input.update(cx, |inp, cx| inp.set(&raw, cx));
        }
        if tokenize_extra_args(&raw).is_ok() {
            let mut next = self.agent_panel.defaults.clone();
            next.extra_args[i] = raw;
            self.store_defaults(next, cx);
        } else {
            cx.notify();
        }
    }
    pub(crate) fn toggle_agent_chip(&mut self, i: usize, seq: &'static [&'static str], cx: &mut Context<Self>) {
        let current = self
            .agent_panel
            .extra_input
            .as_ref()
            .filter(|_| self.agent_panel.extra_input_index == Some(i))
            .map(|inp| inp.read(cx).text())
            .unwrap_or_else(|| self.agent_panel.defaults.extra_args[i].clone());
        match agent_options::toggle_chip_raw(&current, seq) {
            Ok(updated) => self.set_extra_args(i, updated, cx),
            Err(_) => {
                self.agent_panel.error = Some(
                    self.labels["options"]["extraArgsFixQuoteFirst"]
                        .as_str()
                        .unwrap_or("Fix unclosed quotes before using quick chips")
                        .to_owned(),
                );
                cx.notify();
            }
        }
    }
    pub(crate) fn apply_agent_preset(&mut self, i: usize, preset_id: &str, cx: &mut Context<Self>) {
        let agent = ORDER[i];
        let Some(p) = self
            .agent_panel
            .all_presets(agent)
            .into_iter()
            .find(|p| p.id == preset_id)
        else {
            return;
        };
        let mut next = self.agent_panel.defaults.clone();
        next.permission_modes[i] = Some(p.permission);
        next.enabled.retain(|v| *v != agent);
        if p.permission == PermissionMode::Yolo {
            next.enabled.push(agent);
        }
        next.options[i] = p.options;
        next.extra_args[i] = p.extra_args_raw.clone();
        next.active_preset[i] = Some(p.id);
        self.store_defaults(next, cx);
        if let Some(input) = self
            .agent_panel
            .extra_input
            .clone()
            .filter(|_| self.agent_panel.extra_input_index == Some(i))
        {
            input.update(cx, |inp, cx| inp.set(&p.extra_args_raw, cx));
        }
    }
    pub(crate) fn save_custom_preset(&mut self, i: usize, name: String, cx: &mut Context<Self>) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let agent = ORDER[i];
        let raw = self
            .agent_panel
            .extra_input
            .as_ref()
            .filter(|_| self.agent_panel.extra_input_index == Some(i))
            .map(|inp| inp.read(cx).text())
            .unwrap_or_else(|| self.agent_panel.defaults.extra_args[i].clone());
        if tokenize_extra_args(&raw).is_err() {
            return;
        }
        let id = format!("custom:{}", crate::usage_cache::now_ms());
        let preset = LaunchPreset {
            id: id.clone(),
            name: trimmed.to_owned(),
            builtin: false,
            permission: self.agent_panel.permission_mode(agent),
            options: self.agent_panel.defaults.options[i].clone(),
            extra_args_raw: raw.clone(),
        };
        let mut next = self.agent_panel.defaults.clone();
        next.extra_args[i] = raw;
        next.custom_presets[i].push(preset);
        next.active_preset[i] = Some(id);
        self.agent_panel.adding_preset = false;
        self.agent_panel.preset_name_input = None;
        self.store_defaults(next, cx);
    }
    pub(crate) fn update_custom_preset(&mut self, i: usize, cx: &mut Context<Self>) {
        let agent = ORDER[i];
        let Some(active_id) = self.agent_panel.defaults.active_preset[i].clone() else {
            return;
        };
        let raw = self
            .agent_panel
            .extra_input
            .as_ref()
            .filter(|_| self.agent_panel.extra_input_index == Some(i))
            .map(|inp| inp.read(cx).text())
            .unwrap_or_else(|| self.agent_panel.defaults.extra_args[i].clone());
        if tokenize_extra_args(&raw).is_err() {
            return;
        }
        let mut next = self.agent_panel.defaults.clone();
        let mode = self.agent_panel.permission_mode(agent);
        let opts = next.options[i].clone();
        if let Some(p) = next.custom_presets[i]
            .iter_mut()
            .find(|p| p.id == active_id && !p.builtin)
        {
            p.permission = mode;
            p.options = opts;
            p.extra_args_raw = raw.clone();
            next.extra_args[i] = raw;
            self.store_defaults(next, cx);
        }
    }
    pub(crate) fn delete_custom_preset(&mut self, i: usize, preset_id: &str, cx: &mut Context<Self>) {
        let mut next = self.agent_panel.defaults.clone();
        let before = next.custom_presets[i].len();
        next.custom_presets[i].retain(|p| p.id != preset_id || p.builtin);
        if next.custom_presets[i].len() == before {
            return;
        }
        if next.active_preset[i].as_deref() == Some(preset_id) {
            next.active_preset[i] = None;
        }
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
    pub(crate) fn set_permission_mode(
        &mut self,
        only: Option<Agent>,
        mode: PermissionMode,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.agent_panel.defaults.clone();
        for (i, a) in ORDER.into_iter().enumerate() {
            if only.is_some_and(|id| id != a) {
                continue;
            }
            if only.is_none() && !configurable(a) {
                continue;
            }
            if !agent_options::available_modes(a).contains(&mode) {
                continue;
            }
            next.permission_modes[i] = Some(mode);
            next.enabled.retain(|v| *v != a);
            if mode == PermissionMode::Yolo {
                next.enabled.push(a);
            }
        }
        self.store_defaults(next, cx);
    }
    pub(crate) fn set_permissions(
        &mut self,
        only: Option<Agent>,
        value: bool,
        cx: &mut Context<Self>,
    ) {
        self.set_permission_mode(
            only,
            if value {
                PermissionMode::Yolo
            } else {
                PermissionMode::Manual
            },
            cx,
        );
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
                .is_some_and(|u| u.installing())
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
                        let _ = send.send_blocking(Detection::Quota(crate::status_usage::read(ORDER[i], force)));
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
                                Detection::Quota(values) => {
                                    panel.quota[i] = values.rings(ORDER[i], &this.labels["statusBar"]);
                                }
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
    p.defaults.permission_modes[1] = Some(PermissionMode::Auto);
    assert_eq!(p.permission_mode(Agent::Codex), PermissionMode::Auto);
    assert_eq!(p.preset(), None);
    p.defaults.permission_modes[1] = None;
    p.defaults.enabled = ORDER.to_vec();
    assert_eq!(p.preset(), Some(true));
    assert!(!p.yolo(Agent::Pi) && !p.yolo(Agent::PowerShell) && !p.yolo(Agent::OpenCode));
    assert_eq!(p.permission_mode(Agent::OpenCode), PermissionMode::Custom);
    assert!(permission_args(Agent::Codex, false).is_empty());
}

#[test]
fn native_defaults_roundtrip_and_legacy_migration() {
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("db")).expect("schema");
    let p = Panel::load(&db);
    assert!(!p.yolo(Agent::Codex));
    assert_eq!(p.permission_mode(Agent::Codex), PermissionMode::Manual);
    // 兼容旧版只有 enabled/options 的持久化 JSON。
    let legacy = r#"{"agent":"Claude","enabled":["Claude"],"options":[{},{},{},{},{},{},{}]}"#;
    db.save_agent_settings(legacy).expect("save legacy");
    let p = Panel::load(&db);
    assert!(p.yolo(Agent::Claude));
    assert_eq!(p.permission_mode(Agent::Claude), PermissionMode::Yolo);
    assert_eq!(p.default_agent(), Some(Agent::Claude));

    let mut d = Defaults {
        agent: Some(Agent::Codex),
        ..Default::default()
    };
    d.permission_modes[1] = Some(PermissionMode::Custom);
    d.extra_args[1] = "--enable prevent_idle_sleep".into();
    d.custom_presets[1].push(LaunchPreset {
        id: "custom:1".into(),
        name: "Nightly".into(),
        builtin: false,
        permission: PermissionMode::Auto,
        options: Options::default(),
        extra_args_raw: "--enable prevent_idle_sleep".into(),
    });
    d.active_preset[1] = Some("custom:1".into());
    db.save_agent_settings(&serde_json::to_string(&d).expect("json"))
        .expect("save new");
    let restored = Panel::load(&db);
    assert_eq!(restored.permission_mode(Agent::Codex), PermissionMode::Custom);
    assert_eq!(restored.extra_args(Agent::Codex), "--enable prevent_idle_sleep");
    assert_eq!(restored.all_presets(Agent::Codex).len(), 5);
    assert_eq!(restored.active_preset(Agent::Codex), Some("custom:1"));
}

#[test]
fn detail_tab_and_placeholder_adapt_per_agent() {
    assert_eq!(DetailTab::default_for(true, true), DetailTab::Config);
    assert_eq!(DetailTab::default_for(true, false), DetailTab::Details);
    assert_eq!(DetailTab::default_for(false, true), DetailTab::Details);
    assert_eq!(DetailTab::default_for(false, false), DetailTab::Details);

    let labels = crate::style::locale(1);
    let claude = extra_args_placeholder(&labels, Agent::Claude);
    let codex = extra_args_placeholder(&labels, Agent::Codex);
    let opencode = extra_args_placeholder(&labels, Agent::OpenCode);
    let grok = extra_args_placeholder(&labels, Agent::Grok);
    assert!(claude.contains("--verbose") && !claude.contains("prevent_idle_sleep"));
    assert!(codex.contains("prevent_idle_sleep"));
    assert!(opencode.contains("--print-logs") && !opencode.contains("prevent_idle_sleep"));
    assert!(!grok.contains("prevent_idle_sleep"));
}
