const CODEX_AGENT_ID: &str = "codex";
const CODEX_USAGE_PARSER_VERSION: i64 = 2;
static CODEX_USAGE_SYNC_LOCK: Mutex<()> = Mutex::new(());

fn lock_codex_usage_sync() -> Result<MutexGuard<'static, ()>, String> {
    CODEX_USAGE_SYNC_LOCK
        .lock()
        .map_err(|_| "Codex 用量同步锁已损坏".to_string())
}

fn anonymized_session_key(salt: &str, source_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update([0]);
    hasher.update(CODEX_AGENT_ID.as_bytes());
    hasher.update([0]);
    hasher.update(source_key.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn source_fingerprint(path: &Path) -> Result<String, String> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("读取 Codex 用量日志元数据失败: {error}"))?;
    let modified_nanos = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    Ok(format!("{}:{modified_nanos}", metadata.len()))
}

fn load_persisted_codex_stats(
    database: &Database,
) -> Result<(AggregatedTranscriptStats, Vec<String>), String> {
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut warnings = Vec::new();
    for stored in database.load_agent_usage_sessions(CODEX_AGENT_ID)? {
        match serde_json::from_str::<AggregatedTranscriptStats>(&stored.snapshot_json) {
            Ok(mut stats) => {
                // 没有源文件的匿名历史继续保留，但旧解析器可能漏掉压缩请求用量。
                stats.token_data_incomplete |= stored.parser_version < CODEX_USAGE_PARSER_VERSION;
                claude_config::merge_aggregated_stats(&mut aggregate, stats);
            }
            Err(error) => {
                aggregate.token_data_incomplete = true;
                warnings.push(format!("忽略一条损坏的 Codex 匿名用量快照: {error}"));
            }
        }
    }
    Ok((aggregate, warnings))
}

fn sync_codex_usage_history(database: &Database) -> Result<AggregatedTranscriptStats, String> {
    let _guard = lock_codex_usage_sync()?;
    sync_codex_usage_files_unlocked(database, collect_codex_session_files())
}

fn sync_codex_usage_files_unlocked(
    database: &Database,
    files: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    let salt = database.get_or_create_usage_salt()?;
    let control = database.load_agent_usage_control(CODEX_AGENT_ID)?;
    let stored_sessions = database.load_agent_usage_sessions(CODEX_AGENT_ID)?;
    let mut stored_by_key = stored_sessions
        .into_iter()
        .map(|session| (session.session_key.clone(), session))
        .collect::<BTreeMap<_, _>>();
    let mut warnings = Vec::new();
    let mut regression_count = 0u64;
    let now_ms = Utc::now().timestamp_millis();

    for path in files {
        let source_key = codex_session_file_key(&path);
        let session_key = anonymized_session_key(&salt, &source_key);
        let fingerprint = match source_fingerprint(&path) {
            Ok(value) => value,
            Err(error) => {
                warnings.push(error);
                continue;
            }
        };

        if stored_by_key.get(&session_key).is_some_and(|stored| {
            stored.parser_version == CODEX_USAGE_PARSER_VERSION
                && stored.source_fingerprint == fingerprint
        }) {
            continue;
        }

        let stats =
            match claude_config::build_codex_usage_session_stats(&path, control.cleared_at_ms) {
                Ok(value) => value,
                Err(error) => {
                    warnings.push(error);
                    continue;
                }
            };
        let total_tokens = stats.total_tokens();
        let total_messages = stats.total_messages();

        if let Some(stored) = stored_by_key
            .get(&session_key)
            .filter(|stored| {
                stored.parser_version == CODEX_USAGE_PARSER_VERSION
                    && (total_tokens < stored.total_tokens
                        || total_messages < stored.total_messages)
            })
            .cloned()
        {
            regression_count += 1;
            // 保留较大快照的同时刷新指纹，避免未变更的日志每次同步都重复告警
            database.upsert_agent_usage_session(
                CODEX_AGENT_ID,
                &session_key,
                &fingerprint,
                CODEX_USAGE_PARSER_VERSION,
                &stored.snapshot_json,
                stored.total_tokens,
                stored.total_messages,
                now_ms,
            )?;
            stored_by_key.insert(
                session_key.clone(),
                AgentUsageStoredSession {
                    source_fingerprint: fingerprint,
                    ..stored
                },
            );
            continue;
        }

        let snapshot_json = serde_json::to_string(&stats)
            .map_err(|error| format!("序列化 Codex 匿名用量快照失败: {error}"))?;
        database.upsert_agent_usage_session(
            CODEX_AGENT_ID,
            &session_key,
            &fingerprint,
            CODEX_USAGE_PARSER_VERSION,
            &snapshot_json,
            total_tokens,
            total_messages,
            now_ms,
        )?;
        stored_by_key.insert(
            session_key.clone(),
            AgentUsageStoredSession {
                session_key,
                source_fingerprint: fingerprint,
                parser_version: CODEX_USAGE_PARSER_VERSION,
                snapshot_json,
                total_tokens,
                total_messages,
            },
        );
    }

    if regression_count > 0 {
        warnings.push(format!(
            "Codex 用量日志出现回退，已保留上次成功快照（共 {regression_count} 个会话）"
        ));
    }
    let (mut aggregate, stored_warnings) = load_persisted_codex_stats(database)?;
    warnings.extend(stored_warnings);
    aggregate.token_data_incomplete |= !warnings.is_empty();
    let collapsed = collapse_duplicate_warnings(warnings);
    let warning = if collapsed.is_empty() {
        None
    } else {
        Some(collapsed.join("；"))
    };
    database.mark_agent_usage_sync(CODEX_AGENT_ID, now_ms, warning.as_deref())?;
    Ok(aggregate)
}

fn collapse_duplicate_warnings(warnings: Vec<String>) -> Vec<String> {
    let mut collapsed: Vec<(String, usize)> = Vec::new();
    for warning in warnings {
        match collapsed
            .iter_mut()
            .find(|(message, _)| *message == warning)
        {
            Some((_, count)) => *count += 1,
            None => collapsed.push((warning, 1)),
        }
    }
    collapsed
        .into_iter()
        .map(|(message, count)| {
            if count > 1 {
                format!("{message}（×{count}）")
            } else {
                message
            }
        })
        .collect()
}

fn collect_jsonl_files(root: &Path, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_jsonl_files(&path, output);
        } else if file_type.is_file()
            && path.extension().and_then(|value| value.to_str()) == Some("jsonl")
        {
            output.push(path);
        }
    }
}

fn krosna_user_data_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(value) = env::var_os("KROSNA_USER_DATA_PATH").filter(|value| !value.is_empty()) {
        paths.push(PathBuf::from(value));
    }
    if cfg!(windows) {
        if let Some(value) = env::var_os("APPDATA").filter(|value| !value.is_empty()) {
            let app_data = PathBuf::from(value);
            paths.push(app_data.join("com.krosna.desktop"));
            paths.push(app_data.join("Krosna"));
        } else if let Some(home_dir) = dirs_next::home_dir() {
            paths.push(
                home_dir
                    .join("AppData")
                    .join("Roaming")
                    .join("com.krosna.desktop"),
            );
            paths.push(home_dir.join("AppData").join("Roaming").join("Krosna"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home_dir) = dirs_next::home_dir() {
            paths.push(
                home_dir
                    .join("Library")
                    .join("Application Support")
                    .join("com.krosna.desktop"),
            );
            paths.push(
                home_dir
                    .join("Library")
                    .join("Application Support")
                    .join("Krosna"),
            );
        }
    } else if let Some(value) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        let xdg_config = PathBuf::from(value);
        paths.push(xdg_config.join("com.krosna.desktop"));
        paths.push(xdg_config.join("krosna"));
    } else if let Some(home_dir) = dirs_next::home_dir() {
        paths.push(home_dir.join(".config").join("com.krosna.desktop"));
        paths.push(home_dir.join(".config").join("krosna"));
    }
    paths
}

fn krosna_managed_codex_home_paths() -> Vec<PathBuf> {
    krosna_user_data_paths()
        .into_iter()
        .map(|path| path.join("codex-runtime-home").join("home"))
        .collect()
}

fn path_dedupe_key(path: &Path) -> String {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let key = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        key.to_ascii_lowercase()
    } else {
        key
    }
}

fn codex_session_file_key(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .map(|value| format!("session:{value}"))
        .unwrap_or_else(|| format!("path:{}", path_dedupe_key(path)))
}

fn collect_codex_session_files_from_homes(homes: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut unique_homes = Vec::new();
    let mut seen_homes = BTreeSet::new();
    for home in homes {
        if seen_homes.insert(path_dedupe_key(&home)) {
            unique_homes.push(home);
        }
    }

    let mut files = Vec::new();
    let mut seen_roots = BTreeSet::new();
    let mut seen_files = BTreeSet::new();

    // Scan every active root before archived roots. If a session temporarily
    // exists in both locations (for example during archive/unarchive), the
    // active rollout is authoritative and the session is still counted once.
    for directory_name in ["sessions", "archived_sessions"] {
        for home in &unique_homes {
            let root = home.join(directory_name);
            if !seen_roots.insert(path_dedupe_key(&root)) {
                continue;
            }

            let mut root_files = Vec::new();
            collect_jsonl_files(&root, &mut root_files);
            root_files.sort();

            for path in root_files {
                if seen_files.insert(codex_session_file_key(&path)) {
                    files.push(path);
                }
            }
        }
    }

    files
}

pub(crate) fn collect_codex_session_files() -> Vec<PathBuf> {
    let mut homes = Vec::<PathBuf>::new();
    if let Some(raw_home) = env::var_os("KROSNA_CODEX_HOME").filter(|value| !value.is_empty()) {
        homes.push(PathBuf::from(raw_home));
    }
    for home in krosna_managed_codex_home_paths() {
        homes.push(home);
    }
    if let Ok(home) = crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex) {
        homes.push(home);
    }
    // 历史用量继续包含迁移前的默认目录，活动会话和配置只使用当前目录。
    if let Some(home_dir) = dirs_next::home_dir() {
        homes.push(home_dir.join(".codex"));
    }

    collect_codex_session_files_from_homes(homes)
}

fn usage_overview(database: &Database) -> AgentUsageOverview {
    claude_config::build_agent_usage_overview(|| sync_codex_usage_history(database))
}
