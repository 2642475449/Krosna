//! In-process bridge. Only integer wake-ups appear in the Windows queue. The
//! actual command stays in Rust, so no raw pointers cross a message boundary.
use super::*;
use std::{
    collections::{HashMap, VecDeque},
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Mutex, OnceLock},
};

pub(super) const COMMAND: u32 = WM_APP + 2;

/// Physical pixels in the child window's local coordinate system.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct Occlusion {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

struct Region(HRGN);
impl Region {
    fn rect(x: i32, y: i32, width: i32, height: i32) -> Result<Self> {
        let handle =
            unsafe { CreateRectRgn(x, y, x.saturating_add(width), y.saturating_add(height)) };
        if handle.0.is_null() {
            return Err("Cannot allocate editor clipping region".into());
        }
        Ok(Self(handle))
    }
}
impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0);
        }
    }
}

fn clip(hwnd: HWND, width: i32, height: i32, occlusions: &[Occlusion]) -> Result<()> {
    unsafe {
        if occlusions.is_empty() {
            if SetWindowRgn(hwnd, None, true) == 0 {
                return Err("Cannot clear editor clipping region".into());
            }
            return Ok(());
        }
        let visible = Region::rect(0, 0, width.max(1), height.max(1))?;
        for occlusion in occlusions {
            if occlusion.width <= 0 || occlusion.height <= 0 {
                continue;
            }
            let overlay =
                Region::rect(occlusion.x, occlusion.y, occlusion.width, occlusion.height)?;
            if CombineRgn(visible.0, visible.0, overlay.0, RGN_DIFF) == RGN_ERROR {
                return Err("Cannot subtract editor overlay".into());
            }
        }
        if SetWindowRgn(hwnd, visible.0, true) == 0 {
            return Err("Cannot clip editor".into());
        }
        // Ownership passes to USER32 on success only.
        std::mem::forget(visible);
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BlameInfo {
    pub hash: String,
    pub author: String,
    pub date: String,
    pub summary: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub enum EmbeddedAction {
    DiffScroll(f64),
    DiffJump(usize),
    DiffFold(bool),
    DiffUnfoldGap(usize),
    DiffFind,
    MarkdownSnapshot,
    MarkdownScrollTo(u64),
    MarkdownInsert(String),
    MarkdownToggle {
        offset: u64,
        checked: bool,
        expected: String,
    },
    BlamePatch {
        line: u64,
        hash: String,
        rows: Vec<String>,
    },
    Blame {
        line: u64,
        info: Option<BlameInfo>,
    },
    Save,
    Close,
    CloseIfClean,
    Discard,
    Focus,
    Reveal(u32),
    RevealAt(u32, u32),
    Reload,
    Configure(NativeConfig),
    Bounds {
        occlusions: Vec<Occlusion>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        visible: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EmbeddedEvent {
    MarkdownRevision(u64),
    MarkdownPasteImage,
    MarkdownViewport(u64),
    MarkdownSnapshot {
        revision: u64,
        text: String,
    },
    DiffAction {
        index: usize,
        action: String,
        x: i32,
        y: i32,
    },
    DiffScroll(f64),
    DiffUnfoldGap(usize),
    DiffStep(bool),
    DiffFailed(String),
    BlamePatch {
        line: u64,
        hash: String,
    },
    Navigate(String),
    OpenCommit(String),
    Ready {
        hwnd: isize,
    },
    Status {
        dirty: bool,
        line: u64,
        column: u64,
        chars: u64,
        selected: u64,
        complete: bool,
        crlf: bool,
        tab_size: usize,
        insert_spaces: bool,
        cursor_count: usize,
        read_only: bool,
    },
    Saved,
    SaveFailed,
    Reloaded,
    ReloadFailed,
    Closed,
    CloseCancelled,
    PointerDown,
    Focused,
    Shortcut(&'static str),
    Error(String),
}

/// Creates one initially hidden WS_CHILD. The caller owns the parent HWND,
/// visibility, bounds and thread, and must keep pumping its own window messages.
pub fn run_embedded(
    path: PathBuf,
    config: NativeConfig,
    parent: isize,
    events: impl Fn(EmbeddedEvent) + 'static,
) -> std::result::Result<(), String> {
    run_file(path, config, parent, events, false)
}

/// 同一文档只允许一个可写缓冲区，其他分屏独立滚动浏览已保存版本。
pub fn run_saved_view(
    path: PathBuf,
    config: NativeConfig,
    parent: isize,
    events: impl Fn(EmbeddedEvent) + 'static,
) -> std::result::Result<(), String> {
    run_file(path, config, parent, events, true)
}

fn run_file(
    path: PathBuf,
    config: NativeConfig,
    parent: isize,
    events: impl Fn(EmbeddedEvent) + 'static,
    saved_view: bool,
) -> std::result::Result<(), String> {
    let owner = HWND(parent as *mut _);
    if parent == 0 || !unsafe { IsWindow(owner) }.as_bool() {
        return Err("Invalid editor parent".into());
    }
    run_window(path, config, owner, Box::new(events), None, saved_view).map_err(|e| e.to_string())
}

pub fn run_diff(
    path: PathBuf,
    mut config: NativeConfig,
    parent: isize,
    events: impl Fn(EmbeddedEvent) + 'static,
    side: DiffSide,
) -> std::result::Result<(), String> {
    let owner = HWND(parent as *mut _);
    if parent == 0 || !unsafe { IsWindow(owner) }.as_bool() {
        return Err("Invalid diff parent".into());
    }
    config.recovery = false;
    config.line = 1;
    run_window(path, config, owner, Box::new(events), Some(side), false).map_err(|e| e.to_string())
}

type Registry = HashMap<isize, VecDeque<EmbeddedAction>>;
fn registry() -> &'static Mutex<Registry> {
    static QUEUES: OnceLock<Mutex<Registry>> = OnceLock::new();
    QUEUES.get_or_init(Default::default)
}

/// Queues an action. Save, cancellation and closure are acknowledged by events.
pub fn control(hwnd: isize, action: EmbeddedAction) -> std::result::Result<(), String> {
    let mut queues = registry().lock().unwrap_or_else(|e| e.into_inner());
    let queue = queues.get_mut(&hwnd).ok_or("Editor is already closed")?;
    if matches!(action, EmbeddedAction::DiffScroll(_))
        && matches!(queue.back(), Some(EmbeddedAction::DiffScroll(_)))
    {
        // The existing wakeup will read the latest absolute position.
        *queue.back_mut().unwrap() = action;
        return Ok(());
    }
    queue.push_back(action);
    if let Err(e) = unsafe { PostMessageW(HWND(hwnd as *mut _), COMMAND, WPARAM(0), LPARAM(0)) } {
        queue.pop_back();
        return Err(e.to_string());
    }
    Ok(())
}

pub(super) type Listener = Box<dyn Fn(EmbeddedEvent)>;
pub(super) struct Connection {
    pub(super) pending_column: u32,
    clipped: bool,
    key: isize,
    listener: Listener,
    last: Option<EmbeddedEvent>,
    pub(super) markdown_revision: Option<u64>,
    pub(super) markdown_viewport: std::cell::Cell<Option<u64>>,
}
impl Connection {
    pub fn new(hwnd: HWND, listener: Listener) -> Self {
        let key = hwnd.0 as isize;
        registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, VecDeque::new());
        Self {
            pending_column: 1,
            clipped: false,
            key,
            listener,
            last: None,
            markdown_revision: None,
            markdown_viewport: Default::default(),
        }
    }
    pub fn emit(&self, event: EmbeddedEvent) {
        // A host callback must never unwind through a Windows procedure.
        let _ = catch_unwind(AssertUnwindSafe(|| (self.listener)(event)));
    }
    pub fn next(&self) -> Option<EmbeddedAction> {
        registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&self.key)?
            .pop_front()
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
        self.emit(EmbeddedEvent::Closed);
    }
}

impl Window {
    pub(super) fn emit(&self, event: EmbeddedEvent) {
        self.embedded.emit(event);
    }
    pub(super) fn status(&mut self) -> Result<()> {
        let selected = self.session.selected_chars()?;
        let connection = &mut self.embedded;
        let doc = &mut self.session.doc;
        let (line, column) = doc.position_utf16(self.session.head)?;
        if !self.loading
            && doc
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                })
        {
            let revision = doc.revision();
            if connection.markdown_revision.replace(revision) != Some(revision) {
                connection.emit(EmbeddedEvent::MarkdownRevision(revision));
            }
        }
        self.view.blame.retain(line + 1, doc.dirty());
        let current = EmbeddedEvent::Status {
            dirty: doc.dirty(),
            line: line + 1,
            column: column + 1,
            chars: doc.tree.total().chars,
            selected,
            complete: !self.loading,
            crlf: doc.crlf,
            read_only: doc.read_only,
            tab_size: self.session.indent_columns(),
            insert_spaces: self.session.insert_spaces(),
            cursor_count: self.session.cursor_count(),
        };
        if connection.last.as_ref() != Some(&current) {
            connection.last = Some(current.clone());
            connection.emit(current);
        }
        Ok(())
    }
    pub(super) fn save(&mut self) -> Result<()> {
        let result = if self.loading {
            Err(self
                .session
                .locale
                .text("Preview · Preparing full document…")
                .into())
        } else {
            self.session.save()
        };
        if let Err(err) = result {
            self.emit(EmbeddedEvent::SaveFailed);
            return Err(err);
        }
        self.embedded.last = None;
        self.status()?;
        self.emit(EmbeddedEvent::Saved);
        Ok(())
    }
    pub(super) fn command(&mut self, hwnd: HWND) -> Result<()> {
        let Some(action) = self.embedded.next() else {
            return Ok(());
        };
        if !matches!(
            action,
            EmbeddedAction::Blame { .. } | EmbeddedAction::BlamePatch { .. }
        ) {
            self.dismiss_suggestions(hwnd);
            self.view.blame.dismiss();
        }
        match action {
            EmbeddedAction::DiffScroll(rows) => {
                if self.session.diff.is_some() && rows.is_finite() {
                    self.view.sync_diff(&self.session, true, rows);
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::DiffFind => {
                if self.session.diff.is_some() && unsafe { IsWindowVisible(hwnd) }.as_bool() {
                    self.focused = unsafe { SetFocus(hwnd).is_ok() || GetFocus() == hwnd };
                    self.session
                        .key(hwnd, VK_F, true, false, self.view.rows())?;
                    self.changed(hwnd)?;
                }
            }
            EmbeddedAction::DiffJump(index) => {
                if let Some(&row) = self.session.diff.as_ref().and_then(|d| d.jumps.get(index)) {
                    self.session.cancel_search();
                    self.session.prompt = None;
                    let at = self.session.doc.line_start(row)?;
                    self.session.select(at, false);
                    self.view.jump_diff(&self.session, row);
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::DiffFold(collapsed) => {
                if self.session.diff.is_some() {
                    self.view.apply_diff_fold(&self.session, collapsed);
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::DiffUnfoldGap(gap) => {
                if self.view.unfold_diff_gap(&self.session, gap) {
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::Save | EmbeddedAction::Reload if self.session.diff.is_some() => {}
            EmbeddedAction::BlamePatch { line, hash, rows } => {
                if self.view.blame.patch_reply(line, &hash, rows) {
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::Blame { line, info } => {
                let s = &mut self.session;
                if !s.doc.dirty() && s.doc.line_of(s.head)? + 1 == line {
                    self.view.blame.update(line, info);
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::Bounds {
                occlusions,
                x,
                y,
                width,
                height,
                visible,
            } => {
                let visible = visible && width > 0 && height > 0;
                if !visible {
                    self.view.suspend_syntax();
                    self.session.syntax = Default::default();
                    self.view.fold_hover_y = None;
                }
                if visible {
                    let connection = &mut self.embedded;
                    if connection.clipped || !occlusions.is_empty() {
                        if let Err(e) = clip(hwnd, width, height, &occlusions) {
                            unsafe {
                                let _ = ShowWindow(hwnd, SW_HIDE);
                            }
                            return Err(e);
                        }
                        connection.clipped = !occlusions.is_empty();
                    }
                }
                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_TOP,
                        x,
                        y,
                        width.max(1),
                        height.max(1),
                        SWP_NOACTIVATE
                            | if visible {
                                SWP_SHOWWINDOW
                            } else {
                                SWP_HIDEWINDOW
                            },
                    )?;
                }
                // The synchronous WM_SIZE re-enters the procedure while this window is borrowed.
                if visible {
                    self.view.resize(hwnd)?;
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::Focus => {
                if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                    self.focused = unsafe { SetFocus(hwnd).is_ok() || GetFocus() == hwnd };
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::MarkdownInsert(text) => {
                if !self.loading && !self.session.doc.read_only {
                    self.session.insert_text(&text)?;
                    self.changed(hwnd)?;
                }
            }
            EmbeddedAction::MarkdownToggle {
                offset,
                checked,
                expected,
            } => {
                let doc = &mut self.session.doc;
                if !self.loading
                    && !doc.read_only
                    && doc.len() == expected.len() as u64
                    && doc.read_text(0, expected.len())? == expected
                {
                    let marker = doc.read_text(offset, 1)?;
                    if matches!(marker.as_str(), " " | "x" | "X") {
                        self.session.select(offset, false);
                        self.session.select(offset + 1, true);
                        self.session.insert_text(if checked { " " } else { "x" })?;
                        self.changed(hwnd)?;
                    }
                }
            }
            EmbeddedAction::MarkdownScrollTo(line) => {
                if self.embedded.markdown_revision.is_some() {
                    self.view.markdown_scroll_to(&self.session, line);
                    self.embedded
                        .markdown_viewport
                        .set(Some(self.view.markdown_top()));
                    self.repaint(hwnd);
                }
            }
            EmbeddedAction::MarkdownSnapshot => {
                let doc = &mut self.session.doc;
                if !self.loading && doc.len() <= 2 * 1024 * 1024 {
                    let text = doc.read_text(0, doc.len() as usize)?;
                    let revision = doc.revision();
                    self.emit(EmbeddedEvent::MarkdownSnapshot { revision, text });
                }
            }
            EmbeddedAction::Save => {
                self.save()?;
                self.changed(hwnd)?;
            }
            EmbeddedAction::CloseIfClean => {
                if self.session.doc.dirty() {
                    self.emit(EmbeddedEvent::CloseCancelled);
                } else {
                    self.destroy(hwnd)?;
                }
            }
            EmbeddedAction::Close => match self.confirm_close(hwnd) {
                Ok(true) => self.destroy(hwnd)?,
                Ok(false) => self.emit(EmbeddedEvent::CloseCancelled),
                Err(e) => {
                    self.emit(EmbeddedEvent::CloseCancelled);
                    return Err(e);
                }
            },
            EmbeddedAction::Discard => self.destroy(hwnd)?,
            EmbeddedAction::Reveal(n) | EmbeddedAction::RevealAt(n, _) => {
                let column = match action {
                    EmbeddedAction::RevealAt(_, column) => column.max(1),
                    _ => 1,
                };
                self.embedded.pending_column = column;
                self.config.line = u64::from(n).max(1);
                if !self.loading {
                    let doc = &mut self.session.doc;
                    let at = doc.offset_utf16(
                        (self.config.line - 1).min(doc.line_count() - 1),
                        u64::from(column - 1),
                    )?;
                    self.session.select(at, false);
                    self.changed(hwnd)?;
                }
            }
            EmbeddedAction::Reload => {
                let result = (|| -> Result<()> {
                    if self.loading {
                        return Err(self
                            .session
                            .locale
                            .text("Preview · Preparing full document…")
                            .into());
                    }
                    if self.session.doc.dirty() {
                        return Err(self
                            .session
                            .locale
                            .text("Save or discard changes before reloading.")
                            .into());
                    }
                    let (row, col) = self.session.doc.position_utf16(self.session.head)?;
                    let mut doc = Document::open(self.session.doc.path())?;
                    let at = doc.offset_utf16(row.min(doc.line_count() - 1), col)?;
                    let mut next = Session::new(doc, 1)?;
                    if self.config.recovery {
                        self.session.doc.transfer_recovery_to(&mut next.doc)?;
                    }
                    next.locale = self.session.locale;
                    next.set_indent(self.config.indent);
                    next.select(at, false);
                    self.session = next;
                    self.view.blame = Default::default();
                    self.view.reset_snapshot(hwnd, &self.session);
                    self.embedded.last = None;
                    self.changed(hwnd)
                })();
                self.emit(if result.is_ok() {
                    EmbeddedEvent::Reloaded
                } else {
                    EmbeddedEvent::ReloadFailed
                });
                result?;
            }
            EmbeddedAction::Configure(next) => {
                if !next.font_size.is_finite() {
                    return Err("Invalid font size".into());
                }
                self.view.configure(&next)?;
                self.session.locale = locale::Locale::from_tag(&next.locale);
                self.session.set_indent(next.indent);
                self.config.indent = next.indent;
                self.config.hide_numbers = next.hide_numbers;
                self.config.colors = next.colors;
                self.config.dark = next.dark;
                self.config.ligatures = next.ligatures;
                self.config.font_size = next.font_size;
                self.config.locale = next.locale;
                // Recovery is attached to the current journal at open time.
                self.repaint(hwnd);
            }
        }
        Ok(())
    }
    pub(super) fn destroy(&mut self, hwnd: HWND) -> Result<()> {
        if self.config.recovery {
            self.session.doc.discard_recovery()?;
        }
        unsafe {
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }
}
