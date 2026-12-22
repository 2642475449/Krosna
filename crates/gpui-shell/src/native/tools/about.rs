#[path = "about_flow.rs"]
mod flow;
pub(crate) use flow::AboutGpu;
use super::*;
use crate::{
    agent_panel::ORDER,
    agents::AGENT_DEFINITIONS,
    shell::{bitmap, sized_agent_icon, LOGO},
};
use gpui::{ClipboardItem, FontWeight};

const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const LICENSE: &str = include_str!("../../../../../LICENSE");
const GITHUB: &str = "https://github.com/2642475449/Krosna";

// 原生版主要依赖。名称、许可证表达式和仓库来自对应版本的 Cargo 元数据。
pub(super) const LIBRARIES: &[(&str, &str, &str)] = &[
    (
        "GPUI",
        "Apache-2.0",
        "https://github.com/zed-industries/gpui",
    ),
    ("portable-pty", "MIT", "https://github.com/wez/wezterm"),
    ("vt100", "MIT", "https://github.com/doy/vt100-rust"),
    (
        "tree-sitter",
        "MIT",
        "https://github.com/tree-sitter/tree-sitter",
    ),
    (
        "git2",
        "MIT OR Apache-2.0",
        "https://github.com/rust-lang/git2-rs",
    ),
    ("rusqlite", "MIT", "https://github.com/rusqlite/rusqlite"),
    (
        "pulldown-cmark",
        "MIT",
        "https://github.com/raphlinus/pulldown-cmark",
    ),
    (
        "resvg",
        "Apache-2.0 OR MIT",
        "https://github.com/linebender/resvg",
    ),
    (
        "image",
        "MIT OR Apache-2.0",
        "https://github.com/image-rs/image",
    ),
    ("notify", "CC0-1.0", "https://github.com/notify-rs/notify"),
    (
        "windows",
        "MIT OR Apache-2.0",
        "https://github.com/microsoft/windows-rs",
    ),
];

fn credit_summary() -> String {
    LIBRARIES
        .iter()
        .take(4)
        .map(|entry| entry.0)
        .collect::<Vec<_>>()
        .join(" · ")
}

fn credit_row(t: Theme, name: &'static str, license: &'static str, url: &'static str) -> Div {
    row()
        .justify_between()
        .child(button(t, name, name, false).on_click(move |_, _, cx| cx.open_url(url)))
        .child(license)
}

#[derive(Clone, Copy)]
pub(crate) enum AboutDetail {
    License,
    Credits,
    Guide,
}

fn diagnostics() -> String {
    format!(
        "Krosna {VERSION}\nGPUI\nOS: {}\nArch: {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

impl Workbench {
    fn copy_about(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toast_copied(cx);
        let now = std::time::Instant::now();
        self.tools.about_copied = Some(now);
        cx.notify();
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.tools.about_copied == Some(now) {
                    this.tools.about_copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn copy_label(&self, default: String) -> String {
        if self.tools.about_copied.is_some() {
            label(&self.labels["common"]["copied"])
        } else {
            default
        }
    }
    fn about_banner(&self, a: &Value) -> Div {
        let t = self.theme;
        let base = t.about_flow[0];
        let mut agents = row()
            .flex_wrap()
            .px_6()
            .py_4()
            .border_t_1()
            .border_color(t.card_border)
            .bg(t.about_footer)
            .text_color(t.muted)
            .text_size(px(12.))
            .child(div().mr_1().child(label(&a["supportedAgents"])));
        for (agent, def) in ORDER.into_iter().zip(AGENT_DEFINITIONS.iter()) {
            agents = agents.child(
                row()
                    .gap_1p5()
                    .h(px(30.))
                    .px_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(t.card_border)
                    .bg(t.panel)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(sized_agent_icon(agent, 15.))
                    .child(def.name),
            );
        }
        let branding = row()
            .gap_3()
            .child(bitmap(LOGO.as_str(), 64.))
            .child(heading("Krosna".to_owned()).text_size(px(24.)))
            .child(
                div()
                    .px_2()
                    .rounded_md()
                    .text_size(px(12.))
                    .bg(t.panel)
                    .border_1()
                    .border_color(t.border)
                    .text_color(t.muted)
                    .child(VERSION),
            );
        let actions = row()
            .p_1p5()
            .rounded_lg()
            .bg(t.panel)
            .child(
                row()
                    .px_3()
                    .h(px(32.))
                    .rounded_md()
                    .bg(t.hover)
                    .text_color(t.tertiary)
                    .child(symbol("globe", 14.))
                    .child(label(&a["officialWebsite"])),
            )
            .child(
                button(
                    t,
                    "about-github",
                    row()
                        .child(bitmap(include_str!("github.svg"), 14.))
                        .child("GitHub"),
                    false,
                )
                .px_4()
                .h(px(32.))
                .on_click(|_, _, cx| cx.open_url(GITHUB)),
            );
        column()
            .relative()
            .flex_none()
            .rounded(px(16.))
            .overflow_hidden()
            .border_1()
            .border_color(t.card_border)
            .bg(base)
            .child(flow::banner(self.tools.about_gpu.clone(), self.project.palette, t.about_flow))
            .child(
                row()
                    .relative()
                    .flex_wrap()
                    .justify_between()
                    .px_6()
                    .py_7()
                    .child(branding)
                    .child(actions),
            )
            .child(agents.relative())
    }

    fn about_view_detail(&self, detail: AboutDetail, a: &Value, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let key = match detail {
            AboutDetail::License => "licenseModalTitle",
            AboutDetail::Credits => "thirdPartyModalTitle",
            AboutDetail::Guide => "onboardingGuide",
        };
        let page = column().flex_none().gap_5().child(
            row()
                .child(
                    button(
                        t,
                        "about-back",
                        row().child("←").child(section_title(&self.labels, "about")),
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.about = None;
                        this.tools.about_copied = None;
                        this.tools.pref_menu = None;
                        cx.notify();
                    })),
                )
                .child(heading(label(&a[key]))),
        );
        match detail {
            AboutDetail::License => {
                page.child(div().line_height(px(22.)).child(LICENSE))
                    .child(row().child(
                        button(t, "copy-license", self.copy_label(self.t("copy")), false).on_click(
                            cx.listener(|this, _, _, cx| this.copy_about(LICENSE.into(), cx)),
                        ),
                    ))
            }
            AboutDetail::Credits => {
                let mut list = page.child(label(&a["nativeCreditsIntro"]));
                for &(name, license, url) in LIBRARIES {
                    list = list.child(credit_row(t, name, license, url));
                }
                list.child(block(t, label(&a["nativeCreditIcons"])).child(credit_row(
                    t,
                    "Ant Design Icons",
                    "MIT",
                    "https://github.com/ant-design/ant-design-icons",
                )))
            }
            AboutDetail::Guide => page
                .child(
                    row()
                        .justify_between()
                        .child(heading(format!(
                            "1 · {}",
                            section_title(&self.labels, "general")
                        )))
                        .child(
                            button(
                                t,
                                "guide-agents",
                                format!("2 · {} →", section_title(&self.labels, "agents")),
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tools.about = None;
                                this.tools.pref_menu = None;
                                this.tools.fields[4].update(cx, |input, cx| input.set("", cx));
                                this.tools.prefs = "agents";
                                this.scan_agents(false, cx);
                                cx.notify();
                            })),
                        ),
                )
                .child(self.general_settings(cx)),
        }
    }

    pub(super) fn about_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let a = &self.labels["prefs"]["about"];
        if let Some(detail) = self.tools.about {
            return self.about_view_detail(detail, a, cx);
        }
        let action = |key: &'static str, detail: AboutDetail| {
            button(
                t,
                key,
                row()
                    .when(key == "viewThirdParty", |d| d.child(symbol("users", 14.)))
                    .child(label(&a[key])),
                false,
            )
            .px_3()
            .h(px(32.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tools.about_copied = None;
                this.tools.about = Some(detail);
                cx.notify();
            }))
        };
        let mut highlights = row().items_start().flex_wrap().gap_4();
        for (key, icon) in [
            ("agentOrchestration", "grid"),
            ("contextContinuity", "reload"),
            ("localControl", "shield"),
        ] {
            highlights = highlights.child(
                column()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_2()
                    .child(
                        row()
                            .child(div().text_color(t.accent).child(symbol(icon, 16.)))
                            .child(heading(label(&a[key]))),
                    )
                    .child(
                        div()
                            .text_color(t.muted)
                            .child(label(&a[format!("{key}Desc")])),
                    ),
            );
        }
        let legal = block(t, label(&a["licenseAndLegal"]))
            .child(item(
                t,
                label(&a["license"]),
                label(&a["licenseDesc"]),
                action("viewLicense", AboutDetail::License),
            ))
            .child(item(
                t,
                label(&a["thirdPartyNotices"]),
                credit_summary(),
                action("viewThirdParty", AboutDetail::Credits),
            ))
            .child(item(
                t,
                label(&a["privacyPolicy"]),
                label(&a["privacyPolicyDesc"]),
                row()
                    .rounded_md()
                    .px_2()
                    .py_1()
                    .bg(t.hover)
                    .text_size(px(12.))
                    .child(symbol("shield", 13.))
                    .child(label(&a["localExecutionBadge"])),
            ));
        let info = column()
            .flex_none()
            .gap_4()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(
                row()
                    .justify_between()
                    .child(heading(label(&a["softwareInfo"])))
                    .child(
                        button(
                            t,
                            "copy-diagnostics",
                            row()
                                .child(symbol(
                                    if self.tools.about_copied.is_some() {
                                        "check"
                                    } else {
                                        "copy"
                                    },
                                    14.,
                                ))
                                .child(self.copy_label(label(&a["copyDiagnostics"]))),
                            false,
                        )
                        .px_3()
                        .h(px(32.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_about(diagnostics(), cx);
                        })),
                    ),
            )
            .child(item(
                t,
                label(&a["version"]),
                String::new(),
                heading(VERSION.to_owned()),
            ))
            .child(item(
                t,
                label(&a["onboardingGuide"]),
                label(&a["onboardingGuideDesc"]),
                action("openOnboardingGuide", AboutDetail::Guide),
            ));
        column()
            .flex_none()
            .gap_6()
            .text_color(t.text)
            .text_size(px(14.))
            .child(self.about_banner(a))
            .child(
                block(t, section_title(&self.labels, "about")).child(
                    div()
                        .line_height(px(24.))
                        .text_color(t.muted)
                        .child(label(&a["description"])),
                ),
            )
            .child(block(t, label(&a["capabilities"])).child(highlights))
            .child(legal)
            .child(info)
    }
}

#[test]
fn about_uses_localized_content() {
    for index in 0..style::LOCALES.len() {
        let labels = style::locale(index);
        for key in [
            "description",
            "capabilities",
            "licenseAndLegal",
            "softwareInfo",
            "copyDiagnostics",
            "openOnboardingGuide",
        ] {
            assert!(
                !label(&labels["prefs"]["about"][key]).is_empty(),
                "{index}: {key}"
            );
        }
    }
    assert!(diagnostics().contains(VERSION));
}

#[test]
fn native_credits_match_declared_libraries() {
    let manifests = [
        include_str!("../../../Cargo.toml"),
        include_str!("../../../../native-editor/Cargo.toml"),
    ];
    for &(name, license, url) in LIBRARIES {
        let id = name.to_ascii_lowercase();
        assert!(
            manifests.iter().flat_map(|s| s.lines()).any(|line| {
                line.split_once('=').is_some_and(|(key, value)| {
                    key.trim() == id && !value.replace(' ', "").contains("optional=true")
                })
            }),
            "{name}"
        );
        assert!(!license.is_empty() && url.starts_with("https://"));
    }
    for i in 0..style::LOCALES.len() {
        let labels = style::locale(i);
        for key in ["nativeCreditIcons", "nativeCreditsIntro"] {
            assert!(!label(&labels["prefs"]["about"][key]).is_empty());
        }
    }
}
