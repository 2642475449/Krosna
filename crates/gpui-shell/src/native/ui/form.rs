use super::{
    primitives::{col, row, row_gap, subheading},
    tokens::{CONTROL_COMPACT_H, RADIUS_CONTROL, RADIUS_OVERLAY, RADIUS_SEGMENT, TEXT_LABEL},
};
use crate::style::Theme;
use gpui::{div, prelude::*, px, Div, ElementId, IntoElement, Stateful};

/// 由外层标签行统一响应点击。
pub fn checkbox(t: Theme, checked: bool) -> Div {
    row()
        .justify_center()
        .size(px(16.))
        .rounded(px(RADIUS_SEGMENT))
        .border_1()
        .border_color(if checked { t.accent } else { t.muted })
        .bg(if checked { t.accent } else { t.panel })
        .text_color(t.on_primary)
        .when(checked, |d| d.child(crate::shell::symbol("check", 11.)))
}

/// 44×22px 全圆角原生开关（开启态主色轨道 + 反差色圆钮）。
pub fn toggle(t: Theme, id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
    row()
        .id(id)
        .w(px(44.))
        .h(px(22.))
        .rounded_full()
        .cursor_pointer()
        .child(super::motion::Switch(t, enabled))
}

/// 分段选择器底槽（`t.app` 轨道 + `3px` 内边距 + `6px` 圆角）。
pub fn segmented_strip(t: Theme) -> Div {
    row()
        .gap_0()
        .p(px(3.))
        .rounded(px(RADIUS_CONTROL))
        .bg(t.app)
}

/// 分段选择器单个选项空容器（供需前置图标或附加角标的场景组合）。
pub fn segment_base(t: Theme, id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    row()
        .id(id)
        .gap(px(5.))
        .px_2()
        .h(px(25.))
        .rounded(px(RADIUS_SEGMENT))
        .cursor_pointer()
        .text_color(t.muted)
        .hover(move |s| s.text_color(t.text))
        .when(selected, |d| d.bg(t.panel).text_color(t.text).shadow_sm())
}

/// 分段选择器单个选项（选中态以 `t.panel` + `shadow_sm` 抬升）。
pub fn segment(
    t: Theme,
    id: impl Into<ElementId>,
    name: String,
    selected: bool,
) -> Stateful<Div> {
    segment_base(t, id, selected).gap_2().child(name)
}

/// 设置页分区块（顶部 `1px` `card_border` 分割线 + `14px` 标题）。
pub fn section_block(t: Theme, title: String) -> Div {
    section_with_header(t, subheading(title))
}

/// 标题可组合模式标记。窄窗优先保留右侧操作区。
pub fn section_with_action(t: Theme, title: Div, action: impl IntoElement) -> Div {
    section_with_header(
        t,
        row_gap()
            .min_w_0()
            .child(title.flex_1().min_w_0().truncate())
            .child(row().child(action)),
    )
}

fn section_with_header(t: Theme, header: impl IntoElement) -> Div {
    col()
        .flex_none()
        .gap_4()
        .border_t_1()
        .border_color(t.card_border)
        .pt_5()
        .child(header)
}

/// 设置项标准左右行（左侧标题与可选 12px 次级说明，右侧控件）。
pub fn setting_row(t: Theme, title: String, desc: String, control: impl IntoElement) -> Div {
    row()
        .gap_5()
        .justify_between()
        .child(
            col()
                .flex_1()
                .gap_1()
                .child(title)
                .when(!desc.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(TEXT_LABEL))
                            .text_color(t.muted)
                            .child(desc),
                    )
                }),
        )
        .child(control)
}

/// 下拉选择器触发器外框（打开态高亮 `t.accent` 边框）。
pub fn select_trigger_box(t: Theme, open: bool) -> Div {
    col()
        .relative()
        .flex_none()
        .min_w(px(150.))
        .border_1()
        .rounded(px(RADIUS_CONTROL))
        .border_color(if open { t.accent } else { t.border })
}

pub fn select_arrow(open: bool, side: f32) -> impl IntoElement {
    crate::shell::symbol(if open { "up" } else { "down" }, side)
}

/// 下拉选择器触发行（`30px` 高，左右分散对齐）。
pub fn select_trigger<T: 'static>(
    id: impl Into<ElementId>,
    open: bool,
    cx: &gpui::Context<T>,
    set_open: impl Fn(&mut T, bool) + 'static,
) -> Stateful<Div> {
    row_gap()
        .id(id)
        .h(px(CONTROL_COMPACT_H))
        .px_3()
        .justify_between()
        .cursor_pointer()
        // 列表的外部按下监听先于触发器执行。按这一帧的展开状态切换，避免松开时重新打开。
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                set_open(this, !open);
                cx.stop_propagation();
                cx.notify();
            }),
        )
}

/// 连续行只保留外轮廓圆角。按实际显示顺序查询，分组边界返回 None。
pub trait JoinRows {
    fn join_rows(
        self,
        group: &'static str,
        index: usize,
        background: impl Fn(usize) -> Option<gpui::Rgba>,
        hover: gpui::Rgba,
    ) -> Self;
}

impl JoinRows for Stateful<Div> {
    fn join_rows(
        self,
        group: &'static str,
        index: usize,
        background: impl Fn(usize) -> Option<gpui::Rgba>,
        hover: gpui::Rgba,
    ) -> Self {
        join_items(self, gpui::Axis::Vertical, group, index, background, hover)
    }
}

pub fn join_items(
    mut item: Stateful<Div>,
    axis: gpui::Axis,
    group: &'static str,
    index: usize,
    background: impl Fn(usize) -> Option<gpui::Rgba>,
    hover: gpui::Rgba,
) -> Stateful<Div> {
    use gpui::Axis::{Horizontal, Vertical};
    let highlighted = background(index).is_some();
    item = item.group(group).rounded(px(RADIUS_CONTROL));
    for (before, neighbor) in [(true, index.checked_sub(1)), (false, index.checked_add(1))] {
        let Some(color) = neighbor.and_then(&background) else {
            continue;
        };
        if highlighted {
            item = match (axis, before) {
                (Vertical, true) => item.rounded_t(px(0.)),
                (Vertical, false) => item.rounded_b(px(0.)),
                (Horizontal, true) => item.rounded_l(px(0.)),
                (Horizontal, false) => item.rounded_r(px(0.)),
            };
            continue;
        }
        // 仅悬停时填平内侧圆角。每半边沿用所在项的底色，不扩大点击区域。
        for (offset, fill) in [(-RADIUS_CONTROL, color), (0., hover)] {
            for end in [false, true] {
                let corner = div().absolute().size(px(RADIUS_CONTROL));
                let corner = match axis {
                    Vertical => corner
                        .when(before, |d| d.top(px(offset)))
                        .when(!before, |d| d.bottom(px(offset)))
                        .when(end, |d| d.right_0())
                        .when(!end, |d| d.left_0()),
                    Horizontal => corner
                        .when(before, |d| d.left(px(offset)))
                        .when(!before, |d| d.right(px(offset)))
                        .when(end, |d| d.bottom_0())
                        .when(!end, |d| d.top_0()),
                };
                item = item.relative().child(corner.group_hover(group, move |s| s.bg(fill)));
            }
        }
    }
    item
}

#[test]
fn adjacent_selections_keep_only_outer_corners() {
    let color = gpui::rgb(0);
    let background = |i| matches!(i, 0..=2 | 4).then_some(color);
    for (i, top, bottom) in [
        (0, RADIUS_CONTROL, 0.),
        (1, 0., 0.),
        (2, 0., RADIUS_CONTROL),
        (3, RADIUS_CONTROL, RADIUS_CONTROL),
        (4, RADIUS_CONTROL, RADIUS_CONTROL),
    ] {
        let mut item = row().id("test").join_rows("row", i, background, color);
        let corners = &item.style().corner_radii;
        assert_eq!(corners.top_left, Some(px(top).into()));
        assert_eq!(corners.top_right, Some(px(top).into()));
        assert_eq!(corners.bottom_left, Some(px(bottom).into()));
        assert_eq!(corners.bottom_right, Some(px(bottom).into()));
    }
}

/// 列表行（支持选中态 `t.active` 与悬停态 `t.hover`）。
#[allow(dead_code)]
pub fn list_row(t: Theme, id: impl Into<ElementId>, active: bool, height: f32) -> Stateful<Div> {
    row_gap()
        .id(id)
        .h(px(height))
        .px_3()
        .rounded(px(RADIUS_CONTROL))
        .cursor_pointer()
        .when(active, |d| d.bg(t.active))
        .hover(move |d| d.bg(if active { t.active } else { t.hover }))
}

/// 内联下拉选项列表容器（带 `shadow_lg`、`1px` `card_border` 与 `.occlude()`，采用 `py_1` 贴边连续行布局）。
pub fn select_dropdown(t: Theme, id: impl Into<ElementId>, max_h: f32) -> Stateful<Div> {
    col()
        .id(id)
        .max_h(px(max_h))
        .overflow_y_scroll()
        .occlude()
        .min_w(px(150.))
        .py_1()
        .border_1()
        .border_color(t.card_border)
        .rounded(px(RADIUS_OVERLAY))
        .bg(t.panel)
        .text_color(t.text)
        .shadow_lg()
}

pub enum FieldSize {
    Label,
    Body,
}

pub fn field_label(t: Theme, text: String, size: FieldSize) -> Div {
    let size = match size {
        FieldSize::Label => TEXT_LABEL,
        FieldSize::Body => super::tokens::TEXT_BODY,
    };
    div()
        .min_w_0()
        .text_size(px(size))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(t.muted)
        .child(text)
}

pub(super) fn error_background(t: Theme) -> gpui::Rgba {
    super::mix_color(t.panel, t.danger, 0.10)
}

pub fn form_error(t: Theme, message: String) -> Div {
    div()
        .min_w_0()
        .px_3()
        .py_2()
        .rounded(px(RADIUS_OVERLAY))
        .bg(error_background(t))
        .border_1()
        .border_color(gpui::Rgba {
            a: 0.40,
            ..t.danger
        })
        .text_size(px(TEXT_LABEL))
        .text_color(t.text)
        .whitespace_normal()
        .child(message)
}
