use chrono::Utc;
use parking_lot::Mutex as DbMutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::UNIX_EPOCH,
};

use super::store as workspace_store;
#[path = "../../../../../src-tauri/src/database/schema.rs"]
mod schema;

pub(crate) struct Database {
    conn: DbMutex<Connection>,
}
#[allow(dead_code)]
mod ledger {
    use super::*;
    include!("../../../../../src-tauri/src/database/usage_store.rs");
}
use ledger::AgentUsageStoredSession;

#[allow(dead_code)]
#[path = "providers.rs"]
mod claude_config;
use claude_config::{AgentUsageOverview, AggregatedTranscriptStats};
include!("../../../../../src-tauri/src/commands/usage_sync.rs");

impl Database {
    fn snapshot(path: &Path) -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        schema::migrate(&conn)?;
        if path.try_exists().map_err(|e| e.to_string())? {
            // 以只读快照复用匿名账本和清除边界，刷新时仅更新内存副本。
            let uri = url::Url::from_file_path(path).map_err(|_| path.display().to_string())?;
            conn.execute("ATTACH DATABASE ?1 AS original", [format!("{uri}?mode=ro")])
                .map_err(|e| e.to_string())?;
            conn.execute_batch("BEGIN;
 INSERT INTO main.app_settings (key,value,updated_at_ms) SELECT key,value,updated_at_ms FROM original.app_settings WHERE key='usage.installSalt';
 INSERT INTO main.agent_usage_control (agent,cleared_at_ms,last_synced_at_ms,last_error) SELECT agent,cleared_at_ms,last_synced_at_ms,last_error FROM original.agent_usage_control WHERE agent='codex';
 INSERT INTO main.agent_usage_sessions (agent,session_key,source_fingerprint,parser_version,snapshot_json,total_tokens,total_messages,first_seen_at_ms,last_seen_at_ms,updated_at_ms)
 SELECT agent,session_key,source_fingerprint,parser_version,snapshot_json,total_tokens,total_messages,first_seen_at_ms,last_seen_at_ms,updated_at_ms FROM original.agent_usage_sessions WHERE agent='codex';
 COMMIT; DETACH DATABASE original;").map_err(|e|e.to_string())?;
        }
        Ok(Self {
            conn: DbMutex::new(conn),
        })
    }
}

#[derive(Default)]
pub struct Usage {
    pub days: BTreeMap<String, [u64; 3]>,
    pub models: BTreeMap<String, u64>,
    pub scale: [u64; 3],
    pub tokens: [u64; 6],
    pub timestamp: String,
    pub error: Option<String>,
    pub active: u32,
    pub streak: u32,
    pub peak: Option<u8>,
    pub providers: String,
    pub partial: String,
    pub unavailable: String,
    pub total: u64,
    pub cutoff: String,
}
impl Usage {
    pub fn load() -> Result<Self, String> {
        let path = dirs_next::data_dir()
            .ok_or("APPDATA")?
            .join("com.krosna.desktop/krosna.db");
        let db = Database::snapshot(&path)?;
        Ok(Self::from_overview(usage_overview(&db)))
    }
    fn from_overview(data: AgentUsageOverview) -> Self {
        let s = data.summary;
        let b = data.token_breakdown;
        let mut available = vec![];
        let mut partial = vec![];
        let mut unavailable = vec![];
        for p in data.providers {
            if p.capability == "unsupported"
                || (p.last_error.is_some() && p.total_tokens == 0 && p.total_sessions == 0)
            {
                unavailable.push(p.label);
                continue;
            }
            if p.capability == "partial" || p.token_data_incomplete || p.last_error.is_some() {
                partial.push(p.label.clone());
            }
            available.push(p.label);
        }
        let mut out = Self {
            scale: [s.total_sessions, s.total_messages, s.total_tokens],
            tokens: [
                b.input_tokens,
                b.output_tokens,
                b.cache_read_tokens,
                b.cache_creation_tokens,
                b.reasoning_output_tokens,
                b.other_tokens,
            ],
            total: b.input_tokens
                + b.output_tokens
                + b.cache_read_tokens
                + b.cache_creation_tokens
                + b.reasoning_output_tokens
                + b.other_tokens,
            active: s.active_days,
            streak: s.current_streak_days,
            peak: s.peak_hour,
            cutoff: data.last_computed_date.unwrap_or_default(),
            providers: available.join("、"),
            partial: partial.join("、"),
            unavailable: unavailable.join("、"),
            timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            ..Default::default()
        };
        if out.total == 0 {
            out.total = b.total_tokens;
        }
        for day in data.daily_activity {
            out.days
                .insert(day.date, [day.session_count, day.message_count, 0]);
        }
        for day in data.heatmap {
            out.days.entry(day.date).or_default()[2] = day.token_count;
        }
        for day in data.daily_model_tokens {
            for (name, count) in day.tokens_by_model {
                if count > 0
                    && !matches!(
                        name.trim().to_ascii_lowercase().as_str(),
                        "" | "unknown" | "n/a" | "null" | "undefined"
                    )
                {
                    *out.models.entry(name).or_default() += count;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_isolated_and_respects_history() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let file = dir.path().join("usage #1.db");
        let conn = Connection::open(&file).map_err(|e| e.to_string())?;
        schema::migrate(&conn)?;
        conn.execute_batch(
            "INSERT INTO agent_usage_control(agent,cleared_at_ms) VALUES ('codex',123);",
        )
        .map_err(|e| e.to_string())?;
        let original = Database {
            conn: DbMutex::new(conn),
        };
        let salt = original.get_or_create_usage_salt()?;
        let copy = Database::snapshot(&file)?;
        assert_eq!(copy.get_or_create_usage_salt()?, salt);
        assert_eq!(
            copy.load_agent_usage_control("codex")?.cleared_at_ms,
            Some(123)
        );
        copy.mark_agent_usage_sync("codex", 1000, Some("test"))?;
        let control = original.load_agent_usage_control("codex")?;
        assert!(control.last_synced_at_ms.is_none() && control.last_error.is_none());
        Ok(())
    }

    #[test]
    #[ignore = "reads local usage history"]
    fn compare_desktop_snapshot() -> Result<(), String> {
        let path = dirs_next::data_dir()
            .ok_or("APPDATA")?
            .join("com.krosna.desktop/krosna.db");
        let data = usage_overview(&Database::snapshot(&path)?);
        assert_eq!(data.providers.len(), 7);
        let view = Usage::from_overview(data.clone());
        let s = data.summary;
        let b = data.token_breakdown;
        assert_eq!(
            view.scale,
            [s.total_sessions, s.total_messages, s.total_tokens]
        );
        assert_eq!(
            view.tokens,
            [
                b.input_tokens,
                b.output_tokens,
                b.cache_read_tokens,
                b.cache_creation_tokens,
                b.reasoning_output_tokens,
                b.other_tokens
            ]
        );
        assert_eq!(view.total, b.total_tokens);
        assert_eq!(
            (view.streak, view.active, view.peak),
            (s.current_streak_days, s.active_days, s.peak_hour)
        );
        for d in data.heatmap {
            assert_eq!(view.days[&d.date][2], d.token_count);
        }
        for d in data.daily_activity {
            assert_eq!(
                &view.days[&d.date][..2],
                &[d.session_count, d.message_count]
            );
        }
        for d in data.daily_model_tokens {
            assert_eq!(
                view.days[&d.date][2],
                d.tokens_by_model.values().sum::<u64>()
            );
        }
        println!(
            "scale {:?}, tokens {:?}, days {}, providers {}, missing {}",
            view.scale, view.tokens, view.active, view.providers, view.unavailable
        );
        Ok(())
    }
}
