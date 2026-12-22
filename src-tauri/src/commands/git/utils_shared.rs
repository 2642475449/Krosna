/// 将用户传入的 Git 相对路径约束到仓库工作树内。
///
/// Git 命令可以自行处理多数非法 pathspec，但涉及直接文件读取时必须在
/// Rust 侧先完成边界校验，避免 `../`、绝对路径和符号链接逃逸工作树。
pub fn resolve_worktree_file_path(repo: &Repository, file_path: &str) -> Result<PathBuf, String> {
    let relative_path = Path::new(file_path);
    if relative_path.as_os_str().is_empty()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("拒绝访问工作树之外的路径: {}", file_path));
    }

    let worktree_root = repo
        .workdir()
        .ok_or_else(|| "当前 Git 仓库没有可访问的工作树".to_string())?
        .canonicalize()
        .map_err(|error| format!("解析 Git 工作树失败: {}", error))?;
    let candidate_path = worktree_root.join(relative_path);

    // 只有真实存在的文件才会被随后读取；这里额外解析符号链接，防止链接指向
    // 工作树外的任意文件。
    if candidate_path.exists() {
        let canonical_path = candidate_path
            .canonicalize()
            .map_err(|error| format!("解析工作树路径 {} 失败: {}", file_path, error))?;
        if !canonical_path.starts_with(&worktree_root) {
            return Err(format!("拒绝访问工作树之外的路径: {}", file_path));
        }
    }

    Ok(candidate_path)
}

/// 将 libgit2 的仓库状态转换成前端稳定使用的字符串值。
pub fn repository_operation_state(repo: &Repository) -> &'static str {
    match repo.state() {
        RepositoryState::Clean => "clean",
        RepositoryState::Merge => "merge",
        RepositoryState::Revert => "revert",
        RepositoryState::RevertSequence => "revert-sequence",
        RepositoryState::CherryPick => "cherry-pick",
        RepositoryState::CherryPickSequence => "cherry-pick-sequence",
        RepositoryState::Bisect => "bisect",
        RepositoryState::Rebase => "rebase",
        RepositoryState::RebaseInteractive => "rebase-interactive",
        RepositoryState::RebaseMerge => "rebase-merge",
        RepositoryState::ApplyMailbox => "apply-mailbox",
        RepositoryState::ApplyMailboxOrRebase => "apply-mailbox-or-rebase",
    }
}

/// 普通提交只能发生在干净的 Git 操作状态，且索引中没有未合并条目。
pub fn ensure_repository_allows_normal_commit(repo: &Repository) -> Result<(), String> {
    let operation_state = repository_operation_state(repo);
    if operation_state != "clean" {
        return Err(format!(
            "当前 Git 操作（{}）尚未完成；请先在冲突面板完成、继续或中止该操作",
            operation_state
        ));
    }

    let index = repo
        .index()
        .map_err(|error| format!("读取 Git 索引失败: {}", error))?;
    if index.has_conflicts() {
        return Err("索引中仍有未解决冲突；请先解决冲突后再提交".to_string());
    }

    Ok(())
}

pub fn decode_text_content(bytes: Vec<u8>) -> Result<String, ()> {
    String::from_utf8(bytes).map_err(|_| ())
}

const MAX_GIT_IMAGE_PREVIEW_BYTES: usize = 10 * 1024 * 1024;

/// 将 Git Blob 中受支持的小图片转换为供 WebView 显示的 data URL。
///
/// Git 历史中的文件不一定存在于当前工作树，因此不能复用文件树的读取命令。
pub fn git_image_data_url(file_path: &str, bytes: &[u8]) -> Option<String> {
    let mime_type = git_image_mime_type(file_path)?;
    if bytes.is_empty() || bytes.len() > MAX_GIT_IMAGE_PREVIEW_BYTES {
        return None;
    }
    Some(format!(
        "data:{mime_type};base64,{}",
        STANDARD.encode(bytes)
    ))
}

fn git_image_mime_type(file_path: &str) -> Option<&'static str> {
    let extension = Path::new(file_path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "ico" => Some("image/x-icon"),
        "avif" => Some("image/avif"),
        _ => None,
    }
}
