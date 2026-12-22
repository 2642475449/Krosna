//! 原生终端截图按内容去重，按会话保护，清理时与旧版使用同一引用判断。
use rusqlite::{params, Connection, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) const LIMIT: u64 = 500 * 1024 * 1024;
const FAILURE: &str = "clipboardPasteFailed";
pub(crate) fn directory() -> io::Result<PathBuf> {
    Ok(dirs_next::cache_dir()
        .ok_or(io::ErrorKind::NotFound)?
        .join("com.krosna.gpui.native/terminal-paste-images"))
}
pub(crate) fn index(root: &Path) -> PathBuf {
    root.join("references.sqlite3")
}

fn connect(root: &Path) -> Result<Connection, &'static str> {
    for dir in [root.parent().ok_or(FAILURE)?, root] {
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(FAILURE);
        }
    }
    let db = index(root);
    if db.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(FAILURE);
    }
    let c = Connection::open(db).map_err(|_| FAILURE)?;
    c.busy_timeout(Duration::from_secs(3))
        .map_err(|_| FAILURE)?;
    c.execute_batch("PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS terminal_image_objects(
            file_name TEXT PRIMARY KEY, legacy INTEGER NOT NULL DEFAULT 0, unreferenced_at_ms INTEGER);
        CREATE TABLE IF NOT EXISTS terminal_image_references(
            session_id TEXT NOT NULL, file_name TEXT NOT NULL REFERENCES terminal_image_objects(file_name) ON DELETE CASCADE,
            released_at_ms INTEGER, PRIMARY KEY(session_id,file_name));").map_err(|_|FAILURE)?;
    Ok(c)
}
pub(crate) fn save(
    root: &Path,
    session: &str,
    bytes: &[u8],
    ext: &str,
) -> Result<PathBuf, &'static str> {
    if session.is_empty() || !matches!(ext, "png" | "jpg" | "gif" | "webp") {
        return Err(FAILURE);
    }
    fs::create_dir_all(root).map_err(|_| FAILURE)?;
    let mut c = connect(root)?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| FAILURE)?;
    let name = format!("{:x}.{ext}", Sha256::digest(bytes));
    let path = root.join(&name);
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.is_file()
                || meta.len() != bytes.len() as u64
                || fs::read(&path).map_err(|_| FAILURE)? != bytes
            {
                return Err("clipboardImageInvalid");
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut used = bytes.len() as u64;
            for entry in fs::read_dir(root).map_err(|_| FAILURE)? {
                let entry = entry.map_err(|_| FAILURE)?;
                if entry
                    .path()
                    .extension()
                    .is_some_and(|ext| matches!(ext.to_str(), Some("png" | "jpg" | "gif" | "webp")))
                {
                    used = used.saturating_add(entry.metadata().map_err(|_| FAILURE)?.len());
                }
            }
            if used > LIMIT {
                return Err("clipboardCacheFull");
            }
            let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|_| FAILURE)?;
            temp.write_all(bytes).map_err(|_| FAILURE)?;
            temp.persist_noclobber(&path).map_err(|_| FAILURE)?;
        }
        Err(_) => return Err(FAILURE),
    }
    tx.execute(
        "INSERT INTO terminal_image_objects(file_name) VALUES (?1)
        ON CONFLICT(file_name) DO UPDATE SET unreferenced_at_ms=NULL",
        [&name],
    )
    .map_err(|_| FAILURE)?;
    tx.execute(
        "INSERT OR IGNORE INTO terminal_image_references(session_id,file_name) VALUES(?1,?2)",
        params![session, name],
    )
    .map_err(|_| FAILURE)?;
    tx.commit().map_err(|_| FAILURE)?;
    Ok(path)
}
pub(crate) fn release(root: &Path, ids: &[String]) -> Result<(), &'static str> {
    if ids.is_empty() || !index(root).exists() {
        return Ok(());
    }
    let mut c = connect(root)?;
    let tx = c
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|_| FAILURE)?;
    for id in ids {
        tx.execute(
            "DELETE FROM terminal_image_references WHERE session_id=?1",
            [id],
        )
        .map_err(|_| FAILURE)?;
    }
    tx.execute("UPDATE terminal_image_objects SET unreferenced_at_ms=?1 WHERE unreferenced_at_ms IS NULL
        AND NOT EXISTS(SELECT 1 FROM terminal_image_references r WHERE r.file_name=terminal_image_objects.file_name)",
        [chrono::Utc::now().timestamp_millis()]).map_err(|_|FAILURE)?;
    tx.commit().map_err(|_| FAILURE)
}
