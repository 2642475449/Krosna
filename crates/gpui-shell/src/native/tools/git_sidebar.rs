use super::git_panel::SubmitSource;
use super::*;
use crate::ui::JoinRows;
use crate::{
    layout::Rect,
    shell::{symbol, tip},
    style::{CODE, ICON},
    ui::{self, button_state, tokens, ButtonVariant, ControlSize},
};
use git::{
    details::{self, LinkKind},
    Action,
};
use gpui::{
    canvas, fill, point, rgb, size, Bounds, FontWeight, MouseButton, PathBuilder, Rgba,
};
use std::path::Path;

pub(super) const SWIMLANE_WIDTH: f32 = 11.;
const SWIMLANE_CURVE_RADIUS: f32 = 5.;
pub(super) const ROW_HORIZONTAL_INSET: f32 = 4.;

pub(crate) fn graph_node(
    node: &details::Node,
    height: f32,
    bg: Rgba,
    highlighted: bool,
) -> Div {
    let links = node.links.clone();
    let lane = node.lane;
    let columns = node.columns;
    let color = rgb(node.color);
    let head = node.head;
    let merge = node.merge;
    let width = SWIMLANE_WIDTH * (columns + 1) as f32;
    div().flex_none().w(px(width)).h(px(height)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let top = bounds.top();
                let bottom = bounds.bottom();
                let mid = (top + bottom) * 0.5;
                let h = f32::from(bottom - top);
                let mid_rel = h * 0.5;
                let lane_x = |index: usize| {
                    bounds.left() + px(SWIMLANE_WIDTH * (index as f32 + 1.))
                };
                let p = |x: gpui::Pixels, y: gpui::Pixels| point(x, y);
                let circle = |window: &mut gpui::Window,
                              cx: gpui::Pixels,
                              cy: gpui::Pixels,
                              r: f32,
                              c: Rgba| {
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(cx - px(r), cy - px(r)),
                                size(px(r * 2.), px(r * 2.)),
                            ),
                            c,
                        )
                        .corner_radii(px(r)),
                    );
                };
                let r = SWIMLANE_CURVE_RADIUS.min(mid_rel);
                for link in &links {
                    let from = lane_x(link.from);
                    let to = lane_x(link.to);
                    let mut path = PathBuilder::stroke(px(1.));
                    match link.kind {
                        LinkKind::Up => {
                            path.move_to(p(from, top));
                            path.line_to(p(from, mid));
                        }
                        LinkKind::Down => {
                            path.move_to(p(from, mid));
                            path.line_to(p(from, bottom));
                        }
                        LinkKind::Join => {
                            let dir = if link.to < link.from { -1. } else { 1. };
                            let arc_r = SWIMLANE_WIDTH.min(mid_rel);
                            let k = arc_r * (1. - 0.5523);
                            path.move_to(p(from, top));
                            path.cubic_bezier_to(
                                p(from + px(dir * arc_r), mid),
                                p(from, top + px(mid_rel * 0.5523)),
                                p(from + px(dir * k), mid),
                            );
                            path.line_to(p(to, mid));
                        }
                        LinkKind::Fork => {
                            let dir = if link.to > link.from { 1. } else { -1. };
                            let arc_r = SWIMLANE_WIDTH.min(mid_rel);
                            let k = arc_r * (1. - 0.5523);
                            path.move_to(p(from, mid));
                            path.line_to(p(to - px(dir * arc_r), mid));
                            path.cubic_bezier_to(
                                p(to, bottom),
                                p(to - px(dir * k), mid),
                                p(to, bottom - px(mid_rel * 0.5523)),
                            );
                        }
                        LinkKind::Line => {
                            path.move_to(p(from, top));
                            if link.from != link.to {
                                let dir = if link.to < link.from { -1. } else { 1. };
                                path.line_to(p(from, mid - px(r)));
                                path.curve_to(p(from + px(dir * r), mid), p(from, mid));
                                path.line_to(p(to - px(dir * r), mid));
                                path.curve_to(p(to, mid + px(r)), p(to, mid));
                            }
                            path.line_to(p(to, bottom));
                        }
                    }
                    if let Ok(built) = path.build() {
                        window.paint_path(built, rgb(link.color));
                    }
                }
                let cx = lane_x(lane);
                let outer = if head {
                    7.
                } else if merge {
                    6.
                } else {
                    5.
                };
                let radius = if (head || merge) && highlighted {
                    outer
                } else {
                    outer - 1.
                };
                circle(window, cx, mid, outer + 1., bg);
                circle(window, cx, mid, radius, color);
                if head || merge {
                    circle(window, cx, mid, 4., bg);
                    if merge && !head {
                        circle(window, cx, mid, 2., color);
                    }
                }
            },
        )
        .size_full(),
    )
}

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
        let draft = self.commit_input().read(cx).text();
        self.submit_from(SubmitSource::Sidebar, draft, w, cx);
    }

    pub(crate) fn open_comparison(&mut self, action: Action, cx: &mut Context<Self>) {
        self.open_comparison_at(self.project.root.clone(), action, cx)
    }

    pub(crate) fn open_comparison_at(
        &mut self,
        root: std::path::PathBuf,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        if let Action::Diff(change) = &action {
            if change.code != 'U' {
                self.open_diff(change.clone(), cx);
                return;
            }
        }
        self.tools.page = None;
        self.tools.inline_diff = true;
        self.tools.commit_focus = false;
        self.tools.conflicts = None;
        self.tools.selected = match &action {
            Action::Diff(c) => {
                self.tools.selected_stage = Some(c.staged);
                c.path.clone()
            }
            Action::Show(hash) | Action::ShowFile(_, hash, _) => {
                self.tools.selected_stage = None;
                hash.clone()
            }
            _ => return,
        };
        self.load_comparison_at(root, action, cx)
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
            .when(r.x > crate::layout::RAIL, |d| {
                d.rounded_l(px(0.)).border_l(px(0.))
            })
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
            .child(self.comparison(cx))
    }
    pub(crate) fn git_sidebar(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools;
        let mut body = ui::panel(t)
            .absolute()
            .top(px(r.y))
            .left(px(r.x))
            .w(px(r.w))
            .h(px(r.h))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.tools.commit_focus {
                        this.tools.commit_focus = false;
                        cx.notify();
                    }
                }),
            );
        let branch = state.git.as_ref().map_or_else(
            || self.t("git"),
            |repo| {
                if repo.branch.is_empty() {
                    self.t("gitDetached")
                } else {
                    repo.branch.clone()
                }
            },
        );
        let (ahead, behind) = state
            .git
            .as_ref()
            .map_or((0, 0), |repo| (repo.ahead, repo.behind));
        let branch_open = matches!(
            self.chrome.menu,
            Some((crate::shell::Popup::Branches { .. }, ..))
        );
        body = body.child(
            ui::row()
                .h(px(36.))
                .px(px(8.))
                .gap(px(6.))
                .border_b_1()
                .border_color(t.sidebar_border)
                .child(
                    ui::row()
                        .id("git-branch")
                        .cursor_pointer()
                        .flex_1()
                        .min_w_0()
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(6.))
                        .rounded(px(tokens::RADIUS_CONTROL))
                        .when(branch_open, |d| d.bg(t.active))
                        .hover(move |s| s.bg(if branch_open { t.active } else { t.hover }))
                        .child(div().text_color(t.accent).child(symbol("git", 13.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(CODE)
                                .text_size(px(tokens::TEXT_LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(branch),
                        )
                        .when(ahead > 0 || behind > 0, |d| {
                            d.child(
                                ui::mono(
                                    t,
                                    format!(
                                        "{}{}",
                                        if ahead > 0 {
                                            format!("↑{ahead} ")
                                        } else {
                                            String::new()
                                        },
                                        if behind > 0 {
                                            format!("↓{behind}")
                                        } else {
                                            String::new()
                                        }
                                    )
                                    .trim()
                                    .to_owned(),
                                )
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                            )
                        })
                        .child(div().text_color(t.tertiary).child(symbol("down", 9.)))
                        .map(|d| self.menu_button(d, crate::shell::MenuTrigger::Branches(false), cx)),
                )
                .child(
                    ui::icon_button(
                        t,
                        "git-refresh",
                        ControlSize::IconSm,
                        div()
                            .font_family(ICON)
                            .text_size(px(12.))
                            .text_color(t.muted)
                            .child("\u{e72c}"),
                    )
                    .size(px(24.))
                    .tooltip(tip(self.t("refresh"), t))
                    .when(!state.git_busy, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| this.refresh_chrome(cx)))
                    }),
                )
                .child(
                    ui::icon_button(
                        t,
                        "git-more",
                        ControlSize::IconSm,
                        div().text_color(t.muted).child("⋯"),
                    )
                    .size(px(24.))
                    .tooltip(tip(self.t("openChanges"), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.section = Section::Changes;
                        this.action(Command::Git, cx)
                    })),
                ),
        );
        let Some(repo) = &state.git else {
            if state.git_busy {
                return body.child(
                    div()
                        .p_4()
                        .text_size(px(tokens::TEXT_LABEL))
                        .text_color(t.muted)
                        .child(self.t("loading")),
                );
            }
            return body.child(
                ui::col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_5()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(self.t("gitInitTitle")),
                    )
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .text_color(t.muted)
                            .child(self.t("gitInitDescription")),
                    )
                    .child(
                        ui::button(
                            t,
                            "git-init-repo",
                            ButtonVariant::Primary,
                            ControlSize::Regular,
                            self.t("gitInitAction"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.git_run(Action::Init, cx))),
                    ),
            );
        };
        let mut tabs = ui::row()
            .h(px(32.))
            .px(px(6.))
            .border_b_1()
            .border_color(t.sidebar_border);
        let badge_idle_bg = Rgba { a: 0.12, ..t.muted };
        let badge_active_bg = Rgba {
            a: 0.14,
            ..t.accent
        };
        for (key, graph) in [("gitChangesPanel", false), ("gitGraphPanel", true)] {
            let active = state.graph == graph;
            let highlight_badge = active && repo.changed_files > 0;
            tabs = tabs.child(
                ui::row()
                    .id(key)
                    .relative()
                    .cursor_pointer()
                    .h_full()
                    .flex_1()
                    .justify_center()
                    .gap(px(6.))
                    .text_size(px(tokens::TEXT_LABEL))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { t.text } else { t.muted })
                    .hover(move |s| s.text_color(t.text))
                    .child(self.t(key))
                    .when(!graph, |d| {
                        d.child(
                            ui::row()
                                .justify_center()
                                .min_w(px(18.))
                                .h(px(16.))
                                .px(px(5.))
                                .rounded_full()
                                .bg(if highlight_badge {
                                    badge_active_bg
                                } else {
                                    badge_idle_bg
                                })
                                .font_family(CODE)
                                .text_size(px(tokens::TEXT_BADGE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if highlight_badge { t.accent } else { t.muted })
                                .child(repo.changed_files.to_string()),
                        )
                    })
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(10.))
                                .right(px(10.))
                                .h(px(2.))
                                .rounded_t(px(2.))
                                .bg(t.accent),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.graph = graph;
                        this.tools.commit_focus = false;
                        if !graph {
                            this.tools.graph_state.clear_hover();
                        }
                        cx.notify()
                    })),
            );
        }
        body = body.child(tabs);
        if state.graph {
            return body.child(self.history_list(repo, r, cx));
        }
        let staged_count = repo.changes.iter().filter(|c| c.staged).count();
        let total_count = repo.changes.len();
        let plan =
            SubmitSource::Sidebar.plan(repo, state.git_busy, &self.commit_input().read(cx).text());
        let enabled = plan.action.is_some();
        let mixed_changes = staged_count > 0 && staged_count < total_count;
        let scope_label = commit_scope_label(staged_count, total_count, |key| self.t(key));
        let commit_label = self.t(plan.label);
        let composer_divider = Rgba {
            a: 0.55,
            ..t.sidebar_border
        };
        let composer = ui::col()
            .p(px(8.))
            .gap(px(8.))
            .border_b_1()
            .border_color(t.sidebar_border)
            .child(
                ui::col()
                    .id("commit-input")
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .border_1()
                    .border_color(if state.commit_focus {
                        t.accent
                    } else {
                        t.sidebar_border
                    })
                    .bg(t.panel)
                    // Input 会阻止鼠标事件冒泡，先在捕获阶段同步工作台焦点。
                    .capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                        if event.button == MouseButton::Left && !this.tools.commit_focus {
                            this.tools.commit_focus = true;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().px(px(6.)).pt(px(4.)).child(self.commit_input().clone()))
                    .child(
                        ui::row()
                            .pl(px(10.))
                            .pr(px(6.))
                            .pt(px(4.))
                            .pb(px(5.))
                            .gap(px(8.))
                            .border_t_1()
                            .border_color(composer_divider)
                            .justify_between()
                            .child(
                                ui::mono(t, scope_label)
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(if mixed_changes { t.accent } else { t.tertiary })
                                    .when(mixed_changes, |d| d.font_weight(FontWeight::MEDIUM)),
                            )
                            .child(self.commit_ai_controls(total_count > 0, cx)),
                    ),
            )
            .child(
                button_state(
                    t,
                    "sidebar-submit",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    !enabled,
                    ui::row()
                        .gap(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("✓")
                        .child(commit_label),
                )
                .w_full()
                .tooltip(tip(self.t("gitCommitShortcut"), t))
                .when(enabled, |d| {
                    d.on_click(cx.listener(|this, _, w, cx| this.sidebar_commit(w, cx)))
                }),
            );
        body = body.child(composer);
        let mut list = column()
            .flex_1()
            .id("git-files")
            .px(px(6.))
            .py(px(6.))
            .overflow_y_scroll()
            .when(repo.changes.is_empty(), |d| {
                d.child(
                    ui::col()
                        .items_center()
                        .justify_center()
                        .py(px(40.))
                        .gap_2()
                        .text_color(t.tertiary)
                        .child(symbol("check", 20.))
                        .child(
                            div()
                                .text_size(px(tokens::TEXT_LABEL))
                                .child(self.t("gitNoChanges")),
                        ),
                )
            });
        let section_badge_bg = Rgba { a: 0.10, ..t.muted };
        for (group, key) in ["gitStagedSection", "gitChangesSection", "gitUntrackedSection"]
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
            let entries = entries.collect::<Vec<_>>();
            let count = entries.len();
            if count == 0 {
                continue;
            }
            let folded = state.folded[group];
            let batch_enabled = !repo.blocked && !state.git_busy;
            let batch_action = if group == 0 {
                Action::UnstageAll
            } else {
                Action::StageAll
            };
            list = list.child(
                ui::row()
                    .id(("group", group))
                    .group("git-section-header")
                    .cursor_pointer()
                    .h(px(28.))
                    .px(px(6.))
                    .mt(px(4.))
                    .gap(px(6.))
                    .text_size(px(tokens::TEXT_LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.muted)
                    .hover(move |s| s.text_color(t.text))
                    .child(symbol(if folded { "right" } else { "down" }, 9.))
                    .child(div().flex_1().truncate().child(self.t(key)))
                    .when(batch_enabled, |d| {
                        d.child(
                            ui::icon_button(
                                t,
                                ("group-batch", group),
                                ControlSize::IconSm,
                                symbol(if group == 0 { "min" } else { "plus" }, 12.),
                            )
                            .size(px(20.))
                            .invisible()
                            .group_hover("git-section-header", |s| s.visible())
                            .tooltip(tip(self.t(batch_action.label()), t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.git_run(batch_action.clone(), cx);
                            })),
                        )
                    })
                    .child(
                        ui::row()
                            .justify_center()
                            .min_w(px(18.))
                            .h(px(16.))
                            .px(px(6.))
                            .rounded_full()
                            .bg(section_badge_bg)
                            .font_family(CODE)
                            .text_size(px(tokens::TEXT_BADGE))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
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
            let background = |index: usize| {
                let (_, c) = *entries.get(index)?;
                let selected = self.diff.as_ref().is_some_and(|d| d.change == *c)
                    || state.inline_diff
                        && state.selected == c.path
                        && state.selected_stage == Some(c.staged);
                selected.then_some(t.active)
            };
            for (index, &(i, c)) in entries.iter().enumerate() {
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
                let selected = background(index).is_some();
                let color = if group == 2 {
                    t.tertiary
                } else {
                    match c.code {
                        'A' => t.green,
                        'M' => t.yellow,
                        'D' | 'U' => t.danger,
                        'R' | 'T' => t.accent,
                        _ => t.muted,
                    }
                };
                let unstaged_deleted = !c.staged && c.code == 'D';
                let has_parent = !parent.is_empty();
                let mut line = ui::row()
                    .id(("git-file", i))
                    .join_rows("git-change-row", index, background, t.hover)
                    .h(px(28.))
                    .gap(px(6.))
                    .px(px(6.))
                    .when(selected, |d| d.bg(t.active))
                    .hover(move |d| d.bg(if selected { t.active } else { t.hover }));
                line = line.child(
                    ui::row()
                        .id(("show", i))
                        .flex_1()
                        .min_w_0()
                        .gap(px(6.))
                        .cursor_pointer()
                        .tooltip(tip(c.path.clone(), t))
                        .child(crate::file_icons::icon(path, false, false, t))
                        .child(
                            div()
                                .when(has_parent, |d| d.max_w(px((r.w * 0.55).max(80.))))
                                .when(!has_parent, |d| d.flex_1())
                                .min_w_0()
                                .truncate()
                                .text_size(px(tokens::TEXT_BODY))
                                .when(unstaged_deleted, |d| d.line_through().opacity(0.5))
                                .child(name),
                        )
                        .when(has_parent, |d| {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(t.tertiary)
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .child(parent),
                            )
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_comparison(diff.clone(), cx)
                        })),
                );
                if let Some(&(a, d)) = repo.stats.get(&(c.staged, c.path.clone())) {
                    line = line
                        .when(a > 0, |l| {
                            l.child(
                                ui::mono(t, format!("+{a}"))
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(t.green),
                            )
                        })
                        .when(d > 0, |l| {
                            l.child(
                                ui::mono(t, format!("-{d}"))
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(t.danger),
                            )
                        });
                }
                // 状态和操作共用同一列，悬停时不挤压文件名和增删统计。
                let enabled = !repo.blocked && !state.git_busy;
                let badge = div()
                    .font_family(CODE)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .text_size(px(tokens::TEXT_MICRO))
                    .when(enabled, |d| {
                        d.group_hover("git-change-row", |s| s.invisible())
                    })
                    .child(if group == 2 {
                        "U".to_owned()
                    } else {
                        c.code.to_string()
                    });
                let mut slot = ui::row()
                    .relative()
                    .size(px(20.))
                    .justify_center()
                    .child(badge);
                if enabled {
                    slot = slot.child(
                        ui::row()
                            .id(("stage", i))
                            .absolute()
                            .inset_0()
                            .justify_center()
                            .cursor_pointer()
                            .rounded_sm()
                            .invisible()
                            .group_hover("git-change-row", |s| s.visible())
                            .hover(move |d| d.bg(t.active))
                            .tooltip(tip(self.t(toggle.label()), t))
                            .child(symbol(if c.staged { "min" } else { "plus" }, 13.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.git_run(toggle.clone(), cx);
                            })),
                    );
                }
                line = line.child(slot);
                list = list.child(line);
            }
        }
        body.child(list)
    }
}

fn commit_scope_label(
    staged_count: usize,
    total_count: usize,
    t: impl Fn(&str) -> String,
) -> String {
    if staged_count > 0 && staged_count < total_count {
        t("gitCommitScopeStagedOnly").replace("{{count}}", &staged_count.to_string())
    } else if staged_count > 0 {
        t("gitCommitScopeStaged").replace("{{count}}", &staged_count.to_string())
    } else if total_count > 0 {
        t("gitCommitScopeAll").replace("{{count}}", &total_count.to_string())
    } else {
        t("gitCommitShortcut")
    }
}

#[cfg(test)]
mod tests {
    use super::commit_scope_label;

    #[test]
    fn commit_scope_label_matches_change_state_across_locales() {
        for i in 0..3 {
            let labels = crate::style::locale(i);
            let t = |k: &str| labels[k].as_str().unwrap_or_default().to_owned();
            for (staged, total, expected_key, expected_count) in [
                (1, 3, "gitCommitScopeStagedOnly", "1"),
                (2, 2, "gitCommitScopeStaged", "2"),
                (0, 3, "gitCommitScopeAll", "3"),
                (0, 0, "gitCommitShortcut", "0"),
            ] {
                let text = commit_scope_label(staged, total, t);
                let expected = t(expected_key).replace("{{count}}", expected_count);
                assert_eq!(text, expected, "locale {i} ({staged}/{total})");
                assert!(!text.contains("{{"), "locale {i} ({staged}/{total}): {text}");
            }
        }
    }
}
