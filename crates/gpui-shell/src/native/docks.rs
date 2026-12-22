use super::{layout::*, model::Agent, shell::symbol, style::Command, Workbench};
use gpui::{div, prelude::*, px, Context, Div, MouseButton};

#[derive(Default)]
pub(super) struct Docks {
    pub shell: Option<Agent>,
    pub jobs: Vec<super::quick_commands::Job>,
    pub serial: usize,
    pub resizing: bool,
    pub height: Option<f32>,
    pub maximized: bool,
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
            if self.maximized {
                (h - STATUS - TITLE).max(0.)
            } else {
                self.height
                    .unwrap_or(260.)
                    .clamp(120., (h - 220.).clamp(120., 650.))
            }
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
            .register_session(self.project.preferences.display.shell(), self.project.root.clone());
        self.chrome.docks.session[i] = Some(id);
        self.chrome.docks.focus = Some(id);
        self.chrome.docks.open[i] = true;
        self.launch(id, cx);
        self.changed(cx);
        id
    }
    pub(super) fn dock_view(&self, i: usize, r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        if i == 0 {
            if let Some(tab) = &self.chrome.links.side {
                return self.link_side(tab, r, cx);
            }
        }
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
            .when(i == 1 && r.x > crate::layout::RAIL, |d| {
                d.rounded_l(px(0.)).border_l(px(0.))
            })
            .child(div().flex_1().truncate().child(self.t(if i == 0 {
                "terminalMenu"
            } else {
                "runnerTitle"
            })));
        if let Some(session) = id {
            let dock_feedback = self
                .project
                .model
                .session(session)
                .and_then(|s| self.session_feedback(s, cx).map(|activity| (s, activity)));
            if let Some((s, activity)) = dock_feedback {
                bar = bar.child(super::ui::session_status_indicator(
                    t,
                    ("dock-status", i),
                    activity,
                    self.feedback_tip(s.agent, activity, &s.session_uuid),
                ));
            }
            bar = bar.child(
                super::ui::icon_button(
                    t,
                    ("stop-dock", i),
                    super::ui::ControlSize::IconSm,
                    symbol("max", 14.),
                )
                .tooltip(super::shell::tip(self.t("stop"), t))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.stop_terminal(session, false, w, cx)
                })),
            );
        }
        bar = bar.child(
            super::ui::icon_button(
                t,
                ("close-dock", i),
                super::ui::ControlSize::IconSm,
                symbol("close", 14.),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chrome.docks.toggle(i);
                cx.notify();
            })),
        );
        if i == 1 {
            bar = self.runner_bar(r, cx);
        }
        let mut panel = div()
            .absolute()
            .left(px(r.x))
            .top(px(r.y))
            .w(px(r.w))
            .h(px(r.h))
            .bg(t.panel)
            .when(i == 0, |d| d.rounded_lg())
            .when(i == 1, |d| {
                d.border_t(px(0.)).when(r.x > RAIL, |d| d.border_l(px(0.)))
            })
            .border_1()
            .border_color(t.card_border)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar);
        if let Some((session, term)) = id.and_then(|id| Some((id, self.terminal(id)?))) {
            let key = if i == 0 { "aux-terminal" } else { "runner-terminal" };
            panel = panel.child(crate::ui::motion::enter(
                (key, session),
                div()
                    .flex_1()
                    .min_h_0()
                    .p_1()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.chrome.files.focused = false;
                            this.tools.commit_focus = false;
                            this.chrome.docks.focus = id;
                            cx.notify();
                        }),
                    )
                    .child(term.clone()),
            ));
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
        panel.when(i == 1, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .h(px(5.))
                    .w_full()
                    .cursor(gpui::CursorStyle::ResizeUpDown)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.chrome.docks.maximized = false;
                            this.chrome.docks.resizing = true;
                            cx.stop_propagation();
                        }),
                    ),
            )
        })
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
