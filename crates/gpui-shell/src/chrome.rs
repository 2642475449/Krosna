use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, AnyElement, Bounds, FontWeight,
    PathBuilder,
};
use krosna_lib::workspace_surface::{ChromeFrame, ChromeTheme, Controls, Pet, Section};
use tauri::{Emitter, EventTarget};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Minimize,
    Maximize,
    Restore,
    Close,
    Rail(Section),
    Pet,
}

#[derive(Debug)]
pub struct Tile<'a> {
    part: Part,
    pub rect: [i32; 4],
    controls: &'a Controls,
}

// 两扇原生子窗口共用同一布局。按边界取整，避免 125% / 150% 时留下鼠标穿透缝。
pub fn layout(frame: &ChromeFrame) -> Vec<Tile<'_>> {
    let Some(controls) = &frame.controls else {
        return Vec::new();
    };
    let mut tiles = Vec::with_capacity(7);
    let edge = |v: i32| (v * controls.scale_milli as i32 + 500) / 1000;
    let mut place = |part, left, top, right, bottom| {
        tiles.push(Tile {
            part,
            rect: [left, top, right - left, bottom - top],
            controls,
        });
    };
    if let Some(maximized) = controls.maximized {
        let toggle = if maximized {
            Part::Restore
        } else {
            Part::Maximize
        };
        for (i, part) in [Part::Close, toggle, Part::Minimize]
            .into_iter()
            .enumerate()
        {
            let x = i as i32 * 40;
            place(
                part,
                frame.width - edge(x + 40),
                0,
                frame.width - edge(x),
                edge(40),
            );
        }
    }
    if controls.rail.is_some() {
        for (i, section) in [Section::Sessions, Section::Project, Section::Git]
            .into_iter()
            .enumerate()
        {
            let y = 48 + i as i32 * 46;
            place(
                Part::Rail(section),
                edge(4),
                edge(y),
                edge(44),
                edge(y + 40),
            );
        }
    }
    if controls.pet.is_some() {
        place(
            Part::Pet,
            frame.width - edge(32),
            frame.height - edge(24),
            frame.width - edge(12),
            frame.height - edge(4),
        );
    }
    tiles
}

fn action_name(part: Part) -> &'static str {
    match part {
        Part::Minimize => "minimize",
        Part::Maximize | Part::Restore => "maximize",
        Part::Close => "close",
        Part::Rail(Section::Sessions) => "sessions",
        Part::Rail(Section::Project) => "project",
        Part::Rail(Section::Git) => "git",
        Part::Pet => "pet",
    }
}

fn notify(parent: &tauri::Window, part: Part, phase: &'static str) {
    let payload =
        std::collections::BTreeMap::from([("action", action_name(part)), ("phase", phase)]);
    if let Err(error) = parent.emit_to(
        EventTarget::webview_window(parent.label()),
        "gpui-control",
        payload,
    ) {
        eprintln!("GPUI workspace action: {error}");
    }
}

fn activate(parent: &tauri::Window, part: Part) {
    if cfg!(debug_assertions) {
        eprintln!("GPUI_ACTION {} {}", parent.label(), action_name(part));
    }
    if matches!(part, Part::Rail(_) | Part::Pet) {
        notify(parent, part, "click");
        return;
    }
    let parent = parent.clone();
    // Tauri 在自己的事件循环中检查窗口状态，close 仍会触发 CloseRequested。
    tauri::async_runtime::spawn_blocking(move || {
        let result = match part {
            Part::Minimize => parent.minimize(),
            Part::Maximize | Part::Restore => parent.is_maximized().and_then(|maximized| {
                if maximized {
                    parent.unmaximize()
                } else {
                    parent.maximize()
                }
            }),
            Part::Close => parent.close(),
            _ => return,
        };
        if let Err(error) = result {
            eprintln!("GPUI {}: {error}", action_name(part));
        }
    });
}

pub fn render(
    tile: &Tile,
    scale: f32,
    parent: &tauri::Window,
    hovered: bool,
    interactive: bool,
) -> AnyElement {
    let [x, y, w, h] = tile.rect.map(|v| px(v as f32 / scale));
    let part = tile.part;
    let theme = tile.controls.theme;
    let parent = parent.clone();
    let hover_parent = parent.clone();
    let zoom = tile.controls.scale_milli as f32 / (1000. * scale);
    let base = div()
        .absolute()
        .left(x)
        .top(y)
        .w(w)
        .h(h)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(theme.app))
        .id((action_name(part), usize::from(interactive)))
        .when(interactive, |el| {
            el.on_click(move |_, _, _| activate(&parent, part))
        })
        .when(
            interactive && matches!(part, Part::Rail(_) | Part::Pet),
            |el| {
                el.cursor_pointer().on_hover(move |inside, _, _| {
                    notify(&hover_parent, part, if *inside { "enter" } else { "leave" });
                })
            },
        );
    match part {
        Part::Pet => base
            .children(tile.controls.pet.as_ref().map(|p| pet_icon(p, scale)))
            .into_any_element(),
        Part::Rail(section) => {
            let active = tile
                .controls
                .rail
                .as_ref()
                .is_some_and(|r| r.active == section);
            let changes = tile.controls.rail.as_ref().map_or(0, |r| r.changes);
            let button = div()
                .id(("nav", section as usize))
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6. * zoom))
                .border_1()
                .border_color(gpui::transparent_black())
                .text_color(rgb(theme.secondary))
                .when(active, |el| {
                    el.bg(rgb(theme.active))
                        .text_color(rgb(theme.accent))
                        .border_color(rgb(mix(theme.accent, theme.border, 14)))
                })
                .when(hovered && !active, |el| {
                    el.hover(move |s| {
                        s.bg(rgb(mix(theme.hover, theme.app, 72)))
                            .text_color(rgb(theme.text))
                            .border_color(rgb(mix(theme.side_border, theme.app, 68)))
                    })
                })
                .child(rail_icon(section, theme, zoom, scale));
            base.child(button)
                .when(section == Section::Git && changes > 0, |el| {
                    el.child(badge(changes, theme, zoom))
                })
                .into_any_element()
        }
        _ => {
            let close = part == Part::Close;
            let hover = if close {
                theme.close_hover
            } else {
                theme.hover
            };
            let fg = if close { theme.close_text } else { theme.text };
            let pressed = if close { theme.close_pressed } else { hover };
            base.bg(rgb(theme.header))
                .text_color(rgb(theme.secondary))
                .when(hovered, |el| {
                    el.hover(move |s| s.bg(rgb(hover)).text_color(rgb(fg)))
                })
                .active(move |s| s.bg(rgb(pressed)).text_color(rgb(fg)))
                .child(window_icon(part, zoom))
                .into_any_element()
        }
    }
}

fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        ((((a >> shift) & 255) * percent + ((b >> shift) & 255) * (100 - percent) + 50) / 100)
            << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn badge(count: u8, theme: ChromeTheme, zoom: f32) -> AnyElement {
    let label = if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    };
    div()
        .absolute()
        .bottom_0()
        .right_0()
        .min_w(px(20. * zoom))
        .h(px(20. * zoom))
        .px(px(4. * zoom))
        .rounded_full()
        .border(px(2. * zoom))
        .border_color(rgb(theme.card))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(theme.accent))
        .text_color(rgb(theme.on_accent))
        .text_size(px(10. * zoom))
        .line_height(px(10. * zoom))
        .font_family("Segoe UI")
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
        .into_any_element()
}

fn rail_icon(section: Section, theme: ChromeTheme, zoom: f32, scale: f32) -> AnyElement {
    let artwork = match section {
        Section::Sessions => r#"<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="m7 9 3 3-3 3M13 15h4"/>"#.into(),
        Section::Project => format!(r##"<path d="M3.5 17.5V6.8A1.8 1.8 0 0 1 5.3 5H10l2 2h6.7a1.8 1.8 0 0 1 1.8 1.8v8.7"/><path fill="#{:06x}" d="M3.5 9.5h17v7.7a1.8 1.8 0 0 1-1.8 1.8H5.3a1.8 1.8 0 0 1-1.8-1.8Z"/>"##, theme.card),
        Section::Git => r#"<path d="M7 8v8M17 8v1.5c0 3-10 2-10 5"/><circle cx="7" cy="5.5" r="2.5"/><circle cx="7" cy="18.5" r="2.5"/><circle cx="17" cy="5.5" r="2.5"/>"#.into(),
    };
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{artwork}</svg>"#
    );
    canvas(
        |_, _, _| (),
        move |rect, _, window, _| {
            let color: u32 = window.text_style().color.to_rgb().into();
            let side = (f32::from(rect.size.width) * scale).round() as u32;
            if let Some(icon) = crate::scene::control_icon(&svg, side, color) {
                let _ = window.paint_image(rect, rect, px(0.).into(), icon, 0, false);
            }
        },
    )
    .size(px(22. * zoom))
    .into_any_element()
}

fn pet_icon(pet: &Pet, scale: f32) -> AnyElement {
    let pet = pet.clone();
    canvas(
        |_, _, _| (),
        move |rect, _, window, _| {
            let columns = pet.rows.first().map_or(0, String::len);
            let rows = pet.rows.len();
            if rows == 0 || columns == 0 {
                return;
            }
            let dot =
                f32::from(rect.size.width.min(rect.size.height)) * 0.9 / columns.max(rows) as f32;
            let coord = |index: usize, span: usize| {
                px((((index as f32 - span as f32 / 2.) * dot) * scale).round() / scale)
            };
            let alpha = if pet.visible { 95 } else { 48 };
            for (y, row) in pet.rows.iter().enumerate() {
                for (x, pixel) in row.chars().enumerate() {
                    if pixel == '.' {
                        continue;
                    }
                    let Some(color) = pet.palette.get(&pixel) else {
                        continue;
                    };
                    let left = coord(x, columns);
                    let top = coord(y, rows);
                    let origin = rect.center() + point(left, top);
                    let extent = size(coord(x + 1, columns) - left, coord(y + 1, rows) - top);
                    if extent.width > px(0.) && extent.height > px(0.) {
                        window.paint_quad(fill(
                            Bounds::new(origin, extent),
                            rgb(*color).opacity(alpha as f32 / 100.),
                        ));
                    }
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

fn window_icon(part: Part, zoom: f32) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let mut path = PathBuilder::stroke(px(zoom));
            let origin = bounds.center();
            let p = |x, y| point(origin.x + px(x * zoom), origin.y + px((y + 3.0) * zoom));
            let mut line = |points: &[(f32, f32)]| {
                path.move_to(p(points[0].0, points[0].1));
                for &(x, y) in &points[1..] {
                    path.line_to(p(x, y));
                }
            };
            match part {
                Part::Minimize => line(&[(-5., 0.), (5., 0.)]),
                Part::Close => {
                    line(&[(-4.5, -4.5), (4.5, 4.5)]);
                    line(&[(-4.5, 4.5), (4.5, -4.5)]);
                }
                Part::Maximize => line(&[
                    (-4.5, -4.5),
                    (4.5, -4.5),
                    (4.5, 4.5),
                    (-4.5, 4.5),
                    (-4.5, -4.5),
                ]),
                Part::Restore => {
                    line(&[
                        (-4.5, -2.5),
                        (2.5, -2.5),
                        (2.5, 4.5),
                        (-4.5, 4.5),
                        (-4.5, -2.5),
                    ]);
                    line(&[
                        (-2.5, -2.5),
                        (-2.5, -4.5),
                        (4.5, -4.5),
                        (4.5, 2.5),
                        (2.5, 2.5),
                    ]);
                }
                _ => return,
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use krosna_lib::workspace_surface::Rail;

    fn frame(scale_milli: u32) -> ChromeFrame {
        ChromeFrame {
            width: 1601,
            height: 901,
            controls: Some(Controls {
                scale_milli,
                maximized: Some(false),
                rail: Some(Rail {
                    active: Section::Project,
                    changes: 100,
                }),
                pet: Some(Pet {
                    visible: true,
                    rows: vec!["a".into()],
                    palette: [('a', 0x123456)].into(),
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn controls_share_pixel_edges_at_fractional_scale() {
        for scale in [1000, 1125, 1250, 1333, 1500, 1750, 2000] {
            let frame = frame(scale);
            let controls = layout(&frame);
            assert_eq!(controls.len(), 7);
            let [right, toggle, left] = [controls[0].rect, controls[1].rect, controls[2].rect];
            assert_eq!(right[0] + right[2], frame.width);
            assert_eq!(toggle[0] + toggle[2], right[0]);
            assert_eq!(left[0] + left[2], toggle[0]);
            assert!(controls.iter().all(|tile| {
                let [x, y, w, h] = tile.rect;
                x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= frame.width && y + h <= frame.height
            }));
        }
    }

    #[test]
    fn navigation_and_status_match_the_workspace_anchors() {
        let screen = frame(1250);
        let controls = layout(&screen);
        assert_eq!(controls[3].rect, [5, 60, 50, 50]);
        assert_eq!(controls[4].rect, [5, 118, 50, 50]);
        assert_eq!(controls[5].rect, [5, 175, 50, 50]);
        assert_eq!(controls[6].rect, [1561, 871, 25, 25]);
        assert_eq!(
            controls
                .iter()
                .map(|c| action_name(c.part))
                .collect::<Vec<_>>(),
            ["close", "maximize", "minimize", "sessions", "project", "git", "pet"]
        );
    }

    #[test]
    fn focus_or_popups_only_release_the_requested_hit_areas() {
        let mut screen = frame(1000);
        if let Some(controls) = screen.controls.as_mut() {
            controls.maximized = Some(true);
            controls.rail = None;
        }
        assert_eq!(layout(&screen).len(), 4);
        assert_eq!(layout(&screen)[1].part, Part::Restore);
        screen.controls = None;
        assert!(layout(&screen).is_empty());
    }
}
