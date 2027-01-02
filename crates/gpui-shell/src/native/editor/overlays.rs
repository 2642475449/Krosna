use super::{place, Bounds, Workbench};
use crate::layout::Rect;
use gpui::{canvas, prelude::*, App, Window};
use std::sync::Arc;

/// 工作台客户区的物理像素坐标，依次为左、上、右、下。只在当前窗口内共享。
pub(crate) type Regions = Arc<[[i32; 4]]>;

pub(crate) fn record(window: &Window, cx: &App) {
    let Some(Some(root)) = window.root::<Workbench>() else {
        return;
    };
    let b = window.content_mask().bounds;
    if b.size.width <= gpui::px(0.) || b.size.height <= gpui::px(0.) {
        return;
    }
    root.read(cx)
        .editors
        .pending
        .borrow_mut()
        .push(physical_bounds(b, window.scale_factor()));
}

fn physical_bounds(b: gpui::Bounds<gpui::Pixels>, scale: f32) -> [i32; 4] {
    // GPUI 的 overflow 裁剪范围不含公共浮层的 1px 边框，先补回再向外取整。
    let end = b.bottom_right();
    [
        ((f32::from(b.origin.x) - 1.) * scale).floor() as i32,
        ((f32::from(b.origin.y) - 1.) * scale).floor() as i32,
        ((f32::from(end.x) + 1.) * scale).ceil() as i32,
        ((f32::from(end.y) + 1.) * scale).ceil() as i32,
    ]
}

fn reclip(handle: isize, bounds: Bounds, old: &Regions, new: &Regions) {
    let (x, y, width, height, visible) = bounds;
    let intersects = |r: &&[i32; 4]| r[0] < x + width && r[1] < y + height && r[2] > x && r[3] > y;
    if visible
        && old
            .iter()
            .filter(intersects)
            .ne(new.iter().filter(intersects))
    {
        place(handle, bounds, new);
    }
}

/// 在所有浮层完成预绘制后，一次应用本帧的区域。空集合会清除上一帧的裁剪。
/// 这里只更新原生子窗口，不能通知 GPUI 重绘，否则每帧都会触发下一帧。
pub(crate) fn finish_frame(diff: Option<Rect>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let Some(Some(root)) = window.root::<Workbench>() else {
                return;
            };
            let editors = &root.read(cx).editors;
            let mut pending = editors.pending.borrow_mut();
            let changed = pending.as_slice() != editors.regions.as_ref();
            let next = changed.then(|| Regions::from(pending.as_slice()));
            pending.clear();
            drop(pending);
            if next.is_none() && diff.is_none() {
                return;
            }
            root.update(cx, |this, _| {
                if let Some(next) = next {
                    let editors = &mut this.editors;
                    for ed in editors.open.values() {
                        if let (Some(h), Some(b)) = (ed.hwnd, ed.bounds) {
                            if !ed.closing {
                                reclip(h, b, &editors.regions, &next);
                            }
                        }
                    }
                    for mirror in editors.mirrors.values() {
                        let mut state = mirror.state.lock();
                        state.regions = next.clone();
                        if let Some(h) = state.hwnd {
                            reclip(h, state.bounds, &editors.regions, &next);
                        }
                    }
                    editors.regions = next;
                }
                if let Some(r) = diff {
                    this.place_diff(r, window.scale_factor());
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn child_occlusions(
    menus: &[[i32; 4]],
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Vec<krosna_native_editor::native::Occlusion> {
    menus
        .iter()
        .filter_map(|&[l, t, r, b]| {
            let left = l.max(x);
            let top = t.max(y);
            let right = r.min(x + width);
            let bottom = b.min(y + height);
            (right > left && bottom > top).then_some(krosna_native_editor::native::Occlusion {
                x: left - x,
                y: top - y,
                width: right - left,
                height: bottom - top,
            })
        })
        .collect()
}

#[test]
fn clips_only_intersections_in_each_child_coordinate_system() {
    let menus = [[10, 40, 220, 400], [220, 180, 410, 240]];
    let left = child_occlusions(&menus, 200, 100, 200, 400);
    assert_eq!(left.len(), 2);
    assert_eq!(
        (left[0].x, left[0].y, left[0].width, left[0].height),
        (0, 0, 20, 300)
    );
    let right = child_occlusions(&menus, 400, 100, 200, 400);
    assert_eq!(right.len(), 1);
    assert_eq!(
        (right[0].x, right[0].y, right[0].width, right[0].height),
        (0, 80, 10, 60)
    );
    assert!(child_occlusions(&menus[..1], 400, 100, 200, 400).is_empty());
    assert!(child_occlusions(&[], 200, 100, 400, 400).is_empty());
}

#[test]
fn fractional_scale_covers_border_and_rounds_outward() {
    use gpui::{point, px, size};
    let mask = gpui::Bounds::new(point(px(12.), px(20.)), size(px(100.), px(40.)));
    assert_eq!(physical_bounds(mask, 1.25), [13, 23, 142, 77]);
}
