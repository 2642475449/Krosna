use super::*;
use crate::{
    model::{self, Agent},
    style::{self, THEMES},
};
impl Workbench {
    pub(super) fn settings_placeholder(&mut self, cx: &mut Context<Self>) {
        let text = self.labels["prefs"]["menu"]["searchPlaceholder"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.tools.fields[4].update(cx, |input, cx| {
            input.placeholder = text;
            cx.notify()
        });
    }
    pub(crate) fn update_theme(&mut self, cx: &mut Context<Self>) {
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
        self.changed(cx);
    }
    pub(super) fn settings_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let p = &self.project.preferences;
        let prefs = &self.labels["prefs"];
        let menu = &prefs["menu"];
        let appearance = &prefs["general"]["appearance"];
        let label = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let section = self.tools.prefs;
        let query = self.tools.fields[4].read(cx).text().trim().to_lowercase();
        let mut nav = column()
            .flex_none()
            .w(px(192.))
            .bg(t.app)
            .p_3()
            .gap_1()
            .child(
                row()
                    .gap_1()
                    .child(crate::shell::symbol("search", 14.))
                    .child(div().flex_1().min_w_0().child(self.tools.fields[4].clone())),
            );
        for (group, key, icon) in [
            ("basic", "general", "settings"),
            ("", "terminal", "sessions"),
            ("", "shortcuts", "file"),
            ("agentExtensions", "agents", "commands"),
            ("", "git", "git"),
            ("", "quickCommands", "run"),
            ("about", "about", "search"),
        ] {
            let text = label(&menu[key]);
            let keywords = match key {
                "general" => format!(
                    "{} {} {} {}",
                    self.t("themeName"),
                    self.t("languageName"),
                    self.t("hidden"),
                    self.t("wrap")
                ),
                "terminal" => self.t("fontSize"),
                "git" => format!(
                    "{} {} {}",
                    self.t("diff"),
                    self.t("sideBySide"),
                    self.t("unified")
                ),
                "agents" => self.t("defaultAgent"),
                _ => String::new(),
            };
            if !format!("{text} {keywords}").to_lowercase().contains(&query) {
                continue;
            }
            if !group.is_empty() && query.is_empty() {
                nav = nav.child(
                    div()
                        .mt_3()
                        .mb_1()
                        .pl_2()
                        .text_size(px(11.))
                        .text_color(t.muted)
                        .child(label(&menu["groups"][group])),
                );
            }
            nav = nav.child(
                row()
                    .id(key)
                    .cursor_pointer()
                    .h(px(34.))
                    .px_2()
                    .rounded_md()
                    .hover(move |d| d.bg(t.hover))
                    .when(section == key, |d| d.bg(t.active).text_color(t.accent))
                    .child(crate::shell::symbol(icon, 15.))
                    .child(text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if key == "quickCommands" {
                            this.action(Command::Commands, cx)
                        } else {
                            this.tools.prefs = key;
                            cx.notify()
                        }
                    })),
            );
        }
        let light = self.project.palette >= 2;
        let mut modes = row().bg(t.app).rounded_md().p_1();
        for (name, index) in [("light", 2), ("dark", 0)] {
            modes = modes.child(
                button(t, name, label(&appearance[name]), light == (index == 2)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.project.palette = index + this.project.palette % 2;
                        this.update_theme(cx)
                    }),
                ),
            );
        }
        let mut themes = row().gap_4();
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
                    .border_color(if selected { t.accent } else { t.card_border })
                    .bg(swatch.app)
                    .text_color(swatch.text)
                    .cursor_pointer()
                    .hover(move |s| s.border_color(t.accent))
                    .child(
                        column()
                            .p_3()
                            .gap_1()
                            .child(row().text_size(px(11.)).child("●  ●  ●    Krosna"))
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
                                            .child(div().p_2().child(self.t("workspace")))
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
                            .when(selected, |d| d.bg(swatch.active))
                            .child(label(&prefs["theme"][key]["label"]))
                            .child(row().text_color(swatch.accent).child(if selected {
                                "●  ●  ✓"
                            } else {
                                "●  ●"
                            })),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.project.palette = i;
                        this.update_theme(cx)
                    })),
            );
        }
        let mut languages = row();
        for (i, name) in ["日本語", "简体中文", "English"].into_iter().enumerate() {
            languages = languages.child(
                button(t, ("locale", i), name, self.project.language == i).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.project.language = i;
                        this.update_theme(cx);
                    },
                )),
            );
        }
        let mut fonts = row();
        for delta in [-1i8, 1] {
            if delta == 1 {
                fonts = fonts.child(p.font_size.to_string());
            }
            fonts = fonts.child(
                button(
                    t,
                    if delta < 0 { "minus" } else { "plus" },
                    if delta < 0 { "−" } else { "+" },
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
        let mut controls = column()
            .gap_4()
            .child(
                row()
                    .justify_between()
                    .child(heading(label(&appearance["mode.label"])))
                    .child(modes),
            )
            .child(themes)
            .child(
                row()
                    .justify_between()
                    .border_t_1()
                    .border_color(t.card_border)
                    .py_5()
                    .child(heading(self.t("languageName")))
                    .child(languages),
            );
        for (key, enabled) in [("hidden", p.hidden), ("wrap", p.wrap)] {
            controls = controls.child(
                row()
                    .py_3()
                    .border_t_1()
                    .border_color(t.card_border)
                    .justify_between()
                    .child(self.t(key))
                    .child(
                        row()
                            .id(key)
                            .w(px(44.))
                            .h(px(22.))
                            .px(px(2.))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if enabled { t.accent } else { t.muted })
                            .when(enabled, |d| d.justify_end())
                            .tooltip(crate::shell::tip(
                                self.t(if enabled { "on" } else { "off" }),
                                t,
                            ))
                            .child(div().size(px(18.)).rounded_full().bg(t.panel))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if key == "hidden" {
                                    this.project.preferences.hidden = !enabled;
                                    this.navigate(this.project.dir.clone(), cx);
                                } else {
                                    this.project.preferences.wrap = !enabled;
                                }
                                this.changed(cx);
                            })),
                    ),
            );
        }
        let mut agents = div().flex().flex_wrap().gap_2();
        for agent in Agent::ALL {
            agents = agents.child(
                button(t, agent.name(), agent.name(), agent == p.agent).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.project.preferences.agent = agent;
                        this.changed(cx);
                    },
                )),
            );
        }
        let mut shortcuts = card(t).flex_1().child(heading(self.t("shortcuts")));
        for (cmd, key, _, _) in COMMANDS {
            shortcuts = shortcuts.child(
                row()
                    .justify_between()
                    .child(self.t(key))
                    .child(div().text_color(t.muted).child(cmd.info().1)),
            );
        }
        let content =
            match section {
                "git" => {
                    let mut modes = row();
                    for (key, split) in [("sideBySide", true), ("unified", false)] {
                        modes = modes.child(
                            button(t, key, self.t(key), split != p.unified_diff).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.tools.split = split;
                                    this.project.preferences.unified_diff = !split;
                                    this.tools.hunk = 0;
                                    this.tools.diff_scroll = gpui::ScrollHandle::new();
                                    this.changed(cx)
                                }),
                            ),
                        );
                    }
                    column()
                        .gap_4()
                        .child(
                            row()
                                .justify_between()
                                .child(heading(self.t("diff")))
                                .child(modes),
                        )
                        .child(div().text_color(t.muted).child(self.t("projectScope")))
                }
                "terminal" => row()
                    .justify_between()
                    .child(self.t("fontSize"))
                    .child(fonts),
                "agents" => column()
                    .gap_4()
                    .child(heading(self.t("defaultAgent")))
                    .child(agents)
                    .child(div().text_color(t.muted).child(self.t("projectScope")))
                    .child(button(t, "launch", self.t("newTerminal"), false).on_click(
                        cx.listener(|this, _, _, cx| this.action(Command::NewTerminal, cx)),
                    )),
                "shortcuts" => shortcuts,
                "about" => column()
                    .gap_3()
                    .child(format!("Krosna   v{}", env!("CARGO_PKG_VERSION")))
                    .child("GPUI"),
                _ => controls,
            };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(nav.id("prefs-nav").overflow_y_scroll())
            .child(
                div()
                    .id(section)
                    .flex_1()
                    .min_w_0()
                    .overflow_scroll()
                    .child(
                        div().flex().justify_center().p_8().child(
                            column()
                                .w_full()
                                .max_w(px(920.))
                                .min_w(px(480.))
                                .gap_5()
                                .child(
                                    div()
                                        .pb_5()
                                        .border_b_1()
                                        .border_color(t.card_border)
                                        .child(heading(label(&menu[section]))),
                                )
                                .child(content),
                        ),
                    ),
            )
    }
    pub(crate) fn run_prompt(&self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        if text.trim().is_empty() || text.contains(['\r', '\n', '\0']) {
            return;
        }
        let epoch = self.epoch;
        let cwd = self.project.root.clone();
        let answer = w.prompt(
            gpui::PromptLevel::Warning,
            &self.t("run"),
            Some(&format!("PowerShell · {}\n{text}", cwd.display())),
            &[self.t("cancel").as_str(), self.t("run").as_str()],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(1) {
                let _ = this.update(cx, |this, cx| {
                    if epoch != this.epoch {
                        return;
                    }
                    this.tools.page = None;
                    let id = this.dock_start(1, cx);
                    if let Some(term) = this.terminal(id) {
                        term.update(cx, |term, cx| term.submit(text, cx));
                    }
                    this.changed(cx);
                });
            }
        })
        .detach();
    }
    pub(super) fn commands_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let input = &self.tools.fields[3];
        let text = input.read(cx).text();
        let query = text.trim().to_lowercase();
        let mut actions = column().id("actions").flex_1().overflow_y_scroll().gap_1();
        for (cmd, key, _, _) in COMMANDS {
            let name = self.t(key);
            if !format!("{} {} {}", key, name, cmd.info().1)
                .to_lowercase()
                .contains(&query)
            {
                continue;
            }
            actions = actions.child(
                row()
                    .id(format!("action-{key}"))
                    .px_2()
                    .h(px(34.))
                    .rounded_md()
                    .cursor_pointer()
                    .justify_between()
                    .hover(move |s| s.bg(t.hover))
                    .child(name)
                    .child(div().text_color(t.muted).child(cmd.info().1))
                    .on_click(cx.listener(move |this, _, _, cx| this.action(cmd, cx))),
            );
        }
        let mut saved = column()
            .id("commands-list")
            .flex_1()
            .gap_1()
            .overflow_y_scroll();
        for (i, command) in self.project.preferences.commands.iter().enumerate() {
            let value = command.clone();
            saved = saved.child(
                row()
                    .h(px(36.))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .id(("load", i))
                            .cursor_pointer()
                            .hover(move |d| d.bg(t.hover))
                            .child(command.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.fields[3].update(cx, |field, cx| field.set(&value, cx))
                            })),
                    )
                    .child(button(t, ("remove", i), self.t("remove"), false).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if i < this.project.preferences.commands.len() {
                                this.project.preferences.commands.remove(i);
                                this.changed(cx);
                            }
                        }),
                    )),
            );
        }
        let save = !query.is_empty() && !self.project.preferences.commands.contains(&text);
        column()
            .flex_1()
            .gap_3()
            .child(heading(self.t("commandHint")))
            .child(input.clone())
            .child(
                row()
                    .child(button(t, "run", self.t("run"), false).on_click(
                        cx.listener(move |this, _, w, cx| this.run_prompt(text.clone(), w, cx)),
                    ))
                    .child(
                        button(t, "save", self.t("save"), save)
                            .when(!save, |d| d.opacity(0.5))
                            .when(save, |d| {
                                d.on_click(cx.listener(|this, _, _, cx| {
                                    let text = this.tools.fields[3].read(cx).text();
                                    if !text.trim().is_empty()
                                        && !this.project.preferences.commands.contains(&text)
                                    {
                                        this.project.preferences.commands.push(text);
                                        this.changed(cx);
                                    }
                                }))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        card(t)
                            .flex_1()
                            .child(heading(self.t("filter")))
                            .child(actions),
                    )
                    .child(
                        card(t)
                            .flex_1()
                            .child(heading(self.t("saved")))
                            .child(saved),
                    ),
            )
    }

    pub(crate) fn search_now(&mut self, cx: &mut Context<Self>) {
        self.tools.cancel.store(true, Ordering::Relaxed);
        self.tools.cancel = Default::default();
        let cancel = self.tools.cancel.clone();
        let root = self.project.root.clone();
        let query = self.tools.fields[2].read(cx).text();
        let opts = self.tools.options;
        let hidden = self.project.preferences.hidden;
        self.tools.hit = None;
        self.tools.preview.clear();
        self.tools.search_message.clear();
        self.tools.results = Default::default();
        self.tools.searching = true;
        let token = cancel.clone();
        let task =
            cx.background_spawn(async move { search::scan(&root, &query, opts, hidden, &token) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                this.tools.searching = false;
                match result {
                    Ok(results) => {
                        this.tools.results = results;
                        if !this.tools.results.hits.is_empty() {
                            this.select_hit(0, cx);
                        }
                    }
                    Err(e) => this.tools.search_message = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn select_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.tools.results.hits.get(index).cloned() else {
            return;
        };
        let cancel = self.tools.cancel.clone();
        self.tools.hit = Some(index);
        self.tools.preview = self.t("loading");
        let root = self.project.root.clone();
        let task = cx.background_spawn(async move {
            let path = model::inside(&root, &hit.path)?;
            model::read(&path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if cancel.load(Ordering::Relaxed) || this.tools.hit != Some(index) {
                    return;
                }
                this.tools.preview = match result {
                    Ok(model::Preview::Text(text)) => text
                        .lines()
                        .enumerate()
                        .skip(hit.line.saturating_sub(6))
                        .take(80)
                        .map(|(i, line)| {
                            format!(
                                "{} {:4}   {}\n",
                                if i + 1 == hit.line { "›" } else { " " },
                                i + 1,
                                line.chars().take(800).collect::<String>()
                            )
                        })
                        .collect(),
                    Ok(_) => this.t("unsupported"),
                    Err(e) => e.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn search_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let s = &self.tools;
        let mut options = row().child(
            button(t, "searchNow", self.t("search"), true)
                .on_click(cx.listener(|this, _, _, cx| this.search_now(cx))),
        );
        for (key, enabled) in [
            ("content", !s.options.filenames),
            ("filenames", s.options.filenames),
            ("sensitive", s.options.sensitive),
            ("regex", s.options.regex),
        ] {
            options = options.child(button(t, key, self.t(key), enabled).on_click(cx.listener(
                move |this, _, _, cx| {
                    let opts = &mut this.tools.options;
                    match key {
                        "sensitive" => opts.sensitive = !enabled,
                        "regex" => opts.regex = !enabled,
                        _ => opts.filenames = key == "filenames",
                    }
                    this.search_now(cx);
                },
            )));
        }
        let mut results = column().id("hits").flex_1().overflow_y_scroll().gap_1();
        for (index, hit) in s.results.hits.iter().enumerate() {
            let label = hit
                .path
                .strip_prefix(&self.project.root)
                .unwrap_or(&hit.path)
                .display()
                .to_string();
            results = results.child(
                column()
                    .flex_none()
                    .id(("hit", index))
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |d| d.bg(t.hover))
                    .when(s.hit == Some(index), |d| d.bg(t.hover))
                    .child(div().truncate().child(if hit.line == 0 {
                        label
                    } else {
                        format!("{label}:{}", hit.line)
                    }))
                    .when(hit.line > 0, |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_color(t.muted)
                                .child(hit.excerpt.clone()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.select_hit(index, cx))),
            );
        }
        let mut right = card(t).flex_1();
        if let Some(hit) = s.hit.and_then(|i| s.results.hits.get(i)) {
            let path = hit.path.clone();
            let file = path.clone();
            let edit = path.clone();
            let line = hit.line;
            right = right
                .child(
                    row()
                        .child(
                            div().flex_1().truncate().child(
                                path.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            ),
                        )
                        .child(
                            button(t, "reveal", self.t("folder"), false)
                                .on_click(move |_, _, cx| cx.reveal_path(&file)),
                        )
                        .child(button(t, "edit-hit", self.t("editFile"), false).on_click(
                            cx.listener(move |this, _, w, cx| this.edit(edit.clone(), line, w, cx)),
                        ))
                        .child(
                            button(t, "open", self.t("open"), false).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.tools.page = None;
                                    this.file(path.clone(), cx);
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .id(("excerpt", s.hit.unwrap_or_default()))
                        .flex_1()
                        .min_h_0()
                        .overflow_scroll()
                        .font_family(style::CODE)
                        .whitespace_nowrap()
                        .child(s.preview.clone()),
                );
        }
        let summary = if s.searching {
            self.t("loading")
        } else if !s.search_message.is_empty() {
            s.search_message.clone()
        } else {
            format!(
                "{} {}    {} {}    {}",
                s.results.hits.len(),
                self.t("matches"),
                self.t("skipped"),
                s.results.skipped,
                if s.results.limited {
                    self.t("limited")
                } else {
                    String::new()
                }
            )
        };
        column()
            .flex_1()
            .gap_3()
            .child(heading(self.t("searchHint")))
            .child(s.fields[2].clone())
            .child(options)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        card(t)
                            .w(gpui::relative(0.4))
                            .child(div().truncate().text_color(t.muted).child(summary))
                            .child(results),
                    )
                    .child(right),
            )
    }
}
