use chrono::Local;
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

// 只保存不含会话文本和路径的分来源汇总。日期范围与连续天数由上层按当天重新计算。
pub(super) fn key(files: &[PathBuf], databases: &[PathBuf]) -> Option<String> {
    let mut inputs = files.to_vec();
    for db in databases {
        inputs.push(db.clone());
        for suffix in ["-wal", "-journal"] {
            let mut name = db.as_os_str().to_owned();
            name.push(suffix);
            inputs.push(name.into());
        }
    }
    inputs.sort_unstable();
    let mut hash = Sha256::new();
    hash.update(Local::now().offset().local_minus_utc().to_le_bytes());
    for input in inputs {
        let name = input.as_os_str().as_encoded_bytes();
        hash.update(name.len().to_le_bytes());
        hash.update(name);
        match fs::metadata(&input) {
            Ok(meta) => {
                hash.update([1]);
                hash.update(meta.len().to_le_bytes());
                hash.update(
                    meta.modified()
                        .ok()?
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_nanos()
                        .to_le_bytes(),
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => hash.update([0]),
            Err(_) => return None,
        }
    }
    Some(format!("{:x}", hash.finalize()))
}

pub(super) fn antigravity_database_key(home: &Path) -> Option<String> {
    // Windows 的目录枚举已经带有大小和修改时间，无需为每个数据库再打开三个文件。
    let mut databases = std::collections::BTreeMap::new();
    for variant in fs::read_dir(home).ok()? {
        let variant = variant.ok()?;
        if !variant
            .file_name()
            .to_string_lossy()
            .starts_with("antigravity")
        {
            continue;
        }
        let entries = match fs::read_dir(variant.path().join("conversations")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        for entry in entries {
            let entry = entry.ok()?;
            let path = entry.path();
            if matches!(
                path.extension().and_then(|v| v.to_str()),
                Some("db" | "db-wal" | "db-journal")
            ) {
                let meta = entry.metadata().ok()?;
                if meta.is_symlink() {
                    return None;
                }
                databases.insert(
                    path,
                    (
                        meta.len(),
                        meta.modified()
                            .ok()?
                            .duration_since(UNIX_EPOCH)
                            .ok()?
                            .as_nanos(),
                    ),
                );
            }
        }
    }
    let mut hash = Sha256::new();
    for (path, (size, modified)) in databases {
        let bytes = path.as_os_str().as_encoded_bytes();
        hash.update(bytes.len().to_le_bytes());
        hash.update(bytes);
        hash.update(size.to_le_bytes());
        hash.update(modified.to_le_bytes());
    }
    Some(format!("{:x}", hash.finalize()))
}

pub(super) fn cache_path(name: &str) -> Option<PathBuf> {
    Some(
        dirs_next::cache_dir()?
            .join("com.krosna.desktop")
            .join(format!("usage-{name}-v1.json")),
    )
}

pub(super) fn load<T: Serialize + DeserializeOwned>(
    name: &str,
    key: Option<String>,
    compute: impl FnOnce() -> Result<T, String>,
    cacheable: impl Fn(&T) -> bool,
) -> Result<T, String> {
    let (Some(path), Some(key)) = (cache_path(name), key) else {
        return compute();
    };
    load_path(&path, key, compute, cacheable)
}

fn load_path<T: Serialize + DeserializeOwned>(
    path: &Path,
    key: String,
    compute: impl FnOnce() -> Result<T, String>,
    cacheable: impl Fn(&T) -> bool,
) -> Result<T, String> {
    if let Ok(bytes) = fs::read(path) {
        if let Ok((saved, stats)) = serde_json::from_slice::<(String, T)>(&bytes) {
            if key == saved {
                return Ok(stats);
            }
        }
    }
    let stats = compute()?;
    if cacheable(&stats) {
        let _ = save(path, &key, &stats);
    }
    Ok(stats)
}

fn save(path: &Path, key: &str, stats: &impl Serialize) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut file, &(key, stats))?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_key_tracks_database_and_wal_changes() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let dir = home.path().join("antigravity/conversations");
        fs::create_dir_all(&dir)?;
        let key = || antigravity_database_key(home.path());
        let empty = key();
        fs::write(dir.join("session.db"), "data")?;
        let db = key();
        assert_ne!(db, empty);
        fs::write(dir.join("session.db-wal"), "change")?;
        assert_ne!(key(), db);
        fs::remove_file(dir.join("session.db-wal"))?;
        assert_eq!(key(), db);
        Ok(())
    }

    #[test]
    fn invalidates_changed_inputs_and_wal() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("source.db");
        let log = dir.path().join("log");
        fs::write(&db, "db")?;
        let snapshot = || key(std::slice::from_ref(&log), std::slice::from_ref(&db));
        let first = snapshot();
        assert!(first.is_some());
        fs::write(&log, "a")?;
        let added = snapshot();
        assert_ne!(first, added);
        fs::write(&log, "abc")?;
        assert_ne!(added, snapshot());
        fs::remove_file(&log)?;
        assert_eq!(first, snapshot());
        fs::write(dir.path().join("source.db-wal"), "wal")?;
        assert_ne!(first, snapshot());
        Ok(())
    }

    #[test]
    fn reuses_only_matching_successful_results() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stats.json");
        let read = |key: &str, value: u64, valid: bool| {
            load_path(&path, key.into(), || Ok(value), |_| valid)
        };
        assert_eq!(read("a", 1, true)?, 1);
        assert_eq!(read("a", 2, true)?, 1);
        assert_eq!(read("b", 3, false)?, 3);
        assert_eq!(read("b", 4, true)?, 4);
        fs::write(&path, "broken")?;
        assert_eq!(read("b", 5, true)?, 5);
        Ok(())
    }
}
