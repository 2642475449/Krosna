//! Apply a visual line change without context matching. Both input strings
//! are the exact UTF-8 snapshots returned by git_diff_content.
use super::{preview, utils};
use crate::commands::native_editor::dirty_file;
include!("range_shared.rs");

#[tauri::command]
pub async fn git_apply_diff_range(
    project_path: String,
    file_path: String,
    action: String,
    original: String,
    modified: String,
    range: [usize; 4],
) -> Result<[usize; 4], String> {
    utils::run_git_write(project_path.clone(), "git_apply_diff_range", move || {
        let repo = utils::open_repo(&project_path)?;
        apply(&repo, &file_path, &action, &original, &modified, range)
    })
    .await
}
