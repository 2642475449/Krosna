//! Embedded workbench editor. One child HWND and message loop per document.
mod clipboard;
mod completion;
mod diff;
pub use diff::{DiffPlan, DiffSide};
mod embedded;
mod input;
pub use embedded::{
    control, run_diff, run_embedded, run_saved_view, BlameInfo, EmbeddedAction, EmbeddedEvent,
    Occlusion,
};
mod locale;
mod menu;
mod navigation;
mod opening;
mod session;
mod syntax;
pub use syntax::{Highlighter as SyntaxHighlighter, EDITOR_COLOR_COUNT};
mod view;

use crate::{Document, RecoveryStatus};
use session::Session;
use std::{cell::RefCell, path::PathBuf};
use view::View;
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const CLASS: PCWSTR = w!("KrosnaNativeEditor");
const HIGHLIGHT_READY: u32 = WM_APP + 1;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct NativeConfig {
    #[serde(default)]
    pub locale: String,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub ligatures: bool,
    #[serde(default)]
    pub indent: u8,
    #[serde(default)]
    pub hide_numbers: bool,
    pub font_size: f32,
    pub dark: bool,
    pub line: u64,
    pub colors: [u32; EDITOR_COLOR_COUNT],
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    None,
    Select,
    Lines(u64),
    Scroll(f32),
}

struct Window {
    embedded: embedded::Connection,
    loading: bool,
    session: Session,
    view: View,
    config: NativeConfig,
    drag: Drag,
    focused: bool,
    wheel: [i32; 3],
    suggest_pending: bool,
    completion: Option<completion::Pending>,
    shutdown_revision: Option<u64>,
}

fn editor_cursor(client_x: i32, scale: f32, gutter: f32) -> PCWSTR {
    if (client_x as f32) < (gutter * scale).round() {
        IDC_ARROW
    } else {
        IDC_IBEAM
    }
}

fn pressed(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

fn title(doc: &Document) -> HSTRING {
    HSTRING::from(format!(
        "Krosna · {}{}",
        doc.path().file_name().unwrap_or_default().to_string_lossy(),
        if doc.dirty() { " *" } else { "" }
    ))
}

fn ime_position(hwnd: HWND, pt: POINT, height: i32) {
    unsafe {
        let context = ImmGetContext(hwnd);
        if !context.0.is_null() {
            let _ = ImmSetCompositionWindow(
                context,
                &COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: pt,
                    ..Default::default()
                },
            );
            let _ = ImmSetCandidateWindow(
                context,
                &CANDIDATEFORM {
                    dwStyle: CFS_EXCLUDE,
                    ptCurrentPos: pt,
                    rcArea: RECT {
                        left: pt.x,
                        right: pt.x + 2,
                        top: pt.y,
                        bottom: pt.y + height,
                    },
                    ..Default::default()
                },
            );
            let _ = ImmReleaseContext(hwnd, context);
        }
    }
}

// Forward composition updates to the default IME window, but consume each
// committed string in a single edit to preserve undo and multi-unit characters.
fn ime_result(hwnd: HWND) -> Option<String> {
    unsafe {
        let context = ImmGetContext(hwnd);
        if context.0.is_null() {
            return None;
        }
        let size = ImmGetCompositionStringW(context, GCS_RESULTSTR, None, 0);
        let text = if size > 0 && size % 2 == 0 {
            let mut data = vec![0u16; size as usize / 2];
            let read = ImmGetCompositionStringW(
                context,
                GCS_RESULTSTR,
                Some(data.as_mut_ptr().cast()),
                size as u32,
            );
            if read == size {
                String::from_utf16(&data).ok()
            } else {
                None
            }
        } else {
            None
        };
        let _ = ImmReleaseContext(hwnd, context);
        text
    }
}

impl Window {
    fn zoom(&mut self, hwnd: HWND, size: f32) -> Result<()> {
        let size = size.clamp(9., 42.);
        self.view.set_font_size(size)?;
        self.config.font_size = size;
        self.repaint(hwnd);
        Ok(())
    }
    fn recreate(&mut self, hwnd: HWND) -> Result<()> {
        let mut next = View::new(hwnd, &self.config, &self.session)?;
        next.top = self.view.top;
        next.blame = std::mem::take(&mut self.view.blame);
        next.blame.dismiss();
        self.view = next;
        Ok(())
    }
    fn repaint(&self, hwnd: HWND) {
        if self.embedded.markdown_revision.is_some() {
            let top = self.view.markdown_top();
            if self.embedded.markdown_viewport.replace(Some(top)) != Some(top) {
                self.emit(EmbeddedEvent::MarkdownViewport(top));
            }
        }
        unsafe {
            let _ = InvalidateRect(hwnd, None, false);
        }
    }
    fn changed(&mut self, hwnd: HWND) -> Result<()> {
        self.status()?;
        if self.session.searching() && unsafe { SetTimer(hwnd, 1, 10, None) } == 0 {
            self.session.cancel_search();
            return Err(self.session.locale.text("Cannot start search timer").into());
        }
        self.view.reveal(&mut self.session)?;
        self.repaint(hwnd);
        Ok(())
    }
    fn confirm_close(&mut self, hwnd: HWND) -> Result<bool> {
        if !self.session.doc.dirty() {
            return Ok(true);
        }
        match unsafe {
            MessageBoxW(
                hwnd,
                &HSTRING::from(self.session.locale.text("Save changes before closing?")),
                w!("Krosna"),
                MB_YESNOCANCEL | MB_ICONQUESTION,
            )
        } {
            IDYES => {
                self.save()?;
                Ok(true)
            }
            IDNO => Ok(true),
            _ => Ok(false),
        }
    }
    fn set_pointer(&self, client_x: i32, client_y: i32) -> bool {
        let scale = self.view.scale;
        let (x, y) = (client_x as f32 / scale, client_y as f32 / scale);
        let id = if self.drag == Drag::None
            && (self.view.sticky_hit(x, y).is_some()
                || self.view.diff_button(x, y)
                || self.view.blame.hit(x, y).is_some()
                || (self.session.diff.is_none()
                    && pressed(VK_CONTROL)
                    && x >= self.view.gutter
                    && y < self.view.content_height()))
        {
            IDC_HAND
        } else {
            editor_cursor(client_x, scale, self.view.gutter)
        };
        unsafe {
            let Ok(cursor) = LoadCursorW(None, id) else {
                return false;
            };
            SetCursor(cursor);
        }
        true
    }

    fn event(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Result<Option<LRESULT>> {
        // The host must dismiss popups even if focus stays on the same child.
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            self.emit(EmbeddedEvent::PointerDown);
        }
        if self.session.diff.is_some() && self.diff_input(hwnd, msg, wparam, lparam)? {
            return Ok(Some(LRESULT(0)));
        }
        if self.session.diff.is_some() && self.session.prompt.is_none() {
            if matches!(msg, WM_CHAR | WM_IME_COMPOSITION | WM_IME_STARTCOMPOSITION) {
                return Ok(Some(LRESULT(0)));
            }
            if msg == WM_SYSKEYDOWN
                && pressed(VK_MENU)
                && !pressed(VK_CONTROL)
                && !pressed(VK_SHIFT)
            {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                if matches!(key, VK_UP | VK_DOWN) {
                    self.emit(EmbeddedEvent::DiffStep(key == VK_DOWN));
                    return Ok(Some(LRESULT(0)));
                }
            }
            if msg == WM_KEYDOWN {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                let ctrl = pressed(VK_CONTROL);
                if key == VK_F7 {
                    self.emit(EmbeddedEvent::DiffStep(!pressed(VK_SHIFT)));
                    return Ok(Some(LRESULT(0)));
                }
                if matches!(key, VK_F12 | VK_DELETE | VK_BACK | VK_RETURN)
                    || (key == VK_TAB && !ctrl)
                    || (ctrl
                        && matches!(
                            key,
                            VK_S | VK_H
                                | VK_Z
                                | VK_Y
                                | VK_V
                                | VK_X
                                | VK_J
                                | VK_SPACE
                                | VK_OEM_4
                                | VK_OEM_6
                                | VK_ADD
                                | VK_SUBTRACT
                                | VK_OEM_PLUS
                                | VK_OEM_MINUS
                                | VK_0
                        ))
                {
                    return Ok(Some(LRESULT(0)));
                }
            }
        }
        if self.loading
            && matches!(
                msg,
                WM_CHAR
                    | WM_CONTEXTMENU
                    | WM_IME_COMPOSITION
                    | WM_IME_STARTCOMPOSITION
                    | WM_LBUTTONDOWN
                    | WM_LBUTTONDBLCLK
                    | WM_MOUSEMOVE
                    | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
            )
        {
            return Ok(Some(LRESULT(0)));
        }
        let x = (lparam.0 as i16) as f32 / self.view.scale;
        let y = ((lparam.0 >> 16) as i16) as f32 / self.view.scale;
        if matches!(
            msg,
            WM_CONTEXTMENU
                | WM_KILLFOCUS
                | WM_IME_STARTCOMPOSITION
                | WM_IME_COMPOSITION
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_SIZE
        ) {
            self.dismiss_suggestions(hwnd);
            self.view.blame.dismiss();
        }
        if matches!(msg, WM_CHAR | WM_KEYDOWN) && self.view.blame.dismiss() {
            self.repaint(hwnd);
        }
        match msg {
            WM_SETCURSOR if lparam.0 as u16 == HTCLIENT as u16 && wparam.0 == hwnd.0 as usize => {
                // WM_SETCURSOR carries hit-test flags, not client coordinates.
                let mut point = POINT::default();
                unsafe {
                    if GetCursorPos(&mut point).is_ok()
                        && ScreenToClient(hwnd, &mut point).as_bool()
                        && self.set_pointer(point.x, point.y)
                    {
                        return Ok(Some(LRESULT(1)));
                    }
                }
                return Ok(None);
            }
            WM_TIMER if wparam.0 == input::SUGGEST_TIMER => {
                if self.suggest_pending {
                    self.dismiss_pending_timer(hwnd);
                    self.show_suggestions(hwnd, false)?;
                }
            }
            WM_CONTEXTMENU => self.context_menu(hwnd, lparam)?,
            embedded::COMMAND => self.command(hwnd)?,
            WM_GETDLGCODE => {
                return Ok(Some(LRESULT(
                    (DLGC_WANTALLKEYS | DLGC_WANTCHARS | DLGC_WANTARROWS | DLGC_WANTTAB) as isize,
                )))
            }
            WM_TIMER if wparam.0 == 1 => {
                if self.session.searching() {
                    self.session.poll_search()?;
                    if !self.session.searching() {
                        self.changed(hwnd)?;
                    }
                }
                if !self.session.searching() {
                    unsafe {
                        let _ = KillTimer(hwnd, 1);
                    }
                }
            }
            HIGHLIGHT_READY => self.repaint(hwnd),
            completion::READY => self.finish_suggestions(hwnd)?,
            WM_SHOWWINDOW if wparam.0 == 0 => {
                self.view.suspend_syntax();
                self.session.syntax = Default::default();
            }
            WM_ERASEBKGND => return Ok(Some(LRESULT(1))),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                unsafe {
                    let _ = BeginPaint(hwnd, &mut ps);
                }
                let draw = self.view.paint(&mut self.session, self.focused);
                unsafe {
                    let _ = EndPaint(hwnd, &ps);
                }
                if draw.is_err() {
                    self.recreate(hwnd)?;
                    self.view.paint(&mut self.session, self.focused)?;
                }
            }
            WM_SIZE => {
                if wparam.0 != SIZE_MINIMIZED as usize {
                    if self.view.resize(hwnd).is_err() {
                        self.recreate(hwnd)?;
                    }
                    self.repaint(hwnd);
                }
            }
            WM_DPICHANGED_AFTERPARENT | WM_DPICHANGED => {
                self.recreate(hwnd)?;
                self.repaint(hwnd);
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.focused = msg == WM_SETFOCUS;
                if self.focused {
                    self.emit(EmbeddedEvent::Focused);
                }
                self.repaint(hwnd);
            }
            WM_IME_STARTCOMPOSITION => {
                self.view.reveal(&mut self.session)?;
                self.view.paint(&mut self.session, true)?;
                ime_position(
                    hwnd,
                    self.view.caret,
                    (self.view.scale * self.config.font_size * 1.6) as i32,
                );
                return Ok(None);
            }
            WM_IME_COMPOSITION if lparam.0 as u32 & GCS_RESULTSTR.0 != 0 => {
                let Some(text) = ime_result(hwnd) else {
                    return Ok(None);
                };
                self.session.insert_text(&text)?;
                self.changed(hwnd)?;
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                let ctrl = pressed(VK_CONTROL);
                if key == VK_F12 && !self.loading && self.session.prompt.is_none() {
                    if lparam.0 & (1 << 30) == 0 {
                        self.navigate_symbol(self.session.head, pressed(VK_SHIFT))?;
                    }
                    return Ok(Some(LRESULT(0)));
                }
                if self.editor_key(hwnd, key, ctrl)? {
                    return Ok(Some(LRESULT(0)));
                }
                if ctrl && matches!(key, VK_W | VK_TAB) {
                    self.emit(EmbeddedEvent::Shortcut(if key == VK_W {
                        "close"
                    } else if pressed(VK_SHIFT) {
                        "previousTab"
                    } else {
                        "nextTab"
                    }));
                } else if ctrl && key == VK_S {
                    self.save()?;
                    self.changed(hwnd)?;
                } else if self.loading {
                    return Ok(Some(LRESULT(0)));
                } else if ctrl
                    && self.session.prompt.is_none()
                    && matches!(key, VK_LEFT | VK_RIGHT | VK_DELETE | VK_BACK)
                    && self.session.extra_ranges().is_empty()
                {
                    navigation::word(
                        &mut self.session,
                        matches!(key, VK_LEFT | VK_BACK),
                        pressed(VK_SHIFT),
                        matches!(key, VK_DELETE | VK_BACK),
                    )?;
                    self.changed(hwnd)?;
                } else if ctrl && key == VK_V && self.session.prompt.is_none()
                    && self.embedded.markdown_revision.is_some() && !self.session.doc.read_only
                    && clipboard::has_image_without_text()
                {
                    self.emit(EmbeddedEvent::MarkdownPasteImage);
                } else if ctrl && key == VK_L && self.session.prompt.is_none() {
                    let s = &mut self.session;
                    let row = s.doc.line_of(s.head)?;
                    let anchor = s.doc.line_of(s.anchor)?;
                    navigation::select_lines(s, anchor, row)?;
                    self.changed(hwnd)?;
                } else if ctrl && pressed(VK_SHIFT) && key == VK_OEM_5 {
                    if let Some(other) = self.view.jump_xml(self.session.head) {
                        self.session.select(other, false);
                        self.changed(hwnd)?;
                    } else if let Some((_, other)) = navigation::matching_pair(&mut self.session)? {
                        self.session.select(other, false);
                        self.changed(hwnd)?;
                    }
                } else if ctrl && matches!(key, VK_UP | VK_DOWN) && self.session.prompt.is_none() {
                    self.view
                        .scroll(&self.session, if key == VK_UP { -1 } else { 1 });
                    self.repaint(hwnd);
                } else if ctrl
                    && matches!(
                        key,
                        VK_OEM_PLUS | VK_OEM_MINUS | VK_ADD | VK_SUBTRACT | VK_0
                    )
                {
                    let size = match key {
                        VK_0 => 14.,
                        VK_OEM_PLUS | VK_ADD => self.config.font_size + 1.,
                        _ => self.config.font_size - 1.,
                    };
                    self.zoom(hwnd, size)?;
                } else if self
                    .session
                    .key(hwnd, key, ctrl, pressed(VK_SHIFT), self.view.rows())?
                {
                    self.changed(hwnd)?;
                } else {
                    return Ok(None);
                }
            }
            WM_CHAR => {
                let unit = wparam.0 as u16;
                if unit == 32 && pressed(VK_CONTROL) && !pressed(VK_MENU) {
                    return Ok(Some(LRESULT(0)));
                }
                if unit >= 32 && unit != 127 {
                    self.dismiss_suggestions(hwnd);
                    self.session.insert_char(unit)?;
                    self.changed(hwnd)?;
                    if char::from_u32(unit as u32)
                        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '$'))
                    {
                        self.schedule_suggestions(hwnd);
                    }
                }
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let axis = if pressed(VK_CONTROL) && self.session.diff.is_none() {
                    2
                } else if msg == WM_MOUSEHWHEEL || pressed(VK_SHIFT) {
                    1
                } else {
                    0
                };
                let delta = ((wparam.0 >> 16) as i16) as i32;
                let delta = if msg == WM_MOUSEHWHEEL { -delta } else { delta };
                if axis == 0 {
                    let pixels = -(delta as f32) * self.view.line_height() / 40.;
                    self.view.scroll_pixels(&self.session, pixels);
                    self.repaint(hwnd);
                    return Ok(Some(LRESULT(0)));
                }
                // Accumulate fractional lines, not whole wheel notches. Never
                // leak a pending touchpad scroll into horizontal pan or zoom.
                self.wheel[axis] += delta * [3, 4, 1][axis];
                let steps = self.wheel[axis] / 120;
                self.wheel[axis] %= 120;
                if steps == 0 {
                    return Ok(Some(LRESULT(0)));
                }
                if axis == 2 {
                    self.zoom(hwnd, self.config.font_size + steps as f32)?;
                } else {
                    self.view.scroll_x(&self.session, -i64::from(steps));
                }
                self.repaint(hwnd);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(row) = self.view.sticky_hit(x, y) {
                    self.view.blame.dismiss();
                    if msg == WM_LBUTTONDOWN {
                        self.dismiss_suggestions(hwnd);
                        self.session.cancel_search();
                        self.session.prompt = None;
                        unsafe { let _ = SetFocus(hwnd); self.focused = GetFocus() == hwnd; }
                        self.view.jump_sticky(&mut self.session, row)?;
                        self.changed(hwnd)?;
                    }
                    return Ok(Some(LRESULT(0)));
                }
                if let Some(hash) = self.view.blame.hit(x,y).map(str::to_owned) {
                    if msg == WM_LBUTTONDOWN {
                        self.emit(EmbeddedEvent::OpenCommit(hash));
                    }
                    return Ok(Some(LRESULT(0)));
                }
                self.view.blame.dismiss();
                if let Some(index) = self.view.popup_index(x, y) {
                    if self
                        .view
                        .accept_popup(&mut self.session, false, Some(index))?
                    {
                        self.changed(hwnd)?;
                        return Ok(Some(LRESULT(0)));
                    }
                }
                self.dismiss_suggestions(hwnd);
                self.session.cancel_search();
                self.session.prompt = None;
                unsafe {
                    let _ = SetFocus(hwnd);
                    self.focused = GetFocus() == hwnd;
                    let _ = SetCapture(hwnd);
                }
                // SetFocus may synchronously re-enter the borrowed window procedure.
                if self.focused && msg == WM_LBUTTONDOWN {
                    self.emit(EmbeddedEvent::Focused);
                }
                if x >= self.view.width - 12. && self.view.max_top(&self.session) > 0 && !self.session.diff.as_ref().is_some_and(|d|d.left) {
                    let (top, height) = self.view.thumb(&self.session);
                    let offset = if (top..=top + height).contains(&y) {
                        top + height / 2. - y
                    } else {
                        self.view.drag_scroll(&self.session, y);
                        0.
                    };
                    self.drag = Drag::Scroll(offset);
                } else if self.session.diff.is_none() && (self.view.gutter - 22. ..self.view.gutter).contains(&x) {
                    // CS_DBLCLKS replaces the second button-down with WM_LBUTTONDBLCLK.
                    self.session.clear_extra_ranges();
                    self.view.fold_at(&mut self.session, y)?;
                    self.status()?;
                } else if let Some(gap) = self.view.diff_fold_gap_at(&mut self.session, x, y)? {
                    self.view.unfold_diff_gap(&self.session, gap);
                    self.emit(EmbeddedEvent::DiffUnfoldGap(gap));
                } else if x < self.view.gutter {
                    let row = self.view.row_at_y(y);
                    let anchor = if pressed(VK_SHIFT) {
                        let s = &mut self.session;
                        let pos = if s.head < s.anchor {
                            s.doc.previous_char(s.anchor)?
                        } else {
                            s.anchor
                        };
                        s.doc.line_of(pos)?
                    } else {
                        row
                    };
                    self.drag = Drag::Lines(anchor);
                    navigation::select_lines(&mut self.session, anchor, row)?;
                } else if self.session.diff.is_none() && pressed(VK_CONTROL) && !pressed(VK_MENU) {
                    if msg == WM_LBUTTONDOWN {
                        let at = self.view.hit(&mut self.session, x, y)?;
                        self.navigate_symbol(at, pressed(VK_SHIFT))?;
                    }
                } else if pressed(VK_MENU) {
                    let at = self.view.hit(&mut self.session, x, y)?;
                    self.session.toggle_cursor(at)?;
                    self.status()?;
                } else {
                    self.drag = Drag::Select;
                    let at = self.view.hit(&mut self.session, x, y)?;
                    if msg == WM_LBUTTONDBLCLK {
                        self.session.select_word(at)?;
                    } else {
                        self.session.select(at, pressed(VK_SHIFT));
                    }
                }
                self.repaint(hwnd);
            }
            WM_MOUSEMOVE if self.drag != Drag::None => {
                // During capture Windows skips WM_SETCURSOR.
                if matches!(self.drag, Drag::Select | Drag::Lines(_)) {
                    self.set_pointer(lparam.0 as i16 as i32,(lparam.0 >> 16) as i16 as i32);
                }
                if let Drag::Scroll(offset) = self.drag {
                    self.view.drag_scroll(&self.session, y + offset);
                } else {
                    let outside = y - y.clamp(0., self.view.content_height().max(0.));
                    if outside != 0. {
                        let speed = (outside.abs() / self.view.line_height()).ceil().min(8.)
                            * outside.signum();
                        self.view.scroll(&self.session, speed as i64);
                    }
                    let y = y.clamp(0., (self.view.content_height() - 1.).max(0.));
                    if let Drag::Lines(anchor) = self.drag {
                        navigation::select_lines(&mut self.session, anchor, self.view.row_at_y(y))?;
                    } else {
                        let at = self.view.hit(&mut self.session, x, y)?;
                        self.session.select(at, true);
                    }
                }
                self.repaint(hwnd);
            }
            0x02A1 /* WM_MOUSEHOVER */ => {
                if self.drag == Drag::None && self.view.blame.hover(x,y) {
                    if let Some((line, hash)) = self.view.blame.patch_request() {
                        self.emit(EmbeddedEvent::BlamePatch { line, hash });
                    }
                    self.repaint(hwnd);
                }
            }
            WM_MOUSEMOVE | 0x02A3 /* WM_MOUSELEAVE */ => {
                let over_blame = msg == WM_MOUSEMOVE && self.view.blame.contains(x,y);
                let track = self.view.blame.track(over_blame);
                if !over_blame && self.view.blame.dismiss() {
                    self.repaint(hwnd);
                }
                let hover = (msg == WM_MOUSEMOVE
                    && (self.view.gutter - 22. ..self.view.gutter).contains(&x)
                    && (0. ..self.view.content_height()).contains(&y)).then_some(y);
                let previous = std::mem::replace(&mut self.view.fold_hover_y, hover);
                if track || (hover.is_some() && previous.is_none()) {
                    unsafe {
                        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: if track { TME_LEAVE | TME_HOVER } else { TME_LEAVE },
                            hwndTrack: hwnd,
                            dwHoverTime: 110,
                        });
                    }
                }
                let row = |y| self.view.row_at_y(y);
                if previous.map(row) != hover.map(row) {
                    self.repaint(hwnd);
                }
            }
            WM_CAPTURECHANGED | WM_LBUTTONUP => {
                self.drag = Drag::None;
                if msg == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
            }
            WM_QUERYENDSESSION | WM_CLOSE => {
                let ok = self.confirm_close(hwnd)?;
                if msg == WM_QUERYENDSESSION {
                    // Another process can still cancel shutdown. Never invalidate the
                    // live journal until Windows confirms this exact revision can close.
                    self.shutdown_revision = ok.then(|| self.session.doc.revision());
                    return Ok(Some(LRESULT(ok as isize)));
                }
                if ok {
                    self.destroy(hwnd)?;
                } else {
                    self.emit(EmbeddedEvent::CloseCancelled);
                }
            }
            WM_ENDSESSION => {
                let confirmed = self.shutdown_revision.take() == Some(self.session.doc.revision());
                if wparam.0 != 0 && confirmed && self.config.recovery {
                    self.session.doc.discard_recovery()?;
                }
            }
            _ => return Ok(None),
        }
        if matches!(self.drag, Drag::Select | Drag::Lines(_))
            && matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE)
        {
            self.status()?;
        }
        Ok(Some(LRESULT(0)))
    }
}

// The thread owns one editor. Win32 can reenter the callback during a dialog,
// resize, clipboard operation or focus transition. Never alias mutable editor state.
thread_local! { static WINDOW:RefCell<Option<Window>>=const{RefCell::new(None)}; }
thread_local! { static DEFERRED:std::cell::Cell<usize>=const{std::cell::Cell::new(0)}; }

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    let handled = WINDOW.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            if msg == embedded::COMMAND {
                // A system menu or message box runs a nested pump. Restore any
                // consumed wake-ups after the outer callback releases the window.
                DEFERRED.with(|count| count.set(count.get() + 1));
                return Some(LRESULT(0));
            }
            if matches!(msg, WM_QUERYENDSESSION | WM_CLOSE) {
                return Some(LRESULT(0));
            }
            return None;
        };
        let window = slot.as_mut()?;
        let before = window
            .session
            .diff
            .as_ref()
            .filter(|_| msg != embedded::COMMAND)
            .map(|_| window.view.scroll_rows());
        let result = match window.event(hwnd, msg, wp, lp) {
            Ok(result) => result,
            Err(e) => {
                window.session.message = e.to_string();
                if window.session.diff.is_some() && matches!(msg, WM_PAINT | embedded::COMMAND) {
                    window.emit(EmbeddedEvent::DiffFailed(e.to_string()));
                } else {
                    window.emit(EmbeddedEvent::Error(e.to_string()));
                }
                if msg != WM_PAINT {
                    window.repaint(hwnd);
                }
                Some(LRESULT(0))
            }
        };
        if before.is_some_and(|position| position != window.view.scroll_rows()) {
            let position = window.view.scroll_rows();
            window.view.sync_diff(&window.session, false, position);
            window.emit(EmbeddedEvent::DiffScroll(position));
        }
        drop(slot);
        for _ in 0..DEFERRED.with(|count| count.replace(0)) {
            let _ = PostMessageW(hwnd, embedded::COMMAND, WPARAM(0), LPARAM(0));
        }
        result
    });
    handled.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
}

fn recover(doc: &mut Document, locale: locale::Locale) -> Result<()> {
    let caption = title(doc);
    match doc.enable_recovery()? {
        RecoveryStatus::Clean => (),
        RecoveryStatus::Pending => {
            let prompt=locale.text("Restore unsaved changes? Choose No to discard them, or Cancel to keep the recovery file.");
            match unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(prompt),
                    &caption,
                    MB_YESNOCANCEL | MB_ICONQUESTION | MB_SETFOREGROUND,
                )
            } {
                IDYES => {
                    doc.restore_recovery()?;
                }
                IDNO => {
                    doc.discard_recovery()?;
                }
                _ => return Err(locale.text("Opening cancelled. Recovery data kept.").into()),
            }
        }
        RecoveryStatus::Conflict => {
            let prompt=locale.text("The file on disk has changed. Discard the recovery data and open the disk version?");
            if unsafe {
                MessageBoxW(
                    None,
                    &HSTRING::from(prompt),
                    &caption,
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND,
                )
            } != IDYES
            {
                return Err(locale.text("Opening cancelled. Recovery data kept.").into());
            }
            doc.discard_recovery()?;
        }
    }
    Ok(())
}

// WRY's full-client WebView2 host is a sibling, not an ancestor. Without
// WS_CLIPSIBLINGS on that host, Chromium can present over a higher child even
// when the editor has WS_CLIPSIBLINGS and HWND_TOP. Preserve every other style.
fn clip_webview_sibling(owner: HWND) -> Result<()> {
    unsafe {
        let Ok(webview) = FindWindowExW(owner, None, w!("WRY_WEBVIEW"), None) else {
            // Standalone test parents have no WebView.
            return Ok(());
        };
        let style = GetWindowLongW(webview, GWL_STYLE);
        let clip = WS_CLIPSIBLINGS.0 as i32;
        if style & clip == 0 {
            SetLastError(ERROR_SUCCESS);
            if SetWindowLongW(webview, GWL_STYLE, style | clip) == 0
                && GetLastError() != ERROR_SUCCESS
            {
                return Err(windows::core::Error::from_win32().into());
            }
        }
    }
    Ok(())
}

// 子窗口可能被输入法、取词和辅助功能组件同步查询。必须在创建 HWND 前
// 进入 STA，让 COM 在等待外部调用时继续分发宿主发来的同步消息。
struct EditorApartment;
impl EditorApartment {
    fn enter() -> windows::core::Result<Self> {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for EditorApartment {
    fn drop(&mut self) {
        // 包括 S_FALSE 在内，每次成功初始化都要在同一线程配对释放。
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    }
}

fn run_window(
    path: PathBuf,
    config: NativeConfig,
    owner: HWND,
    listener: embedded::Listener,
    diff: Option<DiffSide>,
    saved_view: bool,
) -> Result<()> {
    if !config.font_size.is_finite() {
        return Err("Invalid font size".into());
    }
    let _apartment = EditorApartment::enter()?;
    // File filters and Windows class initialization can both be slow on first
    // use. Overlap them before showing the first, already painted window.
    let source = std::thread::Builder::new()
        .name("editor-source".into())
        .spawn(move || -> std::io::Result<_> {
            let source = if let Some(side) = &diff {
                (Document::comparison(path, &side.text)?, None)
            } else if saved_view {
                let mut doc = Document::open(path)?;
                doc.read_only = true;
                (doc, None)
            } else {
                opening::start(&path)?
            };
            Ok((source, diff))
        })?;
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        clip_webview_sibling(owner)?;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_IBEAM)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(windows::core::Error::from_win32().into());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("Krosna"),
            WS_CHILD | WS_CLIPSIBLINGS | WS_TABSTOP,
            0,
            0,
            640,
            480,
            owner,
            None,
            instance,
            None,
        )?;
        let _guard = WindowGuard(hwnd);
        let ((mut doc, mut opening), diff) =
            source.join().map_err(|_| "Cannot read document")??;
        let locale = locale::Locale::from_tag(&config.locale);
        if config.recovery && !doc.read_only {
            recover(&mut doc, locale)?;
        }
        let mut session = Session::new(doc, if opening.is_some() { 1 } else { config.line })?;
        session.diff = diff;
        session.locale = locale;
        session.set_indent(config.indent);
        if opening.is_some() {
            session.message = locale.text("Preview · Preparing full document…").into();
        }
        let mut view = View::new(hwnd, &config, &session)?;
        view.reveal(&mut session)?;
        view.blame.loading = opening.is_some();
        view.paint(&mut session, false)?;
        WINDOW.with(|slot| {
            slot.replace(Some(Window {
                embedded: embedded::Connection::new(hwnd, listener),
                loading: opening.is_some(),
                view,
                session,
                config,
                focused: false,
                drag: Drag::None,
                wheel: [0; 3],
                suggest_pending: false,
                completion: None,
                shutdown_revision: None,
            }))
        });
        WINDOW.with(|slot| -> Result<()> {
            let mut window = slot.borrow_mut();
            let window = window.as_mut().ok_or("Window closed")?;
            window.emit(EmbeddedEvent::Ready {
                hwnd: hwnd.0 as isize,
            });
            window.status()
        })?;
        if opening.is_some() && SetTimer(hwnd, opening::TIMER, 16, None) == 0 {
            return Err(windows::core::Error::from_win32().into());
        }
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            if result == 0 {
                break;
            }
            if result < 0 {
                return Err(windows::core::Error::from_win32().into());
            }
            if msg.message == WM_TIMER && msg.wParam.0 == opening::TIMER {
                if let Some(task) = &mut opening {
                    if let Some(doc) = task.poll()? {
                        let _ = KillTimer(hwnd, opening::TIMER);
                        opening = None;
                        opening::activate(hwnd, doc)?;
                    }
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

struct WindowGuard(HWND);
impl Drop for WindowGuard {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.0).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
        WINDOW.with(|slot| slot.take());
    }
}

#[cfg(test)]
mod tests;
