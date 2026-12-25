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

pub(crate) fn read_diff_content(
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
        file_path: file_path.to_string(),
        original_content,
        modified_content,
        is_binary,
        content_kind: Some(kind.to_string()),
        original_image,
        modified_image,
        original_label,
        modified_label,
    })
}
