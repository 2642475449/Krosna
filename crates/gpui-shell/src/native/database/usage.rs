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
#[path = "../../../shared/database/schema.rs"]
mod schema;

pub(crate) struct Database {
    conn: DbMutex<Connection>,
}
#[allow(dead_code)]
mod ledger {
    use super::*;
    include!("../../../shared/database/usage_store.rs");
}
use ledger::AgentUsageStoredSession;

#[allow(dead_code)]
#[path = "providers.rs"]
mod claude_config;
use claude_config::{AgentUsageOverview, AggregatedTranscriptStats};
include!("../../../shared/commands/usage_sync.rs");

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

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ModelRange {
    Month,
    #[default]
    Week,
}

#[derive(Default, Serialize, serde::Deserialize)]
pub struct ModelStats {
    pub ranked: Vec<(String, u64)>,
    pub total: u64,
    pub start: chrono::NaiveDate,
    pub end: chrono::NaiveDate,
    // 仅保存有用量的日期和模型，索引对应当前范围的 ranked。
    pub daily: BTreeMap<chrono::NaiveDate, Vec<(usize, u64)>>,
}

impl ModelStats {
    pub fn model_activity(&self) -> Vec<(usize, Option<chrono::NaiveDate>)> {
        let mut activity = vec![(0usize, None); self.ranked.len()];
        for (&date, entries) in &self.daily {
            for &(index, count) in entries {
                if count > 0 {
                    if let Some((days, last)) = activity.get_mut(index) {
                        *days += 1;
                        *last = Some(date);
                    }
                }
            }
        }
        activity
    }
}

type DailyModels = BTreeMap<chrono::NaiveDate, Vec<(String, u64)>>;
fn daily_models(
    days: Vec<claude_config::AgentUsageDailyModelTokens>,
    end: chrono::NaiveDate,
) -> DailyModels {
    let mut daily = BTreeMap::<_, BTreeMap<String, u64>>::new();
    for day in days {
        let Ok(date) = chrono::NaiveDate::parse_from_str(&day.date, "%Y-%m-%d") else {
            continue;
        };
        if date > end {
            continue;
        }
        for (name, count) in day.tokens_by_model {
            let name = name.trim();
            if count == 0
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "" | "unknown" | "n/a" | "null" | "undefined"
                )
            {
                continue;
            }
            *daily
                .entry(date)
                .or_default()
                .entry(name.to_owned())
                .or_default() += count;
        }
    }
    daily
        .into_iter()
        .map(|(date, counts)| {
            let mut rows: Vec<_> = counts.into_iter().collect();
            rows.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            (date, rows)
        })
        .collect()
}

impl ModelStats {
    // 热力图保留每日明细，趋势图只统计近 30 天和 7 天。
    fn summarize(daily: &DailyModels, end: chrono::NaiveDate) -> [Self; 2] {
        [
            end - chrono::Duration::days(29),
            end - chrono::Duration::days(6),
        ]
        .map(|start| {
            let mut counts = BTreeMap::<String, u64>::new();
            for (_, models) in daily.range(start..=end) {
                for (name, count) in models {
                    *counts.entry(name.clone()).or_default() += count;
                }
            }
            let total = counts.values().sum();
            let mut ranked: Vec<_> = counts.into_iter().collect();
            ranked.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            let indices: BTreeMap<_, _> = ranked
                .iter()
                .enumerate()
                .map(|(i, (name, _))| (name, i))
                .collect();
            let daily = daily
                .range(start..=end)
                .map(|(&date, models)| {
                    (
                        date,
                        models
                            .iter()
                            .map(|(name, count)| (indices[name], *count))
                            .collect(),
                    )
                })
                .collect();
            Self {
                ranked,
                total,
                start,
                end,
                daily,
            }
        })
    }
}

#[derive(Default, Serialize, serde::Deserialize)]
pub struct Usage {
    pub days: BTreeMap<String, [u64; 3]>,
    pub daily_models: DailyModels,
    pub models: [ModelStats; 2],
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
pub const REFRESH_INTERVAL: std::time::Duration = std::time::Duration::from_secs(300);

pub struct UsageSource {
    db: Database,
    cache: Option<PathBuf>,
}

impl UsageSource {
    pub fn open() -> Result<Self, String> {
        let path = dirs_next::data_dir()
            .ok_or("APPDATA")?
            .join("com.krosna.desktop/krosna.db");
        let db = Database::snapshot(&path)?;
        let cache = dirs_next::cache_dir().map(|dir| dir.join("com.krosna.desktop/usage-v1.json"));
        Ok(Self { db, cache })
    }

    // 只缓存首页汇总。安装标识变化或清除历史后，旧汇总立即失效。
    fn scope(&self) -> Option<String> {
        let salt: Option<String> = self
            .db
            .conn
            .lock()
            .query_row(
                "SELECT value FROM app_settings WHERE key='usage.installSalt'",
                [],
                |row| row.get(0),
            )
            .optional()
            .ok()?;
        let cleared = self
            .db
            .load_agent_usage_control(CODEX_AGENT_ID)
            .ok()?
            .cleared_at_ms;
        Some(format!(
            "{:x}",
            Sha256::digest(format!("{salt:?}/{cleared:?}"))
        ))
    }

    pub fn cached(&self) -> Option<(Usage, std::time::Duration)> {
        let bytes = fs::read(self.cache.as_ref()?).ok()?;
        let (scope, mut usage): (String, Usage) = serde_json::from_slice(&bytes).ok()?;
        let now = chrono::Local::now();
        let saved =
            chrono::NaiveDateTime::parse_from_str(&usage.timestamp, "%Y-%m-%d %H:%M:%S").ok()?;
        if scope != self.scope()? || usage.error.is_some() {
            return None;
        }
        let age = (now.naive_local() - saved).to_std().ok()?;
        if saved.date() != now.date_naive() {
            // 跨天先展示历史，把模型趋势移到今天，避免把昨天当成今天。
            usage.models = ModelStats::summarize(&usage.daily_models, now.date_naive());
            usage.streak = 0;
            return Some((usage, age.max(REFRESH_INTERVAL)));
        }
        Some((usage, age))
    }

    pub fn preview(&self) -> Option<(Usage, std::time::Duration)> {
        self.cached().or_else(|| {
            // 初次启动可先展示旧账本，明确标注来源，后续仍执行完整同步。
            let (stats, _) = load_persisted_codex_stats(&self.db).ok()?;
            if stats.total_messages() == 0 && stats.total_tokens() == 0 {
                return None;
            }
            let mut usage = Usage::from_overview(claude_config::ledger_overview(stats));
            usage.timestamp.clear();
            Some((usage, REFRESH_INTERVAL))
        })
    }

    fn save(path: &Path, scope: &str, usage: &Usage) -> std::io::Result<()> {
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, &(scope, usage))?;
        file.persist(path)?;
        Ok(())
    }

    pub fn refresh(self) -> Usage {
        // 同步可能在内存副本中新建随机盐，因此先取原账本的标识。
        let scope = self.scope();
        let usage = Usage::from_overview(usage_overview(&self.db));
        if let (Some(path), Some(scope)) = (self.cache, scope) {
            let _ = Self::save(&path, &scope, &usage);
        }
        usage
    }
}

impl Usage {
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
        let today = chrono::Local::now().date_naive();
        out.daily_models = daily_models(data.daily_model_tokens, today);
        out.models = ModelStats::summarize(&out.daily_models, today);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_usage_respects_clear_and_date() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.json");
        let source = UsageSource {
            db: Database::snapshot(&dir.path().join("missing.db"))?,
            cache: Some(path.clone()),
        };
        assert!(source.cached().is_none());
        fs::write(&path, "broken")?;
        assert!(source.cached().is_none());
        let scope = source.scope().ok_or("missing scope")?;
        let now = chrono::Local::now();
        let mut usage = Usage {
            timestamp: (now - chrono::Duration::days(1))
                .format("%Y-%m-%d %H:%M:%S")
                .to_string(),
            scale: [12, 34, 56],
            ..Default::default()
        };
        let yesterday = now.date_naive() - chrono::Duration::days(1);
        usage.daily_models = daily_models(
            [0, 6, 29]
                .map(|age| claude_config::AgentUsageDailyModelTokens {
                    date: (yesterday - chrono::Duration::days(age)).to_string(),
                    tokens_by_model: BTreeMap::from([("model".into(), 10)]),
                })
                .into(),
            yesterday,
        );
        usage.models = ModelStats::summarize(&usage.daily_models, yesterday);
        UsageSource::save(&path, &scope, &usage)?;
        let (previous, age) = source.cached().ok_or("missing previous day")?;
        assert!(age >= REFRESH_INTERVAL);
        assert_eq!(previous.scale, usage.scale);
        assert_eq!(previous.models[0].end, now.date_naive());
        assert_eq!(previous.models[0].total, 20);
        assert_eq!(previous.models[1].total, 10);
        usage.timestamp = now.format("%Y-%m-%d %H:%M:%S").to_string();
        UsageSource::save(&path, &scope, &usage)?;
        let (cached, age) = source.cached().ok_or("missing snapshot")?;
        assert_eq!(cached.scale, usage.scale);
        assert!(age < REFRESH_INTERVAL);
        source.db.conn.lock().execute_batch(
            "INSERT INTO agent_usage_control(agent,cleared_at_ms) VALUES ('codex',123);",
        )?;
        assert!(source.cached().is_none());
        Ok(())
    }
    #[test]
    fn model_range_defaults_to_week() {
        assert!(ModelRange::default() == ModelRange::Week);
    }

    #[test]
    fn model_ranges_include_today_and_ignore_unknown_models() {
        let today = chrono::Local::now().date_naive();
        let days = [0, 6, 7, 29, 30].map(|age| claude_config::AgentUsageDailyModelTokens {
            date: (today - chrono::Duration::days(age)).to_string(),
            tokens_by_model: BTreeMap::from([
                ("a".into(), 1),
                ("b".into(), 2),
                ("Unknown".into(), 5),
            ]),
        });
        let daily = daily_models(days.into(), today);
        assert_eq!(
            daily[&(today - chrono::Duration::days(30))],
            vec![("b".into(), 2), ("a".into(), 1)]
        );
        let stats = ModelStats::summarize(&daily, today);
        for range in &stats {
            let mut sums = vec![0; range.ranked.len()];
            for &(index, count) in range.daily.values().flatten() {
                sums[index] += count;
            }
            assert_eq!(sums, range.ranked.iter().map(|x| x.1).collect::<Vec<_>>());
        }
        assert_eq!(stats[ModelRange::Month as usize].total, 12);
        assert_eq!(
            stats[ModelRange::Week as usize].ranked,
            vec![("b".into(), 4), ("a".into(), 2)]
        );
        assert_eq!(
            stats[ModelRange::Week as usize].model_activity(),
            vec![(2, Some(today)), (2, Some(today))]
        );
    }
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
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let cache = dir.path().join("usage.json");
        let scope = UsageSource::open()?.scope().ok_or("missing scope")?;
        UsageSource::save(&cache, &scope, &view).map_err(|e| e.to_string())?;
        let start = std::time::Instant::now();
        let source = UsageSource {
            cache: Some(cache),
            ..UsageSource::open()?
        };
        let (cached, _) = source.cached().ok_or("cache miss")?;
        println!("cached usage loaded in {:?}", start.elapsed());
        assert_eq!(cached.days, view.days);
        assert_eq!(cached.models[0].daily, view.models[0].daily);
        assert_eq!(cached.scale, view.scale);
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
