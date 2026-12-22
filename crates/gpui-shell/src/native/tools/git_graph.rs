use super::git_sidebar::{graph_node, ROW_HORIZONTAL_INSET, SWIMLANE_WIDTH};
use super::*;
use crate::{
    git::{
        self,
        details::{self, GraphRef, RefKind},
        log::Detail,
        Action,
    },
    layout::Rect,
    shell::{symbol, tip, Popup},
    style::CODE,
    ui,
};
use gpui::{
    canvas, point, prelude::*, px, rgb, Context, Div, FontWeight,
    MouseButton, PathBuilder, Rgba, ScrollHandle, Task,
};
use std::{collections::HashMap, path::Path, time::Duration};

const ROW_HEIGHT: f32 = 22.;
const HOVER_OPEN_DELAY_MS: u64 = 240;
const HOVER_CLOSE_DELAY_MS: u64 = 220;
const HOVER_CARD_PADDING: f32 = 12.;
const HOVER_CARD_MAX_WIDTH: f32 = 760.;
const HOVER_CARD_MIN_WIDTH: f32 = 460.;
const HOVER_CARD_OFFSET: f32 = 8.;
const HOVER_CARD_ESTIMATED_HEIGHT: f32 = 340.;
const HOVER_CARD_MAX_HEIGHT_RATIO: f32 = 2. / 3.;

#[derive(Clone)]
pub(crate) struct HoverCard {
    pub oid: String,
    pub summary: String,
    pub author: String,
    pub timestamp_secs: i64,
    pub refs: Vec<GraphRef>,
    pub worktrees: Vec<String>,
    pub anchor_y: f32,
    pub anchor_right: f32,
    pub loading: bool,
    pub detail: Option<Detail>,
}

pub(crate) struct GraphState {
    pub hovered_commit: Option<String>,
    pub hover_card: Option<HoverCard>,
    pub hover_card_active: bool,
    hover_timer: Option<Task<()>>,
    hover_detail_task: Option<Task<()>>,
    suppressed_commit: Option<String>,
    pub expanded_commit: Option<String>,
    pub expanded_loading: bool,
    pub expanded_error: bool,
    detail_task: Option<Task<()>>,
    pub detail_cache: HashMap<String, Detail>,
    pub selected_file: Option<String>,
    pub context_oid: Option<String>,
    pub worktrees_open: bool,
    pub scroll: ScrollHandle,
    pub load_more_busy: bool,
    pub load_more_error: bool,
    load_more_task: Option<Task<()>>,
}

impl Default for GraphState {
    fn default() -> Self {
        Self {
            hovered_commit: None,
            hover_card: None,
            hover_card_active: false,
            hover_timer: None,
            hover_detail_task: None,
            suppressed_commit: None,
            expanded_commit: None,
            expanded_loading: false,
            expanded_error: false,
            detail_task: None,
            detail_cache: HashMap::new(),
            selected_file: None,
            context_oid: None,
            worktrees_open: false,
            scroll: ScrollHandle::new(),
            load_more_busy: false,
            load_more_error: false,
            load_more_task: None,
        }
    }
}

impl GraphState {
    pub(crate) fn clear_hover(&mut self) {
        self.hover_timer = None;
        self.hover_detail_task = None;
        self.hover_card_active = false;
        self.hover_card = None;
        self.worktrees_open = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct HoverLayout {
    left: f32,
    top: f32,
    width: f32,
    max_height: f32,
}

fn hover_card_layout(
    anchor_y: f32,
    anchor_right: f32,
    viewport_w: f32,
    viewport_h: f32,
    measured_h: f32,
) -> HoverLayout {
    let max_vw = (viewport_w - HOVER_CARD_PADDING * 2.).max(0.);
    let preferred_w = HOVER_CARD_MAX_WIDTH.min(max_vw);
    let min_w = HOVER_CARD_MIN_WIDTH.min(max_vw);
    let available_right = (viewport_w - anchor_right - HOVER_CARD_OFFSET - HOVER_CARD_PADDING).max(0.);
    let width = preferred_w.min(min_w.max(available_right));
    let max_left = (viewport_w - width - HOVER_CARD_PADDING).max(HOVER_CARD_PADDING);
    let left = (anchor_right + HOVER_CARD_OFFSET)
        .max(HOVER_CARD_PADDING)
        .min(max_left);

    let full_h = (viewport_h - HOVER_CARD_PADDING * 2.).max(0.);
    let max_height = full_h.min((viewport_h * HOVER_CARD_MAX_HEIGHT_RATIO).round());
    let visible_h = measured_h.max(0.).min(max_height);
    let max_top = (viewport_h - visible_h - HOVER_CARD_PADDING).max(HOVER_CARD_PADDING);
    let top = (anchor_y - 6.).max(HOVER_CARD_PADDING).min(max_top);

    HoverLayout {
        left,
        top,
        width,
        max_height,
    }
}

fn format_commit_time(timestamp_secs: i64, lang: usize) -> String {
    let Some(dt) = chrono::DateTime::from_timestamp(timestamp_secs, 0) else {
        return String::new();
    };
    let local = dt.with_timezone(&chrono::Local);
    if lang <= 1 {
        local.format("%Y年%m月%d日 %H:%M").to_string()
    } else {
        local.format("%Y-%m-%d %H:%M").to_string()
    }
}

fn format_relative_time(timestamp_secs: i64, now_secs: i64, lang: usize) -> String {
    let elapsed = (now_secs - timestamp_secs).max(0);
    let (value, unit_zh, unit_ja, unit_en) = if elapsed >= 365 * 86_400 {
        (elapsed / (365 * 86_400), "年", "年", "year")
    } else if elapsed >= 30 * 86_400 {
        (elapsed / (30 * 86_400), "个月", "か月", "month")
    } else if elapsed >= 86_400 {
        (elapsed / 86_400, "天", "日", "day")
    } else if elapsed >= 3_600 {
        (elapsed / 3_600, "小时", "時間", "hour")
    } else if elapsed >= 60 {
        (elapsed / 60, "分钟", "分", "minute")
    } else {
        (elapsed, "秒", "秒", "second")
    };
    match lang {
        1 => format!("{value}{unit_zh}前"),
        0 => format!("{value}{unit_ja}前"),
        _ => {
            let suffix = if value == 1 { "" } else { "s" };
            format!("{value} {unit_en}{suffix} ago")
        }
    }
}

fn lane_lines(lanes: &[u32], columns: usize, height: f32) -> Div {
    let lanes = lanes.to_vec();
    let width = SWIMLANE_WIDTH * (columns + 1) as f32;
    div().flex_none().w(px(width)).h(px(height)).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let top = bounds.top();
                let bottom = bounds.bottom();
                for (index, &color) in lanes.iter().enumerate() {
                    let x = bounds.left() + px(SWIMLANE_WIDTH * (index as f32 + 1.));
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(x, top));
                    path.line_to(point(x, bottom));
                    if let Ok(built) = path.build() {
                        window.paint_path(built, rgb(color));
                    }
                }
            },
        )
        .size_full(),
    )
}

fn split_git_path(path: &str) -> (String, String) {
    let normalized = path.replace('\\', "/");
    let parts: Vec<&str> = normalized.split('/').collect();
    let file_name = parts.last().copied().unwrap_or(normalized.as_str()).to_owned();
    let parent = if parts.len() > 1 {
        parts[..parts.len() - 1].join("\\")
    } else {
        String::new()
    };
    (file_name, parent)
}

fn file_status_color(status: char, t: Theme) -> Rgba {
    match status {
        'A' => t.green,
        'D' | '?' => t.danger,
        'R' | 'C' => t.accent,
        'T' | 'U' => t.yellow,
        _ => t.yellow,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InlineSpan {
    Text(String),
    Code(String),
}

fn parse_inline_code(line: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        if start > 0 {
            spans.push(InlineSpan::Text(rest[..start].to_owned()));
        }
        let after_open = &rest[start + 1..];
        if let Some(end) = after_open.find('`') {
            let code = &after_open[..end];
            if !code.is_empty() {
                spans.push(InlineSpan::Code(code.to_owned()));
            } else {
                spans.push(InlineSpan::Text("``".to_owned()));
            }
            rest = &after_open[end + 1..];
        } else {
            spans.push(InlineSpan::Text(rest[start..].to_owned()));
            rest = "";
            break;
        }
    }
    if !rest.is_empty() {
        spans.push(InlineSpan::Text(rest.to_owned()));
    }
    spans
}

fn render_inline_line(text: &str, t: Theme, color: Rgba) -> Div {
    let spans = parse_inline_code(text);
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(2.))
        .text_size(px(12.))
        .line_height(px(19.))
        .text_color(color);
    for span in spans {
        match span {
            InlineSpan::Text(value) => {
                for segment in value.split_inclusive(' ') {
                    line = line.child(div().child(segment.to_owned()));
                }
            }
            InlineSpan::Code(code) => {
                line = line.child(
                    div()
                        .px(px(4.))
                        .rounded(px(3.))
                        .bg(t.hover)
                        .border_1()
                        .border_color(t.card_border)
                        .font_family(CODE)
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(t.accent)
                        .child(code),
                );
            }
        }
    }
    line
}

fn render_commit_body(body: &str, t: Theme) -> Div {
    let mut container = ui::col().gap(px(3.)).mt(px(4.));
    let mut in_code_block = false;
    let mut code_lines: Vec<&str> = Vec::new();
    for raw in body.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            if in_code_block {
                container = container.child(
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .bg(t.hover)
                        .border_1()
                        .border_color(t.card_border)
                        .font_family(CODE)
                        .text_size(px(11.))
                        .line_height(px(16.))
                        .text_color(t.text)
                        .child(code_lines.join("\n")),
                );
                code_lines.clear();
            }
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            code_lines.push(raw);
            continue;
        }
        if trimmed.is_empty() {
            container = container.child(div().h(px(4.)));
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("# ") {
            container = container.child(
                render_inline_line(heading.trim_start_matches('#').trim(), t, t.text)
                    .font_weight(FontWeight::SEMIBOLD),
            );
        } else if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            container = container.child(
                ui::row()
                    .items_start()
                    .pl(px(6.))
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .text_color(t.tertiary)
                            .child("•"),
                    )
                    .child(div().flex_1().min_w_0().child(render_inline_line(bullet, t, t.muted))),
            );
        } else if let Some(quote) = trimmed.strip_prefix("> ") {
            container = container.child(
                div()
                    .pl(px(8.))
                    .border_l_2()
                    .border_color(t.card_border)
                    .child(render_inline_line(quote, t, t.muted)),
            );
        } else {
            container = container.child(render_inline_line(trimmed, t, t.muted));
        }
    }
    if in_code_block && !code_lines.is_empty() {
        container = container.child(
            div()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .bg(t.hover)
                .border_1()
                .border_color(t.card_border)
                .font_family(CODE)
                .text_size(px(11.))
                .line_height(px(16.))
                .text_color(t.text)
                .child(code_lines.join("\n")),
        );
    }
    container
}

impl Workbench {
    fn schedule_graph_hover_open(
        &mut self,
        card: HoverCard,
        cx: &mut Context<Self>,
    ) {
        if self.tools.graph_state.suppressed_commit.as_deref() == Some(card.oid.as_str()) {
            return;
        }
        self.tools.graph_state.suppressed_commit = None;
        let oid_str = card.oid.clone();
        self.tools.graph_state.hover_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(HOVER_OPEN_DELAY_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.tools.graph_state.hovered_commit.as_deref() != Some(oid_str.as_str()) {
                    return;
                }
                let cached = this.tools.graph_state.detail_cache.get(&oid_str).cloned();
                let mut opened = card;
                opened.loading = cached.is_none();
                opened.detail = cached.clone();
                this.tools.graph_state.worktrees_open = false;
                this.tools.graph_state.hover_card = Some(opened);
                if cached.is_none() {
                    this.fetch_commit_detail(oid_str.clone(), false, cx);
                }
                cx.notify();
            });
        }));
    }

    fn schedule_graph_hover_close(&mut self, cx: &mut Context<Self>) {
        self.tools.graph_state.hover_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(HOVER_CLOSE_DELAY_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.tools.graph_state.hover_card_active {
                    this.tools.graph_state.suppressed_commit = None;
                    this.tools.graph_state.clear_hover();
                    cx.notify();
                }
            });
        }));
    }

    fn fetch_commit_detail(&mut self, oid_str: String, for_expand: bool, cx: &mut Context<Self>) {
        let Ok(oid) = git2::Oid::from_str(&oid_str) else {
            if for_expand {
                self.tools.graph_state.expanded_loading = false;
                self.tools.graph_state.expanded_error = true;
            }
            return;
        };
        let Some(root) = self.tools.git.as_ref().map(|repo| repo.root.clone()) else {
            return;
        };
        let task = cx.background_spawn(async move { git::log::inspect(&root, oid, "") });
        let handle = cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(detail) => {
                        this.tools
                            .graph_state
                            .detail_cache
                            .insert(oid_str.clone(), detail.clone());
                        if for_expand
                            && this.tools.graph_state.expanded_commit.as_deref()
                                == Some(oid_str.as_str())
                        {
                            this.tools.graph_state.expanded_loading = false;
                            this.tools.graph_state.expanded_error = false;
                        }
                        if let Some(card) = &mut this.tools.graph_state.hover_card {
                            if card.oid == oid_str {
                                card.loading = false;
                                card.detail = Some(detail);
                            }
                        }
                    }
                    Err(_) => {
                        if for_expand
                            && this.tools.graph_state.expanded_commit.as_deref()
                                == Some(oid_str.as_str())
                        {
                            this.tools.graph_state.expanded_loading = false;
                            this.tools.graph_state.expanded_error = true;
                        }
                        if let Some(card) = &mut this.tools.graph_state.hover_card {
                            if card.oid == oid_str {
                                card.loading = false;
                                card.detail = None;
                            }
                        }
                    }
                }
                cx.notify();
            });
        });
        if for_expand {
            self.tools.graph_state.detail_task = Some(handle);
        } else {
            self.tools.graph_state.hover_detail_task = Some(handle);
        }
    }

    fn toggle_graph_commit(&mut self, oid_str: String, cx: &mut Context<Self>) {
        self.tools.graph_state.suppressed_commit = Some(oid_str.clone());
        self.tools.graph_state.clear_hover();
        self.tools.graph_state.selected_file = None;
        if self.tools.graph_state.expanded_commit.as_deref() == Some(oid_str.as_str()) {
            self.tools.graph_state.expanded_commit = None;
            self.tools.graph_state.expanded_loading = false;
            self.tools.graph_state.expanded_error = false;
            self.tools.graph_state.detail_task = None;
            cx.notify();
            return;
        }
        self.tools.graph_state.expanded_commit = Some(oid_str.clone());
        if self.tools.graph_state.detail_cache.contains_key(&oid_str) {
            self.tools.graph_state.expanded_loading = false;
            self.tools.graph_state.expanded_error = false;
            self.tools.graph_state.detail_task = None;
        } else {
            self.tools.graph_state.expanded_loading = true;
            self.tools.graph_state.expanded_error = false;
            self.fetch_commit_detail(oid_str, true, cx);
        }
        cx.notify();
    }

    fn load_more_graph(&mut self, cx: &mut Context<Self>) {
        if self.tools.graph_state.load_more_busy {
            return;
        }
        let Some(repo) = &self.tools.git else {
            return;
        };
        let root = repo.root.clone();
        let next_limit = repo.history.len() + git::GRAPH_PAGE_SIZE;
        self.tools.graph_state.load_more_busy = true;
        self.tools.graph_state.load_more_error = false;
        let task = cx.background_spawn(async move { git::graph_page(&root, next_limit) });
        self.tools.graph_state.load_more_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.tools.graph_state.load_more_busy = false;
                match result {
                    Ok((history, graph, more)) => {
                        this.tools.graph_state.load_more_error = false;
                        if let Some(repo) = &mut this.tools.git {
                            repo.history = history;
                            repo.graph = graph;
                            repo.graph_more = more;
                        }
                    }
                    Err(_) => {
                        this.tools.graph_state.load_more_error = true;
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        self.tools.graph_state.detail_cache.clear();
        self.tools.graph_state.clear_hover();
        self.tools.graph_state.expanded_loading = false;
        self.tools.graph_state.expanded_error = false;
        self.refresh_chrome(cx);
    }

    pub(super) fn history_list(&self, repo: &git::Snapshot, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let gs = &self.tools.graph_state;
        let selected_bg = details::mix_rgba(t.accent, t.panel, 0.12);
        let anchor_right = r.x + r.w;
        // branch bar (36) + tabs (32) + graph subheader (28)
        let list_top = r.y + 36. + 32. + 28.;
        let scroll_offset_y = f32::from(gs.scroll.offset().y);

        let subheader = ui::row()
            .h(px(28.))
            .px(px(10.))
            .justify_between()
            .border_b_1()
            .border_color(t.sidebar_border)
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.tertiary)
                    .child(self.t("gitGraphPanel")),
            )
            .child(
                ui::icon_button(
                    t,
                    "git-graph-refresh",
                    ui::ControlSize::IconSm,
                    div().text_color(t.muted).child(symbol("reload", 12.)),
                )
                .size(px(22.))
                .tooltip(tip(self.t("refresh"), t))
                .when(!self.tools.git_busy, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.refresh_graph(cx)))
                }),
            );

        let mut list = column()
            .flex_1()
            .id("graph-list")
            .overflow_y_scroll()
            .track_scroll(&gs.scroll)
            .when(repo.history.is_empty(), |d| {
                d.child(
                    ui::col()
                        .items_center()
                        .justify_center()
                        .py(px(40.))
                        .gap_2()
                        .text_color(t.tertiary)
                        .child(symbol("git", 20.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .child(self.t("gitGraphPlaceholder")),
                        ),
                )
            });

        let mut visual_row: usize = 0;
        for (i, ((id, summary), node)) in repo.history.iter().zip(&repo.graph).enumerate() {
            let click_id = id.clone();
            let hover_id = id.clone();
            let context_id = id.clone();
            let expanded = gs.expanded_commit.as_deref() == Some(id.as_str());
            let hovered = gs.hovered_commit.as_deref() == Some(id.as_str());
            let row_bg = if expanded {
                selected_bg
            } else if hovered {
                t.hover
            } else {
                t.panel
            };
            let row_y = list_top + visual_row as f32 * ROW_HEIGHT + scroll_offset_y;
            visual_row += 1;

            let hover_card_seed = HoverCard {
                oid: id.clone(),
                summary: summary.clone(),
                author: node.author.clone(),
                timestamp_secs: node.timestamp_secs,
                refs: node.refs.clone(),
                worktrees: node.worktrees.clone(),
                anchor_y: row_y,
                anchor_right,
                loading: false,
                detail: None,
            };

            let mut badges = ui::row()
                .flex_none()
                .min_w_0()
                .overflow_hidden()
                .gap(px(4.))
                .max_w(px(140.));
            for r_ref in node.refs.iter().take(3) {
                let (bg, fg) = details::badge_colors(r_ref.color, t.text, t.panel);
                let is_head_ref = r_ref.kind == RefKind::Head;
                badges = badges.child(
                    div()
                        .flex_none()
                        .max_w(px(100.))
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(10.))
                        .bg(bg)
                        .text_color(fg)
                        .text_size(px(11.))
                        .font_weight(if is_head_ref {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .truncate()
                        .child(r_ref.name.clone()),
                );
            }
            if !node.worktrees.is_empty() {
                let count_label = self
                    .t("gitGraphWorktreeCount")
                    .replace("{{count}}", &node.worktrees.len().to_string());
                badges = badges.child(
                    div()
                        .id(("wt-badge", i))
                        .flex_none()
                        .h(px(18.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(Rgba { a: 0.28, ..t.muted })
                        .text_color(t.muted)
                        .text_size(px(10.))
                        .font_weight(FontWeight::MEDIUM)
                        .tooltip(tip(node.worktrees.join("\n"), t))
                        .child(count_label),
                );
            }
            let has_badges = !node.refs.is_empty() || !node.worktrees.is_empty();

            list = list.child(
                ui::row()
                    .id(("history", i))
                    .h(px(ROW_HEIGHT))
                    .px(px(ROW_HORIZONTAL_INSET))
                    .cursor_pointer()
                    .bg(row_bg)
                    .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                        if *inside {
                            if this.tools.graph_state.hovered_commit.as_deref()
                                != Some(hover_id.as_str())
                            {
                                this.tools.graph_state.hovered_commit = Some(hover_id.clone());
                                this.schedule_graph_hover_open(hover_card_seed.clone(), cx);
                                cx.notify();
                            }
                        } else if this.tools.graph_state.hovered_commit.as_deref()
                            == Some(hover_id.as_str())
                        {
                            this.tools.graph_state.hovered_commit = None;
                            this.schedule_graph_hover_close(cx);
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.tools.graph_state.clear_hover();
                            this.tools.graph_state.context_oid = Some(context_id.clone());
                            this.popup(
                                Popup::Commit,
                                e.position.x.into(),
                                e.position.y.into(),
                                cx,
                            );
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_graph_commit(click_id.clone(), cx)
                    }))
                    .child(graph_node(node, ROW_HEIGHT, row_bg, expanded || hovered))
                    .child(
                        ui::row()
                            .flex_1()
                            .min_w_0()
                            .pl(px(8.))
                            .gap(px(6.))
                            .when(has_badges, |d| d.child(badges))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(t.text)
                                    .font_weight(if node.head {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .child(summary.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(CODE)
                                    .text_color(t.tertiary)
                                    .text_size(px(11.))
                                    .child(id[..7].to_string()),
                            ),
                    ),
            );

            if expanded {
                let lanes = &node.continuing_lanes;
                let cols = node.columns.max(lanes.len());
                if gs.expanded_loading {
                    visual_row += 1;
                    list = list.child(
                        ui::row()
                            .h(px(ROW_HEIGHT))
                            .px(px(ROW_HORIZONTAL_INSET))
                            .child(lane_lines(lanes, cols, ROW_HEIGHT))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .pl(px(12.))
                                    .text_size(px(11.))
                                    .text_color(t.tertiary)
                                    .child(self.t("gitGraphFilesLoading")),
                            ),
                    );
                } else if gs.expanded_error {
                    visual_row += 1;
                    list = list.child(
                        ui::row()
                            .h(px(ROW_HEIGHT))
                            .px(px(ROW_HORIZONTAL_INSET))
                            .child(lane_lines(lanes, cols, ROW_HEIGHT))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .pl(px(12.))
                                    .text_size(px(11.))
                                    .text_color(t.danger)
                                    .child(self.t("gitGraphFilesLoadFailed")),
                            ),
                    );
                } else if let Some(detail) = gs.detail_cache.get(id.as_str()) {
                    if detail.files.is_empty() {
                        visual_row += 1;
                        list = list.child(
                            ui::row()
                                .h(px(ROW_HEIGHT))
                                .px(px(ROW_HORIZONTAL_INSET))
                                .child(lane_lines(lanes, cols, ROW_HEIGHT))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .pl(px(12.))
                                        .text_size(px(11.))
                                        .text_color(t.tertiary)
                                        .child(self.t("gitGraphFilesEmpty")),
                                ),
                        );
                    } else if let Ok(oid) = git2::Oid::from_str(id) {
                        for (fi, file) in detail.files.iter().enumerate() {
                            visual_row += 1;
                            let (file_name, parent_dir) = split_git_path(&file.path);
                            let file_key = format!("{id}:{}", file.path);
                            let is_selected = gs.selected_file.as_deref() == Some(file_key.as_str());
                            let deleted = file.status == 'D';
                            let status_color = file_status_color(file.status, t);
                            let action =
                                Action::ShowFile(oid, file.path.clone(), file.old.clone());
                            let tooltip_text = match &file.old {
                                Some(old) => format!("{old} → {}", file.path),
                                None => file.path.clone(),
                            };
                            list = list.child(
                                ui::row()
                                    .h(px(ROW_HEIGHT))
                                    .px(px(ROW_HORIZONTAL_INSET))
                                    .child(lane_lines(lanes, cols, ROW_HEIGHT))
                                    .child(
                                        ui::row()
                                            .id(("graph-file", i * 10000 + fi))
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(ROW_HEIGHT))
                                            .ml(px(8.))
                                            .px(px(4.))
                                            .gap(px(5.))
                                            .rounded(px(3.))
                                            .cursor_pointer()
                                            .when(is_selected, |d| {
                                                d.bg(Rgba { a: 0.14, ..t.accent })
                                                    .border_1()
                                                    .border_color(Rgba { a: 0.55, ..t.accent })
                                            })
                                            .when(!is_selected, |d| {
                                                d.hover(move |s| s.bg(t.hover))
                                            })
                                            .tooltip(tip(tooltip_text, t))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.tools.graph_state.selected_file =
                                                    Some(file_key.clone());
                                                this.open_comparison(action.clone(), cx);
                                            }))
                                            .child(crate::file_icons::icon(
                                                Path::new(&file_name),
                                                false,
                                                false,
                                                t,
                                            ))
                                            .child(
                                                ui::row()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap(px(5.))
                                                    .when(deleted, |d| d.opacity(0.62))
                                                    .when_some(file.old.clone(), |d, old| {
                                                        d.child(
                                                            div()
                                                                .flex_none()
                                                                .max_w(px(120.))
                                                                .truncate()
                                                                .text_size(px(10.))
                                                                .text_color(t.tertiary)
                                                                .child(format!("{old} →")),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_none()
                                                            .max_w(px(160.))
                                                            .truncate()
                                                            .text_size(px(12.))
                                                            .text_color(t.text)
                                                            .when(deleted, |d| d.line_through())
                                                            .child(file_name),
                                                    )
                                                    .when(!parent_dir.is_empty(), |d| {
                                                        d.child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(px(10.))
                                                                .text_color(t.tertiary)
                                                                .child(parent_dir),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .w(px(16.))
                                                    .flex()
                                                    .justify_center()
                                                    .font_family(CODE)
                                                    .text_size(px(11.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(status_color)
                                                    .child(file.status.to_string()),
                                            ),
                                    ),
                            );
                        }
                    }
                }
            }
        }

        let footer = ui::row()
            .h(px(30.))
            .px(px(8.))
            .justify_center()
            .border_t_1()
            .border_color(t.sidebar_border)
            .text_size(px(11.))
            .text_color(t.tertiary)
            .child(if gs.load_more_busy {
                div().child(self.t("gitGraphLoadingMore")).into_any_element()
            } else if gs.load_more_error {
                let retry = self.labels["common"]["retry"]
                    .as_str()
                    .unwrap_or("Retry")
                    .to_owned();
                div()
                    .id("graph-load-retry")
                    .cursor_pointer()
                    .text_color(t.accent)
                    .hover(|s| s.underline())
                    .child(format!("{} · {retry}", self.t("gitGraphLoadFailed")))
                    .on_click(cx.listener(|this, _, _, cx| this.load_more_graph(cx)))
                    .into_any_element()
            } else if repo.graph_more {
                let more = self.labels["logText"]["loadMore"]
                    .as_str()
                    .unwrap_or("Load more")
                    .to_owned();
                div()
                    .id("graph-load-more")
                    .cursor_pointer()
                    .text_color(t.accent)
                    .hover(|s| s.underline())
                    .child(more)
                    .on_click(cx.listener(|this, _, _, cx| this.load_more_graph(cx)))
                    .into_any_element()
            } else {
                div()
                    .child(
                        self.t("gitGraphAllLoaded")
                            .replace("{{count}}", &repo.history.len().to_string()),
                    )
                    .into_any_element()
            });

        column()
            .flex_1()
            .min_h_0()
            .child(subheader)
            .child(list)
            .child(footer)
    }

    pub(crate) fn graph_hover_card(
        &self,
        viewport_w: f32,
        viewport_h: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let card = self.tools.graph_state.hover_card.as_ref()?;
        let t = self.theme;
        let layout = hover_card_layout(
            card.anchor_y,
            card.anchor_right,
            viewport_w,
            viewport_h,
            HOVER_CARD_ESTIMATED_HEIGHT,
        );
        let now_secs = chrono::Utc::now().timestamp();
        let lang = self.project.language;
        let relative = format_relative_time(card.timestamp_secs, now_secs, lang);
        let formatted = format_commit_time(card.timestamp_secs, lang);
        let files_count = card
            .detail
            .as_ref()
            .map_or("--".to_owned(), |d| d.files.len().to_string());
        let added_count = card
            .detail
            .as_ref()
            .map_or("--".to_owned(), |d| d.added.to_string());
        let removed_count = card
            .detail
            .as_ref()
            .map_or("--".to_owned(), |d| d.removed.to_string());
        let separator = || div().flex_none().h(px(1.)).bg(t.border);

        let mut body_section = ui::col()
            .id("graph-hover-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr(px(4.))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(card.summary.clone()),
            );
        if card.loading {
            body_section = body_section.child(
                div()
                    .mt(px(6.))
                    .text_size(px(11.))
                    .text_color(t.tertiary)
                    .child(self.t("gitGraphTooltipLoading")),
            );
        } else if let Some(detail) = &card.detail {
            if !detail.body.trim().is_empty() {
                body_section = body_section.child(render_commit_body(detail.body.trim(), t));
            }
        }

        let mut content = ui::col()
            .p(px(12.))
            .gap(px(8.))
            .max_h(px(layout.max_height))
            .min_h_0()
            .child(
                ui::row()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .child(symbol("user", 13.))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(160.))
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(card.author.clone()),
                    )
                    .child(",")
                    .child(symbol("history", 13.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("{relative} ({formatted})")),
                    ),
            )
            .child(separator())
            .child(body_section)
            .child(separator())
            .child(
                ui::row()
                    .flex_wrap()
                    .gap_x(px(4.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .child(
                        div().text_color(t.muted).child(
                            self.t("gitGraphTooltipFilesChanged")
                                .replace("{{count}}", &files_count),
                        ),
                    )
                    .child(div().text_color(t.tertiary).child(","))
                    .child(
                        div().text_color(t.green).child(
                            self.t("gitGraphTooltipInsertions")
                                .replace("{{count}}", &added_count),
                        ),
                    )
                    .child(div().text_color(t.tertiary).child(","))
                    .child(
                        div().text_color(t.danger).child(
                            self.t("gitGraphTooltipDeletions")
                                .replace("{{count}}", &removed_count),
                        ),
                    ),
            );

        if !card.refs.is_empty() || !card.worktrees.is_empty() {
            content = content.child(separator());
            if !card.refs.is_empty() {
                let mut pills = div().flex().flex_wrap().items_center().gap(px(4.));
                for r_ref in &card.refs {
                    let (bg, fg) = details::badge_colors(r_ref.color, t.text, t.panel);
                    pills = pills.child(
                        div()
                            .max_w(px(160.))
                            .truncate()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(bg)
                            .text_color(fg)
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(r_ref.name.clone()),
                    );
                }
                content = content.child(pills);
            }
            if !card.worktrees.is_empty() {
                let open = self.tools.graph_state.worktrees_open;
                let count_label = self
                    .t("gitGraphWorktreeCount")
                    .replace("{{count}}", &card.worktrees.len().to_string());
                content = content.child(
                    ui::row()
                        .id("hover-worktrees-toggle")
                        .gap(px(4.))
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted)
                        .hover(move |s| s.text_color(t.text))
                        .child(symbol(if open { "down" } else { "right" }, 9.))
                        .child(count_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tools.graph_state.worktrees_open =
                                !this.tools.graph_state.worktrees_open;
                            cx.notify();
                        })),
                );
                if open {
                    let mut wt_pills = div().flex().flex_wrap().items_center().gap(px(4.));
                    for name in &card.worktrees {
                        wt_pills = wt_pills.child(
                            div()
                                .max_w(px(160.))
                                .truncate()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded_full()
                                .border_1()
                                .border_color(Rgba { a: 0.28, ..t.muted })
                                .text_color(t.muted)
                                .text_size(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name.clone()),
                        );
                    }
                    content = content.child(wt_pills);
                }
            }
        }

        content = content.child(separator()).child(
            div()
                .font_family(CODE)
                .text_size(px(10.))
                .text_color(t.tertiary)
                .child(card.oid.chars().take(7).collect::<String>()),
        );

        Some(
            ui::popup_surface(t)
                .id("git-graph-hover-card")
                .w(px(layout.width))
                .left(px(layout.left))
                .top(px(layout.top))
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    this.tools.graph_state.hover_card_active = *inside;
                    if *inside {
                        this.tools.graph_state.hover_timer = None;
                    } else {
                        this.schedule_graph_hover_close(cx);
                    }
                    cx.notify();
                }))
                .child(content)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_card_layout_clamps_to_viewport() {
        let layout = hover_card_layout(120., 300., 1200., 800., 340.);
        assert_eq!(layout.left, 308.);
        assert_eq!(layout.top, 114.);
        assert!(layout.width >= 460. && layout.width <= 760.);
        assert_eq!(layout.max_height, 533.);

        let clamped = hover_card_layout(790., 1000., 1100., 800., 340.);
        assert!(clamped.left + clamped.width <= 1100. - 12.);
        assert!(clamped.top + 340. <= 800. - 12.);
    }

    #[test]
    fn inline_code_parser_handles_code_chips_and_unclosed_ticks() {
        assert_eq!(
            parse_inline_code("新增 `foo.rs` 与 `bar.rs` 模块"),
            vec![
                InlineSpan::Text("新增 ".into()),
                InlineSpan::Code("foo.rs".into()),
                InlineSpan::Text(" 与 ".into()),
                InlineSpan::Code("bar.rs".into()),
                InlineSpan::Text(" 模块".into()),
            ]
        );
        assert_eq!(
            parse_inline_code("unclosed `tick"),
            vec![
                InlineSpan::Text("unclosed ".into()),
                InlineSpan::Text("`tick".into()),
            ]
        );
    }

    #[test]
    fn relative_time_formats_all_locales() {
        assert_eq!(format_relative_time(1000, 1000 + 12 * 86_400, 1), "12天前");
        assert_eq!(format_relative_time(1000, 1000 + 12 * 86_400, 0), "12日前");
        assert_eq!(format_relative_time(1000, 1000 + 86_400, 2), "1 day ago");
        assert_eq!(format_relative_time(1000, 1000 + 3 * 3_600, 2), "3 hours ago");
    }
}
