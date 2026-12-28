use super::{symbol_svg, ui};
use gpui::{div, prelude::*, px, svg, Transformation};
use std::time::Duration;

pub(crate) fn glyph(key: &str, side: f32) -> gpui::Svg {
    svg()
        .data(symbol_svg(key, side, side.round() as u32).as_bytes())
        .size(px(side))
        .flex_none()
}
pub(crate) fn disclosure(open: bool, color: gpui::Rgba) -> impl IntoElement {
    ui::motion::frame(move |w, cx| {
        let p = ui::motion::tween(
            "disclosure",
            w,
            cx,
            if open { 1. } else { 0. },
            Duration::from_millis(150),
        );
        glyph("right", 11.)
            .text_color(color)
            .with_transformation(Transformation::rotate(gpui::radians(
                p * std::f32::consts::FRAC_PI_2,
            )))
    })
}
pub(super) fn rail_icon(key: &'static str, color: gpui::Rgba) -> impl IntoElement {
    ui::motion::frame(move |w, cx| {
        let hovered = w.use_keyed_state("rail-over", cx, |_, _| false);
        let over = *hovered.read(cx);
        let ms = match key {
            "git" => 260,
            "files" => 180,
            "run" => 420,
            _ => 240,
        };
        let p = if key == "sessions" {
            let t = ui::motion::change(w, cx, over, over, 520);
            (t * std::f32::consts::PI).sin().max(0.)
        } else {
            ui::motion::tween(
                "rail",
                w,
                cx,
                if over { 1. } else { 0. },
                Duration::from_millis(ms),
            )
        };
        let icon = if key == "settings" {
            glyph(key, 22.).with_transformation(Transformation::rotate(gpui::radians(
                p * std::f32::consts::FRAC_PI_6,
            )))
        } else {
            // 限定帧数，避免相同姿态产生无限多 SVG 缓存键。
            let svg_data = rail_svg(key, (p * 32.).round() / 32.);
            svg().data(svg_data.as_bytes()).size(px(22.))
        };
        div()
            .absolute()
            .inset_0()
            .id("rail-hover")
            .flex()
            .items_center()
            .justify_center()
            .child(icon.text_color(color))
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |v, cx| {
                    *v = *over;
                    cx.notify()
                })
            })
    })
}

fn rail_svg(key: &str, p: f32) -> String {
    if p == 0. {
        return symbol_svg(key, 22., 22);
    }
    let artwork = match key {
        "sessions" => format!(
            r#"<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="m7 9 3 3-3 3"/><path opacity="{}" d="M13 15h4"/>"#,
            1. - 0.8 * p
        ),
        "git" => format!(
            r#"<path d="M7 8v8"/><circle cx="7" cy="5.5" r="2.5"/><circle cx="7" cy="18.5" r="2.5"/><g transform="rotate({} 7 14.5)"><path d="M17 8v1.5c0 3-10 2-10 5"/><circle cx="17" cy="5.5" r="2.5"/></g>"#,
            14. * p
        ),
        "files" => format!(
            r#"<path d="M3.5 18V6.8A1.8 1.8 0 0 1 5.3 5H10l2 2h6.7a1.8 1.8 0 0 1 1.8 1.8v9"/><path opacity="{p}" d="M6.5 10h11"/><path transform="translate(0 21) skewX({}) scale(1 {}) translate(0 -21)" d="M3.5 9.5h17v9.7a1.8 1.8 0 0 1-1.8 1.8H5.3a1.8 1.8 0 0 1-1.8-1.8Z"/>"#,
            -8. * p,
            1. - 0.22 * p
        ),
        "run" => format!(
            r#"<circle cx="12" cy="12" r="9"/><path transform="translate(12 0) scale({} 1) translate(-12 0)" fill="currentColor" fill-opacity="{p}" d="m10 8 6 4-6 4z"/>"#,
            (p * std::f32::consts::TAU).cos()
        ),
        _ => return symbol_svg(key, 22., 22),
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{artwork}</svg>"#
    )
}

#[test]
fn rail_motion_preserves_rest_and_renders_intermediate_frames() {
    for key in ["sessions", "files", "git", "run", "settings"] {
        assert_eq!(rail_svg(key, 0.), symbol_svg(key, 22., 22));
        for p in [0.25, 0.5, 0.75, 1.] {
            assert!(crate::icons::control_icon(&rail_svg(key, p), 22, 0xffffffff).is_some());
        }
    }
}
