use super::*;
use crate::model::Session;

pub(crate) struct SessionAdmin {
    pub(crate) query: Entity<Input>,
    pub(crate) exclude: Entity<Input>,
    agent: Option<Agent>,
    scan: Option<gpui::Task<()>>,
    pub(crate) stats: String,
}
impl SessionAdmin {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Workbench>) -> Self {
        let query = cx.new(|cx| {
            let mut field = Input::new(theme, "", cx);
            field.search_icon = true;
            field
        });
        cx.observe(&query, |_, _, cx| cx.notify()).detach();
        Self {
            query,
            exclude: cx.new(|cx| Input::new(theme, "", cx)),
            agent: None,
            scan: None,
            stats: String::new(),
        }
    }
}
fn matches_archive(s: &Session, agent: Option<Agent>, q: &str) -> bool {
    s.archived
        && agent.is_none_or(|a| a == s.agent)
        && (s.label().to_lowercase().contains(q)
            || s.cwd.to_string_lossy().to_lowercase().contains(q))
}
impl Workbench {
    pub(crate) fn admin_text(&self, key: &str) -> String {
        label(&self.labels["prefs"]["sessionAdmin"][key])
    }
    fn delete_archives(&mut self, id: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let ids: std::collections::HashSet<_> = self
            .project
            .model
            .history_sessions()
            .filter(|s| s.archived && id.is_none_or(|i| s.id == i))
            .map(|s| s.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let title = self.admin_text("confirm");
        let detail = format!(
            "{} ({})",
            if id.is_none() {
                self.admin_text("clear")
            } else {
                self.t("delete")
            },
            ids.len()
        );
        let cancel = self.t("cancel");
        let delete = self.t("delete");
        let epoch = self.epoch;
        let _ = w;
        self.show_confirm(
            title,
            Some(detail),
            cancel,
            delete,
            crate::confirm::ConfirmTone::Danger,
            move |this, _, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.delete_history(&ids, cx);
                this.project.model.remove_archives(&ids);
                this.changed(cx);
            },
            cx,
        );
    }
    pub(super) fn archive_settings(&self, mut page: Div, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools.admin;
        let query = state.query.read(cx).text().trim().to_lowercase();
        let mut filters = row().flex_wrap().gap_1();
        for (i, kind) in [
            None,
            Some(Agent::Claude),
            Some(Agent::Codex),
            Some(Agent::Antigravity),
            Some(Agent::OpenCode),
            Some(Agent::Qoder),
            Some(Agent::Pi),
            Some(Agent::Grok),
        ]
        .into_iter()
        .enumerate()
        {
            filters = filters.child(
                button(
                    t,
                    ("archive-kind", i),
                    kind.map_or_else(|| self.admin_text("all"), |a| a.name().to_owned()),
                    state.agent == kind,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tools.admin.agent = kind;
                    cx.notify()
                })),
            );
        }
        page = page
            .child(item(
                t,
                self.admin_text("filter"),
                String::new(),
                button(t, "archive-clear", self.admin_text("clear"), false)
                    .on_click(cx.listener(|this, _, w, cx| this.delete_archives(None, w, cx))),
            ))
            .child(state.query.clone())
            .child(filters);
        let mut count = 0;
        for s in self
            .project
            .model
            .history_sessions()
            .rev()
            .filter(|s| matches_archive(s, state.agent, &query))
        {
            let id = s.id;
            count += 1;
            let mut stamp =
                chrono::DateTime::from_timestamp_millis(s.last_used.max(s.created_at) as i64)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
            if s.has_saved_memory() {
                stamp.push_str(&format!(" · {}", self.admin_text("memory")));
            }
            page = page.child(
                column()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(crate::shell::agent_icon(s.agent))
                            .child(div().flex_1().min_w_0().truncate().child(s.label()))
                            .child(
                                button(t, ("unarchive", id), self.t("restore"), false).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.chrome.docks.detach(id);
                                        this.chrome.docks.focus = None;
                                        this.project.model.resume(id);
                                        this.tools.page = None;
                                        this.changed(cx);
                                    }),
                                ),
                            )
                            .child(button(t, ("purge", id), self.t("delete"), false).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.delete_archives(Some(id), w, cx)
                                }),
                            )),
                    )
                    .child(
                        crate::ui::muted(t, format!("{} · {}", stamp, s.cwd.display())).truncate(),
                    ),
            );
        }
        page.when(count == 0, |d| {
            d.child(label(&self.labels["prefs"]["archived"]["noResults"]))
        })
    }
    pub(crate) fn start_index_scan(&mut self, apply: bool, cx: &mut Context<Self>) {
        let field = self.tools.admin.exclude.clone();
        let excludes = if apply {
            field.read(cx).text().trim().to_string()
        } else {
            self.project.preferences.search_excludes.clone()
        };
        if !apply {
            field.update(cx, |f, cx| f.set(&excludes, cx));
        }
        let root = self.project.root.clone();
        let hidden = self.project.preferences.hidden;
        let epoch = self.epoch;
        let files = self.admin_text("files");
        let task = cx.background_spawn(async move {
            let start = std::time::Instant::now();
            let walker = search::project_walker(&root, hidden, &excludes)?;
            let count = walker
                .flatten()
                .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
                .count();
            Ok::<_, String>((
                excludes,
                format!("{files} · {count} · {} ms", start.elapsed().as_millis()),
            ))
        });
        self.tools.admin.stats = self.admin_text("busy");
        self.tools.admin.scan = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                match result {
                    Ok((excludes, stats)) => {
                        this.tools.admin.stats = stats;
                        if apply && this.project.preferences.search_excludes != excludes {
                            this.project.preferences.search_excludes = excludes;
                            this.changed(cx);
                        }
                    }
                    Err(err) => this.tools.admin.stats = err,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    pub(super) fn index_settings(&self, cx: &Context<Self>) -> Div {
        column()
            .gap_2()
            .child(item(
                self.theme,
                self.admin_text("ignore"),
                ".gitignore · .git/ · node_modules/ · target/ · .pnpm-store/".into(),
                button(self.theme, "rescan", self.admin_text("scan"), false)
                    .on_click(cx.listener(|this, _, _, cx| this.start_index_scan(true, cx))),
            ))
            .child(self.tools.admin.exclude.clone())
            .child(self.tools.admin.stats.clone())
    }
}

#[test]
fn archive_search_checks_scope_path_and_label() {
    let mut model = crate::model::Model::default();
    let id = model.create_session(Agent::Codex, "Work/Repo".into());
    model.archive(id);
    let s = model.session(id).expect("archived");
    assert!(matches_archive(s, None, "repo"));
    assert!(matches_archive(
        s,
        Some(Agent::Codex),
        &s.label().to_lowercase()
    ));
    assert!(!matches_archive(s, Some(Agent::Claude), "repo"));
    model.resume(id);
    assert!(!matches_archive(
        model.session(id).expect("restored"),
        None,
        ""
    ));
}
