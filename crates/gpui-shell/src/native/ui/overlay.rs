use super::{
    primitives::{col, row_gap},
    tokens::{BACKDROP_ALPHA, MENU_ITEM_H, RADIUS_DIALOG, RADIUS_OVERLAY},
};
use crate::style::Theme;
use gpui::{div, prelude::*, px, Div, ElementId, Stateful};

/// 模态框半透明深色遮罩（统一基于黑色 `0.45` 不透明度，避免暗色主题下泛白）。
pub fn modal_backdrop() -> Div {
    let mut mask = gpui::black();
    mask.a = BACKDROP_ALPHA;
    div().absolute().inset_0().bg(mask).occlude()
}

/// 弹出菜单/下拉面板用的透明点击穿透拦截层。
pub fn dismiss_backdrop() -> Div {
    div().absolute().inset_0().occlude()
}

/// 标准模态框外壳（`14px` 圆角 + `1px` `card_border` + `shadow_lg` + `.occlude()`）。
pub fn modal_shell(t: Theme, width: f32) -> Div {
    div()
        .absolute()
        .w(px(width))
        .rounded(px(RADIUS_DIALOG))
        .shadow_lg()
        .bg(t.panel)
        .text_color(t.text)
        .border_1()
        .border_color(t.card_border)
        .occlude()
}

/// 模态框顶栏：内置 `RADIUS_DIALOG - 1px` 上圆角，避免 GPUI 矩形裁切导致子背景顶破外框圆角。
#[allow(dead_code)]
pub fn modal_header(t: Theme) -> Div {
    row_gap()
        .px_5()
        .border_b_1()
        .border_color(t.card_border)
        .rounded_t(px(RADIUS_DIALOG - 1.))
}

/// 模态框底栏：内置 `t.app` 底色、顶部分割线与 `RADIUS_DIALOG - 1px` 下圆角，防止灰底露出直角。
pub fn modal_footer(t: Theme) -> Div {
    row_gap()
        .bg(t.app)
        .px_5()
        .h(px(56.))
        .border_t_1()
        .border_color(t.card_border)
        .rounded_b(px(RADIUS_DIALOG - 1.))
}

/// 常规浮层容器（`8px` 圆角 + `1px` `card_border` + `shadow_lg` + `.occlude()`）。
pub fn popup_surface(t: Theme) -> Div {
    col()
        .absolute()
        .rounded(px(RADIUS_OVERLAY))
        .shadow_lg()
        .bg(t.panel)
        .text_color(t.text)
        .border_1()
        .border_color(t.card_border)
        .occlude()
        .overflow_hidden()
        .on_children_prepainted(|_, window, cx| {
            crate::editor::overlays::record(window, cx);
        })
}

/// 可滚动弹出菜单外壳（`8px` 圆角 + `py_1` 贴边连续行布局 + `overflow_y_scroll`）。
pub fn popup_menu(t: Theme, id: impl Into<ElementId>, width: f32, max_h: f32) -> Stateful<Div> {
    popup_surface(t)
        .id(id)
        .w(px(width))
        .max_h(px(max_h))
        .py_1()
        .overflow_y_scroll()
}

/// 标准弹出菜单行（`31px` 高 + 贴边连续行 + `t.hover` 悬停底色）。
pub fn menu_item(t: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    menu_item_with_disabled(t, id, false)
}

pub fn menu_item_with_disabled(
    t: Theme,
    id: impl Into<ElementId>,
    disabled: bool,
) -> Stateful<Div> {
    let item = row_gap().id(id).w_full().h(px(MENU_ITEM_H)).px_3();
    if disabled {
        item.opacity(0.5)
    } else {
        item.cursor_pointer()
            .child(super::motion::Hover(t.hover))
    }
}

/// 危险操作弹出菜单行（`t.danger` 前景 + 淡红悬停底色）。
pub fn danger_menu_item(t: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
    let tint = gpui::Rgba {
        a: 0.10,
        ..t.danger
    };
    row_gap()
        .id(id)
        .w_full()
        .h(px(MENU_ITEM_H))
        .px_3()
        .cursor_pointer()
        .text_color(t.danger)
        .child(super::motion::Hover(tint))
}

/// 确认状态、默认动作和取消后的焦点由调用方持有。
pub fn confirm_content(
    t: Theme,
    width: f32,
    height: f32,
    title: String,
    detail: Option<String>,
    error: Option<String>,
    close: impl IntoElement,
    footer: Div,
) -> Div {
    modal_shell(t, width)
        .flex()
        .flex_col()
        .max_h(px((height - 32.).max(120.)))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            col()
                .id("confirm-content")
                .min_h_0()
                .overflow_y_scroll()
                .px_5()
                .pt_4()
                .pb_5()
                .gap_2()
                .child(
                    super::row()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(super::tokens::TEXT_TITLE))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text)
                                .child(title),
                        )
                        .child(close),
                )
                .when_some(detail.filter(|s| !s.is_empty()), |d, text| {
                    d.child(
                        div()
                            .min_w_0()
                            .text_size(px(super::tokens::TEXT_BODY))
                            .line_height(px(20.))
                            .text_color(t.muted)
                            .child(text),
                    )
                })
                .when_some(error, |d, message| d.child(super::form_error(t, message))),
        )
        .child(footer.flex_shrink_0())
}
