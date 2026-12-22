//! 原生「网络代理」设置页（1:1 对齐原版 `NetworkSettingsPage.tsx`）。
use super::*;
use crate::{
    network_proxy::{self, NetworkProxySettings, TestResult, TestTarget},
    shell::{bitmap, sized_agent_icon, symbol, tip},
    ui::{self, ButtonVariant, ControlSize},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{div, prelude::*, px, Context, Div, Entity, FontWeight};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

static GEMINI_SVG: &str = include_str!("../../../../../src/assets/network-provider-icons/gemini.svg");
static QWEN_PNG: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!(
            "../../../../../src/assets/network-provider-icons/qwen.png"
        ))
    )
});

const GOOGLE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#4285F4" d="M21.6 12.23c0-.71-.06-1.4-.18-2.07H12v3.91h5.38a4.6 4.6 0 0 1-2 3.02v2.54h3.24c1.9-1.75 2.98-4.33 2.98-7.4Z"/><path fill="#34A853" d="M12 22c2.7 0 4.98-.9 6.63-2.42l-3.24-2.52c-.9.6-2.05.96-3.39.96-2.61 0-4.82-1.76-5.61-4.13H3.04v2.6A10 10 0 0 0 12 22Z"/><path fill="#FBBC05" d="M6.39 13.89A6 6 0 0 1 6.07 12c0-.66.12-1.3.32-1.89v-2.6H3.04A10 10 0 0 0 2 12c0 1.61.39 3.14 1.04 4.49l3.35-2.6Z"/><path fill="#EA4335" d="M12 5.98c1.47 0 2.79.5 3.83 1.5l2.87-2.87A9.64 9.64 0 0 0 12 2a10 10 0 0 0-8.96 5.51l3.35 2.6C7.18 7.74 9.39 5.98 12 5.98Z"/></svg>"##;

const GITHUB_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M12 .7a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2.23c-3.21.7-3.89-1.36-3.89-1.36-.52-1.34-1.28-1.7-1.28-1.7-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.71 1.26 3.37.96.1-.75.4-1.26.73-1.55-2.56-.29-5.26-1.28-5.26-5.69 0-1.26.45-2.28 1.19-3.09-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.16 1.18a10.93 10.93 0 0 1 5.75 0c2.19-1.49 3.15-1.18 3.15-1.18.63 1.59.23 2.76.12 3.05.74.81 1.18 1.83 1.18 3.09 0 4.42-2.7 5.39-5.28 5.68.42.36.79 1.06.79 2.14v3.26c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .7Z"/></svg>"##;

const GLM_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30 30"><rect x="1.5" y="1.5" width="27" height="27" rx="6" fill="#2D2D2D"/><path fill="#fff" d="M6.2 7.1h9.27l-2.33 3.32H6.2V7.1Zm10.66 0h7.44L13.14 22.9H5.7L16.86 7.1Zm-2.33 15.8 2.33-3.32h6.97v3.32h-9.3Z"/></svg>"##;

pub(crate) struct State {
    pub proxy_url: Entity<Input>,
    pub no_proxy: Entity<Input>,
    pub synced: bool,
    pub results: HashMap<TestTarget, TestResult>,
    pub running: HashSet<TestTarget>,
}

impl State {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Workbench>) -> Self {
        let proxy_url = cx.new(|cx| Input::new(theme, "http://127.0.0.1:7897", cx));
        let no_proxy = cx.new(|cx| Input::new(theme, network_proxy::DEFAULT_NO_PROXY, cx));

        cx.observe(&proxy_url, |this, input, cx| {
            if !this.tools.network.synced {
                return;
            }
            let val = input.read(cx).text().to_owned();
            if this.project.preferences.network_proxy.custom_proxy_url != val {
                this.project.preferences.network_proxy.custom_proxy_url = val;
                this.changed(cx);
            }
        })
        .detach();

        cx.observe(&no_proxy, |this, input, cx| {
            if !this.tools.network.synced {
                return;
            }
            let val = input.read(cx).text().to_owned();
            if this.project.preferences.network_proxy.no_proxy != val {
                this.project.preferences.network_proxy.no_proxy = val;
                this.changed(cx);
            }
        })
        .detach();

        Self {
            proxy_url,
            no_proxy,
            synced: false,
            results: HashMap::new(),
            running: HashSet::new(),
        }
    }
}

fn target_logo(t: Theme, target: TestTarget) -> Div {
    let box_div = row()
        .size(px(32.))
        .justify_center()
        .rounded(px(ui::tokens::RADIUS_CONTROL))
        .bg(t.hover)
        .flex_none();
    match target {
        TestTarget::GoogleOAuth => box_div.child(bitmap(GOOGLE_SVG, 22.)),
        TestTarget::GitHub => box_div.text_color(t.text).child(bitmap(GITHUB_SVG, 22.)),
        TestTarget::OpenAI => box_div.child(sized_agent_icon(crate::model::Agent::Codex, 22.)),
        TestTarget::Claude => box_div.child(sized_agent_icon(crate::model::Agent::Claude, 22.)),
        TestTarget::Gemini => box_div.child(bitmap(GEMINI_SVG, 22.)),
        TestTarget::Glm => box_div.child(bitmap(GLM_SVG, 22.)),
        TestTarget::Qwen => box_div.child(bitmap(QWEN_PNG.as_str(), 22.)),
    }
}

fn radio_option(
    t: Theme,
    id: &'static str,
    selected: bool,
    text: String,
) -> gpui::Stateful<Div> {
    let circle = row()
        .size(px(16.))
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(if selected { t.accent } else { t.border })
        .bg(if selected { t.accent } else { t.panel })
        .when(selected, |d| {
            d.child(div().size(px(6.)).rounded_full().bg(t.on_primary))
        });
    row()
        .id(id)
        .gap_2()
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(t.text)
        .child(circle)
        .child(text)
}

impl Workbench {
    pub(super) fn sync_network_inputs(&mut self, cx: &mut Context<Self>) {
        if self.tools.network.synced {
            return;
        }
        let mut settings = self.project.preferences.network_proxy.clone();
        if self.project.preferences.disable_proxy && settings.mode == "system" {
            settings.mode = "disabled".into();
            self.project.preferences.network_proxy.mode = "disabled".into();
        }
        let proxy_url = settings.custom_proxy_url;
        let no_proxy = if settings.no_proxy.trim().is_empty() {
            network_proxy::DEFAULT_NO_PROXY.to_owned()
        } else {
            settings.no_proxy
        };
        self.tools
            .network
            .proxy_url
            .update(cx, |i, cx| i.set(&proxy_url, cx));
        self.tools
            .network
            .no_proxy
            .update(cx, |i, cx| i.set(&no_proxy, cx));
        self.tools.network.synced = true;
    }

    fn effective_proxy_settings(&self) -> NetworkProxySettings {
        let mut s = self.project.preferences.network_proxy.clone();
        if self.project.preferences.disable_proxy && s.mode == "system" {
            s.mode = "disabled".into();
        }
        network_proxy::normalize_settings(&s)
    }

    fn run_network_target(&mut self, target: TestTarget, cx: &mut Context<Self>) {
        if self.tools.network.running.contains(&target) {
            return;
        }
        let settings = self.effective_proxy_settings();
        self.tools.network.running.insert(target);
        cx.notify();
        let task = cx
            .background_spawn(async move { network_proxy::run_connectivity_test(target, &settings) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.tools.network.running.remove(&target);
                this.tools.network.results.insert(target, result);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_all_network_targets(&mut self, cx: &mut Context<Self>) {
        for target in TestTarget::ALL {
            self.run_network_target(target, cx);
        }
    }

    pub(super) fn network_settings_page(
        &self,
        prefs: &serde_json::Value,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let net = &prefs["network"];
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        let proxy = &self.project.preferences.network_proxy;
        let mode = if self.project.preferences.disable_proxy && proxy.mode == "system" {
            "disabled"
        } else {
            proxy.mode.as_str()
        };

        let radios = row()
            .flex_wrap()
            .gap_5()
            .child(
                radio_option(
                    t,
                    "proxy-mode-disabled",
                    mode == "disabled",
                    text(&net["mode"]["disabled"]),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.project.preferences.disable_proxy = true;
                    this.project.preferences.network_proxy.mode = "disabled".into();
                    this.changed(cx);
                })),
            )
            .child(
                radio_option(
                    t,
                    "proxy-mode-system",
                    mode == "system",
                    text(&net["mode"]["system"]),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.project.preferences.disable_proxy = false;
                    this.project.preferences.network_proxy.mode = "system".into();
                    this.changed(cx);
                })),
            )
            .child(
                radio_option(
                    t,
                    "proxy-mode-custom",
                    mode == "custom",
                    text(&net["mode"]["custom"]),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.project.preferences.disable_proxy = false;
                    this.project.preferences.network_proxy.mode = "custom".into();
                    this.changed(cx);
                })),
            );

        let mut proxy_section = column()
            .flex_none()
            .gap_3()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(heading(text(&net["proxyMode"])))
            .child(radios);

        if mode == "custom" {
            proxy_section = proxy_section.child(
                column()
                    .flex_none()
                    .max_w(px(560.))
                    .mt_1()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child(text(&net["customProxyUrl"])),
                    )
                    .child(self.tools.network.proxy_url.clone()),
            );
        }

        proxy_section = proxy_section.child(
            column()
                .flex_none()
                .max_w(px(560.))
                .mt_1()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(t.muted)
                        .child(text(&net["noProxy"])),
                )
                .child(self.tools.network.no_proxy.clone()),
        );

        let all_running = !self.tools.network.running.is_empty();
        let can_test = !(mode == "custom" && proxy.custom_proxy_url.trim().is_empty());
        let test_all_btn = ui::button(
            t,
            "network-test-all",
            ButtonVariant::Secondary,
            ControlSize::Regular,
            row()
                .gap(px(6.))
                .child(symbol("reload", 13.))
                .child(text(&net["testAll"])),
        )
        .when(all_running || !can_test, |d| d.opacity(0.55))
        .on_click(cx.listener(move |this, _, _, cx| {
            if can_test && !all_running {
                this.run_all_network_targets(cx);
            }
        }));

        let mut grid = column().flex_none().gap_1();
        for pair in TestTarget::ALL.chunks(2) {
            let mut line = row().w_full().gap_6().items_start();
            for &target in pair {
                let result = self.tools.network.results.get(&target);
                let running = self.tools.network.running.contains(&target);
                let dot_color = if running {
                    t.accent
                } else if let Some(res) = result {
                    if res.success {
                        t.green
                    } else {
                        t.remove
                    }
                } else {
                    t.tertiary
                };
                let status_text = if running {
                    text(&net["testing"])
                } else if let Some(res) = result {
                    text(&net[if res.success {
                        "reachable"
                    } else {
                        "unreachable"
                    }])
                } else {
                    text(&net["notTested"])
                };

                let mut meta = column()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(text(&net["targets"][target.key()])),
                    )
                    .child(
                        row()
                            .gap_2()
                            .text_size(px(12.))
                            .text_color(t.tertiary)
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(div().size(px(6.)).rounded_full().bg(dot_color))
                                    .child(status_text),
                            )
                            .when_some(result.filter(|_| !running), |d, res| {
                                d.child(
                                    div()
                                        .text_color(t.muted)
                                        .child(format!("{} ms", res.latency_ms)),
                                )
                            }),
                    );
                if let Some(err) = result
                    .filter(|r| !r.success && !running)
                    .and_then(|r| r.error.as_deref())
                {
                    meta = meta.child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(t.remove)
                            .child(err.to_owned()),
                    );
                }

                let card = row()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .py_3()
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(target_logo(t, target))
                    .child(meta)
                    .child(
                        ui::icon_button(
                            t,
                            ("net-test", target as usize),
                            ControlSize::IconSm,
                            symbol("reload", 14.),
                        )
                        .tooltip(tip(text(&net["test"]), t))
                        .when(running || !can_test, |d| d.opacity(0.45))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if can_test && !running {
                                this.run_network_target(target, cx);
                            }
                        })),
                    );
                line = line.child(card);
            }
            if pair.len() == 1 {
                line = line.child(div().flex_1().min_w_0());
            }
            grid = grid.child(line);
        }

        let connectivity_section = column()
            .flex_none()
            .gap_3()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(
                row()
                    .justify_between()
                    .child(heading(text(&net["connectivityTitle"])))
                    .child(test_all_btn),
            )
            .child(grid);

        column()
            .flex_none()
            .gap_5()
            .child(proxy_section)
            .child(connectivity_section)
    }
}
