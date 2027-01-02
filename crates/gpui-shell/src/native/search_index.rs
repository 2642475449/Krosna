//! 原生工作台本地 FTS5 全文索引引擎，与 src-tauri 共用 v4 SQLite 索引格式与 CJK 二元词表。
use crate::{
    database::search_index::SearchIndexStorageSettings,
    path_utils::{display_path, normalize_input_path},
};
use ignore::WalkBuilder;
use rusqlite::{params, Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[path = "../../shared/commands/search_index/short_queries.rs"]
mod short_queries;

pub(crate) const INDEX_SCHEMA_VERSION: u32 = 4;
pub(crate) const BYTES_PER_GIB: f64 = (1024_u64 * 1024 * 1024) as f64;
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
const LAST_USED_FILE: &str = ".last-used";
const IGNORED_DIRECTORIES: &[&str] = &[
    ".git",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    "coverage",
    "__pycache__",
    ".cache",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IndexState {
    Disabled,
    Preflight,
    Building,
    Paused,
    Ready,
    Failed,
    Unsupported,
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectSearchIndexStatus {
    #[allow(dead_code)]
    pub project_path: String,
    pub enabled: bool,
    pub state: IndexState,
    pub processed_files: u64,
    pub total_files: Option<u64>,
    pub indexed_files: u64,
    pub skipped_files: u64,
    pub processed_bytes: u64,
    pub total_bytes: Option<u64>,
    pub index_size_bytes: u64,
    pub updated_at: Option<u64>,
    pub error: Option<String>,
}

impl ProjectSearchIndexStatus {
    pub(crate) fn disabled(project_path: &Path) -> Self {
        Self {
            project_path: display_path(project_path),
            enabled: false,
            state: IndexState::Disabled,
            processed_files: 0,
            total_files: None,
            indexed_files: 0,
            skipped_files: 0,
            processed_bytes: 0,
            total_bytes: None,
            index_size_bytes: 0,
            updated_at: None,
            error: None,
        }
    }

    pub(crate) fn initial_build(project_path: &Path) -> Self {
        Self {
            project_path: display_path(project_path),
            enabled: true,
            state: IndexState::Preflight,
            processed_files: 0,
            total_files: None,
            indexed_files: 0,
            skipped_files: 0,
            processed_bytes: 0,
            total_bytes: None,
            index_size_bytes: 0,
            updated_at: Some(now_ms()),
            error: None,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        matches!(self.state, IndexState::Preflight | IndexState::Building)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchIndexStorageStatus {
    pub cache_root: String,
    pub quota_bytes: u64,
    pub used_bytes: u64,
    pub project_count: u64,
}

#[derive(Clone)]
pub(crate) struct IndexJob {
    pub cancel: Arc<AtomicBool>,
    pub pause: Arc<AtomicBool>,
    pub status: Arc<Mutex<ProjectSearchIndexStatus>>,
}

impl IndexJob {
    pub(crate) fn new(project_path: &Path) -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
            status: Arc::new(Mutex::new(ProjectSearchIndexStatus::initial_build(
                project_path,
            ))),
        }
    }

    pub(crate) fn snapshot(&self) -> ProjectSearchIndexStatus {
        self.status
            .lock()
            .expect("index job status lock")
            .clone()
    }

    pub(crate) fn set_paused(&self, paused: bool) -> ProjectSearchIndexStatus {
        self.pause.store(paused, Ordering::Relaxed);
        let mut status = self.status.lock().expect("index job status lock");
        if paused && status.is_active() {
            status.state = IndexState::Paused;
            status.updated_at = Some(now_ms());
        } else if !paused && status.state == IndexState::Paused {
            status.state = if status.total_files.is_some() {
                IndexState::Building
            } else {
                IndexState::Preflight
            };
            status.updated_at = Some(now_ms());
        }
        status.clone()
    }
}

struct IndexCandidate {
    path: PathBuf,
    relative_path: String,
    size: u64,
    modified_ns: i64,
    is_ignored: bool,
}

impl IndexCandidate {
    fn allows_content_search(&self) -> bool {
        !self.is_ignored
            && !self.relative_path.rsplit_once('/').is_some_and(|(parent, _)| {
                parent
                    .split('/')
                    .any(|name| name.eq_ignore_ascii_case("vendor"))
            })
    }

    fn content_bytes(&self) -> u64 {
        if self.allows_content_search() && self.size <= MAX_FILE_BYTES {
            self.size
        } else {
            0
        }
    }
}

enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl TextEncoding {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Utf8 => "utf8",
            Self::Utf8Bom => "utf8-bom",
            Self::Utf16Le => "utf16-le",
            Self::Utf16Be => "utf16-be",
        }
    }
}

enum IndexHealth {
    Healthy,
    Corrupt,
    Unavailable,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn project_key(path: &Path) -> String {
    let normalized = normalize_input_path(&path.to_string_lossy());
    let text = display_path(normalized).replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

fn project_hash(key: &str) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

pub(crate) fn default_index_root() -> Result<PathBuf, String> {
    Ok(dirs_next::data_local_dir()
        .ok_or("LOCALAPPDATA")?
        .join("com.krosna.gpui.native")
        .join("search-index"))
}

pub(crate) fn resolve_cache_root(settings: &SearchIndexStorageSettings) -> Result<PathBuf, String> {
    match settings
        .cache_root
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        Some(path) => Ok(PathBuf::from(path)),
        None => default_index_root(),
    }
}

pub(crate) fn selected_cache_root(directory: &Path) -> PathBuf {
    let trimmed = directory
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_owned();
    PathBuf::from(format!("{trimmed}/Krosna Search Index"))
}

pub(crate) fn index_dir(cache_root: &Path, key: &str) -> PathBuf {
    cache_root
        .join(format!("v{INDEX_SCHEMA_VERSION}"))
        .join(project_hash(key))
}

pub(crate) fn format_bytes(value: u64) -> String {
    if value == 0 {
        return "0 B".into();
    }
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let unit = ((value as f64).log(1024.0).floor() as usize).min(UNITS.len() - 1);
    let amount = value as f64 / 1024_f64.powi(unit as i32);
    if amount >= 10.0 || unit == 0 {
        format!("{amount:.0} {}", UNITS[unit])
    } else {
        format!("{amount:.1} {}", UNITS[unit])
    }
}

fn directory_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let Ok(meta) = entry.metadata() else {
                return 0;
            };
            if meta.is_dir() {
                directory_size(&entry.path())
            } else {
                meta.len()
            }
        })
        .sum()
}

fn modified_at_ms(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn touch_index_usage(dir: &Path) {
    let _ = fs::write(dir.join(LAST_USED_FILE), now_ms().to_string());
}

fn last_index_use(dir: &Path) -> u64 {
    fs::read_to_string(dir.join(LAST_USED_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or_else(|| modified_at_ms(dir))
}

fn cached_index_directories(root: &Path) -> Vec<(PathBuf, u64, u64)> {
    let Ok(versions) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut directories = Vec::new();
    for version in versions.flatten() {
        if !version.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(projects) = fs::read_dir(version.path()) else {
            continue;
        };
        for project in projects.flatten() {
            if !project.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let path = project.path();
            directories.push((path.clone(), directory_size(&path), last_index_use(&path)));
        }
    }
    directories
}

pub(crate) fn storage_status(cache_root: &Path, quota_bytes: u64) -> SearchIndexStorageStatus {
    let directories = cached_index_directories(cache_root);
    let used_bytes = directories.iter().map(|(_, size, _)| *size).sum();
    let project_count = directories.len() as u64;
    SearchIndexStorageStatus {
        cache_root: display_path(cache_root),
        quota_bytes,
        used_bytes,
        project_count,
    }
}

pub(crate) fn enforce_storage_quota(
    cache_root: &Path,
    quota_bytes: u64,
    keep: Option<&Path>,
) -> Result<(), String> {
    let mut directories = cached_index_directories(cache_root);
    let mut total: u64 = directories.iter().map(|(_, size, _)| *size).sum();
    if total <= quota_bytes {
        return Ok(());
    }
    directories.sort_by_key(|(_, _, last_used)| *last_used);
    for (dir, size, _) in directories {
        if total <= quota_bytes {
            break;
        }
        if keep.is_some_and(|path| path == dir) {
            continue;
        }
        if fs::remove_dir_all(&dir).is_ok() {
            total = total.saturating_sub(size);
        }
    }
    Ok(())
}

pub(crate) fn relocate_index_root(old_root: &Path, new_root: &Path) -> Result<(), String> {
    if old_root == new_root {
        return Ok(());
    }
    let old_norm = project_key(old_root);
    let new_norm = project_key(new_root);
    if old_norm == new_norm {
        return Ok(());
    }
    // 尚未创建的子目录无法直接规范化。检查已存在的父目录，识别短路径和目录联接。
    let prefix = format!("{old_norm}/");
    let absolute = std::path::absolute(new_root).map_err(|e| e.to_string())?;
    let nested = absolute.ancestors().skip(1).any(|parent| {
        let key = project_key(parent);
        key == old_norm || key.starts_with(&prefix)
    });
    if nested || new_norm.starts_with(&prefix) {
        return Err("Cannot move index cache into a subdirectory of itself".into());
    }
    fs::create_dir_all(new_root)
        .map_err(|e| format!("Failed to create cache directory: {e}"))?;
    if old_root.exists() {
        let has_entries = fs::read_dir(old_root)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
        if has_entries {
            crate::explorer::core::copy_directory_recursive(old_root, new_root)?;
            let _ = fs::remove_dir_all(old_root);
        }
    }
    Ok(())
}

pub(crate) fn clear_cache(cache_root: &Path) -> Result<(), String> {
    if cache_root.exists() {
        fs::remove_dir_all(cache_root)
            .map_err(|e| format!("Failed to clear index cache: {e}"))?;
    }
    Ok(())
}

pub(crate) fn delete_project_index(cache_root: &Path, key: &str) -> Result<(), String> {
    let dir = index_dir(cache_root, key);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("Failed to delete project index: {e}"))?;
    }
    Ok(())
}

fn inspect_index_health(path: &Path) -> IndexHealth {
    let classify = |error: rusqlite::Error| match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => {
            IndexHealth::Corrupt
        }
        _ => IndexHealth::Unavailable,
    };
    let connection = match Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) {
        Ok(connection) => connection,
        Err(error) => return classify(error),
    };
    match connection.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0)) {
        Ok(result) if result == "ok" => IndexHealth::Healthy,
        Ok(result) if result.contains("unable to validate the inverted index") => {
            IndexHealth::Unavailable
        }
        Ok(_) => IndexHealth::Corrupt,
        Err(error) => classify(error),
    }
}

fn quarantine_corrupt_index(path: &Path) {
    if !path.exists() {
        return;
    }
    let quarantine = path.with_file_name(format!("index.corrupt-{}.sqlite3", now_ms()));
    let _ = fs::rename(path, quarantine);
}

fn cleanup_temporary_indexes(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(text) = name.to_str() {
            if text.starts_with("index.build-") && text.ends_with(".sqlite3") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub(crate) fn load_ready_status(
    cache_root: &Path,
    project_path: &Path,
    enabled: bool,
) -> Option<ProjectSearchIndexStatus> {
    let key = project_key(project_path);
    let final_path = index_dir(cache_root, &key).join("index.sqlite3");
    if !final_path.exists() {
        return None;
    }
    if matches!(inspect_index_health(&final_path), IndexHealth::Corrupt) {
        quarantine_corrupt_index(&final_path);
        return None;
    }
    let connection =
        Connection::open_with_flags(&final_path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let read_meta = |meta_key: &str| -> Option<String> {
        connection
            .query_row(
                "SELECT value FROM index_meta WHERE key = ?1",
                [meta_key],
                |row| row.get(0),
            )
            .ok()
    };
    if read_meta("schema_version")?.parse::<u32>().ok()? != INDEX_SCHEMA_VERSION
        || read_meta("project_key")? != key
        || read_meta("state")?.as_str() != "ready"
        || (enabled && read_meta("full_text_ready").as_deref() == Some("0"))
    {
        return None;
    }
    let indexed_files = read_meta("indexed_files")?.parse().ok()?;
    let skipped_files = read_meta("skipped_files")?.parse().ok()?;
    let total_files = read_meta("total_files")?.parse().ok()?;
    let total_bytes = read_meta("total_bytes")?.parse().ok()?;
    let built_at = read_meta("built_at")?.parse().ok()?;
    Some(ProjectSearchIndexStatus {
        project_path: display_path(project_path),
        enabled,
        state: IndexState::Ready,
        processed_files: total_files,
        total_files: Some(total_files),
        indexed_files,
        skipped_files,
        processed_bytes: total_bytes,
        total_bytes: Some(total_bytes),
        index_size_bytes: fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0),
        updated_at: Some(built_at),
        error: None,
    })
}

fn fts5_trigram_supported() -> bool {
    let Ok(connection) = Connection::open_in_memory() else {
        return false;
    };
    connection
        .execute_batch(
            "CREATE VIRTUAL TABLE __probe USING fts5(content, content='', contentless_delete=1, tokenize='trigram');",
        )
        .is_ok()
}

fn is_hard_excluded_directory(name: &str) -> bool {
    IGNORED_DIRECTORIES
        .iter()
        .any(|dir| name.eq_ignore_ascii_case(dir))
}

fn wait_while_paused(pause: &AtomicBool, cancel: &AtomicBool) -> bool {
    while pause.load(Ordering::Relaxed) {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    !cancel.load(Ordering::Relaxed)
}

fn modified_ns(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn is_git_ignored(git: Option<&git2::Repository>, path: &Path) -> bool {
    git.and_then(|repo| repo.status_should_ignore(path).ok())
        .unwrap_or(false)
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String, String> {
    if bytes.len() % 2 != 0 {
        return Err("invalid UTF-16 byte length".into());
    }
    let units = bytes.chunks_exact(2).map(|pair| {
        if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        }
    });
    std::char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|e| e.to_string())
}

fn read_text_file(path: &Path) -> Result<(String, TextEncoding), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("file exceeds size limit".into());
    }
    if bytes.starts_with(&[0xff, 0xfe]) {
        return decode_utf16(&bytes[2..], true).map(|t| (t, TextEncoding::Utf16Le));
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return decode_utf16(&bytes[2..], false).map(|t| (t, TextEncoding::Utf16Be));
    }
    if bytes.contains(&0) {
        return Err("binary file".into());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8(rest.to_vec())
            .map(|t| (t, TextEncoding::Utf8Bom))
            .map_err(|e| e.to_string());
    }
    String::from_utf8(bytes)
        .map(|t| (t, TextEncoding::Utf8))
        .map_err(|e| e.to_string())
}

fn replace_index_atomically(dir: &Path, temp_path: &Path) -> std::io::Result<()> {
    let final_path = dir.join("index.sqlite3");
    let result = fs::rename(temp_path, &final_path);
    #[cfg(windows)]
    if result.as_ref().err().and_then(std::io::Error::raw_os_error) == Some(5) {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE_ACCESS: u32 = 0x0001_0000;
        let _delete_access = match fs::OpenOptions::new()
            .access_mode(DELETE_ACCESS)
            .open(&final_path)
        {
            Ok(handle) => Some(handle),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        return fs::rename(temp_path, &final_path);
    }
    result
}

pub(crate) fn build_project_index(
    cache_root: &Path,
    project_path: &Path,
    quota_bytes: u64,
    job: &IndexJob,
) -> ProjectSearchIndexStatus {
    let display = display_path(project_path);
    let key = project_key(project_path);
    if !fts5_trigram_supported() {
        let mut status = job.status.lock().expect("index job status lock");
        status.state = IndexState::Unsupported;
        status.updated_at = Some(now_ms());
        status.error = Some("FTS5 trigram is unavailable".into());
        return status.clone();
    }

    let result = build_project_index_inner(cache_root, project_path, &key, &display, quota_bytes, job);
    match result {
        Ok(Some(ready)) => {
            let mut status = job.status.lock().expect("index job status lock");
            *status = ready.clone();
            ready
        }
        Ok(None) => ProjectSearchIndexStatus::disabled(project_path),
        Err(err) => {
            let mut status = job.status.lock().expect("index job status lock");
            status.state = IndexState::Failed;
            status.updated_at = Some(now_ms());
            status.error = Some(err);
            status.clone()
        }
    }
}

fn build_project_index_inner(
    cache_root: &Path,
    project_path: &Path,
    key: &str,
    display: &str,
    quota_bytes: u64,
    job: &IndexJob,
) -> Result<Option<ProjectSearchIndexStatus>, String> {
    let filter_root = normalize_input_path(&project_path.to_string_lossy());
    let git = git2::Repository::discover(&filter_root).ok();
    let walk_root = filter_root.clone();
    let mut builder = WalkBuilder::new(&filter_root);
    builder
        .hidden(false)
        .follow_links(false)
        .parents(true)
        .ignore(true)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .add_custom_ignore_filename(".rgignore")
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            if name.eq_ignore_ascii_case(".git") {
                return false;
            }
            let hard_excluded = entry.file_type().is_some_and(|kind| kind.is_dir())
                && is_hard_excluded_directory(&name);
            !hard_excluded && entry.path().starts_with(&walk_root)
        });

    let mut candidates = Vec::new();
    let mut total_bytes = 0_u64;
    let mut last_update = std::time::Instant::now();
    for entry in builder.build() {
        if !wait_while_paused(&job.pause, &job.cancel) {
            return Ok(None);
        }
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Some(relative_path) = entry
            .path()
            .strip_prefix(&filter_root)
            .ok()
            .and_then(Path::to_str)
            .map(|p| p.replace('\\', "/"))
        else {
            continue;
        };
        let candidate = IndexCandidate {
            path: entry.path().to_path_buf(),
            relative_path,
            size: metadata.len(),
            modified_ns: modified_ns(&metadata),
            is_ignored: is_git_ignored(git.as_ref(), entry.path()),
        };
        total_bytes = total_bytes.saturating_add(candidate.content_bytes());
        candidates.push(candidate);
        if last_update.elapsed() >= Duration::from_millis(120) {
            last_update = std::time::Instant::now();
            if let Ok(mut status) = job.status.lock() {
                status.processed_files = candidates.len() as u64;
                status.processed_bytes = total_bytes;
                status.updated_at = Some(now_ms());
            }
        }
    }

    if !wait_while_paused(&job.pause, &job.cancel) {
        return Ok(None);
    }

    let total_files = candidates.len() as u64;
    {
        let mut status = job.status.lock().expect("index job status lock");
        status.state = IndexState::Building;
        status.processed_files = 0;
        status.total_files = Some(total_files);
        status.processed_bytes = 0;
        status.total_bytes = Some(total_bytes);
        status.updated_at = Some(now_ms());
    }

    let dir = index_dir(cache_root, key);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create index directory: {e}"))?;
    cleanup_temporary_indexes(&dir);
    let temp_path = dir.join(format!("index.build-{}.sqlite3", now_ms()));

    let built_at = now_ms();
    let mut indexed = 0_u64;
    let mut skipped = 0_u64;
    let mut processed_bytes = 0_u64;

    let write_res = (|| -> Result<(), String> {
        let mut connection = Connection::open(&temp_path)
            .map_err(|e| format!("Failed to create search index: {e}"))?;
        connection
            .execute_batch(
                "PRAGMA journal_mode = DELETE;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA temp_store = MEMORY;
                 CREATE TABLE index_meta (
                   key TEXT PRIMARY KEY NOT NULL,
                   value TEXT NOT NULL
                 );
                 CREATE TABLE indexed_files (
                   id INTEGER PRIMARY KEY,
                   relative_path TEXT UNIQUE NOT NULL,
                   size INTEGER NOT NULL,
                   modified_ns INTEGER NOT NULL,
                   encoding TEXT,
                   status TEXT NOT NULL CHECK(status IN ('indexed', 'skipped')),
                   indexed_at INTEGER NOT NULL,
                   is_ignored INTEGER NOT NULL CHECK(is_ignored IN (0, 1))
                 );
                 CREATE VIRTUAL TABLE content_fts USING fts5(
                   content,
                   content='',
                   contentless_delete=1,
                   tokenize='trigram'
                 );",
            )
            .map_err(|e| format!("Failed to initialize FTS5 index: {e}"))?;
        short_queries::create(&connection).map_err(|e| e.to_string())?;

        let tx = connection
            .transaction()
            .map_err(|e| format!("Failed to start index transaction: {e}"))?;
        {
            let mut file_stmt = tx
                .prepare(
                    "INSERT INTO indexed_files
                     (relative_path, size, modified_ns, encoding, status, indexed_at, is_ignored)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .map_err(|e| e.to_string())?;
            let mut fts_stmt = tx
                .prepare("INSERT INTO content_fts(rowid, content) VALUES (?1, ?2)")
                .map_err(|e| e.to_string())?;
            for (idx, candidate) in candidates.iter().enumerate() {
                if !wait_while_paused(&job.pause, &job.cancel) {
                    return Ok(());
                }
                processed_bytes = processed_bytes.saturating_add(candidate.content_bytes());
                let content = (candidate.allows_content_search() && candidate.size <= MAX_FILE_BYTES)
                    .then(|| read_text_file(&candidate.path).ok())
                    .flatten();
                match content {
                    Some((text, encoding)) => {
                        file_stmt
                            .execute(params![
                                candidate.relative_path,
                                candidate.size as i64,
                                candidate.modified_ns,
                                encoding.as_str(),
                                "indexed",
                                built_at as i64,
                                candidate.is_ignored,
                            ])
                            .map_err(|e| e.to_string())?;
                        let row_id = tx.last_insert_rowid();
                        short_queries::insert(&tx, row_id, &text).map_err(|e| e.to_string())?;
                        fts_stmt
                            .execute(params![row_id, text])
                            .map_err(|e| e.to_string())?;
                        indexed += 1;
                    }
                    None => {
                        file_stmt
                            .execute(params![
                                candidate.relative_path,
                                candidate.size as i64,
                                candidate.modified_ns,
                                Option::<String>::None,
                                "skipped",
                                built_at as i64,
                                candidate.is_ignored,
                            ])
                            .map_err(|e| e.to_string())?;
                        skipped += 1;
                    }
                }
                if last_update.elapsed() >= Duration::from_millis(120) {
                    last_update = std::time::Instant::now();
                    if let Ok(mut status) = job.status.lock() {
                        status.processed_files = idx as u64 + 1;
                        status.indexed_files = indexed;
                        status.skipped_files = skipped;
                        status.processed_bytes = processed_bytes;
                        status.updated_at = Some(now_ms());
                    }
                }
            }
        }
        if job.cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        for (meta_key, value) in [
            ("full_text_ready", "1".to_owned()),
            ("cjk_bigrams_version", "1".to_owned()),
            ("schema_version", INDEX_SCHEMA_VERSION.to_string()),
            ("project_path", display.to_owned()),
            ("project_key", key.to_owned()),
            ("state", "ready".to_owned()),
            ("built_at", built_at.to_string()),
            ("total_files", total_files.to_string()),
            ("indexed_files", indexed.to_string()),
            ("skipped_files", skipped.to_string()),
            ("total_bytes", processed_bytes.to_string()),
        ] {
            tx.execute(
                "INSERT INTO index_meta(key, value) VALUES (?1, ?2)",
                params![meta_key, value],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.execute(
            "INSERT INTO content_fts(content_fts) VALUES ('optimize')",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        let integrity: String = connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if integrity != "ok" {
            return Err(format!("Search index integrity check failed: {integrity}"));
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    if job.cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(&temp_path);
        return Ok(None);
    }

    let mut delay = Duration::from_millis(15);
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            let _ = fs::remove_file(&temp_path);
            return Ok(None);
        }
        match replace_index_atomically(&dir, &temp_path) {
            Ok(()) => break,
            Err(error) if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => {
                std::thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_millis(250));
            }
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(format!("Failed to publish search index: {error}"));
            }
        }
    }

    touch_index_usage(&dir);
    let _ = enforce_storage_quota(cache_root, quota_bytes, Some(&dir));
    let index_size_bytes = fs::metadata(dir.join("index.sqlite3"))
        .map(|m| m.len())
        .unwrap_or(0);
    Ok(Some(ProjectSearchIndexStatus {
        project_path: display.to_owned(),
        enabled: true,
        state: IndexState::Ready,
        processed_files: total_files,
        total_files: Some(total_files),
        indexed_files: indexed,
        skipped_files: skipped,
        processed_bytes,
        total_bytes: Some(total_bytes),
        index_size_bytes,
        updated_at: Some(built_at),
        error: None,
    }))
}

fn quote_fts5_literal(query: &str) -> String {
    format!("\"{}\"", query.replace('"', "\"\""))
}

/// 当当前项目已建立就绪的 FTS5 索引时，对字面量正文查询返回候选文件路径。
/// 返回 `None` 表示索引不可用或查询不适合索引（调用方应回退到直接扫描）。
pub(crate) fn query_candidates(
    cache_root: &Path,
    project_path: &Path,
    query: &str,
    limit: usize,
) -> Option<Vec<PathBuf>> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let key = project_key(project_path);
    let dir = index_dir(cache_root, &key);
    let db_path = dir.join("index.sqlite3");
    if !db_path.exists() {
        return None;
    }
    let connection =
        Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let read_meta = |meta_key: &str| -> Option<String> {
        connection
            .query_row(
                "SELECT value FROM index_meta WHERE key = ?1",
                [meta_key],
                |row| row.get(0),
            )
            .ok()
    };
    if read_meta("schema_version")?.parse::<u32>().ok()? != INDEX_SCHEMA_VERSION
        || read_meta("project_key")? != key
        || read_meta("state")?.as_str() != "ready"
        || read_meta("full_text_ready").as_deref() == Some("0")
    {
        return None;
    }

    let rel_paths: Vec<String> = if let Some(token) = short_queries::token(trimmed) {
        if !short_queries::ready(&connection) {
            return None;
        }
        short_queries::query(&connection, &token, limit).ok()?
    } else if trimmed.chars().count() >= 3 {
        let mut stmt = connection
            .prepare(
                "SELECT indexed_files.relative_path FROM content_fts
                 JOIN indexed_files ON indexed_files.id = content_fts.rowid
                 WHERE content_fts MATCH ?1 AND indexed_files.is_ignored = 0
                 LIMIT ?2",
            )
            .ok()?;
        let rows = stmt
            .query_map(params![quote_fts5_literal(trimmed), (limit + 1) as i64], |r| {
                r.get::<_, String>(0)
            })
            .ok()?;
        rows.collect::<Result<Vec<_>, _>>().ok()?
    } else {
        return None;
    };
    if rel_paths.len() > limit {
        return None;
    }
    touch_index_usage(&dir);
    Some(
        rel_paths
            .into_iter()
            .map(|rel| project_path.join(rel))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_matches_reference_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(87 * 1024 * 1024), "87 MiB");
        assert_eq!(format_bytes((2.1 * 1024.0 * 1024.0 * 1024.0) as u64), "2.1 GiB");
    }

    #[test]
    fn build_index_queries_literal_and_cjk_and_skips_binary() {
        let cache = tempfile::tempdir().expect("cache");
        let project = tempfile::tempdir().expect("project");
        fs::write(project.path().join("main.rs"), "fn alpha_needle() {}\n// 中文搜索\n")
            .expect("write rs");
        fs::write(project.path().join("bin.dat"), b"alpha_needle\0binary").expect("write bin");

        let job = IndexJob::new(project.path());
        let built = build_project_index(
            cache.path(),
            project.path(),
            1024 * 1024 * 1024,
            &job,
        );
        assert_eq!(built.state, IndexState::Ready);
        assert_eq!(built.indexed_files, 1);
        assert_eq!(built.skipped_files, 1);
        assert_eq!(built.total_files, Some(2));
        assert!(built.index_size_bytes > 0);

        let loaded = load_ready_status(cache.path(), project.path(), true).expect("ready status");
        assert_eq!(loaded.indexed_files, 1);
        assert_eq!(loaded.skipped_files, 1);

        let hits = query_candidates(cache.path(), project.path(), "alpha_needle", 50)
            .expect("literal candidates");
        assert_eq!(hits, vec![project.path().join("main.rs")]);

        let cjk =
            query_candidates(cache.path(), project.path(), "中文", 50).expect("cjk candidates");
        assert_eq!(cjk, vec![project.path().join("main.rs")]);

        let storage = storage_status(cache.path(), 5 * 1024 * 1024 * 1024);
        assert_eq!(storage.project_count, 1);
        assert!(storage.used_bytes > 0);

        delete_project_index(cache.path(), &project_key(project.path())).expect("delete");
        assert!(load_ready_status(cache.path(), project.path(), true).is_none());
        assert_eq!(storage_status(cache.path(), 5 * 1024 * 1024 * 1024).project_count, 0);
    }

    #[test]
    fn relocate_rejects_subdirectory_and_moves_files() {
        let root = tempfile::tempdir().expect("root");
        let old = root.path().join("old");
        let nested = old.join("child");
        let next = root.path().join("new");
        fs::create_dir_all(old.join("v4/abc")).expect("mkdir");
        fs::write(old.join("v4/abc/index.sqlite3"), b"data").expect("write");

        assert!(relocate_index_root(&old, &nested).is_err());
        assert!(!nested.exists());
        relocate_index_root(&old, &next).expect("relocate");
        assert!(!old.exists());
        assert!(next.join("v4/abc/index.sqlite3").exists());

        clear_cache(&next).expect("clear");
        assert!(!next.exists());
    }

    #[test]
    fn relocate_resolves_existing_parent_before_creating_destination() {
        let root = tempfile::tempdir().expect("root");
        let old = root.path().join("old");
        fs::create_dir_all(&old).expect("mkdir");
        let dest = root.path().join("other/../old/child/missing");
        fs::create_dir(root.path().join("other")).expect("other");
        assert!(relocate_index_root(&old, &dest).is_err());
        assert!(!old.join("child").exists());
    }

    #[test]
    fn quota_evicts_oldest_index_while_preserving_keep() {
        let cache = tempfile::tempdir().expect("cache");
        let a = cache.path().join("v4/aaa");
        let b = cache.path().join("v4/bbb");
        fs::create_dir_all(&a).expect("mkdir a");
        fs::create_dir_all(&b).expect("mkdir b");
        fs::write(a.join("index.sqlite3"), vec![1u8; 2048]).expect("write a");
        fs::write(b.join("index.sqlite3"), vec![2u8; 2048]).expect("write b");
        fs::write(a.join(LAST_USED_FILE), "100").expect("ts a");
        fs::write(b.join(LAST_USED_FILE), "200").expect("ts b");

        enforce_storage_quota(cache.path(), 2500, Some(&b)).expect("enforce");
        assert!(!a.exists());
        assert!(b.exists());
    }

    #[test]
    fn cancel_stops_build_without_publishing_partial_index() {
        let cache = tempfile::tempdir().expect("cache");
        let project = tempfile::tempdir().expect("project");
        fs::write(project.path().join("a.txt"), "hello world").expect("write");
        let job = IndexJob::new(project.path());
        job.cancel.store(true, Ordering::Relaxed);
        let result = build_project_index(cache.path(), project.path(), 1024 * 1024, &job);
        assert_eq!(result.state, IndexState::Disabled);
        assert!(load_ready_status(cache.path(), project.path(), true).is_none());
    }
}
