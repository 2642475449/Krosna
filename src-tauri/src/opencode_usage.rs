use crate::database::Database;
use std::sync::Arc;
use tauri::{Emitter, State};
include!("opencode_usage_core.rs");
#[tauri::command]
pub async fn get_opencode_usage(
    app: tauri::AppHandle,
    database: State<'_, Arc<Database>>,
    force_refresh: Option<bool>,
) -> Result<UsageResponse<OpenCodeUsage>, String> {
    let requested_at = now_ms();
    let proxy = crate::commands::network_proxy::load_resolved_proxy(&database)?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        query_usage(
            requested_at,
            force_refresh,
            serde_json::to_string(&proxy).ok(),
            |builder| {
                crate::network_proxy::apply_proxy_to_blocking_client_builder(
                    builder.no_proxy(),
                    &proxy,
                )
            },
        )
    })
    .await
    .map_err(|_| "OpenCode usage task failed".to_string())??;
    let _ = app.emit("opencode-usage-updated", &result);
    Ok(result)
}
