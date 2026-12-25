use super::*;
use crate::database::archives::{Catalog, Entry};
use crate::model::Session;
use std::path::PathBuf;

#[derive(Default)]
struct Browser {
    all: bool,
    project: Option<PathBuf>,
    catalog: Catalog,
    loading: Option<gpui::Task<()>>,
    cancel: Option<ArchiveScan>,
    error: Option<String>,
    page: usize,
    order: usize,
}
const PAGE_SIZE: usize = 20;
struct ArchiveScan(Arc<AtomicBool>);
impl Drop for ArchiveScan {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct SessionAdmin {
    pub(crate) query: Entity<Input>,
    pub(crate) exclude: Entity<Input>,
    agent: Option<Agent>,
    browser: Browser,
    scan: Option<gpui::Task<()>>,
    pub(crate) stats: String,
}
impl SessionAdmin {
    pub(crate) fn release_archives(&mut self) {
        if self.browser.all {
            self.browser = Browser::default();
        }
    }
    pub(crate) fn new(theme: Theme, cx: &mut Context<Workbench>) -> Self {
        let query = cx.new(|cx| {
            let mut field = Input::new(theme, "", cx);
            field.search_icon = true;
            field
        });
        cx.observe(&query, |this, _, cx| {
            this.tools.admin.browser.page = 0;
            cx.notify()
        })
        .detach();
        Self {
            query,
            exclude: cx.new(|cx| Input::new(theme, "", cx)),
            agent: None,
            browser: Default::default(),
            scan: None,
            stats: String::new(),
        }
    }
}
fn matches_archive(s: &Session, agent: Option<Agent>, q: &str) -> bool {
    s.archived
        && agent.is_none_or(|a| a == s.agent)
        && (q.is_empty()
            || s.label().to_lowercase().contains(q)
            || s.cwd.to_string_lossy().to_lowercase().contains(q))
}
impl Workbench {
    pub(crate) fn admin_text(&self, key: &str) -> String {
        label(&self.labels["prefs"]["sessionAdmin"][key])
    }
    fn delete_archives(&mut self, id: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let affected: Vec<_> = self
            .project
            .model
            .history_sessions()
            .filter(|s| s.archived && id.is_none_or(|i| s.id == i))
            .map(|s| Entry::from(s).identity)
            .collect();
        if affected.is_empty() {
            return;
        }
        let title = self.admin_text("confirm");
        let detail = format!(
            "{}\n{} ({})",
            self.project.root.display(),
            id.and_then(|id| self.project.model.session(id))
                .map(Session::label)
                .unwrap_or_else(|| self.t("archiveClearLocal")),
            affected.len()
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
                let ids: std::collections::HashSet<_> = affected.iter().map(|a| a.id).collect();
                let matching = this
                    .project
                    .model
                    .history_sessions()
                    .filter(|s| s.archived && ids.contains(&s.id));
                if !matching.map(|s| Entry::from(s).identity).eq(affected) {
                    this.toast(crate::ui::Toast::Warning, this.t("archiveStale"), cx);
                    return;
                }
                this.delete_history(&ids, cx);
                this.project.model.remove_archives(&ids);
                this.changed(cx);
            },
            cx,
        );
    }
    pub(crate) fn browse_archives(&mut self, all: bool, cx: &mut Context<Self>) {
        let state = &mut self.tools.admin.browser;
        *state = Browser {
            all,
            order: state.order,
            ..Default::default()
        };
        cx.notify();
        if !all {
            return;
        }
        let Some(path) = self.database.archive_file() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        state.cancel = Some(ArchiveScan(cancel.clone()));
        let scan = cx.background_spawn(async move { Catalog::scan(&path, &cancel) });
        state.loading = Some(cx.spawn(async move |this, cx| {
            let result = scan.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.tools.admin.browser;
                state.loading = None;
                state.cancel = None;
                match result {
                    Ok(catalog) => state.catalog = catalog,
                    Err(e) => state.error = Some(e),
                }
                cx.notify();
            });
        }));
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
                    this.tools.admin.browser.page = 0;
                    cx.notify()
                })),
            );
        }
        let b = &state.browser;
        let text = |k: &str| label(&self.labels["prefs"]["archived"][k]);
        let mut scope = row()
            .flex_wrap()
            .gap_1()
            .child(
                button(t, "archive-current", self.t("archiveCurrent"), !b.all)
                    .on_click(cx.listener(|this, _, _, cx| this.browse_archives(false, cx))),
            )
            .child(
                button(
                    t,
                    "archive-global",
                    text("allProjects"),
                    b.all && b.project.is_none(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.browse_archives(true, cx))),
            );
        if b.all {
            if let Some(root) = &b.project {
                scope = scope.child(div().truncate().child(root.display().to_string()));
            }
            if b.loading.is_some() {
                scope = scope.child(crate::ui::muted(t, self.t("loading")));
            } else {
                scope = scope.child(
                    button(t, "archive-refresh", self.t("archiveRefresh"), false)
                        .on_click(cx.listener(|this, _, _, cx| this.browse_archives(true, cx))),
                );
            }
        } else if query.is_empty()
            && state.agent.is_none()
            && self.project.model.history_sessions().any(|s| s.archived)
        {
            scope = scope.child(
                button(t, "archive-clear", self.t("archiveClearLocal"), false)
                    .on_click(cx.listener(|this, _, w, cx| this.delete_archives(None, w, cx))),
            );
        }
        let mut sort = row()
            .flex_wrap()
            .gap_1()
            .child(crate::ui::muted(t, text("sortWithinProject")));
        for (i, k) in ["sortRecent", "sortOldest", "sortName"]
            .into_iter()
            .enumerate()
        {
            sort = sort.child(
                button(t, ("archive-order", i), text(k), b.order == i).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let b = &mut this.tools.admin.browser;
                        b.order = i;
                        b.page = 0;
                        cx.notify();
                    },
                )),
            );
        }
        page = page
            .child(scope)
            .child(crate::ui::muted(t, self.t("archiveQuery")))
            .child(state.query.clone())
            .child(filters)
            .child(sort);
        if let Some(e) = &b.error {
            page = page.child(crate::ui::muted(t, e.clone()));
        }
        if b.catalog.skipped > 0 {
            page = page.child(crate::ui::muted(t, self.t("archiveSkipped")));
        }
        // 已打开的工作台优先，包含尚未写入 SQLite 的变更。
        let live = |p: &crate::Project| {
            (
                p.root.clone(),
                p.model
                    .history_sessions()
                    .filter(|s| matches_archive(s, state.agent, ""))
                    .map(Entry::from)
                    .collect::<Vec<_>>(),
            )
        };
        let mut current = vec![live(&self.project)];
        if b.all {
            for peer in self.other_workbenches(cx) {
                current.push(live(&peer.read(cx).project));
            }
        }
        let mut groups = current.iter().collect::<Vec<_>>();
        if b.all {
            groups.extend(
                b.catalog
                    .projects
                    .iter()
                    .filter(|(path, _)| !current.iter().any(|(p, _)| p == path)),
            );
        }
        groups.sort_by(|a, b| {
            (a.0 != self.project.root, &a.0).cmp(&(b.0 != self.project.root, &b.0))
        });
        let mut rows = Vec::new();
        for (root, entries) in groups {
            if b.project.as_ref().is_some_and(|p| p != root) {
                continue;
            }
            let project_match =
                query.is_empty() || root.to_string_lossy().to_lowercase().contains(&query);
            let mut items = entries
                .iter()
                .filter(|s| {
                    state.agent.is_none_or(|a| a == s.identity.agent)
                        && (project_match
                            || s.name.to_lowercase().contains(&query)
                            || s.cwd.to_string_lossy().to_lowercase().contains(&query))
                })
                .collect::<Vec<_>>();
            items.sort_by_cached_key(|s| {
                let at = s.identity.archived_at;
                (
                    if b.order == 2 {
                        s.name.to_lowercase()
                    } else {
                        String::new()
                    },
                    at.is_none(),
                    if b.order == 1 {
                        at.unwrap_or_default()
                    } else {
                        u64::MAX - at.unwrap_or_default()
                    },
                    std::cmp::Reverse(s.identity.id),
                )
            });
            rows.extend(items.into_iter().map(|s| (root, s)));
        }
        let pages = rows.len().div_ceil(PAGE_SIZE);
        let pos = b.page.min(pages.saturating_sub(1));
        let mut nav = row().gap_2().child(crate::ui::muted(
            t,
            text("sessionCount").replace("{{count}}", &rows.len().to_string()),
        ));
        if pages > 1 {
            nav = nav.child(format!("{} / {}", pos + 1, pages));
            for (k, next) in [
                ("archivePrev", pos.checked_sub(1)),
                ("archiveNext", (pos + 1 < pages).then_some(pos + 1)),
            ] {
                if let Some(next) = next {
                    nav = nav.child(button(t, k, self.t(k), false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.tools.admin.browser.page = next;
                            cx.notify();
                        },
                    )));
                }
            }
        }
        page = page.child(nav);
        let mut last = None;
        for (i, (root, s)) in rows
            .into_iter()
            .enumerate()
            .skip(pos * PAGE_SIZE)
            .take(PAGE_SIZE)
        {
            if last != Some(root) {
                last = Some(root);
                let path = root.clone();
                let mut head = row().gap_2().child(
                    div()
                        .id(("archive-path", i))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(path.display().to_string())
                        .tooltip(crate::shell::tip(path.display().to_string(), t)),
                );
                if b.all && b.project.is_none() {
                    head = head.child(
                        button(t, ("archive-scope", i), self.t("archiveOnly"), false).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let b = &mut this.tools.admin.browser;
                                b.project = Some(path.clone());
                                b.page = 0;
                                cx.notify();
                            }),
                        ),
                    );
                }
                page = page.child(head);
            }
            let record = s.identity.clone();
            let id = record.id;
            let mut stamp = record
                .archived_at
                .and_then(|at| chrono::DateTime::from_timestamp_millis(at as i64))
                .map(|d| {
                    d.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_else(|| text("unknownTime"));
            if s.memory {
                stamp.push_str(&format!(" · {}", self.admin_text("memory")));
            }
            let path = root.clone();
            page = page.child(
                column()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .child(crate::shell::agent_icon(record.agent))
                            .child(div().flex_1().min_w_0().truncate().child(s.name.clone()))
                            .child(
                                button(t, ("unarchive", i), self.t("restore"), false).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.restore_archive(path.clone(), record.clone(), cx);
                                    }),
                                ),
                            )
                            .when(!b.all, |row| {
                                row.child(
                                    button(t, ("purge", i), self.t("delete"), false).on_click(
                                        cx.listener(move |this, _, w, cx| {
                                            this.delete_archives(Some(id), w, cx)
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(
                        crate::ui::muted(t, format!("{} · {}", stamp, s.cwd.display())).truncate(),
                    ),
            );
        }
        page.when(pages == 0 && b.loading.is_none(), |d| {
            d.child(text("noResults"))
        })
    }
    #[allow(dead_code)]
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
    #[allow(dead_code)]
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

#[test]
#[ignore = "requires a Windows desktop"]
fn archive_browser_across_windows() {
    use crate::{Database, Project};
    use std::{rc::Rc, time::Duration};
    let temp = tempfile::tempdir().expect("dir");
    let base = dunce::canonicalize(temp.path()).expect("base");
    let db = Rc::new(
        Database::connect(rusqlite::Connection::open(base.join("archives.db")).expect("sqlite"))
            .expect("db"),
    );
    let a = base.join("left/repo");
    let b = base.join("right/repo");
    let c = base.join("third/repo");
    for path in [&a, &b, &c] {
        std::fs::create_dir_all(path).expect("project");
        let mut p = Project::new(path.clone());
        for _ in 0..8 {
            let id = p.model.create_session(Agent::Claude, path.clone());
            assert!(p.model.archive(id));
        }
        db.save(&mut p).expect("project");
    }
    gpui_platform::application().run(move |cx| {
        let first_root = a.clone();
        let window = cx.open_window(gpui::WindowOptions::default(), move |w, cx| {
            cx.new(|cx| {
                let mut this = Workbench::new(first_root, db, w, cx);
                this.open_page(Command::Settings, cx);
                this.select_settings_section("archived", cx);
                this.browse_archives(true, cx);
                this
            })
        });
        cx.spawn(async move |cx| {
            let first = window.await.expect("window");
            for _ in 0..100 {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if first
                    .update(cx, |this, _, _| this.tools.admin.browser.loading.is_none())
                    .expect("query")
                {
                    break;
                }
            }
            let (other, third) = first
                .update(cx, |this, _, cx| {
                    let list = &this.tools.admin.browser.catalog.projects;
                    assert_eq!(list.len(), 3);
                    assert_eq!(list.iter().map(|(_, s)| s.len()).sum::<usize>(), 24);
                    let keys = |root: &PathBuf| {
                        list.iter()
                            .find(|(p, _)| p == root)
                            .expect("project")
                            .1
                            .iter()
                            .map(|s| s.identity.clone())
                            .collect::<Vec<_>>()
                    };
                    let other = keys(&b);
                    let third = keys(&c);
                    assert_eq!(keys(&a)[0].id, other[0].id);
                    this.tools.admin.browser.page = 1;
                    cx.notify();
                    (other, third)
                })
                .expect("loaded");
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            first
                .update(cx, |this, _, cx| {
                    this.database.set_open_mode(0).expect("ask");
                    this.restore_archive(b.clone(), other[0].clone(), cx);
                    assert!(this.chrome.project_open.is_some());
                    this.open_key("escape", cx);
                    assert!(
                        this.project
                            .model
                            .session(other[0].id)
                            .expect("local")
                            .archived
                    );
                    this.restore_archive(b.clone(), other[0].clone(), cx);
                    this.open_key("w", cx);
                    assert!(
                        this.chrome.project_open.as_ref().is_some_and(|p| p.busy),
                        "{:?}",
                        this.chrome
                            .project_open
                            .as_ref()
                            .and_then(|p| p.error.as_ref())
                    );
                })
                .expect("new");
            for _ in 0..100 {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if first
                    .update(cx, |this, _, cx| {
                        this.owner(&b, cx).is_some() && this.chrome.project_open.is_none()
                    })
                    .expect("owner")
                {
                    break;
                }
            }
            first
                .update(cx, |this, _, cx| {
                    let peer = this.owner(&b, cx).expect("new project");
                    assert!(
                        !peer
                            .read(cx)
                            .project
                            .model
                            .session(other[0].id)
                            .expect("restored")
                            .archived
                    );
                    assert!(
                        this.project
                            .model
                            .session(other[0].id)
                            .expect("local")
                            .archived
                    );
                    this.restore_archive(b.clone(), other[1].clone(), cx);
                })
                .expect("reuse");
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            first
                .update(cx, |this, _, cx| {
                    let peer = this.owner(&b, cx).expect("peer");
                    assert!(
                        !peer
                            .read(cx)
                            .project
                            .model
                            .session(other[1].id)
                            .expect("restored")
                            .archived
                    );
                    assert_eq!(this.other_workbenches(cx).len(), 1);
                    this.restore_archive(c.clone(), third[0].clone(), cx);
                    this.open_key("t", cx);
                    assert_eq!(this.project.root, c);
                    assert!(
                        !this
                            .project
                            .model
                            .session(third[0].id)
                            .expect("restored")
                            .archived
                    );
                    assert!(this.terminals.is_empty());
                    assert!(this.tools.admin.browser.catalog.projects.is_empty());
                })
                .expect("current");
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
