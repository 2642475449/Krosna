use super::{
    button::mix_color,
    primitives::{col, row},
    tokens::{RADIUS_CONTROL, RADIUS_OVERLAY, RADIUS_PANEL, TEXT_BADGE, TEXT_LABEL, TEXT_MICRO},
};
use crate::{
    hook_ingest::CliActivity,
    style::{ui_font, Theme, CODE},
};
use gpui::{
    div, prelude::*, px, AnyView, App, Context, Div, ElementId, FontWeight, IntoElement, Render,
    Rgba, Stateful, Window,
};

/// 实色表面卡片（扁平无投影，10px 圆角 + 1px `card_border`）。
pub fn card(t: Theme) -> Div {
    col()
        .gap_3()
        .p_4()
        .rounded(px(RADIUS_PANEL))
        .bg(t.panel)
        .text_color(t.text)
        .border_1()
        .border_color(t.card_border)
}

/// 侧栏与工作区实色面板外壳（8px 圆角 + 1px `card_border`）。
#[allow(dead_code)]
pub fn panel(t: Theme) -> Div {
    col()
        .bg(t.panel)
        .text_color(t.text)
        .rounded(px(RADIUS_OVERLAY))
        .border_1()
        .border_color(t.card_border)
}

/// 紧凑快捷键键帽（等宽 `12px` + `1px` 细边框 + `6px` 圆角，对齐原版 `TerminalLinkDialog`）。
pub fn keycap(t: Theme, label: impl Into<String>) -> Div {
    row()
        .justify_center()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(5.))
        .rounded(px(RADIUS_CONTROL))
        .bg(t.app)
        .border_1()
        .border_color(t.border)
        .font_family(CODE)
        .text_size(px(TEXT_LABEL))
        .line_height(px(14.))
        .text_color(t.muted)
        .child(label.into())
}

fn pill(font_size: f32) -> Div {
    static TABULAR: std::sync::LazyLock<gpui::FontFeatures> =
        std::sync::LazyLock::new(|| gpui::FontFeatures(vec![("tnum".into(), 1)].into()));
    row()
        .justify_center()
        .rounded_full()
        .whitespace_nowrap()
        .font_features(TABULAR.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(font_size))
        .line_height(px(font_size))
}

fn solid_pill(t: Theme, label: String) -> Div {
    pill(TEXT_BADGE)
        .h(px(18.))
        .min_w(px(18.))
        .px(px(3.))
        .bg(t.accent)
        .text_color(t.on_primary)
        .border_2()
        .border_color(t.panel)
        .child(label)
}

/// 多文件拖拽等行内实心计数，保留完整数字。
pub fn count_badge(t: Theme, count: usize) -> Div {
    solid_pill(t, count.to_string())
}

fn rail_label(count: usize) -> String {
    if count > 999 {
        "999+".to_owned()
    } else {
        count.to_string()
    }
}

/// 胶囊贴齐导航按钮的 1px 外框，数字增加时向左延伸，不挤动图标。
pub fn rail_count_badge(t: Theme, count: usize) -> Div {
    solid_pill(t, rail_label(count))
        .absolute()
        .right(px(-1.))
        .bottom(px(-1.))
}

fn inline_colors(t: Theme, highlighted: bool) -> (Rgba, Rgba) {
    if highlighted {
        // 浅色主题的主色在浅底上对比度不足，向正文色靠拢。
        (
            mix_color(t.panel, t.accent, 0.14),
            mix_color(t.accent, t.text, 0.2),
        )
    } else {
        (mix_color(t.panel, t.muted, 0.10), t.muted)
    }
}

/// 标题、分组和选项卡旁的辅助计数。
pub fn inline_count_badge(t: Theme, count: usize, highlighted: bool) -> Div {
    let (bg, fg) = inline_colors(t, highlighted);
    pill(TEXT_BADGE)
        .h(px(16.))
        .min_w(px(18.))
        .px(px(5.))
        .bg(bg)
        .text_color(fg)
        .child(count.to_string())
}

fn status_colors(t: Theme, color: Option<Rgba>) -> (Rgba, Rgba) {
    match color {
        Some(c) => (mix_color(t.panel, c, 0.12), mix_color(t.panel, c, 0.28)),
        None => (t.hover, t.border),
    }
}

/// 任务状态计数。保留文字单位，避免单靠颜色区分状态。
pub fn status_count_badge(t: Theme, color: Option<Rgba>, count: usize, unit: String) -> Div {
    let (bg, border) = status_colors(t, color);
    pill(TEXT_MICRO)
        .gap(px(4.))
        .h(px(22.))
        .px(px(7.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(t.text)
        .when_some(color, |d, dot| {
            d.child(div().size(px(6.)).rounded_full().bg(dot))
        })
        .child(count.to_string())
        .child(unit)
}

#[cfg(test)]
mod badge_tests {
    use super::*;
    use crate::ui::button::contrast;

    #[test]
    fn only_the_rail_caps_and_overlays_counts() {
        let t = Theme::load(2);
        for count in [0, 1, 9, 10, 99, 100, 999] {
            assert_eq!(rail_label(count), count.to_string());
        }
        assert_eq!(rail_label(1000), "999+");
        assert_eq!(rail_label(usize::MAX), "999+");
        for (mut badge, height, overlay) in [
            (rail_count_badge(t, 1000), 18., true),
            (count_badge(t, 1000), 18., false),
            (inline_count_badge(t, 0, true), 16., false),
            (inline_count_badge(t, 1000, false), 16., false),
            (
                status_count_badge(t, Some(t.green), 1000, "done".into()),
                22.,
                false,
            ),
        ] {
            let style = badge.style();
            assert_eq!(style.position == Some(gpui::Position::Absolute), overlay);
            assert_eq!(style.size.height, Some(px(height).into()));
            assert!(style.size.width.is_none());
        }
    }

    #[test]
    fn count_colors_are_legible_in_all_themes() {
        for index in 0..crate::style::THEMES.len() {
            let t = Theme::load(index);
            assert!(contrast(t.on_primary, t.accent) >= 3.5);
            for highlighted in [false, true] {
                let (bg, fg) = inline_colors(t, highlighted);
                assert!(
                    contrast(fg, bg) >= 4.5,
                    "theme {index}, highlighted {highlighted}"
                );
            }
            assert!(contrast(t.text, t.active) >= 4.5);
            for color in [
                None,
                Some(t.accent),
                Some(t.green),
                Some(t.yellow),
                Some(t.remove),
            ] {
                let (bg, _) = status_colors(t, color);
                assert!(
                    contrast(t.text, bg) >= 4.5,
                    "theme {index}, status {color:?}"
                );
            }
        }
    }
}

struct TooltipView(String, Theme);

impl Render for TooltipView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.))
            .rounded(px(RADIUS_CONTROL))
            .shadow_md()
            .bg(self.1.panel)
            .text_color(self.1.text)
            .border_1()
            .border_color(self.1.card_border)
            .font(ui_font(window))
            .text_size(px(TEXT_LABEL))
            .px_2()
            .py_1()
            .child(self.0.clone())
    }
}

/// 统一原生 Tooltip 气泡（带 `shadow_md` 与 `1px` `card_border`）。
pub fn tooltip(label: String, t: Theme) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| TooltipView(label.clone(), t)).into()
}

/// 统一 CLI 会话状态指示器（对齐原版 `AgentSessionStatus`，用于侧栏、标签页和辅助停靠栏）。
pub fn session_status_indicator(
    t: Theme,
    id: impl Into<ElementId>,
    activity: CliActivity,
    label: String,
) -> Stateful<Div> {
    let base = row()
        .id(id)
        .relative()
        .size(px(14.))
        .justify_center()
        .flex_none()
        .tooltip(tooltip(label, t));
    base.child(super::motion::frame(move |w, cx| {
        let scale = super::motion::status_scale(
            w,
            cx,
            std::mem::discriminant(&activity),
            matches!(activity, CliActivity::Completed { .. } | CliActivity::Error),
        );
        let color = match activity {
            CliActivity::Starting | CliActivity::Running => {
                return super::rotating_icon(
                    gpui::svg()
                        .data(include_bytes!("../voice/loading.svg").as_slice())
                        .size(px(13.))
                        .text_color(t.accent),
                )
                .into_any_element()
            }
            CliActivity::Permission | CliActivity::WaitingInput => t.yellow,
            CliActivity::Completed { .. } => t.green,
            CliActivity::Error => t.remove,
        };
        div()
            .size(px(7. * scale))
            .rounded_full()
            .bg(color)
            .into_any_element()
    }))
}

/// 轻量代码 diff 骨架屏（对齐四套主题配色，避免加载时裸文字贴边和布局抖动）。
pub fn code_skeleton(t: Theme, label: Option<String>) -> Div {
    const ROWS: [(f32, f32); 10] = [
        (0.0, 0.42),
        (0.0, 0.68),
        (16.0, 0.54),
        (16.0, 0.76),
        (32.0, 0.48),
        (32.0, 0.62),
        (16.0, 0.36),
        (0.0, 0.72),
        (16.0, 0.58),
        (0.0, 0.30),
    ];
    let bar = mix_color(t.panel, t.border, 0.55);
    let gutter = mix_color(t.panel, t.border, 0.38);
    let mut body = col().flex_1().min_w_0().px_3().py_3().gap(px(10.));
    if let Some(text) = label.filter(|s| !s.is_empty()) {
        body = body.child(
            row()
                .pb_1()
                .gap(px(8.))
                .text_size(px(TEXT_LABEL))
                .text_color(t.muted)
                .child(super::rotating_icon(
                    gpui::svg()
                        .data(include_bytes!("../voice/loading.svg").as_slice())
                        .size(px(13.))
                        .text_color(t.muted),
                ))
                .child(text),
        );
    }
    for (indent, width) in ROWS {
        body = body.child(
            row()
                .gap(px(12.))
                .h(px(16.))
                .child(
                    div()
                        .w(px(30.))
                        .h(px(10.))
                        .flex_none()
                        .rounded(px(4.))
                        .bg(gutter),
                )
                .child(
                    div().flex_1().min_w_0().pl(px(indent)).child(
                        div()
                            .w(gpui::relative(width))
                            .h(px(10.))
                            .rounded(px(4.))
                            .bg(bar),
                    ),
                ),
        );
    }
    body
}
