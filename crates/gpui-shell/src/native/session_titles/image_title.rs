//! 旧版图片会话没有保存对话 ID。仅补显示名称，绝不据此恢复进程。
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, Read},
    path::Path,
};

pub(super) fn lookup(uuid: &str, cwd: &Path, created: u64) -> Option<String> {
    let dir = crate::database::clipboard::directory().ok()?;
    let db = Connection::open_with_flags(
        crate::database::clipboard::index(&dir),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .ok()?;
    let mut query=db.prepare("SELECT file_name FROM terminal_image_references r
        WHERE session_id=?1 AND released_at_ms IS NULL AND NOT EXISTS
        (SELECT 1 FROM terminal_image_references t WHERE t.file_name=r.file_name AND t.session_id<>?1)").ok()?;
    let names = query
        .query_map([uuid], |r| r.get::<_, String>(0))
        .ok()?
        .collect::<Result<HashSet<_>, _>>()
        .ok()?;
    if names.is_empty() {
        return None;
    }
    let home = crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex).ok()?;
    let day = chrono::DateTime::from_timestamp_millis(created as i64)?
        .with_timezone(&chrono::Local)
        .format("%Y/%m/%d")
        .to_string();
    let day = home.join("sessions").join(day);
    let id = unique_match(&day, cwd, &names)?;
    super::codex::read_titles(&home.join("session_index.jsonl"), std::slice::from_ref(&id))
        .ok()?
        .remove(&id)
}

fn unique_match(day: &Path, cwd: &Path, names: &HashSet<String>) -> Option<String> {
    let mut found = None;
    for entry in fs::read_dir(day).ok()? {
        let path = entry.ok()?.path();
        if !path.file_name()?.to_str()?.starts_with("rollout-")
            || path.extension()?.to_str()? != "jsonl"
        {
            continue;
        }
        let file = fs::File::open(path).ok()?;
        // 仅检查会话开头，限制每个日志的读取量。
        let mut lines = BufReader::new(file.take(2 << 20)).lines();
        let Some(Ok(line)) = lines.next() else {
            continue;
        };
        let Ok(meta) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let info = &meta["payload"];
        if meta["type"] != "session_meta"
            || info["originator"] != "codex-tui"
            || !info["cwd"].as_str().is_some_and(|p| Path::new(p) == cwd)
        {
            continue;
        }
        let id = info["id"].as_str()?;
        if !crate::model::valid_session_id(id) {
            continue;
        }
        for line in lines.map_while(Result::ok) {
            if !line.contains("input_image") {
                continue;
            }
            let Ok(row) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let msg = &row["payload"];
            if row["type"] != "response_item" || msg["role"] != "user" {
                continue;
            }
            let Some(parts) = msg["content"].as_array() else {
                continue;
            };
            if parts.iter().any(|part| {
                if part["type"] != "input_image" {
                    return false;
                }
                let Some((_, data)) = part["image_url"]
                    .as_str()
                    .and_then(|s| s.split_once(";base64,"))
                else {
                    return false;
                };
                let Ok(bytes) = STANDARD.decode(data) else {
                    return false;
                };
                let hash = format!("{:x}", Sha256::digest(bytes));
                names
                    .iter()
                    .any(|name| name.split_once('.').is_some_and(|(stem, _)| stem == hash))
            }) {
                if found.as_deref().is_some_and(|prev| prev != id) {
                    return None;
                }
                found = Some(id.to_owned());
                break;
            }
        }
    }
    found
}

#[test]
fn requires_unique_image_and_project() {
    let dir = tempfile::tempdir().expect("dir");
    let names = HashSet::from([format!("{:x}.png", Sha256::digest(b"fixture"))]);
    let write = |id: &str| {
        let meta = serde_json::json!({"type":"session_meta","payload":{"originator":"codex-tui","id":id,"cwd":"project"}});
        let msg = serde_json::json!({"type":"response_item","payload":{"role":"user","content":[{"type":"input_image","image_url":"data:image/png;base64,Zml4dHVyZQ=="}]}});
        fs::write(
            dir.path().join(format!("rollout-{id}.jsonl")),
            format!("{meta}\n{msg}\n"),
        )
        .expect("fixture");
    };
    write("first");
    assert_eq!(unique_match(dir.path(), Path::new("other"), &names), None);
    assert_eq!(
        unique_match(dir.path(), Path::new("project"), &names).as_deref(),
        Some("first")
    );
    write("second");
    assert_eq!(unique_match(dir.path(), Path::new("project"), &names), None);
}
