use super::{
    model::{self, Session},
    terminal::{Event, Status, Terminal},
    Workbench,
};
use gpui::{div, prelude::*, px, App, Context, Div, Entity, PromptLevel, Window};
use std::{collections::HashMap, path::PathBuf};

// 运行时句柄不进入 SQLite。项目内 ID 可以重复，必须以项目根路径隔离。
pub(super) type Registry = HashMap<PathBuf, HashMap<usize, Entity<Terminal>>>;
impl Workbench {
    pub(super) fn terminal(&self, id: usize) -> Option<&Entity<Terminal>> {
        self.terminals.get(&self.project.root)?.get(&id)
    }
    pub(super) fn active_terminal(&self) -> Option<&Entity<Terminal>> {
        let m = &self.project.model;
        self.terminal(self.chrome.docks.focus.or(m.pane(m.active).tab().session)?)
    }
    pub(super) fn live_count(&self, cx: &App) -> usize {
        self.terminals
            .values()
            .flat_map(|v| v.values())
            .filter(|t| t.read(cx).status.running())
            .count()
    }
    pub(super) fn launch(&mut self, id: usize, cx: &mut Context<Self>) {
        if self
            .terminal(id)
            .is_some_and(|t| t.read(cx).status.running())
        {
            return;
        }
        let Some(s) = self.project.model.session(id).filter(|s| !s.archived) else {
            return;
        };
        let root = self.project.root.clone();
        match Terminal::start(
            root.clone(),
            s.cwd.clone(),
            s.agent,
            s.effort,
            self.project.palette,
            self.labels.clone(),
            cx,
        ) {
            Ok(term) => {
                term.update(cx, |t, _| {
                    t.font_size = self.project.preferences.font_size as f32
                });
                self.terminals
                    .entry(root.clone())
                    .or_default()
                    .insert(id, term.clone());
                cx.subscribe(&term, move |this, source, event: &Event, cx| {
                    if let Event::File(path) = event {
                        if this.project.root != root || this.terminal(id) != Some(&source) {
                            return;
                        }
                        if let Ok(file) = model::inside(&root, path) {
                            if file.is_file() {
                                this.file(file, cx);
                            }
                        }
                    }
                    cx.notify();
                })
                .detach();
            }
            Err(e) => self.failure = Some(format!("{} · {e}", self.t("launchError"))),
        }
        cx.notify();
    }
    pub(super) fn terminal_appearance(&self, cx: &mut Context<Self>) {
        if let Some(terms) = self.terminals.get(&self.project.root) {
            for terminal in terms.values() {
                terminal.update(cx, |t, cx| {
                    t.font_size = self.project.preferences.font_size as f32;
                    t.appearance(self.project.palette, self.labels.clone(), cx)
                });
            }
        }
    }
    fn remove_process(&mut self, id: usize, archive: bool, cx: &mut Context<Self>) {
        if let Some(terms) = self.terminals.get_mut(&self.project.root) {
            terms.remove(&id);
        }
        self.chrome.docks.detach(id);
        if archive {
            self.project.model.archive(id);
            self.changed(cx);
        }
        cx.notify();
    }
    pub(super) fn stop_terminal(
        &mut self,
        id: usize,
        archive: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(term) = self.terminal(id).filter(|t| t.read(cx).status.running()) else {
            self.remove_process(id, archive, cx);
            return;
        };
        let identity = term.entity_id();
        let answer = w.prompt(
            PromptLevel::Warning,
            &self.t("confirmStop"),
            None,
            &[self.t("cancel").as_str(), self.t("stop").as_str()],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(1) {
                let _ = this.update(cx, |this, cx| {
                    if this.terminal(id).is_some_and(|t| t.entity_id() == identity) {
                        this.remove_process(id, archive, cx);
                    }
                });
            }
        })
        .detach();
    }
    pub(super) fn confirm_quit(&self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.live_count(cx) == 0 {
            return true;
        }
        if !w.has_active_prompt() {
            let answer = w.prompt(
                PromptLevel::Warning,
                &self.t("quitTerminals"),
                None,
                &[self.t("cancel").as_str(), self.t("quit").as_str()],
                cx,
            );
            cx.spawn_in(w, async move |this, cx| {
                if answer.await == Ok(1) {
                    let _ = this.update_in(cx, |this, w, cx| {
                        this.terminals.clear();
                        this.flush();
                        w.remove_window();
                        cx.quit();
                    });
                }
            })
            .detach();
        }
        false
    }
    pub(super) fn session_view(&self, s: &Session, pane: usize, cx: &Context<Self>) -> Div {
        let id = s.id;
        let t = self.theme;
        let mut body = div().size_full().flex().flex_col().overflow_hidden();
        let term = self.terminal(id);
        let m = &self.project.model;
        let owner = if m.pane(m.active).tab().session == Some(id) {
            m.active
        } else {
            m.panes
                .iter()
                .find(|p| p.tab().session == Some(id))
                .map_or(pane, |p| p.id)
        };
        if owner != pane {
            return body.child(s.agent.name());
        }
        let status = term.map(|term| &term.read(cx).status);
        let live = status.is_some_and(Status::running);
        let label = match status {
            Some(Status::Failed(reason)) => format!(
                "{} · {}",
                self.t("launchError"),
                if reason == "NOT_FOUND" {
                    self.t("notFound")
                } else {
                    reason.clone()
                }
            ),
            Some(Status::Starting) => self.t("starting"),
            Some(Status::Exited(code)) => format!("{} · {code}", self.t("exited")),
            Some(Status::Live) => s.cwd.display().to_string(),
            None => self.t("inactive"),
        };
        let button = |key: &'static str| {
            div()
                .id(key)
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |d| d.bg(t.hover))
                .child(self.t(key))
        };
        if !live {
            body = body.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px_2()
                    .h(px(32.))
                    .text_size(px(12.))
                    .gap_1()
                    .border_b_1()
                    .border_color(t.border)
                    .child(div().flex_1().truncate().text_color(t.muted).child(label))
                    .when(live, |d| {
                        d.child(button("stop").on_click(
                            cx.listener(move |this, _, w, cx| this.stop_terminal(id, false, w, cx)),
                        ))
                    })
                    .when(!live, |d| {
                        d.child(
                            button("start")
                                .on_click(cx.listener(move |this, _, _, cx| this.launch(id, cx))),
                        )
                    })
                    .child(button("archive").on_click(
                        cx.listener(move |this, _, w, cx| this.stop_terminal(id, true, w, cx)),
                    )),
            );
        }
        if let Some(term) = term {
            body.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_1()
                    .overflow_hidden()
                    .child(term.clone()),
            )
        } else {
            body.child(
                div()
                    .p_3()
                    .child(self.t("working"))
                    .child(s.cwd.display().to_string()),
            )
        }
    }
}
