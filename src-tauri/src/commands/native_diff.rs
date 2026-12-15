//! A diff host owns one or two read-only native child windows. Its input is
//! already in memory; the path is a syntax hint and is never opened here.
#[cfg(all(windows, test))]
mod smoke;
use super::native_editor::Bounds;
use tauri::WebviewWindow;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Summary {
    count: usize,
    added: usize,
    removed: usize,
    lines: Vec<usize>,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_native_diff(
    window: WebviewWindow,
    view_id: String,
    path: String,
    original: String,
    modified: String,
    side_by_side: bool,
    hunk_staged: Option<bool>,
    ignore_trim: Option<bool>,
    config: serde_json::Value,
) -> Result<Summary, String> {
    #[cfg(windows)]
    {
        platform::open(
            window,
            view_id,
            path,
            original,
            modified,
            side_by_side,
            hunk_staged,
            ignore_trim,
            config,
        )
        .await
    }
    #[cfg(not(windows))]
    {
        let _ = (
            window,
            view_id,
            path,
            original,
            modified,
            side_by_side,
            hunk_staged,
            ignore_trim,
            config,
        );
        Err("Native diff requires Windows".into())
    }
}

#[tauri::command]
pub async fn update_native_diff(
    window: WebviewWindow,
    view_id: String,
    bounds: Option<Bounds>,
    config: Option<serde_json::Value>,
    index: Option<usize>,
    find_right: Option<bool>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        platform::update(window.label(), view_id, bounds, config, index, find_right)
    }
    #[cfg(not(windows))]
    {
        let _ = (window, view_id, bounds, config, index, find_right);
        Err("Native diff requires Windows".into())
    }
}

#[tauri::command]
pub async fn close_native_diff(window: WebviewWindow, view_id: String) {
    #[cfg(windows)]
    platform::close(window.label(), Some(&view_id));
    #[cfg(not(windows))]
    let _ = (window, view_id);
}

pub fn close_all(label: &str) {
    #[cfg(windows)]
    platform::close(label, None);
    #[cfg(not(windows))]
    let _ = label;
}

#[cfg(windows)]
mod platform {
    use super::{Bounds, Summary, WebviewWindow};
    use krosna_native_editor::native::{
        self, DiffPlan, DiffSide, EmbeddedAction as Action, EmbeddedEvent as Event, NativeConfig,
    };
    use parking_lot::Mutex;
    use std::{
        collections::HashMap,
        sync::{Arc, LazyLock},
        time::Duration,
    };
    use tauri::Emitter;
    use tokio::sync::oneshot;

    type Key = (String, String);
    type Outcome = Result<(), String>;
    static HOSTS: LazyLock<Mutex<HashMap<Key, Arc<Host>>>> = LazyLock::new(Default::default);

    #[cfg(test)]
    pub(super) fn current_index(label: &str, id: &str) -> Option<usize> {
        let host = HOSTS.lock().get(&(label.into(), id.into())).cloned()?;
        let index = host.state.lock().position.index;
        Some(index)
    }

    fn settings(value: serde_json::Value) -> Result<NativeConfig, String> {
        let mut cfg = crate::commands::native_editor::platform::config(value)?;
        cfg.recovery = false;
        cfg.line = 1;
        Ok(cfg)
    }

    #[derive(Default)]
    struct Position {
        count: usize,
        index: usize,
        visible: bool,
        pending: bool,
    }

    impl Position {
        // A jump needs the real viewport height. Defer even the first jump
        // until the child has processed a non-empty visible Bounds action.
        fn update(&mut self, visible: Option<bool>, index: Option<usize>) -> Option<usize> {
            if let Some(visible) = visible {
                self.visible = visible;
            }
            if let Some(index) = index {
                self.index = index.min(self.count.saturating_sub(1));
                self.pending = true;
            }
            (self.count > 0 && self.visible && std::mem::take(&mut self.pending))
                .then_some(self.index)
        }

        fn step(&mut self, forward: bool) -> Option<usize> {
            if !self.visible {
                return None;
            }
            let index = if forward {
                self.index.saturating_add(1)
            } else {
                self.index.saturating_sub(1)
            };
            self.update(None, Some(index))
        }
    }

    struct State {
        ready: Option<oneshot::Sender<Outcome>>,
        windows: Vec<Option<isize>>,
        position: Position,
        closed: bool,
    }

    impl State {
        fn ready(&mut self, side: usize, hwnd: isize) -> Outcome {
            self.windows[side] = Some(hwnd);
            if self.windows.iter().all(Option::is_some) {
                if let Some(ready) = self.ready.take() {
                    ready
                        .send(Ok(()))
                        .map_err(|_| "Native diff open cancelled")?;
                }
            }
            Ok(())
        }

        fn peer(&self, side: usize) -> Option<isize> {
            if !self.position.visible || self.closed || self.windows.len() != 2 {
                return None;
            }
            *self.windows.get(side ^ 1)?
        }

        fn cancel(&mut self, reason: Option<&str>) -> bool {
            if self.closed {
                return false;
            }
            self.closed = true;
            for hwnd in self.windows.iter_mut().filter_map(Option::take) {
                let _ = native::control(hwnd, Action::Discard);
            }
            if let Some(ready) = self.ready.take() {
                let _ = ready.send(Err(reason
                    .unwrap_or("Native diff closed during startup")
                    .to_owned()));
                return false;
            }
            true
        }

        fn jump(&self, index: usize) -> Outcome {
            for &hwnd in self.windows.iter().flatten() {
                native::control(hwnd, Action::DiffJump(index))?;
            }
            Ok(())
        }
        fn update(
            &mut self,
            bounds: Option<Bounds>,
            config: Option<NativeConfig>,
            index: Option<usize>,
        ) -> Outcome {
            if self.closed || self.ready.is_some() {
                return Err("Native diff is not ready".into());
            }
            let mut visible = None;
            for (side, hwnd) in self.windows.iter().enumerate() {
                let hwnd = hwnd.ok_or("Native diff is closed")?;
                if let Some(config) = config.as_ref() {
                    native::control(hwnd, Action::Configure(config.clone()))?;
                }
                if let Some(bounds) = &bounds {
                    let command = bounds.child_command(self.windows.len() == 2, side);
                    visible = Some(matches!(command, Action::Bounds { visible: true, .. }));
                    native::control(hwnd, command)?;
                }
            }
            if let Some(index) = self.position.update(visible, index) {
                self.jump(index)?;
            }
            Ok(())
        }
    }

    struct Host {
        parent: isize,
        ranges: std::sync::OnceLock<Vec<[usize; 4]>>,
        window: WebviewWindow,
        key: Key,
        state: Mutex<State>,
    }
    impl Host {
        fn notify(&self, field: &str, value: impl serde::Serialize) {
            let payload = serde_json::json!({"viewId": self.key.1, (field): value});
            if let Err(e) = self
                .window
                .emit_to(self.key.0.as_str(), "native-diff-status", payload)
            {
                log::debug!("Native diff event delivery failed: {e}");
            }
        }

        // Closing is idempotent, including cancellation during planning or
        // after only one of two children has reported its window handle.
        fn stop(&self, error: Option<String>) {
            let notify = {
                let mut state = self.state.lock();
                if state.closed {
                    return;
                }
                state.cancel(error.as_deref())
            };
            HOSTS.lock().remove(&self.key);
            if let Some(message) = error.filter(|_| notify) {
                self.notify("error", message);
            }
        }

        fn event(&self, side: usize, event: Event) -> Outcome {
            let mut state = self.state.lock();
            if state.closed {
                if let Event::Ready { hwnd } = event {
                    let _ = native::control(hwnd, Action::Discard);
                }
                return Ok(());
            }
            match event {
                Event::Ready { hwnd } => state.ready(side, hwnd)?,
                Event::DiffScroll(row) if row.is_finite() => {
                    if let Some(other) = state.peer(side) {
                        native::control(other, Action::DiffScroll(row))?;
                    }
                }
                Event::DiffAction {
                    index,
                    action,
                    x,
                    y,
                } if state.position.visible => {
                    drop(state);
                    if let Some(range) = self.ranges.get().and_then(|v| v.get(index)) {
                        use windows::Win32::{
                            Foundation::{HWND, POINT},
                            Graphics::Gdi::ScreenToClient,
                        };
                        let mut point = POINT { x, y };
                        if unsafe { ScreenToClient(HWND(self.parent as _), &mut point) }.as_bool() {
                            self.notify(
                                "hunk",
                                serde_json::json!({
                                    "range":range, "action":action, "x":point.x, "y":point.y
                                }),
                            );
                        }
                    }
                }
                Event::DiffStep(forward) => {
                    if let Some(index) = state.position.step(forward) {
                        state.jump(index)?;
                        drop(state);
                        self.notify("index", index);
                    }
                }
                Event::Shortcut(key @ ("close" | "nextTab" | "previousTab"))
                    if state.position.visible =>
                {
                    drop(state);
                    self.notify("shortcut", key);
                }
                // Recoverable user errors (e.g. invalid Go to Line input)
                // are already displayed in the native status area.
                Event::Error(error) if state.ready.is_some() => return Err(error),
                Event::DiffFailed(error) => return Err(error),
                _ => {}
            }
            Ok(())
        }

        fn start(
            self: &Arc<Self>,
            side: usize,
            data: DiffSide,
            parent: isize,
            path: String,
            config: NativeConfig,
        ) -> Outcome {
            let host = self.clone();
            std::thread::Builder::new()
                .name(format!("native-diff-{side}"))
                .spawn(move || {
                    if host.state.lock().closed {
                        return;
                    }
                    let listener = host.clone();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        native::run_diff(
                            path.into(),
                            config,
                            parent,
                            move |event| {
                                if let Err(error) = listener.event(side, event) {
                                    listener.stop(Some(error));
                                }
                            },
                            data,
                        )
                    }))
                    .unwrap_or_else(|_| Err("Native diff thread stopped unexpectedly".into()));
                    // A child can exit independently if its parent is destroyed
                    // or rendering fails. Do not leave an orphaned sibling.
                    host.state.lock().windows[side] = None;
                    host.stop(Some(
                        result.err().unwrap_or_else(|| "Native diff closed".into()),
                    ));
                })
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn open(
        window: WebviewWindow,
        id: String,
        path: String,
        original: String,
        modified: String,
        split: bool,
        hunk_staged: Option<bool>,
        ignore_trim: Option<bool>,
        config: serde_json::Value,
    ) -> Result<Summary, String> {
        if id.is_empty() {
            return Err("Missing diff view id".into());
        }
        let config = settings(config)?;
        let parent = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
        let key = (window.label().to_owned(), id);
        let (tx, rx) = oneshot::channel();
        let host = Arc::new(Host {
            parent,
            ranges: Default::default(),
            key: key.clone(),
            window,
            state: Mutex::new(State {
                ready: Some(tx),
                windows: vec![None; if split { 2 } else { 1 }],
                position: Position::default(),
                closed: false,
            }),
        });
        {
            let mut hosts = HOSTS.lock();
            if hosts.contains_key(&key) {
                return Err("Native diff already attached".into());
            }
            hosts.insert(key, host.clone());
        }
        // Also releases the reservation if the invocation future is dropped.
        struct Opening(Option<Arc<Host>>);
        impl Drop for Opening {
            fn drop(&mut self) {
                if let Some(host) = self.0.take() {
                    host.stop(None);
                }
            }
        }
        let mut guard = Opening(Some(host.clone()));
        let plan = crate::commands::run_background_task("native_diff", move || {
            DiffPlan::compare(original, modified, split, ignore_trim.unwrap_or(false))
        })
        .await?;
        {
            let mut state = host.state.lock();
            if state.closed {
                return Err("Native diff closed during startup".into());
            }
            if plan.sides.len() != state.windows.len() {
                return Err("Unexpected native diff layout".into());
            }
            state.position.count = plan.count;
            state.position.pending = true;
        }
        let lines = plan.ranges.iter().map(|r| r[2] + 1).collect();
        if hunk_staged.is_some() {
            let _ = host.ranges.set(plan.ranges);
        }
        for (side, mut data) in plan.sides.into_iter().enumerate() {
            data.actions = hunk_staged;
            host.start(side, data, parent, path.clone(), config.clone())?;
        }
        tokio::time::timeout(Duration::from_secs(20), rx)
            .await
            .map_err(|_| "Native diff startup timed out")?
            .map_err(|_| "Native diff startup interrupted")??;
        guard.0 = None;
        Ok(Summary {
            count: plan.count,
            added: plan.added,
            removed: plan.removed,
            lines,
        })
    }

    pub(super) fn update(
        label: &str,
        id: String,
        bounds: Option<Bounds>,
        config: Option<serde_json::Value>,
        index: Option<usize>,
        find_right: Option<bool>,
    ) -> Outcome {
        let host = HOSTS
            .lock()
            .get(&(label.to_owned(), id))
            .cloned()
            .ok_or("Native diff is closed")?;
        let config = config.map(settings).transpose()?;
        let result = {
            let mut state = host.state.lock();
            state.update(bounds, config, index).and_then(|()| {
                if let Some(right) = find_right.filter(|_| state.position.visible) {
                    let side = usize::from(right && state.windows.len() == 2);
                    if let Some(hwnd) = state.windows[side] {
                        native::control(hwnd, Action::DiffFind)?;
                    }
                }
                Ok(())
            })
        };
        if result.is_err() {
            host.stop(None);
        }
        result
    }

    pub(super) fn close(label: &str, id: Option<&str>) {
        let hosts: Vec<_> = HOSTS
            .lock()
            .iter()
            .filter(|((owner, view), _)| owner == label && id.is_none_or(|id| view == id))
            .map(|(_, host)| host.clone())
            .collect();
        for host in hosts {
            host.stop(None);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        #[test]
        fn split_clips_overlays_at_the_shared_edge() {
            let b: Bounds = serde_json::from_value(json!({
                "x":50, "y":80, "width":301, "height":200, "visible":true,
                "occlusions":[
                    {"x":140,"y":-3,"width":23,"height":10},
                    {"x":289,"y":191,"width":15,"height":26}
                ]
            }))
            .unwrap();
            let Action::Bounds {
                x,
                width,
                visible,
                occlusions,
                ..
            } = b.child_command(true, 0)
            else {
                unreachable!()
            };
            assert_eq!((x, width, visible), (50, 150, true));
            assert_eq!(occlusions.len(), 1);
            let r = occlusions[0];
            assert_eq!((r.x, r.y, r.width, r.height), (140, 0, 10, 7));
            let Action::Bounds {
                x,
                width,
                visible,
                occlusions,
                ..
            } = b.child_command(true, 1)
            else {
                unreachable!()
            };
            assert_eq!((x, width, visible), (200, 151, true));
            assert_eq!(occlusions.len(), 2);
            let first = occlusions[0];
            let last = occlusions[1];
            assert_eq!((first.x, first.width), (0, 13));
            assert_eq!((last.x, last.width, last.height), (139, 12, 9));
            assert!(matches!(
                b.child_command(false, 0),
                Action::Bounds {
                    x: 50,
                    width: 301,
                    visible: true,
                    ..
                }
            ));
        }

        #[test]
        fn split_covers_every_physical_pixel_once() {
            for width in [3, 4, 800, 801, 1920, 2561] {
                let bounds: Bounds = serde_json::from_value(json!({
                    "x":37,"y":0,"width":width,"height":120,"visible":true
                }))
                .unwrap();
                let edges = |side| match bounds.child_command(true, side) {
                    Action::Bounds {
                        x,
                        width,
                        visible: true,
                        ..
                    } => (x, x + width),
                    _ => unreachable!(),
                };
                let (start, left_end) = edges(0);
                let (right_start, end) = edges(1);
                assert_eq!(left_end, right_start);
                assert_eq!((start, end), (37, 37 + width));
            }
        }

        #[test]
        fn zero_and_tiny_widths_hide_both_children() {
            for width in [-1, 0, 1, 2] {
                let bounds: Bounds = serde_json::from_value(json!({
                    "x":0,"y":0,"width":width,"height":120,"visible":true
                }))
                .unwrap();
                for side in 0..2 {
                    assert!(matches!(
                        bounds.child_command(true, side),
                        Action::Bounds { visible: false, .. }
                    ));
                }
            }
        }

        #[test]
        fn jumps_wait_for_visible_height_and_do_not_reset_user_scroll() {
            let mut pos = Position {
                count: 3,
                pending: true,
                ..Default::default()
            };
            assert_eq!(pos.update(Some(false), None), None);
            assert_eq!(pos.update(Some(true), None), Some(0));
            assert_eq!(pos.update(Some(true), None), None);
            assert_eq!(pos.step(false), Some(0));
            assert_eq!(pos.step(true), Some(1));
            assert_eq!(pos.update(Some(false), Some(999)), None);
            assert_eq!(pos.step(false), None);
            assert_eq!(pos.update(Some(true), None), Some(2));
            assert_eq!(pos.step(true), Some(2));
            assert_eq!(pos.step(false), Some(1));
            assert_eq!(pos.update(Some(false), None), None);
            assert_eq!(pos.update(Some(true), None), None);
            let mut empty = Position::default();
            assert_eq!(empty.update(Some(true), Some(0)), None);
            assert_eq!(empty.step(true), None);
        }

        #[test]
        fn both_children_must_be_ready_and_scroll_targets_only_the_visible_peer() {
            let (tx, mut rx) = oneshot::channel();
            let mut state = State {
                windows: vec![None, None],
                position: Position::default(),
                ready: Some(tx),
                closed: false,
            };
            state.ready(1, 23).unwrap();
            assert!(matches!(
                rx.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ));
            state.ready(0, 11).unwrap();
            assert_eq!(rx.try_recv().unwrap(), Ok(()));
            assert_eq!(state.peer(0), None);
            state.position.visible = true;
            assert_eq!(state.peer(0), Some(23));
            assert_eq!(state.peer(1), Some(11));
            state.windows.pop();
            assert_eq!(state.peer(0), None);
        }

        #[test]
        fn cancelled_open_rejects_waiter_exactly_once() {
            let (tx, mut rx) = oneshot::channel();
            let mut state = State {
                windows: vec![None, None],
                position: Position::default(),
                ready: Some(tx),
                closed: false,
            };
            assert!(!state.cancel(Some("cancelled")));
            assert!(!state.cancel(None));
            assert_eq!(rx.try_recv().unwrap(), Err("cancelled".into()));
            assert!(state.update(None, None, Some(0)).is_err());
        }
    }
}
