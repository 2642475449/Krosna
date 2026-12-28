use super::{ease, motion_enabled, tween, FAST};
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, App, Bounds, Div, ElementId, Pixels, Rgba,
    Window,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

/// 在实际渲染控件的 ID 下采样，不在构造页面时共享状态。
#[derive(IntoElement)]
struct Frame(Box<dyn FnOnce(&mut Window, &mut App) -> gpui::AnyElement>);
impl RenderOnce for Frame {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(w, cx)
    }
}
pub(crate) fn frame<E: IntoElement + 'static>(
    f: impl FnOnce(&mut Window, &mut App) -> E + 'static,
) -> impl IntoElement {
    Frame(Box::new(move |w, cx| f(w, cx).into_any_element()))
}

#[derive(Default)]
struct Pulse<K> {
    last: Option<K>,
    start: Option<Instant>,
}
impl<K: PartialEq> Pulse<K> {
    fn sample(&mut self, key: K, trigger: bool, now: Instant, duration: Duration) -> f32 {
        if self.last.as_ref() != Some(&key) {
            self.start = (self.last.is_some() && trigger).then_some(now);
            self.last = Some(key);
        }
        let Some(start) = self.start else { return 1. };
        let p = now.duration_since(start).as_secs_f32() / duration.as_secs_f32();
        if p >= 1. {
            self.start = None;
        }
        p.min(1.)
    }
}
pub(crate) fn change<K: PartialEq + 'static>(
    w: &mut Window,
    cx: &App,
    key: K,
    trigger: bool,
    ms: u64,
) -> f32 {
    w.with_global_id("change".into(), |id, w| {
        w.with_element_state(id, |s: Option<Pulse<K>>, w| {
            let mut s = s.unwrap_or(Pulse {
                last: None,
                start: None,
            });
            let changed = s.last.as_ref() != Some(&key);
            let p = s.sample(
                key,
                trigger && !cx.reduce_motion() && (!changed || motion_enabled()),
                Instant::now(),
                Duration::from_millis(ms),
            );
            if p < 1. {
                w.request_animation_frame();
            }
            (p, s)
        })
    })
}
pub(crate) fn pop(p: f32) -> f32 {
    if p < 0.55 {
        ease(p / 0.55) * 0.12
    } else {
        0.12 * (1. - ease((p - 0.55) / 0.45))
    }
}
pub(crate) fn status_scale<K: PartialEq + 'static>(
    w: &mut Window,
    cx: &App,
    key: K,
    finished: bool,
) -> f32 {
    let p = change(w, cx, key, finished, 280);
    1. + pop(p) - 0.28 * (1. - ease(p / 0.55))
}

pub(crate) fn metric(key: &'static str, value: String) -> impl IntoElement {
    div().id(key).child(frame(move |w, cx| {
        let p = ease(change(w, cx, value.clone(), true, 150));
        div()
            .relative()
            .top(px(4. * (1. - p)))
            .opacity(p)
            .child(value)
    }))
}
pub(crate) fn shake(
    id: &'static str,
    attempt: usize,
    field: impl IntoElement + 'static,
) -> impl IntoElement {
    div().id(id).child(frame(move |w, cx| {
        let p = change(w, cx, attempt, attempt != 0, 240);
        let offset = (p * std::f32::consts::TAU * 3.).sin() * 3. * (1. - p);
        div().relative().left(px(offset)).child(field)
    }))
}
/// 标记实际选中项的边界，滚动、变宽时直接跟随容器，仅在切换时插值。
#[derive(Default, Clone)]
pub(crate) struct Underline(Rc<Cell<Option<Bounds<Pixels>>>>);
impl Underline {
    pub(crate) fn mark(&self) -> impl IntoElement {
        let target = self.0.clone();
        canvas(move |b, _, _| target.set(Some(b)), |_, _, _, _| {})
            .absolute()
            .inset_0()
    }
    pub(crate) fn line(
        self,
        id: impl Into<ElementId>,
        selected: usize,
        color: Rgba,
        ms: u64,
    ) -> impl IntoElement {
        div().id(id).absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    let Some(b) = self.0.get() else { return };
                    let dest = (b.left() - bounds.left(), b.size.width);
                    w.with_global_id("line".into(), |id, w| {
                        w.with_element_state(id, |state: Option<Slide>, w| {
                            let mut s = state.unwrap_or(Slide {
                                index: selected,
                                from: dest,
                                current: dest,
                                start: None,
                            });
                            if s.index != selected {
                                s.index = selected;
                                s.from = s.current;
                                s.start =
                                    (!cx.reduce_motion() && motion_enabled()).then(Instant::now);
                            }
                            let p = s.start.map_or(1., |start| {
                                ease(start.elapsed().as_secs_f32() * 1000. / ms as f32)
                            });
                            if p < 1. {
                                w.request_animation_frame()
                            } else {
                                s.start = None;
                            }
                            s.current = (
                                s.from.0 + (dest.0 - s.from.0) * p,
                                s.from.1 + (dest.1 - s.from.1) * p,
                            );
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.left() + s.current.0, b.bottom()),
                                    size(s.current.1, px(2.)),
                                ),
                                color,
                            ));
                            ((), s)
                        })
                    });
                },
            )
            .size_full(),
        )
    }
}
struct Slide {
    index: usize,
    from: (Pixels, Pixels),
    current: (Pixels, Pixels),
    start: Option<Instant>,
}

pub(crate) fn copy_icon(t: crate::style::Theme, copied: bool, side: f32) -> impl IntoElement {
    frame(move |w, cx| {
        let p = tween("copy-success", w, cx, if copied { 1. } else { 0. }, FAST);
        div()
            .relative()
            .size(px(side))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(1. - p)
                    .child(crate::shell::symbol("copy", side)),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(p)
                    .text_color(t.green)
                    .child(crate::shell::symbol("check", side)),
            )
    })
}

pub(crate) fn reveal(id: impl Into<ElementId>, element: Div) -> impl IntoElement {
    use gpui::{Animation, AnimationExt};
    if !motion_enabled() {
        return element.into_any_element();
    }
    element
        .with_animation(
            id,
            Animation::new(Duration::from_millis(360)).with_easing(ease),
            |d, p| d.relative().top(px(5. * (1. - p))).opacity(p),
        )
        .into_any_element()
}

pub(crate) fn arc(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    fraction: f32,
    stroke: f32,
    color: Rgba,
) {
    use gpui::PathBuilder;
    if fraction <= 0. {
        return;
    }
    let center = bounds.center();
    let mut ring = PathBuilder::stroke(px(stroke));
    ring.move_to(point(center.x, center.y - px(11.)));
    for i in 1..=48 {
        let angle = std::f32::consts::TAU * fraction * i as f32 / 48.;
        ring.line_to(point(
            center.x + px(11. * angle.sin()),
            center.y - px(11. * angle.cos()),
        ));
    }
    if let Ok(path) = ring.build() {
        window.paint_path(path, color);
    }
}

#[test]
fn only_actual_changes_trigger_a_pulse() {
    let mut s = Pulse::default();
    let t = Instant::now();
    assert_eq!(s.sample(1, true, t, FAST), 1.);
    assert_eq!(s.sample(2, true, t, FAST), 0.);
    assert_eq!(s.sample(2, true, t + FAST / 2, FAST), 0.5);
    assert_eq!(s.sample(3, false, t + FAST / 2, FAST), 1.);
    assert_eq!(pop(1.), 0.);
    assert_eq!(pop(0.55), 0.12);
}
