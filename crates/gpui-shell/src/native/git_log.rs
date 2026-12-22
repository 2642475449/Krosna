use crate::{
    git::{
        self,
        log::{self, Detail, Row},
    },
    input::Input,
    layout::Rect,
    model::Preview,
    shell::{symbol, tip},
    style::CODE,
    tools::git_sidebar::graph_node,
    ui::{self, col, row_gap, ButtonVariant, ControlSize},
    Workbench,
};
use git2::Oid;
use gpui::Focusable;
use gpui::{
    div, prelude::*, px, Context, Div, Entity, FontWeight, Keystroke, ScrollHandle, Task, Window,
};
use std::path::{Path, PathBuf};

use crate::git::log::PAGE;

pub(crate) struct Log {
    root: PathBuf,
    file: String,
    origin: Oid,
    anchor: Oid,
    selected: Oid,
    rows: Vec<Row>,
    detail: Option<Detail>,
    query: Entity<Input>,
    scroll: ScrollHandle,
    error: String,
    more: bool,
    loading: bool,
    history_task: Option<Task<()>>,
    detail_task: Option<Task<()>>,
}

impl Log {
    fn load(&mut self, limit: usize, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let anchor = self.anchor;
        self.loading = true;
        self.error.clear();
        let task = cx.background_spawn(async move { log::history(&root, anchor, limit) });
        self.history_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok((rows, more)) => {
                        s.rows = rows;
                        s.more = more;
                        if let Some(i) = s.rows.iter().position(|r| r.id == s.selected) {
                            s.scroll.scroll_to_item(i);
                        }
                    }
                    Err(e) => s.error = e.message().into(),
                }
                cx.notify()
            });
        }));
        cx.notify();
    }

    fn select(&mut self, id: Oid, jump: bool, cx: &mut Context<Self>) {
        self.selected = id;
        self.error.clear();
        self.detail = None;
        if jump {
            self.query.update(cx, |q, cx| q.set("", cx));
            if let Some(i) = self.rows.iter().position(|r| r.id == id) {
                self.scroll.scroll_to_item(i);
            } else {
                self.anchor = id;
                self.rows.clear();
                self.load(PAGE, cx);
            }
        }
        let root = self.root.clone();
        let file = self.file.clone();
        let task = cx.background_spawn(async move { log::inspect(&root, id, &file) });
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.selected != id {
                    return;
                }
                match result {
                    Ok(d) => s.detail = Some(d),
                    Err(e) => s.error = e.message().into(),
                }
                cx.notify()
            });
        }));
        cx.notify();
    }

    fn filtered(&self, cx: &gpui::App) -> Vec<&Row> {
        let needle = self.query.read(cx).text().trim().to_lowercase();
        self.rows
            .iter()
            .filter(|r| {
                needle.is_empty()
                    || [&r.summary, &r.email, &r.node.author, &r.refs]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&needle))
                    || r.id.to_string().contains(&needle)
            })
            .collect()
    }
}

impl Workbench {
    pub(crate) fn open_git_log(
        &mut self,
        root: PathBuf,
        file: String,
        hash: String,
        cx: &mut Context<Self>,
    ) {
        let Ok(origin) = Oid::from_str(&hash) else {
            return;
        };
        let t = self.theme;
        let placeholder = self.labels["logText"]["searchPlaceholder"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let log = cx.new(|cx| {
            let query = cx.new(|cx| {
                let mut q = Input::new(t, "", cx);
                q.search_icon = true;
                q.placeholder = placeholder;
                q.height = Some(26.);
                q.font_size = 12.;
                q
            });
            cx.observe(&query, |_: &mut Log, _, cx| cx.notify())
                .detach();
            let mut s = Log {
                root,
                file,
                origin,
                anchor: origin,
                selected: origin,
                rows: vec![],
                detail: None,
                query,
                scroll: ScrollHandle::new(),
                error: String::new(),
                more: false,
                loading: false,
                history_task: None,
                detail_task: None,
            };
            s.select(origin, true, cx);
            s
        });
        cx.observe(&log, |_, _, cx| cx.notify()).detach();
        let m = &mut self.project.model;
        let existing = m.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| matches!(t.preview, Preview::GitLog(_)))
                .map(|i| (p.id, i))
        });
        if let Some((id, i)) = existing {
            m.select(id, i)
        } else {
            m.open(None);
        }
        if let Some(p) = m.panes.iter_mut().find(|p| p.id == m.active) {
            p.tabs[p.selected].preview = Preview::GitLog(log);
        }
        self.chrome.files.focused = false;
        self.tools.commit_focus = false;
        self.changed(cx);
    }

    fn active_log(&self) -> Option<Entity<Log>> {
        let m = &self.project.model;
        if self.tools.inline_diff {
            return None;
        }
        match &m.pane(m.active).tab().preview {
            Preview::GitLog(log) => Some(log.clone()),
            _ => None,
        }
    }

    pub(crate) fn git_log_search_focused(&self, w: &Window, cx: &Context<Self>) -> bool {
        self.active_log()
            .is_some_and(|l| l.read(cx).query.focus_handle(cx).is_focused(w))
    }

    pub(crate) fn git_log_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(log) = self.active_log() else {
            return false;
        };
        let q = log.read(cx).query.clone();
        if k.modifiers.control && k.key == "f" {
            q.focus_handle(cx).focus(w, cx);
            q.update(cx, |q, cx| q.select_all(cx));
            return true;
        }
        let focused = q.focus_handle(cx).is_focused(w);
        if focused && k.key == "escape" {
            q.update(cx, |q, cx| q.set("", cx));
            self.focus.focus(w, cx);
            return true;
        }
        if self.chrome.files.focused || self.tools.commit_focus || q.read(cx).composing() {
            return false;
        }
        let s = log.read(cx);
        let rows = s.filtered(cx);
        let i = rows
            .iter()
            .position(|r| r.id == s.selected)
            .unwrap_or_default();
        let next = match k.key.as_str() {
            "enter" if focused => 0,
            "up" => i.saturating_sub(1),
            "down" => i + 1,
            _ => return false,
        };
        if let Some(r) = rows.get(next) {
            let id = r.id;
            s.scroll.scroll_to_item(next);
            log.update(cx, |s, cx| s.select(id, false, cx));
        }
        true
    }

    pub(crate) fn git_log_view(&self, log: &Entity<Log>, r: Rect, cx: &Context<Self>) -> Div {
        let s = log.read(cx);
        let t = self.theme;
        let label = |key: &str| {
            self.labels["logText"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let rows = s.filtered(cx);
        let count = label("commitCount").replace("{{count}}", &rows.len().to_string());
        let jump = |id: Oid| {
            let log = log.clone();
            cx.listener(move |_: &mut Self, _: &gpui::ClickEvent, _, cx| {
                log.update(cx, |s, cx| s.select(id, true, cx))
            })
        };
        let refresh = log.clone();
        let toolbar = row_gap()
            .h(px(38.))
            .px_2()
            .bg(t.panel)
            .border_b_1()
            .border_color(t.card_border)
            .child(div().flex_1().min_w_0().child(s.query.clone()))
            .when(r.w > 720., |d| {
                d.child(div().text_color(t.muted).child(count))
            })
            .child(
                ui::button(
                    t,
                    "origin",
                    ButtonVariant::Ghost,
                    ControlSize::Compact,
                    div()
                        .font_family(CODE)
                        .text_color(t.accent)
                        .child(short(s.origin)),
                )
                .tooltip(tip(s.file.clone(), t))
                .on_click(jump(s.origin)),
            )
            .child(
                ui::icon_button(
                    t,
                    "refresh-log",
                    ControlSize::Compact,
                    symbol("reload", 14.),
                )
                .tooltip(tip(label("refresh"), t))
                .on_click(cx.listener(move |_, _, _, cx| {
                    refresh.update(cx, |s, cx| {
                        s.anchor = s.selected;
                        s.load(PAGE, cx);
                        s.select(s.selected, false, cx)
                    })
                })),
            );
        let mut list = col()
            .id("log-rows")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&s.scroll);
        if rows.is_empty() {
            list = list.child(div().p_3().text_color(t.muted).child(if s.loading {
                self.t("loading")
            } else {
                label("emptyFiltered")
            }));
        }
        for (i, c) in rows.into_iter().enumerate() {
            let id = c.id;
            let selected = id == s.selected;
            let l = log.clone();
            list = list.child(
                row_gap()
                    .id(("revision", i))
                    .h(px(28.))
                    .pl_1()
                    .pr_3()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.active))
                    .when(!selected, |d| d.hover(move |d| d.bg(t.hover)))
                    .tooltip(tip(format!("{}\n{}", c.summary, id), t))
                    .child(graph_node(
                        &c.node,
                        28.,
                        if selected { t.active } else { t.panel },
                        selected,
                    ))
                    .when(!c.refs.is_empty() && r.w > 820., |d| {
                        d.child(
                            div()
                                .max_w(px(110.))
                                .truncate()
                                .rounded_sm()
                                .bg(t.active)
                                .text_color(t.accent)
                                .px_1()
                                .child(c.refs.clone()),
                        )
                    })
                    .child(div().flex_1().min_w_0().truncate().child(c.summary.clone()))
                    .when(r.w > 700., |d| {
                        d.child(
                            div()
                                .w(px(82.))
                                .truncate()
                                .text_color(t.muted)
                                .child(c.node.author.clone()),
                        )
                    })
                    .when(r.w > 940., |d| {
                        d.child(
                            div()
                                .font_family(CODE)
                                .text_color(t.muted)
                                .child(c.date.clone()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.focus.focus(w, cx);
                        l.update(cx, |s, cx| s.select(id, false, cx))
                    })),
            );
        }
        let mut left = col().flex_1().h_full().child(toolbar).child(list);
        if s.more && !s.loading {
            let l = log.clone();
            left = left.child(
                ui::button(
                    t,
                    "more-log",
                    ButtonVariant::Ghost,
                    ControlSize::Compact,
                    label("loadMore"),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    l.update(cx, |s, cx| s.load(s.rows.len() + PAGE, cx))
                })),
            );
        }
        let narrow = r.w < 620.;
        let mut right = col()
            .id(gpui::SharedString::from(format!(
                "inspector-{}",
                s.selected
            )))
            .overflow_y_scroll()
            .border_color(t.card_border)
            .when(narrow, |d| d.border_t_1().h(gpui::relative(0.48)).w_full())
            .when(!narrow, |d| {
                d.border_l_1().w(px((r.w * 0.31).max(300.))).h_full()
            });
        if !s.error.is_empty() {
            right = right.child(div().p_3().text_color(t.danger).child(s.error.clone()));
        }
        if let Some(c) = s.rows.iter().find(|c| c.id == s.selected) {
            let id = c.id;
            let mut info = col()
                .flex_none()
                .p_3()
                .gap_2()
                .child(
                    row_gap()
                        .id("copy-oid")
                        .cursor_pointer()
                        .text_color(t.accent)
                        .font_family(CODE)
                        .child(symbol("copy", 13.))
                        .child(short(id))
                        .tooltip(tip(label("copyHash"), t))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(id.to_string()))
                        })),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(14.))
                        .child(c.summary.clone()),
                );
            if let Some(d) = &s.detail {
                if !d.body.is_empty() {
                    info = info.child(div().line_height(px(20.)).child(d.body.clone()));
                }
            }
            info = info
                .child(
                    row_gap()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(c.node.author.clone()),
                        )
                        .child(div().truncate().text_color(t.muted).child(c.email.clone())),
                )
                .child(div().text_color(t.muted).child(c.date.clone()));
            if let Some(d) = &s.detail {
                if !d.parents.is_empty() {
                    let mut parents = row_gap().text_color(t.muted).child(label("parents"));
                    for (i, p) in d.parents.iter().enumerate() {
                        parents = parents.child(
                            div()
                                .id(("parent", i))
                                .cursor_pointer()
                                .text_color(t.accent)
                                .font_family(CODE)
                                .child(short(*p))
                                .on_click(jump(*p)),
                        );
                    }
                    info = info.child(parents);
                }
            }
            right = right.child(info);
        }
        if let Some(d) = &s.detail {
            right = right.child(
                row_gap()
                    .px_3()
                    .h(px(38.))
                    .bg(t.panel)
                    .border_y_1()
                    .border_color(t.card_border)
                    .child(
                        div().flex_1().child(
                            self.t("logFiles")
                                .replace("{{count}}", &d.files.len().to_string()),
                        ),
                    )
                    .child(div().text_color(t.add).child(format!("+{}", d.added)))
                    .child(div().text_color(t.remove).child(format!("-{}", d.removed))),
            );
            for (i, f) in d.files.iter().enumerate() {
                let path = Path::new(&f.path);
                let current = f.path == s.file || f.old.as_ref() == Some(&s.file);
                let action = git::Action::ShowFile(s.selected, f.path.clone(), f.old.clone());
                let root = s.root.clone();
                right =
                    right.child(
                        row_gap()
                            .id(("log-file", i))
                            .h(px(30.))
                            .px_3()
                            .cursor_pointer()
                            .when(current, |el| el.bg(t.active))
                            .hover(move |el| el.bg(t.hover))
                            .tooltip(tip(f.path.clone(), t))
                            .child(
                                div()
                                    .font_family(CODE)
                                    .text_color(match f.status {
                                        'A' => t.add,
                                        'D' => t.remove,
                                        _ => t.accent,
                                    })
                                    .child(f.status.to_string()),
                            )
                            .child(crate::file_icons::icon(path, false, false, t))
                            .child(
                                div().max_w(gpui::relative(0.6)).truncate().child(
                                    path.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned(),
                                ),
                            )
                            .child(div().flex_1().truncate().text_color(t.muted).child(
                                path.parent().unwrap_or(Path::new("")).display().to_string(),
                            ))
                            .child(symbol("git", 13.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_comparison_at(root.clone(), action.clone(), cx)
                            })),
                    );
            }
        }
        div()
            .size_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .bg(t.panel)
            .text_color(t.text)
            .text_size(px(12.))
            .child(left)
            .child(right)
    }
}
fn short(id: Oid) -> String {
    id.to_string()[..7].to_owned()
}
