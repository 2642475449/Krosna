use super::*;
use crate::ui::{self, ButtonVariant, ControlSize, FieldSize};
use git::Action;

#[derive(Clone)]
pub(crate) struct Form {
    key: &'static str,
    stamp: String,
    branch: String,
    options: Arc<Vec<(String, String)>>,
    selected: usize,
    name: Entity<Input>,
    url: Entity<Input>,
    error: Option<String>,
}

// 发布确认只展示目标主机和路径，避免把 URL 内的凭据带到弹窗。
fn display_target(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    format!("{scheme}://{host}{path}")
}

impl Form {
    pub(crate) fn focus(
        &self,
        fallback: &gpui::FocusHandle,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let name = self.name.focus_handle(cx);
        let url = self.url.focus_handle(cx);
        let target = match self.key {
            "gitAddRemote" if name.is_focused(w) => return,
            "gitAddRemote" | "gitManageRemote" => &url,
            _ => fallback,
        };
        if !target.is_focused(w) {
            target.focus(w, cx);
        }
    }
}

impl Workbench {
    pub(super) fn open_remote_form(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(repo) = &self.tools.git else { return };
        let mut options = Vec::new();
        if key == "gitSetUpstream" {
            options.extend(
                repo.remote_branches
                    .iter()
                    .map(|name| (name.clone(), String::new())),
            );
        } else if key != "gitAddRemote" {
            options.extend(repo.remotes.iter().map(|(name, url, push)| {
                (
                    name.clone(),
                    if key == "gitPublish" {
                        display_target(push)
                    } else {
                        if display_target(url) == *url {
                            url.clone()
                        } else {
                            String::new()
                        }
                    },
                )
            }));
        }
        let problem = if matches!(key, "gitPublish" | "gitSetUpstream")
            && !repo.branches.contains(&repo.branch)
        {
            Some("gitConnectRemoteDetached")
        } else if key != "gitAddRemote" && repo.remotes.is_empty() {
            Some("gitNoRemote")
        } else if key == "gitSetUpstream" && options.is_empty() {
            Some("gitNoRemoteBranches")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.toast(ui::Toast::Info, self.t(problem), cx);
            return;
        }
        let preferred = if key == "gitSetUpstream" {
            repo.upstream.as_deref()
        } else {
            repo.target
                .as_ref()
                .map(|(remote, _)| remote.as_str())
                .or(Some("origin"))
        };
        let selected = options
            .iter()
            .position(|(name, _)| Some(name.as_str()) == preferred)
            .unwrap_or(0);
        let initial = if repo.remotes.is_empty() {
            "origin"
        } else {
            ""
        };
        let url = options.get(selected).map_or("", |r| r.1.as_str());
        self.tools.remote_form = Some(Form {
            key,
            stamp: repo.stamp.clone(),
            branch: repo.branch.clone(),
            selected,
            name: cx.new(|cx| Input::new(self.theme, initial, cx)),
            url: cx.new(|cx| Input::new(self.theme, url, cx)),
            options: Arc::new(options),
            error: None,
        });
        cx.notify();
    }

    fn close_remote(&mut self, cx: &mut Context<Self>) {
        self.tools.remote_form = None;
        cx.notify();
    }

    fn submit_remote(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.tools.remote_form.as_ref() else {
            return;
        };
        if self.tools.git_busy {
            return;
        }
        if self
            .tools
            .git
            .as_ref()
            .is_none_or(|r| r.stamp != form.stamp)
        {
            self.close_remote(cx);
            self.toast(ui::Toast::Info, self.t("stale"), cx);
            return;
        }
        let name = form
            .options
            .get(form.selected)
            .map(|r| r.0.clone())
            .unwrap_or_else(|| form.name.read(cx).text().trim().to_owned());
        let url = form.url.read(cx).text().trim().to_owned();
        if matches!(form.key, "gitAddRemote" | "gitManageRemote")
            && (!git::valid_remote(&name, &url)
                || (form.key == "gitAddRemote"
                    && self
                        .tools
                        .git
                        .as_ref()
                        .is_some_and(|r| r.remotes.iter().any(|v| v.0 == name))))
        {
            let message = self.t("gitInvalidRemote");
            if let Some(form) = self.tools.remote_form.as_mut() {
                form.error = Some(message);
            }
            cx.notify();
            return;
        }
        let action = match form.key {
            "gitAddRemote" => Action::AddRemote(name, url),
            "gitManageRemote" => Action::SetRemoteUrl(name, url),
            "gitSetUpstream" => Action::SetUpstream(name),
            "gitPublish" => Action::Publish(name),
            _ => return,
        };
        self.close_remote(cx);
        self.git_run(action, cx);
    }

    pub(crate) fn remote_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(form) = &self.tools.remote_form else {
            return false;
        };
        if form.name.read(cx).composing() || form.url.read(cx).composing() {
            return false;
        }
        match key {
            "escape" => self.close_remote(cx),
            "tab" if form.key == "gitAddRemote" => {
                let name = form.name.focus_handle(cx);
                if name.is_focused(w) {
                    form.url.focus_handle(cx).focus(w, cx);
                } else {
                    name.focus(w, cx);
                }
            }
            "enter" if form.key != "gitPublish" => self.submit_remote(cx),
            _ => return false,
        }
        true
    }

    pub(crate) fn remote_modal(
        &self,
        form: &Form,
        layer: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let width = (w - 32.).clamp(280., 480.);
        let height = (h - 32.).clamp(200., 380.);
        let config = matches!(form.key, "gitAddRemote" | "gitManageRemote");
        let hint = match form.key {
            "gitPublish" => self.t("gitPublishHint").replace("{{branch}}", &form.branch),
            "gitSetUpstream" => format!("{} · {}", form.branch, self.t("gitUpstreamHint")),
            _ => self.t("gitConfigHint"),
        };
        let mut body = ui::col()
            .id("remote-body")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .p_5()
            .gap_2()
            .child(ui::muted(t, hint));
        if form.key == "gitAddRemote" {
            body = body
                .child(ui::field_label(
                    t,
                    self.t("gitRemoteName"),
                    FieldSize::Label,
                ))
                .child(form.name.clone());
        } else {
            let mut list = ui::col()
                .id("remote-options")
                .max_h(px(126.))
                .flex_shrink_0()
                .overflow_y_scroll();
            for (i, (name, _)) in form.options.iter().enumerate() {
                list = list.child(
                    ui::list_row(t, ("remote-option", i), form.selected == i, 31.)
                        .flex_shrink_0()
                        .child(div().flex_1().truncate().child(name.clone()))
                        .when(form.selected == i, |d| {
                            d.child(crate::shell::symbol("check", 14.))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = &mut this.tools.remote_form {
                                if let Some((_, url)) = form.options.get(i) {
                                    if form.selected != i {
                                        form.selected = i;
                                        form.url.update(cx, |v, cx| v.set(url, cx));
                                        form.error = None;
                                        cx.notify();
                                    }
                                }
                            }
                        })),
                );
            }
            body = body.child(list);
        }
        if config {
            body = body
                .child(ui::field_label(t, self.t("gitRemoteUrl"), FieldSize::Label))
                .child(form.url.clone());
        } else if form.key == "gitPublish" {
            if let Some((_, url)) = form.options.get(form.selected) {
                body = body.child(div().text_size(px(13.)).child(url.clone()));
            }
        }
        if let Some(message) = &form.error {
            body = body.child(ui::form_error(t, message.clone()));
        }
        let footer = ui::modal_footer(t)
            .flex_shrink_0()
            .justify_end()
            .child(
                ui::button(
                    t,
                    "remote-cancel",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    self.t("cancel"),
                )
                .on_click(cx.listener(|this, _, _, cx| this.close_remote(cx))),
            )
            .child(
                ui::button_state(
                    t,
                    "remote-save",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    self.tools.git_busy,
                    self.t(if config { "gitRemoteSave" } else { form.key }),
                )
                .on_click(cx.listener(|this, _, _, cx| this.submit_remote(cx))),
            );
        layer
            .child(ui::modal_backdrop().on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_remote(cx)),
            ))
            .child(
                ui::modal_shell(t, width)
                    .flex()
                    .flex_col()
                    .h(px(height))
                    .top(px((h - height) / 2.))
                    .left(px((w - width) / 2.))
                    .child(
                        ui::modal_header(t)
                            .flex_shrink_0()
                            .h(px(48.))
                            .child(ui::heading(self.t(form.key))),
                    )
                    .child(body)
                    .child(footer),
            )
    }
}

#[test]
fn publish_target_omits_credentials() {
    assert_eq!(
        display_target("https://user:password@example.invalid/a.git?token=test"),
        "https://example.invalid/a.git"
    );
    assert_eq!(
        display_target("git@example.invalid:a.git"),
        "git@example.invalid:a.git"
    );
}
