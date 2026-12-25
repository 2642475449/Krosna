//! 不依赖窗口和 IPC 的工作区存储，连接及配置目录由调用者提供。
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::io::{self, Write};

pub const MAX_WORKSPACE_RECOVERY_BYTES: usize = 4 * 1024 * 1024;

/// 序列化过程即限制预算，避免转义字符生成超额的大块中间字符串。
pub(crate) fn serialize_bounded(value: &impl Serialize, limit: usize) -> Result<Vec<u8>, String> {
    struct BoundedJson {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Write for BoundedJson {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if buffer.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("recovery JSON exceeds limit"));
            }
            self.bytes.extend_from_slice(buffer);
            Ok(buffer.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut writer = BoundedJson {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut writer, value)
        .map_err(|_| "WORKSPACE_RECOVERY_TOO_LARGE:recovery JSON exceeds limit".to_string())?;
    Ok(writer.bytes)
}

pub fn ensure_table(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS workspace_recovery (
        project_path TEXT PRIMARY KEY NOT NULL,
        payload_json TEXT NOT NULL,
        updated_at_ms INTEGER NOT NULL
    ) WITHOUT ROWID;",
    )
}

pub fn write(db: &Connection, project: &str, json: &str, updated: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO workspace_recovery (project_path, payload_json, updated_at_ms)
        VALUES (?1, ?2, ?3) ON CONFLICT(project_path) DO UPDATE SET
        payload_json = excluded.payload_json, updated_at_ms = excluded.updated_at_ms",
        params![project, json, updated],
    )?;
    Ok(())
}

pub fn read(db: &Connection, project: &str) -> rusqlite::Result<Option<(String, i64)>> {
    db.query_row(
        "SELECT payload_json, updated_at_ms FROM workspace_recovery
        WHERE project_path = ?1 AND length(CAST(payload_json AS BLOB)) <= ?2",
        params![project, MAX_WORKSPACE_RECOVERY_BYTES as i64],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}
