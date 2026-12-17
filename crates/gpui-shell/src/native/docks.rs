use super::{layout::*, model::Agent, shell::symbol, style::Command, Workbench};
use gpui::{div, prelude::*, px, Context, Div, MouseButton};

#[derive(Default)]
pub(super) struct Docks {
    pub open: [bool; 2],
    pub session: [Option<usize>; 2],
    pub focus: Option<usize>,
}
impl Docks {
    pub fn toggle(&mut self, i: usize) {
        self.open[i] = !self.open[i];
        if !self.open[i] && self.focus == self.session[i] {
            self.focus = None;
        }
    }
    pub fn detach(&mut self, id: usize) {
        for slot in &mut self.session {
            if *slot == Some(id) {
                *slot = None;
            }
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
    }
    pub fn sizes(&self, w: f32, h: f32) -> (f32, f32) {
        let right = if self.open[0] {
            (w * 0.3).clamp(248., 550.)
        } else {
            0.
        };
        let bottom = if self.open[1] {
            (h * 0.35).clamp(180., 480.)
        } else {
            0.
        };
        (right, bottom)
    }
}
impl Workbench {
    pub(crate) fn dock_start(&mut self, i: usize, cx: &mut Context<Self>) -> usize {
        let id = self
            .project
            .model
            .register_session(Agent::PowerShell, self.project.root.clone());
        self.chrome.docks.session[i] = Some(id);
        self.chrome.docks.focus = Some(id);
        self.chrome.docks.open[i] = true;
        self.launch(id, cx);
        self.changed(cx);
        id
    }
    pub(super) fn dock_view(&self, i: usize, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let id = self.chrome.docks.session[i];
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(36.))
            .flex_none()
            .px_2()
            .gap_2()
            .border_b_1()
            .border_color(t.card_border)
            .when(i == 1 && r.x > crate::layout::RAIL, |d| d.rounded_l(px(0.)).border_l(px(0.)))
            .child(div().flex_1().truncate().child(self.t(if i == 0 {
                "terminalMenu"
            } else {
                "runnerTitle"
            })));
        let button = |key: &'static str| {
            div()
                .id((key, i))
                .flex()
                .items_center()
                .justify_center()
                .size(px(26.))
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
        };
        if let Some(session) = id {
            bar =
                bar.child(
                    button("stop-dock")
                        .child(symbol("max", 14.))
                        .tooltip(super::shell::tip(self.t("stop"), t))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.stop_terminal(session, false, w, cx)
                        })),
                );
        }
        bar = bar.child(
            button("close-dock")
                .child(symbol("close", 14.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chrome.docks.toggle(i);
                    cx.notify();
                })),
        );
        let mut panel = div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .bg(t.panel)
            .rounded_lg()
            .border_1()
            .border_color(t.card_border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar);
        if let Some(term) = id.and_then(|id| self.terminal(id)) {
            panel = panel.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.chrome.docks.focus = id;
                            cx.notify();
                        }),
                    )
                    .child(term.clone()),
            );
        } else {
            panel = panel.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .items_center()
                    .justify_center()
                    .text_color(t.muted)
                    .when(i == 1, |d| d.child(self.t("runnerEmpty")))
                    .child(
                        super::tools::button(
                            t,
                            ("add-dock", i),
                            self.t(if i == 0 { "newTerminal" } else { "commands" }),
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if i == 0 {
                                this.dock_start(0, cx);
                            } else {
                                this.action(Command::Commands, cx);
                            }
                        })),
                    ),
            );
        }
        panel
    }
}
#[test]
fn hiding_and_restoring_dock_preserves_session() {
    let mut docks = Docks::default();
    docks.session[1] = Some(4);
    docks.focus = Some(4);
    docks.open[1] = true;
    docks.toggle(1);
    assert_eq!(docks.focus, None);
    assert_eq!(docks.sizes(1000., 720.), (0., 0.));
    docks.toggle(1);
    assert_eq!(docks.session[1], Some(4));
    docks.detach(4);
    assert_eq!(docks.session[1], None);
}
