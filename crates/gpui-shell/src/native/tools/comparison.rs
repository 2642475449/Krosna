use super::*;
use git::conflict::Choice;
use std::collections::VecDeque;

#[derive(Debug, PartialEq)]
enum Line<'a> {
    Header(&'a str),
    Pair(Option<(usize, &'a str)>, Option<(usize, &'a str)>, bool),
}
fn aligned(patch: &str) -> Vec<Line<'_>> {
    let mut rows = Vec::new();
    let mut deleted = VecDeque::new();
    let (mut old, mut new) = (1, 1);
    let mut hunk = patch.starts_with('+');
    let flush = |rows: &mut Vec<_>, deleted: &mut VecDeque<_>| {
        rows.extend(
            deleted
                .drain(..)
                .map(|line| Line::Pair(Some(line), None, true)),
        );
    };
    for line in patch.lines().take(1500) {
        if line.starts_with("diff --git ") {
            hunk = false
        }
        if let Some(header) = line.strip_prefix("@@ -") {
            let mut parts = header.split_whitespace();
            let start = |s: &str| {
                s.trim_start_matches('+')
                    .split(',')
                    .next()?
                    .parse::<usize>()
                    .ok()
            };
            if let (Some(a), Some(b)) = (parts.next().and_then(start), parts.next().and_then(start))
            {
                old = a;
                new = b;
                hunk = true;
            }
        }
        if hunk {
            if let Some(text) = line.strip_prefix('-') {
                deleted.push_back((old, text));
                old += 1;
                continue;
            }
            if let Some(text) = line.strip_prefix('+') {
                rows.push(Line::Pair(deleted.pop_front(), Some((new, text)), true));
                new += 1;
                continue;
            }
            if line.starts_with("\\ ") {
                continue;
            }
        }
        flush(&mut rows, &mut deleted);
        if let Some(text) = line.strip_prefix(' ').filter(|_| hunk) {
            rows.push(Line::Pair(Some((old, text)), Some((new, text)), false));
            old += 1;
            new += 1;
        } else {
            rows.push(Line::Header(line));
        }
    }
    flush(&mut rows, &mut deleted);
    rows
}

fn cell(t: Theme, item: Option<(usize, &str)>, changed: bool, left: bool) -> Div {
    let mut cell = div()
        .flex_1()
        .min_w_0()
        .px_1()
        .whitespace_nowrap()
        .overflow_hidden();
    if left {
        cell = cell.border_r_1().border_color(t.border);
    }
    if let Some((number, text)) = item {
        let color = if !changed {
            t.text
        } else if left {
            t.remove
        } else {
            t.add
        };
        cell = cell
            .when(changed, |d| d.bg(gpui::Rgba { a: 0.09, ..color }))
            .text_color(color)
            .child(format!(
                "{number:>4}  {}",
                text.chars().take(1500).collect::<String>()
            ));
    }
    cell
}

fn change_targets(lines: &[Line<'_>], patch: &str, split: bool) -> Vec<usize> {
    let mut targets = Vec::new();
    let mut active = false;
    if split {
        for (i, line) in lines.iter().enumerate() {
            let changed = matches!(line, Line::Pair(_, _, true));
            if changed && !active {
                targets.push(i)
            }
            active = changed;
        }
    } else {
        let mut in_hunk = patch.starts_with('+');
        for (i, line) in patch.lines().take(1500).enumerate() {
            if line.starts_with("diff --git ") {
                in_hunk = false
            }
            if line.starts_with("@@ ") {
                in_hunk = true
            }
            let changed = in_hunk && line.starts_with(['+', '-']);
            if changed && !active {
                targets.push(i)
            }
            active = changed;
        }
    }
    targets
}

impl Workbench {
    pub(super) fn comparison(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools;
        let mut title = row().min_h(px(28.)).when(
            !(state.inline_diff
                && state.split
                && state.selected_stage.is_some()
                && state.conflicts.is_none()),
            |d| {
                d.child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(t.muted)
                        .child(if state.selected.is_empty() {
                            self.t("selectDiff")
                        } else {
                            state.selected.clone()
                        }),
                )
            },
        );
        let mut right = if state.inline_diff {
            column().flex_1().min_w_0().gap_1().p_2()
        } else {
            card(t).flex_1().min_w_0()
        };
        if state.diff_loading && state.diff_loading_slow {
            return right
                .child(title)
                .child(crate::ui::code_skeleton(t, Some(self.t("loading"))));
        }
        let mut diff = column()
            .id(("patch", state.serial))
            .track_scroll(&state.diff_scroll)
            .flex_1()
            .overflow_scroll()
            .font_family(crate::style::CODE)
            .when(state.diff_loading, |d| d.opacity(0.68));
        if let Some(blocks) = &state.conflicts {
            if blocks.is_empty() {
                return right.child(title).child(self.t("manualConflict"));
            }
            if let Some(choices) = blocks.iter().map(|b| b.choice).collect::<Option<Vec<_>>>() {
                let path = state.selected.clone();
                let detail = format!("{}\n{}", path, self.t("resolveHint"));
                title = title.child(button(t, "resolve", self.t("resolveFile"), true).on_click(
                    cx.listener(move |this, _, w, cx| {
                        let action = git::Action::Resolve(
                            path.clone(),
                            this.tools.patch.clone(),
                            choices.clone(),
                        );
                        this.git_confirm(action, detail.clone(), w, cx)
                    }),
                ));
            }
            for (i, block) in blocks.iter().enumerate() {
                let mut actions = row().my_2().child(format!("{} / {}", i + 1, blocks.len()));
                for (key, choice) in [
                    ("ours", Choice::Ours),
                    ("theirs", Choice::Theirs),
                    ("bothSides", Choice::Both),
                ] {
                    actions = actions.child(
                        button(t, (key, i), self.t(key), block.choice == Some(choice)).on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(b) = this
                                    .tools
                                    .conflicts
                                    .as_mut()
                                    .and_then(|blocks| blocks.get_mut(i))
                                {
                                    b.choice = Some(choice);
                                    cx.notify();
                                }
                            }),
                        ),
                    );
                }
                let side = |s: &str, color| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .p_2()
                        .bg(t.app)
                        .text_color(color)
                        .child(if s.is_empty() {
                            "∅".to_owned()
                        } else {
                            s.to_owned()
                        })
                };
                diff = diff.child(actions).child(
                    div()
                        .flex()
                        .flex_none()
                        .w_full()
                        .gap_2()
                        .child(side(&state.patch[block.ours.clone()], t.remove))
                        .child(side(&state.patch[block.theirs.clone()], t.add)),
                );
            }
        } else if !state.patch.is_empty() {
            let mut lines = if state.split {
                aligned(&state.patch)
            } else {
                vec![]
            };
            if state.inline_diff
                && state.selected_stage.is_some()
                && lines.iter().any(|line| matches!(line, Line::Pair(..)))
            {
                lines.retain(|line| !matches!(line,Line::Header(s) if !s.starts_with("@@ ")));
            }
            let targets = change_targets(&lines, &state.patch, state.split);
            if !targets.is_empty() {
                let count = targets.len();
                if let Some(&(added, deleted)) = state.git.as_ref().and_then(|r| {
                    r.stats
                        .get(&(state.selected_stage?, state.selected.clone()))
                }) {
                    title = title
                        .child(div().text_color(t.add).child(format!("+{added}")))
                        .child(div().text_color(t.remove).child(format!("-{deleted}")));
                }
                title = title.child(div().text_color(t.muted).child(format!(
                    "{} / {}",
                    state.hunk + 1,
                    count
                )));
                for (key, icon, next) in [
                    ("gitPreviousChange", "arrow-up", (state.hunk + count - 1) % count),
                    ("gitNextChange", "arrow-down", (state.hunk + 1) % count),
                ] {
                    let target = targets[next];
                    title = title.child(
                        row()
                            .id(key)
                            .px_1()
                            .cursor_pointer()
                            .tooltip(crate::shell::tip(self.t(key), t))
                            .child(crate::shell::symbol(icon, 13.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.hunk = next;
                                this.tools.diff_scroll.scroll_to_item(target);
                                cx.notify()
                            })),
                    );
                }
            }
            for (key, split) in [("sideBySide", true), ("unified", false)] {
                title = title.child(button(t, key, self.t(key), state.split == split).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.tools.split = split;
                        this.tools.hunk = 0;
                        this.tools.diff_scroll = gpui::ScrollHandle::new();
                        cx.notify();
                    }),
                ));
            }
            if state.patch.len() >= 256 * 1024
                || state
                    .patch
                    .lines()
                    .enumerate()
                    .any(|(i, line)| i >= 1500 || line.chars().nth(1500).is_some())
            {
                right = right.child(self.t("truncated"))
            }
            if state.split {
                for line in lines {
                    diff = diff.child(match line {
                        Line::Header(s) => div()
                            .flex_none()
                            .bg(t.app)
                            .text_color(t.muted)
                            .truncate()
                            .child(s.chars().take(1500).collect::<String>()),
                        Line::Pair(a, b, changed) => div()
                            .flex()
                            .w_full()
                            .flex_none()
                            .min_h(px(20.))
                            .child(cell(t, a, changed, true))
                            .child(cell(t, b, changed, false)),
                    });
                }
            } else {
                for line in state.patch.lines().take(1500) {
                    let color = if line.starts_with('+') {
                        t.add
                    } else if line.starts_with('-') {
                        t.remove
                    } else {
                        t.text
                    };
                    diff = diff.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_color(color)
                            .child(line.chars().take(1500).collect::<String>()),
                    );
                }
            }
        }
        if state.inline_diff
            && state.split
            && state.selected_stage.is_some()
            && state.conflicts.is_none()
        {
            let staged = state.selected_stage == Some(true);
            let left = if staged {
                "HEAD".to_owned()
            } else {
                self.t("indexLabel")
            };
            let right_label = self.t(if staged {
                "indexLabel"
            } else {
                "gitWorktreeBranches"
            });
            title = row()
                .child(
                    div()
                        .flex_1()
                        .child(format!("{left}   {}", state.selected))
                        .truncate(),
                )
                .child(
                    row()
                        .flex_1()
                        .child(div().flex_1().child(right_label))
                        .child(title),
                );
        }
        right.child(title).child(diff)
    }
}

#[test]
fn aligns_unequal_hunks_and_resets_line_numbers() {
    let rows =
        aligned("--- a/x\n+++ b/x\n@@ -5,3 +7,2 @@\n-one\n-two\n+三\n same\n@@ -15 +19 @@\n+tail");
    assert_eq!(rows[3], Line::Pair(Some((5, "one")), Some((7, "三")), true));
    assert_eq!(rows[4], Line::Pair(Some((6, "two")), None, true));
    assert_eq!(
        rows[5],
        Line::Pair(Some((7, "same")), Some((8, "same")), false)
    );
    assert_eq!(rows[7], Line::Pair(None, Some((19, "tail")), true));
}

#[test]
fn navigate_each_change_without_counting_file_headers() {
    let patch =
        "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -1,3 +1,3 @@\n-old\n+new\n same\n-end\n+next";
    let lines = aligned(patch);
    assert_eq!(change_targets(&lines, patch, true), vec![4, 6]);
    assert_eq!(change_targets(&lines, patch, false), vec![4, 7]);
}
