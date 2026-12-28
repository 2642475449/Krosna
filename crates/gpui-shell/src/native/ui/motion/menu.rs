use super::{motion_enabled, Transition, FAST};
use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Styled, Window,
};
use std::time::{Duration, Instant};

/// 弹窗的业务状态关闭后，只保留最后一帧需要的展示数据。
pub(crate) struct DialogFade<T> {
    fade: MenuFade<()>,
    last: Option<T>,
}

impl<T> Default for DialogFade<T> {
    fn default() -> Self {
        Self {
            fade: MenuFade::default(),
            last: None,
        }
    }
}

impl<T> DialogFade<T> {
    pub(crate) fn update(&mut self, current: Option<T>, w: &Window, reduced: bool) {
        if current.is_none() && self.last.is_none() {
            return;
        }
        if self.sample(current, Instant::now(), reduced || !motion_enabled()) {
            w.request_animation_frame();
        }
    }

    fn sample(&mut self, current: Option<T>, now: Instant, reduced: bool) -> bool {
        if let (Some(previous), Some(next)) = (&self.last, &current) {
            if std::mem::discriminant(previous) != std::mem::discriminant(next) {
                self.fade = MenuFade::default();
            }
        }
        let pending = self
            .fade
            .sample(current.as_ref().map(|_| ()), now, reduced, FAST);
        if current.is_some() || self.fade.key().is_none() {
            self.last = current;
        }
        pending
    }

    pub(crate) fn render(&self, draw: impl FnOnce(&T) -> gpui::Div) -> Option<AnyElement> {
        self.last.as_ref().map(|data| self.fade.layer(draw(data)))
    }
}

#[test]
fn dialog_retains_only_the_latest_view_until_exit_finishes() {
    let mut dialog = DialogFade::default();
    let now = Instant::now();
    assert!(dialog.sample(Some(1), now, false));
    assert!(!dialog.sample(Some(2), now + FAST, false));
    assert!(dialog.sample(None, now + FAST, false));
    assert_eq!(dialog.last, Some(2));
    assert!(dialog.sample(Some(3), now + FAST + FAST / 2, false));
    assert_eq!(dialog.last, Some(3));
    assert!(dialog.sample(None, now + FAST * 2, false));
    assert!(!dialog.sample(None, now + FAST * 3, false));
    assert!(dialog.last.is_none());
    assert!(!dialog.sample(Some(4), now + FAST * 4, true));
    assert!(!dialog.sample(None, now + FAST * 4, true));
    assert!(dialog.last.is_none());
}

#[test]
fn sidebar_reaches_final_opacity_and_unmounts_after_close() {
    let mut side = MenuFade::default();
    let now = Instant::now();
    let duration = Duration::from_millis(220);
    assert!(side.sample(Some(1), now, false, duration));
    assert!(side.sample(Some(1), now + FAST, false, duration));
    assert!(!side.sample(Some(1), now + duration, false, duration));
    assert!(side.sample(None, now + duration, false, duration));
    assert_eq!(side.key(), Some(1));
    assert!(!side.sample(None, now + duration * 2, false, duration));
    assert_eq!(side.key(), None);
}

/// 只保留菜单标识和进度，焦点、键盘和遮罩始终由业务层的打开状态决定。
pub(crate) struct MenuFade<T>(Option<(T, Transition, f32)>);

impl<T> Default for MenuFade<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Copy + PartialEq> MenuFade<T> {
    pub(crate) fn update(&mut self, open: Option<T>, window: &Window, reduced: bool) {
        self.tick(open, window, reduced, FAST);
    }

    pub(crate) fn panel(&mut self, open: Option<T>, window: &Window, reduced: bool) {
        if open.is_some() && open != self.key() {
            self.0 = None;
        }
        self.tick(open, window, reduced, Duration::from_millis(220));
    }

    pub(super) fn tick(
        &mut self,
        open: Option<T>,
        window: &Window,
        reduced: bool,
        duration: Duration,
    ) {
        if self.0.is_none() && open.is_none() {
            return;
        }
        if self
            .0
            .is_some_and(|(key, state, p)| Some(key) == open && p == 1. && state.target == 1.)
        {
            return;
        }
        if self.sample(open, Instant::now(), reduced || !motion_enabled(), duration) {
            window.request_animation_frame();
        }
    }

    #[cfg(test)]
    pub(super) fn advance(&mut self, open: Option<T>, now: Instant, reduced: bool) -> bool {
        self.sample(open, now, reduced, FAST)
    }

    fn sample(&mut self, open: Option<T>, now: Instant, reduced: bool, duration: Duration) -> bool {
        if let Some(key) = open {
            // 同一菜单的键盘导航和子菜单切换也会更新 key，沿用正在显示的透明度。
            if let Some((current, _, _)) = self.0.as_mut().filter(|v| v.1.target == 1.) {
                *current = key;
            } else if self.key() != open {
                self.0 = Some((key, Transition::new(0., now), 0.));
            }
        }
        let Some((_, state, opacity)) = &mut self.0 else {
            return false;
        };
        let target = if open.is_some() { 1. } else { 0. };
        *opacity = state.sample(target, now, duration, reduced);
        if *opacity != target {
            return true;
        }
        if open.is_none() {
            self.0 = None;
        }
        false
    }

    pub(crate) fn key(&self) -> Option<T> {
        self.0.map(|v| v.0)
    }

    pub(crate) fn layer(&self, menu: impl IntoElement + Styled) -> AnyElement {
        let Some((_, state, opacity)) = self.0 else {
            return menu.into_any_element();
        };
        let element = menu.opacity(opacity).into_any_element();
        if state.target == 0. {
            Exiting(element).into_any_element()
        } else {
            element
        }
    }
}

/// 只在 GPUI 收集命中区域时裁空，绘制时保留正常裁切。菜单的外部点击监听另由打开状态控制。
struct Exiting(AnyElement);

impl Element for Exiting {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        w: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(w, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        w.with_content_mask(
            Some(ContentMask {
                bounds: Bounds::default(),
            }),
            |w| {
                self.0.prepaint(w, cx);
            },
        );
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        w: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(w, cx);
    }
}

#[test]
fn close_reopen_replace_and_reduce_motion() {
    let mut fade = MenuFade::default();
    let now = Instant::now();
    assert!(fade.advance(Some(1), now, false));
    assert!(!fade.advance(Some(1), now + FAST, false));
    assert!(fade.advance(None, now + FAST, false));
    let mid = now + FAST + FAST / 2;
    assert!(fade.advance(None, mid, false));
    let p = fade.0.expect("closing").2;
    assert!(p > 0. && p < 1.);
    assert!(fade.advance(Some(1), mid, false));
    assert_eq!(fade.0.expect("reopened").2, p);
    assert!(fade.advance(Some(2), mid, false));
    assert_eq!(fade.key(), Some(2));
    assert!(!fade.advance(Some(2), mid, true));
    assert!(!fade.advance(None, mid, true));
    assert_eq!(fade.key(), None);
}
