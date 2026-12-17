use super::{input::Input, search, shell::symbol, Panel, Workbench};
use gpui::{div, prelude::*, px, Context, Div, Entity, MouseButton, ScrollHandle, Window};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) struct QuickFind {
    pub input: Entity<Input>,
    query: String,
    results: Vec<(PathBuf, bool)>,
    cancel: Arc<AtomicBool>,
    selected: usize,
    pending: bool,
    scroll: ScrollHandle,
}
impl Drop for QuickFind {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
fn split_query(query: &str) -> (&str, Option<usize>) {
    if let Some((path, n)) = query.rsplit_once(':') {
        if let Ok(line) = n.parse::<usize>() {
            return (path, Some(line.max(1)));
        }
    }
    (query, None)
}
impl Workbench {
    pub(super) fn quick_open(&mut self, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut field = Input::new(self.theme, "", cx);
            field.placeholder = self.t("quickSearchPlaceholder");
            field
        });
        cx.observe(&input, |this, field, cx| {
            let Some(q) = this.chrome.quick.as_mut() else {
                return;
            };
            let query = field.read(cx).text();
            if field != q.input || query == q.query {
                return;
            }
            q.query = query.clone();
            q.selected = 0;
            q.scroll = ScrollHandle::new();
            q.cancel.store(true, Ordering::Relaxed);
            q.cancel = Default::default();
            let token = q.cancel.clone();
            q.results.clear();
            q.pending = true;
            let root = this.project.root.clone();
            let hidden = this.project.preferences.hidden;
            let recent = this
                .project
                .model
                .panes
                .iter()
                .flat_map(|p| p.tabs.iter().rev())
                .filter_map(|t| t.path.clone().map(|p| (p, false)))
                .collect::<Vec<_>>();
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(75));
            let task = cx.background_spawn(async move {
                delay.await;
                let needle = split_query(query.trim())
                    .0
                    .to_lowercase()
                    .replace('\\', "/");
                let mut rows = vec![];
                if needle.is_empty() {
                    rows = recent;
                } else {
                    for entry in search::walker(&root, hidden).flatten() {
                        if token.load(Ordering::Relaxed) {
                            return None;
                        }
                        if entry.depth() == 0
                            || !entry.file_type().is_some_and(|f| f.is_file() || f.is_dir())
                        {
                            continue;
                        }
                        let path = entry.path();
                        if path
                            .strip_prefix(&root)
                            .unwrap_or(path)
                            .to_string_lossy()
                            .to_lowercase()
                            .replace('\\', "/")
                            .contains(&needle)
                        {
                            rows.push((
                                path.to_owned(),
                                entry.file_type().is_some_and(|f| f.is_dir()),
                            ));
                            if rows.len() == 100 {
                                break;
                            }
                        }
                    }
                }
                (!token.load(Ordering::Relaxed)).then_some((rows, token))
            });
            cx.spawn(async move |this, cx| {
                if let Some((rows, token)) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(q) = &mut this.chrome.quick {
                            if Arc::ptr_eq(&token, &q.cancel) {
                                q.results = rows;
                                q.pending = false;
                                cx.notify();
                            }
                        }
                    });
                }
            })
            .detach();
            cx.notify();
        })
        .detach();
        let results = self
            .project
            .model
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().rev())
            .filter_map(|t| t.path.clone().map(|p| (p, false)))
            .collect();
        self.chrome.quick = Some(QuickFind {
            input,
            results,
            query: String::new(),
            pending: false,
            selected: 0,
            cancel: Default::default(),
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }
    pub(super) fn quick_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(q) = &mut self.chrome.quick else {
            return false;
        };
        if q.input.read(cx).composing() {
            return false;
        }
        let count = q.results.len();
        match key {
            "escape" => self.chrome.quick = None,
            "up" | "down" if count > 0 => {
                q.selected = (q.selected + if key == "down" { 1 } else { count - 1 }) % count;
                q.scroll.scroll_to_item(q.selected);
            }
            "enter" => self.choose_result(w, cx),
            _ => return false,
        }
        cx.notify();
        true
    }
    fn choose_result(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = &self.chrome.quick else { return };
        let Some((path, folder)) = q.results.get(q.selected).cloned() else {
            return;
        };
        let line = split_query(&q.query).1;
        self.chrome.quick = None;
        self.tools.page = None;
        if folder {
            self.panel = Panel::Files;
            self.project.model.sidebar = true;
            self.navigate(path, cx);
            self.changed(cx);
        } else if let Some(n) = line {
            self.edit(path, n, w, cx)
        } else {
            self.file(path, cx)
        }
    }
    pub(super) fn find_modal(
        &self,
        q: &QuickFind,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let mut list = div()
            .id("quick-rows")
            .track_scroll(&q.scroll)
            .max_h(px((height - 220.).clamp(120., 400.)))
            .overflow_y_scroll();
        if q.results.is_empty() {
            let key = if q.pending {
                "loading"
            } else if q.query.is_empty() {
                "quickSearchRecentEmpty"
            } else {
                "quickSearchEmpty"
            };
            list = list.child(div().p_4().text_color(t.muted).child(self.t(key)));
        }
        for (i, (path, folder)) in q.results.iter().enumerate() {
            let rel = path.strip_prefix(&self.project.root).unwrap_or(path);
            list = list.child(
                div()
                    .id(("hit-quick", i))
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .px_3()
                    .gap_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(i == q.selected, |d| d.bg(t.active))
                    .hover(move |d| d.bg(t.hover))
                    .child(symbol(if *folder { "files" } else { "file" }, 16.))
                    .child(
                        rel.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(t.muted)
                            .child(rel.parent().unwrap_or(rel).display().to_string()),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(q) = &mut this.chrome.quick {
                            q.selected = i;
                        }
                        this.choose_result(w, cx);
                    })),
            );
        }
        let box_width = 760f32.min(width - 48.);
        let mut mask = t.text;
        mask.a = 0.22;
        root.child(div().absolute().inset_0().bg(mask).occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.quick = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(
            div()
                .absolute()
                .left(px((width - box_width) * 0.5))
                .top(px(90.))
                .w(px(box_width))
                .rounded_lg()
                .shadow_lg()
                .occlude()
                .bg(t.panel)
                .p_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .pb_2()
                        .child(symbol("search", 18.))
                        .child(div().flex_1().child(q.input.clone()))
                        .child(q.results.len().to_string()),
                )
                .child(list),
        )
    }
}

#[test]
fn parses_line_suffix() {
    assert_eq!(split_query("src/中文.rs:12"), ("src/中文.rs", Some(12)));
    assert_eq!(split_query("lib.rs"), ("lib.rs", None));
}
