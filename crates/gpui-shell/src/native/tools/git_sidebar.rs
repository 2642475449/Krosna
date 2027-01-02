use super::git_panel::SubmitSource;
use super::*;
use crate::ui::JoinRows;
use crate::{
    layout::Rect,
    shell::{symbol, tip, Popup},
    ui::{self, button_state, tokens, ButtonVariant, ControlSize},
};
use git::{
    details::{self, LinkKind},
    Action, CommitMode,
};
use gpui::{
    canvas, fill, point, rgb, size, Bounds, FontWeight, MouseButton, PathBuilder, Rgba,
};
use std::path::Path;

pub(crate) const PANEL_INSET: f32 = 10.;
pub(crate) const HEADER_HEIGHT: f32 = 36.;
pub(super) const TAB_HEIGHT: f32 = 32.;
pub(super) const TOOL_ICON: f32 = 16.;
pub(super) const TOOL_BUTTON: f32 = 24.;
const CHEVRON: f32 = 12.;

// DirectWrite's GPUI font loader expects an unpacked font, not the WOFF2 container.
#[cfg(windows)]
fn geist_bytes() -> windows::core::Result<Vec<u8>> {
    use windows::Win32::Graphics::DirectWrite::*;
    let data = include_bytes!("../../../../native-editor/assets/geist-mono-latin-400-normal.woff2");
    // The stream owns the fragment. Copy it before releasing its context.
    unsafe {
        let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let stream = factory.UnpackFontFile(
            DWRITE_CONTAINER_TYPE_WOFF2, data.as_ptr().cast(), data.len() as u32,
        )?;
        let len = stream.GetFileSize()?;
        let mut ptr = std::ptr::null_mut();
        let mut context = std::ptr::null_mut();
        stream.ReadFileFragment(&mut ptr, 0, len, &mut context)?;
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize).to_vec();
        stream.ReleaseFileFragment(context);
        Ok(bytes)
    }
}

pub(super) fn sidebar_mono(cx: &gpui::App) -> &'static str {
    static FAMILY: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    FAMILY.get_or_init(|| {
        #[cfg(windows)]
        if let Ok(bytes) = geist_bytes() {
            if cx.text_system().add_fonts(vec![bytes.into()]).is_ok() {
                return "Geist Mono";
            }
        }
        crate::style::CODE
    })
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Commit(CommitMode),
    Push,
    Pull,
    Sync,
    None,
}

#[derive(Clone, Copy)]
enum MenuAction {
    Run(Choice),
    Fetch,
    RemoteForm,
}

type MenuRow = Option<(&'static str, MenuAction)>;

fn git_menu_rows(kind: Popup) -> &'static [MenuRow] {
    use MenuAction::*;
    match kind {
        Popup::GitActions => &[
            Some(("gitCommit", Run(Choice::Commit(CommitMode::Normal)))),
            Some(("gitCommitAmend", Run(Choice::Commit(CommitMode::Amend)))),
            None,
            Some(("gitCommitAndPush", Run(Choice::Commit(CommitMode::Push)))),
            Some(("gitCommitAndSync", Run(Choice::Commit(CommitMode::Sync)))),
        ],
        Popup::GitMore => &[
            Some(("gitFetchUpdates", Fetch)),
            Some(("push", Run(Choice::Push))),
            Some(("gitPullShort", Run(Choice::Pull))),
            Some(("gitSyncChanges", Run(Choice::Sync))),
            None,
            Some(("gitAddRemote", RemoteForm)),
            Some(("gitManageRemote", RemoteForm)),
            Some(("gitSetUpstream", RemoteForm)),
            Some(("gitPublish", RemoteForm)),
        ],
        _ => &[],
    }
}

pub(crate) fn git_menu_height(kind: Popup) -> f32 {
    git_menu_rows(kind).iter().map(|row| {
        if row.is_some() { tokens::MENU_ITEM_H } else { 9. }
    }).sum()
}

impl MenuAction {
    fn enabled(self, repo: &git::Snapshot, busy: bool, draft: &str) -> bool {
        match self {
            Self::Run(choice) => choice.action(repo, busy, draft).is_some(),
            Self::Fetch | Self::RemoteForm => !busy,
        }
    }
}

impl Choice {
    fn primary(repo: &git::Snapshot) -> Self {
        if repo.finish_merge || !repo.changes.is_empty() {
            return Self::Commit(CommitMode::Normal);
        }
        match (repo.target.is_some(), repo.ahead > 0, repo.behind > 0) {
            (true, true, true) => Self::Sync,
            (true, true, false) => Self::Push,
            (true, false, true) => Self::Pull,
            _ => Self::None,
        }
    }

    fn action(self, repo: &git::Snapshot, busy: bool, draft: &str) -> Option<Action> {
        let remote = repo.target.is_some() && !repo.blocked && !busy;
        let clean = repo.changes.is_empty();
        match self {
            Self::Push if remote && repo.ahead > 0 => Some(Action::Push),
            Self::Pull if remote && clean => Some(Action::Pull),
            Self::Sync if remote && clean && (repo.ahead > 0 || repo.behind > 0) => Some(Action::Sync),
            Self::Commit(mode) => {
                match mode {
                    CommitMode::Amend if repo.blocked || repo.head_oid.is_none() => return None,
                    CommitMode::Push | CommitMode::Sync if !remote => return None,
                    CommitMode::Sync if repo.changes.iter().any(|c| c.staged)
                        && repo.changes.iter().any(|c| !c.staged) => return None,
                    _ => {}
                }
                let mut action = SubmitSource::Sidebar.plan(repo, busy, draft).action?;
                if let Action::Commit { mode: value, .. } = &mut action {
                    *value = mode;
                }
                Some(action)
            }
            _ => None,
        }
    }
}

pub(super) fn runs_directly(action: &Action, finish_merge: bool) -> bool {
    match action {
        Action::Fetch | Action::Push | Action::Pull => true,
        Action::Commit { mode: CommitMode::Normal, .. } => !finish_merge,
        _ => false,
    }
}

fn action_drives_submit(action: &Action) -> bool {
    matches!(
        action,
        Action::Commit { .. } | Action::Push | Action::Pull | Action::Sync
    )
}

fn loading_icon(size: f32, color: Rgba) -> impl IntoElement {
    ui::rotating_icon(
        gpui::svg()
            .data(include_bytes!("../voice/loading.svg").as_slice())
            .size(px(size))
            .text_color(color),
    )
}

fn fetch_hint(repo: &git::Snapshot, t: impl Fn(&str) -> String) -> String {
    let Some(upstream) = repo.upstream.as_deref().filter(|_| repo.target.is_some()) else {
        return t("gitFetchUpdates");
    };
    let key = if repo.upstream_matches_head {
        "gitFetchSynced"
    } else if repo.ahead > 0 || repo.behind > 0 {
        "gitFetchCounts"
    } else {
        return t("gitFetchUpdates");
    };
    t(key)
        .replace("{{ahead}}", &repo.ahead.to_string())
        .replace("{{behind}}", &repo.behind.to_string())
        .replace("{{upstream}}", upstream)
}

impl Workbench {
    fn git_fetch_hint(&self, repo: &git::Snapshot) -> String {
        if matches!(self.tools.git_active, Some(Action::Fetch)) {
            self.t("gitFetchWorking")
        } else {
            fetch_hint(repo, |key| self.t(key))
        }
    }

    pub(crate) fn git_branch_label(&self, repo: &git::Snapshot) -> String {
        if repo.branch.is_empty() {
            self.t("gitDetached")
        } else {
            repo.branch.clone()
        }
    }

    pub(crate) fn git_branch_counts(&self, cx: &gpui::App) -> Option<Div> {
        let repo = self.tools.git.as_ref()?;
        let (ahead, behind) = (repo.ahead, repo.behind);
        let t = self.theme;
        (ahead > 0 || behind > 0).then(|| {
            ui::row()
                .flex_shrink_0()
                .gap(px(3.))
                .font_family(sidebar_mono(cx))
                .text_size(px(tokens::TEXT_MICRO))
                .when(ahead > 0, |d| {
                    d.child(div().text_color(t.add).child(format!("↑{ahead}")))
                })
                .when(behind > 0, |d| {
                    d.child(div().text_color(t.remove).child(format!("↓{behind}")))
                })
        })
    }

    pub(crate) fn commit_input(&self) -> &Entity<Input> {
        &self.tools.fields[0]
    }
    pub(crate) fn sidebar_commit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.run_sidebar_choice(Choice::Commit(CommitMode::Normal), w, cx);
    }

    fn run_sidebar_choice(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.tools.git.as_ref() else { return };
        let draft = self.commit_input().read(cx).text();
        let Some(action) = choice.action(repo, self.tools.git_busy, &draft) else { return };
        if runs_directly(&action, repo.finish_merge) {
            self.git_run(action, cx);
            return;
        }
        let mut details = Vec::new();
        if let Action::Commit { message, stage_all, .. } = &action {
            if stage_all.is_some() {
                details.push(self.t("gitStageAllCommitConfirmContent")
                    .replace("{{count}}", &repo.changes.len().to_string()));
            }
            details.push(message.clone());
        }
        if matches!(choice, Choice::Sync | Choice::Commit(CommitMode::Sync)) {
            details.push(self.t("gitSyncHint"));
        }
        self.git_confirm(action, details.join("\n"), w, cx);
    }

    fn select_git_view(&mut self, graph: bool, cx: &mut Context<Self>) {
        self.tools.graph = graph;
        self.tools.commit_focus = false;
        if !graph {
            self.tools.graph_state.clear_hover();
        }
        cx.notify();
    }

    pub(crate) fn git_menu_keys(&self, kind: Popup, cx: &Context<Self>) -> Vec<Option<&'static str>> {
        let draft = self.commit_input().read(cx).text();
        git_menu_rows(kind).iter().map(|row| {
            let (key, action) = (*row)?;
            let repo = self.tools.git.as_ref()?;
            action.enabled(repo, self.tools.git_busy, &draft).then_some(key)
        }).collect()
    }

    pub(crate) fn git_menu_action(&mut self, kind: Popup, key: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.chrome.menu, Some((active, ..)) if active == kind) {
            return;
        }
        let Some((_, action)) = git_menu_rows(kind).iter().flatten().find(|(k, _)| *k == key) else { return };
        self.chrome.menu = None;
        cx.notify();
        if self.tools.git.is_none() || self.tools.git_busy {
            return;
        }
        match *action {
            MenuAction::Run(choice) => self.run_sidebar_choice(choice, w, cx),
            MenuAction::Fetch => self.git_run(Action::Fetch, cx),
            MenuAction::RemoteForm => self.open_remote_form(key, cx),
        }
    }

    pub(crate) fn git_menu(&self, kind: Popup, mut menu: gpui::Stateful<Div>, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme;
        for (row, active) in git_menu_rows(kind).iter().zip(self.git_menu_keys(kind, cx)) {
            let Some((key, _)) = *row else {
                menu = menu.child(div().flex_shrink_0().h(px(1.)).my(px(4.)).mx(px(8.)).bg(t.card_border));
                continue;
            };
            menu = menu.child(
                ui::menu_item_with_disabled(t, key, active.is_none())
                    .flex_shrink_0()
                    .when(active.is_some() && self.chrome.menu_key == active, |d| d.bg(t.hover))
                    .map(|d| {
                        if let (Some((_, MenuAction::Fetch)), Some(repo)) = (row, &self.tools.git) {
                            let label = self.git_fetch_hint(repo);
                            d.child(div().flex_1().min_w_0().truncate().child(label.clone()))
                                .tooltip(tip(label, t))
                        } else {
                            d.child(self.t(key))
                        }
                    })
                    .when(active.is_some(), |d| d.on_click(cx.listener(move |this, _, w, cx| {
                        this.git_menu_action(kind, key, w, cx);
                    }))),
            );
        }
        menu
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
        let mono = sidebar_mono(cx);
        let state = &self.tools;
        let mut body = ui::panel(t)
            .absolute()
            .top(px(r.y))
            .left(px(r.x))
            .w(px(r.w))
            .h(px(r.h))
            .p(px(PANEL_INSET))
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
        let branch = state
            .git
            .as_ref()
            .map_or_else(|| self.t("git"), |repo| self.git_branch_label(repo));
        let branch_open = matches!(
            self.chrome.menu,
            Some((crate::shell::Popup::Branches { above_status: false }, ..))
        );
        body = body.child(
            ui::row()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .px(px(8.))
                .gap(px(6.))
                .border_b_1()
                .border_color(t.sidebar_border)
                .child(
                    ui::row()
                        .id("git-branch")
                        .cursor_pointer()
                        .flex_shrink(1.)
                        .min_w_0()
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(6.))
                        .rounded(px(tokens::RADIUS_CONTROL))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .when(branch_open, |d| d.bg(t.active).border_color(
                            details::mix_rgba(t.accent, t.border, 0.24)
                        ))
                        .hover(move |s| s.bg(if branch_open { t.active } else { t.hover }))
                        .child(div().flex_shrink_0().text_color(t.text).child(symbol("git", TOOL_ICON)))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(tokens::TEXT_BODY))
                                .line_height(px(tokens::TEXT_BODY * 1.2))
                                .font_weight(FontWeight::NORMAL)
                                .child(branch),
                        )
                        .children(self.git_branch_counts(cx))
                        .child(div().flex_shrink_0().text_color(t.muted).child(
                            symbol(if branch_open { "up" } else { "down" }, CHEVRON)
                        ))
                        .map(|d| self.menu_button(d, crate::shell::MenuTrigger::Branches(false), cx)),
                )
                .child(div().flex_1())
                .child(
                    ui::icon_button(
                        t,
                        "git-refresh",
                        ControlSize::IconSm,
                        if state.git_busy
                            && matches!(state.git_active.as_ref(), Some(Action::Refresh | Action::Fetch))
                        {
                            loading_icon(TOOL_ICON, t.muted).into_any_element()
                        } else {
                            div()
                                .text_color(t.muted)
                                .child(symbol("reload", TOOL_ICON))
                                .into_any_element()
                        },
                    )
                    .size(px(TOOL_BUTTON))
                    .flex_shrink_0()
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
                        div().text_color(t.muted).child(symbol("more", TOOL_ICON)),
                    )
                    .size(px(TOOL_BUTTON))
                    .flex_shrink_0()
                    .tooltip(tip(self.t("gitMore"), t))
                    .when(state.git.is_some(), |d| {
                        let left = r.x + r.w - PANEL_INSET - 8. - TOOL_BUTTON;
                        let top = r.y + PANEL_INSET + HEADER_HEIGHT;
                        self.menu_button(d, crate::shell::MenuTrigger::GitMore(left, top), cx)
                    })
                    .when(state.git.is_none(), |d| d.opacity(0.5)),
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
            .h(px(TAB_HEIGHT))
            .flex_shrink_0()
            .px(px(6.))
            .border_b_1()
            .border_color(t.sidebar_border);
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
                        d.child(ui::inline_count_badge(t, repo.changed_files, highlight_badge))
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
                        this.select_git_view(graph, cx)
                    })),
            );
        }
        body = body.child(tabs);
        if state.graph {
            return body.child(self.history_list(repo, r, cx));
        }
        let staged_count = repo.changes.iter().filter(|c| c.staged).count();
        let total_count = repo.changes.len();
        let (ahead, behind) = (repo.ahead, repo.behind);
        let choice = Choice::primary(repo);
        let draft = self.commit_input().read(cx).text();
        let enabled = choice.action(repo, state.git_busy, &draft).is_some();
        let active_submit = state
            .git_busy
            .then_some(state.git_active.as_ref())
            .flatten()
            .filter(|a| action_drives_submit(a));
        let loading = active_submit.is_some();
        let mixed_changes = staged_count > 0 && staged_count < total_count;
        let scope_label = commit_scope_label(staged_count, total_count, |key| self.t(key));
        let commit_label = match (active_submit, choice) {
            (Some(Action::Push), Choice::Push) => format!("{} {ahead}", self.t("push")),
            (Some(Action::Pull), Choice::Pull) => format!("{} {behind}", self.t("gitPullShort")),
            (Some(Action::Sync), Choice::Sync) => {
                format!("{} ↑{ahead} ↓{behind}", self.t("gitSync"))
            }
            (Some(active), _) => self.t(active.label()),
            (None, Choice::Push) => format!("{} {ahead}", self.t("push")),
            (None, Choice::Pull) => format!("{} {behind}", self.t("gitPullShort")),
            (None, Choice::Sync) => format!("{} ↑{ahead} ↓{behind}", self.t("gitSync")),
            (None, Choice::None) => self.t("gitNoChanges"),
            (None, Choice::Commit(_)) => {
                self.t(SubmitSource::Sidebar.plan(repo, state.git_busy, &draft).label)
            }
        };
        let commit_content = ui::row()
            .min_w_0()
            .gap(px(6.))
            .text_size(px(tokens::TEXT_BODY))
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_none().child(if loading {
                loading_icon(14., t.on_primary).into_any_element()
            } else {
                choice_icon(choice).into_any_element()
            }))
            .child(div().min_w_0().truncate().child(commit_label));
        let filled_split = enabled || loading;
        let outer_radius = px(tokens::RADIUS_CONTROL);
        let segment_radius = if filled_split {
            outer_radius
        } else {
            px(tokens::RADIUS_CONTROL - 1.)
        };
        let left_radii = gpui::Corners {
            top_left: segment_radius,
            top_right: px(0.),
            bottom_right: px(0.),
            bottom_left: segment_radius,
        };
        let right_radii = gpui::Corners {
            top_left: px(0.),
            top_right: segment_radius,
            bottom_right: segment_radius,
            bottom_left: px(0.),
        };
        let menu_disabled = state.git_busy || repo.blocked && !repo.finish_merge;
        let more = commit_split_segment(
            t,
            "git-actions",
            enabled,
            menu_disabled,
            loading,
            right_radii,
            symbol("down", 12.),
        )
        .w(px(32.))
        .flex_shrink_0()
        .when(!menu_disabled, |d| {
            self.menu_button(d, crate::shell::MenuTrigger::GitActions, cx)
        });
        let split_divider = div()
            .w(px(1.))
            .h_full()
            .flex_shrink_0()
            .bg(split_divider_color(t, filled_split));
        let (not_ready_bg, not_ready_border, _) = not_ready_colors(t);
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
                ui::row()
                    .w_full()
                    .h(px(ControlSize::Regular.height()))
                    .rounded(outer_radius)
                    .overflow_hidden()
                    .when(!filled_split, |d| {
                        d.bg(not_ready_bg).border_1().border_color(not_ready_border)
                    })
                    .child(
                        commit_split_segment(
                            t,
                            "sidebar-submit",
                            enabled,
                            !enabled,
                            loading,
                            left_radii,
                            commit_content,
                        )
                        .px_3()
                        .flex_1()
                        .min_w_0()
                        .when(matches!(choice, Choice::Commit(_)), |d| {
                            d.tooltip(tip(self.t("gitCommitShortcut"), t))
                        })
                        .when(enabled, |d| {
                            d.on_click(cx.listener(move |this, _, w, cx| {
                                this.run_sidebar_choice(choice, w, cx)
                            }))
                        }),
                    )
                    .child(split_divider)
                    .child(more),
            );
        body = body.child(composer);
        if repo.rebase_in_progress {
            let conflict_count = repo.changes.iter().filter(|c| c.code == 'U').count();
            let can_continue = repo.finish_rebase() && !state.git_busy;
            let can_abort = !state.git_busy;
            body = body.child(
                ui::col()
                    .px(px(8.))
                    .py(px(6.))
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(t.sidebar_border)
                    .child(
                        ui::row()
                            .gap(px(6.))
                            .child(
                                ui::button_state(
                                    t,
                                    "rebase-continue",
                                    ButtonVariant::Primary,
                                    ControlSize::Compact,
                                    !can_continue,
                                    div().truncate().child(self.t("gitContinueRebase")),
                                )
                                .flex_1()
                                .min_w_0()
                                .when(can_continue, |d| {
                                    d.on_click(cx.listener(|this, _, w, cx| {
                                        this.git_confirm(Action::RebaseContinue, String::new(), w, cx)
                                    }))
                                }),
                            )
                            .child(
                                ui::button_state(
                                    t,
                                    "rebase-abort",
                                    ButtonVariant::Danger,
                                    ControlSize::Compact,
                                    !can_abort,
                                    div().truncate().child(self.t("gitAbortRebase")),
                                )
                                .flex_1()
                                .min_w_0()
                                .when(can_abort, |d| {
                                    d.on_click(cx.listener(|this, _, w, cx| {
                                        this.git_confirm(Action::RebaseAbort, String::new(), w, cx)
                                    }))
                                }),
                            ),
                    )
                    .when(conflict_count > 0, |d| {
                        let hint = self
                            .t("gitRebaseBlockedByConflicts")
                            .replace("{{count}}", &conflict_count.to_string());
                        d.child(
                            ui::row()
                                .gap(px(5.))
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.danger)
                                .child(symbol("warning", 11.))
                                .child(div().flex_1().min_w_0().truncate().child(hint)),
                        )
                    }),
            );
        }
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
        for (group, key) in [
            "gitConflictsSection",
            "gitStagedSection",
            "gitChangesSection",
            "gitUntrackedSection",
        ]
        .into_iter()
        .enumerate()
        {
            let is_conflict_group = group == 0;
            let entries = repo.changes.iter().enumerate().filter(|(_, c)| {
                group
                    == if c.code == 'U' {
                        0
                    } else if c.staged {
                        1
                    } else if c.code == 'A' {
                        3
                    } else {
                        2
                    }
            });
            let entries = entries.collect::<Vec<_>>();
            let count = entries.len();
            if count == 0 {
                continue;
            }
            let folded = state.folded[group];
            let batch_enabled = !is_conflict_group && !repo.blocked && !state.git_busy;
            let batch_action = if group == 1 {
                Action::UnstageAll
            } else {
                Action::StageAll
            };
            let count_badge = if is_conflict_group {
                ui::inline_count_badge(t, count, false)
                    .bg(ui::mix_color(t.panel, t.danger, 0.14))
                    .text_color(t.danger)
            } else {
                ui::inline_count_badge(t, count, false)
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
                    .text_color(if is_conflict_group { t.danger } else { t.muted })
                    .hover(move |s| s.text_color(if is_conflict_group { t.danger } else { t.text }))
                    .child(symbol(if folded { "right" } else { "down" }, 9.))
                    .child(div().flex_1().truncate().child(self.t(key)))
                    .when(batch_enabled, |d| {
                        d.child(
                            ui::icon_button(
                                t,
                                ("group-batch", group),
                                ControlSize::IconSm,
                                symbol(if group == 1 { "min" } else { "check" }, 12.),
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
                    .child(count_badge)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.folded[group] = !folded;
                        cx.notify()
                    })),
            );
            if folded {
                continue;
            }
            let conflict_bg = ui::mix_color(t.panel, t.danger, 0.08);
            let conflict_hover_bg = ui::mix_color(t.panel, t.danger, 0.14);
            let background = |index: usize| {
                let (_, c) = *entries.get(index)?;
                let selected = self.diff.as_ref().is_some_and(|d| d.change == *c)
                    || state.inline_diff
                        && state.selected == c.path
                        && state.selected_stage == Some(c.staged);
                if selected {
                    Some(t.active)
                } else if is_conflict_group {
                    Some(conflict_bg)
                } else {
                    None
                }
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
                let row_diff = diff.clone();
                let toggle = Action::Toggle(c.clone());
                let selected = self.diff.as_ref().is_some_and(|d| d.change == *c)
                    || state.inline_diff
                        && state.selected == c.path
                        && state.selected_stage == Some(c.staged);
                let color = if group == 3 {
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
                let right_change = c.clone();
                let hover_bg = if selected {
                    t.active
                } else if is_conflict_group {
                    conflict_hover_bg
                } else {
                    t.hover
                };
                let mut line = ui::row()
                    .id(("git-file", i))
                    .when(is_conflict_group, |d| {
                        d.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                            this.open_comparison(row_diff.clone(), cx)
                        }))
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                            this.tools.git_target = Some(right_change.clone());
                            this.popup(
                                crate::shell::Popup::GitFile,
                                e.position.x.into(),
                                e.position.y.into(),
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .join_rows("git-change-row", index, background, hover_bg)
                    .h(px(28.))
                    .gap(px(6.))
                    .px(px(6.))
                    .when(selected, |d| d.bg(t.active))
                    .when(!selected && is_conflict_group, |d| d.bg(conflict_bg))
                    .hover(move |d| d.bg(hover_bg));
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
                        .when(!is_conflict_group, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.open_comparison(diff.clone(), cx)
                            }))
                        })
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
                let enabled = !is_conflict_group && !repo.blocked && !state.git_busy;
                let badge = div()
                    .font_family(mono)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .text_size(px(tokens::TEXT_MICRO))
                    .when(enabled, |d| {
                        d.group_hover("git-change-row", |s| s.invisible())
                    })
                    .child(if group == 3 {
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
                            .child(symbol(if c.staged { "min" } else { "check" }, 13.))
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

fn not_ready_colors(t: crate::style::Theme) -> (Rgba, Rgba, Rgba) {
    let bg = ui::mix_color(t.panel, t.hover, 0.68);
    let border = Rgba {
        a: 0.88,
        ..t.sidebar_border
    };
    (bg, border, t.muted)
}

fn split_divider_color(t: crate::style::Theme, filled: bool) -> Rgba {
    if filled {
        ui::mix_color(t.accent, t.on_primary, if t.is_light() { 0.24 } else { 0.20 })
    } else {
        not_ready_colors(t).1
    }
}

fn commit_split_segment(
    t: crate::style::Theme,
    id: &'static str,
    ready: bool,
    disabled: bool,
    loading: bool,
    radii: gpui::Corners<gpui::Pixels>,
    label: impl IntoElement,
) -> gpui::Stateful<Div> {
    let base = ui::row_gap()
        .id(id)
        .h_full()
        .justify_center()
        .when(radii.top_left > px(0.), |d| d.rounded_l(radii.top_left))
        .when(radii.top_right > px(0.), |d| d.rounded_r(radii.top_right));
    if loading {
        return base
            .bg(t.accent)
            .text_color(t.on_primary)
            .cursor_default()
            .child(label);
    }
    if ready {
        if disabled {
            return base
                .bg(t.hover)
                .text_color(t.tertiary)
                .cursor_default()
                .child(label);
        }
        let hover = ui::mix_color(t.accent, t.text, 0.12);
        return base
            .cursor_pointer()
            .text_color(t.on_primary)
            .child(ui::motion::plate_segment(t.accent, hover, None, radii, false))
            .child(label);
    }
    let (bg, _, fg) = not_ready_colors(t);
    if disabled {
        base.bg(bg).text_color(fg).cursor_default().child(label)
    } else {
        base.cursor_pointer()
            .text_color(fg)
            .hover(move |s| s.text_color(t.text))
            .child(ui::motion::plate_segment(bg, t.hover, None, radii, false))
            .child(label)
    }
}

pub(super) fn commit_action_button(
    t: crate::style::Theme,
    id: &'static str,
    size: ControlSize,
    ready: bool,
    disabled: bool,
    loading: bool,
    label: impl IntoElement,
) -> gpui::Stateful<Div> {
    if loading {
        return ui::row_gap()
            .id(id)
            .justify_center()
            .h(px(size.height()))
            .px_3()
            .rounded(px(tokens::RADIUS_CONTROL))
            .bg(t.accent)
            .text_color(t.on_primary)
            .border_1()
            .border_color(t.accent)
            .cursor_default()
            .child(label);
    }
    if ready {
        return button_state(t, id, ButtonVariant::Primary, size, disabled, label);
    }
    let (bg, border, fg) = not_ready_colors(t);
    let base = ui::row_gap()
        .id(id)
        .justify_center()
        .h(px(size.height()))
        .px_3()
        .rounded(px(tokens::RADIUS_CONTROL))
        .bg(bg)
        .text_color(fg)
        .border_1()
        .border_color(border)
        .child(label);
    if disabled {
        base.cursor_default()
    } else {
        base.cursor_pointer()
            .hover(move |s| s.bg(t.hover).border_color(t.sidebar_border).text_color(t.text))
    }
}

fn choice_icon(choice: Choice) -> impl IntoElement {
    let artwork = match choice {
        Choice::Commit(_) | Choice::None => r#"<path d="m4.5 12.5 5 5L19.5 6.5"/>"#,
        Choice::Sync => r#"<path d="M20 4v6h-6M20 10a8 8 0 1 0-.5 6"/>"#,
        Choice::Push => r#"<path d="M12 20V4m-7 7 7-7 7 7"/>"#,
        Choice::Pull => r#"<path d="M12 4v16m-7-7 7 7 7-7"/>"#,
    };
    crate::shell::bitmap(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">{artwork}</svg>"#
        ),
        14.,
    )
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
    use super::{
        action_drives_submit, commit_scope_label, git, not_ready_colors, runs_directly,
        split_divider_color, Action, Choice, CommitMode,
    };

    #[test]
    fn fetch_hint_uses_verified_upstream_state() {
        for lang in 0..3 {
            let labels = crate::style::locale(lang);
            let t = |key: &str| labels[key].as_str().expect("fetch translation").to_owned();
            let mut repo = git::Snapshot::default();
            assert_eq!(super::fetch_hint(&repo, t), t("gitFetchUpdates"));
            repo.target = Some(("origin".into(), "refs/heads/main".into()));
            repo.upstream = Some("origin/main".into());
            assert_eq!(super::fetch_hint(&repo, t), t("gitFetchUpdates"));
            repo.upstream_matches_head = true;
            let synced = super::fetch_hint(&repo, t);
            assert!(synced.contains("origin/main"));
            if lang == 1 {
                assert_eq!(synced, "获取远程更新（已与 origin/main 同步）");
            }
            repo.upstream_matches_head = false;
            repo.ahead = 3;
            repo.behind = 2;
            let counts = super::fetch_hint(&repo, t);
            assert!(counts.contains("origin/main") && counts.contains("↑3 ↓2"));
        }
    }

    #[test]
    fn commit_and_remote_menus_keep_distinct_groups() {
        use super::{git_menu_rows, Popup};
        let keys = |kind| git_menu_rows(kind).iter().map(|row| row.map(|(key, _)| key)).collect::<Vec<_>>();
        assert_eq!(keys(Popup::GitActions), [
            Some("gitCommit"), Some("gitCommitAmend"), None,
            Some("gitCommitAndPush"), Some("gitCommitAndSync"),
        ]);
        assert_eq!(keys(Popup::GitMore), [
            Some("gitFetchUpdates"), Some("push"), Some("gitPullShort"), Some("gitSyncChanges"),
            None, Some("gitAddRemote"), Some("gitManageRemote"), Some("gitSetUpstream"), Some("gitPublish"),
        ]);
    }

    #[test]
    fn split_commit_divider_stays_distinct_across_themes() {
        for index in 0..crate::style::THEMES.len() {
            let t = crate::style::Theme::load(index);
            let filled = split_divider_color(t, true);
            assert_ne!(filled, t.accent);
            assert_eq!(split_divider_color(t, false), not_ready_colors(t).1);
        }
    }

    #[test]
    fn only_commit_and_remote_actions_drive_submit_spinner() {
        for action in [
            Action::Push,
            Action::Pull,
            Action::Sync,
            Action::Commit {
                message: "m".into(),
                stage_all: None,
                mode: CommitMode::Normal,
            },
            Action::Commit {
                message: "m".into(),
                stage_all: Some([7; 32]),
                mode: CommitMode::Push,
            },
        ] {
            assert!(action_drives_submit(&action), "{action:?}");
        }
        for action in [
            Action::Refresh,
            Action::Fetch,
            Action::StageAll,
            Action::UnstageAll,
            Action::Init,
        ] {
            assert!(!action_drives_submit(&action), "{action:?}");
        }
    }

    #[test]
    fn sidebar_normal_commit_runs_without_confirmation() {
        let normal = |stage_all| Action::Commit {
            message: "msg".into(),
            stage_all,
            mode: CommitMode::Normal,
        };
        assert!(runs_directly(&normal(None), false));
        assert!(runs_directly(&normal(Some([7; 32])), false));
        assert!(!runs_directly(&normal(None), true));
        assert!(!runs_directly(&normal(Some([7; 32])), true));
        for mode in [CommitMode::Amend, CommitMode::Push, CommitMode::Sync] {
            let action = Action::Commit {
                message: "msg".into(),
                stage_all: Some([7; 32]),
                mode,
            };
            assert!(!runs_directly(&action, false));
        }
    }

    #[test]
    fn fetch_push_and_fast_forward_pull_skip_confirmation() {
        assert!(runs_directly(&Action::Push, false));
        assert!(runs_directly(&Action::Pull, false));
        assert!(!runs_directly(&Action::Sync, false));
        assert!(runs_directly(&Action::Fetch, false));
    }

    fn contrast_ratio(a: gpui::Rgba, b: gpui::Rgba) -> f32 {
        let lum = |c: gpui::Rgba| {
            let ch = |v: f32| {
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
        };
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn not_ready_commit_button_meets_contrast_across_themes() {
        for i in 0..4 {
            let t = crate::style::Theme::load(i);
            let (bg, _, fg) = not_ready_colors(t);
            let ratio = contrast_ratio(fg, bg);
            assert!(ratio >= 4.5, "theme {i} contrast {ratio:.2} < 4.5");
        }
    }

    #[test]
    fn primary_action_follows_local_changes_then_upstream_counts() {
        let mut repo = git::Snapshot::default();
        repo.ahead = 2;
        assert!(Choice::primary(&repo) == Choice::None);
        repo.target = Some(("origin".into(), "refs/heads/main".into()));
        for (ahead, behind, choice) in [
            (2, 0, Choice::Push),
            (0, 1, Choice::Pull),
            (2, 1, Choice::Sync),
            (0, 0, Choice::None),
        ] {
            repo.ahead = ahead;
            repo.behind = behind;
            assert!(Choice::primary(&repo) == choice);
            assert_eq!(choice.action(&repo, false, "").is_some(), choice != Choice::None);
            assert!(choice.action(&repo, true, "msg").is_none());
        }
        repo.ahead = 2;
        repo.changes.push(git::Change { path: "a".into(), code: 'D', staged: false });
        assert!(Choice::primary(&repo) == Choice::Commit(CommitMode::Normal));
        assert!(Choice::primary(&repo).action(&repo, false, "").is_none());
        assert!(Choice::Pull.action(&repo, false, "").is_none());
        repo.changes.clear();
        repo.finish_merge = true;
        assert!(Choice::primary(&repo) == Choice::Commit(CommitMode::Normal));
    }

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
