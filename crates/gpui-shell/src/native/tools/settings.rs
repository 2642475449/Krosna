#[path = "file_admin.rs"]
mod file_admin;
use crate::ui::JoinRows;
pub(super) use file_admin::FileAdmin;
#[path = "about.rs"]
mod about;
#[path = "agents.rs"]
pub(crate) mod agent_view;
#[path = "display_settings.rs"]
mod display_settings;
#[path = "hooks_settings.rs"]
pub(crate) mod extensions;
#[path = "git_settings.rs"]
mod git_settings;
#[path = "notifications.rs"]
mod notifications;
#[path = "search_index.rs"]
mod search_index;
#[path = "session_admin.rs"]
mod session_admin;
#[path = "voice_settings.rs"]
mod voice_settings;
use super::*;
use crate::{
    model::Agent,
    shell::symbol,
    style::{self, THEMES},
};
pub(super) use about::{AboutDetail, AboutGpu};
pub(super) use git_settings::ProfileEditor;
pub(super) use notifications::NotificationSettingsState;
pub(super) use search_index::SearchIndexState;
use serde_json::Value;
pub(super) use session_admin::SessionAdmin;

#[derive(Default)]
pub(crate) struct ExplorerMenu {
    pub(crate) enabled: bool,
    pub(crate) busy: bool,
    pub(crate) failed: bool,
}

pub(crate) const SECTIONS: &[(&str, &str, &str)] = &[
    ("basic", "general", "settings"),
    ("", "network", "globe"),
    ("", "notifications", "bell"),
    ("", "terminal", "sessions"),
    ("", "filePreview", "file"),
    ("", "voiceRecognition", "voice"),
    ("", "shortcuts", "bolt"),
    ("", "pixelPet", "pet"),
    ("agentExtensions", "agents", "robot"),
    ("", "git", "git"),
    ("", "skills", "grid"),
    ("", "hooks", "hook"),
    ("", "mcpServers", "server"),
    ("", "commands", "sessions"),
    ("", "quickCommands", "bolt"),
    ("", "claudeMd", "file"),
    ("data", "searchIndex", "server"),
    ("", "dataPrivacy", "shield"),
    ("", "archived", "archive"),
    ("about", "about", "info"),
];

fn label(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn scope_tab(
    t: Theme,
    id: impl Into<gpui::ElementId>,
    title: String,
    count: usize,
    selected: bool,
) -> gpui::Stateful<Div> {
    row()
        .id(id)
        .h(px(40.))
        .px_3()
        .flex_shrink(1.)
        .min_w_0()
        .cursor_pointer()
        .border_b_2()
        .border_color(if selected { t.accent } else { t.panel })
        .hover(move |d| d.bg(t.hover))
        .tooltip(crate::ui::tooltip(title.clone(), t))
        .gap(px(6.))
        .child(div().min_w_0().truncate().child(title))
        .child(crate::ui::inline_count_badge(t, count, selected))
}

fn section_title(labels: &Value, key: &str) -> String {
    if key == "archived" {
        label(&labels["archivedTitle"])
    } else {
        label(&labels["prefs"]["menu"][key])
    }
}

use crate::ui::{
    section_block as block, segment, segmented_strip as strip, select_dropdown,
    select_trigger_box, setting_row as item, toggle,
};
impl Workbench {
    pub(crate) fn system_palette(w: &Window, current: usize) -> usize {
        let dark = matches!(
            w.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        current % 2 + if dark { 0 } else { 2 }
    }

    pub(crate) fn preference_trigger(
        &self,
        key: &'static str,
        selected: Option<usize>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        crate::ui::select_trigger(
            key,
            self.tools.pref_menu == Some(key),
            cx,
            move |this, open| {
                if open {
                    this.tools.pref_scroll = gpui::ScrollHandle::new();
                    if let Some(i) = selected {
                        this.tools.pref_scroll.scroll_to_item(i);
                    }
                }
                this.tools.pref_menu = open.then_some(key);
            },
        )
    }

    pub(crate) fn preference_dropdown(
        &self,
        list: gpui::Stateful<Div>,
        target: gpui::Bounds<gpui::Pixels>,
        right: bool,
        open: bool,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        let size = self.tools.pref_viewport;
        let list = list
            .track_scroll(&self.tools.pref_scroll)
            .max_w((size.width - px(12.)).max(px(1.)))
            .when(open, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tools.pref_menu = None;
                    cx.notify();
                }))
            });
        let (anchor, corner) = if right {
            (gpui::Anchor::TopRight, gpui::Anchor::BottomRight)
        } else {
            (gpui::Anchor::TopLeft, gpui::Anchor::BottomLeft)
        };
        gpui::deferred(
            gpui::anchored()
                .position_mode(gpui::AnchoredPositionMode::Local)
                .anchor(anchor)
                .attach(target, corner)
                .snap_to_window_with_margin(px(6.))
                .child(self.chrome.dropdown.layer(list)),
        )
        .into_any_element()
    }

    pub(crate) fn preference_height(&self, limit: f32) -> f32 {
        limit.min((f32::from(self.tools.pref_viewport.height) - 12.).max(1.))
    }

    fn choice(
        &self,
        key: &'static str,
        options: Vec<(usize, String)>,
        value: usize,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let open = self.tools.pref_menu == Some(key);
        let shell_choices = if key == "shell-default" {
            self.shell_choices()
        } else {
            Vec::new()
        };
        let choice_label = |index: usize, text: String, max_width: f32| {
            let unavailable = key == "shell-default"
                && shell_choices.get(index).is_some_and(|(_, _, installed)| !installed);
            let label = div()
                .max_w(px(max_width))
                .truncate()
                .when(unavailable, |el| el.text_color(t.muted))
                .child(text);
            if key == "shell-default" {
                if let Some(kind) = shell_choices.get(index).and_then(|(id, _, _)| {
                    if id == "wsl" {
                        Some(crate::shells::ShellKind::Wsl(String::new()))
                    } else {
                        crate::shells::parse_id(id)
                    }
                }) {
                    return crate::ui::row_gap()
                        .child(crate::shell::shell_icon(&kind))
                        .child(label);
                }
            }
            let icon = match key {
                "git-agent" if index == 0 => self.default_cli(),
                "git-agent" => crate::agent_panel::ORDER.get(index - 1).copied(),
                _ => None,
            };
            if let Some(agent) = icon {
                crate::ui::row_gap()
                    .child(crate::shell::agent_icon(agent))
                    .child(label)
            } else {
                label
            }
        };
        let name = options
            .iter()
            .find(|o| o.0 == value)
            .map(|o| o.1.clone())
            .unwrap_or_else(|| value.to_string());
        let control = select_trigger_box(t, open).child(
            self.preference_trigger(key, options.iter().position(|o| o.0 == value), cx)
                .child(choice_label(value, name, 270.))
                .child(crate::ui::select_arrow(open, 13.)),
        );
        if self.chrome.dropdown.key() != Some(key) {
            return control;
        }
        let mut list = select_dropdown(t, gpui::SharedString::from(format!("settings-options-{key}")), self.preference_height(240.));
        for (v, text) in options {
            let disabled = key == "shell-default"
                && shell_choices.get(v).is_some_and(|(_, _, installed)| !installed);
            list = list.child(
                crate::ui::list_row(t, (key, v), v == value, 30.)
                    .rounded_none()
                    .flex_shrink_0()
                    .when(disabled, |el| el.cursor_default())
                    .child(choice_label(v, text, 310.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if key == "shell-default" {
                            let choices = this.shell_choices();
                            if let Some((id, _, installed)) = choices.get(v) {
                                if !*installed {
                                    return;
                                }
                                this.project.preferences.display.set_shell_id(id.clone());
                                this.tools.pref_menu = None;
                                this.changed(cx);
                            }
                            return;
                        }
                        let p = &mut this.project.preferences;
                        match key {
                            k if k.starts_with("voice-") => {
                                this.tools.pref_menu = None;
                                this.voice_choice(k, v, cx);
                                return;
                            }
                            "git-interval" => {
                                p.git.minutes = v;
                                this.schedule_fetch(cx);
                            }
                            "git-default" => p.git.selected = v,
                            "git-agent" => {
                                p.git.agent = v
                                    .checked_sub(1)
                                    .and_then(|i| crate::agent_panel::ORDER.get(i).copied())
                            }
                            "scrollback" => {
                                p.scrollback = v;
                                this.terminal_appearance(cx);
                            }
                            "shell-default" => {}
                            "term-family" | "term-leading" | "term-cursor" => {
                                match key {
                                    "term-family" => p.display.font = v,
                                    "term-leading" => p.display.leading = v,
                                    _ => p.display.cursor = v,
                                }
                                this.terminal_appearance(cx);
                            }
                            "edit-size" => p.display.editor_size = v as u8,
                            "edit-indent" => p.display.indent = v as u8,
                            "md-view" => p.display.markdown_source = v == 1,
                            "pet-skin" => p.display.pet_skin = v,
                            "pet-size" => p.display.pet_size = v,
                            "stale" => {
                                p.stale_days = v as u16;
                                this.tools.show_stale = false;
                            }
                            "project-open" => {
                                this.save_open_mode(v,cx);
                                this.tools.pref_menu = None;
                                cx.notify();
                                return;
                            }
                            "close" => {
                                this.tools.pref_menu = None;
                                this.set_close_behavior(crate::database::CloseBehavior::from_index(v),cx);
                                return;
                            }
                            _ => return,
                        }
                        this.tools.pref_menu = None;
                        this.changed(cx);
                    })),
            );
        }
        let target = gpui::Bounds::new(gpui::point(px(0.), px(-4.)), gpui::size(px(150.), px(40.)));
        control.child(self.preference_dropdown(list, target, false, open, cx))
    }
    pub(super) fn settings_placeholder(&mut self, cx: &mut Context<Self>) {
        let placeholder = label(&self.labels["qc"]["searchPlaceholder"]);
        self.tools.command_filter.update(cx, |input, cx| {
            input.placeholder = placeholder;
            cx.notify();
        });
        let text = self.labels["prefs"]["menu"]["searchPlaceholder"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.tools.fields[4].update(cx, |input, cx| {
            input.search_icon = true;
            input.placeholder = format!("{text}  Ctrl+F");
            cx.notify()
        });
    }
    pub(crate) fn apply_theme_mode(&mut self, index: usize, w: &Window, cx: &mut Context<Self>) {
        self.project.preferences.follow_system = index == 4;
        self.project.palette = if index == 4 {
            Self::system_palette(w, self.project.palette)
        } else {
            index + self.project.palette % 2
        };
        self.update_theme(cx)
    }

    pub(crate) fn refresh_appearance(&mut self, cx: &mut Context<Self>) {
        self.theme = Theme::load(self.project.palette);
        self.labels = style::locale(self.project.language);
        self.terminal_appearance(cx);
        self.settings_placeholder(cx);
        for input in &self.tools.fields {
            input.update(cx, |f, cx| {
                f.theme = self.theme;
                cx.notify()
            });
        }
        for input in [
            &self.tools.admin.query,
            &self.tools.admin.exclude,
            &self.tools.network.proxy_url,
            &self.tools.network.no_proxy,
            &self.tools.command_filter,
            &self.tools.file_filter,
            &self.tools.file_name,
        ]
        .into_iter()
        .chain(&self.voice.fields)
        {
            input.update(cx, |f, cx| {
                f.theme = self.theme;
                cx.notify()
            });
        }
        self.voice.overlay.update_theme(self.theme, cx);
        if let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|dialog| dialog.copy.as_ref())
        {
            for input in [&copy.name_input, &copy.dest_input] {
                input.update(cx, |f, cx| {
                    f.theme = self.theme;
                    cx.notify();
                });
            }
        }
        cx.notify();
    }
    fn pref_matches(&self, key: &str, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let g = &self.labels["prefs"]["general"];
        let extra = match key {
            "general" => vec![
                self.t("themeName"),
                self.t("languageName"),
                self.t("closeSection"),
                label(&g["appearance"]["mode.label"]),
                label(&g["appearance"]["system"]),
                label(&g["appearance"]["light"]),
                label(&g["appearance"]["dark"]),
                label(&g["uiLanguage"]),
                label(&g["startupSection"]),
                label(&g["projectOpenBehavior"]),
                label(&g["projectOpenBehaviorDesc"]),
                label(&g["windowsIntegrationSection"]),
                label(&g["explorerContextMenu"]),
                label(&g["sessionsSection"]),
                self.t("closeLabel"),
                THEMES
                    .iter()
                    .map(|k| label(&self.labels["prefs"]["theme"][*k]["label"]))
                    .collect::<Vec<_>>()
                    .join(" "),
                label(&g["terminalScrollback"]),
                label(&g["staleSessionThreshold"]),
                label(&g["restoreWorkspace"]),
            ],
            "hooks" | "mcpServers" => vec![
                "Claude Codex OpenCode Grok Antigravity Qoder Pi".into(),
                if key == "hooks" {
                    format!("hooks.json {}", label(&self.labels["prefs"]["hooks"]["repairGlobalHook"]))
                } else {
                    String::new()
                },
                self.ext(if key == "hooks" {
                    "repair"
                } else {
                    "testServer"
                }),
            ],
            "filePreview" => vec![self.t("wrap"), self.display_keywords("editor")],
            "terminal" => vec![
                self.t("fontSize"),
                label(&g["terminalScrollback"]),
                self.display_keywords("terminal"),
            ],
            "network" => vec![
                label(&self.labels["prefs"]["network"]["title"]),
                label(&self.labels["prefs"]["network"]["proxyMode"]),
                label(&self.labels["prefs"]["network"]["connectivityTitle"]),
                label(&self.labels["prefs"]["network"]["noProxy"]),
            ],
            "notifications" => {
                let n = &self.labels["prefs"]["notifications"];
                vec![
                    label(&g["systemNotification"]),
                    label(&g["sound"]),
                    self.admin_text("diag"),
                    label(&n["channels"]),
                    label(&n["triggerPolicy"]),
                    label(&n["systemThreshold"]),
                    label(&n["remoteThreshold"]),
                    label(&n["remote"]["channelName"]),
                    label(&n["remote"]["providers"]["feishu"]),
                    label(&n["feishu"]["webhook"]),
                    label(&n["terminalCompletion"]["section"]),
                    label(&n["terminalCompletion"]["enabled"]),
                    label(&n["terminalCompletion"]["threshold"]),
                    label(&n["terminalCompletion"]["integrationStatus"]),
                    label(&n["remote"]["configuration"]),
                    label(&n["events"]["completed"]),
                    label(&n["events"]["error"]),
                    label(&n["events"]["waiting"]),
                    label(&n["events"]["permission"]),
                ]
            }
            "agents" => vec![
                self.t("defaultAgent"),
                label(&self.labels["prefs"]["agents"]["details"]["quota"]),
                label(&self.labels["prefs"]["agents"]["permissions"]["globalLabel"]),
                label(&self.labels["prefs"]["agents"]["permissions"]["yolo"]),
                label(&self.labels["options"]["extraArgsTitle"]),
                label(&self.labels["options"]["presetsTitle"]),
                label(&self.labels["options"]["presetsBuiltin"]["auto"]),
                label(&self.labels["options"]["presetsBuiltin"]["persistent"]),
                label(&self.labels["options"]["presetsBuiltin"]["yolo"]),
                "extra_args custom persistent".into(),
                crate::agent_panel::ORDER
                    .iter()
                    .map(|a| a.name())
                    .collect::<Vec<_>>()
                    .join(" "),
            ],
            "shortcuts" => self.shortcut_search(),
            "voiceRecognition" => vec![
                "OpenAI MiMo DashScope DeepSeek ASR API Key".into(),
                self.vt("global"),
                label(&self.labels["prefs"]["voiceRecognition"]["layout"]["recognition"]),
                self.vt("polishingLabel"),
                self.vt("triggerButton"),
                self.vt("inputTargetLabel"),
                self.vt("shortcutLabel"),
            ],
            "about" => self.labels["prefs"]["about"]
                .as_object()
                .into_iter()
                .flat_map(|entries| entries.iter())
                .filter(|(key, _)| {
                    !key.starts_with("thirdParty")
                        || matches!(key.as_str(), "thirdPartyNotices" | "thirdPartyModalTitle")
                })
                .map(|(_, value)| label(value))
                .chain(about::LIBRARIES.iter().map(|entry| entry.0.to_owned()))
                .collect(),
            "dataPrivacy" => vec![
                self.t("localWorkspace"),
                self.t("legacyTitle"),
                label(&self.labels["prefs"]["fileAdmin"]["cache"]),
            ],
            "skills" => vec![
                "SKILL.md Skills .agents .claude .codex".into(),
                label(&self.labels["prefs"]["skills"]["addSkill"]),
                label(&self.labels["prefs"]["skills"]["importLocal"]),
                label(&self.labels["prefs"]["fileAdmin"]["filter"]),
            ],
            "commands" => vec![".claude/commands .opencode/commands".into()],
            "pixelPet" => vec![
                label(&self.labels["prefs"]["pixelPet"]["enabled"]),
                self.display_keywords("pet"),
            ],
            "git" => vec![
                self.t("gitAutoFetch"),
                self.t("gitAutoFetchInterval"),
                label(&self.labels["prefs"]["agents"]["gitGenerator"]["title"]),
                label(&self.labels["prefs"]["agents"]["gitProfiles"]["layout"]["title"]),
            ],
            "claudeMd" => vec!["AGENTS.md CLAUDE.md".into()],
            "archived" => vec![
                self.admin_text("filter"),
                self.t("restore"),
                self.admin_text("clear"),
            ],
            "quickCommands" => vec![
                self.t("manageQuick"),
                label(&self.labels["qc"]["actionTerminal"]),
                label(&self.labels["qc"]["addCommand"]),
                label(&self.labels["qc"]["actionAgent"]),
            ],
            "searchIndex" => vec![
                self.si_text("instantSearchTitle"),
                self.si_text("repositories"),
                self.si_text("storage"),
                self.si_text("storageLocation"),
                self.si_text("storageLimit"),
                self.si_text("clearCache"),
                self.si_text("rebuild"),
                self.si_text("deleteIndex"),
            ],
            _ => vec![],
        };
        let words = std::iter::once(section_title(&self.labels, key))
            .chain(extra)
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        query.split_whitespace().all(|word| words.contains(word))
    }
    pub(crate) fn current_settings_key(&self, cx: &gpui::App) -> &'static str {
        let query = self.tools.fields[4].read(cx).text().trim().to_lowercase();
        if self.pref_matches(self.tools.prefs, &query) {
            return self.tools.prefs;
        }
        SECTIONS
            .iter()
            .find(|(_, key, _)| self.pref_matches(key, &query))
            .map(|s| s.1)
            .unwrap_or("")
    }
    pub(crate) fn select_settings_section(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.tools.prefs = key;
        self.sync_file_admin(cx);
        if key == "general" {
            self.sync_explorer_menu(None, cx);
        }
        self.agent_panel.details = None;
        self.tools.about = None;
        if key == "searchIndex" {
            self.load_search_index(cx);
        } else if key == "quickCommands" {
            self.reload_commands();
        } else if key == "agents" {
            self.scan_agents(false, cx);
        } else if matches!(key, "hooks" | "mcpServers") {
            self.scan_extensions(cx);
        } else if key == "notifications" {
            self.load_remote_notification_status(cx);
        } else if key == "network" {
            self.sync_network_inputs(cx);
        }
        self.tools.pref_menu = None;
        cx.notify()
    }

    pub(super) fn settings_search_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let search = self.tools.fields[4].clone();
        let focus = search.focus_handle(cx);
        if k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift && k.key == "f" {
            focus.focus(w, cx);
            search.update(cx, |v, cx| v.select_all(cx));
            return true;
        }
        if !focus.is_focused(w) || k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
            return false;
        }
        let text = search.read(cx).text();
        let query = text.trim().to_lowercase();
        let current = self.current_settings_key(cx);
        match k.key.as_str() {
            "escape" if !text.is_empty() => {
                search.update(cx, |v, cx| v.set("", cx));
                self.reveal_setting(self.tools.prefs);
            }
            "enter" if !current.is_empty() => {
                search.update(cx, |v, cx| v.set("", cx));
                self.select_settings_section(current, cx);
                self.reveal_setting(current);
                self.focus.focus(w, cx);
            }
            "up" | "down" => {
                let visible: Vec<_> = SECTIONS
                    .iter()
                    .filter(|(_, key, _)| self.pref_matches(key, &query))
                    .collect();
                let Some(index) = visible.iter().position(|s| s.1 == current) else {
                    return true;
                };
                let next = if k.key == "up" {
                    index + visible.len() - 1
                } else {
                    index + 1
                } % visible.len();
                let key = visible[next].1;
                self.select_settings_section(key, cx);
                if query.is_empty() {
                    self.reveal_setting(key);
                } else {
                    self.tools.pref_nav.scroll_to_item(next);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn reveal_setting(&self, target: &str) {
        let mut index = 0;
        for &(group, key, _) in SECTIONS {
            index += usize::from(!group.is_empty());
            if key == target {
                self.tools.pref_nav.scroll_to_item(index);
                break;
            }
            index += 1;
        }
    }

    pub(super) fn settings_view(&self, height: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let menu = &self.labels["prefs"]["menu"];
        let query = self.tools.fields[4].read(cx).text().trim().to_lowercase();
        let visible = SECTIONS
            .iter()
            .copied()
            .filter(|(_, k, _)| self.pref_matches(k, &query))
            .collect::<Vec<_>>();
        let section = self.current_settings_key(cx);
        let mut nav = column()
            .id("prefs-nav")
            .track_scroll(&self.tools.pref_nav)
            .flex_1()
            .overflow_y_scroll()
            .pb_4();
        for (index, &(group, key, icon)) in visible.iter().enumerate() {
            if !group.is_empty() && query.is_empty() {
                nav = nav.child(
                    div()
                        .mt_4()
                        .mb_1()
                        .pl_2()
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child(label(&menu["groups"][group])),
                );
            }
            let active = key == section;
            nav = nav.child(
                row()
                    .id(key)
                    .flex_none()
                    .cursor_pointer()
                    .h(px(36.))
                    .px_2()
                    .join_rows(
                        "prefs-row",
                        index,
                        |i| {
                            let (_, key, _) = *visible.get(i)?;
                            let heading = visible[index.max(i)].0;
                            (key == section
                                && (i == index || !query.is_empty() || heading.is_empty()))
                            .then_some(t.active)
                        },
                        t.hover,
                    )
                    .relative()
                    .text_color(t.muted)
                    .hover(move |d| d.bg(t.hover))
                    .when(active, |d| {
                        d.bg(t.active)
                            .text_color(t.accent)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(crate::ui::motion::indicator(t.accent))
                    })
                    .child(symbol(icon, 16.))
                    .child(section_title(&self.labels, key))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select_settings_section(key, cx)),
                    ),
            );
        }
        let body = column()
            .w_full()
            .flex_none()
            .max_w(px(match section {
                "agents" => 980.,
                "hooks" | "skills" => 1120.,
                "about" => 1200.,
                _ => 920.,
            }))
            .min_w(px(if section == "agents" { 650. } else { 510. }))
            .gap_5()
            .when(section == "agents", |d| {
                d.child(self.agents_view(height, cx))
            })
            .when(section == "skills", |d| {
                d.child(self.files_page("skills", column().gap_4(), cx))
            })
            .when(section == "quickCommands", |d| d.child(self.command_settings(cx)))
            .when(section == "hooks", |d| d.child(self.hooks_page(cx)))
            .when(section == "about", |d| d.child(self.about_view(cx)))
            .when(section == "git", |d| d.child(self.git_settings(cx)))
            .when(section == "shortcuts", |d| {
                d.child(self.shortcut_page(false, cx))
            })
            .when(
                !matches!(section, "quickCommands" | "skills" | "hooks" | "agents" | "about" | "git" | "shortcuts"),
                |d| {
                    d.child(
                        div()
                            .pb_2()
                            .text_size(px(15.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if section.is_empty() {
                                self.t("noPref")
                            } else if section == "network" {
                                label(&self.labels["prefs"]["network"]["title"])
                            } else {
                                section_title(&self.labels, section)
                            }),
                    )
                    .when(!section.is_empty(), |d| {
                        d.child(match section {
                            "general" => self.general_settings(cx),
                            "mcpServers" => self.mcp_page(cx),
                            "notifications" => self.notifications_settings(cx),
                            "searchIndex" => self.search_index_page(cx),
                            _ => self.section_settings(section, cx),
                        })
                    })
                },
            );
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    if this.focused_settings_field(w, cx).is_some() {
                        this.focus.focus(w, cx);
                        cx.notify();
                    }
                }),
            )
            .child(
                column()
                    .flex_none()
                    .w(px(192.))
                    .bg(t.app)
                    .border_r_1()
                    .border_color(t.sidebar_border)
                    .px_3()
                    .pt_4()
                    .child(self.tools.fields[4].clone())
                    .child(nav),
            )
            .child(
                div()
                    .id((
                        "settings-scroll",
                        SECTIONS
                            .iter()
                            .position(|s| s.1 == section)
                            .unwrap_or(SECTIONS.len())
                            + if section == "about" {
                                self.tools.about.map_or(0, |detail| {
                                    (detail as usize + 1) * (SECTIONS.len() + 1)
                                })
                            } else {
                                0
                            },
                    ))
                    .flex_1()
                    .min_w_0()
                    .overflow_scroll()
                    .when(section == "dataPrivacy", |d| d.track_scroll(&self.tools.files_admin.privacy_scroll))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .min_w(px(if section == "agents" { 714. } else { 574. }))
                            .p_8()
                            .child(crate::ui::motion::enter("settings-content", body)),
                    ),
            )
    }
    fn scrollback_row(&self, cx: &Context<Self>) -> Div {
        let g = &self.labels["prefs"]["general"];
        item(
            self.theme,
            label(&g["terminalScrollback"]),
            label(&g["terminalHistoryDesc"]),
            self.choice(
                "scrollback",
                [1, 5, 10, 20, 50, 100, 500, 1000]
                    .into_iter()
                    .map(|n| {
                        (
                            n * 1000,
                            if n == 1000 {
                                "1,000,000".into()
                            } else {
                                format!("{n},000")
                            },
                        )
                    })
                    .collect(),
                self.project.preferences.scrollback,
                cx,
            ),
        )
    }
    pub(crate) fn smoke_explorer_menu(&self) -> bool {
        let menu = &self.tools.explorer_menu;
        if menu.busy {
            return false;
        }
        assert!(!menu.failed);
        assert_eq!(
            menu.enabled,
            crate::explorer_context_menu::explorer_context_menu_enabled().expect("read menu")
        );
        for key in ["windowsIntegrationSection", "explorerContextMenu"] {
            let query = label(&self.labels["prefs"]["general"][key]).to_lowercase();
            assert!(!query.is_empty() && self.pref_matches("general", &query));
        }
        true
    }

    pub(crate) fn sync_explorer_menu(&mut self, change: Option<bool>, cx: &mut Context<Self>) {
        use crate::explorer_context_menu as menu;
        let state = &mut self.tools.explorer_menu;
        if state.busy {
            return;
        }
        state.busy = true;
        state.failed = false;
        cx.notify();
        let task = cx.background_spawn(async move {
            if let Some(enabled) = change {
                menu::set_explorer_context_menu_enabled(enabled)?;
            }
            menu::explorer_context_menu_enabled()
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                let state = &mut this.tools.explorer_menu;
                state.busy = false;
                match result {
                    Ok(enabled) => {
                        state.enabled = enabled;
                        state.failed = change.is_some_and(|requested| requested != enabled);
                    }
                    Err(error) => {
                        eprintln!("Explorer context menu: {error}");
                        state.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn general_settings(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let prefs = &self.labels["prefs"];
        let g = &prefs["general"];
        let menu = &self.tools.explorer_menu;
        let appearance = &g["appearance"];
        let p = &self.project.preferences;
        let light = self.project.palette >= 2;
        let mut modes = strip(t);
        for (name, index) in [("light", 2), ("dark", 0), ("system", 4)] {
            let selected = if p.follow_system {
                index == 4
            } else {
                index == if light { 2 } else { 0 }
            };
            modes = modes.child(
                segment(t, name, label(&appearance[name]), selected).on_click(
                    cx.listener(move |this, _, w, cx| this.apply_theme_mode(index, w, cx)),
                ),
            );
        }
        let mut themes = row().gap_5();
        for (i, key) in THEMES
            .iter()
            .copied()
            .enumerate()
            .filter(|(i, _)| (*i >= 2) == light)
        {
            let swatch = Theme::load(i);
            let selected = i == self.project.palette;
            themes = themes.child(
                column()
                    .id(key)
                    .flex_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected {
                        t.accent
                    } else {
                        swatch.card_border
                    })
                    .overflow_hidden()
                    .bg(swatch.app)
                    .text_color(swatch.text)
                    .cursor_pointer()
                    .hover(move |s| s.border_color(t.accent))
                    .child(
                        column()
                            .p_3()
                            .gap_1()
                            .child(
                                row()
                                    .gap(px(5.))
                                    .text_size(px(11.))
                                    .children(
                                        [swatch.danger, swatch.yellow, swatch.green]
                                            .into_iter()
                                            .map(|dot| div().size(px(7.)).rounded_full().bg(dot)),
                                    )
                                    .child(div().ml_1().child("Krosna")),
                            )
                            .child(
                                row()
                                    .items_start()
                                    .child(
                                        column()
                                            .gap_3()
                                            .p_1()
                                            .child(crate::shell::symbol("sessions", 14.))
                                            .child(crate::shell::symbol("files", 14.))
                                            .child(crate::shell::symbol("git", 14.)),
                                    )
                                    .child(
                                        column()
                                            .flex_1()
                                            .bg(swatch.panel)
                                            .h(px(108.))
                                            .border_1()
                                            .border_color(swatch.card_border)
                                            .rounded_r_md()
                                            .child(
                                                row()
                                                    .h(px(30.))
                                                    .px_2()
                                                    .bg(swatch.active)
                                                    .border_b_2()
                                                    .border_color(swatch.accent)
                                                    .child(crate::shell::symbol("file", 14.))
                                                    .child("AGENTS.md"),
                                            )
                                            .child(
                                                div()
                                                    .border_b_1()
                                                    .border_color(swatch.card_border)
                                                    .p_2()
                                                    .child("# Krosna"),
                                            )
                                            .child(
                                                div()
                                                    .px_2()
                                                    .font_family(style::CODE)
                                                    .child("> pnpm dev ▌"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .justify_between()
                            .px_3()
                            .h(px(44.))
                            .bg(if selected {
                                swatch.active
                            } else {
                                swatch.panel
                            })
                            .child(label(&prefs["theme"][key]["label"]))
                            .child(
                                row()
                                    .gap_1()
                                    .children(
                                        [swatch.app, swatch.active, swatch.accent, swatch.text]
                                            .map(|c| {
                                                div()
                                                    .size(px(12.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(swatch.border)
                                                    .bg(c)
                                            }),
                                    )
                                    .when(selected, |d| {
                                        d.child(
                                            row()
                                                .justify_center()
                                                .size(px(18.))
                                                .rounded_full()
                                                .bg(swatch.accent)
                                                .text_color(swatch.on_primary)
                                                .child(symbol("check", 14.)),
                                        )
                                    }),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project.palette = i;
                        this.update_theme(cx)
                    })),
            );
        }
        let mut languages = strip(t);
        for (i, name) in [(1, "中文"), (2, "English"), (0, "日本語")] {
            languages = languages.child(
                segment(t, ("locale", i), name.into(), self.project.language == i).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.project.language = i;
                        this.update_theme(cx);
                    }),
                ),
            );
        }
        let days = [0, 1, 3, 7, 14, 30]
            .into_iter()
            .map(|n| {
                (
                    n,
                    if n == 0 {
                        label(&g["staleDaysNever"])
                    } else {
                        label(&g["staleDaysOption"]).replace("{{count}}", &n.to_string())
                    },
                )
            })
            .collect();
        column()
            .flex_none()
            .gap_5()
            .child(
                column()
                    .flex_none()
                    .border_t_1()
                    .border_color(t.card_border)
                    .pt_5()
                    .gap_4()
                    .child(
                        row()
                            .justify_between()
                            .child(heading(label(&appearance["mode.label"])))
                            .child(modes),
                    )
                    .child(themes),
            )
            .child(block(t, label(&g["languageSection"])).child(item(
                t,
                label(&g["uiLanguage"]),
                String::new(),
                languages,
            )))
            .child(block(t, label(&g["terminalSection"])).child(self.scrollback_row(cx)))
            .child(block(t, label(&g["sessionsSection"])).child(item(
                t,
                label(&g["staleSessionThreshold"]),
                self.t("staleHelp"),
                self.choice("stale", days, p.stale_days.into(), cx),
            )))
            .child(
                block(t, label(&self.labels["background"]["closeSection"])).child(item(
                    t,
                    label(&self.labels["background"]["closeBehavior"]),
                    label(
                        &self.labels["background"]["closeBehaviorDescription"]
                            [p.close_behavior.key()],
                    ),
                    self.choice(
                        "close",
                        vec![
                            (
                                0,
                                label(&self.labels["background"]["closeBehaviorOption"]["ask"]),
                            ),
                            (
                                1,
                                label(
                                    &self.labels["background"]["closeBehaviorOption"]["background"],
                                ),
                            ),
                            (
                                2,
                                label(&self.labels["background"]["closeBehaviorOption"]["close"]),
                            ),
                        ],
                        p.close_behavior.as_index(),
                        cx,
                    ),
                )),
            )
            .child(block(t, label(&g["startupSection"])).child(item(
                t,
                label(&g["projectOpenBehavior"]),
                label(&g["projectOpenBehaviorDesc"]),
                self.choice("project-open", vec![
                    (0, label(&g["projectOpenAsk"])),
                    (1, label(&g["projectOpenCurrent"])),
                    (2, label(&g["projectOpenNew"])),
                ], self.database.open_mode(), cx),
            )).child(item(
                t,
                label(&g["restoreWorkspace"]),
                self.t("startupHelp"),
                toggle(t, "restore-tabs", p.restore_tabs).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.project.preferences.restore_tabs =
                            !this.project.preferences.restore_tabs;
                        if !this.project.preferences.restore_tabs {
                            this.restore_queue.clear();
                        }
                        this.update_recording(cx);
                        this.changed(cx);
                    },
                )),
            )))
            .child(
                block(t, label(&g["windowsIntegrationSection"])).child(item(
                    t,
                    label(&g["explorerContextMenu"]),
                    if menu.failed {
                        label(&g["explorerContextMenuUpdateFailed"])
                    } else {
                        String::new()
                    },
                    toggle(t, "explorer-context-menu", menu.enabled)
                        .when(menu.busy, |d| d.opacity(0.5))
                        .when(!menu.busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.sync_explorer_menu(
                                    Some(!this.tools.explorer_menu.enabled),
                                    cx,
                                );
                            }))
                        }),
                )),
            )
    }
    fn section_settings(&self, section: &str, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let prefs = &self.labels["prefs"];
        let p = &self.project.preferences;
        let page = column()
            .flex_none()
            .gap_4()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5();
        match section {
            "filePreview" => page.child(self.editor_controls(cx)).child(item(
                t,
                self.t("wrap"),
                String::new(),
                toggle(t, "wrap", p.wrap).on_click(cx.listener(|this, _, _, cx| {
                    this.project.preferences.wrap = !this.project.preferences.wrap;
                    this.changed(cx);
                })),
            )),
            "terminal" => {
                let mut fonts = row();
                for delta in [-1i8, 1] {
                    if delta == 1 {
                        fonts = fonts.child(p.font_size.to_string());
                    }
                    fonts = fonts.child(
                        button(
                            t,
                            if delta < 0 { "minus" } else { "plus" },
                            crate::shell::symbol(if delta < 0 { "min" } else { "plus" }, 14.),
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let size = &mut this.project.preferences.font_size;
                            *size = size.saturating_add_signed(delta).clamp(10, 26);
                            this.terminal_appearance(cx);
                            this.changed(cx);
                        })),
                    );
                }
                page.child(self.terminal_controls(fonts, cx))
                    .child(self.scrollback_row(cx))
            }
            "network" => self.network_settings_page(prefs, cx),
            "pixelPet" => page.child(self.pet_controls(cx)),
            "voiceRecognition" => self.voice_settings(page, cx),
            "dataPrivacy" | "commands" | "claudeMd" => {
                self.files_page(section, page, cx)
            }
            "archived" => self.archive_settings(page, cx),
            _ => page,
        }
    }
}

#[test]
fn settings_sections_have_unique_translated_titles() {
    for index in 0..style::LOCALES.len() {
        let labels = style::locale(index);
        let mut seen = std::collections::HashSet::new();
        for &(group, key, _) in SECTIONS {
            assert!(seen.insert(key));
            assert!(!section_title(&labels, key).is_empty(), "{index} {key}");
            if !group.is_empty() {
                assert!(labels["prefs"]["menu"]["groups"][group].is_string());
            }
        }
        for name in [
            "languageSection",
            "uiLanguage",
            "terminalScrollback",
            "staleDaysOption",
            "restoreWorkspace",
            "windowsIntegrationSection",
            "explorerContextMenu",
            "explorerContextMenuUpdateFailed",
        ] {
            assert!(
                labels["prefs"]["general"][name].is_string(),
                "{index} {name}"
            );
        }
    }
}
