use super::{
    button::mix_color,
    primitives::{col, row},
    tokens::{RADIUS_CONTROL, RADIUS_OVERLAY, RADIUS_PANEL, TEXT_BADGE, TEXT_LABEL},
};
use crate::{
    hook_ingest::CliActivity,
    style::{Theme, CODE, UI},
};
use gpui::{
    div, prelude::*, px, AnyView, App, Context, Div, ElementId, FontWeight, IntoElement, Render,
    Stateful, Window,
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

/// 导航轨右下角主色数量角标（16px 最小宽高全圆角胶囊 + 1px 轨道底色描边 + 等宽半粗数字）。
pub fn count_badge(t: Theme, count: usize) -> Div {
    let label = if count > 999 {
        "999+".to_owned()
    } else {
        count.to_string()
    };
    row()
        .absolute()
        .right(px(-2.))
        .bottom(px(-2.))
        .justify_center()
        .h(px(16.))
        .min_w(px(16.))
        .px(px(4.))
        .rounded_full()
        .bg(t.accent)
        .text_color(t.on_primary)
        .border_1()
        .border_color(t.app)
        .font_family(CODE)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(TEXT_BADGE))
        .line_height(px(TEXT_BADGE))
        .child(label)
}

struct TooltipView(String, Theme);

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(360.))
            .rounded(px(RADIUS_CONTROL))
            .shadow_md()
            .bg(self.1.panel)
            .text_color(self.1.text)
            .border_1()
            .border_color(self.1.card_border)
            .font_family(UI)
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
    match activity {
        CliActivity::Starting | CliActivity::Running => base.child(super::rotating_icon(
            gpui::svg()
                .data(include_bytes!("../voice/loading.svg").as_slice())
                .size(px(13.))
                .text_color(t.accent),
        )),
        CliActivity::Permission | CliActivity::WaitingInput => {
            base.child(div().size(px(7.)).rounded_full().bg(t.yellow))
        }
        CliActivity::Completed { .. } => base.child(div().size(px(7.)).rounded_full().bg(t.green)),
        CliActivity::Error => base.child(div().size(px(7.)).rounded_full().bg(t.remove)),
    }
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
