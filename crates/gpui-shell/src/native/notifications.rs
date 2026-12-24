//! GPUI 原生工作台系统通知、提示音合成播放与远程飞书 Webhook 通知（零新增依赖）。
use crate::{hook_ingest::CliActivity, network_proxy::NetworkProxySettings};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;
#[path = "notification_sounds.rs"]
mod sounds;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoticeKind {
    Completed,
    Attention,
    Error,
}

impl NoticeKind {
    pub(crate) fn meets_threshold(self, elapsed: Option<i64>, threshold: usize) -> bool {
        self != Self::Completed
            || elapsed
                .and_then(|n| usize::try_from(n).ok())
                .is_some_and(|n| n >= threshold)
    }
    pub(crate) fn from_activity(activity: CliActivity) -> Option<Self> {
        match activity {
            CliActivity::Completed { .. } => Some(Self::Completed),
            CliActivity::Permission | CliActivity::WaitingInput => Some(Self::Attention),
            CliActivity::Error => Some(Self::Error),
            _ => None,
        }
    }
}

pub(crate) const SOUND_OPTIONS: [&str; 16] = [
    "resolve", "query", "fault", "glass", "bloom", "pebble", "pulse", "signal", "slate", "aurora",
    "hush", "default", "waiting", "alert", "chime", "bell",
];

pub(crate) const SYSTEM_THRESHOLDS: [(usize, &str, bool); 5] = [
    (0, "immediate", false),
    (5_000, "sec5", false),
    (10_000, "sec10", false),
    (30_000, "sec30", false),
    (60_000, "min1", false),
];

pub(crate) const REMOTE_THRESHOLDS: [(usize, &str, bool); 5] = [
    (60_000, "min1", false),
    (300_000, "min5", true),
    (600_000, "min10", true),
    (1_800_000, "min30", true),
    (3_600_000, "hour1", true),
];

pub(crate) const TERMINAL_THRESHOLDS: [(usize, &str, bool); 5] = [
    (10_000, "sec10", false),
    (30_000, "sec30", false),
    (60_000, "min1", false),
    (300_000, "min5", true),
    (600_000, "min10", true),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteEvents {
    pub completed: bool,
    pub error: bool,
    pub waiting: bool,
    pub permission: bool,
}

impl Default for RemoteEvents {
    fn default() -> Self {
        Self {
            completed: true,
            error: true,
            waiting: true,
            permission: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPrefs {
    pub system_threshold_ms: usize,
    pub remote_enabled: bool,
    pub remote_threshold_ms: usize,
    pub remote_events: RemoteEvents,
    pub terminal_completion_enabled: bool,
    pub terminal_completion_threshold_ms: usize,
    pub sound_task_complete: String,
    pub sound_error: String,
    pub sound_waiting: String,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            system_threshold_ms: 10_000,
            remote_enabled: false,
            remote_threshold_ms: 300_000,
            remote_events: RemoteEvents::default(),
            terminal_completion_enabled: true,
            terminal_completion_threshold_ms: 30_000,
            sound_task_complete: "resolve".into(),
            sound_error: "fault".into(),
            sound_waiting: "query".into(),
        }
    }
}

pub(crate) fn format_duration(labels: &Value, ms: i64, terminal: bool) -> String {
    let units = &labels["noticeUnits"];
    let minutes = ((ms as f64 / 60_000.).round() as i64).max(1);
    let (key, value) = if terminal && ms < 60_000 {
        ("seconds", ((ms + 500) / 1000).max(1).to_string())
    } else if minutes < 60 {
        ("minutes", minutes.to_string())
    } else {
        ("hours", ((minutes as f64 / 6.).round() / 10.).to_string())
    };
    units[key]
        .as_str()
        .unwrap_or_default()
        .replace("{{count}}", &value)
        .replace("{{value}}", &value)
}

impl NotificationPrefs {
    pub(crate) fn routes(
        &self,
        activity: CliActivity,
        duration: Option<i64>,
        foreground: bool,
        system: bool,
    ) -> (bool, Option<&'static str>) {
        let Some(kind) = NoticeKind::from_activity(activity) else {
            return (false, None);
        };
        let local =
            system && !foreground && kind.meets_threshold(duration, self.system_threshold_ms);
        // 远程提醒独立于当前会话是否可见。
        let remote = if self.remote_enabled
            && kind.meets_threshold(duration, self.remote_threshold_ms)
        {
            match activity {
                CliActivity::Completed { .. } if self.remote_events.completed => Some("completed"),
                CliActivity::Error if self.remote_events.error => Some("error"),
                CliActivity::WaitingInput if self.remote_events.waiting => Some("waiting"),
                CliActivity::Permission if self.remote_events.permission => Some("permission"),
                _ => None,
            }
        } else {
            None
        };
        (local, remote)
    }

    pub(crate) fn sound_for(&self, kind: NoticeKind) -> &str {
        match kind {
            NoticeKind::Completed => &self.sound_task_complete,
            NoticeKind::Error => &self.sound_error,
            NoticeKind::Attention => &self.sound_waiting,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RemoteCredentialStatus {
    pub configured: bool,
    pub endpoint_hint: Option<String>,
    pub signing_secret_configured: bool,
    pub secure_storage_available: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct RemoteField {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub(crate) struct RemotePayload {
    pub event_type: String,
    pub title: String,
    pub fields: Vec<RemoteField>,
}

const FEISHU_CREDENTIAL_TARGET: &str = "Krosna/FeishuNotification";
const FEISHU_CREDENTIAL_USER: &str = "Krosna";
const FEISHU_WEBHOOK_PREFIX: &str = "/open-apis/bot/v2/hook/";
const FEISHU_REQUEST_TIMEOUT_SECS: u64 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeishuCredentials {
    webhook_url: String,
    signing_secret: Option<String>,
}

fn status_from_credentials(
    credentials: Option<&FeishuCredentials>,
    secure_storage_available: bool,
) -> RemoteCredentialStatus {
    RemoteCredentialStatus {
        configured: credentials.is_some(),
        endpoint_hint: credentials.map(|v| mask_webhook(&v.webhook_url)),
        signing_secret_configured: credentials
            .and_then(|v| v.signing_secret.as_ref())
            .is_some_and(|v| !v.is_empty()),
        secure_storage_available,
    }
}

pub(crate) fn validate_webhook_url(value: &str) -> Result<(), String> {
    let parsed =
        url::Url::parse(value.trim()).map_err(|_| "Invalid Feishu webhook URL".to_string())?;
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("open.feishu.cn")
        || !parsed.path().starts_with(FEISHU_WEBHOOK_PREFIX)
        || parsed.path().len() <= FEISHU_WEBHOOK_PREFIX.len()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("Only official Feishu v2 webhook URLs are supported".into());
    }
    Ok(())
}

fn mask_webhook(value: &str) -> String {
    let suffix = value.rsplit('/').next().unwrap_or_default();
    let visible = suffix
        .chars()
        .rev()
        .take(6)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("••••••{visible}")
}

fn escape_markdown(value: &str) -> String {
    value
        .replace('\r', " ")
        .replace('\n', " ")
        .replace('\\', "\\\\")
        .replace('*', "\\*")
        .replace('`', "\\`")
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut normalized = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        normalized[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner_pad = [0x36u8; BLOCK_SIZE];
    let mut outer_pad = [0x5cu8; BLOCK_SIZE];
    for index in 0..BLOCK_SIZE {
        inner_pad[index] ^= normalized[index];
        outer_pad[index] ^= normalized[index];
    }
    let mut inner = Sha256::new();
    inner.update(inner_pad);
    inner.update(data);
    let inner_digest = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(outer_pad);
    outer.update(inner_digest);
    outer.finalize().into()
}

fn feishu_signature(timestamp: &str, secret: &str) -> String {
    let key = format!("{timestamp}\n{secret}");
    STANDARD.encode(hmac_sha256(key.as_bytes(), b""))
}

fn build_request_body(credentials: &FeishuCredentials, payload: &RemotePayload) -> Value {
    let (template, icon) = match payload.event_type.as_str() {
        "completed" => ("green", "✅"),
        "error" => ("red", "❌"),
        "waiting" | "permission" => ("orange", "⏳"),
        _ => ("blue", "🔔"),
    };
    let content = payload
        .fields
        .iter()
        .map(|field| {
            format!(
                "**{}**：{}",
                escape_markdown(&field.label),
                escape_markdown(&field.value)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut body = json!({
        "msg_type": "interactive",
        "card": {
            "schema": "2.0",
            "config": { "update_multi": true },
            "header": {
                "template": template,
                "title": {
                    "tag": "plain_text",
                    "content": format!("{icon} {}", payload.title.trim())
                }
            },
            "body": {
                "direction": "vertical",
                "padding": "12px 12px 12px 12px",
                "elements": [{ "tag": "markdown", "content": content }]
            }
        }
    });
    if let Some(secret) = credentials
        .signing_secret
        .as_deref()
        .filter(|v| !v.is_empty())
    {
        let timestamp = chrono::Utc::now().timestamp().to_string();
        body["timestamp"] = Value::String(timestamp.clone());
        body["sign"] = Value::String(feishu_signature(&timestamp, secret));
    }
    body
}

fn build_http_client(proxy: &NetworkProxySettings) -> Result<reqwest::blocking::Client, String> {
    crate::network_proxy::https_client(proxy, Duration::from_secs(FEISHU_REQUEST_TIMEOUT_SECS))
}

pub(crate) fn feishu_status() -> Result<RemoteCredentialStatus, String> {
    #[cfg(target_os = "windows")]
    {
        let creds = win::load_credentials()?;
        Ok(status_from_credentials(creds.as_ref(), true))
    }
    #[cfg(not(target_os = "windows"))]
    Ok(status_from_credentials(None, false))
}

pub(crate) fn feishu_save(
    webhook_url: &str,
    signing_secret: Option<&str>,
) -> Result<RemoteCredentialStatus, String> {
    validate_webhook_url(webhook_url)?;
    #[cfg(target_os = "windows")]
    {
        let current = win::load_credentials()?;
        let secret = match signing_secret {
            Some(v) if v.trim().is_empty() => None,
            Some(v) => Some(v.trim().to_string()),
            None => current.and_then(|c| c.signing_secret),
        };
        let creds = FeishuCredentials {
            webhook_url: webhook_url.trim().to_string(),
            signing_secret: secret,
        };
        win::save_credentials(&creds)?;
        Ok(status_from_credentials(Some(&creds), true))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = signing_secret;
        Err("Secure credential storage is supported on Windows only".into())
    }
}

pub(crate) fn feishu_clear() -> Result<RemoteCredentialStatus, String> {
    #[cfg(target_os = "windows")]
    {
        win::delete_credentials()?;
        Ok(status_from_credentials(None, true))
    }
    #[cfg(not(target_os = "windows"))]
    Ok(status_from_credentials(None, false))
}

pub(crate) fn feishu_send(
    payload: &RemotePayload,
    proxy: &NetworkProxySettings,
) -> Result<(), String> {
    let creds = feishu_credentials()?
        .ok_or_else(|| "Feishu webhook is not configured".to_string())?;
    send_card(&creds, payload, proxy)
}

fn feishu_credentials() -> Result<Option<FeishuCredentials>, String> {
    #[cfg(target_os = "windows")]
    return win::load_credentials();
    #[cfg(not(target_os = "windows"))]
    Ok(None)
}

// 后台事件允许未配置，设置页的主动测试仍需明确报告缺失凭据。
fn send_background_card(
    creds: Option<&FeishuCredentials>,
    payload: &RemotePayload,
    proxy: &NetworkProxySettings,
) -> Result<(), String> {
    match creds {
        Some(creds) => send_card(creds, payload, proxy),
        None => Ok(()),
    }
}

fn send_card(
    creds: &FeishuCredentials,
    payload: &RemotePayload,
    proxy: &NetworkProxySettings,
) -> Result<(), String> {
    validate_webhook_url(&creds.webhook_url)?;
    let request_body = build_request_body(creds, payload);
    let client = build_http_client(proxy)?;
    for attempt in 0..2 {
        match client.post(&creds.webhook_url).json(&request_body).send() {
            Ok(resp) if resp.status().is_server_error() && attempt == 0 => {
                std::thread::sleep(Duration::from_millis(250));
            }
            Ok(resp) => {
                let status = resp.status();
                let body: Value = resp
                    .json()
                    .map_err(|e| format!("Invalid Feishu response: {}", e.without_url()))?;
                let code = body.get("code").and_then(Value::as_i64).unwrap_or(-1);
                if status.is_success() && code == 0 {
                    return Ok(());
                }
                let msg = body
                    .get("msg")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                return Err(format!("Feishu rejected the notification ({code}): {msg}"));
            }
            Err(_) if attempt == 0 => std::thread::sleep(Duration::from_millis(250)),
            Err(e) => return Err(format!("Failed to reach Feishu: {}", e.without_url())),
        }
    }
    Err("Feishu delivery failed".into())
}

/// 生成内存中短促柔和的 16-bit PCM WAV 提示音（与旧版 16 种提示音风格对应）。
fn synth_wav(name: &str) -> Vec<u8> {
    let sample_rate = sounds::RATE;
    let mix = sounds::render(name);
    let total_samples = mix.len();
    let data_bytes = (total_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for s in mix {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        wav.extend_from_slice(&v.to_le_bytes());
    }
    wav
}

#[cfg(target_os = "windows")]
mod win {
    use super::{FeishuCredentials, FEISHU_CREDENTIAL_TARGET, FEISHU_CREDENTIAL_USER};
    use std::ffi::c_void;
    const SND_MEMORY: u32 = 0x0004;
    const SND_SYNC: u32 = 0x0000;
    const SND_NODEFAULT: u32 = 0x0002;

    const CRED_TYPE_GENERIC: u32 = 1;
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
    const ERROR_NOT_FOUND: u32 = 1168;

    #[repr(C)]
    struct FILETIME {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct CREDENTIALW {
        flags: u32,
        cred_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FILETIME,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u16, hmod: *mut c_void, fdw_sound: u32) -> i32;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn CredReadW(
            target_name: *const u16,
            cred_type: u32,
            flags: u32,
            credential: *mut *mut CREDENTIALW,
        ) -> i32;
        fn CredWriteW(credential: *const CREDENTIALW, flags: u32) -> i32;
        fn CredDeleteW(target_name: *const u16, cred_type: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut c_void);
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) fn load_credentials() -> Result<Option<FeishuCredentials>, String> {
        let target = wide(FEISHU_CREDENTIAL_TARGET);
        let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(format!("Failed to read Windows credentials (code {err})"));
        }
        if ptr.is_null() {
            return Ok(None);
        }
        let bytes = unsafe {
            let c = &*ptr;
            std::slice::from_raw_parts(c.credential_blob, c.credential_blob_size as usize).to_vec()
        };
        unsafe { CredFree(ptr.cast()) };
        let creds = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Stored Feishu credentials are invalid: {e}"))?;
        Ok(Some(creds))
    }

    pub(super) fn save_credentials(creds: &FeishuCredentials) -> Result<(), String> {
        let mut target = wide(FEISHU_CREDENTIAL_TARGET);
        let mut user = wide(FEISHU_CREDENTIAL_USER);
        let mut blob = serde_json::to_vec(creds)
            .map_err(|e| format!("Failed to encode Feishu credentials: {e}"))?;
        let cred = CREDENTIALW {
            flags: 0,
            cred_type: CRED_TYPE_GENERIC,
            target_name: target.as_mut_ptr(),
            comment: std::ptr::null_mut(),
            last_written: FILETIME { low: 0, high: 0 },
            credential_blob_size: blob.len() as u32,
            credential_blob: blob.as_mut_ptr(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: std::ptr::null_mut(),
            target_alias: std::ptr::null_mut(),
            user_name: user.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("Failed to save Windows credentials (code {err})"));
        }
        Ok(())
    }

    pub(super) fn delete_credentials() -> Result<(), String> {
        let target = wide(FEISHU_CREDENTIAL_TARGET);
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_NOT_FOUND {
                return Err(format!("Failed to delete Windows credentials (code {err})"));
            }
        }
        Ok(())
    }

    pub(super) fn play_wav(wav: &[u8]) {
        unsafe {
            let _ = PlaySoundW(
                wav.as_ptr().cast::<u16>(),
                std::ptr::null_mut(),
                SND_MEMORY | SND_SYNC | SND_NODEFAULT,
            );
        }
    }

    pub(super) fn send_toast(
        title: &str,
        body: &str,
        activation: Option<(async_channel::Sender<super::Target>, super::Target)>,
    ) -> Result<(), String> {
        use tauri_winrt_notification::{Duration, Toast};
        const APP_ID: &str = "com.krosna.desktop";
        let key = windows_registry::CURRENT_USER
            .create(format!(r"SOFTWARE\Classes\AppUserModelId\{APP_ID}"))
            .map_err(|e| e.to_string())?;
        key.set_string("DisplayName", "Krosna")
            .map_err(|e| e.to_string())?;
        let _ = key.set_string("IconBackgroundColor", "0");
        if let Ok(exe) = std::env::current_exe() {
            let _ = key.set_string("IconUri", &exe.to_string_lossy());
        }
        let mut toast = Toast::new(APP_ID)
            .title(title)
            .text1(body)
            .sound(None)
            .duration(Duration::Short);
        if let Some((tx, target)) = activation {
            toast = toast.on_activated(move |_| {
                let _ = tx.try_send(target.clone());
                Ok(())
            });
        }
        toast.show().map_err(|e| e.to_string())
    }
}

pub(crate) fn diagnose(title: &str, body: &str) -> (bool, bool) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let sent = win::send_toast(title, body, None).is_ok();
        let registered = std::process::Command::new("reg.exe")
            .creation_flags(0x08000000)
            .args([
                "query",
                r"HKCU\SOFTWARE\Classes\AppUserModelId\com.krosna.desktop",
                "/v",
                "DisplayName",
            ])
            .output()
            .is_ok_and(|r| r.status.success());
        (registered, sent)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
        (false, false)
    }
}

/// 异步试听指定提示音。
pub(crate) fn preview_sound(name: String) {
    let _ = std::thread::Builder::new()
        .name("native-sound".into())
        .spawn(move || {
            let wav = synth_wav(&name);
            #[cfg(target_os = "windows")]
            win::play_wav(&wav);
            #[cfg(not(target_os = "windows"))]
            let _ = wav;
        });
}

#[derive(Clone)]
pub(crate) struct Target {
    pub project: String,
    pub uuid: String,
}

impl Target {
    pub(crate) fn session_id(
        &self,
        root: &std::path::Path,
        sessions: &[crate::model::Session],
    ) -> Option<usize> {
        if self.uuid.is_empty() || crate::database::projects::key(root) != self.project {
            return None;
        }
        sessions
            .iter()
            .find(|s| !s.archived && s.session_uuid == self.uuid)
            .map(|s| s.id)
    }
}

/// 异步触发后台系统通知、提示音及（可选）远程飞书卡片，永不阻塞 GPUI 渲染线程。
pub(crate) fn dispatch(
    activation: (async_channel::Sender<Target>, Target),
    system_notification: bool,
    sound_enabled: bool,
    sound_name: String,
    title: String,
    body: String,
    remote: Option<(RemotePayload, NetworkProxySettings)>,
) {
    if !system_notification && !sound_enabled && remote.is_none() {
        return;
    }
    if sound_enabled {
        preview_sound(sound_name);
    }
    if system_notification {
        #[cfg(target_os = "windows")]
        let _ = std::thread::Builder::new()
            .name("native-toast".into())
            .spawn(move || {
                if let Err(error) = win::send_toast(&title, &body, Some(activation)) {
                    eprintln!("System notification failed: {error}");
                }
            });
        #[cfg(not(target_os = "windows"))]
        let _ = (title, body, activation);
    }
    if let Some((payload, proxy)) = remote {
        let _ = std::thread::Builder::new()
            .name("native-feishu".into())
            .spawn(move || {
                if let Err(error) = feishu_credentials()
                    .and_then(|creds| send_background_card(creds.as_ref(), &payload, &proxy))
                {
                    crate::log_limit::warn(&format!("Feishu notification failed: {error}"));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_remote_policies_are_independent() {
        let mut prefs = NotificationPrefs {
            remote_enabled: true,
            ..Default::default()
        };
        let done = CliActivity::Completed {
            unread: false,
            seen_until_ms: Some(100),
        };
        assert_eq!(prefs.routes(done, None, false, true), (false, None));
        assert_eq!(prefs.routes(done, Some(10_000), false, true), (true, None));
        assert_eq!(
            prefs.routes(done, Some(300_000), true, true),
            (false, Some("completed"))
        );
        assert_eq!(
            prefs.routes(CliActivity::Error, None, false, false),
            (false, Some("error"))
        );
        prefs.remote_events.permission = false;
        assert_eq!(
            prefs.routes(CliActivity::Permission, None, false, true),
            (true, None)
        );
        assert_eq!(
            prefs.routes(CliActivity::WaitingInput, None, true, true),
            (false, Some("waiting"))
        );
    }
    #[test]
    fn filters_short_completions_only() {
        assert!(!NoticeKind::Completed.meets_threshold(None, 0));
        assert!(!NoticeKind::Completed.meets_threshold(Some(59999), 60000));
        assert!(NoticeKind::Completed.meets_threshold(Some(60000), 60000));
        assert!(NoticeKind::Attention.meets_threshold(None, 60000));
        assert!(NoticeKind::Error.meets_threshold(Some(1), 60000));
    }
    #[test]
    fn maps_attention_activities_before_channel_filtering() {
        assert_eq!(NoticeKind::from_activity(CliActivity::Running), None);
        assert_eq!(NoticeKind::from_activity(CliActivity::Starting), None);
        assert_eq!(
            NoticeKind::from_activity(CliActivity::Completed {
                unread: false,
                seen_until_ms: Some(100),
            }),
            Some(NoticeKind::Completed)
        );
        assert_eq!(
            NoticeKind::from_activity(CliActivity::Completed {
                unread: true,
                seen_until_ms: None,
            }),
            Some(NoticeKind::Completed)
        );
        assert_eq!(
            NoticeKind::from_activity(CliActivity::Permission),
            Some(NoticeKind::Attention)
        );
        assert_eq!(
            NoticeKind::from_activity(CliActivity::WaitingInput),
            Some(NoticeKind::Attention)
        );
        assert_eq!(
            NoticeKind::from_activity(CliActivity::Error),
            Some(NoticeKind::Error)
        );
    }

    #[test]
    fn background_feishu_skips_missing_but_reports_invalid_credentials() {
        let payload = RemotePayload {
            event_type: "completed".into(),
            title: "test".into(),
            fields: vec![],
        };
        let proxy = NetworkProxySettings::default();
        assert!(send_background_card(None, &payload, &proxy).is_ok());
        let invalid = FeishuCredentials {
            webhook_url: "invalid".into(),
            signing_secret: None,
        };
        assert!(send_background_card(Some(&invalid), &payload, &proxy).is_err());
    }

    #[test]
    fn validates_feishu_webhook_and_signs_card() {
        assert!(
            validate_webhook_url("https://open.feishu.cn/open-apis/bot/v2/hook/abc123").is_ok()
        );
        assert!(validate_webhook_url("http://open.feishu.cn/open-apis/bot/v2/hook/abc").is_err());
        assert!(validate_webhook_url("https://example.com/open-apis/bot/v2/hook/abc").is_err());
        assert_eq!(
            mask_webhook("https://open.feishu.cn/open-apis/bot/v2/hook/abcdef123456"),
            "••••••123456"
        );
        let creds = FeishuCredentials {
            webhook_url: "https://open.feishu.cn/open-apis/bot/v2/hook/abc123".into(),
            signing_secret: Some("secret-value".into()),
        };
        let payload = RemotePayload {
            event_type: "completed".into(),
            title: "Task completed".into(),
            fields: vec![RemoteField {
                label: "Project".into(),
                value: "Krosna".into(),
            }],
        };
        let body = build_request_body(&creds, &payload);
        assert_eq!(body["msg_type"], "interactive");
        assert_eq!(body["card"]["header"]["template"], "green");
        assert!(body.get("sign").is_some());
        assert!(!body.to_string().contains("secret-value"));
    }

    #[test]
    fn duration_templates_cover_all_locales() {
        for lang in 0..3 {
            let labels = crate::style::locale(lang);
            for (ms, expected) in [(30_000, "30"), (300_000, "5"), (5_400_000, "1.5")] {
                let text = format_duration(&labels, ms, true);
                assert!(
                    text.contains(expected) && !text.contains("{{"),
                    "{lang} {text}"
                );
            }
        }
    }
    #[test]
    fn synthesizes_valid_wav_header_for_every_sound() {
        let mut distinct = std::collections::HashSet::new();
        for name in SOUND_OPTIONS {
            let wav = synth_wav(name);
            assert!(wav.len() > 44);
            assert!(wav[44..].iter().any(|byte| *byte != 0));
            assert!(distinct.insert(Sha256::digest(&wav)), "{name}");
            assert_eq!(&wav[0..4], b"RIFF");
            assert_eq!(&wav[8..12], b"WAVE");
        }
    }
}
