#[tauri::command]
pub fn sync_workspace_chrome(
    window: tauri::WebviewWindow,
    frame: crate::workspace_surface::ChromeFrame,
) -> Result<bool, String> {
    crate::workspace_surface::publish(&window, frame)
}

#[tauri::command]
pub fn sync_workspace_terminals(
    window: tauri::WebviewWindow,
    frame: crate::workspace_surface::TerminalFrame,
) -> Result<bool, String> {
    crate::workspace_surface::publish_terminals(&window, frame)
}
