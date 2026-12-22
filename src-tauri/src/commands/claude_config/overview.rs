#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageOverview {
    pub last_computed_date: Option<String>,
    pub summary: AgentUsageOverviewSummary,
    pub token_breakdown: AgentUsageTokenBreakdown,
    pub heatmap: Vec<AgentUsageHeatmapDay>,
    pub daily_activity: Vec<AgentUsageDailyActivity>,
    pub daily_model_tokens: Vec<AgentUsageDailyModelTokens>,
    pub providers: Vec<AgentUsageProviderSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageProviderSummary {
    pub agent: String,
    pub label: String,
    pub capability: String,
    pub source: String,
    pub total_tokens: u64,
    pub total_sessions: u64,
    pub total_messages: u64,
    pub active_days: u32,
    pub favorite_model: Option<String>,
    pub last_error: Option<String>,
    pub estimated_tokens: u64,
    pub undated_tokens: u64,
    pub token_data_incomplete: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageOverviewSummary {
    pub total_tokens: u64,
    pub total_messages: u64,
    pub peak_daily_tokens: u64,
    pub longest_session_ms: u64,
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub total_sessions: u64,
    pub active_days: u32,
    pub total_days: u32,
    pub favorite_model: Option<String>,
    pub peak_hour: Option<u8>,
    pub estimated_tokens: u64,
    pub undated_tokens: u64,
    pub token_data_incomplete: bool,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageTokenBreakdown {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub other_tokens: u64,
    pub total_tokens: u64,
}

impl AgentUsageTokenBreakdown {
    fn recalculate_total(&mut self) {
        self.total_tokens = self.input_tokens
            + self.output_tokens
            + self.cache_read_tokens
            + self.cache_creation_tokens
            + self.reasoning_output_tokens
            + self.other_tokens;
    }

    fn add_model_usage(&mut self, usage: &ClaudeStatsModelUsage) {
        self.input_tokens += usage.input_tokens;
        self.output_tokens += usage.output_tokens;
        self.cache_read_tokens += usage.cache_read_input_tokens;
        self.cache_creation_tokens += usage.cache_creation_input_tokens;
        self.recalculate_total();
    }

    fn add_codex_usage(&mut self, usage: RawTokenUsage, total_tokens: u64) {
        let cache_read_tokens = usage.cached_input_tokens.min(usage.input_tokens);
        let cache_creation_tokens = usage
            .cache_write_input_tokens
            .min(usage.input_tokens - cache_read_tokens);
        let reasoning_output_tokens = usage.reasoning_output_tokens.min(usage.output_tokens);
        self.input_tokens += usage.input_tokens - cache_read_tokens - cache_creation_tokens;
        self.output_tokens += usage.output_tokens - reasoning_output_tokens;
        self.cache_read_tokens += cache_read_tokens;
        self.cache_creation_tokens += cache_creation_tokens;
        self.reasoning_output_tokens += reasoning_output_tokens;

        // Codex reports cached input and reasoning output as detail subsets of
        // input/output. Keep the display buckets mutually exclusive so their
        // sum remains equal to the provider total.
        let known_total = usage.input_tokens + usage.output_tokens;
        if total_tokens > known_total {
            self.other_tokens += total_tokens - known_total;
        }
        self.recalculate_total();
    }

    fn add_opencode_usage(&mut self, usage: RawTokenUsage, total_tokens: u64) {
        self.input_tokens += usage.input_tokens;
        self.output_tokens += usage.output_tokens;
        self.cache_read_tokens += usage.cached_input_tokens;
        self.cache_creation_tokens += usage.cache_write_input_tokens;
        self.reasoning_output_tokens += usage.reasoning_output_tokens;

        // OpenCode persists cache reads and reasoning as separate usage
        // categories, unlike the detail subsets reported by Codex.
        let known_total = usage.input_tokens
            + usage.output_tokens
            + usage.cached_input_tokens
            + usage.cache_write_input_tokens
            + usage.reasoning_output_tokens;
        if total_tokens > known_total {
            self.other_tokens += total_tokens - known_total;
        }
        self.recalculate_total();
    }

    fn add_total_as_other(&mut self, total_tokens: u64) {
        self.other_tokens += total_tokens;
        self.recalculate_total();
    }

    fn merge(&mut self, other: AgentUsageTokenBreakdown) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_creation_tokens += other.cache_creation_tokens;
        self.reasoning_output_tokens += other.reasoning_output_tokens;
        self.other_tokens += other.other_tokens;
        self.recalculate_total();
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageHeatmapDay {
    pub date: String,
    pub token_count: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageDailyActivity {
    pub date: String,
    pub message_count: u64,
    pub session_count: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsageDailyModelTokens {
    pub date: String,
    pub tokens_by_model: std::collections::BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatsCache {
    #[serde(default)]
    last_computed_date: Option<String>,
    #[serde(default)]
    daily_activity: Vec<ClaudeStatsDailyActivity>,
    #[serde(default)]
    daily_model_tokens: Vec<ClaudeStatsDailyModelTokens>,
    #[serde(default)]
    model_usage: BTreeMap<String, ClaudeStatsModelUsage>,
    #[serde(default)]
    total_sessions: Option<u64>,
    #[serde(default)]
    total_messages: Option<u64>,
    #[serde(default)]
    longest_session: Option<ClaudeStatsLongestSession>,
    #[serde(default)]
    first_session_date: Option<String>,
    #[serde(default)]
    last_session_date: Option<String>,
    #[serde(default)]
    hour_counts: BTreeMap<String, u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatsDailyActivity {
    date: String,
    #[serde(default)]
    message_count: Option<u64>,
    #[serde(default)]
    session_count: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatsDailyModelTokens {
    date: String,
    #[serde(default)]
    tokens_by_model: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatsModelUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

impl ClaudeStatsModelUsage {
    fn total_tokens(&self) -> u64 {
        self.input_tokens
            + self.output_tokens
            + self.cache_read_input_tokens
            + self.cache_creation_input_tokens
    }

    fn merge_max(&mut self, other: &ClaudeStatsModelUsage) {
        self.input_tokens = self.input_tokens.max(other.input_tokens);
        self.output_tokens = self.output_tokens.max(other.output_tokens);
        self.cache_read_input_tokens = self
            .cache_read_input_tokens
            .max(other.cache_read_input_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .max(other.cache_creation_input_tokens);
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeStatsLongestSession {
    duration: u64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AggregatedTranscriptStats {
    daily_activity: BTreeMap<String, AgentUsageDailyActivity>,
    daily_model_tokens: BTreeMap<String, BTreeMap<String, u64>>,
    model_usage: BTreeMap<String, ClaudeStatsModelUsage>,
    token_breakdown: AgentUsageTokenBreakdown,
    total_sessions: u64,
    total_messages: u64,
    longest_session_ms: u64,
    first_session_date: Option<String>,
    last_session_date: Option<String>,
    hour_counts: BTreeMap<String, u64>,
    #[serde(default)]
    estimated_tokens: u64,
    #[serde(default)]
    undated_tokens: u64,
    #[serde(default)]
    pub(crate) token_data_incomplete: bool,
    #[serde(default)]
    historical_active_dates: BTreeSet<String>,
}

impl AggregatedTranscriptStats {
    pub(crate) fn total_tokens(&self) -> u64 {
        compute_total_tokens(&self.model_usage)
    }

    pub(crate) fn total_messages(&self) -> u64 {
        self.total_messages
    }
}

#[derive(Debug, Clone)]
struct UsageSessionSpan {
    first_timestamp: DateTime<Utc>,
    last_timestamp: DateTime<Utc>,
}

impl UsageSessionSpan {
    fn new(timestamp: DateTime<Utc>) -> Self {
        Self {
            first_timestamp: timestamp,
            last_timestamp: timestamp,
        }
    }

    fn update(&mut self, timestamp: DateTime<Utc>) {
        if timestamp < self.first_timestamp {
            self.first_timestamp = timestamp;
        }
        if timestamp > self.last_timestamp {
            self.last_timestamp = timestamp;
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedAgentUsageEvent {
    session_id: String,
    timestamp: DateTime<Utc>,
    model: String,
    total_tokens: u64,
    token_breakdown: AgentUsageTokenBreakdown,
}

fn get_claude_stats_cache_path() -> Result<PathBuf, String> {
    Ok(
        crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?
            .join("stats-cache.json"),
    )
}

fn get_claude_projects_path() -> Result<PathBuf, String> {
    Ok(crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?.join("projects"))
}

fn load_claude_stats_cache() -> Result<Option<ClaudeStatsCache>, String> {
    let cache_path = get_claude_stats_cache_path()?;
    if !cache_path.exists() {
        return Ok(None);
    }
    let content =
        fs::read_to_string(&cache_path).map_err(|e| format!("读取 Claude 统计缓存失败: {}", e))?;
    let parsed =
        serde_json::from_str(&content).map_err(|e| format!("解析 Claude 统计缓存失败: {}", e))?;
    Ok(Some(parsed))
}

fn is_subagent_session_file(path: &Path) -> bool {
    let file_name_is_subagent = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.starts_with("agent-") && name.ends_with(".jsonl"))
        .unwrap_or(false);
    let has_subagents_component = path
        .components()
        .any(|component| component.as_os_str() == "subagents");
    file_name_is_subagent && has_subagents_component
}

fn is_top_level_session_file(projects_root: &Path, path: &Path) -> bool {
    if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
        return false;
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    parent.parent() == Some(projects_root)
}

fn collect_claude_session_files() -> Result<Vec<PathBuf>, String> {
    fn walk(dir: &Path, projects_root: &Path, output: &mut Vec<PathBuf>) -> Result<(), String> {
        for entry in
            fs::read_dir(dir).map_err(|e| format!("读取 Claude transcript 目录失败: {}", e))?
        {
            let entry = entry.map_err(|e| format!("读取 Claude transcript 条目失败: {}", e))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|e| format!("读取 Claude transcript 文件类型失败: {}", e))?;
            if file_type.is_dir() {
                walk(&path, projects_root, output)?;
                continue;
            }
            if is_top_level_session_file(projects_root, &path) || is_subagent_session_file(&path) {
                output.push(path);
            }
        }
        Ok(())
    }

    let projects_root = get_claude_projects_path()?;
    if !projects_root.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    walk(&projects_root, &projects_root, &mut files)?;
    Ok(files)
}

fn parse_timestamp_utc(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

fn local_date_string(timestamp: &DateTime<Utc>) -> String {
    timestamp
        .with_timezone(&Local)
        .format("%Y-%m-%d")
        .to_string()
}

fn local_hour_string(timestamp: &DateTime<Utc>) -> String {
    timestamp.with_timezone(&Local).hour().to_string()
}

fn today_local_date_string() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

fn update_min_string(target: &mut Option<String>, candidate: String) {
    match target {
        Some(current) if *current <= candidate => {}
        _ => *target = Some(candidate),
    }
}

fn update_max_string(target: &mut Option<String>, candidate: String) {
    match target {
        Some(current) if *current >= candidate => {}
        _ => *target = Some(candidate),
    }
}

fn merge_model_usage(
    destination: &mut BTreeMap<String, ClaudeStatsModelUsage>,
    source: BTreeMap<String, ClaudeStatsModelUsage>,
) {
    for (model, usage) in source {
        let aggregate = destination.entry(model).or_default();
        aggregate.input_tokens += usage.input_tokens;
        aggregate.output_tokens += usage.output_tokens;
        aggregate.cache_read_input_tokens += usage.cache_read_input_tokens;
        aggregate.cache_creation_input_tokens += usage.cache_creation_input_tokens;
    }
}

pub(crate) fn merge_aggregated_stats(
    destination: &mut AggregatedTranscriptStats,
    source: AggregatedTranscriptStats,
) {
    for (date, entry) in source.daily_activity {
        let aggregate =
            destination
                .daily_activity
                .entry(date.clone())
                .or_insert(AgentUsageDailyActivity {
                    date,
                    message_count: 0,
                    session_count: 0,
                });
        aggregate.message_count += entry.message_count;
        aggregate.session_count += entry.session_count;
    }

    for (date, tokens_by_model) in source.daily_model_tokens {
        let aggregate = destination.daily_model_tokens.entry(date).or_default();
        for (model, count) in tokens_by_model {
            *aggregate.entry(model).or_insert(0) += count;
        }
    }

    merge_model_usage(&mut destination.model_usage, source.model_usage);
    destination.token_breakdown.merge(source.token_breakdown);
    destination.estimated_tokens += source.estimated_tokens;
    destination.undated_tokens += source.undated_tokens;
    destination.token_data_incomplete |= source.token_data_incomplete;
    destination
        .historical_active_dates
        .extend(source.historical_active_dates);

    destination.total_sessions += source.total_sessions;
    destination.total_messages += source.total_messages;
    destination.longest_session_ms = destination
        .longest_session_ms
        .max(source.longest_session_ms);

    if let Some(first_session_date) = source.first_session_date {
        update_min_string(&mut destination.first_session_date, first_session_date);
    }
    if let Some(last_session_date) = source.last_session_date {
        update_max_string(&mut destination.last_session_date, last_session_date);
    }

    for (hour, count) in source.hour_counts {
        *destination.hour_counts.entry(hour).or_insert(0) += count;
    }
}

fn active_day_count(stats: &AggregatedTranscriptStats) -> u32 {
    stats
        .daily_activity
        .values()
        .filter(|entry| entry.message_count > 0 || entry.session_count > 0)
        .map(|entry| entry.date.clone())
        .chain(stats.historical_active_dates.iter().cloned())
        .collect::<BTreeSet<_>>()
        .len() as u32
}

fn build_provider_summary(
    agent: &str,
    label: &str,
    capability: &str,
    source: &str,
    stats: &AggregatedTranscriptStats,
    last_error: Option<String>,
) -> AgentUsageProviderSummary {
    AgentUsageProviderSummary {
        agent: agent.to_string(),
        label: label.to_string(),
        capability: if capability == "full"
            && (stats.token_data_incomplete
                || stats.undated_tokens > 0
                || stats.estimated_tokens > 0)
        {
            "partial".to_string()
        } else {
            capability.to_string()
        },
        source: source.to_string(),
        total_tokens: compute_total_tokens(&stats.model_usage),
        total_sessions: stats.total_sessions,
        total_messages: stats.total_messages,
        active_days: active_day_count(stats),
        favorite_model: compute_favorite_model(&stats.model_usage),
        last_error,
        estimated_tokens: stats.estimated_tokens,
        undated_tokens: stats.undated_tokens,
        token_data_incomplete: stats.token_data_incomplete,
    }
}

fn build_empty_provider_summary(
    agent: &str,
    label: &str,
    capability: &str,
    source: &str,
    last_error: Option<String>,
) -> AgentUsageProviderSummary {
    build_provider_summary(
        agent,
        label,
        capability,
        source,
        &AggregatedTranscriptStats::default(),
        last_error,
    )
}

fn record_generic_usage_event(
    aggregate: &mut AggregatedTranscriptStats,
    sessions: &mut BTreeMap<String, UsageSessionSpan>,
    event: ParsedAgentUsageEvent,
) {
    let local = event.timestamp.with_timezone(&Local);
    let date_key = local.date_naive().to_string();
    let activity =
        aggregate
            .daily_activity
            .entry(date_key.clone())
            .or_insert(AgentUsageDailyActivity {
                date: date_key.clone(),
                message_count: 0,
                session_count: 0,
            });
    activity.message_count += 1;
    aggregate.total_messages += 1;
    let hour_key = local.hour().to_string();
    *aggregate.hour_counts.entry(hour_key).or_insert(0) += 1;

    // Codex and OpenCode expose provider-normalized totals; keep them in the
    // aggregate total bucket so cached-input subsets are not double-counted.
    if event.total_tokens > 0 {
        aggregate
            .model_usage
            .entry(event.model.clone())
            .or_default()
            .input_tokens += event.total_tokens;
        aggregate.token_breakdown.merge(event.token_breakdown);

        let day_tokens = aggregate.daily_model_tokens.entry(date_key).or_default();
        *day_tokens.entry(event.model).or_insert(0) += event.total_tokens;
    }

    sessions
        .entry(event.session_id)
        .and_modify(|span| span.update(event.timestamp))
        .or_insert_with(|| UsageSessionSpan::new(event.timestamp));
}

fn finalize_generic_sessions(
    aggregate: &mut AggregatedTranscriptStats,
    sessions: BTreeMap<String, UsageSessionSpan>,
) {
    for span in sessions.into_values() {
        let date_key = local_date_string(&span.first_timestamp);
        let activity =
            aggregate
                .daily_activity
                .entry(date_key.clone())
                .or_insert(AgentUsageDailyActivity {
                    date: date_key.clone(),
                    message_count: 0,
                    session_count: 0,
                });
        activity.session_count += 1;

        let duration_ms = (span.last_timestamp.timestamp_millis()
            - span.first_timestamp.timestamp_millis())
        .max(0) as u64;
        aggregate.total_sessions += 1;
        aggregate.longest_session_ms = aggregate.longest_session_ms.max(duration_ms);
        update_min_string(&mut aggregate.first_session_date, date_key);
        update_max_string(
            &mut aggregate.last_session_date,
            local_date_string(&span.last_timestamp),
        );
    }
}

fn cache_to_aggregate(cache: ClaudeStatsCache) -> AggregatedTranscriptStats {
    let mut aggregate = AggregatedTranscriptStats::default();

    for entry in cache.daily_activity {
        aggregate.daily_activity.insert(
            entry.date.clone(),
            AgentUsageDailyActivity {
                date: entry.date,
                message_count: entry.message_count.unwrap_or(0),
                session_count: entry.session_count.unwrap_or(0),
            },
        );
    }

    for entry in cache.daily_model_tokens {
        aggregate
            .daily_model_tokens
            .insert(entry.date, entry.tokens_by_model);
    }

    aggregate.model_usage = cache.model_usage;
    for usage in aggregate.model_usage.values() {
        aggregate.token_breakdown.add_model_usage(usage);
    }
    aggregate.total_sessions = cache.total_sessions.unwrap_or(0);
    aggregate.total_messages = cache.total_messages.unwrap_or(0);
    aggregate.longest_session_ms = cache
        .longest_session
        .map(|entry| entry.duration)
        .unwrap_or(0);
    aggregate.first_session_date = cache.first_session_date.or_else(|| {
        aggregate
            .daily_activity
            .keys()
            .next()
            .map(std::string::ToString::to_string)
    });
    aggregate.last_session_date = cache.last_session_date.or_else(|| {
        aggregate
            .daily_activity
            .keys()
            .next_back()
            .map(std::string::ToString::to_string)
    });
    aggregate.hour_counts = cache.hour_counts;

    aggregate
}

fn is_transcript_message(entry: &Value) -> bool {
    matches!(
        entry.get("type").and_then(Value::as_str),
        Some("assistant" | "user" | "system" | "attachment")
    )
}

fn get_message_usage(entry: &Value) -> Option<(String, ClaudeStatsModelUsage)> {
    let message = entry.get("message")?;
    let usage = message.get("usage")?;
    let model = message
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.is_empty())
        .unwrap_or("unknown");

    if model == "<synthetic>" {
        return None;
    }

    Some((
        model.to_string(),
        ClaudeStatsModelUsage {
            input_tokens: usage
                .get("input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            output_tokens: usage
                .get("output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_read_input_tokens: usage
                .get("cache_read_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            cache_creation_input_tokens: usage
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
    ))
}

fn get_message_dedupe_key(entry: &Value) -> Option<String> {
    // 同一响应的流式分块与分叉副本保留 message.id；requestId 在部分记录中缺失。
    let message_id = entry.get("message")?.get("id")?.as_str()?.trim();
    (!message_id.is_empty()).then(|| format!("message:{message_id}"))
}

#[derive(Debug, Clone, Copy, Default)]
struct RawTokenUsage {
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_write_input_tokens: u64,
    output_tokens: u64,
    reasoning_output_tokens: u64,
    total_tokens: u64,
}

#[derive(Debug, Clone, Copy)]
enum TokenDeltaResolution {
    Event {
        delta: RawTokenUsage,
        next_totals: Option<RawTokenUsage>,
    },
    Baseline {
        next_totals: RawTokenUsage,
    },
}

#[derive(Debug, Clone, Default)]
struct CodexUsageParseContext {
    session_id: String,
    session_id_locked: bool,
    fork_timestamp: Option<DateTime<Utc>>,
    session_cwd: Option<String>,
    current_cwd: Option<String>,
    current_model: Option<String>,
    previous_totals: Option<RawTokenUsage>,
    total_only_baseline_pending: bool,
    seen_response_ids: BTreeSet<String>,
    last_event_is_request_record: bool,
    last_legacy_is_cumulative_only: bool,
    previous_legacy_timestamp: Option<DateTime<Utc>>,
    last_legacy_window_start: Option<DateTime<Utc>>,
    last_compaction_timestamp: Option<DateTime<Utc>>,
    last_event_provider_totals: Option<RawTokenUsage>,
}

struct CodexUsageCandidate {
    event: ParsedAgentUsageEvent,
    authoritative: bool,
    compaction: bool,
    cumulative_only: bool,
    window_start: Option<DateTime<Utc>>,
    provider_totals: Option<RawTokenUsage>,
}

fn json_u64(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(number)) => number
            .as_u64()
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .map(|value| value as u64)
            })
            .unwrap_or(0),
        Some(Value::String(value)) => value.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn json_i64(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && *value > 0.0)
                .map(|value| value as i64)
        }),
        Some(Value::String(value)) => value.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn extract_json_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn normalize_raw_token_usage(value: Option<&Value>) -> Option<RawTokenUsage> {
    let record = value?.as_object()?;
    let input_tokens = json_u64(record.get("input_tokens"));
    let cached_input_tokens = json_u64(
        record
            .get("cached_input_tokens")
            .or_else(|| record.get("cache_read_input_tokens")),
    )
    .min(input_tokens);
    let cache_write_input_tokens =
        json_u64(record.get("cache_write_input_tokens")).min(input_tokens - cached_input_tokens);
    let output_tokens = json_u64(record.get("output_tokens"));
    let reasoning_output_tokens = json_u64(record.get("reasoning_output_tokens"));
    let total_tokens = json_u64(record.get("total_tokens"));

    Some(RawTokenUsage {
        input_tokens,
        cached_input_tokens,
        cache_write_input_tokens,
        output_tokens,
        reasoning_output_tokens,
        // Cached input and reasoning output are detail fields for input/output,
        // not extra tokens to add on top of the provider total.
        total_tokens: if total_tokens > 0 {
            total_tokens
        } else {
            input_tokens + output_tokens
        },
    })
}

fn subtract_raw_token_usage(
    current: RawTokenUsage,
    previous: Option<RawTokenUsage>,
) -> RawTokenUsage {
    RawTokenUsage {
        input_tokens: current
            .input_tokens
            .saturating_sub(previous.map(|value| value.input_tokens).unwrap_or(0)),
        cached_input_tokens: current
            .cached_input_tokens
            .saturating_sub(previous.map(|value| value.cached_input_tokens).unwrap_or(0)),
        cache_write_input_tokens: current.cache_write_input_tokens.saturating_sub(
            previous
                .map(|value| value.cache_write_input_tokens)
                .unwrap_or(0),
        ),
        output_tokens: current
            .output_tokens
            .saturating_sub(previous.map(|value| value.output_tokens).unwrap_or(0)),
        reasoning_output_tokens: current.reasoning_output_tokens.saturating_sub(
            previous
                .map(|value| value.reasoning_output_tokens)
                .unwrap_or(0),
        ),
        total_tokens: current
            .total_tokens
            .saturating_sub(previous.map(|value| value.total_tokens).unwrap_or(0)),
    }
}

fn add_raw_token_usage(left: RawTokenUsage, right: RawTokenUsage) -> RawTokenUsage {
    RawTokenUsage {
        input_tokens: left.input_tokens + right.input_tokens,
        cached_input_tokens: left.cached_input_tokens + right.cached_input_tokens,
        cache_write_input_tokens: left.cache_write_input_tokens + right.cache_write_input_tokens,
        output_tokens: left.output_tokens + right.output_tokens,
        reasoning_output_tokens: left.reasoning_output_tokens + right.reasoning_output_tokens,
        total_tokens: left.total_tokens + right.total_tokens,
    }
}

fn raw_token_usage_equals(left: RawTokenUsage, right: RawTokenUsage) -> bool {
    left.input_tokens == right.input_tokens
        && left.cached_input_tokens == right.cached_input_tokens
        && left.cache_write_input_tokens == right.cache_write_input_tokens
        && left.output_tokens == right.output_tokens
        && left.reasoning_output_tokens == right.reasoning_output_tokens
}

fn raw_token_usage_is_monotonic(current: RawTokenUsage, previous: RawTokenUsage) -> bool {
    current.input_tokens >= previous.input_tokens
        && current.cached_input_tokens >= previous.cached_input_tokens
        && current.cache_write_input_tokens >= previous.cache_write_input_tokens
        && current.output_tokens >= previous.output_tokens
        && current.reasoning_output_tokens >= previous.reasoning_output_tokens
}

fn raw_token_usage_magnitude(usage: RawTokenUsage) -> u64 {
    usage.input_tokens
        + usage.cached_input_tokens
        + usage.cache_write_input_tokens
        + usage.output_tokens
        + usage.reasoning_output_tokens
}

fn looks_like_stale_regression(
    current: RawTokenUsage,
    previous: RawTokenUsage,
    last: RawTokenUsage,
) -> bool {
    let previous_total = raw_token_usage_magnitude(previous);
    let current_total = raw_token_usage_magnitude(current);
    let last_total = raw_token_usage_magnitude(last);
    if previous_total == 0 || current_total == 0 || last_total == 0 {
        return false;
    }
    current_total * 100 >= previous_total * 98 || current_total + last_total * 2 >= previous_total
}

fn resolve_usage_delta(
    total_usage: Option<RawTokenUsage>,
    last_usage: Option<RawTokenUsage>,
    previous_totals: Option<RawTokenUsage>,
) -> Option<TokenDeltaResolution> {
    match (total_usage, last_usage, previous_totals) {
        (Some(total), Some(last), Some(previous)) => {
            if raw_token_usage_equals(total, previous) {
                return None;
            }
            if !raw_token_usage_is_monotonic(total, previous)
                && looks_like_stale_regression(total, previous, last)
            {
                return None;
            }
            Some(TokenDeltaResolution::Event {
                delta: last,
                next_totals: Some(total),
            })
        }
        (Some(total), Some(last), None) => Some(TokenDeltaResolution::Event {
            delta: last,
            next_totals: Some(total),
        }),
        (Some(total), None, Some(previous)) => {
            if raw_token_usage_equals(total, previous) {
                return None;
            }
            if !raw_token_usage_is_monotonic(total, previous) {
                return Some(TokenDeltaResolution::Baseline { next_totals: total });
            }
            Some(TokenDeltaResolution::Event {
                delta: subtract_raw_token_usage(total, Some(previous)),
                next_totals: Some(total),
            })
        }
        (Some(total), None, None) => Some(TokenDeltaResolution::Event {
            delta: total,
            next_totals: Some(total),
        }),
        (None, Some(last), Some(previous)) => Some(TokenDeltaResolution::Event {
            delta: last,
            next_totals: Some(add_raw_token_usage(previous, last)),
        }),
        (None, Some(last), None) => Some(TokenDeltaResolution::Event {
            delta: last,
            next_totals: None,
        }),
        (None, None, _) => None,
    }
}

fn extract_codex_model(value: Option<&Value>) -> Option<String> {
    let record = value?.as_object()?;
    let direct = extract_json_string(record.get("model"))
        .or_else(|| extract_json_string(record.get("model_name")));
    if direct.is_some() {
        return direct;
    }

    if let Some(info) = record.get("info").and_then(Value::as_object) {
        let info_direct = extract_json_string(info.get("model"))
            .or_else(|| extract_json_string(info.get("model_name")));
        if info_direct.is_some() {
            return info_direct;
        }
        if let Some(metadata) = info.get("metadata").and_then(Value::as_object) {
            if let Some(model) = extract_json_string(metadata.get("model")) {
                return Some(model);
            }
        }
    }

    record
        .get("metadata")
        .and_then(Value::as_object)
        .and_then(|metadata| extract_json_string(metadata.get("model")))
}

fn parse_codex_usage_record(
    line: &str,
    context: &mut CodexUsageParseContext,
) -> Option<ParsedAgentUsageEvent> {
    let parsed = serde_json::from_str::<Value>(line).ok()?;
    let record_type = parsed.get("type").and_then(Value::as_str)?;
    let payload = parsed.get("payload")?;
    context.last_compaction_timestamp = None;

    if record_type == "compacted" {
        context.last_compaction_timestamp = parsed
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_utc);
        return None;
    }

    if record_type == "session_meta" {
        // 子代理日志可携带父线程的历史 meta；文件首个线程身份才是当前线程。
        if context.session_id_locked {
            return None;
        }
        if let Some(session_id) = extract_json_string(payload.get("id")) {
            context.session_id = session_id;
            context.session_id_locked = true;
        }
        if extract_json_string(payload.get("forked_from_id")).is_some() {
            context.fork_timestamp = parsed
                .get("timestamp")
                .and_then(Value::as_str)
                .and_then(parse_timestamp_utc);
            context.total_only_baseline_pending = true;
        }
        context.session_cwd = extract_json_string(payload.get("cwd"));
        if context.current_cwd.is_none() {
            context.current_cwd = context.session_cwd.clone();
        }
        return None;
    }

    if record_type == "token_usage_record" {
        let timestamp = parsed
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_utc)?;
        if context
            .fork_timestamp
            .is_some_and(|start| timestamp < start)
            || extract_json_string(payload.get("thread_id")).is_some_and(|thread_id| {
                context.session_id_locked && thread_id != context.session_id
            })
        {
            return None;
        }
        let usage = normalize_raw_token_usage(payload.get("usage"))?;
        let response_id = extract_json_string(payload.get("response_id"))?;
        if usage.total_tokens == 0 || !context.seen_response_ids.insert(response_id) {
            return None;
        }
        let mut token_breakdown = AgentUsageTokenBreakdown::default();
        token_breakdown.add_codex_usage(usage, usage.total_tokens);
        context.last_event_is_request_record = true;
        context.last_event_provider_totals =
            normalize_raw_token_usage(payload.get("thread_token_usage"));
        return Some(ParsedAgentUsageEvent {
            session_id: context.session_id.clone(),
            timestamp,
            model: extract_codex_model(Some(payload))
                .or_else(|| context.current_model.clone())
                .unwrap_or_else(|| "unknown".to_string()),
            total_tokens: usage.total_tokens,
            token_breakdown,
        });
    }

    if record_type == "turn_context" {
        context.current_cwd = extract_json_string(payload.get("cwd"))
            .or_else(|| context.current_cwd.clone())
            .or_else(|| context.session_cwd.clone());
        context.current_model =
            extract_codex_model(Some(payload)).or_else(|| context.current_model.clone());
        return None;
    }

    if record_type != "event_msg"
        || payload.get("type").and_then(Value::as_str) != Some("token_count")
    {
        return None;
    }

    let timestamp_raw = parsed.get("timestamp").and_then(Value::as_str)?;
    let timestamp = parse_timestamp_utc(timestamp_raw)?;
    let info = payload.get("info")?;
    if !info.is_object() {
        return None;
    }

    let total_usage = normalize_raw_token_usage(info.get("total_token_usage"));
    let last_usage = normalize_raw_token_usage(info.get("last_token_usage"));
    // 压缩后该旧事件的 last.total_tokens 可能只是新上下文大小，不是一次请求用量。
    if last_usage.is_some_and(|usage| {
        usage.input_tokens == 0 && usage.output_tokens == 0 && usage.total_tokens > 0
    }) {
        if total_usage.is_some() {
            context.previous_totals = total_usage;
        }
        return None;
    }
    if context.total_only_baseline_pending {
        context.total_only_baseline_pending = false;
        if total_usage.is_some() && last_usage.is_none() && context.previous_totals.is_none() {
            context.previous_totals = total_usage;
            return None;
        }
    }

    let resolved = resolve_usage_delta(total_usage, last_usage, context.previous_totals)?;
    let delta = match resolved {
        TokenDeltaResolution::Baseline { next_totals } => {
            context.previous_totals = Some(next_totals);
            return None;
        }
        TokenDeltaResolution::Event { delta, next_totals } => {
            if delta.input_tokens == 0
                && delta.cached_input_tokens == 0
                && delta.output_tokens == 0
                && delta.reasoning_output_tokens == 0
                && delta.total_tokens == 0
            {
                return None;
            }
            context.previous_totals = next_totals;
            delta
        }
    };

    let total_tokens = delta.total_tokens;
    context.last_legacy_is_cumulative_only = last_usage.is_none();
    context.last_legacy_window_start = context.previous_legacy_timestamp;
    context.previous_legacy_timestamp = Some(timestamp);
    if context
        .fork_timestamp
        .is_some_and(|start| timestamp < start)
    {
        return None;
    }
    let model = extract_codex_model(Some(payload))
        .or_else(|| context.current_model.clone())
        .unwrap_or_else(|| "unknown".to_string());
    let mut token_breakdown = AgentUsageTokenBreakdown::default();
    token_breakdown.add_codex_usage(delta, total_tokens);
    context.last_event_is_request_record = false;
    context.last_event_provider_totals = total_usage;

    Some(ParsedAgentUsageEvent {
        session_id: context.session_id.clone(),
        timestamp,
        model,
        total_tokens,
        token_breakdown,
    })
}

pub(crate) fn build_codex_usage_session_stats(
    path: &Path,
    cleared_at_ms: Option<i64>,
) -> Result<AggregatedTranscriptStats, String> {
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut sessions = BTreeMap::<String, UsageSessionSpan>::new();

    let file = fs::File::open(path).map_err(|error| format!("无法读取 Codex 用量日志: {error}"))?;
    let session_id = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut context = CodexUsageParseContext {
        session_id,
        ..CodexUsageParseContext::default()
    };

    let mut candidates = Vec::<CodexUsageCandidate>::new();
    let mut last_request_line = None;
    for (line_index, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|error| format!("读取 Codex 用量日志失败: {error}"))?;
        if let Some(event) = parse_codex_usage_record(&line, &mut context) {
            if context.last_event_is_request_record {
                last_request_line = Some(line_index);
            }
            candidates.push(CodexUsageCandidate {
                event,
                authoritative: context.last_event_is_request_record,
                compaction: false,
                cumulative_only: context.last_legacy_is_cumulative_only,
                window_start: context.last_legacy_window_start,
                provider_totals: context.last_event_provider_totals,
            });
        } else if context.last_compaction_timestamp.is_some() {
            if let Some(candidate) = candidates.last_mut().filter(|candidate| {
                candidate.authoritative && line_index.checked_sub(1) == last_request_line
            }) {
                candidate.compaction = true;
            }
        }
    }

    // 新旧记录描述同一请求时只计一次。现代线程累计包含压缩，旧累计不包含压缩；
    // 先剔除该差异再匹配请求累计状态，工具耗时不会导致同一请求被重复计数。
    let mut compaction_totals = RawTokenUsage::default();
    for candidate in &mut candidates {
        if !candidate.authoritative {
            continue;
        }
        if candidate.compaction {
            compaction_totals = add_raw_token_usage(
                compaction_totals,
                codex_raw_usage_from_event(&candidate.event),
            );
            candidate.provider_totals = None;
        } else if let Some(totals) = candidate.provider_totals {
            candidate.provider_totals =
                Some(subtract_raw_token_usage(totals, Some(compaction_totals)));
        }
    }
    // 缺累计元数据时仅覆盖同用量、完成时间相邻的一条旧记录，
    // 保留升级前的历史及混合日志中没有现代记录的请求；不能按文件一刀切。
    let mut request_records = BTreeMap::<[u64; 5], Vec<usize>>::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.authoritative {
            request_records
                .entry(codex_usage_match_key(&candidate.event))
                .or_default()
                .push(index);
        }
    }
    let first_request_timestamp = candidates
        .iter()
        .filter(|candidate| candidate.authoritative)
        .map(|candidate| candidate.event.timestamp)
        .min();
    let mut covered_legacy = BTreeSet::new();
    let mut matched_requests = BTreeSet::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.authoritative {
            continue;
        }
        let event = &candidate.event;
        let Some(matches) = request_records.get(&codex_usage_match_key(event)) else {
            continue;
        };
        let matched = matches
            .iter()
            .copied()
            .filter(|request_index| {
                !matched_requests.contains(request_index)
                    && !candidates[*request_index].compaction
                    && match (
                        candidates[*request_index].provider_totals,
                        candidate.provider_totals,
                    ) {
                        (Some(request_total), Some(legacy_total)) => {
                            codex_provider_totals_equal(request_total, legacy_total)
                        }
                        _ => {
                            (candidates[*request_index].event.timestamp - event.timestamp)
                                .num_milliseconds()
                                .unsigned_abs()
                                <= 1_000
                        }
                    }
            })
            .min_by_key(|request_index| {
                (
                    (candidates[*request_index].event.timestamp - event.timestamp)
                        .num_milliseconds()
                        .unsigned_abs(),
                    request_index.abs_diff(index),
                )
            });
        if let Some(request_index) = matched {
            if (candidate.provider_totals.is_none()
                || candidates[request_index].provider_totals.is_none())
                && !cleared_at_ms.is_some_and(|cutoff| {
                    candidates[request_index].event.timestamp.timestamp_millis() <= cutoff
                })
            {
                aggregate.token_data_incomplete = true;
            }
            matched_requests.insert(request_index);
            covered_legacy.insert(index);
        }
    }
    // 只有累计值的旧事件可能跨过多条现代请求；从该区间差分中扣除已知现代请求，
    // 压缩请求不属于旧累计值，必须保留为独立用量。
    let mut cumulative_remainders = BTreeMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if candidate.authoritative || !candidate.cumulative_only || covered_legacy.contains(&index)
        {
            continue;
        }
        let mut covered = RawTokenUsage::default();
        for (request_index, request) in candidates.iter().enumerate() {
            if !request.authoritative
                || request.compaction
                || matched_requests.contains(&request_index)
                || request.event.timestamp > candidate.event.timestamp
                || candidate
                    .window_start
                    .is_some_and(|start| request.event.timestamp <= start)
            {
                continue;
            }
            covered = add_raw_token_usage(covered, codex_raw_usage_from_event(&request.event));
            matched_requests.insert(request_index);
        }
        if covered.total_tokens > 0 {
            cumulative_remainders.insert(
                index,
                subtract_raw_token_usage(
                    codex_raw_usage_from_event(&candidate.event),
                    Some(covered),
                ),
            );
        }
    }
    for (index, candidate) in candidates.into_iter().enumerate() {
        let mut event = candidate.event;
        if covered_legacy.contains(&index)
            || cleared_at_ms.is_some_and(|cutoff| event.timestamp.timestamp_millis() <= cutoff)
        {
            continue;
        }
        // 旧 schema 没有 response_id，现代记录出现后的未匹配回退无法证明完整性。
        if !candidate.authoritative
            && first_request_timestamp.is_some_and(|start| event.timestamp >= start)
        {
            aggregate.token_data_incomplete = true;
        }
        if let Some(usage) = cumulative_remainders.remove(&index) {
            event.total_tokens = usage.total_tokens;
            event.token_breakdown = AgentUsageTokenBreakdown::default();
            event
                .token_breakdown
                .add_codex_usage(usage, usage.total_tokens);
        }
        record_generic_usage_event(&mut aggregate, &mut sessions, event);
    }
    finalize_generic_sessions(&mut aggregate, sessions);
    Ok(aggregate)
}

fn codex_raw_usage_from_event(event: &ParsedAgentUsageEvent) -> RawTokenUsage {
    let usage = event.token_breakdown;
    RawTokenUsage {
        input_tokens: usage.input_tokens + usage.cache_read_tokens + usage.cache_creation_tokens,
        cached_input_tokens: usage.cache_read_tokens,
        cache_write_input_tokens: usage.cache_creation_tokens,
        output_tokens: usage.output_tokens + usage.reasoning_output_tokens,
        reasoning_output_tokens: usage.reasoning_output_tokens,
        total_tokens: event.total_tokens,
    }
}

fn codex_usage_match_key(event: &ParsedAgentUsageEvent) -> [u64; 5] {
    let usage = codex_raw_usage_from_event(event);
    // 旧版可能没有 cache_write 细分，但输入总量相同；以现代记录保留完整分类。
    [
        usage.input_tokens,
        usage.output_tokens,
        usage.cached_input_tokens,
        usage.reasoning_output_tokens,
        usage.total_tokens,
    ]
}

fn codex_provider_totals_equal(left: RawTokenUsage, right: RawTokenUsage) -> bool {
    left.input_tokens == right.input_tokens
        && left.output_tokens == right.output_tokens
        && left.cached_input_tokens == right.cached_input_tokens
        && left.reasoning_output_tokens == right.reasoning_output_tokens
        && left.total_tokens == right.total_tokens
}

#[cfg(test)]
mod codex_usage_v2_tests {
    use super::*;
    use serde_json::json;

    fn usage(input: u64, output: u64) -> Value {
        json!({"input_tokens": input, "output_tokens": output,
            "cached_input_tokens": 0, "reasoning_output_tokens": 0,
            "total_tokens": input + output})
    }

    fn legacy(timestamp: &str, total: Value, last: Option<Value>) -> Value {
        let mut info = json!({"total_token_usage": total});
        if let Some(last) = last {
            info["last_token_usage"] = last;
        }
        json!({"timestamp": timestamp, "type": "event_msg",
            "payload": {"type": "token_count", "info": info}})
    }

    fn request(timestamp: &str, id: &str, usage: Value) -> Value {
        json!({"timestamp": timestamp, "type": "token_usage_record",
            "payload": {"response_id": id, "thread_id": "thread", "model": "codex-test",
                "usage": usage}})
    }

    fn stats(records: Vec<Value>, cutoff: Option<i64>) -> AggregatedTranscriptStats {
        let file = tempfile::NamedTempFile::new().unwrap();
        let content = records
            .into_iter()
            .map(|record| record.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(file.path(), content).unwrap();
        build_codex_usage_session_stats(file.path(), cutoff).unwrap()
    }

    #[test]
    fn codex_v2_keeps_legacy_prefix_gaps_and_compaction_without_double_counting() {
        let result = stats(
            vec![
                legacy("2026-10-29T00:00:00Z", usage(100, 0), Some(usage(100, 0))),
                request("2026-10-29T00:00:10Z", "response-normal", usage(200, 0)),
                legacy(
                    "2026-10-29T00:00:10.100Z",
                    usage(300, 0),
                    Some(usage(200, 0)),
                ),
                request("2026-10-29T00:00:20Z", "response-compact", usage(40, 10)),
                legacy(
                    "2026-10-29T00:00:20.100Z",
                    usage(300, 0),
                    Some(json!({"input_tokens": 0, "output_tokens": 0, "total_tokens": 50_000})),
                ),
                legacy("2026-10-29T00:00:30Z", usage(325, 0), Some(usage(25, 0))),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 375);
        assert_eq!(result.total_messages(), 4);
        assert_eq!(result.token_breakdown.total_tokens, 375);
        assert_eq!(result.token_breakdown.other_tokens, 0);
    }

    #[test]
    fn codex_v2_deduplicates_response_ids_but_keeps_equal_distinct_requests() {
        let result = stats(
            vec![
                request("2026-10-29T00:00:00Z", "same-id", usage(100, 20)),
                request("2026-10-29T00:00:10Z", "same-id", usage(100, 20)),
                request("2026-10-29T00:00:20Z", "different-id", usage(100, 20)),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 240);
        assert_eq!(result.total_messages(), 2);
    }

    #[test]
    fn codex_v2_matches_legacy_before_request_and_keeps_unrelated_equal_usage() {
        let result = stats(
            vec![
                legacy("2026-10-29T00:00:00Z", usage(100, 20), Some(usage(100, 20))),
                request("2026-10-29T00:00:00.100Z", "response", usage(100, 20)),
                legacy("2026-10-29T00:00:10Z", usage(200, 40), Some(usage(100, 20))),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 240);
        assert_eq!(result.total_messages(), 2);
    }

    #[test]
    fn codex_v2_cumulative_evidence_matches_delayed_tool_completion_after_compaction() {
        let mut first = request("2026-10-29T00:00:10Z", "slow-tool", usage(200, 0));
        first["payload"]["thread_token_usage"] = usage(300, 0);
        let mut compact = request("2026-10-29T00:04:00Z", "compact", usage(50, 0));
        compact["payload"]["thread_token_usage"] = usage(350, 0);
        let mut later = request("2026-10-29T00:05:00Z", "later", usage(25, 0));
        later["payload"]["thread_token_usage"] = usage(375, 0);
        let result = stats(
            vec![
                legacy("2026-10-29T00:00:00Z", usage(100, 0), Some(usage(100, 0))),
                first,
                legacy("2026-10-29T00:03:00Z", usage(300, 0), Some(usage(200, 0))),
                compact,
                json!({"type": "compacted", "timestamp": "2026-10-29T00:04:00.100Z", "payload": {}}),
                later,
                legacy("2026-10-29T00:06:00Z", usage(325, 0), Some(usage(25, 0))),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 375);
        assert_eq!(result.total_messages(), 4);
        assert!(!result.token_data_incomplete);
    }

    #[test]
    fn codex_v2_cutoff_uses_request_time_even_when_legacy_copy_crosses_cutoff() {
        let cutoff = parse_timestamp_utc("2026-10-29T00:00:10.050Z")
            .unwrap()
            .timestamp_millis();
        let result = stats(
            vec![
                request("2026-10-29T00:00:10Z", "before-clear", usage(100, 0)),
                legacy(
                    "2026-10-29T00:00:10.100Z",
                    usage(100, 0),
                    Some(usage(100, 0)),
                ),
                request("2026-10-29T00:00:20Z", "after-clear", usage(50, 0)),
                legacy(
                    "2026-10-29T00:00:20.100Z",
                    usage(150, 0),
                    Some(usage(50, 0)),
                ),
            ],
            Some(cutoff),
        );
        assert_eq!(result.total_tokens(), 50);
        assert_eq!(result.total_messages(), 1);
    }

    #[test]
    fn codex_v2_cache_writes_are_an_input_subset_and_modern_details_replace_legacy() {
        let modern_usage = json!({"input_tokens": 100, "cached_input_tokens": 60,
            "cache_write_input_tokens": 25, "output_tokens": 20,
            "reasoning_output_tokens": 5, "total_tokens": 120});
        let mut old_usage = modern_usage.clone();
        old_usage
            .as_object_mut()
            .unwrap()
            .remove("cache_write_input_tokens");
        let result = stats(
            vec![
                request("2026-10-29T00:00:00Z", "with-writes", modern_usage),
                legacy(
                    "2026-10-29T00:00:00.100Z",
                    old_usage.clone(),
                    Some(old_usage),
                ),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 120);
        assert_eq!(result.token_breakdown.input_tokens, 15);
        assert_eq!(result.token_breakdown.output_tokens, 15);
        assert_eq!(result.token_breakdown.cache_read_tokens, 60);
        assert_eq!(result.token_breakdown.cache_creation_tokens, 25);
        assert_eq!(result.token_breakdown.reasoning_output_tokens, 5);
        assert_eq!(result.token_breakdown.total_tokens, 120);
    }

    #[test]
    fn codex_v2_cumulative_only_legacy_subtracts_modern_requests_but_not_compaction() {
        let result = stats(
            vec![
                legacy("2026-10-29T00:00:00Z", usage(100, 0), None),
                request("2026-10-29T00:00:10Z", "normal", usage(200, 0)),
                request("2026-10-29T00:00:20Z", "compact", usage(50, 0)),
                json!({"type": "compacted", "timestamp": "2026-10-29T00:00:20.100Z", "payload": {}}),
                legacy("2026-10-29T00:00:30Z", usage(350, 0), None),
                legacy("2026-10-29T00:00:40Z", usage(350, 0), None),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 400);
        assert_eq!(result.total_messages(), 4);
        assert_eq!(result.token_breakdown.total_tokens, 400);
    }

    #[test]
    fn codex_v2_fork_identity_and_history_do_not_leak_from_parent_meta() {
        let result = stats(
            vec![
                json!({"type": "session_meta", "timestamp": "2026-10-29T00:00:10Z",
                "payload": {"id": "thread", "forked_from_id": "parent"}}),
                json!({"type": "session_meta", "timestamp": "2026-10-29T00:00:10Z",
                "payload": {"id": "parent"}}),
                legacy("2026-10-29T00:00:00Z", usage(100, 0), Some(usage(100, 0))),
                json!({"type": "token_usage_record", "timestamp": "2026-10-29T00:00:11Z",
                "payload": {"thread_id": "parent", "response_id": "parent-response", "usage": usage(100, 0)}}),
                request("2026-10-29T00:00:12Z", "child-response", usage(25, 0)),
                legacy(
                    "2026-10-29T00:00:12.100Z",
                    usage(125, 0),
                    Some(usage(25, 0)),
                ),
            ],
            None,
        );
        assert_eq!(result.total_tokens(), 25);
        assert_eq!(result.total_messages(), 1);
        assert_eq!(result.total_sessions, 1);
        let mut context = CodexUsageParseContext::default();
        for id in ["child", "parent"] {
            parse_codex_usage_record(
                &json!({"type": "session_meta", "payload": {"id": id}}).to_string(),
                &mut context,
            );
        }
        assert_eq!(context.session_id, "child");
    }

    #[test]
    #[ignore = "requires an explicit local rollout path; reads usage metadata only"]
    fn codex_v2_real_rollout_reconciles_compaction_usage() {
        let path = std::env::var("KROSNA_USAGE_TEST_ROLLOUT").expect("explicit rollout path");
        let result = build_codex_usage_session_stats(Path::new(&path), None).unwrap();
        assert_eq!(result.total_tokens(), 63_636_343);
        assert_eq!(result.total_messages(), 272);
        assert_eq!(result.token_breakdown.total_tokens, result.total_tokens());
        assert_eq!(result.token_breakdown.other_tokens, 0);
        assert!(!result.token_data_incomplete);
    }
}

#[derive(Debug, Clone)]
struct OpenCodeUsageRow {
    id: String,
    session_id: String,
    time_created: Option<i64>,
    time_updated: Option<i64>,
    session_model: Option<String>,
    data: String,
    is_session_total: bool,
}

fn resolve_opencode_data_home(xdg_data_home: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    // OpenCode 在 Windows 也遵循 XDG 默认目录，不使用 LocalAppData。
    xdg_data_home
        .filter(|path| !path.as_os_str().is_empty())
        .or_else(|| home.map(|home| home.join(".local").join("share")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn opencode_data_home() -> PathBuf {
    resolve_opencode_data_home(
        env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        dirs_next::home_dir(),
    )
}

fn opencode_data_dir() -> PathBuf {
    opencode_data_home().join("opencode")
}

fn collect_opencode_database_paths() -> Vec<PathBuf> {
    collect_opencode_database_paths_at(
        &opencode_data_dir(),
        env::var_os("OPENCODE_DB").map(PathBuf::from),
    )
}

fn collect_opencode_database_paths_at(
    data_dir: &Path,
    database_override: Option<PathBuf>,
) -> Vec<PathBuf> {
    if let Some(path) = database_override.filter(|path| !path.as_os_str().is_empty()) {
        if path == Path::new(":memory:") {
            return Vec::new();
        }
        let resolved = if path.is_absolute() {
            path
        } else {
            data_dir.join(path)
        };
        return resolved.exists().then_some(resolved).into_iter().collect();
    }

    let Ok(entries) = fs::read_dir(data_dir) else {
        return Vec::new();
    };
    let mut paths = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            let is_database =
                name == "opencode.db" || (name.starts_with("opencode-") && name.ends_with(".db"));
            (entry.file_type().ok()?.is_file() && is_database).then_some(path)
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn sqlite_table_exists(connection: &Connection, table: &str) -> bool {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
            [table],
            |_| Ok(()),
        )
        .is_ok()
}

fn sqlite_column_exists(connection: &Connection, table: &str, column: &str) -> bool {
    let sql = format!("PRAGMA table_info({table})");
    let Ok(mut statement) = connection.prepare(&sql) else {
        return false;
    };
    let Ok(mut rows) = statement.query([]) else {
        return false;
    };
    while let Ok(Some(row)) = rows.next() {
        let Ok(name) = row.get::<_, String>(1) else {
            continue;
        };
        if name == column {
            return true;
        }
    }
    false
}

fn sqlite_select_column(connection: &Connection, table: &str, alias: &str, column: &str) -> String {
    if sqlite_column_exists(connection, table, column) {
        format!("{alias}.{column} AS {column}")
    } else {
        format!("NULL AS {column}")
    }
}

fn opencode_session_model_select(connection: &Connection, session_table: &str) -> &'static str {
    if sqlite_column_exists(connection, session_table, "model") {
        "s.model AS session_model"
    } else {
        "NULL AS session_model"
    }
}

fn row_optional_string(row: &rusqlite::Row<'_>, column: &str) -> Option<String> {
    row.get::<_, Option<String>>(column).ok().flatten()
}

fn row_optional_i64(row: &rusqlite::Row<'_>, column: &str) -> Option<i64> {
    row.get::<_, Option<i64>>(column).ok().flatten()
}

fn row_u64(row: &rusqlite::Row<'_>, column: &str) -> u64 {
    row.get::<_, Option<i64>>(column)
        .ok()
        .flatten()
        .filter(|value| *value > 0)
        .map(|value| value as u64)
        .unwrap_or(0)
}

fn map_opencode_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OpenCodeUsageRow> {
    Ok(OpenCodeUsageRow {
        id: row_optional_string(row, "id").unwrap_or_else(|| "unknown".to_string()),
        session_id: row_optional_string(row, "session_id").unwrap_or_else(|| "unknown".to_string()),
        time_created: row_optional_i64(row, "time_created"),
        time_updated: row_optional_i64(row, "time_updated"),
        session_model: row_optional_string(row, "session_model"),
        data: row_optional_string(row, "data").unwrap_or_else(|| "{}".to_string()),
        is_session_total: false,
    })
}

fn select_opencode_session_usage_rows(
    connection: &Connection,
    session_table: &str,
) -> Result<Vec<OpenCodeUsageRow>, String> {
    let session_model_select = opencode_session_model_select(connection, session_table);
    let time_created_select = sqlite_select_column(connection, session_table, "s", "time_created");
    let time_updated_select = sqlite_select_column(connection, session_table, "s", "time_updated");
    let token_select = [
        "tokens_input",
        "tokens_output",
        "tokens_reasoning",
        "tokens_cache_read",
        "tokens_cache_write",
    ]
    .map(|column| sqlite_select_column(connection, session_table, "s", column))
    .join(", ");
    let sql = format!(
        "SELECT s.id AS id, s.id AS session_id, {time_created_select}, {time_updated_select},
                {session_model_select}, {token_select}
         FROM {session_table} s ORDER BY s.id"
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("读取 OpenCode session 统计失败: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            let input_tokens = row_u64(row, "tokens_input");
            let output_tokens = row_u64(row, "tokens_output");
            let reasoning_tokens = row_u64(row, "tokens_reasoning");
            let cache_read_tokens = row_u64(row, "tokens_cache_read");
            let cache_write_tokens = row_u64(row, "tokens_cache_write");
            Ok(OpenCodeUsageRow {
                id: row_optional_string(row, "id").unwrap_or_else(|| "unknown".to_string()),
                session_id: row_optional_string(row, "session_id")
                    .unwrap_or_else(|| "unknown".to_string()),
                time_created: row_optional_i64(row, "time_created"),
                time_updated: row_optional_i64(row, "time_updated"),
                session_model: row_optional_string(row, "session_model"),
                data: json!({
                    "tokens": {
                        "input": input_tokens,
                        "output": output_tokens,
                        "reasoning": reasoning_tokens,
                        "total": input_tokens + output_tokens + reasoning_tokens + cache_read_tokens + cache_write_tokens,
                        "cache": {
                            "read": cache_read_tokens,
                            "write": cache_write_tokens
                        }
                    }
                })
                .to_string(),
                is_session_total: true,
            })
        })
        .map_err(|error| format!("读取 OpenCode session 统计失败: {error}"))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn select_opencode_message_rows(
    connection: &Connection,
    session_table: &str,
    table: &str,
    alias: &str,
) -> Result<Vec<OpenCodeUsageRow>, String> {
    let session_model_select = opencode_session_model_select(connection, session_table);
    let time_created_select = sqlite_select_column(connection, table, alias, "time_created");
    let time_updated_select = sqlite_select_column(connection, table, alias, "time_updated");
    let assistant_predicate = if sqlite_column_exists(connection, table, "type") {
        format!("{alias}.type = 'assistant'")
    } else {
        format!("json_valid({alias}.data) AND json_extract({alias}.data, '$.role') = 'assistant'")
    };
    let fork_predicate = if sqlite_column_exists(connection, session_table, "fork_session_id")
        && sqlite_column_exists(connection, session_table, "time_created")
        && sqlite_column_exists(connection, table, "time_created")
    {
        // v2 fork 复制历史时保留原消息时间，不能再次记成新模型调用。
        format!("(s.fork_session_id IS NULL OR {alias}.time_created >= s.time_created)")
    } else {
        "1 = 1".to_string()
    };
    let order_by = if sqlite_column_exists(connection, table, "time_created") {
        format!("{alias}.time_created")
    } else {
        format!("{alias}.id")
    };
    let sql = format!(
        "SELECT {alias}.id AS id, {alias}.session_id AS session_id,
                {time_created_select}, {time_updated_select}, {alias}.data AS data, {session_model_select}
         FROM {table} {alias}
         JOIN {session_table} s ON s.id = {alias}.session_id
         WHERE {assistant_predicate} AND {fork_predicate}
         ORDER BY {order_by}, {alias}.id"
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("读取 OpenCode message 统计失败: {error}"))?;
    let rows = statement
        .query_map([], map_opencode_row)
        .map_err(|error| format!("读取 OpenCode message 统计失败: {error}"))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn select_opencode_usage_rows(connection: &Connection) -> Result<Vec<OpenCodeUsageRow>, String> {
    let mut rows = Vec::new();
    let mut claimed_sessions = BTreeSet::new();
    let has_v2 = sqlite_table_exists(connection, "session_v2");
    for session_table in ["session_v2", "session"] {
        if !sqlite_table_exists(connection, session_table) {
            continue;
        }
        let session_rows = select_opencode_session_usage_rows(connection, session_table)?;
        let current_sessions = session_rows
            .iter()
            .map(|row| row.session_id.clone())
            .collect::<BTreeSet<_>>();
        let message_tables: &[&str] = if session_table == "session_v2" {
            &["session_message"]
        } else if has_v2 {
            &["message"]
        } else {
            &["session_message", "message"]
        };
        let mut claimed_message_sessions = BTreeSet::new();
        for message_table in message_tables {
            if !sqlite_table_exists(connection, message_table) {
                continue;
            }
            let messages =
                select_opencode_message_rows(connection, session_table, message_table, "m")?
                    .into_iter()
                    .filter(|row| {
                        !claimed_sessions.contains(&row.session_id)
                            && !claimed_message_sessions.contains(&row.session_id)
                            && parse_opencode_usage_row(row.clone()).is_some()
                    })
                    .collect::<Vec<_>>();
            claimed_message_sessions.extend(messages.iter().map(|row| row.session_id.clone()));
            rows.extend(messages);
        }
        // 迁移后新旧表可能并存，同一 session 只接受新投影。
        rows.extend(
            session_rows
                .into_iter()
                .filter(|row| !claimed_sessions.contains(&row.session_id)),
        );
        claimed_sessions.extend(current_sessions);
    }
    Ok(rows)
}

fn parse_json_object(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn extract_model_label_from_object(record: &serde_json::Map<String, Value>) -> Option<String> {
    let model_id = extract_json_string(record.get("modelID"))
        .or_else(|| extract_json_string(record.get("modelId")))
        .or_else(|| extract_json_string(record.get("id")));
    let provider_id = extract_json_string(record.get("providerID"))
        .or_else(|| extract_json_string(record.get("providerId")));
    model_id.map(|model| match provider_id {
        Some(provider) => format!("{provider}/{model}"),
        None => model,
    })
}

fn extract_opencode_model(data: &Value, session_model: Option<&str>) -> Option<String> {
    let data_object = data.as_object()?;
    if let Some(model) = extract_model_label_from_object(data_object) {
        return Some(model);
    }
    if let Some(model_object) = parse_json_object(data_object.get("model")) {
        if let Some(model) = extract_model_label_from_object(model_object) {
            return Some(model);
        }
    }
    if let Some(model_raw) = data_object.get("model").and_then(Value::as_str) {
        if let Ok(parsed) = serde_json::from_str::<Value>(model_raw) {
            if let Some(model_object) = parsed.as_object() {
                if let Some(model) = extract_model_label_from_object(model_object) {
                    return Some(model);
                }
            }
        }
    }
    let session_model = session_model?.trim();
    if session_model.is_empty() {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(session_model) {
        if let Some(model_object) = parsed.as_object() {
            return extract_model_label_from_object(model_object);
        }
    }
    Some(session_model.to_string())
}

fn normalize_millis(value: Option<i64>) -> Option<i64> {
    let value = value?;
    if value <= 0 {
        return None;
    }
    Some(if value < 10_000_000_000 {
        value * 1000
    } else {
        value
    })
}

fn extract_opencode_timestamp(data: &Value, row: &OpenCodeUsageRow) -> Option<DateTime<Utc>> {
    let time_data = data.get("time").and_then(Value::as_object);
    let millis = normalize_millis(time_data.and_then(|time| json_i64(time.get("completed"))))
        .or_else(|| normalize_millis(time_data.and_then(|time| json_i64(time.get("created")))))
        .or_else(|| normalize_millis(row.time_updated))
        .or_else(|| normalize_millis(row.time_created))?;
    Utc.timestamp_millis_opt(millis).single()
}

fn parse_opencode_usage_row(row: OpenCodeUsageRow) -> Option<ParsedAgentUsageEvent> {
    let data = serde_json::from_str::<Value>(&row.data).ok()?;
    let tokens = data.get("tokens")?.as_object()?;
    let cache = tokens.get("cache").and_then(Value::as_object);
    let input_tokens = json_u64(tokens.get("input"));
    let output_tokens = json_u64(tokens.get("output"));
    let reasoning_tokens = json_u64(tokens.get("reasoning"));
    let cached_input_tokens = json_u64(cache.and_then(|cache| cache.get("read")));
    let cache_write_input_tokens = json_u64(cache.and_then(|cache| cache.get("write")));
    let explicit_total = json_u64(tokens.get("total"));
    let categorized_total = input_tokens
        + output_tokens
        + reasoning_tokens
        + cached_input_tokens
        + cache_write_input_tokens;
    let total_tokens = explicit_total.max(categorized_total);

    if row.is_session_total && total_tokens == 0 {
        return None;
    }

    // 累计记录缺日期时仍保留总量，epoch 仅作内部占位，不写入每日统计。
    let timestamp = extract_opencode_timestamp(&data, &row).or_else(|| {
        row.is_session_total
            .then(|| Utc.timestamp_millis_opt(0).single())
            .flatten()
    })?;
    let raw_usage = RawTokenUsage {
        input_tokens,
        cached_input_tokens,
        cache_write_input_tokens,
        output_tokens,
        reasoning_output_tokens: reasoning_tokens,
        total_tokens,
    };
    let mut token_breakdown = AgentUsageTokenBreakdown::default();
    token_breakdown.add_opencode_usage(raw_usage, total_tokens);

    Some(ParsedAgentUsageEvent {
        session_id: if row.session_id == "unknown" {
            row.id
        } else {
            row.session_id
        },
        timestamp,
        model: extract_opencode_model(&data, row.session_model.as_deref())
            .unwrap_or_else(|| "unknown".to_string()),
        total_tokens,
        token_breakdown,
    })
}

fn build_opencode_usage_stats_from_paths(
    paths: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut sessions = BTreeMap::<String, UsageSessionSpan>::new();
    let mut unique_rows = BTreeMap::<(bool, String, String), OpenCodeUsageRow>::new();

    for db_path in paths {
        let connection = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| {
                format!(
                    "打开 OpenCode 数据库失败 {}: {error}",
                    display_path(&db_path)
                )
            })?;
        for row in select_opencode_usage_rows(&connection)? {
            let Some(event) = parse_opencode_usage_row(row.clone()) else {
                continue;
            };
            let key = (row.is_session_total, row.session_id.clone(), row.id.clone());
            let replace = unique_rows.get(&key).is_none_or(|previous| {
                let previous_total = parse_opencode_usage_row(previous.clone())
                    .map(|event| event.total_tokens)
                    .unwrap_or(0);
                (row.time_updated.unwrap_or(0), event.total_tokens)
                    > (previous.time_updated.unwrap_or(0), previous_total)
            });
            if replace {
                unique_rows.insert(key, row);
            }
        }
    }

    let mut observed = BTreeMap::<String, AgentUsageTokenBreakdown>::new();
    for row in unique_rows.values().filter(|row| !row.is_session_total) {
        if let Some(event) = parse_opencode_usage_row(row.clone()) {
            observed
                .entry(event.session_id.clone())
                .or_default()
                .merge(event.token_breakdown.clone());
            record_generic_usage_event(&mut aggregate, &mut sessions, event);
        }
    }
    for row in unique_rows.into_values().filter(|row| row.is_session_total) {
        let Some(event) = parse_opencode_usage_row(row.clone()) else {
            continue;
        };
        let recorded = observed.get(&event.session_id).cloned().unwrap_or_default();
        let total = event.token_breakdown;
        let mut remainder = AgentUsageTokenBreakdown {
            input_tokens: total.input_tokens.saturating_sub(recorded.input_tokens),
            output_tokens: total.output_tokens.saturating_sub(recorded.output_tokens),
            cache_read_tokens: total
                .cache_read_tokens
                .saturating_sub(recorded.cache_read_tokens),
            cache_creation_tokens: total
                .cache_creation_tokens
                .saturating_sub(recorded.cache_creation_tokens),
            reasoning_output_tokens: total
                .reasoning_output_tokens
                .saturating_sub(recorded.reasoning_output_tokens),
            other_tokens: total.other_tokens.saturating_sub(recorded.other_tokens),
            total_tokens: 0,
        };
        remainder.recalculate_total();
        if remainder.total_tokens > 0 {
            // 累计剩余没有逐请求日期，不能冒充最后更新日的交互或用量。
            aggregate.undated_tokens += remainder.total_tokens;
            aggregate.token_data_incomplete = true;
            // session.model 只是当前选择，不能代表整段缺失历史实际使用的模型。
            aggregate
                .model_usage
                .entry("unknown".to_string())
                .or_default()
                .input_tokens += remainder.total_tokens;
            aggregate.token_breakdown.merge(remainder);
        }
        let first = normalize_millis(row.time_created)
            .and_then(|value| Utc.timestamp_millis_opt(value).single());
        let last = normalize_millis(row.time_updated)
            .and_then(|value| Utc.timestamp_millis_opt(value).single());
        if let Some(first) = first.or(last) {
            let span = sessions
                .entry(event.session_id)
                .or_insert_with(|| UsageSessionSpan::new(first));
            span.update(first);
            if let Some(last) = last {
                span.update(last);
            }
        }
    }
    finalize_generic_sessions(&mut aggregate, sessions);
    Ok(aggregate)
}

fn build_opencode_usage_stats() -> Result<AggregatedTranscriptStats, String> {
    build_opencode_usage_stats_from_paths(collect_opencode_database_paths())
}

fn antigravity_gemini_home() -> Option<PathBuf> {
    for variable in ["KROSNA_ANTIGRAVITY_HOME", "ANTIGRAVITY_HOME", "GEMINI_HOME"] {
        if let Some(value) = env::var_os(variable).filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(value));
        }
    }
    dirs_next::home_dir().map(|home_dir| home_dir.join(".gemini"))
}

mod provider_cache {
    include!("provider_cache.rs");
}

fn collect_antigravity_transcript_files(home: &Path) -> Vec<PathBuf> {
    let mut paths = BTreeSet::new();
    let Ok(variants) = fs::read_dir(home) else {
        return Vec::new();
    };
    for variant in variants.flatten() {
        if !variant
            .file_name()
            .to_string_lossy()
            .starts_with("antigravity")
        {
            continue;
        }
        let Ok(entries) = fs::read_dir(variant.path().join("brain")) else {
            continue;
        };
        for entry in entries.flatten() {
            let logs = entry.path().join(".system_generated").join("logs");
            let full = logs.join("transcript_full.jsonl");
            let transcript = if full.is_file() {
                full
            } else {
                logs.join("transcript.jsonl")
            };
            if let Ok(transcript) = transcript.canonicalize() {
                paths.insert(transcript);
            }
        }
    }
    paths.into_iter().collect()
}

fn estimate_antigravity_tokens(value: &str) -> u64 {
    if value.is_ascii() {
        return (value.len() as u64).div_ceil(4);
    }
    let mut cjk_characters = 0_u64;
    let mut other_characters = 0_u64;
    for character in value.chars() {
        let codepoint = character as u32;
        if (0x3400..=0x4dbf).contains(&codepoint)
            || (0x4e00..=0x9fff).contains(&codepoint)
            || (0x3040..=0x30ff).contains(&codepoint)
        {
            cjk_characters += 1;
        } else {
            other_characters += 1;
        }
    }
    cjk_characters + other_characters.div_ceil(4)
}

fn estimate_antigravity_value_tokens(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::String(value)) => estimate_antigravity_tokens(value),
        Some(Value::Null) | None => 0,
        Some(value) => serde_json::to_string(value)
            .map(|serialized| estimate_antigravity_tokens(&serialized))
            .unwrap_or(0),
    }
}

fn normalize_antigravity_model(model: &str) -> Option<String> {
    let mut normalized = model
        .trim()
        .to_ascii_lowercase()
        .split_whitespace()
        .filter(|part| {
            !matches!(
                *part,
                "thinking" | "xhigh" | "high" | "medium" | "low" | "fast"
            )
        })
        .collect::<Vec<_>>()
        .join("-");
    normalized = normalized
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '.' {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();
    while normalized.contains("--") {
        normalized = normalized.replace("--", "-");
    }
    for suffix in ["-thinking", "-xhigh", "-high", "-medium", "-low", "-fast"] {
        if let Some(value) = normalized.strip_suffix(suffix) {
            normalized = value.to_string();
        }
    }
    let normalized = normalized.trim_matches('-');
    if normalized.is_empty() {
        return None;
    }
    for marker in ["gemini", "claude", "gpt"] {
        if let Some(index) = normalized.find(marker) {
            return Some(normalized[index..].to_string());
        }
    }
    Some(format!("antigravity-{normalized}"))
}

fn extract_antigravity_model_selection(content: &str) -> Option<String> {
    static PATTERN: std::sync::OnceLock<Option<Regex>> = std::sync::OnceLock::new();
    let pattern = PATTERN
        .get_or_init(|| {
            Regex::new(
        r"(?i)changed setting `Model Selection` from .*? to ([^`\n]+?)(?:\s*\([^)]*\))?\.(?:\s+|$)",
    ).ok()
        })
        .as_ref()?;
    normalize_antigravity_model(pattern.captures(content)?.get(1)?.as_str())
}

fn antigravity_default_model(transcript_path: &Path) -> Option<String> {
    let mut variant_directory = transcript_path.to_path_buf();
    for _ in 0..5 {
        variant_directory = variant_directory.parent()?.to_path_buf();
    }
    let settings = fs::read_to_string(variant_directory.join("settings.json")).ok()?;
    let parsed = serde_json::from_str::<Value>(&settings).ok()?;
    let model = parsed.get("model")?.as_str()?;
    normalize_antigravity_model(model)
}

fn antigravity_session_id(transcript_path: &Path) -> String {
    transcript_path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("unknown")
        .to_string()
}

fn build_antigravity_usage_stats_from_files(
    transcript_files: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut sessions = BTreeMap::<String, UsageSessionSpan>::new();

    for transcript_path in transcript_files {
        let file = fs::File::open(&transcript_path).map_err(|error| {
            format!(
                "无法读取 Antigravity transcript {}: {error}",
                display_path(&transcript_path)
            )
        })?;
        let session_id = antigravity_session_id(&transcript_path);
        let mut current_model = antigravity_default_model(&transcript_path);
        let mut context_tokens = 0_u64;
        let mut previous_context_tokens = 0_u64;

        for line in BufReader::new(file).lines() {
            let line =
                line.map_err(|error| format!("读取 Antigravity transcript 失败: {error}"))?;
            let Ok(record) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let Some(record_type) = record.get("type").and_then(Value::as_str) else {
                continue;
            };
            if matches!(record_type, "USER_INPUT" | "USER_SETTINGS_CHANGE") {
                if let Some(model) = record
                    .get("content")
                    .and_then(Value::as_str)
                    .and_then(extract_antigravity_model_selection)
                {
                    current_model = Some(model);
                }
            }

            let event_context_tokens = estimate_antigravity_value_tokens(record.get("content"))
                + estimate_antigravity_value_tokens(record.get("tool_calls"));
            if record_type == "PLANNER_RESPONSE" {
                let timestamp = record
                    .get("created_at")
                    .and_then(Value::as_str)
                    .and_then(parse_timestamp_utc);
                if let Some(timestamp) = timestamp {
                    let input_tokens = context_tokens.saturating_sub(previous_context_tokens);
                    let output_tokens = event_context_tokens;
                    let reasoning_output_tokens =
                        estimate_antigravity_value_tokens(record.get("thinking"));
                    let total_tokens = input_tokens + output_tokens + reasoning_output_tokens;
                    if total_tokens > 0 {
                        // 旧 transcript 的字符估算不能恢复请求上下文和缓存用量。
                        // 保留独立估算值和真实活动，不把估算并入精确 Token 总量。
                        aggregate.estimated_tokens += total_tokens;
                        aggregate.token_data_incomplete = true;
                        record_generic_usage_event(
                            &mut aggregate,
                            &mut sessions,
                            ParsedAgentUsageEvent {
                                session_id: session_id.clone(),
                                timestamp,
                                model: current_model
                                    .clone()
                                    .unwrap_or_else(|| "antigravity-unknown".to_string()),
                                total_tokens: 0,
                                token_breakdown: AgentUsageTokenBreakdown::default(),
                            },
                        );
                    }
                    previous_context_tokens = context_tokens;
                }
            }
            context_tokens += event_context_tokens;
        }
    }

    finalize_generic_sessions(&mut aggregate, sessions);
    Ok(aggregate)
}

fn build_antigravity_usage_stats() -> Result<(AggregatedTranscriptStats, bool, bool), String> {
    let Some(home) = antigravity_gemini_home() else {
        return Ok((AggregatedTranscriptStats::default(), false, false));
    };
    let databases = provider_cache::antigravity_database_key(&home);
    let cold = !provider_cache::cache_path("antigravity").is_some_and(|p| p.is_file());
    // 首次生成时，数据库解码与旧日志枚举互不依赖。
    let (transcripts, key, scan) = std::thread::scope(|scope| {
        let scan = cold.then(|| scope.spawn(|| crate::database::antigravity::scan(&home)));
        let transcripts = collect_antigravity_transcript_files(&home);
        let mut inputs = transcripts.clone();
        let settings: BTreeSet<_> = transcripts
            .iter()
            .filter_map(|p| p.ancestors().nth(5))
            .map(|root| root.join("settings.json"))
            .collect();
        inputs.extend(settings);
        let key = databases
            .zip(provider_cache::key(&inputs, &[]))
            .map(|(a, b)| format!("{a}{b}"));
        (transcripts, key, scan.and_then(|job| job.join().ok()))
    });
    let (stats, estimated, incomplete, _) = provider_cache::load(
        "antigravity",
        key,
        || {
            aggregate_antigravity(
                scan.unwrap_or_else(|| crate::database::antigravity::scan(&home)),
                transcripts,
            )
        },
        |(_, _, _, failed)| !failed,
    )?;
    Ok((stats, estimated, incomplete))
}

#[cfg(test)]
fn build_antigravity_usage_stats_at(
    home: &Path,
) -> Result<(AggregatedTranscriptStats, bool, bool), String> {
    let transcripts = collect_antigravity_transcript_files(home);
    let (stats, estimated, incomplete, _) =
        aggregate_antigravity(crate::database::antigravity::scan(home), transcripts)?;
    Ok((stats, estimated, incomplete))
}

fn aggregate_antigravity(
    scan: crate::database::antigravity::Scan,
    transcripts: Vec<PathBuf>,
) -> Result<(AggregatedTranscriptStats, bool, bool, bool), String> {
    let mut failed = scan.read_failed;
    let mut models = BTreeMap::new();
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut sessions = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for (path, conversation) in scan.conversations {
        if conversation.events.is_empty() {
            continue;
        }
        let session_id = canonical_path_key(&path);
        covered.insert(session_id.clone());
        for event in conversation.events {
            let Some(timestamp) = DateTime::from_timestamp(event.timestamp, 0) else {
                continue;
            };
            let total_tokens = event.input + event.output + event.cache;
            record_generic_usage_event(
                &mut aggregate,
                &mut sessions,
                ParsedAgentUsageEvent {
                    session_id: session_id.clone(),
                    timestamp,
                    model: models
                        .entry(event.model.clone())
                        .or_insert_with(|| {
                            normalize_antigravity_model(&event.model).unwrap_or(event.model)
                        })
                        .clone(),
                    total_tokens,
                    token_breakdown: AgentUsageTokenBreakdown {
                        input_tokens: event.input,
                        output_tokens: event.output,
                        cache_read_tokens: event.cache,
                        total_tokens,
                        ..AgentUsageTokenBreakdown::default()
                    },
                },
            );
        }
    }
    finalize_generic_sessions(&mut aggregate, sessions);
    let mut estimated = false;
    let mut incomplete = scan.incomplete;
    for transcript in transcripts {
        let variant = transcript.ancestors().nth(5);
        let database = variant.map(|root| {
            root.join("conversations")
                .join(format!("{}.db", antigravity_session_id(&transcript)))
        });
        if database.is_some_and(|path| {
            covered.contains(&canonical_path_key(&path)) || covered.contains(&local_path_key(&path))
        }) {
            continue;
        }
        match build_antigravity_usage_stats_from_files(vec![transcript]) {
            Ok(stats) => {
                estimated |= stats.estimated_tokens > 0;
                merge_aggregated_stats(&mut aggregate, stats);
            }
            Err(_) => {
                incomplete = true;
                failed = true;
            }
        }
    }
    aggregate.token_data_incomplete |= incomplete;
    Ok((aggregate, estimated, incomplete, failed))
}

#[derive(Debug, Clone)]
struct QoderUsageRow {
    id: String,
    session_id: String,
    token_info: String,
    model_info: Option<String>,
    created_at: Option<i64>,
    has_content: bool,
}

fn qoder_database_path(env_prefix: &str, app_directory: &str) -> Option<PathBuf> {
    let database_override = format!("{env_prefix}_DB_PATH");
    if let Some(value) = env::var_os(&database_override).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(value));
    }

    let home_override = format!("{env_prefix}_HOME");
    if let Some(value) = env::var_os(&home_override).filter(|value| !value.is_empty()) {
        return Some(
            PathBuf::from(value)
                .join("SharedClientCache")
                .join("cache")
                .join("db")
                .join("local.db"),
        );
    }

    let home_dir = dirs_next::home_dir()?;
    let root = if cfg!(windows) {
        env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("AppData").join("Roaming"))
    } else if cfg!(target_os = "macos") {
        home_dir.join("Library").join("Application Support")
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".config"))
    };
    Some(
        root.join(app_directory)
            .join("SharedClientCache")
            .join("cache")
            .join("db")
            .join("local.db"),
    )
}

fn local_path_key(path: &Path) -> String {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical_path_key(&path)
}

fn canonical_path_key(path: &Path) -> String {
    let key = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        key.to_ascii_lowercase()
    } else {
        key
    }
}

fn collect_qoder_database_paths() -> Vec<PathBuf> {
    let mut paths = BTreeMap::<String, PathBuf>::new();
    // Krosna starts qoderclicn, whose desktop client stores history under
    // QoderCN. Keep Qoder too: both desktop clients may coexist and each has
    // its own independent local history.
    for (env_prefix, app_directory) in [("QODER", "Qoder"), ("QODER_CN", "QoderCN")] {
        let Some(path) = qoder_database_path(env_prefix, app_directory) else {
            continue;
        };
        if path.is_file() {
            paths.insert(local_path_key(&path), path);
        }
    }
    paths.into_values().collect()
}

fn select_qoder_usage_rows(connection: &Connection) -> Result<Vec<QoderUsageRow>, String> {
    if !sqlite_table_exists(connection, "chat_message")
        || !["id", "session_id", "role", "token_info", "gmt_create"]
            .iter()
            .all(|column| sqlite_column_exists(connection, "chat_message", column))
    {
        return Ok(Vec::new());
    }

    let model_info_select = sqlite_select_column(connection, "chat_message", "cm", "model_info");
    let content_select = sqlite_select_column(connection, "chat_message", "cm", "content");
    let sql = format!(
        "SELECT cm.id, cm.session_id, cm.token_info, {model_info_select}, cm.gmt_create, {content_select}
         FROM chat_message cm
         WHERE cm.role = 'assistant'
         ORDER BY cm.gmt_create, cm.rowid"
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(|error| format!("读取 Qoder 用量记录失败: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok(QoderUsageRow {
                id: row_optional_string(row, "id").unwrap_or_else(|| "unknown".to_string()),
                session_id: row_optional_string(row, "session_id")
                    .unwrap_or_else(|| "unknown".to_string()),
                token_info: row_optional_string(row, "token_info").unwrap_or_default(),
                model_info: row_optional_string(row, "model_info"),
                created_at: row_optional_i64(row, "gmt_create"),
                has_content: row_optional_string(row, "content").is_some_and(|value| {
                    match serde_json::from_str::<Value>(&value) {
                        Ok(content) => local_provider_stats::has_content(Some(&content)),
                        Err(_) => !value.trim().is_empty(),
                    }
                }),
            })
        })
        .map_err(|error| format!("读取 Qoder 用量记录失败: {error}"))?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn extract_qoder_model(model_info: Option<&str>) -> Option<String> {
    let parsed = serde_json::from_str::<Value>(model_info?).ok()?;
    let record = parsed.as_object()?;
    extract_json_string(record.get("model_key"))
        .or_else(|| extract_json_string(record.get("modelKey")))
}

fn qoder_model_label(model_info: Option<&str>) -> String {
    let model = extract_qoder_model(model_info).unwrap_or_else(|| "agent".to_string());
    format!("Qoder / {model}")
}

fn parse_qoder_usage_row(row: QoderUsageRow) -> Option<ParsedAgentUsageEvent> {
    let token_info = serde_json::from_str::<Value>(&row.token_info).unwrap_or(Value::Null);
    let prompt_tokens = json_u64(token_info.get("prompt_tokens"));
    let cached_input_tokens = json_u64(token_info.get("cached_tokens")).min(prompt_tokens);
    let output_tokens = json_u64(token_info.get("completion_tokens"));
    let total_tokens = prompt_tokens + output_tokens;
    if total_tokens == 0 && !row.has_content {
        return None;
    }

    let timestamp = Utc
        .timestamp_millis_opt(normalize_millis(row.created_at)?)
        .single()?;
    let raw_usage = RawTokenUsage {
        input_tokens: prompt_tokens,
        cached_input_tokens,
        output_tokens,
        reasoning_output_tokens: 0,
        total_tokens,
        ..Default::default()
    };
    let mut token_breakdown = AgentUsageTokenBreakdown::default();
    // Qoder's cached_tokens is a subset of prompt_tokens. Reuse the Codex
    // breakdown so cached input is displayed without inflating the total.
    token_breakdown.add_codex_usage(raw_usage, total_tokens);

    Some(ParsedAgentUsageEvent {
        session_id: if row.session_id == "unknown" {
            row.id
        } else {
            row.session_id
        },
        timestamp,
        // Keep the provider in the label so generic names such as `auto` do
        // not get merged with models from Codex, Claude, or other agents.
        model: qoder_model_label(row.model_info.as_deref()),
        total_tokens,
        token_breakdown,
    })
}

#[cfg(test)]
fn build_qoder_usage_stats_from_paths(
    database_paths: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    local_provider_stats::build_qoder_stats(database_paths, Vec::new())
}

fn build_qoder_usage_stats() -> Result<AggregatedTranscriptStats, String> {
    let databases = collect_qoder_database_paths();
    let files = local_provider_stats::qoder_cli_files()?;
    let key = provider_cache::key(&files, &databases);
    provider_cache::load(
        "qoder",
        key,
        || local_provider_stats::build_qoder_stats(databases, files),
        |_| true,
    )
}

fn collect_pi_session_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for project in fs::read_dir(root).map_err(|error| format!("读取 Pi 会话目录失败: {error}"))?
    {
        let project = project.map_err(|error| format!("读取 Pi 项目目录失败: {error}"))?;
        if !project
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            continue;
        }
        for entry in fs::read_dir(project.path())
            .map_err(|error| format!("读取 Pi 项目会话失败: {error}"))?
        {
            let entry = entry.map_err(|error| format!("读取 Pi 会话条目失败: {error}"))?;
            if entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_file()
                && entry.path().extension().and_then(|value| value.to_str()) == Some("jsonl")
            {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}

fn build_pi_usage_stats_from_files(
    session_files: Vec<PathBuf>,
) -> Result<AggregatedTranscriptStats, String> {
    local_provider_stats::build_pi_stats(session_files)
}

fn build_pi_usage_stats() -> Result<AggregatedTranscriptStats, String> {
    let root = env::var_os("PI_CODING_AGENT_SESSION_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| {
            crate::agent_paths::user_path(crate::agent_paths::AgentPath::Pi)
                .map(|root| root.join("sessions"))
        })?;
    let files = collect_pi_session_files(&root)?;
    build_pi_usage_stats_from_files(files)
}

fn build_grok_usage_stats() -> Result<AggregatedTranscriptStats, String> {
    let root = crate::agent_paths::user_path(crate::agent_paths::AgentPath::Grok)?.join("sessions");
    let files = local_provider_stats::collect_grok_usage_files(&root)?;
    local_provider_stats::build_grok_stats(files)
}

fn parse_ymd_prefix(input: &str) -> Option<(i32, u32, u32)> {
    let date = input.get(0..10)?;
    let year = date.get(0..4)?.parse::<i32>().ok()?;
    let month = date.get(5..7)?.parse::<u32>().ok()?;
    let day = date.get(8..10)?.parse::<u32>().ok()?;
    Some((year, month, day))
}

fn civil_to_days(year: i32, month: u32, day: u32) -> i64 {
    let mut year = year as i64;
    let month = month as i64;
    let day = day as i64;

    year -= if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn day_ordinal(input: &str) -> Option<i64> {
    let (year, month, day) = parse_ymd_prefix(input)?;
    Some(civil_to_days(year, month, day))
}

fn compute_streaks(activity_dates: &[String]) -> (u32, u32) {
    let mut ordinals = activity_dates
        .iter()
        .filter_map(|date| day_ordinal(date))
        .collect::<Vec<_>>();
    ordinals.sort_unstable();
    ordinals.dedup();

    if ordinals.is_empty() {
        return (0, 0);
    }

    let mut longest_streak = 1_u32;
    let mut current_run = 1_u32;
    for pair in ordinals.windows(2) {
        if pair[1] - pair[0] == 1 {
            current_run += 1;
        } else {
            longest_streak = longest_streak.max(current_run);
            current_run = 1;
        }
    }
    longest_streak = longest_streak.max(current_run);

    let Some(today_ordinal) = day_ordinal(&today_local_date_string()) else {
        return (0, longest_streak);
    };

    let mut current_streak = 0_u32;
    let mut expected = today_ordinal;
    for ordinal in ordinals.iter().rev() {
        if *ordinal == expected {
            current_streak += 1;
            expected -= 1;
        } else {
            if *ordinal < expected {
                break;
            }
        }
    }

    (current_streak, longest_streak)
}

fn compute_total_days(first_session_date: Option<&str>, last_session_date: Option<&str>) -> u32 {
    let Some(first) = first_session_date.and_then(day_ordinal) else {
        return 0;
    };
    let Some(last) = last_session_date.and_then(day_ordinal) else {
        return 0;
    };
    if last < first {
        return 0;
    }
    (last - first + 1) as u32
}

fn compute_total_tokens(usage_by_model: &BTreeMap<String, ClaudeStatsModelUsage>) -> u64 {
    usage_by_model
        .values()
        .map(ClaudeStatsModelUsage::total_tokens)
        .sum()
}

fn compute_favorite_model(
    usage_by_model: &BTreeMap<String, ClaudeStatsModelUsage>,
) -> Option<String> {
    usage_by_model
        .iter()
        .max_by_key(|(_, usage)| usage.total_tokens())
        .map(|(model, _)| model.clone())
}

fn compute_peak_hour(hour_counts: &BTreeMap<String, u64>) -> Option<u8> {
    hour_counts
        .iter()
        .filter_map(|(hour, count)| hour.parse::<u8>().ok().map(|parsed| (parsed, *count)))
        .max_by_key(|(_, count)| *count)
        .map(|(hour, _)| hour)
}

fn build_claude_usage_stats() -> Result<AggregatedTranscriptStats, String> {
    let files = collect_claude_session_files()?;
    let mut inputs = files.clone();
    inputs.push(get_claude_stats_cache_path()?);
    let (stats, _) = provider_cache::load(
        "claude",
        provider_cache::key(&inputs, &[]),
        || {
            Ok(claude_transcript_stats::reconcile_cache(
                load_claude_stats_cache()?,
                &files,
            ))
        },
        |(_, failed)| !failed,
    )?;
    Ok(stats)
}

fn build_usage_overview_from_aggregate(
    merged_stats: AggregatedTranscriptStats,
    providers: Vec<AgentUsageProviderSummary>,
) -> AgentUsageOverview {
    let peak_daily_tokens = merged_stats
        .daily_model_tokens
        .values()
        .map(|tokens_by_model| tokens_by_model.values().copied().sum())
        .max()
        .unwrap_or(0);
    let activity_dates = merged_stats
        .daily_activity
        .values()
        .filter(|entry| entry.message_count > 0 || entry.session_count > 0)
        .map(|entry| entry.date.clone())
        .chain(merged_stats.historical_active_dates.iter().cloned())
        .chain(
            merged_stats
                .daily_model_tokens
                .iter()
                .filter(|(_, models)| models.values().any(|tokens| *tokens > 0))
                .map(|(date, _)| date.clone()),
        )
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let (current_streak_days, longest_streak_days) = compute_streaks(&activity_dates);
    let effective_last_computed_date = Some(today_local_date_string());
    let total_tokens = compute_total_tokens(&merged_stats.model_usage);
    let mut token_breakdown = merged_stats.token_breakdown;
    if token_breakdown.total_tokens == 0 && total_tokens > 0 {
        token_breakdown.add_total_as_other(total_tokens);
    }
    let summary = AgentUsageOverviewSummary {
        total_tokens,
        total_messages: merged_stats.total_messages,
        peak_daily_tokens,
        longest_session_ms: merged_stats.longest_session_ms,
        current_streak_days,
        longest_streak_days,
        total_sessions: merged_stats.total_sessions,
        active_days: activity_dates.len() as u32,
        total_days: compute_total_days(
            merged_stats.first_session_date.as_deref(),
            merged_stats.last_session_date.as_deref(),
        ),
        favorite_model: compute_favorite_model(&merged_stats.model_usage),
        peak_hour: compute_peak_hour(&merged_stats.hour_counts),
        estimated_tokens: merged_stats.estimated_tokens,
        undated_tokens: merged_stats.undated_tokens,
        token_data_incomplete: merged_stats.token_data_incomplete
            || providers
                .iter()
                .any(|provider| provider.last_error.is_some()),
    };

    let daily_activity = merged_stats
        .daily_activity
        .into_values()
        .collect::<Vec<_>>();
    let daily_model_tokens = merged_stats
        .daily_model_tokens
        .into_iter()
        .map(|(date, tokens_by_model)| AgentUsageDailyModelTokens {
            date,
            tokens_by_model,
        })
        .collect::<Vec<_>>();
    // 计算每天的总 token 数（从 daily_model_tokens 汇总）
    let daily_token_totals: std::collections::HashMap<String, u64> = daily_model_tokens
        .iter()
        .map(|entry| {
            let total = entry.tokens_by_model.values().sum();
            (entry.date.clone(), total)
        })
        .collect();

    let heatmap = activity_dates
        .iter()
        .map(|date| AgentUsageHeatmapDay {
            date: date.clone(),
            token_count: daily_token_totals.get(date).copied().unwrap_or(0),
        })
        .collect::<Vec<_>>();

    AgentUsageOverview {
        last_computed_date: effective_last_computed_date,
        summary,
        token_breakdown,
        heatmap,
        daily_activity,
        daily_model_tokens,
        providers,
    }
}

fn build_claude_usage_overview() -> Result<AgentUsageOverview, String> {
    let stats = build_claude_usage_stats()?;
    let providers = vec![build_provider_summary(
        "claude",
        "Claude",
        "full",
        "~/.claude/stats-cache.json + ~/.claude/projects/**/*.jsonl",
        &stats,
        None,
    )];
    Ok(build_usage_overview_from_aggregate(stats, providers))
}

pub(crate) fn build_agent_usage_overview(
    load_codex: impl FnOnce() -> Result<AggregatedTranscriptStats, String>,
) -> AgentUsageOverview {
    // 各来源独立读取，按固定顺序合并，避免慢来源阻塞其他解析。
    let (claude_usage, codex_usage, antigravity_usage, qoder_usage, others) =
        std::thread::scope(|scope| {
            let claude = scope.spawn(build_claude_usage_stats);
            let antigravity = scope.spawn(build_antigravity_usage_stats);
            let qoder = scope.spawn(build_qoder_usage_stats);
            let others = scope.spawn(|| {
                (
                    build_opencode_usage_stats(),
                    build_pi_usage_stats(),
                    build_grok_usage_stats(),
                )
            });
            let codex = load_codex();
            (
                claude.join().unwrap_or_else(|_| Err("Claude".into())),
                codex,
                antigravity
                    .join()
                    .unwrap_or_else(|_| Err("Antigravity".into())),
                qoder.join().unwrap_or_else(|_| Err("Qoder".into())),
                others.join().unwrap_or_else(|_| {
                    (Err("OpenCode".into()), Err("Pi".into()), Err("Grok".into()))
                }),
            )
        });
    let mut aggregate = AggregatedTranscriptStats::default();
    let mut providers = Vec::new();

    match claude_usage {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "claude",
                "Claude",
                "full",
                "~/.claude/stats-cache.json + ~/.claude/projects/**/*.jsonl",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "claude",
            "Claude",
            "full",
            "~/.claude/stats-cache.json + ~/.claude/projects/**/*.jsonl",
            Some(error),
        )),
    }

    match codex_usage {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "codex",
                "Codex",
                "partial",
                "Codex homes: sessions/**/*.jsonl + archived_sessions/**/*.jsonl",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "codex",
            "Codex",
            "partial",
            "Codex homes: sessions/**/*.jsonl + archived_sessions/**/*.jsonl",
            Some(error),
        )),
    }

    match others.0 {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "opencode",
                "OpenCode",
                "partial",
                "OPENCODE_DB or local opencode/opencode*.db",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "opencode",
            "OpenCode",
            "partial",
            "OPENCODE_DB or local opencode/opencode*.db",
            Some(error),
        )),
    }

    match antigravity_usage {
        Ok((stats, estimated, incomplete)) => {
            providers.push(build_provider_summary(
                "antigravity",
                "Antigravity CLI",
                // 本地数据库仍依赖非公开格式，不能因成功解码就宣称完整覆盖。
                "partial",
                if estimated {
                    "~/.gemini/antigravity*/conversations/*.db + transcript activity (estimates excluded from exact totals)"
                } else {
                    "~/.gemini/antigravity*/conversations/*.db (generation token records)"
                },
                &stats,
                incomplete.then(|| "antigravity_usage_incomplete".to_string()),
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "antigravity",
            "Antigravity CLI",
            "partial",
            "~/.gemini/antigravity*/conversations/*.db",
            Some(error),
        )),
    }
    match qoder_usage {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "qoder",
                "Qoder CLI",
                "partial",
                "Qoder/QoderCN local.db + ~/.qoder{,-cn}/projects/**/*.jsonl (Token availability varies)",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "qoder",
            "Qoder CLI",
            "partial",
            "Qoder/QoderCN local.db + ~/.qoder{,-cn}/projects/**/*.jsonl (Token availability varies)",
            Some(error),
        )),
    }

    match others.1 {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "pi",
                "Pi",
                "partial",
                "~/.pi/agent/sessions/*/*.jsonl (deduplicated assistant, summary and usage entries)",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "pi",
            "Pi",
            "partial",
            "~/.pi/agent/sessions/*/*.jsonl (deduplicated assistant, summary and usage entries)",
            Some(error),
        )),
    }

    match others.2 {
        Ok(stats) => {
            providers.push(build_provider_summary(
                "grok",
                "Grok Build",
                "partial",
                "~/.grok/sessions/*/*/usage.json",
                &stats,
                None,
            ));
            merge_aggregated_stats(&mut aggregate, stats);
        }
        Err(error) => providers.push(build_empty_provider_summary(
            "grok",
            "Grok Build",
            "partial",
            "~/.grok/sessions/*/*/usage.json",
            Some(error),
        )),
    }

    build_usage_overview_from_aggregate(aggregate, providers)
}
