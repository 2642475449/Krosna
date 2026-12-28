use super::{motion_enabled, MenuFade};
use gpui::{
    canvas, div, prelude::*, AnyTooltip, AnyView, App, Context, Div, Entity, Pixels, Point,
    Stateful, Window,
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const FADE: Duration = Duration::from_millis(120);
struct FadingTip {
    content: AnyView,
    fade: MenuFade<()>,
    closed: Option<Instant>,
}

impl Render for FadingTip {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fade.tick(
            self.closed.is_none().then_some(()),
            w,
            cx.reduce_motion(),
            FADE,
        );
        if self.fade.key().is_none() {
            return div().into_any_element();
        }
        self.fade.layer(div().child(self.content.clone()))
    }
}

struct Active {
    key: usize,
    position: Point<Pixels>,
    tip: Entity<FadingTip>,
}

/// 仍由 GPUI 管理悬停延迟和避让。每张图只保留最后一个提示供退场绘制。
#[derive(Clone, Default)]
pub(crate) struct ChartTips(Rc<RefCell<Option<Active>>>);
impl ChartTips {
    pub(crate) fn attach(
        &self,
        cell: Stateful<Div>,
        key: usize,
        build: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    ) -> Stateful<Div> {
        let enter = self.clone();
        let leave = self.clone();
        cell.tooltip(move |w, cx| {
            let content = build(w, cx);
            if cx.reduce_motion() || !motion_enabled() {
                return content;
            }
            let tip = cx.new(|_| FadingTip {
                content,
                fade: Default::default(),
                closed: None,
            });
            *enter.0.borrow_mut() = Some(Active {
                key,
                position: w.mouse_position(),
                tip: tip.clone(),
            });
            tip.into()
        })
        .on_hover(move |over, w, cx| {
            if !over {
                if let Some(active) = leave.0.borrow().as_ref().filter(|a| a.key == key) {
                    active.tip.update(cx, |tip, cx| {
                        tip.closed.get_or_insert_with(Instant::now);
                        cx.notify();
                    });
                    w.refresh();
                }
            }
        })
    }

    pub(crate) fn exit_layer(&self) -> impl IntoElement {
        let state = self.clone();
        canvas(
            move |_, w, cx| {
                let mut slot = state.0.borrow_mut();
                let Some(active) = slot.as_ref() else {
                    return;
                };
                let Some(closed) = active.tip.read(cx).closed else {
                    return;
                };
                if closed.elapsed() >= FADE || cx.reduce_motion() {
                    *slot = None;
                    return;
                }
                w.set_tooltip(AnyTooltip {
                    view: active.tip.clone().into(),
                    mouse_position: active.position,
                    check_visible_and_update: Rc::new(|_, _, _| true),
                });
                w.request_animation_frame();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
    }
}
