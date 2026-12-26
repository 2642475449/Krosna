use crate::{
    agent_panel::ORDER,
    agents::AGENT_DEFINITIONS,
    shell::{bitmap, sized_agent_icon, symbol, LOGO},
    style::Theme,
    tools::settings::agent_view::{version as short_agent_version, INSTALL},
    ui::{
        self, button, col, heading, modal_backdrop, modal_footer, modal_shell, mono, muted, row,
        row_gap, segment, segmented_strip, toggle, ButtonVariant, ControlSize, Toast,
    },
    Workbench,
};
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, PathPromptOptions,
    ScrollHandle, Window,
};
use serde_json::Value;
use std::path::PathBuf;

pub(crate) const STEPS: [OnboardingStep; 4] = [
    OnboardingStep::Appearance,
    OnboardingStep::Agents,
    OnboardingStep::Project,
    OnboardingStep::Preferences,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum OnboardingStep {
    #[default]
    Appearance,
    Agents,
    Project,
    Preferences,
}

impl OnboardingStep {
    fn key(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Agents => "agents",
            Self::Project => "project",
            Self::Preferences => "preferences",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Appearance => 0,
            Self::Agents => 1,
            Self::Project => 2,
            Self::Preferences => 3,
        }
    }
}

/// 主题预览卡顺序：对齐旧版 2×2 网格（清朗蓝白、暖木书房、深邃星空、暖棕摩卡）。
const THEME_OPTIONS: [(usize, &str, &str); 4] = [
    (2, "lightGlass", "lightMode"),
    (3, "lightWarm", "lightMode"),
    (0, "darkStarry", "darkMode"),
    (1, "darkMocha", "darkMode"),
];

pub(crate) struct OnboardingState {
    pub(crate) completed: bool,
    pub(crate) hydrated: bool,
    pub(crate) open: bool,
    pub(crate) step: OnboardingStep,
    pub(crate) completed_steps: Vec<OnboardingStep>,
    pub(crate) agents_scanned: bool,
    pub(crate) auto_default_applied: bool,
    pub(crate) missing_expanded: bool,
    pub(crate) copied_agent: Option<usize>,
    pub(crate) selected_project: Option<PathBuf>,
    pub(crate) scroll: ScrollHandle,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self {
            completed: false,
            hydrated: false,
            open: false,
            step: OnboardingStep::Appearance,
            completed_steps: Vec::new(),
            agents_scanned: false,
            auto_default_applied: false,
            missing_expanded: false,
            copied_agent: None,
            selected_project: None,
            scroll: ScrollHandle::new(),
        }
    }
}

fn push_unique(steps: &mut Vec<OnboardingStep>, step: OnboardingStep) {
    if !steps.contains(&step) {
        steps.push(step);
    }
}

impl OnboardingState {
    pub(crate) fn hydrate(&mut self, completed: bool) {
        let was_completed = self.completed;
        self.completed = completed;
        if !self.hydrated {
            self.hydrated = true;
            self.open = !completed;
        } else if !was_completed && completed {
            // 仅在另一窗口刚完成首次引导（false -> true）时关闭；
            // 已完成状态下用户手动重开时，后续同步广播不能误关。
            self.open = false;
        }
    }

    pub(crate) fn open(&mut self) {
        self.open = true;
        self.step = OnboardingStep::Appearance;
        self.completed_steps.clear();
        self.copied_agent = None;
        self.scroll = ScrollHandle::new();
    }

    pub(crate) fn set_step(&mut self, target: OnboardingStep) {
        if target.index() > self.step.index() {
            push_unique(&mut self.completed_steps, self.step);
        }
        self.step = target;
        self.scroll = ScrollHandle::new();
    }

    pub(crate) fn next_step(&mut self) -> bool {
        push_unique(&mut self.completed_steps, self.step);
        let idx = self.step.index();
        if idx + 1 < STEPS.len() {
            self.step = STEPS[idx + 1];
            self.scroll = ScrollHandle::new();
            false
        } else {
            self.completed = true;
            self.open = false;
            true
        }
    }

    pub(crate) fn prev_step(&mut self) {
        let idx = self.step.index();
        if idx > 0 {
            self.step = STEPS[idx - 1];
            self.scroll = ScrollHandle::new();
        }
    }

    pub(crate) fn skip(&mut self) {
        self.completed = true;
        self.open = false;
    }
}

fn txt(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn render_group(t: Theme, children: Vec<Div>) -> Div {
    let mut group = col()
        .w_full()
        .rounded(px(10.))
        .border_1()
        .border_color(t.card_border)
        .bg(t.panel)
        .overflow_hidden();
    for (idx, child) in children.into_iter().enumerate() {
        if idx > 0 {
            group = group.child(div().w_full().h(px(1.)).bg(t.card_border));
        }
        group = group.child(child);
    }
    group
}

fn render_row(meta: Div, control: impl IntoElement) -> Div {
    row()
        .w_full()
        .justify_between()
        .gap_4()
        .px_4()
        .py(px(13.))
        .child(col().flex_1().min_w_0().gap(px(2.)).child(meta))
        .child(row_gap().flex_shrink_0().child(control))
}

impl Workbench {
    pub(crate) fn open_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding.open();
        self.sync_explorer_menu(None, cx);
        cx.notify();
    }

    pub(crate) fn skip_onboarding(&mut self, cx: &mut Context<Self>) {
        if !self.onboarding.open {
            return;
        }
        let was_completed = self.onboarding.completed;
        self.onboarding.skip();
        if !was_completed {
            self.persist_onboarding_completed(cx);
        }
        let msg = txt(&self.labels["onboarding"]["skipToast"]);
        self.toast(Toast::Info, msg, cx);
        cx.notify();
    }

    fn persist_onboarding_completed(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.database.set_onboarding_completed(true) {
            self.toast(Toast::Error, e, cx);
            return;
        }
        self.share(cx, |other, _| {
            other.onboarding.hydrate(true);
        });
    }

    fn onboarding_enter_step(&mut self, step: OnboardingStep, cx: &mut Context<Self>) {
        self.onboarding.set_step(step);
        if step == OnboardingStep::Agents && !self.onboarding.agents_scanned {
            self.onboarding.agents_scanned = true;
            self.scan_agents(false, cx);
        } else if step == OnboardingStep::Preferences {
            self.sync_explorer_menu(None, cx);
        }
        cx.notify();
    }

    fn onboarding_next_step(&mut self, cx: &mut Context<Self>) {
        let was_completed = self.onboarding.completed;
        let finished = self.onboarding.next_step();
        if finished {
            if !was_completed {
                self.persist_onboarding_completed(cx);
            }
        } else if self.onboarding.step == OnboardingStep::Agents && !self.onboarding.agents_scanned
        {
            self.onboarding.agents_scanned = true;
            self.scan_agents(false, cx);
        } else if self.onboarding.step == OnboardingStep::Preferences {
            self.sync_explorer_menu(None, cx);
        }
        cx.notify();
    }

    fn onboarding_pick_project(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(txt(&self.labels["onboarding"]["project"]["chooseFolder"]).into()),
        });
        cx.spawn(async move |this, cx| {
            let result = paths.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.onboarding.selected_project = Some(path.clone());
                            this.open_project(path, cx);
                        }
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => this.toast(Toast::Error, e.to_string(), cx),
                    Err(e) => this.toast(Toast::Error, e.to_string(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn onboarding_copy_install(&mut self, idx: usize, cmd: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(cmd));
        self.onboarding.copied_agent = Some(idx);
        let msg = txt(&self.labels["common"]["copied"]);
        self.toast(Toast::Success, msg, cx);
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.onboarding.copied_agent == Some(idx) {
                    this.onboarding.copied_agent = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn onboarding_appearance_body(&self, o: &Value, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let a = &o["appearance"];
        let p = &self.project.preferences;
        let light = self.project.palette >= 2;

        // 语言分段器（style.rs: 0=ja-JP, 1=zh-CN, 2=en-US）
        let mut lang_strip = segmented_strip(t);
        for (idx, name) in [(1, "简体中文"), (2, "English"), (0, "日本語")] {
            lang_strip = lang_strip.child(
                segment(
                    t,
                    ("onb-lang", idx),
                    name.into(),
                    self.project.language == idx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project.language = idx;
                    this.update_theme(cx);
                })),
            );
        }

        // 外观模式分段器（跟随系统 / 浅色 / 深色）
        let mut mode_strip = segmented_strip(t);
        for (id, mode_idx, key) in [
            ("onb-mode-sys", 4, "systemMode"),
            ("onb-mode-light", 2, "lightMode"),
            ("onb-mode-dark", 0, "darkMode"),
        ] {
            let selected = if p.follow_system {
                mode_idx == 4
            } else {
                mode_idx == if light { 2 } else { 0 }
            };
            mode_strip = mode_strip.child(
                segment(t, id, txt(&a[key]).into(), selected).on_click(cx.listener(
                    move |this, _, w, cx| {
                        this.apply_theme_mode(mode_idx, w, cx);
                    },
                )),
            );
        }

        let top_group = render_group(
            t,
            vec![
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&a["languageLabel"])),
                        )
                        .child(
                            muted(t, txt(&a["languageDesc"]))
                                .text_size(px(12.))
                                .text_color(t.muted),
                        ),
                    lang_strip,
                ),
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&a["modeLabel"])),
                        )
                        .child(
                            muted(t, txt(&a["modeDesc"]))
                                .text_size(px(12.))
                                .text_color(t.muted),
                        ),
                    mode_strip,
                ),
            ],
        );

        // 2×2 配色方案缩略图卡片网格
        let mut grid = col().w_full().gap(px(10.));
        for pair in THEME_OPTIONS.chunks(2) {
            let mut r = row().w_full().gap(px(10.));
            for &(palette_idx, theme_key, mode_key) in pair {
                let swatch = Theme::load(palette_idx);
                let selected = self.project.palette == palette_idx;
                let is_light_card = palette_idx >= 2;
                let paired_in_system =
                    p.follow_system && !selected && (is_light_card != light);
                let tag_text = if paired_in_system {
                    txt(&a[if is_light_card {
                        "systemLightPaired"
                    } else {
                        "systemDarkPaired"
                    }])
                } else {
                    txt(&a[mode_key])
                };
                let theme_name = txt(&a["themes"][theme_key]);

                let preview = row()
                    .w_full()
                    .h(px(54.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(swatch.card_border)
                    .bg(swatch.app)
                    .p(px(7.))
                    .gap(px(6.))
                    .child(
                        col()
                            .w(px(54.))
                            .h_full()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(swatch.card_border)
                            .bg(swatch.panel)
                            .p(px(5.))
                            .gap(px(4.))
                            .child(div().h(px(5.)).w_full().rounded_full().bg(swatch.border))
                            .child(div().h(px(5.)).w(px(30.)).rounded_full().bg(swatch.border)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .h_full()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(swatch.card_border)
                            .bg(swatch.panel)
                            .p(px(6.))
                            .justify_between()
                            .child(div().h(px(6.)).w(px(48.)).rounded_full().bg(swatch.accent))
                            .child(div().h(px(5.)).w(px(110.)).rounded_full().bg(swatch.border)),
                    );

                r = r.child(
                    col()
                        .id(("onb-theme", palette_idx))
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(if selected {
                            t.accent
                        } else if paired_in_system {
                            ui::mix_color(t.card_border, t.accent, 0.45)
                        } else {
                            t.card_border
                        })
                        .bg(if selected { t.active } else { t.panel })
                        .cursor_pointer()
                        .hover(move |s| s.border_color(t.accent))
                        .child(preview)
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .gap_2()
                                .child(
                                    row()
                                        .gap(px(6.))
                                        .when(selected, |d| {
                                            d.child(
                                                div()
                                                    .text_color(t.accent)
                                                    .child(symbol("check", 12.)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text)
                                                .child(theme_name),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(if paired_in_system {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if paired_in_system {
                                            t.accent
                                        } else {
                                            t.tertiary
                                        })
                                        .child(tag_text),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.project.palette = palette_idx;
                            this.update_theme(cx);
                        })),
                );
            }
            grid = grid.child(r);
        }

        col()
            .w_full()
            .gap(px(12.))
            .child(top_group)
            .child(
                div()
                    .mt(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(txt(&a["themeStyleLabel"])),
            )
            .child(grid)
    }

    fn onboarding_agents_body(&self, o: &Value, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let a = &o["agents"];
        let scanning = self.agent_panel.pending > 0;
        let mut installed = Vec::new();
        let mut missing = Vec::new();
        for i in 0..ORDER.len() {
            if self.agent_panel.rows[i]
                .as_ref()
                .is_some_and(|r| r.installed)
            {
                installed.push(i);
            } else {
                missing.push(i);
            }
        }
        let installed_count = installed.len();
        let default_agent = self.default_cli();

        let summary_text = if scanning {
            txt(&a["scanning"])
        } else {
            txt(&a["detectedSummary"])
                .replace("{{installed}}", &installed_count.to_string())
                .replace("{{total}}", &ORDER.len().to_string())
        };

        let toolbar = row()
            .w_full()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.muted)
                    .child(summary_text),
            )
            .child(
                ui::button_state(
                    t,
                    "onb-rescan-agents",
                    ButtonVariant::Secondary,
                    ControlSize::Compact,
                    scanning,
                    row()
                        .gap(px(6.))
                        .child(symbol("reload", 13.))
                        .child(txt(&a["rescan"])),
                )
                .when(!scanning, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.onboarding.agents_scanned = true;
                        this.scan_agents(true, cx);
                    }))
                }),
            );

        let mut body = col().w_full().gap(px(10.)).child(toolbar);

        if let Some(err) = self.agent_panel.error.as_deref() {
            body = body.child(
                row()
                    .w_full()
                    .justify_between()
                    .gap_3()
                    .px(px(14.))
                    .py(px(11.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.danger)
                    .bg(ui::mix_color(t.panel, t.danger, 0.08))
                    .text_size(px(12.5))
                    .text_color(t.danger)
                    .child(div().flex_1().child(err.to_owned())),
            );
        } else if !scanning && self.onboarding.agents_scanned && installed_count == 0 {
            body = body.child(
                div()
                    .w_full()
                    .px(px(14.))
                    .py(px(11.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(t.card_border)
                    .bg(t.panel)
                    .text_size(px(12.5))
                    .line_height(px(19.))
                    .text_color(t.muted)
                    .child(txt(&a["noneInstalledHint"])),
            );
        }

        if !installed.is_empty() {
            let mut rows = Vec::new();
            for i in installed {
                let agent = ORDER[i];
                let def = &AGENT_DEFINITIONS[i];
                let is_default = default_agent == Some(agent);
                let badge_text = self.agent_panel.rows[i]
                    .as_ref()
                    .and_then(|r| r.version.as_deref())
                    .map(short_agent_version)
                    .filter(|v| !v.is_empty())
                    .map_or_else(
                        || txt(&a["installed"]),
                        |v| format!("{} {}", txt(&a["installed"]), v),
                    );
                let btn_label = txt(&a[if is_default {
                    "defaultBadge"
                } else {
                    "setDefault"
                }]);
                let btn_variant = if is_default {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                };
                rows.push(render_row(
                    row()
                        .gap(px(8.))
                        .child(sized_agent_icon(agent, 16.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(def.name),
                        )
                        .child(
                            div()
                                .px(px(7.))
                                .py(px(1.))
                                .rounded_full()
                                .bg(ui::mix_color(t.panel, t.green, 0.14))
                                .text_color(t.green)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(badge_text),
                        ),
                    button(
                        t,
                        ("onb-set-default", i),
                        btn_variant,
                        ControlSize::Compact,
                        btn_label,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_agent(i, cx);
                    })),
                ));
            }
            body = body.child(render_group(t, rows));
        }

        if !missing.is_empty() {
            let show_missing = installed_count == 0 || self.onboarding.missing_expanded;
            if installed_count > 0 {
                let title = txt(&a["availableOthers"]).replace("{{count}}", &missing.len().to_string());
                body = body.child(
                    row()
                        .id("onb-toggle-missing")
                        .gap(px(6.))
                        .pt(px(2.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.muted)
                        .hover(move |s| s.text_color(t.text))
                        .child(symbol(
                            if show_missing { "down" } else { "right" },
                            11.,
                        ))
                        .child(title)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.onboarding.missing_expanded = !this.onboarding.missing_expanded;
                            cx.notify();
                        })),
                );
            }
            if show_missing {
                let mut rows = Vec::new();
                for i in missing {
                    let agent = ORDER[i];
                    let def = &AGENT_DEFINITIONS[i];
                    let cmd = INSTALL[i];
                    let copied = self.onboarding.copied_agent == Some(i);
                    let copy_label = if copied {
                        txt(&self.labels["common"]["copied"])
                    } else {
                        txt(&a["copyInstall"])
                    };
                    rows.push(render_row(
                        col()
                            .gap(px(3.))
                            .child(
                                row()
                                    .gap(px(8.))
                                    .child(sized_agent_icon(agent, 16.))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(def.name),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(t.hover)
                                            .text_color(t.tertiary)
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(txt(&a["notInstalled"])),
                                    ),
                            )
                            .child(
                                mono(t, cmd.to_owned())
                                    .text_size(px(11.5))
                                    .text_color(t.tertiary),
                            ),
                        button(
                            t,
                            ("onb-copy-install", i),
                            ButtonVariant::Secondary,
                            ControlSize::Compact,
                            copy_label,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.onboarding_copy_install(i, cmd.to_owned(), cx);
                        })),
                    ));
                }
                body = body.child(render_group(t, rows));
            }
        }

        body
    }

    fn onboarding_project_body(&self, o: &Value, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let p = &o["project"];
        let selected_path = self
            .onboarding
            .selected_project
            .as_ref()
            .or_else(|| {
                let root = &self.project.root;
                (!root.as_os_str().is_empty()).then_some(root)
            });

        let main_card = row()
            .w_full()
            .justify_between()
            .gap_4()
            .p(px(18.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.card_border)
            .bg(t.panel)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(txt(&p[if selected_path.is_some() {
                                "selectedTitle"
                            } else {
                                "emptyTitle"
                            }])),
                    )
                    .child(match selected_path {
                        Some(path) => mono(t, path.display().to_string())
                            .text_size(px(12.))
                            .text_color(t.muted),
                        None => muted(t, txt(&p["emptyDesc"]))
                            .text_size(px(12.))
                            .text_color(t.muted),
                    }),
            )
            .child(
                button(
                    t,
                    "onb-pick-project",
                    if selected_path.is_some() {
                        ButtonVariant::Secondary
                    } else {
                        ButtonVariant::Primary
                    },
                    ControlSize::Regular,
                    txt(&p[if selected_path.is_some() {
                        "changeFolder"
                    } else {
                        "chooseFolder"
                    }]),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.onboarding_pick_project(cx);
                })),
            );

        let mut body = col().w_full().gap(px(12.)).child(main_card);

        if !self.recent.is_empty() {
            body = body.child(
                div()
                    .mt(px(4.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .child(txt(&p["recentTitle"])),
            );
            let mut rows = Vec::new();
            for (idx, path) in self.recent.iter().take(3).cloned().enumerate() {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| path.display().to_string());
                let path_str = path.display().to_string();
                rows.push(render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .truncate()
                                .child(name),
                        )
                        .child(
                            mono(t, path_str)
                                .text_size(px(11.5))
                                .text_color(t.tertiary)
                                .truncate(),
                        ),
                    button(
                        t,
                        ("onb-open-recent", idx),
                        ButtonVariant::Secondary,
                        ControlSize::Compact,
                        txt(&p["openRecent"]),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.onboarding.selected_project = Some(path.clone());
                        this.open_project(path.clone(), cx);
                        cx.notify();
                    })),
                ));
            }
            body = body.child(render_group(t, rows));
        }

        body.child(
            div()
                .px(px(2.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(t.tertiary)
                .child(txt(&p["skipHint"])),
        )
    }

    fn onboarding_preferences_body(&self, o: &Value, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let pr = &o["preferences"];
        let prefs = &self.project.preferences;
        let menu = &self.tools.explorer_menu;

        let mut shell_strip = segmented_strip(t);
        let current_shell = prefs.display.shell_id();
        for (idx, profile) in crate::shells::detected()
            .iter()
            .filter(|p| p.installed)
            .enumerate()
        {
            let shell_id = profile.id.clone();
            let label = profile.label.clone();
            shell_strip = shell_strip.child(
                segment(t, ("onb-shell", idx), label.into(), current_shell == shell_id)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project
                            .preferences
                            .display
                            .set_shell_id(shell_id.clone());
                        this.changed(cx);
                    })),
            );
        }

        let group = render_group(
            t,
            vec![
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&pr["contextMenuTitle"])),
                        )
                        .child(
                            muted(
                                t,
                                if menu.failed {
                                    txt(&pr["contextMenuFailed"])
                                } else {
                                    txt(&pr["contextMenuDesc"])
                                },
                            )
                            .text_size(px(12.))
                            .text_color(if menu.failed { t.danger } else { t.muted }),
                        ),
                    toggle(t, "onb-context-menu", menu.enabled)
                        .when(menu.busy, |d| d.opacity(0.5))
                        .when(!menu.busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.sync_explorer_menu(
                                    Some(!this.tools.explorer_menu.enabled),
                                    cx,
                                );
                            }))
                        }),
                ),
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&pr["notificationsTitle"])),
                        )
                        .child(
                            muted(t, txt(&pr["notificationsDesc"]))
                                .text_size(px(12.))
                                .text_color(t.muted),
                        ),
                    toggle(t, "onb-notifications", prefs.system_notification).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.project.preferences.system_notification =
                                !this.project.preferences.system_notification;
                            this.notifications_changed(cx);
                        }),
                    ),
                ),
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&pr["restoreProjectTitle"])),
                        )
                        .child(
                            muted(t, txt(&pr["restoreProjectDesc"]))
                                .text_size(px(12.))
                                .text_color(t.muted),
                        ),
                    toggle(t, "onb-restore", prefs.restore_tabs).on_click(cx.listener(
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
                ),
                render_row(
                    col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(txt(&pr["shellTitle"])),
                        )
                        .child(
                            muted(t, txt(&pr["shellDesc"]))
                                .text_size(px(12.))
                                .text_color(t.muted),
                        ),
                    shell_strip,
                ),
            ],
        );

        let theme_name = THEME_OPTIONS
            .iter()
            .find(|(idx, _, _)| *idx == self.project.palette)
            .map(|(_, key, _)| txt(&o["appearance"]["themes"][*key]))
            .unwrap_or_default();
        let agent_name = self
            .default_cli()
            .and_then(|a| ORDER.iter().position(|x| *x == a))
            .map_or_else(
                || txt(&pr["plainTerminalFallback"]),
                |idx| AGENT_DEFINITIONS[idx].name.to_owned(),
            );
        let shell_name = crate::shells::parse_id(&prefs.display.shell_id())
            .map(|k| k.fallback_label())
            .unwrap_or_else(|| "PowerShell".into());

        let summary = row()
            .w_full()
            .flex_wrap()
            .gap(px(6.))
            .px(px(14.))
            .py(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(t.card_border)
            .bg(t.app)
            .text_size(px(12.))
            .text_color(t.muted)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child(txt(&pr["summaryLabel"])),
            )
            .child(theme_name)
            .child("·")
            .child(agent_name)
            .child("·")
            .child(shell_name);

        col().w_full().gap(px(12.)).child(group).child(summary)
    }

    pub(crate) fn onboarding_modal(
        &self,
        _w: &Window,
        width_f: f32,
        height_f: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !self.onboarding.open {
            return None;
        }
        let t = self.theme;
        let o = &self.labels["onboarding"];
        let active_step = self.onboarding.step;
        let step_key = active_step.key();
        let is_first = active_step.index() == 0;
        let is_last = active_step.index() + 1 == STEPS.len();

        let modal_w = 760.0_f32.min((width_f - 48.).max(520.));
        let modal_h = (height_f * 0.84).clamp(460., 560.).min((height_f - 32.).max(400.));
        let left = ((width_f - modal_w) * 0.5).max(16.);
        let top = ((height_f - modal_h) * 0.5).max(16.);

        // 左侧步骤导航栏（204px）
        let mut steps_col = col().w_full().gap(px(4.));
        for (idx, step) in STEPS.into_iter().enumerate() {
            let is_active = step == active_step;
            let is_done = !is_active && self.onboarding.completed_steps.contains(&step);
            let badge = row()
                .size(px(20.))
                .rounded_full()
                .justify_center()
                .flex_shrink_0()
                .border_1()
                .border_color(if is_active {
                    t.accent
                } else if is_done {
                    t.green
                } else {
                    t.border
                })
                .bg(if is_active {
                    t.accent
                } else if is_done {
                    t.green
                } else {
                    t.panel
                })
                .text_color(if is_active || is_done {
                    t.on_primary
                } else {
                    t.tertiary
                })
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(if is_done {
                    div().child(symbol("check", 11.))
                } else {
                    div().child((idx + 1).to_string())
                });

            steps_col = steps_col.child(
                row()
                    .id(("onb-step", idx))
                    .w_full()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(if is_active { t.active } else { gpui::transparent_black().into() })
                    .text_color(if is_active { t.text } else { t.muted })
                    .text_size(px(13.))
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .hover(move |s| s.bg(if is_active { t.active } else { t.hover }).text_color(t.text))
                    .child(badge)
                    .child(txt(&o["steps"][step.key()]))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.onboarding_enter_step(step, cx);
                    })),
            );
        }

        let rail = col()
            .w(px(204.))
            .h_full()
            .flex_shrink_0()
            .bg(t.app)
            .border_r_1()
            .border_color(t.card_border)
            .rounded_l(px(ui::tokens::RADIUS_DIALOG - 1.))
            .pt(px(22.))
            .px(px(14.))
            .pb(px(20.))
            .child(
                row()
                    .gap(px(9.))
                    .px(px(10.))
                    .pb(px(20.))
                    .child(bitmap(LOGO.as_str(), 22.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child("Krosna"),
                    ),
            )
            .child(steps_col)
            .child(div().flex_1())
            .child(
                div()
                    .px(px(10.))
                    .pt(px(12.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.tertiary)
                    .child(txt(&o["localFirstNote"])),
            );

        // 右侧内容舞台
        let header = col()
            .w_full()
            .flex_shrink_0()
            .px(px(28.))
            .pt(px(24.))
            .pb(px(14.))
            .gap(px(6.))
            .child(heading(txt(&o[step_key]["title"])).text_size(px(18.)))
            .child(
                muted(t, txt(&o[step_key]["subtitle"]))
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(t.muted),
            );

        let body_content = match active_step {
            OnboardingStep::Appearance => self.onboarding_appearance_body(o, cx),
            OnboardingStep::Agents => self.onboarding_agents_body(o, cx),
            OnboardingStep::Project => self.onboarding_project_body(o, cx),
            OnboardingStep::Preferences => self.onboarding_preferences_body(o, cx),
        };

        let body = div()
            .id("onb-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.onboarding.scroll)
            .px(px(28.))
            .pt(px(6.))
            .pb(px(20.))
            .child(body_content);

        let footer = modal_footer(t)
            .w_full()
            .flex_shrink_0()
            .justify_between()
            .px(px(28.))
            .h(px(62.))
            .rounded_bl(px(0.))
            .rounded_br(px(ui::tokens::RADIUS_DIALOG - 1.))
            .child(
                button(
                    t,
                    "onb-skip",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    txt(&o["skip"]),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.skip_onboarding(cx);
                })),
            )
            .child(
                row_gap()
                    .gap(px(8.))
                    .when(!is_first, |d| {
                        d.child(
                            button(
                                t,
                                "onb-prev",
                                ButtonVariant::Secondary,
                                ControlSize::Regular,
                                txt(&o["back"]),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.onboarding.prev_step();
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        button(
                            t,
                            "onb-next",
                            ButtonVariant::Primary,
                            ControlSize::Regular,
                            txt(&o[if is_last { "finish" } else { "continue" }]),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.onboarding_next_step(cx);
                        })),
                    ),
            );

        let main = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(header)
            .child(body)
            .child(footer);

        let shell = modal_shell(t, modal_w)
            .id("onb-shell")
            .left(px(left))
            .top(px(top))
            .h(px(modal_h))
            .overflow_hidden()
            .child(row().size_full().items_start().gap_0().child(rail).child(main));

        Some(
            div()
                .absolute()
                .inset_0()
                .child(modal_backdrop().id("onb-backdrop"))
                .child(shell),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_automatically_on_first_hydration_when_incomplete() {
        let mut s = OnboardingState::default();
        s.hydrate(false);
        assert!(s.hydrated);
        assert!(!s.completed);
        assert!(s.open);
    }

    #[test]
    fn stays_closed_on_first_hydration_for_existing_users() {
        let mut s = OnboardingState::default();
        s.hydrate(true);
        assert!(s.hydrated);
        assert!(s.completed);
        assert!(!s.open);
    }

    #[test]
    fn advances_through_all_steps_and_completes_on_final_step() {
        let mut s = OnboardingState::default();
        s.open();
        assert_eq!(s.step, OnboardingStep::Appearance);

        assert!(!s.next_step());
        assert_eq!(s.step, OnboardingStep::Agents);
        assert_eq!(s.completed_steps, vec![OnboardingStep::Appearance]);

        s.prev_step();
        assert_eq!(s.step, OnboardingStep::Appearance);

        assert!(!s.next_step());
        assert!(!s.next_step());
        assert!(!s.next_step());
        assert_eq!(s.step, OnboardingStep::Preferences);

        assert!(s.next_step());
        assert!(s.completed);
        assert!(!s.open);
        assert_eq!(s.completed_steps, STEPS.to_vec());
    }

    #[test]
    fn marks_completed_and_closes_when_skipped() {
        let mut s = OnboardingState::default();
        s.hydrate(false);
        assert!(s.open);
        s.skip();
        assert!(s.completed);
        assert!(!s.open);
    }

    #[test]
    fn allows_reopening_manually_after_completion() {
        let mut s = OnboardingState::default();
        s.hydrate(true);
        s.open();
        // 模拟弹窗打开期间收到同步广播（仍为 true），不应误关闭。
        s.hydrate(true);
        assert!(s.open);
        assert_eq!(s.step, OnboardingStep::Appearance);
        assert!(s.completed_steps.is_empty());
    }

    #[test]
    fn closes_auto_opened_modal_when_another_window_completes() {
        let mut s = OnboardingState::default();
        s.hydrate(false);
        assert!(s.open);
        s.hydrate(true);
        assert!(!s.open);
        assert!(s.completed);
    }

    #[test]
    fn onboarding_locales_present_in_all_languages() {
        for idx in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(idx);
            let o = &labels["onboarding"];
            for key in ["skip", "back", "continue", "finish", "localFirstNote"] {
                assert!(!txt(&o[key]).is_empty(), "{idx}: onboarding.{key}");
            }
            for step in STEPS {
                assert!(
                    !txt(&o["steps"][step.key()]).is_empty(),
                    "{idx}: onboarding.steps.{}",
                    step.key()
                );
            }
        }
    }
}
