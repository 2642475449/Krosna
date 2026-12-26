use super::*;
use crate::{
    model::Agent,
    notifications::{
        self, RemoteCredentialStatus, RemoteField, RemotePayload, REMOTE_THRESHOLDS, SOUND_OPTIONS,
        SYSTEM_THRESHOLDS, TERMINAL_THRESHOLDS,
    },
    shell::{bitmap, symbol, tip},
    ui::{
        self, button as ui_button, button_state, modal_backdrop, modal_footer, modal_header,
        modal_shell, tokens, ButtonVariant, ControlSize,
    },
};
use gpui::{MouseButton, Rgba};

const PROVIDERS: [(&str, bool); 5] = [
    ("feishu", true),
    ("dingtalk", false),
    ("wechat", false),
    ("qq", false),
    ("telegram", false),
];

fn provider_icon(id: &str) -> &'static str {
    macro_rules! svg {
        ($name:literal) => {
            include_str!(concat!(
                "../../../assets/remote-notification-icons/",
                $name,
                ".svg"
            ))
        };
    }
    match id {
        "dingtalk" => svg!("dingtalk"),
        "wechat" => svg!("wechat"),
        "qq" => svg!("qq"),
        "telegram" => svg!("telegram"),
        _ => svg!("feishu"),
    }
}

#[derive(Clone)]
pub(crate) struct WebhookModal {
    pub(crate) webhook: Entity<Input>,
    pub(crate) secret: Entity<Input>,
    enable_on_save: bool,
    secret_revision: u64,
    pub(crate) focus_init: bool,
    error: Option<String>,
}

#[derive(Default)]
pub(crate) struct NotificationSettingsState {
    status: Option<RemoteCredentialStatus>,
    loading: bool,
    status_revision: u64,
    saving: bool,
    testing: bool,
    diagnosing: bool,
    diagnosis: Option<(bool, bool)>,
    confirm_clear: bool,
    notice: Option<(bool, String)>,
    pub(crate) modal: Option<WebhookModal>,
    modal_fade: ui::motion::DialogFade<WebhookModal>,
}

impl NotificationSettingsState {
    pub(crate) fn modal_open(&self) -> bool {
        self.modal.is_some()
    }
    pub(crate) fn modal_saving(&self) -> bool {
        self.saving
    }
    pub(crate) fn modal_composing(&self, cx: &gpui::App) -> bool {
        self.modal
            .as_ref()
            .is_some_and(|m| m.webhook.read(cx).composing() || m.secret.read(cx).composing())
    }
}

impl Workbench {
    pub(crate) fn notifications_changed(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.database.save_notifications(&self.project.preferences) {
            self.failure = Some(e);
            let _ = self
                .database
                .load_notifications(&mut self.project.preferences);
        } else {
            self.share(cx, |other, _| {
                let from = &self.project.preferences;
                let to = &mut other.project.preferences;
                to.system_notification = from.system_notification;
                to.sound_enabled = from.sound_enabled;
                to.notifications.clone_from(&from.notifications);
            });
        }
        cx.notify();
    }

    fn publish_remote_status(&mut self, status: RemoteCredentialStatus, cx: &mut Context<Self>) {
        let apply = |state: &mut NotificationSettingsState| {
            state.status_revision += 1;
            state.loading = false;
            state.status = Some(status.clone());
            state.confirm_clear = false;
        };
        apply(&mut self.tools.notif_state);
        self.share(cx, |other, _| apply(&mut other.tools.notif_state));
    }

    pub(crate) fn load_remote_notification_status(&mut self, cx: &mut Context<Self>) {
        if self.tools.notif_state.loading {
            return;
        }
        self.tools.notif_state.loading = true;
        let revision = self.tools.notif_state.status_revision;
        let epoch = self.epoch;
        let task = cx.background_spawn(async { notifications::feishu_status() });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || revision != this.tools.notif_state.status_revision {
                    return;
                }
                this.tools.notif_state.loading = false;
                match res {
                    Ok(status) => this.tools.notif_state.status = Some(status),
                    Err(e) => {
                        let msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["loadFailed"])
                                .replace("{{error}}", &e);
                        this.tools.notif_state.notice = Some((true, msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn open_webhook_modal(&mut self, enable_on_save: bool, cx: &mut Context<Self>) {
        let f = &self.labels["prefs"]["notifications"]["feishu"];
        let webhook_ph = label(&f["webhookPlaceholder"]);
        let secret_configured = self
            .tools
            .notif_state
            .status
            .as_ref()
            .is_some_and(|s| s.signing_secret_configured);
        let secret_ph = label(
            &f[if secret_configured {
                "signingSecretKeepPlaceholder"
            } else {
                "signingSecretPlaceholder"
            }],
        );
        let webhook = cx.new(|cx| {
            let mut v = Input::new(self.theme, "", cx);
            v.secret = true;
            v.placeholder = webhook_ph;
            v
        });
        let secret = cx.new(|cx| {
            let mut v = Input::new(self.theme, "", cx);
            v.secret = true;
            v.placeholder = secret_ph;
            v
        });
        self.tools.pref_menu = None;
        self.tools.notif_state.confirm_clear = false;
        cx.observe(&webhook, |_, _, cx| cx.notify()).detach();
        self.tools.notif_state.modal = Some(WebhookModal {
            secret_revision: secret.read(cx).revision(),
            webhook,
            secret,
            enable_on_save,
            focus_init: true,
            error: None,
        });
        cx.notify();
    }

    pub(crate) fn save_webhook_modal(&mut self, cx: &mut Context<Self>) {
        if self.tools.notif_state.saving {
            return;
        }
        let Some(modal) = &self.tools.notif_state.modal else {
            return;
        };
        let webhook_url = modal.webhook.read(cx).text().trim().to_owned();
        if webhook_url.is_empty()
            || !self
                .tools
                .notif_state
                .status
                .as_ref()
                .is_some_and(|s| s.secure_storage_available)
        {
            return;
        }
        let secret_text = modal.secret.read(cx).text();
        let signing_secret = if modal.secret.read(cx).revision() == modal.secret_revision {
            None
        } else {
            Some(secret_text)
        };
        let input = modal.webhook.clone();
        let enable_on_save = modal.enable_on_save;
        self.tools.notif_state.saving = true;
        if let Some(m) = &mut self.tools.notif_state.modal {
            m.error = None;
        }
        let epoch = self.epoch;
        let task = cx.background_spawn(async move {
            notifications::feishu_save(&webhook_url, signing_secret.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.notif_state.saving = false;
                if !this.tools.notif_state.modal.as_ref().is_some_and(|m| m.webhook == input) {
                    if let Ok(status) = res { this.publish_remote_status(status, cx); }
                    cx.notify();
                    return;
                }
                match res {
                    Ok(status) => {
                        this.publish_remote_status(status, cx);
                        this.tools.notif_state.modal = None;
                        if enable_on_save {
                            this.project.preferences.notifications.remote_enabled = true;
                            this.notifications_changed(cx);
                        }
                        let ok_msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["saved"]);
                        this.tools.notif_state.notice = Some((false, ok_msg));
                    }
                    Err(e) => {
                        let err_msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["saveFailed"])
                                .replace("{{error}}", &e);
                        if let Some(m) = &mut this.tools.notif_state.modal {
                            m.error = Some(err_msg);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn clear_webhook_credentials(&mut self, cx: &mut Context<Self>) {
        self.tools.notif_state.confirm_clear = false;
        let epoch = self.epoch;
        let task = cx.background_spawn(async { notifications::feishu_clear() });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                match res {
                    Ok(status) => {
                        this.publish_remote_status(status, cx);
                        this.project.preferences.notifications.remote_enabled = false;
                        this.notifications_changed(cx);
                        let msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["cleared"]);
                        this.tools.notif_state.notice = Some((false, msg));
                    }
                    Err(e) => {
                        let msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["clearFailed"])
                                .replace("{{error}}", &e);
                        this.tools.notif_state.notice = Some((true, msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn test_remote_notification(&mut self, cx: &mut Context<Self>) {
        if self.tools.notif_state.testing
            || !self
                .tools
                .notif_state
                .status
                .as_ref()
                .is_some_and(|s| s.configured)
        {
            return;
        }
        self.tools.notif_state.testing = true;
        self.tools.notif_state.notice = None;
        let f = &self.labels["prefs"]["notifications"]["feishu"];
        let payload = RemotePayload {
            event_type: "test".into(),
            title: label(&f["testCardTitle"]),
            fields: vec![
                RemoteField {
                    label: label(&f["testCardChannel"]),
                    value: label(&f["channelName"]),
                },
                RemoteField {
                    label: label(&f["testCardStatus"]),
                    value: label(&f["testCardSuccess"]),
                },
            ],
        };
        let proxy = self.project.preferences.network_proxy.clone();
        let epoch = self.epoch;
        let task = cx.background_spawn(async move { notifications::feishu_send(&payload, &proxy) });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.notif_state.testing = false;
                match res {
                    Ok(()) => {
                        let msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["testSent"]);
                        this.tools.notif_state.notice = Some((false, msg));
                    }
                    Err(e) => {
                        let msg =
                            label(&this.labels["prefs"]["notifications"]["remote"]["testFailed"])
                                .replace("{{error}}", &e);
                        this.tools.notif_state.notice = Some((true, msg));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn threshold_label(&self, key: &str, in_notif: bool) -> String {
        if in_notif {
            label(&self.labels["prefs"]["notifications"]["threshold"][key])
        } else {
            label(&self.labels["prefs"]["notificationThreshold"][key])
        }
    }

    fn notif_select(
        &self,
        menu_key: &'static str,
        width: f32,
        options: Vec<(usize, String)>,
        value: usize,
        on_select: impl Fn(&mut Workbench, usize, &mut Context<Workbench>) + Copy + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let open = self.tools.pref_menu == Some(menu_key);
        let current = options
            .iter()
            .find(|(v, _)| *v == value)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| value.to_string());
        let mut box_ = select_trigger_box(t, open)
            .min_w(px(width))
            .w(px(width))
            .child(
                self.preference_trigger(menu_key, options.iter().position(|o| o.0 == value), cx)
                    .child(div().flex_1().truncate().child(current))
                    .child(crate::ui::select_arrow(open, 12.)),
            );
        if self.chrome.dropdown.key() == Some(menu_key) {
            let mut list = select_dropdown(
                t,
                gpui::SharedString::from(format!("notif-opts-{menu_key}")),
                self.preference_height(240.),
            )
            .w(px(width));
            for (v, text) in options {
                let active = v == value;
                list = list.child(
                    crate::ui::list_row(t, (menu_key, v), active, 30.).rounded_none().flex_shrink_0()
                        .child(div().flex_1().truncate().child(text))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tools.pref_menu = None;
                            on_select(this, v, cx);
                            this.notifications_changed(cx);
                        })),
                );
            }
            let target = gpui::Bounds::new(
                gpui::point(px(-1.), px(0.)),
                gpui::size(px(width), px(tokens::CONTROL_COMPACT_H + 2.)),
            );
            box_ = box_.child(self.preference_dropdown(list, target, false, open, cx));
        }
        box_
    }

    fn tag_pill(&self, text: String, tone: Option<Rgba>) -> Div {
        let t = self.theme;
        let (bg, fg, border) = match tone {
            Some(c) => (Rgba { a: 0.12, ..c }, c, Rgba { a: 0.35, ..c }),
            None => (t.hover, t.muted, t.border),
        };
        div()
            .px_2()
            .py(px(2.))
            .rounded(px(tokens::RADIUS_SEGMENT))
            .bg(bg)
            .border_1()
            .border_color(border)
            .text_size(px(tokens::TEXT_LABEL))
            .text_color(fg)
            .child(text)
    }

    pub(super) fn notifications_settings(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let prefs = &self.labels["prefs"];
        let g = &prefs["general"];
        let n = &prefs["notifications"];
        let remote_l = &n["remote"];
        let feishu_l = &n["feishu"];
        let term_l = &n["terminalCompletion"];
        let sounds_l = &self.labels["sounds"];
        let p = &self.project.preferences;
        let np = &p.notifications;
        let state = &self.tools.notif_state;
        let configured = state.status.as_ref().is_some_and(|s| s.configured);
        let endpoint_hint = state
            .status
            .as_ref()
            .and_then(|s| s.endpoint_hint.clone())
            .unwrap_or_default();

        // 1. 通知渠道
        let mut remote_controls = row().gap_3();
        if state.loading {
            remote_controls = remote_controls.child(ui::muted(t, self.t("loading")));
        } else {
            remote_controls = remote_controls.child(self.tag_pill(
                label(
                    &remote_l[if configured {
                        "configured"
                    } else {
                        "notConfigured"
                    }],
                ),
                configured.then_some(t.green),
            ));
            if !np.remote_enabled {
                remote_controls = remote_controls.child(
                    ui_button(
                        t,
                        "remote-quick-config",
                        ButtonVariant::Secondary,
                        ControlSize::Compact,
                        label(
                            &remote_l[if configured {
                                "editConfig"
                            } else {
                                "configure"
                            }],
                        ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_webhook_modal(!configured, cx);
                    })),
                );
            }
        }
        remote_controls = remote_controls.child(
            toggle(t, "remote-notification-toggle", np.remote_enabled).when(!state.loading, |d| {
                d.on_click(cx.listener(move |this, _, _, cx| {
                    let enabling = !this.project.preferences.notifications.remote_enabled;
                    if enabling && !configured {
                        this.open_webhook_modal(true, cx);
                    } else {
                        this.project.preferences.notifications.remote_enabled = enabling;
                        this.notifications_changed(cx);
                    }
                }))
            }),
        );

        let channels_block = block(t, label(&n["channels"]))
            .child(item(
                t,
                label(&g["systemNotification"]),
                String::new(),
                toggle(t, "system-notification", p.system_notification).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.project.preferences.system_notification =
                            !this.project.preferences.system_notification;
                        this.notifications_changed(cx);
                    },
                )),
            ))
            .child(item(
                t,
                label(&remote_l["channelName"]),
                String::new(),
                remote_controls,
            ));

        // 2. 触发策略
        let sys_opts: Vec<_> = SYSTEM_THRESHOLDS
            .iter()
            .map(|&(ms, k, in_n)| (ms, self.threshold_label(k, in_n)))
            .collect();
        let mut policy_block = block(t, label(&n["triggerPolicy"])).child(item(
            t,
            label(&n["systemThreshold"]),
            String::new(),
            self.notif_select(
                "notif-sys-threshold",
                140.,
                sys_opts,
                np.system_threshold_ms,
                |this, v, _| this.project.preferences.notifications.system_threshold_ms = v,
                cx,
            ),
        ));
        if np.remote_enabled {
            let remote_opts: Vec<_> = REMOTE_THRESHOLDS
                .iter()
                .map(|&(ms, k, in_n)| (ms, self.threshold_label(k, in_n)))
                .collect();
            policy_block = policy_block.child(item(
                t,
                label(&n["remoteThreshold"]),
                String::new(),
                self.notif_select(
                    "notif-remote-threshold",
                    140.,
                    remote_opts,
                    np.remote_threshold_ms,
                    |this, v, _| this.project.preferences.notifications.remote_threshold_ms = v,
                    cx,
                ),
            ));
            for (idx, (key, enabled)) in [
                ("completed", np.remote_events.completed),
                ("error", np.remote_events.error),
                ("waiting", np.remote_events.waiting),
                ("permission", np.remote_events.permission),
            ]
            .into_iter()
            .enumerate()
            {
                policy_block = policy_block.child(item(
                    t,
                    label(&n["events"][key]),
                    String::new(),
                    toggle(t, ("remote-evt", idx), enabled).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let ev = &mut this.project.preferences.notifications.remote_events;
                            match idx {
                                0 => ev.completed = !ev.completed,
                                1 => ev.error = !ev.error,
                                2 => ev.waiting = !ev.waiting,
                                _ => ev.permission = !ev.permission,
                            }
                            this.notifications_changed(cx);
                        },
                    )),
                ));
            }
        }

        // 3. 终端命令
        let active_session = self
            .project
            .model
            .pane(self.project.model.active)
            .tab()
            .session
            .and_then(|id| self.project.model.session(id));
        let (status_key, reason_key, status_tone) = match active_session {
            None => ("noActiveTerminal", "noActiveTerminalDesc", None),
            Some(s)
                if s.agent == Agent::PowerShell
                    && s.shell_id
                        .as_deref()
                        .is_none_or(|id| id == "powershell") =>
            {
                match self
                    .terminal(s.id)
                    .map(|term| term.read(cx))
                    .filter(|term| term.status.running())
                    .map(|term| term.integration)
                {
                    Some("available") => ("available", "available", Some(t.green)),
                    Some("pending") => ("pending", "pending", None),
                    Some(reason) => ("unavailable", reason, None),
                    None => ("unavailable", "terminal-closed", None),
                }
            }
            Some(_) => ("unavailable", "unsupported-shell", None),
        };
        let status_desc = if active_session.is_none() {
            label(&term_l[reason_key])
        } else {
            label(&term_l["statusReason"][reason_key])
        };
        let term_opts: Vec<_> = TERMINAL_THRESHOLDS
            .iter()
            .map(|&(ms, k, in_n)| (ms, self.threshold_label(k, in_n)))
            .collect();
        let mut terminal_block = block(t, label(&term_l["section"])).child(item(
            t,
            label(&term_l["enabled"]),
            String::new(),
            toggle(t, "term-completion-enabled", np.terminal_completion_enabled).on_click(
                cx.listener(|this, _, _, cx| {
                    this.project
                        .preferences
                        .notifications
                        .terminal_completion_enabled = !this
                        .project
                        .preferences
                        .notifications
                        .terminal_completion_enabled;
                    this.notifications_changed(cx);
                }),
            ),
        ));
        if np.terminal_completion_enabled {
            terminal_block = terminal_block.child(item(
                t,
                label(&term_l["threshold"]),
                String::new(),
                self.notif_select(
                    "notif-term-threshold",
                    140.,
                    term_opts,
                    np.terminal_completion_threshold_ms,
                    |this, v, _| {
                        this.project
                            .preferences
                            .notifications
                            .terminal_completion_threshold_ms = v
                    },
                    cx,
                ),
            ));
        }
        terminal_block = terminal_block.child(item(
            t,
            label(&term_l["integrationStatus"]),
            status_desc,
            self.tag_pill(label(&term_l["status"][status_key]), status_tone),
        ));

        // 4. 远程通知配置（仅启用远程通知时显示，与旧版 NotificationsPage.tsx:409 一致）
        let provider_open = self.tools.pref_menu == Some("notif-provider");
        let mut provider_select = select_trigger_box(t, provider_open)
            .min_w(px(164.))
            .w(px(164.))
            .child(
                self.preference_trigger("notif-provider", Some(0), cx)
                    .child(
                        row()
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .child(bitmap(provider_icon("feishu"), 16.))
                            .child(
                                div()
                                    .truncate()
                                    .child(label(&remote_l["providers"]["feishu"])),
                            ),
                    )
                    .child(crate::ui::select_arrow(provider_open, 12.)),
            );
        if self.chrome.dropdown.key() == Some("notif-provider") {
            let mut list = select_dropdown(t, "notif-provider-list", self.preference_height(220.)).w(px(196.));
            for (idx, (id, supported)) in PROVIDERS.into_iter().enumerate() {
                let text = if supported {
                    label(&remote_l["providers"][id])
                } else {
                    format!(
                        "{} · {}",
                        label(&remote_l["providers"][id]),
                        label(&remote_l["comingSoon"])
                    )
                };
                list = list.child(
                    row()
                        .id(("provider", idx))
                        .h(px(30.))
                        .px_3()
                        .gap_2()
                        .when(supported, |d| {
                            d.bg(t.active).cursor_pointer().on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.tools.pref_menu = None;
                                    cx.notify();
                                },
                            ))
                        })
                        .when(!supported, |d| d.opacity(0.45).cursor_default())
                        .child(bitmap(provider_icon(id), 16.))
                        .child(div().flex_1().truncate().child(text)),
                );
            }
            let target = gpui::Bounds::new(
                gpui::point(px(-1.), px(0.)),
                gpui::size(px(164.), px(tokens::CONTROL_COMPACT_H + 2.)),
            );
            provider_select = provider_select.child(self.preference_dropdown(list, target, false, provider_open, cx));
        }
        let webhook_desc = if configured {
            format!("{}：{}", label(&feishu_l["currentWebhook"]), endpoint_hint)
        } else {
            label(&remote_l["notConfigured"])
        };
        let mut webhook_actions = row().gap_2().flex_wrap();
        webhook_actions = webhook_actions
            .child(
                ui_button(
                    t,
                    "webhook-edit",
                    ButtonVariant::Secondary,
                    ControlSize::Compact,
                    label(
                        &remote_l[if configured {
                            "editConfig"
                        } else {
                            "configure"
                        }],
                    ),
                )
                .on_click(cx.listener(|this, _, _, cx| this.open_webhook_modal(false, cx))),
            )
            .child(
                button_state(
                    t,
                    "webhook-test",
                    ButtonVariant::Secondary,
                    ControlSize::Compact,
                    !configured || state.testing,
                    row()
                        .gap_1()
                        .child(if state.testing {
                            crate::ui::rotating_icon(
                                gpui::svg()
                                    .data(include_bytes!("../voice/loading.svg").as_slice())
                                    .size(px(12.))
                                    .text_color(t.tertiary),
                            )
                            .into_any_element()
                        } else {
                            symbol("bell", 13.).into_any_element()
                        })
                        .child(label(&remote_l["sendTest"])),
                )
                .when(configured && !state.testing, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.test_remote_notification(cx)))
                }),
            );
        if configured {
            if state.confirm_clear {
                webhook_actions = webhook_actions
                    .child(
                        ui_button(
                            t,
                            "webhook-clear-confirm",
                            ButtonVariant::Danger,
                            ControlSize::Compact,
                            label(&self.labels["common"]["confirm"]),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.clear_webhook_credentials(cx))),
                    )
                    .child(
                        ui_button(
                            t,
                            "webhook-clear-cancel",
                            ButtonVariant::Secondary,
                            ControlSize::Compact,
                            label(&self.labels["common"]["cancel"]),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tools.notif_state.confirm_clear = false;
                            cx.notify();
                        })),
                    );
            } else {
                webhook_actions = webhook_actions.child(
                    ui_button(
                        t,
                        "webhook-clear",
                        ButtonVariant::Danger,
                        ControlSize::Compact,
                        label(&remote_l["clear"]),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.notif_state.confirm_clear = true;
                        cx.notify();
                    })),
                );
            }
        }

        // 5. 提示音
        let sound_opts: Vec<_> = SOUND_OPTIONS
            .iter()
            .enumerate()
            .map(|(i, k)| (i, label(&sounds_l[k])))
            .collect();
        let sound_idx = |name: &str| SOUND_OPTIONS.iter().position(|k| *k == name).unwrap_or(0);
        let mut sound_block = block(t, label(&g["sound"])).child(item(
            t,
            label(&g["sound"]),
            String::new(),
            toggle(t, "sound-enabled", p.sound_enabled).on_click(cx.listener(|this, _, _, cx| {
                this.project.preferences.sound_enabled = !this.project.preferences.sound_enabled;
                this.notifications_changed(cx);
            })),
        ));
        if p.sound_enabled {
            let preview_tip = label(&g["previewSound"]);
            for (idx, (menu_key, label_key, current_name)) in [
                (
                    "sound-complete",
                    "taskComplete",
                    np.sound_task_complete.as_str(),
                ),
                ("sound-error", "error", np.sound_error.as_str()),
                ("sound-waiting", "waitingEvent", np.sound_waiting.as_str()),
            ]
            .into_iter()
            .enumerate()
            {
                let play_name = current_name.to_owned();
                sound_block = sound_block.child(
                    row()
                        .px_4()
                        .h(px(48.))
                        .when(idx == 0, |d| d.border_t_1().border_color(t.card_border))
                        .justify_between()
                        .child(
                            row()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    div()
                                        .text_color(t.text)
                                        .child(symbol("notification-volume", 14.)),
                                )
                                .child(div().truncate().child(label(&sounds_l[label_key]))),
                        )
                        .child(
                            row()
                                .gap_2()
                                .child(self.notif_select(
                                    menu_key,
                                    220.,
                                    sound_opts.clone(),
                                    sound_idx(current_name),
                                    move |this, v, _| {
                                        let chosen = SOUND_OPTIONS
                                            .get(v)
                                            .copied()
                                            .unwrap_or("resolve")
                                            .to_owned();
                                        let n = &mut this.project.preferences.notifications;
                                        match idx {
                                            0 => n.sound_task_complete = chosen,
                                            1 => n.sound_error = chosen,
                                            _ => n.sound_waiting = chosen,
                                        }
                                    },
                                    cx,
                                ))
                                .child(
                                    ui::icon_button(
                                        t,
                                        ("preview-sound", idx),
                                        ControlSize::IconSm,
                                        symbol("notification-preview", 15.),
                                    )
                                    .text_color(t.muted)
                                    .tooltip(tip(preview_tip.clone(), t))
                                    .on_click(cx.listener(
                                        move |_, _, _, _| {
                                            notifications::preview_sound(play_name.clone());
                                        },
                                    )),
                                ),
                        ),
                );
            }
        }

        let mut root = column()
            .flex_none()
            .gap_5()
            .when_some(state.notice.as_ref(), |d, (is_err, msg)| {
                let c = if *is_err { t.danger } else { t.green };
                d.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(px(tokens::RADIUS_OVERLAY))
                        .bg(Rgba { a: 0.10, ..c })
                        .border_1()
                        .border_color(Rgba { a: 0.35, ..c })
                        .text_size(px(tokens::TEXT_LABEL))
                        .text_color(c)
                        .child(msg.clone()),
                )
            })
            .child(channels_block)
            .child(policy_block)
            .child(terminal_block);
        if np.remote_enabled {
            root = root.child(
                block(t, label(&remote_l["configuration"]))
                    .child(item(
                        t,
                        label(&remote_l["provider"]),
                        String::new(),
                        provider_select,
                    ))
                    .child(item(
                        t,
                        label(&feishu_l["webhook"]),
                        webhook_desc,
                        webhook_actions,
                    )),
            );
        }
        let mut log = vec![
            format!(
                "1. {} · {}",
                label(&g["systemNotification"]),
                self.admin_text(if p.system_notification { "on" } else { "off" })
            ),
            format!(
                "2. {} · {}",
                label(&g["sound"]),
                self.admin_text(if p.sound_enabled { "on" } else { "off" })
            ),
        ];
        if let Some((registered, sent)) = state.diagnosis {
            log.push(format!(
                "3. AppUserModelId · {}",
                self.admin_text(if registered { "registered" } else { "missing" })
            ));
            log.push(format!(
                "4. {}",
                self.admin_text(if sent { "ok" } else { "failed" })
            ));
        }
        root.child(sound_block).child(
            block(t, self.admin_text("diag")).child(item(
                t,
                self.admin_text("test"),
                log.join("\n"),
                button(
                    t,
                    "notification-test",
                    self.admin_text(if state.diagnosing { "busy" } else { "test" }),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.tools.notif_state.diagnosing {
                        return;
                    }
                    this.tools.notif_state.diagnosing = true;
                    this.tools.notif_state.diagnosis = None;
                    let epoch = this.epoch;
                    let body = this.admin_text("diag");
                    let task = cx
                        .background_spawn(async move { notifications::diagnose("Krosna", &body) });
                    cx.spawn(async move |this, cx| {
                        let result = task.await;
                        let _ = this.update(cx, |this, cx| {
                            if this.epoch != epoch {
                                return;
                            }
                            this.tools.notif_state.diagnosing = false;
                            this.tools.notif_state.diagnosis = Some(result);
                            cx.notify();
                        });
                    })
                    .detach();
                    cx.notify();
                })),
            )),
        )
    }

    pub(crate) fn notification_webhook_modal(
        &mut self,
        window: &gpui::Window,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = &mut self.tools.notif_state;
        if self.tools.page != Some(crate::style::Command::Settings) {
            state.modal_fade = Default::default();
            return None;
        }
        state
            .modal_fade
            .update(state.modal.clone(), window, cx.reduce_motion());
        self.tools
            .notif_state
            .modal_fade
            .render(|modal| self.webhook_dialog(modal, w, h, cx))
    }

    fn webhook_dialog(&self, modal: &WebhookModal, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let state = &self.tools.notif_state;
        let t = self.theme;
        let n = &self.labels["prefs"]["notifications"];
        let remote_l = &n["remote"];
        let feishu_l = &n["feishu"];
        let width = 520f32.min((w - 24.).max(260.));
        let title = label(&remote_l["modalTitle"])
            .replace("{{provider}}", &label(&remote_l["providers"]["feishu"]));
        let status = state.status.as_ref();
        let secure_ok = status.is_some_and(|s| s.secure_storage_available);
        let webhook_val = modal.webhook.read(cx).text();
        let can_save = !state.saving && !webhook_val.trim().is_empty() && secure_ok;
        let field_label = |text| crate::ui::field_label(t, text, crate::ui::FieldSize::Label);
        let header = modal_header(t)
            .px_5()
            .py_3()
            .justify_between()
            .child(ui::heading(title))
            .when(!state.saving, |d| {
                d.child(
                    ui::icon_button(
                        t,
                        "close-webhook-modal",
                        ControlSize::IconSm,
                        symbol("close", 13.),
                    )
                    .text_color(t.muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.notif_state.modal = None;
                        cx.notify();
                    })),
                )
            });
        let mut body = column()
            .id("webhook-modal-body")
            .flex_1()
            .overflow_y_scroll()
            .p_5()
            .gap_4()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .bg(t.hover)
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(label(&feishu_l["securityHint"])),
            );
        if let Some(hint) = status
            .filter(|s| s.configured)
            .and_then(|s| s.endpoint_hint.as_ref())
        {
            body = body.child(
                row()
                    .justify_between()
                    .text_size(px(tokens::TEXT_LABEL))
                    .child(
                        div()
                            .text_color(t.tertiary)
                            .child(label(&feishu_l["currentWebhook"])),
                    )
                    .child(ui::mono(t, hint.clone()).text_color(t.text)),
            );
        }
        body = body
            .child(
                column()
                    .gap(px(6.))
                    .child(field_label(label(&feishu_l["webhook"])))
                    .child(modal.webhook.clone()),
            )
            .child(
                column()
                    .gap(px(6.))
                    .child(field_label(label(&feishu_l["signingSecret"])))
                    .child(modal.secret.clone()),
            );
        if !secure_ok && !state.loading {
            body = body.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .bg(Rgba {
                        a: 0.10,
                        ..t.yellow
                    })
                    .border_1()
                    .border_color(Rgba {
                        a: 0.40,
                        ..t.yellow
                    })
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.yellow)
                    .child(label(&feishu_l["secureStorageUnavailable"])),
            );
        }
        if let Some(err) = &modal.error {
            body = body.child(ui::form_error(t, err.clone()));
        }
        let footer = modal_footer(t)
            .justify_end()
            .child(
                button_state(
                    t,
                    "cancel-webhook-modal",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    state.saving,
                    label(&self.labels["common"]["cancel"]),
                )
                .when(!state.saving, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| {
                        this.tools.notif_state.modal = None;
                        cx.notify();
                    }))
                }),
            )
            .child(
                button_state(
                    t,
                    "save-webhook-modal",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    !can_save,
                    label(&self.labels["common"]["save"]),
                )
                .when(can_save, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.save_webhook_modal(cx)))
                }),
            );
        let shell = modal_shell(t, width)
            .relative()
            .flex()
            .flex_col()
            .max_h(px((h - 32.).max(200.)))
            .child(header)
            .child(body)
            .child(footer);
        modal_backdrop()
            .flex()
            .items_center()
            .justify_center()
            .when(!state.saving, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.tools.notif_state.modal = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            })
            .child(shell.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
    }
}
