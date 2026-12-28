use super::{tween, watch_hover, HOVER};
use crate::ui::{mix_color, tokens::RADIUS_CONTROL};
use gpui::{
    canvas, prelude::*, px, DispatchPhase, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Rgba,
};
use std::{cell::Cell, rc::Rc, time::Duration};

fn pressed_bounds(b: gpui::Bounds<gpui::Pixels>, p: f32) -> gpui::Bounds<gpui::Pixels> {
    let delta = gpui::point(b.size.width * 0.02 * p, b.size.height * 0.02 * p);
    gpui::Bounds::from_corners(b.origin + delta, b.bottom_right() - delta)
}

#[test]
fn button_face_stays_centered_at_all_press_depths() {
    let b = gpui::Bounds::new(gpui::point(px(5.), px(8.)), gpui::size(px(100.), px(30.)));
    for p in [0., 0.5, 1.] {
        let face = pressed_bounds(b, p);
        assert_eq!(face.center(), b.center());
        assert_eq!(face.size.width, px(100. - 4. * p));
    }
}

/// 按压只缩绘底板，标签与命中区始终保留原来的布局和文字栅格。
pub(crate) fn plate(normal: Rgba, hover: Rgba, border: Option<(Rgba, Rgba)>) -> impl IntoElement {
    let inset = if border.is_some() { -1. } else { 0. };
    canvas(
        |b, w, _| w.insert_hitbox(b, HitboxBehavior::Normal),
        move |b, hit, w, cx| {
            let over = watch_hover(hit.clone(), w);
            let h = tween("plate-hover", w, cx, if over { 1. } else { 0. }, HOVER);
            #[cfg(test)]
            super::tests::record(true, h);
            let view = w.current_view();
            let down = w.with_global_id("pressed".into(), |id, w| {
                w.with_element_state(id, |s: Option<Rc<Cell<bool>>>, _| {
                    let s = s.unwrap_or_default();
                    (s.clone(), s)
                })
            });
            let p = tween(
                "press",
                w,
                cx,
                if down.get() && over { 1. } else { 0. },
                Duration::from_millis(100),
            );
            let held = down.clone();
            w.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && hit.is_hovered(w)
                {
                    held.set(true);
                    cx.notify(view);
                }
            });
            let held = down.clone();
            w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && held.replace(false)
                {
                    cx.notify(view);
                }
            });
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && e.pressed_button != Some(MouseButton::Left)
                    && down.replace(false)
                {
                    cx.notify(view);
                }
            });
            let rect = pressed_bounds(b, p);
            let mut quad =
                gpui::fill(rect, mix_color(normal, hover, h)).corner_radii(px(RADIUS_CONTROL));
            if let Some((a, b)) = border {
                quad = quad.border_widths(px(1.)).border_color(mix_color(a, b, h));
            }
            w.paint_quad(quad);
        },
    )
    .absolute()
    .inset(px(inset))
}
