use super::*;
use crate::{
    agent_panel::ORDER,
    agent_runner::AgentTextRunError,
    agents::AGENT_DEFINITIONS,
    network_proxy,
    shell::{symbol, tip, MenuTrigger},
    ui::{self, tokens, Toast},
};
use gpui::{FontWeight, Rgba};

fn can_apply(original: u64, current: u64, composing: bool) -> bool {
    !composing && current == original
}

impl Workbench {
    fn commit_agent(&self) -> Option<crate::model::Agent> {
        self.project
            .preferences
            .git
            .agent
            .or_else(|| self.default_cli())
    }

    pub(super) fn commit_ai_controls(
        &self,
        changed: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        let settings = &self.project.preferences.git;
        let index = if settings.selected < settings.profiles.len() {
            settings.selected
        } else {
            0
        };
        let agent = self.commit_agent();
        let pending = self.tools.generating_commit;
        let disabled = pending
            || !changed
            || self.tools.git_busy
            || agent.is_none()
            || settings.profiles.is_empty();
        let hint = match (pending, agent, settings.profiles.get(index)) {
            (true, _, _) => self.t("gitGenerateCommitMessageLoading"),
            (_, None, _) => self.t("gitGenerateCommitMessageAgentRequired"),
            (_, _, None) => self.t("gitCommitMessageProfileRequired"),
            (_, Some(agent), Some(profile)) => format!(
                "{} · {} · {}",
                self.t("gitGenerateCommitMessage"),
                agent.name(),
                profile.name
            ),
        };
        let group_bg = Rgba { a: 0.55, ..t.hover };
        let mut generate = ui::row()
            .id("git-ai")
            .justify_center()
            .h(px(22.))
            .min_w(px(22.))
            .px(px(6.))
            .rounded_l(px(tokens::RADIUS_CONTROL))
            .text_size(px(tokens::TEXT_MICRO))
            .font_weight(FontWeight::SEMIBOLD)
            .tooltip(tip(hint.clone(), t))
            .child(if pending {
                ui::rotating_icon(
                    gpui::svg()
                        .data(include_bytes!("../voice/loading.svg").as_slice())
                        .size(px(12.))
                        .text_color(t.tertiary),
                )
                .into_any_element()
            } else {
                self.t("gitGenerateShort").into_any_element()
            });
        generate = if disabled {
            generate
                .cursor_default()
                .text_color(t.tertiary)
                .opacity(0.6)
        } else {
            generate
                .cursor_pointer()
                .text_color(t.accent)
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .on_click(cx.listener(move |this, _, _, cx| this.generate_commit(index, cx)))
        };
        let mut profiles = ui::row()
            .id("git-ai-profiles")
            .justify_center()
            .h(px(22.))
            .w(px(22.))
            .rounded_r(px(tokens::RADIUS_CONTROL))
            .tooltip(tip(
                if disabled {
                    hint
                } else {
                    self.t("gitChooseCommitMessageProfile")
                },
                t,
            ))
            .child(symbol("down", 10.));
        profiles = if disabled {
            profiles
                .cursor_default()
                .text_color(t.tertiary)
                .opacity(0.6)
        } else {
            profiles
                .cursor_pointer()
                .text_color(t.muted)
                .hover(move |s| s.bg(t.hover).text_color(t.text))
                .map(|d| self.menu_button(d, MenuTrigger::Profiles, cx))
        };
        ui::row()
            .id("commit-ai-actions")
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex_shrink_0()
            .rounded(px(tokens::RADIUS_CONTROL))
            .bg(group_bg)
            .child(generate)
            .child(profiles)
    }

    pub(crate) fn generate_commit(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.tools.generating_commit || self.tools.git_busy {
            return;
        }
        let Some(repo) = self.tools.git.as_ref().filter(|r| !r.changes.is_empty()) else {
            return;
        };
        let Some(profile) = self.project.preferences.git.profiles.get(index).cloned() else {
            return;
        };
        let Some(id) = self
            .commit_agent()
            .and_then(|a| ORDER.iter().position(|v| *v == a))
            .map(|i| AGENT_DEFINITIONS[i].id)
        else {
            return;
        };
        let root = repo.root.to_string_lossy().into_owned();
        let stamp = repo.stamp.clone();
        let epoch = self.epoch;
        let original = self.commit_input().read(cx).revision();
        let proxy = self.project.preferences.network_proxy.clone();
        self.tools.generating_commit = true;
        cx.notify();
        let task = cx.background_spawn(async move {
            git::ai::git_generate_commit_message_sync(
                root,
                id.into(),
                profile.instructions,
                None,
                None,
                network_proxy::resolve_proxy(&proxy)?,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.generating_commit = false;
                let input = this.commit_input().read(cx);
                match result {
                    Err(err) => this.toast(Toast::Error, this.commit_error(err), cx),
                    Ok(_) if this.tools.git.as_ref().is_none_or(|r| r.stamp != stamp) => {
                        this.toast(Toast::Info, this.translated_error("stale"), cx);
                    }
                    Ok(_) if !can_apply(original, input.revision(), input.composing()) => {
                        this.toast(
                            Toast::Info,
                            this.t("gitGenerateCommitMessageDraftPreserved"),
                            cx,
                        );
                    }
                    Ok(message) => {
                        this.commit_input()
                            .update(cx, |input, cx| input.set_at_top(&message, cx));
                        this.toast(
                            Toast::Success,
                            this.t("gitGenerateCommitMessageSuccessWithProfile")
                                .replace("{{profile}}", &profile.name),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_error(&self, err: AgentTextRunError) -> String {
        let code = serde_json::json!(err.code);
        let key = code.as_str().unwrap_or("processFailed");
        let reason = self.labels["gitGenerationErrors"][key]
            .as_str()
            .unwrap_or_default()
            .replace("{{attempts}}", &err.attempts.to_string());
        let mut parts = vec![self.t("gitGenerateCommitMessageFailed"), reason];
        if key == "processFailed" {
            if let Some(exit) = err.exit_code {
                parts.push(
                    self.t("gitGenerationExitCode")
                        .replace("{{code}}", &exit.to_string()),
                );
            }
        }
        if matches!(key, "invalidInput" | "unavailable" | "processFailed") {
            parts.extend(err.detail);
        }
        parts.push(self.t("gitGenerateCommitMessageRetryHint"));
        parts.join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unchanged_drafts_accept_generated_messages() {
        assert!(can_apply(1, 1, false));
        assert!(!can_apply(1, 2, false));
        assert!(!can_apply(1, 1, true));
    }
    #[test]
    fn commit_controls_and_errors_are_localized() {
        for i in 0..3 {
            let labels = crate::style::locale(i);
            for key in [
                "gitGenerateShort",
                "gitGenerateCommitMessage",
                "gitGenerateCommitMessageDraftPreserved",
                "gitChooseCommitMessageProfile",
                "gitCommitMessageProfileDefault",
                "gitCommitShortcut",
                "stale",
            ] {
                assert!(labels[key].is_string(), "{i} {key}");
            }
            assert!(labels["gitGenerationErrors"]["processFailed"].is_string());
        }
    }
}
