use super::{
    agent_options::{
        self, available_modes, fields, resolve_launch, tokenize_extra_args, ArgNotice, ArgSource,
        LaunchPreset, NoticeLevel, Options, PermissionMode, ResolvedLaunch,
    },
    agent_panel::{configurable, Panel, ORDER},
    input::Input,
    model::Agent,
    shell::{sized_agent_icon, symbol, tip},
    tools::settings::agent_view::ring,
    ui::{
        self, button, button_state, mix_color, modal_backdrop, modal_footer, modal_header,
        modal_shell, row_gap as row, tokens, ButtonVariant, ControlSize,
    },
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, Focusable, FontWeight, MouseButton, Window};
use std::time::Duration;

const SESSION_TITLE_SIZE: f32 = 16.;

#[derive(Clone)]
pub(super) struct Launcher {
    pub input: Entity<Input>,
    pub installed: Option<Vec<Agent>>,
    pub agent: Agent,
    pub editing: bool,
    pub(super) open: bool,
    pub(super) scroll: gpui::ScrollHandle,
    stamp: String,
    title: Option<String>,
    overrides: [Option<&'static str>; ORDER.len()],
    mode_overrides: [Option<PermissionMode>; ORDER.len()],
    preset_overrides: [Option<String>; ORDER.len()],
    extra_drafts: [Option<String>; ORDER.len()],
    extra_open: bool,
    extra_input: Option<Entity<Input>>,
    extra_input_agent: Option<Agent>,
    command_open: bool,
    copied: bool,
    pub(super) target_aux: bool,
}

fn task(agent: Agent) -> Option<&'static crate::agent_options::Field> {
    fields(agent)
        .iter()
        .find(|f| matches!(f.0, "effort" | "mode" | "permissionMode"))
}

fn choices(agent: Agent) -> impl Iterator<Item = &'static str> {
    task(agent)
        .into_iter()
        .flat_map(|f| f.2.iter().copied())
        .filter(|v| *v != "dont_ask")
        .chain(match agent {
            Agent::Grok => Some("bypassPermissions"),
            Agent::Qoder => Some("bypass_permissions"),
            _ => None,
        })
}

fn agent_pos(agent: Agent) -> Option<usize> {
    ORDER.iter().position(|a| *a == agent)
}

// 单次覆盖只写入新会话，预览和终端共用 resolve_launch 的参数映射。
fn resolve(
    panel: &Panel,
    agent: Agent,
    value: &str,
    mode_override: Option<PermissionMode>,
    extra_override: Option<&str>,
) -> (Options, PermissionMode, String, ResolvedLaunch) {
    let mut opts = panel.options(agent);
    let mut mode = mode_override.unwrap_or_else(|| panel.permission_mode(agent));
    if let Some(f) =
        task(agent).filter(|_| value != "inherit" && choices(agent).any(|v| v == value))
    {
        if f.0 == "permissionMode" {
            if matches!(value, "bypassPermissions" | "bypass_permissions") {
                mode = PermissionMode::Yolo;
            } else {
                if mode == PermissionMode::Yolo {
                    mode = PermissionMode::Manual;
                }
                opts.0.insert(f.0.into(), value.into());
            }
        } else {
            opts.0.insert(f.0.into(), value.into());
        }
    }
    let extra = extra_override
        .unwrap_or_else(|| panel.extra_args(agent))
        .to_owned();
    let resolved = resolve_launch(agent, mode, &opts, &extra, 0);
    (opts, mode, extra, resolved)
}

fn compact_version(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let first_line = trimmed.lines().next().unwrap_or(trimmed).trim();
    if let Some(token) = first_line
        .split_whitespace()
        .find(|part| part.chars().next().is_some_and(|c| c.is_ascii_digit() || c == 'v'))
    {
        token.trim_end_matches(|c: char| c == ',' || c == ')').to_owned()
    } else {
        first_line.to_owned()
    }
}

// 只比较会话预设能覆盖的字段。设置中的其他参数仍由智能体继承。
fn matching_preset(
    presets: &[LaunchPreset],
    preferred: Option<&str>,
    agent: Agent,
    mode: PermissionMode,
    choice: &str,
    options: &Options,
    extra: &str,
) -> Option<usize> {
    presets
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.permission == mode
                && p.extra_args_raw.trim() == extra.trim()
                && task(agent).is_none_or(|field| {
                    let value = p.options.value(field);
                    value == choice || (choice == "inherit" && value == options.value(field))
                })
        })
        .min_by_key(|(_, p)| (Some(p.id.as_str()) != preferred, !p.builtin))
        .map(|(index, _)| index)
}

// 按参数组换行，避免长命令将 -c 和配置值拆开。显示和复制共用参数转义。
fn command_groups(command: &str, resolved: &ResolvedLaunch) -> Vec<(ArgSource, String)> {
    let mut groups = vec![(ArgSource::Binary, command.to_owned())];
    let mut tokens = resolved.tokens.iter().peekable();
    while let Some(token) = tokens.next() {
        let mut text = agent_options::format_arg(&token.text);
        if token.text.starts_with('-') && token.text != "--" && !token.text.contains('=') {
            if let Some(value) =
                tokens.next_if(|v| v.source == token.source && !v.text.starts_with('-'))
            {
                text.push(' ');
                text.push_str(&agent_options::format_arg(&value.text));
            }
        }
        groups.push((token.source, text));
    }
    groups
}

impl Launcher {
    fn name(&self) -> String {
        self.title
            .clone()
            .unwrap_or_else(|| format!("{} {}", self.agent.name(), self.stamp))
    }
    fn finish_name(&mut self, save: bool, cx: &Context<Workbench>) {
        if self.editing && save {
            let text = self.input.read(cx).text();
            let name = text.trim();
            if !name.is_empty() && name != self.name() {
                self.title = Some(name.to_owned());
            }
        }
        self.editing = false;
    }
    fn choose(&mut self, agent: Agent) {
        self.agent = agent;
        self.open = false;
        self.copied = false;
        self.extra_open = false;
        self.command_open = false;
        self.scroll.set_offset(Default::default());
    }
    fn choice(&self) -> &'static str {
        agent_pos(self.agent)
            .and_then(|i| self.overrides[i])
            .unwrap_or("inherit")
    }
    pub(super) fn mode_override(&self) -> Option<PermissionMode> {
        agent_pos(self.agent).and_then(|i| self.mode_overrides[i])
    }
    fn extra_override(&self, cx: &Context<Workbench>) -> Option<String> {
        if let Some(inp) = &self.extra_input {
            if self.extra_input_agent == Some(self.agent) {
                return Some(inp.read(cx).text());
            }
        }
        agent_pos(self.agent).and_then(|i| self.extra_drafts[i].clone())
    }
    fn sync_draft_from_input(&mut self, cx: &Context<Workbench>) {
        if let Some(inp) = &self.extra_input {
            if let Some(agent) = self.extra_input_agent {
                if let Some(i) = agent_pos(agent) {
                    self.extra_drafts[i] = Some(inp.read(cx).text());
                }
            }
        }
    }
    fn active_preset<'a>(&'a self, panel: &'a Panel) -> Option<&'a str> {
        if let Some(i) = agent_pos(self.agent) {
            if let Some(id) = self.preset_overrides[i].as_deref() {
                return Some(id);
            }
        }
        panel.active_preset(self.agent)
    }
    fn available(&self) -> bool {
        self.installed
            .as_ref()
            .is_some_and(|a| a.contains(&self.agent))
    }
}

pub(super) fn installed_agents() -> Vec<Agent> {
    let found = crate::terminal::installed();
    crate::agent_panel::available(&found)
}

impl Workbench {
    pub(super) fn open_launcher(&mut self, cx: &mut Context<Self>) {
        self.open_launcher_inner(false, cx);
    }

    pub(super) fn open_launcher_for_aux(&mut self, cx: &mut Context<Self>) {
        self.open_launcher_inner(true, cx);
    }

    fn open_launcher_inner(&mut self, target_aux: bool, cx: &mut Context<Self>) {
        let agent = match self
            .agent_panel
            .default_agent()
            .unwrap_or(self.project.preferences.agent)
        {
            Agent::Cmd | Agent::PowerShell => Agent::Codex,
            a => a,
        };
        let input = cx.new(|cx| {
            let mut input = Input::new(self.theme, "", cx);
            input.borderless = true;
            input.font_size = SESSION_TITLE_SIZE;
            input.height = Some(32.);
            input.set_max_len(Some(80));
            input
        });
        let token = input.entity_id();
        self.chrome.launch = Some(Launcher {
            input,
            agent,
            installed: None,
            editing: false,
            open: false,
            scroll: gpui::ScrollHandle::new(),
            copied: false,
            stamp: chrono::Local::now().format("%H:%M:%S").to_string(),
            title: None,
            overrides: [None; ORDER.len()],
            mode_overrides: [None; ORDER.len()],
            preset_overrides: Default::default(),
            extra_drafts: Default::default(),
            extra_open: false,
            extra_input: None,
            extra_input_agent: None,
            command_open: false,
            target_aux,
        });
        self.chrome.menu = None;
        let probe = cx.background_spawn(async { installed_agents() });
        cx.spawn(async move |this, cx| {
            let installed = probe.await;
            let _ = this.update(cx, |this, cx| {
                let Some(l) = this
                    .chrome
                    .launch
                    .as_mut()
                    .filter(|l| l.input.entity_id() == token && l.installed.is_none())
                else {
                    return;
                };
                if !installed.contains(&l.agent) {
                    if let Some(a) = installed.first() {
                        l.choose(*a);
                    }
                }
                l.installed = Some(installed);
                cx.notify();
            });
        })
        .detach();
        let now = crate::usage_cache::now_ms();
        if self.agent_panel.rows.iter().any(|row| {
            row.as_ref().is_none_or(|r| {
                now.saturating_sub(r.checked_at) >= crate::usage_cache::REFRESH_INTERVAL_MS
            })
        }) {
            self.scan_agents(false, cx);
        }
        cx.notify();
    }

    fn ensure_launcher_extra_input(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let placeholder = self.labels["options"]["extraArgsPlaceholder"]
            .as_str()
            .unwrap_or("-c model_reasoning_effort=persistent --enable prevent_idle_sleep")
            .to_owned();
        let Some(l) = self.chrome.launch.as_mut() else {
            return;
        };
        let agent = l.agent;
        let initial = agent_pos(agent)
            .and_then(|i| l.extra_drafts[i].clone())
            .unwrap_or_else(|| self.agent_panel.extra_args(agent).to_owned());
        if let Some(inp) = &l.extra_input {
            if l.extra_input_agent == Some(agent) {
                inp.update(cx, |v, cx| {
                    v.theme = theme;
                    if v.text() != initial {
                        v.set(&initial, cx);
                    }
                });
                return;
            }
        }
        let inp = cx.new(|cx| {
            let mut v = Input::multiline(theme, &initial, cx);
            v.monospace = true;
            v.font_size = 12.;
            v.auto_rows = Some((2, 4));
            v.set_max_len(Some(1024));
            v.placeholder = placeholder;
            v
        });
        cx.observe(&inp, |this, entity, cx| {
            let text = entity.read(cx).text();
            if let Some(l) = this.chrome.launch.as_mut() {
                if l.extra_input_agent == Some(l.agent) {
                    if let Some(i) = agent_pos(l.agent) {
                        l.extra_drafts[i] = Some(text);
                        l.copied = false;
                    }
                }
            }
            cx.notify();
        })
        .detach();
        l.extra_input = Some(inp);
        l.extra_input_agent = Some(agent);
    }

    pub(super) fn launcher_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(l) = self.chrome.launch.as_mut() else {
            return false;
        };
        if l.input.read(cx).composing() {
            return false;
        }
        let extra_focused = l
            .extra_input
            .as_ref()
            .is_some_and(|inp| inp.focus_handle(cx).is_focused(w));
        if extra_focused {
            if k.key == "escape" {
                self.focus.focus(w, cx);
                cx.notify();
                return true;
            }
            return false;
        }
        match k.key.as_str() {
            "enter" | "escape" if l.editing => l.finish_name(k.key == "enter", cx),
            "up" | "down" if l.open => {
                if let Some(agents) = &l.installed {
                    if let Some(i) = agents.iter().position(|a| *a == l.agent) {
                        let next = if k.key == "up" {
                            i + agents.len() - 1
                        } else {
                            i + 1
                        };
                        l.agent = agents[next % agents.len()];
                        l.copied = false;
                    }
                }
            }
            "enter" | "escape" if l.open => l.open = false,
            "escape" => self.chrome.launch = None,
            "enter" => self.create_named(cx),
            "left" | "right" if k.modifiers.alt && !l.editing => {
                let target_agent = l.installed.as_ref().and_then(|agents| {
                    let i = agents.iter().position(|a| *a == l.agent)?;
                    let next = if k.key == "left" {
                        i + agents.len() - 1
                    } else {
                        i + 1
                    };
                    Some(agents[next % agents.len()])
                });
                if let Some(next_agent) = target_agent {
                    l.sync_draft_from_input(cx);
                    l.choose(next_agent);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn create_named(&mut self, cx: &mut Context<Self>) {
        if !self.chrome.launch.as_ref().is_some_and(Launcher::available) {
            return;
        }
        let Some(mut l) = self.chrome.launch.take() else {
            return;
        };
        l.finish_name(true, cx);
        let extra_ov = l.extra_override(cx);
        let (opts, mode, extra_raw, resolved) = resolve(
            &self.agent_panel,
            l.agent,
            l.choice(),
            l.mode_override(),
            extra_ov.as_deref(),
        );
        if !resolved.ok() {
            // 语法错误时保留弹窗并展开附加参数区让用户修复。
            l.extra_open = true;
            self.chrome.launch = Some(l);
            self.ensure_launcher_extra_input(cx);
            cx.notify();
            return;
        }
        let target_aux = l.target_aux;
        let id = if target_aux {
            self.project
                .model
                .register_session(l.agent, self.project.root.clone())
        } else {
            self.project
                .model
                .create_session(l.agent, self.project.root.clone())
        };
        if let Some(s) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
            s.title = l.name();
            s.titles.manual = l.title.is_some();
            s.options = opts;
            s.permission_mode = Some(mode);
            s.yolo = mode == PermissionMode::Yolo;
            s.extra_args = tokenize_extra_args(&extra_raw).unwrap_or_default();
            s.extra_args_raw = extra_raw;
        }
        self.tools.page = None;
        if target_aux {
            self.chrome
                .docks
                .open_aux_session(id, crate::docks::AuxKind::Task);
        } else {
            self.chrome.docks.focus = None;
        }
        self.launch(id, cx);
        self.changed(cx);
    }

    fn launch_agent_label(&self, agent: Agent, width: f32, trigger: bool) -> Div {
        let t = self.theme;
        let max_rings = if width < 480. { 1 } else { 4 };
        let mut line = ui::row()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .child(sized_agent_icon(agent, 20.))
            .child(
                div()
                    .flex_none()
                    .text_size(px(tokens::TEXT_INPUT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(agent.name()),
            );
        if let Some(i) = agent_pos(agent) {
            let version_text = self.agent_panel.rows[i]
                .as_ref()
                .and_then(|r| r.version.as_ref())
                .map(|v| compact_version(v))
                .unwrap_or_default();
            let version = if version_text.starts_with(|c: char| c.is_ascii_digit()) {
                format!("v{version_text}")
            } else {
                version_text
            };
            line = line.child(ui::muted(t, version).flex_1().min_w_0().truncate());
            let quotas = &self.agent_panel.quota[i];
            if !quotas.is_empty() {
                let template = self.labels["prefs"]["agents"]["quota"]["remainingPercent"]
                    .as_str()
                    .unwrap_or("{{value}}%");
                let gap = if quotas.len() > max_rings { 4. } else { 9. };
                let mut meters = ui::row()
                    .id((
                        if trigger {
                            "launch-trigger-quota"
                        } else {
                            "launch-option-quota"
                        },
                        i,
                    ))
                    .gap(px(gap))
                    .flex_none();
                let mut hints = Vec::with_capacity(quotas.len());
                for (title, v) in quotas {
                    hints.push(format!(
                        "{title} · {}",
                        template.replace("{{value}}", &v.to_string())
                    ));
                }
                for (_, v) in quotas.iter().take(max_rings) {
                    meters = meters.child(ring(t, *v));
                }
                if quotas.len() > max_rings {
                    meters = meters.child(
                        div()
                            .text_size(px(tokens::TEXT_MICRO))
                            .text_color(t.muted)
                            .child(format!("+{}", quotas.len() - max_rings)),
                    );
                }
                line = line.child(meters.tooltip(tip(hints.join("\n"), t)));
            }
        }
        line
    }

    pub(super) fn launch_permission_hint(&self, agent: Agent, mode: PermissionMode) -> String {
        let n = &self.labels["options"];
        let hint = if mode == PermissionMode::Yolo && agent != Agent::Codex {
            &n["permissionBypassHint"]
        } else {
            &n["permissionModeHints"][mode.key()]
        };
        hint.as_str().unwrap_or_default().to_owned()
    }

    fn launch_choice_label(&self, agent: Agent, value: &str) -> String {
        let n = &self.labels["options"];
        if matches!(agent, Agent::Claude | Agent::Codex) {
            return if value == "inherit" {
                &n["effortInherit"]
            } else if value == "persistent" {
                &n["effortPersistent"]
            } else {
                &self.labels["statusBar"]["effort"][value]
            }
            .as_str()
            .unwrap_or(value)
            .to_owned();
        }
        let suffix = match value {
            "inherit" => "Inherit",
            "accept-edits" | "acceptEdits" | "accept_edits" => "AcceptEdits",
            "plan" => "Plan",
            "default" => "Default",
            "auto" => "Auto",
            "dontAsk" | "dont_ask" => "DontAsk",
            "bypass_permissions" | "bypassPermissions" => "Bypass",
            _ => return value.to_owned(),
        };
        let prefix = task(agent).map_or("", |f| f.1);
        n[format!("{prefix}{suffix}")]
            .as_str()
            .unwrap_or(value)
            .to_owned()
    }

    pub(super) fn launch_modal(
        &self,
        l: &Launcher,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let n = &self.labels["options"];
        let tr = |key: &str| n[key].as_str().unwrap_or_default().to_owned();
        let mode_label = |m: PermissionMode| {
            n["permissionModes"][m.key()]
                .as_str()
                .unwrap_or(m.key())
                .to_owned()
        };
        let source_label = |s: ArgSource| {
            n["argSources"][s.key()]
                .as_str()
                .unwrap_or(s.key())
                .to_owned()
        };
        let notice_text = |nt: &ArgNotice| {
            let raw = n["notices"][nt.key]
                .as_str()
                .unwrap_or(nt.key)
                .replace("{{detail}}", &nt.detail);
            if let Some(prev) = &nt.previous {
                raw.replace("{{previous}}", prev)
            } else {
                raw
            }
        };
        let width = 580f32.min(w - 32.);
        let available = l.available();
        let empty_agents = l.installed.as_ref().is_some_and(|a| a.is_empty());
        let extra_ov = l.extra_override(cx);
        let (opts, mode, extra_raw, resolved) = resolve(
            &self.agent_panel,
            l.agent,
            l.choice(),
            l.mode_override(),
            extra_ov.as_deref(),
        );
        let mut header = modal_header(t).pl(px(10.)).pr(px(16.)).h(px(54.)).flex_none();
        header = if l.editing {
            header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(l.input.clone())
                    .when(self.chrome.launch.is_some(), |d| {
                        d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                l.finish_name(true, cx);
                            }
                            cx.notify();
                        }))
                    }),
            )
        } else {
            header.child(
                row()
                    .id("launch-name")
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px(px(11.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .text_size(px(SESSION_TITLE_SIZE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().truncate().child(if empty_agents {
                        if l.target_aux {
                            self.aux_label("newSideTask")
                        } else {
                            tr("title")
                        }
                    } else {
                        l.name()
                    }))
                    .tooltip(tip(tr("name"), t))
                    .when(!empty_agents, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                l.open = false;
                                l.editing = true;
                                let text = l.name();
                                l.input.update(cx, |input, cx| {
                                    input.set(&text, cx);
                                    input.select_all(cx);
                                });
                            }
                            cx.notify();
                        }))
                    }),
            )
        };
        let presets = self.agent_panel.all_presets(l.agent);
        if available && (configurable(l.agent) || !presets.is_empty()) {
            let target_agent = l.agent;
            header = header.child(
                ui::icon_button(
                    t,
                    "launch-manage-presets",
                    ControlSize::Regular,
                    symbol("settings", 18.),
                )
                .text_color(t.muted)
                .tooltip(tip(tr("permissionManagedInSettings"), t))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chrome.launch = None;
                    this.tools.page = None;
                    this.tools.prefs = "agents";
                    this.action(crate::style::Command::Settings, cx);
                    if let Some(pos) = agent_pos(target_agent) {
                        this.agent_panel.details = Some(pos);
                        this.sync_agent_detail_inputs(pos, cx);
                    }
                })),
            );
        }
        let open = l.open;
        let hover_border = mix_color(t.card_border, t.accent, 0.45);
        let agent_field: Div = if empty_agents {
            div()
                .text_size(px(tokens::TEXT_BODY))
                .text_color(t.muted)
                .child(tr("noAgents"))
        } else {
            let mut select = ui::select_trigger_box(t, open)
                .rounded(px(tokens::RADIUS_PANEL))
                .bg(t.app)
                .border_color(if open { t.accent } else { t.card_border })
                .when(available && !open, |d| {
                    d.hover(move |s| s.border_color(hover_border))
                })
                .child(
                    ui::select_trigger("choose-agent", open, cx, move |this, next| {
                        if let Some(l) = this.chrome.launch.as_mut().filter(|_| available) {
                            l.open = next;
                        }
                    })
                    .h(px(44.))
                    .text_color(t.text)
                    .text_size(px(tokens::TEXT_BODY))
                    .when(available, |d| {
                        d.child(self.launch_agent_label(l.agent, width, true))
                            .child(ui::select_arrow(open, 16.))
                    })
                    .when(!available, |d| {
                        d.cursor_default()
                            .text_color(t.muted)
                            .child(tr("detecting"))
                    }),
                );
            if let Some(installed) = l
                .installed
                .as_ref()
                .filter(|_| self.chrome.dropdown.key() == Some("launch-agents"))
            {
                let mut list = ui::select_dropdown(t, "launch-agents", (h * 0.5 - 24.).min(320.))
                    .w(px(width - 36.))
                    .when(l.open, |d| {
                        d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                l.open = false;
                            }
                            cx.notify();
                        }))
                    });
                for &agent in installed {
                    let active = l.agent == agent;
                    list = list.child(
                        ui::list_row(t, agent.name(), active, 40.)
                            .rounded_none()
                            .text_color(t.text)
                            .text_size(px(tokens::TEXT_BODY))
                            .child(self.launch_agent_label(agent, width, false))
                            .child(div().w(px(13.)).flex_none())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(l) = &mut this.chrome.launch {
                                    l.sync_draft_from_input(cx);
                                    l.choose(agent);
                                }
                                cx.notify();
                            })),
                    );
                }
                let target = gpui::Bounds::new(
                    gpui::point(px(-1.), px(0.)),
                    gpui::size(px(width - 36.), px(44.)),
                );
                select = select.child(gpui::deferred(
                    gpui::anchored()
                        .position_mode(gpui::AnchoredPositionMode::Local)
                        .attach(target, gpui::Anchor::BottomLeft)
                        .child(self.chrome.dropdown.layer(list)),
                ));
            }
            select
        };

        let mut body = ui::col()
            .flex_none()
            .text_size(px(tokens::TEXT_BODY))
            .text_color(t.muted)
            .child(
                ui::col()
                    .px(px(18.))
                    .pt(px(16.))
                    .when(!available, |d| d.pb(px(16.)))
                    .child(agent_field),
            );

        if available {
            let mode_hint = |m| self.launch_permission_hint(l.agent, m);
            // 窄窗改为上下排列，让长标签和自定义预设自然换行。
            let field = |key: &str, control: Div| {
                let label = ui::field_label(t, tr(key), ui::FieldSize::Body);
                if width < 530. {
                    ui::col().gap_2().child(label).child(control)
                } else {
                    row()
                        .gap(px(12.))
                        .child(label.w(px(108.)).flex_none())
                        .child(control.flex_1().min_w_0())
                }
            };
            let mut fields = ui::col().p(px(18.)).gap(px(16.));
            if !presets.is_empty() {
                let selected = matching_preset(
                    &presets,
                    l.active_preset(&self.agent_panel),
                    l.agent,
                    mode,
                    l.choice(),
                    &opts,
                    &extra_raw,
                );
                let mut pills = ui::row()
                    .flex_wrap()
                    .gap(px(6.))
                    .text_size(px(tokens::TEXT_LABEL));
                for (j, pr) in presets.iter().enumerate() {
                    let selected_p = selected == Some(j);
                    let label_p = if pr.builtin {
                        n["presetsBuiltin"][pr.name.as_str()]
                            .as_str()
                            .unwrap_or(&pr.name)
                            .to_owned()
                    } else {
                        pr.name.clone()
                    };
                    let hint = if pr.builtin && pr.name == "persistent" {
                        tr("persistentPresetHint")
                    } else if pr.builtin {
                        mode_hint(pr.permission)
                    } else {
                        format!("{label_p}\n{}", mode_hint(pr.permission))
                    };
                    let pr_clone = pr.clone();
                    pills = pills.child(
                        ui::toggle_button(
                            t,
                            ("launch-preset", j),
                            div().truncate().child(label_p),
                            selected_p,
                        )
                        .h(px(32.))
                        .max_w_full()
                        .flex_grow(1.)
                        .when(selected_p, |d| {
                            d.bg(t.active).font_weight(FontWeight::SEMIBOLD)
                        })
                        .tooltip(tip(hint, t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                if let Some(i) = agent_pos(l.agent) {
                                    l.preset_overrides[i] = Some(pr_clone.id.clone());
                                    l.mode_overrides[i] = Some(pr_clone.permission);
                                    if let Some(f) = task(l.agent) {
                                        l.overrides[i] = Some(pr_clone.options.value(f));
                                    }
                                    l.extra_drafts[i] = Some(pr_clone.extra_args_raw.clone());
                                    l.copied = false;
                                    if let Some(inp) = &l.extra_input {
                                        if l.extra_input_agent == Some(l.agent) {
                                            let txt = pr_clone.extra_args_raw.clone();
                                            inp.update(cx, |v, cx| v.set(&txt, cx));
                                        }
                                    }
                                }
                            }
                            cx.notify();
                        })),
                    );
                }
                let title = if selected.is_some() {
                    "presetsTitle"
                } else {
                    "customPresetLabel"
                };
                fields = fields.child(field(title, pills));
            }

            let selected_bg = mix_color(t.panel, t.accent, 0.15);
            let modes = available_modes(l.agent);
            if modes.len() > 1 {
                let def_mode = self.agent_panel.permission_mode(l.agent);
                let mut strip = ui::segmented_strip(t).flex_wrap();
                for (j, &m) in modes.iter().enumerate() {
                    let selected_m = mode == m;
                    let mut hint = mode_hint(m);
                    if selected_m && mode != def_mode {
                        hint.push('\n');
                        hint.push_str(&tr("defaultValue").replace("{{value}}", &mode_label(def_mode)));
                    }
                    // 风险图标固定在选项内，切换权限时不增减表单行。
                    let seg = ui::segment_base(t, ("launch-mode", j), selected_m)
                        .flex_grow(1.)
                        .justify_center()
                        .when(m == PermissionMode::Yolo, |d| {
                            d.child(div().text_color(t.yellow).child(symbol("warning", 15.)))
                        })
                        .child(mode_label(m))
                        .when(selected_m, |d| {
                            d.bg(selected_bg)
                                .text_color(t.text)
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .tooltip(tip(hint, t));
                    strip = strip.child(seg.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(l) = &mut this.chrome.launch {
                            if let Some(i) = agent_pos(l.agent) {
                                l.mode_overrides[i] = Some(m);
                                l.copied = false;
                            }
                        }
                        cx.notify();
                    })));
                }
                fields = fields.child(field("permissionModeLabel", strip));
            }

            // 主任务选项（Codex effort / Claude effort / Antigravity mode 等）
            if let Some((i, f)) = agent_pos(l.agent).zip(task(l.agent)) {
                let base = self.agent_panel.options(l.agent);
                let default = if f.0 == "permissionMode" && self.agent_panel.yolo(l.agent) {
                    "bypassPermissions"
                } else {
                    base.value(f)
                };
                let default_label =
                    if matches!(l.agent, Agent::Claude | Agent::Codex) && default == "inherit" {
                        self.labels["statusBar"]["effort"]["auto"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| self.launch_choice_label(l.agent, default))
                    } else {
                        self.launch_choice_label(l.agent, default)
                    };
                let overridden = resolved.overridden.contains(f.0);
                let mut strip = ui::segmented_strip(t).flex_wrap();
                for (j, v) in choices(l.agent).enumerate() {
                    let active = l.choice() == v;
                    let full = self.launch_choice_label(l.agent, v);
                    let label = if f.0 == "effort" {
                        n["effortShort"][v].as_str().unwrap_or(&full).to_owned()
                    } else {
                        full.clone()
                    };
                    let hint = if v == "inherit" {
                        tr("defaultValue").replace("{{value}}", &default_label)
                    } else if v == "persistent" {
                        format!("{full} (persistent)")
                    } else {
                        full
                    };
                    strip = strip.child(
                        ui::segment(t, ("launch-option", j), label, active && !overridden)
                            .flex_grow(1.)
                            .justify_center()
                            .when(f.0 == "effort", |d| d.flex_1().min_w(px(48.)).px_0())
                            .when(active && !overridden, |d| {
                                d.bg(selected_bg)
                                    .text_color(t.text)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .tooltip(tip(hint, t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(l) = &mut this.chrome.launch {
                                    l.overrides[i] = Some(v);
                                    l.copied = false;
                                }
                                cx.notify();
                            })),
                    );
                }
                fields = fields.child(field(f.1, strip));
                if overridden {
                    fields = fields.child(ui::muted(t, tr("overriddenByExtra")));
                }
            }
            body = body.child(fields);

            // 高级附加参数：默认折叠为单行入口，展开后编辑 extra_args 与快捷芯片
            let has_err = resolved.error.is_some();
            let has_warn = resolved
                .notices
                .iter()
                .any(|nt| nt.level == NoticeLevel::Warn);
            let count = resolved.extra_count;
            let mut extra_sec = ui::col()
                .px(px(18.))
                .pt(px(5.))
                .pb(px(5.))
                .gap_2()
                .border_t_1()
                .border_color(t.card_border)
                .child(
                    row()
                        .id("launch-toggle-extra")
                        .gap(px(6.))
                        .h(px(30.))
                        .cursor_pointer()
                        .hover(move |s| s.text_color(t.text))
                        .child(symbol(if l.extra_open { "down" } else { "right" }, 16.))
                        .child(tr("extraArgsTitle"))
                        .when(count > 0, |d| {
                            d.child(
                                ui::count_badge(t, count)
                                    .relative()
                                    .top_0()
                                    .right_0()
                                    .bg(t.app)
                                    .text_color(t.muted)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(tokens::TEXT_LABEL)),
                            )
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            let opening =
                                this.chrome.launch.as_ref().is_some_and(|l| !l.extra_open);
                            if let Some(l) = &mut this.chrome.launch {
                                l.extra_open = opening;
                                if opening && !l.command_open {
                                    l.scroll.scroll_to_bottom();
                                }
                            }
                            if opening {
                                this.ensure_launcher_extra_input(cx);
                            }
                            cx.notify();
                        })),
                );
            if l.extra_open {
                if let Some(inp) = &l.extra_input {
                    if l.extra_input_agent == Some(l.agent) {
                        extra_sec = extra_sec.child(inp.clone());
                    }
                }
                let chips = agent_options::quick_chips(l.agent);
                if !chips.is_empty() {
                    let parsed = tokenize_extra_args(&extra_raw).unwrap_or_default();
                    let mut chip_row = ui::row().flex_wrap().gap(px(6.));
                    for ch in chips {
                        let active_chip =
                            agent_options::token_seq_index(&parsed, ch.tokens).is_some();
                        let chip_text = ch
                            .label_key
                            .and_then(|k| n[k].as_str())
                            .unwrap_or(ch.label_literal);
                        let seq = ch.tokens;
                        chip_row = chip_row.child(
                            ui::row()
                                .id(gpui::SharedString::from(format!("launch-chip-{}", ch.id)))
                                .h(px(23.))
                                .px(px(7.))
                                .gap(px(4.))
                                .rounded(px(tokens::RADIUS_SEGMENT))
                                .border_1()
                                .border_color(if active_chip { t.accent } else { t.card_border })
                                .bg(if active_chip { t.active } else { t.panel })
                                .text_color(if active_chip { t.accent } else { t.muted })
                                .font_family(crate::style::CODE)
                                .text_size(px(11.))
                                .cursor_pointer()
                                .hover(move |s| {
                                    if active_chip {
                                        s
                                    } else {
                                        s.bg(t.hover).text_color(t.text)
                                    }
                                })
                                .child(format!(
                                    "{} {chip_text}",
                                    if active_chip { "✓" } else { "+" }
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let current = this
                                        .chrome
                                        .launch
                                        .as_ref()
                                        .and_then(|l| l.extra_override(cx))
                                        .unwrap_or_else(|| {
                                            this.chrome
                                                .launch
                                                .as_ref()
                                                .map(|l| this.agent_panel.extra_args(l.agent).to_owned())
                                                .unwrap_or_default()
                                        });
                                    if let Ok(updated) = agent_options::toggle_chip_raw(&current, seq) {
                                        if let Some(l) = &mut this.chrome.launch {
                                            if let Some(i) = agent_pos(l.agent) {
                                                l.extra_drafts[i] = Some(updated.clone());
                                            }
                                            l.copied = false;
                                            if let Some(inp) = &l.extra_input {
                                                if l.extra_input_agent == Some(l.agent) {
                                                    inp.update(cx, |v, cx| v.set(&updated, cx));
                                                }
                                            }
                                        }
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    extra_sec = extra_sec.child(chip_row);
                }
            }
            if l.extra_open || has_err || has_warn {
                for nt in &resolved.notices {
                    let (fg, bg) = match nt.level {
                        NoticeLevel::Error => (t.remove, mix_color(t.panel, t.remove, 0.12)),
                        NoticeLevel::Warn => (t.yellow, mix_color(t.panel, t.yellow, 0.12)),
                        NoticeLevel::Info => (t.muted, mix_color(t.panel, t.accent, 0.08)),
                    };
                    extra_sec = extra_sec.child(
                        div()
                            .px(px(9.))
                            .py(px(6.))
                            .rounded(px(tokens::RADIUS_CONTROL))
                            .bg(bg)
                            .text_color(fg)
                            .text_size(px(11.5))
                            .child(notice_text(nt)),
                    );
                }
            }
            body = body.child(extra_sec);
        }

        let token = l.input.entity_id();
        if let Some(i) = agent_pos(l.agent).filter(|_| available) {
            let binary = crate::agents::AGENT_DEFINITIONS[i].command;
            let cmd = resolved.command_preview(binary);
            let toggle = row()
                .id("launch-toggle-command")
                .gap(px(6.))
                .flex_1()
                .h(px(30.))
                .cursor_pointer()
                .hover(move |s| s.text_color(t.text))
                .child(symbol(if l.command_open { "down" } else { "right" }, 16.))
                .child(tr("commandPreview"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(l) = &mut this.chrome.launch {
                        l.command_open = !l.command_open;
                        if l.command_open {
                            l.scroll.scroll_to_bottom();
                        }
                    }
                    cx.notify();
                }));
            let copy = ui::icon_button(
                t,
                "copy-launch-command",
                ControlSize::Compact,
                symbol(if l.copied { "check" } else { "copy" }, 16.),
            )
            .text_color(t.muted)
            .tooltip(tip(
                tr(if l.copied {
                    "commandCopied"
                } else {
                    "commandCopyHint"
                }),
                t,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(cmd.clone()));
                if let Some(l) = &mut this.chrome.launch {
                    l.copied = true;
                }
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(1800))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(l) = this
                            .chrome
                            .launch
                            .as_mut()
                            .filter(|l| l.input.entity_id() == token)
                        {
                            l.copied = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }));
            let mut section = ui::col()
                .px(px(18.))
                .pb(px(8.))
                .child(row().child(toggle).child(copy));
            if l.command_open {
                let mut code = ui::row()
                    .flex_wrap()
                    .gap_x(px(7.))
                    // 两行内切换预设时保持弹窗原位，更长的命令仍可自然换行。
                    .min_h(px(54.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(tokens::RADIUS_CONTROL))
                    .bg(t.app)
                    .text_color(t.text)
                    .font_family(crate::style::CODE)
                    .text_size(px(tokens::TEXT_LABEL))
                    .line_height(px(18.));
                for (j, (source, text)) in command_groups(binary, &resolved).into_iter().enumerate()
                {
                    let hint = tr("commandSource").replace("{{source}}", &source_label(source));
                    let part = div()
                        .id(("launch-command-part", j))
                        .flex_none()
                        .max_w_full()
                        .when(source == ArgSource::System, |d| d.text_color(t.muted))
                        .when(source == ArgSource::Binary, |d| {
                            d.text_color(mix_color(t.text, t.accent, 0.5))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .child(if source == ArgSource::Binary {
                            format!("$ {text}")
                        } else {
                            text
                        })
                        .tooltip(tip(hint, t));
                    code = code.child(part);
                }
                section = section.pb(px(14.)).gap(px(4.)).child(code);
            }
            body = body.child(section);
        }

        let can_create = available && resolved.ok();
        let footer = modal_footer(t)
            .px(px(18.))
            .justify_end()
            .child(
                button(
                    t,
                    "dismiss-launch",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    self.t("cancel"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chrome.launch = None;
                    cx.notify()
                })),
            )
            .child(
                button_state(
                    t,
                    "create-session",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    !can_create,
                    self.t("launchCreate"),
                )
                .gap(px(6.))
                .child(symbol("open-session", 18.))
                .when(can_create, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.create_named(cx)))
                }),
            );
        let modal = modal_shell(t, width)
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .max_h(px((h - 32.).max(160.)))
            .child(header)
            .child(
                ui::col()
                    .id("launch-body")
                    .overflow_y_scroll()
                    .track_scroll(&l.scroll)
                    .child(body),
            )
            .child(footer);
        root.child(
            modal_backdrop()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(l) = &mut this.chrome.launch {
                            if open {
                                l.open = false;
                            } else {
                                this.chrome.launch = None;
                            }
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(ui::motion::dialog(modal)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_choices_do_not_change_defaults() {
        let panel = Panel::default();
        for (agent, value, expected) in [
            (
                Agent::Codex,
                "high",
                if cfg!(windows) {
                    "--no-daemon -c model_reasoning_effort=high"
                } else {
                    "-c model_reasoning_effort=high"
                },
            ),
            (
                Agent::Codex,
                "persistent",
                if cfg!(windows) {
                    "--no-daemon -c model_reasoning_effort=persistent"
                } else {
                    "-c model_reasoning_effort=persistent"
                },
            ),
            (Agent::Claude, "max", "--effort max"),
            (Agent::Antigravity, "plan", "--mode plan"),
            (Agent::Grok, "acceptEdits", "--permission-mode acceptEdits"),
            (Agent::Qoder, "plan", "--permission-mode plan"),
            (Agent::Grok, "bypassPermissions", "--always-approve"),
            (
                Agent::Qoder,
                "bypass_permissions",
                "--permission-mode bypass_permissions",
            ),
        ] {
            let (_, _, _, resolved) = resolve(&panel, agent, value, None, None);
            assert_eq!(resolved.args.join(" "), expected);
            let (_, _, _, def) = resolve(&panel, agent, "inherit", None, None);
            if cfg!(windows) && agent == Agent::Codex {
                assert_eq!(def.args, ["--no-daemon"]);
            } else {
                assert!(def.args.is_empty());
            }
        }
        let (_, _, _, auto) = resolve(
            &panel,
            Agent::Codex,
            "inherit",
            Some(PermissionMode::Auto),
            Some("--enable prevent_idle_sleep"),
        );
        assert!(auto.args.iter().any(|s| s == "--approve-for-me"));
        assert!(auto.args.iter().any(|s| s == "prevent_idle_sleep"));
        let (_, _, _, custom) = resolve(
            &panel,
            Agent::Codex,
            "inherit",
            Some(PermissionMode::Custom),
            Some("--sandbox read-only"),
        );
        assert!(!custom.args.iter().any(|s| s == "--approve-for-me"));
        assert!(custom.args.iter().any(|s| s == "--sandbox"));
        assert!(task(Agent::OpenCode).is_none());
        assert!(task(Agent::Pi).is_none());
        let (_, mode, _, _) = resolve(&panel, Agent::Codex, "bypassPermissions", None, None);
        assert_ne!(mode, PermissionMode::Yolo);
        assert_eq!(
            choices(Agent::Grok).collect::<Vec<_>>(),
            vec![
                "inherit",
                "default",
                "acceptEdits",
                "plan",
                "auto",
                "dontAsk",
                "bypassPermissions"
            ]
        );
        assert_eq!(compact_version("codex-cli 0.42.1 (abc)"), "0.42.1");
        assert_eq!(compact_version("v1.2.3\nextra"), "v1.2.3");
    }

    #[test]
    fn preset_selection_follows_session_edits() {
        let mut presets = agent_options::builtin_presets(Agent::Codex);
        let persistent = presets[2].clone();
        let full = PermissionMode::Yolo;
        let selected =
            |presets: &[LaunchPreset], mode, choice: &str, extra: &str, id: Option<&str>| {
                matching_preset(
                    presets,
                    id,
                    Agent::Codex,
                    mode,
                    choice,
                    &Options::default(),
                    extra,
                )
            };
        assert_eq!(selected(&presets, full, "inherit", "", None), Some(3));
        assert_eq!(
            selected(
                &presets,
                full,
                "persistent",
                &persistent.extra_args_raw,
                Some(&persistent.id)
            ),
            None
        );
        assert_eq!(
            selected(
                &presets,
                PermissionMode::Auto,
                "persistent",
                &persistent.extra_args_raw,
                None
            ),
            Some(2)
        );
        assert_eq!(
            selected(&presets, PermissionMode::Auto, "inherit", "--fast", None),
            None
        );
        let mut saved = presets[3].clone();
        saved.builtin = false;
        saved.id = "saved".into();
        presets.push(saved);
        assert_eq!(
            selected(&presets, full, "inherit", "", Some("saved")),
            Some(4)
        );
    }

    #[test]
    fn command_groups_keep_sources_and_match_clipboard_text() {
        let (_, _, _, resolved) = resolve(
            &Panel::default(),
            Agent::Codex,
            "persistent",
            Some(PermissionMode::Yolo),
            Some(r#"--enable prevent_idle_sleep --model "带 空格" --fast"#),
        );
        let groups = command_groups("codex", &resolved);
        let joined = groups
            .iter()
            .map(|(_, part)| part.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined, resolved.command_preview("codex"));
        assert!(groups.contains(&(
            ArgSource::Option,
            "-c model_reasoning_effort=persistent".into()
        )));
        assert!(groups.contains(&(ArgSource::Extra, "--enable prevent_idle_sleep".into())));
        assert!(groups.contains(&(ArgSource::Extra, r#"--model "带 空格""#.into())));
        assert!(groups.contains(&(ArgSource::Extra, "--fast".into())));
    }

    #[test]
    fn launcher_labels_exist_in_all_locales() {
        for i in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(i);
            assert!(
                labels["prefs"]["agents"]["quota"]["remainingPercent"].is_string(),
                "{i}: remainingPercent"
            );
            for key in [
                "name",
                "agent",
                "permissionBypassHint",
                "persistentPresetHint",
                "commandPreview",
                "defaultValue",
                "commandCopyHint",
                "commandCopied",
                "permissionManagedInSettings",
                "detecting",
                "noAgents",
                "effortInherit",
                "effortPersistent",
                "permissionModeLabel",
                "presetsTitle",
                "extraArgsTitle",
                "customPresetLabel",
                "commandSource",
            ] {
                assert!(labels["options"][key].is_string(), "{i}: {key}");
            }
            for mode in ["manual", "auto", "yolo", "custom"] {
                for group in ["permissionModes", "permissionModeHints"] {
                    assert!(labels["options"][group][mode].is_string(), "{i}: {group} {mode}");
                }
            }
            for preset in agent_options::builtin_presets(Agent::Codex) {
                assert!(labels["options"]["presetsBuiltin"][&preset.name].is_string());
            }
            for value in choices(Agent::Codex).chain(choices(Agent::Claude)) {
                let short = labels["options"]["effortShort"][value].as_str().expect("effort label");
                assert!(!short.is_empty() && !short.contains(" - "), "{i}: {value}");
            }
            for src in ["bin", "sys", "perm", "opt", "extra"] {
                assert!(labels["options"]["argSources"][src].is_string(), "{i}: src {src}");
            }
            for value in ["low", "medium", "high", "xhigh", "max"] {
                assert!(
                    labels["statusBar"]["effort"][value].is_string(),
                    "{i}: {value}"
                );
            }
        }
    }
}
