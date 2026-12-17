use super::{
    layout::*,
    model::{Pane, Preview, Tab},
    shell::{agent_icon, symbol, Popup},
    style::*,
    Panel, Workbench,
};
use gpui::{div, prelude::*, px, uniform_list, Context, Div, MouseButton, MouseMoveEvent, Window};
use std::path::Path;

fn rect(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
        .overflow_hidden()
}
fn row() -> Div {
    div().flex().items_center().flex_none()
}
fn icon(glyph: &'static str) -> Div {
    div().font_family(ICON).text_size(px(14.)).child(glyph)
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Workbench {
    fn label(&self, t: &Tab) -> String {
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
        let heading = |key: &str| {
            row()
                .h(px(36.))
                .px_2()
                .text_color(t.muted)
                .child(self.t(key))
        };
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
                    .child(symbol("plus", 15.))
                    .child(self.t("create"))
                    .on_click(cx.listener(|this, _, _, cx| this.action(Command::Sessions, cx))),
            );
            if self.project.model.sessions.is_empty() {
                list = list.child(
                    div()
                        .mt(px(107.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .text_color(t.muted)
                        .child(div().text_color(t.accent).child(crate::shell::empty_art(t)))
                        .child(self.t("emptySessions")),
                );
            }
            for archived in [false, true] {
                let mut sessions = self
                    .project
                    .model
                    .sessions
                    .iter()
                    .rev()
                    .filter(|s| s.archived == archived)
                    .peekable();
                if sessions.peek().is_none() {
                    continue;
                }
                list = list.child(heading(if archived { "archived" } else { "sessions" }));
                for session in sessions {
                    let id = session.id;
                    let m = &self.project.model;
                    let selected = m.pane(m.active).tab().session == Some(id);
                    let live = self
                        .terminal(id)
                        .is_some_and(|t| t.read(cx).status.running());
                    list = list.child(
                        button()
                            .id(("session", id))
                            .child(agent_icon(session.agent))
                            .when(selected, |d| d.bg(t.hover))
                            .when(live, |d| {
                                d.child(div().size(px(6.)).rounded_full().bg(t.accent))
                            })
                            .child(div().flex_1().truncate().child(session.label()))
                            .child(
                                row()
                                    .id("manage")
                                    .text_size(px(11.))
                                    .text_color(t.muted)
                                    .hover(move |s| s.text_color(t.text))
                                    .child(self.t(if archived { "restore" } else { "archive" }))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        if archived {
                                            this.chrome.docks.detach(id);
                                            this.chrome.docks.focus = None;
                                            this.project.model.resume(id)
                                        } else {
                                            this.stop_terminal(id, true, w, cx);
                                            return;
                                        }
                                        this.changed(cx);
                                    })),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.chrome.docks.detach(id);
                                this.chrome.docks.focus = None;
                                this.project.model.resume(id);
                                this.changed(cx);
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
    }
    fn sidebar(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        match self.panel {
            Panel::Git => return self.git_sidebar(r, cx),
            Panel::Sessions => return self.library(r, cx),
            Panel::Files => {}
        }
        let heading = |label: String| {
            row()
                .h(px(36.))
                .px_2()
                .text_color(t.muted)
                .text_size(px(12.))
                .child(label)
        };
        let mut nav = heading(String::new()).child(
            div()
                .flex_1()
                .truncate()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(name(&self.project.root)),
        );
        for (key, glyph, path) in [
            (
                "up",
                "\u{e74a}",
                self.project
                    .dir
                    .parent()
                    .filter(|_| self.project.dir != self.project.root)
                    .map(Path::to_owned),
            ),
            ("refresh", "\u{e72c}", Some(self.project.dir.clone())),
            ("collapseTree", "\u{e8a9}", Some(self.project.root.clone())),
        ] {
            if let Some(dir) = path {
                let hint = self.t(key);
                nav = nav.child(
                    row()
                        .id(key)
                        .size(px(23.))
                        .justify_center()
                        .cursor_pointer()
                        .rounded_sm()
                        .hover(move |s| s.bg(t.hover))
                        .child(icon(glyph))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            this.hover = over.then(|| hint.clone());
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if key == "collapseTree" {
                                this.chrome.expanded.clear();
                            }
                            this.navigate(dir.clone(), cx)
                        })),
                );
            }
        }
        let files = uniform_list(
            ("files", self.epoch),
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                let t = this.theme;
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
                        let active = this
                            .project
                            .model
                            .pane(this.project.model.active)
                            .tab()
                            .path
                            .as_ref()
                            == Some(&path);
                        let status = this.tools.git.as_ref().and_then(|repo| {
                            let relative = path
                                .strip_prefix(&repo.root)
                                .ok()?
                                .to_string_lossy()
                                .replace('\\', "/");
                            repo.changes
                                .iter()
                                .find(|c| {
                                    c.path == relative
                                        || folder
                                            && c.path
                                                .strip_prefix(&relative)
                                                .is_some_and(|s| s.starts_with('/'))
                                })
                                .map(|c| c.code)
                        });
                        let target = path.clone();
                        Some(
                            row()
                                .id(("file", i))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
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
                                .pl(px(6. + depth as f32 * 16.))
                                .pr_1()
                                .when(status.is_some(), |d| {
                                    d.bg(gpui::Rgba {
                                        a: 0.09,
                                        ..t.yellow
                                    })
                                })
                                .when(active, |d| d.bg(t.active))
                                .gap_2()
                                .h(px(24.))
                                .rounded_sm()
                                .cursor_pointer()
                                .hover(move |s| s.bg(t.hover))
                                .child(
                                    row()
                                        .text_color(t.muted)
                                        .gap_1()
                                        .child(div().w(px(10.)).when(folder, |d| {
                                            d.child(if open { "⌄" } else { "›" })
                                        }))
                                        .child(crate::file_icons::icon(&path, folder, open, t)),
                                )
                                .child(div().flex_1().truncate().child(name(&path)))
                                .when_some(status.filter(|_| !folder), |d, c| {
                                    d.child(div().text_color(t.muted).child(c.to_string()))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if folder {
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
                                        this.file(path.clone(), cx)
                                    }
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        rect(r)
            .flex()
            .flex_col()
            .px_2()
            .bg(t.panel)
            .rounded_lg()
            .border_1()
            .border_color(t.card_border)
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
            .child(files)
    }
    fn panel(&self, p: &Pane, r: Rect, joined: bool, cx: &Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let id = p.id;
        let mut tabs = row()
            .id("tabs")
            .track_scroll(&p.strip)
            .w_full()
            .overflow_x_scroll()
            .h(px(37.))
            .bg(t.panel)
            .border_b_1()
            .border_color(t.card_border);
        for (i, tab) in p.tabs.iter().enumerate() {
            let active = p.selected == i;
            let mut item = row()
                .id(("tab", tab.id))
                .w(px(192.))
                .h_full()
                .gap(px(6.))
                .px_2()
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { t.accent } else { t.panel })
                .hover(move |s| s.bg(t.hover));
            if let Some(session) = tab.session.and_then(|s| self.project.model.session(s)) {
                item = item.child(agent_icon(session.agent));
            } else if tab.path.is_some() {
                item = item.child(symbol("file", 14.));
            }
            tabs = tabs.child(
                item.child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(13.))
                        .when(active, |d| d.font_weight(gpui::FontWeight::MEDIUM))
                        .child(self.label(tab)),
                )
                .child(
                    row()
                        .id("close")
                        .size(px(17.))
                        .justify_center()
                        .rounded_sm()
                        .text_color(t.muted)
                        .hover(move |s| s.bg(t.active))
                        .child(symbol("close", 12.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.project.model.close(id, i);
                            this.changed(cx);
                        })),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &gpui::MouseDownEvent, _, cx| {
                        this.popup(
                            Popup::Tab(id, i),
                            e.position.x.into(),
                            e.position.y.into(),
                            cx,
                        );
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project.model.select(id, i);
                    this.changed(cx);
                })),
            );
        }
        tabs = tabs.child(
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
                .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                    this.project.model.active = id;
                    this.popup(Popup::New, e.position().x.into(), r.y + 38., cx);
                })),
        );
        let tab = p.tab();
        let mut content = div()
            .id(("content", tab.id))
            .flex_1()
            .min_h_0()
            .overflow_scroll();
        content = match &tab.preview {
            Preview::Empty => {
                if let Some(s) = tab.session.and_then(|id| self.project.model.session(id)) {
                    content
                        .overflow_hidden()
                        .child(self.session_view(s, id, cx))
                } else {
                    content.child(self.welcome(r, cx))
                }
            }
            Preview::Text(text) => content.child(
                div()
                    .p_4()
                    .font_family(CODE)
                    .line_height(px(21.))
                    .when(!self.project.preferences.wrap, |d| d.whitespace_nowrap())
                    .child(text.clone()),
            ),
            Preview::Pdf(_) | Preview::Markdown(_, _) => content
                .overflow_hidden()
                .child(self.document_view(tab, r.w, cx)),
            Preview::Loading => content.child(self.t("loading")),
            Preview::Unsupported => content.child(self.t("unsupported")),
            Preview::Error(msg) => content.child(msg.clone()),
        };
        rect(r)
            .id(("pane", id))
            .flex()
            .flex_col()
            .bg(t.panel)
            .border_1()
            .border_color(t.card_border)
            .rounded_lg()
            .when(joined, |d| d.rounded_l(px(0.)).border_l(px(0.)))
            .when(
                !(self.project.model.panes.len() == 1
                    && p.tabs.len() == 1
                    && tab.path.is_none()
                    && tab.session.is_none()),
                |d| d.child(tabs),
            )
            .child(content)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if std::mem::take(&mut this.tools.commit_focus)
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
        if self.editor.is_some() {
            return self.editor_view(w, cx);
        }
        self.refresh_visible_usage(w, cx);
        let target = if self.tools.commit_focus {
            gpui::Focusable::focus_handle(self.commit_input(), cx)
        } else if self.tools.inline_diff {
            self.focus.clone()
        } else {
            self.active_terminal()
                .map(|t| gpui::Focusable::focus_handle(t, cx))
                .unwrap_or_else(|| self.focus.clone())
        };
        if let Some(form) = &self.chrome.project_form {
            let focus = gpui::Focusable::focus_handle(&form.input, cx);
            if !focus.is_focused(w) {
                focus.focus(w, cx);
            }
        } else if let Some(l) = &self.chrome.launch {
            let f = gpui::Focusable::focus_handle(&l.input, cx);
            if !f.is_focused(w) {
                f.focus(w, cx)
            }
        } else if let Some(q) = &self.chrome.quick {
            let focus = gpui::Focusable::focus_handle(&q.input, cx);
            if !focus.is_focused(w) {
                focus.focus(w, cx);
            }
        } else if self.chrome.menu.is_some() {
            if !self.focus.is_focused(w) {
                self.focus.focus(w, cx);
            }
        } else if self.tools.page.is_some() {
            self.page_focus(w, cx);
        } else if !target.is_focused(w) && !w.has_active_prompt() {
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
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .font_family(UI)
            .text_size(px(13.))
            .text_color(t.text)
            .bg(t.app)
            .capture_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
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
                            this.project.model.width = offset.clamp(220., 600.)
                        }
                    } else {
                        this.project.model.tree.resize(h, offset);
                    }
                    this.changed(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .child(self.shell_header(w, cx))
            .child(self.rail(cx));
        if let Some(page) = self.tools.page {
            let mut left = RAIL;
            if page == Command::Settings {
                if let Some(side) = frame.sidebar {
                    left = side.x + side.w;
                    root = root.child(self.sidebar(side, cx).rounded_r(px(0.)));
                }
            }
            root = root.child(self.page_view(page, left, height, cx));
        } else {
            if right > 0. {
                root = root.child(self.dock_view(
                    0,
                    Rect {
                        x: main_width - INSET + GAP,
                        y: TITLE,
                        w: right - GAP,
                        h: height - STATUS - TITLE,
                    },
                    cx,
                ));
            }
            if bottom > 0. {
                let x = frame.sidebar.map_or(RAIL, |r| r.x + r.w);
                root = root.child(self.dock_view(
                    1,
                    Rect {
                        x,
                        y: height - bottom - STATUS + GAP,
                        w: main_width - x - INSET,
                        h: bottom - GAP,
                    },
                    cx,
                ));
            }
            if let Some(r) = frame.sidebar {
                root = root.child(self.sidebar(r, cx).rounded_r(px(0.)));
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
                for (id, r) in frame.panes {
                    root = root.child(self.panel(
                        m.pane(id),
                        r,
                        frame.sidebar.is_some_and(|s| s.x + s.w == r.x),
                        cx,
                    ));
                }
            }
            for h in frame
                .handles
                .into_iter()
                .filter(|h| !self.tools.inline_diff || h.id == 0)
            {
                root = root.child(
                    rect(h.bar)
                        .map(|d| {
                            if h.axis == Axis::X {
                                d.cursor_col_resize()
                            } else {
                                d.cursor_row_resize()
                            }
                        })
                        .hover(move |s| s.bg(t.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, _| this.drag = Some(h)),
                        ),
                );
            }
            if m.sidebar && frame.sidebar.is_none() {
                // 窄屏仍可临时打开项目和会话列表。
                let r = Rect {
                    x: RAIL,
                    y: TITLE,
                    w: m.width.min(width),
                    h: height - TITLE - STATUS,
                };
                root = root.child(self.sidebar(r, cx).occlude());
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
        let status = failure.or_else(|| self.hover.clone()).unwrap_or_default();
        let bar = row()
            .absolute()
            .bottom_0()
            .w_full()
            .h(px(STATUS))
            .px_3()
            .gap_3()
            .text_size(px(12.))
            .text_color(t.muted)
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
            .child(div().flex_1().truncate().child(status))
            .when(
                matches!(tab.preview, Preview::Text(_) | Preview::Markdown(..)),
                |d| {
                    let path = tab.path.clone();
                    d.child(
                        row()
                            .id("edit-file")
                            .h_full()
                            .px_2()
                            .cursor_pointer()
                            .text_color(t.text)
                            .hover(move |d| d.bg(t.hover))
                            .child(format!("{}  F2", self.t("editFile")))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(path) = path.clone() {
                                    this.edit(path, 1, w, cx)
                                }
                            })),
                    )
                },
            )
            .when(tab.path.is_some(), |d| d.child(self.t("readOnly")))
            .when_some(self.tools.git.as_ref(), |d, repo| {
                d.child(
                    row()
                        .id("branch")
                        .cursor_pointer()
                        .gap_1()
                        .child(symbol("git", 15.))
                        .child(repo.branch.clone())
                        .child(symbol("down", 11.))
                        .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                            this.popup(
                                Popup::Branches,
                                e.position().x.into(),
                                e.position().y.into(),
                                cx,
                            )
                        })),
                )
            })
            .when_some(tab.session.and_then(|id| m.session(id)), |d, s| {
                d.child(div().w(px(1.)).h(px(14.)).bg(t.border))
                    .child(s.agent.name())
            });
        self.overlay(root.child(bar), width, height, cx)
    }
}
