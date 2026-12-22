use crate::ui::JoinRows;
use super::{
    file_icons,
    input::Input,
    search,
    shell::symbol,
    ui::{self, tokens},
    Panel, Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, MouseButton, ScrollHandle, Window};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) struct QuickFind {
    pub view: FindView,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(super) struct FindView {
    pub input: Entity<Input>,
    query: String,
    results: Arc<Vec<(PathBuf, bool)>>,
    total: usize,
    selected: usize,
    pending: bool,
    scroll: ScrollHandle,
}
impl std::ops::Deref for QuickFind {
    type Target = FindView;
    fn deref(&self) -> &FindView { &self.view }
}
impl std::ops::DerefMut for QuickFind {
    fn deref_mut(&mut self) -> &mut FindView { &mut self.view }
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
    fn recent_quick_files(&self) -> Vec<(PathBuf, bool)> {
        let mut seen = HashSet::new();
        self.project
            .model
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().rev())
            .filter_map(|t| t.path.clone())
            .filter(|p| seen.insert(p.clone()))
            .take(10)
            .map(|p| (p, false))
            .collect()
    }
    pub(super) fn quick_open(&mut self, cx: &mut Context<Self>) {
        if self.chrome.quick.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            let mut field = Input::new(self.theme, "", cx);
            field.borderless = true;
            field.height = Some(44.);
            field.font_size = 14.;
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
            q.pending = true;
            let root = this.project.root.clone();
            let hidden = this.project.preferences.hidden;
            let excludes=this.project.preferences.search_excludes.clone();
            let recent = this.recent_quick_files();
            let delay = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(75));
            let task = cx.background_spawn(async move {
                delay.await;
                let (raw_needle, line) = split_query(query.trim());
                let files_only = line.is_some();
                let needle = raw_needle.to_lowercase().replace('\\', "/");
                let mut rows = vec![];
                let mut total = 0usize;
                if needle.is_empty() {
                    total = recent.len();
                    rows = recent;
                } else {
                    for entry in search::project_walker(&root, hidden,&excludes).into_iter().flatten().flatten() {
                        if token.load(Ordering::Relaxed) {
                            return None;
                        }
                        let is_dir = entry.file_type().is_some_and(|f| f.is_dir());
                        let is_file = entry.file_type().is_some_and(|f| f.is_file());
                        if entry.depth() == 0 || (!is_file && (!is_dir || files_only)) {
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
                            total += 1;
                            if rows.len() < 100 {
                                rows.push((path.to_owned(), is_dir));
                            }
                        }
                    }
                }
                (!token.load(Ordering::Relaxed)).then_some((rows, total, token))
            });
            cx.spawn(async move |this, cx| {
                if let Some((rows, total, token)) = task.await {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(q) = &mut this.chrome.quick {
                            if Arc::ptr_eq(&token, &q.cancel) {
                                q.results = Arc::new(rows);
                                q.total = total;
                                q.selected = q.selected.min(q.results.len().saturating_sub(1));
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
        let results = self.recent_quick_files();
        let total = results.len();
        self.chrome.quick = Some(QuickFind {
            view: FindView {
                input,
                results: Arc::new(results),
                total,
                query: String::new(),
                pending: false,
                selected: 0,
                scroll: ScrollHandle::new(),
            },
            cancel: Default::default(),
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
            "enter" if !q.pending => self.choose_result(w, cx),
            "enter" => {}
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
        q: &FindView,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let max_list_h = (height * 0.58).min(360.).max(120.);
        let mut list = ui::col()
            .id("quick-rows")
            .p(px(5.))
            .track_scroll(&q.scroll)
            .max_h(px(max_list_h))
            .overflow_y_scroll();
        if q.results.is_empty() {
            let key = if q.pending {
                "loading"
            } else if q.query.is_empty() {
                "quickSearchRecentEmpty"
            } else {
                "quickSearchEmpty"
            };
            list = list.child(
                div()
                    .px(px(14.))
                    .py(px(16.))
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(self.t(key)),
            );
        }
        for (i, (path, folder)) in q.results.iter().enumerate() {
            let rel = path.strip_prefix(&self.project.root).unwrap_or(path);
            let parent = rel
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let active = i == q.selected;
            list = list.child(
                ui::list_row(t, ("hit-quick", i), active, 32.)
                    .join_rows(
                        "quick-hit",
                        i,
                        |j| (j == q.selected && j < q.results.len()).then_some(t.active),
                        t.hover,
                    )
                    .px_2()
                    .gap_2()
                    .child(file_icons::icon(path, *folder, false, t))
                    .child(
                        div()
                            .max_w(gpui::relative(0.72))
                            .truncate()
                            .text_size(px(tokens::TEXT_BODY))
                            .text_color(t.text)
                            .child(
                                rel.file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            ),
                    )
                    .when(!parent.is_empty(), |d| {
                        d.child(
                            ui::mono(t, parent)
                                .flex_1()
                                .truncate()
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(q) = &mut this.chrome.quick {
                            if q.selected != i {
                                q.selected = i;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(q) = &mut this.chrome.quick {
                            q.selected = i;
                        }
                        this.choose_result(w, cx);
                    })),
            );
        }
        let box_width = 760f32.min((width - 32.).max(240.));
        let count_text = if q.results.is_empty() {
            "0".to_owned()
        } else {
            format!("{} / {}", q.selected + 1, q.results.len())
        };
        let truncated = q.total > q.results.len();
        let mut modal = ui::modal_shell(t, box_width)
            .left(px((width - box_width) * 0.5))
            .top(px((height * 0.12).min(112.)))
            .child(
                ui::modal_header(t)
                    .px(px(14.))
                    .h(px(44.))
                    .border_color(t.accent)
                    .child(div().text_color(t.muted).child(symbol("search", 16.)))
                    .child(div().flex_1().min_w_0().child(q.input.clone()))
                    .child(
                        ui::mono(t, count_text)
                            .text_color(t.muted)
                            .min_w(px(36.)),
                    ),
            )
            .child(list);
        if truncated {
            modal = modal.child(
                div()
                    .px(px(14.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(t.card_border)
                    .rounded_b(px(tokens::RADIUS_DIALOG - 1.))
                    .bg(t.app)
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(
                        self.t("quickSearchLimit")
                            .replace("{{shown}}", &q.results.len().to_string())
                            .replace("{{total}}", &q.total.to_string()),
                    ),
            );
        }
        root.child(ui::modal_backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.quick = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(ui::motion::dialog(modal))
    }
}

#[test]
fn parses_line_suffix() {
    assert_eq!(split_query("src/中文.rs:12"), ("src/中文.rs", Some(12)));
    assert_eq!(split_query("lib.rs"), ("lib.rs", None));
}
