use crate::ui::JoinRows;
use super::{
    layout::*,
    model::{Pane, Preview, Session, Tab},
    shell::{agent_icon, session_icon, shell_icon, symbol, Popup},
    style::*,
    ui::{self, rect, row},
    Panel, Workbench,
};
use gpui::{
    div, prelude::*, px, uniform_list, Context, Div, FontWeight, MouseButton, MouseMoveEvent,
    Window,
};
use std::path::{Path, PathBuf};

fn file_row_text_color(t: Theme, status: Option<char>, ignored: bool, excluded: bool) -> gpui::Rgba {
    match status {
        Some('A' | '?') => t.green,
        Some('D' | 'U') => t.remove,
        Some(_) => t.yellow,
        None if ignored || excluded => {
            let amount = if ignored { 0.56 } else { 0.42 };
            let mix = |a: f32, b: f32| a * amount + b * (1. - amount);
            gpui::Rgba {
                r: mix(t.yellow.r, t.muted.r),
                g: mix(t.yellow.g, t.muted.g),
                b: mix(t.yellow.b, t.muted.b),
                a: 1.,
            }
        }
        _ => t.text,
    }
}

fn measure_ui_text(text: &str, font_size: f32, window: &gpui::Window) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut run = window.text_style().to_run(text.len());
    run.font = ui_font(window);
    let line = window
        .text_system()
        .shape_line(text.to_owned().into(), px(font_size), &[run], None);
    f32::from(line.width)
}

#[derive(Clone)]
struct TabDrag {
    root: PathBuf,
    pane: usize,
    tab: usize,
    title: String,
    agent: Option<super::model::Agent>,
    shell_id: Option<String>,
    theme: Theme,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        row()
            .w(px(192.))
            .h(px(35.))
            .px_2()
            .bg(t.panel)
            .text_color(t.text)
            .text_size(px(13.))
            .rounded_md()
            .border_b_2()
            .border_color(t.accent)
            .shadow_sm()
            .gap(px(6.))
            .when_some(self.agent, |d, agent| {
                if matches!(agent, super::model::Agent::PowerShell | super::model::Agent::Cmd) {
                    if let Some(kind) = self.shell_id.as_deref().and_then(crate::shells::parse_id) {
                        return d.child(shell_icon(&kind));
                    }
                }
                d.child(agent_icon(agent))
            })
            .child(div().flex_1().truncate().child(self.title.clone()))
            .child(symbol("close", 12.))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SessionGroup {
    Pinned,
    Recent,
    Stale,
}

impl SessionGroup {
    fn id(self) -> &'static str {
        match self {
            Self::Pinned => "pinned-group",
            Self::Recent => "sessions-group",
            Self::Stale => "stale-group",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Pinned => "pin",
            Self::Recent => "sessions",
            Self::Stale => "history",
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Pinned => "pinnedSection",
            Self::Recent => "sessionsSection",
            Self::Stale => "staleGroup",
        }
    }

    fn row_group(self) -> &'static str {
        match self {
            Self::Pinned => "session-row-pinned",
            Self::Recent => "session-row-recent",
            Self::Stale => "session-row-stale",
        }
    }
}

fn partition_sessions<'a>(
    sessions: impl IntoIterator<Item = &'a Session>,
    stale_days: u16,
    now: u64,
    is_running: impl Fn(usize) -> bool,
) -> (Vec<&'a Session>, Vec<&'a Session>, Vec<&'a Session>) {
    let mut pinned = Vec::new();
    let mut recent = Vec::new();
    let mut stale = Vec::new();
    for s in sessions {
        if s.pinned {
            pinned.push(s);
        } else if s.stale(stale_days, now, is_running(s.id)) {
            stale.push(s);
        } else {
            recent.push(s);
        }
    }
    (pinned, recent, stale)
}

fn tab_slot(strip: &gpui::ScrollHandle, count: usize, window: &Window) -> usize {
    let x = window.mouse_position().x - strip.offset().x;
    (0..count)
        .find(|&i| strip.bounds_for_item(i).is_some_and(|b| x < b.center().x))
        .unwrap_or(count)
}

// 与 TabBar.tsx 的 close/hot 条件对应。选中会话不等于悬停关闭区。
#[derive(Debug, PartialEq, Eq)]
enum TabClose {
    Always,
    OverTab,
    OverAction,
}

fn tab_close(file: bool, dirty: bool, active: bool) -> TabClose {
    if !file || dirty {
        TabClose::OverAction
    } else if active {
        TabClose::Always
    } else {
        TabClose::OverTab
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn status_paths<'a>(root: &Path, file: &'a Path) -> Vec<&'a Path> {
    let mut paths: Vec<_> = file
        .ancestors()
        .take_while(|p| p.starts_with(root))
        .collect();
    paths.reverse();
    paths
}

fn session_age(labels: &serde_json::Value, elapsed_ms: u64) -> String {
    // 与旧版 dayjs.relativeTime 的舍入和单位切换阈值保持一致。
    let rounded = |unit: u64| elapsed_ms.saturating_add(unit / 2) / unit;
    let minutes = rounded(60_000);
    let hours = rounded(3_600_000);
    let days = rounded(86_400_000);
    let months = rounded(2_629_746_000);
    let years = rounded(31_556_952_000);
    let (key, n) = if rounded(1_000) <= 44 {
        ("seconds", 0)
    } else if minutes <= 1 {
        ("minute", 1)
    } else if minutes <= 44 {
        ("minutes", minutes)
    } else if hours <= 1 {
        ("hour", 1)
    } else if hours <= 21 {
        ("hours", hours)
    } else if hours <= 35 {
        ("day", 1)
    } else if days <= 25 {
        ("days", days)
    } else if days <= 45 || months <= 1 {
        ("month", 1)
    } else if months <= 10 {
        ("months", months)
    } else if years <= 1 {
        ("year", 1)
    } else {
        ("years", years)
    };
    labels["sessionAge"][key]
        .as_str()
        .expect("session age")
        .replace("{{n}}", &n.to_string())
}

impl Workbench {
    fn session_time_tip(
        &self,
        session: &Session,
    ) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
        let theme = self.theme;
        let created = (self.t("sessionCreatedAt"), session.created_at);
        let activity = session.last_activity_at.map(|at| (self.t("sessionLastActivity"), at));
        let line = |(template, ms): &(String, u64)| {
            let time = chrono::DateTime::from_timestamp_millis(*ms as i64)
                .unwrap_or_default()
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string();
            template.replace("{{time}}", &time)
        };
        move |window, cx| {
            let label = match &activity {
                Some(at) => format!("{}\n{}", line(at), line(&created)),
                None => line(&created),
            };
            crate::ui::tooltip(label, theme)(window, cx)
        }
    }

    // 对齐原版 AgentSessionStatus / sessionFeedback：终端存活但无活跃事件时不显示圆点。
    fn session_marker(
        &self,
        session: &Session,
        id: (&'static str, usize),
        cx: &Context<Self>,
    ) -> Option<Div> {
        let activity = self.session_feedback(session, cx)?;
        Some(row().child(crate::ui::session_status_indicator(
            self.theme,
            id,
            activity,
            self.feedback_tip(session.agent, activity, &session.session_uuid),
        )))
    }

    fn reveal_status_path(&mut self, path: PathBuf, file: bool, cx: &mut Context<Self>) {
        if !path.starts_with(&self.project.root) {
            return;
        }
        self.project.model.sidebar = true;
        self.panel = Panel::Files;
        self.tools.page = None;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        self.chrome.files.single(path.clone());
        // 根目录是固定标题，不在虚拟列表中。
        if path == self.project.root {
            self.chrome
                .tree_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(Default::default());
        }
        let mut dir = path.clone();
        if file {
            dir.pop();
        }
        self.chrome.reveal = Some(path);
        self.navigate(dir, cx);
        self.changed(cx);
    }

    fn label(&self, t: &Tab) -> String {
        if let Preview::FileHistory(path, _) = &t.preview {
            return self.labels["logText"]["tabTitle"].as_str().unwrap_or_default().replace("{{name}}", &name(path));
        }
        if let Preview::Revision(title, _, _) = &t.preview {
            return title.clone();
        }
        if matches!(t.preview, Preview::GitLog(_)) {
            return self.t("logTitle");
        }
        if let Some(c) = &t.diff {
            return format!(
                "{} · {}",
                name(Path::new(&c.path)),
                self.t(if c.staged { "staged" } else { "changes" })
            );
        }
        if let Some(session) = t.session.and_then(|id| self.project.model.session(id)) {
            return session.label();
        }
        t.path
            .as_deref()
            .map(name)
            .unwrap_or_else(|| self.t("newTab"))
    }
    fn library(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let mut list = div()
            .id("sessions-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let button = || {
            row()
                .h(px(32.))
                .px_2()
                .gap_2()
                .cursor_pointer()
                .rounded_md()
                .hover(move |s| s.bg(t.hover))
        };
        {
            list = list.child(
                button()
                    .id("new-session")
                    .mb_1()
                    .child(symbol("plus", 15.))
                    .child(self.t("create"))
                    .on_click(cx.listener(|this, _, _, cx| this.action(Command::Sessions, cx))),
            );
            if self.project.model.sidebar_sessions().next().is_none() {
                list = list.child(
                    div()
                        .mt(px(107.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .text_color(t.muted)
                        .child(crate::ui::motion::reveal(
                            "empty-session",
                            div().text_color(t.accent).child(crate::shell::empty_art(t)),
                        ))
                        .child(self.t("emptySessions")),
                );
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let (pinned_sessions, recent_sessions, stale_sessions) = partition_sessions(
                self.project.model.sidebar_sessions().rev(),
                self.project.preferences.stale_days,
                now,
                |id| self.terminal(id).is_some_and(|t| t.read(cx).status.running()),
            );
            let mut rendered_group = false;
            for (group, sessions) in [
                (SessionGroup::Pinned, pinned_sessions),
                (SessionGroup::Recent, recent_sessions),
                (SessionGroup::Stale, stale_sessions),
            ] {
                if sessions.is_empty() {
                    continue;
                }
                if rendered_group {
                    list = list.child(
                        div()
                            .mx_2()
                            .my(px(6.))
                            .border_t_1()
                            .border_color(t.sidebar_border),
                    );
                }
                rendered_group = true;
                let expanded = match group {
                    SessionGroup::Pinned => self.tools.show_pinned,
                    SessionGroup::Recent => self.tools.show_sessions,
                    SessionGroup::Stale => self.tools.show_stale,
                };
                list = list.child(
                    row()
                        .id(group.id())
                        .h(px(28.))
                        .px_2()
                        .gap(px(6.))
                        .cursor_pointer()
                        .rounded(px(ui::tokens::RADIUS_CONTROL))
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted)
                        .hover(move |s| s.bg(t.hover).text_color(t.text))
                        .child(symbol(group.icon(), 12.))
                        .child(div().flex_1().truncate().child(self.t(group.label_key())))
                        .child(ui::inline_count_badge(t, sessions.len(), false))
                        .child(symbol(if expanded { "down" } else { "right" }, 11.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            match group {
                                SessionGroup::Pinned => {
                                    this.tools.show_pinned = !this.tools.show_pinned;
                                }
                                SessionGroup::Recent => {
                                    this.tools.show_sessions = !this.tools.show_sessions;
                                }
                                SessionGroup::Stale => {
                                    this.tools.show_stale = !this.tools.show_stale;
                                }
                            }
                            cx.notify();
                        })),
                );
                if !expanded {
                    continue;
                }
                let m = &self.project.model;
                let active = m.pane(m.active).tab().session;
                let selected_index = sessions.iter().position(|s| Some(s.id) == active);
                let row_group = group.row_group();
                for (index, session) in sessions.into_iter().enumerate() {
                    let id = session.id;
                    let selected = selected_index == Some(index);
                    let pinned = session.pinned;
                    let action = |key: &'static str, icon: &'static str| {
                        row()
                            .id(key)
                            .size(px(24.))
                            .justify_center()
                            .rounded_sm()
                            .text_color(t.muted)
                            .hover(move |s| s.bg(t.panel).text_color(t.accent))
                            .child(symbol(icon, 14.))
                            .tooltip(crate::shell::tip(self.t(key), t))
                    };
                    // 会话状态与悬停操作共用右侧空间，避免标题随鼠标移动而重新截断。
                    let actions = row()
                        .absolute()
                        .right_0()
                        .invisible()
                        .group_hover(row_group, |s| s.visible())
                        .child(
                            action(if pinned { "unpinSession" } else { "pinSession" }, "pin")
                                .when(pinned, |d| d.text_color(t.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.set_pinned(id, !pinned, cx);
                                })),
                        )
                        .child(
                            action("archiveSession", "inbox")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.stop_terminal(id, true, w, cx);
                                })),
                        );
                    let marker = self.session_marker(session, ("session-status", id), cx);
                    let feedback = self.session_feedback(session, cx);
                    let timestamp = session.last_activity_at.unwrap_or(session.created_at);
                    let age = session_age(&self.labels, now.saturating_sub(timestamp));
                    let time_color = if selected {
                        crate::ui::mix_color(t.accent, t.muted, 0.42)
                    } else {
                        t.muted
                    };
                    list = list.child(
                        button()
                            .id(("session", id))
                            .when_some(feedback, |d, state| d.tooltip(crate::ui::tooltip(
                                self.feedback_tip(session.agent, state, &session.session_uuid), t,
                            )))
                            .join_rows(
                                row_group,
                                index,
                                |i| (selected_index == Some(i)).then_some(t.hover),
                                t.hover,
                            )
                            .child(session_icon(session))
                            .when(selected, |d| d.bg(t.hover))
                            .child(div().flex_1().min_w_0().truncate().child(session.label()))
                            .child(
                                row()
                                    .relative()
                                    .id(("session-summary", id))
                                    .tooltip(self.session_time_tip(session))
                                    .min_w(px(48.))
                                    .flex_none()
                                    .h(px(24.))
                                    .justify_end()
                                    .child(
                                        row()
                                            .gap_2()
                                            .group_hover(row_group, |s| s.invisible())
                                            .child(div().text_size(px(12.)).whitespace_nowrap()
                                                .text_color(time_color).child(age))
                                            .child(row().w(px(14.)).justify_center().children(marker)),
                                    )
                                    .child(actions),
                            )
                            .on_mouse_down(MouseButton::Right, cx.listener(
                                move |this, e: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.popup(Popup::Session(id), e.position.x.into(), e.position.y.into(), cx);
                                },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_sidebar_session(id, cx);
                            })),
                    );
                }
            }
        }
        rect(r)
            .flex()
            .flex_col()
            .bg(t.panel)
            .rounded_lg()
            .border_1()
            .border_color(t.card_border)
            .p_2()
            .child(list)
            .child(
                button()
                    .id("archive-browser")
                    .flex_none()
                    .text_color(t.muted)
                    .child(symbol("archive", 15.))
                    .child(div().flex_1().truncate().child(self.t("archivedTitle")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.tools.page != Some(Command::Settings) {
                            this.open_page(Command::Settings, cx);
                        }
                        this.select_settings_section("archived", cx);
                    })),
            )
    }
    fn sidebar(&self, panel: Panel, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        match panel {
            Panel::Git => return self.git_sidebar(r, cx),
            Panel::Sessions => return self.library(r, cx),
            Panel::Files => {}
        }
        let m = &self.project.model;
        let active = m
            .pane(m.active)
            .tab()
            .path
            .as_ref()
            .filter(|p| p.starts_with(&self.project.root));
        let mut tools = row().gap(px(4.));
        for (key, glyph) in [
            ("locateActiveFile", "locate"),
            ("collapseTree", "compress"),
            ("refresh", "reload"),
            ("collapseSidebar", "min"),
        ] {
            let enabled = key != "locateActiveFile" || active.is_some();
            tools = tools.child(
                row()
                    .id(key)
                    .size(px(24.))
                    .justify_center()
                    .rounded_sm()
                    .text_color(t.tertiary)
                    .tooltip(crate::shell::tip(self.t(key), t))
                    .when(!enabled, |d| d.opacity(0.4))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| match key {
                                "collapseSidebar" => {
                                    this.project.model.sidebar = false;
                                    this.changed(cx);
                                }
                                "collapseTree" => {
                                    this.chrome.expanded.clear();
                                    this.navigate(this.project.root.clone(), cx);
                                }
                                "locateActiveFile" => {
                                    let m = &this.project.model;
                                    if let Some(path) = m.pane(m.active).tab().path.clone() {
                                        if let Some(parent) = path.parent() {
                                            this.chrome.reveal = Some(path.clone());
                                            this.navigate(parent.to_owned(), cx);
                                        }
                                    }
                                }
                                _ => this.navigate(this.project.dir.clone(), cx),
                            }))
                    })
                    .child(symbol(glyph, 14.)),
            );
        }
        let nav = row()
            .id("file-tree-header")
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.chrome.file_header_hovered = *hovered;
                cx.notify();
            }))
            .h(px(37.))
            .px(px(8.))
            .pt(px(4.))
            .pb(px(8.))
            .gap(px(8.))
            .border_b_1()
            .border_color(t.sidebar_border)
            .child(
                div()
                    .id("file-tree-title")
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.chrome.file_target = Some((this.project.root.clone(), true));
                            this.popup(Popup::File, e.position.x.into(), e.position.y.into(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .text_color(t.text)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .tooltip(crate::shell::tip(
                        self.project.root.display().to_string(),
                        t,
                    ))
                    .child(name(&self.project.root)),
            )
            .when(self.chrome.file_header_hovered, |header| header.child(tools));
        let files = uniform_list(
            ("files", self.epoch),
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let t = this.theme;
                let selected = &this.chrome.files.selected;
                let model = &this.project.model;
                let open_file = model.pane(model.active).tab().path.as_ref();
                // 虚拟列表两端各多看一行，滚动到选区中间时也能保持直边。
                let start = range.start.saturating_sub(1).min(this.rows.len());
                let end = (range.end + 1).min(this.rows.len());
                let excluded_bg = crate::ui::mix_color(t.panel, t.yellow, 0.09);
                let highlights = this.rows[start..end]
                    .iter()
                    .map(|(path, folder)| {
                        let excluded =
                            crate::file_icons::excluded(path, &this.project.root, *folder);
                        let active = selected.contains(path)
                            || selected.is_empty() && open_file == Some(path);
                        let color = if active {
                            Some(t.active)
                        } else {
                            excluded.then_some(excluded_bg)
                        };
                        (excluded, color)
                    })
                    .collect::<Vec<_>>();
                let background =
                    |index: usize| highlights.get(index.checked_sub(start)?).and_then(|v| v.1);
                range
                    .filter_map(|i| {
                        let (path, folder) = this.rows.get(i)?.clone();
                        let depth = path
                            .strip_prefix(&this.project.root)
                            .ok()?
                            .components()
                            .count()
                            .saturating_sub(1);
                        let open = this.chrome.expanded.contains(&path);
                        let status = this.file_row_git_status(&path, folder);
                        let (excluded, color_bg) = highlights[i - start];
                        let ignored = this.chrome.ignored.contains(&path);
                        let color = file_row_text_color(t, status, ignored, excluded);
                        let target = path.clone();
                        let hover_path = path.clone();
                        let destination = if folder {
                            path.clone()
                        } else {
                            path.parent().unwrap_or(&this.project.root).to_owned()
                        };
                        Some(
                            row()
                                .id(("file", i))
                                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                    this.tree_hover(*over, i, &hover_path, cx);
                                }))
                                .on_drop(cx.listener(
                                    move |this, paths: &gpui::ExternalPaths, w, cx| {
                                        this.external_drop(paths, destination.clone(), w, cx)
                                    },
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                        this.tree_down(Some(i), e, cx);
                                        cx.stop_propagation();
                                    }),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                                        if !this.chrome.files.selected.contains(&target) {
                                            this.chrome.files.single(target.clone());
                                        }
                                        this.chrome.file_target = Some((target.clone(), folder));
                                        this.popup(
                                            Popup::File,
                                            e.position.x.into(),
                                            e.position.y.into(),
                                            cx,
                                        );
                                        cx.stop_propagation()
                                    }),
                                )
                                .w_full()
                                .pl(px(4. + depth as f32 * 16.))
                                .pr(px(6.))
                                .join_rows("file-row", i, background, t.hover)
                                .when_some(color_bg, |d, color| d.bg(color))
                                .border_1()
                                .border_color(if this.chrome.files.target.as_ref() == Some(&path) {
                                    crate::ui::mix_color(t.panel, t.accent, 0.72)
                                } else {
                                    gpui::rgba(0x00000000).into()
                                })
                                .when(this.chrome.files.target.as_ref() == Some(&path), |d| {
                                    d.bg(crate::ui::mix_color(t.panel, t.accent, 0.14))
                                        .rounded_md()
                                })
                                .gap(px(5.))
                                .h(px(24.))
                                .cursor_pointer()
                                .text_size(px(13.))
                                .text_color(color)
                                .hover(move |s| s.bg(t.hover))
                                .child(
                                    row()
                                        .w(px(12.))
                                        .justify_center()
                                        .text_color(t.tertiary)
                                        .when(folder, |d| {
                                            d.child(
                                                div()
                                                    .id(gpui::SharedString::from(
                                                        path.to_string_lossy().into_owned(),
                                                    ))
                                                    .child(crate::shell::motion::disclosure(
                                                        open, t.tertiary,
                                                    )),
                                            )
                                        }),
                                )
                                .child(row().w(px(18.)).justify_center().child(
                                    crate::file_icons::tree_icon(&path, folder, open, excluded, t),
                                ))
                                .child(div().flex_1().truncate().child(name(&path)))
                                .when(this.chrome.files.pending.as_ref().is_some_and(|p| p.slow && p.path == path), |d| {
                                    d.child(div().text_color(t.muted).child(this.t("loading")))
                                })
                                .when_some(status, |d, c| {
                                    d.child(div().text_size(px(11.)).child(c.to_string()))
                                })
                                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                                    if this.chrome.files.suppress {
                                        return;
                                    }
                                    this.chrome.files.single(path.clone());
                                    if folder {
                                        this.chrome.files.pending = None;
                                        if open {
                                            this.chrome.expanded.retain(|p| !p.starts_with(&path));
                                            let dir = if this.project.dir.starts_with(&path) {
                                                path.parent()
                                                    .unwrap_or(&this.project.root)
                                                    .to_owned()
                                            } else {
                                                this.project.dir.clone()
                                            };
                                            this.navigate(dir, cx)
                                        } else {
                                            this.navigate(path.clone(), cx)
                                        }
                                    } else {
                                        this.tree_preview(path.clone(), e.click_count() == 1, cx)
                                    }
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.chrome.tree_scroll)
        .mx(px(4.))
        .mt(px(12.))
        .mb(px(8.))
        .flex_1()
        .min_h_0();
        let root_drop = self.chrome.files.target.as_ref() == Some(&self.project.root);
        rect(r)
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, w, cx| {
                this.external_drop(paths, this.project.root.clone(), w, cx)
            }))
            .flex()
            .flex_col()
            .p(px(12.))
            .bg(if root_drop {
                crate::ui::mix_color(t.panel, t.accent, 0.045)
            } else {
                t.panel
            })
            .rounded_lg()
            .border_1()
            .border_color(if root_drop {
                crate::ui::mix_color(t.card_border, t.accent, 0.65)
            } else {
                t.card_border
            })
            .child(nav)
            .when_some(
                self.listing
                    .as_ref()
                    .filter(|s| !s.is_empty() || self.rows.is_empty()),
                |d, msg| {
                    d.child(if msg.is_empty() {
                        self.t("loading")
                    } else {
                        msg.clone()
                    })
                },
            )
            .when_some(self.chrome.files.error.clone(), |d, e| {
                d.child(div().text_color(t.remove).child(e))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.tree_down(None, e, cx);
                            cx.stop_propagation()
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            this.chrome.file_target = Some((this.project.root.clone(), true));
                            this.popup(Popup::File, e.position.x.into(), e.position.y.into(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(files),
            )
    }
    fn file_row_git_status(&self, path: &Path, folder: bool) -> Option<char> {
        self.tools
            .git
            .as_ref()
            .filter(|_| !folder)
            .and_then(|repo| {
                let relative = path
                    .strip_prefix(&repo.root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                repo.changes
                    .iter()
                    .find(|c| c.path == relative)
                    .map(|c| c.code)
            })
    }
    fn file_hover_spillover(
        &self,
        show_side: bool,
        width: f32,
        window: &gpui::Window,
    ) -> Option<gpui::AnyElement> {
        if !show_side
            || !matches!(self.panel, Panel::Files)
            || self.chrome.menu.is_some()
            || self.drag.is_some()
            || self.chrome.files.drag_preview.is_some()
            || self.chrome.files.marquee.is_some()
            || self.chrome.confirm.is_some()
            || self.chrome.quick.is_some()
            || self.chrome.close_dialog.is_some()
            || self.chrome.project_form.is_some()
            || self.chrome.project_open.is_some()
            || self.chrome.launch.is_some()
            || self.tools.page == Some(Command::Search)
        {
            return None;
        }
        let hover = self.chrome.files.hovered.as_ref()?;
        let (path, folder) = self.rows.get(hover.index)?;
        if path != &hover.path {
            return None;
        }
        let (bounds, scroll_y) = {
            let state = self.chrome.tree_scroll.0.borrow();
            (
                state.base_handle.bounds(),
                f32::from(state.base_handle.offset().y),
            )
        };
        let mouse = window.mouse_position();
        if !bounds.contains(&mouse) {
            return None;
        }
        let depth = path
            .strip_prefix(&self.project.root)
            .ok()?
            .components()
            .count()
            .saturating_sub(1);
        let label = name(path);
        let loading = self
            .chrome
            .files
            .pending
            .as_ref()
            .is_some_and(|p| p.slow && p.path == *path);
        let loading_text = loading.then(|| self.t("loading"));
        let status = self.file_row_git_status(path, *folder);
        let label_width = measure_ui_text(&label, 13., window);
        let mut trailing_width = 0.;
        if let Some(text) = &loading_text {
            trailing_width += 5. + measure_ui_text(text, 13., window);
        }
        if let Some(c) = status {
            trailing_width += 5. + measure_ui_text(&c.to_string(), 11., window);
        }
        let viewport_top = f32::from(bounds.origin.y);
        let viewport_bottom = viewport_top + f32::from(bounds.size.height);
        let layout = crate::explorer::compute_hover_spillover_layout(
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
            viewport_top,
            viewport_bottom,
            scroll_y,
            hover.index,
            depth,
            label_width,
            trailing_width,
            width,
        )?;
        let mouse_y = f32::from(mouse.y);
        if mouse_y < layout.y || mouse_y >= layout.y + crate::explorer::TREE_ROW_HEIGHT {
            return None;
        }
        let t = self.theme;
        let open = self.chrome.expanded.contains(path);
        let excluded = crate::file_icons::excluded(path, &self.project.root, *folder);
        let ignored = self.chrome.ignored.contains(path);
        let color = file_row_text_color(t, status, ignored, excluded);
        let open_file = self.project.model.pane(self.project.model.active).tab().path.as_ref();
        let active = self.chrome.files.selected.contains(path)
            || (self.chrome.files.selected.is_empty() && open_file == Some(path));
        let bg = if active { t.active } else { t.hover };
        let border = if active {
            crate::ui::mix_color(t.active, t.accent, 0.28)
        } else {
            t.card_border
        };
        Some(
            row()
                .absolute()
                .left(px(layout.x))
                .top(px(layout.y))
                .w(px(layout.width))
                .h(px(crate::explorer::TREE_ROW_HEIGHT))
                .pl(px(4. + depth as f32 * 16.))
                .pr(px(crate::explorer::TREE_SPILLOVER_RIGHT_PAD))
                .gap(px(5.))
                .rounded_md()
                .bg(bg)
                .border_1()
                .border_color(border)
                .shadow_sm()
                .text_size(px(13.))
                .text_color(color)
                .child(
                    row()
                        .w(px(12.))
                        .justify_center()
                        .text_color(t.tertiary)
                        .when(*folder, |d| {
                            d.child(symbol(if open { "down" } else { "right" }, 11.))
                        }),
                )
                .child(row().w(px(18.)).justify_center().child(
                    crate::file_icons::tree_icon(path, *folder, open, excluded, t),
                ))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .when_some(loading_text, |d, text| {
                    d.child(div().flex_none().text_color(t.muted).child(text))
                })
                .when_some(status, |d, c| {
                    d.child(div().flex_none().text_size(px(11.)).child(c.to_string()))
                })
                .into_any_element(),
        )
    }
    fn panel(&self, p: &Pane, r: Rect, workspace: Rect, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = p.id;
        let count = p.tabs.len();
        let markdown = matches!(p.tab().preview, Preview::Markdown(..));
        let underline = crate::ui::motion::Underline::default();
        let mut tabs = row()
            .id("tabs")
            .drag_over::<TabDrag>(move |s, _, _, _| s.bg(t.active))
            .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                if drag.root != this.project.root {
                    return;
                }
                let m = &mut this.project.model;
                let Some(target) = m.panes.iter().find(|p| p.id == id) else {
                    return;
                };
                let slot = tab_slot(&target.strip, target.tabs.len(), window);
                if m.move_tab(drag.pane, drag.tab, id, slot) {
                    this.mark_active_session_read(cx);
                    this.changed(cx);
                }
            }))
            .track_scroll(&p.strip)
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .h_full();
        for (i, tab) in p.tabs.iter().enumerate() {
            let active = p.selected == i;
            let tab_id = tab.id;
            let mut dirty = false;
            let strip = p.strip.clone();
            let title = self.label(tab);
            let session = tab.session.and_then(|s| self.project.model.session(s));
            let mut item = row()
                .id(("tab", tab.id))
                .on_drag(
                    TabDrag {
                        root: self.project.root.clone(),
                        pane: id,
                        tab: tab_id,
                        title: title.clone(),
                        agent: session.map(|s| s.agent),
                        shell_id: session.and_then(|s| s.shell_id.clone()),
                        theme: t,
                    },
                    |drag, _, _, cx| cx.new(|_| drag.clone()),
                )
                .drag_over::<TabDrag>(move |s, drag, window, _| {
                    if drag.tab == tab_id {
                        s.opacity(0.3)
                    } else if tab_slot(&strip, count, window) == i {
                        s.border_l_2().border_color(t.accent)
                    } else {
                        s.border_r_2().border_color(t.accent)
                    }
                })
                .group("workspace-tab")
                .w(px(if tab.session.is_some() { 208. } else { 192. }))
                .when(markdown, |d| d.max_w_full().min_w_0())
                .h_full()
                .gap(px(6.))
                .px_2()
                .cursor_pointer()
                .border_b_2()
                .border_color(t.panel)
                .when(active, |d| d.child(underline.mark()))
                .hover(move |s| s.bg(t.hover));
            let mut tab_marker = None;
            if let Some(session) = session {
                item = item.child(session_icon(session));
                tab_marker = self.session_marker(session, ("tab-status", tab_id), cx);
                if let Some(state) = self.session_feedback(session, cx) {
                    item = item.tooltip(crate::ui::tooltip(
                        self.feedback_tip(session.agent, state, &session.session_uuid), t,
                    ));
                }
            } else if matches!(tab.preview, Preview::FileHistory(..) | Preview::Revision(..)) {
                item = item.child(symbol("clock", 14.));
            } else if tab.diff.is_some() || matches!(tab.preview, Preview::GitLog(_)) {
                item = item.child(symbol("git", 14.));
            } else if let Some(path) = &tab.path {
                item = item.child(crate::file_icons::icon(path, false, false, t));
                if active
                    && self
                        .editors
                        .mirrors
                        .get(&id)
                        .is_some_and(|v| &v.path == path)
                {
                    item = item.child(
                        div()
                            .text_size(px(11.))
                            .text_color(t.muted)
                            .child(self.t("savedView")),
                    );
                } else {
                    dirty = self.editors.open.get(path).is_some_and(|ed| ed.dirty);
                }
            }
            let close_icon = div().flex().child(symbol("close", 12.));
            let close_icon = match tab_close(tab.path.is_some(), dirty, active) {
                TabClose::Always => close_icon,
                TabClose::OverTab => close_icon
                    .invisible()
                    .group_hover("workspace-tab", |s| s.visible()),
                TabClose::OverAction => close_icon
                    .invisible()
                    .group_hover("tab-action", |s| s.visible()),
            };
            tabs = tabs.child(crate::ui::motion::enter(
                ("tab-enter", tab_id),
                item.child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(13.))
                        .when(active, |d| {
                            d.font_weight(if tab.session.is_some() {
                                gpui::FontWeight::BOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                        })
                        .when(tab.temporary, |d| d.italic())
                        .child(title),
                )
                .child(
                    row()
                        .id("close")
                        .group("tab-action")
                        .relative()
                        .size(px(20.))
                        .justify_center()
                        .rounded_sm()
                        .text_color(t.tertiary)
                        .hover(move |s| s.bg(t.hover).text_color(t.text))
                        .when_some(tab_marker, |d, marker| {
                            d.child(
                                marker
                                    .absolute()
                                    .group_hover("tab-action", |s| s.invisible()),
                            )
                        })
                        .when(dirty, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(t.accent)
                                    .group_hover("tab-action", |s| s.invisible()),
                            )
                        })
                        .child(close_icon)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(id, i, cx);
                        })),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.popup(
                            Popup::Tab(id, tab_id),
                            e.position.x.into(),
                            e.position.y.into(),
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                    this.project.model.select_tab(id, i, e.click_count() == 2);
                    if let Some(path) = this
                        .project
                        .model
                        .panes
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(|p| p.tabs.get(i))
                        .and_then(|t| t.path.clone())
                    {
                        this.record_recent_file(&path);
                    }
                    this.mark_active_session_read(cx);
                    this.changed(cx);
                })),
            ));
        }
        tabs = tabs
            .child(underline.line(("tab-line", id), p.selected, t.accent, 150))
            .child(
                row()
                    .id("add-tab")
                    .when(self.chrome.menu.is_none(), |d| {
                        d.tooltip(crate::shell::tip(self.t("create"), t))
                    })
                    .size(px(30.))
                    .ml(px(6.))
                    .justify_center()
                    .rounded_md()
                    .bg(t.active)
                    .border_1()
                    .border_color(t.border)
                    .text_color(t.accent)
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .child(symbol("plus", 16.))
                    .map(|d| {
                        self.menu_button(d, crate::shell::MenuTrigger::New(id, r.y + 38.), cx)
                    }),
            );
        let tab = p.tab();
        // Keep pane actions outside the scroll handle so drag slots only count tabs.
        let mut tab_bar = row()
            .w_full()
            .h(px(37.))
            .flex_none()
            .bg(t.panel)
            .border_b_1()
            .border_color(t.card_border)
            .child(tabs);
        let editing_markdown = markdown && tab.path.as_ref().is_some_and(|p| self.editors.open.contains_key(p));
        if let Preview::Markdown(_, _, info) = &tab.preview {
            let editable = tab.path.as_deref().filter(|_| !info.read_only || editing_markdown);
            tab_bar = tab_bar.child(self.markdown_actions(tab, r.w < 500., editable, cx).mx(px(4.)));
            if !editing_markdown {
                if let Some(path) = editable {
                    let path = path.to_owned();
                    tab_bar = tab_bar.child(
                        ui::icon_button(t, "edit-file", ui::ControlSize::Compact, symbol("edit-icon", 15.))
                            .mr(px(4.)).rounded_full()
                            .tooltip(ui::tooltip(format!("{}  F2", self.t("editFile")), t))
                            .on_click(cx.listener(move |this, _, w, cx| this.edit(path.clone(), 1, w, cx))),
                    );
                }
            }
        } else if let Some(path) = tab.path.as_deref().filter(|path| {
            matches!(tab.preview, Preview::NativeText | Preview::Text(_))
                && crate::docks::is_html(Some(path))
        }) {
            tab_bar = tab_bar.child(
                self.browser_button(("file-browser", tab.id), path, ui::ControlSize::Compact)
                    .mx(px(4.)),
            );
        } else if let Some(path) = tab.path.as_ref().filter(|p| crate::documents::is_csv(p)) {
            let path = path.clone();
            tab_bar = tab_bar.child(
                ui::icon_button(t, "csv-preview", ui::ControlSize::Compact, symbol("eye", 16.))
                    .mx(px(4.))
                    .tooltip(ui::tooltip(self.t("previewModePreview"), t))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_aux_file_path(path.clone(), true, cx))),
            );
        }
        let mut content = div()
            .id(("content", tab.id))
            .flex_1()
            .min_h_0()
            .overflow_scroll();
        content = match &tab.preview {
            Preview::FileHistory(_, page) => content.overflow_hidden().child(self.history_view(page, r.w, cx)),
            Preview::Revision(title, data, version) => content.overflow_hidden().child(self.revision_view(title, data, *version, cx)),
            Preview::GitLog(log) => content.overflow_hidden().child(self.git_log_view(log, r, cx)),
            Preview::Empty if tab.diff.is_some() => content.child(self.label(tab)),
            Preview::Empty => {
                if let Some(s) = tab.session.and_then(|id| self.project.model.session(id)) {
                    content
                        .overflow_hidden()
                        .child(self.session_view(s, id, cx))
                } else {
                    content.child(self.welcome(r, cx))
                }
            }
            Preview::NativeText | Preview::Text(_)
                if tab
                    .path
                    .as_ref()
                    .is_some_and(|path| self.editors.open.contains_key(path)) =>
            {
                let ed = tab.path.as_ref().and_then(|p| self.editors.open.get(p));
                let error = self.editors.mirrors.get(&id).and_then(|v| v.error())
                    .or_else(|| ed.and_then(|e| e.error.clone()));
                content.when_some(error.or_else(|| self.file_wait_label(tab.id)), |d, text| d.child(text))
            }
            Preview::Text(text) => content.child(
                div()
                    .p_4()
                    .font_family(CODE)
                    .line_height(px(21.))
                    .when(!self.project.preferences.wrap, |d| d.whitespace_nowrap())
                    .child(text.clone()),
            ),
            Preview::Markdown(text, blocks, _) => content
                .overflow_hidden()
                .child(self.markdown_body(tab, text, blocks, r.w, editing_markdown, cx)),
            Preview::Word(document) => {
                let (actions, body) = document.view(tab.id, r.w, false, self, window, cx);
                tab_bar = tab_bar.child(actions);
                content.overflow_hidden().child(body)
            }
            Preview::Pdf(_) | Preview::Spreadsheet(_) | Preview::Slides(_) | Preview::Media(_) => content
                .overflow_hidden()
                .child(self.document_view(tab, r, cx)),
            Preview::NativeText | Preview::Loading => content
                .when_some(self.file_wait_label(tab.id), |d, text| d.child(text)),
            Preview::Image(image) => content.overflow_hidden()
                .child(self.picture_view(tab, image, r, false, cx)),
            Preview::Office(text, _) => content.child(text.clone()),
            Preview::Unsupported => content.child(
                ui::col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .gap(px(32.))
                    .text_color(t.muted)
                    .child(symbol("file", 52.))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(14.))
                            .child(self.t("binaryUnsupported")),
                    ),
            ),
            Preview::Error(msg) => content.child(msg.clone()),
        };
        rect(r)
            .id(("pane", id))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.panel)
            .border_1()
            .border_color(t.card_border)
            .rounded_lg()
            .when(self.chrome.docks.open[1], |d| d.rounded_b(px(0.)))
            .when(self.chrome.docks.open[0] && r.x + r.w >= workspace.x + workspace.w - 0.01, |d| {
                d.rounded_r(px(0.)).border_r(px(0.))
            })
            .when(r.x > RAIL, |d| d.rounded_l(px(0.)).border_l(px(0.)))
            .when(r.y > TITLE, |d| d.rounded_t(px(0.)).border_t(px(0.)))
            .when(r.x + r.w < workspace.x + workspace.w - 0.01, |d| {
                d.rounded_r(px(0.)).border_r(px(0.))
            })
            .when(r.y + r.h < workspace.y + workspace.h - 0.01, |d| {
                d.rounded_b(px(0.)).border_b(px(0.))
            })
            .when(
                !(self.project.model.panes.len() == 1
                    && p.tabs.len() == 1
                    && matches!(tab.preview, Preview::Empty)
                    && tab.diff.is_none()
                    && tab.path.is_none()
                    && tab.session.is_none()),
                |d| d.child(tab_bar),
            )
            .child(crate::ui::motion::enter(("tab-body", tab.id), content))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if std::mem::take(&mut this.chrome.files.focused)
                        | std::mem::take(&mut this.tools.commit_focus)
                        | this.chrome.docks.focus.take().is_some()
                        || this.project.model.active != id
                    {
                        this.project.model.active = id;
                        this.changed(cx);
                    }
                }),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 键盘选择、恢复窗口和分屏布局变化也会使未读会话出现在前台。
        if self.tools.page != Some(Command::Settings) || self.current_settings_key(cx) != "archived" {
            self.tools.admin.release_archives();
        }
        self.mark_active_session_read(cx);
        self.chrome.menu_regions.borrow_mut().clear();
        self.chrome.menu_fade.update(self.chrome.menu, w, cx.reduce_motion());
        let dropdown = match &self.chrome.launch {
            Some(launch) => launch.open.then_some("launch-agents"),
            None => self.tools.pref_menu,
        };
        self.tools.pref_viewport = w.viewport_size();
        self.chrome.dropdown.update(dropdown, w, cx.reduce_motion());
        let panel = &mut self.agent_panel;
        let popup = if self.tools.pref_menu == Some("agent-strategies") {
            panel.update.as_ref().map(|update| (update.index, true))
        } else {
            None
        };
        panel.popup_fade.update(popup, w, cx.reduce_motion());
        self.sync_recording(cx);
        self.sync_voice(cx);
        self.finish_link(w, cx);
        if self.project.preferences.follow_system {
            let index = Self::system_palette(w, self.project.palette);
            if index != self.project.palette {
                self.project.palette = index;
                self.refresh_appearance(cx);
            }
        }
        // 普通分屏和底部终端在实际参与绘制时重新启用输出通知。
        for terminal in self.terminals.values().flat_map(|project|project.values()) {
            terminal.read(cx).set_visible(false);
        }
        self.advance_tree_preview(w, cx);
        self.sync_history(cx);
        self.sync_meter(cx);
        self.sync_diff(cx);
        let diff_rect = if self.diff.is_some() {
            let m = &self.project.model;
            let size = w.viewport_size();
            let (width, height) = (f32::from(size.width), f32::from(size.height));
            let (right, bottom) = self.chrome.docks.sizes(width, height);
            let frame = m
                .tree
                .frame(width - right, height - bottom, m.sidebar.then_some(m.width));
            frame
                .panes
                .into_iter()
                .find(|(id, _)| *id == m.active)
                .map(|(_, r)| r)
        } else {
            None
        };
        let diff_body = diff_rect.map(|r| {
            let tab = self.project.model.pane(self.project.model.active).tab().id;
            crate::ui::motion::enter(("diff-body", tab), self.diff_view(r, w, cx))
        });
        self.sync_editors(w, cx);
        self.sync_file_wait(cx);
        self.refresh_visible_usage(w, cx);
        let target = if self.tools.commit_focus {
            gpui::Focusable::focus_handle(self.commit_input(), cx)
        } else if self.tools.inline_diff || self.markdown_active()
            || (self.chrome.files.focused
                && matches!(self.panel, Panel::Files)
                && self.project.model.sidebar)
        {
            self.focus.clone()
        } else {
            self.active_preview().or_else(|| self.active_terminal())
                .map(|t| gpui::Focusable::focus_handle(t, cx))
                .unwrap_or_else(|| self.focus.clone())
        };
        if let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|d| d.copy.as_ref())
            .filter(|copy| !copy.submitting && self.chrome.close_dialog.is_none())
        {
            let name = gpui::Focusable::focus_handle(&copy.name_input, cx);
            let dest = gpui::Focusable::focus_handle(&copy.dest_input, cx);
            if !name.is_focused(w) && !dest.is_focused(w) {
                if copy.source_paths.len() == 1 {
                    name.focus(w, cx);
                } else {
                    dest.focus(w, cx);
                }
            }
        } else if self.chrome.close_dialog.is_some() || self.chrome.confirm.is_some() {
            if !self.focus.is_focused(w) {
                self.focus.focus(w, cx);
            }
        } else if let Some(form) = &self.tools.remote_form {
            form.focus(&self.focus, w, cx);
        } else if self.chrome.commands.popup.is_some() {
            self.command_focus(w, cx);
        } else if let Some(form) = &self.chrome.project_form {
            if !form.any_focused(w, cx) {
                gpui::Focusable::focus_handle(&form.input, cx).focus(w, cx);
            }
        } else if let Some(draft) = &self.chrome.links.question {
            let focus = gpui::Focusable::focus_handle(&draft.input, cx);
            if !focus.is_focused(w) {
                focus.focus(w, cx);
            }
        } else if let Some(l) = &self.chrome.launch {
            let f = if l.editing {
                gpui::Focusable::focus_handle(&l.input, cx)
            } else {
                self.focus.clone()
            };
            if !f.is_focused(w) {
                f.focus(w, cx)
            }
        } else if let Some(q) = &self.chrome.quick {
            let focus = gpui::Focusable::focus_handle(&q.input, cx);
            if !focus.is_focused(w) {
                focus.focus(w, cx);
            }
        } else if matches!(self.chrome.menu, Some((Popup::Branches { .. }, ..))) {
            let focus = self.chrome.branch_picker.as_ref()
                .and_then(|picker| picker.directory()
                    .filter(|field| gpui::Focusable::focus_handle(*field, cx).is_focused(w))
                    .or_else(||picker.visible_input()))
                .map(|input| gpui::Focusable::focus_handle(input, cx))
                .unwrap_or_else(|| self.focus.clone());
            if !focus.is_focused(w) {
                focus.focus(w, cx);
            }
        } else if self.chrome.menu.is_some() || self.chrome.links.visible() {
            if !self.focus.is_focused(w) {
                self.focus.focus(w, cx);
            }
        } else if self.tools.page.is_some() {
            self.page_focus(w, cx);
        } else if !target.is_focused(w) && !w.has_active_prompt() && !self.git_log_search_focused(w, cx) && !self.history_focused(w, cx) && !self.markdown_search_focused(w, cx) {
            target.focus(w, cx);
        }
        let size = w.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let t = self.theme;
        let m = &self.project.model;
        let (right, bottom) = self.chrome.docks.sizes(width, height);
        let main_width = width - right;
        let mut frame = m
            .tree
            .frame(main_width, height - bottom, m.sidebar.then_some(m.width));
        if let Some(sidebar) = &mut frame.sidebar {
            sidebar.h += bottom;
        }
        let show_side = match self.tools.page {
            Some(Command::Settings) => frame.sidebar.is_some_and(|s| width - s.x - s.w >= 790.),
            None | Some(Command::Search) => m.sidebar,
            _ => false,
        };
        self.chrome.side_fade.panel(show_side.then_some(self.panel), w, cx.reduce_motion());
        if show_side {
            self.chrome.side_rect = Some(frame.sidebar.unwrap_or(Rect {
                x: RAIL, y: TITLE, w: m.width.min(width), h: height - TITLE - STATUS,
            }));
        }
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font(ui_font(w))
            .text_size(px(13.))
            .text_color(t.text)
            .bg(t.app)
            .capture_key_down(cx.listener(Self::key))
            .capture_key_up(cx.listener(Self::voice_release))
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .on_any_mouse_down(cx.listener(Self::side_button))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _w, cx| {
                if this.chrome.docks.aux_resizing {
                    if !e.dragging() {
                        this.chrome.docks.aux_resizing = false;
                        this.chrome.docks.aux_drag_width = None;
                        cx.notify();
                        return;
                    }
                    let raw = f32::from(_w.viewport_size().width) - INSET - f32::from(e.position.x);
                    this.chrome.docks.aux_drag_width = Some(raw);
                    cx.notify();
                    return;
                }
                if this.chrome.docks.resizing {
                    this.chrome.docks.resizing = e.dragging();
                    this.chrome.docks.height = Some(
                        f32::from(_w.viewport_size().height) - STATUS - f32::from(e.position.y),
                    );
                    cx.notify();
                    return;
                }
                this.tree_move(e, cx);
                this.clear_stale_tree_hover(e.position, cx);
                if !e.dragging() {
                    this.drag = None;
                    return;
                }
                if let Some(h) = this.drag {
                    let offset = h.offset(e.position.x.into(), e.position.y.into());
                    if h.id == 0 {
                        if offset <= 140. {
                            this.tools.commit_focus = false;
                            this.project.model.sidebar = false;
                            this.drag = None;
                        } else {
                            let max_w = if this.tools.page == Some(Command::Settings) {
                                (f32::from(_w.viewport_size().width) - RAIL - 790.).clamp(220., 600.)
                            } else {
                                600.
                            };
                            this.project.model.width = offset.clamp(220., max_w)
                        }
                    } else {
                        this.project.model.tree.resize(h, offset);
                    }
                    this.changed(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, window, cx| {
                    if this.chrome.docks.aux_resizing {
                        if let Some(raw) = this.chrome.docks.aux_drag_width.take() {
                            if raw <= crate::docks::COLLAPSE_AUX_THRESHOLD {
                                this.chrome.docks.open[0] = false;
                                if this.chrome.docks.focus.is_some_and(|id| {
                                    this.chrome.docks.aux_sessions().any(|s| s == id)
                                }) {
                                    this.chrome.docks.focus = None;
                                }
                            } else {
                                let kind = this.chrome.docks.active_aux_kind();
                                let clamped = crate::docks::effective_aux_width(
                                    raw,
                                    f32::from(window.viewport_size().width),
                                );
                                this.chrome.docks.aux_widths.set(kind, Some(clamped));
                                this.project.preferences.aux_widths =
                                    this.chrome.docks.aux_widths.clone();
                                this.changed(cx);
                            }
                        }
                        this.chrome.docks.aux_resizing = false;
                        cx.notify();
                    }
                    if this.chrome.docks.resizing {
                        this.project.preferences.runner_height = this.chrome.docks.height;
                        this.changed(cx);
                    }
                    this.chrome.docks.resizing = false;
                    this.drag = None;
                    this.tree_up(e, window, cx)
                }),
            )
            .child(self.shell_header(w, cx))
            .child(self.rail(cx));
        let render_handle = |h: crate::layout::Handle, cx: &Context<Self>| {
            let dragging = self.drag.is_some_and(|d| d.id == h.id);
            let group = gpui::SharedString::from(format!("resize-handle-{}", h.id));
            let hover_color = gpui::Rgba {
                a: 0.45,
                ..t.tertiary
            };
            let drag_color = gpui::Rgba {
                a: 0.72,
                ..t.tertiary
            };
            let thickness = if h.id == 0 { 2. } else { DIVIDER };
            let line = div()
                .when(h.axis == Axis::X, |d| d.w(px(thickness)).h_full())
                .when(h.axis == Axis::Y, |d| d.h(px(thickness)).w_full())
                .when(h.id != 0, |d| d.bg(t.card_border))
                .when(dragging, |d| d.bg(drag_color))
                .when(!dragging, |d| {
                    d.group_hover(group.clone(), move |s| s.bg(hover_color))
                });
            rect(h.hit_bounds())
                .flex()
                .items_center()
                .justify_center()
                .group(group)
                .map(|d| {
                    if h.axis == Axis::X {
                        d.cursor_col_resize()
                    } else {
                        d.cursor_row_resize()
                    }
                })
                .child(line)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, _| this.drag = Some(h)),
                )
        };
        if let Some(page) = self.tools.page.filter(|p| *p != Command::Search) {
            let mut left = RAIL;
            let mut sidebar_handle = None;
            if page == Command::Settings {
                if let Some(side) = frame.sidebar.filter(|side| width - side.x - side.w >= 790.) {
                    left = side.x + side.w;
                    root = root.child(self.chrome.side_fade.layer(self.sidebar(self.panel, side, cx).rounded_r(px(0.))));
                    sidebar_handle = frame.handles.iter().copied().find(|h| h.id == 0);
                }
            }
            root = root.child(self.page_view(page, left, height, cx));
            if let Some(h) = sidebar_handle {
                root = root.child(render_handle(h, cx));
            }
        } else {
            if right > 0. {
                let dock_x = main_width - INSET;
                let dock_h = height - STATUS - TITLE;
                root = root.child(self.dock_view(
                    0,
                    Rect {
                        x: dock_x,
                        y: TITLE,
                        w: right,
                        h: dock_h,
                    },
                    w,
                    cx,
                ));
                root = root.child(self.aux_resize_handle(dock_x, TITLE, dock_h, cx));
            }
            if bottom > 0. {
                let x = frame.sidebar.map_or(RAIL, |r| r.x + r.w);
                root = root.child(self.dock_view(
                    1,
                    Rect {
                        x,
                        y: height - bottom - STATUS,
                        w: main_width - x - INSET,
                        h: bottom,
                    },
                    w,
                    cx,
                ));
            }
            if let Some(r) = frame.sidebar {
                root = root.child(self.chrome.side_fade.layer(self.sidebar(self.panel, r, cx).rounded_r(px(0.))));
            }
            if self.tools.inline_diff {
                let x = frame.sidebar.map_or(RAIL, |r| r.x + r.w);
                root = root.child(self.diff_surface(
                    Rect {
                        x,
                        y: TITLE,
                        w: main_width - x - INSET,
                        h: height - bottom - TITLE - STATUS,
                    },
                    cx,
                ));
            } else {
                let workspace = Rect {
                    x: RAIL,
                    y: TITLE,
                    w: main_width - RAIL - INSET,
                    h: height - bottom - TITLE - STATUS,
                };
                for (id, r) in frame.panes {
                    root = root.child(self.panel(m.pane(id), r, workspace, w, cx));
                }
            }
            if !self.tools.inline_diff {
                root = root.children(diff_body);
            }
            for h in frame
                .handles
                .into_iter()
                .filter(|h| !self.tools.inline_diff || h.id == 0)
            {
                root = root.child(render_handle(h, cx));
            }
            if self.voice.config.visible && height - bottom - TITLE - STATUS >= 54. {
                root = root.child(self.voice_trigger(right + INSET, bottom + STATUS, cx));
            }
        }
        // 窄屏和退出帧只叠加绘制，主舞台始终使用最终布局。
        if !show_side || frame.sidebar.is_none() {
            if let Some((panel, r)) = self.chrome.side_fade.key().zip(self.chrome.side_rect) {
                root = root.child(self.chrome.side_fade.layer(self.sidebar(panel, r, cx).occlude()));
            }
        }
        let tab = m.pane(m.active).tab();
        let failure = self.failure.as_deref().map(|reason| match reason {
            "WORKSPACE_CONFLICT" => self.t("conflict"),
            "INVALID_WORKSPACE" => self.t("invalid"),
            e => format!(
                "{} · {e}",
                self.t(if self.dirty { "unsaved" } else { "error" })
            ),
        });
        let conflict = self.failure.as_deref() == Some("WORKSPACE_CONFLICT");
        let status = failure
            .or_else(|| self.hover.clone())
            .unwrap_or_default();
        let visible = |key: &str| !m.hidden_status.contains(key);
        let ed = tab.path.as_ref().and_then(|p| self.editors.open.get(p));
        let bar = row()
            .absolute()
            .bottom_0()
            .w_full()
            .h(px(STATUS))
            .px_3()
            .gap(px(if width < 800. { 5. } else { 11. }))
            .text_size(px(12.))
            .text_color(t.muted)
            .on_mouse_down(MouseButton::Right, cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                this.popup(Popup::Status(crate::status_bar::Menu::Options), e.position.x.into(), 0., cx);
                cx.stop_propagation();
            }))
            .children(self.meter_button(width, cx))
            .when(self.project.preferences.show_pet, |d| {
                d.child(self.pet_icon(cx))
            })
            .when(self.failure.is_some() && self.dirty, |d| {
                d.child(
                    row()
                        .id("retry")
                        .cursor_pointer()
                        .child(self.t(if conflict { "reload" } else { "retry" }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if conflict {
                                if this.failure.as_deref() != Some("WORKSPACE_CONFLICT") {
                                    return;
                                }
                                match this.database.load(&this.project.root) {
                                    Ok(project) => {
                                        this.save_task = None;
                                        this.dirty = false;
                                        this.failure = None;
                                        this.project = project;
                                        this.hydrate(cx);
                                    }
                                    Err(e) => this.failure = Some(e),
                                }
                            } else {
                                this.flush();
                            }
                            cx.notify();
                        })),
                )
            })
            .when_some(tab.path.as_ref().filter(|_| status.is_empty() && visible("statusPath")), |d, p| {
                let mut crumb = row().min_w_0().overflow_hidden().gap_2();
                let paths = status_paths(&self.project.root, p);
                if paths.is_empty() {
                    return d.child(crumb.child(div().truncate().child(p.display().to_string())));
                }
                for (i, path) in paths.into_iter().enumerate() {
                    if i > 0 {
                        crumb = crumb.child(symbol("right", 10.));
                    }
                    let file = path == p;
                    let target = path.to_owned();
                    crumb = crumb.child(
                        row()
                            .id(("status-path", i))
                            .min_w_0()
                            .h(px(22.))
                            .gap_2()
                            .cursor_pointer()
                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                            .when(i == 0, |s| s.child(symbol("files", 14.)))
                            .when(file, |s| s.child(crate::file_icons::icon(p, false, false, t)))
                            .child(div().truncate().child(name(path)))
                            .tooltip(crate::shell::tip(path.display().to_string(), t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reveal_status_path(target.clone(), file, cx);
                            })),
                    );
                }
                d.child(crumb)
            })
            .child(div().flex_1().truncate().child(status))
            .children(self.status_progress(width, cx))
            .children(self.status_items(tab, ed, width, cx))
            .when_some(self.tools.git.as_ref().filter(|_| visible("statusBranch")), |d, repo| {
                let branch = self.git_branch_label(repo);
                let open = matches!(
                    self.chrome.menu,
                    Some((Popup::Branches { above_status: true }, ..))
                ) && !self.tree_picker_open();
                d.child(
                    row()
                        .id("branch")
                        .h(px(22.))
                        .px_1()
                        .rounded_md()
                        .flex_shrink_0()
                        .cursor_pointer()
                        .gap_1()
                        .when(open, |d| d.bg(t.active))
                        .hover(move |d| d.bg(if open { t.active } else { t.hover }))
                        .child(symbol("git", 15.))
                        .child(
                            div()
                                .max_w(px((width * 0.18).min(220.)))
                                .truncate()
                                .child(branch.clone()),
                        )
                        .children(self.git_branch_counts(cx))
                        .child(symbol(if open { "up" } else { "down" }, 11.))
                        .tooltip(crate::shell::tip(branch, t))
                        .map(|d| self.menu_button(d, crate::shell::MenuTrigger::Branches(true), cx)),
                )
            })
            .children(self.agent_version(width))
            .when(visible("statusNotices"), |d| d.child(self.status_bell(cx)));
        root = root.children(self.file_hover_spillover(show_side, width, w));
        if let Some((x, y, w, h)) = self.chrome.files.marquee {
            root = root.child(
                rect(Rect { x, y, w, h })
                    .bg(gpui::Rgba {
                        a: 0.14,
                        ..t.accent
                    })
                    .border_1()
                    .border_color(t.accent),
            )
        }
        if let Some(preview) = &self.chrome.files.drag_preview {
            let label = name(&preview.path);
            let target_dir = self.chrome.files.target.as_ref();
            let dest_label = if preview.target_terminal {
                Some(("terminal", self.labels["terminal"].as_str().unwrap_or("Terminal").to_owned()))
            } else {
                target_dir.map(|dir| {
                    let dir_name = if dir == &self.project.root {
                        name(&self.project.root)
                    } else {
                        name(dir)
                    };
                    ("files", dir_name)
                })
            };
            let has_dest = dest_label.is_some();
            let copy_mode = preview.copy && !preview.target_terminal;
            let max_width = width.min(260.);
            let px_x = (preview.x + 14.).min(width - max_width);
            let px_y = (preview.y + 12.).min((height - 64.).max(0.));
            let copy_text = self.labels["copy"].as_str().unwrap_or("Copy");
            let header = row()
                .gap(px(6.))
                .child(crate::file_icons::icon(
                    &preview.path,
                    preview.is_dir,
                    false,
                    t,
                ))
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(180.))
                        .truncate()
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text)
                        .child(label),
                )
                .when(preview.count > 1, |d| {
                    d.child(ui::count_badge(t, preview.count))
                })
                .when(copy_mode, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_sm()
                            .bg(crate::ui::mix_color(t.panel, t.accent, 0.14))
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(format!("+ {copy_text}")),
                    )
                });
            let chip = crate::ui::popup_surface(t)
                .absolute()
                .left(px(px_x))
                .top(px(px_y))
                .max_w(px(max_width))
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(10.))
                .py(px(6.))
                .rounded_lg()
                .border_color(if has_dest {
                    crate::ui::mix_color(t.border, t.accent, 0.5)
                } else {
                    t.border
                })
                .child(header)
                .when_some(dest_label, |d, (icon_name, dest)| {
                    d.child(
                        row()
                            .gap(px(4.))
                            .pt(px(3.))
                            .border_t_1()
                            .border_color(crate::ui::mix_color(t.panel, t.border, 0.6))
                            .text_size(px(11.))
                            .text_color(t.accent)
                            .child(symbol(icon_name, 11.))
                            .child(div().max_w(px(210.)).truncate().child(format!("→ {dest}"))),
                    )
                });
            root = root.child(chip);
        }
        let mut root = root
            .child(bar)
            .children(self.meter_card(width, height, cx))
            .children(self.graph_hover_card(width, height, cx));
        self.chrome.search_fade.update((self.tools.page == Some(Command::Search)).then_some(()), w, cx.reduce_motion());
        if self.chrome.search_fade.key().is_some() {
            root = root.child(self.chrome.search_fade.layer(self.search_modal(width, height, cx)));
        }
        root = root
            .children(self.ext_modal(w, width, height, cx))
            .children(self.notification_webhook_modal(w, width, height, cx))
            .children(self.agent_details_modal(w, width, height, cx));
        self.overlay(root, w, width, height, cx)
            .children(self.onboarding_modal(w, width, height, cx))
            .child(self.toast_layer(cx))
            .child(crate::editor::overlays::finish_frame(diff_rect))
    }
}

#[test]
fn status_paths_keep_each_directory_and_file_distinct() {
    let root = Path::new("project");
    let file = root.join("src").join("src");
    assert_eq!(
        status_paths(root, &file),
        vec![root, Path::new("project/src"), &file]
    );
    assert!(status_paths(root, Path::new("project2/src")).is_empty());
}

#[test]
fn session_age_uses_the_sidebar_language_and_rounded_units() {
    let zh = locale(1);
    assert_eq!(session_age(&zh, 0), "几秒前");
    assert_eq!(session_age(&zh, 45_000), "1 分钟前");
    assert_eq!(session_age(&zh, 90_000), "2 分钟前");
    assert_eq!(session_age(&zh, 3_600_000), "1 小时前");
    assert_eq!(session_age(&zh, 4 * 86_400_000), "4 天前");
    assert_eq!(session_age(&locale(0), 300_000), "5分前");
    assert_eq!(session_age(&locale(2), 300_000), "5 minutes ago");
    for index in 0..LOCALES.len() {
        let labels = locale(index);
        for key in ["sessionLastActivity", "sessionCreatedAt"] {
            assert!(labels[key].as_str().expect("time label").contains("{{time}}"));
        }
    }
}

#[test]
fn tab_close_matches_original_hover_targets() {
    for active in [false, true] {
        assert_eq!(tab_close(false, false, active), TabClose::OverAction);
        assert_eq!(tab_close(true, true, active), TabClose::OverAction);
    }
    assert_eq!(tab_close(true, false, false), TabClose::OverTab);
    assert_eq!(tab_close(true, false, true), TabClose::Always);
}

#[test]
fn partition_sessions_separates_pinned_recent_and_stale() {
    let day = 86_400_000_u64;
    let now = 20 * day;
    let mut model = super::model::Model::default();
    let specs = [
        (true, day),        // pinned even though old
        (false, now - day), // recent
        (false, day),       // stale
        (false, day),       // running -> stays in recent
    ];
    let mut ids = Vec::new();
    for (pinned, last_used) in specs {
        let id = model.register_session(super::model::Agent::Codex, PathBuf::from("."));
        let s = model.sessions.last_mut().expect("session");
        s.pinned = pinned;
        s.last_used = last_used;
        s.created_at = last_used;
        ids.push(id);
    }
    let running_id = ids[3];
    let (pinned, recent, stale) =
        partition_sessions(model.sidebar_sessions(), 7, now, |id| id == running_id);
    assert_eq!(pinned.iter().map(|s| s.id).collect::<Vec<_>>(), vec![ids[0]]);
    assert_eq!(
        recent.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![ids[1], ids[3]]
    );
    assert_eq!(stale.iter().map(|s| s.id).collect::<Vec<_>>(), vec![ids[2]]);

    for index in 0..LOCALES.len() {
        let labels = locale(index);
        for key in ["pinnedSection", "sessionsSection", "staleGroup"] {
            assert!(!labels[key].as_str().expect("group label").is_empty());
        }
    }
}
