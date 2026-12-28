//! 原生 GPUI 共享 UI 原语与设计系统 Token 边界。
//! 新建原生界面优先通过 `crate::ui::*` 组合控件，避免在各页面私自重复定义基础样式。

pub mod button;
pub mod form;
pub(crate) mod motion;
pub mod overlay;
pub mod primitives;
pub mod surface;
pub mod tokens;
mod toast;
pub(crate) use toast::{Toast, Toasts};

#[allow(unused_imports)]
pub use button::{
    button, button_state, icon_button, icon_button_with_hover, mix_color, toggle_button,
    ButtonVariant, ControlSize,
};
#[allow(unused_imports)]
pub use form::{
    field_label, FieldSize, form_error, checkbox, list_row, section_block, section_with_action, segment, segment_base, segmented_strip, select_arrow,
    select_dropdown, select_trigger, select_trigger_box, setting_row, toggle, JoinRows,
};
#[allow(unused_imports)]
pub use overlay::{
    confirm_content, danger_menu_item, dismiss_backdrop, menu_item, menu_item_with_disabled, modal_backdrop,
    modal_footer, modal_header, modal_shell, popup_menu, popup_surface,
};
#[allow(unused_imports)]
pub use primitives::{col, heading, mono, muted, rect, row, row_gap, subheading};
#[allow(unused_imports)]
pub use surface::{
    card, code_skeleton, count_badge, inline_count_badge, keycap, panel, rail_count_badge,
    session_status_indicator, status_count_badge, tooltip,
};

/// 运行态指示环旋转动画；对齐原版 `global.css`，不受客户端区域动画开关影响停转。
pub(crate) fn rotating_icon(icon: gpui::Svg) -> gpui::Svg {
    icon.with_timed_transformation(
        gpui::TimedTransformation::rotation(std::time::Duration::from_secs(1), Default::default())
            .with_max_fps(30.),
    )
}

pub(crate) fn motion_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut enabled = 1i32;
    // SPI_GETCLIENTAREAANIMATION 写入一个 Win32 BOOL。
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(std::ptr::from_mut(&mut enabled).cast()),
            Default::default(),
        );
    }
    enabled != 0
}

#[cfg(test)]
mod tests {
    use super::{button::ControlSize, tokens::*};

    #[test]
    fn tokens_preserve_design_scale_order() {
        assert!(TEXT_TITLE > TEXT_INPUT);
        assert!(TEXT_INPUT > TEXT_BODY);
        assert!(TEXT_BODY > TEXT_LABEL);
        assert!(TEXT_LABEL > TEXT_MICRO);
        assert!(TEXT_MICRO > TEXT_BADGE);

        assert!(RADIUS_SEGMENT < RADIUS_CONTROL);
        assert!(RADIUS_CONTROL < RADIUS_OVERLAY);
        assert!(RADIUS_OVERLAY < RADIUS_PANEL);
        assert!(RADIUS_PANEL < RADIUS_DIALOG);

        assert_eq!(ControlSize::Regular.height(), CONTROL_H);
        assert_eq!(ControlSize::Compact.height(), CONTROL_COMPACT_H);
        assert_eq!(ControlSize::IconSm.height(), ICON_SM);
    }
}
