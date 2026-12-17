use super::*;
use crate::{
    layout::Rect,
    shell::{bitmap, symbol, tip},
    style::ICON,
};
use git::Action;
use gpui::MouseButton;
use std::path::Path;

impl Workbench {
    pub(crate) fn branch_manager(&mut self, cx: &mut Context<Self>) {
        self.tools.section = Section::Branches;
        self.tools.page = None;
        self.action(Command::Git, cx)
    }

    pub(crate) fn commit_input(&self) -> &Entity<Input> {
        &self.tools.fields[0]
    }
    pub(crate) fn sidebar_commit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let text = self.commit_input().read(cx).text().trim().to_owned();
        if text.is_empty()
            || !self.tools.git.as_ref().is_some_and(|r| {
                r.finish_merge || (!r.blocked && r.changes.iter().any(|c| c.staged))
            })
        {
            return;
        }
        self.git_confirm(Action::Commit(text.clone()), text, w, cx);
    }
    fn open_comparison(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        self.tools.page = None;
        self.tools.inline_diff = true;
        self.tools.commit_focus = false;
        self.tools.patch.clear();
        self.tools.conflicts = None;
        self.tools.selected = match &action {
            Action::Diff(c) => {
                self.tools.selected_stage = Some(c.staged);
                c.path.clone()
            }
            Action::Show(hash) => {
                self.tools.selected_stage = None;
                hash.clone()
            }
            _ => return,
        };
        self.git_run(action, cx)
    }
    pub(crate) fn diff_surface(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools;
        let name = Path::new(&state.selected)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let label = match state.selected_stage {
            Some(true) => self.t("indexLabel"),
            Some(false) => self.t("gitWorktreeBranches"),
            None => self.t("history"),
        };
        column()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .bg(t.panel)
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(t.card_border)
            .when(r.x > crate::layout::RAIL, |d| d.rounded_l(px(0.)).border_l(px(0.)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tools.commit_focus = false;
                    cx.notify()
                }),
            )
            .child(
                row()
                    .h(px(38.))
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(
                        row()
                            .h_full()
                            .px_3()
                            .border_b_2()
                            .border_color(t.accent)
                            .child(crate::file_icons::icon(
                                Path::new(&state.selected),
                                false,
                                false,
                                t,
                            ))
                            .child(
                                div()
                                    .max_w(px(260.))
                                    .truncate()
                                    .child(format!("{name} ({label})")),
                            )
                            .child(
                                row()
                                    .id("close-diff")
                                    .cursor_pointer()
                                    .p_1()
                                    .hover(move |d| d.bg(t.hover))
                                    .child(symbol("close", 14.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.tools.inline_diff = false;
                                        cx.notify()
                                    })),
                            ),
                    ),
            )
            .when(state.git_busy, |d| d.child(self.t("loading")))
            .child(self.comparison(cx))
    }
    pub(crate) fn git_sidebar(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools;
        let mut body = column()
            .absolute()
            .top(px(r.y))
            .left(px(r.x))
            .w(px(r.w))
            .h(px(r.h))
            .rounded_lg()
            .bg(t.panel)
            .border_1()
            .border_color(t.card_border)
            .p_3()
            .overflow_hidden();
        let branch = state
            .git
            .as_ref()
            .map_or_else(|| self.t("git"), |repo| repo.branch.clone());
        body = body.child(
            row()
                .h(px(30.))
                .child(
                    row()
                        .id("git-branch")
                        .cursor_pointer()
                        .flex_1()
                        .child(div().text_color(t.accent).child(symbol("git", 15.)))
                        .child(div().truncate().child(branch))
                        .child(symbol("down", 12.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.popup(
                                crate::shell::Popup::Branches,
                                crate::layout::RAIL + 12.,
                                crate::layout::TITLE + 42.,
                                cx,
                            )
                        })),
                )
                .child(
                    row()
                        .id("git-refresh")
                        .p_1()
                        .cursor_pointer()
                        .font_family(ICON)
                        .tooltip(tip(self.t("refresh"), t))
                        .child("\u{e72c}")
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_chrome(cx))),
                )
                .child(
                    row()
                        .id("git-more")
                        .cursor_pointer()
                        .p_1()
                        .tooltip(tip(self.t("openChanges"), t))
                        .child("⋯")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tools.section = Section::Changes;
                            this.action(Command::Git, cx)
                        })),
                ),
        );
        if !state.git_error.is_empty() {
            body = body.child(div().text_color(t.remove).child(state.git_error.clone()));
        }
        let Some(repo) = &state.git else {
            return body.when(state.git_busy, |d| d.child(self.t("loading")));
        };
        let mut tabs = row().mb_2();
        for (key, graph) in [("gitChangesPanel", false), ("gitGraphPanel", true)] {
            tabs = tabs.child(
                row()
                    .id(key)
                    .cursor_pointer()
                    .h(px(34.))
                    .flex_1()
                    .justify_center()
                    .border_b_2()
                    .border_color(if state.graph == graph {
                        t.accent
                    } else {
                        t.panel
                    })
                    .child(self.t(key))
                    .when(!graph, |d| {
                        d.child(
                            div()
                                .px_1()
                                .rounded_full()
                                .bg(t.active)
                                .text_size(px(10.))
                                .child(repo.changed_files.to_string()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.graph = graph;
                        this.tools.commit_focus = false;
                        cx.notify()
                    })),
            );
        }
        body = body.child(tabs);
        if state.graph {
            return body.child(self.history_list(repo, cx));
        }
        let enabled = !state.git_busy
            && (repo.finish_merge || (!repo.blocked && repo.changes.iter().any(|c| c.staged)))
            && !self.commit_input().read(cx).text().trim().is_empty();
        body = body
            .child(
                div()
                    .id("commit-input")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.tools.commit_focus = true;
                            cx.notify()
                        }),
                    )
                    .child(self.commit_input().clone()),
            )
            .child(
                row()
                    .mt_2()
                    .mb_3()
                    .id("sidebar-submit")
                    .h(px(32.))
                    .rounded_md()
                    .justify_center()
                    .bg(t.app)
                    .text_color(t.muted)
                    .when(enabled, |d| {
                        d.bg(t.accent)
                            .text_color(t.on_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, w, cx| this.sidebar_commit(w, cx)))
                    })
                    .child("✓")
                    .child(self.t("commit")),
            );
        let mut list = column()
            .flex_1()
            .id("git-files")
            .overflow_y_scroll()
            .when(repo.changes.is_empty(), |d| d.child(self.t("clean")));
        for (group, key) in ["staged", "gitChangesPanel", "gitUntrackedSection"]
            .into_iter()
            .enumerate()
        {
            let entries = repo.changes.iter().enumerate().filter(|(_, c)| {
                group
                    == if c.staged {
                        0
                    } else if c.code == 'A' {
                        2
                    } else {
                        1
                    }
            });
            let count = entries.clone().count();
            if count == 0 {
                continue;
            }
            let folded = state.folded[group];
            list = list.child(
                row()
                    .id(("group", group))
                    .cursor_pointer()
                    .h(px(30.))
                    .px_1()
                    .child(if folded { "›" } else { "⌄" })
                    .child(div().flex_1().child(self.t(key)))
                    .child(
                        div()
                            .rounded_full()
                            .bg(t.app)
                            .px_2()
                            .text_size(px(11.))
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.folded[group] = !folded;
                        cx.notify()
                    })),
            );
            if folded {
                continue;
            }
            for (i, c) in entries {
                let path = Path::new(&c.path);
                let parent = path
                    .parent()
                    .unwrap_or(Path::new(""))
                    .to_string_lossy()
                    .to_string();
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                let diff = Action::Diff(c.clone());
                let toggle = Action::Toggle(c.clone());
                let detail = c.path.clone();
                let selected = state.inline_diff
                    && state.selected == c.path
                    && state.selected_stage == Some(c.staged);
                let color = match c.code {
                    'A' => t.add,
                    'D' | 'U' => t.remove,
                    _ => t.muted,
                };
                let mut line = row()
                    .id(("git-file", i))
                    .h(px(28.))
                    .gap_1()
                    .px_1()
                    .rounded_md()
                    .when(selected, |d| d.bg(t.active))
                    .hover(move |d| d.bg(t.hover));
                line = line.child(
                    row()
                        .id(("show", i))
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .cursor_pointer()
                        .tooltip(tip(c.path.clone(), t))
                        .child(crate::file_icons::icon(path, false, false, t))
                        .child(
                            div()
                                .max_w(px((r.w * 0.45).max(68.)))
                                .truncate()
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_color(t.muted)
                                .text_size(px(11.))
                                .child(parent),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_comparison(diff.clone(), cx)
                        })),
                );
                if let Some(&(a, d)) = repo.stats.get(&(c.staged, c.path.clone())) {
                    line = line
                        .when(a > 0, |l| {
                            l.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(t.add)
                                    .child(format!("+{a}")),
                            )
                        })
                        .when(d > 0, |l| {
                            l.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(t.remove)
                                    .child(format!("-{d}")),
                            )
                        });
                }
                line = line.child(div().text_color(color).text_size(px(11.)).child(
                    if group == 2 {
                        "U".to_owned()
                    } else {
                        c.code.to_string()
                    },
                ));
                if !repo.blocked {
                    line = line.child(
                        row()
                            .id(("stage", i))
                            .w(px(18.))
                            .justify_center()
                            .cursor_pointer()
                            .rounded_sm()
                            .hover(move |d| d.bg(t.active))
                            .tooltip(tip(self.t(toggle.label()), t))
                            .child(if c.staged { "−" } else { "+" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.git_confirm(toggle.clone(), detail.clone(), w, cx)
                            })),
                    );
                }
                list = list.child(line);
            }
        }
        body.child(list)
    }
    fn history_list(&self, repo: &git::Snapshot, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let mut list = column()
            .flex_1()
            .id("graph-list")
            .overflow_y_scroll()
            .when(repo.history.is_empty(), |d| {
                d.child(self.t("gitGraphPlaceholder"))
            });
        for (i, ((id, summary), node)) in repo.history.iter().zip(&repo.graph).enumerate() {
            let hash = id.clone();
            let colors = [t.yellow, t.accent, t.green, t.remove];
            let x = |lane: usize| 4 + lane.min(2) * 7;
            let mut svg =
                String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 22 22">"#);
            for lane in 0..node.incoming.min(3) {
                let c = u32::from(colors[lane % 4]) >> 8;
                svg.push_str(&format!(
                    r##"<path d="M{} 0v11" stroke="#{c:06x}"/>"##,
                    x(lane)
                ));
            }
            for &(a, b) in &node.edges {
                let c = u32::from(colors[b % 4]) >> 8;
                svg.push_str(&format!(
                    r##"<path d="M{} 11L{} 22" stroke="#{c:06x}"/>"##,
                    x(a),
                    x(b)
                ));
            }
            svg.push_str(&format!(
                r#"<circle cx="{}" cy="11" r="3.3" fill="currentColor"/></svg>"#,
                x(node.lane)
            ));
            list = list.child(
                row()
                    .id(("history", i))
                    .h(px(22.))
                    .cursor_pointer()
                    .gap_1()
                    .rounded_sm()
                    .hover(move |d| d.bg(t.hover))
                    .when(self.tools.inline_diff && *id == self.tools.selected, |d| {
                        d.bg(t.active)
                    })
                    .tooltip(tip(format!("{} · {} · {}", node.author, summary, id), t))
                    .child(
                        div()
                            .text_color(colors[node.lane % 4])
                            .child(bitmap(svg, 22.)),
                    )
                    .when(i == 0, |d| {
                        d.child(
                            div()
                                .px_1()
                                .rounded_md()
                                .text_size(px(10.))
                                .bg(t.active)
                                .child(repo.branch.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(12.))
                            .child(summary.clone()),
                    )
                    .child(
                        div()
                            .font_family(crate::style::CODE)
                            .text_color(t.muted)
                            .text_size(px(11.))
                            .child(id[..7].to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_comparison(Action::Show(hash.clone()), cx)
                    })),
            );
        }
        column().flex_1().child(list)
    }
}
