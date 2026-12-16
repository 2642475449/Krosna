//! 列表的绘制和命中使用同一组物理像素边界。宿主不需要文件路径或会话 ID。
use crate::sidebar::row_bounds;
use gpui::{
    canvas, div, prelude::*, AnyElement, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
};
use krosna_lib::workspace_surface::{ChromeFrame, SidebarInput, SidebarList};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tauri::{Emitter, EventTarget};

pub fn regions(frame: &ChromeFrame) -> impl Iterator<Item = &SidebarList> {
    frame
        .regions
        .iter()
        .flat_map(|region| &region.lists)
        .filter(|list| list.input.is_some())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, Default)]
struct Hit {
    route: u32,
    slot: usize,
    part: &'static str,
}

#[derive(Default, Clone, serde::Serialize)]
struct Event {
    phase: &'static str,
    #[serde(flatten)]
    hit: Hit,
    x: i32,
    y: i32,
    ctrl: bool,
    shift: bool,
    double: bool,
    view: u32,
    top: i32,
    serial: u32,
}

fn contains([x, y, w, h]: [i32; 4], [px, py]: [i32; 2]) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

fn locate(list: &SidebarList, point: [i32; 2]) -> Option<Hit> {
    let input = list.input.as_ref()?;
    if !contains(list.clip, point) {
        return None;
    }
    let slot = (0..list.rows.len()).find(|&index| contains(row_bounds(list, index), point))?;
    let [x, y, w, h] = row_bounds(list, slot);
    let px = |n: i32| (n * list.scale_milli as i32 + 500) / 1000;
    let right = x + w - point[0];
    let part = if list.row_height == 22 {
        "graph"
    } else if list.row_height == 24 {
        "file"
    } else if list.row_height == 28 {
        if right > px(6) && right <= px(26) && point[1] >= y + px(4) && point[1] < y + h - px(4) {
            "toggle"
        } else {
            "git"
        }
    } else if point[1] >= y + px(12)
        && point[1] < y + h - px(12)
        && right > px(11)
        && right <= px(59)
    {
        if right <= px(35) {
            "archive"
        } else {
            "pin"
        }
    } else if point[0] >= x + px(37) && right > px(67) {
        "title"
    } else {
        "session"
    };
    Some(Hit {
        route: input.route,
        slot,
        part,
    })
}

#[derive(Default)]
struct Scroll {
    view: u32,
    serial: u32,
    top: f64,
}

impl Scroll {
    // 消息合并期间保留尚未被 WebView 镜像的滚动量，也保留触控板的小数像素。
    fn advance(&mut self, input: &SidebarInput, delta: f64) -> Option<Event> {
        if !delta.is_finite() || delta == 0. {
            return None;
        }
        if input.view != self.view
            || (input.ack >= self.serial && self.top.round() as i32 != input.top)
        {
            self.top = f64::from(input.top);
            self.view = input.view;
        }
        let prev = self.top.round() as i32;
        self.top = (self.top + delta).clamp(0., f64::from(input.limit));
        let top = self.top.round() as i32;
        if prev == top {
            return None;
        }
        self.serial = self.serial.wrapping_add(1).max(1);
        Some(Event {
            phase: "scroll",
            view: input.view,
            top,
            serial: self.serial,
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy)]
struct Press {
    hit: Hit,
    start: [i32; 2],
    modifiers: gpui::Modifiers,
    threshold: f32,
    dragging: bool,
}

#[derive(Default)]
struct State {
    layer: Option<gpui::Entity<crate::overlay::Overlay>>,
    hover: Option<Hit>,
    down: Option<Press>,
    scroll: Scroll,
}

#[derive(Default, Clone)]
pub struct Pointer(Rc<RefCell<State>>);

impl Pointer {
    pub fn connect(&self, layer: Option<gpui::Entity<crate::overlay::Overlay>>) {
        self.0.borrow_mut().layer = layer;
    }
}

#[derive(Clone)]
struct Listeners {
    pointer: Pointer,
    parent: tauri::Window,
    frame: Arc<ChromeFrame>,
    visible: bool,
    scale: f32,
}

impl Listeners {
    fn send(&self, event: Event) {
        if cfg!(debug_assertions)
            && matches!(
                event.phase,
                "click" | "context" | "scroll" | "drag" | "drop"
            )
        {
            eprintln!(
                "GPUI_LIST_INPUT {} {} slot={} top={}",
                self.parent.label(),
                event.phase,
                event.hit.slot,
                event.top
            );
        }
        if let Err(e) = self.parent.emit_to(
            EventTarget::webview_window(self.parent.label()),
            "gpui-sidebar-input",
            event,
        ) {
            eprintln!("GPUI sidebar input: {e}");
        }
    }

    fn physical(&self, position: Point<Pixels>) -> [i32; 2] {
        [position.x, position.y].map(|p| (f32::from(p) * self.scale).round() as i32)
    }

    fn target(&self, pos: [i32; 2]) -> Option<(&SidebarList, Hit)> {
        if !self.visible {
            return None;
        }
        regions(&self.frame).find_map(|list| Some((list, locate(list, pos)?)))
    }

    fn hover(&self, hit: Option<Hit>, cx: &mut gpui::App) {
        let mut state = self.pointer.0.borrow_mut();
        if state.hover == hit {
            return;
        }
        let prev = std::mem::replace(&mut state.hover, hit);
        // 文件悬停只改变画布，不触发 React 重排或 IPC。
        let file = hit.filter(|hit| hit.part == "file");
        if file.is_some() || prev.is_some_and(|hit| hit.part == "file") {
            if let Some(layer) = state.layer.clone() {
                cx.defer(move |cx| {
                    layer.update(cx, |overlay, cx| {
                        overlay.file_hover = file.map(|hit| (hit.route, hit.slot as u16));
                        cx.notify();
                    });
                });
            }
        }
        if let Some(old) =
            prev.filter(|old| old.part != "file" && hit.is_none_or(|next| next.route != old.route))
        {
            self.send(Event {
                phase: "leave",
                hit: old,
                ..Default::default()
            });
        }
        if let Some(hit) = hit.filter(|hit| hit.part != "file") {
            self.send(Event {
                phase: "hover",
                hit,
                ..Default::default()
            });
        }
    }

    fn down(&self, event: &MouseDownEvent, cx: &mut gpui::App) {
        let start = self.physical(event.position);
        if let Some(old) = self
            .pointer
            .0
            .borrow_mut()
            .down
            .take()
            .filter(|p| p.dragging)
        {
            self.send(Event {
                phase: "cancel",
                hit: old.hit,
                ..Default::default()
            });
        }
        let Some((list, hit)) = self.target(start) else {
            return;
        };
        self.hover(Some(hit), cx);
        if event.button != MouseButton::Left {
            return;
        }
        // 操作图标出现前的快速点击只打开会话，避免误归档。
        let mut hit = hit;
        if matches!(hit.part, "pin" | "archive") && list.rows[hit.slot].is_some() {
            hit.part = "session";
        }
        // 只有上一帧已显示暂存按钮才允许操作，避免滚动或刷新时误点状态字母。
        if hit.part == "toggle" && list.hovered != Some(hit.slot as u16) {
            hit.part = "git";
        }
        self.pointer.0.borrow_mut().down = Some(Press {
            hit,
            start,
            modifiers: event.modifiers,
            threshold: (if event.modifiers.alt { 4. } else { 6. }) * list.scale_milli as f32
                / 1000.,
            dragging: false,
        });
    }

    fn moved(&self, event: &MouseMoveEvent, cx: &mut gpui::App) {
        let [x, y] = self.physical(event.position);
        {
            let mut state = self.pointer.0.borrow_mut();
            if !event.dragging() {
                if let Some(old) = state.down.take().filter(|p| p.dragging) {
                    self.send(Event {
                        phase: "cancel",
                        hit: old.hit,
                        ..Default::default()
                    });
                }
            } else if let Some(press) = &mut state.down {
                if press.hit.part == "file" {
                    if !press.dragging
                        && ((x - press.start[0]) as f32).hypot((y - press.start[1]) as f32)
                            >= press.threshold
                    {
                        press.dragging = true;
                        self.send(Event {
                            phase: if press.modifiers.alt {
                                "marquee"
                            } else {
                                "drag"
                            },
                            ctrl: press.modifiers.control || press.modifiers.platform,
                            shift: press.modifiers.shift,
                            hit: press.hit,
                            x: press.start[0],
                            y: press.start[1],
                            ..Default::default()
                        });
                    }
                    if press.dragging {
                        self.send(Event {
                            phase: "move",
                            hit: press.hit,
                            x,
                            y,
                            ..Default::default()
                        });
                    }
                }
                return;
            }
        }
        self.hover(self.target([x, y]).map(|(_, hit)| hit), cx);
    }

    fn up(&self, event: &MouseUpEvent, _: &mut gpui::App) {
        let [x, y] = self.physical(event.position);
        let press = self.pointer.0.borrow_mut().down.take();
        if let Some(p) = press.filter(|p| p.dragging) {
            self.send(Event {
                phase: if event.button == MouseButton::Left {
                    "drop"
                } else {
                    "cancel"
                },
                hit: p.hit,
                x,
                y,
                ..Default::default()
            });
            return;
        }
        let Some((_, mut hit)) = self.target([x, y]) else {
            return;
        };
        let phase = if event.button == MouseButton::Right {
            "context"
        } else if event.button == MouseButton::Left {
            let Some(p) = press else {
                return;
            };
            if p.hit.route != hit.route || p.hit.slot != hit.slot {
                return;
            }
            if matches!(p.hit.part, "pin" | "archive" | "toggle") && p.hit.part != hit.part {
                return;
            }
            hit = p.hit;
            "click"
        } else {
            return;
        };
        self.send(Event {
            phase,
            hit,
            x,
            y,
            ctrl: event.modifiers.control || event.modifiers.platform,
            shift: event.modifiers.shift,
            double: event.click_count == 2,
            ..Default::default()
        });
    }

    fn wheel(&self, event: &ScrollEvent, _: &mut gpui::App) {
        let Some((list, _)) = self.target(self.physical(event.position)) else {
            return;
        };
        let Some(input) = &list.input else {
            return;
        };
        let dy = match event.delta {
            ScrollDelta::Lines(delta) => {
                f64::from(delta.y) * 32. * f64::from(list.scale_milli) / 1000.
            }
            ScrollDelta::Pixels(delta) => f64::from(f32::from(delta.y) * self.scale),
        };
        if let Some(event) = self.pointer.0.borrow_mut().scroll.advance(input, -dy) {
            self.send(event);
        }
    }
}

pub fn listen(
    pointer: Pointer,
    frame: Arc<ChromeFrame>,
    parent: tauri::Window,
    scale: f32,
    visible: bool,
) -> AnyElement {
    let cursors: Vec<_> = regions(&frame)
        .filter(|list| visible && matches!(list.row_height, 22 | 28 | 48))
        .map(|list| {
            let rect = crate::scene::bounds(list.clip, scale);
            div()
                .absolute()
                .left(rect.left())
                .top(rect.top())
                .w(rect.size.width)
                .h(rect.size.height)
                .cursor_pointer()
        })
        .collect();
    let events = Listeners {
        pointer,
        frame,
        parent,
        scale,
        visible,
    };
    // GPUI 在按下时捕获鼠标。即使拖出原行或切回网页绘制，也必须收到最终的释放。
    let listeners = canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            macro_rules! bind {
                ($kind:ty,$func:ident) => {{
                    let listener = events.clone();
                    window.on_mouse_event(move |event: &$kind, phase, _, cx| {
                        if phase.capture() {
                            listener.$func(event, cx);
                        }
                    });
                }};
            }
            bind!(MouseDownEvent, down);
            bind!(MouseMoveEvent, moved);
            bind!(MouseUpEvent, up);
            bind!(ScrollEvent, wheel);
            let exit = events.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.capture() {
                    exit.hover(None, cx);
                }
            });
            if window.is_window_hovered() && events.pointer.0.borrow().down.is_none() {
                events.hover(
                    events
                        .target(events.physical(window.mouse_position()))
                        .map(|(_, hit)| hit),
                    cx,
                );
            } else if !visible || regions(&events.frame).next().is_none() {
                events.hover(None, cx);
            }
        },
    );
    div()
        .absolute()
        .size_full()
        .child(listeners.size_full())
        .children(cursors)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> SidebarInput {
        SidebarInput {
            route: 7,
            view: 3,
            top: 10,
            limit: 500,
            ack: 0,
        }
    }

    fn rows() -> SidebarList {
        SidebarList {
            clip: [15, 60, 240, 110],
            origin: [15, 40],
            width: 240,
            scale_milli: 1250,
            row_height: 48,
            columns: vec![],
            alpha: 255,
            focused: false,
            hovered: None,
            theme: Default::default(),
            rows: vec![None; 3],
            input: Some(input()),
        }
    }

    #[test]
    fn graph_rows_share_painted_edges_at_fractional_scale() {
        let mut list = rows();
        list.row_height = 22;
        let part = |x, y| locate(&list, [x, y]).map(|hit| (hit.slot, hit.part));
        assert_eq!(part(80, 59), None);
        assert_eq!(part(80, 60), Some((0, "graph")));
        assert_eq!(part(237, 67), Some((0, "graph")));
        assert_eq!(part(237, 68), Some((1, "graph")));
        assert_eq!(part(210, 95), Some((2, "graph")));
        assert_eq!(part(254, 123), None);
    }

    #[test]
    fn git_toggle_uses_only_the_trailing_twenty_pixels_inside_a_clipped_row() {
        let mut list = rows();
        list.row_height = 28;
        let part = |x, y| locate(&list, [x, y]).map(|h| (h.slot, h.part));
        assert_eq!(part(233, 59), None);
        assert_eq!(part(233, 60), Some((0, "toggle")));
        assert_eq!(part(233, 70), Some((0, "git")));
        assert_eq!(part(233, 75), Some((1, "git")));
        assert_eq!(part(221, 90), Some((1, "git")));
        assert_eq!(part(222, 90), Some((1, "toggle")));
        assert_eq!(part(246, 90), Some((1, "toggle")));
        assert_eq!(part(247, 90), Some((1, "git")));
    }

    #[test]
    fn hit_testing_obeys_clipped_shared_edges_and_action_bounds() {
        let mut list = rows();
        let part = |x, y| locate(&list, [x, y]).map(|hit| (hit.slot, hit.part));
        assert_eq!(part(80, 59), None);
        assert_eq!(part(80, 60), Some((0, "title")));
        assert_eq!(part(80, 99), Some((0, "title")));
        assert_eq!(part(80, 100), Some((1, "title")));
        assert_eq!(part(80, 169), Some((2, "title")));
        assert_eq!(part(80, 170), None);
        assert_eq!(part(255, 130), None);
        assert_eq!(part(235, 130), Some((1, "archive")));
        assert_eq!(part(200, 130), Some((1, "pin")));
        assert_eq!(part(200, 105), Some((1, "session")));
        list.row_height = 24;
        assert_eq!(
            locate(&list, [200, 70]),
            Some(Hit {
                route: 7,
                slot: 1,
                part: "file"
            })
        );
        list.input = None;
        assert!(locate(&list, [200, 70]).is_none());
    }

    #[test]
    fn scroll_preserves_fractional_input_and_pending_moves_but_accepts_keyboard_repositioning() {
        let mut state = Scroll::default();
        let mut source = input();
        assert!(state.advance(&source, 0.4).is_none());
        assert_eq!(state.advance(&source, 0.4).map(|e| e.top), Some(11));
        assert_eq!(state.advance(&source, 96.).map(|e| e.top), Some(107));
        assert_eq!(state.advance(&source, 900.).map(|e| e.top), Some(500));
        assert!(state.advance(&source, 50.).is_none());
        source.top = 220;
        source.ack = state.serial;
        assert_eq!(state.advance(&source, -40.).map(|e| e.top), Some(180));
        source.view += 1;
        assert_eq!(state.advance(&source, -40.).map(|e| e.top), Some(180));
        assert_eq!(state.advance(&source, -900.).map(|e| e.top), Some(0));
        assert!(state.advance(&source, f64::NAN).is_none());
    }
}
