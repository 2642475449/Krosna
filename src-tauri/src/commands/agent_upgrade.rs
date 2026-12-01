use super::agents::{agent_definition, find_agent_executable, find_executable};
use crate::database::Database;
use serde::Serialize;
use std::{
    collections::HashMap,
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InstallSourceKind {
    Native,
    Npm,
    Pnpm,
    Bun,
    Volta,
    Scoop,
    Winget,
    Homebrew,
    Unknown,
}

pub fn detect_install_source(_agent_id: &str, path: &str) -> InstallSourceKind {
    let p = path.replace('\\', "/").to_lowercase();
    if p.contains("/pnpm/") || p.contains("pnpm-global") {
        InstallSourceKind::Pnpm
    } else if p.contains("/.bun/") {
        InstallSourceKind::Bun
    } else if p.contains("/.volta/") {
        InstallSourceKind::Volta
    } else if p.contains("/scoop/shims/") || p.contains("/scoop/apps/") {
        InstallSourceKind::Scoop
    } else if p.contains("/winget/") || p.contains("/windowsapps/") {
        InstallSourceKind::Winget
    } else if p.contains("/opt/homebrew/")
        || p.contains("/cellar/")
        || p.contains("/home/linuxbrew/")
    {
        InstallSourceKind::Homebrew
    } else if p.contains("/npm/")
        || p.contains("/node_modules/")
        || p.contains("/nvm/")
        || p.contains("/fnm/")
        || p.contains("/nodejs/")
        || p.contains("/node-v")
    {
        InstallSourceKind::Npm
    } else if [
        "/.local/bin/",
        "/.local/share/claude/",
        "/.grok/",
        "/agy/bin/",
        "/.qoder",
        "/.claude/",
        "/.pi/",
        "/.opencode/bin/",
    ]
    .iter()
    .any(|s| p.contains(s))
    {
        InstallSourceKind::Native
    } else {
        InstallSourceKind::Unknown
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeStrategy {
    id: String,
    source_kind: InstallSourceKind,
    command_preview: String,
    matched: bool,
    available: bool,
    runner: String,
    #[serde(skip)]
    args: Vec<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUpgradePlan {
    detected_source: InstallSourceKind,
    confidence: &'static str,
    recommended_strategy_id: String,
    executable_path: String,
    strategies: Vec<UpgradeStrategy>,
}
fn resolve_runner(runner: &str) -> Option<String> {
    if std::path::Path::new(runner).is_file() {
        Some(runner.into())
    } else {
        #[cfg(windows)]
        let command = runner
            .strip_suffix(".exe")
            .or_else(|| runner.strip_suffix(".cmd"))
            .or_else(|| runner.strip_suffix(".ps1"))
            .unwrap_or(runner);
        #[cfg(not(windows))]
        let command = runner;
        find_executable(command)
    }
}
fn strategies(agent: &str, path: &str) -> Result<AgentUpgradePlan, String> {
    let definition = agent_definition(agent).ok_or("Unsupported agent")?;
    let resolved = std::fs::canonicalize(path).ok();
    let mut source = detect_install_source(agent, path);
    if let Some(target) = resolved {
        let target_source = detect_install_source(agent, &target.to_string_lossy());
        if source == InstallSourceKind::Unknown
            || (source == InstallSourceKind::Native && target_source != InstallSourceKind::Unknown)
        {
            source = target_source;
        }
    }
    if matches!(source, InstallSourceKind::Unknown | InstallSourceKind::Native) {
        if let Some(parent) = std::path::Path::new(path).parent() {
            let lower = path.to_ascii_lowercase();
            if (lower.ends_with(".cmd") || lower.ends_with(".bat") || lower.ends_with(".ps1"))
                && parent.join("node_modules").is_dir()
            {
                source = InstallSourceKind::Npm;
            }
        }
    }
    let mut items = Vec::new();
    let mut add = |id: &str, kind, runner: &str, args: Vec<String>, preview: String| {
        items.push(UpgradeStrategy {
            id: id.into(),
            source_kind: kind,
            command_preview: preview,
            matched: source == kind,
            available: resolve_runner(runner).is_some(),
            runner: runner.into(),
            args,
        });
    };
    if matches!(agent, "claude" | "antigravity" | "grok" | "pi" | "opencode") {
        let subcommand = if agent == "opencode" {
            "upgrade"
        } else {
            "update"
        };
        add(
            "native-cli",
            InstallSourceKind::Native,
            path,
            vec![subcommand.into()],
            format!("{} {subcommand}", definition.command),
        );
    }
    let installer = match agent {
        "claude" => Some("https://claude.ai/install"),
        "antigravity" => Some("https://antigravity.google/cli/install"),
        "qoder" => Some("https://qoder.com.cn/install"),
        "grok" => Some("https://x.ai/cli/install"),
        "pi" => Some("https://pi.dev/install"),
        _ => None,
    };
    if let Some(url) = installer {
        if cfg!(windows) {
            let script = format!("$ErrorActionPreference='Stop'; irm {url}.ps1 | iex");
            add(
                "native-ps1",
                InstallSourceKind::Native,
                "powershell.exe",
                vec![
                    "-NoLogo".into(),
                    "-NoProfile".into(),
                    "-NonInteractive".into(),
                    "-ExecutionPolicy".into(),
                    "Bypass".into(),
                    "-Command".into(),
                    script,
                ],
                format!("irm {url}.ps1 | iex"),
            );
            if agent == "qoder" {
                add(
                    "native-cmd",
                    InstallSourceKind::Native,
                    "cmd.exe",
                    vec![
                        "/d".into(),
                        "/c".into(),
                        format!("curl -fsSL {url}.cmd -o install.cmd && install.cmd"),
                    ],
                    format!("curl -fsSL {url}.cmd -o install.cmd && install.cmd"),
                );
            }
        } else {
            add(
                "native-sh",
                InstallSourceKind::Native,
                "bash",
                vec![
                    "-o".into(),
                    "pipefail".into(),
                    "-c".into(),
                    format!("curl -fsSL {url}.sh | bash"),
                ],
                format!("curl -fsSL {url}.sh | bash"),
            );
        }
    }
    let package = match agent {
        "claude" => Some("@anthropic-ai/claude-code"),
        "codex" => Some("@openai/codex"),
        "opencode" => Some("opencode-ai"),
        "pi" => Some("@earendil-works/pi-coding-agent"),
        _ => None,
    };
    if let Some(pkg) = package {
        for (id, kind, verb) in [
            ("npm", InstallSourceKind::Npm, "install"),
            ("pnpm", InstallSourceKind::Pnpm, "add"),
            ("bun", InstallSourceKind::Bun, "add"),
            ("volta", InstallSourceKind::Volta, "install"),
        ] {
            let mut args = vec![verb.to_string()];
            if id != "volta" {
                args.push("-g".into());
            }
            if agent == "pi" && matches!(id, "npm" | "pnpm") {
                args.push("--ignore-scripts".into());
            }
            args.push(format!("{pkg}@latest"));
            let preview = format!("{id} {}", args.join(" "));
            add(id, kind, id, args, preview);
        }
    }
    if cfg!(windows) && agent == "opencode" {
        add(
            "scoop",
            InstallSourceKind::Scoop,
            "scoop",
            vec!["update".into(), "opencode".into()],
            "scoop update opencode".into(),
        );
    }
    if cfg!(windows) && matches!(agent, "claude" | "codex") {
        let pkg = if agent == "claude" {
            "Anthropic.ClaudeCode"
        } else {
            "OpenAI.Codex"
        };
        let args: Vec<String> = [
            "upgrade",
            "--id",
            pkg,
            "--exact",
            "--silent",
            "--disable-interactivity",
            "--accept-source-agreements",
            "--accept-package-agreements",
        ]
        .iter()
        .map(|x| (*x).into())
        .collect();
        add(
            "winget",
            InstallSourceKind::Winget,
            "winget",
            args.clone(),
            format!("winget {}", args.join(" ")),
        );
    }
    if !cfg!(windows) && matches!(agent, "claude" | "codex" | "opencode") {
        let formula = match agent {
            "claude" => "claude-code",
            "codex" => "codex",
            _ => "anomalyco/tap/opencode",
        };
        let mut args = vec!["upgrade".into()];
        if cfg!(target_os = "macos") && agent != "opencode" {
            args.push("--cask".into());
        }
        args.push(formula.into());
        add(
            "homebrew",
            InstallSourceKind::Homebrew,
            "brew",
            args.clone(),
            format!("brew {}", args.join(" ")),
        );
    }
    items.sort_by_key(|s| !s.matched);
    let recommended = items
        .iter()
        .find(|s| s.matched && s.available)
        .or_else(|| items.iter().find(|s| s.available))
        .or_else(|| items.first())
        .ok_or("No upgrade strategy")?;
    Ok(AgentUpgradePlan {
        detected_source: source,
        confidence: if recommended.matched && recommended.available {
            "high"
        } else {
            "low"
        },
        recommended_strategy_id: recommended.id.clone(),
        executable_path: path.into(),
        strategies: items,
    })
}

#[tauri::command]
pub async fn get_agent_upgrade_plan(
    agent_id: String,
    executable_path: Option<String>,
) -> Result<AgentUpgradePlan, String> {
    // Caller path is display context only; execution always resolves the live CLI again.
    tauri::async_runtime::spawn_blocking(move || {
        let path = find_agent_executable(&agent_id)
            .or_else(|_| executable_path.ok_or("Agent executable unavailable".to_string()))?;
        strategies(&agent_id, &path)
    })
    .await
    .map_err(|e| e.to_string())?
}
struct RunningUpgrade {
    run_id: String,
    cancel: Arc<AtomicBool>,
}
static RUNS: OnceLock<Mutex<HashMap<String, RunningUpgrade>>> = OnceLock::new();
fn runs() -> &'static Mutex<HashMap<String, RunningUpgrade>> {
    RUNS.get_or_init(Mutex::default)
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeStart {
    run_id: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpgradeLog<'a> {
    run_id: &'a str,
    agent_id: &'a str,
    stream: &'a str,
    chunk: &'a str,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpgradeFinished<'a> {
    run_id: &'a str,
    agent_id: &'a str,
    status: &'a str,
    exit_code: Option<i32>,
    error: Option<String>,
}

#[tauri::command]
pub async fn start_agent_upgrade(
    agent_id: String,
    strategy_id: String,
    app: AppHandle,
    database: State<'_, Arc<Database>>,
) -> Result<UpgradeStart, String> {
    let proxy = super::network_proxy::load_resolved_proxy(&database)?;
    let run_id = format!("upgrade-{:032x}", rand::random::<u128>());
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut tasks = runs().lock().map_err(|e| e.to_string())?;
        if tasks.contains_key(&agent_id) {
            return Err("An upgrade is already running for this agent".into());
        }
        if agent_definition(&agent_id).is_none() {
            return Err("Unsupported agent".into());
        }
        tasks.insert(
            agent_id.clone(),
            RunningUpgrade {
                run_id: run_id.clone(),
                cancel: cancel.clone(),
            },
        );
    }
    let result = UpgradeStart {
        run_id: run_id.clone(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let outcome = (|| {
            let path = find_agent_executable(&agent_id)?;
            let plan = strategies(&agent_id, &path)?;
            let strategy = plan
                .strategies
                .into_iter()
                .find(|s| s.id == strategy_id && s.available)
                .ok_or("Upgrade strategy unavailable".to_string())?;
            execute_upgrade(
                strategy,
                &proxy,
                &cancel,
                Duration::from_secs(300),
                |stream, chunk| {
                    let _ = app.emit(
                        "agent-upgrade:log",
                        UpgradeLog {
                            run_id: &run_id,
                            agent_id: &agent_id,
                            stream,
                            chunk,
                        },
                    );
                },
            )
        })();
        let (status, exit_code, error) = match outcome {
            Ok((code, _)) if cancel.load(Ordering::SeqCst) => ("cancelled", code, None),
            Ok((code, true)) => (
                "failed",
                code,
                Some("Upgrade timed out after 5 minutes".into()),
            ),
            Ok((Some(0), false)) => ("succeeded", Some(0), None),
            Ok((code, _)) => (
                "failed",
                code,
                Some("Upgrade process exited unsuccessfully".into()),
            ),
            Err(error) => (
                if cancel.load(Ordering::SeqCst) {
                    "cancelled"
                } else {
                    "failed"
                },
                None,
                Some(error),
            ),
        };
        // Keep reservation through log draining; finish event is the last event of this run.
        if let Ok(mut tasks) = runs().lock() {
            tasks.remove(&agent_id);
        }
        let _ = app.emit(
            "agent-upgrade:finished",
            UpgradeFinished {
                run_id: &run_id,
                agent_id: &agent_id,
                status,
                exit_code,
                error,
            },
        );
    });
    Ok(result)
}
#[tauri::command]
pub fn cancel_agent_upgrade(agent_id: String, run_id: String) -> Result<(), String> {
    let tasks = runs().lock().map_err(|e| e.to_string())?;
    let task = tasks
        .get(&agent_id)
        .filter(|t| t.run_id == run_id)
        .ok_or("Upgrade is no longer running".to_string())?;
    task.cancel.store(true, Ordering::SeqCst);
    Ok(())
}
fn upgrade_command(strategy: &UpgradeStrategy) -> Result<Command, String> {
    let runner = resolve_runner(&strategy.runner).ok_or("Upgrade runner unavailable")?;
    #[cfg(windows)]
    let mut command = {
        let lower = runner.to_lowercase();
        if lower.ends_with(".ps1") {
            let mut c = Command::new("powershell.exe");
            c.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                &runner,
            ]);
            c
        } else if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut c = Command::new("cmd.exe");
            c.args(["/d", "/c", &runner]);
            c
        } else {
            Command::new(&runner)
        }
    };
    #[cfg(not(windows))]
    let mut command = Command::new(&runner);
    command.args(&strategy.args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    Ok(command)
}
// Stateful filtering also handles escape sequences split across pipe reads.
#[derive(Default)]
struct LogFilter {
    state: u8,
}
impl LogFilter {
    fn push(&mut self, value: &str) -> String {
        let mut out = String::new();
        for c in value.chars() {
            match self.state {
                0 if c == '\u{1b}' => self.state = 1,
                0 if c == '\r' => out.push('\n'),
                0 if c == '\n' || c == '\t' || !c.is_control() => out.push(c),
                1 if c == '[' => self.state = 2,
                1 if c == ']' => self.state = 3,
                1 => self.state = 0,
                2 if ('@'..='~').contains(&c) => self.state = 0,
                3 if c == '\u{7}' => self.state = 0,
                3 if c == '\u{1b}' => self.state = 4,
                4 if c == '\\' => self.state = 0,
                4 => self.state = 3,
                _ => (),
            }
        }
        out
    }
}
fn pipe_reader(
    pipe: impl Read + Send + 'static,
    stream: &'static str,
    tx: mpsc::SyncSender<(&'static str, String)>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = pipe;
        let mut decoder = encoding_rs::UTF_8.new_decoder_without_bom_handling();
        let mut filter = LogFilter::default();
        let mut bytes = [0u8; 4096];
        loop {
            let length = match reader.read(&mut bytes) {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let _ = tx.send(("system", e.to_string()));
                    break;
                }
            };
            let mut decoded = String::with_capacity(16384);
            let _ = decoder.decode_to_string(&bytes[..length], &mut decoded, length == 0);
            let clean = filter.push(&decoded);
            if !clean.is_empty() && tx.send((stream, clean)).is_err() {
                break;
            }
            if length == 0 {
                break;
            }
        }
    })
}
fn execute_upgrade(
    strategy: UpgradeStrategy,
    proxy: &crate::network_proxy::ResolvedNetworkProxy,
    cancel: &AtomicBool,
    timeout: Duration,
    emit: impl Fn(&str, &str),
) -> Result<(Option<i32>, bool), String> {
    let mut command = upgrade_command(&strategy)?;
    crate::network_proxy::apply_proxy_to_command(&mut command, proxy);
    // Installers may download files: never put these in the user's project directory.
    let workdir = tempfile::tempdir().map_err(|e| e.to_string())?;
    command
        .current_dir(workdir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.env("NO_COLOR", "1").env("TERM", "dumb");
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let tree = match UpgradeProcessTree::new(&child) {
        Ok(t) => t,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let (tx, rx) = mpsc::sync_channel(128);
    let stdout = pipe_reader(
        child.stdout.take().ok_or("Missing stdout")?,
        "stdout",
        tx.clone(),
    );
    let stderr = pipe_reader(child.stderr.take().ok_or("Missing stderr")?, "stderr", tx);
    let start = Instant::now();
    let mut timed_out = false;
    let outcome = loop {
        let mut batches = [String::new(), String::new(), String::new()];
        for _ in 0..128 {
            match rx.try_recv() {
                Ok((s, c)) => batches[match s {
                    "stdout" => 0,
                    "stderr" => 1,
                    _ => 2,
                }]
                .push_str(&c),
                Err(_) => break,
            }
        }
        for (stream, chunk) in ["stdout", "stderr", "system"].into_iter().zip(batches) {
            if !chunk.is_empty() {
                emit(stream, &chunk);
            }
        }
        if cancel.load(Ordering::SeqCst) || start.elapsed() > timeout {
            timed_out = !cancel.load(Ordering::SeqCst);
            tree.terminate();
            let _ = child.kill();
            break child.wait().map(|s| s.code()).map_err(|e| e.to_string());
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s.code()),
            Ok(None) => (),
            Err(e) => break Err(e.to_string()),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    tree.terminate();
    // Drain while readers flush; a bounded channel must not be joined before draining.
    for (s, c) in rx {
        emit(s, &c);
    }
    let _ = stdout.join();
    let _ = stderr.join();
    outcome.map(|code| (code, timed_out))
}

#[cfg(target_os = "windows")]
struct UpgradeProcessTree(*mut std::ffi::c_void);

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(
        attributes: *const std::ffi::c_void,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
    fn TerminateJobObject(job: *mut std::ffi::c_void, exit_code: u32) -> i32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(target_os = "windows")]
impl UpgradeProcessTree {
    fn new(child: &Child) -> Result<Self, String> {
        use std::os::windows::io::AsRawHandle;
        // Job 持续追踪后代，即使最初的 cmd/PowerShell 已退出仍可终止整个任务。
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if unsafe { AssignProcessToJobObject(handle, child.as_raw_handle()) } == 0 {
            let error = std::io::Error::last_os_error().to_string();
            unsafe {
                CloseHandle(handle);
            }
            return Err(error);
        }
        Ok(Self(handle))
    }

    fn terminate(&self) {
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(target_os = "windows")]
impl Drop for UpgradeProcessTree {
    fn drop(&mut self) {
        self.terminate();
        unsafe {
            CloseHandle(self.0);
        }
    }
}

#[cfg(unix)]
struct UpgradeProcessTree(u32);

#[cfg(unix)]
impl UpgradeProcessTree {
    fn new(child: &Child) -> Result<Self, String> {
        Ok(Self(child.id()))
    }
    fn terminate(&self) {
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        unsafe {
            kill(-(self.0 as i32), 9);
        }
    }
}

#[cfg(unix)]
impl Drop for UpgradeProcessTree {
    fn drop(&mut self) {
        self.terminate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifies_install_sources_across_platforms() {
        for (path, expected) in [
            (
                r"C:\Users\A\AppData\Roaming\npm\codex.cmd",
                InstallSourceKind::Npm,
            ),
            (
                r"C:\Users\A\.local\bin\node-v22.22.0-win-x64\claude.cmd",
                InstallSourceKind::Npm,
            ),
            (
                r"C:\Users\A\.local\bin\claude.exe",
                InstallSourceKind::Native,
            ),
            (
                r"C:\Users\A\AppData\Local\pnpm\claude.cmd",
                InstallSourceKind::Pnpm,
            ),
            ("/home/a/pnpm-global/5/bin/codex", InstallSourceKind::Pnpm),
            ("/home/a/.bun/bin/pi", InstallSourceKind::Bun),
            ("/home/a/.volta/bin/pi", InstallSourceKind::Volta),
            (
                r"C:\Users\A\scoop\shims\opencode.exe",
                InstallSourceKind::Scoop,
            ),
            (
                r"C:\Users\A\AppData\Local\Microsoft\WinGet\Links\codex.exe",
                InstallSourceKind::Winget,
            ),
            ("/opt/homebrew/bin/codex", InstallSourceKind::Homebrew),
            (
                "/usr/local/Cellar/opencode/1/bin/opencode",
                InstallSourceKind::Homebrew,
            ),
            ("/home/a/.local/bin/claude", InstallSourceKind::Native),
            (r"C:\Users\A\.grok\bin\grok.exe", InstallSourceKind::Native),
            ("/tmp/custom/codex", InstallSourceKind::Unknown),
            ("/home/a/pnpm-not-really/codex", InstallSourceKind::Unknown),
        ] {
            assert_eq!(detect_install_source("codex", path), expected, "{path}");
        }
    }
    #[test]
    fn strips_chunked_ansi_and_control_sequences() {
        let mut f = LogFilter::default();
        assert_eq!(f.push("hello\x1b[3"), "hello");
        assert_eq!(f.push("1m世界\x1b[0m\x1b]0;hidden"), "世界");
        assert_eq!(f.push("\x07\rready\0"), "\nready");
    }
    #[test]
    fn rejects_unknown_agent_and_strategy() {
        assert!(strategies("codex;whoami", "/tmp/codex").is_err());
        let plan = strategies("codex", "/tmp/codex").unwrap();
        assert_eq!(plan.confidence, "low");
        assert!(!plan.strategies.iter().any(|s| s.id == "npm;whoami"));
        assert!(plan
            .strategies
            .iter()
            .any(|s| s.id == "npm" && s.command_preview.contains("@openai/codex@latest")));
    }
}

#[cfg(all(test, windows))]
mod execution_tests {
    use super::*;
    fn fixture(script: &str) -> UpgradeStrategy {
        UpgradeStrategy {
            id: "fixture".into(),
            source_kind: InstallSourceKind::Native,
            command_preview: String::new(),
            matched: false,
            available: true,
            runner: "powershell.exe".into(),
            args: [
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ]
            .iter()
            .map(|s| (*s).into())
            .collect(),
        }
    }
    fn proxy() -> crate::network_proxy::ResolvedNetworkProxy {
        crate::network_proxy::resolve_network_proxy(&crate::network_proxy::NetworkProxySettings {
            mode: "disabled".into(),
            ..Default::default()
        })
        .unwrap()
    }
    #[test]
    fn streams_both_pipes_and_preserves_exit_code_without_an_installer() {
        let output = Mutex::new(Vec::new());
        let result = execute_upgrade(fixture("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::Out.WriteLine('stdout-ok'); [Console]::Error.WriteLine('stderr-ok'); exit 7"), &proxy(), &AtomicBool::new(false), Duration::from_secs(10), |s, c| output.lock().unwrap().push((s.to_owned(), c.to_owned()))).unwrap();
        assert_eq!(result, (Some(7), false));
        let output = output.into_inner().unwrap();
        assert!(output
            .iter()
            .any(|(s, c)| s == "stdout" && c.contains("stdout-ok")));
        assert!(output
            .iter()
            .any(|(s, c)| s == "stderr" && c.contains("stderr-ok")));
    }
    #[test]
    fn timeout_and_cancellation_terminate_the_process() {
        let started = Instant::now();
        let result = execute_upgrade(
            fixture("Start-Sleep -Seconds 30"),
            &proxy(),
            &AtomicBool::new(false),
            Duration::from_millis(150),
            |_, _| {},
        )
        .unwrap();
        assert!(result.1);
        assert!(started.elapsed() < Duration::from_secs(10));
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            signal.store(true, Ordering::SeqCst);
        });
        let result = execute_upgrade(
            fixture("Start-Sleep -Seconds 30"),
            &proxy(),
            &cancel,
            Duration::from_secs(10),
            |_, _| {},
        )
        .unwrap();
        assert!(!result.1);
        assert_ne!(result.0, Some(0));
    }
}
