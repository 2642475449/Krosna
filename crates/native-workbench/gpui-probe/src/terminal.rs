//! ConPTY 负责进程和字节流，VT 屏幕与 IME 预编辑由同一个 GPUI 画布绘制。
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Subscription, UTF16Selection,
    Window,
};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use std::{
    cell::Cell,
    io::{Read, Write},
    ops::Range,
    path::Path,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
    thread,
};
use vt100::{Color, Parser, Screen};

const BG: u32 = 0x10151c;
const FG: u32 = 0xd9e2ea;
const ROW: f32 = 20.;
const FONT: f32 = 14.;
type Position = (u16, u16);
fn packed(r: u8, g: u8, b: u8) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

pub struct Terminal {
    master: Rc<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    input: mpsc::SyncSender<String>,
    parser: Arc<Mutex<Parser<Reports>>>,
    focus: FocusHandle,
    blur: Option<Subscription>,
    cursor: Rc<Cell<Point<Pixels>>>,
    origin: Rc<Cell<Point<Pixels>>>,
    width: Pixels,
    selection: Option<(Position, Position)>,
    preedit: String,
    scroll: f32,
    input_error: bool,
}

fn size_pty(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl Terminal {
    pub fn contains_output(&self, needle: &str) -> bool {
        self.parser
            .lock()
            .is_ok_and(|p| p.screen().contents().contains(needle))
    }
    pub fn new(cwd: &Path, cx: &mut Context<Self>) -> Result<Self, String> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = CommandBuilder::new(
            Path::new(&root).join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        );
        command.args(["-NoLogo", "-NoProfile"]);
        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        let initial = size_pty(30, 100);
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
        let (wake, notify) = async_channel::bounded(1);
        let output = parser.clone();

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
                    let _ = wake.try_send(());
                }
                let _ = wake.try_send(());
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

        // 容量一即可合并高频通知。空闲时不向主线程发送定时刷新。
        cx.spawn(async move |this, cx| {
            while notify.recv().await.is_ok() {
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(8))
                    .await;
            }
        })
        .detach();
        Ok(Self {
            master: Rc::from(pair.master),
            child,
            input,
            parser,
            focus: cx.focus_handle(),
            blur: None,
            cursor: Default::default(),
            origin: Default::default(),
            width: px(8.),
            selection: None,
            preedit: String::new(),
            scroll: 0.,
            input_error: false,
        })
    }
}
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

fn ansi(color: Color, default: u32, bold: bool) -> u32 {
    // ANSI 16 色和 xterm 256 色立方体。
    const BASIC: [u32; 16] = [
        0x242731, 0xe75d67, 0x85bc70, 0xe5c07b, 0x619cea, 0xc678dd, 0x56b6c2, 0xabb2bf, 0x687283,
        0xff828c, 0xb3e69f, 0xffdb99, 0x89beff, 0xe3a0fc, 0x7de4ef, 0xf0f1f3,
    ];
    match color {
        Color::Default => default,
        Color::Rgb(r, g, b) => packed(r, g, b),
        Color::Idx(i @ 0..=15) => {
            let index = if bold && i < 8 { i + 8 } else { i };
            let [_, r, g, b] = BASIC[index as usize].to_be_bytes();
            packed(r, g, b)
        }
        Color::Idx(i @ 16..=231) => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            packed(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        Color::Idx(i) => u32::from(8 + (i - 232) * 10) * 0x010101,
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn encode(key: &str, m: gpui::Modifiers, application: bool) -> String {
    let arrow = match key {
        "up" => 'A',
        "down" => 'B',
        "right" => 'C',
        "left" => 'D',
        "home" => 'H',
        "end" => 'F',
        _ => ' ',
    };
    if arrow != ' ' {
        let mode = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;
        return match (mode, application) {
            (1, true) => format!("\x1bO{arrow}"),
            (1, false) => format!("\x1b[{arrow}"),
            _ => format!("\x1b[1;{mode}{arrow}"),
        };
    }
    if m.control && !m.alt && key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        return char::from(key.as_bytes()[0] & 31).to_string();
    }
    match key {
        "enter" => "\r",
        "escape" => "\x1b",
        "tab" if m.shift => "\x1b[Z",
        "tab" => "\t",
        "backspace" => "\x7f",
        "insert" => "\x1b[2~",
        "delete" => "\x1b[3~",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        "f2" => "\x1bOQ",
        "f3" => "\x1bOR",
        "f4" => "\x1bOS",
        "f5" => "\x1b[15~",
        "f7" => "\x1b[18~",
        "f8" => "\x1b[19~",
        "f9" => "\x1b[20~",
        "f10" => "\x1b[21~",
        "f11" => "\x1b[23~",
        "f12" => "\x1b[24~",
        _ => "",
    }
    .to_owned()
}

impl Terminal {
    pub fn cancel_composition(&mut self, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }
    fn send(&mut self, text: String, cx: &mut Context<Self>) {
        if !text.is_empty() {
            if let Ok(mut p) = self.parser.lock() {
                p.screen_mut().set_scrollback(0);
            }
            self.selection = None;
            self.input_error = self.input.try_send(text).is_err();
        }
        cx.notify();
    }
    fn hit(&self, pos: Point<Pixels>) -> Position {
        let p = pos - self.origin.get();
        let (rows, cols) = self.parser.lock().map_or((1, 1), |p| p.screen().size());
        (
            ((p.y / px(ROW)) as u16).min(rows - 1),
            ((p.x / self.width) as u16).min(cols - 1),
        )
    }
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || !self.preedit.is_empty() {
            return;
        }
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let text = if m.control && k == "v" {
            let s = cx
                .read_from_clipboard()
                .and_then(|x| x.text())
                .unwrap_or_default()
                .replace('\x1b', "")
                .replace("\r\n", "\n")
                .replace('\n', "\r");
            if self
                .parser
                .lock()
                .is_ok_and(|p| p.screen().bracketed_paste())
            {
                format!("\x1b[200~{s}\x1b[201~")
            } else {
                s
            }
        } else if m.control && k == "c" && (self.selection.is_some() || m.shift) {
            if let Some((a, b)) = self.selection.take() {
                let ((row, col), (end, last)) = (a.min(b), a.max(b));
                if let Ok(p) = self.parser.lock() {
                    let s = p.screen().contents_between(row, col, end, last + 1);
                    cx.write_to_clipboard(ClipboardItem::new_string(s));
                }
            }
            String::new()
        } else {
            let s = encode(
                k,
                m,
                self.parser
                    .lock()
                    .is_ok_and(|p| p.screen().application_cursor()),
            );
            // 普通字符和中文通过平台输入服务提交，避免重复发送。
            if s.is_empty() {
                return;
            }
            s
        };
        cx.stop_propagation();
        window.prevent_default();
        self.send(text, cx);
    }
    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll += e.delta.pixel_delta(px(ROW)).y / px(ROW);
        let lines = self.scroll.trunc() as i32;
        self.scroll -= lines as f32;
        if lines == 0 {
            return;
        }
        self.selection = None;
        let mut text = String::new();
        if let Ok(mut p) = self.parser.lock() {
            let screen = p.screen_mut();
            if screen.alternate_screen() && self.focus.is_focused(window) {
                let key = if lines > 0 { "up" } else { "down" };
                text = encode(key, Default::default(), screen.application_cursor())
                    .repeat(lines.unsigned_abs().min(30) as usize);
            } else {
                screen.set_scrollback((screen.scrollback() as i32 + lines).max(0) as usize);
            }
        }
        self.send(text, cx);
        cx.stop_propagation();
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let units: Vec<_> = self.preedit.encode_utf16().collect();
        let r = r.start.min(units.len())..r.end.min(units.len());
        *adjusted = Some(r.clone());
        Some(String::from_utf16_lossy(units.get(r)?))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.preedit.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.is_empty()).then(|| 0..self.preedit.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_composition(cx);
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) {
            self.preedit.clear();
            self.send(text.to_owned(), cx);
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) {
            self.preedit = text.replace(['\r', '\n'], "");
            cx.notify();
        }
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(self.cursor.get(), size(self.width, px(ROW))))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

struct Span {
    row: u16,
    col: u16,
    cells: u16,
    text: String,
    fg: u32,
    bg: u32,
    underline: bool,
}

// 只复制可见区，合并同色 ASCII 段。字形排版期间不占用 PTY 锁。
fn snapshot(screen: &Screen, selection: Option<(Position, Position)>) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let (rows, cols) = screen.size();
    for row in 0..rows {
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let mut fg = ansi(cell.fgcolor(), FG, cell.bold());
            let mut bg = ansi(cell.bgcolor(), BG, false);
            if cell.inverse() {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selection.is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&(row, col))) {
                fg = 0xffffff;
                bg = 0x22546b;
            }
            let underline = cell.underline();
            let text = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            if text == " " && bg == BG && !underline {
                continue;
            }
            if let Some(last) = spans.last_mut() {
                if text.is_ascii()
                    && last.row == row
                    && last.col + last.cells == col
                    && last.fg == fg
                    && last.bg == bg
                    && last.underline == underline
                    && last.text.is_ascii()
                {
                    last.cells += 1;
                    last.text.push_str(text);
                    continue;
                }
            }
            spans.push(Span {
                row,
                col,
                cells: if cell.is_wide() { 2 } else { 1 },
                text: text.to_owned(),
                fg,
                bg,
                underline,
            });
        }
    }
    spans
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.cancel_composition(cx)
            }));
        }
        let view = cx.entity();
        let parser = self.parser.clone();
        let master = self.master.clone();
        let origin = self.origin.clone();
        let cursor = self.cursor.clone();
        let focus = self.focus.clone();
        let selection = self.selection;
        let preedit = self.preedit.clone();
        let exited = matches!(self.child.try_wait(), Ok(Some(_)));
        let status = if exited {
            Some("[PowerShell exited]")
        } else if self.input_error {
            Some("[PTY input failed]")
        } else {
            None
        };
        let mut run = window.text_style().to_run(1);
        run.font = gpui::font("Consolas");
        let width = window
            .text_system()
            .shape_line("M".into(), px(FONT), std::slice::from_ref(&run), None)
            .width()
            .max(px(1.));
        self.width = width;
        div()
            .size_full()
            .bg(rgb(BG))
            .cursor_text()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    let pos = this.hit(e.position);
                    this.selection = Some((pos, pos));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if e.dragging() {
                    if let Some((a, _)) = this.selection {
                        this.selection = Some((a, this.hit(e.position)));
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.selection.is_some_and(|(a, b)| a == b) {
                        this.selection = None;
                        cx.notify();
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        let active = focus.is_focused(window);
                        origin.set(bounds.origin);
                        let height = px(ROW);
                        let rows = (bounds.size.height / height).clamp(1., 256.) as u16;
                        let cols = (bounds.size.width / width).clamp(2., 512.) as u16;
                        let resize = parser
                            .lock()
                            .is_ok_and(|p| p.screen().size() != (rows, cols));
                        // resize 可能阻塞等待输出排空，必须在锁外执行。
                        if resize && master.resize(size_pty(rows, cols)).is_ok() {
                            if let Ok(mut p) = parser.lock() {
                                p.screen_mut().set_size(rows, cols);
                            }
                        }
                        let Ok(p) = parser.lock() else {
                            return;
                        };
                        let screen = p.screen();
                        let (y, x) = screen.cursor_position();
                        let visible = !screen.hide_cursor() && screen.scrollback() == 0;
                        let spans = snapshot(screen, selection);
                        drop(p);
                        let xy = |r: u16, c: u16| {
                            bounds.origin + point(width * c as f32, height * r as f32)
                        };
                        let caret = xy(y, x.min(cols - 1));
                        cursor.set(caret);
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            let draw = |text: String,
                                        pos: Point<Pixels>,
                                        color: u32,
                                        window: &mut Window,
                                        cx: &mut App| {
                                let mut style = run.clone();
                                style.len = text.len();
                                style.color = rgb(color).into();
                                let line = window.text_system().shape_line(
                                    text.into(),
                                    px(FONT),
                                    &[style],
                                    None,
                                );
                                let _ = line.paint(
                                    pos,
                                    height,
                                    gpui::TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            };
                            for s in spans {
                                let pos = xy(s.row, s.col);
                                let w = width * s.cells as f32;
                                if s.bg != BG {
                                    window.paint_quad(fill(
                                        Bounds::new(pos, size(w, height)),
                                        rgb(s.bg),
                                    ));
                                }
                                if s.underline {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            pos + point(px(0.), height - px(2.)),
                                            size(w, px(1.)),
                                        ),
                                        rgb(s.fg),
                                    ));
                                }
                                draw(s.text, pos, s.fg, window, cx);
                            }
                            if active && visible {
                                window.paint_quad(fill(
                                    Bounds::new(caret, size(px(2.), height)),
                                    rgb(0x6de7c7),
                                ));
                            }
                            if active && !preedit.is_empty() {
                                draw(preedit, caret, 0x6de7c7, window, cx);
                            }
                            if let Some(status) = status {
                                draw(status.into(), xy(rows - 1, 0), 0xe5c07b, window, cx);
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vt_spans_preserve_wide_columns_and_colors() {
        let mut parser = Parser::new(4, 40, 20);
        parser.process("\x1b[38;2;10;20;30mab中文d".as_bytes());
        let spans = snapshot(parser.screen(), None);
        assert_eq!(spans[0].text, "ab");
        assert_eq!(spans[0].fg, 0x0a141e);
        assert_eq!(spans[3].col, 6);
    }
    #[test]
    fn control_and_cursor_keys() {
        assert_eq!(
            encode(
                "c",
                gpui::Modifiers {
                    control: true,
                    ..Default::default()
                },
                false
            ),
            "\x03"
        );
        assert_eq!(encode("up", Default::default(), true), "\x1bOA");
        assert!(encode("f6", Default::default(), false).is_empty());
    }
}
