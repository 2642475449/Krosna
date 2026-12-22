use super::*;
use crate::ui::{self, ButtonVariant as Variant, ControlSize as Size};
use std::collections::BTreeSet;

const AGENTS: [Agent; 7] = [
    Agent::Claude,
    Agent::Codex,
    Agent::Antigravity,
    Agent::OpenCode,
    Agent::Qoder,
    Agent::Pi,
    Agent::Grok,
];

impl State {
    fn select_hooks(&mut self, agent: Agent, project: bool) {
        self.agent = Some(agent);
        self.project = project;
        self.event = None;
        self.expanded = [false; 2];
        self.collapsed_matches = [false; 2];
        self.detail = None;
        self.message.clear();
    }
}

impl Workbench {
    fn hook_events(&self, events: BTreeSet<String>, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let key = "hook-events";
        let open = self.tools.pref_menu == Some(key);
        let all = self.ext("allEvents");
        let current = &self.tools.ext.event;
        let control = select_trigger_box(t, open).w(px(176.)).child(
            self.preference_trigger(key, cx)
                .h(px(30.))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .child(current.clone().unwrap_or_else(|| all.clone())),
                )
                .child(crate::ui::select_arrow(open, 12.)),
        );
        if self.chrome.dropdown.key() != Some(key) {
            return control;
        }
        let mut list = select_dropdown(t, "hook-event-options", 240.).min_w(px(176.));
        for (i, event) in std::iter::once(None)
            .chain(events.into_iter().map(Some))
            .enumerate()
        {
            list = list.child(
                row()
                    .id(("hook-event", i))
                    .h(px(30.))
                    .px_3()
                    .cursor_pointer()
                    .hover(move |d| d.bg(t.hover))
                    .when(*current == event, |d| d.bg(t.active))
                    .child(event.clone().unwrap_or_else(|| all.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.ext.event = event.clone();
                        this.tools.ext.collapsed_matches = [false; 2];
                        this.tools.ext.detail = None;
                        this.tools.pref_menu = None;
                        cx.notify()
                    })),
            );
        }
        let target = gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(176.), px(36.)));
        control.child(gpui::deferred(
            gpui::anchored()
                .position_mode(gpui::AnchoredPositionMode::Local)
                .attach(target, gpui::Anchor::BottomLeft)
                .child(self.preference_dropdown(list, open, cx)),
        ))
    }

    pub(in crate::tools::settings) fn hooks_page(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools.ext;
        let prefs = &self.labels["prefs"];
        let h = &prefs["hooks"];
        let agent = state.agent.unwrap_or(Agent::Claude);
        let project = state.project;
        let query = self.tools.hook_filter.read(cx).text().trim().to_lowercase();
        let filtered = !query.is_empty() || state.event.is_some();
        let mut counts = [0usize; 2];
        let mut managed = 0;
        let mut events = BTreeSet::new();
        let mut groups = [Vec::new(), Vec::new()];
        let mut configs = Vec::new();
        for (i, s) in state.sources.iter().enumerate() {
            if s.agent != agent || !matches!(s.kind, Kind::Hook | Kind::Plugin) {
                continue;
            }
            counts[usize::from(s.user)] += s.entries.len();
            if s.user {
                managed += s.entries.iter().filter(|e| e.managed).count()
            }
            if s.user == project {
                continue;
            }
            if s.raw.is_some() || !s.error.is_empty() {
                configs.push((i, s))
            }
            for (j, e) in s.entries.iter().enumerate() {
                events.insert(e.name.clone());
                if hook_matches(e, &s.path, state.event.as_deref(), &query) {
                    groups[usize::from(!e.managed)].push((i, j, e));
                }
            }
        }
        let refresh = ui::button(
            t,
            "refresh-ext",
            Variant::Secondary,
            Size::Regular,
            row().child(symbol("reload", 14.)).child(if state.busy {
                self.ext("checking")
            } else {
                label(&prefs["fileAdmin"]["refresh"])
            }),
        )
        .on_click(cx.listener(|this, _, _, cx| this.scan_extensions(cx)));
        let mut page = column().gap_4().child(
            row()
                .justify_between()
                .child(ui::heading(section_title(&self.labels, "hooks")))
                .child(refresh),
        );
        let mut agents = row().flex_wrap().gap_1();
        for (i, a) in AGENTS.into_iter().enumerate() {
            let title = if a == Agent::Grok {
                label(&h["agents"]["grok"])
            } else {
                a.name().to_owned()
            };
            agents = agents.child(
                ui::button(
                    t,
                    ("hook-agent", i),
                    Variant::Ghost,
                    Size::Regular,
                    row()
                        .gap(px(6.))
                        .child(crate::shell::sized_agent_icon(a, 14.))
                        .child(title),
                )
                .text_size(px(12.))
                .px_2()
                .border_1()
                .border_color(t.panel)
                .when(a == agent, |d| {
                    d.bg(t.active).border_color(t.accent).text_color(t.text)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tools.ext.select_hooks(a, project);
                    cx.notify()
                })),
            );
        }
        let mut scopes = ui::row().mt_2().border_b_1().border_color(t.border);
        for (i, key) in ["workspaceShort", "userShort"].into_iter().enumerate() {
            let active = project == (i == 0);
            scopes = scopes.child(
                row()
                    .id(("hook-scope", i))
                    .h(px(40.))
                    .px_3()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if active { t.accent } else { t.panel })
                    .hover(move |d| d.bg(t.hover))
                    .child(label(&prefs["scope"][key]))
                    .child(
                        div()
                            .rounded(px(5.))
                            .px_1()
                            .text_size(px(10.))
                            .bg(t.hover)
                            .text_color(t.text)
                            .child(counts[i].to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.ext.select_hooks(agent, i == 0);
                        cx.notify()
                    })),
            );
        }
        page = page.child(agents).child(scopes);
        let success = label(&h["repairUserSuccess"]).replace("{{agent}}", agent.name());
        let repair = ui::button(
            t,
            "repair-hook",
            Variant::Primary,
            Size::Regular,
            label(&h["repairGlobalHook"]),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let msg = success.clone();
            this.extension_task(
                move |_| {
                    crate::agent_hooks::repair_agent_hook(agent)?;
                    Ok(msg)
                },
                cx,
            )
        }));
        let summary = label(&h["managedRegistrationSummary"])
            .replace("{{agent}}", agent.name())
            .replace("{{count}}", &managed.to_string());
        page = page.child(card(t).mt_2().bg(t.hover).text_color(t.text).child(item(
            t,
            summary,
            label(
                &h[if agent == Agent::Pi {
                    "piExtensionHint"
                } else {
                    "managedRegistrationHint"
                }],
            ),
            repair,
        )));
        if !state.message.is_empty() {
            page = page.child(state.message.clone())
        }
        for &(i, s) in &configs {
            if !s.error.is_empty() {
                page = page.child(div().text_color(t.remove).child(format!(
                    "{} · {}",
                    s.path.display(),
                    self.ext(&s.error)
                )))
            }
            if project
                && agent == Agent::Claude
                && s.path == self.project.root.join(".claude/settings.json")
            {
                let count = s
                    .entries
                    .iter()
                    .filter(|e| legacy_default(&e.name, &e.value))
                    .count();
                if count > 0 {
                    page = page.child(item(
                        t,
                        label(&h["workspaceDuplicateNotice"])
                            .replace("{{count}}", &count.to_string()),
                        String::new(),
                        button(t, "migrate-hooks", label(&h["migrateToGlobal"]), false).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.edit_ext(i, None, Operation::Migrate(count), w, cx)
                            }),
                        ),
                    ));
                }
            }
        }
        let total = counts[usize::from(!project)];
        let matched = groups.iter().map(Vec::len).sum::<usize>();
        let summary = if filtered {
            label(&h["matchingRegistrations"])
                .replace("{{count}}", &matched.to_string())
                .replace("{{total}}", &total.to_string())
        } else {
            label(&h["registrationOverview"])
                .replace("{{count}}", &total.to_string())
                .replace("{{events}}", &events.len().to_string())
                .replace(
                    "{{sources}}",
                    &groups.iter().filter(|g| !g.is_empty()).count().to_string(),
                )
        };
        page = page.child(
            row()
                .gap_3()
                .mt_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.tools.hook_filter.clone()),
                )
                .child(self.hook_events(events, cx)),
        );
        if matched == 0 {
            let key = if filtered {
                "emptyFiltered"
            } else if project {
                "emptyWorkspace"
            } else {
                "emptyInitial"
            };
            page = page.child(ui::muted(
                t,
                if state.busy {
                    self.ext("checking")
                } else {
                    label(&h[key])
                },
            ));
        } else {
            page = page.child(ui::muted(t, summary))
        }
        for (index, entries) in groups.into_iter().enumerate() {
            if entries.is_empty() {
                continue;
            }
            let open = if filtered {
                !state.collapsed_matches[index]
            } else {
                state.expanded[index]
            };
            let mut group = card(t).p_0().gap_0().flex_none().child(
                row()
                    .id(("hook-source", index))
                    .h(px(44.))
                    .px_4()
                    .gap_3()
                    .cursor_pointer()
                    .rounded(px(8.))
                    .hover(move |d| d.bg(t.hover))
                    .child(symbol(if open { "down" } else { "right" }, 12.))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(label(
                        &h["sources"][if index == 0 { "krosna" } else { "other" }],
                    )))
                    .child(ui::muted(
                        t,
                        label(&h["registrationCount"])
                            .replace("{{count}}", &entries.len().to_string()),
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if filtered {
                            this.tools.ext.collapsed_matches[index] = open;
                        } else {
                            this.tools.ext.expanded[index] = !open;
                        }
                        this.tools.ext.detail = None;
                        cx.notify()
                    })),
            );
            if open {
                group = group.child(
                    ui::muted(
                        t,
                        label(
                            &h[if index == 0 {
                                "managedSourceHint"
                            } else {
                                "inferredSourceHint"
                            }],
                        ),
                    )
                    .px_4()
                    .pb_3(),
                );
                for (i, j, e) in entries {
                    let id = i * 100000 + j;
                    let expanded = state.detail == Some((i, j));
                    let matcher = e.value["matcher"]
                        .as_str()
                        .filter(|m| !m.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| label(&h["matchAll"]));
                    let mut title = e.name.clone();
                    if e.value["enabled"] == false || e.value["disabled"] == true {
                        title.push_str(&format!(" · {}", label(&h["registrationDisabled"])))
                    }
                    group = group.child(
                        row()
                            .id(("hook-detail", id))
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .hover(move |d| d.bg(t.hover))
                            .child(div().flex_1().child(title).child(ui::muted(
                                t,
                                format!("{} · {}", label(&h["matcher"]), matcher),
                            )))
                            .child(ui::muted(t, label(&h["viewDetails"])))
                            .child(symbol(if expanded { "down" } else { "right" }, 12.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.ext.detail = (!expanded).then_some((i, j));
                                cx.notify()
                            })),
                    );
                    if expanded {
                        let source = &state.sources[i];
                        let mut detail = column()
                            .px_4()
                            .pb_3()
                            .gap_2()
                            .child(ui::muted(t, label(&h["configFile"])))
                            .child(source.path.display().to_string());
                        if source.kind == Kind::Hook {
                            let command = e.value["command"]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| e.value.to_string());
                            detail = detail
                                .child(ui::muted(t, label(&h["command"])))
                                .child(div().font_family(crate::style::CODE).child(command))
                                .child(ui::muted(
                                    t,
                                    format!(
                                        "{} · {}",
                                        label(&h["timeout"]),
                                        e.value
                                            .get("timeout")
                                            .map(Value::to_string)
                                            .unwrap_or_else(|| label(&h["notSet"]))
                                    ),
                                ));
                        }
                        let entry = e.clone();
                        group = group.child(
                            detail.child(
                                row().justify_end().child(
                                    ui::button(
                                        t,
                                        ("delete-hook", id),
                                        Variant::Danger,
                                        Size::Compact,
                                        label(&h["deleteHook"]),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, w, cx| {
                                            this.edit_ext(
                                                i,
                                                Some(entry.clone()),
                                                Operation::Delete,
                                                w,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                            ),
                        );
                    }
                }
            }
            page = page.child(group);
        }
        let mut footer = row()
            .flex_wrap()
            .justify_end()
            .border_t_1()
            .border_color(t.border)
            .pt_3();
        // 空的本地覆盖文件不额外占据入口，仍保留主配置和有注册的文件。
        configs.retain(|(_, s)| {
            s.raw.is_some()
                && (!s.path.ends_with("settings.local.json")
                    || !s.entries.is_empty()
                    || !s.error.is_empty())
        });
        let multiple = configs.len() > 1;
        for (i, s) in configs {
            let path = s.path.clone();
            let mut title = label(&h["openConfigFile"]);
            if multiple {
                title.push_str(&format!(
                    " · {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
            }
            footer = footer.child(
                ui::button(
                    t,
                    ("open-ext", i),
                    Variant::Ghost,
                    Size::Compact,
                    row().child(symbol("files", 14.)).child(title),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.open_extension_file(&path, cx))),
            );
        }
        page.child(footer)
    }
}

#[test]
fn switching_hook_scope_clears_details_and_event() {
    let mut state = State {
        event: Some("Stop".into()),
        detail: Some((0, 1)),
        expanded: [true, true],
        collapsed_matches: [true, true],
        ..Default::default()
    };
    state.select_hooks(Agent::Claude, true);
    assert_eq!(state.agent, Some(Agent::Claude));
    assert!(state.project && state.event.is_none() && state.detail.is_none());
    assert_eq!(state.expanded, [false; 2]);
    assert_eq!(state.collapsed_matches, [false; 2]);
}
