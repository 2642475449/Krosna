mod claude_transcript_stats;
mod local_provider_stats;

use crate::hook_ingest::HookIngestConfig;
use crate::path_utils::{display_path, normalize_input_path};
use crate::qoder_config::{qoder_user_config_root, qoder_workspace_config_root};
use chrono::{DateTime, Local, NaiveDate, TimeZone, Timelike, Utc};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tauri::State;

const CLAUDE_REQUIRED_STATUS_EVENTS: [&str; 14] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "SubagentStart",
    "SubagentStop",
    "Stop",
    "StopFailure",
    "PermissionDenied",
    "Elicitation",
    "ElicitationResult",
    "SessionEnd",
];

#[derive(Debug, Serialize)]
pub struct HookStatus {
    pub configured: bool,
    pub config_path: String,
    pub hook_command: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HookIngestClientConfig {
    pub port: u16,
    pub token: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeEffortInfo {
    pub effective_level: String,
    pub configured_level: Option<String>,
    pub source: String,
    pub config_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeMdDetail {
    pub scope: String,
    pub file_path: String,
    pub directory_path: String,
    pub exists: bool,
    pub content: String,
    pub source: String,
    pub updated_at: Option<u64>,
}

include!("claude_config/overview.rs");
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookInfo {
    pub agent: String,
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub scope: String,
    pub event: String,
    pub matcher: String,
    pub command: String,
    pub command_preview: String,
    pub timeout: Option<u64>,
    pub config_path: String,
    pub updated_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookCatalog {
    pub hooks: Vec<HookInfo>,
    pub workspace_config_path: Option<String>,
    pub user_config_path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceHookMigrationResult {
    pub removed_count: usize,
    pub catalog: HookCatalog,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookDetail {
    pub hook: HookInfo,
    pub raw_config: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredHookEntry {
    event: String,
    matcher: String,
    action_type: String,
    command: String,
    timeout: Option<u64>,
}

#[derive(Debug, Clone)]
struct HookRecord {
    info: HookInfo,
    raw_config: Value,
}

fn normalize_hook_agent(agent: &str) -> Result<&'static str, String> {
    match agent {
        "claude" => Ok("claude"),
        "codex" => Ok("codex"),
        "qoder" => Ok("qoder"),
        "antigravity" => Ok("antigravity"),
        "opencode" => Ok("opencode"),
        "pi" => Ok("pi"),
        "grok" => Ok("grok"),
        _ => Err("该智能体不支持 Hook 设置".to_string()),
    }
}

fn get_user_codex_hooks_path() -> Result<PathBuf, String> {
    Ok(crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex)?.join("hooks.json"))
}

fn get_user_qoder_settings_path() -> Result<PathBuf, String> {
    Ok(qoder_user_config_root()?.join("settings.json"))
}

fn get_user_antigravity_hooks_path() -> Result<PathBuf, String> {
    let home_dir = dirs_next::home_dir().ok_or("无法获取用户主目录")?;
    Ok(home_dir.join(".gemini").join("config").join("hooks.json"))
}

fn get_user_opencode_plugin_path() -> Result<PathBuf, String> {
    Ok(
        crate::agent_paths::user_path(crate::agent_paths::AgentPath::OpenCode)?
            .join("plugins")
            .join("krosna-status.js"),
    )
}

fn get_agent_scope_config_path(
    agent: &str,
    scope: &str,
    project_path: Option<&str>,
) -> Result<PathBuf, String> {
    let agent = normalize_hook_agent(agent)?;
    match (agent, scope) {
        ("claude", _) => get_scope_config_path(scope, project_path),
        ("codex", "user") => get_user_codex_hooks_path(),
        ("codex", "workspace") => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 Codex Hook 配置")?;
            Ok(normalize_input_path(project_path)
                .join(".codex")
                .join("hooks.json"))
        }
        ("qoder", "user") => get_user_qoder_settings_path(),
        ("qoder", "workspace") => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 Qoder Hook 配置")?;
            Ok(
                qoder_workspace_config_root(&normalize_input_path(project_path))?
                    .join("settings.json"),
            )
        }
        ("antigravity", "user") => get_user_antigravity_hooks_path(),
        ("antigravity", "workspace") => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 Antigravity Hook 配置")?;
            Ok(normalize_input_path(project_path)
                .join(".agents")
                .join("hooks.json"))
        }
        ("opencode", "user") => get_user_opencode_plugin_path(),
        ("pi", "user") => Ok(
            crate::agent_paths::user_path(crate::agent_paths::AgentPath::Pi)?
                .join("extensions")
                .join(super::agent_hooks::PI_EXTENSION_SCRIPT_NAME),
        ),
        ("pi", "workspace") => {
            let project_path = project_path.ok_or("当前未打开项目，无法读取项目级 Pi 扩展配置")?;
            Ok(normalize_input_path(project_path)
                .join(".pi")
                .join("extensions")
                .join(super::agent_hooks::PI_EXTENSION_SCRIPT_NAME))
        }
        ("opencode", "workspace") => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 OpenCode Plugin 配置")?;
            Ok(normalize_input_path(project_path)
                .join(".opencode")
                .join("plugins")
                .join("krosna-status.js"))
        }
        ("grok", "user") => Ok(
            crate::agent_paths::user_path(crate::agent_paths::AgentPath::Grok)?
                .join("hooks")
                .join("krosna-agent-status.json"),
        ),
        ("grok", "workspace") => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 Grok Build Hook 配置")?;
            Ok(normalize_input_path(project_path)
                .join(".grok")
                .join("hooks")
                .join("krosna-agent-status.json"))
        }
        _ => Err("无效的 Hook 来源".to_string()),
    }
}

fn get_user_claude_config_path() -> Result<PathBuf, String> {
    Ok(crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?.join("settings.json"))
}

pub(crate) fn get_scope_config_path(
    scope: &str,
    project_path: Option<&str>,
) -> Result<PathBuf, String> {
    match scope {
        "user" => get_user_claude_config_path(),
        "workspace" => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取项目级 Claude Hook 配置")?;
            Ok(normalize_input_path(project_path)
                .join(".claude")
                .join("settings.json"))
        }
        _ => Err("无效的 Hook 来源".to_string()),
    }
}

fn get_local_claude_config_path(project_path: &str) -> PathBuf {
    normalize_input_path(project_path)
        .join(".claude")
        .join("settings.local.json")
}

fn get_user_claude_md_path() -> Result<PathBuf, String> {
    Ok(crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?.join("CLAUDE.md"))
}

fn get_workspace_claude_md_root_path(project_path: &str) -> PathBuf {
    normalize_input_path(project_path).join("CLAUDE.md")
}

fn get_workspace_claude_md_alt_path(project_path: &str) -> PathBuf {
    normalize_input_path(project_path)
        .join(".claude")
        .join("CLAUDE.md")
}

fn get_local_claude_md_path(project_path: &str) -> PathBuf {
    normalize_input_path(project_path).join("CLAUDE.local.md")
}

fn resolve_workspace_claude_md_path(project_path: &str) -> (PathBuf, &'static str) {
    let root_path = get_workspace_claude_md_root_path(project_path);
    let alt_path = get_workspace_claude_md_alt_path(project_path);
    if root_path.exists() {
        (root_path, "workspace-root")
    } else if alt_path.exists() {
        (alt_path, "workspace-dot-claude")
    } else {
        (root_path, "workspace-root")
    }
}

fn resolve_claude_md_path(
    scope: &str,
    project_path: Option<&str>,
) -> Result<(PathBuf, String), String> {
    match scope {
        "user" => Ok((get_user_claude_md_path()?, "user".to_string())),
        "workspace" => {
            let project_path = project_path.ok_or("当前未打开项目，无法读取项目级 CLAUDE.md")?;
            let (path, source) = resolve_workspace_claude_md_path(project_path);
            Ok((path, source.to_string()))
        }
        "local" => {
            let project_path =
                project_path.ok_or("当前未打开项目，无法读取本地 CLAUDE.local.md")?;
            Ok((get_local_claude_md_path(project_path), "local".to_string()))
        }
        _ => Err("无效的 CLAUDE.md 来源".to_string()),
    }
}

pub(crate) fn read_settings(config_path: &Path) -> Result<Value, String> {
    if !config_path.exists() {
        return Ok(json!({}));
    }
    let content =
        fs::read_to_string(config_path).map_err(|e| format!("读取配置文件失败: {}", e))?;
    serde_json::from_str(&content).map_err(|e| format!("解析配置文件失败: {}", e))
}

fn normalize_effort_level(value: &str) -> Option<String> {
    let normalized = value.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "auto" | "low" | "medium" | "high" | "xhigh" | "max" | "ultracode" => Some(normalized),
        _ => None,
    }
}

fn extract_effort_level(settings: &Value) -> Option<(String, &'static str)> {
    let env_level = settings
        .get("env")
        .and_then(|env| env.get("CLAUDE_CODE_EFFORT_LEVEL"))
        .and_then(Value::as_str)
        .and_then(normalize_effort_level);
    if let Some(level) = env_level {
        return Some((level, "env"));
    }

    settings
        .get("effortLevel")
        .and_then(Value::as_str)
        .and_then(normalize_effort_level)
        .map(|level| (level, "settings"))
}

fn resolve_effort_from_settings(
    config_path: &Path,
    source_prefix: &str,
) -> Result<Option<ClaudeEffortInfo>, String> {
    let settings = read_settings(config_path)?;
    let Some((level, source_kind)) = extract_effort_level(&settings) else {
        return Ok(None);
    };

    Ok(Some(ClaudeEffortInfo {
        effective_level: level.clone(),
        configured_level: Some(level),
        source: format!("{}-{}", source_prefix, source_kind),
        config_path: Some(display_path(config_path)),
    }))
}

fn resolve_claude_effort(project_path: Option<&str>) -> Result<ClaudeEffortInfo, String> {
    if let Some(level) = std::env::var("CLAUDE_CODE_EFFORT_LEVEL")
        .ok()
        .and_then(|value| normalize_effort_level(&value))
    {
        return Ok(ClaudeEffortInfo {
            effective_level: level.clone(),
            configured_level: Some(level),
            source: "process-env".to_string(),
            config_path: None,
        });
    }

    if let Some(project_path) = project_path {
        let local_path = get_local_claude_config_path(project_path);
        if let Some(info) = resolve_effort_from_settings(&local_path, "local")? {
            return Ok(info);
        }

        let workspace_path = get_scope_config_path("workspace", Some(project_path))?;
        if let Some(info) = resolve_effort_from_settings(&workspace_path, "workspace")? {
            return Ok(info);
        }
    }

    let user_path = get_user_claude_config_path()?;
    if let Some(info) = resolve_effort_from_settings(&user_path, "user")? {
        return Ok(info);
    }

    Ok(ClaudeEffortInfo {
        effective_level: "auto".to_string(),
        configured_level: None,
        source: "default".to_string(),
        config_path: None,
    })
}

fn set_effort_level_in_settings(settings: &mut Value, level: &str) {
    if !settings.is_object() {
        *settings = json!({});
    }

    if let Some(map) = settings.as_object_mut() {
        map.insert("effortLevel".to_string(), Value::String(level.to_string()));
        if let Some(env) = map.get_mut("env").and_then(Value::as_object_mut) {
            env.remove("CLAUDE_CODE_EFFORT_LEVEL");
            if env.is_empty() {
                map.remove("env");
            }
        }
    }
}

fn resolve_default_effort_target(project_path: Option<&str>) -> Result<PathBuf, String> {
    match project_path {
        Some(path) => Ok(get_local_claude_config_path(path)),
        None => get_user_claude_config_path(),
    }
}

pub(crate) fn write_settings(config_path: &Path, settings: &Value) -> Result<(), String> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    let content =
        serde_json::to_string_pretty(settings).map_err(|e| format!("序列化配置失败: {}", e))?;
    fs::write(config_path, content).map_err(|e| format!("写入配置文件失败: {}", e))
}

fn remove_legacy_disabled_hooks_file(config_path: &Path) -> Result<(), String> {
    let Some(parent) = config_path.parent() else {
        return Ok(());
    };
    let disabled_path = parent.join("krosna-hooks-disabled.json");
    if disabled_path.exists() {
        fs::remove_file(&disabled_path)
            .map_err(|e| format!("清理旧版 Hook 停用备份失败: {}", e))?;
    }
    Ok(())
}

fn read_markdown_file(path: &Path) -> Result<String, String> {
    if !path.exists() {
        return Ok(String::new());
    }
    fs::read_to_string(path).map_err(|e| format!("读取 CLAUDE.md 失败: {}", e))
}

fn build_claude_md_detail(
    scope: &str,
    project_path: Option<&str>,
) -> Result<ClaudeMdDetail, String> {
    let (path, source) = resolve_claude_md_path(scope, project_path)?;
    let exists = path.exists();
    let content = read_markdown_file(&path)?;
    let directory_path = path
        .parent()
        .map(display_path)
        .unwrap_or_else(|| display_path(&path));

    Ok(ClaudeMdDetail {
        scope: scope.to_string(),
        file_path: display_path(&path),
        directory_path,
        exists,
        content,
        source,
        updated_at: if exists {
            resolve_updated_at(&path)
        } else {
            None
        },
    })
}

fn build_hook_id(scope: &str, event: &str, matcher: &str, command: &str) -> String {
    format!(
        "{}:{}:{}:{}",
        scope,
        event.to_lowercase(),
        matcher.trim(),
        command.trim()
    )
}

fn format_hook_name(event: &str, matcher: &str, position: usize) -> String {
    let event_label = match event.to_ascii_lowercase().as_str() {
        "stop" => "Stop Hook".to_string(),
        "permissionrequest" => "PermissionRequest Hook".to_string(),
        "pretooluse" => "PreToolUse Hook".to_string(),
        _ => format!("{} Hook", event),
    };

    if matcher.trim().is_empty() {
        if position <= 1 {
            event_label
        } else {
            format!("{} #{}", event_label, position)
        }
    } else {
        format!("{} · {}", event_label, matcher)
    }
}

fn command_preview(command: &str) -> String {
    let normalized = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let max_len = 92;
    if normalized.chars().count() <= max_len {
        normalized
    } else {
        format!(
            "{}...",
            normalized.chars().take(max_len).collect::<String>()
        )
    }
}

fn resolve_updated_at(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
}

fn collect_active_hook_records(
    scope: &str,
    config_path: &Path,
    settings: &Value,
) -> Vec<HookRecord> {
    collect_active_hook_records_for_agent("claude", scope, config_path, settings)
}

fn collect_active_hook_records_for_agent(
    agent: &str,
    scope: &str,
    config_path: &Path,
    settings: &Value,
) -> Vec<HookRecord> {
    let mut records = Vec::new();
    let Some(events) = settings.get("hooks").and_then(Value::as_object) else {
        return records;
    };

    let updated_at = resolve_updated_at(config_path);
    for (event, entries_value) in events {
        let Some(entries) = entries_value.as_array() else {
            continue;
        };
        for (entry_index, entry) in entries.iter().enumerate() {
            let matcher = entry
                .get("matcher")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let Some(actions) = entry.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for (action_index, action) in actions.iter().enumerate() {
                let command = action
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if command.is_empty() {
                    continue;
                }
                let timeout = action.get("timeout").and_then(Value::as_u64);
                let id = build_hook_id(scope, event, &matcher, &command);
                let name = format_hook_name(event, &matcher, entry_index + action_index + 1);
                let raw_config = json!({
                    "event": event,
                    "matcher": matcher,
                    "action": action,
                });
                records.push(HookRecord {
                    info: HookInfo {
                        agent: agent.to_string(),
                        id,
                        name,
                        enabled: true,
                        scope: scope.to_string(),
                        event: event.to_string(),
                        matcher: matcher.clone(),
                        command: command.clone(),
                        command_preview: command_preview(&command),
                        timeout,
                        config_path: display_path(config_path),
                        updated_at,
                    },
                    raw_config,
                });
            }
        }
    }

    records
}

fn collect_hook_records(scope: &str, config_path: &Path) -> Result<Vec<HookRecord>, String> {
    let settings = read_settings(config_path)?;
    let mut records = collect_active_hook_records(scope, config_path, &settings);
    records.sort_by(|a, b| a.info.name.to_lowercase().cmp(&b.info.name.to_lowercase()));
    Ok(records)
}

fn find_active_hook_position(
    settings: &Value,
    scope: &str,
    id: &str,
) -> Option<(String, usize, usize, StoredHookEntry)> {
    let events = settings.get("hooks")?.as_object()?;
    for (event, entries_value) in events {
        let entries = entries_value.as_array()?;
        for (entry_index, entry) in entries.iter().enumerate() {
            let matcher = entry
                .get("matcher")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let actions = entry.get("hooks")?.as_array()?;
            for (action_index, action) in actions.iter().enumerate() {
                let command = action
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if command.is_empty() {
                    continue;
                }
                let candidate_id = build_hook_id(scope, event, &matcher, &command);
                if candidate_id == id {
                    return Some((
                        event.clone(),
                        entry_index,
                        action_index,
                        StoredHookEntry {
                            event: event.clone(),
                            matcher,
                            action_type: action
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or("command")
                                .to_string(),
                            command,
                            timeout: action.get("timeout").and_then(Value::as_u64),
                        },
                    ));
                }
            }
        }
    }
    None
}

fn remove_active_hook(settings: &mut Value, scope: &str, id: &str) -> Result<(), String> {
    let (event_key, entry_index, action_index, _) =
        find_active_hook_position(settings, scope, id).ok_or("未找到要删除的 Hook")?;

    let hooks_obj = settings
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .ok_or("Claude 配置中不存在 hooks 节点")?;

    let remove_event = {
        let entries = hooks_obj
            .get_mut(&event_key)
            .and_then(Value::as_array_mut)
            .ok_or("Claude Hook 结构异常")?;
        let entry = entries
            .get_mut(entry_index)
            .ok_or("Claude Hook 条目不存在")?;
        let actions = entry
            .get_mut("hooks")
            .and_then(Value::as_array_mut)
            .ok_or("Claude Hook 动作结构异常")?;
        if action_index >= actions.len() {
            return Err("Claude Hook 动作索引越界".to_string());
        }
        actions.remove(action_index);
        if actions.is_empty() {
            entries.remove(entry_index);
        }
        entries.is_empty()
    };

    if remove_event {
        hooks_obj.remove(&event_key);
    }

    Ok(())
}

fn is_krosna_managed_claude_hook(action: &Value) -> bool {
    action
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| crate::brand_migration::is_managed_name(command, "krosna-hook.cjs"))
}

fn remove_krosna_managed_claude_hooks(settings: &mut Value) -> usize {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return 0;
    };

    let event_names = hooks.keys().cloned().collect::<Vec<_>>();
    let mut removed_count = 0;
    for event_name in event_names {
        let Some(entries) = hooks.get_mut(&event_name).and_then(Value::as_array_mut) else {
            continue;
        };
        entries.retain_mut(|entry| {
            let Some(actions) = entry.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let previous_len = actions.len();
            actions.retain(|action| !is_krosna_managed_claude_hook(action));
            removed_count += previous_len - actions.len();
            !actions.is_empty()
        });
        if entries.is_empty() {
            hooks.remove(&event_name);
        }
    }

    removed_count
}

fn insert_hook(settings: &mut Value, entry: &StoredHookEntry) -> Result<(), String> {
    // 修复 H-01: 原实现用 .expect() 处理用户控制的 settings.json,
    // 一旦 hooks / event_entries 是数组/字符串/null 就会 panic。
    // 改为防御性检查 + 类型重置,保证结构合法后再写入。

    // 1) 确保 settings 是 object
    if !settings.is_object() {
        *settings = json!({});
    }
    let settings_obj = settings
        .as_object_mut()
        .ok_or_else(|| "Claude 配置结构异常: settings 不是对象".to_string())?;

    // 2) 确保 settings.hooks 是 object,若不是则重置
    let hooks = settings_obj
        .entry("hooks".to_string())
        .or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks_obj = hooks
        .as_object_mut()
        .ok_or_else(|| "Claude 配置结构异常: hooks 不是对象".to_string())?;

    // 3) 确保 event_entries 是 array,若不是则重置
    let event_entries = hooks_obj
        .entry(entry.event.clone())
        .or_insert_with(|| json!([]));
    if !event_entries.is_array() {
        *event_entries = json!([]);
    }
    let event_array = event_entries
        .as_array_mut()
        .ok_or_else(|| "Claude 配置结构异常: event hooks 不是数组".to_string())?;

    let mut action = json!({
        "type": entry.action_type,
        "command": entry.command,
    });
    // 用户未指定超时时保留 CLI 默认行为；仅托管 Hook 显式使用 5 秒。
    if let Some(timeout) = entry.timeout {
        action["timeout"] = json!(timeout);
    }
    event_array.push(json!({
        "matcher": entry.matcher,
        "hooks": [action]
    }));

    Ok(())
}

fn default_hook_entries() -> Result<Vec<StoredHookEntry>, String> {
    let hook_script = get_claude_hook_script_path()?;
    if let Some(parent) = hook_script.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 hook 目录失败: {}", e))?;
    }
    let script_content = build_hook_script_content();
    if fs::read_to_string(&hook_script).ok().as_deref() != Some(script_content.as_str()) {
        fs::write(&hook_script, script_content)
            .map_err(|e| format!("写入 hook 脚本失败: {}", e))?;
    }
    Ok(default_hook_entries_for_path(&hook_script))
}

fn default_hook_entries_for_path(hook_script: &Path) -> Vec<StoredHookEntry> {
    let hook_script_str = hook_script.to_string_lossy().replace('\\', "\\\\");

    CLAUDE_REQUIRED_STATUS_EVENTS
        .iter()
        .map(|event| StoredHookEntry {
            event: (*event).to_string(),
            matcher: if matches!(
                *event,
                "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PermissionDenied"
            ) {
                "*"
            } else {
                ""
            }
            .to_string(),
            action_type: "command".to_string(),
            command: format!(
                "node \"{}\" {}",
                hook_script_str,
                event.to_ascii_lowercase()
            ),
            timeout: Some(5),
        })
        .collect()
}

fn get_claude_hook_script_path() -> Result<PathBuf, String> {
    Ok(
        crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?
            .join("hooks")
            .join("krosna-hook.cjs"),
    )
}

// Retained for a future opt-in usage-status integration. Claude sessions must
// not receive this settings file implicitly.
#[allow(dead_code)]
pub(crate) fn ensure_claude_statusline_bridge() -> Result<PathBuf, String> {
    let bridge_dir =
        crate::agent_paths::user_path(crate::agent_paths::AgentPath::Claude)?.join("hooks");
    fs::create_dir_all(&bridge_dir)
        .map_err(|error| format!("创建 Claude status line bridge 目录失败: {error}"))?;

    let script_path = bridge_dir.join("krosna-statusline.cjs");
    let script_content = build_statusline_bridge_content();
    if fs::read_to_string(&script_path).ok().as_deref() != Some(script_content.as_str()) {
        fs::write(&script_path, script_content)
            .map_err(|error| format!("写入 Claude status line bridge 失败: {error}"))?;
    }

    let settings_path = bridge_dir.join("krosna-statusline-settings.json");
    let command = format!("node \"{}\"", script_path.to_string_lossy());
    let settings = json!({
        "statusLine": {
            "type": "command",
            "command": command
        }
    });
    let settings_content = serde_json::to_string_pretty(&settings)
        .map_err(|error| format!("序列化 Claude status line bridge 配置失败: {error}"))?;
    if fs::read_to_string(&settings_path).ok().as_deref() != Some(settings_content.as_str()) {
        fs::write(&settings_path, settings_content)
            .map_err(|error| format!("写入 Claude status line bridge 配置失败: {error}"))?;
    }
    Ok(settings_path)
}

fn build_statusline_bridge_content() -> String {
    r#"#!/usr/bin/env node
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

let inputData = '';
try {
  inputData = fs.readFileSync(0, 'utf8');
} catch {}

let input = {};
try {
  input = inputData ? JSON.parse(inputData) : {};
} catch {}

function readSettings(filePath) {
  try {
    return JSON.parse(fs.readFileSync(filePath, 'utf8'));
  } catch {
    return null;
  }
}

function resolveOriginalStatusLine() {
  const projectDir = input?.workspace?.project_dir;
  const candidates = [path.join(process.env.CLAUDE_CONFIG_DIR || path.join(os.homedir(), '.claude'), 'settings.json')];
  if (typeof projectDir === 'string' && projectDir.length > 0) {
    candidates.push(
      path.join(projectDir, '.claude', 'settings.json'),
      path.join(projectDir, '.claude', 'settings.local.json'),
    );
  }

  let resolved = null;
  for (const candidate of candidates) {
    const settings = readSettings(candidate);
    if (settings && Object.prototype.hasOwnProperty.call(settings, 'statusLine')) {
      resolved = settings.statusLine;
    }
  }
  return resolved;
}

function normalizeWindow(window) {
  if (!window || window.used_percentage == null || !Number.isFinite(Number(window.used_percentage))) return null;
  const resetsAt = Number(window.resets_at);
  return {
    usedPercent: Number(window.used_percentage),
    resetsAt: Number.isFinite(resetsAt) && resetsAt > 0 ? resetsAt : null,
  };
}

function reportRateLimits() {
  const sessionId = process.env.KROSNA_SESSION_ID || '';
  const port = Number(process.env.KROSNA_INGEST_PORT);
  const token = process.env.KROSNA_INGEST_TOKEN || '';
  if (!sessionId || !Number.isFinite(port) || port <= 0 || !token) return;

  const body = JSON.stringify({
    sessionId,
    fiveHour: normalizeWindow(input?.rate_limits?.five_hour),
    sevenDay: normalizeWindow(input?.rate_limits?.seven_day),
    // Forward only quota fields, never arbitrary status-line/session contents.
    rateLimits: Object.fromEntries(Object.entries(input?.rate_limits || {}).slice(0, 64).map(([key, value]) => [key, {
      used_percentage: value?.used_percentage,
      utilization: value?.utilization,
      resets_at: value?.resets_at,
      window_minutes: value?.window_minutes,
      used_usd: value?.used_usd,
      limit_usd: value?.limit_usd,
      period: value?.period,
    }])),
    updatedAt: Date.now(),
  });
  const request = http.request({
    hostname: '127.0.0.1',
    port,
    path: '/internal/claude-rate-limits',
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'Content-Length': Buffer.byteLength(body),
      'X-KROSNA-TOKEN': token,
    },
    timeout: 1200,
  });
  request.on('error', () => {});
  request.on('timeout', () => request.destroy());
  request.end(body);
}

function renderOriginalStatusLine() {
  const original = resolveOriginalStatusLine();
  const command = original && original.type === 'command' && typeof original.command === 'string'
    ? original.command.trim()
    : '';
  if (!command || command.includes('krosna-statusline.cjs')) return;

  const result = spawnSync(command, {
    input: inputData,
    encoding: 'utf8',
    shell: true,
    windowsHide: true,
    timeout: 5000,
    maxBuffer: 1024 * 1024,
  });
  if (typeof result.stdout === 'string' && result.stdout.length > 0) {
    process.stdout.write(result.stdout);
  }
}

reportRateLimits();
renderOriginalStatusLine();
"#
    .to_string()
}

fn build_hook_script_content() -> String {
    r#"#!/usr/bin/env node
const fs = require('fs');
const http = require('http');
const crypto = require('crypto');

const hookName = (process.argv[2] || 'stop').toLowerCase();
let inputData = '';
try {
  inputData = fs.readFileSync(0, 'utf8');
} catch {}
let input = {};
try {
  input = inputData ? JSON.parse(inputData) : {};
} catch {}

const eventTypeByHook = {
  sessionstart: 'session_start',
  userpromptsubmit: 'user_prompt_submit',
  stop: 'assistant_complete',
  subagentstart: 'subagent_start',
  subagentstop: 'subagent_stop',
  permissionrequest: 'permission_request',
  pretooluse: 'pre_tool_use',
  posttooluse: 'post_tool_use',
  posttoolusefailure: 'post_tool_use_failure',
  permissiondenied: 'permission_denied',
  stopfailure: 'process_error',
  elicitation: 'waiting_input',
  elicitationresult: 'working',
  sessionend: 'session_end',
};

// A child failure must not mark the parent session as failed.
if (input.agent_id && ['stopfailure', 'sessionend'].includes(hookName)) process.exit(0);
const eventType = eventTypeByHook[hookName];
const stateByHook = {
  sessionstart: 'waiting',
  userpromptsubmit: 'running',
  stop: 'completed',
  subagentstart: 'running',
  subagentstop: 'running',
  permissionrequest: 'waiting',
  pretooluse: 'running',
  posttooluse: 'running',
  posttoolusefailure: 'running',
  permissiondenied: 'running',
  stopfailure: 'error',
  elicitation: 'waiting',
  elicitationresult: 'running',
  sessionend: 'waiting',
};
const port = process.env.KROSNA_INGEST_PORT;
const token = process.env.KROSNA_INGEST_TOKEN;

if (!port || !token || !eventType || !stateByHook[hookName]) {
  process.exit(0);
}
/* KROSNA_RUNTIME_CONTEXT */

function stableJson(value) {
  if (Array.isArray(value)) return `[${value.map(stableJson).join(',')}]`;
  if (value && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stableJson(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value) ?? 'null';
}

function digest(value) {
  return crypto.createHmac('sha256', token).update(stableJson(value)).digest('hex');
}

const toolUseId = typeof input.tool_use_id === 'string' && /^[a-zA-Z0-9._:-]{1,256}$/.test(input.tool_use_id)
  ? input.tool_use_id
  : undefined;
const agentId = typeof input.agent_id === 'string' ? input.agent_id : '';
const agentType = typeof input.agent_type === 'string' ? input.agent_type : '';
const toolName = typeof input.tool_name === 'string' ? input.tool_name : '';
const hasExplicitActor = agentId.length > 0 || agentType.length > 0;
const actorFingerprint = hasExplicitActor ? digest({ agentId, agentType }) : undefined;
const hasToolContext = toolName.length > 0 && ['pretooluse', 'permissionrequest', 'permissiondenied', 'posttooluse', 'posttoolusefailure'].includes(hookName);
const isSubagentLifecycle = ['subagentstart', 'subagentstop'].includes(hookName);
const safePayload = hasToolContext
  ? {
      toolUseId,
      toolFingerprint: digest({ agentId, agentType, toolName, toolInput: input.tool_input ?? null }),
      actorFingerprint,
      hasExplicitActor,
    }
  : (isSubagentLifecycle || hookName === 'stop') && hasExplicitActor
    ? { actorFingerprint, hasExplicitActor }
    : {};

const payload = {
  version: '1.0',
  agent: 'claude',
  state: stateByHook[hookName],
  event_id: `claude:${process.env.KROSNA_SESSION_ID || ''}:${hookName}:${crypto.randomUUID()}`,
  event_type: eventType,
  session_id: process.env.KROSNA_SESSION_ID || '',
  project_path: process.env.KROSNA_PROJECT_PATH || process.cwd(),
  session_name: process.env.KROSNA_SESSION_ID || '',
  source: 'hook',
  created_at: Date.now(),
  // Only keyed digests and opaque IDs leave this process. Raw hook stdin can
  // contain prompts, commands, paths, environment data, or credentials.
  payload: safePayload,
};

const body = JSON.stringify(payload);
const req = http.request(
  {
    hostname: '127.0.0.1',
    port: Number(port),
    path: '/internal/session-events',
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'Content-Length': Buffer.byteLength(body),
      'X-KROSNA-TOKEN': token,
    },
    timeout: 1200,
  },
  finishKrosnaHook
);

req.on('error', finishKrosnaHook);
req.on('timeout', () => {
  req.destroy();
  finishKrosnaHook();
});
req.write(body);
req.end();
"#
    .replace("/* KROSNA_RUNTIME_CONTEXT */", crate::runtime_context::hook_bridge())
}

fn list_hooks_for_scope(scope: &str, project_path: Option<&str>) -> Result<Vec<HookInfo>, String> {
    let config_path = get_scope_config_path(scope, project_path)?;
    Ok(collect_hook_records(scope, &config_path)?
        .into_iter()
        .map(|record| record.info)
        .collect())
}

fn collect_agent_json_hook_records(
    agent: &str,
    scope: &str,
    config_path: &Path,
) -> Result<Vec<HookRecord>, String> {
    let settings = read_settings(config_path)?;
    let mut records = collect_active_hook_records_for_agent(agent, scope, config_path, &settings);
    records.sort_by(|a, b| a.info.name.to_lowercase().cmp(&b.info.name.to_lowercase()));
    Ok(records)
}

fn collect_antigravity_hook_records(
    scope: &str,
    config_path: &Path,
) -> Result<Vec<HookRecord>, String> {
    let settings = read_settings(config_path)?;
    let groups = settings
        .as_object()
        .ok_or("Antigravity hooks.json 的根节点必须是对象")?;
    let updated_at = resolve_updated_at(config_path);
    let mut records = Vec::new();

    for (group_name, group_value) in groups {
        let Some(group) = group_value.as_object() else {
            continue;
        };
        let enabled = group
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        for (event, entries_value) in group {
            if event == "enabled" {
                continue;
            }
            let Some(entries) = entries_value.as_array() else {
                continue;
            };
            for (entry_index, entry) in entries.iter().enumerate() {
                let matcher = entry
                    .get("matcher")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let actions = entry
                    .get("hooks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_else(|| vec![entry.clone()]);
                for (action_index, action) in actions.iter().enumerate() {
                    let command = action
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if command.is_empty() {
                        continue;
                    }
                    let timeout = action.get("timeout").and_then(Value::as_u64);
                    let identity_event = format!("{group_name}:{event}");
                    let id = build_hook_id(scope, &identity_event, &matcher, &command);
                    let event_name =
                        format_hook_name(event, &matcher, entry_index + action_index + 1);
                    records.push(HookRecord {
                        info: HookInfo {
                            agent: "antigravity".to_string(),
                            id,
                            name: format!("{group_name} · {event_name}"),
                            enabled,
                            scope: scope.to_string(),
                            event: event.to_string(),
                            matcher: matcher.clone(),
                            command: command.clone(),
                            command_preview: command_preview(&command),
                            timeout,
                            config_path: display_path(config_path),
                            updated_at,
                        },
                        raw_config: json!({
                            "group": group_name,
                            "enabled": enabled,
                            "event": event,
                            "matcher": matcher,
                            "action": action,
                        }),
                    });
                }
            }
        }
    }

    records.sort_by(|a, b| a.info.name.to_lowercase().cmp(&b.info.name.to_lowercase()));
    Ok(records)
}

fn collect_opencode_plugin_record(
    scope: &str,
    config_path: &Path,
) -> Result<Vec<HookRecord>, String> {
    if !config_path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(config_path)
        .map_err(|error| format!("读取 OpenCode Plugin 失败: {error}"))?;
    let updated_at = resolve_updated_at(config_path);
    Ok(vec![HookRecord {
        info: HookInfo {
            agent: "opencode".to_string(),
            id: build_hook_id(scope, "plugin", "", &display_path(config_path)),
            name: "Krosna OpenCode Status Plugin".to_string(),
            enabled: true,
            scope: scope.to_string(),
            event: "plugin:event".to_string(),
            matcher: "session.status | session.idle | permission.asked".to_string(),
            command: display_path(config_path),
            command_preview: "OpenCode plugin subscribes to session, permission, and error events"
                .to_string(),
            timeout: Some(1200),
            config_path: display_path(config_path),
            updated_at,
        },
        raw_config: Value::String(content),
    }])
}

fn collect_pi_extension_record(scope: &str, config_path: &Path) -> Result<Vec<HookRecord>, String> {
    let content = match fs::read_to_string(config_path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("读取 Pi 状态扩展失败: {error}")),
    };
    Ok(vec![HookRecord {
        info: HookInfo {
            agent: "pi".to_string(),
            id: build_hook_id(scope, "extension:event", "", &display_path(config_path)),
            name: "Pi Status Extension".to_string(),
            enabled: true,
            scope: scope.to_string(),
            event: "extension:event".to_string(),
            matcher: String::new(),
            command: display_path(config_path),
            command_preview: "krosna-agent-status.js".to_string(),
            timeout: None,
            config_path: display_path(config_path),
            updated_at: resolve_updated_at(config_path),
        },
        raw_config: Value::String(content),
    }])
}

fn list_agent_hook_records_for_scope(
    agent: &str,
    scope: &str,
    project_path: Option<&str>,
) -> Result<Vec<HookRecord>, String> {
    let agent = normalize_hook_agent(agent)?;
    let config_path = get_agent_scope_config_path(agent, scope, project_path)?;
    match agent {
        "opencode" => collect_opencode_plugin_record(scope, &config_path),
        "pi" => collect_pi_extension_record(scope, &config_path),
        "antigravity" => collect_antigravity_hook_records(scope, &config_path),
        _ => collect_agent_json_hook_records(agent, scope, &config_path),
    }
}

#[tauri::command]
pub fn list_agent_hooks(
    agent: String,
    project_path: Option<String>,
) -> Result<HookCatalog, String> {
    let agent = normalize_hook_agent(&agent)?;
    let user_config_path = get_agent_scope_config_path(agent, "user", None)?;
    let workspace_config_path = project_path
        .as_deref()
        .map(|path| get_agent_scope_config_path(agent, "workspace", Some(path)).map(display_path))
        .transpose()?;

    let mut records = list_agent_hook_records_for_scope(agent, "user", None)?;
    if let Some(path) = project_path.as_deref() {
        records.extend(list_agent_hook_records_for_scope(
            agent,
            "workspace",
            Some(path),
        )?);
    }
    records.sort_by(|a, b| a.info.name.to_lowercase().cmp(&b.info.name.to_lowercase()));

    Ok(HookCatalog {
        hooks: records.into_iter().map(|record| record.info).collect(),
        workspace_config_path,
        user_config_path: display_path(&user_config_path),
    })
}

#[tauri::command]
pub fn get_agent_hook_detail(
    agent: String,
    scope: String,
    id: String,
    project_path: Option<String>,
) -> Result<HookDetail, String> {
    let agent = normalize_hook_agent(&agent)?;
    let records = list_agent_hook_records_for_scope(agent, &scope, project_path.as_deref())?;
    let record = records
        .into_iter()
        .find(|record| record.info.id == id)
        .ok_or("未找到 Hook 详情")?;
    let raw_config = match record.raw_config {
        Value::String(content) => content,
        value => serde_json::to_string_pretty(&value)
            .map_err(|error| format!("序列化 Hook 详情失败: {error}"))?,
    };
    Ok(HookDetail {
        hook: record.info,
        raw_config,
    })
}

#[tauri::command]
pub fn repair_agent_hooks(
    agent: String,
    scope: String,
    project_path: Option<String>,
) -> Result<HookCatalog, String> {
    let agent = normalize_hook_agent(&agent)?;
    if scope != "user" {
        return Err("Krosna 默认 Hook 只允许安装到全局用户配置".to_string());
    }
    if agent == "claude" {
        return repair_claude_hooks(scope, project_path);
    }
    super::agent_hooks::ensure_agent_status_hook_blocking(agent.to_string())?;
    list_agent_hooks(agent.to_string(), project_path)
}

#[tauri::command]
pub fn list_claude_hooks(project_path: Option<String>) -> Result<HookCatalog, String> {
    let user_config_path = get_scope_config_path("user", None)?;
    let workspace_config_path = project_path
        .as_deref()
        .map(|path| get_scope_config_path("workspace", Some(path)).map(display_path))
        .transpose()?;

    let mut hooks = list_hooks_for_scope("user", None)?;
    if let Some(path) = project_path.as_deref() {
        hooks.extend(list_hooks_for_scope("workspace", Some(path))?);
    }
    hooks.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    Ok(HookCatalog {
        hooks,
        workspace_config_path,
        user_config_path: display_path(&user_config_path),
    })
}

#[tauri::command]
pub fn get_claude_hook_detail(
    scope: String,
    id: String,
    project_path: Option<String>,
) -> Result<HookDetail, String> {
    let config_path = get_scope_config_path(&scope, project_path.as_deref())?;
    let records = collect_hook_records(&scope, &config_path)?;
    let record = records
        .into_iter()
        .find(|record| record.info.id == id)
        .ok_or("未找到 Hook 详情")?;

    Ok(HookDetail {
        hook: record.info,
        raw_config: serde_json::to_string_pretty(&record.raw_config)
            .map_err(|e| format!("序列化 Hook 详情失败: {}", e))?,
    })
}

#[tauri::command]
pub fn delete_claude_hook(
    scope: String,
    id: String,
    project_path: Option<String>,
) -> Result<(), String> {
    let config_path = get_scope_config_path(&scope, project_path.as_deref())?;
    let mut settings = read_settings(&config_path)?;
    if !settings.is_object() {
        settings = json!({});
    }
    remove_active_hook(&mut settings, &scope, &id)?;

    write_settings(&config_path, &settings)?;
    remove_legacy_disabled_hooks_file(&config_path)?;
    Ok(())
}

#[tauri::command]
pub fn repair_claude_hooks(
    scope: String,
    project_path: Option<String>,
) -> Result<HookCatalog, String> {
    if scope != "user" {
        return Err("Krosna 默认 Hook 只允许安装到全局用户配置".to_string());
    }
    let config_path = get_scope_config_path(&scope, project_path.as_deref())?;
    let mut settings = read_settings(&config_path)?;
    if !settings.is_object() {
        settings = json!({});
    }
    // Replace only managed hooks from the previous brand; preserve user actions.
    if let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        for entries in events.values_mut().filter_map(Value::as_array_mut) {
            for entry in entries.iter_mut() {
                if let Some(actions) = entry.get_mut("hooks").and_then(Value::as_array_mut) {
                    actions.retain(|action| !action.get("command").and_then(Value::as_str)
                        .is_some_and(|command| command.contains("termflow-hook.cjs")));
                }
            }
            entries.retain(|entry| entry.get("hooks").and_then(Value::as_array).map_or(true, |actions| !actions.is_empty()));
        }
    }
    let defaults = default_hook_entries()?;
    for entry in &defaults {
        let target_id = build_hook_id(&scope, &entry.event, &entry.matcher, &entry.command);
        let already_exists = collect_active_hook_records(&scope, &config_path, &settings)
            .into_iter()
            .any(|record| record.info.id == target_id);
        if !already_exists {
            insert_hook(&mut settings, entry)?;
        }
    }

    write_settings(&config_path, &settings)?;
    remove_legacy_disabled_hooks_file(&config_path)?;
    list_claude_hooks(project_path)
}

#[tauri::command]
pub fn migrate_workspace_claude_hooks(
    project_path: String,
) -> Result<WorkspaceHookMigrationResult, String> {
    if project_path.trim().is_empty() {
        return Err("当前未打开项目，无法迁移项目级 Hook".to_string());
    }

    repair_claude_hooks("user".to_string(), Some(project_path.clone()))?;

    let config_path = get_scope_config_path("workspace", Some(&project_path))?;
    let mut settings = read_settings(&config_path)?;
    let removed_count = remove_krosna_managed_claude_hooks(&mut settings);
    if removed_count > 0 {
        write_settings(&config_path, &settings)?;
        remove_legacy_disabled_hooks_file(&config_path)?;
    }

    Ok(WorkspaceHookMigrationResult {
        removed_count,
        catalog: list_claude_hooks(Some(project_path))?,
    })
}

#[tauri::command]
pub fn check_claude_hook_status() -> Result<HookStatus, String> {
    let config_path = get_user_claude_config_path()?;
    let records = collect_hook_records("user", &config_path)?;
    let configured = CLAUDE_REQUIRED_STATUS_EVENTS.iter().all(|required_event| {
        records.iter().any(|record| {
            record.info.enabled
                && record.info.event.eq_ignore_ascii_case(required_event)
                && record.info.command.contains("krosna-hook.cjs")
        })
    });
    let hook_command = records
        .iter()
        .find(|record| {
            record.info.enabled
                && record.info.event.eq_ignore_ascii_case("stop")
                && record.info.command.contains("krosna-hook.cjs")
        })
        .map(|record| record.info.command.clone());

    Ok(HookStatus {
        configured,
        config_path: display_path(&config_path),
        hook_command,
    })
}

#[tauri::command]
pub fn get_hook_ingest_config(ingest: State<'_, Arc<HookIngestConfig>>) -> HookIngestClientConfig {
    HookIngestClientConfig {
        port: ingest.port,
        token: ingest.token.clone(),
    }
}

#[tauri::command]
pub fn get_claude_effort_info(project_path: Option<String>) -> Result<ClaudeEffortInfo, String> {
    resolve_claude_effort(project_path.as_deref())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeThemeInfo {
    pub theme: String,
    pub configured_theme: Option<String>,
    pub config_path: String,
}

fn resolve_claude_theme(project_path: Option<&str>) -> Result<ClaudeThemeInfo, String> {
    // Check local config first, then workspace, then user
    if let Some(path) = project_path {
        let local_path = get_local_claude_config_path(path);
        let local_settings = read_settings(&local_path)?;
        if let Some(theme) = local_settings.get("theme").and_then(Value::as_str) {
            return Ok(ClaudeThemeInfo {
                theme: theme.to_string(),
                configured_theme: Some(theme.to_string()),
                config_path: display_path(&local_path),
            });
        }

        let workspace_path = get_scope_config_path("workspace", Some(path))?;
        let workspace_settings = read_settings(&workspace_path)?;
        if let Some(theme) = workspace_settings.get("theme").and_then(Value::as_str) {
            return Ok(ClaudeThemeInfo {
                theme: theme.to_string(),
                configured_theme: Some(theme.to_string()),
                config_path: display_path(&workspace_path),
            });
        }
    }

    let user_path = get_user_claude_config_path()?;
    let user_settings = read_settings(&user_path)?;
    if let Some(theme) = user_settings.get("theme").and_then(Value::as_str) {
        return Ok(ClaudeThemeInfo {
            theme: theme.to_string(),
            configured_theme: Some(theme.to_string()),
            config_path: display_path(&user_path),
        });
    }

    Ok(ClaudeThemeInfo {
        theme: "dark".to_string(),
        configured_theme: None,
        config_path: display_path(&user_path),
    })
}

#[tauri::command]
pub fn get_claude_theme(project_path: Option<String>) -> Result<ClaudeThemeInfo, String> {
    resolve_claude_theme(project_path.as_deref())
}

#[tauri::command]
pub fn set_claude_theme(
    theme: String,
    project_path: Option<String>,
) -> Result<ClaudeThemeInfo, String> {
    let valid_themes = ["dark", "light", "light-daltonized", "dark-daltonized"];
    if !valid_themes.contains(&theme.as_str()) {
        return Err(format!("无效的主题: {}，可选值: {:?}", theme, valid_themes));
    }

    let target_path = match project_path.as_deref() {
        Some(path) => get_local_claude_config_path(path),
        None => get_user_claude_config_path()?,
    };

    let mut settings = read_settings(&target_path)?;
    if !settings.is_object() {
        settings = json!({});
    }
    settings
        .as_object_mut()
        .unwrap()
        .insert("theme".to_string(), Value::String(theme));
    write_settings(&target_path, &settings)?;

    resolve_claude_theme(project_path.as_deref())
}

#[tauri::command]
pub async fn get_claude_usage_overview() -> Result<AgentUsageOverview, String> {
    // 兼容旧概览入口，同样避免历史文件扫描阻塞窗口响应。
    tauri::async_runtime::spawn_blocking(build_claude_usage_overview)
        .await
        .map_err(|error| format!("Claude 用量概览任务失败: {error}"))?
}

#[tauri::command]
pub fn get_claude_md_detail(
    scope: String,
    project_path: Option<String>,
) -> Result<ClaudeMdDetail, String> {
    build_claude_md_detail(&scope, project_path.as_deref())
}

#[tauri::command]
pub fn save_claude_md(
    scope: String,
    content: String,
    project_path: Option<String>,
) -> Result<ClaudeMdDetail, String> {
    let (target_path, _) = resolve_claude_md_path(&scope, project_path.as_deref())?;
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 CLAUDE.md 目录失败: {}", e))?;
    }
    fs::write(&target_path, content).map_err(|e| format!("写入 CLAUDE.md 失败: {}", e))?;
    build_claude_md_detail(&scope, project_path.as_deref())
}

#[tauri::command]
pub fn set_claude_effort_setting(
    level: String,
    project_path: Option<String>,
) -> Result<ClaudeEffortInfo, String> {
    let Some(level) = normalize_effort_level(&level) else {
        return Err("无效的 effort 等级".to_string());
    };

    if level == "max" || level == "ultracode" {
        return Err(format!("{} 仅适用于当前会话，不能写入默认配置", level));
    }

    let target_path = resolve_default_effort_target(project_path.as_deref())?;
    let mut settings = read_settings(&target_path)?;
    set_effort_level_in_settings(&mut settings, &level);
    write_settings(&target_path, &settings)?;

    resolve_claude_effort(project_path.as_deref())
}

#[tauri::command]
pub fn configure_claude_hook() -> Result<HookStatus, String> {
    let catalog = repair_claude_hooks("user".to_string(), None)?;
    let configured = CLAUDE_REQUIRED_STATUS_EVENTS.iter().all(|required_event| {
        catalog.hooks.iter().any(|hook| {
            hook.scope == "user"
                && hook.enabled
                && hook.event.eq_ignore_ascii_case(required_event)
                && hook.command.contains("krosna-hook.cjs")
        })
    });
    let stop_hook = catalog
        .hooks
        .iter()
        .find(|hook| {
            hook.scope == "user"
                && hook.enabled
                && hook.event.eq_ignore_ascii_case("stop")
                && hook.command.contains("krosna-hook.cjs")
        })
        .map(|hook| hook.command.clone());

    Ok(HookStatus {
        configured,
        config_path: catalog.user_config_path,
        hook_command: stop_hook,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_injects_visible_runner_logs_while_preserving_status_reporting() {
        crate::runtime_context::check_native_integration("claude", &build_hook_script_content());
    }

    #[test]
    fn pi_catalog_uses_global_and_project_extension_paths() {
        assert_eq!(normalize_hook_agent("pi").unwrap(), "pi");
        assert_eq!(
            get_agent_scope_config_path("pi", "user", None).unwrap(),
            crate::agent_paths::user_path(crate::agent_paths::AgentPath::Pi)
                .unwrap()
                .join("extensions")
                .join("krosna-agent-status.js")
        );
        assert_eq!(
            get_agent_scope_config_path("pi", "workspace", Some("project")).unwrap(),
            normalize_input_path("project")
                .join(".pi")
                .join("extensions")
                .join("krosna-agent-status.js")
        );
        assert!(get_agent_scope_config_path("pi", "workspace", None).is_err());
    }

    #[test]
    fn pi_catalog_reads_source_and_keeps_scope_identities_separate() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("krosna-agent-status.js");
        assert!(collect_pi_extension_record("user", &path)
            .unwrap()
            .is_empty());
        let source = "// Krosna managed Pi status extension\nexport default function(pi) {}";
        fs::write(&path, source).unwrap();
        let user = collect_pi_extension_record("user", &path).unwrap();
        let project = collect_pi_extension_record("workspace", &path).unwrap();
        assert_eq!(user.len(), 1);
        assert_eq!(user[0].info.agent, "pi");
        assert_eq!(user[0].info.scope, "user");
        assert_ne!(user[0].info.id, project[0].info.id);
        assert_eq!(user[0].raw_config, Value::String(source.into()));
        assert_eq!(user[0].info.command, display_path(&path));
        assert!(user[0].info.updated_at.is_some());
        // 无法读取的路径不能伪装成“未安装”。
        assert!(collect_pi_extension_record("user", temp.path()).is_err());
    }

    #[test]
    fn pi_usage_reads_assistant_messages_and_separate_cache_tokens() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("--project--");
        fs::create_dir(&project).unwrap();
        let path = project.join("session.jsonl");
        let records = [
            json!({"type":"session","id":"pi-session","timestamp":"2026-09-01T00:00:00Z"}),
            json!({"type":"model_change","modelId":"ignored","timestamp":"2026-09-01T00:01:00Z"}),
            json!({"type":"message","timestamp":"2026-09-01T00:02:00Z","message":{"role":"user","content":"hello"}}),
            json!({"type":"message","timestamp":"2026-09-01T00:03:00Z","message":{"role":"assistant","model":"model-a","usage":{"input":10,"output":5,"cacheRead":20,"cacheWrite":3,"reasoning":2,"totalTokens":38}}}),
            json!({"type":"message","timestamp":"2026-09-01T00:04:00Z","message":{"role":"assistant","model":"model-b","usage":{"input":4,"output":6,"cacheRead":0,"cacheWrite":0,"reasoning":1,"totalTokens":10}}}),
            json!({"type":"message","timestamp":"2026-09-01T00:05:00Z","message":{"role":"assistant","model":"model-b","usage":{"input":0,"output":0,"totalTokens":0}}}),
        ];
        fs::write(
            &path,
            records
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )
        .unwrap();

        let files = collect_pi_session_files(root.path()).unwrap();
        assert_eq!(files, vec![path]);
        let stats = build_pi_usage_stats_from_files(files).unwrap();
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.total_messages, 2);
        assert_eq!(stats.total_tokens(), 48);
        assert_eq!(stats.model_usage["model-a"].total_tokens(), 38);
        assert_eq!(stats.model_usage["model-b"].total_tokens(), 10);
        assert_eq!(stats.token_breakdown.input_tokens, 14);
        assert_eq!(stats.token_breakdown.output_tokens, 8);
        assert_eq!(stats.token_breakdown.reasoning_output_tokens, 3);
        assert_eq!(stats.token_breakdown.cache_read_tokens, 20);
        assert_eq!(stats.token_breakdown.cache_creation_tokens, 3);
        assert_eq!(stats.token_breakdown.total_tokens, 48);
        let date = local_date_string(&parse_timestamp_utc("2026-09-01T00:03:00Z").unwrap());
        assert_eq!(stats.daily_model_tokens[&date]["model-a"], 38);
        assert_eq!(stats.daily_model_tokens[&date]["model-b"], 10);
    }

    #[test]
    fn pi_usage_ignores_missing_session_root_and_malformed_records() {
        let root = tempfile::tempdir().unwrap();
        assert!(collect_pi_session_files(&root.path().join("missing"))
            .unwrap()
            .is_empty());
        let project = root.path().join("--project--");
        fs::create_dir(&project).unwrap();
        let path = project.join("session.jsonl");
        fs::write(&path, "not json\n{\"type\":\"message\",\"message\":{\"role\":\"assistant\",\"model\":\"model-a\",\"usage\":{\"totalTokens\":10}}}").unwrap();
        let stats = build_pi_usage_stats_from_files(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 0);
        assert_eq!(stats.total_sessions, 0);
    }

    #[test]
    fn default_claude_hooks_cover_permission_resume_lifecycle() {
        let entries = default_hook_entries_for_path(Path::new(
            "C:/Users/test/.claude/hooks/krosna-hook.cjs",
        ));
        let events = entries
            .iter()
            .map(|entry| entry.event.as_str())
            .collect::<BTreeSet<_>>();

        assert_eq!(
            events,
            BTreeSet::from([
                "PermissionRequest",
                "PermissionDenied",
                "StopFailure",
                "Elicitation",
                "ElicitationResult",
                "SessionEnd",
                "PostToolUse",
                "PostToolUseFailure",
                "PreToolUse",
                "SessionStart",
                "Stop",
                "SubagentStart",
                "SubagentStop",
                "UserPromptSubmit",
            ])
        );
        assert!(entries.iter().all(|entry| entry.timeout == Some(5)));
        assert!(entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.event.as_str(),
                    "PreToolUse" | "PostToolUse" | "PostToolUseFailure"
                )
            })
            .all(|entry| entry.matcher == "*"));
        assert!(entries
            .iter()
            .filter(|entry| matches!(entry.event.as_str(), "SubagentStart" | "SubagentStop"))
            .all(|entry| entry.matcher.is_empty()));
        assert!(entries
            .iter()
            .find(|entry| entry.event == "SessionStart")
            .is_some_and(|entry| entry.matcher.is_empty()));
    }

    #[test]
    fn statusline_bridge_preserves_user_output_and_sends_only_rate_limit_fields() {
        let script = build_statusline_bridge_content();

        assert!(script.contains("spawnSync(command"));
        assert!(script.contains("settings.local.json"));
        assert!(script.contains("input?.rate_limits?.five_hour"));
        assert!(script.contains("input?.rate_limits?.seven_day"));
        assert!(!script.contains("input?.context_window?.current_usage"));
        assert!(!script.contains("input?.transcript_path"));
    }

    #[test]
    fn managed_claude_hook_hashes_tool_context_instead_of_forwarding_it() {
        let script = build_hook_script_content();

        assert!(script.contains("posttooluse: 'post_tool_use'"));
        assert!(script.contains("sessionstart: 'session_start'"));
        assert!(script.contains("sessionstart: 'waiting'"));
        assert!(script.contains("posttoolusefailure: 'post_tool_use_failure'"));
        assert!(script.contains("subagentstart: 'subagent_start'"));
        assert!(script.contains("subagentstop: 'subagent_stop'"));
        assert!(script.contains("crypto.randomUUID()"));
        assert!(script.contains("crypto.createHmac('sha256', token)"));
        assert!(script.contains("toolFingerprint"));
        assert!(script.contains("payload: safePayload"));
        assert!(!script.contains("payload: inputData"));
        assert!(!script.contains("payload: input,"));
    }

    #[test]
    fn restored_user_hook_preserves_timeout_policy() {
        let mut entry = default_hook_entries_for_path(Path::new("C:/krosna-hook.cjs")).remove(0);
        entry.command = "node user-hook.js".to_string();
        for timeout in [None, Some(120)] {
            entry.timeout = timeout;
            let mut settings = json!({});
            insert_hook(&mut settings, &entry).unwrap();
            let action = &settings["hooks"][&entry.event][0]["hooks"][0];
            assert_eq!(action.get("timeout").and_then(Value::as_u64), timeout);
        }
    }

    #[test]
    fn adding_managed_post_tool_hook_preserves_user_hooks() {
        let mut settings = json!({
            "hooks": {
                "PostToolUse": [{
                    "matcher": "Write",
                    "hooks": [{"type": "command", "command": "node user-hook.js"}]
                }]
            }
        });
        let managed = default_hook_entries_for_path(Path::new("C:/krosna-hook.cjs"))
            .into_iter()
            .find(|entry| entry.event == "PostToolUse")
            .unwrap();

        insert_hook(&mut settings, &managed).unwrap();

        let hooks = settings["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(hooks.len(), 2);
        assert_eq!(hooks[0]["hooks"][0]["command"], "node user-hook.js");
        assert!(hooks[1]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("krosna-hook.cjs"));
    }

    #[test]
    fn removing_workspace_managed_hooks_preserves_user_actions() {
        let mut settings = json!({
            "hooks": {
                "PostToolUse": [{
                    "matcher": "*",
                    "hooks": [
                        {"type": "command", "command": "node C:/Users/test/.claude/hooks/krosna-hook.cjs posttooluse"},
                        {"type": "command", "command": "node user-hook.js"}
                    ]
                }],
                "Stop": [{
                    "hooks": [{"type": "command", "command": "node C:/Users/test/.claude/hooks/krosna-hook.cjs stop"}]
                }]
            }
        });

        let removed = remove_krosna_managed_claude_hooks(&mut settings);

        assert_eq!(removed, 2);
        assert_eq!(
            settings["hooks"]["PostToolUse"][0]["hooks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            settings["hooks"]["PostToolUse"][0]["hooks"][0]["command"],
            "node user-hook.js"
        );
        assert!(settings["hooks"].get("Stop").is_none());
    }

    #[test]
    fn antigravity_workspace_hooks_use_agents_directory() {
        assert_eq!(
            get_agent_scope_config_path("antigravity", "workspace", Some("project")).unwrap(),
            Path::new("project").join(".agents").join("hooks.json")
        );
        assert!(get_agent_scope_config_path("gemini", "workspace", Some("project")).is_err());
    }

    #[test]
    fn qoder_hooks_use_official_user_and_workspace_settings_paths() {
        let user_path = get_agent_scope_config_path("qoder", "user", None).unwrap();
        assert_eq!(
            user_path.file_name().and_then(|name| name.to_str()),
            Some("settings.json")
        );
        assert_eq!(
            user_path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str()),
            Some(".qoder-cn")
        );
        assert_eq!(
            get_agent_scope_config_path("qoder", "workspace", Some("project")).unwrap(),
            Path::new("project").join(".qoder").join("settings.json")
        );
    }

    #[test]
    fn parses_antigravity_top_level_hook_groups() {
        let directory =
            std::env::temp_dir().join(format!("krosna-antigravity-hooks-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("hooks.json");
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "krosna-agent-status": {
                    "PreInvocation": [{
                        "type": "command",
                        "command": "node krosna-agent-hook.cjs antigravity PreInvocation",
                        "timeout": 10
                    }],
                    "Stop": [{
                        "type": "command",
                        "command": "node krosna-agent-hook.cjs antigravity Stop",
                        "timeout": 10
                    }]
                },
                "user-linter": {
                    "enabled": false,
                    "PostToolUse": [{
                        "matcher": "write_to_file",
                        "hooks": [{"command": "node lint.js"}]
                    }]
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let records = collect_antigravity_hook_records("user", &path).unwrap();
        assert_eq!(records.len(), 3);
        assert!(records
            .iter()
            .all(|record| record.info.agent == "antigravity"));
        assert!(records.iter().any(|record| {
            record.info.event == "PreInvocation" && record.info.matcher.is_empty()
        }));
        assert!(records.iter().any(|record| {
            record.info.event == "PostToolUse"
                && record.info.matcher == "write_to_file"
                && !record.info.enabled
        }));

        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn normalize_codex_usage_treats_detail_tokens_as_details() {
        let usage = serde_json::json!({
            "input_tokens": 100,
            "cached_input_tokens": 180,
            "output_tokens": 25,
            "reasoning_output_tokens": 15
        });

        let normalized = normalize_raw_token_usage(Some(&usage)).unwrap();

        assert_eq!(normalized.input_tokens, 100);
        assert_eq!(normalized.cached_input_tokens, 100);
        assert_eq!(normalized.output_tokens, 25);
        assert_eq!(normalized.reasoning_output_tokens, 15);
        assert_eq!(normalized.total_tokens, 125);
    }

    #[test]
    fn parse_codex_usage_record_does_not_add_cached_or_reasoning_to_total() {
        let record = serde_json::json!({
            "type": "event_msg",
            "timestamp": "2026-07-10T00:35:00Z",
            "payload": {
                "type": "token_count",
                "model": "gpt-5.5",
                "info": {
                    "last_token_usage": {
                        "input_tokens": 100,
                        "cached_input_tokens": 80,
                        "output_tokens": 25,
                        "reasoning_output_tokens": 15
                    }
                }
            }
        })
        .to_string();
        let mut context = CodexUsageParseContext {
            session_id: "session-test".to_string(),
            session_cwd: None,
            current_cwd: Some("D:/3.project/Krosna".to_string()),
            current_model: None,
            previous_totals: None,
            total_only_baseline_pending: false,
            ..CodexUsageParseContext::default()
        };

        let event = parse_codex_usage_record(&record, &mut context).unwrap();

        assert_eq!(event.model, "gpt-5.5");
        assert_eq!(event.total_tokens, 125);
        assert_eq!(event.token_breakdown.input_tokens, 20);
        assert_eq!(event.token_breakdown.output_tokens, 10);
        assert_eq!(event.token_breakdown.cache_read_tokens, 80);
        assert_eq!(event.token_breakdown.reasoning_output_tokens, 15);
        assert_eq!(event.token_breakdown.total_tokens, event.total_tokens);
    }

    #[test]
    fn opencode_data_directory_uses_xdg_or_home_on_every_platform() {
        let home = PathBuf::from("user-home");
        assert_eq!(
            resolve_opencode_data_home(None, Some(home.clone())),
            home.join(".local").join("share")
        );
        assert_eq!(
            resolve_opencode_data_home(Some(PathBuf::from("custom-data")), Some(home.clone())),
            PathBuf::from("custom-data")
        );
        assert_eq!(
            resolve_opencode_data_home(Some(PathBuf::new()), Some(home.clone())),
            home.join(".local").join("share")
        );
    }

    #[test]
    fn opencode_database_discovery_respects_absolute_relative_and_memory_overrides() {
        let directory = tempfile::tempdir().unwrap();
        let default = directory.path().join("opencode.db");
        let custom = directory.path().join("custom.db");
        fs::write(&default, []).unwrap();
        fs::write(&custom, []).unwrap();
        assert_eq!(
            collect_opencode_database_paths_at(directory.path(), None),
            vec![default]
        );
        assert_eq!(
            collect_opencode_database_paths_at(directory.path(), Some(PathBuf::from("custom.db"))),
            vec![custom.clone()]
        );
        assert_eq!(
            collect_opencode_database_paths_at(directory.path(), Some(custom.clone())),
            vec![custom]
        );
        assert!(collect_opencode_database_paths_at(
            directory.path(),
            Some(PathBuf::from(":memory:"))
        )
        .is_empty());
    }

    fn create_opencode_usage_fixture(path: &Path, include_second_message: bool) {
        let connection = Connection::open(path).unwrap();
        connection.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, model TEXT, time_created INTEGER, time_updated INTEGER,
                tokens_input INTEGER, tokens_output INTEGER, tokens_reasoning INTEGER, tokens_cache_read INTEGER, tokens_cache_write INTEGER);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
             INSERT INTO session VALUES ('session-a', 'provider/model-a', 1788264000000, 1788436800000, 30, 3, 0, 50, 7);"
        ).unwrap();
        for (id, timestamp, input, output, cache_read, cache_write) in [
            ("m1", 1_788_264_000_000_i64, 10, 1, 20, 2),
            ("m2", 1_788_350_400_000_i64, 20, 2, 30, 5),
        ] {
            if id == "m2" && !include_second_message {
                continue;
            }
            let data = json!({"role":"assistant", "modelID":"model-a", "providerID":"provider",
                "time":{"created":timestamp}, "tokens":{"input":input,"output":output,"reasoning":0,"cache":{"read":cache_read,"write":cache_write}}});
            connection
                .execute(
                    "INSERT INTO message VALUES (?1, 'session-a', ?2, ?3)",
                    rusqlite::params![id, timestamp, data.to_string()],
                )
                .unwrap();
        }
    }

    #[test]
    fn opencode_requests_keep_actual_dates_and_do_not_add_session_totals_twice() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        create_opencode_usage_fixture(&path, true);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 90);
        assert_eq!(stats.total_messages, 2);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.daily_model_tokens.len(), 2);
        assert_eq!(
            stats
                .daily_model_tokens
                .values()
                .map(|models| models.values().sum::<u64>())
                .collect::<Vec<_>>(),
            vec![33, 57]
        );
        assert_eq!(stats.token_breakdown.cache_creation_tokens, 7);
        assert_eq!(stats.undated_tokens, 0);
    }

    #[test]
    fn opencode_partial_request_history_preserves_only_the_undated_remainder() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        create_opencode_usage_fixture(&path, false);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 90);
        assert_eq!(stats.total_messages, 1);
        assert_eq!(stats.undated_tokens, 57);
        assert!(stats.token_data_incomplete);
        assert_eq!(
            stats
                .model_usage
                .get("unknown")
                .map(ClaudeStatsModelUsage::total_tokens),
            Some(57)
        );
        assert_eq!(
            stats
                .daily_model_tokens
                .values()
                .flat_map(|models| models.values())
                .sum::<u64>(),
            33
        );
    }

    #[test]
    fn opencode_duplicate_databases_do_not_repeat_requests_or_session_remainders() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.db");
        let second = directory.path().join("second.db");
        create_opencode_usage_fixture(&first, false);
        fs::copy(&first, &second).unwrap();
        let stats = build_opencode_usage_stats_from_paths(vec![first, second]).unwrap();
        assert_eq!(stats.total_tokens(), 90);
        assert_eq!(stats.total_messages, 1);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.undated_tokens, 57);
    }

    #[test]
    fn opencode_session_only_cache_writes_are_preserved_without_fabricated_daily_events() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE session (id TEXT, time_created INTEGER, tokens_cache_write INTEGER);
            INSERT INTO session VALUES ('write-only', 1788264000000, 12);",
            )
            .unwrap();
        drop(connection);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 12);
        assert_eq!(stats.token_breakdown.cache_creation_tokens, 12);
        assert_eq!(stats.total_messages, 0);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.undated_tokens, 12);
        assert!(stats.daily_model_tokens.is_empty());
        assert!(stats.hour_counts.is_empty());
    }

    #[test]
    fn opencode_session_v2_and_legacy_tables_prefer_the_new_projection_per_session() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(r#"CREATE TABLE session_v2 (id TEXT PRIMARY KEY, time_created INTEGER, tokens_input INTEGER);
            CREATE TABLE session (id TEXT PRIMARY KEY, time_created INTEGER, tokens_input INTEGER);
            CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, time_created INTEGER, data TEXT);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('migrated', 1788264000000, 10);
            INSERT INTO session VALUES ('migrated', 1788264000000, 999);
            INSERT INTO session VALUES ('legacy-only', 1788264000000, 20);
            INSERT INTO session_message VALUES ('new-message', 'migrated', 'assistant', 1788264000000, '{"tokens":{"input":10}}');
            INSERT INTO message VALUES ('old-message', 'migrated', 1788264000000, '{"role":"assistant","tokens":{"input":999}}');
            INSERT INTO message VALUES ('legacy-message', 'legacy-only', 1788264000000, '{"role":"assistant","tokens":{"input":20}}');"#).unwrap();
        drop(connection);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 30);
        assert_eq!(stats.total_messages, 2);
        assert_eq!(stats.total_sessions, 2);
        assert_eq!(stats.undated_tokens, 0);
    }

    #[test]
    fn opencode_v2_forks_do_not_recount_copied_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(r#"CREATE TABLE session_v2 (id TEXT PRIMARY KEY, fork_session_id TEXT, time_created INTEGER, tokens_input INTEGER);
            CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, time_created INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('original', NULL, 1788264000000, 10);
            INSERT INTO session_v2 VALUES ('fork', 'original', 1788350400000, 5);
            INSERT INTO session_message VALUES ('original-message', 'original', 'assistant', 1788264000000, '{"tokens":{"input":10}}');
            INSERT INTO session_message VALUES ('copied-message', 'fork', 'assistant', 1788264000000, '{"tokens":{"input":10}}');
            INSERT INTO session_message VALUES ('fresh-message', 'fork', 'assistant', 1788350400000, '{"tokens":{"input":5}}');"#).unwrap();
        drop(connection);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 15);
        assert_eq!(stats.total_messages, 2);
        assert_eq!(stats.undated_tokens, 0);
    }

    #[test]
    fn opencode_zero_token_requests_still_count_as_recorded_activity() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("opencode.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(r#"CREATE TABLE session (id TEXT PRIMARY KEY);
            CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, time_created INTEGER, data TEXT);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
            INSERT INTO session VALUES ('zero');
            INSERT INTO session_message VALUES ('zero-message', 'zero', 'assistant', 1788264000000, '{"tokens":{"input":0,"cache":{"write":0}}}');"#).unwrap();
        drop(connection);
        let stats = build_opencode_usage_stats_from_paths(vec![path]).unwrap();
        assert_eq!(stats.total_tokens(), 0);
        assert_eq!(stats.total_messages, 1);
        assert_eq!(stats.total_sessions, 1);
    }

    #[test]
    fn parse_opencode_cache_write_only_usage_is_not_lost_or_classified_as_other() {
        let row = OpenCodeUsageRow {
            id: "write-only".to_string(),
            session_id: "session".to_string(),
            time_created: Some(1_788_264_000_000),
            time_updated: None,
            session_model: None,
            data: json!({"tokens":{"cache":{"write":3}}}).to_string(),
            is_session_total: false,
        };
        let event = parse_opencode_usage_row(row).unwrap();
        assert_eq!(event.total_tokens, 3);
        assert_eq!(event.token_breakdown.cache_creation_tokens, 3);
        assert_eq!(event.token_breakdown.other_tokens, 0);
    }

    #[test]
    fn parse_opencode_usage_keeps_separate_categories_additive() {
        let row = OpenCodeUsageRow {
            id: "message-test".to_string(),
            session_id: "session-test".to_string(),
            time_created: Some(1_752_109_300_000),
            time_updated: None,
            session_model: Some("claude-sonnet".to_string()),
            data: serde_json::json!({
                "tokens": {
                    "input": 20,
                    "output": 25,
                    "reasoning": 15,
                    "cache": { "read": 80 }
                },
                "time": { "created": 1_752_109_300_000_i64 }
            })
            .to_string(),
            is_session_total: false,
        };

        let event = parse_opencode_usage_row(row).unwrap();

        assert_eq!(event.total_tokens, 140);
        assert_eq!(event.token_breakdown.input_tokens, 20);
        assert_eq!(event.token_breakdown.output_tokens, 25);
        assert_eq!(event.token_breakdown.cache_read_tokens, 80);
        assert_eq!(event.token_breakdown.reasoning_output_tokens, 15);
        assert_eq!(event.token_breakdown.total_tokens, event.total_tokens);
    }

    #[test]
    fn reads_qoder_token_info_without_double_counting_cached_input() {
        let directory = tempfile::tempdir().unwrap();
        let database_path = directory.path().join("local.db");
        let connection = Connection::open(&database_path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE chat_message (
                    id TEXT,
                    session_id TEXT,
                    role TEXT,
                    token_info TEXT,
                    model_info TEXT,
                    gmt_create INTEGER
                );",
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO chat_message (id, session_id, role, token_info, model_info, gmt_create)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    "message-1",
                    "session-1",
                    "assistant",
                    r#"{"prompt_tokens":1200,"cached_tokens":800,"completion_tokens":200}"#,
                    r#"{"model_key":"qoder-max"}"#,
                    1_752_109_300_000_i64,
                ],
            )
            .unwrap();
        drop(connection);

        let stats = build_qoder_usage_stats_from_paths(vec![database_path]).unwrap();

        assert_eq!(stats.total_tokens(), 1_400);
        assert_eq!(stats.total_messages(), 1);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.token_breakdown.input_tokens, 400);
        assert_eq!(stats.token_breakdown.cache_read_tokens, 800);
        assert_eq!(stats.token_breakdown.output_tokens, 200);
        assert_eq!(stats.token_breakdown.total_tokens, 1_400);
        assert_eq!(stats.daily_model_tokens.len(), 1);
        assert_eq!(
            stats
                .daily_model_tokens
                .values()
                .next()
                .and_then(|models| models.get("Qoder / qoder-max")),
            Some(&1_400)
        );
    }

    #[test]
    fn prefixes_qoder_model_labels_to_avoid_cross_provider_merging() {
        assert_eq!(
            qoder_model_label(Some(r#"{"model_key":"auto"}"#)),
            "Qoder / auto"
        );
        assert_eq!(qoder_model_label(None), "Qoder / agent");
    }

    #[test]
    fn estimates_antigravity_transcript_usage_without_persisting_transcript_content() {
        let directory = tempfile::tempdir().unwrap();
        let variant_directory = directory.path().join("antigravity-cli");
        let transcript_path = variant_directory
            .join("brain")
            .join("session-1")
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        fs::create_dir_all(transcript_path.parent().unwrap()).unwrap();
        fs::write(
            variant_directory.join("settings.json"),
            r#"{"model":"Gemini 2.5 Pro"}"#,
        )
        .unwrap();
        fs::write(
            &transcript_path,
            concat!(
                r#"{"type":"USER_INPUT","content":"abcdefgh","created_at":"2026-08-19T00:00:00Z"}"#,
                "\n",
                r#"{"type":"PLANNER_RESPONSE","content":"abcd","thinking":"efgh","created_at":"2026-08-19T00:01:00Z"}"#,
                "\n"
            ),
        )
        .unwrap();

        let stats = build_antigravity_usage_stats_from_files(vec![transcript_path]).unwrap();

        assert_eq!(estimate_antigravity_tokens("abcde"), 2);
        assert_eq!(estimate_antigravity_tokens("中文"), 2);
        assert_eq!(stats.total_tokens(), 0);
        assert_eq!(stats.estimated_tokens, 4);
        assert!(stats.token_data_incomplete);
        assert_eq!(stats.total_messages(), 1);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.token_breakdown.total_tokens, 0);
        assert_eq!(
            stats
                .daily_model_tokens
                .values()
                .next()
                .and_then(|models| models.get("gemini-2.5-pro")),
            None
        );
    }
    #[test]
    fn antigravity_database_replaces_transcript_and_preserves_legacy_fallback() {
        let home = tempfile::tempdir().expect("home");
        let variant = home.path().join("antigravity-cli");
        let db_path = variant.join("conversations/session.db");
        let _db = crate::database::antigravity::tests::create_database(&db_path);
        fs::write(
            variant.join("settings.json"),
            r#"{"model":"Gemini 3.8 Flash"}"#,
        )
        .expect("settings");
        let transcript = |id: &str| {
            let logs = variant
                .join("brain")
                .join(id)
                .join(".system_generated/logs");
            fs::create_dir_all(&logs).expect("logs");
            fs::write(logs.join("transcript_full.jsonl"), concat!(
                r#"{"type":"USER_INPUT","content":"abcdefgh","created_at":"2026-09-15T00:00:00Z"}"#, "\n",
                r#"{"type":"PLANNER_RESPONSE","content":"abcd","created_at":"2026-09-15T00:01:00Z"}"#, "\n"
            )).expect("transcript");
        };
        transcript("session");
        let (stats, estimated, _) = build_antigravity_usage_stats_at(home.path()).expect("stats");
        assert_eq!(stats.total_tokens(), 1130);
        assert_eq!(stats.total_sessions, 1);
        assert_eq!(stats.token_breakdown.cache_read_tokens, 1000);
        assert!(!estimated);
        transcript("legacy");
        let (stats, estimated, _) = build_antigravity_usage_stats_at(home.path()).expect("stats");
        assert_eq!(stats.total_tokens(), 1130);
        assert_eq!(stats.estimated_tokens, 3);
        assert!(stats.token_data_incomplete);
        assert_eq!(stats.total_sessions, 2);
        assert!(estimated);
        assert_eq!(
            stats
                .daily_model_tokens
                .values()
                .flat_map(|models| models.values())
                .sum::<u64>(),
            1130
        );
    }

    #[test]
    #[ignore = "Manually reads local Antigravity usage; prints aggregate counts only"]
    fn antigravity_local_database_diagnostic() {
        let (stats, estimated, incomplete) = build_antigravity_usage_stats().expect("local usage");
        println!("Antigravity: tokens={}, cache={}, sessions={}, generations={}, estimated={}, incomplete={}",
            stats.total_tokens(), stats.token_breakdown.cache_read_tokens, stats.total_sessions,
            stats.total_messages(), estimated, incomplete);
        assert_eq!(stats.total_tokens(), stats.token_breakdown.total_tokens);
    }
}
