mod blame;
pub(crate) mod overlays;
use super::{layout::Rect, model, Workbench};
use gpui::{AppContext, Context, Window};
use krosna_native_editor::native::{
    control, run_embedded, EmbeddedAction as Action, EmbeddedEvent as Event, NativeConfig,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use windows::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
    UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, GWL_STYLE,
        IsWindowVisible, LWA_ALPHA, WM_NCDESTROY, WM_PAINT, WS_CLIPCHILDREN, WS_EX_LAYERED,
    },
};

// DirectComposition 父窗口可能没有重定向位图。让 Direct2D 子窗口使用独立的不透明图层。
unsafe extern "system" fn reveal_after_paint(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize,
) -> LRESULT {
    // 先让编辑器完成实际视口尺寸的 Direct2D 绘制，再显示图层。
    let reveal = msg == WM_PAINT && IsWindowVisible(hwnd).as_bool();
    if reveal || msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(reveal_after_paint), id);
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if reveal {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
    }
    result
}

fn prepare_file_child(hwnd: isize) -> windows::core::Result<()> {
    prepare_child(hwnd)?;
    let child = HWND(hwnd as *mut _);
    unsafe {
        if SetWindowSubclass(child, Some(reveal_after_paint), 1, 0).as_bool() {
            SetLayeredWindowAttributes(child, COLORREF(0), 0, LWA_ALPHA)?;
        }
    }
    Ok(())
}

pub(super) fn prepare_child(hwnd: isize) -> windows::core::Result<()> {
    let child = HWND(hwnd as *mut _);
    // Ready 在编辑器线程上同步发出，此时窗口已创建且尚未显示。
    unsafe {
        let flags = GetWindowLongW(child, GWL_EXSTYLE);
        SetWindowLongW(child, GWL_EXSTYLE, flags | WS_EX_LAYERED.0 as i32);
        SetLayeredWindowAttributes(child, COLORREF(0), 255, LWA_ALPHA)
    }
}

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};
static DIRTY: LazyLock<parking_lot::Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);
pub(super) fn dirty_file(path: &Path) -> bool {
    let key = dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    DIRTY.lock().contains(&key)
}
pub(super) enum Exit {
    Quit,
    Application,
    CloseProject,
    Project(PathBuf),
}
type Bounds = (i32, i32, i32, i32, bool);
fn bounds(r: Rect, scale: f32) -> Bounds {
    let x = ((r.x + 1.) * scale).round() as i32;
    let y = ((r.y + 38.) * scale).round() as i32;
    let width = ((r.x + r.w - 1.) * scale).round() as i32 - x;
    let height = ((r.y + r.h - 1.) * scale).round() as i32 - y;
    (x, y, width.max(1), height.max(1), width > 0 && height > 0)
}
pub(super) fn place(h: isize, (x, y, width, height, visible): Bounds, regions: &overlays::Regions) {
    let _ = control(
        h,
        Action::Bounds {
            occlusions: overlays::child_occlusions(regions, x, y, width, height),
            x,
            y,
            width,
            height,
            visible,
        },
    );
}

#[derive(Default)]
pub(super) struct Editors {
    pub(super) regions: overlays::Regions,
    pending: std::cell::RefCell<Vec<[i32; 4]>>,
    pub open: HashMap<PathBuf, Editor>,
    pub exit: Option<Exit>,
    pub mirrors: HashMap<usize, SavedView>,
    active: Option<usize>,
}
pub(super) struct SavedView {
    pub path: PathBuf,
    appearance: (usize, usize, u8, u8, bool),
    state: std::sync::Arc<parking_lot::Mutex<SavedWindow>>,
}
struct SavedWindow {
    read_only: bool,
    hwnd: Option<isize>,
    bounds: Bounds,
    regions: overlays::Regions,
    error: Option<String>,
}
impl Drop for SavedWindow {
    fn drop(&mut self) {
        if let Some(h) = self.hwnd {
            let _ = control(h, Action::CloseIfClean);
        }
    }
}
impl SavedView {
    pub fn error(&self) -> Option<String> {
        self.state.lock().error.clone()
    }
    pub fn handle(&self) -> Option<isize> {
        let window = self.state.lock();
        window.hwnd.filter(|_| window.read_only)
    }
    fn start(
        root: PathBuf,
        path: PathBuf,
        appearance: (usize, usize, u8, u8, bool),
        b: Bounds,
        regions: overlays::Regions,
        parent: isize,
        config: NativeConfig,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let state = std::sync::Arc::new(parking_lot::Mutex::new(SavedWindow {
            read_only: false,
            hwnd: None,
            bounds: b,
            regions,
            error: None,
        }));
        let weak = std::sync::Arc::downgrade(&state);
        let file = path.clone();
        let (tx, rx) = async_channel::unbounded();
        let worker = std::thread::Builder::new()
            .name("saved-view".into())
            .spawn(move || {
                let events = tx.clone();
                let result = model::inside(&root, &file)
                    .map_err(|e| e.to_string())
                    .and_then(|source| {
                        krosna_native_editor::native::run_saved_view(
                            source,
                            config,
                            parent,
                            move |event| {
                                if matches!(event, Event::PointerDown) {
                                    let _ = events.try_send(Event::PointerDown);
                                }
                                if let Event::Status { read_only, .. } = event {
                                    if let Some(state) = weak.upgrade() {
                                        state.lock().read_only = read_only;
                                    }
                                }
                                if let Event::Ready { hwnd } = event {
                                    if let Some(state) = weak.upgrade() {
                                        let mut window = state.lock();
                                        if let Err(e) = prepare_child(hwnd) {
                                            let _ = events.try_send(Event::Error(e.to_string()));
                                        } else {
                                            window.hwnd = Some(hwnd);
                                            place(hwnd, window.bounds, &window.regions);
                                            return;
                                        }
                                    }
                                    let _ = control(hwnd, Action::CloseIfClean);
                                }
                            },
                        )
                    });
                if let Err(e) = result {
                    let _ = tx.try_send(Event::Error(e));
                }
            });
        if let Err(e) = worker {
            state.lock().error = Some(e.to_string());
        }
        let weak = std::sync::Arc::downgrade(&state);
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                let Some(state) = weak.upgrade() else { break };
                match event {
                    Event::PointerDown => {
                        let _ = this.update(cx, |this, cx| this.dismiss_editor_menus(cx));
                    }
                    Event::Error(e) => {
                        let mut w = state.lock();
                        w.hwnd = None;
                        w.error = Some(e);
                        drop(w);
                        let _ = this.update(cx, |_, cx| cx.notify());
                        break;
                    }
                    _ => {}
                }
            }
        })
        .detach();
        Self {
            path,
            appearance,
            state,
        }
    }
}
pub(super) struct Editor {
    blame: blame::State,
    path: PathBuf,
    pub hwnd: Option<isize>,
    bounds: Option<Bounds>,
    pane: Option<usize>,
    pub dirty: bool,
    pub read_only: bool,
    pub position: Option<(u64, u64)>,
    pub stats: Option<crate::status_bar::Stats>,
    reveal: Option<(u32,u32)>,
    pub error: Option<String>,
    closing: bool,
    close_tab: Option<(usize, usize)>,
    pub(super) pending_tabs: Vec<usize>,
    appearance: (usize, usize, u8, u8, bool),
    focus: bool,
    reload: bool,
    saved: bool,
    markdown_revision: Option<u64>,
    pub(super) markdown_pending: Option<Action>,
    markdown_debounce: Option<gpui::Task<()>>,
    pub(super) markdown_live: Option<(gpui::SharedString, std::sync::Arc<Vec<crate::documents::Block>>)> ,
}
impl Drop for Editor {
    fn drop(&mut self) {
        DIRTY.lock().remove(&self.path);
        if let Some(h) = self.hwnd {
            let _ = control(h, Action::CloseIfClean);
        }
    }
}
impl Editor {
    pub(crate) fn markdown_revision(&self) -> Option<u64> { self.markdown_revision }

    pub(super) fn request_focus(&mut self) {
        self.focus = true;
    }

    pub(super) fn close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        if let Some(h) = self.hwnd {
            if control(h, Action::Close).is_err() {
                self.closing = false;
            }
        }
    }
    pub fn refresh(&mut self) {
        if self.dirty || self.closing {
            return;
        }
        if self.saved {
            self.saved = false;
            return;
        }
        if let Some(h) = self.hwnd.filter(|_| self.position.is_some()) {
            let _ = control(h, Action::Reload);
        } else {
            self.reload = true;
        }
    }
}
impl Workbench {
    pub(super) fn edit(
        &mut self,
        path: PathBuf,
        line: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.file(path.clone(), cx);
        self.chrome.files.focused = false;
        if let Some(ed) = self.editors.open.get_mut(&path) {
            ed.focus = true;
            if let Some(h) = ed.hwnd {
                let _ = control(h, Action::Reveal(line.max(1) as u32));
            }
        } else {
            self.mount_file(path, line, w, cx);
        }
    }
    pub(super) fn edit_location(
        &mut self,
        path: PathBuf,
        line: u32,
        column: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_file(path.clone(), true, cx);
        self.chrome.files.focused = false;
        self.mount_file(path.clone(), line as usize, w, cx);
        if let Some(ed) = self.editors.open.get_mut(&path) {
            ed.focus = true;
            if let Some(hwnd) = ed.hwnd {
                let _ = control(hwnd, Action::RevealAt(line, column));
            } else {
                ed.reveal = Some((line, column));
            }
        }
    }
    pub(super) fn mount_file(&mut self, path: PathBuf, line: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.editors.exit.is_some()
            || self.chrome.close_dialog.is_some()
            || self.chrome.confirm.is_some()
            || self.chrome.project_open.is_some()
            || self.editors.open.contains_key(&path)
        {
            return;
        }
        let Some((parent, config)) = self.child_config(w, line) else {
            return;
        };
        let epoch = self.epoch;
        let root = self.editor_file_root(&path);
        let file = path.clone();
        let (tx, rx) = async_channel::unbounded();
        let worker = std::thread::Builder::new()
            .name("gpui-editor".into())
            .spawn(move || {
                let send = tx.clone();
                let start = || {
                    let source = model::inside(&root, &file).map_err(|e| e.to_string())?;
                    if !source.is_file() {
                        return Err("unsupported".into());
                    }
                    run_embedded(source, config, parent, move |event| {
                        if let Event::Ready { hwnd } = event {
                            if let Err(e) = prepare_file_child(hwnd) {
                                let _ = send.try_send(Event::Error(e.to_string()));
                                let _ = control(hwnd, Action::Close);
                                return;
                            }
                        }
                        if let Err(async_channel::TrySendError::Closed(Event::Ready { hwnd })) =
                            send.try_send(event)
                        {
                            let _ = control(hwnd, Action::CloseIfClean);
                        }
                    })
                };
                if let Err(e) = start() {
                    let _ = tx.try_send(Event::Error(e));
                }
            });
        self.editors.open.insert(
            path.clone(),
            Editor {
                blame: Default::default(),
                path: path.clone(),
                hwnd: None,
                bounds: None,
                pane: None,
                dirty: false,
                read_only: false,
                position: None,
                stats: None,
                reveal: None,
                closing: false,
                close_tab: None,
                pending_tabs: vec![],
                error: worker.err().map(|e| e.to_string()),
                appearance: self.editor_appearance(),
                focus: true,
                reload: false,
                saved: false,
                markdown_revision: None,
                markdown_pending: None,
                markdown_debounce: None,
                markdown_live: None,
            },
        );
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        if this.epoch != epoch {
                            return;
                        }
                        let Some(ed) = this.editors.open.get_mut(&path) else {
                            return;
                        };
                        match event {
                            Event::Ready { hwnd } => {
                                ed.hwnd = Some(hwnd);
                                if let Some((line, column)) = ed.reveal.take() {
                                    let _ = control(hwnd, Action::RevealAt(line, column));
                                }
                                if ed.closing {
                                    let _ = control(hwnd, Action::Close);
                                }
                            }
                            Event::MarkdownPasteImage => {
                                this.markdown_paste_image(&path, cx);
                            }
                            Event::MarkdownViewport(line) => {
                                this.markdown_source_scrolled(&path, line, cx);
                            }
                            Event::MarkdownRevision(revision) => {
                                ed.markdown_revision = Some(revision);
                                let split = this.project.model.panes.iter().flat_map(|pane| &pane.tabs)
                                    .any(|tab| tab.path.as_ref() == Some(&path)
                                        && this.tools.markdown.get(&tab.id).is_some_and(|state| state.split()));
                                if split {
                                    let path = path.clone();
                                    let timer = cx.background_executor().timer(std::time::Duration::from_millis(300));
                                    ed.markdown_debounce = Some(cx.spawn(async move |this, cx| {
                                        timer.await;
                                        let _ = this.update(cx, |this, _| {
                                            if this.epoch != epoch { return }
                                            if let Some(editor) = this.editors.open.get(&path) {
                                                if let Some(hwnd) = editor.hwnd.filter(|_| editor.markdown_revision == Some(revision)) {
                                                    let _ = control(hwnd, Action::MarkdownSnapshot);
                                                }
                                            }
                                        });
                                    }));
                                }
                            }
                            Event::MarkdownSnapshot { revision, text } => {
                                ed.markdown_revision = Some(revision);
                                let hwnd = ed.hwnd;
                                let path = path.clone();
                                let root = this.editor_file_root(&path);
                                let source = path.clone();
                                let job = cx.background_spawn(async move {
                                    let blocks = crate::documents::markdown(&text, &root, source.parent().unwrap_or(&root));
                                    (text, blocks)
                                });
                                cx.spawn(async move |this, cx| {
                                    let (text, blocks) = job.await;
                                    let _ = this.update(cx, |this, cx| {
                                        if this.epoch != epoch { return }
                                        if let Some(editor) = this.editors.open.get_mut(&path) {
                                            if editor.hwnd == hwnd && editor.markdown_revision == Some(revision) {
                                                editor.markdown_live = (!blocks.is_empty()).then(|| (text.into(), std::sync::Arc::new(blocks)));
                                                cx.notify();
                                            }
                                        }
                                    });
                                }).detach();
                            }
                            Event::Status {
                                dirty,
                                line,
                                column,
                                read_only,
                                cursor_count,
                                chars, selected, complete, crlf, tab_size, insert_spaces,
                            } => {
                                ed.dirty = dirty;
                                ed.read_only = read_only;
                                ed.position = Some((line, column));
                                ed.stats = Some(crate::status_bar::Stats {
                                    chars, selected, complete, crlf, read_only, indent: Some((insert_spaces, tab_size)),
                                });
                                ed.blame.single = cursor_count == 1;
                                ed.sync_blame(epoch, cx);
                                if complete {
                                    if let (Some(hwnd), Some(action)) = (ed.hwnd, ed.markdown_pending.take()) {
                                        let _ = control(hwnd, action);
                                    }
                                }
                                if dirty {
                                    DIRTY.lock().insert(path.clone());
                                } else {
                                    DIRTY.lock().remove(&path);
                                }
                                if std::mem::take(&mut ed.reload) {
                                    ed.refresh()
                                }
                                if dirty && this.project.model.keep_file(&path) {
                                    this.changed(cx);
                                }
                            }
                            Event::Saved => {
                                this.editors.mirrors.retain(|_, v| v.path != path);
                                ed.dirty = false;
                                ed.saved = true;
                                DIRTY.lock().remove(&path);
                                ed.error = None;
                                if path.extension().is_some_and(|ext| {
                                    ["svg", "md", "markdown"].iter().any(|s| ext.eq_ignore_ascii_case(s))
                                }) {
                                    this.load_file(path.clone(), cx);
                                }
                            }
                            Event::SaveFailed | Event::ReloadFailed => {
                                ed.error = Some(
                                    this.labels["error"].as_str().unwrap_or_default().to_owned(),
                                )
                            }
                            Event::Reloaded => {
                                ed.error = None;
                                ed.blame.invalidate();
                                ed.sync_blame(epoch, cx);
                            }
                            Event::BlamePatch { line, hash } => {
                                ed.request_patch(epoch, line, hash, cx);
                                return;
                            }
                            Event::OpenCommit(hash) => {
                                if let Some((root, file)) = ed.commit_target(&hash) {
                                    this.open_git_log(root, file, hash, cx);
                                }
                            }
                            Event::Error(e) => {
                                ed.error = Some(if e == "unsupported" {
                                    this.labels["unsupported"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_owned()
                                } else {
                                    e
                                })
                            }
                            Event::CloseCancelled => {
                                ed.closing = false;
                                ed.close_tab = None;
                                ed.pending_tabs.clear();
                                this.editors.exit = None;
                                this.chrome.project_open = None;
                            }
                            Event::Focused => {
                                if let Some(id) = ed.pane {
                                    let m = &mut this.project.model;
                                    if m.active != id
                                        && m.panes.iter().any(|p| {
                                            p.id == id && p.tab().path.as_ref() == Some(&path)
                                        })
                                    {
                                        m.active = id;
                                        this.editors.active = Some(id);
                                        this.changed(cx);
                                    }
                                }
                                this.chrome.files.focused = false;
                                this.tools.commit_focus = false;
                                this.chrome.docks.focus = None;
                            }
                            Event::PointerDown => this.dismiss_editor_menus(cx),
                            Event::Shortcut(key) => {
                                let m = &mut this.project.model;
                                let p = m.pane(m.active);
                                if p.tab().path.as_ref() != Some(&path) {
                                    return;
                                }
                                if key == "close" {
                                    let (id, i) = (p.id, p.selected);
                                    this.close_tab(id, i, cx);
                                } else if matches!(key, "previousTab" | "nextTab") {
                                    let len = p.tabs.len();
                                    m.select(
                                        p.id,
                                        (p.selected + if key == "nextTab" { 1 } else { len - 1 })
                                            % len,
                                    );
                                    this.changed(cx)
                                }
                            }
                            _ => return,
                        }
                        cx.notify()
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update_in(cx, |this, w, cx| {
                if this.epoch != epoch {
                    return;
                }
                let Some(ed) = this.editors.open.get(&path) else {
                    return;
                };
                if ed.hwnd.is_none() && !ed.closing && ed.error.is_some() {
                    cx.notify();
                    return;
                }
                let Some(mut ed) = this.editors.open.remove(&path) else {
                    return;
                };
                ed.hwnd = None;
                if let Some((pane, id)) = ed.close_tab {
                    let m = &mut this.project.model;
                    if let Some(i) = m
                        .panes
                        .iter()
                        .find(|p| p.id == pane)
                        .and_then(|p| p.tabs.iter().position(|t| t.id == id))
                    {
                        m.close(pane, i);
                        this.changed(cx);
                        if this.editors.exit.is_none() && !ed.pending_tabs.is_empty() {
                            this.close_menu_tabs(pane, std::mem::take(&mut ed.pending_tabs), cx);
                        }
                    }
                }
                if ed.close_tab.is_none() && this.editors.exit.is_none() {
                    let mut reload = false;
                    for tab in this.project.model.panes.iter().flat_map(|p| &p.tabs) {
                        if tab.path.as_ref() == Some(&path)
                            && matches!(tab.preview, model::Preview::Markdown(..))
                        {
                            this.tools.markdown.remove(&tab.id);
                            reload = true;
                        }
                    }
                    if reload {
                        this.load_file(path.clone(), cx);
                    }
                }
                drop(ed);
                if this.editors.exit.is_some() && !this.drain_editors() {
                    match this.editors.exit.take() {
                        Some(Exit::Quit) => {
                            this.quit_immediately(w, cx);
                            return;
                        }
                        Some(Exit::CloseProject) => this.finish_monitor_close(w,cx),
                        Some(Exit::Application) => this.editors.exit = Some(Exit::Application),
                        Some(Exit::Project(next)) => this.switch(next, cx),
                        None => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn drain_editors(&mut self) -> bool {
        self.editors
            .open
            .retain(|_, e| e.hwnd.is_some() || e.error.is_none());
        if let Some(ed) = self.editors.open.values_mut().next() {
            ed.close();
            true
        } else {
            false
        }
    }
    pub(super) fn close_tab(&mut self, id: usize, i: usize, cx: &mut Context<Self>) {
        let m = &mut self.project.model;
        let Some(tab) = m.pane(id).tabs.get(i) else {
            return;
        };
        if let Some(path) = &tab.path {
            if m.panes
                .iter()
                .flat_map(|p| &p.tabs)
                .filter(|t| t.path == tab.path)
                .count()
                == 1
            {
                if let Some(ed) = self.editors.open.get_mut(path) {
                    if ed.hwnd.is_some() || ed.error.is_none() {
                        ed.close_tab = Some((id, tab.id));
                        ed.close();
                        return;
                    }
                    self.editors.open.remove(path);
                }
            }
        }
        m.close(id, i);
        self.changed(cx)
    }
    fn editor_menu_open(&self) -> bool {
        self.chrome.menu.is_some()
            || self.chrome.links.visible()
            || matches!(self.chrome.commands.popup, Some(crate::quick_commands::Popup::List(_)))
    }

    pub(super) fn dismiss_editor_menus(&mut self, cx: &mut Context<Self>) {
        if self.editor_menu_open() {
            self.chrome.menu = None;
            self.chrome.file_copy_submenu = false;
            self.chrome.links.dismiss_menus();
            if matches!(self.chrome.commands.popup, Some(crate::quick_commands::Popup::List(_))) {
                self.chrome.commands.popup = None;
            }
            cx.notify();
        }
        self.dismiss_meter(cx);
    }

    pub(super) fn editor_children_visible(&self) -> bool {
        self.tools.remote_form.is_none()
            && editor_children_visible(
                &self.chrome,
                self.tools.page.is_some(),
                self.tools.inline_diff,
                self.onboarding.open,
            )
    }

    pub(super) fn sync_editors(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editors.pending.get_mut().clear();
        // 隐藏子窗口不会自动转交 Win32 键盘焦点，菜单或引导打开时交还给当前工作台。
        if self.editor_menu_open() || self.onboarding.open || self.tools.remote_form.is_some() {
            use windows::Win32::UI::{
                Input::KeyboardAndMouse::{GetFocus, SetFocus},
                WindowsAndMessaging::IsChild,
            };
            if let Ok(RawWindowHandle::Win32(handle)) =
                HasWindowHandle::window_handle(w).map(|h| h.as_raw())
            {
                let owner = HWND(handle.hwnd.get() as *mut _);
                unsafe {
                    if IsChild(owner, GetFocus()).as_bool() {
                        let _ = SetFocus(owner);
                    }
                }
            }
        }
        if self.editors.open.is_empty()
            && self.editors.mirrors.is_empty()
            && !self.project.model.panes.iter().any(|p| {
                matches!(
                    p.tab().preview,
                    model::Preview::NativeText | model::Preview::Text(_)
                ) || matches!(&p.tab().preview, model::Preview::Image(pic) if pic.shows_source())
            })
        {
            return;
        }
        let m = &self.project.model;
        let size = w.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let (right, bottom) = self.chrome.docks.sizes(width, height);
        let frame = m
            .tree
            .frame(width - right, height - bottom, m.sidebar.then_some(m.width));
        let mut visible = HashMap::<PathBuf, (usize, Rect)>::new();
        let mut copies = HashMap::new();
        let show = self.editor_children_visible();
        let menu_open = self.editor_menu_open();
        let active = m.pane(m.active).tab().path.clone();
        let open: HashSet<_> = m
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|t| t.path.clone())
            .chain(self.chrome.files.pending.iter().map(|p| p.path.clone()))
            .collect();
        if show {
            for (id, r) in frame.panes {
                let tab = m.pane(id).tab();
                if let Some(p) = &tab.path {
                    let r = if let model::Preview::Image(pic) = &tab.preview {
                        let Some(source) = pic.editor_rect(r) else { continue };
                        source
                    } else if matches!(tab.preview, model::Preview::Markdown(..))
                        && self.tools.markdown.get(&tab.id).is_some_and(|state| state.split())
                    {
                        Rect { w: r.w * m.markdown_split_ratio(), ..r }
                    } else {
                        r
                    };
                    if matches!(
                        tab.preview,
                        model::Preview::NativeText | model::Preview::Text(_) | model::Preview::Image(_)
                    ) || self.editors.open.contains_key(p)
                    {
                        if let Some(&(prior, rect)) = visible.get(p) {
                            if id == m.active
                                || (prior != m.active
                                    && self.editors.open.get(p).and_then(|e| e.pane) == Some(id))
                            {
                                copies.insert(prior, (p.clone(), rect));
                            } else {
                                copies.insert(id, (p.clone(), r));
                                continue;
                            }
                        }
                        visible.insert(p.clone(), (id, r));
                    }
                }
            }
        }
        let switched = self.editors.active.replace(m.active) != Some(m.active);
        let scale = w.scale_factor();
        let appearance = self.editor_appearance();
        let old_count = self.editors.mirrors.len();
        self.editors.mirrors.retain(|id, v| {
            copies
                .get(id)
                .is_some_and(|(p, _)| *p == v.path && v.appearance == appearance)
        });
        if old_count != self.editors.mirrors.len() {
            cx.notify();
        }
        for (id, (path, r)) in copies {
            let b = bounds(r, scale);
            if let Some(v) = self.editors.mirrors.get(&id) {
                let mut window = v.state.lock();
                if window.bounds != b {
                    window.bounds = b;
                    if let Some(h) = window.hwnd {
                        place(h, b, &self.editors.regions);
                    }
                }
            } else if let Some((parent, c)) = self.child_config(w, 1) {
                self.editors.mirrors.insert(
                    id,
                    SavedView::start(
                        self.editor_file_root(&path),
                        path,
                        appearance,
                        b,
                        self.editors.regions.clone(),
                        parent,
                        c,
                        cx,
                    ),
                );
                cx.notify();
            }
        }
        for path in visible.keys() {
            self.mount_file(path.clone(), 1, w, cx)
        }
        let config = self.child_config(w, 1).map(|v| v.1);
        for (path, ed) in &mut self.editors.open {
            if !open.contains(path) {
                ed.close();
                continue;
            }
            let Some(h) = ed.hwnd else { continue };
            if ed.closing {
                continue;
            }
            if ed.appearance != appearance {
                if let Some(c) = config.clone() {
                    let _ = control(h, Action::Configure(c));
                    ed.appearance = appearance;
                }
            }
            ed.pane = visible.get(path).map(|v| v.0);
            let b = visible
                .get(path)
                .map(|(_, r)| bounds(*r, scale))
                .unwrap_or((0, 0, 1, 1, false));
            let was_visible = ed.bounds.is_some_and(|v| v.4);
            if ed.bounds != Some(b) {
                place(h, b, &self.editors.regions);
                ed.bounds = Some(b);
                if was_visible != b.4 {
                    ed.sync_blame(self.epoch, cx);
                }
            }
            if b.4
                && !menu_open
                && active.as_ref() == Some(path)
                && (switched || ed.focus || !was_visible)
                && !self.tools.commit_focus
                && self.chrome.docks.focus.is_none()
                && !w.has_active_prompt()
            {
                ed.focus = false;
                self.chrome.files.focused = false;
                let _ = control(h, Action::Focus);
            }
        }
    }
}
// 原生子窗口位于 GPUI 绘制层之上。退出确认时标签仍在，需阻止重建编辑器和分屏副本。
pub(super) fn editor_children_visible(
    chrome: &super::shell::Chrome,
    page_open: bool,
    inline_diff: bool,
    onboarding_open: bool,
) -> bool {
    !onboarding_open && !page_open && !inline_diff && !modal_blocks_editors(chrome)
}

#[test]
fn onboarding_hides_editor_children_until_skipped() {
    let chrome = super::shell::Chrome::default();
    let mut onboarding = super::onboarding::OnboardingState::default();
    onboarding.hydrate(false);
    assert!(!editor_children_visible(&chrome, false, false, onboarding.open));
    onboarding.hydrate(true);
    assert!(editor_children_visible(&chrome, false, false, onboarding.open));
}

fn modal_blocks_editors(chrome: &super::shell::Chrome) -> bool {
    chrome.close_dialog.is_some()
        || chrome.confirm.is_some()
        || chrome.project_open.is_some()
        || chrome.links.question.is_some()
        || chrome.quick.is_some()
        || chrome.commands.popup.as_ref().is_some_and(|p| {
            !matches!(p, crate::quick_commands::Popup::List(_))
        })
        || chrome.launch.is_some()
        || chrome.project_form.is_some()
}

#[test]
fn close_dialog_blocks_native_editors_until_cancelled() {
    let mut chrome = super::shell::Chrome::default();
    for remember in [false, true] {
        chrome.close_dialog = Some(remember);
        assert!(modal_blocks_editors(&chrome));
    }
    chrome.close_dialog = None;
    assert!(!modal_blocks_editors(&chrome));
    chrome.menu = Some((crate::shell::Popup::Status(crate::status_bar::Menu::Notices), 0., 0.));
    assert!(!modal_blocks_editors(&chrome));
    chrome.menu = None;
    chrome.confirm = Some(crate::confirm::ConfirmDialog {
        title: "test".into(),
        detail: None,
        cancel: "cancel".into(),
        actions: vec![],
        default_action: 0,
        copy: None,
    });
    assert!(modal_blocks_editors(&chrome));
    chrome.confirm = None;
    assert!(!modal_blocks_editors(&chrome));
}

impl Workbench {
    fn editor_appearance(&self) -> (usize, usize, u8, u8, bool) {
        let d = &self.project.preferences.display;
        (self.project.language, self.project.palette, d.editor_size, d.indent, d.hide_numbers)
    }

    pub(super) fn child_config(&self, w: &Window, line: usize) -> Option<(isize, NativeConfig)> {
        let Ok(RawWindowHandle::Win32(handle)) =
            HasWindowHandle::window_handle(w).map(|h| h.as_raw())
        else {
            return None;
        };
        let parent = handle.hwnd.get();
        // 父窗口由当前 GPUI 线程持有，保留现有窗口样式。
        unsafe {
            let owner = HWND(parent as *mut _);
            let flags = GetWindowLongW(owner, GWL_STYLE);
            SetWindowLongW(owner, GWL_STYLE, flags | WS_CLIPCHILDREN.0 as i32);
        }
        let config = NativeConfig {
            locale: ["ja-JP", "zh-CN", "en-US"][self.project.language].into(),
            recovery: false,
            ligatures: false,
            font_size: self.project.preferences.display.editor_size.clamp(9, 42) as f32,
            indent: self.project.preferences.display.indent,
            hide_numbers: self.project.preferences.display.hide_numbers,
            dark: self.project.palette < 2,
            line: line.max(1) as u64,
            colors: self.theme.editor,
        };
        Some((parent, config))
    }
}
