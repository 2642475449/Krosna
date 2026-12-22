#[path = "../antigravity_usage.rs"]
mod provider;
use crate::usage_cache::UsageResponse;
pub use provider::*;
use tauri::Emitter;

#[tauri::command]
pub async fn get_antigravity_usage(
    app: tauri::AppHandle,
    force_refresh: Option<bool>,
) -> Result<UsageResponse<AntigravityUsage>, String> {
    let requested_at = crate::usage_cache::now_ms();
    let result =
        tauri::async_runtime::spawn_blocking(move || query_usage(requested_at, force_refresh))
            .await
            .map_err(|error| format!("Antigravity usage task failed: {error}"))?;
    if let Ok(value) = &result {
        let _ = app.emit("antigravity-usage-updated", value);
    }
    result
}
