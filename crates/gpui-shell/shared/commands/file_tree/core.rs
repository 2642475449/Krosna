#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileTreeEntry {
    pub name: String,
    pub path: String,
    pub kind: FileTreeEntryKind,
    pub has_children: bool,
    #[serde(default)]
    pub ignored: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileTreeEntryKind {
    File,
    Directory,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileTreeListing {
    pub root_path: String,
    pub directory_path: String,
    pub entries: Vec<FileTreeEntry>,
}

pub fn list_project_directory_blocking(
    project_path: String,
    directory_path: Option<String>,
) -> Result<FileTreeListing, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let target_path = resolve_target_path(&root_path, directory_path.as_deref())?;
    if !target_path.is_dir() {
        return Err("目标路径不是文件夹".to_string());
    }

    let git_repo = git2::Repository::discover(&root_path).ok();
    let git_workdir = git_repo
        .as_ref()
        .and_then(|repo| repo.workdir())
        .map(|dir| dir.to_path_buf());

    let mut entries = Vec::new();
    for entry in fs::read_dir(&target_path).map_err(|e| format!("读取目录失败: {}", e))? {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let metadata = entry
            .metadata()
            .map_err(|e| format!("读取文件元数据失败: {}", e))?;
        let kind = if metadata.is_dir() {
            FileTreeEntryKind::Directory
        } else {
            FileTreeEntryKind::File
        };

        // 资源管理器默认隐藏 .git 元数据目录，避免干扰日常文件浏览。
        if name == ".git" && matches!(kind, FileTreeEntryKind::Directory) {
            continue;
        }

        let has_children = matches!(kind, FileTreeEntryKind::Directory)
            && directory_has_children(&path).unwrap_or(false);

        let ignored = is_entry_git_ignored(
            git_repo.as_ref(),
            git_workdir.as_deref(),
            &path,
            matches!(kind, FileTreeEntryKind::Directory),
        );

        entries.push(FileTreeEntry {
            name,
            path: display_path(&path),
            kind,
            has_children,
            ignored,
        });
    }

    entries.sort_by(compare_entries);

    Ok(FileTreeListing {
        root_path: display_path(&root_path),
        directory_path: display_path(&target_path),
        entries,
    })
}

pub(super) fn is_entry_git_ignored(
    repo: Option<&git2::Repository>,
    workdir: Option<&Path>,
    entry_path: &Path,
    is_directory: bool,
) -> bool {
    let (Some(repo), Some(workdir)) = (repo, workdir) else {
        return false;
    };
    let Ok(relative) = entry_path.strip_prefix(workdir) else {
        return false;
    };
    let rel_str = relative.to_string_lossy().replace('\\', "/");
    if rel_str.is_empty() {
        return false;
    }
    if repo.is_path_ignored(&rel_str).unwrap_or(false) {
        return true;
    }
    if is_directory {
        let dir_rel = format!("{}/", rel_str.trim_end_matches('/'));
        return repo.is_path_ignored(&dir_rel).unwrap_or(false);
    }
    false
}

pub fn rename_project_entry_blocking(
    project_path: String,
    path: String,
    new_name: String,
) -> Result<String, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let target_path = resolve_structural_entry_path(&root_path, &path)?;
    if fs::symlink_metadata(&target_path).is_err() {
        return Err("目标路径不存在".to_string());
    }

    let next_path = build_renamed_path(&target_path, &new_name)?;
    if next_path == target_path {
        return Ok(display_path(&target_path));
    }
    if fs::symlink_metadata(&next_path).is_ok() {
        return Err("同名文件或文件夹已存在".to_string());
    }

    fs::rename(&target_path, &next_path).map_err(|e| format!("重命名失败: {}", e))?;
    Ok(display_path(&next_path))
}

pub fn create_project_file_blocking(
    project_path: String,
    parent_path: String,
    name: String,
) -> Result<String, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let target_directory = resolve_create_parent_path(&root_path, &parent_path)?;
    let next_path = build_child_path(&target_directory, &name)?;
    if next_path.exists() {
        return Err("同名文件或文件夹已存在".to_string());
    }

    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&next_path)
        .map_err(|e| format!("新建文件失败: {}", e))?;

    Ok(display_path(&next_path))
}

pub fn create_project_directory_blocking(
    project_path: String,
    parent_path: String,
    name: String,
) -> Result<String, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let target_directory = resolve_create_parent_path(&root_path, &parent_path)?;
    let next_path = build_child_path(&target_directory, &name)?;
    if next_path.exists() {
        return Err("同名文件或文件夹已存在".to_string());
    }

    fs::create_dir(&next_path).map_err(|e| format!("新建文件夹失败: {}", e))?;
    Ok(display_path(&next_path))
}

pub(crate) fn delete_project_entry_blocking(
    project_path: String,
    path: String,
) -> Result<(), String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let target_path = resolve_structural_entry_path(&root_path, &path)?;
    let metadata = fs::symlink_metadata(&target_path).map_err(|_| "目标路径不存在".to_string())?;
    #[cfg(windows)]
    if metadata.is_dir() {
        // Shell 文件操作需要 STA，后台线程池可能已按 MTA 初始化。
        return std::thread::Builder::new()
            .spawn(move || recycle_windows_folder(&target_path))
            .map_err(|e| format!("移动到回收站失败: {e}"))?
            .join()
            .map_err(|_| "移动到回收站失败".to_string())?
            .map_err(|e| format!("移动到回收站失败: {e}"));
    }
    #[cfg(not(windows))]
    let _ = metadata;
    trash::delete(&target_path).map_err(|e| format!("移动到回收站失败: {}", e))?;

    Ok(())
}

#[cfg(windows)]
fn recycle_windows_folder(path: &Path) -> windows::core::Result<()> {
    use windows::core::{HRESULT, HSTRING};
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
        COPYENGINE_E_CANCELLED, COPYENGINE_E_USER_CANCELLED, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO,
        FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING,
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Apartment;
        let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        // 应用已确认删除，保留系统的占用重试和不可回收警告，避免静默中止。
        operation.SetOperationFlags(
            FOFX_RECYCLEONDELETE | FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING,
        )?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        operation.DeleteItem(&item, None)?;
        let result = operation.PerformOperations();
        if result.as_ref().is_err_and(|e| {
            matches!(
                e.code(),
                COPYENGINE_E_USER_CANCELLED | COPYENGINE_E_CANCELLED
            )
        }) || (result.is_ok() && operation.GetAnyOperationsAborted()?.as_bool())
        {
            return Err(HRESULT::from_win32(ERROR_CANCELLED.0).into());
        }
        result
    }
}

pub fn copy_project_entries_blocking(
    project_path: String,
    source_paths: Vec<String>,
    destination_directory: String,
) -> Result<Vec<String>, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let dest_dir = resolve_create_parent_path(&root_path, &destination_directory)?;
    let normalized_sources = source_paths
        .iter()
        .map(|path| resolve_structural_entry_path(&root_path, path))
        .collect::<Result<Vec<_>, _>>()?;

    copy_entries_into_directory(&normalized_sources, &dest_dir, None)
}

pub fn move_project_entries_blocking(
    project_path: String,
    source_paths: Vec<String>,
    destination_directory: String,
) -> Result<Vec<String>, String> {
    let root_path = normalize_input_path(&project_path);
    if !root_path.exists() {
        return Err("项目目录不存在".to_string());
    }

    let dest_dir = resolve_create_parent_path(&root_path, &destination_directory)?;
    let normalized_sources = source_paths
        .iter()
        .map(|path| resolve_structural_entry_path(&root_path, path))
        .collect::<Result<Vec<_>, _>>()?;

    move_entries_into_directory(&normalized_sources, &dest_dir)
}

fn build_unique_copy_path(
    dest_dir: &Path,
    file_name: &str,
    source_path: &Path,
) -> Result<PathBuf, String> {
    let mut target_path = dest_dir.join(file_name);
    if fs::symlink_metadata(&target_path).is_err() {
        return Ok(target_path);
    }

    let (stem, extension) = if source_path.is_dir() {
        (file_name.to_string(), String::new())
    } else {
        let path = Path::new(file_name);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        (stem, ext)
    };

    for attempt in 1..1000 {
        let new_name = format!("{} ({}){}", stem, attempt, extension);
        target_path = dest_dir.join(&new_name);
        if fs::symlink_metadata(&target_path).is_err() {
            return Ok(target_path);
        }
    }

    Err("无法生成唯一文件名".to_string())
}

pub(crate) fn copy_directory_recursive(source: &Path, destination: &Path) -> Result<(), String> {
    reject_copy_link(source)?;
    fs::create_dir_all(destination).map_err(|e| format!("创建目录失败: {}", e))?;

    for entry in fs::read_dir(source).map_err(|e| format!("读取目录失败: {}", e))? {
        let entry = entry.map_err(|e| format!("读取目录项失败: {}", e))?;
        let entry_path = entry.path();
        let entry_name = entry.file_name();
        let target_path = destination.join(&entry_name);
        reject_copy_link(&entry_path)?;

        if entry_path.is_dir() {
            copy_directory_recursive(&entry_path, &target_path)?;
        } else {
            fs::copy(&entry_path, &target_path).map_err(|e| format!("复制文件失败: {}", e))?;
        }
    }

    Ok(())
}

fn copy_entries_into_directory(
    source_paths: &[PathBuf],
    dest_dir: &Path,
    single_target_name: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut copied_paths = Vec::new();
    let validated_single_target_name = match single_target_name {
        Some(name) if source_paths.len() == 1 => Some(validate_entry_name(name)?.to_string()),
        _ => None,
    };

    for source_path in source_paths {
        if fs::symlink_metadata(source_path).is_err() {
            continue;
        }
        reject_copy_link(source_path)?;
        let normalized_source = normalize_input_path(&display_path(source_path));
        let source_path = &normalized_source;

        if source_path.is_dir() && dest_dir.starts_with(source_path) {
            return Err("不能复制文件夹到其自身或子目录".to_string());
        }

        let file_name = source_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name.is_empty() {
            continue;
        }

        let target_path = if let Some(target_name) = validated_single_target_name.as_deref() {
            let explicit_target_path = dest_dir.join(target_name);
            if fs::symlink_metadata(&explicit_target_path).is_ok() {
                return Err("A file or folder with the same name already exists".to_string());
            }
            explicit_target_path
        } else {
            build_unique_copy_path(dest_dir, &file_name, source_path)?
        };

        if source_path.is_dir() {
            copy_directory_recursive(source_path, &target_path)?;
        } else {
            fs::copy(source_path, &target_path).map_err(|e| format!("复制文件失败: {}", e))?;
        }

        copied_paths.push(display_path(&target_path));
    }

    Ok(copied_paths)
}

fn move_entries_into_directory(
    source_paths: &[PathBuf],
    dest_dir: &Path,
) -> Result<Vec<String>, String> {
    let mut unique_sources = Vec::new();
    for source_path in source_paths {
        if !unique_sources.contains(source_path) {
            unique_sources.push(source_path.clone());
        }
    }

    let sources = unique_sources
        .into_iter()
        .filter(|source_path| {
            !source_paths
                .iter()
                .any(|candidate| candidate != source_path && source_path.starts_with(candidate))
        })
        .collect::<Vec<_>>();

    for source_path in &sources {
        if fs::symlink_metadata(source_path).is_err() {
            return Err(format!("要移动的项目不存在: {}", display_path(source_path)));
        }
        if source_path
            .parent()
            .is_some_and(|parent| parent == dest_dir)
        {
            return Err("不能移动到当前文件夹".to_string());
        }
        if source_path.is_dir() && dest_dir.starts_with(source_path) {
            return Err("不能移动文件夹到其自身或子目录".to_string());
        }
    }

    let mut moved_paths = Vec::new();
    for source_path in sources {
        let file_name = source_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        if file_name.is_empty() {
            return Err("无法确定要移动项目的名称".to_string());
        }

        let target_path = build_unique_copy_path(dest_dir, &file_name, &source_path)?;
        fs::rename(&source_path, &target_path)
            .map_err(|error| format!("移动项目失败: {}", error))?;
        moved_paths.push(display_path(&target_path));
    }

    Ok(moved_paths)
}

fn resolve_target_path(root_path: &Path, requested: Option<&str>) -> Result<PathBuf, String> {
    let target = match requested {
        Some(path) if !path.trim().is_empty() => normalize_input_path(path.trim()),
        _ => root_path.to_path_buf(),
    };

    if !target.starts_with(root_path) {
        return Err("不允许访问项目目录之外的路径".to_string());
    }

    Ok(target)
}

// 删除、重命名和移动修改的是目录项本身；只能解析父目录，不能跟随末级链接。
fn resolve_structural_entry_path(root_path: &Path, path: &str) -> Result<PathBuf, String> {
    let requested = Path::new(path.trim());
    let name = requested
        .file_name()
        .ok_or_else(|| "不允许修改项目根目录".to_string())?;
    let parent = requested
        .parent()
        .ok_or_else(|| "无法定位目标路径的父目录".to_string())?;
    let parent =
        fs::canonicalize(parent).map_err(|error| format!("无法解析目标父目录: {error}"))?;
    let target = crate::path_utils::normalize_path_buf(parent).join(name);
    if !target.starts_with(root_path) {
        return Err("不允许访问项目目录之外的路径".to_string());
    }
    if target == root_path {
        return Err("不允许修改项目根目录".to_string());
    }
    Ok(target)
}

fn reject_copy_link(path: &Path) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|error| format!("读取复制源失败: {error}"))?;
    let mut is_link = metadata.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // junction 和其他重解析点也不能递归跟随，避免越界和循环复制。
        is_link |= metadata.file_attributes() & 0x400 != 0;
    }
    if is_link {
        return Err("暂不支持复制符号链接或目录链接，请复制其原始文件或目录".to_string());
    }
    Ok(())
}

fn resolve_create_parent_path(root_path: &Path, parent_path: &str) -> Result<PathBuf, String> {
    let target = normalize_input_path(parent_path.trim());
    if !target.starts_with(root_path) {
        return Err("不允许访问项目目录之外的路径".to_string());
    }
    if !target.exists() {
        return Err("目标文件夹不存在".to_string());
    }
    if !target.is_dir() {
        return Err("目标路径不是文件夹".to_string());
    }

    Ok(target)
}

fn validate_entry_name(name: &str) -> Result<&str, String> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err("名称不能为空".to_string());
    }
    if matches!(trimmed_name, "." | "..") {
        return Err("名称不能为 . 或 ..".to_string());
    }
    if trimmed_name.contains(['\\', '/']) {
        return Err("名称不能包含路径分隔符".to_string());
    }
    if trimmed_name.contains(['<', '>', ':', '"', '|', '?', '*']) {
        return Err("名称包含非法字符".to_string());
    }

    Ok(trimmed_name)
}

fn build_child_path(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed_name = validate_entry_name(name)?;
    Ok(parent.join(trimmed_name))
}

fn build_renamed_path(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let parent = path
        .parent()
        .ok_or_else(|| "无法定位目标路径的父目录".to_string())?;

    build_child_path(parent, new_name)
}

fn directory_has_children(path: &Path) -> Result<bool, String> {
    let mut entries = fs::read_dir(path).map_err(|e| e.to_string())?;
    Ok(entries
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .is_some())
}

fn compare_entries(left: &FileTreeEntry, right: &FileTreeEntry) -> Ordering {
    match (&left.kind, &right.kind) {
        (FileTreeEntryKind::Directory, FileTreeEntryKind::File) => Ordering::Less,
        (FileTreeEntryKind::File, FileTreeEntryKind::Directory) => Ordering::Greater,
        _ => left
            .name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name)),
    }
}
