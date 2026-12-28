//! PTY 进程、读写和尺寸同步均不占用 GPUI 消息线程。
use super::super::{
    model::{self, Agent},
    style::THEMES,
};
use portable_pty::{CommandBuilder, PtySize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use vt100::{Parser, Screen};

pub type Grid = Arc<Mutex<VersionedGrid>>;
pub struct VersionedGrid {
    parser: Parser<Reports>,
    pub revision: u64,
}

impl VersionedGrid {
    pub fn new(parser: Parser<Reports>) -> Self {
        Self {
            parser,
            revision: 0,
        }
    }
    // 只读命中检测允许临时查看回滚位置，不使渲染缓存失效。
    pub(super) fn link(&mut self, pos: super::Position) -> Option<super::links::Link> {
        super::links::at(&mut self.parser, pos)
    }
}
impl std::ops::Deref for VersionedGrid {
    type Target = Parser<Reports>;
    fn deref(&self) -> &Self::Target {
        &self.parser
    }
}

impl std::ops::DerefMut for VersionedGrid {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = self.revision.wrapping_add(1);
        &mut self.parser
    }
}
pub struct Reports(
    pub(super) mpsc::SyncSender<String>,
    pub(super) super::links::Osc,
    pub(super) Option<super::completion::Watcher>,
    pub(super) Option<super::activity::Tracker>,
);
impl VersionedGrid {
    pub(super) fn with_activity(&mut self, f: impl FnOnce(&mut super::activity::Tracker, &Screen)) {
        let (reports, screen) = self.parser.callbacks_and_screen();
        if let Some(tracker) = &mut reports.3 {
            f(tracker, screen);
        }
    }

    fn reset_parser(&mut self) {
        self.reset();
        self.parser.callbacks_mut().1 = Default::default();
    }

    // 在持锁期间捕获异常，防止锁中毒。失败块可能已触发回调，不能重放。
    fn read_output(&mut self, update: impl FnOnce(&mut Self)) {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| update(self))).is_err() {
            self.reset_parser();
            eprintln!("PTY parser reset after an output processing panic");
        }
    }
}
impl vt100::Callbacks for Reports {
    fn set_window_title(&mut self, _: &mut Screen, title: &[u8]) {
        if let Some(tracker) = &mut self.3 {
            tracker.title(title);
        }
    }
    fn unhandled_osc(&mut self, screen: &mut Screen, params: &[&[u8]]) {
        if let (Some(tracker), [b"7501", data]) = (&mut self.3, params) {
            if *data == b"?" {
                let _ = self.0.try_send("\x1b]7501;?\x1b\\".into());
            } else if let Ok(data) = std::str::from_utf8(data) {
                tracker.program(data);
            }
        }
        if let Some(watcher) = &mut self.2 {
            watcher.receive(params, std::time::Instant::now());
        }
        self.1.receive(screen, params)
    }
    fn unhandled_csi(
        &mut self,
        screen: &mut Screen,
        i: Option<u8>,
        j: Option<u8>,
        params: &[&[u16]],
        code: char,
    ) {
        if i.is_none() && j.is_none() && code == 'n' && params == [&[6]] {
            let (y, x) = screen.cursor_position();
            let _ = self.0.try_send(format!("\x1b[{};{}R", y + 1, x + 1));
        }
    }
}

#[derive(Clone, Debug)]
pub struct HookEnv {
    pub session_id: String,
    pub project_path: PathBuf,
    pub port: u16,
    pub token: String,
}

impl HookEnv {
    fn apply(&self, cmd: &mut CommandBuilder) {
        // 外层工作台的上下文脚本会向同一端口请求 /api/v1/runtime。
        // 原生端口只接收会话事件，不继承该脚本，保留独立的 KROSNA_CLI。
        cmd.env_remove("KROSNA_RUNTIME_HELPER");
        cmd.env("KROSNA_SESSION_ID", &self.session_id);
        cmd.env("KROSNA_PROJECT_PATH", &self.project_path);
        cmd.env("KROSNA_INGEST_PORT", self.port.to_string());
        cmd.env("KROSNA_INGEST_TOKEN", &self.token);
    }
}

#[test]
fn native_hook_does_not_redirect_parent_runtime_requests() {
    let mut cmd = CommandBuilder::new("node");
    cmd.env("KROSNA_RUNTIME_HELPER", "parent.cjs");
    cmd.env("KROSNA_CLI", "krosna.cmd");
    cmd.env("KROSNA_INGEST_PORT", "1000");
    HookEnv {
        session_id: "session".into(),
        project_path: "project".into(),
        port: 2000,
        token: "fixture".into(),
    }
    .apply(&mut cmd);
    assert!(cmd.get_env("KROSNA_RUNTIME_HELPER").is_none());
    assert_eq!(cmd.get_env("KROSNA_CLI"), Some("krosna.cmd".as_ref()));
    assert_eq!(cmd.get_env("KROSNA_INGEST_PORT"), Some("2000".as_ref()));
    assert_eq!(cmd.get_env("KROSNA_SESSION_ID"), Some("session".as_ref()));
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Starting,
    Live,
    Exited(u32),
    Failed(String),
}
impl Status {
    pub fn running(&self) -> bool {
        matches!(self, Self::Starting | Self::Live)
    }
}
fn executable(names: &[&str]) -> Option<PathBuf> {
    if let Some(path) = names
        .iter()
        .find_map(|name| crate::agents::find_executable(name))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Some(path);
    }
    let mut dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|d| d.is_absolute())
        .collect();
    if let Some(dir) = dirs_next::data_dir() {
        dirs.push(dir.join("npm"));
    }
    if let Some(home) = dirs_next::home_dir() {
        for folder in [".local/bin", ".grok/bin", ".qoder/bin/qodercli"] {
            dirs.push(home.join(folder));
        }
    }
    if let Some(dir) = dirs_next::data_local_dir() {
        dirs.push(dir.join("agy/bin"));
    }
    for name in names {
        for dir in &dirs {
            for ext in ["exe", "com", "cmd", "bat", "ps1"] {
                let path = dir.join(format!("{name}.{ext}"));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}
fn system(file: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join("System32")
        .join(file)
}
fn powershell() -> PathBuf {
    system("WindowsPowerShell/v1.0/powershell.exe")
}
fn names(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &["claude"],
        Agent::Codex => &["codex"],
        Agent::OpenCode => &["opencode"],
        Agent::Grok => &["grok"],
        Agent::Qoder => &["qoderclicn", "qodercli"],
        Agent::Antigravity => &["agy"],
        Agent::Pi => &["pi"],
        Agent::PowerShell | Agent::Cmd => &[],
    }
}
pub(crate) fn installed() -> Vec<Agent> {
    Agent::ALL
        .into_iter()
        .filter(|&a| names(a).is_empty() || executable(names(a)).is_some())
        .collect()
}
fn configure_color(cmd: &mut CommandBuilder, version: bool) {
    // 从非交互任务启动预览时，避免把任务的无色输出模式传给交互式 PTY。
    if !version
        && cmd.get_env("TERM") == Some("dumb".as_ref())
        && cmd.get_env("NO_COLOR") == Some("1".as_ref())
    {
        cmd.env_remove("NO_COLOR");
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
}

#[test]
fn interactive_color_environment() {
    for (term, version, expected) in [
        ("dumb", false, None),
        ("dumb", true, Some("1")),
        ("xterm", false, Some("1")),
    ] {
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.env("TERM", term);
        cmd.env("NO_COLOR", "1");
        configure_color(&mut cmd, version);
        assert_eq!(cmd.get_env("NO_COLOR"), expected.map(std::ffi::OsStr::new));
        assert_eq!(cmd.get_env("COLORTERM"), Some("truecolor".as_ref()));
    }
}

// npm 的 .cmd 会把带换行的参数交给 cmd.exe 再解析，导致选区和问题被截断。
// 只识别标准 npm 转发入口，直接以 argv 传递提示词，不执行脚本中的命令文本。
fn npm_prompt_command(shim: &Path) -> Option<CommandBuilder> {
    if !shim.extension()?.to_str()?.eq_ignore_ascii_case("cmd")
        || shim.metadata().ok()?.len() > 16 * 1024
    {
        return None;
    }
    let script = std::fs::read_to_string(shim).ok()?;
    let line = script.trim_end().lines().next_back()?.trim().strip_suffix("%*")?.trim_end();
    let (prefix, target) = line.strip_suffix('"')?.rsplit_once(r#""%dp0%\"#)?;
    let relative = Path::new(target);
    if !relative.starts_with("node_modules")
        || !relative.components().all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let dir = shim.parent()?;
    let entry = dir.join(relative);
    if !entry.is_file() {
        return None;
    }
    match entry.extension()?.to_str()? {
        "exe" if prefix.trim().is_empty() => Some(CommandBuilder::new(entry)),
        "js" | "cjs" | "mjs" if prefix.trim_end().ends_with(r#""%_prog%""#) => {
            let local = dir.join("node.exe");
            let node = if local.is_file() { local } else { executable(&["node"])? };
            if node.extension()? != "exe" {
                return None;
            }
            let mut cmd = CommandBuilder::new(node);
            cmd.arg(entry);
            Some(cmd)
        }
        _ => None,
    }
}

#[cfg(all(test, windows))]
#[test]
fn npm_question_uses_direct_argv_for_js_and_exe() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let pkg = dir.path().join("node_modules").join("demo");
    std::fs::create_dir_all(&pkg)?;
    let shim = dir.path().join("demo.cmd");
    std::fs::write(dir.path().join("node.exe"), "")?;
    std::fs::write(pkg.join("cli.js"), "")?;
    std::fs::write(pkg.join("cli.exe"), "")?;
    std::fs::write(&shim, r#"endLocal & "%_prog%"  "%dp0%\node_modules\demo\cli.js" %*"#)?;
    let mut cmd = npm_prompt_command(&shim).expect("node shim");
    let text = "选区\n\"quoted\" C:\\demo\n问题";
    cmd.arg(text);
    assert_eq!(cmd.get_argv()[1], pkg.join("cli.js"));
    assert_eq!(cmd.get_argv()[2], text);
    std::fs::write(&shim, r#""%dp0%\node_modules\demo\cli.exe"   %*"#)?;
    let exe = npm_prompt_command(&shim).expect("exe shim");
    assert_eq!(exe.get_argv()[0], pkg.join("cli.exe"));
    std::fs::write(&shim, r#""%dp0%\node_modules\..\node.exe" %*"#)?;
    assert!(npm_prompt_command(&shim).is_none());
    Ok(())
}

fn powershell_agent_command(
    version: bool,
    prompt: bool,
    bridge: bool,
    has_args: bool,
    safe_session: &str,
) -> String {
    let mut prefix = String::new();
    let mut invocation = String::from("& $env:KROSNA_AGENT_ENTRY");
    if has_args && !version {
        prefix.push_str(
            "$krosnaArgs=@(); if($env:KROSNA_AGENT_ARGS){ $krosnaArgs=@(ConvertFrom-Json -InputObject $env:KROSNA_AGENT_ARGS | ForEach-Object { $_ }); Remove-Item Env:KROSNA_AGENT_ARGS }; ",
        );
        invocation.push_str(" @krosnaArgs");
    }
    if version {
        return format!("{invocation} --version; exit $LASTEXITCODE");
    }
    if bridge {
        invocation.push_str(" --settings $env:KROSNA_CLAUDE_SETTINGS");
    }
    if !safe_session.is_empty() {
        invocation.push(' ');
        invocation.push_str(safe_session);
    }
    if prompt {
        format!(
            "{prefix}$p=$env:KROSNA_INITIAL_PROMPT; Remove-Item Env:KROSNA_INITIAL_PROMPT; if($env:KROSNA_PROMPT_FLAG){{ {invocation} $env:KROSNA_PROMPT_FLAG $p }}else{{ {invocation} $p }}; exit $LASTEXITCODE"
        )
    } else {
        format!("{prefix}{invocation}; exit $LASTEXITCODE")
    }
}

fn command(
    agent: Agent,
    cwd: &Path,
    palette: usize,
    version: bool,
    effort: usize,
    prompt: Option<&str>,
    flags: Vec<String>,
    session_args: Vec<String>,
    shell_kind: &crate::shells::ShellKind,
) -> Result<CommandBuilder, String> {
    let prompt_flag = match agent {
        Agent::Antigravity => Some("-i"),
        Agent::Pi => Some("--"),
        Agent::Qoder => Some("--prompt-interactive"),
        Agent::OpenCode => Some("--prompt"),
        _ => None,
    };
    let names = names(agent);
    let flags = if version {
        vec![]
    } else if flags.is_empty() {
        crate::agent_options::Options::default().args(agent, false, effort)
    } else {
        flags
    };
    let bridge = if !version && agent == Agent::Claude {
        crate::claude_meter::settings(cwd)
    } else {
        None
    };
    let mut cmd = match agent {
        Agent::Cmd | Agent::PowerShell => crate::shells::build_command(shell_kind, cwd)?,
        _ => {
            let path = executable(names).ok_or_else(|| "NOT_FOUND".to_string())?;
            let direct = match path.extension().and_then(|s| s.to_str()) {
                Some("exe" | "com") => Some(CommandBuilder::new(&path)),
                Some("cmd") if prompt.is_some() => npm_prompt_command(&path),
                _ => None,
            };
            if let Some(mut cmd) = direct {
                cmd.args(flags.iter());
                if version {
                    cmd.arg("--version");
                }
                if let Some(file) = &bridge {
                    cmd.arg("--settings");
                    cmd.arg(file);
                }
                if !version {
                    cmd.args(session_args.iter());
                }
                if let Some(text) = prompt {
                    if let Some(flag) = prompt_flag {
                        cmd.arg(flag);
                    }
                    cmd.arg(text);
                }
                cmd
            } else {
                // npm 入口路径作为数据传入，不拼接项目路径或用户输入到命令文本。
                let mut cmd = CommandBuilder::new(powershell());
                cmd.env("KROSNA_AGENT_ENTRY", path);
                if let Some(file) = &bridge {
                    cmd.env("KROSNA_CLAUDE_SETTINGS", file);
                }
                let has_args = !version && !flags.is_empty();
                if has_args {
                    let encoded = serde_json::to_string(&flags).map_err(err)?;
                    cmd.env("KROSNA_AGENT_ARGS", encoded);
                } else {
                    cmd.env_remove("KROSNA_AGENT_ARGS");
                }
                if !version {
                    if let Some(text) = prompt {
                        cmd.env("KROSNA_INITIAL_PROMPT", text);
                        if let Some(flag) = prompt_flag {
                            cmd.env("KROSNA_PROMPT_FLAG", flag);
                        } else {
                            cmd.env_remove("KROSNA_PROMPT_FLAG");
                        }
                    }
                }
                // 仅插入经字符白名单校验的会话参数；动态 CLI 参数与提示词均通过环境变量传递，杜绝命令拼接注入。
                let safe_session = if version {
                    String::new()
                } else {
                    session_args
                        .iter()
                        .filter(|arg| {
                            matches!(
                                arg.as_str(),
                                "--session-id" | "--resume" | "--continue" | "--session" | "resume"
                            ) || model::valid_session_id(arg)
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let start = powershell_agent_command(
                    version,
                    prompt.is_some(),
                    bridge.is_some(),
                    has_args,
                    &safe_session,
                );
                cmd.args(["-NoLogo", "-NoProfile", "-Command", &start]);
                cmd
            }
        }
    };
    if bridge.is_some() {
        cmd.env("KROSNA_GPUI_QUOTA", "1");
    }
    cmd.cwd(cwd);
    configure_color(&mut cmd, version);
    cmd.env(
        "COLORFGBG",
        if THEMES[palette].starts_with("dark") {
            "15;0"
        } else {
            "0;15"
        },
    );
    Ok(cmd)
}
fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}
pub struct Process {
    pub(super) reports: Option<async_channel::Receiver<super::completion::Report>>,
    scrollback: usize,
    pub input: mpsc::SyncSender<String>,
    pub grid: Grid,
    pub output: Arc<std::sync::atomic::AtomicBool>,
    pub visible: Arc<std::sync::atomic::AtomicBool>,
    pub status: Arc<Mutex<Status>>,
    pub resize: mpsc::Sender<(u16, u16)>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Process {
    pub(super) fn history(rows: u16, cols: u16, scrollback: usize, data: &[u8]) -> Self {
        let (input, _) = mpsc::sync_channel(1);
        let mut parser = Parser::new_with_callbacks(rows, cols, scrollback,
            Reports(input.clone(), Default::default(), None, None));
        parser.process(data);
        parser.screen_mut().set_scrollback(0);
        Self {
            reports: None,
            input, scrollback,
            grid: Arc::new(Mutex::new(VersionedGrid::new(parser))),
            visible: Default::default(),
            output: Default::default(),
            status: Arc::new(Mutex::new(Status::Exited(0))),
            resize: mpsc::channel().0,
            worker: None,
        }
    }

    #[cfg(test)]
    pub fn start(
        root: PathBuf,
        cwd: PathBuf,
        agent: Agent,
        palette: usize,
        version: bool,
        effort: usize,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        Self::start_with(
            root,
            cwd,
            agent,
            palette,
            version,
            effort,
            None,
            4096,
            Default::default(),
            vec![],
            vec![],
            None,
            None,
        )
    }
    pub fn start_with(
        root: PathBuf,
        cwd: PathBuf,
        agent: Agent,
        palette: usize,
        version: bool,
        effort: usize,
        script: Option<String>,
        scrollback: usize,
        proxy: crate::network_proxy::NetworkProxySettings,
        flags: Vec<String>,
        session_args: Vec<String>,
        hook_env: Option<HookEnv>,
        shell_id: Option<String>,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        let (input, rx) = mpsc::sync_channel::<String>(256);
        let (resize, control) = mpsc::channel();
        let (wake, events) = async_channel::bounded(1);
        let visible = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let has_output = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let received = has_output.clone();
        let paint = visible.clone();
        let shell_kind = match agent {
            Agent::Cmd => crate::shells::ShellKind::Cmd,
            Agent::PowerShell => shell_id
                .as_deref()
                .and_then(crate::shells::parse_id)
                .filter(|kind| !kind.is_cmd())
                .unwrap_or(crate::shells::ShellKind::PowerShell),
            _ => crate::shells::ShellKind::PowerShell,
        };
        let integrated = cfg!(windows)
            && agent == Agent::PowerShell
            && shell_kind == crate::shells::ShellKind::PowerShell
            && script.is_none()
            && !version;
        let (sender, reports) = async_channel::bounded(32);
        let track = !version && !matches!(agent, Agent::PowerShell | Agent::Cmd);
        let activity = track.then(|| super::activity::Tracker::new(agent, sender.clone()));
        let grid = Arc::new(Mutex::new(VersionedGrid::new(Parser::new_with_callbacks(
            30,
            100,
            scrollback,
            Reports(input.clone(), Default::default(), integrated.then(|| super::completion::Watcher::new(sender)), activity),
        ))));
        let status = Arc::new(Mutex::new(Status::Starting));
        let state = status.clone();
        let screen = grid.clone();
        let finish_input = input.clone();
        let worker = thread::Builder::new()
            .name("native-pty".into())
            .spawn(move || {
                let run = || -> Result<u32, String> {
                    let cwd = model::inside(&root, &cwd).map_err(err)?;
                    // 插件在 CLI 启动时加载，必须先在 PTY 工作线程上完成升级。
                    if hook_env.is_some() && matches!(agent, Agent::OpenCode | Agent::Pi) {
                        if let Err(error) = crate::agent_hooks::ensure_agent_hook(agent) {
                            eprintln!("ensure_agent_hook({agent:?}): {error}");
                        }
                    }
                    let shell = matches!(agent, Agent::PowerShell | Agent::Cmd);
                    let prompt = if shell { None } else { script.as_deref() };
                    let mut cmd = command(
                        agent,
                        &cwd,
                        palette,
                        version,
                        effort,
                        prompt,
                        flags,
                        session_args,
                        &shell_kind,
                    )?;
                    if integrated {
                        use crate::powershell_integration::*;
                        cmd.env(POWERSHELL_COMPLETION_INTEGRATION_ENV, powershell_integration_script(None));
                        cmd.args(["-NoExit", "-Command", POWERSHELL_COMPLETION_INTEGRATION_COMMAND]);
                    } else if agent == Agent::PowerShell
                        && matches!(
                            shell_kind,
                            crate::shells::ShellKind::PowerShell | crate::shells::ShellKind::Pwsh
                        )
                    {
                        cmd.arg("-NoProfile");
                    }
                    if let Some(hook) = hook_env {
                        hook.apply(&mut cmd);
                    }
                    crate::network_proxy::apply_to_pty_command(&mut cmd, &proxy);
                    if let Some(script) = script.filter(|_| shell) {
                        crate::shells::append_script_args(&mut cmd, &shell_kind, script);
                    }
                    let pair = portable_pty::native_pty_system()
                        .openpty(size(30, 100))
                        .map_err(err)?;
                    let mut reader = pair.master.try_clone_reader().map_err(err)?;
                    let mut writer = pair.master.take_writer().map_err(err)?;
                    let output = screen.clone();
                    let redraw = wake.clone();
                    thread::Builder::new()
                        .name("native-pty-reader".into())
                        .spawn(move || {
                            let mut buffer = [0; 16384];
                            while let Ok(n) = reader.read(&mut buffer) {
                                if n == 0 {
                                    break;
                                }
                                let Ok(mut parser) = output.lock() else { break };
                                parser.read_output(|parser| {
                                    parser.process(&buffer[..n]);
                                    parser.with_activity(|tracker, screen| tracker.screen(screen));
                                    // 仅设置光标或清屏的启动序列不能替换历史预览。
                                    if !received.load(std::sync::atomic::Ordering::Relaxed)
                                        && !parser.screen().contents().trim().is_empty()
                                    {
                                        received.store(true, std::sync::atomic::Ordering::Release);
                                    }
                                });
                                drop(parser);
                                // 隐藏后继续解析全部输出，启动、缩放和退出通知不受限制。
                                if paint.load(std::sync::atomic::Ordering::Acquire) {
                                    let _ = redraw.try_send(());
                                }
                            }
                            let _ = redraw.try_send(());
                        })
                        .map_err(err)?;
                    let writer_grid = screen.clone();
                    thread::Builder::new()
                        .name("native-pty-writer".into())
                        .spawn(move || {
                            for bytes in rx {
                                if bytes.is_empty() {
                                    break;
                                }
                                let user_input = track && !bytes.starts_with("\x1b]");
                                if user_input {
                                    if let Ok(mut grid) = writer_grid.lock() {
                                        grid.with_activity(|tracker, screen| tracker.prepare(&bytes, screen));
                                    }
                                }
                                if writer
                                    .write_all(bytes.as_bytes())
                                    .and_then(|_| writer.flush())
                                    .is_err()
                                {
                                    break;
                                }
                                if user_input {
                                    if let Ok(mut grid) = writer_grid.lock() {
                                        grid.with_activity(|tracker, _| tracker.written(&bytes));
                                    }
                                }
                            }
                        })
                        .map_err(err)?;
                    let mut child = pair.slave.spawn_command(cmd).map_err(err)?;
                    drop(pair.slave);
                    if let Ok(mut v) = state.lock() {
                        *v = Status::Live;
                    }
                    let _ = wake.try_send(());
                    loop {
                        match child.try_wait() {
                            Ok(Some(exit)) => return Ok(exit.exit_code()),
                            Err(e) => {
                                let _ = child.kill();
                                let _ = child.wait();
                                return Err(err(e));
                            }
                            Ok(None) => {}
                        }
                        match control.recv_timeout(Duration::from_millis(120)) {
                            Ok(mut new_size) => {
                                for next in control.try_iter() {
                                    if new_size == (0, 0) {
                                        break;
                                    }
                                    new_size = next
                                }
                                if new_size == (0, 0) {
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    return Ok(0);
                                }
                                let (rows, cols) = new_size;
                                // ConPTY 缩放可能等待读取线程，必须在网格锁外调用。
                                if pair.master.resize(size(rows, cols)).is_ok() {
                                    if let Ok(mut p) = screen.lock() {
                                        p.screen_mut().set_size(rows, cols);
                                    }
                                    let _ = wake.try_send(());
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                let _ = child.kill();
                                let _ = child.wait();
                                return Ok(0);
                            }
                        }
                    }
                };
                let end = match run() {
                    Ok(code) => Status::Exited(code),
                    Err(e) => Status::Failed(e),
                };
                // 保留已退出会话的网格供复制，释放不再使用的写入线程。
                let _ = finish_input.send(String::new());
                if let Ok(mut v) = state.lock() {
                    *v = end;
                }
                let _ = wake.try_send(());
            })
            .map_err(err)?;
        Ok((
            Self {
                reports: (integrated || track).then_some(reports),
                input,
                grid,
                visible,
                output: has_output,
                status,
                resize,
                scrollback,
                worker: Some(worker),
            },
            events,
        ))
    }
    pub fn resize_history(&mut self, limit: usize) {
        if self.scrollback != limit {
            if let Ok(mut parser) = self.grid.lock() {
                parser.screen_mut().resize_history(limit);
                self.scrollback = limit;
            }
        }
    }
    pub fn clear(&self) {
        if let Ok(mut parser) = self.grid.lock() {
            parser.reset_parser();
        }
    }
    pub fn status(&self) -> Status {
        self.status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| Status::Failed("PTY".into()))
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
impl Drop for Process {
    fn drop(&mut self) {
        // 显式停止，绘制回调仍可能持有尺寸通道。
        let _ = self.resize.send((0, 0));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(all(test, panic = "unwind"))]
#[test]
fn output_panic_keeps_grid_and_reports_usable() {
    let (input, replies) = mpsc::sync_channel(1);
    let (sender, _events) = async_channel::bounded(8);
    let activity = super::activity::Tracker::new(Agent::Codex, sender);
    let reports = Reports(input, Default::default(), None, Some(activity));
    let grid = Mutex::new(VersionedGrid::new(Parser::new_with_callbacks(
        2, 40, 1, reports,
    )));
    grid.lock().expect("reader").read_output(|p| {
        p.process(b"partial\x1b]0;unfinished");
        p.with_activity(|_, _| panic!("simulated output failure"));
    });
    let mut grid = grid.lock().expect("grid remains usable");
    assert!(grid.callbacks().3.is_some());
    assert_eq!(grid.screen().size(), (2, 40));
    assert!(grid.screen().contents().is_empty());
    grid.read_output(|p| p.process(b"ok\x1b[6n"));
    assert_eq!(grid.screen().contents(), "ok");
    assert_eq!(replies.try_recv().expect("cursor reply"), "\x1b[1;3R");
    grid.read_output(|p| p.process(b"\r\n1\r\n2\r\n3"));
    assert_eq!(grid.screen().history_len(), 1);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::Instant;
    fn wait_for(p: &Process, check: impl Fn() -> bool) {
        let start = Instant::now();
        while !check() {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "timeout {:?}",
                p.status()
            );
            thread::sleep(Duration::from_millis(40));
        }
    }
    #[test]
    #[ignore = "local synthetic ConPTY echo"]
    fn conpty_echo_latency() {
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        let (p, events) =
            Process::start(root.clone(), root, Agent::Cmd, 0, false, 10000).expect("start");
        p.visible.store(true, std::sync::atomic::Ordering::Release);
        wait_for(&p, || p.status() == Status::Live);
        let mut micros = Vec::new();
        for i in 0..110 {
            // 由 cmd 展开变量，以免将命令行本身误判为输出。
            let command = format!("echo probe-%COMSPEC:~-7%-{i:03}\r");
            let marker = format!("probe-cmd.exe-{i:03}");
            let start = Instant::now();
            p.input.send(command).expect("input");
            loop {
                if events.try_recv().is_ok()
                    && p.grid.lock().is_ok_and(|g| {
                        g.screen().contents().to_ascii_lowercase().contains(&marker)
                    })
                {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5), "missing {marker}");
                thread::sleep(Duration::from_millis(1));
            }
            if i >= 10 {
                micros.push(start.elapsed().as_micros());
            }
        }
        micros.sort_unstable();
        println!("queue_to_grid_us n=100 p50={} p95={} p99={} max={}",
            micros[49], micros[94], micros[98], micros[99]);
        p.input.send("exit 0\r".into()).expect("exit");
        wait_for(&p, || p.status() == Status::Exited(0));
    }

    #[test]
    #[ignore = "local synthetic ConPTY load"]
    fn concurrent_conpty_load() {
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        for count in [1, 10, 30] {
            let mut sessions = Vec::new();
            for i in 0..count {
                let (p, events) =
                    Process::start(root.clone(), root.clone(), Agent::Cmd, 0, false, 0)
                        .expect("start");
                p.visible
                    .store(i == 0, std::sync::atomic::Ordering::Release);
                sessions.push((p, events));
            }
            for (p, _) in &sessions {
                wait_for(p, || p.status() == Status::Live);
            }
            let started = Instant::now();
            for (p, _) in &sessions {
                p.input
                    .send("for /L %i in (1,1,2000) do @echo load-%i\r".into())
                    .expect("send");
            }
            for (p, events) in &sessions {
                wait_for(p, || {
                    p.grid
                        .lock()
                        .is_ok_and(|g| g.screen().contents().contains("load-2000"))
                });
                assert!(events.len() <= 1);
            }
            println!(
                "sessions={count} last_row_ms={}",
                started.elapsed().as_millis()
            );
            for (p, _) in &sessions {
                p.input.send("exit 0\r".into()).expect("exit");
            }
            for (p, _) in &sessions {
                wait_for(p, || p.status() == Status::Exited(0));
            }
        }
    }

    #[test]
    #[ignore = "requires Windows PowerShell with PSReadLine and standard Enter binding"]
    fn powershell_reports_hidden_command_completion() {
        use super::super::completion::Report;
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        let (p, _events) = Process::start(root.clone(), root, Agent::PowerShell, 0, false, 0).expect("start");
        let reports = p.reports.as_ref().expect("ordinary shell");
        wait_for(&p, || !reports.is_empty());
        assert_eq!(reports.try_recv(), Ok(Report::Integration(true)));
        p.visible.store(false, std::sync::atomic::Ordering::Release);
        p.input.send("Start-Sleep -Milliseconds 150\r".into()).expect("command");
        wait_for(&p, || !reports.is_empty());
        assert!(matches!(reports.try_recv(), Ok(Report::Finished(d, Some(0))) if d >= Duration::from_millis(100)));
    }

    #[test]
    fn hidden_pty_keeps_output_and_exit_and_coalesces_notifications() {
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        let (p, events) =
            Process::start(root.clone(), root, Agent::Cmd, 0, false, 0).expect("start");
        p.visible.store(false, std::sync::atomic::Ordering::Release);
        wait_for(&p, || p.status().running() && !events.is_empty());
        let _ = events.try_recv();
        p.input
            .send("for /L %i in (1,1,3000) do @echo row-%i\r".into())
            .expect("input");
        wait_for(&p, || {
            p.grid
                .lock()
                .is_ok_and(|g| g.screen().contents().contains("row-3000"))
        });
        assert!(events.is_empty());
        p.visible.store(true, std::sync::atomic::Ordering::Release);
        p.input
            .send("echo resumed-%COMSPEC:~-7%\r".into())
            .expect("input");
        wait_for(&p, || {
            p.grid.lock().is_ok_and(|g| {
                g.screen()
                    .contents()
                    .to_lowercase()
                    .contains("resumed-cmd.exe")
            }) && !events.is_empty()
        });
        assert_eq!(events.len(), 1);
        p.visible.store(false, std::sync::atomic::Ordering::Release);
        let _ = events.try_recv();
        p.input.send("exit 7\r".into()).expect("exit");
        wait_for(&p, || p.status() == Status::Exited(7) && !events.is_empty());
    }

    #[test]
    fn conpty_resize_echo_and_exit_in_unicode_working_directory() {
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        let dir = root.join("原生 & terminal");
        std::fs::create_dir(&dir).expect("working directory");
        let (p, _events) = Process::start(root, dir, Agent::Cmd, 0, false, 0).expect("start");
        p.resize.send((23, 88)).expect("resize");
        wait_for(&p, || {
            p.grid.lock().is_ok_and(|g| g.screen().size() == (23, 88))
        });
        p.input
            .send("echo NATIVE-%COMSPEC:~-7%\r".into())
            .expect("write");
        wait_for(&p, || {
            p.grid.lock().is_ok_and(|g| {
                g.screen()
                    .contents()
                    .to_lowercase()
                    .contains("native-cmd.exe")
            })
        });
        p.input.send("exit 7\r".into()).expect("exit");
        wait_for(&p, || !p.status().running());
        assert_eq!(p.status(), Status::Exited(7));
    }

    #[test]
    #[ignore = "requires local Codex CLI and a disposable CODEX_HOME"]
    fn isolated_codex_tui_and_shutdown() {
        let home = std::env::var_os("CODEX_HOME").expect("isolated CODEX_HOME");
        assert!(std::fs::read_dir(&home).expect("profile").next().is_none());
        let temp = tempfile::tempdir().expect("empty working directory");
        let root = dunce::canonicalize(temp.path()).expect("root");
        let (p, _events) =
            Process::start(root.clone(), root, Agent::Codex, 0, false, 0).expect("start");
        let ready = || {
            p.grid
                .lock()
                .is_ok_and(|g| g.screen().contents().to_ascii_lowercase().contains("codex"))
        };
        wait_for(&p, || ready() || !p.status().running());
        assert_eq!(p.status(), Status::Live);
        assert!(ready());
        p.resize.send((36, 110)).expect("resize");
        wait_for(&p, || {
            p.grid.lock().is_ok_and(|g| g.screen().size() == (36, 110)) && ready()
        });
        let state = p.status.clone();
        drop(p);
        assert!(!state.lock().expect("status").running());
    }
    #[test]
    fn powershell_wrapper_splats_args_from_json_env() {
        let script = powershell_agent_command(false, false, false, true, "resume abc-123");
        assert!(script.contains("KROSNA_AGENT_ARGS"));
        assert!(script.contains("ConvertFrom-Json -InputObject $env:KROSNA_AGENT_ARGS | ForEach-Object { $_ }"));
        assert!(script.contains("Remove-Item Env:KROSNA_AGENT_ARGS"));
        assert!(script.contains("& $env:KROSNA_AGENT_ENTRY @krosnaArgs resume abc-123"));
        let prompt_script = powershell_agent_command(false, true, true, true, "");
        assert!(prompt_script.contains("@krosnaArgs --settings $env:KROSNA_CLAUDE_SETTINGS"));
        let version_script = powershell_agent_command(true, false, false, true, "resume abc");
        assert_eq!(version_script, "& $env:KROSNA_AGENT_ENTRY --version; exit $LASTEXITCODE");
    }
    #[test]
    #[ignore = "requires locally installed agent CLIs"]
    fn installed_agent_versions_in_conpty() {
        let temp = tempfile::tempdir().expect("temp");
        let root = dunce::canonicalize(temp.path()).expect("root");
        for agent in Agent::ALL {
            if matches!(agent, Agent::PowerShell | Agent::Cmd) {
                continue;
            }
            let (p, _events) =
                Process::start(root.clone(), root.clone(), agent, 0, true, 0).expect("start");
            wait_for(&p, || !p.status().running());
            let text = p.grid.lock().expect("screen").screen().contents();
            println!("{agent:?} {:?} bytes={}", p.status(), text.len());
            assert_eq!(p.status(), Status::Exited(0), "{agent:?}");
            assert!(text.contains(|c: char| c.is_ascii_digit()), "{agent:?}");
        }
    }
}
