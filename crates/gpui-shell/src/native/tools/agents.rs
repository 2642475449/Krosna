use super::*;
use crate::ui;
use crate::ui::JoinRows;
use crate::{
    agent_panel::{configurable, ORDER},
    agent_updates::{UpgradeIntent, VersionCheck},
    agents::AGENT_DEFINITIONS as DEFS,
    shell::{agent_icon, sized_agent_icon, tip},
};
use gpui::{relative, FontWeight, MouseButton, MouseDownEvent};

pub(crate) const INSTALL: [&str; 7] = [
    "irm https://claude.ai/install.ps1 | iex",
    "npm install -g @openai/codex",
    "irm https://antigravity.google/cli/install.ps1 | iex",
    "npm install -g opencode-ai@latest",
    "irm https://qoder.com.cn/install.ps1 | iex",
    "npm install -g --ignore-scripts @earendil-works/pi-coding-agent@latest",
    "irm https://x.ai/cli/install.ps1 | iex",
];
pub(crate) fn version(text: &str) -> String {
    static PAT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|[\s(v])([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)(?:\+[0-9A-Za-z.-]+)?(?:$|[\s)])")
            .expect("semver")
    });
    PAT.captures(text)
        .map(|c| format!("v{}", &c[1]))
        .unwrap_or_else(|| text.to_owned())
}
fn version_status(local: &str, latest: &str) -> &'static str {
    let parse = |s: &str| semver::Version::parse(s.trim_start_matches('v'));
    match (parse(local), parse(latest)) {
        (Ok(a), Ok(b)) => match a.cmp_precedence(&b) {
            std::cmp::Ordering::Less => "updateAvailable",
            std::cmp::Ordering::Equal => "upToDate",
            std::cmp::Ordering::Greater => "ahead",
        },
        _ => "unknown",
    }
}
fn badge(t: Theme, s: String) -> Div {
    div()
        .rounded_md()
        .px_2()
        .py(px(2.))
        .bg(t.active)
        .text_color(t.accent)
        .text_size(px(11.))
        .child(s)
}
pub(crate) fn ring(t: Theme, v: u8) -> Div {
    row()
        .relative()
        .size(px(26.))
        .justify_center()
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.muted)
        .child(
            gpui::canvas(
                |_, _, _| (),
                move |b, _, w, cx| {
                    let value = ui::motion::tween(
                        "quota-progress",
                        w,
                        cx,
                        v.min(100) as f32,
                        std::time::Duration::from_millis(240),
                    );
                    let color = if value <= 15. {
                        t.remove
                    } else if value <= 35. {
                        t.yellow
                    } else {
                        t.green
                    };
                    ui::motion::arc(b, w, 1., 2.5, t.sidebar_border);
                    ui::motion::arc(b, w, value / 100., 2.5, color);
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(v.to_string())
}
impl Workbench {
    fn selected_cli(&self) -> Option<usize> {
        self.agent_panel
            .effective_cli(self.project.preferences.agent)
    }
    fn agent_choice(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let selected = self.selected_cli();
        let open = self.tools.pref_menu == Some("agents");
        let control = ui::select_trigger_box(t, open)
            .w(px(196.))
            .child(
                self.preference_trigger("agents", selected, cx)
                    .h(px(32.))
                    .when_some(selected, |d, i| d.child(agent_icon(ORDER[i])))
                    .child(div().flex_1().child(selected.map_or("—", |i| DEFS[i].name)))
                    .child(crate::ui::select_arrow(open, 13.)),
            );
        if self.chrome.dropdown.key() != Some("agents") {
            return control;
        }
        let mut list = ui::select_dropdown(t, "agent-options", self.preference_height(240.)).w(px(224.));
        for (i, a) in ORDER.into_iter().enumerate() {
            let installed = self.agent_panel.rows[i]
                .as_ref()
                .is_some_and(|r| r.installed);
            list = list.child(
                row()
                    .id(("cli-choice", i)).flex_shrink_0()
                    .h(px(32.))
                    .px_2()
                    .rounded_md()
                    .when(installed, |d| {
                        d.join_rows(
                            "cli-choice",
                            i,
                            |j| (Some(j) == selected).then_some(t.active),
                            t.hover,
                        )
                    })
                    .child(agent_icon(a))
                    .child(div().flex_1().truncate().child(DEFS[i].name))
                    .when(Some(i) == selected, |d| d.bg(t.active))
                    .when(!installed, |d| {
                        d.text_color(t.muted).child(
                            if self.agent_panel.rows[i].is_some() {
                                div()
                                    .text_size(px(11.))
                                    .child(self.t("notInstalled"))
                                    .into_any_element()
                            } else {
                                ui::rotating_icon(
                                    gpui::svg()
                                        .data(include_bytes!("../voice/loading.svg").as_slice())
                                        .size(px(11.))
                                        .text_color(t.muted),
                                )
                                .into_any_element()
                            },
                        )
                    })
                    .when(installed, |d| {
                        d.cursor_pointer()
                            .hover(move |d| d.bg(if Some(i) == selected { t.active } else { t.hover }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.pref_menu = None;
                                this.select_agent(i, cx);
                            }))
                    }),
            );
        }
        let target = gpui::Bounds::new(gpui::point(px(0.), px(-4.)), gpui::size(px(196.), px(42.)));
        control.child(self.preference_dropdown(list, target, false, open, cx))
    }

    fn permissions(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let a = &self.labels["prefs"]["agents"]["permissions"];
        let val = self.agent_panel.preset();
        let mut bar = strip(t);
        for (i, key) in ["yolo", "manual"].into_iter().enumerate() {
            let enabled = i == 0;
            bar = bar.child(
                segment(
                    t,
                    ("agent-permission", i),
                    label(&a[key]),
                    val == Some(enabled),
                )
                .tooltip(tip(label(&a["description"]), t))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set_permissions(None, enabled, cx)),
                ),
            );
        }
        bar
    }

    pub(crate) fn agents_view(&self, height: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let p = &self.agent_panel;
        let a = &self.labels["prefs"]["agents"];
        let perms = &a["permissions"];
        let running = p.update.as_ref().filter(|u| u.installing());
        let checking = p.checking();
        let busy = checking || running.is_some();
        let selected = self.selected_cli();
        let mut page = column()
            .flex_none()
            .gap_0()
            .text_size(px(13.))
            .text_color(t.text)
            .child(
                row()
                    .h(px(32.))
                    .mb(px(30.))
                    .child(heading(label(&a["title"])).text_size(px(15.)))
                    .child(div().flex_1().text_color(t.muted).text_size(px(12.)).child(
                        if let Some(u) = running {
                            format!(
                                "{} · {}",
                                DEFS[u.index].name,
                                label(&a["upgrade"]["running"])
                            )
                        } else if busy {
                            self.t("detecting")
                        } else {
                            p.checked
                                .as_ref()
                                .map(|s| label(&a["checkedAt"]).replace("{{time}}", s))
                                .unwrap_or_default()
                        },
                    ))
                    .child(
                        button(
                            t,
                            "agent-refresh",
                            row()
                                .child(if checking {
                                    ui::rotating_icon(
                                        gpui::svg()
                                            .data(include_bytes!("../voice/loading.svg").as_slice())
                                            .size(px(14.))
                                            .text_color(t.muted),
                                    )
                                    .into_any_element()
                                } else {
                                    symbol("reload", 14.).into_any_element()
                                })
                                .child(label(&a["refresh"])),
                            false,
                        )
                        .h(px(32.))
                        .px_3()
                        .text_color(t.muted)
                        .when(!busy, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| this.scan_agents(true, cx)))
                        })
                        .when(busy, |d| d.opacity(0.55)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_3()
                    .pb(px(18.))
                    .text_color(t.muted)
                    .text_size(px(12.))
                    .child(
                        row()
                            .child(label(&a["defaultTitle"]))
                            .child(self.agent_choice(cx).text_color(t.text).text_size(px(14.))),
                    )
                    .child(div().w(px(1.)).h(px(16.)).bg(t.border))
                    .child(
                        row()
                            .child(label(&perms["globalLabel"]))
                            .child(self.permissions(cx))
                            .when(p.preset().is_none(), |d| {
                                d.child(badge(t, label(&perms["custom"])))
                            })
                            .child(label(&perms["scope"])),
                    ),
            );
        let row_base = || {
            row()
                .w_full()
                .gap_0()
                .px(px(6.))
                .border_t_1()
                .border_color(t.card_border)
        };
        let col = |w| {
            div()
                .w(relative(w))
                .min_w_0()
                .pr_2()
                .overflow_hidden()
                .whitespace_nowrap()
        };
        // 所有行共用列宽，升级按钮出现时仍保留本机版本与四个额度环的位置。
        let version_col = || col(0.24).min_w(px(166.)).flex_none();
        let quota_col = || col(0.24).min_w(px(136.)).flex_1();
        let actions_col = || row().min_w(px(172.)).w(relative(0.20)).justify_end();
        page = page.child(
            row_base()
                .h(px(44.))
                .text_size(px(12.))
                .text_color(t.muted)
                .child(col(0.31).child(label(&a["columns"]["tool"])))
                .child(version_col().child(label(&a["columns"]["version"])))
                .child(quota_col().child(label(&a["details"]["quota"])))
                .child(actions_col().child(label(&a["columns"]["actions"]))),
        );
        for (i, agent) in ORDER.into_iter().enumerate() {
            let info = p.rows[i].as_ref();
            let installed = info.is_some_and(|r| r.installed);
            let name = DEFS[i].name;
            let choosing = self.tools.pref_menu == Some("agent-strategies")
                && p.update.as_ref().is_some_and(|u| u.index == i);
            let active = info.is_some() && p.details == Some(i);
            let key = if !installed {
                "install"
            } else if configurable(agent) {
                "configure"
            } else {
                "commands"
            };
            let icon = if !installed {
                "download"
            } else if configurable(agent) {
                "settings"
            } else {
                "sessions"
            };
            let value = match info {
                None => None,
                Some(r) if !r.installed => Some(label(&a["notInstalled"])),
                Some(r) => Some(
                    r.version
                        .as_deref()
                        .map(version)
                        .unwrap_or_else(|| label(&a["versionError"])),
                ),
            };
            let updates = &a["updates"];
            let upgrade = &a["upgrade"];
            let latest = match &p.versions[i] {
                VersionCheck::Ready(s, _) => Some(version(s)),
                _ => None,
            };
            let state = match &p.versions[i] {
                VersionCheck::Checking => "checking",
                VersionCheck::Failed => "failed",
                _ => value
                    .as_deref()
                    .zip(latest.as_deref())
                    .map_or("unknown", |(local, v)| version_status(local, v)),
            };
            let available = installed && state == "updateAvailable";
            let hint = match &p.versions[i] {
                VersionCheck::Missing => {
                    info.and_then(|r| r.error.clone().or(r.executable_path.clone()))
                }
                _ => Some(
                    label(&updates[state])
                        .replace("{{version}}", latest.as_deref().unwrap_or_default()),
                ),
            };
            let task = p.update.as_ref().filter(|u| u.index == i);
            let task_label = task.and_then(|u| match u.status {
                _ if u.installing() => Some("running"),
                "failed" => Some("rowFailed"),
                "succeeded_unchanged" => Some("rowUnchanged"),
                "cancelled" => Some("rowCancelled"),
                _ => None,
            });
            let blocked = p.pending != 0 || p.update.as_ref().is_some_and(|u| u.busy());
            let update_visible = active && task.is_some();
            let toggle_update = move |this: &mut Workbench,
                                      _: &MouseDownEvent,
                                      _: &mut Window,
                                      cx: &mut Context<Self>| {
                this.tools.pref_menu = None;
                this.agent_panel.details = (!update_visible).then_some(i);
                this.agent_panel.show_commands = false;
                if !update_visible {
                    this.sync_agent_detail_inputs(i, cx);
                }
                if !update_visible && task_label.is_none() {
                    this.prepare_update(i, UpgradeIntent::Preview, cx);
                }
                cx.notify();
            };
            let mut meters = row().gap(px(9.));
            let mut hints = Vec::new();
            for (index, (title, v)) in p.quota[i].iter().enumerate() {
                meters = meters.child(
                    div()
                        .id(gpui::SharedString::from(format!(
                            "quota-{i}-{index}-{title}"
                        )))
                        .child(ring(t, *v)),
                );
                hints.push(format!(
                    "{} · {}",
                    title,
                    label(&a["quota"]["remainingPercent"]).replace("{{value}}", &v.to_string())
                ));
            }
            if hints.is_empty() {
                meters = meters.child("—");
                hints.push(label(
                    &a["quota"][if busy {
                        "loading"
                    } else if !installed {
                        "installFirst"
                    } else if agent == Agent::Claude {
                        "startSession"
                    } else if !configurable(agent) {
                        "unsupported"
                    } else {
                        "unavailable"
                    }],
                ));
            }
            let toggle = move |this: &mut Workbench,
                               _: &MouseDownEvent,
                               _: &mut Window,
                               cx: &mut Context<Self>| {
                this.tools.pref_menu = None;
                this.agent_panel.details = (!active).then_some(i);
                this.agent_panel.show_commands = !installed;
                if !active {
                    this.sync_agent_detail_inputs(i, cx);
                }
                cx.notify();
            };
            let line = row_base()
                .hover(move |s| s.bg(t.hover))
                .relative()
                .h(px(52.))
                .when(active || choosing, |d| d.bg(t.hover))
                .child(
                    col(0.31).child(
                        row()
                            .id(("cli-name", i))
                            .cursor_pointer()
                            .gap(px(10.))
                            .child(sized_agent_icon(agent, 20.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .when(!installed, |d| d.text_color(t.muted))
                                    .child(name),
                            )
                            .when(Some(i) == selected && installed, |d| {
                                d.child(
                                    row()
                                        .gap(px(4.))
                                        .rounded_md()
                                        .px_2()
                                        .py(px(2.))
                                        .bg(t.active)
                                        .text_color(t.accent)
                                        .text_size(px(11.))
                                        .child(symbol("check", 11.))
                                        .child(label(&a["defaultBadge"])),
                                )
                            })
                            .tooltip(tip(label(&a["viewDetails"]), t))
                            .when(info.is_some(), |d| {
                                d.on_mouse_down(MouseButton::Left, cx.listener(toggle))
                            }),
                    ),
                )
                .child(
                    version_col()
                        .id(("cli-version", i))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(match value {
                            Some(text) => div()
                                .truncate()
                                .when(installed, |d| d.font_family(style::CODE))
                                .when(!installed, |d| d.text_color(t.yellow))
                                .child(text)
                                .into_any_element(),
                            None => ui::rotating_icon(
                                gpui::svg()
                                    .data(include_bytes!("../voice/loading.svg").as_slice())
                                    .size(px(12.))
                                    .text_color(t.muted),
                            )
                            .into_any_element(),
                        })
                        .when_some(latest.filter(|_| available || !installed), |d, v| {
                            if !installed {
                                return d.child(ui::mono(t, v).truncate());
                            }
                            d.child(
                                row()
                                    .id(("cli-latest", i))
                                    .gap_1()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_md()
                                    .bg(t.active)
                                    .text_color(t.accent)
                                    .text_size(px(11.))
                                    .font_family(style::CODE)
                                    .child(symbol("upgrade", 12.))
                                    .child(v)
                                    .when(!blocked, |d| {
                                        d.cursor_pointer().on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(toggle_update),
                                        )
                                    }),
                            )
                        })
                        .when_some(hint, |d, s| d.tooltip(tip(s, t))),
                )
                .child(
                    quota_col()
                        .id(("cli-quota", i))
                        .text_color(t.muted)
                        .child(meters)
                        .tooltip(tip(hints.join("\n"), t)),
                )
                .child(
                    actions_col()
                        .when_some(task_label.filter(|key| *key != "running"), |d, key| {
                            d.child(
                                button(t, ("cli-progress", i), label(&upgrade[key]), false)
                                    .tooltip(tip(label(&upgrade["viewLogs"]), t))
                                    .on_mouse_down(MouseButton::Left, cx.listener(toggle_update)),
                            )
                        })
                        .when(task_label == Some("running"), |d| {
                            d.child(
                                row()
                                    .id(("cli-progress", i))
                                    .min_w(px(84.))
                                    .h(px(28.))
                                    .justify_center()
                                    .gap_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(t.accent)
                                    .bg(t.active)
                                    .text_color(t.accent)
                                    .text_size(px(12.))
                                    .child(ui::rotating_icon(
                                        gpui::svg()
                                            .data(include_bytes!("../voice/loading.svg").as_slice())
                                            .size(px(13.))
                                            .text_color(t.accent),
                                    ))
                                    .child(label(&upgrade["running"]))
                                    .cursor_pointer()
                                    .tooltip(tip(label(&upgrade["viewLogs"]), t))
                                    .on_mouse_down(MouseButton::Left, cx.listener(toggle_update)),
                            )
                        })
                        .when(available && task_label.is_none(), |d| {
                            d.child(
                                row()
                                    .gap_0()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(t.accent)
                                    .bg(t.active)
                                    .text_color(t.accent)
                                    .text_size(px(12.))
                                    .when(blocked, |d| d.opacity(0.5))
                                    .child(
                                        row()
                                            .id(("cli-upgrade", i))
                                            .h(px(26.))
                                            .px_2()
                                            .gap_1()
                                            .child(symbol("upgrade", 13.))
                                            .child(label(&upgrade["upgrade"]))
                                            .when(!blocked, |d| {
                                                d.cursor_pointer()
                                                    .hover(move |s| s.bg(t.hover))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.prepare_update(i, UpgradeIntent::Install, cx);
                                                        }),
                                                    )
                                            }),
                                    )
                                    .child(
                                        row()
                                            .id(("cli-strategies", i))
                                            .h(px(26.))
                                            .w(px(26.))
                                            .justify_center()
                                            .border_l_1()
                                            .border_color(t.accent)
                                            .child(ui::select_arrow(choosing, 12.))
                                            .tooltip(tip(label(&upgrade["chooseStrategy"]), t))
                                            .when(!blocked, |d| {
                                                d.cursor_pointer()
                                                    .hover(move |s| s.bg(t.hover))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.agent_panel.details = None;
                                                            this.tools.pref_menu = (!choosing)
                                                                .then_some("agent-strategies");
                                                            if !choosing {
                                                                this.prepare_update(i, UpgradeIntent::Preview, cx);
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                            }),
                                    ),
                            )
                        })
                        .child(
                            row()
                                .id(("cli-action", i))
                                .gap_1()
                                .justify_center()
                                .px_2()
                                .cursor_pointer()
                                .rounded_md()
                                .border_1()
                                .border_color(if active { t.accent } else { t.border })
                                .when(active && installed, |d| d.bg(t.active).text_color(t.accent))
                                .when(info.is_some(), |d| {
                                    d.child(symbol(icon, 13.)).child(label(&a["actions"][key]))
                                })
                                .when(info.is_none(), |d| {
                                    d.child(ui::rotating_icon(
                                        gpui::svg()
                                            .data(include_bytes!("../voice/loading.svg").as_slice())
                                            .size(px(12.))
                                            .text_color(t.muted),
                                    ))
                                })
                                .when(installed, |d| {
                                    d.hover(move |s| s.border_color(t.accent))
                                })
                                .min_w(px(72.))
                                .h(px(28.))
                                .text_size(px(12.))
                                .when(info.is_none(), |d| d.opacity(0.4))
                                .when(info.is_some() && !installed, |d| {
                                    let hover_bg = ui::mix_color(t.accent, t.text, 0.12);
                                    d.bg(t.accent)
                                        .text_color(t.on_primary)
                                        .border_color(t.accent)
                                        .hover(move |s| s.bg(hover_bg).border_color(hover_bg))
                                })
                                .when(info.is_some(), |d| {
                                    d.on_mouse_down(MouseButton::Left, cx.listener(toggle))
                                }),
                        ),
                );
            // 锚定在行尾，浮层不参与列表布局。上下各留 6px，底部空间不足时向上翻转。
            let visible = p.popup_fade.key().filter(|(index, _)| *index == i);
            let line = line.when_some(info.zip(visible), |line, (r, (_, strategies))| {
                let target =
                    gpui::Bounds::new(gpui::point(px(-78.), px(-6.)), gpui::size(px(78.), px(64.)));
                let popup = ui::popup_surface(t)
                    .relative()
                    .w(px(500.))
                    .rounded(px(10.))
                    .max_h(px((height - 96.).clamp(140., 620.)))
                    .id(("agent-details", i))
                    .overflow_y_scroll()
                    .when((active && self.tools.pref_menu.is_none()) || choosing, |d| {
                        d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.agent_panel.details = None;
                            this.tools.pref_menu = None;
                            cx.notify();
                        }))
                    })
                    .child(if strategies {
                        self.upgrade_strategies(i, cx)
                    } else {
                        self.agent_details(i, r, selected, hints.join(" · "), cx)
                    });
                line.child(
                    div().absolute().right_0().top_0().child(gpui::deferred(
                        gpui::anchored()
                            .position_mode(gpui::AnchoredPositionMode::Local)
                            .anchor(gpui::Anchor::TopRight)
                            .attach(target, gpui::Anchor::BottomRight)
                            .snap_to_window_with_margin(px(8.))
                            .child(p.popup_fade.layer(popup)),
                    )),
                )
            });
            page = page.child(line);
        }
        let count = p.rows.iter().flatten().filter(|r| r.installed).count();
        let summary = if p.rows.iter().any(Option::is_none) {
            self.t("detecting")
        } else {
            label(&a["summary"])
                .replace("{{installed}}", &count.to_string())
                .replace("{{total}}", "7")
        };
        page.child(
            div()
                .border_t_1()
                .border_color(t.card_border)
                .pt_4()
                .text_size(px(12.))
                .text_color(t.muted)
                .child(format!("{summary} · {}", label(&a["pathHint"]))),
        )
        .when_some(p.error.clone(), |d, e| {
            d.child(div().text_color(t.remove).child(e))
        })
    }

    fn agent_option(
        &self,
        i: usize,
        f: &'static crate::agent_options::Field,
        current: &str,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let key = f.0;
        let opts = &self.labels["options"];
        let name = |v: &str| {
            if f.0 == "effort" && v == "persistent" {
                return opts["effortPersistent"]
                    .as_str()
                    .unwrap_or("∞ Persistent")
                    .to_owned();
            }
            let suffix = match v {
                "inherit" => "Inherit",
                "accept-edits" | "accept_edits" | "acceptEdits" => "AcceptEdits",
                "plan" => "Plan",
                "auto" => "Auto",
                "default" => "Default",
                "dont_ask" | "dontAsk" => "DontAsk",
                "off" => "Off",
                "workspace" => "Workspace",
                "strict" => "Strict",
                "read-only" => "ReadOnly",
                _ => return v.to_owned(),
            };
            let prefix = if f.1 == "grokSandboxMode" {
                "grokSandbox"
            } else {
                f.1
            };
            opts[format!("{prefix}{suffix}")]
                .as_str()
                .unwrap_or(v)
                .to_owned()
        };
        let line = row()
            .justify_between()
            .min_h(px(28.))
            .child(label(&opts[f.1]));
        if f.2 == ["false", "true"] {
            let next = if current == "true" { "false" } else { "true" };
            return line
                .child(ui::toggle(t, key, current == "true").on_click(
                    cx.listener(move |this, _, _, cx| this.set_option(i, key, next, cx)),
                ));
        }
        let open = self.tools.pref_menu == Some(key);
        let mut control = ui::select_trigger_box(t, open).w(px(166.)).child(
            self.preference_trigger(key, f.2.iter().position(|&v| v == current), cx)
                .child(div().flex_1().min_w_0().truncate().child(name(current)))
                .child(crate::ui::select_arrow(open, 12.))
                .tooltip(tip(name(current), t)),
        );
        if self.chrome.dropdown.key() == Some(key) {
            let mut list = ui::select_dropdown(t, gpui::SharedString::from(format!("cli-field-{key}")), self.preference_height(196.)).w(px(216.));
            for (j, &v) in f.2.iter().enumerate() {
                let active = v == current;
                list = list.child(
                    ui::list_row(t, (key, j), active, 30.)
                        .rounded_none()
                        .child(name(v))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tools.pref_menu = None;
                            this.set_option(i, key, v, cx);
                        })),
                );
            }
            let bounds =
                gpui::Bounds::new(gpui::point(px(0.), px(-4.)), gpui::size(px(164.), px(36.)));
            control = control.child(self.preference_dropdown(list, bounds, true, open, cx));
        }
        line.child(control)
    }

    fn agent_details(
        &self,
        i: usize,
        r: &crate::agents::AgentCliInfo,
        selected: Option<usize>,
        quota: String,
        cx: &Context<Self>,
    ) -> Div {
        let a = &self.labels["prefs"]["agents"];
        let pop = &a["popover"];
        let t = self.theme;
        let agent = ORDER[i];
        let p = &self.agent_panel;
        let opts = p.options(agent);
        let mode = p.permission_mode(agent);
        let live_extra = p
            .extra_input
            .as_ref()
            .filter(|_| p.extra_input_index == Some(i))
            .map(|inp| inp.read(cx).text())
            .unwrap_or_else(|| p.extra_args(agent).to_owned());
        let resolved = crate::agent_options::resolve_launch(agent, mode, &opts, &live_extra, 0);
        let opt_labels = &self.labels["options"];
        let tr_opt = |k: &str| opt_labels[k].as_str().unwrap_or(k).to_owned();
        let mode_label = |m: crate::agent_options::PermissionMode| -> String {
            opt_labels["permissionModes"][m.key()]
                .as_str()
                .unwrap_or(m.key())
                .to_owned()
        };
        let preset_name = |pr: &crate::agent_options::LaunchPreset| -> String {
            if pr.builtin {
                opt_labels["presetsBuiltin"][pr.name.as_str()]
                    .as_str()
                    .unwrap_or(&pr.name)
                    .to_owned()
            } else {
                pr.name.clone()
            }
        };
        let notice_text = |n: &crate::agent_options::ArgNotice| -> String {
            let raw = opt_labels["notices"][n.key]
                .as_str()
                .unwrap_or(n.key)
                .replace("{{detail}}", &n.detail);
            if let Some(prev) = &n.previous {
                raw.replace("{{previous}}", prev)
            } else {
                raw
            }
        };
        let source_label = |s: crate::agent_options::ArgSource| -> String {
            opt_labels["argSources"][s.key()]
                .as_str()
                .unwrap_or(s.key())
                .to_owned()
        };
        let subtitle = if r.installed {
            format!(
                "{} · {}",
                r.version
                    .as_deref()
                    .map(version)
                    .unwrap_or_else(|| label(&a["unknown"])),
                label(
                    &pop[if configurable(agent) {
                        "configSubtitle"
                    } else {
                        "cliSubtitle"
                    }]
                )
            )
        } else if let VersionCheck::Ready(latest, _) = &p.versions[i] {
            label(&pop["uninstalledLatestSubtitle"]).replace("{{version}}", &version(latest))
        } else {
            label(&pop["uninstalledSubtitle"])
        };
        let header = row()
            .child(sized_agent_icon(agent, 20.))
            .child(
                column()
                    .flex_1()
                    .child(heading(DEFS[i].name.to_owned()))
                    .child(div().text_color(t.muted).truncate().child(subtitle)),
            )
            .when(r.installed && Some(i) != selected, |d| {
                d.child(
                    button(
                        t,
                        "cli-default",
                        label(&a["actions"]["setDefaultShort"]),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_agent(i, cx))),
                )
            })
            .child(
                ui::icon_button(
                    t,
                    "close-agent-details",
                    ui::ControlSize::IconSm,
                    symbol("close", 15.),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agent_panel.details = None;
                    this.tools.pref_menu = None;
                    cx.notify();
                })),
            );
        let copy = |key: &'static str, text: String, title: String| {
            let copy_key = format!("agent-{i}-{key}");
            let copied = self.copied(&copy_key);
            row()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .id((key, i))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(style::CODE)
                        .child(text.clone())
                        .tooltip(tip(text.clone(), t)),
                )
                .child(
                    ui::icon_button(
                        t,
                        key,
                        ui::ControlSize::IconSm,
                        ui::motion::copy_icon(t, copied, 13.),
                    )
                    .tooltip(tip(
                        if copied {
                            label(&self.labels["common"]["copied"])
                        } else {
                            title
                        },
                        t,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                        this.toast_copied(cx);
                        this.confirm_copy(copy_key.clone(), cx);
                    })),
                )
        };
        let section = || {
            column()
                .flex_none()
                .border_t_1()
                .border_color(t.card_border)
                .pt_2()
                .gap_1()
        };
        let fact = |key: &str| {
            row()
                .min_h(px(24.))
                .child(div().w(px(50.)).child(label(&pop[key])))
        };
        let mut card = column()
            .flex_none()
            .p_4()
            .gap_3()
            .text_size(px(12.))
            .child(header);
        if r.installed {
            let mut facts = section().text_color(t.muted);
            if let Some(path) = &r.executable_path {
                facts = facts.child(fact("pathLabel").child(copy(
                    "cli-path",
                    path.clone(),
                    label(&a["details"]["copyPath"]),
                )));
            }
            card = card.child(
                facts.child(
                    fact("quotaLabel").child(
                        div()
                            .id("detail-quota")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(quota.clone())
                            .tooltip(tip(quota, t)),
                    ),
                ),
            );
            let presets = p.all_presets(agent);
            let active_preset_id = p.active_preset(agent);
            let dirty = p.is_preset_dirty(agent, mode, &opts, &live_extra);
            let active_is_custom = active_preset_id
                .is_some_and(|id| p.custom_preset(agent, id).is_some());
            if !presets.is_empty() {
                let mut preset_actions = row().gap_1().flex_none();
                if dirty && active_is_custom {
                    preset_actions = preset_actions.child(
                        ui::button(
                            t,
                            "cli-update-preset",
                            ui::ButtonVariant::Secondary,
                            ui::ControlSize::Compact,
                            tr_opt("presetUpdate"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.update_custom_preset(i, cx);
                        })),
                    );
                }
                if !p.adding_preset {
                    preset_actions = preset_actions.child(
                        ui::button(
                            t,
                            "cli-new-preset",
                            ui::ButtonVariant::Ghost,
                            ui::ControlSize::Compact,
                            tr_opt("presetNew"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let theme = this.theme;
                            let ph = this.labels["options"]["presetNamePlaceholder"]
                                .as_str()
                                .unwrap_or("Preset name")
                                .to_owned();
                            let inp = cx.new(|cx| {
                                let mut v = crate::input::Input::new(theme, "", cx);
                                v.font_size = 12.;
                                v.height = Some(28.);
                                v.set_max_len(Some(40));
                                v.placeholder = ph;
                                v
                            });
                            this.agent_panel.preset_name_input = Some(inp);
                            this.agent_panel.adding_preset = true;
                            cx.notify();
                        })),
                    );
                }
                let mut pills = row().flex_wrap().gap(px(6.));
                for (j, pr) in presets.iter().enumerate() {
                    let selected_p = active_preset_id == Some(pr.id.as_str());
                    let id_apply = pr.id.clone();
                    let id_del = pr.id.clone();
                    let mut group = row().gap(px(2.)).flex_none();
                    group = group.child(
                        row()
                            .id(("cli-preset", j))
                            .h(px(26.))
                            .px(px(9.))
                            .rounded(px(ui::tokens::RADIUS_CONTROL))
                            .cursor_pointer()
                            .border_1()
                            .border_color(if selected_p { t.accent } else { t.card_border })
                            .bg(if selected_p { t.active } else { t.app })
                            .text_color(if selected_p { t.accent } else { t.muted })
                            .hover(move |s| {
                                if selected_p {
                                    s
                                } else {
                                    s.bg(t.hover).text_color(t.text)
                                }
                            })
                            .child(preset_name(pr))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.apply_agent_preset(i, &id_apply, cx);
                            })),
                    );
                    if !pr.builtin {
                        group = group.child(
                            ui::icon_button(
                                t,
                                ("cli-del-preset", j),
                                ui::ControlSize::IconSm,
                                symbol("close", 11.),
                            )
                            .tooltip(tip(tr_opt("presetDelete"), t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_custom_preset(i, &id_del, cx);
                            })),
                        );
                    }
                    pills = pills.child(group);
                }
                let mut preset_sec = section()
                    .child(
                        row()
                            .justify_between()
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(tr_opt("presetsTitle"))
                                    .when(dirty, |d| {
                                        d.child(
                                            div()
                                                .px(px(5.))
                                                .py(px(1.))
                                                .rounded(px(ui::tokens::RADIUS_SEGMENT))
                                                .bg(ui::mix_color(t.panel, t.yellow, 0.14))
                                                .text_color(t.yellow)
                                                .text_size(px(10.))
                                                .child(tr_opt("presetDirty")),
                                        )
                                    }),
                            )
                            .child(preset_actions),
                    )
                    .child(pills);
                if p.adding_preset {
                    if let Some(name_input) = &p.preset_name_input {
                        let name_entity = name_input.clone();
                        let save_disabled = !resolved.ok();
                        preset_sec = preset_sec.child(
                            row()
                                .gap(px(6.))
                                .child(div().flex_1().min_w_0().child(name_input.clone()))
                                .child(
                                    ui::button_state(
                                        t,
                                        "cli-save-preset",
                                        ui::ButtonVariant::Primary,
                                        ui::ControlSize::Compact,
                                        save_disabled,
                                        self.t("save"),
                                    )
                                    .when(!save_disabled, |d| {
                                        d.on_click(cx.listener(move |this, _, _, cx| {
                                            let title = name_entity.read(cx).text();
                                            this.save_custom_preset(i, title, cx);
                                        }))
                                    }),
                                )
                                .child(
                                    ui::button(
                                        t,
                                        "cli-cancel-preset",
                                        ui::ButtonVariant::Ghost,
                                        ui::ControlSize::Compact,
                                        self.t("cancel"),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.agent_panel.adding_preset = false;
                                        this.agent_panel.preset_name_input = None;
                                        cx.notify();
                                    })),
                                ),
                        );
                    }
                }
                card = card.child(preset_sec);
            }
            if configurable(agent) {
                let modes = crate::agent_options::available_modes(agent);
                let mut mode_strip = strip(t);
                for (j, &m) in modes.iter().enumerate() {
                    let selected_m = mode == m;
                    let mut seg = segment(t, ("cli-mode", j), mode_label(m), selected_m);
                    if selected_m && m == crate::agent_options::PermissionMode::Yolo {
                        seg = seg.text_color(t.yellow);
                    }
                    mode_strip = mode_strip.child(seg.on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.set_permission_mode(Some(agent), m, cx);
                        },
                    )));
                }
                let mode_hint = self.launch_permission_hint(agent, mode);
                let mut settings = section()
                    .child(
                        row()
                            .justify_between()
                            .min_h(px(28.))
                            .child(tr_opt("permissionModeLabel"))
                            .child(mode_strip),
                    )
                    .when(!mode_hint.is_empty(), |d| {
                        d.child(div().text_size(px(11.)).text_color(t.tertiary).child(mode_hint))
                    });
                let managed_perm = mode != crate::agent_options::PermissionMode::Manual;
                let fields = crate::agent_options::fields(agent);
                for f in fields
                    .iter()
                    .filter(|f| f.2 == ["false", "true"])
                    .chain(fields.iter().filter(|f| f.2 != ["false", "true"]))
                {
                    if managed_perm && matches!(f.0, "approvalMode" | "sandboxMode" | "permissionMode") {
                        continue;
                    }
                    let field_row = self.agent_option(i, f, opts.value(f), cx);
                    settings = settings.child(if resolved.overridden.contains(f.0) {
                        field_row.opacity(0.6)
                    } else {
                        field_row
                    });
                }
                card = card.child(settings);
            }
            let chips = crate::agent_options::quick_chips(agent);
            let parsed_tokens =
                crate::agent_options::tokenize_extra_args(&live_extra).unwrap_or_default();
            let mut extra_sec = section()
                .child(
                    row()
                        .justify_between()
                        .child(
                            row()
                                .gap(px(6.))
                                .child(tr_opt("extraArgsTitle"))
                                .child(
                                    div()
                                        .font_family(style::CODE)
                                        .text_size(px(11.))
                                        .text_color(t.tertiary)
                                        .child("extra_args"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(t.tertiary)
                                .child(tr_opt("extraArgsStackHint")),
                        ),
                );
            if let Some(inp) = &p.extra_input {
                if p.extra_input_index == Some(i) {
                    extra_sec = extra_sec.child(inp.clone());
                }
            }
            if !chips.is_empty() {
                let mut chip_row = row().flex_wrap().gap(px(6.));
                for ch in chips {
                    let active_chip =
                        crate::agent_options::token_seq_index(&parsed_tokens, ch.tokens).is_some();
                    let chip_text = ch
                        .label_key
                        .and_then(|k| opt_labels[k].as_str())
                        .unwrap_or(ch.label_literal);
                    let seq = ch.tokens;
                    chip_row = chip_row.child(
                        row()
                            .id(gpui::SharedString::from(format!("cli-chip-{}", ch.id)))
                            .h(px(23.))
                            .px(px(7.))
                            .gap(px(4.))
                            .rounded(px(ui::tokens::RADIUS_SEGMENT))
                            .border_1()
                            .border_color(if active_chip { t.accent } else { t.card_border })
                            .bg(if active_chip { t.active } else { t.panel })
                            .text_color(if active_chip { t.accent } else { t.muted })
                            .font_family(style::CODE)
                            .text_size(px(11.))
                            .cursor_pointer()
                            .hover(move |s| {
                                if active_chip {
                                    s
                                } else {
                                    s.bg(t.hover).text_color(t.text)
                                }
                            })
                            .child(format!("{} {chip_text}", if active_chip { "✓" } else { "+" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_agent_chip(i, seq, cx);
                            })),
                    );
                }
                extra_sec = extra_sec.child(chip_row);
            }
            for notice in &resolved.notices {
                let (fg, bg) = match notice.level {
                    crate::agent_options::NoticeLevel::Error => {
                        (t.remove, ui::mix_color(t.panel, t.remove, 0.12))
                    }
                    crate::agent_options::NoticeLevel::Warn => {
                        (t.yellow, ui::mix_color(t.panel, t.yellow, 0.12))
                    }
                    crate::agent_options::NoticeLevel::Info => {
                        (t.muted, ui::mix_color(t.panel, t.accent, 0.08))
                    }
                };
                extra_sec = extra_sec.child(
                    div()
                        .px(px(9.))
                        .py(px(6.))
                        .rounded(px(ui::tokens::RADIUS_CONTROL))
                        .bg(bg)
                        .text_color(fg)
                        .text_size(px(11.5))
                        .child(notice_text(notice)),
                );
            }
            card = card.child(extra_sec);
        }
        let expanded = p.show_commands || !r.installed;
        let mut commands = section();
        let updating = p.update.as_ref().is_some_and(|u| u.index == i);
        if r.installed {
            commands = commands.child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .id("cli-commands")
                            .cursor_pointer()
                            .text_color(t.muted)
                            .hover(move |s| s.text_color(t.text))
                            .child(symbol("sessions", 13.))
                            .child(label(
                                &pop[if expanded {
                                    "hideCommands"
                                } else {
                                    "showCommands"
                                }],
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.agent_panel.show_commands = !expanded;
                                cx.notify();
                            })),
                    )
                    .when(!updating, |d| d.child(self.update_controls(i, cx))),
            );
        }
        if expanded {
            if r.installed {
                let cmd = resolved.command_preview(r.command);
                commands = commands
                    .child(
                        row()
                            .justify_between()
                            .child(label(&pop["launchCommandLabel"]))
                            .child(
                                ui::button(
                                    t,
                                    "cli-toggle-breakdown",
                                    ui::ButtonVariant::Ghost,
                                    ui::ControlSize::Compact,
                                    tr_opt(if p.show_breakdown {
                                        "collapseBreakdown"
                                    } else {
                                        "expandBreakdown"
                                    }),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.agent_panel.show_breakdown =
                                        !this.agent_panel.show_breakdown;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(copy("cli-launch", cmd, self.t("copy")));
                if p.show_breakdown {
                    let mut tags = row().flex_wrap().gap(px(5.));
                    for tok in resolved.tokens_with_binary(r.command) {
                        let tag_color = match tok.source {
                            crate::agent_options::ArgSource::Binary => t.tertiary,
                            crate::agent_options::ArgSource::System => t.accent,
                            crate::agent_options::ArgSource::Permission => t.yellow,
                            crate::agent_options::ArgSource::Option => t.muted,
                            crate::agent_options::ArgSource::Extra => t.green,
                        };
                        tags = tags.child(
                            row()
                                .gap(px(4.))
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(ui::tokens::RADIUS_SEGMENT))
                                .border_1()
                                .border_color(t.card_border)
                                .bg(t.app)
                                .font_family(style::CODE)
                                .text_size(px(11.))
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(tag_color)
                                        .child(source_label(tok.source)),
                                )
                                .child(div().text_color(t.text).child(tok.text)),
                        );
                    }
                    commands = commands.child(tags);
                }
            }
            commands = commands
                .child(label(&a["installCommand"]))
                .child(copy(
                    "cli-install",
                    INSTALL[i].into(),
                    label(&a["copyInstallCommand"]),
                ))
                .child(
                    div()
                        .text_color(t.muted)
                        .child(label(&a["details"]["commandHint"])),
                );
        }
        card = card.child(commands);
        if r.installed && updating {
            card = card.child(self.update_controls(i, cx));
        }
        if let Some(e) = &r.error {
            card = card.child(div().text_color(t.remove).child(e.clone()));
        }
        card
    }
}
#[test]
fn upgrade_requires_a_newer_parseable_version() {
    let status = |a: &str, b: &str| version_status(&version(a), &version(b));
    assert_eq!(
        status("2.1.352 (Claude Code)", "2.1.353"),
        "updateAvailable"
    );
    assert_eq!(status("codex-cli 0.179.0", "v0.179.0"), "upToDate");
    assert_eq!(status("v1.2.0-rc.1", "1.2.0"), "updateAvailable");
    assert_eq!(status("1.10.0", "1.9.0"), "ahead");
    assert_eq!(status("unknown", "1.9.0"), "unknown");
    assert_eq!(status("1.1.1broken", "1.9.0"), "unknown");
}

#[test]
fn compact_versions() {
    assert_eq!(version("codex-cli 0.178.0"), "v0.178.0");
    assert_eq!(version("2.1.351 (Claude Code)"), "v2.1.351");
    assert_eq!(version("v1.0.0-beta.2"), "v1.0.0-beta.2");
}

impl Workbench {
    fn upgrade_strategies(&self, i: usize, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let a = &self.labels["prefs"]["agents"]["upgrade"];
        let mut menu = column().p_1().gap_0().text_size(px(12.));
        let Some(plan) = self
            .agent_panel
            .update
            .as_ref()
            .and_then(|u| u.plan.as_ref())
        else {
            return menu.child(self.update_controls(i, cx));
        };
        for (j, st) in plan.strategies.iter().enumerate() {
            let mut text = a["strategies"][&st.id]
                .as_str()
                .unwrap_or(&st.id)
                .to_owned();
            if st.matched {
                text.push_str(&format!(" · {}", label(&a["matched"])));
            }
            if !st.available {
                text.push_str(&format!(" · {}: {}", label(&a["unavailable"]), st.runner));
            }
            menu = menu.child(
                ui::menu_item(t, ("upgrade-choice", j))
                    .when(
                        self.agent_panel.update.as_ref().and_then(|u| u.choice) == Some(j),
                        |d| {
                            d.bg(t.active)
                                .text_color(t.accent)
                                .child(symbol("check", 13.))
                        },
                    )
                    .child(div().truncate().child(text))
                    .tooltip(tip(st.command_preview.clone(), t))
                    .when(!st.available, |d| d.cursor_default().text_color(t.tertiary))
                    .when(st.available, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(u) = this
                                .agent_panel
                                .update
                                .as_mut()
                                .filter(|u| u.index == i && u.status == "idle")
                            {
                                u.choice = Some(j);
                                this.tools.pref_menu = None;
                                this.agent_panel.details = Some(i);
                                this.sync_agent_detail_inputs(i, cx);
                                this.agent_panel.show_commands = false;
                                cx.notify();
                            }
                        }))
                    }),
            );
        }
        menu
    }

    fn update_controls(&self, i: usize, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let p = &self.agent_panel;
        let a = &self.labels["prefs"]["agents"]["upgrade"];
        let mut body = column().gap_2().flex_none();
        let Some(u) = p.update.as_ref().filter(|u| u.index == i) else {
            if p.update
                .as_ref()
                .is_some_and(|u| u.busy())
            {
                return body;
            }
            return body.child(
                row().child(
                    button(t, "agent-upgrade", label(&a["upgrade"]), false)
                        .when(p.pending == 0, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.prepare_update(i, UpgradeIntent::Install, cx)
                            }))
                        })
                        .when(p.pending != 0, |d| d.opacity(0.5)),
                ),
            );
        };
        if matches!(u.status, "loading" | "starting") {
            return body.child(
                row()
                    .gap_2()
                    .text_color(t.muted)
                    .child(ui::rotating_icon(
                        gpui::svg()
                            .data(include_bytes!("../voice/loading.svg").as_slice())
                            .size(px(12.))
                            .text_color(t.muted),
                    ))
                    .child(label(&a["loading"])),
            );
        }
        if u.status == "idle" {
            if let Some(plan) = &u.plan {
                if plan.confidence != "high" {
                    body = body.child(label(&a["lowConfidence"]));
                }
                let mut choices = div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .child(label(&a["chooseStrategy"]));
                for (j, st) in plan.strategies.iter().enumerate() {
                    if !st.available {
                        continue;
                    }
                    let title = a["strategies"][&st.id]
                        .as_str()
                        .unwrap_or(&st.id)
                        .to_string();
                    choices = choices.child(
                        segment(t, ("strategy", j), title, u.choice == Some(j))
                            .tooltip(tip(st.command_preview.clone(), t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(u) = this.agent_panel.update.as_mut() {
                                    u.choice = Some(j);
                                    cx.notify();
                                }
                            })),
                    );
                }
                body = body.child(choices);
                if let Some(st) = u.choice.and_then(|j| plan.strategies.get(j)) {
                    body = body.child(
                        div()
                            .font_family(style::CODE)
                            .child(st.command_preview.clone()),
                    );
                }
            }
        }
        let mut actions = row();
        if u.status != "idle" {
            actions = actions.child(label(&a["status"][u.status]));
        }
        if u.cancel.is_some() {
            actions = actions.child(
                button(t, "cancel-upgrade", label(&a["terminate"]), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        if let Some(u) = &this.agent_panel.update {
                            u.stop();
                            cx.notify();
                        }
                    },
                )),
            );
        } else {
            if u.choice.is_some() && u.status == "idle" && p.pending == 0 {
                actions = actions.child(
                    button(t, "start-upgrade", label(&a["start"]), true)
                        .on_click(cx.listener(move |this, _, _, cx| this.start_update(i, cx))),
                );
            }
            actions = actions.child(
                button(
                    t,
                    "close-upgrade",
                    label(&self.labels["common"]["close"]),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agent_panel.update = None;
                    this.tools.pref_menu = None;
                    cx.notify();
                })),
            );
        }
        body = body.child(actions);
        if !u.log.is_empty() {
            body = body.child(
                div()
                    .id("upgrade-log")
                    .max_h(px(128.))
                    .overflow_y_scroll()
                    .bg(t.panel)
                    .p_2()
                    .font_family(style::CODE)
                    .child(u.log.clone()),
            );
        }
        body
    }
}
