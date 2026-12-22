#[path = "../commands/agents.rs"]
mod provider;
pub use provider::*;

/// Inspect the AI coding CLIs Krosna can launch from the current system PATH.
#[tauri::command]
pub async fn inspect_agent_clis() -> Result<Vec<AgentCliInfo>, String> {
    tauri::async_runtime::spawn_blocking(inspect_agent_clis_sync)
        .await
        .map_err(|error| format!("Agent detection background task failed: {error}"))
}
