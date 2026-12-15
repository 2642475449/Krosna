use git2::{DiffFlags, DiffOptions};
use std::path::Path;

use super::types::{
    GitDiffContentResult, GitDiffHunk, GitDiffHunkResult, GitDiffLine, GitDiffResult,
};
use super::utils::{
    decode_text_content, ensure_repository_allows_normal_commit, git_command, git_image_data_url,
    open_repo, resolve_worktree_file_path, with_git_repository_access, GitRepositoryAccess,
};

fn read_head_bytes(repo: &git2::Repository, file_path: &str) -> Result<Option<Vec<u8>>, String> {
    let head = match repo.head() {
        Ok(head) => head,
        Err(_) => return Ok(None),
    };
    let commit = head
        .peel_to_commit()
        .map_err(|e| format!("获取 HEAD 提交失败: {}", e))?;
    let tree = commit
        .tree()
        .map_err(|e| format!("读取 HEAD 树失败: {}", e))?;
    let entry = match tree.get_path(Path::new(file_path)) {
        Ok(entry) => entry,
        Err(_) => return Ok(None),
    };
    super::preview::read_blob(repo, entry.id()).map(Some)
}

fn read_index_bytes(repo: &git2::Repository, file_path: &str) -> Result<Option<Vec<u8>>, String> {
    let index = repo.index().map_err(|e| format!("读取索引失败: {}", e))?;
    let Some(entry) = index.get_path(Path::new(file_path), 0) else {
        return Ok(None);
    };
    super::preview::read_blob(repo, entry.id).map(Some)
}

fn read_worktree_bytes(
    repo: &git2::Repository,
    file_path: &str,
) -> Result<Option<Vec<u8>>, String> {
    let absolute_path = resolve_worktree_file_path(repo, file_path)?;
    if !absolute_path.exists() {
        return Ok(None);
    }
    super::preview::read_file(&absolute_path).map(Some)
}

fn read_diff_content(
    repo: &git2::Repository,
    file_path: &str,
    old_file_path: Option<&str>,
    staged: bool,
) -> Result<GitDiffContentResult, String> {
    let original_path = old_file_path.unwrap_or(file_path);
    let (original_bytes, modified_bytes, original_label, modified_label) = if staged {
        (
            read_head_bytes(repo, original_path)?,
            read_index_bytes(repo, file_path)?,
            "HEAD".to_string(),
            "索引".to_string(),
        )
    } else {
        let index_bytes = read_index_bytes(repo, original_path)?;
        let has_index_content = index_bytes.is_some();
        let original_bytes = match index_bytes {
            Some(bytes) => Some(bytes),
            None => read_head_bytes(repo, original_path)?,
        };
        (
            original_bytes,
            read_worktree_bytes(repo, file_path)?,
            if has_index_content { "索引" } else { "HEAD" }.to_string(),
            "工作树".to_string(),
        )
    };

    let original_image = original_bytes
        .as_deref()
        .and_then(|bytes| git_image_data_url(original_path, bytes));
    let modified_image = modified_bytes
        .as_deref()
        .and_then(|bytes| git_image_data_url(file_path, bytes));

    let has_image = original_image.is_some() || modified_image.is_some();
    let (original_content, modified_content, is_binary, kind) = if has_image {
        (String::new(), String::new(), true, "image")
    } else {
        match (
            decode_text_content(original_bytes.unwrap_or_default()),
            decode_text_content(modified_bytes.unwrap_or_default()),
        ) {
            (Ok(original), Ok(modified)) => (original, modified, false, "text"),
            _ => (String::new(), String::new(), true, "binary"),
        }
    };
    Ok(GitDiffContentResult {
        file_path: file_path.to_string(), original_content, modified_content, is_binary,
        content_kind: Some(kind.to_string()), original_image, modified_image,
        original_label, modified_label,
    })
}

/// Get diff for a file.
#[tauri::command]
pub async fn git_diff(project_path: String, file_path: String) -> Result<GitDiffResult, String> {
    crate::commands::run_background_task("git_diff", move || {
        git_diff_blocking(project_path, file_path)
    })
    .await
}

pub fn git_diff_blocking(project_path: String, file_path: String) -> Result<GitDiffResult, String> {
    with_git_repository_access(&project_path, GitRepositoryAccess::Read, || {
        let repo = open_repo(&project_path)?;
        resolve_worktree_file_path(&repo, &file_path)?;

        let mut opts = DiffOptions::new();
        opts.pathspec(&file_path);

        // Try unstaged diff first (workdir vs index)
        let diff = repo
            .diff_index_to_workdir(None, Some(&mut opts))
            .map_err(|e| format!("生成 diff 失败: {}", e))?;

        let mut is_binary = false;
        for delta in diff.deltas() {
            if delta.flags().contains(DiffFlags::BINARY) {
                is_binary = true;
                break;
            }
        }

        let mut diff_bytes = Vec::new();
        diff.print(git2::DiffFormat::Patch, |_delta, _hunk, line| {
            diff_bytes.extend_from_slice(line.content());
            true
        })
        .map_err(|e| format!("打印 diff 失败: {}", e))?;

        let mut diff_text = String::from_utf8_lossy(&diff_bytes).to_string();

        // If no unstaged diff, try staged diff (index vs HEAD)
        if diff_text.is_empty() {
            let mut opts2 = DiffOptions::new();
            opts2.pathspec(&file_path);

            let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());

            let staged_diff = repo
                .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts2))
                .map_err(|e| format!("生成 staged diff 失败: {}", e))?;

            for delta in staged_diff.deltas() {
                if delta.flags().contains(DiffFlags::BINARY) {
                    is_binary = true;
                }
            }

            let mut staged_bytes = Vec::new();
            staged_diff
                .print(git2::DiffFormat::Patch, |_delta, _hunk, line| {
                    staged_bytes.extend_from_slice(line.content());
                    true
                })
                .map_err(|e| format!("打印 staged diff 失败: {}", e))?;

            diff_text = String::from_utf8_lossy(&staged_bytes).to_string();
        }

        Ok(GitDiffResult {
            file_path,
            diff_text,
            is_binary,
        })
    })
}

/// Get diff content (original vs modified).
#[tauri::command]
pub async fn git_diff_content(
    project_path: String,
    file_path: String,
    old_file_path: Option<String>,
    staged: bool,
) -> Result<GitDiffContentResult, String> {
    crate::commands::run_background_task("git_diff_content", move || {
        git_diff_content_blocking(project_path, file_path, old_file_path, staged)
    })
    .await
}

pub fn git_diff_content_blocking(
    project_path: String,
    file_path: String,
    old_file_path: Option<String>,
    staged: bool,
) -> Result<GitDiffContentResult, String> {
    with_git_repository_access(&project_path, GitRepositoryAccess::Read, || {
        let repo = open_repo(&project_path)?;
        resolve_worktree_file_path(&repo, &file_path)?;
        if let Some(old_path) = old_file_path.as_deref() {
            resolve_worktree_file_path(&repo, old_path)?;
        }
        read_diff_content(&repo, &file_path, old_file_path.as_deref(), staged)
    })
}

/// Get diff hunks for a file.
#[tauri::command]
pub async fn git_diff_hunks(
    project_path: String,
    file_path: String,
    staged: bool,
) -> Result<GitDiffHunkResult, String> {
    crate::commands::run_background_task("git_diff_hunks", move || {
        git_diff_hunks_blocking(project_path, file_path, staged)
    })
    .await
}

pub fn git_diff_hunks_blocking(
    project_path: String,
    file_path: String,
    staged: bool,
) -> Result<GitDiffHunkResult, String> {
    with_git_repository_access(&project_path, GitRepositoryAccess::Read, || {
        let repo = open_repo(&project_path)?;
        resolve_worktree_file_path(&repo, &file_path)?;
        let mut opts = DiffOptions::new();
        opts.pathspec(&file_path);

        let diff = if staged {
            let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            repo.diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))
                .map_err(|e| format!("生成 staged diff 失败: {}", e))?
        } else {
            repo.diff_index_to_workdir(None, Some(&mut opts))
                .map_err(|e| format!("生成 diff 失败: {}", e))?
        };

        // Use print() to collect patch data, then parse hunks from it
        let mut patch_bytes = Vec::new();
        diff.print(git2::DiffFormat::Patch, |_delta, _hunk, line| {
            patch_bytes.extend_from_slice(line.content());
            true
        })
        .map_err(|e| format!("打印 diff 失败: {}", e))?;

        let patch_text = String::from_utf8_lossy(&patch_bytes);
        let hunks = parse_patch_hunks(&patch_text);

        Ok(GitDiffHunkResult { file_path, hunks })
    })
}

/// Parse patch text into structured hunks.
pub(crate) fn parse_patch_hunks(patch_text: &str) -> Vec<GitDiffHunk> {
    let mut hunks = Vec::new();
    let mut current_hunk: Option<GitDiffHunk> = None;

    for line in patch_text.lines() {
        if line.starts_with("@@") {
            // Save previous hunk
            if let Some(h) = current_hunk.take() {
                hunks.push(h);
            }

            // Parse hunk header: @@ -old_start,old_lines +new_start,new_lines @@
            let (old_start, old_lines, new_start, new_lines) = parse_hunk_header(line);

            current_hunk = Some(GitDiffHunk {
                old_start,
                old_lines,
                new_start,
                new_lines,
                header: line.to_string(),
                lines: Vec::new(),
            });
        } else if let Some(ref mut hunk) = current_hunk {
            let (origin, content) = if let Some(rest) = line.strip_prefix('+') {
                ('+', rest.to_string())
            } else if let Some(rest) = line.strip_prefix('-') {
                ('-', rest.to_string())
            } else if let Some(rest) = line.strip_prefix(' ') {
                (' ', rest.to_string())
            } else if line.starts_with("\\") {
                ('\\', line.to_string())
            } else {
                (' ', line.to_string())
            };

            hunk.lines.push(GitDiffLine {
                origin,
                content,
                old_lineno: None,
                new_lineno: None,
            });
        }
    }

    // Don't forget the last hunk
    if let Some(h) = current_hunk.take() {
        hunks.push(h);
    }

    hunks
}

/// Parse hunk header line to extract line numbers.
fn parse_hunk_header(header: &str) -> (u32, u32, u32, u32) {
    // Format: @@ -old_start,old_lines +new_start,new_lines @@
    let parts: Vec<&str> = header.split_whitespace().collect();
    if parts.len() < 3 {
        return (0, 0, 0, 0);
    }

    let old = parts[1]; // -old_start,old_lines
    let new = parts[2]; // +new_start,new_lines

    let (old_start, old_lines) = parse_range(old);
    let (new_start, new_lines) = parse_range(new);

    (old_start, old_lines, new_start, new_lines)
}

/// Parse a range like "-10,5" or "+10,5".
fn parse_range(range: &str) -> (u32, u32) {
    let range = range.trim_start_matches('-').trim_start_matches('+');
    let parts: Vec<&str> = range.split(',').collect();
    let start = parts.first().and_then(|s| s.parse().ok()).unwrap_or(0);
    let lines = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    (start, lines)
}

fn git_patch_text(project_path: &str, file_path: &str, staged: bool) -> Result<String, String> {
    let path = crate::path_utils::normalize_input_path(project_path);
    let mut args = vec!["diff", "--no-ext-diff", "--unified=3"];
    if staged {
        args.push("--cached");
    }
    args.push("--");
    args.push(file_path);

    let output = git_command()
        .args(&args)
        .current_dir(&path)
        .output()
        .map_err(|e| format!("执行 git diff 失败: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "生成 diff 失败".to_string()
        } else {
            stderr
        });
    }

    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn single_hunk_patch(patch_text: &str, hunk_header: &str) -> Result<String, String> {
    let target_header = hunk_header.trim();
    let target_range = parse_hunk_header(target_header);
    let mut file_header = String::new();
    let mut hunk_body = String::new();
    let mut in_target_hunk = false;
    let mut saw_any_hunk = false;

    for raw_line in patch_text.split_inclusive('\n') {
        let trimmed = raw_line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.starts_with("@@") {
            saw_any_hunk = true;
            if in_target_hunk {
                break;
            }
            let same_header = trimmed.trim() == target_header;
            let same_range = target_range != (0, 0, 0, 0) && parse_hunk_header(trimmed) == target_range;
            in_target_hunk = same_header || same_range;
            if in_target_hunk {
                hunk_body.push_str(raw_line);
            }
            continue;
        }

        if !saw_any_hunk {
            file_header.push_str(raw_line);
        } else if in_target_hunk {
            hunk_body.push_str(raw_line);
        }
    }

    if hunk_body.is_empty() {
        return Err("未找到匹配的 hunk".to_string());
    }

    let mut result = String::with_capacity(file_header.len() + hunk_body.len() + 1);
    result.push_str(&file_header);
    result.push_str(&hunk_body);
    if !result.ends_with('\n') {
        result.push('\n');
    }
    Ok(result)
}

fn apply_hunk_patch(
    project_path: &str,
    patch: &str,
    cached: bool,
    reverse: bool,
) -> Result<(), String> {
    let path = crate::path_utils::normalize_input_path(project_path);
    let mut args = vec!["apply"];
    if cached {
        args.push("--cached");
    }
    if reverse {
        args.push("--reverse");
    }

    let mut output = git_command()
        .args(&args)
        .current_dir(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 git apply 失败: {}", e))?;

    if let Some(mut stdin) = output.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| format!("写入 patch 失败: {}", e))?;
    }

    let result = output
        .wait_with_output()
        .map_err(|e| format!("等待 git apply 完成失败: {}", e))?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "应用 hunk 失败".to_string()
        } else {
            stderr
        });
    }

    Ok(())
}

fn apply_single_hunk(
    project_path: &str,
    file_path: &str,
    hunk_header: &str,
    staged: bool,
    cached: bool,
    reverse: bool,
) -> Result<(), String> {
    let repo = open_repo(project_path)?;
    resolve_worktree_file_path(&repo, file_path)?;
    ensure_repository_allows_normal_commit(&repo)?;
    drop(repo);
    let patch_text = git_patch_text(project_path, file_path, staged)?;
    let patch = single_hunk_patch(&patch_text, hunk_header)?;
    apply_hunk_patch(project_path, &patch, cached, reverse)
}

/// Stage a specific hunk by its header.
#[tauri::command]
pub async fn git_stage_hunk(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    crate::commands::run_background_task("git_stage_hunk", move || {
        git_stage_hunk_blocking(project_path, file_path, hunk_header)
    })
    .await
}

#[allow(unreachable_code)]
pub fn git_stage_hunk_blocking(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    return with_git_repository_access(&project_path, GitRepositoryAccess::Write, || {
        apply_single_hunk(&project_path, &file_path, &hunk_header, false, true, false)
    });

    let path = crate::path_utils::normalize_input_path(&project_path);

    // Get the patch for the file (unstaged)
    let repo = open_repo(&project_path)?;
    let mut opts = DiffOptions::new();
    opts.pathspec(&file_path);

    let diff = repo
        .diff_index_to_workdir(None, Some(&mut opts))
        .map_err(|e| format!("生成 diff 失败: {}", e))?;

    // Build the full patch text, filtering to only the matching hunk
    let mut patch_bytes = Vec::new();
    let mut in_target_hunk = false;
    let mut file_header_written = false;

    diff.print(git2::DiffFormat::Patch, |_delta, hunk, line| {
        let hunk_header_bytes = hunk.map(|h| h.header().to_vec());

        if let Some(ref header_bytes) = hunk_header_bytes {
            let header = String::from_utf8_lossy(header_bytes).trim().to_string();
            if header == hunk_header {
                in_target_hunk = true;
                if !file_header_written {
                    // Write file header (diff --git a/... b/... etc.)
                    // We need to construct this from the delta info
                    file_header_written = true;
                }
            } else {
                in_target_hunk = false;
            }
        }

        if in_target_hunk {
            patch_bytes.extend_from_slice(line.content());
        }

        true
    })
    .map_err(|e| format!("打印 diff 失败: {}", e))?;

    if patch_bytes.is_empty() {
        return Err("未找到匹配的 hunk".to_string());
    }

    // Use git apply --cached to stage the hunk
    let patch = String::from_utf8_lossy(&patch_bytes).to_string();

    // Construct a minimal patch with file header
    let full_patch = format!(
        "diff --git a/{0} b/{0}\n--- a/{0}\n+++ b/{0}\n{1}",
        file_path, patch
    );

    let mut output = git_command()
        .args(["apply", "--cached", "--unidiff-zero"])
        .current_dir(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 git apply 失败: {}", e))?;

    // Write patch to stdin
    if let Some(mut stdin) = output.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(full_patch.as_bytes())
            .map_err(|e| format!("写入 patch 失败: {}", e))?;
    }

    let result = output
        .wait_with_output()
        .map_err(|e| format!("等待 git apply 完成失败: {}", e))?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if !stderr.is_empty() {
            stderr
        } else {
            "暂存 hunk 失败".to_string()
        });
    }

    Ok(())
}

/// Unstage a specific hunk by its header (reverse apply).
#[tauri::command]
pub async fn git_unstage_hunk(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    crate::commands::run_background_task("git_unstage_hunk", move || {
        git_unstage_hunk_blocking(project_path, file_path, hunk_header)
    })
    .await
}

#[allow(unreachable_code)]
pub fn git_unstage_hunk_blocking(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    return with_git_repository_access(&project_path, GitRepositoryAccess::Write, || {
        apply_single_hunk(&project_path, &file_path, &hunk_header, true, true, true)
    });

    let path = crate::path_utils::normalize_input_path(&project_path);

    // Get the patch for the file (staged diff: index vs HEAD)
    let repo = open_repo(&project_path)?;
    let mut opts = DiffOptions::new();
    opts.pathspec(&file_path);

    let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
    let diff = repo
        .diff_tree_to_index(head_tree.as_ref(), None, Some(&mut opts))
        .map_err(|e| format!("生成 staged diff 失败: {}", e))?;

    // Build the patch for the matching hunk
    let mut patch_bytes = Vec::new();
    let mut in_target_hunk = false;

    diff.print(git2::DiffFormat::Patch, |_delta, hunk, line| {
        let hunk_header_bytes = hunk.map(|h| h.header().to_vec());

        if let Some(ref header_bytes) = hunk_header_bytes {
            let header = String::from_utf8_lossy(header_bytes).trim().to_string();
            if header == hunk_header {
                in_target_hunk = true;
            } else {
                in_target_hunk = false;
            }
        }

        if in_target_hunk {
            patch_bytes.extend_from_slice(line.content());
        }

        true
    })
    .map_err(|e| format!("打印 diff 失败: {}", e))?;

    if patch_bytes.is_empty() {
        return Err("未找到匹配的 hunk".to_string());
    }

    let patch = String::from_utf8_lossy(&patch_bytes).to_string();
    let full_patch = format!(
        "diff --git a/{0} b/{0}\n--- a/{0}\n+++ b/{0}\n{1}",
        file_path, patch
    );

    // Use git apply --cached --reverse to unstage
    let mut output = git_command()
        .args(["apply", "--cached", "--reverse", "--unidiff-zero"])
        .current_dir(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 git apply 失败: {}", e))?;

    if let Some(mut stdin) = output.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(full_patch.as_bytes())
            .map_err(|e| format!("写入 patch 失败: {}", e))?;
    }

    let result = output
        .wait_with_output()
        .map_err(|e| format!("等待 git apply 完成失败: {}", e))?;

    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        return Err(if !stderr.is_empty() {
            stderr
        } else {
            "取消暂存 hunk 失败".to_string()
        });
    }

    Ok(())
}

/// Discard a specific unstaged hunk in the working tree by its header.
#[tauri::command]
pub async fn git_discard_hunk(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    crate::commands::run_background_task("git_discard_hunk", move || {
        git_discard_hunk_blocking(project_path, file_path, hunk_header)
    })
    .await
}

pub fn git_discard_hunk_blocking(
    project_path: String,
    file_path: String,
    hunk_header: String,
) -> Result<(), String> {
    with_git_repository_access(&project_path, GitRepositoryAccess::Write, || {
        apply_single_hunk(&project_path, &file_path, &hunk_header, false, false, true)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        git_diff_content_blocking, git_diff_hunks_blocking, git_discard_hunk_blocking,
        git_stage_hunk_blocking, git_unstage_hunk_blocking,
    };
    use git2::{Repository, Signature};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_repo(label: &str) -> (PathBuf, Repository) {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "krosna-git-binary-diff-{label}-{}-{suffix}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        let repo = Repository::init(&path).unwrap();
        (path, repo)
    }

    fn write_binary(path: &Path, marker: u8) {
        fs::write(path, [0, 159, 146, 150, marker]).unwrap();
    }

    fn add_to_index(repo: &Repository, file_name: &str) {
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(file_name)).unwrap();
        index.write().unwrap();
    }

    fn commit_index(repo: &Repository) {
        let mut index = repo.index().unwrap();
        let tree_id = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_id).unwrap();
        let signature = Signature::now("Krosna Test", "krosna@example.com").unwrap();
        repo.commit(Some("HEAD"), &signature, &signature, "binary", &tree, &[])
            .unwrap();
    }

    #[test]
    fn preview_budget_applies_to_worktree_index_and_head() {
        let root = tempfile::tempdir().unwrap();
        let repo = Repository::init(root.path()).unwrap();
        let path = root.path().join("large.txt");
        let project = root.path().to_string_lossy().into_owned();
        let preview = |staged| git_diff_content_blocking(project.clone(), "large.txt".into(), None, staged);
        fs::write(&path, vec![b'x'; super::super::preview::MAX_GIT_PREVIEW_BYTES + 1]).unwrap();
        assert_eq!(preview(false).unwrap_err(), "FILE_PREVIEW_TOO_LARGE:git:8");
        add_to_index(&repo, "large.txt");
        fs::write(&path, "small worktree").unwrap();
        assert_eq!(preview(true).unwrap_err(), "FILE_PREVIEW_TOO_LARGE:git:8");
        assert_eq!(preview(false).unwrap_err(), "FILE_PREVIEW_TOO_LARGE:git:8");
        commit_index(&repo);
        add_to_index(&repo, "large.txt");
        assert_eq!(preview(true).unwrap_err(), "FILE_PREVIEW_TOO_LARGE:git:8");
        // 暂存区与工作区均小于上限时，不读取较大的 HEAD，正常显示未暂存预览。
        fs::write(&path, "small changed 工作树").unwrap();
        let result = preview(false).unwrap();
        assert_eq!(result.original_content, "small worktree");
        assert_eq!(result.modified_content, "small changed 工作树");
        assert!(!result.is_binary);
    }

    #[test]
    fn untracked_binary_content_is_a_supported_non_diff() {
        let (root, repo) = temp_repo("untracked");
        write_binary(&root.join("image.png"), 1);

        let result = git_diff_content_blocking(
            root.to_string_lossy().into_owned(),
            "image.png".to_string(),
            None,
            false,
        )
        .expect("binary content should not be an error");

        assert!(result.is_binary);
        assert_eq!(result.content_kind.as_deref(), Some("image"));
        assert!(result
            .modified_image
            .as_deref()
            .is_some_and(|image| image.starts_with("data:image/png;base64,")));
        drop(repo);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tracked_binary_content_is_a_supported_non_diff_when_staged_or_unstaged() {
        let (root, repo) = temp_repo("tracked");
        let file_name = "image.png";
        write_binary(&root.join(file_name), 1);
        add_to_index(&repo, file_name);
        commit_index(&repo);

        write_binary(&root.join(file_name), 2);
        let unstaged = git_diff_content_blocking(
            root.to_string_lossy().into_owned(),
            file_name.to_string(),
            None,
            false,
        )
        .expect("unstaged binary content should not be an error");
        assert!(unstaged.is_binary);
        assert_eq!(unstaged.content_kind.as_deref(), Some("image"));

        add_to_index(&repo, file_name);
        let staged = git_diff_content_blocking(
            root.to_string_lossy().into_owned(),
            file_name.to_string(),
            None,
            true,
        )
        .expect("staged binary content should not be an error");
        assert!(staged.is_binary);
        assert_eq!(staged.content_kind.as_deref(), Some("image"));

        drop(repo);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn diff_content_rejects_a_path_outside_the_worktree() {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let parent = std::env::temp_dir().join(format!(
            "krosna-git-diff-path-safety-{}-{suffix}",
            std::process::id()
        ));
        let root = parent.join("project");
        fs::create_dir_all(&root).unwrap();
        fs::write(parent.join("outside.txt"), "must not be readable").unwrap();
        let repo = Repository::init(&root).unwrap();

        let error = git_diff_content_blocking(
            root.to_string_lossy().into_owned(),
            "../outside.txt".to_string(),
            None,
            false,
        )
        .unwrap_err();

        assert!(error.contains("工作树之外"));
        drop(repo);
        fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn stage_unstage_and_discard_single_hunk_preserve_other_changes() {
        let (root, repo) = temp_repo("hunk-actions");
        let file_name = "sample.txt";
        let initial_lines: Vec<String> = (1..=20).map(|i| format!("line-{i}")).collect();
        fs::write(root.join(file_name), format!("{}\n", initial_lines.join("\n"))).unwrap();
        add_to_index(&repo, file_name);
        commit_index(&repo);

        let mut modified_lines = initial_lines.clone();
        modified_lines[1] = "line-2-edited".to_string();
        modified_lines[17] = "line-18-edited".to_string();
        fs::write(root.join(file_name), format!("{}\n", modified_lines.join("\n"))).unwrap();

        let project = root.to_string_lossy().into_owned();
        let unstaged_before = git_diff_hunks_blocking(project.clone(), file_name.to_string(), false)
            .expect("should list two unstaged hunks");
        assert_eq!(unstaged_before.hunks.len(), 2);

        // Stage first hunk only
        git_stage_hunk_blocking(
            project.clone(),
            file_name.to_string(),
            unstaged_before.hunks[0].header.clone(),
        )
        .expect("stage first hunk should succeed");

        let staged_after = git_diff_hunks_blocking(project.clone(), file_name.to_string(), true)
            .expect("should list one staged hunk");
        let unstaged_after_stage =
            git_diff_hunks_blocking(project.clone(), file_name.to_string(), false)
                .expect("should list one remaining unstaged hunk");
        assert_eq!(staged_after.hunks.len(), 1);
        assert_eq!(unstaged_after_stage.hunks.len(), 1);

        // Unstage the staged hunk
        git_unstage_hunk_blocking(
            project.clone(),
            file_name.to_string(),
            staged_after.hunks[0].header.clone(),
        )
        .expect("unstage hunk should succeed");
        let unstaged_restored =
            git_diff_hunks_blocking(project.clone(), file_name.to_string(), false)
                .expect("should restore two unstaged hunks");
        assert_eq!(unstaged_restored.hunks.len(), 2);

        // Discard second hunk only
        git_discard_hunk_blocking(
            project.clone(),
            file_name.to_string(),
            unstaged_restored.hunks[1].header.clone(),
        )
        .expect("discard second hunk should succeed");

        let final_content = fs::read_to_string(root.join(file_name)).unwrap();
        let final_lines: Vec<&str> = final_content.lines().collect();
        assert!(final_lines.contains(&"line-2-edited"));
        assert!(final_lines.contains(&"line-18"));
        assert!(!final_lines.contains(&"line-18-edited"));

        drop(repo);
        fs::remove_dir_all(root).unwrap();
    }
}
