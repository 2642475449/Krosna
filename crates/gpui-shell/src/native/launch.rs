use super::{
    agent_options::{fields, Options},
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
use gpui::{div, prelude::*, px, Context, Div, Entity, FontWeight, MouseButton};
use std::time::Duration;

#[derive(Clone)]
pub(super) struct Launcher {
    pub input: Entity<Input>,
    pub installed: Option<Vec<Agent>>,
    pub agent: Agent,
    pub editing: bool,
    pub(super) open: bool,
    stamp: String,
    title: Option<String>,
    overrides: [Option<&'static str>; ORDER.len()],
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

// 单次覆盖只写入新会话，预览和终端共用 Options::args 的参数映射。
fn resolve(panel: &Panel, agent: Agent, value: &str) -> (Options, bool) {
    let mut opts = panel.options(agent);
    let mut yolo = panel.yolo(agent);
    if let Some(f) =
        task(agent).filter(|_| value != "inherit" && choices(agent).any(|v| v == value))
    {
        if f.0 == "permissionMode" {
            yolo = matches!(value, "bypassPermissions" | "bypass_permissions");
        }
        if !yolo || f.0 != "permissionMode" {
            opts.0.insert(f.0.into(), value.into());
        }
    }
    (opts, yolo)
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

fn agent_columns(width: f32) -> (usize, f32, f32) {
    if width < 480. {
        (1, 68., 48.)
    } else {
        (4, 88., 132.)
    }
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
    }
    fn choice(&self) -> &'static str {
        ORDER
            .iter()
            .position(|a| *a == self.agent)
            .and_then(|i| self.overrides[i])
            .unwrap_or("inherit")
    }
    fn available(&self) -> bool {
        self.installed
            .as_ref()
            .is_some_and(|a| a.contains(&self.agent))
    }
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
            input.font_size = 15.;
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
            copied: false,
            stamp: chrono::Local::now().format("%H:%M:%S").to_string(),
            title: None,
            overrides: [None; ORDER.len()],
            target_aux,
        });
        self.chrome.menu = None;
        let probe = cx.background_spawn(async { crate::terminal::installed() });
        cx.spawn(async move |this, cx| {
            let found = probe.await;
            let installed: Vec<_> = ORDER.into_iter().filter(|a| found.contains(a)).collect();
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
    pub(super) fn launcher_key(&mut self, k: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.chrome.launch.as_mut() else {
            return false;
        };
        if l.input.read(cx).composing() {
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
                if let Some(agents) = &l.installed {
                    if let Some(i) = agents.iter().position(|a| *a == l.agent) {
                        let next = if k.key == "left" {
                            i + agents.len() - 1
                        } else {
                            i + 1
                        };
                        l.choose(agents[next % agents.len()]);
                    }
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
            (s.options, s.yolo) = resolve(&self.agent_panel, l.agent, l.choice());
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
        let (max_rings, version_w, quota_w) = agent_columns(width);
        let mut line = ui::row()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .child(sized_agent_icon(agent, 18.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(agent.name()),
            );
        if let Some(i) = ORDER.iter().position(|a| *a == agent) {
            let version_text = self.agent_panel.rows[i]
                .as_ref()
                .and_then(|r| r.version.as_ref())
                .map(|v| compact_version(v))
                .unwrap_or_default();
            let version_cell = div()
                .w(px(version_w))
                .flex_none()
                .truncate()
                .text_size(px(tokens::TEXT_LABEL))
                .text_color(t.tertiary)
                .child(version_text);

            let quotas = &self.agent_panel.quota[i];
            let mut quota_cell = ui::row().w(px(quota_w)).flex_none();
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
                quota_cell = quota_cell.child(meters.tooltip(tip(hints.join("\n"), t)));
            }

            line = line.child(
                ui::row()
                    .gap(px(12.))
                    .flex_none()
                    .child(version_cell)
                    .child(quota_cell),
            );
        }
        line
    }

    fn launch_choice_label(&self, agent: Agent, value: &str) -> String {
        let n = &self.labels["options"];
        if matches!(agent, Agent::Claude | Agent::Codex) {
            return if value == "inherit" {
                &n["effortInherit"]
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
        let width = 580f32.min(w - 32.);
        let available = l.available();
        let empty_agents = l.installed.as_ref().is_some_and(|a| a.is_empty());
        let (opts, yolo) = resolve(&self.agent_panel, l.agent, l.choice());
        let mut header = modal_header(t).px(px(18.)).h(px(62.));
        header = if l.editing {
            header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(l.input.clone())
                    .when(self.chrome.launch.is_some(), |d| d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                        if let Some(l) = &mut this.chrome.launch {
                            l.finish_name(true, cx);
                        }
                        cx.notify();
                    }))),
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
                    .text_size(px(tokens::TEXT_TITLE))
                    .child(
                        div()
                            .truncate()
                            .child(if empty_agents {
                                if l.target_aux {
                                    self.aux_label("newSideTask")
                                } else {
                                    tr("title")
                                }
                            } else {
                                l.name()
                            }),
                    )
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
        if available && configurable(l.agent) {
            header = header.child(
                div()
                    .id("launch-permission")
                    .cursor_pointer()
                    .px(px(4.))
                    .py(px(5.))
                    .rounded(px(tokens::RADIUS_SEGMENT))
                    .text_size(px(tokens::TEXT_MICRO))
                    .text_color(if yolo { t.yellow } else { t.muted })
                    .hover(move |s| s.bg(t.hover))
                    .child(tr(if yolo { "yoloActive" } else { "manualActive" }))
                    .tooltip(tip(tr("permissionManagedInSettings"), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chrome.launch = None;
                        this.tools.page = None;
                        this.tools.prefs = "agents";
                        this.action(crate::style::Command::Settings, cx);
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
                    d.hover(move |s| s.bg(t.hover).border_color(hover_border))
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
                                .child(crate::ui::select_arrow(open, 13.))
                        })
                        .when(!available, |d| {
                            d.cursor_default()
                                .text_color(t.muted)
                                .child(tr("detecting"))
                        }),
                );
            if let Some(installed) = l.installed.as_ref()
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
            .text_size(px(tokens::TEXT_LABEL))
            .text_color(t.muted)
            .child(
                ui::col()
                    .px(px(18.))
                    .py(px(16.))
                    .gap_2()
                    .child(ui::muted(t, tr("agent")))
                    .child(agent_field),
            );
        if let Some((i, f)) = ORDER
            .iter()
            .position(|a| *a == l.agent)
            .zip(task(l.agent))
            .filter(|_| available)
        {
            let base = self.agent_panel.options(l.agent);
            let default = if f.0 == "permissionMode" && self.agent_panel.yolo(l.agent) {
                "bypassPermissions"
            } else {
                base.value(f)
            };
            let default_label = if matches!(l.agent, Agent::Claude | Agent::Codex)
                && default == "inherit"
            {
                self.labels["statusBar"]["effort"]["auto"]
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.launch_choice_label(l.agent, default))
            } else {
                self.launch_choice_label(l.agent, default)
            };
            let mut pills = ui::row().flex_wrap().gap_2();
            for (j, v) in choices(l.agent).enumerate() {
                let active = l.choice() == v;
                pills = pills.child(
                    ui::row()
                        .id(("launch-option", j))
                        .justify_center()
                        .min_w(px(28.))
                        .min_h(px(28.))
                        .px(px(9.))
                        .py(px(5.))
                        .rounded(px(tokens::RADIUS_CONTROL))
                        .cursor_pointer()
                        .when(active, |d| d.bg(t.active).text_color(t.accent))
                        .when(!active, |d| {
                            d.hover(move |s| s.bg(t.hover).text_color(t.text))
                        })
                        .child(self.launch_choice_label(l.agent, v))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                l.overrides[i] = Some(v);
                                l.copied = false;
                            }
                            cx.notify();
                        })),
                );
            }
            body =
                body.child(
                    ui::col()
                        .px(px(18.))
                        .py(px(14.))
                        .gap_2()
                        .border_t_1()
                        .border_color(t.card_border)
                        .child(row().justify_between().child(tr(f.1)).child(
                            div().min_w_0().truncate().child(
                                tr("defaultValue").replace("{{value}}", &default_label),
                            ),
                        ))
                        .child(pills),
                );
        }
        let command = ORDER
            .iter()
            .position(|a| *a == l.agent)
            .filter(|_| available)
            .map(|i| {
                std::iter::once(crate::agents::AGENT_DEFINITIONS[i].command)
                    .chain(opts.args(l.agent, yolo, 0))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        let token = l.input.entity_id();
        let footer = modal_footer(t)
            .px(px(18.))
            .h_auto()
            .min_h(px(56.))
            .py_3()
            .child(
                row()
                    .id("copy-launch-command")
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .text_color(t.muted)
                    .when_some(command, |d, cmd| {
                        d.cursor_pointer()
                            .hover(move |s| s.text_color(t.accent))
                            .child(symbol(if l.copied { "check" } else { "copy" }, 14.))
                            .child(
                                ui::mono(t, format!("$ {cmd}"))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(tokens::TEXT_MICRO)),
                            )
                            .tooltip(tip(
                                format!(
                                    "{}\n{cmd}",
                                    tr(if l.copied {
                                        "commandCopied"
                                    } else {
                                        "commandCopyHint"
                                    })
                                ),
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
                            }))
                    }),
            )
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
                    !available,
                    self.t("launchCreate"),
                )
                .child("↵")
                .when(available, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.create_named(cx)))
                }),
            );
        let modal = modal_shell(t, width)
            .relative()
            .overflow_hidden()
            .child(header)
            .child(body)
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
            (Agent::Codex, "high", if cfg!(windows) {
                "--no-daemon -c model_reasoning_effort=high"
            } else {
                "-c model_reasoning_effort=high"
            }),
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
            let (opts, yolo) = resolve(&panel, agent, value);
            assert_eq!(opts.args(agent, yolo, 0).join(" "), expected);
            let (base, enabled) = resolve(&panel, agent, "inherit");
            let defaults = base.args(agent, enabled, 0);
            if cfg!(windows) && agent == Agent::Codex {
                assert_eq!(defaults, ["--no-daemon"]);
            } else {
                assert!(defaults.is_empty());
            }
        }
        assert!(task(Agent::OpenCode).is_none());
        assert!(task(Agent::Pi).is_none());
        let (_, yolo) = resolve(&panel, Agent::Codex, "bypassPermissions");
        assert!(!yolo);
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
        assert_eq!(agent_columns(580.), (4, 88., 132.));
        assert_eq!(agent_columns(479.), (1, 68., 48.));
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
                "yoloActive",
                "manualActive",
                "defaultValue",
                "commandCopyHint",
                "commandCopied",
                "permissionManagedInSettings",
                "detecting",
                "noAgents",
                "effortInherit",
            ] {
                assert!(labels["options"][key].is_string(), "{i}: {key}");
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
