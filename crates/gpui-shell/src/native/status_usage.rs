use crate::{
    agent_panel::ORDER,
    agents,
    model::Agent,
    ui::row,
    usage_cache::now_ms,
    usage_quota::QuotaDetails,
    Workbench,
};
use gpui::{div, prelude::*, px, AnyElement, Context};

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
    pub fn rings(&self, agent: Agent, labels: &serde_json::Value) -> Vec<(String, u8)> {
        let Some(key) = key(agent) else { return Vec::new() };
        let common = &labels["codexUsage"];
        self.windows.iter().map(|w| {
            let mut title = format_window_title(w, &labels[key], &labels["quota"], common);
            if let Some(reset) = format_reset_time(w.reset_at, w.reset.as_deref(), common) {
                title.push_str(" · ");
                title.push_str(&reset);
            }
            (title, w.remaining)
        }).collect()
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
    pub(super) fn sync_agent_version(&mut self, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let active = m
            .pane(m.active)
            .tab()
            .session
            .and_then(|id| m.session(id))
            .map(|s| s.agent);
        if self.agent_panel.version_agent == active {
            return;
        }
        self.agent_panel.version_agent = active;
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
    }
    pub(super) fn agent_version(&self, width: f32) -> Option<AnyElement> {
        let a = self.agent_panel.version_agent?;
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
    let mut values = d.rings(Agent::Claude, &serde_json::Value::Null).into_iter().map(|(_, v)| v).collect::<Vec<_>>();
    values.sort();
    assert_eq!(values, [0, 87]);
    assert!(Snapshot::default().rings(Agent::Claude, &serde_json::Value::Null).is_empty());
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
