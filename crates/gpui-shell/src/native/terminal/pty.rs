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

pub type Grid = Arc<Mutex<Parser<Reports>>>;
pub struct Reports(mpsc::SyncSender<String>);
impl vt100::Callbacks for Reports {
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

fn command(
    agent: Agent,
    cwd: &Path,
    palette: usize,
    version: bool,
    effort: usize,
) -> Result<CommandBuilder, String> {
    let names = names(agent);
    let effort = crate::model::effort(effort).filter(|_| agent == Agent::Codex && !version);
    let mut cmd = match agent {
        Agent::Cmd => {
            let mut cmd = CommandBuilder::new(system("cmd.exe"));
            cmd.arg("/d");
            cmd
        }
        Agent::PowerShell => {
            let mut cmd = CommandBuilder::new(powershell());
            cmd.args(["-NoLogo", "-NoProfile"]);
            cmd
        }
        _ => {
            let path = executable(names).ok_or_else(|| "NOT_FOUND".to_string())?;
            if matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("exe" | "com")
            ) {
                let mut cmd = CommandBuilder::new(path);
                if version {
                    cmd.arg("--version");
                } else if let Some(level) = effort {
                    cmd.arg("-c");
                    cmd.arg(format!("model_reasoning_effort={level}"));
                }
                cmd
            } else {
                // npm 入口路径作为数据传入，不拼接项目路径或用户输入到命令文本。
                let mut cmd = CommandBuilder::new(powershell());
                cmd.env("KROSNA_AGENT_ENTRY", path);
                if let Some(level) = effort {
                    cmd.env("KROSNA_EFFORT", level);
                }
                cmd.args([
                    "-NoLogo",
                    "-NoProfile",
                    "-Command",
                    if version {
                        "& $env:KROSNA_AGENT_ENTRY --version; exit $LASTEXITCODE"
                    }else if effort.is_some(){
"& $env:KROSNA_AGENT_ENTRY -c model_reasoning_effort=$env:KROSNA_EFFORT; exit $LASTEXITCODE"
} else {
                        "& $env:KROSNA_AGENT_ENTRY; exit $LASTEXITCODE"
                    },
                ]);
                cmd
            }
        }
    };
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
    pub input: mpsc::SyncSender<String>,
    pub grid: Grid,
    pub status: Arc<Mutex<Status>>,
    pub resize: mpsc::Sender<(u16, u16)>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Process {
    pub fn start(
        root: PathBuf,
        cwd: PathBuf,
        agent: Agent,
        palette: usize,
        version: bool,
        effort: usize,
    ) -> Result<(Self, async_channel::Receiver<()>), String> {
        let (input, rx) = mpsc::sync_channel::<String>(256);
        let (resize, control) = mpsc::channel();
        let (wake, events) = async_channel::bounded(1);
        let grid = Arc::new(Mutex::new(Parser::new_with_callbacks(
            30,
            100,
            4096,
            Reports(input.clone()),
        )));
        let status = Arc::new(Mutex::new(Status::Starting));
        let state = status.clone();
        let screen = grid.clone();
        let finish_input = input.clone();
        let worker = thread::Builder::new()
            .name("native-pty".into())
            .spawn(move || {
                let run = || -> Result<u32, String> {
                    let cwd = model::inside(&root, &cwd).map_err(err)?;
                    let cmd = command(agent, &cwd, palette, version, effort)?;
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
                                parser.process(&buffer[..n]);
                                drop(parser);
                                let _ = redraw.try_send(());
                            }
                            let _ = redraw.try_send(());
                        })
                        .map_err(err)?;
                    thread::Builder::new()
                        .name("native-pty-writer".into())
                        .spawn(move || {
                            for bytes in rx {
                                if bytes.is_empty() {
                                    break;
                                }
                                if writer
                                    .write_all(bytes.as_bytes())
                                    .and_then(|_| writer.flush())
                                    .is_err()
                                {
                                    break;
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
                input,
                grid,
                status,
                resize,
                worker: Some(worker),
            },
            events,
        ))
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
