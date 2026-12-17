use super::{
    input::Input,
    model::{effort, Agent},
    shell::agent_icon,
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, MouseButton};
pub(super) struct Launcher {
    pub input: Entity<Input>,
    pub installed: Option<Vec<Agent>>,
    pub agent: Agent,
    open: bool,
    level: usize,
    stamp: String,
}
fn row() -> Div {
    div().flex().items_center().gap_2()
}
impl Workbench {
    pub(super) fn open_launcher(&mut self, cx: &mut Context<Self>) {
        let agent = match self.project.preferences.agent {
            Agent::Cmd | Agent::PowerShell => Agent::Codex,
            a => a,
        };
        let stamp = chrono::Local::now().format("%H:%M:%S").to_string();
        let input = cx.new(|cx| Input::new(self.theme, &format!("{} {stamp}", agent.name()), cx));
        self.chrome.launch = Some(Launcher {
            installed: None,
            input,
            agent,
            stamp,
            open: false,
            level: 0,
        });
        self.chrome.menu = None;
        let task = cx.background_spawn(async { crate::terminal::installed() });
        cx.spawn(async move |this, cx| {
            let installed = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(l) = &mut this.chrome.launch {
                    l.installed = Some(installed);
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn create_named(&mut self, cx: &mut Context<Self>) {
        if self
            .chrome
            .launch
            .as_ref()
            .is_some_and(|l| !l.installed.as_ref().is_some_and(|a| a.contains(&l.agent)))
        {
            return;
        }
        let Some(l) = self.chrome.launch.take() else {
            return;
        };
        let id = self
            .project
            .model
            .create_session(l.agent, self.project.root.clone());
        if let Some(session) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
            session.title = l.input.read(cx).text().trim().to_string();
            if l.agent == Agent::Codex {
                session.effort = l.level;
            }
        }
        self.tools.page = None;
        self.chrome.docks.focus = None;
        self.launch(id, cx);
        self.changed(cx);
    }
    pub(super) fn launch_modal(
        &self,
        l: &Launcher,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let available = |agent| l.installed.as_ref().is_some_and(|a| a.contains(&agent));
        let width = 576f32.min(w - 32.);
        let mut mask = gpui::black();
        mask.a = 0.45;
        let mut modal = div()
            .absolute()
            .left(px((w - width) / 2.))
            .top(px(((h - 288.) / 2.).max(8.)))
            .w(px(width))
            .rounded_xl()
            .shadow_lg()
            .occlude()
            .bg(t.panel)
            .overflow_hidden()
            .child(
                row()
                    .h(px(60.))
                    .px_5()
                    .border_b_1()
                    .border_color(t.card_border)
                    .child(div().flex_1().child(l.input.clone()))
                    .child(
                        div()
                            .text_color(t.muted)
                            .text_size(px(12.))
                            .child(self.t("launchName")),
                    ),
            );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_5()
            .text_color(t.muted)
            .child(self.t("launchAgent"))
            .child(
                row()
                    .id("choose-agent")
                    .border_1()
                    .border_color(t.border)
                    .rounded_lg()
                    .px_3()
                    .h(px(36.))
                    .cursor_pointer()
                    .text_color(t.text)
                    .child(agent_icon(l.agent))
                    .child(div().flex_1().child(l.agent.name()))
                    .when(!available(l.agent), |d| {
                        d.child(self.t(if l.installed.is_none() {
                            "detecting"
                        } else {
                            "notInstalled"
                        }))
                    })
                    .child("⌄")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(l) = &mut this.chrome.launch {
                            l.open = !l.open;
                        }
                        cx.notify()
                    })),
            );
        if l.open {
            let mut list = div()
                .id("agent-list")
                .max_h(px((h / 2. - 40.).clamp(72., 218.)))
                .overflow_y_scroll();
            for agent in Agent::ALL.into_iter().take(7) {
                list = list.child(
                    row()
                        .id(agent.name())
                        .cursor_pointer()
                        .rounded_md()
                        .h(px(30.))
                        .px_3()
                        .hover(move |s| s.bg(t.hover))
                        .when(l.agent == agent, |d| d.bg(t.active))
                        .child(agent_icon(agent))
                        .child(agent.name())
                        .when(!available(agent), |d| {
                            d.child(div().flex_1()).child(self.t("notInstalled"))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                if l.input.read(cx).text()
                                    == format!("{} {}", l.agent.name(), l.stamp)
                                {
                                    l.input.update(cx, |input, cx| {
                                        input.set(&format!("{} {}", agent.name(), l.stamp), cx)
                                    });
                                }
                                l.agent = agent;
                                l.open = false;
                                l.level = 0;
                            }
                            cx.notify()
                        })),
                );
            }
            body = body.child(list);
        } else if l.agent == Agent::Codex {
            let mut levels = row().text_size(px(12.)).flex_wrap();
            for (i, name) in [
                self.t("followDefault"),
                self.t("reasonLow"),
                self.t("reasonMedium"),
                self.t("reasonHigh"),
            ]
            .into_iter()
            .enumerate()
            {
                levels = levels.child(
                    row()
                        .id(("effort", i))
                        .px_3()
                        .h(px(30.))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(move |s| s.bg(t.hover))
                        .when(i == l.level, |d| d.bg(t.active).text_color(t.accent))
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(l) = &mut this.chrome.launch {
                                l.level = i;
                            }
                            cx.notify()
                        })),
                );
            }
            body = body
                .child(
                    div()
                        .mt_2()
                        .pt_3()
                        .border_t_1()
                        .border_color(t.card_border)
                        .child(self.t("effortTitle")),
                )
                .child(levels);
        }
        let mut command = match l.agent {
            Agent::Claude => "claude",
            Agent::Antigravity => "agy",
            Agent::Qoder => "qodercli",
            _ => l.agent.name(),
        }
        .to_lowercase();
        if let Some(level) = effort(l.level) {
            command.push_str(&format!(" -c model_reasoning_effort={level}"));
        }
        modal = modal.child(body).child(
            row()
                .bg(t.app)
                .px_5()
                .h(px(56.))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_family(super::style::CODE)
                        .text_color(t.muted)
                        .child(format!("$ {command}")),
                )
                .child(
                    row()
                        .id("dismiss-launch")
                        .rounded_md()
                        .bg(t.panel)
                        .border_1()
                        .border_color(t.border)
                        .cursor_pointer()
                        .px_4()
                        .h(px(32.))
                        .child(self.t("cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chrome.launch = None;
                            cx.notify()
                        })),
                )
                .child(
                    row()
                        .id("create-session")
                        .when(!available(l.agent), |d| d.opacity(0.5))
                        .rounded_md()
                        .bg(t.accent)
                        .text_color(t.on_primary)
                        .cursor_pointer()
                        .px_4()
                        .h(px(32.))
                        .child(self.t("launchCreate"))
                        .child("↵")
                        .on_click(cx.listener(|this, _, _, cx| this.create_named(cx))),
                ),
        );
        root.child(div().absolute().inset_0().bg(mask).occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.launch = None;
                cx.stop_propagation();
                cx.notify()
            }),
        ))
        .child(modal)
    }
}
