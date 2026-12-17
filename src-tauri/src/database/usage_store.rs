#[derive(Debug, Clone)]
pub struct AgentUsageStoredSession {
    pub session_key: String,
    pub source_fingerprint: String,
    pub parser_version: i64,
    pub snapshot_json: String,
    pub total_tokens: u64,
    pub total_messages: u64,
}

#[derive(Debug, Clone, Default)]
pub struct AgentUsageControlState {
    pub cleared_at_ms: Option<i64>,
    pub last_synced_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

impl Database {
    pub fn get_or_create_usage_salt(&self) -> Result<String, String> {
        let conn = self.conn.lock();
        if let Some(salt) = read_setting::<String>(&conn, "usage.installSalt")? {
            if !salt.is_empty() {
                return Ok(salt);
            }
        }

        let salt = conn
            .query_row("SELECT lower(hex(randomblob(32)))", [], |row| {
                row.get::<_, String>(0)
            })
            .map_err(|error| format!("生成用量数据匿名盐失败: {error}"))?;
        write_setting(&conn, "usage.installSalt", &salt)?;
        Ok(salt)
    }

    pub fn load_agent_usage_control(&self, agent: &str) -> Result<AgentUsageControlState, String> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT cleared_at_ms, last_synced_at_ms, last_error
             FROM agent_usage_control WHERE agent = ?1",
            [agent],
            |row| {
                Ok(AgentUsageControlState {
                    cleared_at_ms: row.get(0)?,
                    last_synced_at_ms: row.get(1)?,
                    last_error: row.get(2)?,
                })
            },
        )
        .optional()
        .map(|value| value.unwrap_or_default())
        .map_err(|error| format!("读取 {agent} 用量控制状态失败: {error}"))
    }

    pub fn load_agent_usage_sessions(
        &self,
        agent: &str,
    ) -> Result<Vec<AgentUsageStoredSession>, String> {
        let conn = self.conn.lock();
        let mut statement = conn
            .prepare(
                "SELECT session_key, source_fingerprint, parser_version, snapshot_json,
                        total_tokens, total_messages
                 FROM agent_usage_sessions
                 WHERE agent = ?1",
            )
            .map_err(|error| format!("准备读取 {agent} 用量账本失败: {error}"))?;
        let rows = statement
            .query_map([agent], |row| {
                let total_tokens = row.get::<_, i64>(4)?;
                let total_messages = row.get::<_, i64>(5)?;
                Ok(AgentUsageStoredSession {
                    session_key: row.get(0)?,
                    source_fingerprint: row.get(1)?,
                    parser_version: row.get(2)?,
                    snapshot_json: row.get(3)?,
                    total_tokens: total_tokens.max(0) as u64,
                    total_messages: total_messages.max(0) as u64,
                })
            })
            .map_err(|error| format!("读取 {agent} 用量账本失败: {error}"))?;

        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| format!("解析 {agent} 用量账本失败: {error}"))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_agent_usage_session(
        &self,
        agent: &str,
        session_key: &str,
        source_fingerprint: &str,
        parser_version: i64,
        snapshot_json: &str,
        total_tokens: u64,
        total_messages: u64,
        now_ms: i64,
    ) -> Result<(), String> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO agent_usage_sessions (
                agent, session_key, source_fingerprint, parser_version, snapshot_json,
                total_tokens, total_messages, first_seen_at_ms, last_seen_at_ms, updated_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?8)
             ON CONFLICT(agent, session_key) DO UPDATE SET
                source_fingerprint = excluded.source_fingerprint,
                parser_version = excluded.parser_version,
                snapshot_json = excluded.snapshot_json,
                total_tokens = excluded.total_tokens,
                total_messages = excluded.total_messages,
                last_seen_at_ms = excluded.last_seen_at_ms,
                updated_at_ms = excluded.updated_at_ms",
            params![
                agent,
                session_key,
                source_fingerprint,
                parser_version,
                snapshot_json,
                u64_to_sqlite_integer(total_tokens),
                u64_to_sqlite_integer(total_messages),
                now_ms,
            ],
        )
        .map_err(|error| format!("保存 {agent} 匿名用量快照失败: {error}"))?;
        Ok(())
    }

    pub fn mark_agent_usage_sync(
        &self,
        agent: &str,
        synced_at_ms: i64,
        last_error: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO agent_usage_control (agent, last_synced_at_ms, last_error)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(agent) DO UPDATE SET
                last_synced_at_ms = excluded.last_synced_at_ms,
                last_error = excluded.last_error",
            params![agent, synced_at_ms, last_error],
        )
        .map_err(|error| format!("更新 {agent} 用量同步状态失败: {error}"))?;
        Ok(())
    }
}

fn read_setting<T>(conn: &Connection, key: &str) -> Result<Option<T>, String>
where
    T: DeserializeOwned,
{
    let raw_value = conn
        .query_row(
            "SELECT value FROM app_settings WHERE key = ?1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| format!("读取设置 {key} 失败: {error}"))?;

    raw_value
        .map(|value| {
            serde_json::from_str::<T>(&value)
                .map_err(|error| format!("解析设置 {key} 失败: {error}"))
        })
        .transpose()
}

fn write_setting<T>(conn: &Connection, key: &str, value: &T) -> Result<(), String>
where
    T: Serialize,
{
    let serialized =
        serde_json::to_string(value).map_err(|error| format!("序列化设置 {key} 失败: {error}"))?;
    let now = chrono::Utc::now().timestamp_millis();

    conn.execute(
        "INSERT INTO app_settings (key, value, updated_at_ms)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET
           value = excluded.value,
           updated_at_ms = excluded.updated_at_ms",
        params![key, serialized, now],
    )
    .map_err(|error| format!("保存设置 {key} 失败: {error}"))?;

    Ok(())
}

fn u64_to_sqlite_integer(value: u64) -> i64 {
    value.min(i64::MAX as u64) as i64
}
