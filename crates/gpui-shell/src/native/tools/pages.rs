use crate::ui::JoinRows;
use super::*;
use crate::{
    file_icons, model,
    shell::{symbol, tip},
    style,
    ui::{
        self, button as ui_button, keycap, modal_backdrop, modal_footer, modal_header,
        modal_shell, tokens, ButtonVariant, ControlSize,
    },
};
use gpui::{ClickEvent, FontWeight, MouseButton, Rgba};
use std::time::Duration;

impl Workbench {
    pub(super) fn gs(&self, key: &str) -> String {
        self.labels["globalSearch"][key]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
    pub(super) fn schedule_search(&mut self, cx: &mut Context<Self>) {
        self.tools.search_debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.tools.page == Some(Command::Search) {
                    this.search_now(cx);
                }
            });
        }));
    }
    pub(crate) fn search_now(&mut self, cx: &mut Context<Self>) {
        self.tools.search_debounce = None;
        self.tools.cancel.store(true, Ordering::Relaxed);
        self.tools.cancel = Default::default();
        let cancel = self.tools.cancel.clone();
        let root = self.project.root.clone();
        let query = self.tools.fields[2].read(cx).text();
        let include = self.tools.search_filter.read(cx).text();
        let opts = self.tools.options;
        let hidden = self.project.preferences.hidden;
        let excludes=self.project.preferences.search_excludes.clone();
        self.tools.hit = None;
        self.tools.preview.clear();
        self.tools.search_message.clear();
        self.tools.results = Default::default();
        if query.trim().is_empty() {
            self.tools.searching = false;
            cx.notify();
            return;
        }
        self.tools.searching = true;
        let cache_root = if !opts.filenames && !opts.regex && excludes.trim().is_empty() {
            let key = crate::search_index::project_key(&root);
            self.database
                .load_project_search_index_enabled(&key)
                .ok()
                .filter(|enabled| *enabled)
                .and_then(|_| self.current_search_index_storage().ok())
                .and_then(|settings| crate::search_index::resolve_cache_root(&settings).ok())
        } else {
            None
        };
        let token = cancel.clone();
        let task = cx.background_spawn(async move {
            let candidates = cache_root.and_then(|cache| {
                crate::search_index::query_candidates(&cache, &root, &query, 500)
            });
            search::scan_filtered_with_candidates(
                &root, &query, &include, &excludes, opts, hidden, candidates, &token,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                this.tools.searching = false;
                match result {
                    Ok(results) => {
                        this.tools.results = results;
                        if !this.tools.results.hits.is_empty() {
                            this.select_hit(0, cx);
                        }
                    }
                    Err(e) => this.tools.search_message = e,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn select_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.tools.results.hits.get(index).cloned() else {
            return;
        };
        let cancel = self.tools.cancel.clone();
        self.tools.hit = Some(index);
        self.tools.preview = self.t("loading");
        let root = self.project.root.clone();
        let task = cx.background_spawn(async move {
            let path = model::inside(&root, &hit.path)?;
            model::read(&path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if cancel.load(Ordering::Relaxed) || this.tools.hit != Some(index) {
                    return;
                }
                this.tools.preview = match result {
                    Ok(model::Preview::Text(text)) => text
                        .lines()
                        .enumerate()
                        .skip(hit.line.saturating_sub(6))
                        .take(80)
                        .map(|(i, line)| {
                            format!(
                                "{} {:4}   {}\n",
                                if i + 1 == hit.line { "›" } else { " " },
                                i + 1,
                                line.chars().take(800).collect::<String>()
                            )
                        })
                        .collect(),
                    Ok(_) => this.gs("previewUnavailable"),
                    Err(e) => e.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn open_selected_hit(&mut self, close: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self
            .tools
            .hit
            .and_then(|i| self.tools.results.hits.get(i))
            .cloned()
        else {
            return;
        };
        if close {
            self.tools.page = None;
        }
        if hit.line > 0 {
            self.edit(hit.path, hit.line, w, cx);
        } else {
            self.file(hit.path, cx);
        }
        cx.notify();
    }
    pub(crate) fn search_modal(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let s = &self.tools;
        let modal_w = (width * 0.92).min(1280.).max((width - 24.).min(640.));
        let modal_h = (height * 0.80).min(740.).max((height - 32.).min(420.));
        let has_error = !s.search_message.is_empty();
        let query_text = s.fields[2].read(cx).text();
        let file_count = s
            .results
            .hits
            .iter()
            .map(|h| &h.path)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let summary = if s.searching {
            self.gs("searching")
        } else if has_error {
            s.search_message.clone()
        } else if query_text.trim().is_empty() {
            String::new()
        } else {
            self.gs("summary")
                .replace("{{files}}", &file_count.to_string())
                .replace("{{matches}}", &s.results.hits.len().to_string())
        };
        let header = modal_header(t)
            .h(px(42.))
            .px(px(16.))
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(tokens::TEXT_BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.gs("title")),
            )
            .child(
                ui::mono(t, summary.clone())
                    .flex_1()
                    .truncate()
                    .text_color(if has_error { t.danger } else { t.muted }),
            )
            .child(
                div()
                    .w(px(236.))
                    .flex_none()
                    .child(s.search_filter.clone()),
            )
            .child(
                ui::icon_button(
                    t,
                    "close-search-modal",
                    ControlSize::IconSm,
                    symbol("close", 13.),
                )
                .text_color(t.muted)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tools.page = None;
                    cx.notify();
                })),
            );
        let chip_active_bg = Rgba {
            a: 0.14,
            ..t.accent
        };
        let chip_active_border = Rgba {
            a: 0.45,
            ..t.accent
        };
        let mut chips = ui::row().gap(px(3.)).flex_none();
        for (id, text, enabled, tip_key) in [
            ("opt-case", "Aa", s.options.sensitive, "caseSensitive"),
            ("opt-word", "W", s.options.whole_word, "wholeWord"),
            ("opt-regex", ".*", s.options.regex, "regex"),
        ] {
            chips = chips.child(
                ui::row()
                    .id(id)
                    .size(px(24.))
                    .justify_center()
                    .rounded(px(tokens::RADIUS_CONTROL))
                    .cursor_pointer()
                    .border_1()
                    .border_color(if enabled {
                        chip_active_border
                    } else {
                        t.panel
                    })
                    .bg(if enabled { chip_active_bg } else { t.panel })
                    .font_family(style::CODE)
                    .text_size(px(tokens::TEXT_LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if enabled { t.accent } else { t.muted })
                    .hover(move |d| d.bg(if enabled { chip_active_bg } else { t.hover }))
                    .tooltip(tip(self.gs(tip_key), t))
                    .child(text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match id {
                            "opt-case" => this.tools.options.sensitive = !enabled,
                            "opt-word" => this.tools.options.whole_word = !enabled,
                            _ => this.tools.options.regex = !enabled,
                        }
                        this.search_now(cx);
                    })),
            );
        }
        let query_bar = div()
            .px(px(14.))
            .py(px(8.))
            .border_b_1()
            .border_color(t.card_border)
            .child(
                ui::row()
                    .px(px(10.))
                    .py(px(4.))
                    .gap(px(8.))
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.panel)
                    .child(div().text_color(t.muted).child(symbol("search", 13.)))
                    .child(div().flex_1().min_w_0().child(s.fields[2].clone()))
                    .child(chips)
                    .child(
                        ui_button(
                            t,
                            "searchNow",
                            ButtonVariant::Primary,
                            ControlSize::IconSm,
                            self.t("search"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.search_now(cx))),
                    ),
            );
        let list_h = ((modal_h - 130.) * 0.42).max(110.);
        let mut results = column()
            .id("hits")
            .h(px(list_h))
            .flex_none()
            .px(px(8.))
            .py(px(6.))
            .track_scroll(&s.search_scroll)
            .overflow_y_scroll();
        if s.results.hits.is_empty() && !s.searching {
            let empty_text = if has_error {
                s.search_message.clone()
            } else if query_text.trim().is_empty() {
                self.gs("placeholder")
            } else {
                self.gs("noResults")
            };
            results = results.child(
                ui::col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .py(px(28.))
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_BODY))
                            .text_color(if has_error { t.danger } else { t.muted })
                            .child(empty_text),
                    )
                    .when(!has_error && !query_text.trim().is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(tokens::TEXT_LABEL))
                                .text_color(t.tertiary)
                                .child(self.gs("noResultsHint")),
                        )
                    }),
            );
        }
        for (index, hit) in s.results.hits.iter().enumerate() {
            let rel = hit.path.strip_prefix(&self.project.root).unwrap_or(&hit.path);
            let file_name = rel
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let dir = rel
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let selected = s.hit == Some(index);
            results = results.child(
                ui::row()
                    .flex_none()
                    .id(("hit", index))
                    .h(px(29.))
                    .px(px(11.))
                    .gap(px(14.))
                    .join_rows(
                        "search-hit",
                        index,
                        |i| (s.hit == Some(i) && i < s.results.hits.len()).then_some(t.active),
                        t.hover,
                    )
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.active))
                    .hover(move |d| d.bg(if selected { t.active } else { t.hover }))
                    .child(
                        ui::mono(
                            t,
                            if hit.line > 0 {
                                hit.excerpt.clone()
                            } else {
                                file_name.clone()
                            },
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text),
                    )
                    .child(
                        ui::row()
                            .gap(px(6.))
                            .flex_none()
                            .max_w(px(modal_w * 0.40))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(tokens::TEXT_LABEL))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if selected { t.text } else { t.muted })
                                    .child(file_name),
                            )
                            .when(!dir.is_empty(), |d| {
                                d.child(
                                    ui::mono(t, dir)
                                        .truncate()
                                        .text_color(t.tertiary),
                                )
                            })
                            .when(hit.line > 0, |d| {
                                d.child(
                                    ui::mono(t, hit.line.to_string())
                                        .min_w(px(32.))
                                        .text_color(if selected { t.muted } else { t.tertiary }),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        this.select_hit(index, cx);
                        if e.click_count() >= 2 {
                            this.open_selected_hit(true, w, cx);
                        }
                    })),
            );
        }
        let mut preview = column()
            .flex_1()
            .min_h_0()
            .border_t_1()
            .border_color(t.card_border);
        if let Some(hit) = s.hit.and_then(|i| s.results.hits.get(i)) {
            let path = hit.path.clone();
            let rel = path.strip_prefix(&self.project.root).unwrap_or(&path);
            let file_name = rel
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let dir = rel
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let file = path.clone();
            let edit = path.clone();
            let line = hit.line;
            let has_dir = !dir.is_empty();
            preview = preview
                .child(
                    ui::row()
                        .h(px(34.))
                        .px(px(14.))
                        .gap(px(8.))
                        .bg(t.app)
                        .border_b_1()
                        .border_color(t.card_border)
                        .child(file_icons::icon(&path, false, false, t))
                        .child(
                            div()
                                .text_size(px(tokens::TEXT_LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(file_name),
                        )
                        .when(has_dir, |d| {
                            d.child(
                                ui::mono(t, dir)
                                    .flex_1()
                                    .truncate()
                                    .text_color(t.tertiary),
                            )
                        })
                        .when(!has_dir, |d| d.child(div().flex_1()))
                        .when(line > 0, |d| {
                            d.child(ui::mono(t, format!("L{line}")).text_color(t.muted))
                        })
                        .child(
                            ui_button(
                                t,
                                "reveal",
                                ButtonVariant::Secondary,
                                ControlSize::IconSm,
                                self.t("folder"),
                            )
                            .on_click(move |_, _, cx| cx.reveal_path(&file)),
                        )
                        .child(
                            ui_button(
                                t,
                                "edit-hit",
                                ButtonVariant::Secondary,
                                ControlSize::IconSm,
                                self.t("editFile"),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.tools.page = None;
                                this.edit(edit.clone(), line, w, cx);
                            })),
                        )
                        .child(
                            ui_button(
                                t,
                                "open",
                                ButtonVariant::Primary,
                                ControlSize::IconSm,
                                self.gs("open"),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.open_selected_hit(true, w, cx);
                            })),
                        ),
                )
                .child(
                    div()
                        .id(("excerpt", s.hit.unwrap_or_default()))
                        .flex_1()
                        .min_h_0()
                        .px(px(14.))
                        .py(px(8.))
                        .overflow_scroll()
                        .font_family(style::CODE)
                        .text_size(px(tokens::TEXT_LABEL))
                        .whitespace_nowrap()
                        .child(s.preview.clone()),
                );
        }
        let footer = modal_footer(t)
            .h(px(32.))
            .px(px(14.))
            .justify_between()
            .child(
                ui::mono(
                    t,
                    if s.results.limited {
                        self.gs("truncated")
                    } else {
                        String::new()
                    },
                )
                .flex_1()
                .truncate()
                .text_color(if s.results.limited { t.yellow } else { t.muted }),
            )
            .child(
                ui::row()
                    .gap(px(10.))
                    .text_size(px(tokens::TEXT_MICRO))
                    .text_color(t.muted)
                    .child(ui::row().gap_1().child(keycap(t, "↑↓")).child(self.gs("navigate")))
                    .child(ui::row().gap_1().child(keycap(t, "↵")).child(self.gs("open")))
                    .child(
                        ui::row()
                            .gap_1()
                            .child(keycap(t, "Ctrl+↵"))
                            .child(self.gs("keepOpen")),
                    )
                    .child(ui::row().gap_1().child(keycap(t, "Esc")).child(self.gs("close"))),
            );
        let modal = modal_shell(t, modal_w)
            .id("global-search-modal")
            .relative()
            .h(px(modal_h))
            .flex()
            .flex_col()
            .child(header)
            .child(query_bar)
            .child(results)
            .child(preview)
            .child(footer);
        modal_backdrop()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tools.page = None;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(modal.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }
}
