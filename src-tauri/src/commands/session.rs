use crate::hook_ingest::HookStatusRuntime;
use crate::path_utils::normalize_input_path;
use crate::pty::{
    check_claude_ready_in_shell, find_claude_exe, kill_stale_claude_processes, PtyManager,
};
use log::warn;
use serde::Serialize;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State, WebviewWindow};

#[path = "session_title.rs"]
mod title_generation;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeCliInfo {
    pub available: bool,
    pub version: Option<String>,
    pub executable_path: Option<String>,
    pub checked_at: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentHookConfigurationFailedPayload {
    session_id: String,
    agent_id: String,
    error: String,
}

// 修复 H-02: 原 `launch_session` 命令存在命令注入漏洞(SEC-001):
//   format!("cd /d \"{}\" && ...", path) 直接把用户输入拼到 cmd /k 字符串,
//   含 `"`、`&`、`|`、`;` 的路径可逃逸引号执行任意命令。
// 该函数是遗留死代码(全项目无调用方),已删除。请改用安全的 `spawn_pty`。

/// 创建嵌入式 PTY 会话
#[tauri::command]
pub async fn spawn_pty(
    session_id: String,
    path: String,
    window: WebviewWindow,
    manager: State<'_, Arc<PtyManager>>,
    database: State<'_, Arc<crate::database::Database>>,
    resume: Option<bool>,
    skip_permissions: Option<bool>,
    startup_command: Option<String>,
    initial_prompt: Option<String>,
    shell_type: Option<String>,
    claude_effort: Option<String>,
    agent_id: Option<String>,
    working_directory: Option<String>,
    runtime_metadata: Option<crate::runtime_output::RuntimeTerminalMetadata>,
) -> Result<(), String> {
    if path.is_empty() {
        return Err("项目路径不能为空".into());
    }
    if let Some(directory) = working_directory.as_deref() {
        let root = std::fs::canonicalize(&path).map_err(|error| error.to_string())?;
        let directory = std::fs::canonicalize(directory).map_err(|error| error.to_string())?;
        if !directory.is_dir() || !directory.starts_with(&root) {
            return Err("终端工作目录必须位于项目内".into());
        }
        if !matches!(agent_id.as_deref(), Some("powershell" | "cmd")) {
            return Err("自定义工作目录仅支持普通终端".into());
        }
    }
    // Shell sessions do not support Agent status hooks.  Do not attempt their
    // configuration here, otherwise a successful PowerShell/CMD launch emits a
    // misleading "Hook unavailable" warning to the user.
    if let Some(agent_id) = agent_id
        .as_deref()
        .filter(|agent_id| super::agent_hooks::supports_agent_status_hook(agent_id))
    {
        let hook_error =
            match super::agent_hooks::ensure_agent_status_hook_blocking(agent_id.to_string()) {
                Ok(status) if !status.configured => Some(status.detail.unwrap_or_else(|| {
                    format!("Hook 配置未通过完整性检查：{}", status.config_path)
                })),
                Ok(_) => None,
                Err(error) => Some(error),
            };
        if let Some(error) = hook_error {
            // Status integration is best-effort and must never prevent the terminal from opening.
            warn!("failed to configure {agent_id} status hook: {error}");
            let _ = window.app_handle().emit(
                "agent-hook-configuration-failed",
                AgentHookConfigurationFailedPayload {
                    session_id: session_id.clone(),
                    agent_id: agent_id.to_string(),
                    error,
                },
            );
        }
    }
    let network_proxy = super::network_proxy::load_resolved_proxy(&database)?;
    let manager = manager.inner().clone();
    let spawned_session_id = session_id.clone();
    let result = manager.spawn(
        spawned_session_id.clone(),
        path,
        window,
        resume.unwrap_or(false),
        skip_permissions.unwrap_or(false),
        startup_command,
        initial_prompt,
        shell_type.as_deref().unwrap_or("powershell"),
        claude_effort,
        agent_id,
        network_proxy,
        working_directory,
        runtime_metadata,
    );
    match result {
        Ok(Some(control)) => {
            let delivery = tauri::async_runtime::spawn_blocking(move || control.deliver())
                .await
                .map_err(|error| format!("OpenCode 本地控制任务失败: {error}"))
                .and_then(|result| result);
            if let Err(error) = delivery {
                manager.close(&spawned_session_id);
                Err(format!("OpenCode 无法接收完整初始提问: {error}"))
            } else {
                Ok(())
            }
        }
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    }
}

/// 在创建会话前检查 Claude Code 是否可用
#[tauri::command]
pub async fn check_claude_ready() -> Result<(), String> {
    crate::commands::run_background_task("check_claude_ready", move || {
        check_claude_ready_blocking()
    })
    .await
}

pub fn check_claude_ready_blocking() -> Result<(), String> {
    check_claude_ready_in_shell()
}

#[tauri::command]
pub async fn get_claude_cli_info() -> Result<ClaudeCliInfo, String> {
    super::run_background_task("get_claude_cli_info", || Ok(get_claude_cli_info_blocking())).await
}

fn get_claude_cli_info_blocking() -> ClaudeCliInfo {
    let checked_at = current_timestamp_ms();
    let executable_path = find_claude_exe().ok();

    match run_claude_version_command() {
        Ok(version) => ClaudeCliInfo {
            available: true,
            version: Some(version),
            executable_path,
            checked_at,
            error: None,
        },
        Err(error) => ClaudeCliInfo {
            available: false,
            version: None,
            executable_path,
            checked_at,
            error: Some(error),
        },
    }
}

/// 同步下方运行面板的当前任务，供智能体理解“下面的报错”。
#[tauri::command]
pub fn set_runtime_runner_context(
    project_path: String,
    session_id: Option<String>,
    manager: State<'_, Arc<PtyManager>>,
) {
    manager
        .runtime_context
        .select_runner(&project_path, session_id);
}

/// 向 PTY 写入数据
#[tauri::command]
pub async fn pty_input(
    session_id: String,
    data: String,
    interactive: Option<bool>,
    manager: State<'_, Arc<PtyManager>>,
) -> Result<(), String> {
    let (_, _, input) = manager.prepare_input(&session_id)?;
    input.write_async(data, interactive.unwrap_or_default()).await
}

/// Clear a permission/input wait only when the renderer's baseline still
/// matches the backend guard. A newer provider event always wins the race.
#[tauri::command]
pub fn infer_agent_user_response(
    session_id: String,
    baseline_revision: u64,
    expected_event_type: String,
    runtime: State<'_, Arc<HookStatusRuntime>>,
) -> Option<u64> {
    runtime.infer_user_response(&session_id, baseline_revision, expected_event_type.as_str())
}

/// 终端已确认中断；仅补齐仍停留在同一运行版本的 Hook 状态，不发送完成通知。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInterruptResult {
    revision: u64,
    created_at: i64,
}

#[tauri::command]
pub fn infer_agent_interrupt(
    session_id: String,
    baseline_revision: Option<u64>,
    manager: State<'_, Arc<PtyManager>>,
    runtime: State<'_, Arc<HookStatusRuntime>>,
) -> Option<AgentInterruptResult> {
    let (_, agent_id) = manager.session_context(&session_id)?;
    if !super::agent_hooks::supports_agent_status_hook(&agent_id) {
        return None;
    }
    runtime.infer_interrupt(&session_id, baseline_revision)
        .map(|(revision, created_at)| AgentInterruptResult { revision, created_at })
}

/// 只返回真实模型结果；失败原因交给前端保存和重试，禁止把兜底冒充成功。
#[tauri::command]
pub async fn generate_session_title(
    prompt: String,
    path: String,
    session_kind: Option<String>,
) -> Result<String, String> {
    if session_kind.as_deref() == Some("terminal") {
        return sanitize_fallback_session_title(&prompt, false)
            .ok_or_else(|| "无法从当前输入提炼标题".to_string());
    }
    let key = title_generation::request_key(&prompt, &path);
    title_generation::generate_once(key, move || {
        resolve_generated_session_title(run_ai_title_generation(&prompt, &path))
    })
    .await
}

fn resolve_generated_session_title(result: Result<String, String>) -> Result<String, String> {
    let output = result?;
    sanitize_ai_session_title(&output).ok_or_else(|| "Claude 返回了无效标题".to_string())
}

/// 当前窗口订阅 PTY 输出，并共享解析确认额度。
#[tauri::command]
pub fn pty_output_subscribe(window: tauri::WebviewWindow, subscription_id: String, manager: State<'_, Arc<PtyManager>>) -> Result<(), String> {
    manager.output.subscribe_output(window.label(), subscription_id)
}

#[tauri::command]
pub fn pty_output_unsubscribe(window: tauri::WebviewWindow, subscription_id: String, manager: State<'_, Arc<PtyManager>>) {
    manager.output.unsubscribe_output(window.label(), Some(&subscription_id));
}

#[tauri::command]
pub fn pty_output_ack(window: tauri::WebviewWindow, subscription_id: String, delivery_id: u64, manager: State<'_, Arc<PtyManager>>) {
    manager.output.acknowledge_output(window.label(), &subscription_id, delivery_id);
}

#[tauri::command]
pub fn pty_resize(
    session_id: String,
    rows: u16,
    cols: u16,
    expected_instance_id: Option<u64>,
    manager: State<'_, Arc<PtyManager>>,
) -> Result<(), String> {
    manager.resize(&session_id, rows, cols, expected_instance_id)
}

#[tauri::command]
pub fn pty_get_size(
    session_id: String,
    manager: State<'_, Arc<PtyManager>>,
) -> Result<Option<crate::pty::PtyGridSize>, String> {
    manager.get_size(&session_id)
}

/// 关闭 PTY 会话
#[tauri::command]
pub fn close_pty(session_id: String, manager: State<'_, Arc<PtyManager>>) {
    manager.close(&session_id);
}

/// 清理残留的 claude 进程（用于会话恢复前）
#[tauri::command]
pub async fn cleanup_stale_sessions() -> Result<(), String> {
    crate::commands::run_background_task("cleanup_stale_sessions", move || {
        cleanup_stale_sessions_blocking()
    })
    .await
}

pub fn cleanup_stale_sessions_blocking() -> Result<(), String> {
    kill_stale_claude_processes()
}

/// 仅清理指定会话的残留进程（不影响其他项目的会话）
#[tauri::command]
pub fn cleanup_session_process(session_id: String, manager: State<'_, Arc<PtyManager>>) {
    manager.cleanup_session_process(&session_id);
}

/// 检查会话是否活跃
#[tauri::command]
pub fn is_session_active(session_id: String, manager: State<'_, Arc<PtyManager>>) -> bool {
    manager.is_session_active(&session_id)
}

/// 在系统文件管理器中打开指定路径
#[tauri::command]
pub fn open_in_explorer(path: String) -> Result<(), String> {
    let target = normalize_input_path(path.trim());
    if !target.exists() {
        return Err("目标路径不存在".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new("explorer.exe");
        if target.is_file() {
            // Keep the switch and target as separate arguments. Passing them as
            // one quoted argument makes Explorer ignore `/select,` for paths
            // containing spaces or non-ASCII characters, opening only the folder.
            command.arg("/select,").arg(&target);
        } else {
            command.arg(target);
        }

        command
            .spawn()
            .map_err(|e| format!("打开文件管理器失败: {}", e))?;
    }

    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("open");
        if target.is_file() {
            command.arg("-R").arg(&target);
        } else {
            command.arg(&target);
        }

        command
            .spawn()
            .map_err(|e| format!("打开文件管理器失败: {}", e))?;
    }

    #[cfg(target_os = "linux")]
    {
        let reveal_target = if target.is_file() {
            target.parent().unwrap_or(&target)
        } else {
            &target
        };

        Command::new("xdg-open")
            .arg(reveal_target)
            .spawn()
            .map_err(|e| format!("打开文件管理器失败: {}", e))?;
    }

    Ok(())
}

/// 使用系统关联应用打开指定路径
#[tauri::command]
pub fn open_in_associated_application(path: String) -> Result<(), String> {
    let target = normalize_input_path(path.trim());
    if !target.exists() {
        return Err("目标路径不存在".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("使用关联应用打开失败: {}", e))?;
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("使用关联应用打开失败: {}", e))?;
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&target)
            .spawn()
            .map_err(|e| format!("使用关联应用打开失败: {}", e))?;
    }

    Ok(())
}

fn run_ai_title_generation(prompt: &str, path: &str) -> Result<String, String> {
    let claude_path = find_claude_exe()?;
    let title_prompt = build_session_title_prompt(prompt);

    let mut command = build_claude_print_command(&claude_path, &title_prompt);
    if !path.trim().is_empty() {
        command.current_dir(path.trim());
    }

    let output = run_command_with_timeout(command, Duration::from_secs(60))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Claude 标题提炼失败".to_string()
        } else {
            stderr
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Err("Claude 未返回标题".to_string());
    }

    Ok(stdout)
}

fn run_claude_version_command() -> Result<String, String> {
    let claude_path = find_claude_exe()?;
    let mut command = build_cli_command(&claude_path);
    command.arg("--version");

    let output = command
        .output()
        .map_err(|e| format!("无法读取 Claude 版本: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "claude --version 执行失败".to_string()
        });
    }

    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if version.is_empty() {
        Err("Claude 版本输出为空".to_string())
    } else {
        Ok(version)
    }
}

fn build_claude_print_command(claude_path: &str, prompt: &str) -> Command {
    let mut command = build_cli_command(claude_path);

    command
        .arg("-p")
        .arg(prompt)
        .arg("--output-format")
        .arg("text")
        .arg("--max-turns")
        .arg("1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    command
}

include!("session_title_text.rs");
include!("session_title_cli.rs");

fn current_timestamp_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
mod tests {

    #[test]
    fn title_generation_preserves_cli_failure_instead_of_returning_fallback() {
        assert_eq!(
            super::resolve_generated_session_title(Err("Claude 标题提炼超时".into())),
            Err("Claude 标题提炼超时".into())
        );
    }

    #[test]
    fn title_generation_rejects_invalid_output_and_accepts_real_title() {
        assert!(super::resolve_generated_session_title(Ok(String::new())).is_err());
        assert_eq!(
            super::resolve_generated_session_title(Ok("标题：登录流程修复".into())),
            Ok("登录流程修复".into())
        );
    }

    #[test]
    fn title_generation_prompt_requires_a_semantic_summary() {
        let prompt = super::build_session_title_prompt("帮我看看开发、调试、代码修改");

        assert!(prompt.contains("语义概括"));
        assert!(prompt.contains("不是用户原话的节选、复制或简单调换词序"));
        assert!(prompt.contains("开发调试与代码修改"));
    }
    use super::*;

    // ── truncate_title_at_boundary ──

    #[test]
    fn test_truncate_chars_within_limit() {
        assert_eq!(truncate_title_at_boundary("hello", 10), "hello");
    }

    #[test]
    fn test_truncate_chars_exact_limit() {
        assert_eq!(truncate_title_at_boundary("hello", 5), "hello");
    }

    #[test]
    fn test_truncate_chars_prefers_word_boundary() {
        assert_eq!(truncate_title_at_boundary("hello world again", 8), "hello");
    }

    #[test]
    fn test_truncate_chars_empty() {
        assert_eq!(truncate_title_at_boundary("", 5), "");
    }

    #[test]
    fn test_truncate_chars_unicode() {
        assert_eq!(truncate_title_at_boundary("你好世界", 2), "你好");
    }

    // ── strip_spoken_prefix ──

    #[test]
    fn test_strip_spoken_prefix_removes_common_prefixes() {
        assert_eq!(strip_spoken_prefix("帮我写代码"), Some("写代码"));
        assert_eq!(strip_spoken_prefix("请帮我修复bug"), Some("修复bug"));
        assert_eq!(strip_spoken_prefix("我想学习Rust"), Some("学习Rust"));
        assert_eq!(strip_spoken_prefix("如何实现登录"), Some("实现登录"));
        assert_eq!(strip_spoken_prefix("怎么配置环境"), Some("配置环境"));
        assert_eq!(strip_spoken_prefix("为什么报错"), Some("报错"));
    }

    #[test]
    fn test_strip_spoken_prefix_returns_none_for_no_prefix() {
        assert_eq!(strip_spoken_prefix("实现登录功能"), None);
        assert_eq!(strip_spoken_prefix("修复bug"), None);
    }

    // ── is_allowed_title_char ──

    #[test]
    fn test_is_allowed_title_char_basic() {
        assert!(is_allowed_title_char('a'));
        assert!(is_allowed_title_char('Z'));
        assert!(is_allowed_title_char('0'));
        assert!(is_allowed_title_char(' '));
        assert!(is_allowed_title_char('-'));
        assert!(is_allowed_title_char('_'));
        assert!(is_allowed_title_char('/'));
        assert!(is_allowed_title_char('&'));
        assert!(is_allowed_title_char('+'));
        assert!(is_allowed_title_char('.'));
        assert!(is_allowed_title_char('#'));
        assert!(is_allowed_title_char(':'));
        assert!(is_allowed_title_char('%'));
    }

    #[test]
    fn test_is_allowed_title_char_chinese() {
        assert!(is_allowed_title_char('你'));
        assert!(is_allowed_title_char('好'));
    }

    #[test]
    fn test_is_allowed_title_char_special() {
        assert!(!is_allowed_title_char('!'));
        assert!(!is_allowed_title_char('@'));
        assert!(!is_allowed_title_char('$'));
        assert!(!is_allowed_title_char('^'));
        assert!(!is_allowed_title_char('('));
        assert!(!is_allowed_title_char(')'));
    }

    // ── sanitize_session_title (fallback) ──

    #[test]
    fn test_sanitize_fallback_title_basic() {
        let result = sanitize_fallback_session_title("帮我写一个登录功能", true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "写一个登录功能");
    }

    #[test]
    fn test_sanitize_fallback_title_removes_newlines() {
        let result = sanitize_fallback_session_title("第一行\n第二行", true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "第一行");
    }

    #[test]
    fn test_sanitize_fallback_title_removes_punctuation() {
        let result = sanitize_fallback_session_title("你好！世界。", true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "你好");
    }

    #[test]
    fn test_sanitize_fallback_title_empty_input() {
        assert!(sanitize_fallback_session_title("", true).is_none());
    }

    #[test]
    fn test_sanitize_fallback_title_only_prefix() {
        assert!(sanitize_fallback_session_title("帮我", true).is_none());
    }

    #[test]
    fn test_sanitize_fallback_title_truncates_long() {
        let long_input = "这是一个非常非常非常非常非常非常非常非常非常长的标题";
        let result = sanitize_fallback_session_title(long_input, true);
        assert!(result.is_some());
        assert!(result.unwrap().chars().count() <= 24);
    }

    // ── sanitize_session_title (AI result) ──

    #[test]
    fn test_sanitize_ai_title_removes_title_prefix() {
        let result = sanitize_session_title("标题：登录功能实现", true, true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "登录功能实现");
    }

    #[test]
    fn test_sanitize_ai_title_removes_title_colon() {
        let result = sanitize_session_title("Title: Login Feature", true, true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "Login Feature");
    }

    #[test]
    fn test_sanitize_ai_title_multiline() {
        let result = sanitize_session_title("第一行标题\n第二行内容", true, true);
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "第一行标题");
    }

    #[test]
    fn test_sanitize_ai_title_rejects_title_generation_meta_text() {
        assert!(sanitize_session_title("会话标题 会话标题生成请求", true, true).is_none());
        assert!(
            sanitize_session_title("Session Title title generation request", true, true).is_none()
        );
    }

    #[test]
    fn test_sanitize_fallback_title_rejects_single_char_noise() {
        assert!(sanitize_fallback_session_title("o o o o o", true).is_none());
    }

    // ── 资源地址 / 代码块识别 ──

    #[test]
    fn test_sanitize_fallback_rejects_pure_windows_path() {
        assert!(sanitize_fallback_session_title(
            "C:\\Users\\26424\\AppData\\Local\\Temp\\screenshot.png",
            true
        )
        .is_none());
    }

    #[test]
    fn test_sanitize_terminal_fallback_keeps_pure_windows_path() {
        assert_eq!(
            sanitize_fallback_session_title("C:\\Users\\26424\\x.log", false),
            Some("C: Users 26424 x.log".to_string())
        );
    }

    #[test]
    fn test_sanitize_fallback_rejects_quoted_path_with_spaces() {
        assert!(sanitize_fallback_session_title(
            "\"C:\\Users\\Some User\\My Project\\src\\App.tsx\"",
            true
        )
        .is_none());
    }

    #[test]
    fn test_sanitize_fallback_rejects_pure_url() {
        assert!(
            sanitize_fallback_session_title("https://github.com/example/Krosna", true).is_none()
        );
    }

    #[test]
    fn test_sanitize_fallback_rejects_posix_and_unc_paths() {
        assert!(sanitize_fallback_session_title("/var/log/syslog", true).is_none());
        assert!(sanitize_fallback_session_title("\\\\server\\share\\report.pdf", true).is_none());
        assert!(sanitize_fallback_session_title("./scripts/build.sh", true).is_none());
    }

    #[test]
    fn test_sanitize_fallback_keeps_task_with_path() {
        assert_eq!(
            sanitize_fallback_session_title("修复 src/components/Terminal.tsx 的粘贴问题", true),
            Some("修复 Terminal.tsx 的粘贴问题".to_string())
        );
    }

    #[test]
    fn test_sanitize_fallback_keeps_task_with_url() {
        assert_eq!(
            sanitize_fallback_session_title(
                "检查 https://github.com/example/Krosna 的构建配置",
                true
            ),
            Some("检查 Krosna 的构建配置".to_string())
        );
    }

    #[test]
    fn test_sanitize_fallback_keeps_git_command_task() {
        assert_eq!(
            sanitize_fallback_session_title("git rebase 冲突怎么解决", true),
            Some("git rebase 冲突怎么解决".to_string())
        );
    }

    #[test]
    fn test_sanitize_fallback_drops_flags_but_keeps_task() {
        assert_eq!(
            sanitize_fallback_session_title("npm install --legacy-peer-deps 为什么失败", true),
            Some("npm install 为什么失败".to_string())
        );
    }

    #[test]
    fn test_sanitize_fallback_rejects_pure_code_fence() {
        assert!(sanitize_fallback_session_title("```ts", true).is_none());
    }

    #[test]
    fn test_sanitize_fallback_prefers_description_around_code_fence() {
        assert_eq!(
            sanitize_fallback_session_title("修复这个 ```x=1``` 的问题", true),
            Some("修复这个 的问题".to_string())
        );
    }

    #[test]
    fn test_is_resource_only_text() {
        assert!(is_resource_only_text("C:\\tmp\\a.png"));
        assert!(is_resource_only_text("https://example.com/a"));
        assert!(!is_resource_only_text("修复 C:\\tmp\\a.png 的问题"));
        assert!(!is_resource_only_text("git rebase 冲突怎么解决"));
    }

    // ── is_invalid_generated_title ──

    #[test]
    fn test_is_invalid_generated_title_empty() {
        assert!(is_invalid_generated_title(""));
        assert!(is_invalid_generated_title("   "));
    }

    #[test]
    fn test_is_invalid_generated_title_invalid_phrases() {
        assert!(is_invalid_generated_title("请提供更多信息"));
        assert!(is_invalid_generated_title("我无法判断"));
        assert!(is_invalid_generated_title("需要更多信息"));
        assert!(is_invalid_generated_title("请先提供内容"));
    }

    #[test]
    fn test_is_invalid_generated_title_valid() {
        assert!(!is_invalid_generated_title("登录功能实现"));
        assert!(!is_invalid_generated_title("修复首页样式"));
        assert!(!is_invalid_generated_title("添加用户管理"));
    }

    #[test]
    fn test_is_invalid_generated_title_explanatory() {
        assert!(is_invalid_generated_title(
            "根据你的输入，建议使用React框架"
        ));
    }

    // ── looks_like_explanatory_sentence ──

    #[test]
    fn test_looks_like_explanatory_sentence_short() {
        assert!(!looks_like_explanatory_sentence("短标题"));
    }

    #[test]
    fn test_looks_like_explanatory_sentence_with_punctuation() {
        assert!(looks_like_explanatory_sentence(
            "这是一个包含逗号，的长标题"
        ));
    }

    #[test]
    fn test_looks_like_explanatory_sentence_with_function_words() {
        assert!(looks_like_explanatory_sentence("根据你的需求需要使用React"));
    }

    #[test]
    fn test_looks_like_explanatory_sentence_normal_title() {
        assert!(!looks_like_explanatory_sentence("实现用户登录功能"));
    }

    #[test]
    fn test_looks_like_noise_title_rejects_generation_keywords() {
        assert!(looks_like_noise_title("会话标题 会话标题生成请求"));
    }

    #[test]
    fn test_looks_like_noise_title_rejects_repeated_single_char_tokens() {
        assert!(looks_like_noise_title("o o o o o"));
    }

    #[test]
    fn test_looks_like_noise_title_accepts_normal_chinese_title() {
        assert!(!looks_like_noise_title("看看系统里有什么 bug"));
    }
}
