use super::{
    primitives::{row, row_gap},
    tokens::{CONTROL_COMPACT_H, CONTROL_H, ICON_SM, RADIUS_CONTROL},
};
use crate::style::Theme;
use gpui::{prelude::*, px, Div, ElementId, IntoElement, Rgba, Stateful};

/// 语义按钮变体：内部锁死成对前景色与背景色，避免单边覆盖破坏对比度。
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ControlSize {
    Regular,
    Compact,
    IconSm,
}

impl ControlSize {
    pub fn height(self) -> f32 {
        match self {
            Self::Regular => CONTROL_H,
            Self::Compact => CONTROL_COMPACT_H,
            Self::IconSm => ICON_SM,
        }
    }
}

/// 按比例线性混合两个颜色（`ratio = 0.0` 为 `a`，`1.0` 为 `b`）。
pub fn mix_color(a: Rgba, b: Rgba, ratio: f32) -> Rgba {
    let t = ratio.clamp(0., 1.);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[allow(dead_code)]
pub fn button(
    t: Theme,
    id: impl Into<ElementId>,
    variant: ButtonVariant,
    size: ControlSize,
    label: impl IntoElement,
) -> Stateful<Div> {
    button_state(t, id, variant, size, false, label)
}

/// 支持禁用态的语义按钮（禁用时切为高对比 `t.hover` 底 + `t.tertiary` 字且无悬停反馈）。
#[allow(dead_code)]
pub fn button_state(
    t: Theme,
    id: impl Into<ElementId>,
    variant: ButtonVariant,
    size: ControlSize,
    disabled: bool,
    label: impl IntoElement,
) -> Stateful<Div> {
    let base = row_gap()
        .id(id)
        .justify_center()
        .h(px(size.height()))
        .px_3()
        .rounded(px(RADIUS_CONTROL));
    if disabled {
        return base
            .cursor_default()
            .bg(t.hover)
            .text_color(t.tertiary)
            .border_1()
            .border_color(t.border)
            .child(label);
    }
    let base = base.cursor_pointer();
    match variant {
        ButtonVariant::Primary => {
            let hover_bg = mix_color(t.accent, t.text, 0.12);
            base.bg(t.accent)
                .text_color(t.on_primary)
                .border_1()
                .border_color(t.accent)
                .child(super::motion::Hover(hover_bg, Some(hover_bg)))
                .child(label)
        }
        ButtonVariant::Secondary => base
            .bg(t.panel)
            .text_color(t.text)
            .border_1()
            .border_color(t.border)
            .child(super::motion::Hover(t.hover, Some(t.accent)))
            .child(label),
        ButtonVariant::Ghost => base
            .text_color(t.text)
            .child(super::motion::Hover(t.hover, None))
            .child(label),
        ButtonVariant::Danger => {
            let tint = Rgba {
                a: 0.12,
                ..t.danger
            };
            base.bg(t.panel)
                .text_color(t.danger)
                .border_1()
                .border_color(t.border)
                .child(super::motion::Hover(tint, Some(t.danger)))
                .child(label)
        }
    }
}

/// 紧凑切换/筛选按钮（承接工具页中的选中态按钮语义）。
pub fn toggle_button(
    t: Theme,
    id: impl Into<ElementId>,
    label: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    row_gap()
        .id(id)
        .justify_center()
        .h(px(CONTROL_COMPACT_H))
        .px_2()
        .rounded(px(RADIUS_CONTROL))
        .cursor_pointer()
        .border_1()
        .text_color(t.text)
        .border_color(if selected { t.accent } else { t.border })
        .bg(if selected { t.hover } else { t.panel })
        .child(super::motion::Hover(t.hover, Some(t.accent)))
        .child(label)
}

/// 方形图标按钮（无边框透明底，悬停浮现 `t.hover`）。
pub fn icon_button(
    t: Theme,
    id: impl Into<ElementId>,
    size: ControlSize,
    icon: impl IntoElement,
) -> Stateful<Div> {
    icon_base(id, size)
        .child(super::motion::Hover(t.hover, None))
        .child(icon)
}

/// 自定义图标沿用按钮的悬停底色过渡。
pub fn icon_button_with_hover(
    id: impl Into<ElementId>,
    size: ControlSize,
    icon: impl IntoElement,
    background: Rgba,
    foreground: Rgba,
) -> Stateful<Div> {
    icon_base(id, size)
        .hover(move |s| s.text_color(foreground))
        .child(super::motion::Hover(background, None))
        .child(icon)
}

pub(crate) fn icon_base(id: impl Into<ElementId>, size: ControlSize) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .size(px(size.height()))
        .rounded(px(RADIUS_CONTROL))
        .cursor_pointer()
}
