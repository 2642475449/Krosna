//! 单窗口终端。独立读写线程避免大段输出和粘贴互相阻塞。
use eframe::egui::{self, Align2, Color32, Event, FontId, ImeEvent, Key, Rect, Sense, Ui};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    path::Path,
    sync::{mpsc, Arc, Mutex, OnceLock},
    thread,
};
use vt100::{Color, MouseProtocolEncoding, MouseProtocolMode, Parser, Screen};

type Position = (u16, u16);

struct Reports(mpsc::SyncSender<String>);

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

pub struct Terminal {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    input: mpsc::SyncSender<String>,
    parser: Arc<Mutex<Parser<Reports>>>,
    repaint: Arc<OnceLock<egui::Context>>,
    selection: Option<(Position, Position)>,
    preedit: String,
    scroll: f32,
    input_error: bool,
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Terminal {
    pub fn new(cwd: &Path) -> Result<Self, String> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = CommandBuilder::new(
            Path::new(&root).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        );
        command.args(["-NoLogo", "-NoProfile"]);
        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        Self::spawn(command)
    }

    fn spawn(command: CommandBuilder) -> Result<Self, String> {
        let initial = size(30, 100);
        let pair = portable_pty::native_pty_system()
            .openpty(initial)
            .map_err(|e| e.to_string())?;
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (input, rx) = mpsc::sync_channel::<String>(256);
        let parser = Arc::new(Mutex::new(Parser::new_with_callbacks(
            initial.rows,
            initial.cols,
            4096,
            Reports(input.clone()),
        )));
        let repaint = Arc::new(OnceLock::<egui::Context>::new());
        let output = parser.clone();
        let wake = repaint.clone();
        thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buffer = [0; 16384];
                while let Ok(n) = reader.read(&mut buffer) {
                    if n == 0 {
                        break;
                    }
                    let Ok(mut state) = output.lock() else { break };
                    state.process(&buffer[..n]);
                    drop(state);
                    if let Some(ctx) = wake.get() {
                        ctx.request_repaint();
                    }
                }
                if let Some(ctx) = wake.get() {
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        thread::Builder::new()
            .name("pty-writer".into())
            .spawn(move || {
                for s in rx {
                    if writer
                        .write_all(s.as_bytes())
                        .and_then(|_| writer.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            master: pair.master,
            child,
            input,
            parser,
            repaint,
            selection: None,
            preedit: String::new(),
            scroll: 0.0,
            input_error: false,
        })
    }

    pub fn ui(&mut self, ui: &mut Ui, active: bool, zh: bool) -> bool {
        self.repaint.get_or_init(|| ui.ctx().clone());
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        // Tab 和方向键必须留给前台 shell，避免下次 Enter 误触工具栏。
        if active {
            response.request_focus();
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        } else {
            response.surrender_focus();
        }
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        let font = FontId::monospace(14.);
        let step =
            ui.fonts(|f| egui::vec2(f.glyph_width(&font, 'M'), f.row_height(&font).ceil() + 2.));
        let cols = (rect.width() / step.x).clamp(2., 512.) as u16;
        let rows = (rect.height() / step.y).clamp(1., 256.) as u16;
        let state = self.parser.clone();
        let Ok(mut parser) = state.lock() else {
            ui.label(if zh {
                "终端解析失败"
            } else {
                "Terminal parser failed"
            });
            return false;
        };
        if parser.screen().size() != (rows, cols) {
            // ConPTY 调整窗口时可能写入输出管道，先允许读线程继续排空。
            drop(parser);
            let resized = self.master.resize(size(rows, cols)).is_ok();
            let Ok(next) = state.lock() else {
                return false;
            };
            parser = next;
            if resized {
                parser.screen_mut().set_size(rows, cols);
                self.selection = None;
            }
        }
        let screen = parser.screen_mut();
        let (rows, cols) = screen.size();
        let cell_at = |p: egui::Pos2| {
            (
                ((p.y - rect.top()) / step.y) as u16,
                ((p.x - rect.left()) / step.x) as u16,
            )
        };
        let mut bytes = String::new();
        let mut select = true;
        if active {
            let (events, shift) = ui.input(|i| (i.events.clone(), i.modifiers.shift));
            select = shift
                || screen.mouse_protocol_mode() == MouseProtocolMode::None
                || screen.mouse_protocol_encoding() != MouseProtocolEncoding::Sgr;
            for event in events {
                match event {
                    Event::Copy => {
                        if let Some((a, b)) = self.selection.take() {
                            let ((r, c), (y, x)) = (a.min(b), a.max(b));
                            ui.ctx().copy_text(screen.contents_between(r, c, y, x + 1));
                        } else if !shift {
                            bytes.push('\x03');
                        }
                    }
                    Event::Cut => bytes.push('\x18'),
                    Event::Paste(s) => {
                        let s = s
                            .replace('\x1b', "")
                            .replace("\r\n", "\n")
                            .replace('\n', "\r");
                        if screen.bracketed_paste() {
                            bytes.push_str(&format!("\x1b[200~{s}\x1b[201~"));
                        } else {
                            bytes.push_str(&s);
                        }
                    }
                    Event::Ime(ImeEvent::Preedit(s)) => self.preedit = s,
                    Event::Ime(ImeEvent::Commit(s)) => {
                        self.preedit.clear();
                        bytes.push_str(&s);
                    }
                    Event::Ime(ImeEvent::Disabled) => self.preedit.clear(),
                    Event::Text(s) if self.preedit.is_empty() => bytes.push_str(&s),
                    Event::Key {
                        pressed: true,
                        key,
                        modifiers,
                        ..
                    } if self.preedit.is_empty() => {
                        bytes.push_str(&encode(key, modifiers, screen.application_cursor()));
                    }
                    Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        ..
                    } if !select && response.hovered() && rect.contains(pos) => {
                        let (y, x) = cell_at(pos);
                        let b = match button {
                            egui::PointerButton::Primary => 0,
                            egui::PointerButton::Middle => 1,
                            _ => 2,
                        };
                        bytes.push_str(&mouse(b, x, y, pressed));
                    }
                    _ => {}
                }
            }
        } else {
            self.preedit.clear();
        }
        if response.hovered() {
            self.scroll += ui.input(|i| i.raw_scroll_delta.y) / step.y;
            let lines = self.scroll.trunc() as i32;
            self.scroll -= lines as f32;
            if lines != 0 {
                self.selection = None;
                if !select {
                    if let Some(pos) = response.hover_pos() {
                        let (y, x) = cell_at(pos);
                        bytes.push_str(
                            &mouse(if lines > 0 { 64 } else { 65 }, x, y, true)
                                .repeat(lines.unsigned_abs().min(30) as usize),
                        );
                    }
                } else if active && screen.alternate_screen() {
                    let k = if lines > 0 {
                        Key::ArrowUp
                    } else {
                        Key::ArrowDown
                    };
                    bytes.push_str(
                        &encode(k, egui::Modifiers::NONE, screen.application_cursor())
                            .repeat(lines.unsigned_abs().min(30) as usize),
                    );
                } else {
                    screen.set_scrollback((screen.scrollback() as i32 + lines).max(0) as usize);
                }
            }
        }
        if select {
            if clicked {
                self.selection = None;
            }
            if response.dragged() || response.drag_stopped() {
                let clamp = |p| {
                    let (y, x) = cell_at(p);
                    (y.min(rows - 1), x.min(cols - 1))
                };
                if let (Some(a), Some(b)) = (
                    ui.input(|i| i.pointer.press_origin()),
                    response.interact_pointer_pos(),
                ) {
                    self.selection = Some((clamp(a), clamp(b)));
                }
            }
        }
        if !bytes.is_empty() {
            self.selection = None;
            screen.set_scrollback(0);
            self.input_error = self.input.try_send(bytes).is_err();
        }
        let painter = ui.painter_at(rect);
        let origin =
            |row: u16, col: u16| rect.min + egui::vec2(col as f32 * step.x, row as f32 * step.y);
        let bg = ui.visuals().extreme_bg_color;
        let fg = ui.visuals().strong_text_color();
        painter.rect_filled(rect, 0., bg);
        for row in 0..rows {
            for col in 0..cols {
                let Some(c) = screen.cell(row, col) else {
                    continue;
                };
                if c.is_wide_continuation() {
                    continue;
                }
                let mut ink = ansi(c.fgcolor(), fg, c.bold());
                let mut fill = ansi(c.bgcolor(), bg, false);
                if c.inverse() {
                    std::mem::swap(&mut ink, &mut fill);
                }
                if self
                    .selection
                    .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&(row, col)))
                {
                    fill = ui.visuals().selection.bg_fill;
                    ink = ui.visuals().selection.stroke.color;
                }
                let pos = origin(row, col);
                let cell = Rect::from_min_size(
                    pos,
                    egui::vec2(if c.is_wide() { step.x * 2. } else { step.x }, step.y),
                );
                if fill != bg {
                    painter.rect_filled(cell, 0., fill);
                }
                if c.has_contents() {
                    painter.text(pos, Align2::LEFT_TOP, c.contents(), font.clone(), ink);
                }
                if c.underline() {
                    painter.hline(cell.x_range(), cell.bottom() - 1., (1., ink));
                }
            }
        }
        let (y, x) = screen.cursor_position();
        let cursor = Rect::from_min_size(origin(y, x.min(cols - 1)), egui::vec2(2., step.y));
        if active {
            ui.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    rect,
                    cursor_rect: cursor,
                })
            });
            if !screen.hide_cursor() && screen.scrollback() == 0 {
                painter.rect_filled(cursor, 0., fg);
            }
            if !self.preedit.is_empty() {
                painter.text(
                    cursor.right_top(),
                    Align2::LEFT_TOP,
                    &self.preedit,
                    font.clone(),
                    fg,
                );
            }
        }
        drop(parser);
        let exited = matches!(self.child.try_wait(), Ok(Some(_)));
        if exited || self.input_error {
            let text = match (exited, zh) {
                (true, true) => "进程已退出",
                (true, false) => "Process exited",
                (false, true) => "终端输入失败",
                (false, false) => "Terminal input failed",
            };
            painter.text(
                rect.right_bottom(),
                Align2::RIGHT_BOTTOM,
                text,
                font,
                ui.visuals().warn_fg_color,
            );
        }
        clicked || response.drag_started()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        #[cfg(windows)]
        if let (Some(pid), Some(root)) = (self.child.process_id(), std::env::var_os("SystemRoot")) {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(Path::new(&root).join("System32/taskkill.exe"))
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .creation_flags(0x08000000)
                .output();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mouse(button: u8, x: u16, y: u16, pressed: bool) -> String {
    format!(
        "\x1b[<{button};{};{}{}",
        x + 1,
        y + 1,
        if pressed { 'M' } else { 'm' }
    )
}

fn encode(k: Key, m: egui::Modifiers, application: bool) -> String {
    use Key::*;
    let arrow = match k {
        ArrowUp => 'A',
        ArrowDown => 'B',
        ArrowRight => 'C',
        ArrowLeft => 'D',
        Home => 'H',
        End => 'F',
        _ => ' ',
    };
    if arrow != ' ' {
        let mode = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
        return match (mode, application) {
            (1, true) => format!("\x1bO{arrow}"),
            (1, false) => format!("\x1b[{arrow}"),
            _ => format!("\x1b[1;{mode}{arrow}"),
        };
    }
    if m.ctrl && !m.alt && (A as u8..=Z as u8).contains(&(k as u8)) {
        return char::from(k as u8 - A as u8 + 1).to_string();
    }
    match k {
        Enter => "\r",
        Escape => "\x1b",
        Tab if m.shift => "\x1b[Z",
        Tab => "\t",
        Backspace => "\x7f",
        Insert => "\x1b[2~",
        Delete => "\x1b[3~",
        PageUp => "\x1b[5~",
        PageDown => "\x1b[6~",
        F1 => "\x1bOP",
        F2 => "\x1bOQ",
        F3 => "\x1bOR",
        F4 => "\x1bOS",
        F5 => "\x1b[15~",
        F6 => "\x1b[17~",
        F7 => "\x1b[18~",
        F8 => "\x1b[19~",
        F9 => "\x1b[20~",
        F10 => "\x1b[21~",
        F11 => "\x1b[23~",
        F12 => "\x1b[24~",
        _ => "",
    }
    .to_owned()
}

fn ansi(color: Color, default: Color32, bold: bool) -> Color32 {
    // ANSI 16 色和 xterm 256 色立方体。
    const BASIC: [u32; 16] = [
        0x242731, 0xe75d67, 0x85bc70, 0xe5c07b, 0x619cea, 0xc678dd, 0x56b6c2, 0xabb2bf, 0x687283,
        0xff828c, 0xb3e69f, 0xffdb99, 0x89beff, 0xe3a0fc, 0x7de4ef, 0xf0f1f3,
    ];
    match color {
        Color::Default => default,
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        Color::Idx(i @ 0..=15) => {
            let index = if bold && i < 8 { i + 8 } else { i };
            let [_, r, g, b] = BASIC[index as usize].to_be_bytes();
            Color32::from_rgb(r, g, b)
        }
        Color::Idx(i @ 16..=231) => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Color32::from_rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        Color::Idx(i) => Color32::from_gray(8 + (i - 232) * 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "requires local codex.cmd and claude.cmd, runs help only"]
    fn local_cli_help() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let term = Terminal::new(dir.path())?;
        for (cli, marker) in [("codex.cmd", "codex"), ("claude.cmd", "claude")] {
            // 不加载用户配置或发送对话，只验证两个实际 CLI 的命令行帮助。
            let line=format!("$env:CODEX_HOME=$pwd; $env:CLAUDE_CONFIG_DIR=$pwd; $env:DISABLE_TELEMETRY='1'; {cli} --help; if ($LASTEXITCODE -eq 0) {{ Write-Host ('ok-' + '{marker}') }}\r");
            term.input.send(line).map_err(|e| e.to_string())?;
            let start = Instant::now();
            loop {
                let text = term
                    .parser
                    .lock()
                    .map_err(|e| e.to_string())?
                    .screen()
                    .contents();
                if text.contains(&format!("ok-{marker}")) {
                    break;
                }
                if start.elapsed() > Duration::from_secs(20) {
                    return Err(format!("{cli} --help failed"));
                }
                thread::sleep(Duration::from_millis(30));
            }
        }
        Ok(())
    }

    #[test]
    fn keyboard_modes() {
        assert_eq!(encode(Key::C, egui::Modifiers::CTRL, false), "\x03");
        assert_eq!(encode(Key::ArrowUp, egui::Modifiers::NONE, true), "\x1bOA");
        assert_eq!(
            encode(Key::ArrowLeft, egui::Modifiers::CTRL, true),
            "\x1b[1;5D"
        );
        assert_eq!(encode(Key::Tab, egui::Modifiers::SHIFT, false), "\x1b[Z");
    }

    #[test]
    fn multibyte_and_reports() -> Result<(), String> {
        let (sender, rx) = mpsc::sync_channel(5);
        let mut p = Parser::new_with_callbacks(4, 8, 4, Reports(sender));
        for b in "\x1b[31m中文\x1b[6n".bytes() {
            p.process(&[b]);
        }
        assert_eq!(p.screen().contents(), "中文");
        assert_eq!(
            p.screen().cell(0, 2).map(|c| c.fgcolor()),
            Some(Color::Idx(1))
        );
        assert_eq!(rx.try_recv().map_err(|e| e.to_string())?, "\x1b[1;5R");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn pane_routes_only_committed_input() -> Result<(), String> {
        let mut term = Terminal::new(&std::env::temp_dir())?;
        let (tx, rx) = mpsc::sync_channel(8);
        term.input = tx;
        let ctx = egui::Context::default();
        let mut frame = |active, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700., 450.),
                )),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    term.ui(ui, active, true);
                });
            })
        };
        let commit = Event::Ime(ImeEvent::Commit("中文".into()));
        let closed = frame(
            false,
            vec![commit.clone(), Event::Text("other".into()), Event::Copy],
        );
        assert!(closed.platform_output.ime.is_none());
        let open = frame(true, vec![Event::Ime(ImeEvent::Preedit("zhong".into()))]);
        assert!(open.platform_output.ime.is_some());
        assert!(rx.try_recv().is_err());
        frame(
            true,
            vec![commit, Event::Paste("a\r\nb".into()), Event::Copy],
        );
        assert_eq!(rx.try_recv().map_err(|e| e.to_string())?, "中文a\rb\x03");
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "检查真实 PowerShell 尺寸、中文回显、Ctrl+C 和退出"]
    fn powershell_interrupt() -> Result<(), String> {
        let mut term = Terminal::new(&std::env::temp_dir())?;
        let wait_for = |needle: &str| -> Result<(), String> {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(12) {
                if term
                    .parser
                    .lock()
                    .is_ok_and(|p| p.screen().contents().contains(needle))
                {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(format!("timeout: {needle}"))
        };
        wait_for("PS ")?;
        term.master
            .resize(size(25, 90))
            .map_err(|e| e.to_string())?;
        term.parser
            .lock()
            .map_err(|e| e.to_string())?
            .screen_mut()
            .set_size(25, 90);
        let send = |s: &str| term.input.send(s.to_string()).map_err(|e| e.to_string());
        send("'宽度'+[Console]::WindowWidth; Start-Sleep -Seconds 60\r")?;
        wait_for("宽度90")?;
        send("\x03")?;
        thread::sleep(Duration::from_millis(150));
        send("'中断'+'成功'\r")?;
        wait_for("中断成功")?;
        send("exit\r")?;
        let start = Instant::now();
        while term.child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if start.elapsed() > Duration::from_secs(10) {
                return Err("exit timeout".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        let reader = Arc::downgrade(&term.parser);
        drop(term);
        for _ in 0..100 {
            if reader.upgrade().is_none() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("reader still alive".into())
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "启动 1/4/10 个真实 PowerShell 进程，重复五次"]
    fn concurrent_shells() -> Result<(), String> {
        let sample = std::env::var("KROSNA_SAMPLE_SHELLS")
            .ok()
            .map(|s| s.parse::<usize>().map_err(|e| e.to_string()))
            .transpose()?;
        if !matches!(sample, None | Some(1 | 4 | 10)) {
            return Err("sample must be 1, 4 or 10".into());
        }
        for n in [1, 4, 10] {
            if sample.is_some_and(|x| x != n) {
                continue;
            }
            for run in 1..=if sample.is_some() { 1 } else { 5 } {
                let start = Instant::now();
                let mut terms: Vec<_> = (0..n)
                    .map(|_| Terminal::new(&std::env::temp_dir()))
                    .collect::<Result<_, _>>()?;
                let wait_for = |needle: &str| -> Result<(), String> {
                    let stamp = Instant::now();
                    loop {
                        if terms.iter().all(|term| {
                            term.parser
                                .lock()
                                .is_ok_and(|p| p.screen().contents().contains(needle))
                        }) {
                            return Ok(());
                        }
                        if stamp.elapsed() > Duration::from_secs(30) {
                            return Err(format!("timeout: {needle}"));
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                };
                wait_for("PS ")?;
                let ready = start.elapsed();
                let send = |line: &str| -> Result<(), String> {
                    for term in &terms {
                        term.input
                            .send(line.to_string())
                            .map_err(|e| e.to_string())?;
                    }
                    Ok(())
                };
                let echo = Instant::now();
                send("'ECHO'+'-OK'\r")?;
                wait_for("ECHO-OK")?;
                let echoed = echo.elapsed();
                let load = Instant::now();
                send("1..1000 | % { [Console]::WriteLine('ROW-'+$_) }\r")?;
                wait_for("ROW-1000")?;
                let loaded = load.elapsed();
                for term in &terms {
                    let mut p = term.parser.lock().map_err(|e| e.to_string())?;
                    let screen = p.screen_mut();
                    let mut lines = std::collections::HashSet::new();
                    for page in 0..40 {
                        screen.set_scrollback(page * 30);
                        for s in screen.contents().lines() {
                            if let Some(i) = s
                                .trim()
                                .strip_prefix("ROW-")
                                .and_then(|s| s.parse::<u32>().ok())
                            {
                                lines.insert(i);
                            }
                        }
                    }
                    assert_eq!(lines.len(), 1000);
                }
                let close = Instant::now();
                send("exit\r")?;
                for term in &mut terms {
                    while term.child.try_wait().map_err(|e| e.to_string())?.is_none() {
                        if close.elapsed() > Duration::from_secs(15) {
                            return Err("exit timeout".into());
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                drop(terms);
                let elapsed = close.elapsed();
                if sample.is_some() {
                    // 留出窗口，记录回收后测试宿主仍持有的线程和句柄。
                    thread::sleep(Duration::from_millis(350));
                }
                println!(
                    "pty,{n},{run},{},{},{},{}",
                    ready.as_millis(),
                    echoed.as_millis(),
                    loaded.as_millis(),
                    elapsed.as_millis()
                );
            }
        }
        Ok(())
    }
}
