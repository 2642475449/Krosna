use crate::ui::Toast;
use crate::{
    agents::{self, AGENT_DEFINITIONS as DEFS},
    upgrade_core::{self, AgentUpgradePlan},
    Workbench,
};
use gpui::{AppContext, Context};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

mod versions {
    include!("../../shared/commands/agent_versions_core.rs");

    pub(super) fn latest(
        id: &str,
        proxy: &crate::network_proxy::NetworkProxySettings,
    ) -> Result<String, String> {
        let source = version_source(id)?;
        let client = crate::network_proxy::https_client(proxy, std::time::Duration::from_secs(12))?;
        let mut result = Err("Invalid version response".to_owned());
        for url in source.urls {
            result = client
                .get(url)
                .header("User-Agent", "Krosna version check")
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.text())
                .map_err(|e| e.to_string())
                .and_then(|body| match source.format {
                    VersionFormat::JsonField(field) => parse_version(
                        &serde_json::from_str(&body).map_err(|e| e.to_string())?,
                        field,
                    ),
                    VersionFormat::PlainText => parse_plain_text_version(&body),
                });
            if result.is_ok() {
                break;
            }
        }
        result
    }
}

#[derive(Default)]
pub(crate) enum VersionCheck {
    #[default]
    Missing,
    Checking,
    Ready(String, std::time::Instant),
    Failed,
}

impl VersionCheck {
    fn needs_check(&self, force: bool) -> bool {
        match self {
            Self::Checking => false,
            Self::Ready(_, at) => force || at.elapsed() >= Duration::from_secs(1800),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpgradeIntent {
    Preview,
    Install,
}

pub struct Update {
    pub index: usize,
    pub plan: Option<AgentUpgradePlan>,
    pub choice: Option<usize>,
    pub status: &'static str,
    pub cancel: Option<Arc<AtomicBool>>,
    pub log: String,
}
impl Drop for Update {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Update {
    fn new(index: usize, intent: UpgradeIntent) -> Self {
        Self {
            index,
            plan: None,
            status: match intent {
                UpgradeIntent::Preview => "loading",
                UpgradeIntent::Install => "starting",
            },
            choice: None,
            cancel: None,
            log: String::new(),
        }
    }

    pub fn installing(&self) -> bool {
        matches!(self.status, "starting" | "running")
    }

    pub fn busy(&self) -> bool {
        self.installing() || self.status == "loading"
    }

    fn accept_plan(&mut self, plan: AgentUpgradePlan) -> bool {
        let install = self.status == "starting";
        self.choice = plan.strategies.iter().position(|s| {
            plan.confidence == "high" && s.available && s.id == plan.recommended_strategy_id
        });
        self.plan = Some(plan);
        self.status = "idle";
        install && self.choice.is_some()
    }

    pub fn stop(&self) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::SeqCst);
        }
    }
    fn append(&mut self, text: &str) {
        self.log.push_str(text);
        if self.log.len() > 8192 {
            let mut start = self.log.len() - 8192;
            while !self.log.is_char_boundary(start) {
                start += 1;
            }
            self.log.drain(..start);
        }
    }
}
fn plan(i: usize) -> Result<AgentUpgradePlan, String> {
    let id = DEFS[i].id;
    let path = agents::find_agent_executable(id)?;
    if !std::path::Path::new(&path).is_absolute() {
        return Err("PATH".into());
    }
    upgrade_core::strategies(id, &path)
}
fn outcome(
    before: Option<&str>,
    after: Option<&str>,
    success: bool,
    cancelled: bool,
) -> &'static str {
    if cancelled {
        "cancelled"
    } else if !success || after.is_none() {
        "failed"
    } else if before == after {
        "succeeded_unchanged"
    } else {
        "succeeded"
    }
}
impl Workbench {
    pub(crate) fn check_agent_versions(&mut self, force: bool, cx: &mut Context<Self>) {
        for (i, def) in DEFS.into_iter().enumerate() {
            if !self.agent_panel.versions[i].needs_check(force) {
                continue;
            }
            self.agent_panel.versions[i] = VersionCheck::Checking;
            let proxy = self.project.preferences.network_proxy.clone();
            let (tx, rx) = async_channel::bounded(1);
            // 最新版本查询与本地 PATH、额度探测互不阻塞。
            if std::thread::Builder::new()
                .name(format!("version-{}", def.id))
                .spawn(move || {
                    let _ = tx.send_blocking(versions::latest(def.id, &proxy));
                })
                .is_err()
            {
                self.agent_panel.versions[i] = VersionCheck::Failed;
                continue;
            }
            cx.spawn(async move |this, cx| {
                let result = rx.recv().await;
                let _ = this.update(cx, |this, cx| {
                    this.agent_panel.versions[i] = match result {
                        Ok(Ok(value)) => VersionCheck::Ready(value, std::time::Instant::now()),
                        _ => VersionCheck::Failed,
                    };
                    this.finish_agent_refresh(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(crate) fn finish_agent_refresh(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.agent_panel;
        if !p.notify_refresh || p.checking() {
            return;
        }
        p.notify_refresh = false;
        let a = &self.labels["prefs"]["agents"];
        let (kind, msg) = if p.rows.iter().any(Option::is_none) {
            (Toast::Error, &a["refreshFailed"])
        } else if p.versions.iter().any(|v| matches!(v, VersionCheck::Failed)) {
            (Toast::Warning, &a["updates"]["failed"])
        } else {
            (Toast::Success, &a["refreshSuccess"])
        };
        self.toast(kind, msg.as_str().unwrap_or_default().to_owned(), cx);
    }

    pub(crate) fn prepare_update(&mut self, i: usize, intent: UpgradeIntent, cx: &mut Context<Self>) {
        let p = &mut self.agent_panel;
        if p.update.as_ref().is_some_and(Update::busy) {
            return;
        }
        if intent == UpgradeIntent::Install {
            if p.pending != 0 {
                return;
            }
            p.details = None;
            self.tools.pref_menu = None;
        }
        p.update = Some(Update::new(i, intent));
        cx.notify();
        let task = cx.background_spawn(async move { plan(i) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(u) = this
                    .agent_panel
                    .update
                    .as_mut()
                    .filter(|u| u.index == i && matches!(u.status, "starting" | "loading"))
                {
                    match result {
                        Ok(plan) => {
                            if u.accept_plan(plan) {
                                this.start_update(i, cx);
                            } else if intent == UpgradeIntent::Install {
                                let msg = this.labels["prefs"]["agents"]["upgrade"]["lowConfidence"]
                                    .as_str().unwrap_or_default().to_owned();
                                this.toast(Toast::Warning, msg, cx);
                            }
                        }
                        Err(e) => {
                            u.status = "failed";
                            u.log = e;
                            let msg = this.labels["prefs"]["agents"]["upgrade"]["planFailed"]
                                .as_str()
                                .unwrap_or_default()
                                .replace("{{error}}", &u.log);
                            this.toast(Toast::Error, msg, cx);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn start_update(&mut self, i: usize, cx: &mut Context<Self>) {
        let p = &mut self.agent_panel;
        let Some(u) = p
            .update
            .as_mut()
            .filter(|u| u.index == i && u.status == "idle")
        else {
            return;
        };
        let Some(view) = u.plan.as_ref() else { return };
        let Some(selected) = u
            .choice
            .and_then(|i| view.strategies.get(i))
            .filter(|s| s.available)
        else {
            return;
        };
        let path = view.executable_path.clone();
        let id = selected.id.clone();
        let preview = selected.command_preview.clone();
        let before = p.rows[i].as_ref().and_then(|r| r.version.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        u.cancel = Some(cancel.clone());
        u.status = "running";
        let direct = self.project.preferences.disable_proxy;
        let labels = &self.labels["prefs"]["agents"]["upgrade"];
        let failed = labels["failedHint"].as_str().unwrap_or_default().to_owned();
        let verify = labels["verificationFailed"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        cx.notify();
        let (send, recv) = async_channel::bounded::<String>(64);
        let task = cx.background_spawn(async move {
            let result = (|| {
                let live = plan(i)?;
                if live.executable_path != path {
                    return Err("PATH changed".to_string());
                }
                let strategy = live
                    .strategies
                    .into_iter()
                    .find(|s| s.available && s.id == id && s.command_preview == preview)
                    .ok_or("Upgrade strategy changed")?;
                if cancel.load(Ordering::SeqCst) {
                    return Ok((None, false));
                }
                upgrade_core::run_upgrade(
                    strategy,
                    |cmd| {
                        if direct {
                            for k in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"] {
                                cmd.env_remove(k);
                            }
                        }
                    },
                    &cancel,
                    Duration::from_secs(300),
                    |_, chunk| {
                        let _ = send.try_send(chunk.chars().take(2048).collect());
                    },
                )
            })();
            drop(send);
            let after = agents::inspect_agent(&DEFS[i], crate::usage_cache::now_ms());
            let status = outcome(
                before.as_deref(),
                after.version.as_deref(),
                matches!(result, Ok((Some(0), false))),
                cancel.load(Ordering::SeqCst),
            );
            let detail = match result {
                Ok((_, true)) => Some(failed.replace("{{code}}", "300s").replace("{{error}}", "")),
                Ok((Some(0), false)) => after.version.is_none().then_some(verify),
                Ok((code, false)) => Some(
                    failed
                        .replace("{{code}}", &code.map(|n| n.to_string()).unwrap_or_default())
                        .replace("{{error}}", ""),
                ),
                Err(error) => Some(error),
            };
            (status, detail, after)
        });
        cx.spawn(async move |this, cx| {
            while let Ok(chunk) = recv.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(u) = &mut this.agent_panel.update {
                        u.append(&chunk);
                        cx.notify();
                    }
                });
            }
            let (status, error, after) = task.await;
            let _ = this.update(cx, |this, cx| {
                let panel = &mut this.agent_panel;
                let version = after.version.clone().unwrap_or_default();
                panel.rows[i] = Some(after);
                if let Some(u) = &mut panel.update {
                    u.status = status;
                    u.cancel = None;
                    if let Some(e) = error.filter(|_| status != "cancelled") {
                        u.append("\n");
                        u.append(&e);
                    }
                }
                let (kind, key) = match status {
                    "succeeded" => (Toast::Success, "toastSucceeded"),
                    "succeeded_unchanged" => (Toast::Warning, "toastUnchanged"),
                    "cancelled" => (Toast::Info, "rowCancelled"),
                    _ => (Toast::Error, "toastFailed"),
                };
                let message = this.labels["prefs"]["agents"]["upgrade"][key]
                    .as_str()
                    .unwrap_or_default()
                    .replace("{{name}}", DEFS[i].name)
                    .replace("{{version}}", &version);
                this.toast(kind, message, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[test]
fn only_direct_upgrade_starts_a_reliable_available_method() {
    for (intent, confidence, available, starts) in [
        (UpgradeIntent::Install, "high", true, true),
        (UpgradeIntent::Preview, "high", true, false),
        (UpgradeIntent::Install, "low", true, false),
        (UpgradeIntent::Install, "high", false, false),
    ] {
        let mut update = Update::new(0, intent);
        assert!(update.busy());
        assert_eq!(update.installing(), intent == UpgradeIntent::Install);
        let mut plan = upgrade_core::strategies("claude", "/npm/claude.cmd").expect("plan");
        plan.confidence = confidence;
        plan.recommended_strategy_id = "npm".into();
        let npm = plan.strategies.iter().position(|s| s.id == "npm").expect("npm");
        plan.strategies[npm].available = available;
        assert_eq!(update.accept_plan(plan), starts);
        assert_eq!(update.choice, (confidence == "high" && available).then_some(npm));
        assert_eq!(update.status, "idle");
    }
}

#[test]
fn agent_version_checks_cache_only_success_and_skip_inflight_requests() {
    use std::time::Instant;
    assert!(VersionCheck::Missing.needs_check(false));
    assert!(VersionCheck::Failed.needs_check(false));
    assert!(!VersionCheck::Checking.needs_check(true));
    let ready = VersionCheck::Ready("1.2.3".into(), Instant::now());
    assert!(!ready.needs_check(false));
    assert!(ready.needs_check(true));
    let expired = VersionCheck::Ready("1.2.3".into(), Instant::now() - Duration::from_secs(1801));
    assert!(expired.needs_check(false));
}

#[test]
fn recheck_requires_a_readable_version_and_success() {
    assert_eq!(outcome(Some("1"), Some("2"), true, false), "succeeded");
    assert_eq!(
        outcome(Some("1"), Some("1"), true, false),
        "succeeded_unchanged"
    );
    assert_eq!(outcome(Some("1"), None, true, false), "failed");
    assert_eq!(outcome(None, Some("2"), false, false), "failed");
    assert_eq!(outcome(None, None, false, true), "cancelled");
}
