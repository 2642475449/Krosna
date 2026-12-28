use crate::{
    agent_panel::ORDER,
    agents,
    model::Agent,
    shell::{agent_icon, symbol},
    tools::settings::agent_view::ring,
    ui::{popup_surface, row},
    usage_cache::now_ms,
    usage_quota::QuotaDetails,
    Workbench,
};
use gpui::{div, prelude::*, px, relative, AnyElement, Context, FontWeight};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Meter {
    active: Option<Agent>,
    data: Snapshot,
    loading: bool,
    pub(super) open: bool,
    watch: Option<gpui::Task<()>>,
    close: Option<gpui::Task<()>>,
}

#[derive(Default)]
pub(crate) struct Snapshot {
    windows: Vec<Window>,
    updated: i64,
    plan: Vec<String>,
    balances: Vec<String>,
    account: Option<String>,
    credits: Option<u32>,
    stale: bool,
}
struct Window {
    name: String,
    scope: Option<String>,
    period_key: Option<String>,
    minutes: u32,
    remaining: u8,
    reset_at: Option<i64>,
    reset: Option<String>,
}
fn percent(v: f64) -> u8 {
    v.round().clamp(0., 100.) as u8
}
fn date(ms: i64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| {
        d.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    })
}
fn parse_reset_ms(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|d| d.timestamp_millis())
}
fn format_window_title(
    w: &Window,
    agent: &serde_json::Value,
    quota: &serde_json::Value,
    common: &serde_json::Value,
) -> String {
    let label = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    if let (Some(scope), Some(period_key)) = (&w.scope, &w.period_key) {
        let localized_scope = match scope.as_str() {
            "Claude and GPT" => {
                let s = label(&agent["claudeAndGpt"]);
                if s.is_empty() { scope.clone() } else { s }
            }
            _ => scope.clone(),
        };
        let localized_period = match period_key.as_str() {
            "session" => label(&common["session"]),
            "weekly" => label(&common["weekly"]),
            "monthly" => label(&quota["monthly"]),
            _ => String::new(),
        };
        let right = if localized_period.is_empty() {
            period_key.as_str()
        } else {
            localized_period.as_str()
        };
        return format!("{localized_scope} · {right}");
    }
    let period = match w.minutes {
        0 => String::new(),
        10080 => label(&quota["weekly"]),
        43200 => label(&quota["monthly"]),
        n if n % 1440 == 0 => label(&quota["days"]).replace("{{value}}", &(n / 1440).to_string()),
        n if n % 60 == 0 => label(&quota["hours"]).replace("{{value}}", &(n / 60).to_string()),
        n => label(&quota["minutes"]).replace("{{value}}", &n.to_string()),
    };
    if period.is_empty() {
        w.name.clone()
    } else {
        format!("{} {period}", w.name).trim().to_string()
    }
}
fn format_reset_time(
    reset_at: Option<i64>,
    raw: Option<&str>,
    common: &serde_json::Value,
) -> Option<String> {
    let label = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    let formatted = reset_at.and_then(date).or_else(|| raw.map(str::to_owned));
    formatted.map(|t| label(&common["resetsAt"]).replace("{{time}}", &t))
}
impl Snapshot {
    pub fn rings(&self) -> Vec<(String, u8)> {
        self.windows
            .iter()
            .map(|w| {
                (
                    if w.name.is_empty() {
                        format!("{} min", w.minutes)
                    } else {
                        w.name.clone()
                    },
                    w.remaining,
                )
            })
            .collect()
    }
    fn add(&mut self, provider: &str, q: QuotaDetails) {
        let prefix = if provider.is_empty() {
            String::new()
        } else {
            format!("{provider} · ")
        };
        if let Some(p) = q.plan_type {
            self.plan.push(format!("{prefix}{p}"))
        }
        for b in q.balances {
            if let Some(v) = b.balance {
                self.balances.push(format!("{prefix}{v}"))
            } else if b.unlimited {
                self.balances.push(format!("{prefix}∞"))
            }
        }
        for w in q.quota_windows {
            let name = w.label.or(w.bucket_name).unwrap_or_else(|| {
                if w.window_minutes == 0 {
                    w.id
                } else {
                    String::new()
                }
            });
            let reset_at = w
                .resets_at
                .or_else(|| w.reset_description.as_deref().and_then(parse_reset_ms));
            self.windows.push(Window {
                name: format!("{prefix}{name}"),
                scope: None,
                period_key: None,
                minutes: w.window_minutes,
                remaining: percent(100. - w.used_percent),
                reset_at,
                reset: if reset_at.is_some() {
                    None
                } else {
                    w.reset_description
                },
            });
        }
    }
}
pub(crate) fn read(agent: Agent, force: bool) -> Snapshot {
    let now = now_ms();
    let mut data = Snapshot::default();
    macro_rules! load {
        ($query:expr) => {{
            let Ok(res) = $query else { return data };
            let q = res.snapshot;
            data.updated = if q.status == "unavailable" {
                0
            } else {
                q.updated_at
            };
            data.stale = q.status == "error";
            q
        }};
    }
    match agent {
        Agent::Codex => {
            let q = load!(crate::codex_rate_limits::query_usage(now, Some(force)));
            data.account = q.account_label;
            data.credits = q.rate_limit_reset_credits.map(|r| r.available_count);
            data.add("", q.quota);
        }
        Agent::Grok => {
            let q = load!(crate::grok_usage::query_usage(now, Some(force)));
            data.add("", q.quota);
        }
        Agent::Claude => {
            if let Some((updated, q)) = crate::claude_meter::snapshot() {
                data.updated = updated;
                data.add("", q)
            }
        }
        Agent::OpenCode => {
            let q = load!(crate::opencode_usage::query_usage(
                now,
                Some(force),
                None,
                Ok
            ));
            for a in q.accounts {
                data.add(&a.provider, a.quota)
            }
        }
        Agent::Antigravity => {
            let q = load!(crate::antigravity_usage::query_usage(now, Some(force)));
            for w in q.windows {
                let reset_at = w.reset_description.as_deref().and_then(parse_reset_ms);
                data.windows.push(Window {
                    name: format!("{} · {}", w.scope, w.window),
                    scope: Some(w.scope),
                    period_key: Some(w.window),
                    minutes: 0,
                    remaining: percent(w.remaining_percent),
                    reset_at,
                    reset: if reset_at.is_some() {
                        None
                    } else {
                        w.reset_description
                    },
                });
            }
        }
        Agent::Qoder => {
            let q = load!(crate::qoder_usage::query_usage(now, Some(force)));
            data.account = q.account_label;
            data.plan.extend(q.user_type);
            if let Some(v) = q
                .total_usage_percentage
                .or_else(|| q.user_quota.as_ref()?.percentage)
            {
                data.windows.push(Window {
                    name: agent.name().into(),
                    scope: None,
                    period_key: None,
                    minutes: 0,
                    remaining: percent(100. - v),
                    reset_at: q.expires_at,
                    reset: None,
                });
            }
            if let Some(v) = q.user_quota.and_then(|b| b.remaining) {
                data.balances.push(v.to_string())
            }
        }
        _ => {}
    }
    data
}

fn key(agent: Agent) -> Option<&'static str> {
    Some(match agent {
        Agent::Codex => "codexUsage",
        Agent::Claude => "claudeUsage",
        Agent::OpenCode => "opencodeUsage",
        Agent::Antigravity => "antigravityUsage",
        Agent::Grok => "grokUsage",
        Agent::Qoder => "qoderUsage",
        _ => return None,
    })
}
impl Workbench {
    pub(super) fn prepare_meter(&mut self, cx: &mut Context<Self>) {
        // 冒烟窗口用临时会话数据走完整布局，不启动智能体或请求账号。
        self.project.model.sessions[0].agent = Agent::Codex;
        let mut data = Snapshot {
            updated: now_ms(),
            credits: Some(0),
            ..Default::default()
        };
        data.add("",crate::usage_quota::codex_rpc(&serde_json::json!({"rateLimits":{"planType":"test","primary":{"usedPercent":13,"windowDurationMins":10080},"credits":{"balance":"0"}}})));
        assert_eq!(data.windows[0].remaining, 87);
        self.agent_panel.meter = Meter {
            active: Some(Agent::Codex),
            data,
            ..Default::default()
        };
        assert!(self.agent_version(800.).is_some());
        assert!(self.meter_card(800., 540., cx).is_none());
        assert!(self.meter_button(800., cx).is_some());
        cx.notify();
    }
    pub(super) fn sync_meter(&mut self, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let active = m
            .pane(m.active)
            .tab()
            .session
            .and_then(|id| m.session(id))
            .map(|s| s.agent);
        if self.agent_panel.meter.active == active {
            return;
        }
        self.agent_panel.meter = Meter {
            active,
            ..Default::default()
        };
        let Some(a) = active else { return };
        let Some(i) = ORDER.iter().position(|&x| x == a) else {
            return;
        };
        if self.agent_panel.rows[i].is_none() {
            cx.spawn(async move |this, cx| {
                let info = cx
                    .background_spawn(async move {
                        agents::inspect_agent(&agents::AGENT_DEFINITIONS[i], now_ms())
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.agent_panel.rows[i].is_none() {
                        this.agent_panel.rows[i] = Some(info);
                        cx.notify()
                    }
                });
            })
            .detach();
        }
        if key(a).is_some() {
            self.refresh_meter(false, cx)
        }
    }
    fn refresh_meter(&mut self, force: bool, cx: &mut Context<Self>) {
        let meter = &mut self.agent_panel.meter;
        let Some(a) = meter.active else { return };
        if meter.loading {
            return;
        }
        meter.loading = true;
        meter.watch = Some(cx.spawn(async move |this, cx| {
            let data = cx.background_spawn(async move { read(a, force) }).await;
            if this
                .update(cx, |this, cx| {
                    let p = &mut this.agent_panel;
                    if p.meter.active != Some(a) {
                        return;
                    }
                    if let Some(i) = ORDER.iter().position(|&x| x == a) {
                        p.quota[i] = data.rings()
                    }
                    p.meter.data = data;
                    p.meter.loading = false;
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            cx.background_executor()
                .timer(Duration::from_secs(if a == Agent::Claude {
                    10
                } else {
                    60
                }))
                .await;
            let _ = this.update(cx, |this, cx| this.refresh_meter(false, cx));
        }));
    }
    pub(super) fn dismiss_meter(&mut self, cx: &mut Context<Self>) -> bool {
        let m = &mut self.agent_panel.meter;
        if !m.open {
            return false;
        }
        m.close = None;
        m.open = false;
        cx.notify();
        true
    }

    fn hover_meter(&mut self, over: bool, cx: &mut Context<Self>) {
        let m = &mut self.agent_panel.meter;
        if over {
            m.close = None;
            m.open = true;
            cx.notify()
        } else if m.open {
            m.close = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.agent_panel.meter.open = false;
                    cx.notify()
                });
            }));
        }
    }
    pub(super) fn agent_version(&self, width: f32) -> Option<AnyElement> {
        let a = self.agent_panel.meter.active?;
        let t = self.theme;
        let version = ORDER
            .iter()
            .position(|&x| x == a)
            .and_then(|i| self.agent_panel.rows[i].as_ref())
            .and_then(|r| r.version.as_deref());
        let label = row()
            .gap_2()
            .h_full()
            .px_1()
            .max_w(px((width * 0.35).min(320.)))
            .child(div().w(px(1.)).h(px(14.)).bg(t.border))
            .child(div().truncate().child(match version {
                Some(v) => {
                    let clean = v
                        .trim()
                        .strip_suffix(&format!(" ({})", a.name()))
                        .unwrap_or(v.trim());
                    format!("{} {clean}", a.name())
                }
                None => a.name().to_owned(),
            }));
        Some(label.into_any_element())
    }

    pub(super) fn meter_button(&self, width: f32, cx: &Context<Self>) -> Option<AnyElement> {
        let m = &self.agent_panel.meter;
        let a = m.active?;
        key(a)?;
        let t = self.theme;
        let open = m.open;
        let mut button = row()
            .id("meter-summary")
            .gap_2()
            .h_full()
            .rounded_md()
            .px_1()
            .hover(move |d| d.bg(t.hover))
            .child(crate::shell::sized_agent_icon(a, 20.));
        let max = if width < 680. { 1 } else { 4 };
        for (index, w) in m.data.windows.iter().take(max).enumerate() {
            button = button.child(
                div()
                    .id(gpui::SharedString::from(format!(
                        "quota-{a:?}-{index}-{}",
                        w.name
                    )))
                    .child(ring(t, w.remaining)),
            )
        }
        if m.data.windows.is_empty() {
            button = button.child(if m.loading {
                crate::ui::rotating_icon(
                    gpui::svg()
                        .data(include_bytes!("voice/loading.svg").as_slice())
                        .size(px(12.))
                        .text_color(t.muted),
                )
                .into_any_element()
            } else {
                "—".into_any_element()
            })
        }
        if m.data.windows.len() > max {
            button = button.child(format!("+{}", m.data.windows.len() - max))
        }
        Some(
            button
                .cursor_pointer()
                .on_hover(
                    cx.listener(move |this, over: &bool, _, cx| this.hover_meter(*over, cx)),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if open {
                            this.dismiss_meter(cx);
                        } else {
                            this.hover_meter(true, cx);
                        }
                    }),
                )
                .into_any_element(),
        )
    }

    pub(super) fn meter_card(
        &self,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let m = &self.agent_panel.meter;
        if !m.open {
            return None;
        }
        let a = m.active?;
        let status = &self.labels["statusBar"];
        let agent = &status[key(a)?];
        let quota = &status["quota"];
        let common = &status["codexUsage"];
        let label = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        let d = &m.data;
        let t = self.theme;
        let age = (now_ms() - d.updated).max(0) / 60000;
        let updated = if m.loading {
            label(&quota["loading"])
        } else if d.stale {
            label(&status["usage"]["stale"])
        } else if d.updated == 0 {
            label(&agent["pending"])
        } else if age == 0 {
            label(&common["updatedNow"])
        } else if age < 60 {
            label(&common["updatedMinutes"]).replace("{{minutes}}", &age.to_string())
        } else {
            label(&common["updatedHours"]).replace("{{hours}}", &(age / 60).to_string())
        };
        let mut body = crate::ui::col().p_3().gap_3().text_size(px(12.));
        for p in &d.plan {
            body = body.child(
                div()
                    .text_color(t.muted)
                    .child(format!("{} · {p}", label(&quota["plan"]))),
            )
        }
        if d.windows.is_empty() && d.balances.is_empty() && !m.loading {
            body = body.child(if d.updated == 0 || d.stale {
                label(&agent["unavailable"])
            } else {
                label(&quota["noQuota"])
            });
        }
        for w in &d.windows {
            let v = w.remaining;
            let title = format_window_title(w, agent, quota, common);
            let reset_text = format_reset_time(w.reset_at, w.reset.as_deref(), common);
            body = body.child(
                crate::ui::col()
                    .gap_2()
                    .flex_none()
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(div().text_color(t.muted).child(
                                label(&common["remaining"]).replace("{{value}}", &v.to_string()),
                            )),
                    )
                    .child(
                        div().h(px(6.)).rounded_full().bg(t.sidebar_border).child(
                            div()
                                .rounded_full()
                                .h_full()
                                .w(relative(v as f32 / 100.))
                                .bg(if v <= 15 {
                                    t.remove
                                } else if v <= 35 {
                                    t.yellow
                                } else {
                                    t.green
                                }),
                        ),
                    )
                    .when_some(reset_text, |el, r| {
                        el.child(div().text_color(t.muted).text_size(px(11.)).child(r))
                    }),
            );
        }
        for b in &d.balances {
            body = body.child(
                row()
                    .justify_between()
                    .child(label(&quota["credits"]))
                    .child(b.clone()),
            )
        }
        if let Some(n) = d.credits {
            body = body.child(
                div()
                    .border_t_1()
                    .border_color(t.border)
                    .pt_2()
                    .text_color(t.muted)
                    .child(label(&common["resetCredits"]).replace("{{count}}", &n.to_string())),
            )
        }
        if let Some(account) = &d.account {
            body = body.child(
                row()
                    .gap_2()
                    .justify_between()
                    .text_color(t.muted)
                    .child(label(&agent["account"]))
                    .child(div().truncate().child(account.clone())),
            )
        }
        let card = popup_surface(t)
            .bottom(px(crate::layout::STATUS + 4.))
            .left(px(6.))
            .w(px((width - 12.).clamp(1., 340.)))
            .id("meter-card")
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.dismiss_meter(cx);
            }))
            .on_hover(
                cx.listener(move |this, over: &bool, _, cx| this.hover_meter(*over, cx)),
            )
            .child(
                row()
                    .p_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(t.border)
                    .child(agent_icon(a))
                    .child(
                        crate::ui::col()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(label(&agent["title"])),
                            )
                            .child(div().text_size(px(11.)).text_color(t.muted).child(updated)),
                    )
                    .child(
                        row()
                            .id("meter-refresh")
                            .size(px(24.))
                            .rounded_md()
                            .justify_center()
                            .hover(move |s| s.bg(t.hover))
                            .cursor_pointer()
                            .child(if m.loading {
                                crate::ui::rotating_icon(
                                    gpui::svg()
                                        .data(include_bytes!("voice/loading.svg").as_slice())
                                        .size(px(13.))
                                        .text_color(t.muted),
                                )
                                .into_any_element()
                            } else {
                                symbol("reload", 15.).into_any_element()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_meter(true, cx);
                                cx.notify()
                            })),
                    ),
            )
            .child(
                div()
                    .id("meter-scroll")
                    .max_h(px((height - 132.).clamp(32., 480.)))
                    .overflow_y_scroll()
                    .child(body),
            );
        Some(card.into_any_element())
    }
}

#[test]
#[ignore = "local usage providers"]
fn local_status_providers() {
    for agent in [Agent::Antigravity, Agent::Codex] {
        let d = read(agent, false);
        eprintln!("{} windows={}", agent.name(), d.windows.len());
        assert!(!d.windows.is_empty());
    }
}
#[test]
fn distinguishes_zero_and_missing_quota() {
    assert_eq!(percent(100. - 10.7), 89);
    let mut d = Snapshot::default();
    d.add("",crate::usage_quota::claude_windows(&serde_json::json!({"five_hour":{"used_percentage":100},"seven_day":{"used_percentage":13}})));
    let mut values = d.rings().into_iter().map(|(_, v)| v).collect::<Vec<_>>();
    values.sort();
    assert_eq!(values, [0, 87]);
    assert!(Snapshot::default().rings().is_empty());
    assert_eq!(ORDER.iter().filter(|&&a| key(a).is_some()).count(), 6);
    assert!(key(Agent::PowerShell).is_none());
}

#[test]
fn localizes_antigravity_labels_and_reset_timestamps() {
    let agent = serde_json::json!({ "claudeAndGpt": "Claude 和 GPT" });
    let quota = serde_json::json!({ "monthly": "每月" });
    let common = serde_json::json!({
        "session": "会话",
        "weekly": "每周",
        "resetsSoon": "即将重置",
        "resetsInMinutes": "{{minutes}} 分钟后重置",
        "resetsInHours": "{{hours}} 小时后重置",
        "resetsInHoursMinutes": "{{hours}} 小时 {{minutes}} 分钟后重置",
        "resetsAt": "{{time}} 重置",
    });

    let gemini = Window {
        name: "Gemini · session".into(),
        scope: Some("Gemini".into()),
        period_key: Some("session".into()),
        minutes: 0,
        remaining: 88,
        reset_at: parse_reset_ms("2026-12-25T07:37:15Z"),
        reset: None,
    };
    assert_eq!(format_window_title(&gemini, &agent, &quota, &common), "Gemini · 会话");

    let claude = Window {
        name: "Claude and GPT · weekly".into(),
        scope: Some("Claude and GPT".into()),
        period_key: Some("weekly".into()),
        minutes: 0,
        remaining: 100,
        reset_at: None,
        reset: None,
    };
    assert_eq!(
        format_window_title(&claude, &agent, &quota, &common),
        "Claude 和 GPT · 每周"
    );

    let future = Window {
        name: "New · custom".into(),
        scope: Some("New".into()),
        period_key: Some("custom".into()),
        minutes: 0,
        remaining: 50,
        reset_at: None,
        reset: None,
    };
    assert_eq!(
        format_window_title(&future, &agent, &quota, &common),
        "New · custom"
    );

    let at = parse_reset_ms("2026-12-25T07:37:15Z").unwrap();
    let expected = chrono::DateTime::from_timestamp_millis(at)
        .unwrap()
        .with_timezone(&chrono::Local)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    assert_eq!(
        format_reset_time(Some(at), None, &common),
        Some(format!("{expected} 重置"))
    );
    assert_eq!(
        format_reset_time(None, Some("tomorrow"), &common).as_deref(),
        Some("tomorrow 重置")
    );
}
