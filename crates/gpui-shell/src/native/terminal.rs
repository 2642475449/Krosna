//! ConPTY 负责进程和字节流，VT 屏幕与 IME 预编辑由同一个 GPUI 画布绘制。
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Subscription, UTF16Selection,
    Window,
};

mod glyphs;
mod grid;
mod pty;
use super::model::Agent;
use grid::Palette;
use pty::Process;
pub use pty::Status;
use std::{cell::Cell, ops::Range, path::PathBuf, rc::Rc};
use vt100::{Color, Screen};
pub enum Event {
    State,
    File(PathBuf),
}
impl gpui::EventEmitter<Event> for Terminal {}

type Position = (u16, u16);
fn packed(r: u8, g: u8, b: u8) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

pub struct Terminal {
    process: Process,
    pub font_size: f32,
    pub status: Status,
    palette: Palette,
    labels: serde_json::Value,
    cwd: PathBuf,
    requested: Rc<Cell<(u16, u16)>>,
    search: Option<String>,
    mouse: Option<Position>,
    focus: FocusHandle,
    blur: Option<Subscription>,
    cursor: Rc<Cell<Point<Pixels>>>,
    origin: Rc<Cell<Point<Pixels>>>,
    width: Pixels,
    height: Pixels,
    selection: Option<(Position, Position)>,
    preedit: String,
    scroll: f32,
    input_error: bool,
}

impl Terminal {
    pub fn appearance(
        &mut self,
        palette: usize,
        labels: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.palette = Palette::new(palette);
        self.labels = labels;
        cx.notify();
    }
    pub fn start(
        root: PathBuf,
        cwd: PathBuf,
        agent: Agent,
        effort: usize,
        palette: usize,
        labels: serde_json::Value,
        cx: &mut App,
    ) -> Result<gpui::Entity<Self>, String> {
        let (process, notify) = Process::start(root, cwd.clone(), agent, palette, false, effort)?;
        Ok(cx.new(move |cx: &mut Context<Self>| {
            cx.spawn(async move |this, cx| {
                while notify.recv().await.is_ok() {
                    if this
                        .update(cx, |this, cx| {
                            let status = this.process.status();
                            if this.status != status {
                                this.status = status;
                                cx.emit(Event::State);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(8))
                        .await;
                }
            })
            .detach();
            Self {
                process,
                font_size: 14.,
                cwd,
                status: Status::Starting,
                palette: Palette::new(palette),
                labels,
                requested: Default::default(),
                search: None,
                mouse: None,
                focus: cx.focus_handle(),
                blur: None,
                cursor: Default::default(),
                origin: Default::default(),
                width: px(8.),
                height: px(16.),
                selection: None,
                preedit: String::new(),
                scroll: 0.,
                input_error: false,
            }
        }))
    }
}
fn ansi(color: Color, default: u32, bold: bool, palette: Palette) -> u32 {
    match color {
        Color::Default => default,
        Color::Rgb(r, g, b) => packed(r, g, b),
        Color::Idx(i @ 0..=15) => {
            let index = if bold && i < 8 { i + 8 } else { i };
            let [_, r, g, b] = palette.basic[index as usize].to_be_bytes();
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
        "f1" => "\x1bOP",
        "f6" => "\x1b[17~",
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
        if !text.is_empty() && self.status.running() {
            if let Ok(mut p) = self.process.grid.lock() {
                p.screen_mut().set_scrollback(0);
            }
            self.selection = None;
            self.input_error = self.process.input.try_send(text).is_err();
        }
        cx.notify();
    }

    fn find(&mut self, next: bool, back: bool, cx: &mut Context<Self>) {
        if let Ok(mut p) = self.process.grid.lock() {
            self.selection = grid::find(
                p.screen_mut(),
                self.search.as_deref().unwrap_or_default(),
                if next { self.selection } else { None },
                back,
            );
        }
        cx.notify();
    }
    pub fn submit(&mut self, command: String, cx: &mut Context<Self>) {
        self.send(format!("{command}\r"), cx);
    }
    pub fn contains_output(&self, needle: &str) -> bool {
        self.process
            .grid
            .lock()
            .is_ok_and(|p| p.screen().contents().contains(needle))
    }
    fn hit(&self, pos: Point<Pixels>) -> Position {
        let p = pos - self.origin.get();
        let (rows, cols) = self
            .process
            .grid
            .lock()
            .map_or((1, 1), |p| p.screen().size());
        (
            ((p.y / self.height) as u16).min(rows - 1),
            ((p.x / self.width) as u16).min(cols - 1),
        )
    }
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || !self.preedit.is_empty() {
            return;
        }
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;

        if m.control && k == "f" {
            self.search = Some(String::new());
            self.selection = None;
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.search.is_some() {
            match k {
                "escape" => {
                    self.search = None;
                    self.selection = None;
                }
                "enter" => self.find(true, m.shift, cx),
                "backspace" => {
                    if let Some(q) = &mut self.search {
                        q.pop();
                    }
                    self.find(false, false, cx);
                }
                "v" if m.control => {
                    self.search = cx
                        .read_from_clipboard()
                        .and_then(|v| v.text())
                        .map(|s| s.lines().next().unwrap_or_default().to_owned());
                    self.find(false, false, cx);
                }
                _ => return,
            }
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let text = if m.control && k == "v" {
            let s = cx
                .read_from_clipboard()
                .and_then(|x| x.text())
                .unwrap_or_default()
                .replace('\x1b', "")
                .replace("\r\n", "\n")
                .replace('\n', "\r");
            if self
                .process
                .grid
                .lock()
                .is_ok_and(|p| p.screen().bracketed_paste())
            {
                format!("\x1b[200~{s}\x1b[201~")
            } else if s.contains('\r') {
                let label = |key: &str| self.labels[key].as_str().unwrap_or_default().to_owned();
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    &label("pasteConfirm"),
                    None,
                    &[label("cancel").as_str(), label("paste").as_str()],
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    if answer.await == Ok(1) {
                        let _ = this.update(cx, |this, cx| this.send(s, cx));
                    }
                })
                .detach();
                String::new()
            } else {
                s
            }
        } else if m.control && k == "c" && (self.selection.is_some() || m.shift) {
            if let Some((a, b)) = self.selection.take() {
                let ((row, col), (end, last)) = (a.min(b), a.max(b));
                if let Ok(p) = self.process.grid.lock() {
                    let s = p.screen().contents_between(row, col, end, last + 1);
                    cx.write_to_clipboard(ClipboardItem::new_string(s));
                }
            }
            String::new()
        } else {
            let s = encode(
                k,
                m,
                self.process
                    .grid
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

    fn mouse_report(
        &mut self,
        (row, col): Position,
        button: u8,
        release: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        use vt100::MouseProtocolMode as Mode;
        let Ok(p) = self.process.grid.lock() else {
            return false;
        };
        let s = p.screen();
        let mode = s.mouse_protocol_mode();
        if mode == Mode::None || s.mouse_protocol_encoding() != vt100::MouseProtocolEncoding::Sgr {
            return false;
        }
        if button == 32 && !matches!(mode, Mode::ButtonMotion | Mode::AnyMotion) {
            return false;
        }
        drop(p);
        self.send(
            format!(
                "\x1b[<{button};{};{}{}",
                col + 1,
                row + 1,
                if release { 'm' } else { 'M' }
            ),
            cx,
        );
        true
    }
    fn scroll(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll += e.delta.pixel_delta(self.height).y / self.height;
        let lines = self.scroll.trunc() as i32;
        self.scroll -= lines as f32;
        if lines == 0 {
            return;
        }
        self.selection = None;
        if !e.modifiers.shift
            && self.mouse_report(
                self.hit(e.position),
                if lines > 0 { 64 } else { 65 },
                false,
                cx,
            )
        {
            cx.stop_propagation();
            return;
        }
        let mut text = String::new();
        if let Ok(mut p) = self.process.grid.lock() {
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
            if let Some(query) = &mut self.search {
                query.push_str(text);
                self.find(false, false, cx);
            } else {
                self.send(text.to_owned(), cx);
            }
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
        Some(Bounds::new(
            self.cursor.get(),
            size(self.width, self.height),
        ))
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
    bold: bool,
    italic: bool,
}

// 只复制可见区，合并同色 ASCII 段。字形排版期间不占用 PTY 锁。
fn snapshot(
    screen: &Screen,
    selection: Option<(Position, Position)>,
    palette: Palette,
) -> Vec<Span> {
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
            let mut fg = ansi(cell.fgcolor(), palette.fg, cell.bold(), palette);
            let mut bg = ansi(cell.bgcolor(), palette.bg, false, palette);
            if cell.inverse() {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selection.is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&(row, col))) {
                fg = palette.fg;
                bg = palette.selected;
            }
            let underline = cell.underline();
            let text = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            if text == " " && bg == palette.bg && !underline {
                continue;
            }
            if let Some(last) = spans.last_mut() {
                if text.is_ascii()
                    && last.row == row
                    && last.col + last.cells == col
                    && last.fg == fg
                    && last.bg == bg
                    && last.bold == cell.bold()
                    && last.italic == cell.italic()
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
                bold: cell.bold(),
                italic: cell.italic(),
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
        let parser = self.process.grid.clone();
        let resize_tx = self.process.resize.clone();
        let requested = self.requested.clone();
        let palette = self.palette;
        let origin = self.origin.clone();
        let cursor = self.cursor.clone();
        let focus = self.focus.clone();
        let selection = self.selection;
        let preedit = self.preedit.clone();

        let status = if self.input_error {
            Some(
                self.labels["inputError"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        } else {
            None
        };
        let find = self.search.as_ref().map(|q| {
            format!(
                "{}  {}{}  {}",
                self.labels["find"].as_str().unwrap_or_default(),
                q,
                self.preedit,
                if !q.is_empty() && selection.is_none() {
                    self.labels["noMatch"].as_str().unwrap_or_default()
                } else {
                    ""
                }
            )
        });
        let font_size = self.font_size;
        let mut run = window.text_style().to_run(1);
        static FONT: std::sync::OnceLock<gpui::Font> = std::sync::OnceLock::new();
        run.font = FONT
            .get_or_init(|| {
                let names = window.text_system().all_font_names();
                let family = ["Cascadia Code", "Fira Code"]
                    .into_iter()
                    .find(|family| names.iter().any(|name| name == family))
                    .unwrap_or(crate::style::CODE);
                let mut font = gpui::font(family);
                font.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
                    "Microsoft YaHei UI".into(),
                    "Segoe UI Emoji".into(),
                ]));
                font
            })
            .clone();
        let scale = window.scale_factor();
        let snap = |v: f32| px((v * scale).round() / scale);
        let height = snap((font_size * 8. / 7.).round());
        self.height = height;
        let width = window
            .text_system()
            .shape_line("M".into(), px(font_size), std::slice::from_ref(&run), None)
            .width()
            .max(px(1.));
        let width = snap(f32::from(width));
        self.width = width;
        div()
            .size_full()
            .bg(rgb(palette.bg))
            .cursor_text()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    let pos = this.hit(e.position);

                    if e.modifiers.control {
                        let token = this
                            .process
                            .grid
                            .lock()
                            .ok()
                            .and_then(|p| grid::link(p.screen(), pos));
                        if let Some(token) = token {
                            if token.starts_with("https://") || token.starts_with("http://") {
                                cx.open_url(&token);
                            } else {
                                let mut file = token.as_str();
                                for _ in 0..2 {
                                    if let Some((prefix, _)) = file
                                        .rsplit_once(':')
                                        .filter(|(_, n)| n.parse::<u32>().is_ok())
                                    {
                                        file = prefix;
                                    }
                                }
                                cx.emit(Event::File(this.cwd.join(file)));
                            }
                        }
                        return;
                    }
                    if !e.modifiers.shift && this.mouse_report(pos, 0, false, cx) {
                        this.mouse = Some(pos);
                        return;
                    }
                    this.selection = Some((pos, pos));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.mouse.is_some() && e.dragging() {
                    let pos = this.hit(e.position);
                    if this.mouse != Some(pos) {
                        this.mouse_report(pos, 32, false, cx);
                        this.mouse = Some(pos);
                    }
                    return;
                }
                if e.dragging() {
                    if let Some((a, _)) = this.selection {
                        this.selection = Some((a, this.hit(e.position)));
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, e: &gpui::MouseUpEvent, _, cx| {
                    if this.mouse.take().is_some() {
                        this.mouse_report(this.hit(e.position), 0, true, cx);
                        return;
                    }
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

                        let rows = (bounds.size.height / height).clamp(1., 256.) as u16;
                        let cols = (bounds.size.width / width).clamp(2., 512.) as u16;
                        if requested.replace((rows, cols)) != (rows, cols) {
                            let _ = resize_tx.send((rows, cols));
                        }
                        let Ok(p) = parser.lock() else {
                            return;
                        };
                        let screen = p.screen();
                        let (y, x) = screen.cursor_position();
                        let visible = !screen.hide_cursor() && screen.scrollback() == 0;
                        let spans = snapshot(screen, selection, palette);
                        drop(p);
                        let xy = |r: u16, c: u16| {
                            bounds.origin + point(width * c as f32, height * r as f32)
                        };
                        let caret = if let Some(query) = &find {
                            xy(0, (query.chars().count() as u16).min(cols - 1))
                        } else {
                            xy(y, x.min(cols - 1))
                        };
                        cursor.set(caret);
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            let draw = |text: String,
                                        pos: Point<Pixels>,
                                        color: u32,
                                        bold: bool,
                                        italic: bool,
                                        window: &mut Window,
                                        cx: &mut App| {
                                let mut style = run.clone();
                                style.len = text.len();
                                if bold {
                                    style.font.weight = gpui::FontWeight::BOLD;
                                }
                                if italic {
                                    style.font.style = gpui::FontStyle::Italic;
                                }
                                style.color = rgb(color).into();
                                let text_is_ascii = text.is_ascii();
                                let line = window.text_system().shape_line(
                                    text.into(),
                                    px(font_size),
                                    &[style],
                                    text_is_ascii.then_some(width),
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
                                if s.bg != palette.bg {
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
                                if !glyphs::paint(&s.text, pos, w, height, s.fg, window) {
                                    draw(s.text, pos, s.fg, s.bold, s.italic, window, cx);
                                }
                            }
                            if active && visible && find.is_none() {
                                window.paint_quad(fill(
                                    Bounds::new(caret, size(px(2.), height)),
                                    rgb(palette.accent),
                                ));
                            }
                            if active && !preedit.is_empty() && find.is_none() {
                                draw(preedit, caret, palette.accent, false, false, window, cx);
                            }
                            if let Some(find) = find {
                                window.paint_quad(fill(
                                    Bounds::new(bounds.origin, size(bounds.size.width, height)),
                                    rgb(palette.selected),
                                ));
                                draw(find, bounds.origin, palette.fg, false, false, window, cx);
                            }
                            if let Some(status) = status {
                                draw(
                                    status.into(),
                                    xy(rows - 1, 0),
                                    palette.accent,
                                    false,
                                    false,
                                    window,
                                    cx,
                                );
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
        let mut parser = vt100::Parser::new(4, 40, 20);
        parser.process("\x1b[38;2;10;20;30mab中文d".as_bytes());
        let spans = snapshot(parser.screen(), None, Palette::new(0));
        assert_eq!(spans[0].text, "ab");
        assert_eq!(spans[0].fg, 0x0a141e);
        assert_eq!(spans[3].col, 6);
    }
    #[test]
    fn alternate_screen_and_multibyte_chunks() {
        let mut parser = vt100::Parser::new(5, 60, 16);
        parser.process(b"primary\x1b[?1049h\x1b[?2004h\x1b[?1h\x1b[?1006h\x1b[?1002h\x1b[H");
        for chunk in "中文 e\u{301} 😀".as_bytes().chunks(2) {
            parser.process(chunk)
        }
        let screen = parser.screen();
        assert!(
            screen.alternate_screen() && screen.bracketed_paste() && screen.application_cursor()
        );
        assert_eq!(
            screen.mouse_protocol_encoding(),
            vt100::MouseProtocolEncoding::Sgr
        );
        assert!(screen.contents().contains("中文 e\u{301} 😀"));
        assert_eq!(screen.cursor_position(), (0, 9));
        parser.process(b"\x1b[?1049l");
        assert_eq!(parser.screen().contents(), "primary");
    }
    #[test]
    fn styled_cells_and_all_themes() {
        let mut parser = vt100::Parser::new(2, 40, 0);
        parser.process(b"\x1b[1;3;4;31mtest\x1b[0m plain");
        for index in 0..crate::style::THEMES.len() {
            let palette = Palette::new(index);
            let spans = snapshot(parser.screen(), None, palette);
            assert!(spans[0].bold && spans[0].italic && spans[0].underline);
            assert_eq!(spans[0].fg, palette.basic[9]);
            assert_eq!(spans[1].fg, palette.fg);
        }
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
        assert_eq!(encode("f6", Default::default(), false), "\x1b[17~");
    }
}

pub(crate) use pty::installed;
