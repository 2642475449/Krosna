use super::*;
use crate::ui::{self, ControlSize};
use git::{Action, CommitMode};

#[derive(Clone, Copy)]
pub(super) enum SubmitSource {
    Sidebar,
    Panel(Section),
}

pub(super) struct SubmitPlan {
    pub(super) label: &'static str,
    pub(super) action: Option<Action>,
}

impl SubmitSource {
    pub(super) fn plan(self, repo: &git::Snapshot, busy: bool, draft: &str) -> SubmitPlan {
        let text = draft.trim();
        let ready = !busy && !text.is_empty();
        if let Self::Panel(Section::Branches) = self {
            return SubmitPlan {
                label: "createBranch",
                action: (ready && !repo.blocked).then(|| Action::Create(text.to_owned())),
            };
        }

        let sidebar = matches!(self, Self::Sidebar);
        let staged = repo.changes.iter().any(|c| c.staged);
        // 只有侧栏明确提供「全部暂存并提交」，合并收尾始终只提交索引。
        if sidebar && !repo.finish_merge && !staged && !repo.changes.is_empty() {
            return SubmitPlan {
                label: "gitStageAllAndCommit",
                action: (ready && !repo.blocked)
                    .then_some(repo.worktree).flatten()
                    .map(|digest| Action::Commit {
                        message: text.to_owned(),
                        stage_all: Some(digest),
                        mode: CommitMode::Normal,
                    }),
            };
        }

        let allowed = !matches!(self, Self::Panel(Section::History))
            && (repo.finish_merge || (!repo.blocked && staged));
        SubmitPlan {
            label: if sidebar { "gitCommit" } else { "commit" },
            action: (ready && allowed).then(|| Action::Commit { message: text.to_owned(), stage_all: None, mode: CommitMode::Normal }),
        }
    }
}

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
        let upstream_counts = (repo.ahead, repo.behind);
        let _ = w;
        self.show_confirm(
            label.clone(),
            Some(description),
            cancel,
            label,
            if matches!(&action, Action::RemoveTree(_))
                || matches!(&action, Action::Branch(op) if matches!(op.kind, git::branch::Kind::Delete)) {
                crate::confirm::ConfirmTone::Danger
            } else {
                crate::confirm::ConfirmTone::Primary
            },
            move |this, _, cx| {
                if this.epoch != epoch {
                    return;
                }
                let same_commit = !this.tools.git_busy
                    && this.tools.git.as_ref().is_some_and(|s| {
                        confirm_matches_snapshot(&action, s, &stamp, upstream_counts)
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
        let draft = field.read(cx).text();
        self.submit_from(SubmitSource::Panel(self.tools.section), draft, w, cx);
    }

    pub(super) fn submit_from(
        &mut self,
        source: SubmitSource,
        draft: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.tools.git else { return };
        if let Some(action) = source.plan(repo, self.tools.git_busy, &draft).action {
            self.git_confirm(action, draft.trim().to_owned(), w, cx);
        }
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
                        Action::ShowFile(..) => {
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
        self.tools.git_active = Some(action.clone());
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
        let work_root = root.clone();
        let task = cx.background_spawn(async move {
            let (result, partial) = git::workflow(&work_root, &op, &stamp);
            let snapshot = if op.writes() || matches!(op, Action::Refresh) {
                Some(if detailed {
                    git::inspect_sidebar(&work_root)
                } else {
                    git::inspect(&work_root)
                })
            } else {
                None
            };
            (result, snapshot, partial)
        });
        cx.spawn(async move |this, cx| {
            let (result, snapshot, partial) = task.await;
            let _ = this.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                this.tools.git_busy = false;
                this.tools.git_active = None;
                if action.writes() {
                    let problem = result.as_ref().err().or_else(|| partial.as_ref().map(|(_, e)| e));
                    let detail = problem.map(|e| this.translated_error(e)).unwrap_or_else(|| {
                        this.tools.git.as_ref().map(|s| s.branch.clone()).unwrap_or_default()
                    });
                    let title = format!("{} · {}", this.t(action.label()), this.t(if problem.is_some() { "error" } else { "done" }));
                    this.chrome.notices.git(title, detail, problem.is_some());
                }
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
                            let hint = this.t("gitCommitPlaceholderShort").replace("{{branch}}", &s.branch);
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
                        Action::ShowFile(..) => {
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
                            if let Some((commit_oid, error)) = partial {
                                let oid = commit_oid
                                    .map(|id| id.to_string()[..8].to_owned())
                                    .unwrap_or_default();
                                let hint = this.t("gitCommitRemotePartial")
                                    .replace("{{oid}}", &oid)
                                    .replace("{{detail}}", &this.translated_error(&error));
                                this.toast(crate::ui::Toast::Error, hint, cx);
                            } else if !refresh_failed {
                                this.toast(
                                    crate::ui::Toast::Success,
                                    format!("{} · {}", this.t(action.label()), this.t("done")),
                                    cx,
                                );
                            }
                            if let Action::Branch(ref op) = action {
                                if op.update_favorites(&mut this.project.model.favorite_branches) {
                                    this.changed(cx);
                                }
                                if let git::branch::Kind::Worktree { path, open: true, .. } = &op.kind {
                                    this.open_project(path.clone(), cx);
                                    cx.notify();
                                    return;
                                }
                            }
                            let submitted = match action {
                                Action::Create(ref text) => Some((1, text)),
                                Action::Commit { message: ref text, .. } => {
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
                                    | Action::Branch(_)
                                    | Action::Create(_)
                                    | Action::Pull
                                    | Action::Sync
                                    | Action::Commit { mode: CommitMode::Sync, .. }
                                    | Action::Resolve(..)
                                    | Action::Discard(..)
                            ) {
                                this.refresh_project_files(cx);
                            }
                            if let Action::Discard(_, ref change) = action {
                                let path = repo_entry_path(&root, &change.path);
                                if let Some(ed) = this.editors.open.get_mut(&path) {
                                    ed.refresh();
                                }
                                this.editors.mirrors.retain(|_, v| v.path != path);
                                if this.diff.as_ref().is_some_and(|d| d.change.path == change.path) {
                                    this.reload_diff(cx);
                                }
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
                let direct = super::git_sidebar::runs_directly(&action, repo.finish_merge);
                bar = bar.child(button(t, key, self.t(key), false).on_click(cx.listener(
                    move |this, _, w, cx| {
                        if direct {
                            this.git_run(action.clone(), cx);
                        } else {
                            this.git_confirm(action.clone(), String::new(), w, cx);
                        }
                    },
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
            let plan = SubmitSource::Panel(state.section).plan(
                repo,
                state.git_busy,
                &input.read(cx).text(),
            );
            let enabled = plan.action.is_some();
            let loading = state.git_busy
                && matches!(state.git_active.as_ref(), Some(Action::Commit { .. }));
            left = left
                .child(div().text_color(t.muted).child(self.t(if change {
                    "message"
                } else {
                    "branchName"
                })))
                .child(input.clone())
                .child(
                    git_sidebar::commit_action_button(
                        t,
                        "submit",
                        ControlSize::Compact,
                        enabled,
                        !enabled,
                        loading,
                        if loading {
                            ui::row_gap()
                                .child(ui::rotating_icon(
                                    gpui::svg()
                                        .data(include_bytes!("../voice/loading.svg").as_slice())
                                        .size(px(13.))
                                        .text_color(t.on_primary),
                                ))
                                .child(self.t(plan.label))
                                .into_any_element()
                        } else {
                            self.t(plan.label).into_any_element()
                        },
                    )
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
                            .when(branch == &repo.branch, |d| {
                                d.child(
                                    div()
                                        .text_color(t.accent)
                                        .child(crate::shell::symbol("check", 13.)),
                                )
                            })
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

pub(crate) fn repo_entry_path(root: &std::path::Path, rel: &str) -> std::path::PathBuf {
    rel.split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .fold(root.to_owned(), |acc, part| acc.join(part))
}

impl Workbench {
    pub(crate) fn confirm_git_discard(&mut self, change: git::Change, cx: &mut Context<Self>) {
        if self.tools.git_busy || change.staged || change.code == 'U' {
            return;
        }
        let Some(repo) = &self.tools.git else { return };
        let full_path = repo_entry_path(&repo.root, &change.path);
        if self
            .editors
            .open
            .iter()
            .any(|(p, e)| e.dirty && p.starts_with(&full_path))
        {
            let msg = self.labels["diffTools"]["dirty"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| self.t("error"));
            self.toast(crate::ui::Toast::Error, msg, cx);
            return;
        }
        let root = repo.root.clone();
        let stamp = repo.stamp.clone();
        let epoch = self.epoch;
        let target = change.clone();
        self.tools.git_busy = true;
        cx.notify();
        let task = cx.background_spawn(async move { git::discard_digest(&root, &target) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.git_busy = false;
                cx.notify();
                if this.chrome.confirm.is_some()
                    || this.chrome.close_dialog.is_some()
                    || !this.tools.git.as_ref().is_some_and(|r| r.stamp == stamp)
                {
                    return;
                }
                match result {
                    Ok(digest) => this.show_discard_dialog(change, digest, stamp, cx),
                    Err(e) => this.toast(crate::ui::Toast::Error, this.translated_error(&e), cx),
                }
            });
        })
        .detach();
    }

    fn show_discard_dialog(
        &mut self,
        change: git::Change,
        digest: [u8; 32],
        stamp: String,
        cx: &mut Context<Self>,
    ) {
        let (title_key, body_key, ok_key, tone) = match change.code {
            'D' => (
                "gitRestoreFile",
                "gitRestoreFileConfirm",
                "gitRestoreFileConfirmOk",
                crate::confirm::ConfirmTone::Primary,
            ),
            'A' => (
                "gitContextDiscardChanges",
                "gitDiscardUntrackedConfirm",
                "gitDiscardConfirmOk",
                crate::confirm::ConfirmTone::Danger,
            ),
            _ => (
                "gitContextDiscardChanges",
                "gitDiscardConfirm",
                "gitDiscardConfirmOk",
                crate::confirm::ConfirmTone::Danger,
            ),
        };
        let title = self.t(title_key);
        let detail = self.t(body_key).replace("{{name}}", &change.path);
        let cancel = self.t("cancel");
        let ok = self.t(ok_key);
        let epoch = self.epoch;
        self.show_confirm(
            title,
            Some(detail),
            cancel,
            ok,
            tone,
            move |this, _, cx| {
                if this.epoch != epoch || this.tools.git_busy {
                    return;
                }
                if let Some(repo) = this.tools.git.as_ref().filter(|s| s.stamp == stamp) {
                    let root = repo.root.clone();
                    this.git_run_at(root, Action::Discard(digest, change), cx);
                } else {
                    this.toast(crate::ui::Toast::Info, this.translated_error("stale"), cx);
                }
            },
            cx,
        );
    }
}

fn confirm_matches_snapshot(
    action: &Action,
    repo: &git::Snapshot,
    stamp: &str,
    upstream_counts: (usize, usize),
) -> bool {
    repo.stamp == stamp
        && match action {
            Action::Commit { mode, stage_all, .. } => {
                let same_worktree = stage_all.is_none() || repo.worktree == *stage_all;
                let same_remote = !matches!(mode, CommitMode::Push | CommitMode::Sync)
                    || (repo.ahead, repo.behind) == upstream_counts;
                same_worktree && same_remote
            }
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::{confirm_matches_snapshot, git, Action, CommitMode, Section, SubmitSource};

    #[test]
    fn confirm_rejects_remote_commit_when_upstream_counts_change() {
        let mut repo = git::Snapshot::default();
        repo.stamp = "abc".into();
        repo.ahead = 1;
        repo.behind = 0;
        let commit = |mode| Action::Commit {
            message: "msg".into(),
            stage_all: None,
            mode,
        };
        assert!(confirm_matches_snapshot(&commit(CommitMode::Push), &repo, "abc", (1, 0)));
        assert!(!confirm_matches_snapshot(&commit(CommitMode::Push), &repo, "abc", (1, 1)));
        assert!(!confirm_matches_snapshot(&commit(CommitMode::Sync), &repo, "abc", (0, 0)));
        assert!(confirm_matches_snapshot(&commit(CommitMode::Normal), &repo, "abc", (0, 2)));
        assert!(confirm_matches_snapshot(&commit(CommitMode::Amend), &repo, "abc", (0, 2)));
        assert!(!confirm_matches_snapshot(&commit(CommitMode::Normal), &repo, "old", (1, 0)));
    }

    #[test]
    fn submit_plan_keeps_stage_all_exclusive_to_sidebar() {
        let panel = SubmitSource::Panel(Section::Changes);
        let sidebar = SubmitSource::Sidebar;
        let mut repo = git::Snapshot::default();
        repo.worktree = Some([7; 32]);
        let plan = |source: SubmitSource, repo: &git::Snapshot| source.plan(repo, false, "  msg  ");
        for source in [sidebar, panel] {
            assert!(plan(source, &repo).action.is_none());
        }

        repo.changes.push(git::Change {
            path: "a".into(),
            staged: false,
            code: 'M',
        });
        let all = plan(sidebar, &repo);
        assert_eq!(all.label, "gitStageAllAndCommit");
        assert!(
            matches!(all.action, Some(Action::Commit { message: msg, stage_all: stamp, .. })
            if msg == "msg" && stamp == repo.worktree)
        );
        assert!(plan(panel, &repo).action.is_none());
        assert!(sidebar.plan(&repo, false, "  ").action.is_none());
        assert!(sidebar.plan(&repo, true, "msg").action.is_none());
        repo.blocked = true;
        assert!(plan(sidebar, &repo).action.is_none());
        repo.blocked = false;

        repo.changes[0].staged = true;
        for mixed in [false, true] {
            if mixed {
                repo.changes.push(git::Change {
                    path: "b".into(),
                    staged: false,
                    code: 'M',
                });
            }
            for (source, label) in [(sidebar, "gitCommit"), (panel, "commit")] {
                let commit = plan(source, &repo);
                assert_eq!(commit.label, label);
                assert!(matches!(commit.action, Some(Action::Commit { message: msg, .. }) if msg == "msg"));
                assert!(source.plan(&repo, false, "  ").action.is_none());
                assert!(source.plan(&repo, true, "msg").action.is_none());
            }
        }
        repo.blocked = true;
        for source in [sidebar, panel] {
            assert!(plan(source, &repo).action.is_none());
        }
        repo.changes.clear();
        repo.finish_merge = true;
        for source in [sidebar, panel] {
            assert!(matches!(
                plan(source, &repo).action,
                Some(Action::Commit { .. })
            ));
        }
    }

    #[test]
    fn branch_creation_is_independent_of_commit_scope() {
        let branch = SubmitSource::Panel(Section::Branches);
        let mut repo = git::Snapshot::default();
        let plan = branch.plan(&repo, false, " topic ");
        assert_eq!(plan.label, "createBranch");
        assert!(matches!(plan.action, Some(Action::Create(name)) if name == "topic"));
        assert!(branch.plan(&repo, true, "topic").action.is_none());
        assert!(branch.plan(&repo, false, " ").action.is_none());
        repo.blocked = true;
        repo.finish_merge = true;
        assert!(branch.plan(&repo, false, "topic").action.is_none());
        assert!(SubmitSource::Panel(Section::History)
            .plan(&repo, false, "msg")
            .action
            .is_none());
    }

    #[test]
    fn commit_placeholder_shows_branch_across_locales() {
        for i in 0..3 {
            let labels = crate::style::locale(i);
            let raw = labels["gitCommitPlaceholderShort"]
                .as_str()
                .unwrap_or_default();
            let text = raw.replace("{{branch}}", "topic");
            assert!(!text.is_empty(), "locale {i}");
            assert!(!text.contains("{{branch}}"), "locale {i}: {text}");
            assert!(text.contains("topic"), "locale {i}: {text}");
        }
    }
}
