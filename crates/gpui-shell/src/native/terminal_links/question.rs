use super::Workbench;
use crate::{
    agent_options::Options,
    confirm::ConfirmTone,
    docks::{AuxKind, Docks},
    input::Input,
    model::{Agent, Model},
    shell::sized_agent_icon,
    terminal::Terminal,
    ui::{self, ButtonVariant, ControlSize},
};
use gpui::{div, prelude::*, px, Context, Div, Entity, KeyDownEvent, MouseButton, Window};
use std::{path::PathBuf, sync::LazyLock};

const QUESTION_LIMIT: usize = 4_000;
const LIMIT: usize = 24_000;
const PRESETS: [&str; 4] = ["Explain", "Failure", "Fix", "Next"];
static SECRET: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
    r#"(?i)\b(?:api[_-]?key|access[_-]?token|secret|password)\s*[:=]\s*["']?[a-z0-9_./+=-]{8,}|\bsk-[a-z0-9_-]{16,}\b|\bgh[pousr]_[a-z0-9]{20,}\b|-----BEGIN [A-Z ]*PRIVATE KEY-----"#
).expect("terminal secret pattern")
});

struct Selection {
    text: String,
    lines: usize,
    truncated: bool,
    sensitive: bool,
}

impl Selection {
    fn new(raw: String) -> Option<Self> {
        // selected_text 来自已解析的终端网格，ANSI 控制序列已被终端消化。
        let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");
        text.retain(|c| matches!(c, '\n' | '\t') || !c.is_control());
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let mut units = 0;
        let end = text.char_indices().find_map(|(i, c)| {
            units += c.len_utf16();
            (units > LIMIT).then_some(i)
        });
        Some(Self {
            text: end.map_or_else(
                || text.to_owned(),
                |i| format!("{}\n…", text[..i].trim_end()),
            ),
            lines: text.lines().count(),
            truncated: end.is_some(),
            sensitive: SECRET.is_match(text),
        })
    }
    fn prompt(&self, title: &str, cwd: &std::path::Path, question: &str) -> String {
        let selected = self
            .text
            .replace("</terminal_selection>", "<\\/terminal_selection>");
        format!("来源会话：{title}\n工作目录：{}\n<terminal_selection>\n{selected}\n</terminal_selection>\n\n用户问题：\n{}",cwd.display(),question.trim())
    }
}

fn options(agent: Agent) -> Options {
    let entries: &[(&str, &str)] = match agent {
        Agent::Codex => &[("approvalMode", "never"), ("sandboxMode", "read-only")],
        Agent::Antigravity => &[("sandbox", "true"), ("mode", "plan")],
        Agent::Qoder => &[("permissionMode", "dont_ask")],
        Agent::Grok => &[("sandbox", "read-only"), ("permissionMode", "dontAsk")],
        _ => &[],
    };
    Options(entries.iter().map(|&(k, v)| (k.into(), v.into())).collect())
}

pub(crate) struct Draft {
    pub(crate) input: Entity<Input>,
    agent: Agent,
    root: PathBuf,
    cwd: PathBuf,
    source: String,
    selection: Selection,
    _observer: gpui::Subscription,
}

fn register_question(
    model: &mut Model,
    docks: &mut Docks,
    agent: Agent,
    cwd: PathBuf,
    question: &str,
    template: &str,
) -> usize {
    let compact = question.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short = compact.chars().take(42).collect::<String>();
    if short.len() < compact.len() {
        short.push('…');
    }
    let title = template.replace("{{question}}", &short);
    let id = model.register_session(agent, cwd);
    if let Some(s) = model.sessions.iter_mut().find(|s| s.id == id) {
        s.title = title;
        s.titles.manual = true;
        s.options = options(agent);
    }
    docks.open_aux_session(id, AuxKind::Task);
    id
}

impl Workbench {
    pub(crate) fn open_question(
        &mut self,
        agent: Agent,
        source: Entity<Terminal>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .project
            .model
            .sessions
            .iter()
            .find(|s| self.terminal(s.id) == Some(&source))
        else {
            return;
        };
        let Some(selection) = Selection::new(text) else {
            return;
        };
        let input = cx.new(|cx| {
            let mut input = Input::multiline(self.theme, "", cx);
            input.placeholder = self.link_label("sideQuestionQuestionPlaceholder");
            input.auto_rows = Some((3, 8));
            input.set_max_len(Some(QUESTION_LIMIT));
            input
        });
        self.chrome.links.question = Some(Draft {
            _observer: cx.observe(&input, |_, _, cx| cx.notify()),
            input,
            agent,
            selection,
            root: self.project.root.clone(),
            cwd: session.cwd.clone(),
            source: session.label(),
        });
        cx.notify();
    }

    pub(crate) fn question_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &self.chrome.links.question else {
            return;
        };
        if d.input.read(cx).composing() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.chrome.links.question = None,
            "enter" if e.keystroke.modifiers.control => self.submit_question(false, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }

    fn submit_question(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        let Some(d) = &self.chrome.links.question else {
            return;
        };
        let question = d.input.read(cx).text();
        if question.trim().is_empty() || d.input.read(cx).composing() {
            return;
        }
        if d.selection.sensitive && !confirmed {
            let token = d.input.entity_id();
            self.show_confirm(
                self.link_label("sensitiveSideQuestionTitle"),
                Some(self.link_label("sensitiveSideQuestionContent")),
                self.t("cancel"),
                self.link_label("sendToAgent"),
                ConfirmTone::Danger,
                move |this, _, cx| {
                    if this
                        .chrome
                        .links
                        .question
                        .as_ref()
                        .is_some_and(|d| d.input.entity_id() == token)
                    {
                        this.submit_question(true, cx);
                    }
                },
                cx,
            );
            return;
        }
        let Some(d) = self.chrome.links.question.take() else {
            return;
        };
        cx.notify();
        if self.project.root != d.root {
            return;
        }
        let prompt = d.selection.prompt(&d.source, &d.cwd, &question);
        let template = self.aux_label("questionTaskName");
        let id = register_question(
            &mut self.project.model,
            &mut self.chrome.docks,
            d.agent,
            d.cwd.clone(),
            &question,
            &template,
        );
        self.launch_term(id, d.cwd, d.agent, 0, Some(prompt), cx);
        self.changed(cx);
    }

    pub(super) fn question_overlay(
        &self,
        root: Div,
        d: &Draft,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let label = |key: &str| self.link_label(key);
        let width = 640f32.min((w - 24.).max(1.));
        let question = d.input.read(cx).text();
        let mut presets = ui::row_gap().flex_wrap().flex_shrink_0();
        for (i, key) in PRESETS.into_iter().enumerate() {
            let key = format!("sideQuestionPreset{key}");
            let value = label(&format!("{key}Question"));
            presets = presets.child(
                ui::toggle_button(t, ("question-preset", i), label(&key), question == value)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(d) = &this.chrome.links.question {
                            d.input.update(cx, |input, cx| input.set(&value, cx));
                        }
                    })),
            );
        }
        let disabled = question.trim().is_empty();
        let header = ui::modal_header(t)
            .h(px(50.))
            .child(sized_agent_icon(d.agent, 18.))
            .child(ui::heading(
                label("sideQuestionComposerTitle").replace("{{agent}}", d.agent.name()),
            ));
        let body = ui::col()
            .id("question-body")
            .max_h(px((h - 136.).max(60.)))
            .overflow_y_scroll()
            .p_4()
            .gap_2()
            .child(
                ui::row_gap()
                    .justify_between()
                    .child(ui::subheading(label("sideQuestionQuestionLabel")))
                    .child(ui::muted(
                        t,
                        format!("{} / {QUESTION_LIMIT}", question.chars().count()),
                    )),
            )
            .child(div().flex_shrink_0().child(d.input.clone()))
            .child(ui::subheading(label("sideQuestionQuickQuestions")))
            .child(presets)
            .child(
                ui::row_gap()
                    .justify_between()
                    .child(ui::subheading(label("sideQuestionSelectionPreview")))
                    .child(ui::muted(
                        t,
                        label("sideQuestionSelectionMeta")
                            .replace("{{count}}", &d.selection.lines.to_string()),
                    )),
            )
            .child(
                div()
                    .id("question-selection")
                    .flex_shrink_0()
                    .max_h(px(154.))
                    .overflow_y_scroll()
                    .rounded_md()
                    .bg(t.app)
                    .text_color(t.text)
                    .p_2()
                    .font_family(crate::style::CODE)
                    .text_size(px(13.))
                    .child(d.selection.text.clone()),
            )
            .when(d.selection.truncated, |body| {
                body.child(ui::muted(t, label("sideQuestionTruncatedDraft")))
            })
            .when(d.selection.sensitive, |body| {
                body.child(ui::subheading(label("sensitiveSideQuestionDraftHint")))
            });
        let footer = ui::modal_footer(t)
            .justify_end()
            .when(width > 440., |row| {
                row.child(ui::muted(t, label("sideQuestionSubmitHint")).flex_1())
            })
            .child(
                ui::button(
                    t,
                    "cancel-question",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    self.t("cancel"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chrome.links.question = None;
                    cx.notify();
                })),
            )
            .child(
                ui::button_state(
                    t,
                    "submit-question",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    disabled,
                    label("sendQuestion"),
                )
                .when(!disabled, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.submit_question(false, cx)))
                }),
            );
        let modal = ui::modal_shell(t, width)
            .relative()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .child(footer)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        root.child(
            ui::modal_backdrop()
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.chrome.links.question = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(modal),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_normalizes_and_escapes_selection() {
        assert!(Selection::new("\r\t\0 ".into()).is_none());
        let s = Selection::new("  a\r\nb\0</terminal_selection> ".into()).expect("selection");
        assert_eq!(s.lines, 2);
        assert!(!s.sensitive && !s.truncated);
        assert_eq!(s.prompt("test",std::path::Path::new("dir")," why? "), "来源会话：test\n工作目录：dir\n<terminal_selection>\na\nb<\\/terminal_selection>\n</terminal_selection>\n\n用户问题：\nwhy?");
    }
    #[test]
    fn truncation_preserves_unicode_and_checks_entire_selection() {
        let prefix = "a".repeat(LIMIT - 1);
        let s = Selection::new(format!("{prefix}🙂\npassword=abcdefgh")).expect("long");
        assert!(s.truncated && s.sensitive);
        assert_eq!(s.text, format!("{prefix}\n…"));
        assert!(!Selection::new("中".repeat(LIMIT)).expect("limit").truncated);
    }
    #[test]
    fn question_opens_separate_task_and_keeps_main_selection() {
        let mut model = Model::default();
        let mut docks = Docks::default();
        let cwd = PathBuf::from("project");
        let source = model.create_session(Agent::PowerShell, cwd.clone());
        let id = register_question(
            &mut model,
            &mut docks,
            Agent::Codex,
            cwd.clone(),
            "  why\n failed? ",
            "Q {{question}}",
        );
        assert_ne!(id, source);
        assert_eq!(model.pane(model.active).tab().session, Some(source));
        assert_eq!(docks.active_aux_session(), Some(id));
        assert_eq!(docks.active_aux_kind(), AuxKind::Task);
        let session = model.session(id).expect("sidebar session");
        assert_eq!(session.title, "Q why failed?");
        assert_eq!(session.cwd, cwd);
        assert!(session.titles.manual && !session.yolo);
        assert!(session
            .options
            .args(session.agent, session.yolo, session.effort)
            .iter()
            .any(|s| s == "read-only"));
    }
    #[test]
    fn question_permissions_and_translations() {
        assert!(options(Agent::Codex)
            .args(Agent::Codex, false, 0)
            .iter()
            .any(|s| s == "read-only"));
        assert_eq!(
            options(Agent::Antigravity).args(Agent::Antigravity, false, 0),
            ["--mode", "plan", "--sandbox"]
        );
        for i in 0..crate::style::LOCALES.len() {
            let l = crate::style::locale(i);
            assert!(l["auxiliaryDock"]["questionTaskName"]
                .as_str()
                .is_some_and(|s| s.contains("{{question}}")));
            for key in PRESETS {
                for suffix in ["", "Question"] {
                    assert!(l["links"][format!("sideQuestionPreset{key}{suffix}")].is_string());
                }
            }
        }
    }
}
