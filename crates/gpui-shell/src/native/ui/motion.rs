//! 与 src/styles/motion.css 共用节奏。只动画控件内部和透明度，不改变终端布局。
use super::{mix_color, motion_enabled, tokens::RADIUS_CONTROL};
use crate::style::Theme;
use gpui::{div, prelude::*, px, Animation, AnimationExt, App, ElementId, Rgba, Window};
use std::time::{Duration, Instant};

mod feedback;
mod menu;
mod press;
mod tip;
pub(crate) use feedback::*;
pub(crate) use menu::{DialogFade, MenuFade};
pub(crate) use press::{plate, plate_segment};
pub(crate) use tip::ChartTips;

const FAST: Duration = Duration::from_millis(150);
const HOVER: Duration = Duration::from_millis(140);

// CSS cubic-bezier(0.2, 0, 0, 1)，先由经过的时间求曲线参数。
pub(crate) fn ease(x: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let t = (lo + hi) * 0.5;
        let u = 1. - t;
        if 0.6 * u * u * t + t * t * t < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    let t = (lo + hi) * 0.5;
    t * t * (3. - 2. * t)
}

pub(crate) fn enter<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> impl IntoElement {
    entrance(id, element, |el, p| el.opacity(p))
}

pub(crate) fn dialog(
    modal: impl IntoElement + Styled + InteractiveElement + 'static,
) -> impl IntoElement {
    modal.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn entrance<E: IntoElement + 'static>(
    id: impl Into<ElementId>,
    element: E,
    draw: impl Fn(E, f32) -> E + 'static,
) -> gpui::AnyElement {
    if !motion_enabled() {
        return draw(element, 1.).into_any_element();
    }
    element
        .with_animation(id, Animation::new(FAST).with_easing(ease), draw)
        .into_any_element()
}

pub(crate) fn indicator(color: Rgba) -> impl IntoElement {
    entrance(
        "active-indicator",
        div().absolute().left_0().w(px(2.)).rounded_full().bg(color),
        |d, p| {
            let h = 14. * (0.3 + 0.7 * p);
            d.h(px(h)).top(px(17. - h / 2.)).opacity(0.4 + 0.6 * p)
        },
    )
}

#[derive(Clone, Copy)]
struct Transition {
    from: f32,
    target: f32,
    start: Instant,
}

impl Transition {
    fn new(target: f32, now: Instant) -> Self {
        Self {
            from: target,
            target,
            start: now,
        }
    }

    fn sample(&mut self, target: f32, now: Instant, duration: Duration, reduced: bool) -> f32 {
        if reduced {
            *self = Self::new(target, now);
            return target;
        }
        if self.from != self.target {
            let p = ease(now.duration_since(self.start).as_secs_f32() / duration.as_secs_f32());
            let value = self.from + (self.target - self.from) * p;
            if p >= 1. {
                self.from = self.target;
            } else if self.target == target {
                return value;
            } else {
                self.from = value;
            }
        }
        if self.target != target {
            self.target = target;
            self.start = now;
        }
        self.from
    }
}

// 状态跟随父控件的 GPUI ID，控件消失时自动释放。静止时不调度下一帧。
fn progress(window: &mut Window, cx: &App, active: bool, duration: Duration) -> f32 {
    tween(
        "transition",
        window,
        cx,
        if active { 1. } else { 0. },
        duration,
    )
}

pub(crate) fn tween(
    key: &'static str,
    window: &mut Window,
    cx: &App,
    target: f32,
    duration: Duration,
) -> f32 {
    let now = Instant::now();
    window.with_global_id(key.into(), |id, window| {
        window.with_element_state(id, |state: Option<Transition>, window| {
            let mut state = state.unwrap_or_else(|| Transition::new(target, now));
            let reduced = cx.reduce_motion() || (state.target != target && !motion_enabled());
            let value = state.sample(target, now, duration, reduced);
            if value != target {
                window.request_animation_frame();
            }
            (value, state)
        })
    })
}

/// 让画布复用控件的过渡曲线，固定命中范围，只在进出时触发重绘。
pub(crate) fn canvas_hover(hitbox: gpui::Hitbox, window: &mut Window, cx: &App) -> f32 {
    let hovered = watch_hover(hitbox, window);
    progress(window, cx, hovered, FAST)
}

pub(crate) fn watch_hover(hitbox: gpui::Hitbox, window: &mut Window) -> bool {
    let hovered = hitbox.is_hovered(window);
    let view = window.current_view();
    window.on_mouse_event(move |_: &gpui::MouseMoveEvent, phase, window, cx| {
        if phase == gpui::DispatchPhase::Capture && hitbox.is_hovered(window) != hovered {
            cx.notify(view);
        }
    });
    hovered
}

#[derive(IntoElement)]
pub(super) struct Switch(pub Theme, pub bool);

impl RenderOnce for Switch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self(t, enabled) = self;
        let p = progress(window, cx, enabled, FAST);
        #[cfg(test)]
        tests::record(false, p);
        div()
            .absolute()
            .inset_0()
            .rounded_full()
            .bg(mix_color(t.muted, t.accent, p))
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(2. + 22. * p))
                    .size(px(18.))
                    .rounded_full()
                    .bg(mix_color(t.panel, t.on_primary, p)),
            )
    }
}

/// 仅用于无边框控件。有边框的控件直接更新自身样式，避免叠画圆角。
#[derive(IntoElement)]
pub(super) struct Hover(pub Rgba);

impl RenderOnce for Hover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let over = window.use_keyed_state("hovered", cx, |_, _| false);
        let p = progress(window, cx, *over.read(cx), HOVER);
        #[cfg(test)]
        tests::record(true, p);
        div()
            .id("hover-fill")
            .absolute()
            .inset_0()
            .rounded(px(RADIUS_CONTROL))
            .bg(self.0)
            .opacity(p)
            .on_hover(move |value, _, cx| {
                over.update(cx, |over, cx| {
                    *over = *value;
                    cx.notify();
                });
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    thread_local! {
        static FRAMES: std::cell::RefCell<Option<Vec<(bool, f32)>>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn record(hover: bool, p: f32) {
        FRAMES.with_borrow_mut(|frames| {
            if let Some(frames) = frames {
                frames.push((hover, p));
            }
        });
    }

    #[test]
    #[ignore = "requires a Windows desktop with animations enabled"]
    fn control_motion_in_window() {
        use gpui::{
            point, size, Bounds, MouseMoveEvent, PlatformInput, WindowBounds, WindowOptions,
        };
        struct Controls(bool);
        impl Render for Controls {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let t = Theme::load(0);
                div()
                    .size_full()
                    .bg(t.panel)
                    .child(
                        crate::ui::button(
                            t,
                            "test-button",
                            crate::ui::ButtonVariant::Ghost,
                            crate::ui::ControlSize::Compact,
                            "Test",
                        )
                        .w(px(100.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.0 = !this.0;
                            cx.notify();
                        })),
                    )
                    .child(crate::ui::toggle(t, "test-switch", self.0))
                    .children((0..4).map(|index| {
                        use crate::ui::{
                            button, row_gap, toggle_button, ButtonVariant::*, ControlSize,
                        };
                        let theme = Theme::load(index);
                        row_gap()
                            .id(("button-sample", index))
                            .bg(theme.app)
                            .p_2()
                            .child(button(
                                theme,
                                "main",
                                Primary,
                                ControlSize::Regular,
                                "Primary",
                            ))
                            .child(button(
                                theme,
                                "alt",
                                Secondary,
                                ControlSize::Regular,
                                "Secondary",
                            ))
                            .child(button(
                                theme,
                                "delete",
                                Danger,
                                ControlSize::Regular,
                                "Danger",
                            ))
                            .child(toggle_button(theme, "filter", "Filter", false))
                            .child(toggle_button(theme, "selected", "Selected", true))
                    }))
                    .child({
                        // 模拟关闭中的菜单仍覆盖按钮，点击应穿过遮罩落在原按钮上。
                        let mut fade = MenuFade::default();
                        let now = Instant::now();
                        fade.advance(Some(()), now, true);
                        fade.advance(None, now, false);
                        fade.advance(None, now + FAST / 2, false);
                        fade.layer(
                            crate::ui::popup_surface(t)
                                .top_0()
                                .left_0()
                                .w(px(100.))
                                .h(px(40.)),
                        )
                    })
            }
        }
        let (send, result) = std::sync::mpsc::channel();
        gpui_platform::application().run(move |cx| {
            FRAMES.set(Some(Vec::new()));
            let bounds = Bounds::centered(None, size(px(540.), px(300.)), cx);
            let window = cx.open_window(
                WindowOptions {
                    focus: false,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |w, cx| {
                    let handle = w.window_handle();
                    cx.spawn(async move |cx| {
                        for x in [200., 40., 200.] {
                            cx.background_executor()
                                .timer(Duration::from_millis(350))
                                .await;
                            handle
                                .update(cx, |_, w, cx| {
                                    w.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position: point(px(x), px(12.)),
                                            pressed_button: None,
                                            modifiers: Default::default(),
                                        }),
                                        cx,
                                    );
                                    if x == 40. {
                                        crate::smoke::drag(w, cx, x, 12., 0., 0.);
                                    }
                                })
                                .expect("mouse");
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(350))
                            .await;
                        let _ = send.send(FRAMES.take().expect("frames"));
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                    cx.new(|_| Controls(false))
                },
            );
            cx.spawn(async move |_| {
                window.await.expect("window");
            })
            .detach();
        });
        let frames = result.try_recv().expect("rendered frames");
        for hover in [false, true] {
            let values: Vec<_> = frames
                .iter()
                .filter(|v| v.0 == hover)
                .map(|v| v.1)
                .collect();
            assert!(
                values.iter().any(|&v| v > 0. && v < 1.),
                "hover={hover}: {values:?}"
            );
            assert!(values.contains(&1.), "hover={hover}: {values:?}");
            assert_eq!(values.last(), Some(&if hover { 0. } else { 1. }));
        }
    }
    #[test]
    fn quota_tween_continues_from_current_value_and_stops_at_target() {
        let now = Instant::now();
        let mut t = Transition::new(90., now);
        let duration = Duration::from_millis(240);
        assert_eq!(t.sample(0., now, duration, false), 90.);
        let mid = now + duration / 3;
        let value = t.sample(0., mid, duration, false);
        assert!((0.0..90.0).contains(&value));
        assert_eq!(t.sample(100., mid, duration, false), value);
        assert_eq!(t.sample(100., mid + duration, duration, false), 100.);
        assert_eq!(t.sample(15., mid + duration, duration, true), 15.);
    }

    #[test]
    fn curve_matches_css_and_stays_monotone() {
        assert_eq!(ease(0.), 0.);
        assert_eq!(ease(1.), 1.);
        assert!((ease(0.2) - 0.5).abs() < 0.001);
        for i in 0..100 {
            assert!(ease(i as f32 / 100.) <= ease((i + 1) as f32 / 100.));
        }
    }

    #[test]
    fn switch_starts_at_rest_reverses_without_jumping_and_respects_reduced_motion() {
        let now = Instant::now();
        let mut state = Transition::new(1., now);
        assert_eq!(state.sample(1., now, FAST, false), 1.);
        assert_eq!(state.sample(0., now, FAST, false), 1.);
        let mid = now + FAST / 3;
        let p = state.sample(0., mid, FAST, false);
        assert!(p > 0. && p < 1.);
        assert_eq!(state.sample(1., mid, FAST, false), p);
        assert_eq!(state.sample(1., mid + FAST, FAST, false), 1.);
        assert_eq!(state.sample(0., mid + FAST, FAST, true), 0.);
    }
}
