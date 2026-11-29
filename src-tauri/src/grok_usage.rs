//! 从 Grok Build 本地日志 `~/.grok/logs/unified.jsonl` 读取最近一次拉取的套餐额度配置。
//! 不读取或复用 `auth.json` 中的凭据内容，也不发起外部网络请求。
use crate::agent_paths::{user_path, AgentPath};
use crate::usage_cache::{
    file_revision, fingerprint, now_ms, query_cached, SharedUsageCache, UsageResponse,
    UsageSnapshot,
};
use crate::usage_quota::{self, QuotaDetails, QuotaWindow};
use serde::Serialize;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;
use tauri::Emitter;

const BILLING_LOG_MARKER: &str = "billing: fetched credits config";
const LOG_SCAN_CHUNK_BYTES: usize = 64 * 1024;
const LOG_SCAN_MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROTATED_LOG_FILES: usize = 3;

const HOURLY_WINDOW_MINUTES: u32 = 60;
const DAILY_WINDOW_MINUTES: u32 = 1_440;
const WEEKLY_WINDOW_MINUTES: u32 = 10_080;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GrokUsage {
    #[serde(flatten)]
    pub quota: QuotaDetails,
    pub updated_at: i64,
    pub error: Option<String>,
    pub status: String,
}

impl UsageSnapshot for GrokUsage {
    fn status(&self) -> &str {
        &self.status
    }

    fn with_failure(&self, failure: Self) -> Self {
        Self {
            status: failure.status,
            error: failure.error,
            ..self.clone()
        }
    }
}

#[tauri::command]
pub async fn get_grok_usage(
    app: tauri::AppHandle,
    force_refresh: Option<bool>,
) -> Result<UsageResponse<GrokUsage>, String> {
    let requested_at = now_ms();
    let result = tauri::async_runtime::spawn_blocking(move || {
        static CACHE: OnceLock<SharedUsageCache<GrokUsage>> = OnceLock::new();
        let grok_home = user_path(AgentPath::Grok);
        let key = cache_key(grok_home.as_deref().ok());
        let revision = log_revision(grok_home.as_deref().ok());
        query_cached(
            CACHE.get_or_init(Default::default),
            key,
            revision,
            requested_at,
            force_refresh.unwrap_or(false),
            || {
                Ok(match grok_home {
                    Ok(home) => read_usage_from_home(&home),
                    Err(error) => build_usage("unavailable", Some(error), QuotaDetails::default(), 0),
                })
            },
        )
    })
    .await
    .map_err(|error| format!("Grok usage task failed: {error}"))?;
    if let Ok(value) = &result {
        let _ = app.emit("grok-usage-updated", value);
    }
    result
}

fn cache_key(grok_home: Option<&Path>) -> u64 {
    // 仅采集 auth.json 元数据指纹，避免读取凭据内容，同时在切换登录账号时隔离缓存。
    let auth_rev = grok_home.map(|home| file_revision(&home.join("auth.json")));
    fingerprint((grok_home, auth_rev))
}

fn log_revision(grok_home: Option<&Path>) -> u64 {
    let Some(home) = grok_home else {
        return 0;
    };
    let logs_dir = home.join("logs");
    let primary = logs_dir.join("unified.jsonl");
    let candidates = collect_log_files(&logs_dir);
    let candidate_revs: Vec<(PathBuf, u64)> = candidates
        .into_iter()
        .map(|path| {
            let rev = file_revision(&path);
            (path, rev)
        })
        .collect();
    fingerprint((file_revision(&primary), candidate_revs))
}

fn collect_log_files(logs_dir: &Path) -> Vec<PathBuf> {
    let primary = logs_dir.join("unified.jsonl");
    let mut files = Vec::new();
    if primary.is_file() {
        files.push(primary.clone());
    }

    let Ok(entries) = fs::read_dir(logs_dir) else {
        return files;
    };

    let mut rotated: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if path == primary || !path.is_file() {
                return None;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("unified") || !name.contains(".jsonl") {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|meta| meta.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();

    rotated.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    files.extend(
        rotated
            .into_iter()
            .take(MAX_ROTATED_LOG_FILES.saturating_sub(files.len()))
            .map(|(_, path)| path),
    );
    files
}

fn read_usage_from_home(grok_home: &Path) -> GrokUsage {
    let logs_dir = grok_home.join("logs");
    let files = collect_log_files(&logs_dir);
    if files.is_empty() {
        return build_usage("unavailable", None, QuotaDetails::default(), 0);
    }

    let mut first_io_error: Option<String> = None;
    for path in files {
        match find_latest_billing_record(&path) {
            Ok(Some(usage)) => return usage,
            Ok(None) => {}
            Err(error) => {
                if first_io_error.is_none() {
                    first_io_error = Some(error);
                }
            }
        }
    }

    if let Some(error) = first_io_error {
        return build_usage("error", Some(error), QuotaDetails::default(), 0);
    }
    build_usage("unavailable", None, QuotaDetails::default(), 0)
}

fn find_latest_billing_record(path: &Path) -> Result<Option<GrokUsage>, String> {
    let mut file = File::open(path)
        .map_err(|error| format!("Failed to read Grok log {}: {error}", path.display()))?;
    let file_len = file
        .metadata()
        .map_err(|error| format!("Failed to stat Grok log {}: {error}", path.display()))?
        .len();
    if file_len == 0 {
        return Ok(None);
    }

    let mut remaining = file_len;
    let mut scanned: usize = 0;
    let mut carry_tail: Vec<u8> = Vec::new();

    while remaining > 0 && scanned < LOG_SCAN_MAX_BYTES {
        let max_left = LOG_SCAN_MAX_BYTES - scanned;
        let to_read = (remaining as usize).min(LOG_SCAN_CHUNK_BYTES).min(max_left);
        remaining -= to_read as u64;
        scanned += to_read;

        file.seek(SeekFrom::Start(remaining))
            .map_err(|error| format!("Failed to seek Grok log {}: {error}", path.display()))?;
        let mut chunk = vec![0u8; to_read];
        file.read_exact(&mut chunk)
            .map_err(|error| format!("Failed to read Grok log {}: {error}", path.display()))?;

        chunk.extend_from_slice(&carry_tail);
        carry_tail.clear();

        let is_file_start = remaining == 0;
        let mut end = chunk.len();
        let mut first_newline_pos = None;

        for (index, &byte) in chunk.iter().enumerate() {
            if byte == b'\n' {
                first_newline_pos = Some(index);
                break;
            }
        }

        let stop_at = if is_file_start {
            0
        } else if let Some(pos) = first_newline_pos {
            pos + 1
        } else {
            // 整块没有换行符，继续往前拼装直到行首或达到上限。
            carry_tail = chunk;
            continue;
        };

        while end > stop_at {
            let line_start = chunk[stop_at..end]
                .iter()
                .rposition(|&byte| byte == b'\n')
                .map(|offset| stop_at + offset + 1)
                .unwrap_or(stop_at);
            let line_bytes = trim_line_end(&chunk[line_start..end]);
            if let Some(usage) = parse_billing_log_line(line_bytes) {
                return Ok(Some(usage));
            }
            if line_start <= stop_at {
                break;
            }
            end = line_start - 1;
        }

        if !is_file_start {
            carry_tail.extend_from_slice(&chunk[..stop_at.saturating_sub(1)]);
        }
    }

    if !carry_tail.is_empty() && remaining == 0 {
        let line_bytes = trim_line_end(&carry_tail);
        if let Some(usage) = parse_billing_log_line(line_bytes) {
            return Ok(Some(usage));
        }
    }

    Ok(None)
}

fn trim_line_end(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && matches!(bytes[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    &bytes[..end]
}

fn parse_billing_log_line(line_bytes: &[u8]) -> Option<GrokUsage> {
    if line_bytes.is_empty() {
        return None;
    }
    let line = std::str::from_utf8(line_bytes).ok()?;
    if !line.contains(BILLING_LOG_MARKER) {
        return None;
    }
    let entry: Value = serde_json::from_str(line).ok()?;
    if entry.get("msg").and_then(Value::as_str) != Some(BILLING_LOG_MARKER) {
        return None;
    }
    Some(parse_billing_entry(&entry))
}

fn parse_billing_entry(entry: &Value) -> GrokUsage {
    let updated_at = usage_quota::timestamp(entry.get("ts")).unwrap_or_else(now_ms);
    let ctx = entry.get("ctx");
    let config = ctx.and_then(|value| value.get("config"));

    let mut details = QuotaDetails {
        plan_type: ctx
            .and_then(|value| value.get("subscriptionTier"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        ..QuotaDetails::default()
    };

    let used_percent = usage_quota::number(config.and_then(|value| value.get("creditUsagePercent")))
        .map(|value| value.clamp(0.0, 100.0));

    if let Some(used_percent) = used_percent {
        let period = config.and_then(|value| value.get("currentPeriod"));
        let period_type = period
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str);
        let start_ms = usage_quota::timestamp(period.and_then(|value| value.get("start")))
            .or_else(|| {
                usage_quota::timestamp(config.and_then(|value| value.get("billingPeriodStart")))
            });
        let end_ms = usage_quota::timestamp(period.and_then(|value| value.get("end"))).or_else(
            || usage_quota::timestamp(config.and_then(|value| value.get("billingPeriodEnd"))),
        );
        let (window_minutes, label) = resolve_period(period_type, start_ms, end_ms);
        details.quota_windows.push(QuotaWindow {
            id: "grok:credits".into(),
            label,
            bucket_id: "grok".into(),
            bucket_name: None,
            used_percent,
            window_minutes,
            resets_at: end_ms,
            reset_description: None,
            used_amount: None,
            limit_amount: None,
            currency: None,
        });
    } else {
        details.empty_reason = Some("noQuota".into());
    }

    build_usage("ok", None, details, updated_at)
}

fn resolve_period(
    period_type: Option<&str>,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
) -> (u32, Option<String>) {
    match period_type {
        Some("USAGE_PERIOD_TYPE_WEEKLY") => (WEEKLY_WINDOW_MINUTES, None),
        Some("USAGE_PERIOD_TYPE_DAILY") => (DAILY_WINDOW_MINUTES, None),
        Some("USAGE_PERIOD_TYPE_HOURLY") => (HOURLY_WINDOW_MINUTES, None),
        Some("USAGE_PERIOD_TYPE_MONTHLY") => (0, Some("monthly".into())),
        _ => {
            if let (Some(start), Some(end)) = (start_ms, end_ms) {
                if end > start {
                    let minutes = (end - start) / 60_000;
                    if minutes > 0 && minutes <= u32::MAX as i64 {
                        return (minutes as u32, None);
                    }
                }
            }
            (0, None)
        }
    }
}

fn build_usage(
    status: &str,
    error: Option<String>,
    quota: QuotaDetails,
    updated_at: i64,
) -> GrokUsage {
    GrokUsage {
        quota,
        updated_at,
        error,
        status: status.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample_line(ts: &str, used_percent: f64, tier: &str, period_type: &str) -> String {
        serde_json::json!({
            "ts": ts,
            "src": "shell",
            "pid": 29612,
            "ver": "1.0.92",
            "lvl": "info",
            "msg": BILLING_LOG_MARKER,
            "ctx": {
                "config": {
                    "creditUsagePercent": used_percent,
                    "currentPeriod": {
                        "type": period_type,
                        "start": "2026-11-29T01:30:56.943+00:00",
                        "end": "2026-12-06T01:30:56.943+00:00"
                    },
                    "prepaidBalance": { "val": 0 },
                    "isUnifiedBillingUser": true,
                    "billingPeriodStart": "2026-11-29T01:30:56.943+00:00",
                    "billingPeriodEnd": "2026-12-06T01:30:56.943+00:00",
                    "historyLen": 0
                },
                "onDemandEnabled": null,
                "subscriptionTier": tier
            }
        })
        .to_string()
    }

    #[test]
    fn reads_latest_billing_record_and_ignores_unrelated_or_malformed_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).expect("logs dir");
        let log_path = logs.join("unified.jsonl");
        let content = [
            sample_line(
                "2026-11-29T05:19:32.030Z",
                1.0,
                "SuperGrok",
                "USAGE_PERIOD_TYPE_WEEKLY",
            ),
            "{malformed json line".to_string(),
            r#"{"ts":"2026-11-29T06:00:00.000Z","msg":"startup phase","ctx":{}}"#.to_string(),
            sample_line(
                "2026-11-29T06:31:32.372Z",
                18.5,
                "SuperGrok",
                "USAGE_PERIOD_TYPE_WEEKLY",
            ),
            r#"{"ts":"2026-11-29T07:50:19.000Z","msg":"agent initialized","ctx":{}}"#.to_string(),
        ]
        .join("\n");
        fs::write(&log_path, content).expect("write log");

        let usage = read_usage_from_home(dir.path());
        assert_eq!(usage.status, "ok");
        assert_eq!(usage.error, None);
        assert_eq!(usage.quota.plan_type.as_deref(), Some("SuperGrok"));
        assert_eq!(usage.quota.quota_windows.len(), 1);
        let window = &usage.quota.quota_windows[0];
        assert_eq!(window.used_percent, 18.5);
        assert_eq!(window.window_minutes, WEEKLY_WINDOW_MINUTES);
        assert_eq!(window.label, None);
        assert_eq!(
            window.resets_at,
            chrono::DateTime::parse_from_rfc3339("2026-12-06T01:30:56.943+00:00")
                .ok()
                .map(|dt| dt.timestamp_millis())
        );
        assert_eq!(
            usage.updated_at,
            chrono::DateTime::parse_from_rfc3339("2026-11-29T06:31:32.372Z")
                .ok()
                .map(|dt| dt.timestamp_millis())
                .unwrap()
        );
    }

    #[test]
    fn scans_across_multiple_chunks_from_tail() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).expect("logs dir");
        let log_path = logs.join("unified.jsonl");

        let mut file = File::create(&log_path).expect("create log");
        writeln!(
            file,
            "{}",
            sample_line(
                "2026-11-29T06:31:32.372Z",
                42.0,
                "SuperGrok",
                "USAGE_PERIOD_TYPE_MONTHLY",
            )
        )
        .expect("write billing line");
        let filler = format!(
            r#"{{"ts":"2026-11-29T07:00:00.000Z","msg":"filler","payload":"{}"}}"#,
            "x".repeat(512)
        );
        for _ in 0..300 {
            writeln!(file, "{filler}").expect("write filler");
        }
        file.flush().expect("flush");

        let usage = read_usage_from_home(dir.path());
        assert_eq!(usage.status, "ok");
        assert_eq!(usage.quota.quota_windows.len(), 1);
        assert_eq!(usage.quota.quota_windows[0].used_percent, 42.0);
        assert_eq!(usage.quota.quota_windows[0].window_minutes, 0);
        assert_eq!(
            usage.quota.quota_windows[0].label.as_deref(),
            Some("monthly")
        );
    }

    #[test]
    fn falls_back_to_rotated_unified_log_when_primary_has_no_billing_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).expect("logs dir");
        fs::write(
            logs.join("unified.jsonl"),
            r#"{"ts":"2026-11-29T08:00:00.000Z","msg":"startup phase"}"#,
        )
        .expect("write primary");
        fs::write(
            logs.join("unified.jsonl.1"),
            sample_line(
                "2026-11-29T07:45:00.000Z",
                73.0,
                "SuperGrok",
                "USAGE_PERIOD_TYPE_DAILY",
            ),
        )
        .expect("write rotated");

        let usage = read_usage_from_home(dir.path());
        assert_eq!(usage.status, "ok");
        assert_eq!(usage.quota.quota_windows.len(), 1);
        assert_eq!(usage.quota.quota_windows[0].used_percent, 73.0);
        assert_eq!(usage.quota.quota_windows[0].window_minutes, DAILY_WINDOW_MINUTES);
    }

    #[test]
    fn derives_window_duration_from_start_and_end_when_period_type_is_unknown() {
        let entry = serde_json::json!({
            "ts": "2026-11-29T06:31:32.372Z",
            "msg": BILLING_LOG_MARKER,
            "ctx": {
                "config": {
                    "creditUsagePercent": 12.0,
                    "currentPeriod": {
                        "type": "USAGE_PERIOD_TYPE_CUSTOM",
                        "start": "2026-11-29T00:00:00Z",
                        "end": "2026-11-29T05:00:00Z"
                    }
                },
                "subscriptionTier": "SuperGrok"
            }
        });
        let usage = parse_billing_entry(&entry);
        assert_eq!(usage.status, "ok");
        assert_eq!(usage.quota.quota_windows[0].window_minutes, 300);
        assert_eq!(usage.quota.quota_windows[0].used_percent, 12.0);
    }

    #[test]
    fn missing_log_returns_unavailable_without_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let usage = read_usage_from_home(dir.path());
        assert_eq!(usage.status, "unavailable");
        assert_eq!(usage.error, None);
        assert!(usage.quota.quota_windows.is_empty());
    }

    #[test]
    fn missing_percent_returns_ok_with_no_quota_reason() {
        let entry = serde_json::json!({
            "ts": "2026-11-29T06:31:32.372Z",
            "msg": BILLING_LOG_MARKER,
            "ctx": {
                "config": {
                    "creditUsagePercent": null
                },
                "subscriptionTier": "Enterprise"
            }
        });
        let usage = parse_billing_entry(&entry);
        assert_eq!(usage.status, "ok");
        assert!(usage.quota.quota_windows.is_empty());
        assert_eq!(usage.quota.plan_type.as_deref(), Some("Enterprise"));
        assert_eq!(usage.quota.empty_reason.as_deref(), Some("noQuota"));
    }

    #[test]
    fn cache_invalidates_when_log_or_auth_metadata_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = dir.path().join("logs");
        fs::create_dir_all(&logs).expect("logs dir");
        let log_path = logs.join("unified.jsonl");
        let auth_path = dir.path().join("auth.json");
        fs::write(&auth_path, "{}").expect("auth");

        let caches = SharedUsageCache::<GrokUsage>::default();
        let key1 = cache_key(Some(dir.path()));
        let rev1 = log_revision(Some(dir.path()));
        let first = query_cached(&caches, key1, rev1, now_ms(), false, || {
            Ok(read_usage_from_home(dir.path()))
        })
        .expect("first");
        assert_eq!(first.snapshot.status, "unavailable");

        fs::write(
            &log_path,
            sample_line(
                "2026-11-29T06:31:32.372Z",
                5.0,
                "SuperGrok",
                "USAGE_PERIOD_TYPE_WEEKLY",
            ),
        )
        .expect("write log");
        let rev2 = log_revision(Some(dir.path()));
        assert_ne!(rev1, rev2);
        let second = query_cached(&caches, key1, rev2, now_ms(), false, || {
            Ok(read_usage_from_home(dir.path()))
        })
        .expect("second");
        assert_eq!(second.snapshot.status, "ok");
        assert_eq!(second.snapshot.quota.quota_windows[0].used_percent, 5.0);

        fs::write(&auth_path, r#"{"changed":true}"#).expect("update auth");
        let key2 = cache_key(Some(dir.path()));
        assert_ne!(key1, key2);
    }
}
