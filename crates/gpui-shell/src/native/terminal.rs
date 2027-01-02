//! ConPTY 负责进程和字节流，VT 屏幕与 IME 预编辑由同一个 GPUI 画布绘制。
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, Subscription, UTF16Selection,
    Window,
};

mod frame;
mod glyphs;
mod grid;
#[cfg(test)]
mod history_tests;
pub(crate) mod links;
mod pointer;
pub(crate) mod paste;
pub(crate) mod activity;
mod completion;
mod pty;
pub(crate) mod recovery;
use super::model::Agent;
use grid::Palette;
use pty::Process;
pub use pty::{HookEnv, Status};
use std::{cell::Cell, ops::Range, path::PathBuf, rc::Rc};
use vt100::{Color, Screen};
pub enum Event {
    CommandFinished(std::time::Duration, Option<i32>),
    State,
    Input(activity::Signal),
    Title(crate::session_titles::Submission),
    ContextMenu(Point<Pixels>),
    PasteProgress,
    PasteError(&'static str),
    Dropped,
    Confirm {
        title: String,
        detail: Option<String>,
        cancel: String,
        confirm: String,
        text: String,
    },
    Link(links::Link, PathBuf, Point<Pixels>, bool),
    Hover(Option<(links::Link, PathBuf, Point<Pixels>)>),
}
impl gpui::EventEmitter<Event> for Terminal {}

type Position = (u16, u16);

// 预编辑层盖住完整字符格，避免下方的提示文字和光标透出来。
fn preedit_bounds(
    caret: Point<Pixels>,
    advance: Pixels,
    cell: gpui::Size<Pixels>,
    viewport: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let cells = ((advance + px(2.)) / cell.width).ceil().max(1.);
    let width = cell.width * cells;
    let left = caret.x.min(viewport.right() - width).max(viewport.left());
    Bounds::new(point(left, caret.y), size(width, cell.height))
}
fn packed(r: u8, g: u8, b: u8) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

pub struct Terminal {
    pub(super) owner: Option<gpui::WeakEntity<crate::Workbench>>,
    pub(crate) integration: &'static str,
    readonly: bool,
    recorder: Option<recovery::Recorder>,
    process: Process,
    frame: Rc<std::cell::RefCell<frame::Frame>>,
    font_size: f32,
    family: Option<&'static str>,
    leading: f32,
    cursor_shape: usize,
    blink: bool,
    blink_job: Option<gpui::Task<()>>,
    cursor_off: bool,
    pub status: Status,
    palette: Palette,
    labels: std::sync::Arc<serde_json::Value>,
    agent: Agent,
    shell_id: Option<String>,
    hover_link: Option<links::Link>,
    verified: Option<bool>,
    press: Option<(Position, links::Link)>,
    activation: Option<gpui::Task<()>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    cwd: PathBuf,
    requested: Rc<Cell<(u16, u16)>>,
    search: Option<String>,
    search_job: Option<gpui::Task<()>>,
    mouse: Option<Position>,
    pending_click: Option<Position>,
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
    paste: paste::Paste,
    title_input: Option<crate::session_titles::Input>,
    external_drag: Option<gpui::ExternalPaths>,
    pub runner_wrap: Option<bool>,
    pub follow: bool,
    horizontal: f32,
}

impl Terminal {
    pub(super) fn track_status(&self, status: Option<(crate::hook_ingest::CliActivity, u64)>) {
        if let Ok(mut grid) = self.process.grid.lock() {
            grid.with_activity(|tracker, _| tracker.reset(status));
        }
    }

    // 切出项目时立即释放视口和动画任务。解析器、历史和 PTY 仍由原实体持有。
    pub(super) fn idle_compaction(&self) -> impl FnOnce() + Send + 'static {
        let grid = std::sync::Arc::downgrade(&self.process.grid);
        let visible = self.process.visible.clone();
        move || {
            if visible.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            if let Some(grid) = grid.upgrade() {
                if let Ok(mut parser) = grid.try_lock() {
                    parser.screen_mut().compact_history();
                }
            }
        }
    }
    pub(super) fn park(&mut self) {
        self.set_visible(false);
        self.frame.borrow_mut().discard();
        self.blink_job = None;
        self.cursor_off = false;
        self.search_job = None;
        self.activation = None;
        self.hover_link = None;
        self.press = None;
        self.pending_click = None;
        self.external_drag = None;
        self.blur = None;
    }

    pub(super) fn set_visible(&self, visible: bool) {
        // 连续两次布局都未绘制的终端释放上个视口的缓存，保留完整解析器。
        if !self
            .process
            .visible
            .swap(visible, std::sync::atomic::Ordering::AcqRel)
            && !visible
        {
            self.frame.borrow_mut().discard();
        }
    }

    pub(super) fn apply_display(&mut self, prefs: &super::database::Preferences) {
        self.process.resize_history(prefs.scrollback);
        self.font_size = prefs.font_size as f32;
        self.family = prefs.display.family();
        self.leading = prefs.display.line_factor();
        self.cursor_shape = prefs.display.cursor;
        self.blink = prefs.display.blink;
    }

    pub fn appearance(
        &mut self,
        palette: usize,
        labels: std::sync::Arc<serde_json::Value>,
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
        labels: std::sync::Arc<serde_json::Value>,
        script: Option<String>,
        flags: Vec<String>,
        session_args: Vec<String>,
        hook_env: Option<HookEnv>,
        shell_id: Option<String>,
        prefs: &super::database::Preferences,
        cx: &mut App,
    ) -> Result<gpui::Entity<Self>, String> {
        let mut proxy = prefs.network_proxy.clone();
        if prefs.disable_proxy && proxy.mode == "system" {
            proxy.mode = "disabled".into();
        }
        let resolved_shell_id = shell_id.or_else(|| Some(prefs.display.shell_id()));
        let (mut process, notify) = Process::start_with(
            root,
            cwd.clone(),
            agent,
            palette,
            false,
            effort,
            script,
            prefs.scrollback,
            proxy,
            flags,
            session_args,
            hook_env,
            resolved_shell_id.clone(),
        )?;
        Ok(cx.new(move |cx: &mut Context<Self>| {
            if let Some(reports) = process.reports.take() {
                cx.spawn(async move |this, cx| {
                    while let Ok(report) = reports.recv().await {
                        if this.update(cx, |term, cx| match report {
                            completion::Report::Activity(signal) => {
                                if let activity::Signal::Interrupted(_, ticket) = signal {
                                    cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(activity::SETTLE).await;
                                        let _ = this.update(cx, |term, cx| {
                                            if let Ok(mut grid) = term.process.grid.lock() {
                                                grid.with_activity(|tracker, _| {
                                                    if tracker.confirm(ticket) { cx.emit(Event::Input(signal)); }
                                                });
                                            }
                                        });
                                    }).detach();
                                } else {
                                    cx.emit(Event::Input(signal));
                                }
                            }
                            completion::Report::Integration(enabled) => {
                                term.integration = if enabled { "available" } else { "command-lifecycle-unavailable" };
                                cx.emit(Event::State);
                            }
                            completion::Report::Finished(duration, exit) => {
                                cx.emit(Event::CommandFinished(duration, exit));
                            }
                        }).is_err() { break; }
                    }
                }).detach();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
                    let _ = this.update(cx, |term, cx| {
                        if term.integration == "pending" {
                            term.integration = "integration-not-reported";
                            cx.emit(Event::State);
                        }
                    });
                }).detach();
            }
            cx.spawn(async move |this, cx| {
                let mut awaiting_output = true;
                while notify.recv().await.is_ok() {
                    if this
                        .update(cx, |this, cx| {
                            if let Some(link) = &this.hover_link {
                                if this.link(link.range.0).as_ref() != Some(link) {
                                    this.hover_at(None, Default::default(), cx)
                                }
                            }
                            let status = this.process.status();
                            let first_output = awaiting_output && this.has_output();
                            awaiting_output &= !first_output;
                            if this.status != status || first_output {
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
            let mut term = Self::from_process(process, cwd, agent, palette, labels, prefs, false, cx);
            term.shell_id = resolved_shell_id;
            term
        }))
    }

    fn from_process(
        process: Process,
        cwd: PathBuf,
        agent: Agent,
        palette: usize,
        labels: std::sync::Arc<serde_json::Value>,
        prefs: &super::database::Preferences,
        readonly: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            integration: "pending",
            process,
            readonly,
            recorder: None,
            frame: Default::default(),
            font_size: prefs.font_size as f32,
            family: prefs.display.family(),
            leading: prefs.display.line_factor(),
            cursor_shape: prefs.display.cursor,
            blink: prefs.display.blink,
            owner: None,
            blink_job: None,
            cursor_off: false,
            cwd,
            agent,
            hover_link: None,
            verified: None,
            press: None,
            activation: None,
            bounds: Default::default(),
            status: if readonly { Status::Exited(0) } else { Status::Starting },
            palette: Palette::new(palette),
            labels,
            shell_id: None,
            requested: Default::default(),
            search: None,
            search_job: None,
            mouse: None,
            pending_click: None,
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
            paste: Default::default(),
            title_input: None,
            external_drag: None,
            runner_wrap: readonly.then_some(false),
            follow: true,
            horizontal: 0.,
        }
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
    pub(super) fn composing(&self) -> bool { !self.preedit.is_empty() }
    pub fn cancel_composition(&mut self, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }
    pub(crate) fn capture_first_title(&mut self) {
        self.title_input = Some(Default::default());
    }
    pub(crate) fn set_paste_session(&mut self, id: &str) {
        self.paste.session = id.to_owned();
        self.paste.cache = crate::database::clipboard::directory().ok();
    }
    pub(super) fn session_uuid(&self) -> &str {
        &self.paste.session
    }
    pub(super) fn send(&mut self, text: String, cx: &mut Context<Self>) {
        if self.paste.busy && !text.is_empty() {
            self.paste.enqueue(text);
            return;
        }
        self.write_now(text, cx);
    }
    fn write_now(&mut self, text: String, cx: &mut Context<Self>) {
        if !text.is_empty() && self.status.running() {
            if let Ok(mut p) = self.process.grid.lock() {
                p.screen_mut().set_scrollback(0);
            }
            self.selection = None;
            let sent = self.title_input.is_some().then(|| text.clone());
            self.input_error = self.process.input.try_send(text).is_err();
            if !self.input_error {
                if let Some(sent) = sent {
                    if let Some(input) = &mut self.title_input {
                        if let Some(title) = input.consume(&sent, self.agent) {
                            if !title.text.is_empty() {
                                self.title_input = None;
                            }
                            cx.emit(Event::Title(title));
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn find(&mut self, next: bool, back: bool, cx: &mut Context<Self>) {
        self.search_job = None;
        let previous = if next { self.selection } else { None };
        let query = self.search.clone().unwrap_or_default();
        let grid = self.process.grid.clone();
        if query.is_empty() {
            self.selection = None;
        } else if let Some(mut p) = grid
            .try_lock()
            .ok()
            .filter(|p| p.screen().history_len() < 5000)
        {
            self.selection = grid::find(p.screen_mut(), &query, previous, back);
        } else {
            self.selection = None;
            let grid = grid.clone();
            let source = grid.clone();
            self.search_job = Some(cx.spawn(async move |this, cx| {
                if !next {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(60))
                        .await;
                }
                let result = cx
                    .background_spawn(async move {
                        // 快照共享历史页，查找过程中不占用 PTY 的解析锁。
                        let mut screen = source.lock().ok()?.screen().clone();
                        let hit = grid::find(&mut screen, &query, previous, back)?;
                        let text = grid::selection_text(&screen, hit);
                        Some((
                            screen.history_total(),
                            screen.size(),
                            screen.alternate_screen(),
                            screen.scrollback(),
                            hit,
                            text,
                        ))
                    })
                    .await;
                // 解析器忙时让出事件循环，避免等待输出批次完成。
                let mut locked = loop {
                    match grid.try_lock() {
                        Ok(parser) => break Some(parser),
                        Err(std::sync::TryLockError::Poisoned(_)) => break None,
                        Err(std::sync::TryLockError::WouldBlock) => {}
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(4))
                        .await;
                };
                let _ = this.update(cx, |this, cx| {
                    this.search_job = None;
                    cx.notify();
                    let Some((total, size, alt, offset, hit, text)) = result else {
                        return;
                    };
                    let Some(parser) = locked.as_mut() else {
                        return;
                    };
                    let screen = parser.screen_mut();
                    if screen.size() != size || screen.alternate_screen() != alt {
                        return;
                    }
                    let Some(delta) = screen.history_total().checked_sub(total) else {
                        return;
                    };
                    let offset = offset.saturating_add(delta as usize);
                    if offset > screen.history_len() {
                        return;
                    }
                    let old = screen.scrollback();
                    screen.set_scrollback(offset);
                    if grid::selection_text(screen, hit) == text {
                        this.selection = Some(hit);
                    } else {
                        screen.set_scrollback(old);
                    }
                });
            }));
        }
        cx.notify();
    }
    pub(crate) fn find_from_menu(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        self.search = Some(text.filter(|s| !s.contains(['\r', '\n'])).unwrap_or_default());
        self.find(false, false, cx);
    }

    pub fn find_output(&mut self, cx: &mut Context<Self>) {
        self.search_job = None;
        self.search = Some(String::new());
        cx.notify();
    }
    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        if let Ok(mut grid) = self.process.grid.lock() {
            grid.screen_mut()
                .set_scrollback(if self.follow { 0 } else { 1 });
        }
        cx.notify();
    }
    pub fn clear_output(&mut self, cx: &mut Context<Self>) {
        self.hover_at(None, Default::default(), cx);
        self.process.clear();
        self.horizontal = 0.;
        self.selection = None;
        self.search_job = None;
        self.search = None;
        cx.notify();
    }
    pub fn stop(&self) {
        let _ = self.process.resize.send((0, 0));
    }
    pub fn insert_command(&mut self, body: String, cx: &mut Context<Self>) {
        self.send(body, cx);
    }
    pub fn prefill_prompt(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.status.running() {
            return true;
        }
        if !self
            .process
            .grid
            .lock()
            .is_ok_and(|p| p.screen().bracketed_paste())
        {
            return false;
        }
        let clean = text.replace('\x1b', "");
        self.send(format!("\x1b[200~{clean}\x1b[201~"), cx);
        true
    }
    pub(super) fn smoke_history_size(&self) -> (usize, usize) {
        let grid = self.process.grid.lock().expect("smoke grid");
        (grid.screen().history_len(), grid.screen().history_bytes())
    }

    fn smoke_ctrl_c(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // 截获发往 PTY 的字节。空白选区走复制分支，同时不改动系统剪贴板。
        let (tx, rx) = std::sync::mpsc::sync_channel(32);
        let input = std::mem::replace(&mut self.process.input, tx);
        let key = |name, is_held| KeyDownEvent {
            keystroke: gpui::Keystroke::parse(name).expect("terminal key"),
            is_held,
            prefer_character_input: false,
        };
        self.selection = Some(((2, 0), (2, 1)));
        assert!(self.selected_text().is_none());
        self.key(&key("ctrl-c", false), w, cx);
        assert!(self.selection.is_none());
        for _ in 0..5 {
            self.key(&key("ctrl-c", true), w, cx);
        }
        assert!(rx.try_recv().is_err(), "copy sent an interrupt");
        for held in [false, true, true, false] {
            self.key(&key("ctrl-c", held), w, cx);
        }
        self.key(&key("backspace", true), w, cx);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), ["\x03", "\x03", "\x7f"]);
        self.process.input = input;
        println!("TERMINAL_CTRL_C_OK");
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
    pub(crate) fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_item(cx.read_from_clipboard(), window, cx);
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) || !self.preedit.is_empty() {
            return;
        }
        let k = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;

        // 首次复制会清空选区。长按产生的重复事件不能再变成发往 PTY 的中断。
        let ctrl_c = m.control && k == "c";
        if ctrl_c && !m.alt && e.is_held {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if m.control && k == "f" {
            self.search_job = None;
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
                    self.search_job = None;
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
        if self.readonly && !ctrl_c {
            return;
        }
        if (m.control && !m.alt && k == "v") || (m.shift && k == "insert") {
            cx.stop_propagation();
            window.prevent_default();
            self.paste_clipboard(window, cx);
            return;
        }
        let text = if ctrl_c && (self.selection.is_some() || m.shift) {
            let selected = self.selected_text();
            self.selection = None;
            if let Some(text) = selected {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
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
        if self.readonly { return false; }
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
        self.hover_at(None, Default::default(), cx);
        if self.runner_wrap == Some(false) && e.modifiers.shift {
            let delta = e.delta.pixel_delta(self.height);
            self.horizontal = (self.horizontal - f32::from(delta.x + delta.y))
                .clamp(0., f32::from(self.width) * 512.);
            cx.stop_propagation();
            cx.notify();
            return;
        }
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
                if self.runner_wrap.is_some() {
                    self.follow = screen.scrollback() == 0;
                    cx.emit(Event::State);
                }
            }
        }
        self.send(text, cx);
        cx.stop_propagation();
    }
}

impl EntityInputHandler for Terminal {
    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            if let Some(text) = item.text() {
                self.replace_text_in_range(None, &text, window, cx);
            }
        } else if self.focus.is_focused(window) && self.preedit.is_empty() {
            self.paste_item(Some(item), window, cx);
        }
    }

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

#[derive(Debug, PartialEq, Eq)]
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
#[cfg(test)]
fn snapshot(
    screen: &Screen,
    selection: Option<(Position, Position)>,
    palette: Palette,
) -> Vec<Span> {
    let mut spans = Vec::new();
    let (rows, cols) = screen.size();
    for row in 0..rows {
        let selected = selection.and_then(|range| grid::selected_columns(screen, row, range));
        build_row(
            &mut spans,
            row,
            (0..cols).filter_map(|col| screen.cell(row, col)),
            selected,
            palette,
        );
    }
    spans
}

fn build_row<'a>(
    spans: &mut Vec<Span>,
    row: u16,
    cells: impl Iterator<Item = &'a vt100::Cell>,
    selected: Option<std::ops::RangeInclusive<u16>>,
    palette: Palette,
) {
    let mut last_color = (palette.fg, palette.fg);
    for (col, cell) in cells.enumerate() {
        let col = col as u16;
        if cell.is_wide_continuation() {
            continue;
        }
        let mut fg = ansi(cell.fgcolor(), palette.fg, cell.bold(), palette);
        let mut bg = ansi(cell.bgcolor(), palette.bg, false, palette);
        if cell.inverse() {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selected.as_ref().is_some_and(|range| range.contains(&col)) {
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
        if palette.light && bg == palette.bg && fg != palette.fg && fg != bg {
            if last_color.0 != fg {
                last_color = (fg, grid::readable_on_light(fg, bg));
            }
            fg = last_color.1;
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

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.cancel_composition(cx)
            }));
        }
        let view = cx.entity();
        self.set_visible(true);
        let frame = self.frame.clone();
        let follow_output = self.runner_wrap.is_some()
            && self.follow
            && self.search.is_none()
            && self.selection.is_none();
        let terminal_bounds = self.bounds.clone();
        let underline = self
            .hover_link
            .as_ref()
            .filter(|_| self.verified == Some(true))
            .map(|l| l.range);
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
                if self.search_job.is_some() {
                    "…"
                } else if !q.is_empty() && selection.is_none() {
                    self.labels["noMatch"].as_str().unwrap_or_default()
                } else {
                    ""
                }
            )
        });
        if self.blink && self.focus.is_focused(window) {
            if self.blink_job.is_none() {
                self.blink_job = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(std::time::Duration::from_millis(530)).await;
                        if this.update(cx, |term, cx| {
                            term.cursor_off = !term.cursor_off;
                            cx.notify();
                        }).is_err() { break; }
                    }
                }));
            }
        } else {
            self.blink_job = None;
            self.cursor_off = false;
        }
        let cursor_off = self.cursor_off;
        let cursor_shape = self.cursor_shape;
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
        if let Some(family) = self.family {
            run.font.family = family.into();
        }
        let height = snap((font_size * self.leading).round());
        self.height = height;
        let width = window
            .text_system()
            .shape_line("M".into(), px(font_size), std::slice::from_ref(&run), None)
            .width()
            .max(px(1.));
        let width = snap(f32::from(width));
        self.width = width;
        let wide = self.runner_wrap == Some(false);
        let horizontal = self.horizontal;
        let readonly = self.readonly;
        let running = self.status.running();
        div()
            .size_full()
            .bg(rgb(palette.bg))
            .id("terminal-surface")
            .cursor_text()
            .when(underline.is_some(), |d| d.cursor_pointer())
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if !inside {
                    this.hover_at(None, Default::default(), cx)
                }
            }))
            .on_drag_move(cx.listener(|this, e: &gpui::DragMoveEvent<gpui::ExternalPaths>, w, cx| {
                if w.last_input_was_keyboard() && this.external_drag.as_ref() != Some(e.drag(cx)) {
                    this.external_drag = Some(e.drag(cx).clone());
                }
            }))
            .on_file_drop_exit(cx.listener(|this, _, _, _| this.external_drag = None))
            .on_drop(cx.listener(|this, files: &gpui::ExternalPaths, w, cx| {
                this.external_drag = None;
                this.insert_files(files.paths(), w, cx);
                cx.stop_propagation();
            }))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::pointer_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::context_menu))
            .on_mouse_move(cx.listener(Self::pointer_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::pointer_up))
            .child(
                canvas(
                    |bounds, w, _| w.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        terminal_bounds.set(bounds);
                        // Windows FileDrop 不切换 GPUI 的键盘输入模式。此时 on_drop 的
                        // is_hovered 恒为 false，按释放位置和遮挡关系命中真实终端。
                        let target = view.clone();
                        window.on_mouse_event(move |e: &gpui::MouseUpEvent, phase, w, cx| {
                            if phase == gpui::DispatchPhase::Capture
                                && e.button == MouseButton::Left
                                && w.last_input_was_keyboard() && cx.has_active_drag()
                                && hitbox.is_hovered_at(e.position, w)
                            {
                                target.update(cx, |this, cx| {
                                    if let Some(files) = this.external_drag.take() {
                                        cx.stop_active_drag(w);
                                        this.insert_files(files.paths(), w, cx);
                                        cx.stop_propagation();
                                    }
                                });
                            }
                        });
                        if !readonly || view.read(cx).search.is_some() {
                            window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        }
                        let active = !readonly && focus.is_focused(window);
                        let offset = if wide {
                            px(horizontal).min((width * 512. - bounds.size.width).max(px(0.)))
                        } else {
                            px(0.)
                        };
                        origin.set(bounds.origin - point(offset, px(0.)));

                        let rows = (bounds.size.height / height).clamp(1., 256.) as u16;
                        let cols = if wide {
                            512
                        } else {
                            (bounds.size.width / width).clamp(2., 512.) as u16
                        };
                        let mut frame = frame.borrow_mut();
                        if requested.replace((rows, cols)) != (rows, cols) && running {
                            let _ = resize_tx.send((rows, cols));
                        }
                        match frame.try_capture(
                            &parser,
                            (!running).then_some(rows),
                            follow_output,
                            selection,
                            palette,
                        ) {
                            Some(true) => {}
                            Some(false) => window.request_animation_frame(),
                            None => return,
                        }
                        frame.prepare(font_size, scale, width, &run);
                        let (y, x) = frame.cursor;
                        let visible = frame.visible;
                        let xy = |r: u16, c: u16| {
                            bounds.origin + point(width * c as f32 - offset, height * r as f32)
                        };
                        let caret = if let Some(query) = &find {
                            xy(0, (query.chars().count() as u16).min(cols - 1))
                        } else {
                            xy(y, x.min(cols - 1))
                        };
                        cursor.set(caret);
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            let draw =
                                |cache: Option<&std::cell::OnceCell<Box<gpui::ShapedLine>>>,
                                 text: &str,
                                 pos: Point<Pixels>,
                                 color: u32,
                                 bold: bool,
                                 italic: bool,
                                 window: &mut Window,
                                 cx: &mut App| {
                                    let shape = || {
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
                                        window.text_system().shape_line(
                                            text.to_owned().into(),
                                            px(font_size),
                                            &[style],
                                            text_is_ascii.then_some(width),
                                        )
                                    };
                                    let transient;
                                    let line = if let Some(slot) = cache {
                                        slot.get_or_init(|| Box::new(shape())).as_ref()
                                    } else {
                                        transient = shape();
                                        &transient
                                    };
                                    let _ = line.paint(
                                        pos,
                                        height,
                                        gpui::TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                };
                            for (s, cache) in frame.spans() {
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
                                    draw(cache, &s.text, pos, s.fg, s.bold, s.italic, window, cx);
                                }
                            }
                            if let Some(((r, a), (end, b))) = underline {
                                for row in r..=end {
                                    let left = if row == r { a } else { 0 };
                                    let right = if row == end { b + 1 } else { cols };
                                    let start = xy(row, left) + point(px(0.), height - px(2.));
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            start,
                                            size(width * right.saturating_sub(left) as f32, px(1.)),
                                        ),
                                        rgb(palette.accent),
                                    ));
                                }
                            }
                            if active && !preedit.is_empty() && find.is_none() {
                                let mut style = run.clone();
                                style.len = preedit.len();
                                style.color = rgb(palette.accent).into();
                                let ascii = preedit.is_ascii();
                                let line = window.text_system().shape_line(
                                    preedit.into(),
                                    px(font_size),
                                    &[style],
                                    ascii.then_some(width),
                                );
                                let area = preedit_bounds(caret, line.width(), size(width, height), bounds);
                                window.paint_quad(fill(area, rgb(palette.bg)));
                                let _ = line.paint(area.origin, height, gpui::TextAlign::Left, None, window, cx);
                                let end = area.left() + line.width();
                                window.paint_quad(fill(
                                    Bounds::new(point(end, caret.y), size(px(2.), height)),
                                    rgb(palette.accent),
                                ));
                            } else if active && visible && !cursor_off && find.is_none() {
                                let (at, extent) = match cursor_shape {
                                    1 => (caret + point(px(0.), height - px(2.)), size(width, px(2.))),
                                    2 => (caret, size(width, height)),
                                    _ => (caret, size(px(2.), height)),
                                };
                                window.paint_quad(fill(
                                    Bounds::new(at, extent),
                                    rgb(palette.accent).opacity(if cursor_shape == 2 { 0.48 } else { 1. }),
                                ));
                            }
                            if let Some(find) = find {
                                window.paint_quad(fill(
                                    Bounds::new(bounds.origin, size(bounds.size.width, height)),
                                    rgb(palette.selected),
                                ));
                                draw(
                                    None,
                                    &find,
                                    bounds.origin,
                                    palette.fg,
                                    false,
                                    false,
                                    window,
                                    cx,
                                );
                            }
                            if let Some(status) = status {
                                draw(
                                    None,
                                    &status,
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
    fn preedit_covers_whole_cells_and_stays_in_view() {
        let viewport = Bounds::new(point(px(10.), px(0.)), size(px(160.), px(80.)));
        let area = |x, advance| preedit_bounds(
            point(px(x), px(20.)), px(advance), size(px(8.), px(16.)), viewport,
        );
        assert_eq!(area(26., 96.), Bounds::new(point(px(26.), px(20.)), size(px(104.), px(16.))));
        assert_eq!(area(26., 16.5).size.width, px(24.));
        assert_eq!(area(162., 32.).left(), px(130.));
        assert_eq!(area(162., 200.).left(), viewport.left());
    }
    #[test]
    fn drag_highlights_only_text_on_each_row() {
        let mut parser = vt100::Parser::new(6, 32, 0);
        parser.process("  first line   \r\n    \r\n\r\n  中文😀  ".as_bytes());
        let palette = Palette::new(0);
        let selected = |a, b| {
            snapshot(parser.screen(), Some((a, b)), palette)
                .into_iter()
                .filter(|s| s.bg == palette.selected)
                .map(|s| (s.row, s.col, s.cells))
                .collect::<Vec<_>>()
        };
        assert!(selected((1, 2), (2, 22)).is_empty());
        assert!(selected((0, 12), (3, 1)).is_empty());
        assert_eq!(selected((0, 4), (0, 9)), [(0, 4, 6)]);
        assert_eq!(
            selected((5, 5), (0, 0)),
            [(0, 2, 10), (3, 2, 2), (3, 4, 2), (3, 6, 2)]
        );
        assert_eq!(selected((3, 3), (3, 6)), [(3, 2, 2), (3, 4, 2), (3, 6, 2)]);
    }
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
            let red = palette.basic[9];
            let expected = if palette.light {
                grid::readable_on_light(red, palette.bg)
            } else {
                red
            };
            assert_eq!(spans[0].fg, expected);
            assert_eq!(spans[1].fg, palette.fg);
        }
    }
    #[test]
    fn terminal_contrast_respects_background_and_theme() {
        let mut parser = vt100::Parser::new(2, 40, 0);
        parser.process(b"\x1b[38;5;120mgreen\x1b[38;2;255;223;175mtitle\x1b[48;5;238mprompt");
        for index in 0..crate::style::THEMES.len() {
            let palette = Palette::new(index);
            let spans = snapshot(parser.screen(), None, palette);
            assert_eq!(spans[0].fg != 0x87ff87, palette.light);
            assert_eq!(spans[1].fg != 0xffdfaf, palette.light);
            assert_eq!(spans[2].fg, 0xffdfaf);
            assert_eq!(spans[2].bg, 0x444444);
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
