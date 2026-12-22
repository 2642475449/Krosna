use super::status::resolve_branch_info;
use super::utils::{open_repo, run_git_text_command};

include!("ai_core.rs");

/// Inspect model and reasoning options supported by a commit-message generator agent.
#[tauri::command]
pub async fn git_inspect_commit_generator_options(
    agent_id: String,
    project_path: Option<String>,
    database: tauri::State<'_, std::sync::Arc<crate::database::Database>>,
) -> Result<CommitGeneratorCapabilities, AgentTextRunError> {
    let proxy = super::super::network_proxy::load_resolved_proxy(&database)?;
    tauri::async_runtime::spawn_blocking(move || {
        inspect_commit_generator_options_sync(agent_id, project_path, proxy)
    })
    .await
    .map_err(|e| AgentTextRunError::new(AgentTextErrorCode::ProcessFailed, Some(e.to_string())))?
}

/// Generate commit message using the explicitly selected agent (async).
#[tauri::command]
pub async fn git_generate_commit_message(
    project_path: String,
    agent_id: String,
    profile_instructions: String,
    model: Option<String>,
    reasoning_effort: Option<String>,
    database: tauri::State<'_, std::sync::Arc<crate::database::Database>>,
) -> Result<String, AgentTextRunError> {
    let proxy = super::super::network_proxy::load_resolved_proxy(&database)?;
    tauri::async_runtime::spawn_blocking(move || {
        git_generate_commit_message_sync(
            project_path,
            agent_id,
            profile_instructions,
            model,
            reasoning_effort,
            proxy,
        )
    })
    .await
    .map_err(|e| AgentTextRunError::new(AgentTextErrorCode::ProcessFailed, Some(e.to_string())))?
}
