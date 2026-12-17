use super::claude_config::{self, AgentUsageOverview, AggregatedTranscriptStats};
use crate::database::{AgentUsageStorageStatus, AgentUsageStoredSession, Database};
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;
use tauri::State;

include!("usage_sync.rs");

#[tauri::command]
pub async fn get_agent_usage_overview(
    database: State<'_, Arc<Database>>,
) -> Result<AgentUsageOverview, String> {
    let database = database.inner().clone();
    // 历史扫描、日志解析和 SQLite 访问均为阻塞操作，不能在窗口 IPC 线程执行。
    tauri::async_runtime::spawn_blocking(move || usage_overview(&database))
    .await
    .map_err(|error| format!("用量概览任务失败: {error}"))
}

#[tauri::command]
pub async fn get_agent_usage_storage_status(
    database: State<'_, Arc<Database>>,
) -> Result<AgentUsageStorageStatus, String> {
    let database = database.inner().clone();
    crate::commands::run_background_task("get_agent_usage_storage_status", move || {
        get_agent_usage_storage_status_blocking(database)
    })
    .await
}

pub fn get_agent_usage_storage_status_blocking(
    database: Arc<Database>,
) -> Result<AgentUsageStorageStatus, String> {
    database.get_agent_usage_storage_status(CODEX_AGENT_ID)
}

#[tauri::command]
pub async fn clear_agent_usage_history(
    database: State<'_, Arc<Database>>,
    scope: String,
) -> Result<AgentUsageStorageStatus, String> {
    let database = database.inner().clone();
    crate::commands::run_background_task("clear_agent_usage_history", move || {
        clear_agent_usage_history_blocking(database, scope)
    })
    .await
}

pub fn clear_agent_usage_history_blocking(
    database: Arc<Database>,
    scope: String,
) -> Result<AgentUsageStorageStatus, String> {
    let _guard = lock_codex_usage_sync()?;
    let agent = usage_scope_agent(&scope)?;
    database.clear_agent_usage_history_at(agent, Utc::now().timestamp_millis())?;
    database.get_agent_usage_storage_status(CODEX_AGENT_ID)
}

#[tauri::command]
pub async fn rebuild_agent_usage_history(
    database: State<'_, Arc<Database>>,
    scope: String,
) -> Result<AgentUsageStorageStatus, String> {
    let database = database.inner().clone();
    crate::commands::run_background_task("rebuild_agent_usage_history", move || {
        rebuild_agent_usage_history_blocking(database, scope)
    })
    .await
}

pub fn rebuild_agent_usage_history_blocking(
    database: Arc<Database>,
    scope: String,
) -> Result<AgentUsageStorageStatus, String> {
    let _guard = lock_codex_usage_sync()?;
    let agent = usage_scope_agent(&scope)?;
    database.rebuild_agent_usage_history(agent)?;
    sync_codex_usage_files_unlocked(&database, collect_codex_session_files())?;
    database.get_agent_usage_storage_status(CODEX_AGENT_ID)
}

fn usage_scope_agent(scope: &str) -> Result<Option<&'static str>, String> {
    match scope {
        "codex" => Ok(Some(CODEX_AGENT_ID)),
        "all" => Ok(None),
        _ => Err("无效的用量历史范围".to_string()),
    }
}

#[cfg(test)]
fn sync_codex_usage_files(
    database: &Database,
    files: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    let _guard = lock_codex_usage_sync()?;
    sync_codex_usage_files_unlocked(database, files)
}

#[cfg(test)]
mod codex_usage_v2_migration_tests {
    use super::*;

    fn legacy_record() -> String {
        serde_json::json!({
            "type": "event_msg", "timestamp": "2026-10-29T00:00:00Z",
            "payload": {"type": "token_count", "info": {
                "total_token_usage": {"input_tokens": 100, "total_tokens": 100},
                "last_token_usage": {"input_tokens": 100, "total_tokens": 100}
            }}
        })
        .to_string()
    }

    fn seed_old_snapshot(database: &Database, path: &Path) {
        let old_source = tempfile::NamedTempFile::new().unwrap();
        fs::write(old_source.path(), legacy_record()).unwrap();
        let old_stats =
            claude_config::build_codex_usage_session_stats(old_source.path(), None).unwrap();
        let salt = database.get_or_create_usage_salt().unwrap();
        let key = anonymized_session_key(&salt, &codex_session_file_key(path));
        database
            .upsert_agent_usage_session(
                CODEX_AGENT_ID,
                &key,
                &source_fingerprint(path).unwrap(),
                1,
                &serde_json::to_string(&old_stats).unwrap(),
                100,
                1,
                0,
            )
            .unwrap();
    }

    #[test]
    fn codex_v2_migration_reparses_available_sources_even_with_the_same_fingerprint() {
        let source = tempfile::NamedTempFile::new().unwrap();
        let compact_request = serde_json::json!({
            "type": "token_usage_record", "timestamp": "2026-10-29T00:00:10Z",
            "payload": {"response_id": "compaction-response", "usage": {
                "input_tokens": 40, "output_tokens": 10, "total_tokens": 50
            }}
        });
        fs::write(
            source.path(),
            format!("{}\n{compact_request}\n", legacy_record()),
        )
        .unwrap();
        let database = Database::open_in_memory();
        seed_old_snapshot(&database, source.path());

        let refreshed =
            sync_codex_usage_files(&database, vec![source.path().to_path_buf()]).unwrap();
        assert_eq!(refreshed.total_tokens(), 150);
        assert!(!refreshed.token_data_incomplete);
        let stored = database.load_agent_usage_sessions(CODEX_AGENT_ID).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].parser_version, CODEX_USAGE_PARSER_VERSION);
        assert_eq!(stored[0].total_tokens, 150);
    }

    #[test]
    fn codex_v2_migration_keeps_missing_source_history_and_marks_it_incomplete() {
        let source = tempfile::NamedTempFile::new().unwrap();
        fs::write(source.path(), legacy_record()).unwrap();
        let database = Database::open_in_memory();
        seed_old_snapshot(&database, source.path());
        drop(source);

        let retained = sync_codex_usage_files(&database, Vec::new()).unwrap();
        assert_eq!(retained.total_tokens(), 100);
        assert!(retained.token_data_incomplete);
        let stored = database.load_agent_usage_sessions(CODEX_AGENT_ID).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].parser_version, 1);
    }

    #[test]
    fn codex_v2_corrupt_snapshot_marks_aggregate_incomplete_and_retains_warning() {
        let database = Database::open_in_memory();
        database
            .upsert_agent_usage_session(
                CODEX_AGENT_ID,
                "corrupt-snapshot",
                "fingerprint",
                CODEX_USAGE_PARSER_VERSION,
                "{invalid-json",
                100,
                1,
                0,
            )
            .unwrap();

        let result = sync_codex_usage_files(&database, Vec::new()).unwrap();
        assert!(result.token_data_incomplete);
        assert_eq!(result.total_tokens(), 0);
        let status = database
            .get_agent_usage_storage_status(CODEX_AGENT_ID)
            .unwrap();
        assert!(status
            .last_error
            .as_deref()
            .is_some_and(|warning| warning.contains("损坏")));
    }

    #[test]
    fn codex_v2_unreadable_source_marks_aggregate_incomplete() {
        let source = tempfile::NamedTempFile::new().unwrap();
        fs::write(source.path(), [0xff, b'\n']).unwrap();
        let database = Database::open_in_memory();

        let result = sync_codex_usage_files(&database, vec![source.path().to_path_buf()]).unwrap();
        assert!(result.token_data_incomplete);
        assert_eq!(result.total_tokens(), 0);
        assert!(database
            .get_agent_usage_storage_status(CODEX_AGENT_ID)
            .unwrap()
            .last_error
            .is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_directory(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "krosna-agent-usage-{name}-{}-{nonce}",
            std::process::id()
        ))
    }

    fn create_rollout(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}\n").unwrap();
    }

    fn write_usage_rollout(path: &Path, raw_session_id: &str, events: &[(&str, u64, u64)]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut lines = vec![
            serde_json::json!({
                "timestamp": "2026-07-20T00:00:00Z",
                "type": "session_meta",
                "payload": {
                    "id": raw_session_id,
                    "cwd": "C:/private/project"
                }
            })
            .to_string(),
            serde_json::json!({
                "timestamp": "2026-07-20T00:00:01Z",
                "type": "turn_context",
                "payload": {
                    "cwd": "C:/private/project",
                    "model": "gpt-5.6-sol"
                }
            })
            .to_string(),
        ];
        for (timestamp, total_tokens, last_tokens) in events {
            lines.push(
                serde_json::json!({
                    "timestamp": timestamp,
                    "type": "event_msg",
                    "payload": {
                        "type": "token_count",
                        "info": {
                            "total_token_usage": {
                                "input_tokens": total_tokens,
                                "cached_input_tokens": 0,
                                "output_tokens": 0,
                                "reasoning_output_tokens": 0,
                                "total_tokens": total_tokens
                            },
                            "last_token_usage": {
                                "input_tokens": last_tokens,
                                "cached_input_tokens": 0,
                                "output_tokens": 0,
                                "reasoning_output_tokens": 0,
                                "total_tokens": last_tokens
                            }
                        }
                    }
                })
                .to_string(),
            );
        }
        fs::write(path, format!("{}\n", lines.join("\n"))).unwrap();
    }

    #[test]
    fn collects_active_and_archived_codex_sessions() {
        let directory = test_directory("active-and-archived");
        let home = directory.join("home");
        let active = home
            .join("sessions")
            .join("2026")
            .join("07")
            .join("21")
            .join("rollout-active.jsonl");
        let archived = home
            .join("archived_sessions")
            .join("rollout-archived.jsonl");
        create_rollout(&active);
        create_rollout(&archived);

        let files = collect_codex_session_files_from_homes(vec![home]);

        assert_eq!(files.len(), 2);
        assert!(files.contains(&active));
        assert!(files.contains(&archived));

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn deduplicates_active_and_archived_copies_in_the_same_home() {
        let directory = test_directory("same-home-duplicate");
        let home = directory.join("home");
        let active = home
            .join("sessions")
            .join("2026")
            .join("07")
            .join("21")
            .join("rollout-duplicate.jsonl");
        let archived = home
            .join("archived_sessions")
            .join("rollout-duplicate.jsonl");
        create_rollout(&active);
        create_rollout(&archived);

        let files = collect_codex_session_files_from_homes(vec![home]);

        assert_eq!(files, vec![active]);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn deduplicates_session_ids_across_codex_homes() {
        let directory = test_directory("cross-home-duplicate");
        let first_home = directory.join("first-home");
        let second_home = directory.join("second-home");
        let archived = first_home
            .join("archived_sessions")
            .join("rollout-duplicate.jsonl");
        let active = second_home
            .join("sessions")
            .join("2026")
            .join("07")
            .join("21")
            .join("rollout-duplicate.jsonl");
        create_rollout(&archived);
        create_rollout(&active);

        let files = collect_codex_session_files_from_homes(vec![first_home, second_home]);

        assert_eq!(files, vec![active]);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn retains_anonymous_usage_after_the_source_file_is_deleted() {
        let directory = test_directory("deleted-source-retention");
        let path = directory
            .join("sessions")
            .join("rollout-private-session.jsonl");
        write_usage_rollout(
            &path,
            "raw-private-session-id",
            &[("2026-07-20T00:01:00Z", 120, 120)],
        );
        let database = Database::open_in_memory();

        let initial = sync_codex_usage_files(&database, vec![path.clone()]).unwrap();
        assert_eq!(initial.total_tokens(), 120);
        fs::remove_file(&path).unwrap();

        let retained = sync_codex_usage_files(&database, Vec::new()).unwrap();
        let stored = database.load_agent_usage_sessions(CODEX_AGENT_ID).unwrap();

        assert_eq!(retained.total_tokens(), 120);
        assert_eq!(stored.len(), 1);
        assert!(!stored[0].session_key.contains("raw-private-session-id"));
        assert!(!stored[0].snapshot_json.contains("raw-private-session-id"));
        assert!(!stored[0].snapshot_json.contains("C:/private/project"));

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn clear_cutoff_prevents_old_events_from_being_reimported() {
        let directory = test_directory("clear-cutoff");
        let path = directory
            .join("sessions")
            .join("rollout-clear-cutoff.jsonl");
        write_usage_rollout(
            &path,
            "clear-cutoff-session",
            &[
                ("2026-07-20T00:01:00Z", 100, 100),
                ("2026-07-20T00:03:00Z", 150, 50),
            ],
        );
        let database = Database::open_in_memory();
        let cutoff = chrono::DateTime::parse_from_rfc3339("2026-07-20T00:02:00Z")
            .unwrap()
            .timestamp_millis();
        database
            .clear_agent_usage_history_at(Some(CODEX_AGENT_ID), cutoff)
            .unwrap();

        let after_clear = sync_codex_usage_files(&database, vec![path.clone()]).unwrap();
        let repeated = sync_codex_usage_files(&database, vec![path.clone()]).unwrap();

        assert_eq!(after_clear.total_tokens(), 50);
        assert_eq!(after_clear.total_messages(), 1);
        assert_eq!(repeated.total_tokens(), 50);
        assert_eq!(repeated.total_messages(), 1);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn rebuild_keeps_the_manual_clear_cutoff() {
        let database = Database::open_in_memory();
        database
            .clear_agent_usage_history_at(Some(CODEX_AGENT_ID), 123_456)
            .unwrap();

        database
            .rebuild_agent_usage_history(Some(CODEX_AGENT_ID))
            .unwrap();

        let control = database.load_agent_usage_control(CODEX_AGENT_ID).unwrap();
        assert_eq!(control.cleared_at_ms, Some(123_456));
    }

    #[test]
    fn regression_warning_reports_session_count_once_and_clears_on_next_sync() {
        let directory = test_directory("regression-warning");
        let path = directory
            .join("sessions")
            .join("rollout-regression-warning.jsonl");
        write_usage_rollout(
            &path,
            "regression-warning-session",
            &[("2026-07-20T00:01:00Z", 100, 100)],
        );
        let database = Database::open_in_memory();

        sync_codex_usage_files(&database, vec![path.clone()]).unwrap();
        assert_eq!(
            database
                .get_agent_usage_storage_status(CODEX_AGENT_ID)
                .unwrap()
                .last_error,
            None
        );

        write_usage_rollout(
            &path,
            "regression-warning-session",
            &[("2026-07-20T00:01:00Z", 40, 40)],
        );
        let retained = sync_codex_usage_files(&database, vec![path.clone()]).unwrap();
        let warned = database
            .get_agent_usage_storage_status(CODEX_AGENT_ID)
            .unwrap();

        assert_eq!(retained.total_tokens(), 100);
        assert!(retained.token_data_incomplete);
        assert_eq!(
            warned.last_error.as_deref(),
            Some("Codex 用量日志出现回退，已保留上次成功快照（共 1 个会话）")
        );

        let repeated = sync_codex_usage_files(&database, vec![path]).unwrap();
        let cleared = database
            .get_agent_usage_storage_status(CODEX_AGENT_ID)
            .unwrap();

        assert_eq!(repeated.total_tokens(), 100);
        assert_eq!(cleared.last_error, None);

        fs::remove_dir_all(directory).unwrap();
    }
}
