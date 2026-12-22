//! 只给 GPUI 启动的 Claude 子进程注入状态栏，退出后清理快照。
use crate::usage_quota::{self, QuotaDetails};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

static BRIDGE: LazyLock<parking_lot::Mutex<Option<tempfile::TempDir>>> =
    LazyLock::new(|| parking_lot::Mutex::new(install()));
fn install() -> Option<tempfile::TempDir> {
    if crate::agents::find_executable("node").is_none() {
        return None;
    }
    let dir = tempfile::Builder::new()
        .prefix("krosna-claude-")
        .tempdir()
        .ok()?;
    let script = dir.path().join("krosna-statusline.cjs");
    std::fs::write(
        &script,
        include_str!("../../../../src-tauri/src/commands/claude_statusline.cjs"),
    )
    .ok()?;
    let path = script.to_str()?.replace('\\', "/");
    if path.contains(['"', '$', '\x60', '%', '\n', '\r']) {
        return None;
    }
    let settings =
        serde_json::json!({"statusLine":{"type":"command","command":format!("node \"{path}\"")}});
    std::fs::write(dir.path().join("settings.json"), settings.to_string()).ok()?;
    Some(dir)
}
pub fn cleanup() {
    if let Some(bridge) = LazyLock::get(&BRIDGE) {
        bridge.lock().take();
    }
}

pub fn settings(cwd: &Path) -> Option<PathBuf> {
    // 不替换项目自定义状态栏，也不在桥接脚本内执行项目文件中的命令。
    for file in [".claude/settings.json", ".claude/settings.local.json"] {
        if let Ok(bytes) = std::fs::read(cwd.join(file)) {
            if serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()?
                .get("statusLine")
                .is_some()
            {
                return None;
            }
        }
    }
    Some(BRIDGE.lock().as_ref()?.path().join("settings.json"))
}

fn parse(bytes: &[u8], now: i64) -> Option<QuotaDetails> {
    let v: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let age = now.checked_sub(v.get("updatedAt")?.as_i64()?)?;
    if !(0..=900_000).contains(&age) {
        return None;
    }
    let mut q = usage_quota::claude_windows(v.get("rateLimits")?);
    q.quota_windows
        .retain(|w| w.resets_at.is_none_or(|at| at > now));
    Some(q)
}
pub fn snapshot() -> Option<(i64, QuotaDetails)> {
    let path = BRIDGE.lock().as_ref()?.path().join("quota.json");
    if path.metadata().ok()?.len() > 65536 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let updated =
        serde_json::from_slice::<serde_json::Value>(&bytes).ok()?["updatedAt"].as_i64()?;
    Some((updated, parse(&bytes, crate::usage_cache::now_ms())?))
}

#[test]
fn ignores_expired_data() {
    let data=br#"{"updatedAt":100,"rateLimits":{"five_hour":{"used_percentage":18},"seven_day":{"used_percentage":45}}}"#;
    let q = parse(data, 101).expect("fresh");
    assert_eq!(q.quota_windows.len(), 2);
    assert!(parse(data, 900101).is_none());
    assert!(parse(b"{}", 1).is_none());
}
