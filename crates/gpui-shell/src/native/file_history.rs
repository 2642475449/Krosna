use crate::{
    git::file_history::{self as data, Content, History, LimitReason, Revision, MAX_FILE_LINES},
    git::history_file::status_badge,
    input::Input,
    model::Preview,
    shell::{symbol, tip},
    style::CODE,
    ui::{self, col, row_gap, ButtonVariant as V, ControlSize as Size},
    Workbench,
};
use git2::Oid;
use gpui::{
    canvas, div, prelude::*, px, App, Bounds, Context, CursorStyle, Div, Entity, Focusable,
    Keystroke, MouseButton, Pixels, ScrollHandle, ScrollStrategy, Task, UniformListScrollHandle,
    Window,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

const DEFAULT_COMMIT_MIN: f32 = 224.;
const DEFAULT_COMMIT_MAX: f32 = 360.;
const RESIZE_MAX_COMMIT: f32 = 540.;

type TriggerBounds = Rc<RefCell<[Option<Bounds<Pixels>>; 4]>>;
type RootBounds = Rc<RefCell<Option<Bounds<Pixels>>>>;

pub(crate) struct Page {
    path: PathBuf,
    query: Entity<Input>,
    filter: String,
    branch: String,
    author: String,
    days: i64,
    follow: bool,
    menu: Option<usize>,
    scroll: ScrollHandle,
    line_scroll: UniformListScrollHandle,
    triggers: TriggerBounds,
    root_bounds: RootBounds,
    rail_bounds: RootBounds,
    commit_width: Option<f32>,
    resizing: Option<(f32, f32)>,
    rail_dragging: Option<f32>,
    files: bool,
    loading_more: bool,
    history: Option<History>,
    selected: Option<Oid>,
    content: Option<Arc<Content>>,
    error: String,
    load_task: Option<Task<()>>,
    read_task: Option<Task<()>>,
}

const DATES: [(i64, &str); 5] = [
    (0, "all"),
    (7, "date7d"),
    (30, "date30d"),
    (90, "date90d"),
    (365, "date1y"),
];

impl Page {
    fn rows(&self) -> impl Iterator<Item = &Revision> {
        let cutoff = chrono::Local::now().timestamp() - self.days * 86400;
        self.history.iter().flat_map(|h| &h.rows).filter(move |r| {
            (self.days == 0 || r.time >= cutoff)
                && (self.author.is_empty() || r.author == self.author)
                && (self.filter.is_empty()
                    || r.title.to_lowercase().contains(&self.filter)
                    || r.id.to_string().contains(&self.filter))
        })
    }

    fn load(&mut self, limit: usize, append: bool, cx: &mut Context<Self>) {
        let (file, branch, follow) = (self.path.clone(), self.branch.clone(), self.follow);
        let skip = if append {
            self.history.as_ref().map_or(0, |h| h.rows.len())
        } else {
            self.read_task = None;
            self.history = None;
            self.content = None;
            self.loading_more = false;
            0
        };
        if append {
            if self.loading_more {
                return;
            }
            self.loading_more = true;
        }
        self.error.clear();
        let task =
            cx.background_spawn(async move { data::history(&file, &branch, follow, limit, skip) });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.loading_more = false;
                match result {
                    Ok(mut next) => {
                        if append {
                            if let Some(current) = s.history.as_mut() {
                                for row in next.rows.drain(..) {
                                    if !current.rows.iter().any(|r| r.id == row.id) {
                                        current.rows.push(row);
                                    }
                                }
                                current.more = next.more;
                                current.branches = next.branches;
                                cx.notify();
                                return;
                            }
                        }
                        s.history = Some(next);
                        s.sync(cx);
                    }
                    Err(e) => {
                        s.error = e;
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify()
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        let next = self
            .rows()
            .find(|r| Some(r.id) == self.selected)
            .or_else(|| self.rows().next())
            .cloned();
        if let Some(r) = next {
            if self.selected != Some(r.id) || self.content.is_none() {
                self.select(r, cx)
            }
        } else {
            self.selected = None;
            self.read_task = None;
            self.content = None;
        }
        cx.notify()
    }

    fn select(&mut self, r: Revision, cx: &mut Context<Self>) {
        let Some(h) = &self.history else { return };
        let root = h.root.clone();
        self.error.clear();
        self.selected = Some(r.id);
        self.content = None;
        self.files = false;
        self.menu = None;
        self.line_scroll.scroll_to_item(0, ScrollStrategy::Top);
        let task = cx.background_spawn(async move { data::content(&root, &r) });
        self.read_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok(c) => s.content = Some(Arc::new(c)),
                    Err(e) => s.error = e,
                }
                cx.notify()
            });
        }));
        cx.notify()
    }
}

fn rail_thumb(scroll_top: f32, max_scroll: f32, track_h: f32) -> Option<(f32, f32)> {
    if max_scroll <= 0.5 || track_h <= 0. {
        return None;
    }
    let content_h = track_h + max_scroll;
    let thumb_h = (track_h * (track_h / content_h)).max(24.).min(track_h);
    let progress = (scroll_top / max_scroll).clamp(0., 1.);
    let thumb_y = (track_h - thumb_h) * progress;
    Some((thumb_y, thumb_h))
}

fn scroll_top_for_rail_y(
    local_y: f32,
    grab_offset: f32,
    thumb_h: f32,
    track_h: f32,
    max_scroll: f32,
) -> f32 {
    if max_scroll <= 0. {
        return 0.;
    }
    let travel = (track_h - thumb_h).max(1.);
    let progress = ((local_y - grab_offset) / travel).clamp(0., 1.);
    progress * max_scroll
}

fn track_bounds(slot: Rc<RefCell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, _, _| {
            *slot.borrow_mut() = Some(bounds);
        },
    )
    .absolute()
    .inset_0()
}

fn track_trigger(triggers: TriggerBounds, index: usize) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, _, _| {
            triggers.borrow_mut()[index] = Some(bounds);
        },
    )
    .absolute()
    .inset_0()
}

impl Workbench {
    fn history_text(&self, key: &str) -> String {
        self.labels["logText"][key]
            .as_str()
            .unwrap_or_default()
            .into()
    }

    fn history_tab(&mut self, preview: Preview, cx: &mut Context<Self>) {
        let m = &mut self.project.model;
        m.open(None);
        if let Some(p) = m.panes.iter_mut().find(|p| p.id == m.active) {
            p.tabs[p.selected].preview = preview;
        }
        self.chrome.files.focused = false;
        self.tools.inline_diff = false;
        self.tools.page = None;
        self.tools.commit_focus = false;
        self.chrome.docks.focus = None;
        self.changed(cx)
    }

    pub(crate) fn open_file_history(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let m = &mut self.project.model;
        let existing = m.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| matches!(&t.preview, Preview::FileHistory(f, _) if f == &path))
                .map(|i| (p.id, i))
        });
        if let Some((id, i)) = existing {
            m.select(id, i);
            self.tools.inline_diff = false;
            self.tools.page = None;
            self.changed(cx);
            return;
        }
        let t = self.theme;
        let page = cx.new(|cx| {
            let query = cx.new(|cx| {
                let mut q = Input::new(t, "", cx);
                q.placeholder = self.history_text("searchPlaceholder");
                q.search_icon = true;
                q.height = Some(24.);
                q.font_size = 12.;
                q
            });
            cx.observe(&query, |s: &mut Page, q, cx| {
                let text = q.read(cx).text().trim().to_lowercase();
                if s.filter != text {
                    s.filter = text;
                    s.sync(cx);
                }
            })
            .detach();
            let mut page = Page {
                path: path.clone(),
                query,
                filter: String::new(),
                branch: String::new(),
                author: String::new(),
                days: 0,
                follow: true,
                menu: None,
                scroll: Default::default(),
                line_scroll: UniformListScrollHandle::new(),
                triggers: Default::default(),
                root_bounds: Default::default(),
                rail_bounds: Default::default(),
                commit_width: None,
                resizing: None,
                rail_dragging: None,
                files: false,
                loading_more: false,
                history: None,
                selected: None,
                content: None,
                error: String::new(),
                load_task: None,
                read_task: None,
            };
            page.load(100, false, cx);
            page
        });
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        self.history_tab(Preview::FileHistory(path, page), cx)
    }

    fn active_history(&self) -> Option<Entity<Page>> {
        let m = &self.project.model;
        if let Preview::FileHistory(_, p) = &m.pane(m.active).tab().preview {
            return Some(p.clone());
        }
        None
    }

    pub(crate) fn history_focused(&self, w: &Window, cx: &App) -> bool {
        self.active_history()
            .is_some_and(|p| p.read(cx).query.focus_handle(cx).is_focused(w))
    }

    pub(crate) fn history_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(p) = self.active_history() else {
            return false;
        };
        let s = p.read(cx);
        let q = s.query.clone();
        if k.modifiers.control && k.key == "f" {
            q.focus_handle(cx).focus(w, cx);
            q.update(cx, |q, cx| q.select_all(cx));
            return true;
        }
        if k.key == "escape" && s.menu.is_some() {
            p.update(cx, |s, cx| {
                s.menu = None;
                cx.notify()
            });
            return true;
        }
        let focused = q.focus_handle(cx).is_focused(w);
        if focused && k.key == "escape" {
            q.update(cx, |q, cx| q.set("", cx));
            self.focus.focus(w, cx);
            return true;
        }
        if s.menu.is_some() || q.read(cx).composing() || (!focused && !self.focus.is_focused(w)) {
            return false;
        }
        let i = s
            .rows()
            .position(|r| Some(r.id) == s.selected)
            .unwrap_or_default();
        let idx = match k.key.as_str() {
            "up" => i.saturating_sub(1),
            "down" => i + 1,
            "enter" if focused => 0,
            _ => return false,
        };
        let next = s.rows().nth(idx).cloned();
        if let Some(r) = next {
            s.scroll.scroll_to_item(idx);
            p.update(cx, |s, cx| s.select(r, cx));
        }
        true
    }

    pub(crate) fn history_view(
        &self,
        page: &Entity<Page>,
        width: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        let s = page.read(cx);
        let l = |key: &str| self.history_text(key);
        let mut bar = row_gap()
            .h(px(40.))
            .px_3()
            .flex_none()
            .border_b_1()
            .border_color(t.card_border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(224.))
                    .child(s.query.clone()),
            );
        let narrow = width < 760.;
        for (i, key) in ["branchFilter", "authorFilter", "dateFilter"]
            .iter()
            .enumerate()
        {
            if narrow {
                break;
            }
            let raw_v = match i {
                0 => s.branch.clone(),
                1 => s.author.clone(),
                _ => l(DATES.iter().find(|d| d.0 == s.days).map_or("all", |d| d.1)),
            };
            let active_filter = match i {
                0 => !s.branch.is_empty(),
                1 => !s.author.is_empty(),
                _ => s.days != 0,
            };
            let v = if raw_v.is_empty() { l("all") } else { raw_v };
            let p = page.clone();
            bar = bar.child(
                ui::row()
                    .id(("history-filter", i))
                    .relative()
                    .cursor_pointer()
                    .gap_1()
                    .h(px(26.))
                    .px_2()
                    .rounded(px(ui::tokens::RADIUS_CONTROL))
                    .border_1()
                    .border_color(if active_filter {
                        t.card_border
                    } else {
                        gpui::Rgba { a: 0., ..t.panel }
                    })
                    .when(active_filter, |d| d.bg(t.active))
                    .hover(move |st| st.bg(if active_filter { t.active } else { t.hover }))
                    .text_size(px(ui::tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(track_trigger(s.triggers.clone(), i))
                    .child(l(key))
                    .child(
                        div()
                            .max_w(px(110.))
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(v),
                    )
                    .child(symbol("down", 11.))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        p.update(cx, |s, cx| {
                            s.menu = if s.menu == Some(i) { None } else { Some(i) };
                            cx.notify()
                        })
                    })),
            );
        }
        let count = s.rows().count();
        let p = page.clone();
        let refresh = page.clone();
        bar = bar
            .child(div().flex_1())
            .when(width > 520., |d| {
                d.child(
                    ui::mono(
                        t,
                        l("commitCount").replace("{{count}}", &count.to_string()),
                    )
                    .text_size(px(ui::tokens::TEXT_LABEL))
                    .px_1(),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(track_trigger(s.triggers.clone(), 3))
                    .child(
                        ui::icon_button(
                            t,
                            "history-more",
                            Size::Compact,
                            crate::shell::symbol("more", 14.),
                        )
                            .tooltip(tip(l("moreOptions"), t))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                p.update(cx, |s, cx| {
                                    s.menu = if s.menu == Some(3) { None } else { Some(3) };
                                    cx.notify()
                                })
                            })),
                    ),
            )
            .child(
                ui::icon_button(t, "history-refresh", Size::Compact, symbol("reload", 14.))
                    .tooltip(tip(l("refresh"), t))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        refresh.update(cx, |s, cx| s.load(100, false, cx))
                    })),
            );

        let mut list = col()
            .id("revisions")
            .flex_1()
            .p(px(6.))
            .gap(px(2.))
            .overflow_y_scroll()
            .track_scroll(&s.scroll);
        for (i, r) in s.rows().enumerate() {
            let p = page.clone();
            let rev = r.clone();
            let active = Some(r.id) == s.selected;
            list = list.child(
                row_gap()
                    .id(("revision", i))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .px(px(10.))
                    .h(px(34.))
                    .rounded(px(ui::tokens::RADIUS_CONTROL))
                    .border_1()
                    .border_color(if active {
                        ui::mix_color(t.accent, t.card_border, 0.72)
                    } else {
                        gpui::Rgba { a: 0., ..t.panel }
                    })
                    .when(active, |d| d.bg(t.active))
                    .when(!active, |d| d.hover(move |s| s.bg(t.hover)))
                    .tooltip(tip(
                        if matches!(r.kind, 'R' | 'C') && r.old != r.path {
                            format!(
                                "{}\n{}\n{}\n{}",
                                r.title,
                                l("renamedFrom").replace("{{oldPath}}", &r.old),
                                r.path,
                                r.id
                            )
                        } else {
                            format!("{}\n{}\n{}", r.title, r.path, r.id)
                        },
                        t,
                    ))
                    .child(status_badge(t, r.kind))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .child(r.title.clone()),
                    )
                    .when(width > 870., |d| {
                        d.child(
                            div()
                                .max_w(px(62.))
                                .flex_none()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(t.muted)
                                .child(r.author.clone()),
                        )
                        .child(
                            ui::mono(t, r.date.get(5..).unwrap_or("").to_owned())
                                .flex_none()
                                .text_size(px(ui::tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                        )
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        p.update(cx, |s, cx| s.select(rev.clone(), cx))
                    })),
            );
        }
        if count == 0 {
            list = list.child(div().p_3().text_color(t.muted).child(l(
                if s.history.is_none() && !s.error.is_empty() {
                    "loadHistoryFailed"
                } else if s.history.is_none() {
                    "loadingHistory"
                } else if s.history.as_ref().is_some_and(|h| h.rows.is_empty()) {
                    "emptyHistory"
                } else {
                    "emptyFiltered"
                },
            )));
        }
        if s.history.as_ref().is_some_and(|h| h.more) {
            let p = page.clone();
            let text = if s.loading_more {
                row_gap()
                    .child(ui::rotating_icon(
                        gpui::svg()
                            .data(include_bytes!("voice/loading.svg").as_slice())
                            .size(px(12.))
                            .text_color(t.muted),
                    ))
                    .child(l("loadingHistory"))
                    .into_any_element()
            } else {
                l("loadMore").into_any_element()
            };
            list = list.child(
                ui::button_state(t, "history-next", V::Ghost, Size::Compact, s.loading_more, text)
                    .flex_shrink_0()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        p.update(cx, |s, cx| s.load(100, true, cx))
                    })),
            );
        }

        let stack = width < 650.;
        let default_w = (width * 0.287).clamp(DEFAULT_COMMIT_MIN, DEFAULT_COMMIT_MAX);
        let commit_w = s
            .commit_width
            .unwrap_or(default_w)
            .clamp(DEFAULT_COMMIT_MIN, (width - 280.).clamp(DEFAULT_COMMIT_MIN, RESIZE_MAX_COMMIT));
        let left = col()
            .flex_none()
            .child(list)
            .border_color(t.card_border)
            .when(stack, |d| d.h(gpui::relative(0.30)).border_b_1())
            .when(!stack, |d| d.w(px(commit_w)));

        let resizing = s.resizing.is_some();
        let resizer_page = page.clone();
        let resizer_dbl = page.clone();
        let resizer = div()
            .id("history-col-resizer")
            .flex_none()
            .w(px(7.))
            .mx(px(-3.))
            .cursor(CursorStyle::ResizeLeftRight)
            .flex()
            .items_center()
            .justify_center()
            .group("hist-resizer")
            .tooltip(tip(l("resizePaneHint"), t))
            .child(
                div()
                    .h_full()
                    .w(px(if resizing { 2. } else { 1. }))
                    .bg(if resizing { t.accent } else { t.card_border })
                    .group_hover("hist-resizer", move |st| st.w(px(2.)).bg(t.accent)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, e: &gpui::MouseDownEvent, _, cx| {
                    let start_x: f32 = e.position.x.into();
                    if e.click_count >= 2 {
                        resizer_dbl.update(cx, |s, cx| {
                            s.commit_width = None;
                            s.resizing = None;
                            cx.notify();
                        });
                    } else {
                        resizer_page.update(cx, |s, cx| {
                            s.resizing = Some((start_x, commit_w));
                            cx.notify();
                        });
                    }
                    cx.stop_propagation();
                }),
            );

        let mut right = col().flex_1().overflow_hidden();
        if !s.error.is_empty() {
            right = right.child(div().p_3().text_color(t.danger).child(s.error.clone()));
        }
        if let Some(r) = s.rows().find(|r| Some(r.id) == s.selected) {
            let id = r.id;
            let body_text = s
                .content
                .as_ref()
                .map(|c| c.detail.body.clone())
                .unwrap_or_default();
            right = right.child(
                col()
                    .flex_none()
                    .px(px(14.))
                    .py(px(10.))
                    .gap(px(6.))
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(
                        row_gap()
                            .items_start()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(r.title.clone()),
                            )
                            .child(
                                ui::row()
                                    .id("history-hash")
                                    .flex_none()
                                    .cursor_pointer()
                                    .gap_1()
                                    .px(px(6.))
                                    .py(px(2.))
                                    .bg(t.app)
                                    .border_1()
                                    .border_color(t.card_border)
                                    .rounded(px(5.))
                                    .hover(move |st| st.bg(t.hover).border_color(t.accent))
                                    .child(
                                        ui::mono(t, id.to_string()[..7].to_string())
                                            .text_size(px(11.5))
                                            .text_color(t.text),
                                    )
                                    .child(div().text_color(t.muted).child(ui::motion::copy_icon(
                                        t,
                                        self.copied(&format!("history-{id}")),
                                        12.,
                                    )))
                                    .tooltip(tip(l("copyHash"), t))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            id.to_string(),
                                        ));
                                        this.confirm_copy(format!("history-{id}"), cx);
                                        this.toast_copied(cx)
                                    })),
                            ),
                    )
                    .child(
                        row_gap()
                            .flex_wrap()
                            .text_size(px(ui::tokens::TEXT_LABEL))
                            .child(div().text_color(t.muted).child(r.author.clone()))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(t.muted)
                                    .child(r.email.clone()),
                            )
                            .child(
                                ui::mono(t, r.date.clone())
                                    .text_size(px(ui::tokens::TEXT_LABEL))
                                    .text_color(t.tertiary),
                            ),
                    )
                    .when(matches!(r.kind, 'R' | 'C') && r.old != r.path, |d| {
                        d.child(
                            ui::muted(
                                t,
                                l("renamedFrom").replace("{{oldPath}}", &r.old),
                            )
                            .text_size(px(ui::tokens::TEXT_MICRO)),
                        )
                    })
                    .when(!body_text.is_empty(), |d| {
                        d.child(
                            div()
                                .id("history-commit-body")
                                .max_h(px(72.))
                                .overflow_y_scroll()
                                .text_size(px(ui::tokens::TEXT_LABEL))
                                .line_height(px(18.))
                                .text_color(t.muted)
                                .child(body_text),
                        )
                    }),
            );
            if let Some(c) = &s.content {
                let mut tabs = ui::segmented_strip(t);
                for (i, text, icon, count) in [
                    (0usize, l("tabDiff"), "diff", None),
                    (
                        1usize,
                        l("tabChangedFiles"),
                        "list",
                        Some(c.detail.files.len()),
                    ),
                ] {
                    let p = page.clone();
                    tabs = tabs.child(
                        ui::segment_base(t, ("history-tab", i), s.files == (i == 1))
                            .child(div().flex_none().child(symbol(icon, 13.)))
                            .child(text)
                            .when_some(count, |d, n| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .font_family(CODE)
                                        .text_size(px(11.))
                                        .text_color(t.tertiary)
                                        .child(n.to_string()),
                                )
                            })
                            .on_click(cx.listener(move |_, _, _, cx| {
                                p.update(cx, |s, cx| {
                                    s.files = i == 1;
                                    cx.notify()
                                })
                            })),
                    );
                }
                let mut actions = row_gap()
                    .flex_wrap()
                    .px(px(14.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(tabs)
                    .child(div().flex_1());
                for (i, key) in ["openVersion", "openStandaloneDiff"]
                    .into_iter()
                    .enumerate()
                {
                    let c = c.clone();
                    let name = format!(
                        "{} @ {}",
                        std::path::Path::new(&r.path)
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy(),
                        &r.id.to_string()[..7]
                    );
                    let disabled = i == 0 && r.kind == 'D';
                    actions = actions.child(
                        ui::button_state(
                            t,
                            ("history-action", i),
                            V::Secondary,
                            Size::Compact,
                            disabled,
                            row_gap()
                                .child(symbol(if i == 0 { "files" } else { "external" }, 13.))
                                .child(l(key)),
                        )
                        .px(px(10.))
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .when(!disabled, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.history_tab(
                                    Preview::Revision(name.clone(), c.clone(), i == 0),
                                    cx,
                                )
                            }))
                        }),
                    );
                }
                right = right.child(actions);
                if s.files {
                    let current_path = r.path.clone();
                    let mut files = col()
                        .id("changed-files")
                        .flex_1()
                        .px(px(12.))
                        .py(px(8.))
                        .gap(px(2.))
                        .overflow_y_scroll();
                    for (i, f) in c.detail.files.iter().enumerate() {
                        let root = s
                            .history
                            .as_ref()
                            .map(|h| h.root.clone())
                            .unwrap_or_default();
                        let action = f.show_at(id);
                        let is_current = f.path == current_path
                            || f.old.as_deref() == Some(current_path.as_str());
                        files = files.child(
                            f.history_row(t, ("changed", i))
                                .flex_shrink_0()
                                .w_full()
                                .h(px(30.))
                                .px(px(10.))
                                .rounded(px(ui::tokens::RADIUS_CONTROL))
                                .border_1()
                                .border_color(if is_current {
                                    ui::mix_color(t.accent, t.card_border, 0.72)
                                } else {
                                    gpui::Rgba { a: 0., ..t.panel }
                                })
                                .when(is_current, |d| d.bg(t.active))
                                .when(!is_current, |d| d.hover(move |st| st.bg(t.hover)))
                                .child(status_badge(t, f.status))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(ui::tokens::TEXT_LABEL))
                                        .child(f.path.clone()),
                                )
                                .when(is_current, |d| {
                                    d.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(t.panel)
                                            .border_1()
                                            .border_color(t.card_border)
                                            .text_size(px(ui::tokens::TEXT_BADGE))
                                            .text_color(t.muted)
                                            .child(l("currentFileBadge")),
                                    )
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_comparison_at(root.clone(), action.clone(), cx)
                                })),
                        );
                    }
                    right = right.child(files);
                } else {
                    right = right.child(self.revision_lines(
                        c,
                        false,
                        Some(&s.line_scroll),
                        Some(page),
                        cx,
                    ));
                }
            } else if s.error.is_empty() {
                right = right.child(
                    div()
                        .p_4()
                        .text_size(px(ui::tokens::TEXT_LABEL))
                        .text_color(t.muted)
                        .child(l("loadingDiff")),
                )
            }
        }

        let move_page = page.clone();
        let up_page = page.clone();
        let mut root = col()
            .id("history-root")
            .size_full()
            .relative()
            .bg(t.panel)
            .child(track_bounds(s.root_bounds.clone()))
            .when(resizing, |d| d.cursor(CursorStyle::ResizeLeftRight))
            .on_mouse_move(cx.listener(move |_, e: &gpui::MouseMoveEvent, _, cx| {
                let x: f32 = e.position.x.into();
                let y: f32 = e.position.y.into();
                move_page.update(cx, |s, cx| {
                    if let Some((start_x, start_w)) = s.resizing {
                        let next = (start_w + x - start_x)
                            .clamp(DEFAULT_COMMIT_MIN, (width - 280.).clamp(DEFAULT_COMMIT_MIN, RESIZE_MAX_COMMIT));
                        if s.commit_width != Some(next) {
                            s.commit_width = Some(next);
                            cx.notify();
                        }
                    } else if let Some(grab) = s.rail_dragging {
                        let Some(bounds) = *s.rail_bounds.borrow() else {
                            return;
                        };
                        let track_h = f32::from(bounds.size.height);
                        let local_y = y - f32::from(bounds.origin.y);
                        let handle = s.line_scroll.0.borrow();
                        let max_scroll = f32::from(handle.base_handle.max_offset().y);
                        let offset_x = handle.base_handle.offset().x;
                        let scroll_top = (-f32::from(handle.base_handle.offset().y))
                            .clamp(0., max_scroll.max(0.));
                        if let Some((_, thumb_h)) = rail_thumb(scroll_top, max_scroll, track_h) {
                            let next_top =
                                scroll_top_for_rail_y(local_y, grab, thumb_h, track_h, max_scroll);
                            handle
                                .base_handle
                                .set_offset(gpui::point(offset_x, px(-next_top)));
                            cx.notify();
                        }
                    }
                });
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    up_page.update(cx, |s, cx| {
                        let changed = s.resizing.take().is_some() | s.rail_dragging.take().is_some();
                        if changed {
                            cx.notify();
                        }
                    });
                }),
            )
            .child(bar)
            .child(
                div()
                    .flex()
                    .min_h_0()
                    .flex_1()
                    .when(stack, |d| d.flex_col())
                    .child(left)
                    .when(!stack, |d| d.child(resizer))
                    .child(right),
            );
        if let Some(menu) = s.menu {
            root = root.child(self.history_menu(page, menu, width, cx));
        }
        root
    }

    fn history_menu(
        &self,
        page: &Entity<Page>,
        menu: usize,
        width: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        let s = page.read(cx);
        let l = |k: &str| self.history_text(k);
        let p = page.clone();
        let popup_w = 220.;
        let trigger_idx = if width < 760. { 3 } else { menu.min(3) };
        let (left, top) = {
            let root = *s.root_bounds.borrow();
            let trigger = s.triggers.borrow()[trigger_idx];
            match (root, trigger) {
                (Some(rb), Some(tb)) => {
                    let rx: f32 = rb.origin.x.into();
                    let ry: f32 = rb.origin.y.into();
                    let tx: f32 = tb.origin.x.into();
                    let ty: f32 = tb.origin.y.into();
                    let tw: f32 = tb.size.width.into();
                    let th: f32 = tb.size.height.into();
                    let anchor_x = if trigger_idx == 3 {
                        tx + tw - popup_w
                    } else {
                        tx
                    };
                    (
                        (anchor_x - rx).clamp(4., (width - popup_w - 6.).max(4.)),
                        (ty - ry + th + 4.).max(36.),
                    )
                }
                _ => (
                    (width - popup_w - 12.).max(4.),
                    38.,
                ),
            }
        };
        let mut popup = ui::popup_menu(t, "history-menu", popup_w, 260.)
            .left(px(left))
            .top(px(top));
        let mut choices = vec![l("all")];
        match menu {
            0 => {
                if let Some(h) = &s.history {
                    choices.extend(h.branches.iter().cloned())
                }
            }
            1 => {
                if let Some(h) = &s.history {
                    choices.extend(
                        h.rows
                            .iter()
                            .map(|r| r.author.clone())
                            .collect::<std::collections::BTreeSet<_>>(),
                    )
                }
            }
            2 => choices = DATES.iter().map(|d| l(d.1)).collect(),
            _ => {
                choices = vec![l("followRenames"), l("resetFilters")];
                if width < 760. {
                    choices.extend(["branchFilter", "authorFilter", "dateFilter"].map(l))
                }
            }
        }
        for (i, label) in choices.into_iter().enumerate() {
            let p = page.clone();
            let selected = match menu {
                0 => s.branch == label || (i == 0 && s.branch.is_empty()),
                1 => s.author == label || (i == 0 && s.author.is_empty()),
                2 => s.days == DATES[i].0,
                _ => i == 0 && s.follow,
            };
            popup = popup.child(
                ui::menu_item(t, ("choice", i))
                    .flex_shrink_0()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .child(div().flex_1().truncate().child(label.clone()))
                    .when(selected, |d| {
                        d.child(div().text_color(t.accent).child(symbol("check", 13.)))
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        p.update(cx, |s, cx| {
                            s.menu = None;
                            let val = if i == 0 { String::new() } else { label.clone() };
                            match menu {
                                0 => {
                                    s.branch = val;
                                    s.load(100, false, cx)
                                }
                                1 => {
                                    s.author = val;
                                    s.sync(cx)
                                }
                                2 => {
                                    s.days = DATES[i].0;
                                    s.sync(cx)
                                }
                                _ if i == 0 => {
                                    s.follow = !s.follow;
                                    s.load(100, false, cx)
                                }
                                _ if i == 1 => {
                                    s.query.update(cx, |q, cx| q.set("", cx));
                                    s.filter.clear();
                                    s.branch.clear();
                                    s.days = 0;
                                    s.author.clear();
                                    s.load(100, false, cx)
                                }
                                _ => {
                                    s.menu = Some(i - 2);
                                    cx.notify()
                                }
                            }
                        })
                    })),
            );
        }
        ui::dismiss_backdrop()
            .id("history-dismiss")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    p.update(cx, |s, cx| {
                        s.menu = None;
                        cx.notify()
                    });
                    cx.stop_propagation();
                }),
            )
            .child(popup.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }

    pub(crate) fn revision_view(
        &self,
        title: &str,
        c: &Arc<Content>,
        version: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let l = |k: &str| self.history_text(k);
        let copy_content = c.clone();
        let copy_key = format!("revision-{title}-{version}");
        let banner = row_gap()
            .h(px(40.))
            .px(px(14.))
            .flex_none()
            .border_b_1()
            .border_color(t.card_border)
            .bg(t.panel)
            .child(div().flex_none().text_color(t.muted).child(symbol("clock", 14.)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(6.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(t.app)
                    .border_1()
                    .border_color(t.card_border)
                    .text_size(px(ui::tokens::TEXT_MICRO))
                    .text_color(t.muted)
                    .child(l(if version {
                        "readOnlyVersionBanner"
                    } else {
                        "openStandaloneDiff"
                    })),
            )
            .child(div().flex_1())
            .child(
                ui::button(
                    t,
                    "revision-copy",
                    V::Secondary,
                    Size::IconSm,
                    row_gap()
                        .child(ui::motion::copy_icon(t, self.copied(&copy_key), 13.))
                        .child(self.t("copy")),
                )
                .px(px(10.))
                .text_size(px(ui::tokens::TEXT_LABEL))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let text = if version {
                        copy_content
                            .version
                            .iter()
                            .map(|&i| copy_content.lines[i].text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        copy_content
                            .lines
                            .iter()
                            .map(|line| {
                                let prefix = if line.old.is_none() {
                                    "+"
                                } else if line.new.is_none() {
                                    "-"
                                } else {
                                    " "
                                };
                                format!("{prefix}{}", line.text)
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    this.confirm_copy(copy_key.clone(), cx);
                    this.toast_copied(cx);
                })),
            );
        col()
            .size_full()
            .bg(t.panel)
            .child(banner)
            .child(self.revision_lines(c, version, None, None, cx))
    }

    pub(crate) fn revision_lines(
        &self,
        c: &Arc<Content>,
        version: bool,
        scroll: Option<&UniformListScrollHandle>,
        page: Option<&Entity<Page>>,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let body = col().flex_1().size_full().overflow_hidden();
        if c.binary || c.limit_reason.is_some() || c.lines.is_empty() {
            let notice = match c.limit_reason {
                Some(LimitReason::Bytes) => self.t("historyLimit").replace("{{limit}}", "2"),
                Some(LimitReason::Lines) => self
                    .history_text("tooManyLines")
                    .replace("{{limit}}", &MAX_FILE_LINES.to_string()),
                None if c.binary => self.history_text("binaryFileNotice"),
                None => self.history_text("noTextDiff"),
            };
            return body.child(
                div()
                    .p_4()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .text_color(t.muted)
                    .child(notice),
            );
        }
        let c = c.clone();
        let n = if version {
            c.version.len()
        } else {
            c.lines.len()
        };
        let width_index = if version { c.version_widest } else { c.widest };
        let mut rail = div()
            .id("history-rail")
            .relative()
            .w(px(14.))
            .h_full()
            .flex_none()
            .bg(t.app)
            .border_l_1()
            .border_color(t.card_border);
        if !version {
            if let Some(p) = page.cloned() {
                let bounds_ref = p.read(cx).rail_bounds.clone();
                let dragging = p.read(cx).rail_dragging.is_some();
                rail = rail
                    .cursor_pointer()
                    .child(track_bounds(bounds_ref))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, e: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let y = f32::from(e.position.y);
                            p.update(cx, |s, cx| {
                                let Some(bounds) = *s.rail_bounds.borrow() else {
                                    return;
                                };
                                let track_h = f32::from(bounds.size.height);
                                let local_y = y - f32::from(bounds.origin.y);
                                let handle = s.line_scroll.0.borrow();
                                let max_scroll = f32::from(handle.base_handle.max_offset().y);
                                let offset = handle.base_handle.offset();
                                let scroll_top =
                                    (-f32::from(offset.y)).clamp(0., max_scroll.max(0.));
                                if let Some((thumb_y, thumb_h)) =
                                    rail_thumb(scroll_top, max_scroll, track_h)
                                {
                                    let grab = if local_y >= thumb_y && local_y <= thumb_y + thumb_h
                                    {
                                        local_y - thumb_y
                                    } else {
                                        let grab = thumb_h * 0.5;
                                        let next_top = scroll_top_for_rail_y(
                                            local_y, grab, thumb_h, track_h, max_scroll,
                                        );
                                        handle
                                            .base_handle
                                            .set_offset(gpui::point(offset.x, px(-next_top)));
                                        grab
                                    };
                                    s.rail_dragging = Some(grab);
                                    cx.notify();
                                }
                            });
                        }),
                    );
                for (mi, &(a, b, added)) in c.marks.iter().enumerate() {
                    let mp = page.cloned();
                    let mark = div()
                        .id(("history-mark", mi))
                        .absolute()
                        .top(gpui::relative(a as f32 / n as f32))
                        .h(gpui::relative((b - a) as f32 / n as f32))
                        .min_h(px(3.))
                        .w_full()
                        .bg(ui::mix_color(
                            t.panel,
                            if added { t.green } else { t.danger },
                            0.72,
                        ));
                    let mark = if let Some(p) = mp {
                        mark.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |_, _, _, cx| {
                                p.update(cx, |s, cx| {
                                    s.line_scroll.scroll_to_item(a, ScrollStrategy::Center);
                                    cx.notify();
                                });
                            }))
                    } else {
                        mark
                    };
                    rail = rail.child(mark);
                }
                if let Some(handle) = scroll.cloned() {
                    let thumb_color = gpui::Rgba {
                        a: if dragging { 0.42 } else { 0.24 },
                        ..t.text
                    };
                    let thumb_layer = gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let state = handle.0.borrow();
                            let max_scroll = f32::from(state.base_handle.max_offset().y);
                            let scroll_top = (-f32::from(state.base_handle.offset().y))
                                .clamp(0., max_scroll.max(0.));
                            let track_h = f32::from(bounds.size.height);
                            if let Some((thumb_y, thumb_h)) =
                                rail_thumb(scroll_top, max_scroll, track_h)
                            {
                                window.paint_quad(
                                    gpui::fill(
                                        Bounds {
                                            origin: gpui::point(
                                                bounds.origin.x + px(2.),
                                                bounds.origin.y + px(thumb_y),
                                            ),
                                            size: gpui::size(
                                                (bounds.size.width - px(4.)).max(px(4.)),
                                                px(thumb_h),
                                            ),
                                        },
                                        thumb_color,
                                    )
                                    .corner_radii(px(3.)),
                                );
                            }
                        },
                    )
                    .absolute()
                    .inset_0();
                    rail = rail.child(thumb_layer);
                }
            } else {
                for (mi, &(a, b, added)) in c.marks.iter().enumerate() {
                    let mark = div()
                        .id(("history-mark", mi))
                        .absolute()
                        .top(gpui::relative(a as f32 / n as f32))
                        .h(gpui::relative((b - a) as f32 / n as f32))
                        .min_h(px(3.))
                        .w_full()
                        .bg(ui::mix_color(
                            t.panel,
                            if added { t.green } else { t.danger },
                            0.72,
                        ));
                    rail = rail.child(mark);
                }
            }
        }
        let mut list = gpui::uniform_list(
            "history-lines",
            n,
            cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|i| {
                        let line = &c.lines[if version { c.version[i] } else { i }];
                        let bg = if version {
                            None
                        } else if line.new.is_none() {
                            Some(ui::mix_color(t.panel, t.danger, 0.22))
                        } else if line.old.is_none() {
                            Some(ui::mix_color(t.panel, t.green, 0.25))
                        } else {
                            None
                        };
                        let num_color = if bg.is_some() { t.muted } else { t.tertiary };
                        let num = |v: Option<u32>| {
                            div()
                                .w(px(40.))
                                .pr_2()
                                .flex_none()
                                .text_right()
                                .text_color(num_color)
                                .child(v.map(|n| n.to_string()).unwrap_or_default())
                        };
                        let styled = gpui::StyledText::new(line.text.clone()).with_highlights(
                            line.highlights.iter().map(|(r, idx)| {
                                (
                                    r.clone(),
                                    gpui::HighlightStyle {
                                        color: Some(gpui::rgb(t.editor[*idx as usize]).into()),
                                        ..Default::default()
                                    },
                                )
                            }),
                        );
                        ui::row()
                            .h(px(20.))
                            .font_family(CODE)
                            .text_size(px(13.))
                            .when_some(bg, |d, c| d.bg(c))
                            .when(!version, |d| d.child(num(line.old)))
                            .child(num(line.new))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .border_l_1()
                                    .border_color(t.card_border)
                                    .pl_2()
                                    .whitespace_nowrap()
                                    .child(styled),
                            )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained)
        .with_width_from_item(Some(width_index))
        .flex_1()
        .min_w_0()
        .h_full();
        if let Some(handle) = scroll {
            list = list.track_scroll(handle);
        }
        body.flex_row()
            .child(list)
            .when(!version, |d| d.child(rail))
    }
}

pub(crate) fn smoke(view: Entity<Workbench>, file: PathBuf, cx: &mut App) {
    let page = view.update(cx, |this, cx| {
        let path = this.project.root.join(file);
        this.panel = crate::Panel::Files;
        this.project.model.sidebar = true;
        this.open_file_history(path.clone(), cx);
        let page = this.active_history().expect("file history");
        this.open_file_history(path, cx);
        assert_eq!(this.active_history(), Some(page.clone()));
        page
    });
    cx.spawn(async move |cx| {
        for _ in 0..100 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            if page.update(cx, |s, _| {
                assert!(s.error.is_empty(), "{}", s.error);
                s.content.is_some()
            }) {
                eprintln!("HISTORY_READY {}", std::process::id());
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(3))
                    .await;
                page.update(cx, |s, cx| {
                    assert!(!s.rows().collect::<Vec<_>>().is_empty());
                    s.files = true;
                    cx.notify()
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(350))
                    .await;
                eprintln!("HISTORY_OK");
                let _ = cx.update(|cx| cx.quit());
                return;
            }
        }
        panic!("history timeout");
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{rail_thumb, scroll_top_for_rail_y};

    #[test]
    fn rail_thumb_handles_no_overflow_and_bounds() {
        assert_eq!(rail_thumb(0., 0., 400.), None);
        assert_eq!(rail_thumb(0., 100., 0.), None);

        let (y0, h) = rail_thumb(0., 400., 400.).expect("thumb");
        assert_eq!(y0, 0.);
        assert!((h - 200.).abs() < 1e-3);

        let (y_end, _) = rail_thumb(400., 400., 400.).expect("thumb");
        assert!((y_end - 200.).abs() < 1e-3);

        // 超长文件仍保证最小可拖拽高度。
        let (_, tiny_h) = rail_thumb(0., 100_000., 400.).expect("thumb");
        assert_eq!(tiny_h, 24.);
    }

    #[test]
    fn rail_drag_clamps_to_scroll_range() {
        assert_eq!(scroll_top_for_rail_y(-20., 10., 100., 400., 600.), 0.);
        assert_eq!(scroll_top_for_rail_y(500., 10., 100., 400., 600.), 600.);
        assert!((scroll_top_for_rail_y(200., 50., 100., 400., 600.) - 300.).abs() < 1e-3);
    }
}
