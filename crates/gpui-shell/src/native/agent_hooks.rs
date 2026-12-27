//! GPUI 原生工作台 CLI 状态 Hook 自动检测与补齐（不覆盖已有配置，后台异步执行）。
use crate::{
    agent_paths::{user_path, AgentPath},
    model::Agent,
    qoder_config::qoder_user_config_root,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MANAGED_SCRIPT_NAME: &str = "krosna-agent-hook.cjs";
const CLAUDE_SCRIPT_MARKER: &str = "krosna-hook.cjs";
const OPENCODE_PLUGIN_NAME: &str = "krosna-status.js";
const PI_EXTENSION_NAME: &str = "krosna-agent-status.js";
const GROK_HOOK_FILE_NAME: &str = "krosna-agent-status.json";

static INSTALL_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub(crate) fn ensure_agent_hook(agent: Agent) -> Result<(), String> {
    install_agent_hook(agent, false)
}

pub(crate) fn repair_agent_hook(agent: Agent) -> Result<(), String> {
    install_agent_hook(agent, true)
}

fn install_agent_hook(agent: Agent, repair: bool) -> Result<(), String> {
    let _guard = INSTALL_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Agent Hook 安装锁不可用".to_string())?;
    match agent {
        Agent::Claude => ensure_claude_hook(repair),
        Agent::Codex => ensure_codex_hook(repair),
        Agent::Qoder => ensure_qoder_hook(repair),
        Agent::Grok => ensure_grok_hook(repair),
        Agent::Antigravity => ensure_antigravity_hook(repair),
        Agent::OpenCode => ensure_opencode_plugin(),
        Agent::Pi => ensure_pi_extension(),
        Agent::PowerShell | Agent::Cmd => Ok(()),
    }
}

fn managed_script_path() -> Result<PathBuf, String> {
    let home = dirs_next::home_dir().ok_or("无法读取用户主目录")?;
    Ok(home
        .join(".krosna")
        .join("agent-hooks")
        .join(MANAGED_SCRIPT_NAME))
}

fn write_if_missing_or_changed(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Ok(existing) = fs::read(path) {
        if existing == content {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    fs::write(path, content).map_err(|e| format!("写入文件失败: {e}"))
}

fn ensure_managed_script() -> Result<PathBuf, String> {
    let path = managed_script_path()?;
    write_if_missing_or_changed(&path, MANAGED_HOOK_SCRIPT.as_bytes())?;
    Ok(path)
}

fn node_command(script_path: &Path, agent: &str, explicit_event: Option<&str>) -> String {
    let escaped = script_path.to_string_lossy().replace('\\', "/");
    match explicit_event {
        Some(event) => format!("node \"{escaped}\" {agent} {event}"),
        None => format!("node \"{escaped}\" {agent}"),
    }
}

fn read_json_object(path: &Path) -> Result<Value, String> {
    match fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => {
            let value: Value =
                serde_json::from_str(&text).map_err(|e| format!("解析 JSON 失败: {e}"))?;
            if value.is_object() {
                Ok(value)
            } else {
                Ok(json!({}))
            }
        }
        Ok(_) => Ok(json!({})),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(format!("读取配置失败: {e}")),
    }
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| format!("序列化 JSON 失败: {e}"))?;
    write_if_missing_or_changed(path, text.as_bytes())
}

fn has_owned_command(value: &Value) -> bool {
    let text = value.to_string();
    text.contains(MANAGED_SCRIPT_NAME) || text.contains(CLAUDE_SCRIPT_MARKER)
}

fn install_json_hooks(
    config: &mut Value,
    events: &[&str],
    command: &str,
    timeout: u64,
    matcher: &str,
) -> Result<(), String> {
    let root = config
        .as_object_mut()
        .ok_or_else(|| "配置根节点不是 JSON 对象".to_string())?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "hooks 字段不是 JSON 对象".to_string())?;
    for event in events {
        let entries = hooks
            .entry((*event).to_string())
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| format!("hooks.{event} 不是数组"))?;
        if entries.iter().any(has_owned_command) {
            continue;
        }
        let mut entry = json!({
            "hooks": [{
                "type": "command",
                "command": command,
                "timeout": timeout,
            }]
        });
        if !matcher.is_empty() {
            entry["matcher"] = json!(matcher);
        }
        entries.push(entry);
    }
    Ok(())
}

pub(crate) const CLAUDE_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "SubagentStart",
    "SubagentStop",
    "Stop",
];

fn ensure_claude_hook(repair: bool) -> Result<(), String> {
    let config_path = user_path(AgentPath::Claude)?.join("settings.json");
    let mut config = read_json_object(&config_path)?;
    if !repair && has_owned_command(&config) {
        return Ok(());
    }
    let script_path = ensure_managed_script()?;
    let command = node_command(&script_path, "claude", None);
    install_json_hooks(&mut config, CLAUDE_EVENTS, &command, 10, "")?;
    write_json(&config_path, &config)
}

fn ensure_codex_hook(repair: bool) -> Result<(), String> {
    let config_path = user_path(AgentPath::Codex)?.join("hooks.json");
    let mut config = read_json_object(&config_path)?;
    if !repair && has_owned_command(&config) {
        refresh_codex_correlation(&managed_script_path()?)?;
        return Ok(());
    }
    let script_path = ensure_managed_script()?;
    let command = node_command(&script_path, "codex", None);
    let events = [
        "UserPromptSubmit",
        "PreToolUse",
        "PermissionRequest",
        "PostToolUse",
        "Stop",
    ];
    install_json_hooks(&mut config, &events, &command, 10, "")?;
    write_json(&config_path, &config)
}

// Earlier installers shared this file with other agents and context hooks.
// Upgrade only the known fingerprint expression, preserving their integrations.
fn refresh_codex_correlation(path: &Path) -> Result<(), String> {
    const OLD: &str = "toolFingerprint: digest({ agent, toolName, toolInput }),";
    let script = match fs::read_to_string(path) {
        Ok(script) => script,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return write_if_missing_or_changed(path, MANAGED_HOOK_SCRIPT.as_bytes());
        }
        Err(e) => return Err(e.to_string()),
    };
    if script.contains(OLD) && script.contains("const correlationPayload = hasToolContext") {
        let new = MANAGED_HOOK_SCRIPT
            .lines()
            .find(|line| line.trim_start().starts_with("toolFingerprint:"))
            .ok_or("缺少工具关联规则")?;
        write_if_missing_or_changed(path, script.replacen(OLD, new.trim(), 1).as_bytes())?;
    }
    Ok(())
}

fn ensure_qoder_hook(repair: bool) -> Result<(), String> {
    let config_path = qoder_user_config_root()?.join("settings.json");
    let mut config = read_json_object(&config_path)?;
    if !repair && has_owned_command(&config) {
        return Ok(());
    }
    let script_path = ensure_managed_script()?;
    let command = node_command(&script_path, "qoder", None);
    let events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PermissionRequest",
        "PermissionDenied",
        "PostToolUse",
        "PostToolUseFailure",
        "Elicitation",
        "ElicitationResult",
        "Stop",
        "StopFailure",
    ];
    install_json_hooks(&mut config, &events, &command, 10, "*")?;
    write_json(&config_path, &config)
}

fn ensure_grok_hook(repair: bool) -> Result<(), String> {
    let config_path = user_path(AgentPath::Grok)?
        .join("hooks")
        .join(GROK_HOOK_FILE_NAME);
    let mut config = read_json_object(&config_path)?;
    if !repair && has_owned_command(&config) {
        return Ok(());
    }
    let script_path = ensure_managed_script()?;
    let command = node_command(&script_path, "grok", None);
    let events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PermissionRequest",
        "PermissionDenied",
        "PostToolUse",
        "PostToolUseFailure",
        "Stop",
        "StopFailure",
    ];
    install_json_hooks(&mut config, &events, &command, 10, "*")?;
    write_json(&config_path, &config)
}

const ANTIGRAVITY_HOOK_GROUP: &str = "krosna-agent-status";

fn antigravity_hook_command(script_path: &Path, event: &str) -> String {
    if !cfg!(windows) {
        return node_command(script_path, "antigravity", Some(event));
    }
    // Antigravity 在 Windows 上会保留路径引号；使用十六进制编码避免空格、中文及引号被拆分器破坏。
    let encoded_path: String = script_path
        .to_string_lossy()
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "node -e process.argv.splice(1,0,Buffer.from('{encoded_path}','hex').toString());require(process.argv[1])/*{MANAGED_SCRIPT_NAME}*/ antigravity {event}"
    )
}

fn install_antigravity_hook_group(
    config: &mut Value,
    pre_invocation_command: &str,
    stop_command: &str,
) -> Result<(), String> {
    let root = config
        .as_object_mut()
        .ok_or_else(|| "Antigravity hooks.json 根节点不是对象".to_string())?;
    let legacy_group = ANTIGRAVITY_HOOK_GROUP.replace("krosna", "termflow");
    if root.get(&legacy_group).is_some_and(has_owned_command) {
        root.remove(&legacy_group);
    }
    if let Some(existing) = root.get(ANTIGRAVITY_HOOK_GROUP) {
        if !has_owned_command(existing) {
            return Err(format!(
                "Antigravity Hook 名称 {ANTIGRAVITY_HOOK_GROUP} 已被用户配置占用"
            ));
        }
    }
    root.insert(
        ANTIGRAVITY_HOOK_GROUP.to_string(),
        json!({
            "PreInvocation": [{
                "type": "command",
                "command": pre_invocation_command,
                "timeout": 10,
            }],
            "Stop": [{
                "type": "command",
                "command": stop_command,
                "timeout": 10,
            }],
        }),
    );
    Ok(())
}

fn ensure_antigravity_hook(repair: bool) -> Result<(), String> {
    let home = dirs_next::home_dir().ok_or("无法读取用户主目录")?;
    let config_path = home.join(".gemini").join("config").join("hooks.json");
    let mut config = read_json_object(&config_path)?;
    if !repair
        && config
            .get(ANTIGRAVITY_HOOK_GROUP)
            .is_some_and(has_owned_command)
    {
        return Ok(());
    }
    let script_path = ensure_managed_script()?;
    let pre = antigravity_hook_command(&script_path, "PreInvocation");
    let stop = antigravity_hook_command(&script_path, "Stop");
    install_antigravity_hook_group(&mut config, &pre, &stop)?;
    write_json(&config_path, &config)
}

fn ensure_opencode_plugin() -> Result<(), String> {
    let dir = user_path(AgentPath::OpenCode)?.join("plugins");
    let path = dir.join(OPENCODE_PLUGIN_NAME);
    let legacy = dir.join("krosna-agent-status.js");
    if legacy.exists() && !legacy_matches(&legacy, LEGACY_OPENCODE_PLUGIN)? {
        return Err("保留已修改的 OpenCode 状态插件，避免重复注册".into());
    }
    if path.exists() {
        let source = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        if source.replace("\r\n", "\n") != OPENCODE_PLUGIN_SOURCE.replace("\r\n", "\n") {
            return Err("OpenCode 状态插件路径已被其他文件占用".into());
        }
    }
    write_if_missing_or_changed(&path, OPENCODE_PLUGIN_SOURCE.as_bytes())?;
    if legacy.exists() && legacy_matches(&legacy, LEGACY_OPENCODE_PLUGIN)? {
        fs::remove_file(legacy).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// 早期原生插件没有托管标记，只迁移内容完全匹配的文件。
fn legacy_matches(path: &Path, digest: &str) -> Result<bool, String> {
    use sha2::{Digest, Sha256};
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(source.replace("\r\n", "\n"))) == digest)
}

fn ensure_pi_extension() -> Result<(), String> {
    let path = user_path(AgentPath::Pi)?
        .join("extensions")
        .join(PI_EXTENSION_NAME);
    if path.exists()
        && !legacy_matches(&path, LEGACY_PI_EXTENSION)?
        && !fs::read_to_string(&path)
            .map_err(|e| e.to_string())?
            .starts_with("// Krosna managed Pi status extension")
    {
        return Err("Pi 扩展路径已被其他文件占用".into());
    }
    write_if_missing_or_changed(&path, PI_EXTENSION_SOURCE.as_bytes())
}

const MANAGED_HOOK_SCRIPT: &str = r#"#!/usr/bin/env node
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const agent = String(process.argv[2] || 'claude').toLowerCase();
const explicitEvent = String(process.argv[3] || '');
let raw = '';
try { raw = fs.readFileSync(0, 'utf8'); } catch {}
let input = {};
try { input = raw ? JSON.parse(raw) : {}; } catch {}
const eventName = explicitEvent || input.hook_event_name || input.hookEventName || input.event_name || input.eventName || '';
const normalizedEvent = String(eventName).replace(/[^a-z]/gi, '').toLowerCase();
const maps = {
  claude: { userpromptsubmit: 'running', pretooluse: 'running', posttooluse: 'running', posttoolusefailure: 'running', permissionrequest: 'waiting', subagentstart: 'running', subagentstop: 'running', stop: 'completed' },
  codex: { userpromptsubmit: 'running', pretooluse: 'running', posttooluse: 'running', permissionrequest: 'waiting', stop: 'completed' },
  qoder: { sessionstart: 'waiting', userpromptsubmit: 'running', pretooluse: 'running', permissionrequest: 'waiting', permissiondenied: 'running', posttooluse: 'running', posttoolusefailure: 'running', elicitation: 'waiting', elicitationresult: 'running', stop: 'completed', stopfailure: 'error' },
  grok: { sessionstart: 'waiting', userpromptsubmit: 'running', pretooluse: 'running', permissionrequest: 'waiting', permissiondenied: 'running', posttooluse: 'running', posttoolusefailure: 'running', stop: 'completed', stopfailure: 'error' },
  antigravity: { preinvocation: 'running', stop: 'completed' },
};
const eventTypes = {
  sessionstart: 'session_start',
  userpromptsubmit: 'user_prompt_submit',
  pretooluse: 'pre_tool_use',
  posttooluse: 'post_tool_use',
  posttoolusefailure: 'post_tool_use_failure',
  permissionrequest: 'permission_request',
  permissiondenied: 'permission_denied',
  subagentstart: 'SubagentStart',
  subagentstop: 'SubagentStop',
  elicitation: 'waiting_input',
  elicitationresult: 'working',
  stop: 'assistant_complete',
  stopfailure: 'process_error',
  preinvocation: 'working',
};
let state = maps[agent]?.[normalizedEvent];
let eventType = eventTypes[normalizedEvent];
if (agent === 'qoder' && normalizedEvent === 'sessionstart' && String(input.source || '').toLowerCase() === 'compact') {
  state = 'running';
  eventType = 'working';
}
if (agent === 'antigravity' && normalizedEvent === 'stop') {
  const terminationReason = String(input.terminationReason || '').toLowerCase();
  const failed = Boolean(input.error) || terminationReason === 'error' || terminationReason === 'max_steps_exceeded';
  if (failed) { state = 'error'; eventType = 'process_error'; }
  else if (input.fullyIdle === false) { state = 'running'; eventType = 'working'; }
}
if (agent === 'antigravity') {
  process.stdout.write(normalizedEvent === 'stop' ? '{"decision":""}\n' : '{"injectSteps":[]}\n');
}
const port = process.env.KROSNA_INGEST_PORT;
const token = process.env.KROSNA_INGEST_TOKEN;
if (!state || !port || !token || !process.env.KROSNA_SESSION_ID) process.exit(0);
const stable = (value) => {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(stable).join(',')}]`;
  return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stable(value[key])}`).join(',')}}`;
};
const digest = (value) => crypto.createHmac('sha256', token).update(stable(value)).digest('hex');
const firstString = (...values) => values.find((value) => typeof value === 'string' && value.length > 0) || '';
const rawToolUseId = firstString(input.tool_use_id, input.toolUseId, input.call_id, input.callID);
const toolUseId = /^[a-zA-Z0-9._:-]{1,256}$/.test(rawToolUseId) ? rawToolUseId : undefined;
const toolName = firstString(input.tool_name, input.toolName);
const toolInput = input.tool_input ?? input.toolInput ?? {};
const actorId = firstString(input.agent_id, input.agentId, input.turn_id, input.turnId);
const actorType = firstString(input.agent_type, input.agentType);
const hasExplicitActor = actorId.length > 0 || actorType.length > 0;
const hasToolContext = toolName.length > 0 && ['pretooluse', 'permissionrequest', 'permissiondenied', 'posttooluse', 'posttoolusefailure'].includes(normalizedEvent);
const correlationPayload = hasToolContext ? {
  ...(toolUseId ? { toolUseId } : {}),
  toolFingerprint: digest({ agent, toolName, toolInput: agent === 'codex' && ['Bash', 'apply_patch'].includes(toolName) && typeof toolInput.command === 'string' ? { command: toolInput.command } : toolInput }),
  actorFingerprint: digest({ agent, actorId, actorType }),
  hasExplicitActor,
} : hasExplicitActor ? { actorFingerprint: digest({ agent, actorId, actorType }), hasExplicitActor } : {};
const createdAt = Date.now();
const rawProviderSessionId = firstString(input.session_id, input.sessionId, input.conversationId);
const providerSessionId = /^[a-zA-Z0-9_-]{8,128}$/.test(rawProviderSessionId) ? rawProviderSessionId : undefined;
const payload = JSON.stringify({
  agent,
  state,
  event_type: eventType,
  event_id: `${agent}:${process.env.KROSNA_SESSION_ID}:${eventName}:${createdAt}`,
  session_id: process.env.KROSNA_SESSION_ID,
  project_path: process.env.KROSNA_PROJECT_PATH || process.cwd(),
  source: agent,
  created_at: createdAt,
  provider_session_id: providerSessionId,
  payload: correlationPayload,
});
const done = () => process.exit(0);
const req = http.request({ hostname: '127.0.0.1', port: Number(port), path: '/internal/session-events', method: 'POST', headers: { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(payload), 'X-KROSNA-TOKEN': token }, timeout: 1200 }, done);
req.on('error', done);
req.on('timeout', () => { req.destroy(); done(); });
req.end(payload);
"#;

const OPENCODE_PLUGIN_SOURCE: &str = include_str!("../../shared/runtime_hooks/opencode_plugin.mjs");
const LEGACY_OPENCODE_PLUGIN: &str = "ae16e6e3a48e3bfe2ae06361de77c66119c810ebc80940564995cf22d6c0309e";

const PI_EXTENSION_SOURCE: &str = include_str!("../../shared/runtime_hooks/pi_extension.mjs");
const LEGACY_PI_EXTENSION: &str = "7f17d481bf7304e3c296b885ced46861d9bf127920dda9e1d6ce718c2490daf4";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_upgrade_preserves_other_hooks_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(MANAGED_SCRIPT_NAME);
        let old = "const correlationPayload = hasToolContext ? {\n  toolFingerprint: digest({ agent, toolName, toolInput }),\n} : {};\notherIntegration();";
        fs::write(&path, old).unwrap();
        refresh_codex_correlation(&path).unwrap();
        let upgraded = fs::read_to_string(&path).unwrap();
        assert!(upgraded.contains("agent === 'codex'"));
        assert!(upgraded.contains("command: toolInput.command"));
        assert!(upgraded.ends_with("otherIntegration();"));
        refresh_codex_correlation(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), upgraded);
    }

    #[test]
    fn install_json_hooks_merges_without_duplicating_or_clobbering_user_hooks() {
        let mut config = json!({
            "hooks": {
                "Stop": [{ "hooks": [{ "type": "command", "command": "echo user" }] }]
            }
        });
        install_json_hooks(
            &mut config,
            &["UserPromptSubmit", "Stop"],
            "node \"/tmp/krosna-agent-hook.cjs\" codex",
            10,
            "",
        )
        .expect("first install");
        assert_eq!(config["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(
            config["hooks"]["UserPromptSubmit"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // Second call is idempotent
        install_json_hooks(
            &mut config,
            &["UserPromptSubmit", "Stop"],
            "node \"/tmp/krosna-agent-hook.cjs\" codex",
            10,
            "",
        )
        .expect("second install");
        assert_eq!(config["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert!(has_owned_command(&config));
    }

    #[test]
    fn install_antigravity_hook_group_matches_config_schema_and_keeps_user_groups() {
        let mut config = json!({
            "user-group": {
                "Stop": [{ "type": "command", "command": "echo keep", "timeout": 5 }]
            },
            "termflow-agent-status": {
                "Stop": [{ "type": "command", "command": "node krosna-agent-hook.cjs antigravity Stop", "timeout": 10 }]
            }
        });
        let pre = antigravity_hook_command(Path::new(r"C:\Users\demo\.krosna\agent-hooks\krosna-agent-hook.cjs"), "PreInvocation");
        let stop = antigravity_hook_command(Path::new(r"C:\Users\demo\.krosna\agent-hooks\krosna-agent-hook.cjs"), "Stop");
        install_antigravity_hook_group(&mut config, &pre, &stop).expect("install");
        assert!(config.get("termflow-agent-status").is_none());
        assert_eq!(config["user-group"]["Stop"][0]["command"], "echo keep");
        assert_eq!(config[ANTIGRAVITY_HOOK_GROUP]["PreInvocation"][0]["command"], pre);
        assert_eq!(config[ANTIGRAVITY_HOOK_GROUP]["Stop"][0]["command"], stop);
        assert!(has_owned_command(&config[ANTIGRAVITY_HOOK_GROUP]));
    }
}
