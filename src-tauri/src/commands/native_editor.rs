//! In-process native code views. Each canonical file in a workbench owns one
//! document thread, even when multiple React hosts mount or remount the file.
use tauri::WebviewWindow;

#[derive(Clone, Default, Debug, serde::Deserialize)]
pub struct Bounds {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    visible: bool,
    #[cfg(windows)]
    #[serde(default)]
    occlusions: Vec<krosna_native_editor::native::Occlusion>,
}

#[tauri::command]
pub async fn attach_native_editor(
    window: WebviewWindow,
    view_id: String,
    project_path: String,
    path: String,
    config: serde_json::Value,
    bounds: Bounds,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::attach(
            window,
            view_id,
            project_path,
            path,
            platform::config(config)?,
            bounds,
        )
        .await
    }
    #[cfg(not(windows))]
    {
        let _ = (window, view_id, project_path, path, config, bounds);
        Err("Native editing requires Windows".into())
    }
}

#[tauri::command]
pub async fn update_native_editor(
    window: WebviewWindow,
    view_id: String,
    bounds: Option<Bounds>,
    config: Option<serde_json::Value>,
    line: Option<u32>,
    column: Option<u32>,
    focus: Option<bool>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::update(
            window.label(),
            view_id,
            bounds,
            config.map(platform::config).transpose()?,
            line.map(|n| (n, column.unwrap_or(1))),
            focus.unwrap_or(false),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (window, view_id, bounds, config, line, column, focus);
        Err("Native editing requires Windows".into())
    }
}

#[tauri::command]
pub async fn detach_native_editor(window: WebviewWindow, view_id: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::detach(window.label(), view_id)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, view_id);
        Ok(())
    }
}

#[tauri::command]
pub async fn native_editor_action(
    window: WebviewWindow,
    project_path: String,
    path: String,
    action: String,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::action(window.label(), project_path, path, &action).await
    }
    #[cfg(not(windows))]
    {
        let _ = (window, project_path, path, action);
        Err("Native editing requires Windows".into())
    }
}

pub(crate) fn dirty_file(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        platform::dirty_file(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

pub fn has_dirty_native_editors(window_label: &str) -> bool {
    #[cfg(windows)]
    {
        platform::dirty(window_label)
    }
    #[cfg(not(windows))]
    {
        let _ = window_label;
        false
    }
}

/// Call before destroying the parent, from an asynchronous shutdown task.
/// The main thread must keep pumping messages for the child HWNDs.
pub async fn close_native_editors(window_label: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::close_all(window_label).await
    }
    #[cfg(not(windows))]
    {
        let _ = window_label;
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) mod platform {
    use super::Bounds;
    use crate::commands::git::line_blame;
    use krosna_native_editor::native::{
        self, EmbeddedAction as Command, EmbeddedEvent as Event, NativeConfig,
    };
    use parking_lot::Mutex;
    use sha2::{Digest, Sha256};
    use std::{
        collections::{HashMap, HashSet},
        path::{Path, PathBuf},
        sync::{Arc, LazyLock},
        time::Duration,
    };
    use tauri::{Emitter, WebviewWindow};
    use tokio::sync::{oneshot, watch};
    use windows::{
        core::HSTRING,
        Win32::{
            Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE},
            System::Threading::{CreateMutexW, OpenMutexW, MUTEX_MODIFY_STATE},
        },
    };

    fn key(path: &Path) -> HSTRING {
        let digest = Sha256::digest(path.to_string_lossy().to_lowercase().as_bytes());
        HSTRING::from(format!("Local\\Krosna.Editor.{digest:x}"))
    }

    // The document thread retains the lease across view remounts.
    pub(crate) struct Lease(HANDLE);
    impl Drop for Lease {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    pub(crate) fn acquire(path: &Path) -> Result<Lease, String> {
        let name = key(path);
        unsafe {
            let handle = CreateMutexW(None, false, &name).map_err(|e| e.to_string())?;
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let lease = Lease(handle);
            if exists {
                return Err(
                    "This file is already being edited. Close the other editor before saving."
                        .into(),
                );
            }
            Ok(lease)
        }
    }

    pub(crate) fn active(path: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        unsafe {
            OpenMutexW(MUTEX_MODIFY_STATE, false, &key(&path))
                .map(Lease)
                .is_ok()
        }
    }

    pub(crate) fn config(value: serde_json::Value) -> Result<NativeConfig, String> {
        let mut config: NativeConfig =
            serde_json::from_value(value).map_err(|e| format!("Invalid editor settings: {e}"))?;
        config.font_size = config.font_size.clamp(9., 48.);
        config.line = config.line.max(1);
        Ok(config)
    }

    impl Bounds {
        fn shown(&self) -> bool {
            self.visible && self.width > 0 && self.height > 0 && self.occlusions.len() <= 128
        }
        fn command(&self) -> Command {
            self.child_command(false, 0)
        }
        // Occlusions are relative to the entire host. Each native child
        // needs its own clipped, local coordinates in physical pixels.
        pub(crate) fn child_command(&self, split: bool, side: usize) -> Command {
            let (offset, width) = if !split {
                (0, self.width)
            } else {
                let half = self.width.max(0) / 2;
                if side == 0 {
                    (0, half)
                } else {
                    // The right child draws the connector from its first pixel.
                    (half, self.width.max(0) - half)
                }
            };
            let visible = self.shown() && (!split || self.width >= 3);
            let mut occlusions = Vec::new();
            if visible {
                for rect in &self.occlusions {
                    let local = rect.x.saturating_sub(offset);
                    let x = local.max(0);
                    let y = rect.y.max(0);
                    let right = local.saturating_add(rect.width).min(width);
                    let bottom = rect.y.saturating_add(rect.height).min(self.height);
                    if right > x && bottom > y {
                        occlusions.push(native::Occlusion {
                            x,
                            y,
                            width: right - x,
                            height: bottom - y,
                        });
                    }
                }
            }
            Command::Bounds {
                x: self.x.saturating_add(offset),
                y: self.y,
                width: width.max(1),
                height: self.height.max(1),
                visible,
                occlusions,
            }
        }
    }

    #[derive(Clone)]
    struct View {
        bounds: Bounds,
        config: NativeConfig,
        line: Option<(u32, u32)>,
    }
    #[derive(Default)]
    struct Views {
        hosts: HashMap<String, View>,
        active: Option<String>,
    }
    impl Views {
        fn update(
            &mut self,
            id: String,
            bounds: Option<Bounds>,
            config: Option<NativeConfig>,
            line: Option<(u32, u32)>,
            focus: bool,
        ) -> Vec<Command> {
            let switched = self.active.as_ref() != Some(&id);
            let configure = config.is_some();
            let Some(view) = self.hosts.get_mut(&id) else {
                return vec![];
            };
            let was_visible = view.bounds.shown();
            let moving = bounds.is_some();
            if let Some(bounds) = bounds {
                view.bounds = bounds;
            }
            if let Some(config) = config {
                view.config = config;
            }
            if line.is_some() {
                view.line = line;
            }
            if !view.bounds.shown() {
                if switched {
                    return vec![];
                }
                return self.fallback();
            }
            // A hidden sibling or passive resize must never steal another
            // pane's selection. Explicit focus and becoming visible can switch.
            if switched && was_visible && !focus && self.active.is_some() {
                return vec![];
            }
            self.active = Some(id);
            let mut commands = Vec::new();
            if switched || configure {
                commands.push(Command::Configure(view.config.clone()));
            }
            if switched || moving {
                commands.push(view.bounds.command());
            }
            if let Some((n, column)) = view.line.take() {
                commands.push(if column > 1 {
                    Command::RevealAt(n.max(1), column)
                } else {
                    Command::Reveal(n.max(1))
                });
            }
            if focus {
                commands.push(Command::Focus);
            }
            commands
        }
        fn fallback(&mut self) -> Vec<Command> {
            self.active = None;
            let next = self
                .hosts
                .iter()
                .find(|(_, view)| view.bounds.shown())
                .map(|(id, _)| id.clone());
            if let Some(id) = next {
                self.update(id, None, None, None, false)
            } else {
                vec![Bounds::default().command()]
            }
        }
        fn remove(&mut self, id: &str) -> Vec<Command> {
            self.hosts.remove(id);
            if self.active.as_deref() == Some(id) {
                self.fallback()
            } else {
                vec![]
            }
        }
    }

    type Address = (String, String); // original project and file strings supplied by the web host
    type Key = (String, PathBuf); // window label and validated canonical file
    type Outcome = Result<(), String>;
    #[derive(Default)]
    struct Registry {
        editors: HashMap<Key, Arc<Editor>>,
        resolving: HashSet<(String, String)>,
    }
    static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);

    #[derive(Clone, Copy, Default, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        dirty: bool,
        line: u64,
        column: u64,
        crlf: bool,
        tab_size: usize,
        insert_spaces: bool,
        cursor_count: usize,
        read_only: bool,
    }
    #[derive(Clone, serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Notice<'a> {
        project_path: &'a str,
        path: &'a str,
        kind: &'static str,
        #[serde(flatten)]
        status: Status,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        repo_root: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        repo_path: Option<&'a str>,
    }
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Request {
        Save,
        Reload,
        Close,
        Discard,
        Expire,
        Focus,
    }
    impl Request {
        fn closing(self) -> bool {
            matches!(self, Self::Close | Self::Discard | Self::Expire)
        }
        fn command(self) -> Command {
            match self {
                Self::Save => Command::Save,
                Self::Reload => Command::Reload,
                Self::Close => Command::Close,
                Self::Discard => Command::Discard,
                Self::Expire => Command::CloseIfClean,
                Self::Focus => Command::Focus,
            }
        }
    }
    #[derive(Default)]
    struct State {
        aliases: HashSet<Address>,
        views: Views,
        hwnd: Option<isize>,
        status: Option<Status>,
        pending: Option<(Request, oneshot::Sender<Outcome>)>,
        mount_version: u64,
        blame_line: Option<u64>,
        blame_first: Option<u64>,
        blame_until: Option<std::time::Instant>,
        blame_block: Option<line_blame::Block>,
        patch_cache: std::collections::VecDeque<(line_blame::PatchKey, Vec<String>)>,
        blame_generation: u64,
        blame_target: Option<(String, String, String)>,
    }
    impl State {
        fn publish_blame(&mut self) {
            let Some(line) = self.blame_line else { return };
            let result = self
                .blame_block
                .as_ref()
                .and_then(|block| block.lookup(line));
            let info = result.map(|(info, root, path)| {
                self.blame_target = Some((info.hash.clone(), root, path));
                info
            });
            if let Err(error) = self.send(vec![Command::Blame { line, info }]) {
                log::debug!("Native editor attribution skipped: {error}");
            }
        }

        fn begin_blame(&mut self, force: bool) -> Option<(u64, u64)> {
            let line = self
                .status
                .filter(|status| {
                    !status.dirty
                        && !status.read_only
                        && status.cursor_count == 1
                        && self.views.active.is_some()
                        && self.hwnd.is_some()
                })
                .map(|status| status.line);
            if !force && line == self.blame_line {
                return None;
            }
            let previous = self.blame_line;
            self.blame_line = line;
            let had_target = self.blame_target.take().is_some();
            let first = line.map(line_blame::block_start);
            if !force && first.is_some() && first == self.blame_first {
                match self.blame_until {
                    None => return None, // In flight. Completion uses the latest caret.
                    Some(until) if until > std::time::Instant::now() => {
                        self.publish_blame();
                        return None;
                    }
                    _ => {}
                }
            }
            if had_target {
                if let Some(line) = previous {
                    let _ = self.send(vec![Command::Blame { line, info: None }]);
                }
            }
            self.blame_generation += 1;
            self.blame_first = first;
            self.blame_block = None;
            self.blame_until = None;
            Some((line?, self.blame_generation))
        }

        // A dirty editor can outlive its last host. If a background save or
        // undo later makes it clean, give remounts another grace period.
        fn set_status(&mut self, status: Status) -> Option<u64> {
            let previously_dirty = self.status.replace(status).is_some_and(|old| old.dirty);
            if previously_dirty && !status.dirty && self.views.hosts.is_empty() {
                self.mount_version += 1;
                return Some(self.mount_version);
            }
            None
        }
        fn send(&self, commands: Vec<Command>) -> Outcome {
            if let Some(hwnd) = self.hwnd {
                for command in commands {
                    native::control(hwnd, command)?
                }
            }
            Ok(())
        }
        fn resolve(&mut self, accept: impl FnOnce(Request) -> bool, result: Outcome) {
            if self.pending.as_ref().is_some_and(|(req, _)| accept(*req)) {
                if let Some((_, reply)) = self.pending.take() {
                    let _ = reply.send(result);
                }
            }
        }
    }

    #[derive(Clone, Debug)]
    enum Phase {
        Opening,
        Ready,
        Closing,
        Closed(Outcome),
    }
    struct Editor {
        window: WebviewWindow,
        key: Key,
        state: Mutex<State>,
        phase: watch::Sender<Phase>,
        // The renderer acknowledges one save/reload/close at a time. Never
        // hold a synchronous lock while waiting for its message pump.
        gate: tokio::sync::Mutex<()>,
    }
    impl Editor {
        fn new(window: WebviewWindow, key: Key) -> Self {
            Self {
                window,
                key,
                state: Mutex::default(),
                phase: watch::channel(Phase::Opening).0,
                gate: tokio::sync::Mutex::new(()),
            }
        }
        fn notify(&self, kind: &'static str, message: Option<&str>) {
            let (status, aliases, target) = {
                let s = self.state.lock();
                (
                    s.status.unwrap_or(Status {
                        line: 1,
                        column: 1,
                        ..Default::default()
                    }),
                    s.aliases.clone(),
                    s.blame_target
                        .as_ref()
                        .filter(|(hash, _, _)| {
                            kind == "openCommit" && message == Some(hash.as_str())
                        })
                        .cloned(),
                )
            };
            for (project_path, path) in &aliases {
                if let Err(e) = self.window.emit_to(
                    self.key.0.as_str(),
                    "native-editor-status",
                    Notice {
                        project_path,
                        path,
                        kind,
                        status,
                        message,
                        repo_root: target.as_ref().map(|(_, root, _)| root.as_str()),
                        repo_path: target.as_ref().map(|(_, _, path)| path.as_str()),
                    },
                ) {
                    log::warn!("Native editor event delivery failed: {e}");
                }
            }
        }
        fn request_patch(self: &Arc<Self>, line: u64, hash: String) {
            static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
            let (key, generation) = {
                let s = self.state.lock();
                if s.blame_line != Some(line) {
                    return;
                }
                let Some(key) = s
                    .blame_block
                    .as_ref()
                    .and_then(|block| block.patch_key(line, &hash))
                else {
                    return;
                };
                if let Some((_, rows)) = s.patch_cache.iter().find(|(cached, _)| cached == &key) {
                    let _ = s.send(vec![Command::BlamePatch {
                        line,
                        hash,
                        rows: rows.clone(),
                    }]);
                    return;
                }
                (key, s.blame_generation)
            };
            let weak = Arc::downgrade(self);
            tauri::async_runtime::spawn(async move {
                let Ok(_slot) = SLOTS.acquire().await else {
                    return;
                };
                let Some(editor) = weak.upgrade() else { return };
                {
                    let s = editor.state.lock();
                    if s.blame_generation != generation || s.blame_line != Some(line) {
                        return;
                    }
                }
                let task = key.clone();
                let rows = tauri::async_runtime::spawn_blocking(move || line_blame::patch(&task))
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let mut s = editor.state.lock();
                if s.blame_generation != generation || s.views.active.is_none() {
                    return;
                }
                // Immutable commit + path + original line survive working tree edits.
                s.patch_cache.push_front((key, rows.clone()));
                s.patch_cache.truncate(16);
                if s.blame_line == Some(line) {
                    let _ = s.send(vec![Command::BlamePatch { line, hash, rows }]);
                }
            });
        }

        // Start as soon as a document becomes visible. Only the latest block
        // for a visible, clean document can publish to its native child.
        fn refresh_blame(self: &Arc<Self>, force: bool) {
            static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
            let (line, generation) = {
                let mut s = self.state.lock();
                let Some(request) = s.begin_blame(force) else {
                    return;
                };
                request
            };
            let weak = Arc::downgrade(self);
            tauri::async_runtime::spawn(async move {
                let Some(editor) = weak.upgrade() else { return };
                if editor.state.lock().blame_generation != generation {
                    return;
                }
                let Ok(_slot) = SLOTS.acquire().await else {
                    return;
                };
                if editor.state.lock().blame_generation != generation {
                    return;
                }
                let path = editor.key.1.clone();
                let result =
                    tauri::async_runtime::spawn_blocking(move || line_blame::load(&path, line))
                        .await;
                let mut s = editor.state.lock();
                if s.blame_generation != generation || s.views.active.is_none() {
                    return;
                }
                s.blame_block = result.unwrap_or_default();
                // Retry failures quickly. Expire positive results too, in case a
                // commit changed HEAD without changing the editor's document.
                let ttl = if s.blame_block.is_some() { 60 } else { 3 };
                s.blame_until = Some(std::time::Instant::now() + Duration::from_secs(ttl));
                s.publish_blame();
            });
        }
        fn expire_later(self: &Arc<Self>, version: u64) {
            let editor = Arc::clone(self);
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Err(e) = editor.request(Request::Expire, Some(version)).await {
                    log::debug!("Native editor retained after unmount: {e}");
                }
            });
        }
        fn event(self: &Arc<Self>, event: Event) {
            match event {
                Event::Ready { hwnd } => {
                    let mut s = self.state.lock();
                    s.hwnd = Some(hwnd);
                    if let Some(active) = s.views.active.clone() {
                        let commands = s.views.update(active, None, None, None, false);
                        if let Some(view) =
                            s.views.active.as_ref().and_then(|id| s.views.hosts.get(id))
                        {
                            let _ = s.send(vec![
                                Command::Configure(view.config.clone()),
                                view.bounds.command(),
                            ]);
                        }
                        let _ = s.send(commands);
                    }
                }
                Event::Status {
                    dirty,
                    line,
                    column,
                    crlf,
                    tab_size,
                    insert_spaces,
                    cursor_count,
                    read_only,
                } => {
                    let expire = self.state.lock().set_status(Status {
                        dirty,
                        line,
                        column,
                        crlf,
                        tab_size,
                        insert_spaces,
                        cursor_count,
                        read_only,
                    });
                    if let Some(version) = expire {
                        self.expire_later(version);
                    }
                    self.refresh_blame(false);
                    self.notify("status", None);
                    self.phase.send_if_modified(|p| {
                        if matches!(p, Phase::Opening) {
                            *p = Phase::Ready;
                            true
                        } else {
                            false
                        }
                    });
                }
                Event::OpenCommit(hash) => self.notify("openCommit", Some(&hash)),
                Event::DiffAction { .. }
                | Event::DiffScroll(_)
                | Event::DiffStep(_)
                | Event::DiffFailed(_) => {}
                Event::BlamePatch { line, hash } => self.request_patch(line, hash),
                Event::Saved => {
                    self.refresh_blame(true);
                    self.notify("saved", None);
                    self.state.lock().resolve(|r| r == Request::Save, Ok(()));
                }
                Event::SaveFailed => {
                    self.notify("saveFailed", None);
                    self.state.lock().resolve(
                        |r| r == Request::Save,
                        Err("Native editor save failed".into()),
                    );
                }
                Event::Reloaded => {
                    self.refresh_blame(true);
                    self.notify("status", None);
                    self.state.lock().resolve(|r| r == Request::Reload, Ok(()));
                }
                Event::ReloadFailed => self.state.lock().resolve(
                    |r| r == Request::Reload,
                    Err("Native editor reload failed".into()),
                ),
                Event::Navigate(payload) => self.notify("navigate", Some(&payload)),
                Event::Focused => self.notify("focused", None),
                Event::Shortcut(shortcut) => self.notify("shortcut", Some(shortcut)),
                Event::Error(error) => {
                    self.notify("error", Some(&error));
                    self.cancel_close(error);
                }
                Event::CloseCancelled => self.cancel_close("Close cancelled".into()),
                // The outer thread releases the file lease before acknowledging
                // close so an immediate reopen cannot observe a stale writer.
                Event::Closed => {}
            }
        }
        fn cancel_close(&self, message: String) {
            let mut state = self.state.lock();
            if state.pending.as_ref().is_some_and(|(r, _)| r.closing()) {
                self.phase.send_replace(Phase::Ready);
                state.resolve(Request::closing, Err(message));
            }
        }
        fn finish(&self, result: Outcome) {
            REGISTRY.lock().editors.remove(&self.key);
            if let Err(message) = &result {
                self.notify("error", Some(message))
            }
            self.notify("closed", None);
            self.phase.send_replace(Phase::Closed(result.clone()));
            let mut state = self.state.lock();
            state.blame_generation += 1;
            state.hwnd = None;
            state.resolve(Request::closing, result);
            state.resolve(
                |_| true,
                Err("Native editor closed before completing the operation".into()),
            );
        }
        fn start(self: &Arc<Self>, config: NativeConfig, parent: isize) -> Outcome {
            let owner = Arc::clone(self);
            std::thread::Builder::new()
                .name("native-editor".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let path = owner.key.1.clone();
                        let _lease = acquire(&path)?;
                        let events = Arc::clone(&owner);
                        native::run_embedded(path, config, parent, move |event| events.event(event))
                    }))
                    .unwrap_or_else(|_| Err("Native editor thread stopped unexpectedly".into()));
                    owner.finish(result);
                })
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        async fn stable(&self) -> Result<bool, String> {
            let mut rx = self.phase.subscribe();
            let phase = rx
                .wait_for(|p| !matches!(p, Phase::Opening | Phase::Closing))
                .await
                .map_err(|e| e.to_string())?
                .clone();
            match phase {
                Phase::Ready => Ok(true),
                Phase::Closed(r) => r.map(|_| false),
                _ => unreachable!(),
            }
        }
        async fn request(&self, req: Request, version: Option<u64>) -> Outcome {
            let _guard = self.gate.lock().await;
            if !self.stable().await? {
                return if req.closing() {
                    Ok(())
                } else {
                    Err("Native editor is closed".into())
                };
            }
            let (tx, rx) = oneshot::channel();
            {
                let mut s = self.state.lock();
                if let Some(version) = version {
                    if version != s.mount_version
                        || !s.views.hosts.is_empty()
                        || !matches!(s.status, Some(Status { dirty: false, .. }))
                    {
                        return Ok(());
                    }
                }
                let hwnd = s.hwnd.ok_or("Native editor not ready")?;
                native::control(hwnd, req.command())?;
                if req == Request::Focus {
                    return Ok(());
                }
                if req.closing() {
                    self.phase.send_replace(Phase::Closing);
                }
                s.pending = Some((req, tx));
            }
            rx.await
                .map_err(|_| "Native editor command interrupted".to_string())?
        }
    }

    fn lookup(registry: &Registry, label: &str, id: &str) -> Option<Arc<Editor>> {
        registry
            .editors
            .iter()
            .find(|((owner, _), editor)| {
                owner == label && editor.state.lock().views.hosts.contains_key(id)
            })
            .map(|(_, editor)| Arc::clone(editor))
    }

    async fn resolve(project: String, path: String) -> Result<PathBuf, String> {
        crate::commands::run_background_task("native_editor_path", move || {
            crate::commands::file_tree::resolve_canonical_project_file(&project, &path)
        })
        .await
    }

    pub(super) async fn attach(
        window: WebviewWindow,
        id: String,
        project: String,
        path: String,
        config: NativeConfig,
        bounds: Bounds,
    ) -> Outcome {
        if id.is_empty() {
            return Err("Missing view id".into());
        }
        let label = window.label().to_owned();
        let reservation = (label.clone(), id.clone());
        let parent = crate::workspace_surface::parent(&window)?;
        {
            let mut registry = REGISTRY.lock();
            if lookup(&registry, &label, &id).is_some()
                || !registry.resolving.insert(reservation.clone())
            {
                return Err("Native view is already attached".into());
            }
        }
        let target = match resolve(project.clone(), path.clone()).await {
            Ok(path) => path,
            Err(e) => {
                REGISTRY.lock().resolving.remove(&reservation);
                return Err(e);
            }
        };
        let key = (label.clone(), target);
        let (editor, created) = loop {
            let (editor, created, closing) = {
                let mut registry = REGISTRY.lock();
                if !registry.resolving.contains(&reservation) {
                    return Err("Native view detached during startup".into());
                }
                let created = !registry.editors.contains_key(&key);
                let editor = Arc::clone(
                    registry
                        .editors
                        .entry(key.clone())
                        .or_insert_with(|| Arc::new(Editor::new(window.clone(), key.clone()))),
                );
                let closing = {
                    let mut state = editor.state.lock();
                    let closing = matches!(*editor.phase.borrow(), Phase::Closing);
                    if !closing {
                        state.aliases.insert((project.clone(), path.clone()));
                        state.mount_version += 1;
                        state.views.hosts.insert(
                            id.clone(),
                            View {
                                bounds: Bounds::default(),
                                config: config.clone(),
                                line: None,
                            },
                        );
                        registry.resolving.remove(&reservation);
                    }
                    closing
                };
                (editor, created, closing)
            };
            if !closing {
                break (editor, created);
            }
            // A grace-period expiry can race a new mount. Reuse the session
            // if close was cancelled, otherwise wait for its lease to release.
            if let Err(e) = editor.stable().await {
                REGISTRY.lock().resolving.remove(&reservation);
                return Err(e);
            }
        };
        if created {
            if let Err(e) = editor.start(config, parent) {
                editor.finish(Err(e.clone()));
                return Err(e);
            }
        }
        if !editor.stable().await? {
            return Err("Native editor closed during startup".into());
        }
        {
            let mut state = editor.state.lock();
            if !state.views.hosts.contains_key(&id) {
                return Err("Native view detached during startup".into());
            }
            let commands = state.views.update(id, Some(bounds), None, None, false);
            state.send(commands)?;
        }
        editor.refresh_blame(false);
        if !created {
            editor.notify("status", None)
        }
        Ok(())
    }

    pub(super) fn update(
        label: &str,
        id: String,
        bounds: Option<Bounds>,
        config: Option<NativeConfig>,
        line: Option<(u32, u32)>,
        focus: bool,
    ) -> Outcome {
        let Some(editor) = lookup(&REGISTRY.lock(), label, &id) else {
            return Ok(());
        };
        let mut state = editor.state.lock();
        let commands = state.views.update(id, bounds, config, line, focus);
        state.send(commands)?;
        drop(state);
        editor.refresh_blame(false);
        Ok(())
    }

    pub(super) fn detach(label: &str, id: String) -> Outcome {
        let editor = {
            let mut registry = REGISTRY.lock();
            registry.resolving.remove(&(label.to_owned(), id.clone()));
            lookup(&registry, label, &id)
        };
        let Some(editor) = editor else { return Ok(()) };
        let (version, hidden) = {
            let mut state = editor.state.lock();
            let commands = state.views.remove(&id);
            let result = state.send(commands);
            if !state.views.hosts.is_empty() {
                return result;
            }
            state.mount_version += 1;
            (state.mount_version, result)
        };
        editor.refresh_blame(false);
        editor.expire_later(version);
        hidden
    }

    pub(super) async fn action(label: &str, project: String, path: String, name: &str) -> Outcome {
        let req = match name {
            "save" => Request::Save,
            "reload" => Request::Reload,
            "close" => Request::Close,
            "discard" => Request::Discard,
            "focus" => Request::Focus,
            _ => return Err("Unsupported native editor action".into()),
        };
        // Do not require the original file to still exist. A deletion must
        // not make it impossible to close or discard a live document.
        let address = (project, path);
        let existing = REGISTRY
            .lock()
            .editors
            .iter()
            .find(|((owner, _), editor)| {
                owner == label && editor.state.lock().aliases.contains(&address)
            })
            .map(|(_, e)| Arc::clone(e));
        let editor = if existing.is_some() {
            existing
        } else {
            match resolve(address.0, address.1).await {
                Ok(target) => REGISTRY
                    .lock()
                    .editors
                    .get(&(label.to_owned(), target))
                    .cloned(),
                Err(_) if req.closing() => None,
                Err(e) => return Err(e),
            }
        };
        match editor {
            Some(editor) => editor.request(req, None).await,
            None if req.closing() => Ok(()),
            None => Err("Native editor is not open".into()),
        }
    }

    pub(super) fn dirty_file(path: &Path) -> bool {
        let Ok(target) = path.canonicalize() else {
            return true;
        };
        let registry = REGISTRY.lock();
        let same = |p: &Path| p == target || key(p) == key(&target);
        let mut local = false;
        for ((_, p), editor) in &registry.editors {
            if same(p) {
                local = true;
                if editor.state.lock().status.is_none_or(|s| s.dirty) {
                    return true;
                }
            }
        }
        drop(registry);
        !local && active(&target)
    }

    pub(super) fn dirty(label: &str) -> bool {
        let registry = REGISTRY.lock();
        registry.resolving.iter().any(|(owner, _)| owner == label)
            || registry.editors.iter().any(|((owner, _), e)| {
                owner == label && e.state.lock().status.is_none_or(|s| s.dirty)
            })
    }

    pub(super) async fn close_all(label: &str) -> Outcome {
        let editors: Vec<_> = REGISTRY
            .lock()
            .editors
            .iter()
            .filter(|((owner, _), _)| owner == label)
            .map(|(_, e)| Arc::clone(e))
            .collect();
        for editor in editors {
            editor.request(Request::Close, None).await?;
        }
        if dirty(label) {
            return Err("Native editor is still opening or has unsaved changes".into());
        }
        Ok(())
    }

    #[test]
    fn attribution_ignores_column_moves_and_invalidates_stale_lines() {
        let mut state = State {
            hwnd: Some(1),
            status: Some(Status {
                line: 9,
                cursor_count: 1,
                ..Status::default()
            }),
            ..State::default()
        };
        assert_eq!(state.begin_blame(false), None);
        state.views.active = Some("editor".into());
        assert_eq!(state.begin_blame(false), Some((9, 1)));
        state.status.as_mut().unwrap().column = 22;
        assert_eq!(state.begin_blame(false), None);
        state.status.as_mut().unwrap().line = 10;
        assert_eq!(state.begin_blame(false), None);
        assert_eq!(state.blame_line, Some(10));
        assert_eq!(state.blame_generation, 1);
        state.status.as_mut().unwrap().line = 1025;
        assert_eq!(state.begin_blame(false), Some((1025, 2)));
        state.status.as_mut().unwrap().line = 10;
        state.status.as_mut().unwrap().dirty = true;
        assert_eq!(state.begin_blame(false), None);
        assert_eq!(state.blame_generation, 3);
        state.status.as_mut().unwrap().dirty = false;
        assert_eq!(state.begin_blame(false), Some((10, 4)));
        assert_eq!(state.begin_blame(true), Some((10, 5)));
        state.views.active = None;
        assert_eq!(state.begin_blame(false), None);
        assert_eq!(state.blame_generation, 6);
    }

    #[test]
    fn clips_inside_child_and_hides_excessive_or_zero_sized_regions() {
        let rect = native::Occlusion {
            x: -10,
            y: 10,
            width: 50,
            height: 80,
        };
        let mut bounds = Bounds {
            width: 40,
            height: 70,
            visible: true,
            occlusions: vec![rect],
            ..Default::default()
        };
        let Command::Bounds {
            occlusions,
            visible,
            ..
        } = bounds.command()
        else {
            panic!()
        };
        assert!(visible);
        assert_eq!(occlusions.len(), 1);
        let rect = occlusions[0];
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (0, 10, 40, 60));
        bounds.occlusions = vec![rect; 129];
        assert!(matches!(
            bounds.command(),
            Command::Bounds { visible: false, .. }
        ));
        bounds.occlusions.clear();
        bounds.width = 0;
        assert!(matches!(
            bounds.command(),
            Command::Bounds { visible: false, .. }
        ));
    }

    #[test]
    fn sibling_views_respect_visibility_focus_and_detach() {
        let mut views = Views::default();
        let visible = Bounds {
            x: 10,
            y: 15,
            width: 600,
            height: 400,
            visible: true,
            ..Default::default()
        };
        for id in ["main", "aux"] {
            views.hosts.insert(
                id.to_owned(),
                View {
                    config: NativeConfig {
                        locale: "en".into(),
                        recovery: false,
                        ligatures: false,
                        indent: 0,
                        hide_numbers: false,
                        font_size: 13.,
                        line: 1,
                        colors: [0; 12],
                        dark: false,
                    },
                    bounds: Bounds::default(),
                    line: None,
                },
            );
        }
        let activate = views.update("main".into(), Some(visible.clone()), None, None, false);
        assert!(activate
            .iter()
            .any(|c| matches!(c, Command::Bounds { visible: true, .. })));
        assert!(views
            .update(
                "aux".into(),
                Some(Bounds::default()),
                None,
                Some((12, 1)),
                true
            )
            .is_empty());
        assert_eq!(views.active.as_deref(), Some("main"));
        let switched = views.update("aux".into(), Some(visible.clone()), None, None, false);
        assert!(switched.iter().any(|c| matches!(c, Command::Reveal(12))));
        assert!(views
            .update("main".into(), Some(visible.clone()), None, None, false)
            .is_empty());
        assert_eq!(views.active.as_deref(), Some("aux"));
        views.update("main".into(), None, None, None, true);
        assert_eq!(views.active.as_deref(), Some("main"));
        views.remove("main");
        assert_eq!(views.active.as_deref(), Some("aux"));
        let hidden = views.remove("aux");
        assert!(matches!(
            hidden.as_slice(),
            [Command::Bounds { visible: false, .. }]
        ));
    }

    #[test]
    fn detached_document_rearms_expiry_only_when_becoming_clean() {
        let mut state = State::default();
        assert_eq!(state.set_status(Status::default()), None);
        assert_eq!(
            state.set_status(Status {
                dirty: true,
                ..Default::default()
            }),
            None
        );
        assert_eq!(state.set_status(Status::default()), Some(1));
        assert_eq!(state.set_status(Status::default()), None);
    }

    #[test]
    fn acknowledgements_only_resolve_matching_actions() {
        let mut state = State::default();
        let (tx, mut rx) = oneshot::channel();
        state.pending = Some((Request::Save, tx));
        state.resolve(Request::closing, Ok(()));
        assert!(rx.try_recv().is_err());
        state.resolve(|r| r == Request::Save, Err("locked".into()));
        assert_eq!(rx.try_recv().unwrap(), Err("locked".into()));
        assert!(state.pending.is_none());
    }

    #[test]
    fn oversized_source_routes_to_native_without_loading_text() {
        use crate::commands::file_tree::inspect_project_file_blocking;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.ts");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(300 * 1024 * 1024).unwrap();
        let project = dir.path().to_string_lossy().into_owned();
        let inspect = || {
            inspect_project_file_blocking(project.clone(), path.to_string_lossy().into_owned())
                .unwrap()
        };
        let status = inspect();
        assert!(status.native_editor_required && status.read_only && !status.native_editor_active);
        let lease = acquire(&path.canonicalize().unwrap()).unwrap();
        assert!(inspect().native_editor_active);
        drop(lease);
        file.set_len(16 * 1024 * 1024).unwrap();
        let status = inspect();
        assert!(!status.native_editor_required && !status.native_editor_active);
    }

    #[test]
    fn lease_prevents_duplicate_writers_and_releases() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.ts");
        std::fs::write(&path, "text").unwrap();
        let path = path.canonicalize().unwrap();
        let lease = acquire(&path).unwrap();
        assert!(active(&path));
        assert!(acquire(&path).is_err());
        drop(lease);
        assert!(!active(&path));
    }
}
