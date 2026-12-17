//! WebView 只传物理像素几何与样式。绘制顺序和裁剪范围由同一张 GPUI 画布维护。
pub use crate::icons::control_icon;
use crate::icons::ICONS;
use gpui::{
    canvas, fill, point, prelude::*, px, rgba, size, AnyElement, Bounds, ContentMask, FontStyle,
    FontWeight, Pixels, TextAlign,
};
use krosna_lib::workspace_surface::Region;
pub(crate) fn bounds([x, y, w, h]: [i32; 4], scale: f32) -> Bounds<Pixels> {
    let logical = |n: i32| px(n as f32 / scale);
    Bounds::new(point(logical(x), logical(y)), size(logical(w), logical(h)))
}

pub fn render(region: &Region, scale: f32, file_hover: Option<(u32, u16)>) -> AnyElement {
    let items = region.items.clone();
    let widgets = region.widgets.clone();
    let mut lists = region.lists.clone();
    for list in &mut lists {
        if let Some(input) = list.input.as_ref().filter(|_| list.row_height == 24) {
            list.hovered = file_hover
                .filter(|(route, _)| *route == input.route)
                .map(|(_, i)| i);
        }
    }
    canvas(
        |_, _, _| (),
        move |viewport, _, window, cx| {
            if !scale.is_finite() || scale <= 0. {
                return;
            }
            for item in items {
                let rect = bounds(item.rect, scale);
                let clip = bounds(item.clip, scale).intersect(&viewport);
                let visible = rect.intersect(&clip);
                if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                    continue;
                }
                let radius = px(item.radius.max(0) as f32 / scale)
                    .min(rect.size.width * 0.5)
                    .min(rect.size.height * 0.5);
                let color = rgba(item.color);
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    if !item.icon.is_empty() {
                        if let Some(icon) = ICONS.with(|cache| {
                            cache.borrow_mut().load(
                                &item.icon,
                                item.rect[2] as u32,
                                item.rect[3] as u32,
                                item.color,
                            )
                        }) {
                            let _ = window.paint_image(rect, rect, radius.into(), icon, 0, false);
                        }
                    } else if item.text.is_empty() {
                        window.paint_quad(fill(rect, color).corner_radii(radius));
                    } else {
                        // shape_line 只能接收单行。坐标始终使用原始左端，裁剪不改变字形起点。
                        let label = item.text.replace(['\r', '\n'], " ");
                        let mut run = window.text_style().to_run(label.len());
                        run.font = gpui::font("Segoe UI");
                        run.font.weight = FontWeight(item.weight.clamp(1, 1000) as f32);
                        if item.italic {
                            run.font.style = FontStyle::Italic;
                        }
                        run.color = color.into();
                        let line = window.text_system().shape_line(
                            label.into(),
                            px(item.font.clamp(1, 512) as f32 / scale),
                            &[run],
                            None,
                        );
                        let _ = line.paint(
                            rect.origin,
                            rect.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                });
            }
            for widget in &widgets {
                crate::sidebar::git::paint_widget(widget, scale, viewport, window, cx);
            }
            for list in &lists {
                crate::sidebar::paint(list, scale, viewport, window, cx);
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_pixels_and_clip() {
        let rect = bounds([-5, 10, 100, 25], 1.25);
        let visible = rect.intersect(&bounds([0, 15, 500, 100], 1.25));
        assert_eq!(visible.origin, point(px(0.), px(12.)));
        assert_eq!(visible.size, size(px(76.), px(16.)));
    }
}
