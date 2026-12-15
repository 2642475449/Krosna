use std::path::Path;

use git2::{Commit, Delta, DiffOptions, ErrorCode, Oid, Repository, Tree};

use super::types::{
    GitDiffContentResult, GitFileAtCommitResult, GitFileHistoryCommit, GitGraphChangedFile,
    GitGraphCommit, GitGraphCommitDetail,
};
use super::utils::{
    collect_commit_refs, decode_text_content, git_image_data_url, open_repo, run_git_read,
};

/// 默认分页大小
const DEFAULT_HISTORY_PAGE_SIZE: usize = 100;
/// 单次请求允许的最大分页大小；提交历史总数不受此值限制
const MAX_HISTORY_PAGE_SIZE: usize = 200;
/// 短 OID 长度
const SHORT_OID_LENGTH: usize = 7;

/// Get commit history for graph.
#[tauri::command]
pub async fn git_graph_history(
    project_path: String,
    limit: Option<usize>,
    cursor: Option<String>,
    file_path: Option<String>,
) -> Result<Vec<GitGraphCommit>, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "读取 Git 提交历史", move || {
        git_graph_history_sync(project_path, limit, cursor, file_path)
    })
    .await
}

fn git_graph_history_sync(
    project_path: String,
    limit: Option<usize>,
    cursor: Option<String>,
    file_path: Option<String>,
) -> Result<Vec<GitGraphCommit>, String> {
    let repo = open_repo(&project_path)?;
    let file_path = file_path
        .map(|path| path.trim().replace('\\', "/"))
        .filter(|path| !path.is_empty());
    let refs_by_oid = collect_commit_refs(&repo)?;
    let mut revwalk = repo
        .revwalk()
        .map_err(|e| format!("创建提交历史遍历失败: {}", e))?;
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .map_err(|e| format!("设置提交历史排序失败: {}", e))?;
    revwalk
        .push_head()
        .map_err(|e| format!("读取 HEAD 提交历史失败: {}", e))?;
    for reference_glob in ["refs/heads/*", "refs/remotes/*", "refs/tags/*"] {
        revwalk
            .push_glob(reference_glob)
            .map_err(|e| format!("读取 Git 引用 {} 的提交历史失败: {}", reference_glob, e))?;
    }

    let page_size = limit
        .unwrap_or(DEFAULT_HISTORY_PAGE_SIZE)
        .clamp(1, MAX_HISTORY_PAGE_SIZE);
    let mut commits = Vec::new();
    let mut cursor_reached = cursor.is_none();

    for oid_result in revwalk {
        let oid = oid_result.map_err(|e| format!("遍历提交历史失败: {}", e))?;
        if !cursor_reached {
            if cursor.as_deref() == Some(oid.to_string().as_str()) {
                cursor_reached = true;
            }
            continue;
        }

        let commit = repo
            .find_commit(oid)
            .map_err(|e| format!("读取提交 {} 失败: {}", oid, e))?;
        if let Some(file_path) = file_path.as_deref() {
            if !commit_touches_path(&repo, &commit, file_path)? {
                continue;
            }
        }
        let refs = refs_by_oid
            .get(&oid.to_string())
            .cloned()
            .unwrap_or_default();
        commits.push(graph_commit(&commit, refs));

        if commits.len() >= page_size {
            break;
        }
    }

    Ok(commits)
}

fn graph_commit(commit: &Commit<'_>, refs: Vec<super::types::GitGraphRef>) -> GitGraphCommit {
    let oid = commit.id().to_string();
    GitGraphCommit {
        short_oid: oid[..SHORT_OID_LENGTH].to_string(),
        oid,
        summary: commit.summary().unwrap_or("无提交信息").to_string(),
        author_name: commit.author().name().unwrap_or("Unknown").to_string(),
        author_email: commit.author().email().unwrap_or("").to_string(),
        timestamp_ms: commit.time().seconds().saturating_mul(1000),
        parent_oids: commit.parent_ids().map(|id| id.to_string()).collect(),
        refs,
    }
}

#[tauri::command]
pub async fn git_graph_commit(project_path: String, oid: String) -> Result<GitGraphCommit, String> {
    run_git_read(project_path.clone(), "定位 Git 提交", move || {
        let repo = open_repo(&project_path)?;
        let id = Oid::from_str(&oid).map_err(|e| e.to_string())?;
        let commit = repo.find_commit(id).map_err(|e| e.to_string())?;
        let refs = collect_commit_refs(&repo)?
            .remove(&id.to_string())
            .unwrap_or_default();
        Ok(graph_commit(&commit, refs))
    })
    .await
}

fn commit_touches_path(
    repo: &Repository,
    commit: &Commit<'_>,
    file_path: &str,
) -> Result<bool, String> {
    let tree = commit
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", commit.id(), e))?;
    let parent_tree = if commit.parent_count() > 0 {
        Some(
            commit
                .parent(0)
                .map_err(|e| format!("读取提交 {} 的父提交失败: {}", commit.id(), e))?
                .tree()
                .map_err(|e| format!("读取提交 {} 的父树失败: {}", commit.id(), e))?,
        )
    } else {
        None
    };
    let mut options = DiffOptions::new();
    options.pathspec(file_path).disable_pathspec_match(true);
    let diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut options))
        .map_err(|e| {
            format!(
                "读取文件 {} 在提交 {} 的更改失败: {}",
                file_path,
                commit.id(),
                e
            )
        })?;
    let changed = diff
        .deltas()
        .any(|delta| delta.status() != Delta::Unmodified);
    Ok(changed)
}

/// Get commit detail for graph hover card.
#[tauri::command]
pub async fn git_graph_commit_detail(
    project_path: String,
    oid: String,
) -> Result<GitGraphCommitDetail, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "读取 Git 提交详情", move || {
        git_graph_commit_detail_sync(project_path, oid)
    })
    .await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitGraphCommitFiles {
    body: String,
    files: Vec<GitGraphChangedFile>,
}

// A tree comparison can list paths without decompressing every added blob.
// Keep line statistics off the first-paint path, especially for root commits.
#[tauri::command]
pub async fn git_graph_commit_files(
    project_path: String,
    oid: String,
) -> Result<GitGraphCommitFiles, String> {
    run_git_read(project_path.clone(), "读取提交文件", move || {
        let repo = open_repo(&project_path)?;
        let (commit, diff) = commit_diff(&repo, &oid)?;
        Ok(GitGraphCommitFiles {
            body: commit.body().unwrap_or("").trim().to_owned(),
            files: changed_files(&diff),
        })
    })
    .await
}

#[tauri::command]
pub async fn git_graph_commit_stats(
    project_path: String,
    oid: String,
) -> Result<[usize; 2], String> {
    run_git_read(project_path.clone(), "读取提交行数", move || {
        let repo = open_repo(&project_path)?;
        let (_, diff) = commit_diff(&repo, &oid)?;
        let stats = diff.stats().map_err(|e| e.to_string())?;
        Ok([stats.insertions(), stats.deletions()])
    })
    .await
}

fn commit_diff<'a>(
    repo: &'a Repository,
    oid: &str,
) -> Result<(Commit<'a>, git2::Diff<'a>), String> {
    let commit_oid = Oid::from_str(&oid).map_err(|e| format!("解析提交 OID 失败: {}", e))?;
    let commit = repo
        .find_commit(commit_oid)
        .map_err(|e| format!("读取提交 {} 失败: {}", oid, e))?;
    let tree = commit
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", oid, e))?;

    let parent_tree = if commit.parent_count() > 0 {
        Some(
            commit
                .parent(0)
                .map_err(|e| format!("读取提交 {} 的父提交失败: {}", oid, e))?
                .tree()
                .map_err(|e| format!("读取提交 {} 的父树失败: {}", oid, e))?,
        )
    } else {
        None
    };

    let mut diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None)
        .map_err(|e| format!("计算提交 {} 的差异失败: {}", oid, e))?;
    if parent_tree.is_some() {
        diff.find_similar(None)
            .map_err(|e| format!("Detecting renamed files for commit {} failed: {}", oid, e))?;
    }
    Ok((commit, diff))
}

fn changed_files(diff: &git2::Diff<'_>) -> Vec<GitGraphChangedFile> {
    diff.deltas()
        .filter_map(|delta| {
            let status = graph_file_status(delta.status())?;
            let old_path = delta
                .old_file()
                .path()
                .map(|path| path.to_string_lossy().into_owned());
            let new_path = delta
                .new_file()
                .path()
                .map(|path| path.to_string_lossy().into_owned());
            let path = new_path.clone().or_else(|| old_path.clone())?;
            let old_path = old_path.filter(|old_path| Some(old_path) != new_path.as_ref());

            Some(GitGraphChangedFile {
                path,
                old_path,
                status: status.to_string(),
            })
        })
        .collect()
}

fn git_graph_commit_detail_sync(
    project_path: String,
    oid: String,
) -> Result<GitGraphCommitDetail, String> {
    let repo = open_repo(&project_path)?;
    let (commit, diff) = commit_diff(&repo, &oid)?;
    let stats = diff
        .stats()
        .map_err(|e| format!("读取提交 {} 的统计信息失败: {}", oid, e))?;

    let files = changed_files(&diff);
    Ok(GitGraphCommitDetail {
        oid,
        body: commit.body().unwrap_or("").trim().to_string(),
        changed_files: stats.files_changed(),
        insertions: stats.insertions(),
        deletions: stats.deletions(),
        files,
    })
}
fn graph_file_status(status: Delta) -> Option<&'static str> {
    match status {
        Delta::Added => Some("added"),
        Delta::Deleted => Some("deleted"),
        Delta::Modified => Some("modified"),
        Delta::Renamed => Some("renamed"),
        Delta::Copied => Some("copied"),
        Delta::Typechange => Some("typechange"),
        Delta::Conflicted => Some("conflicted"),
        Delta::Untracked => Some("untracked"),
        Delta::Unreadable => Some("unreadable"),
        Delta::Unmodified | Delta::Ignored => None,
    }
}

fn read_tree_blob(
    repo: &Repository,
    tree: Option<&Tree<'_>>,
    file_path: &str,
) -> Result<Vec<u8>, String> {
    let Some(tree) = tree else {
        return Ok(Vec::new());
    };
    let entry = match tree.get_path(Path::new(file_path)) {
        Ok(entry) => entry,
        Err(error) if error.code() == ErrorCode::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "Reading committed file {} failed: {}",
                file_path, error
            ))
        }
    };
    super::preview::read_blob(repo, entry.id())
}

#[tauri::command]
pub async fn git_graph_file_diff(
    project_path: String,
    oid: String,
    file_path: String,
    old_file_path: Option<String>,
) -> Result<GitDiffContentResult, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "Read Git history file diff", move || {
        git_graph_file_diff_sync(project_path, oid, file_path, old_file_path)
    })
    .await
}

fn git_graph_file_diff_sync(
    project_path: String,
    oid: String,
    file_path: String,
    old_file_path: Option<String>,
) -> Result<GitDiffContentResult, String> {
    let repo = open_repo(&project_path)?;
    let commit_oid =
        Oid::from_str(&oid).map_err(|e| format!("Parsing commit OID failed: {}", e))?;
    let commit = repo
        .find_commit(commit_oid)
        .map_err(|e| format!("Reading commit {} failed: {}", oid, e))?;
    let tree = commit
        .tree()
        .map_err(|e| format!("Reading tree for commit {} failed: {}", oid, e))?;
    let parent_tree = if commit.parent_count() > 0 {
        Some(
            commit
                .parent(0)
                .map_err(|e| format!("Reading parent for commit {} failed: {}", oid, e))?
                .tree()
                .map_err(|e| format!("Reading parent tree for commit {} failed: {}", oid, e))?,
        )
    } else {
        None
    };

    let original_path = old_file_path.as_deref().unwrap_or(&file_path);
    let original_bytes = read_tree_blob(&repo, parent_tree.as_ref(), original_path)?;
    let modified_bytes = read_tree_blob(&repo, Some(&tree), &file_path)?;
    let short_oid: String = oid.chars().take(SHORT_OID_LENGTH).collect();
    let parent_label = commit
        .parent_id(0)
        .ok()
        .map(|parent_oid| {
            parent_oid
                .to_string()
                .chars()
                .take(SHORT_OID_LENGTH)
                .collect()
        })
        .unwrap_or_else(|| "empty".to_string());

    let original_image = git_image_data_url(original_path, &original_bytes);
    let modified_image = git_image_data_url(&file_path, &modified_bytes);
    let has_image_preview = original_image.is_some() || modified_image.is_some();
    let (original_content, modified_content, is_binary, content_kind) = if has_image_preview {
        (String::new(), String::new(), true, "image")
    } else {
        match (
            decode_text_content(original_bytes),
            decode_text_content(modified_bytes),
        ) {
            (Ok(original), Ok(modified)) => (original, modified, false, "text"),
            _ => (String::new(), String::new(), true, "binary"),
        }
    };

    Ok(GitDiffContentResult {
        file_path: file_path.clone(),
        original_content,
        modified_content,
        is_binary,
        content_kind: Some(content_kind.to_string()),
        original_image,
        modified_image,
        original_label: parent_label,
        modified_label: short_oid,
    })
}

fn push_branch_or_all_refs(
    repo: &Repository,
    revwalk: &mut git2::Revwalk<'_>,
    branch: Option<&str>,
) -> Result<(), String> {
    if let Some(branch_name) = branch.map(str::trim).filter(|name| !name.is_empty()) {
        let candidate_refs = [
            format!("refs/heads/{}", branch_name),
            format!("refs/remotes/{}", branch_name),
            branch_name.to_string(),
        ];
        for reference_name in &candidate_refs {
            if let Ok(reference) = repo.find_reference(reference_name) {
                if let Ok(commit) = reference.peel_to_commit() {
                    revwalk
                        .push(commit.id())
                        .map_err(|e| format!("读取分支 {} 提交历史失败: {}", branch_name, e))?;
                    return Ok(());
                }
            }
        }
        let object = repo
            .revparse_single(branch_name)
            .map_err(|e| format!("解析分支 {} 失败: {}", branch_name, e))?;
        let commit = object
            .peel_to_commit()
            .map_err(|e| format!("分支 {} 未指向有效提交: {}", branch_name, e))?;
        revwalk
            .push(commit.id())
            .map_err(|e| format!("读取分支 {} 提交历史失败: {}", branch_name, e))?;
        return Ok(());
    }

    revwalk
        .push_head()
        .map_err(|e| format!("读取 HEAD 提交历史失败: {}", e))?;
    for reference_glob in ["refs/heads/*", "refs/remotes/*", "refs/tags/*"] {
        revwalk
            .push_glob(reference_glob)
            .map_err(|e| format!("读取 Git 引用 {} 的提交历史失败: {}", reference_glob, e))?;
    }
    Ok(())
}

fn inspect_commit_file_change(
    repo: &Repository,
    commit: &Commit<'_>,
    tracked_path: &str,
    follow: bool,
) -> Result<Option<(String, Option<String>)>, String> {
    let tree = commit
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", commit.id(), e))?;
    let parent_tree = if commit.parent_count() > 0 {
        Some(
            commit
                .parent(0)
                .map_err(|e| format!("读取提交 {} 的父提交失败: {}", commit.id(), e))?
                .tree()
                .map_err(|e| format!("读取提交 {} 的父树失败: {}", commit.id(), e))?,
        )
    } else {
        None
    };

    let mut options = DiffOptions::new();
    options.pathspec(tracked_path).disable_pathspec_match(true);
    let diff = repo
        .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), Some(&mut options))
        .map_err(|e| {
            format!(
                "读取文件 {} 在提交 {} 的更改失败: {}",
                tracked_path,
                commit.id(),
                e
            )
        })?;

    let matched_delta = diff
        .deltas()
        .find(|delta| delta.status() != Delta::Unmodified);
    let Some(delta) = matched_delta else {
        return Ok(None);
    };

    if follow && delta.status() == Delta::Added && parent_tree.is_some() {
        let mut full_diff = repo
            .diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None)
            .map_err(|e| format!("计算提交 {} 重命名检测失败: {}", commit.id(), e))?;
        full_diff
            .find_similar(None)
            .map_err(|e| format!("检测提交 {} 重命名文件失败: {}", commit.id(), e))?;
        for full_delta in full_diff.deltas() {
            if full_delta.status() == Delta::Renamed {
                let new_path = full_delta
                    .new_file()
                    .path()
                    .map(|p| p.to_string_lossy().replace('\\', "/"));
                if new_path.as_deref() == Some(tracked_path) {
                    let old_path = full_delta
                        .old_file()
                        .path()
                        .map(|p| p.to_string_lossy().replace('\\', "/"));
                    return Ok(Some(("renamed".to_string(), old_path)));
                }
            }
        }
    }

    let status = graph_file_status(delta.status())
        .unwrap_or("modified")
        .to_string();
    Ok(Some((status, None)))
}

/// 获取单文件提交历史，支持按分支筛选与 --follow 重命名追踪
#[tauri::command]
pub async fn git_file_history(
    project_path: String,
    file_path: String,
    branch: Option<String>,
    follow: Option<bool>,
    limit: Option<usize>,
    cursor: Option<String>,
) -> Result<Vec<GitFileHistoryCommit>, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "读取单文件 Git 历史", move || {
        git_file_history_sync(project_path, file_path, branch, follow, limit, cursor)
    })
    .await
}

fn git_file_history_sync(
    project_path: String,
    file_path: String,
    branch: Option<String>,
    follow: Option<bool>,
    limit: Option<usize>,
    cursor: Option<String>,
) -> Result<Vec<GitFileHistoryCommit>, String> {
    let normalized_path = file_path.trim().replace('\\', "/");
    if normalized_path.is_empty() {
        return Ok(Vec::new());
    }
    let repo = open_repo(&project_path)?;
    let refs_by_oid = collect_commit_refs(&repo)?;
    let mut revwalk = repo
        .revwalk()
        .map_err(|e| format!("创建提交历史遍历失败: {}", e))?;
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .map_err(|e| format!("设置提交历史排序失败: {}", e))?;
    push_branch_or_all_refs(&repo, &mut revwalk, branch.as_deref())?;

    let follow_renames = follow.unwrap_or(true);
    let page_size = limit
        .unwrap_or(DEFAULT_HISTORY_PAGE_SIZE)
        .clamp(1, MAX_HISTORY_PAGE_SIZE);
    let mut commits = Vec::new();
    let mut cursor_reached = cursor.is_none();
    let mut tracked_path = normalized_path;

    for oid_result in revwalk {
        let oid = oid_result.map_err(|e| format!("遍历提交历史失败: {}", e))?;
        let commit = repo
            .find_commit(oid)
            .map_err(|e| format!("读取提交 {} 失败: {}", oid, e))?;

        let Some((change_status, renamed_from)) =
            inspect_commit_file_change(&repo, &commit, &tracked_path, follow_renames)?
        else {
            continue;
        };

        let current_commit_path = tracked_path.clone();
        if let Some(ref old_path) = renamed_from {
            tracked_path = old_path.clone();
        }

        if !cursor_reached {
            if cursor.as_deref() == Some(oid.to_string().as_str()) {
                cursor_reached = true;
            }
            continue;
        }

        let oid_string = oid.to_string();
        let short_oid: String = oid_string.chars().take(SHORT_OID_LENGTH).collect();
        let parent_oids = commit
            .parents()
            .map(|parent| parent.id().to_string())
            .collect();
        let refs = refs_by_oid.get(&oid_string).cloned().unwrap_or_default();

        commits.push(GitFileHistoryCommit {
            oid: oid_string,
            short_oid,
            summary: commit.summary().unwrap_or("无提交信息").to_string(),
            author_name: commit.author().name().unwrap_or("Unknown").to_string(),
            author_email: commit.author().email().unwrap_or("").to_string(),
            timestamp_ms: commit.time().seconds().saturating_mul(1000),
            parent_oids,
            refs,
            file_path: current_commit_path,
            old_file_path: renamed_from,
            change_status,
        });

        if commits.len() >= page_size {
            break;
        }
    }

    Ok(commits)
}

/// 比较同一文件在任意两个提交之间的差异
#[tauri::command]
pub async fn git_compare_file_commits(
    project_path: String,
    base_oid: String,
    target_oid: String,
    base_file_path: String,
    target_file_path: String,
) -> Result<GitDiffContentResult, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "比较两个提交的文件差异", move || {
        git_compare_file_commits_sync(
            project_path,
            base_oid,
            target_oid,
            base_file_path,
            target_file_path,
        )
    })
    .await
}

fn git_compare_file_commits_sync(
    project_path: String,
    base_oid: String,
    target_oid: String,
    base_file_path: String,
    target_file_path: String,
) -> Result<GitDiffContentResult, String> {
    let repo = open_repo(&project_path)?;
    let base_commit_oid =
        Oid::from_str(&base_oid).map_err(|e| format!("解析基线提交 OID 失败: {}", e))?;
    let target_commit_oid =
        Oid::from_str(&target_oid).map_err(|e| format!("解析目标提交 OID 失败: {}", e))?;
    let base_tree = repo
        .find_commit(base_commit_oid)
        .map_err(|e| format!("读取提交 {} 失败: {}", base_oid, e))?
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", base_oid, e))?;
    let target_tree = repo
        .find_commit(target_commit_oid)
        .map_err(|e| format!("读取提交 {} 失败: {}", target_oid, e))?
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", target_oid, e))?;

    let normalized_base_path = base_file_path.trim().replace('\\', "/");
    let normalized_target_path = target_file_path.trim().replace('\\', "/");
    let original_bytes = read_tree_blob(&repo, Some(&base_tree), &normalized_base_path)?;
    let modified_bytes = read_tree_blob(&repo, Some(&target_tree), &normalized_target_path)?;

    let original_image = git_image_data_url(&normalized_base_path, &original_bytes);
    let modified_image = git_image_data_url(&normalized_target_path, &modified_bytes);
    let has_image_preview = original_image.is_some() || modified_image.is_some();
    let (original_content, modified_content, is_binary, content_kind) = if has_image_preview {
        (String::new(), String::new(), true, "image")
    } else {
        match (
            decode_text_content(original_bytes),
            decode_text_content(modified_bytes),
        ) {
            (Ok(original), Ok(modified)) => (original, modified, false, "text"),
            _ => (String::new(), String::new(), true, "binary"),
        }
    };

    Ok(GitDiffContentResult {
        file_path: normalized_target_path,
        original_content,
        modified_content,
        is_binary,
        content_kind: Some(content_kind.to_string()),
        original_image,
        modified_image,
        original_label: base_oid.chars().take(SHORT_OID_LENGTH).collect(),
        modified_label: target_oid.chars().take(SHORT_OID_LENGTH).collect(),
    })
}

/// 只读获取某次提交中的文件内容
#[tauri::command]
pub async fn git_file_at_commit(
    project_path: String,
    oid: String,
    file_path: String,
) -> Result<GitFileAtCommitResult, String> {
    let lock_path = project_path.clone();
    run_git_read(lock_path, "读取历史提交文件内容", move || {
        git_file_at_commit_sync(project_path, oid, file_path)
    })
    .await
}

fn git_file_at_commit_sync(
    project_path: String,
    oid: String,
    file_path: String,
) -> Result<GitFileAtCommitResult, String> {
    let repo = open_repo(&project_path)?;
    let commit_oid = Oid::from_str(&oid).map_err(|e| format!("解析提交 OID 失败: {}", e))?;
    let tree = repo
        .find_commit(commit_oid)
        .map_err(|e| format!("读取提交 {} 失败: {}", oid, e))?
        .tree()
        .map_err(|e| format!("读取提交 {} 的树失败: {}", oid, e))?;

    let normalized_path = file_path.trim().replace('\\', "/");
    let bytes = read_tree_blob(&repo, Some(&tree), &normalized_path)?;
    let short_oid: String = oid.chars().take(SHORT_OID_LENGTH).collect();
    let image_data_url = git_image_data_url(&normalized_path, &bytes);
    let (content, is_binary, content_kind) = if image_data_url.is_some() {
        (String::new(), true, "image")
    } else {
        match decode_text_content(bytes) {
            Ok(text) => (text, false, "text"),
            Err(_) => (String::new(), true, "binary"),
        }
    };

    Ok(GitFileAtCommitResult {
        oid,
        short_oid,
        file_path: normalized_path,
        content,
        is_binary,
        content_kind: content_kind.to_string(),
        image_data_url,
    })
}
#[cfg(test)]
mod tests {
    use super::{
        git_compare_file_commits_sync, git_file_at_commit_sync, git_file_history_sync,
        git_graph_file_diff_sync, git_graph_history_sync,
    };
    use git2::{Oid, Repository, Signature};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_repo_path(prefix: &str) -> PathBuf {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let test_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-repos");
        fs::create_dir_all(&test_root).unwrap();
        test_root.join(format!("{}-{}-{}", prefix, std::process::id(), suffix))
    }

    fn commit_file(
        repo: &Repository,
        signature: &Signature<'_>,
        file_path: &str,
        content: &str,
        message: &str,
    ) -> Oid {
        fs::write(repo.workdir().unwrap().join(file_path), content).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(file_path)).unwrap();
        index.write().unwrap();
        let tree_oid = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let parent = repo
            .head()
            .ok()
            .and_then(|head| head.target())
            .map(|oid| repo.find_commit(oid).unwrap());

        match parent.as_ref() {
            Some(parent) => repo
                .commit(
                    Some("HEAD"),
                    signature,
                    signature,
                    message,
                    &tree,
                    &[parent],
                )
                .unwrap(),
            None => repo
                .commit(Some("HEAD"), signature, signature, message, &tree, &[])
                .unwrap(),
        }
    }

    fn commit_binary_file(
        repo: &Repository,
        signature: &Signature<'_>,
        file_path: &str,
        content: &[u8],
        message: &str,
    ) -> Oid {
        fs::write(repo.workdir().unwrap().join(file_path), content).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(Path::new(file_path)).unwrap();
        index.write().unwrap();
        let tree_oid = index.write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let parent = repo
            .head()
            .ok()
            .and_then(|head| head.target())
            .map(|oid| repo.find_commit(oid).unwrap());

        match parent.as_ref() {
            Some(parent) => repo
                .commit(
                    Some("HEAD"),
                    signature,
                    signature,
                    message,
                    &tree,
                    &[parent],
                )
                .unwrap(),
            None => repo
                .commit(Some("HEAD"), signature, signature, message, &tree, &[])
                .unwrap(),
        }
    }

    #[test]
    fn history_preview_rejects_oversized_current_and_parent_blobs() {
        let root = tempfile::tempdir().unwrap();
        let repo = Repository::init(root.path()).unwrap();
        let signature = Signature::now("Test", "test@example.com").unwrap();
        let large = "x".repeat(super::super::preview::MAX_GIT_PREVIEW_BYTES + 1);
        let first = commit_file(&repo, &signature, "large.txt", &large, "large");
        let second = commit_file(&repo, &signature, "large.txt", "small", "small");
        for oid in [first, second] {
            let result = git_graph_file_diff_sync(
                root.path().to_string_lossy().into_owned(),
                oid.to_string(),
                "large.txt".into(),
                None,
            );
            assert_eq!(result.unwrap_err(), "FILE_PREVIEW_TOO_LARGE:git:8");
        }
    }

    #[test]
    fn graph_file_diff_returns_preview_data_for_committed_images() {
        let repo_path = test_repo_path("krosna-graph-image-preview");
        let repo = Repository::init(&repo_path).unwrap();
        let signature = Signature::now("Krosna Test", "krosna@example.com").unwrap();
        commit_binary_file(
            &repo,
            &signature,
            "image.png",
            &[0, 159, 146, 150, 1],
            "add image",
        );
        let updated_oid = commit_binary_file(
            &repo,
            &signature,
            "image.png",
            &[0, 159, 146, 150, 2],
            "update image",
        );
        drop(repo);

        let result = git_graph_file_diff_sync(
            repo_path.to_string_lossy().into_owned(),
            updated_oid.to_string(),
            "image.png".to_string(),
            None,
        )
        .unwrap();

        assert!(result.is_binary);
        assert_eq!(result.content_kind.as_deref(), Some("image"));
        assert!(result
            .original_image
            .as_deref()
            .is_some_and(|image| image.starts_with("data:image/png;base64,")));
        assert!(result
            .modified_image
            .as_deref()
            .is_some_and(|image| image.starts_with("data:image/png;base64,")));

        fs::remove_dir_all(repo_path).unwrap();
    }

    #[test]
    fn graph_history_includes_remote_tracking_commits() {
        let repo_path = test_repo_path("krosna-graph-remote");
        let repo = Repository::init(&repo_path).unwrap();
        let signature = Signature::now("Krosna Test", "krosna@example.com").unwrap();
        let tree_oid = repo.index().unwrap().write_tree().unwrap();
        let tree = repo.find_tree(tree_oid).unwrap();
        let local_oid = repo
            .commit(Some("HEAD"), &signature, &signature, "local", &tree, &[])
            .unwrap();
        let local_commit = repo.find_commit(local_oid).unwrap();
        let remote_oid = repo
            .commit(
                None,
                &signature,
                &signature,
                "remote only",
                &tree,
                &[&local_commit],
            )
            .unwrap();
        repo.reference(
            "refs/remotes/origin/master",
            remote_oid,
            true,
            "test remote tracking ref",
        )
        .unwrap();
        drop(local_commit);
        drop(tree);
        drop(repo);

        let commits = git_graph_history_sync(
            repo_path.to_string_lossy().into_owned(),
            Some(100),
            None,
            None,
        )
        .unwrap();
        let remote_commit = commits
            .iter()
            .find(|commit| commit.oid == remote_oid.to_string())
            .expect("remote-only commit should be present in graph history");
        assert!(remote_commit
            .refs
            .iter()
            .any(|reference| reference.kind == "remote" && reference.name == "origin/master"));

        fs::remove_dir_all(repo_path).unwrap();
    }

    #[test]
    fn initial_import_lists_paths_before_counting_lines() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        let signature = Signature::now("Test", "test@example.invalid").unwrap();
        let mut builder = repo.treebuilder(None).unwrap();
        // Many distinct paths with identical blobs keep the fixture small.
        let blob = repo.blob("class Demo {}\n".repeat(80).as_bytes()).unwrap();
        for index in 0..3000 {
            builder
                .insert(format!("Demo{index}.java"), blob, 0o100644)
                .unwrap();
        }
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let oid = repo
            .commit(
                Some("HEAD"),
                &signature,
                &signature,
                "Import\n\nFrom SVN",
                &tree,
                &[],
            )
            .unwrap()
            .to_string();
        let path = dir.path().to_string_lossy().into_owned();
        let start = std::time::Instant::now();
        let manifest = tauri::async_runtime::block_on(super::git_graph_commit_files(
            path.clone(),
            oid.clone(),
        ))
        .unwrap();
        let listing = start.elapsed();
        assert_eq!(manifest.files.len(), 3000);
        assert_eq!(manifest.body, "From SVN");
        let start = std::time::Instant::now();
        let stats = tauri::async_runtime::block_on(super::git_graph_commit_stats(
            path.clone(),
            oid.clone(),
        ))
        .unwrap();
        let counting = start.elapsed();
        let start = std::time::Instant::now();
        let full = super::git_graph_commit_detail_sync(path, oid).unwrap();
        eprintln!(
            "3000 paths: listing={listing:?}, counting={counting:?}, combined={:?}",
            start.elapsed()
        );
        assert_eq!(stats, [240000, 0]);
        assert_eq!(stats, [full.insertions, full.deletions]);
        assert_eq!(manifest.files, full.files);
    }

    #[test]
    fn graph_history_can_be_filtered_to_one_file() {
        let repo_path = test_repo_path("krosna-graph-file-history");
        let repo = Repository::init(&repo_path).unwrap();
        let signature = Signature::now("Krosna Test", "krosna@example.com").unwrap();
        let target_created = commit_file(&repo, &signature, "target.txt", "one", "create target");
        let unrelated = commit_file(&repo, &signature, "other.txt", "other", "change other");
        let target_updated = commit_file(&repo, &signature, "target.txt", "two", "update target");
        drop(repo);

        let selected = tauri::async_runtime::block_on(super::git_graph_commit(
            repo_path.to_string_lossy().into_owned(),
            target_created.to_string(),
        ))
        .unwrap();
        assert_eq!(selected.oid, target_created.to_string());
        assert_eq!(selected.summary, "create target");
        let commits = git_graph_history_sync(
            repo_path.to_string_lossy().into_owned(),
            Some(100),
            None,
            Some("target.txt".to_string()),
        )
        .unwrap();
        assert!(commits
            .iter()
            .any(|commit| commit.oid == target_created.to_string()));
        assert!(commits
            .iter()
            .any(|commit| commit.oid == target_updated.to_string()));
        assert!(!commits
            .iter()
            .any(|commit| commit.oid == unrelated.to_string()));

        fs::remove_dir_all(repo_path).unwrap();
    }

    #[test]
    fn file_history_follows_renames_and_compares_two_commits() {
        let repo_path = test_repo_path("krosna-file-history-follow");
        let repo = Repository::init(&repo_path).unwrap();
        let signature = Signature::now("Krosna Test", "krosna@example.com").unwrap();
        let first_oid = commit_file(
            &repo,
            &signature,
            "old-name.md",
            "line 1\nline 2\nline 3\n",
            "add old-name",
        );

        // 重命名文件并提交
        fs::remove_file(repo_path.join("old-name.md")).unwrap();
        fs::write(
            repo_path.join("new-name.md"),
            "line 1\nline 2\nline 3\nline 4\n",
        )
        .unwrap();
        let renamed_oid = {
            let mut index = repo.index().unwrap();
            index.remove_path(Path::new("old-name.md")).unwrap();
            index.add_path(Path::new("new-name.md")).unwrap();
            index.write().unwrap();
            let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
            let parent = repo.find_commit(first_oid).unwrap();
            repo.commit(
                Some("HEAD"),
                &signature,
                &signature,
                "rename file",
                &tree,
                &[&parent],
            )
            .unwrap()
        };
        drop(repo);

        let history = git_file_history_sync(
            repo_path.to_string_lossy().into_owned(),
            "new-name.md".to_string(),
            None,
            Some(true),
            Some(50),
            None,
        )
        .unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].oid, renamed_oid.to_string());
        assert_eq!(history[0].change_status, "renamed");
        assert_eq!(history[0].old_file_path.as_deref(), Some("old-name.md"));
        assert_eq!(history[1].oid, first_oid.to_string());
        assert_eq!(history[1].file_path, "old-name.md");

        let diff = git_compare_file_commits_sync(
            repo_path.to_string_lossy().into_owned(),
            first_oid.to_string(),
            renamed_oid.to_string(),
            "old-name.md".to_string(),
            "new-name.md".to_string(),
        )
        .unwrap();
        assert_eq!(diff.original_content, "line 1\nline 2\nline 3\n");
        assert_eq!(diff.modified_content, "line 1\nline 2\nline 3\nline 4\n");

        let snapshot = git_file_at_commit_sync(
            repo_path.to_string_lossy().into_owned(),
            first_oid.to_string(),
            "old-name.md".to_string(),
        )
        .unwrap();
        assert_eq!(snapshot.content, "line 1\nline 2\nline 3\n");
        assert!(!snapshot.is_binary);

        fs::remove_dir_all(repo_path).unwrap();
    }
}
