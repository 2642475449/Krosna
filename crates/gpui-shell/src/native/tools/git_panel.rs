use super::*;
use git::Action;
impl Workbench {
    pub(crate) fn git_error_toast(&self, action: &Action, error: &str, cx: &mut Context<Self>) {
        // 普通目录由 Git 面板展示初始化入口，后台刷新无需报错。
        if matches!(action, Action::Refresh) && error == "noRepo" {
            return;
        }
        let reason = self.translated_error(error);
        let reason = if reason.trim().is_empty() {
            self.t("error")
        } else {
            reason
        };
        self.toast(
            crate::ui::Toast::Error,
            format!("{} · {}", self.t(action.label()), reason.trim()),
            cx,
        );
    }

    pub(crate) fn git_confirm(
        &mut self,
        action: Action,
        detail: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tools.git_busy {
            return;
        }
        let Some(repo) = &self.tools.git else { return };
        let label = self.t(action.label());
        let cancel = self.t("cancel");
        let description = format!(
            "{}\n{} → {}\n{}",
            repo.root.display(),
            repo.branch,
            repo.upstream.as_deref().unwrap_or("—"),
            detail
        );
        let epoch = self.epoch;
        let serial = self.tools.serial;
        let stamp = repo.stamp.clone();
        let _ = w;
        self.show_confirm(
            label.clone(),
            Some(description),
            cancel,
            label,
            crate::confirm::ConfirmTone::Primary,
            move |this, _, cx| {
                if this.epoch != epoch {
                    return;
                }
                let same_commit = !this.tools.git_busy && this.tools.git.as_ref().is_some_and(|s| {
                    s.stamp == stamp && match &action {
                        Action::Commit(_) => true,
                        Action::StageAllAndCommit(_, reviewed) => s.worktree == *reviewed,
                        _ => false,
                    }
                });
                if this.tools.serial == serial || same_commit {
                    this.git_run(action, cx)
                } else {
                    this.toast(crate::ui::Toast::Info, this.translated_error("stale"), cx);
                }
            },
            cx,
        );
    }
    pub(super) fn git_submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.tools.field() else {
            return;
        };
        let text = field.read(cx).text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let action = match self.tools.section {
            Section::Changes => Action::Commit(text.clone()),
            Section::Branches => Action::Create(text.clone()),
            _ => return,
        };
        self.git_confirm(action, text, w, cx)
    }
    pub(crate) fn git_run(&mut self, action: Action, cx: &mut Context<Self>) {
        self.git_run_at(self.project.root.clone(), action, cx)
    }

    pub(super) fn load_comparison_at(
        &mut self,
        root: std::path::PathBuf,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        self.tools.diff_serial = self.tools.diff_serial.wrapping_add(1);
        let req_serial = self.tools.diff_serial;
        let epoch = self.epoch;
        self.tools.diff_loading = true;
        self.tools.diff_loading_slow = false;
        self.tools.diff_delay_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch == epoch
                    && this.tools.diff_serial == req_serial
                    && this.tools.diff_loading
                {
                    this.tools.diff_loading_slow = true;
                    cx.notify();
                }
            });
        }));
        let stamp = self
            .tools
            .git
            .as_ref()
            .map(|s| s.stamp.clone())
            .unwrap_or_default();
        let op = action.clone();
        let task = cx.background_spawn(async move { git::execute(&root, &op, &stamp) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || this.tools.diff_serial != req_serial {
                    return;
                }
                this.tools.diff_loading = false;
                this.tools.diff_loading_slow = false;
                this.tools.diff_delay_task = None;
                this.tools.hunk = 0;
                this.tools.diff_scroll = gpui::ScrollHandle::new();
                this.tools.serial = this.tools.serial.wrapping_add(1);
                match result {
                    Ok(out) => match action {
                        Action::Diff(c) => {
                            this.tools.conflicts = if c.code == 'U' {
                                Some(git::conflict::parse(&out).unwrap_or_default())
                            } else {
                                None
                            };
                            this.tools.selected_stage = Some(c.staged);
                            this.tools.selected = c.path;
                            this.tools.patch = out;
                        }
                        Action::FileHistory(_) | Action::ShowFile(..) => {
                            this.tools.patch = out;
                        }
                        Action::Show(hash) => {
                            this.tools.conflicts = None;
                            this.tools.selected_stage = None;
                            this.tools.selected = hash;
                            this.tools.patch = out;
                        }
                        _ => {}
                    },
                    Err(e) => {
                        this.tools.patch.clear();
                        this.git_error_toast(&action, &e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn git_run_at(&mut self, root: std::path::PathBuf, action: Action, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        if let Action::Diff(change) = &action {
            if change.code != 'U' {
                self.open_diff(change.clone(), cx);
                return;
            }
        }
        self.tools.git_busy = true;
        self.tools.hunk = 0;
        self.tools.diff_scroll = gpui::ScrollHandle::new();
        self.tools.serial += 1;
        let epoch = self.epoch;
        let stamp = self
            .tools
            .git
            .as_ref()
            .map(|s| s.stamp.clone())
            .unwrap_or_default();
        let detailed = self.panel == crate::Panel::Git;
        let op = action.clone();
        let task = cx.background_spawn(async move {
            let result = git::execute(&root, &op, &stamp);
            let snapshot = if op.writes() || matches!(op, Action::Refresh) {
                Some(if detailed {
                    git::inspect_sidebar(&root)
                } else {
                    git::inspect(&root)
                })
            } else {
                None
            };
            (result, snapshot)
        });
        cx.spawn(async move |this, cx| {
            let (result, snapshot) = task.await;
            let _ = this.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                this.tools.git_busy = false;
                let refresh_failed = matches!(snapshot, Some(Err(_)));
                if let Some(snapshot) = snapshot {
                    if !matches!(action, Action::Refresh) || !this.tools.inline_diff {
                        this.tools.conflicts = None;
                        this.tools.patch.clear();
                        this.tools.selected.clear();
                        this.tools.inline_diff = false;
                    }
                    match snapshot {
                        Ok(s) => {
                            let hint = this
                                .t("gitCommitPlaceholderShort")
                                .replace("{{branch}}", &s.branch);
                            this.tools.fields[0].update(cx, |f, cx| {
                                f.placeholder = hint;
                                cx.notify()
                            });
                            this.tools.git = Some(s)
                        }
                        Err(e) => {
                            if e == "noRepo" {
                                this.tools.git = None;
                            }
                            if result.is_ok() {
                                this.git_error_toast(&Action::Refresh, &e, cx);
                            }
                        }
                    }
                }
                match result {
                    Ok(out) => match action {
                        Action::Diff(c) => {
                            this.tools.conflicts = if c.code == 'U' {
                                Some(git::conflict::parse(&out).unwrap_or_default())
                            } else {
                                None
                            };
                            this.tools.selected_stage = Some(c.staged);
                            this.tools.selected = c.path;
                            this.tools.patch = out;
                        }
                        Action::FileHistory(_) | Action::ShowFile(..) => {
                            this.tools.patch = out;
                        }
                        Action::Show(hash) => {
                            this.tools.conflicts = None;
                            this.tools.selected_stage = None;
                            this.tools.selected = hash;
                            this.tools.patch = out;
                        }
                        Action::Refresh => {}
                        _ => {
                            if !refresh_failed {
                                this.toast(
                                    crate::ui::Toast::Success,
                                    format!("{} · {}", this.t(action.label()), this.t("done")),
                                    cx,
                                );
                            }
                            let submitted = match action {
                                Action::Create(ref text) => Some((1, text)),
                                Action::Commit(ref text) | Action::StageAllAndCommit(ref text, _) => {
                                    Some((0, text))
                                }
                                _ => None,
                            };
                            if let Some((i, text)) = submitted {
                                this.tools.fields[i].update(cx, |input, cx| {
                                    if input.text().trim() == text {
                                        input.set("", cx)
                                    }
                                });
                            }
                            if matches!(
                                action,
                                Action::Switch(_)
                                    | Action::Create(_)
                                    | Action::Pull
                                    | Action::Resolve(..)
                            ) {
                                this.refresh_project_files(cx);
                            }
                        }
                    },
                    Err(e) => this.git_error_toast(&action, &e, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn refresh_project_files(&mut self, cx: &mut Context<Self>) {
        self.navigate(self.project.dir.clone(), cx);
        let mut paths = std::collections::BTreeSet::new();
        for tab in self
            .project
            .model
            .panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
        {
            if let Some(path) = &tab.path {
                paths.insert(path.clone());
                tab.preview = crate::model::Preview::Loading;
            }
        }
        for path in paths {
            self.load_file(path, cx);
        }
    }
    pub(super) fn git_view(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools;
        let mut body = column().flex_1().gap_2();
        let mut bar = row().child(
            button(t, "refresh", self.t("refresh"), false)
                .on_click(cx.listener(|this, _, _, cx| this.git_run(Action::Refresh, cx))),
        );
        if let Some(repo) = &state.git {
            bar = bar.child(div().flex_1().truncate().child(format!(
                "{}   →   {}      {}",
                repo.branch,
                repo.upstream.as_deref().unwrap_or("—"),
                repo.root.display()
            )));
            for action in [Action::Fetch, Action::Pull, Action::Push] {
                let key = action.label();
                bar = bar.child(button(t, key, self.t(key), false).on_click(cx.listener(
                    move |this, _, w, cx| this.git_confirm(action.clone(), String::new(), w, cx),
                )));
            }
        }
        body = body
            .child(bar)
            .when(state.git_busy, |d| d.child(self.t("loading")));
        let Some(repo) = &state.git else {
            return body.when(!state.git_busy, |d| d.child(self.t("noRepo")));
        };
        let mut nav = row();
        for (section, key) in [
            (Section::Changes, "changes"),
            (Section::Branches, "branches"),
            (Section::History, "history"),
        ] {
            nav = nav.child(
                button(t, key, self.t(key), state.section == section).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.tools.section = section;
                        cx.notify();
                    },
                )),
            );
        }
        let mut left = card(t).w(px(360.)).flex_none().child(nav);
        if repo.blocked && !repo.finish_merge {
            left = left.child(self.t("conflicts"));
        }
        if let Some(input) = state.field() {
            let change = state.section == Section::Changes;
            let enabled = !state.git_busy
                && (!repo.blocked || (change && repo.finish_merge))
                && !input.read(cx).text().trim().is_empty()
                && (!change || repo.finish_merge || repo.changes.iter().any(|c| c.staged));
            left = left
                .child(div().text_color(t.muted).child(self.t(if change {
                    "message"
                } else {
                    "branchName"
                })))
                .child(input.clone())
                .child(
                    button(
                        t,
                        "submit",
                        self.t(if change { "commit" } else { "createBranch" }),
                        enabled,
                    )
                    .when(!enabled, |d| d.opacity(0.55))
                    .when(enabled, |d| {
                        d.on_click(cx.listener(|this, _, w, cx| this.git_submit(w, cx)))
                    }),
                );
        }
        let mut list = column()
            .id(("git-items", state.section as usize))
            .flex_1()
            .overflow_y_scroll()
            .gap_1();
        match state.section {
            Section::Changes => {
                if repo.changes.is_empty() {
                    list = list.child(self.t("clean"));
                }
                for staged in [true, false] {
                    let changes = repo
                        .changes
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.staged == staged);
                    let count = changes.clone().count();
                    if count == 0 {
                        continue;
                    }
                    list = list.child(heading(format!(
                        "{}  {count}",
                        self.t(if staged { "staged" } else { "changes" })
                    )));
                    for (i, c) in changes {
                        let change = c.clone();
                        let toggle = Action::Toggle(c.clone());
                        list = list.child(
                            row()
                                .group("git-change-item")
                                .h(px(34.))
                                .child(div().child(c.code.to_string()).text_color(t.muted))
                                .child(
                                    div()
                                        .id(("change", i))
                                        .flex_1()
                                        .truncate()
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(t.hover))
                                        .child(c.path.clone())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.git_run(Action::Diff(change.clone()), cx)
                                        })),
                                )
                                .when(!repo.blocked, |d| {
                                    d.child(
                                        button(t, ("stage", i), self.t(toggle.label()), false)
                                            .invisible()
                                            .group_hover("git-change-item", |style| style.visible())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.git_run(toggle.clone(), cx)
                                            })),
                                    )
                                }),
                        );
                    }
                }
            }
            Section::History => {
                for (i, (hash, title)) in repo.history.iter().enumerate() {
                    let id = hash.clone();
                    list = list.child(
                        row()
                            .id(("history", i))
                            .h(px(32.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(t.hover))
                            .child(
                                div()
                                    .font_family(crate::style::CODE)
                                    .text_color(t.muted)
                                    .child(hash[..8].to_owned()),
                            )
                            .child(div().flex_1().truncate().child(title.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.git_run(Action::Show(id.clone()), cx)
                            })),
                    );
                }
            }
            Section::Branches => {
                for (i, branch) in repo.branches.iter().enumerate() {
                    let name = branch.clone();
                    list = list.child(
                        row()
                            .group("git-branch-item")
                            .h(px(34.))
                            .child(div().flex_1().truncate().child(branch.clone()))
                            .when(branch == &repo.branch, |d| d.child("✓"))
                            .when(branch != &repo.branch, |d| {
                                d.child(
                                    button(t, ("branch", i), self.t("switchBranch"), false)
                                        .invisible()
                                        .group_hover("git-branch-item", |style| style.visible())
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.git_confirm(
                                                Action::Switch(name.clone()),
                                                name.clone(),
                                                w,
                                                cx,
                                            )
                                        })),
                                )
                            }),
                    );
                }
            }
        }
        let right = self.comparison(cx);
        body.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(left.child(list))
                .child(right),
        )
    }
}
