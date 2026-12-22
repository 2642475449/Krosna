#[path = "../codex_rate_limits.rs"]
mod provider;
use crate::usage_cache::UsageResponse;
pub use provider::*;
use tauri::Emitter;

#[tauri::command]
pub async fn get_codex_rate_limits(
    app: tauri::AppHandle,
    force_refresh: Option<bool>,
) -> Result<UsageResponse<CodexRateLimits>, String> {
    let requested_at = crate::usage_cache::now_ms();
    let result =
        tauri::async_runtime::spawn_blocking(move || query_usage(requested_at, force_refresh))
            .await
            .map_err(|error| format!("Codex rate-limit task failed: {error}"))?;
    if let Ok(value) = &result {
        let _ = app.emit("codex-rate-limits-updated", value);
    }
    result
}
