use super::tokens::{TEXT_INPUT, TEXT_LABEL, TEXT_TITLE};
use crate::{
    layout::Rect,
    style::{Theme, CODE},
};
use gpui::{div, prelude::*, px, Div, FontWeight};

/// 横向居中弹性行（不自带隐式间距，避免跨模块意外拉宽）。
pub fn row() -> Div {
    div().flex().items_center().flex_none()
}

/// 带标准 `8px`（`gap_2`）间距的横向居中弹性行。
pub fn row_gap() -> Div {
    row().gap_2()
}

/// 纵向弹性容器（允许在滚动与分屏容器中正确收缩）。
pub fn col() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}

/// 基于 `layout::Rect` 的绝对定位裁切区域。
pub fn rect(r: Rect) -> Div {
    div()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
        .overflow_hidden()
}

/// 15px 半粗体区块/卡片主标题。
pub fn heading(label: String) -> Div {
    div()
        .flex_none()
        .text_size(px(TEXT_TITLE))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

/// 14px 半粗体二级分组标题。
pub fn subheading(label: String) -> Div {
    div()
        .flex_none()
        .text_size(px(TEXT_INPUT))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

/// 12px 次级说明文案。
#[allow(dead_code)]
pub fn muted(t: Theme, text: impl Into<String>) -> Div {
    div()
        .text_size(px(TEXT_LABEL))
        .text_color(t.muted)
        .child(text.into())
}

/// 12px 等宽遥测文本（路径、快捷键、行列号、计数）。
#[allow(dead_code)]
pub fn mono(t: Theme, text: impl Into<String>) -> Div {
    div()
        .font_family(CODE)
        .text_size(px(TEXT_LABEL))
        .text_color(t.muted)
        .child(text.into())
}
