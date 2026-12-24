use super::{
    database::usage::{UsageSource, REFRESH_INTERVAL},
    layout::Rect,
    shell::tip,
    style::Theme,
    ui::{card as ui_card, col as ui_col, heading as title, mix_color, muted, row},
    Workbench,
};
use chrono::{Datelike, Duration, Local, Timelike};
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight};
mod trend;
fn col() -> Div {
    ui_col().flex_none()
}
fn card(t: Theme) -> Div {
    ui_card(t).flex_none().p(px(19.)).gap(px(16.))
}
fn model_share_short(value: u64, total: u64) -> String {
    if total == 0 {
        return "0.0%".into();
    }
    format!("{:.1}%", 100. * value as f64 / total as f64)
}

fn number(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',')
        }
        out.push(c)
    }
    out
}
#[derive(serde::Deserialize)]
struct Format {
    weeks: i64,
    thresholds: [u64; 6],
    dark: [String; 6],
    light: [String; 6],
    english: [u64; 3],
    cjk: [u64; 2],
}
static FORMAT: std::sync::LazyLock<Format> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../src/pages/home/usageFormat.json"))
        .expect("home usage format")
});

fn heat_level(n: u64) -> usize {
    FORMAT
        .thresholds
        .partition_point(|&threshold| threshold <= n)
        .saturating_sub(1)
}

fn compact(n: u64, lang: usize) -> String {
    compact_at_scale(n, n, lang)
}
fn compact_at_scale(n: u64, peak: u64, lang: usize) -> String {
    if n == 0 {
        return "0".into();
    }
    let (divisors, units): (&[u64], &[&str]) = match lang {
        2 => (&FORMAT.english, &["B", "M", "K"]),
        1 => (&FORMAT.cjk, &["亿", "万"]),
        _ => (&FORMAT.cjk, &["億", "万"]),
    };
    let Some(i) = divisors.iter().position(|&unit| peak >= unit) else {
        return number(n);
    };
    let unit = divisors[i];
    let digits = if n / unit >= 1000 {
        0
    } else if n / unit >= 100 {
        1
    } else {
        2
    };
    let factor = 10u128.pow(digits);
    let rounded = (n as u128 * factor + unit as u128 / 2) / unit as u128;
    let mut value = (rounded / factor).to_string();
    if rounded % factor != 0 {
        let fraction = format!("{:0width$}", rounded % factor, width = digits as usize);
        value.push('.');
        value.push_str(fraction.trim_end_matches('0'));
    }
    format!("{value} {}", units[i])
}

fn month_label(month: usize, lang: usize) -> String {
    match lang {
        1 => format!(
            "{}月",
            [
                "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二"
            ][month - 1]
        ),
        0 => format!("{month}月"),
        _ => [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][month - 1]
            .to_owned(),
    }
}

// 对齐原版 flex-grow 的最小段宽，避免给占比很大的分类重复分配保底宽度。
fn segment_widths(values: [u64; 6], width: f32) -> [f32; 6] {
    let mut widths = [0.; 6];
    let mut available = width;
    let mut remaining = values.iter().sum::<u64>();
    let mut order = [0, 1, 2, 3, 4, 5];
    order.sort_by_key(|&i| values[i]);
    for i in order {
        if values[i] == 0 {
            continue;
        }
        let size = (available * values[i] as f32 / remaining as f32)
            .max(8.)
            .min(available);
        widths[i] = size;
        available -= size;
        remaining -= values[i];
    }
    widths
}

impl Workbench {
    pub(super) fn watch_usage(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(w, |this, w, cx| {
            if w.is_window_active() {
                this.refresh_visible_usage(w, cx)
            }
        })
        .detach();
        cx.spawn_in(w, async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(30))
                .await;
            if !matches!(
                cx.update(|w, cx| this.update(cx, |this, cx| {
                    // 复用 30 秒定时器刷新侧栏相对时间，不触发持久化。
                    if w.is_visible()
                        && this.project.model.sidebar
                        && this.panel == crate::Panel::Sessions
                        && this.project.model.sidebar_sessions().next().is_some()
                    {
                        cx.notify();
                    }
                    this.refresh_visible_usage(w, cx);
                })),
                Ok(Ok(()))
            ) {
                break;
            }
        })
        .detach();
    }
    pub(super) fn refresh_visible_usage(&mut self, w: &gpui::Window, cx: &mut Context<Self>) {
        if self.refreshing
            || !w.is_visible()
            || self.tools.page.is_some()
            || self.tools.inline_diff
            || !self.editors.open.is_empty()
        {
            return;
        }
        if self.usage_checked.is_some_and(|last| {
            last.elapsed()
                < if self.usage.error.is_some() {
                    std::time::Duration::from_secs(30)
                } else {
                    REFRESH_INTERVAL
                }
        }) {
            return;
        }
        if self
            .project
            .model
            .panes
            .iter()
            .any(|p| p.tab().path.is_none() && p.tab().session.is_none())
        {
            self.refresh_usage(false, cx);
        }
    }

    fn refresh_usage(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        cx.notify();
        let restore = !manual && self.usage.timestamp.is_empty();
        let task = cx.background_spawn(async move {
            let source = UsageSource::open()?;
            let cached = if restore { source.preview() } else { None };
            Ok::<_, String>((source, cached))
        });
        cx.spawn(async move |this, cx| {
            let data = match task.await {
                Ok((source, cached)) => {
                    if let Some((usage, age)) = cached {
                        let fresh = age < REFRESH_INTERVAL;
                        let updated = this.update(cx, |this, cx| {
                            this.usage = usage;
                            if fresh {
                                this.refreshing = false;
                                this.usage_checked = std::time::Instant::now().checked_sub(age);
                            }
                            cx.notify();
                        });
                        if fresh || updated.is_err() {
                            return;
                        }
                    }
                    Ok(cx.background_spawn(async move { source.refresh() }).await)
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.refreshing = false;
                this.usage_checked = Some(std::time::Instant::now());
                match data {
                    Ok(u) => this.usage = u,
                    Err(e) => this.usage.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn welcome(&self, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let u = &self.usage;
        let h = &self.labels["home"];
        let tr = |k: &str| h[k].as_str().unwrap_or_default().to_owned();
        let scope = tr("usageScope").replace(
            "{{providers}}",
            &if u.providers.is_empty() {
                tr("scopeNone")
            } else {
                u.providers.clone()
            },
        );
        let mut scope_lines = vec![scope, tr("recordCountDefinition")];
        for (key, names) in [
            ("partialSources", &u.partial),
            ("unavailableSources", &u.unavailable),
        ] {
            if !names.is_empty() {
                scope_lines.push(tr(key).replace("{{providers}}", names));
            }
        }
        let dark = self.project.palette < 2;
        let now = Local::now();
        let today = now.date_naive();
        let part = match now.hour() {
            5..=10 => "morning",
            11..=13 => "noon",
            14..=17 => "afternoon",
            _ => "evening",
        };
        let greeting = h["greeting"][part]["first"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let width = (r.w - 50.).clamp(320., 1120.);
        let mut body = col().w(px(width)).py(px(21.)).gap(px(20.));
        let project = self
            .project
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        body = body.child(
            row()
                .justify_between()
                .child(
                    col()
                        .gap_2()
                        .flex_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(28.))
                                .line_height(px(40.))
                                .child(greeting),
                        )
                        .child(
                            div()
                                .text_color(t.muted)
                                .child(format!(
                                    "{}  ⓘ",
                                    tr("heroSubtitle").replace("Krosna", &project)
                                ))
                                .id("scope")
                                .tooltip(tip(scope_lines.join("\n"), t)),
                        ),
                )
                .child(
                    col()
                        .items_end()
                        .child(
                            row()
                                .id("refresh-usage")
                                .size(px(32.))
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(move |d| d.bg(t.hover))
                                .tooltip(tip(tr("manualRefresh"), t))
                                .child(
                                    div()
                                        .font_family(super::style::ICON)
                                        .text_size(px(16.))
                                        .child("\u{e72c}"),
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.refresh_usage(true, cx)),
                                ),
                        )
                        .child(div().text_size(px(11.)).text_color(t.muted).child(
                            if self.refreshing && u.timestamp.is_empty() && !u.providers.is_empty()
                            {
                                format!("{} · {}", u.providers, tr("refreshing"))
                            } else if self.refreshing && !u.timestamp.is_empty() {
                                format!(
                                    "{} · {} {}",
                                    tr("refreshing"),
                                    tr("lastRefreshed"),
                                    u.timestamp
                                )
                            } else if self.refreshing {
                                tr("refreshing")
                            } else if u.timestamp.is_empty() {
                                String::new()
                            } else {
                                format!("{} {}", tr("lastRefreshed"), u.timestamp)
                            },
                        )),
                ),
        );
        let mut tabs = row().gap_6().border_b_1().border_color(t.card_border);
        for (key, models) in [("tabOverview", false), ("tabModels", true)] {
            tabs = tabs.child(
                row()
                    .id(key)
                    .h(px(36.))
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if models == self.models {
                        t.accent
                    } else {
                        t.panel
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr(key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.models = models;
                        cx.notify()
                    })),
            );
        }
        body = body.child(tabs);
        let wrap = |body: Div| div().w_full().flex().justify_center().child(body);
        if let Some(e) = &u.error {
            body = body.child(tr("error").replace("{{message}}", e));
            if u.providers.is_empty() {
                return wrap(body);
            }
        }
        if u.days.is_empty() && u.scale == [0; 3] {
            return wrap(body.child(tr(if self.refreshing { "loading" } else { "empty" })));
        }
        let colors = (if dark { &FORMAT.dark } else { &FORMAT.light })
            .each_ref()
            .map(|hex| {
                rgb(u32::from_str_radix(hex.trim_start_matches('#'), 16).expect("usage color"))
            });
        if self.models {
            return wrap(body.child(self.model_usage(width, dark, cx)));
        }
        let day = u.days.get(&today.to_string()).copied().unwrap_or_default();
        let streak = u.streak as usize;
        let peak = u
            .peak
            .map(|i| {
                let end = (i + 1) % 24;
                match self.project.language {
                    2 => format!("{i:02}:00–{end:02}:00"),
                    0 => format!("{i}時–{end}時"),
                    _ => format!("{i}–{end} 点"),
                }
            })
            .unwrap_or_else(|| "--".into());
        let days = |n: usize| tr("rhythmDayCount").replace("{{count}}", &n.to_string());
        let short = |n| compact(n, self.project.language);
        let narrow = width < 880.;
        let mut stats = div().flex().gap(px(20.)).when(narrow, |s| s.flex_col());
        for (name, labels, values) in [
            (
                tr("todayTitle"),
                ["todaySessions", "todayInteractions", "todayTokens"],
                [number(day[0]), number(day[1]), short(day[2])],
            ),
            (
                tr("rhythmTitle"),
                ["rhythmCurrentStreak", "rhythmActiveDays", "rhythmPeakHour"],
                [days(streak), days(u.active as usize), peak],
            ),
            (
                tr("volume"),
                ["sessionThreads", "messages", "measuredTotalTokens"],
                [number(u.scale[0]), number(u.scale[1]), short(u.scale[2])],
            ),
        ] {
            let mut metrics = row();
            for (i, v) in values.into_iter().enumerate() {
                metrics = metrics.child(
                    col()
                        .flex_1()
                        .gap_1()
                        .when(i > 0, |d| d.border_l_1().border_color(t.card_border).pl_2())
                        .child(
                            div()
                                .text_size(px(if labels[0] == "rhythmCurrentStreak" {
                                    18.
                                } else {
                                    20.
                                }))
                                .font_weight(FontWeight::MEDIUM)
                                .child(v),
                        )
                        .child(
                            div()
                                .text_color(t.muted)
                                .text_size(px(12.))
                                .child(tr(labels[i])),
                        ),
                );
            }
            stats = stats.child(
                card(t)
                    .min_h(px(130.))
                    .justify_between()
                    .when(!narrow, |s| s.flex_1())
                    .child(title(name))
                    .child(metrics),
            );
        }
        body = body.child(stats);
        let mut bar = row().rounded(px(5.)).overflow_hidden().h(px(11.)).bg(t.app);
        let mut legend = div().flex().flex_wrap().gap_3();
        let visible = u.tokens.iter().filter(|&&v| v > 0).count();
        let widths = segment_widths(u.tokens, width - 40.);
        for (i, key) in [
            "tokenInput",
            "tokenOutput",
            "tokenCacheRead",
            "tokenCacheWrite",
            "tokenReasoning",
            "tokenOther",
        ]
        .iter()
        .enumerate()
        {
            if u.tokens[i] == 0 {
                continue;
            }
            bar = bar.child(div().flex_none().h_full().bg(colors[i]).w(px(widths[i])));
            legend = legend.child(
                col()
                    .min_w(px(110.))
                    .flex_1()
                    .gap_1()
                    .child(
                        row()
                            .gap_2()
                            .text_color(t.muted)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .child(div().size(px(10.)).rounded(px(3.)).bg(colors[i]))
                            .child(tr(key)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.))
                            .child(number(u.tokens[i])),
                    ),
            );
        }
        body = body.child(
            card(t)
                .child(
                    row()
                        .justify_between()
                        .child(col().gap_1().child(title(tr("composition"))).child(
                            div().text_color(t.muted).text_size(px(12.)).child(format!(
                                "{} {} {}",
                                tr("compositionTotal"),
                                number(u.total),
                                tr("tokenUnit")
                            )),
                        ))
                        .when(u.tokens[2] > 0, |d| {
                            d.child(
                                div()
                                    .rounded_full()
                                    .bg(t.active)
                                    .text_color(t.accent)
                                    .px_3()
                                    .py_1()
                                    .text_size(px(11.))
                                    .child(tr("cacheMajor")),
                            )
                        }),
                )
                .when(visible > 0, |d| d.child(bar).child(legend))
                .when(visible == 0, |d| d.child(tr("noTokenRecord"))),
        );
        let cutoff = chrono::NaiveDate::parse_from_str(&u.cutoff, "%Y-%m-%d").unwrap_or(today);
        let weeks = FORMAT.weeks;
        let start = cutoff
            - Duration::days((weeks - 1) * 7 + cutoff.weekday().num_days_from_monday() as i64);
        let gap = if width >= 880. { 7. } else { 4. };
        let side = ((width - 40. - 20.) / weeks as f32 - gap).max(5.);
        let shade = |level: usize| {
            let a = if dark {
                [0.52, 0.20, 0.34, 0.48, 0.62, 0.94]
            } else {
                [0.28, 0.16, 0.28, 0.44, 0.60, 0.96]
            }[level];
            let base = if level == 5 {
                if dark {
                    gpui::white().to_rgb()
                } else {
                    gpui::black().to_rgb()
                }
            } else if dark {
                t.panel
            } else {
                gpui::white().to_rgb()
            };
            let tint = if level == 0 { t.hover } else { t.accent };
            gpui::Rgba {
                r: base.r * (1. - a) + tint.r * a,
                g: base.g * (1. - a) + tint.g * a,
                b: base.b * (1. - a) + tint.b * a,
                a: 1.,
            }
        };
        let mut palette = row()
            .gap(px(3.))
            .text_size(px(11.))
            .text_color(t.muted)
            .child(tr("less"));
        for i in 0..6 {
            palette = palette.child(div().size(px(10.)).rounded(px(3.)).bg(shade(i)));
        }
        palette = palette.child(tr("more"));
        let mut heat = card(t)
            .gap_1()
            .child(
                row()
                    .justify_between()
                    .child(title(tr("title")))
                    .child(palette),
            )
            .child(
                div()
                    .mb_2()
                    .text_color(t.muted)
                    .text_size(px(12.))
                    .child(tr("heatmapRange").replace("{{count}}", &weeks.to_string())),
            );
        for (i, c) in self.t("weekNames").chars().enumerate() {
            let mut line = row().gap(px(gap)).child(
                div()
                    .w(px(20.))
                    .text_size(px(11.))
                    .text_color(t.muted)
                    .child(c.to_string()),
            );
            for j in 0..weeks as usize {
                let idx = j * 7 + i;
                let date = start + Duration::days(idx as i64);
                let count = u.days.get(&date.to_string()).map_or(0, |v| v[2]);
                let level = heat_level(count);
                let color = shade(level);
                let cell = div()
                    .id(("day", idx))
                    .size(px(side))
                    .rounded(px(5.))
                    .bg(color);
                line = line.child(if date > today {
                    cell.opacity(0.2).tooltip(tip(tr("futureDate"), t))
                } else {
                    let view = cx.weak_entity();
                    cell.tooltip(move |w, cx| {
                        let Some(entity) = view.upgrade() else {
                            return tip(date.to_string(), t)(w, cx);
                        };
                        let detail = trend::UsageTip::heatmap(entity.read(cx), date, color);
                        cx.new(|_| detail).into()
                    })
                });
            }
            heat = heat.child(line);
        }
        let mut months = row()
            .pl(px(20. + gap))
            .gap(px(gap))
            .text_size(px(11.))
            .text_color(t.muted);
        for j in 0..weeks as usize {
            let date = start + Duration::days(j as i64 * 7 + 3);
            months = months.child(div().w(px(side)).when(j == 0 || date.day() <= 7, |d| {
                d.child(month_label(date.month() as usize, self.project.language))
            }))
        }
        wrap(
            body.child(heat.child(months)).child(
                div().text_color(t.muted).child(
                    tr("localUsageFooter")
                        .replace("{{tokens}}", &number(u.scale[2]))
                        .replace("{{weeks}}", &weeks.to_string()),
                ),
            ),
        )
    }
    fn model_usage(&self, width: f32, dark: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let tr = |key: &str| {
            self.labels["home"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let stats = &self.usage.models[self.model_range as usize];
        let colors = trend::series_colors(stats.ranked.len(), dark);
        let trend_card = self.model_trend_card(width, dark, stats, &colors, cx);

        let mut wrapper = col().gap(px(20.)).w_full().child(trend_card);
        if stats.ranked.is_empty() {
            return wrapper;
        }

        let activity = stats.model_activity();
        let show_active_days = width >= 500.;
        let show_last_used = width >= 620.;
        let token_w = if width < 440. {
            96.
        } else {
            ((width - 404.) / 2.7).max(110.)
        };
        let share_w = 80.;
        let active_w = 90.;
        let last_w = 120.;
        let row_border = mix_color(t.card_border, t.panel, 0.34);

        let mut table = ui_col().px(px(16.)).pb(px(12.)).child(
            row()
                .gap(px(16.))
                .px(px(8.))
                .py(px(10.))
                .border_b_1()
                .border_color(t.card_border)
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.tertiary)
                .child(div().flex_1().min_w_0().child(tr("tabModels")))
                .child(div().w(px(token_w)).flex_none().child(tr("tokenUnit")))
                .child(div().w(px(share_w)).flex_none().child(tr("modelShare")))
                .when(show_active_days, |d| {
                    d.child(
                        div()
                            .w(px(active_w))
                            .flex_none()
                            .child(tr("modelActiveDays")),
                    )
                })
                .when(show_last_used, |d| {
                    d.child(div().w(px(last_w)).flex_none().child(tr("modelLastUsed")))
                }),
        );

        let count_len = stats.ranked.len();
        for (i, (name, count)) in stats.ranked.iter().enumerate() {
            let (active_days, last_used) = activity.get(i).copied().unwrap_or((0, None));
            let token_text = if width < 440. {
                compact(*count, self.project.language)
            } else {
                number(*count)
            };
            let last_used_text = last_used
                .map(|d| d.to_string())
                .unwrap_or_else(|| "--".into());
            table = table.child(
                row()
                    .gap(px(16.))
                    .px(px(8.))
                    .py(px(10.))
                    .text_size(px(12.))
                    .text_color(t.muted)
                    .hover(move |d| d.bg(t.hover))
                    .when(i + 1 < count_len, |d| {
                        d.border_b_1().border_color(row_border)
                    })
                    .child(
                        row()
                            .id(("model-detail-name", i))
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .tooltip(tip(name.clone(), t))
                            .child(
                                div()
                                    .size(px(10.))
                                    .flex_none()
                                    .rounded(px(3.))
                                    .bg(colors[i]),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id(("model-detail-count", i))
                            .w(px(token_w))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .tooltip(tip(number(*count), t))
                            .child(token_text),
                    )
                    .child(
                        div()
                            .w(px(share_w))
                            .flex_none()
                            .child(model_share_short(*count, stats.total)),
                    )
                    .when(show_active_days, |d| {
                        d.child(
                            div()
                                .w(px(active_w))
                                .flex_none()
                                .child(active_days.to_string()),
                        )
                    })
                    .when(show_last_used, |d| {
                        d.child(div().w(px(last_w)).flex_none().child(last_used_text))
                    }),
            );
        }

        let details_card = ui_card(t)
            .flex_none()
            .rounded(px(14.))
            .shadow_sm()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .child(
                row()
                    .px(px(20.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.muted)
                            .child(tr("modelDetailsTitle")),
                    ),
            )
            .child(table);

        wrapper = wrapper.child(details_card);
        wrapper
    }
}

#[test]
fn model_percentages_format_one_decimal() {
    assert_eq!(model_share_short(1, 3), "33.3%");
    assert_eq!(model_share_short(1, 100_000), "0.0%");
    assert_eq!(model_share_short(1, 1), "100.0%");
    assert_eq!(model_share_short(0, 0), "0.0%");
}

#[test]
fn overview_units_and_thresholds_match_desktop() {
    assert_eq!(
        segment_widths([0, 1, 99, 0, 0, 0], 100.),
        [0., 8., 92., 0., 0., 0.]
    );
    assert_eq!(compact(5_006_491, 1), "500.6 万");
    assert_eq!(compact(10_081_967_074, 1), "100.8 亿");
    assert_eq!(compact(100_000_000, 0), "1 億");
    assert_eq!(compact_at_scale(96_940_000, 387_760_000, 1), "0.97 亿");
    assert_eq!(compact_at_scale(0, 387_760_000, 1), "0");
    assert_eq!(compact(1_005_000, 2), "1.01 M");
    assert_eq!(compact(9_999, 1), "9,999");
    assert_eq!(
        [0, 1, 999_999, 1_000_000, 5_000_000, 10_000_000, 25_000_000].map(heat_level),
        [0, 1, 1, 2, 3, 4, 5]
    );
}
