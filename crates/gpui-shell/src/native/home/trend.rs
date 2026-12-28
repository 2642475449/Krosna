use super::{
    compact_at_scale, model_share_short, muted, number, row, tip, ui_card, ui_col, Theme, Workbench,
};
use crate::{
    database::usage::{ModelRange, ModelStats},
    ui::{mix_color, tokens::RADIUS_OVERLAY},
};
use chrono::{Datelike, Duration, NaiveDate};
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, Bounds, Context, Div, FontWeight,
    PathBuilder, Pixels, Rgba, Window,
};
use std::collections::{BTreeMap, BTreeSet};

const DARK_COLORS: [u32; 12] = [
    0x8ea2ff, 0x38d39f, 0xffcf5a, 0xff8a65, 0xd889ff, 0x48c8ff, 0xff6fae, 0xa6e35f, 0xffb052,
    0x6fe3dd, 0xc8b6ff, 0xf97070,
];

const LIGHT_COLORS: [u32; 12] = [
    0x4f63ff, 0x08a86f, 0xe69f00, 0xef5b45, 0xa83ee8, 0x008bd2, 0xe43f8f, 0x67a800, 0xd36b00,
    0x00a6a6, 0x7b61ff, 0xd92d2d,
];

pub(super) fn series_colors(count: usize, dark: bool) -> Vec<Rgba> {
    let palette = if dark { &DARK_COLORS } else { &LIGHT_COLORS };
    (0..count)
        .map(|i| rgb(palette[i % palette.len()]))
        .collect()
}

const BAR_TOP_RADIUS: f32 = 3.;

fn bar_segments(
    values: &BTreeMap<usize, u64>,
    total: u64,
    bar_height: f32,
) -> Vec<(usize, f32, f32)> {
    let mut sum = 0_u64;
    let mut height = 0.0_f64;
    let total_f = total.max(1) as f64;
    let bar_h = bar_height as f64;
    let mut segments = Vec::new();
    for (&index, &value) in values {
        sum += value;
        // 使用 f64 避免大 token 总量（超过 f32 精确整数范围）引发顶端对齐误差。
        let next = (bar_h * sum as f64 / total_f).round();
        let seg_h = (next - height).max(0.0);
        if seg_h > 0.0 {
            let y_top = (bar_h - next) as f32;
            let y_bottom = (bar_h - height) as f32;
            segments.push((index, y_top, y_bottom));
        }
        height = next;
    }
    segments
}

fn bar_corner_inset(y: f32, radius: f32) -> f32 {
    if y >= radius || radius <= 0. {
        return 0.;
    }
    let dy = radius - y;
    radius - (radius * radius - dy * dy).max(0.).sqrt()
}

/// 按统一顶部圆角轮廓绘制堆叠柱状段，绕开 GPUI `overflow_hidden` 仅做矩形裁切的限制。
fn paint_stacked_bar(bounds: Bounds<Pixels>, segments: &[(Rgba, f32, f32)], window: &mut Window) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let radius = BAR_TOP_RADIUS.min(height).min(width * 0.5);
    let origin = bounds.origin;
    let pt = |x: f32, y: f32| origin + point(px(x), px(y));
    let steps = 8usize;

    for &(color, y_top, y_bottom) in segments {
        if y_bottom <= y_top {
            continue;
        }
        if y_top >= radius || radius <= 0. {
            window.paint_quad(fill(
                Bounds::new(pt(0., y_top), size(px(width), px(y_bottom - y_top))),
                color,
            ));
            continue;
        }
        let arc_bottom = y_bottom.min(radius);
        let mut path = PathBuilder::fill();
        path.move_to(pt(bar_corner_inset(y_top, radius), y_top));
        path.line_to(pt(width - bar_corner_inset(y_top, radius), y_top));
        for step in 1..=steps {
            let y = y_top + (arc_bottom - y_top) * step as f32 / steps as f32;
            path.line_to(pt(width - bar_corner_inset(y, radius), y));
        }
        if y_bottom > radius {
            path.line_to(pt(width, y_bottom));
            path.line_to(pt(0., y_bottom));
            path.line_to(pt(0., radius));
        } else {
            path.line_to(pt(bar_corner_inset(arc_bottom, radius), arc_bottom));
        }
        for step in (0..steps).rev() {
            let y = y_top + (arc_bottom - y_top) * step as f32 / steps as f32;
            path.line_to(pt(bar_corner_inset(y, radius), y));
        }
        path.close();
        if let Ok(built) = path.build() {
            window.paint_path(built, color);
        }
    }
}

#[derive(Default)]
struct Bar {
    offset: usize,
    total: u64,
    values: BTreeMap<usize, u64>,
}

fn bars(stats: &ModelStats, hidden: &BTreeSet<String>, capacity: usize) -> (usize, Vec<Bar>) {
    let days = (stats.end - stats.start).num_days() as usize + 1;
    let step = days.div_ceil(capacity.max(1));
    let mut bars = BTreeMap::new();
    for (date, entries) in &stats.daily {
        // 保留有记录的日期。隐藏模型不应改变横轴日期或柱子的位置。
        let offset = (*date - stats.start).num_days() as usize / step * step;
        let bar = bars.entry(offset).or_insert_with(|| Bar {
            offset,
            ..Bar::default()
        });
        for &(index, count) in entries {
            if !hidden.contains(&stats.ranked[index].0) {
                *bar.values.entry(index).or_default() += count;
                bar.total += count;
            }
        }
    }
    (step, bars.into_values().collect())
}

#[derive(Clone)]
pub(super) struct UsageTip {
    theme: Theme,
    date: String,
    title: String,
    total_label: String,
    total: String,
    rows: Vec<(Option<Rgba>, String, String)>,
    activity: Option<(String, Rgba, String)>,
}

impl UsageTip {
    pub(super) fn heatmap(view: &Workbench, date: NaiveDate, color: Rgba) -> Self {
        let h = &view.labels["home"];
        let tr = |key: &str| h[key].as_str().unwrap_or_default().to_owned();
        let unit = tr("tokenUnit");
        let amount = |value| format!("{} {unit}", number(value));
        let count = view.usage.days.get(&date.to_string()).map_or(0, |v| v[2]);
        let mut rows = Vec::new();
        let mut remaining = count;
        for (name, value) in view
            .usage
            .daily_models
            .get(&date)
            .into_iter()
            .flatten()
            .take(8)
        {
            rows.push((None, name.clone(), amount(*value)));
            remaining = remaining.saturating_sub(*value);
        }
        if remaining > 0 {
            rows.push((None, tr("otherModels"), amount(remaining)));
        }
        Self {
            theme: view.theme,
            date: date.to_string(),
            title: tr("modelDetailsTitle"),
            total_label: tr("modelTotal"),
            total: amount(count),
            activity: Some((
                tr("activityLevel"),
                color,
                h["activityLevels"][super::heat_level(count)]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )),
            rows,
        }
    }
}

impl Render for UsageTip {
    fn render(&mut self, w: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        TIP_RENDERED.store(true, std::sync::atomic::Ordering::Relaxed);
        let t = self.theme;
        let width = (f32::from(w.viewport_size().width) - 24.)
            .clamp(220., if self.activity.is_some() { 300. } else { 320. });
        let mut content = ui_col()
            .w(px(width))
            .rounded(px(RADIUS_OVERLAY))
            .shadow_sm()
            .bg(t.panel)
            .text_color(t.text)
            .border_1()
            .border_color(mix_color(t.card_border, t.text, 0.16))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(12.))
            .line_height(px(18.))
            .child(
                row()
                    .justify_between()
                    .gap_2()
                    .child(
                        ui_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.date.clone()),
                            )
                            .child(muted(t, self.title.clone()).text_size(px(11.))),
                    )
                    .child(
                        ui_col()
                            .items_end()
                            .flex_none()
                            .child(muted(t, self.total_label.clone()).text_size(px(11.)))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.total.clone()),
                            ),
                    ),
            );
        if let Some((label, color, level)) = &self.activity {
            content = content.child(
                row()
                    .mt_1()
                    .h(px(30.))
                    .px_2()
                    .rounded(px(6.))
                    .bg(t.hover)
                    .text_color(t.muted)
                    .child(div().flex_1().child(label.clone()))
                    .child(div().size(px(10.)).rounded(px(3.)).bg(*color))
                    .child(
                        div()
                            .ml_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(level.clone()),
                    ),
            );
        }
        if !self.rows.is_empty() {
            content = content.child(div().mt(px(8.)).mb(px(6.)).h(px(1.)).bg(t.card_border));
        }
        for (color, name, amount) in &self.rows {
            content = content.child(
                row()
                    .h(px(23.))
                    .gap_2()
                    .when_some(*color, |r, c| {
                        r.child(div().size(px(10.)).flex_none().rounded(px(3.)).bg(c))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.muted)
                            .child(name.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .child(amount.clone()),
                    ),
            );
        }
        content
    }
}

fn x_tick_indices(count: usize, plot_width: f32) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![0];
    }
    let cell = plot_width / count as f32;
    let stride = count.div_ceil(5).max(1);
    let mut kept = vec![0];
    for idx in (stride..count - 1).step_by(stride) {
        let last = *kept.last().unwrap_or(&0);
        if (idx - last) as f32 * cell >= 48. {
            kept.push(idx);
        }
    }
    let last_idx = count - 1;
    if kept.len() > 1 && (last_idx - *kept.last().unwrap_or(&0)) as f32 * cell < 42. {
        kept.pop();
    }
    if *kept.last().unwrap_or(&0) != last_idx {
        kept.push(last_idx);
    }
    kept
}

fn format_chart_date(date: NaiveDate, lang: usize) -> String {
    if lang == 2 {
        let months = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        format!("{} {}", months[date.month0() as usize], date.day())
    } else {
        format!("{}/{}", date.month(), date.day())
    }
}

impl Workbench {
    pub(super) fn model_trend_card(
        &self,
        width: f32,
        dark: bool,
        stats: &ModelStats,
        colors: &[Rgba],
        cx: &Context<Self>,
    ) -> Div {
        const PLOT_HEIGHT: f32 = 218.;
        const AXIS_WIDTH: f32 = 48.;
        const RIGHT_INSET: f32 = 8.;
        let t = self.theme;
        let tr = |key: &str| {
            self.labels["home"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let header_bg = mix_color(t.hover, t.panel, 0.82);
        let plot_bg = mix_color(t.hover, t.panel, 0.38);
        let grid_color = mix_color(t.card_border, plot_bg, 0.7);
        let plot_width = (width - 68. - AXIS_WIDTH - RIGHT_INSET).max(120.);
        let (step, data) = bars(stats, &self.hidden_models, (plot_width / 5.) as usize);

        let mut title_group = row().gap_2().child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.muted)
                .child(tr("modelTrendTitle")),
        );
        if step > 1 {
            title_group = title_group.child(
                muted(
                    t,
                    tr("modelInterval").replace("{{days}}", &step.to_string()),
                )
                .text_size(px(11.)),
            );
        }

        let underline = crate::ui::motion::Underline::default();
        let mut ranges = row().gap(px(20.));
        let active_underline = mix_color(t.accent, t.panel, if dark { 0.3 } else { 0.45 });
        for (range, key) in [
            (ModelRange::Month, "range30d"),
            (ModelRange::Week, "range7d"),
        ] {
            let active = range == self.model_range;
            ranges = ranges.child(
                div()
                    .id(key)
                    .py(px(4.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { t.text } else { t.muted })
                    .border_b_2()
                    .border_color(gpui::transparent_black())
                    .when(active, |d| d.child(underline.mark()))
                    .hover(move |d| d.text_color(t.text))
                    .child(tr(key))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.model_range != range {
                            this.hidden_models.clear();
                        }
                        this.model_range = range;
                        cx.notify();
                    })),
            );
        }

        let header = row()
            .justify_between()
            .px(px(20.))
            .py(px(8.))
            .border_b_1()
            .border_color(t.card_border)
            .bg(header_bg)
            .when(width < 420., |d| d.flex_col().items_start().gap_2())
            .child(title_group)
            .child(ranges.child(underline.line(
                "range-line",
                self.model_range as usize,
                active_underline,
                150,
            )));

        let mut card = ui_card(t)
            .flex_none()
            .rounded(px(14.))
            .shadow_sm()
            .p_0()
            .gap_0()
            .overflow_hidden()
            .child(header);

        if stats.ranked.is_empty() {
            return card.child(
                div().p(px(16.)).child(
                    row()
                        .h(px(272.))
                        .w_full()
                        .justify_center()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(t.card_border)
                        .bg(plot_bg)
                        .child(muted(t, tr("modelEmpty"))),
                ),
            );
        }

        let peak = data.iter().map(|bar| bar.total).max().unwrap_or_default();
        let count = data.len();
        let cell = plot_width / count.max(1) as f32;
        let bar_width = match self.model_range {
            ModelRange::Week => (cell * 0.72).clamp(14., 34.).floor(),
            _ => {
                let min_w = if count > 45 { 3. } else { 4. };
                (cell * 0.65).clamp(min_w, 12.).floor()
            }
        };

        let mut plot = div()
            .relative()
            .w_full()
            .h(px(PLOT_HEIGHT + 28.))
            .flex_none();

        for tick in 0..=4 {
            if peak == 0 && tick > 0 {
                continue;
            }
            let y = PLOT_HEIGHT * (1. - tick as f32 / 4.);
            let value = (peak as f64 * tick as f64 / 4.).round() as u64;
            plot = plot
                .child(
                    div()
                        .absolute()
                        .top(px(y))
                        .left_0()
                        .right_0()
                        .h(px(1.))
                        .bg(grid_color),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(y * (PLOT_HEIGHT - 20.) / PLOT_HEIGHT))
                        .left_0()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.muted)
                        .child(compact_at_scale(value, peak, self.project.language)),
                );
        }

        let mut columns = div()
            .absolute()
            .left(px(AXIS_WIDTH))
            .top_0()
            .w(px(plot_width))
            .h(px(PLOT_HEIGHT))
            .overflow_hidden();

        let entry = self.chart_entry[1].frame();
        let hovered = std::rc::Rc::new(std::cell::Cell::new(None));
        let target = hovered.clone();
        columns = columns.child(
            canvas(
                |b, w, _| w.insert_hitbox(b, gpui::HitboxBehavior::Normal),
                move |bounds, hit, w, _| {
                    let view = w.current_view();
                    let hit_index = move |w: &Window| {
                        hit.is_hovered(w).then(|| {
                            ((f32::from(w.mouse_position().x - bounds.left()) / cell).floor()
                                as usize)
                                .min(count.saturating_sub(1))
                        })
                    };
                    let index = hit_index(w);
                    target.set(index);
                    w.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, w, cx| {
                        if phase == gpui::DispatchPhase::Capture && hit_index(w) != index {
                            cx.notify(view);
                        }
                    });
                },
            )
            .absolute()
            .inset_0(),
        );
        for (i, bar) in data.iter().enumerate() {
            let start = stats.start + Duration::days(bar.offset as i64);
            let end = (start + Duration::days(step as i64 - 1)).min(stats.end);
            let date = if start == end {
                start.to_string()
            } else {
                format!("{start} – {end}")
            };
            let unit = tr("tokenUnit");
            let mut detail = UsageTip {
                activity: None,
                theme: t,
                date,
                title: tr("modelDetailsTitle"),
                total_label: tr("modelTotal"),
                total: format!("{} {unit}", number(bar.total)),
                rows: Vec::new(),
            };
            let bar_height = if peak > 0 && bar.total > 0 {
                (PLOT_HEIGHT * bar.total as f32 / peak as f32)
                    .round()
                    .max(2.)
            } else {
                0.
            };
            for (&index, &value) in &bar.values {
                detail.rows.push((
                    Some(colors[index]),
                    stats.ranked[index].0.clone(),
                    format!("{} {unit}", number(value)),
                ));
            }
            let segments: Vec<(Rgba, f32, f32)> = bar_segments(&bar.values, bar.total, bar_height)
                .into_iter()
                .map(|(index, y_top, y_bottom)| (colors[index], y_top, y_bottom))
                .collect();
            let hover = hovered.clone();
            let entry = entry.clone();
            let stack = canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let dim = hover.get().is_some_and(|target| target != i);
                    let alpha = crate::ui::motion::tween(
                        "trend-alpha",
                        window,
                        cx,
                        if dim { 0.65 } else { 1. },
                        std::time::Duration::from_millis(150),
                    );
                    let p = entry(window, cx);
                    if p >= 1. && alpha == 1. {
                        paint_stacked_bar(bounds, &segments, window);
                        return;
                    }
                    let mut scaled = segments;
                    for (color, top, bottom) in &mut scaled {
                        *color = color.opacity(alpha);
                        *top *= p;
                        *bottom *= p;
                    }
                    let mut rect = bounds;
                    rect.origin.y += rect.size.height * (1. - p);
                    rect.size.height = rect.size.height * p;
                    paint_stacked_bar(rect, &scaled, window);
                },
            )
            .w(px(bar_width))
            .h(px(bar_height))
            .flex_none();
            let left = (i as f32 * cell).round();
            let right = ((i + 1) as f32 * cell).round();
            columns = columns.child(
                div()
                    .id(("trend-column", i))
                    .absolute()
                    .top_0()
                    .left(px(left))
                    .h_full()
                    .w(px((right - left).max(1.)))
                    .flex()
                    .items_end()
                    .justify_center()
                    .map(|d| {
                        self.chart_tips[1]
                            .attach(d, i, move |_, cx| cx.new(|_| detail.clone()).into())
                    })
                    .when(bar_height > 0., |d| d.child(stack)),
            );
        }

        let ticks = x_tick_indices(count, plot_width);
        for (position, &index) in ticks.iter().enumerate() {
            let date = stats.start + Duration::days(data[index].offset as i64);
            let label = format_chart_date(date, self.project.language);
            let label_w = 48.;
            let x = if ticks.len() == 1 {
                (plot_width - label_w) / 2.
            } else {
                position as f32 * (plot_width - label_w) / (ticks.len() - 1) as f32
            };
            let mut tick_el = div()
                .absolute()
                .left(px(AXIS_WIDTH + x))
                .top(px(PLOT_HEIGHT + 12.))
                .w(px(label_w))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.muted)
                .child(label);
            if count == 1 {
                tick_el = tick_el.text_center();
            } else if index == count - 1 {
                tick_el = tick_el.text_right();
            } else if index > 0 {
                tick_el = tick_el.text_center();
            }
            plot = plot.child(tick_el);
        }

        let plot_box = div()
            .h(px(272.))
            .w_full()
            .rounded(px(10.))
            .border_1()
            .border_color(t.card_border)
            .bg(plot_bg)
            .px(px(16.))
            .py(px(12.))
            .child(plot.child(columns).child(self.chart_tips[1].exit_layer()));

        let legend_cols = if width < 540. {
            1
        } else if width < 1060. {
            2
        } else {
            4
        };
        let mut legend = ui_col().gap(px(8.)).w_full();
        for chunk_start in (0..stats.ranked.len()).step_by(legend_cols) {
            let mut line = row().gap(px(20.)).w_full();
            for col_idx in 0..legend_cols {
                let i = chunk_start + col_idx;
                if let Some((name, count)) = stats.ranked.get(i) {
                    let hidden = self.hidden_models.contains(name);
                    let key = name.clone();
                    let metric = format!(
                        "{} · {}",
                        number(*count),
                        model_share_short(*count, stats.total)
                    );
                    line = line.child(
                        row()
                            .id(("trend-legend", i))
                            .flex_1()
                            .min_w_0()
                            .justify_between()
                            .gap_3()
                            .rounded(px(6.))
                            .px(px(6.))
                            .py(px(4.))
                            .cursor_pointer()
                            .hover(move |d| d.bg(t.hover))
                            .when(hidden, |d| d.opacity(0.4))
                            .tooltip(tip(format!("{name}\n{}", tr("modelLegendHint")), t))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.hidden_models.remove(&key) {
                                    this.hidden_models.insert(key.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .child(
                                        div()
                                            .size(px(12.))
                                            .flex_none()
                                            .rounded(px(3.))
                                            .bg(colors[i]),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(t.muted)
                                    .child(metric),
                            ),
                    );
                } else {
                    line = line.child(div().flex_1());
                }
            }
            legend = legend.child(line);
        }

        card = card.child(
            ui_col()
                .p(px(16.))
                .gap(px(16.))
                .child(plot_box)
                .child(legend),
        );
        card
    }
}

#[test]
fn stacked_bar_geometry_keeps_top_aligned_and_insets_thin_caps() {
    let mut values = BTreeMap::new();
    values.insert(0, 386_000_000_u64);
    values.insert(1, 2_000_000_u64);
    let segments = bar_segments(&values, 388_000_000, 200.);
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0], (0, 1., 200.));
    assert_eq!(segments[1], (1, 0., 1.));

    assert_eq!(bar_corner_inset(0., 3.), 3.);
    assert_eq!(bar_corner_inset(3., 3.), 0.);
    assert!(bar_corner_inset(1., 3.) > 0. && bar_corner_inset(1., 3.) < 3.);
}

#[test]
fn trend_skips_empty_dates_and_keeps_positions_when_filtering() {
    let start = chrono::Local::now().date_naive();
    let end = start + Duration::days(6);
    let stats = ModelStats {
        ranked: vec![("a".into(), 9), ("b".into(), 3)],
        total: 12,
        start,
        end,
        daily: BTreeMap::from([(start, vec![(0, 5), (1, 3)]), (end, vec![(0, 4)])]),
    };
    let (_, daily) = bars(&stats, &BTreeSet::new(), 30);
    assert_eq!(daily.iter().map(|b| b.total).collect::<Vec<_>>(), [8, 4]);
    assert_eq!(daily[1].offset, 6);
    let (_, filtered) = bars(&stats, &BTreeSet::from(["a".into()]), 30);
    assert_eq!((filtered[1].offset, filtered[1].total), (6, 0));
    let (step, grouped) = bars(&stats, &BTreeSet::from(["b".into()]), 2);
    assert_eq!(step, 4);
    assert_eq!(grouped.iter().map(|b| b.total).collect::<Vec<_>>(), [5, 4]);
    assert_eq!(bars(&stats, &BTreeSet::new(), 1).1[0].values[&0], 9);
}

#[test]
fn x_tick_indices_prevent_overlapping_labels() {
    let ticks = x_tick_indices(30, 500.);
    assert_eq!(ticks.first(), Some(&0));
    assert_eq!(ticks.last(), Some(&29));
    let cell = 500. / 30.;
    for pair in ticks.windows(2) {
        assert!((pair[1] - pair[0]) as f32 * cell >= 42.);
    }
    assert_eq!(x_tick_indices(1, 300.), vec![0]);
    assert!(x_tick_indices(0, 300.).is_empty());
}

#[cfg(test)]
static TIP_RENDERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[test]
#[ignore = "requires a desktop"]
fn trend_tooltip_in_window() {
    check_usage_tooltip(true);
}

#[test]
#[ignore = "requires a desktop"]
fn heatmap_tooltip_in_window() {
    check_usage_tooltip(false);
}

#[cfg(test)]
fn check_usage_tooltip(trend: bool) {
    TIP_RENDERED.store(false, std::sync::atomic::Ordering::Relaxed);
    use gpui::{point, size, Bounds, MouseMoveEvent, PlatformInput, WindowBounds, WindowOptions};
    let dir = tempfile::tempdir().expect("project");
    let root = dunce::canonicalize(dir.path()).expect("root");
    let db = crate::Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite"))
        .expect("db");
    let narrow = trend && std::env::var_os("KROSNA_TEST_NARROW").is_some();
    gpui_platform::application().run(move |cx| {
        let bounds = Bounds::centered(
            None,
            size(px(if narrow { 840. } else { 1240. }), px(850.)),
            cx,
        );
        let window = cx.open_window(
            WindowOptions {
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(move |cx| {
                    let mut this = Workbench::new(root, db, w, cx);
                    this.onboarding.hydrate(true);
                    this.project.model.sidebar = false;
                    this.apply_theme_mode(if narrow { 0 } else { 2 }, w, cx);
                    this.usage_checked = Some(std::time::Instant::now());
                    this.models = trend;
                    if !trend {
                        let today = chrono::Local::now().date_naive();
                        this.usage.tokens[0] = 64_705_123;
                        for age in 0..182 {
                            let date = today - Duration::days(age);
                            this.usage.days.insert(date.to_string(), [0, 0, 64_705_123]);
                            this.usage.daily_models.insert(
                                date,
                                vec![
                                    ("model-a".into(), 46_437_610),
                                    ("model-b".into(), 17_931_515),
                                    ("model-c".into(), 335_998),
                                ],
                            );
                        }
                        let tip = UsageTip::heatmap(&this, today, this.theme.accent);
                        assert_eq!(tip.total, "64,705,123 Token");
                        assert_eq!(tip.rows.len(), 3);
                        assert_eq!(tip.rows[0].2, "46,437,610 Token");
                    }
                    this.model_range = ModelRange::Week;
                    this.usage.scale = [10, 20, 1_000_000_000];
                    let stats = &mut this.usage.models[ModelRange::Week as usize];
                    stats.end = chrono::Local::now().date_naive();
                    stats.start = stats.end - Duration::days(6);
                    for (i, value) in [380, 160, 300, 280, 10].into_iter().enumerate() {
                        let day = stats.start + Duration::days(if i == 4 { 6 } else { i as i64 });
                        stats
                            .daily
                            .insert(day, vec![(0, value * 1_000_000), (1, 20_000_000)]);
                    }
                    stats.ranked = vec![
                        ("example-large".into(), 1_130_000_000),
                        ("example-small".into(), 100_000_000),
                    ];
                    stats.total = 1_230_000_000;
                    let window = w.window_handle();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(600))
                            .await;
                        // 先移出图表，避免桌面原始指针已位于测试列，导致没有进入事件。
                        window
                            .update(cx, |_, w, cx| {
                                w.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: point(px(8.), px(8.)),
                                        pressed_button: None,
                                        modifiers: Default::default(),
                                    }),
                                    cx,
                                );
                            })
                            .expect("leave chart");
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(200))
                            .await;
                        window
                            .update(cx, |_, w, cx| {
                                w.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: if trend {
                                            point(w.viewport_size().width * 0.55, px(375.))
                                        } else {
                                            point(px(631.), px(656.))
                                        },
                                        pressed_button: None,
                                        modifiers: Default::default(),
                                    }),
                                    cx,
                                );
                            })
                            .expect("move");
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(1500))
                            .await;
                        window
                            .update(cx, |_, w, cx| {
                                w.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: point(px(8.), px(8.)),
                                        pressed_button: None,
                                        modifiers: Default::default(),
                                    }),
                                    cx,
                                );
                            })
                            .expect("leave tooltip");
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(400))
                            .await;
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                    this
                })
            },
        );
        cx.spawn(async move |_| {
            window.await.expect("window");
        })
        .detach();
    });
    assert!(TIP_RENDERED.load(std::sync::atomic::Ordering::Relaxed));
}
