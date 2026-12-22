include!("codex_titles_core.rs");

#[tauri::command]
pub async fn read_codex_session_titles(
    session_ids: Vec<String>,
) -> Result<HashMap<String, String>, String> {
    super::run_background_task("read_codex_session_titles", move || {
        let home = crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex)?;
        read_titles(&home.join("session_index.jsonl"), &session_ids)
    })
    .await
}
