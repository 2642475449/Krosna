pub(super) mod core {
    use crate::path_utils::{display_path, normalize_input_path};
    use serde::Serialize;
    use std::{
        cmp::Ordering,
        fs,
        path::{Path, PathBuf},
    };
    include!("../../shared/commands/file_tree/core.rs");
    #[cfg(test)]
    pub(super) fn import(
        root: &Path,
        source: &Path,
        dir: &Path,
    ) -> Result<Option<PathBuf>, String> {
        let target = resolve_create_parent_path(root, &display_path(dir))?;
        Ok(
            copy_entries_into_directory(&[source.to_owned()], &target, None)?
                .into_iter()
                .next()
                .map(PathBuf::from),
        )
    }
    pub(super) fn import_external(
        sources: &[PathBuf],
        dir: &str,
        single_target_name: Option<&str>,
    ) -> Result<(PathBuf, Vec<PathBuf>), String> {
        let target = normalize_input_path(dir.trim());
        if !target.exists() {
            return Err("目标文件夹不存在".to_string());
        }
        if !target.is_dir() {
            return Err("目标路径不是文件夹".to_string());
        }
        let copied = copy_entries_into_directory(sources, &target, single_target_name)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        Ok((target, copied))
    }
}

use super::Workbench;
use gpui::{AppContext, Context, Window};
use std::path::{Path, PathBuf};

fn apply_entry(
    root: &Path,
    key: &str,
    target: &Path,
    value: String,
    clip: Option<(PathBuf, bool)>,
) -> Result<Option<PathBuf>, String> {
    use self::core::*;
    let root = root.display().to_string();
    let path = target.display().to_string();
    let dest = match key {
        "createFile" => create_project_file_blocking(root, path, value)?,
        "createFolder" => create_project_directory_blocking(root, path, value)?,
        "rename" => rename_project_entry_blocking(root, path, value)?,
        "delete" => {
            delete_project_entry_blocking(root, path)?;
            return Ok(None);
        }
        "paste" => {
            let Some((source, cut)) = clip else {
                return Ok(None);
            };
            let op = if cut {
                move_project_entries_blocking
            } else {
                copy_project_entries_blocking
            };
            return Ok(op(root, vec![source.display().to_string()], path)?
                .into_iter()
                .next()
                .map(PathBuf::from));
        }
        _ => return Ok(None),
    };
    Ok(Some(dest.into()))
}

impl Workbench {
    pub(super) fn entry_action(
        &mut self,
        key: &'static str,
        path: PathBuf,
        folder: bool,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.file_busy {
            return;
        }
        let dir = if folder {
            path.clone()
        } else {
            path.parent().unwrap_or(&self.project.root).to_owned()
        };
        let paths = self.chrome.files.targets(&path);
        if matches!(key, "rename" | "delete") && self.block_dirty(&paths) {
            return;
        }
        match key {
            "cut" | "copy" => self.chrome.file_clip = Some((paths, key == "cut")),
            "paste" => self.mutate_entry(key, dir, String::new(), cx),
            "delete" => {
                let label = self.t("delete");
                let cancel = self.t("cancel");
                let detail = if paths.len() > 1 {
                    self.t("resourceDeleteConfirmMultiple")
                        .replace("{{count}}", &paths.len().to_string())
                } else {
                    self.t("resourceDeleteConfirm")
                        .replace("{{name}}", &path.display().to_string())
                };
                let epoch = self.epoch;
                self.show_confirm(
                    label.clone(),
                    Some(detail),
                    cancel,
                    label,
                    crate::confirm::ConfirmTone::Danger,
                    move |this, _, cx| {
                        if this.epoch == epoch {
                            this.batch_entries(paths, None, true, cx)
                        }
                    },
                    cx,
                );
            }
            "rename" => self.entry_form(key, path, cx),
            _ => self.entry_form(key, dir, cx),
        }
    }
    pub(super) fn mutate_entry(
        &mut self,
        key: &'static str,
        path: PathBuf,
        value: String,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.file_busy {
            return;
        }
        if key == "paste" {
            if let Some((paths, cut)) = self.chrome.file_clip.clone() {
                self.batch_entries(paths, Some(path), cut, cx);
            }
            return;
        }
        if key == "rename" && self.block_dirty(std::slice::from_ref(&path)) {
            return;
        }
        let root = self.project.root.clone();
        self.run_entries(
            move || {
                let result = apply_entry(&root, key, &path, value, None);
                vec![(path, result, key == "rename")]
            },
            cx,
        )
    }
    fn block_dirty(&mut self, paths: &[PathBuf]) -> bool {
        if self
            .editors
            .open
            .iter()
            .any(|(p, e)| e.dirty && paths.iter().any(|a| p.starts_with(a)))
        {
            self.chrome.files.error = self.labels["diffTools"]["dirty"]
                .as_str()
                .map(str::to_owned);
            return true;
        }
        false
    }
    fn batch_entries(
        &mut self,
        paths: Vec<PathBuf>,
        dest: Option<PathBuf>,
        cut: bool,
        cx: &mut Context<Self>,
    ) {
        if cut && self.block_dirty(&paths) {
            return;
        }
        let root = self.project.root.clone();
        self.run_entries(
            move || {
                let mut results = vec![];
                for path in paths {
                    let result = match &dest {
                        Some(dir) => apply_entry(
                            &root,
                            "paste",
                            dir,
                            String::new(),
                            Some((path.clone(), cut)),
                        ),
                        None => apply_entry(&root, "delete", &path, String::new(), None),
                    };
                    let failed = result.is_err();
                    results.push((path, result, cut));
                    if failed {
                        break;
                    }
                }
                results
            },
            cx,
        )
    }
    fn run_entries(
        &mut self,
        work: impl FnOnce() -> Vec<(PathBuf, Result<Option<PathBuf>, String>, bool)> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.file_busy {
            return;
        }
        self.chrome.file_busy = true;
        let epoch = self.epoch;
        let task = cx.background_spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let results = task.await;
            let _ = this.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return;
                }
                this.chrome.file_busy = false;
                this.chrome.files.selected.clear();
                let mut dir = this.project.dir.clone();
                for (path, result, remove) in results {
                    let dest = match result {
                        Ok(v) => v,
                        Err(e) => {
                            this.chrome.files.error = Some(e);
                            break;
                        }
                    };
                    let old = remove.then_some(path);
                    if let Some(ref old) = old {
                        let remap = |p: &Path| match p.strip_prefix(&old) {
                            Ok(tail) => dest.as_ref().map(|d| {
                                if tail.as_os_str().is_empty() {
                                    d.clone()
                                } else {
                                    d.join(tail)
                                }
                            }),
                            Err(_) => Some(p.to_owned()),
                        };
                        let mut close = Vec::new();
                        for pane in &mut this.project.model.panes {
                            for (i, tab) in pane.tabs.iter_mut().enumerate().rev() {
                                if let Some(p) = &tab.path {
                                    if let Some(new) = remap(p) {
                                        tab.path = Some(new)
                                    } else {
                                        close.push((pane.id, i))
                                    }
                                }
                            }
                        }
                        for (id, i) in close {
                            this.project.model.close(id, i)
                        }
                        this.chrome.expanded = this
                            .chrome
                            .expanded
                            .iter()
                            .filter_map(|p| remap(p))
                            .collect();
                        this.chrome.file_clip = None;
                    }
                    dir = dest
                        .as_deref()
                        .or(old.as_deref())
                        .and_then(Path::parent)
                        .unwrap_or(&this.project.root)
                        .to_owned();
                    if let Some(p) = &dest {
                        this.chrome.files.selected.insert(p.clone());
                    }
                    this.chrome.reveal = dest;
                }
                this.project.dir = dir;
                this.refresh_project_files(cx);
                this.refresh_chrome(cx);
                this.changed(cx);
            });
        })
        .detach();
    }
}

#[cfg(windows)]
#[test]
#[ignore = "需要 Windows 桌面和可用的回收站"]
fn recycle_nested_folder() -> Result<(), String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = crate::path_utils::normalize_path_buf(tmp.path().to_owned());
    let folder = root.join("回收测试 Walküre");
    let child = folder.join("子目录");
    std::fs::create_dir_all(&child).map_err(|e| e.to_string())?;
    std::fs::write(child.join("test.txt"), "test").map_err(|e| e.to_string())?;
    apply_entry(&root, "delete", &folder, String::new(), None)?;
    assert!(!folder.exists());
    assert!(root.is_dir());
    Ok(())
}

#[test]
fn shared_file_operations() -> Result<(), String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = crate::path_utils::normalize_path_buf(tmp.path().to_owned());
    let run = |k: &str, p: &Path, v: &str| apply_entry(&root, k, p, v.into(), None);
    run("createFolder", &root, "folder")?;
    run("createFile", &root, "one")?;
    run("rename", &root.join("one"), "two")?;
    for (name, cut) in [("two", false), ("three", true)] {
        if cut {
            run("rename", &root.join("two"), "three")?;
        }
        apply_entry(
            &root,
            "paste",
            &root.join("folder"),
            String::new(),
            Some((root.join(name), cut)),
        )?;
        assert!(root.join("folder").join(name).is_file());
        assert_eq!(root.join(name).exists(), !cut);
    }
    assert!(run("createFile", &root, "folder").is_err());
    let outside = tempfile::tempdir().map_err(|e| e.to_string())?;
    assert!(run("createFile", outside.path(), "denied").is_err());
    assert!(!outside.path().join("denied").exists());
    assert!(run("rename", &root, "bad").is_err());
    assert!(run("createFile", &root, "../bad").is_err());
    Ok(())
}

use std::collections::BTreeSet;
#[derive(Clone, Debug)]
pub(super) struct DragPreview {
    pub path: PathBuf,
    pub is_dir: bool,
    pub count: usize,
    pub x: f32,
    pub y: f32,
    pub copy: bool,
    pub target_terminal: bool,
}

pub(super) const TREE_ROW_HEIGHT: f32 = 24.;
const TREE_ROW_CHROME_BASE: f32 = 52.;
const TREE_ROW_INDENT: f32 = 16.;
pub(super) const TREE_SPILLOVER_RIGHT_PAD: f32 = 10.;
const TREE_SPILLOVER_MAX_WIDTH: f32 = 560.;
const TREE_SPILLOVER_EDGE_MARGIN: f32 = 12.;
const TREE_TRUNCATION_EPSILON: f32 = 1.;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TreeHover {
    pub index: usize,
    pub path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HoverSpilloverLayout {
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compute_hover_spillover_layout(
    row_x: f32,
    row_width: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    scroll_y: f32,
    row_index: usize,
    depth: usize,
    label_width: f32,
    trailing_width: f32,
    window_width: f32,
) -> Option<HoverSpilloverLayout> {
    if row_width <= 0. || viewport_bottom <= viewport_top {
        return None;
    }
    let row_y = viewport_top + scroll_y + row_index as f32 * TREE_ROW_HEIGHT;
    if row_y < viewport_top - 0.5 || row_y + TREE_ROW_HEIGHT > viewport_bottom + 0.5 {
        return None;
    }
    let chrome_width = TREE_ROW_CHROME_BASE + depth as f32 * TREE_ROW_INDENT + trailing_width;
    let available = row_width - chrome_width;
    if label_width <= available + TREE_TRUNCATION_EPSILON {
        return None;
    }
    let max_width = (window_width - row_x - TREE_SPILLOVER_EDGE_MARGIN).min(TREE_SPILLOVER_MAX_WIDTH);
    if max_width <= row_width + 2. {
        return None;
    }
    let desired = chrome_width
        + (TREE_SPILLOVER_RIGHT_PAD - 6.)
        + label_width.ceil()
        + 2.;
    Some(HoverSpilloverLayout {
        x: row_x,
        y: row_y,
        width: desired.max(row_width).min(max_width),
    })
}

#[derive(Default)]
pub(super) struct Selection {
    pub selected: BTreeSet<PathBuf>,
    anchor: Option<PathBuf>,
    pub error: Option<String>,
    pub target: Option<PathBuf>,
    pub drag_preview: Option<DragPreview>,
    pub hovered: Option<TreeHover>,
    gesture: Option<Gesture>,
    pub marquee: Option<(f32, f32, f32, f32)>,
    pub suppress: bool,
    pub focused: bool,
    pub loading: std::collections::HashMap<PathBuf, std::sync::Arc<()>>,
    pub(super) pending: Option<TreePreview>,
    pub(super) waiting: std::collections::HashMap<usize, (gpui::Task<()>, bool)>,
    pub watch: Option<notify::RecommendedWatcher>,
    watched: BTreeSet<PathBuf>,
}

fn resolve_drop_target(
    rows: &[(PathBuf, bool)],
    root: &Path,
    dragged: &[PathBuf],
    row_index: Option<usize>,
    copy: bool,
) -> Option<PathBuf> {
    if dragged.is_empty() {
        return None;
    }
    let dir = match row_index.and_then(|i| rows.get(i)) {
        Some((path, true)) => path.as_path(),
        Some((path, false)) => path.parent().unwrap_or(root),
        None => root,
    };
    let has_valid = dragged
        .iter()
        .any(|p| !dir.starts_with(p) && (copy || p.parent() != Some(dir)));
    has_valid.then(|| dir.to_owned())
}

fn filter_drop_sources(dragged: &[PathBuf], dir: &Path, copy: bool) -> Vec<PathBuf> {
    dragged
        .iter()
        .filter(|p| !dir.starts_with(p) && (copy || p.parent() != Some(dir)))
        .cloned()
        .collect()
}
mod preview;
pub(super) use preview::TreePreview;
struct Gesture {
    start: (f32, f32),
    origin: Option<PathBuf>,
    base: BTreeSet<PathBuf>,
    moved: bool,
}
impl Selection {
    fn targets(&self, path: &Path) -> Vec<PathBuf> {
        if !self.selected.contains(path) {
            return vec![path.to_owned()];
        }
        self.selected
            .iter()
            .filter(|p| !p.ancestors().skip(1).any(|a| self.selected.contains(a)))
            .cloned()
            .collect()
    }
    pub fn single(&mut self, path: PathBuf) {
        self.selected.clear();
        self.anchor = Some(path.clone());
        self.selected.insert(path);
    }
    fn select(&mut self, rows: &[(PathBuf, bool)], i: usize, ctrl: bool, shift: bool) {
        let path = rows[i].0.clone();
        if shift {
            let a = rows
                .iter()
                .position(|r| Some(&r.0) == self.anchor.as_ref())
                .unwrap_or(i);
            if !ctrl {
                self.selected.clear()
            }
            self.selected
                .extend(rows[a.min(i)..=a.max(i)].iter().map(|r| r.0.clone()));
        } else if ctrl {
            self.anchor = Some(path.clone());
            if !self.selected.remove(&path) {
                self.selected.insert(path);
            }
        } else if !self.selected.contains(&path) {
            self.single(path)
        }
    }
}
impl Workbench {
    pub(super) fn tree_hover(
        &mut self,
        over: bool,
        index: usize,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        if over {
            let next = Some(TreeHover {
                index,
                path: path.to_owned(),
            });
            if self.chrome.files.hovered != next {
                self.chrome.files.hovered = next;
                cx.notify();
            }
        } else if self
            .chrome
            .files
            .hovered
            .as_ref()
            .is_some_and(|h| h.index == index && h.path == path)
        {
            self.chrome.files.hovered = None;
            cx.notify();
        }
    }
    pub(super) fn clear_stale_tree_hover(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.chrome.files.hovered.is_none() {
            return;
        }
        let inside = self
            .chrome
            .tree_scroll
            .0
            .borrow()
            .base_handle
            .bounds()
            .contains(&position);
        if !inside {
            self.chrome.files.hovered = None;
            cx.notify();
        }
    }
    pub(super) fn cancel_tree_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let f = &mut self.chrome.files;
        let had = f.gesture.take().is_some()
            | f.target.take().is_some()
            | f.drag_preview.take().is_some()
            | f.marquee.take().is_some();
        if had {
            f.suppress = false;
            cx.notify();
        }
        had
    }
    pub(super) fn tree_down(
        &mut self,
        i: Option<usize>,
        e: &gpui::MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let f = &mut self.chrome.files;
        f.focused = true;
        self.tools.commit_focus = false;
        f.error = None;
        f.suppress = false;
        f.gesture = None;
        f.target = None;
        f.drag_preview = None;
        f.marquee = None;
        let m = e.modifiers;
        let origin = if let Some(i) = i.filter(|_| !m.alt) {
            if i >= self.rows.len() {
                return;
            }
            f.select(&self.rows, i, m.control, m.shift);
            f.suppress = m.control || m.shift;
            Some(self.rows[i].0.clone())
        } else {
            f.suppress = true;
            if !(m.control || m.shift) {
                f.selected.clear()
            }
            None
        };
        f.gesture = Some(Gesture {
            start: (e.position.x.into(), e.position.y.into()),
            origin,
            base: f.selected.clone(),
            moved: false,
        });
        cx.notify()
    }
    pub(super) fn tree_move(&mut self, e: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        let f = &mut self.chrome.files;
        let Some(g) = &mut f.gesture else { return };
        if !e.dragging() {
            f.gesture = None;
            f.marquee = None;
            f.target = None;
            f.drag_preview = None;
            cx.notify();
            return;
        }
        let (x, y) = (f32::from(e.position.x), f32::from(e.position.y));
        let (sx, sy) = g.start;
        if !g.moved && (x - sx).abs() + (y - sy).abs() < 5. {
            return;
        }
        g.moved = true;
        f.suppress = true;
        f.hovered = None;
        let h = &self.chrome.tree_scroll.0.borrow().base_handle;
        let b = h.bounds();
        let top = f32::from(b.origin.y);
        let bottom = top + f32::from(b.size.height);
        let offset = f32::from(h.offset().y);
        let row = |v: f32| ((v - top - offset) / 24.).floor().max(0.) as usize;
        if let Some(origin) = g.origin.clone() {
            let copy = e.modifiers.control;
            let dragged = f.targets(&origin);
            let is_dir = self.rows.iter().find(|r| r.0 == origin).is_some_and(|r| r.1);
            let target = if b.contains(&e.position) {
                let raw = ((y - top - offset) / 24.).floor();
                let row_index = (raw >= 0.)
                    .then_some(raw as usize)
                    .filter(|&i| i < self.rows.len());
                resolve_drop_target(&self.rows, &self.project.root, &dragged, row_index, copy)
            } else {
                None
            };
            let target_terminal = if target.is_none() {
                let m = &self.project.model;
                let docks = &self.chrome.docks;
                let registry = self.terminals.get(&self.project.root);
                m.panes
                    .iter()
                    .filter_map(|p| p.tab().session)
                    .chain(docks.open[1].then_some(docks.session[1]).flatten())
                    .chain(docks.open[0].then_some(docks.active_aux_session()).flatten())
                    .any(|id| {
                        registry
                            .and_then(|r| r.get(&id))
                            .is_some_and(|term| term.read(cx).contains(e.position))
                    })
            } else {
                false
            };
            let f = &mut self.chrome.files;
            f.target = target;
            f.drag_preview = Some(DragPreview {
                path: origin,
                is_dir,
                count: dragged.len(),
                x,
                y,
                copy,
                target_terminal,
            });
        } else {
            f.drag_preview = None;
            let y = y.clamp(top, bottom);
            let x = x.clamp(b.origin.x.into(), (b.origin.x + b.size.width).into());
            f.marquee = Some((sx.min(x), sy.min(y), (sx - x).abs(), (sy - y).abs()));
            f.selected = g.base.clone();
            f.selected.extend(
                self.rows
                    .iter()
                    .take(row(sy.max(y)) + 1)
                    .skip(row(sy.min(y)))
                    .map(|r| r.0.clone()),
            );
        }
        cx.notify()
    }
    pub(super) fn tree_up(
        &mut self,
        e: &gpui::MouseUpEvent,
        w: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let f = &mut self.chrome.files;
        let Some(g) = f.gesture.take() else { return };
        f.marquee = None;
        f.drag_preview = None;
        if g.moved && f.target.is_none() {
            if let Some(path) = g.origin.as_ref() {
                let paths = f.targets(path);
                let m = &self.project.model;
                let docks = &self.chrome.docks;
                let visible = m
                    .panes
                    .iter()
                    .filter_map(|p| p.tab().session)
                    .chain(docks.open[1].then_some(docks.session[1]).flatten())
                    .chain(docks.open[0].then_some(docks.active_aux_session()).flatten());
                for id in visible {
                    if let Some(term)=self.terminals.get(&self.project.root).and_then(|registry|registry.get(&id)){
                        if term.read(cx).contains(e.position){
                            f.focused=false;
                            term.update(cx,|t,cx|t.insert_files(&paths,w,cx));
                            cx.notify();
                            return
                        }
                    }
                }
            }
        }
        if let (Some(path), Some(_)) = (g.origin, f.target.take()) {
            let (inside, row_index) = {
                let state = self.chrome.tree_scroll.0.borrow();
                let b = state.base_handle.bounds();
                let top = f32::from(b.origin.y);
                let offset = f32::from(state.base_handle.offset().y);
                let raw = ((f32::from(e.position.y) - top - offset) / 24.).floor();
                let idx = (raw >= 0.)
                    .then_some(raw as usize)
                    .filter(|&i| i < self.rows.len());
                (b.contains(&e.position), idx)
            };
            if g.moved && inside {
                let copy = e.modifiers.control;
                let dragged = self.chrome.files.targets(&path);
                if let Some(dir) =
                    resolve_drop_target(&self.rows, &self.project.root, &dragged, row_index, copy)
                {
                    let paths = filter_drop_sources(&dragged, &dir, copy);
                    if !paths.is_empty() {
                        self.batch_entries(paths, Some(dir), !copy, cx)
                    }
                }
            }
        }
        cx.notify()
    }
}

#[derive(Default)]
struct FileBatch {
    paths: BTreeSet<PathBuf>,
    rescan: bool,
}

impl FileBatch {
    fn record(&mut self, path: PathBuf) {
        if !self.rescan {
            self.paths.insert(path);
            if self.paths.len() > 256 {
                self.paths.clear();
                self.rescan = true;
            }
        }
    }

    fn affects(&self, path: &Path) -> bool {
        self.rescan || path.ancestors().any(|p| self.paths.contains(p))
    }
}

#[test]
fn watcher_coalesces_paths_and_rescans_after_overflow() {
    let mut batch = FileBatch::default();
    for _ in 0..500 {
        batch.record("dir".into());
    }
    assert!(batch.affects(Path::new("dir/file")));
    assert!(!batch.affects(Path::new("other")));
    for i in 0..256 {
        batch.record(i.to_string().into());
    }
    assert!(batch.affects(Path::new("other")));
    assert!(batch.paths.is_empty());
    let taken = std::mem::take(&mut batch);
    assert!(taken.rescan && !batch.rescan);
}

impl Workbench {
    fn refresh_watched_files(&mut self, changed: FileBatch, cx: &mut Context<Self>) {
        let mut dir = self.project.dir.clone();
        while !dir.is_dir() && dir != self.project.root && dir.pop() {}
        self.navigate(dir, cx);
        let paths: BTreeSet<_> = self.project.model.panes.iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|t| t.path.clone())
            .filter(|p| changed.affects(p))
            .collect();
        for path in paths {
            if let Some(ed) = self.editors.open.get_mut(&path) {
                ed.refresh();
            }
            self.editors.mirrors.retain(|_, v| v.path != path);
            self.load_file(path, cx)
        }
        if self.diff.as_ref().is_some_and(|d| changed.affects(&d.root.join(&d.change.path))) {
            self.reload_diff(cx);
        }
    }

    pub(super) fn watch_files(&mut self, cx: &mut Context<Self>) {
        use notify::{RecursiveMode, Watcher};
        let root = self.project.root.clone();
        let mut dirs = self.chrome.expanded.clone();
        dirs.insert(root.clone());
        for tab in self.project.model.panes.iter().flat_map(|p| &p.tabs) {
            if let Some(p) = tab.path.as_deref().and_then(Path::parent) {
                dirs.insert(p.to_owned());
            }
        }
        if let Some(p) = self
            .diff
            .as_ref()
            .and_then(|d| d.root.join(&d.change.path).parent().map(Path::to_owned))
        {
            dirs.insert(p);
        }
        let files = &mut self.chrome.files;
        if files.watched == dirs {
            return;
        }
        if files.watch.is_none() {
            // 通道只负责唤醒，事件先合并到共享批次，忙碌时不丢弃。
            let (tx, rx) = async_channel::bounded(1);
            let pending = std::sync::Arc::new(std::sync::Mutex::new(FileBatch::default()));
            let incoming = pending.clone();
            let epoch = self.epoch;
            let watcher =
                notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                    let mut batch = incoming.lock().unwrap_or_else(|e| e.into_inner());
                    match event {
                        Ok(e) if e.need_rescan() => batch.rescan = true,
                        Err(_) => batch.rescan = true,
                        Ok(e) if !matches!(e.kind, notify::EventKind::Access(_)) => {
                            for p in e.paths {
                                if !p.components().any(|c| c.as_os_str() == ".git") {
                                    batch.record(crate::path_utils::normalize_path_buf(p));
                                }
                            }
                        }
                        _ => return,
                    }
                    if batch.rescan || !batch.paths.is_empty() {
                        let _ = tx.try_send(());
                    }
                });
            match watcher {
                Ok(w) => files.watch = Some(w),
                Err(e) => {
                    files.error = Some(e.to_string());
                    return;
                }
            }
            cx.spawn(async move |this, cx| {
                let mut retry = false;
                while retry || rx.recv().await.is_ok() {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(240))
                        .await;
                    let Ok(again) = this.update(cx, |this, cx| {
                        if this.epoch != epoch {
                            return false;
                        }
                        if this.chrome.file_busy {
                            return true;
                        }
                        let changed = {
                            let mut batch = pending.lock().unwrap_or_else(|e| e.into_inner());
                            let _ = rx.try_recv();
                            std::mem::take(&mut *batch)
                        };
                        if changed.rescan || !changed.paths.is_empty() {
                            this.refresh_watched_files(changed, cx);
                        }
                        if this.tools.git_busy {
                            return true;
                        }
                        this.refresh_chrome(cx);
                        false
                    }) else {
                        break;
                    };
                    retry = again;
                }
            })
            .detach();
        }
        if let Some(w) = files.watch.as_mut() {
            for p in files.watched.difference(&dirs) {
                let _ = w.unwatch(p);
            }
            let mut failed = Vec::new();
            for p in dirs.difference(&files.watched) {
                if super::model::inside(&root, p).is_ok_and(|safe| safe == *p) {
                    if let Err(e) = w.watch(p, RecursiveMode::NonRecursive) {
                        files.error = Some(e.to_string());
                        failed.push(p.clone());
                    }
                }
            }
            for p in failed {
                dirs.remove(&p);
            }
            files.watched = dirs;
        }
    }
}

impl Workbench {
    pub(crate) fn copy_confirm_label(&self, key: &str) -> String {
        self.labels["fileCopyConfirm"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }

    pub(super) fn external_drop(
        &mut self,
        paths: &gpui::ExternalPaths,
        dir: PathBuf,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if paths.0.is_empty() || self.chrome.file_busy {
            return;
        }
        let sources: Vec<PathBuf> = paths.0.iter().cloned().collect();
        let epoch = self.epoch;
        let task = cx.background_spawn(async move {
            let kind = crate::confirm::CopyKind::detect(&sources);
            (sources, kind)
        });
        cx.spawn(async move |this, cx| {
            let (sources, kind) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || this.chrome.confirm.is_some() || this.chrome.file_busy {
                    return;
                }
                match kind {
                    Ok(kind) => this.prepare_external_copy(sources, dir, kind, cx),
                    Err(error) => this.toast(
                        crate::ui::Toast::Error,
                        format!("{}: {error}", this.copy_confirm_label("sourceError")),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    fn prepare_external_copy(
        &mut self,
        sources: Vec<PathBuf>,
        dir: PathBuf,
        kind: crate::confirm::CopyKind,
        cx: &mut Context<Self>,
    ) {
        use crate::confirm::CopyKind;
        let is_single = kind != CopyKind::Multiple;
        let first_name = if is_single {
            crate::confirm::base_name(&sources[0])
        } else {
            String::new()
        };
        let title = match kind {
            CopyKind::File => self.copy_confirm_label("modalTitleSingle"),
            CopyKind::Folder => self.copy_confirm_label("modalTitleFolder"),
            CopyKind::Multiple => self.copy_confirm_label("modalTitleMultiple")
                .replace("{{count}}", &sources.len().to_string()),
        };
        let dest_text = crate::path_utils::display_path(&dir);
        let theme = self.theme;
        let name_input = cx.new(|cx| {
            let mut input = crate::input::Input::new(theme, &first_name, cx);
            input.select_prefix(kind.selection_end(&first_name));
            input.height = Some(crate::ui::tokens::CONTROL_H);
            input.font_size = crate::ui::tokens::TEXT_BODY;
            input
        });
        let dest_input = cx.new(|cx| {
            let mut input = crate::input::Input::new(theme, &dest_text, cx);
            input.height = Some(crate::ui::tokens::CONTROL_H);
            input.font_size = crate::ui::tokens::TEXT_BODY;
            input
        });
        for field in [&name_input, &dest_input] {
            let mut revision = field.read(cx).revision();
            let watched_name = name_input.clone();
            cx.observe(field, move |this, field, cx| {
                let current = field.read(cx).revision();
                if revision == current {
                    return;
                }
                revision = current;
                let still_open = this
                    .chrome
                    .confirm
                    .as_ref()
                    .and_then(|d| d.copy.as_ref())
                    .is_some_and(|c| c.name_input == watched_name);
                if still_open {
                    this.sync_copy_confirm_validation(cx);
                }
            })
            .detach();
        }
        let has_blank_name = is_single && first_name.trim().is_empty();
        let has_invalid_name =
            is_single && !has_blank_name && crate::confirm::is_invalid_entry_name(&first_name);
        let dest_inside_project = crate::confirm::is_path_inside_root(&self.project.root, &dest_text);
        let copy = crate::confirm::CopyConfirm {
            title,
            source_paths: sources,
            name_input,
            dest_input,
            open_after_copy: is_single,
            dest_inside_project,
            kind,
            has_blank_name,
            has_invalid_name,
            dest_blank: dest_text.trim().is_empty(),
            conflict_names: Vec::new(),
            submitting: false,
            error: None,
        };
        let cancel = self.t("cancel");
        let confirm = self.copy_confirm_label("copyAction");
        self.show_copy_confirm(copy, cancel, confirm, cx);
    }

    pub(crate) fn submit_copy_confirm(&mut self, cx: &mut Context<Self>) {
        self.sync_copy_confirm_validation(cx);
        let Some(copy) = self
            .chrome
            .confirm
            .as_ref()
            .and_then(|dialog| dialog.copy.as_ref())
        else {
            return;
        };
        if copy.submitting {
            return;
        }
        let source_paths = copy.source_paths.clone();
        let name_input = copy.name_input.clone();
        let dest_input = copy.dest_input.clone();
        let open_after_copy = copy.open_after_copy && copy.dest_inside_project;
        let kind = copy.kind;
        let name_text = name_input.read(cx).text();
        let dest_text = dest_input.read(cx).text();
        let conflict_names = copy.conflict_names.clone();
        let is_single = source_paths.len() == 1;
        match crate::confirm::evaluate_copy_validation(
            is_single,
            &name_text,
            &dest_text,
            &conflict_names,
        ) {
            crate::confirm::CopyValidation::BlankDest => {
                self.toast(
                    crate::ui::Toast::Warning,
                    self.copy_confirm_label("destinationRequired"),
                    cx,
                );
                return;
            }
            crate::confirm::CopyValidation::BlankName => {
                self.toast(
                    crate::ui::Toast::Warning,
                    self.copy_confirm_label("nameRequired"),
                    cx,
                );
                return;
            }
            crate::confirm::CopyValidation::InvalidName => {
                self.toast(
                    crate::ui::Toast::Warning,
                    self.copy_confirm_label("invalidName"),
                    cx,
                );
                return;
            }
            crate::confirm::CopyValidation::Conflict => {
                let msg = if is_single {
                    self.copy_confirm_label("nameExists")
                } else {
                    self.copy_confirm_label("namesExist")
                        .replace("{{names}}", &conflict_names.join(", "))
                };
                self.toast(crate::ui::Toast::Warning, msg, cx);
                return;
            }
            crate::confirm::CopyValidation::Ready => {}
        }
        let explicit_rename = crate::confirm::is_explicit_rename(&source_paths, &name_text)
            .then(|| name_text.trim().to_owned());
        let dest_trimmed = dest_text.trim().to_owned();
        if let Some(copy) = self
            .chrome
            .confirm
            .as_mut()
            .and_then(|dialog| dialog.copy.as_mut())
        {
            copy.submitting = true;
            copy.error = None;
        }
        cx.notify();
        let epoch = self.epoch;
        let task = cx.background_spawn(async move {
            core::import_external(&source_paths, &dest_trimmed, explicit_rename.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let same_dialog = this
                    .chrome
                    .confirm
                    .as_ref()
                    .and_then(|d| d.copy.as_ref())
                    .is_some_and(|c| c.name_input == name_input);
                if this.epoch != epoch || !same_dialog {
                    return;
                }
                match result {
                    Ok((resolved_dest, copied_paths)) => {
                        this.chrome.confirm = None;
                        let inside_project = crate::confirm::is_path_inside_root(
                            &this.project.root,
                            &crate::path_utils::display_path(&resolved_dest),
                        );
                        if inside_project {
                            this.chrome.files.selected.clear();
                            if copied_paths.is_empty() {
                                this.chrome.files.selected.insert(resolved_dest.clone());
                            } else {
                                for p in &copied_paths {
                                    this.chrome.files.selected.insert(p.clone());
                                }
                            }
                            this.chrome.reveal = copied_paths.first().cloned();
                            if let [path] = copied_paths.as_slice() {
                                if open_after_copy && kind == crate::confirm::CopyKind::Folder {
                                    this.chrome.expanded.insert(path.clone());
                                }
                            }
                            this.project.dir = resolved_dest;
                            this.refresh_project_files(cx);
                            this.refresh_chrome(cx);
                            this.changed(cx);
                        }
                        if open_after_copy
                            && inside_project
                            && kind == crate::confirm::CopyKind::File
                        {
                            if let [path] = copied_paths.as_slice() {
                                this.show_file(path.clone(), false, cx);
                            }
                        }
                        let success = this.labels["copyExternalSuccess"]
                            .as_str()
                            .unwrap_or("Copied {{count}} item(s)")
                            .replace("{{count}}", &copied_paths.len().to_string());
                        this.toast(crate::ui::Toast::Success, success, cx);
                        cx.notify();
                    }
                    Err(error) => {
                        let fallback = this.labels["copyExternalFailed"]
                            .as_str()
                            .unwrap_or("Failed to copy files")
                            .to_owned();
                        let message = if error.trim().is_empty() {
                            fallback
                        } else {
                            error
                        };
                        if let Some(copy) = this
                            .chrome
                            .confirm
                            .as_mut()
                            .and_then(|d| d.copy.as_mut())
                        {
                            copy.submitting = false;
                            copy.error = Some(message.clone());
                        }
                        this.toast(crate::ui::Toast::Error, message, cx);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
#[test]
fn external_copy_supports_rename_auto_copy_and_outside_dir() {
    let base = std::env::temp_dir().join(format!(
        "krosna-external-copy-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let src_dir = base.join("src");
    let dest_dir = base.join("outside");
    std::fs::create_dir_all(&src_dir).unwrap();
    std::fs::create_dir_all(&dest_dir).unwrap();

    let source = src_dir.join("note.txt");
    let existing = dest_dir.join("note.txt");
    std::fs::write(&source, "new").unwrap();
    std::fs::write(&existing, "old").unwrap();

    // Copying without explicit rename auto-generates a unique sibling copy.
    let (resolved, copied) =
        core::import_external(std::slice::from_ref(&source), &dest_dir.display().to_string(), None)
            .unwrap();
    assert_eq!(resolved, crate::path_utils::normalize_input_path(&dest_dir.display().to_string()));
    assert_eq!(copied.len(), 1);
    assert_ne!(copied[0], existing);
    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "old");
    assert_eq!(std::fs::read_to_string(&copied[0]).unwrap(), "new");

    // Explicit rename succeeds for a free target name outside the project.
    let (_, renamed) = core::import_external(
        std::slice::from_ref(&source),
        &dest_dir.display().to_string(),
        Some("renamed.txt"),
    )
    .unwrap();
    assert_eq!(renamed, vec![resolved.join("renamed.txt")]);
    assert_eq!(std::fs::read_to_string(&renamed[0]).unwrap(), "new");

    // Explicit rename rejects colliding target name.
    assert!(core::import_external(
        std::slice::from_ref(&source),
        &dest_dir.display().to_string(),
        Some("note.txt"),
    )
    .is_err());

    // Non-existent destination directory and file path are rejected.
    let missing = base.join("missing");
    assert!(core::import_external(
        std::slice::from_ref(&source),
        &missing.display().to_string(),
        None,
    )
    .is_err());
    assert!(core::import_external(
        std::slice::from_ref(&source),
        &source.display().to_string(),
        None,
    )
    .is_err());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn drop_target_resolution_and_source_filtering() {
    let root = PathBuf::from("project");
    let docs = root.join("docs");
    let scripts = root.join("scripts");
    let readme = root.join("README.md");
    let guide = docs.join("guide.md");
    let rows = vec![
        (docs.clone(), true),
        (guide.clone(), false),
        (scripts.clone(), true),
        (readme.clone(), false),
    ];

    // Dragging a root file onto a folder highlights and targets that folder.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&readme), Some(0), false),
        Some(docs.clone())
    );
    // Dragging a root file onto a file inside docs targets docs.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&readme), Some(1), false),
        Some(docs.clone())
    );
    // Dragging a root file onto empty space (root) in move mode is a no-op.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&readme), None, false),
        None
    );
    // In copy mode (Ctrl), dragging a root file onto root is allowed.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&readme), None, true),
        Some(root.clone())
    );
    // Dragging a nested file onto empty space targets root.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&guide), None, false),
        Some(root.clone())
    );
    // Dragging a folder into itself is blocked.
    assert_eq!(
        resolve_drop_target(&rows, &root, std::slice::from_ref(&docs), Some(0), false),
        None
    );
    // Multi-selection with one item already in docs still allows moving the other item into docs.
    let multi = vec![guide.clone(), readme.clone()];
    assert_eq!(
        resolve_drop_target(&rows, &root, &multi, Some(0), false),
        Some(docs.clone())
    );
    assert_eq!(
        filter_drop_sources(&multi, &docs, false),
        vec![readme.clone()]
    );
    assert_eq!(filter_drop_sources(&multi, &docs, true), multi);
}

#[test]
fn selection_ranges_and_descendants() {
    let rows = vec![
        ("a".into(), true),
        ("a/file".into(), false),
        ("b".into(), false),
        ("c".into(), false),
    ];
    let mut f = Selection::default();
    f.select(&rows, 0, false, false);
    f.select(&rows, 2, false, true);
    assert_eq!(f.selected.len(), 3);
    assert_eq!(
        f.targets(Path::new("a/file")),
        vec![PathBuf::from("a"), PathBuf::from("b")]
    );
    f.select(&rows, 2, true, false);
    assert!(!f.selected.contains(Path::new("b")));
    f.select(&rows, 3, true, false);
    assert!(f.selected.contains(Path::new("c")));
}
#[test]
fn import_checks_destination_and_does_not_overwrite() -> Result<(), String> {
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let outside = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dunce::canonicalize(tmp.path()).map_err(|e| e.to_string())?;
    let source = outside.path().join("source.txt");
    std::fs::write(&source, "hello").map_err(|e| e.to_string())?;
    let a = core::import(&root, &source, &root)?;
    let b = core::import(&root, &source, &root)?;
    assert!(a.is_some() && b.is_some() && a != b && source.exists());
    assert!(core::import(&root, &source, outside.path()).is_err());
    Ok(())
}

impl Workbench {
    pub(super) fn explorer_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.chrome.files.focused
            || !matches!(self.panel, super::Panel::Files)
            || !self.project.model.sidebar
            || k.modifiers.alt
            || k.modifiers.shift
        {
            return false;
        }
        let key = match (k.modifiers.control, k.key.as_str()) {
            (true, "a") => {
                self.chrome.files.selected = self.rows.iter().map(|r| r.0.clone()).collect();
                return true;
            }
            (false, "escape") => {
                self.chrome.files.selected.clear();
                self.chrome.files.focused = false;
                self.chrome.files.anchor = None;
                return true;
            }
            (true, "c") => "copy",
            (true, "x") => "cut",
            (true, "v") => "paste",
            (false, "delete") => "delete",
            (false, "f2") if self.chrome.files.selected.len() == 1 => "rename",
            _ => return false,
        };
        let Some((path, dir)) = self
            .rows
            .iter()
            .find(|(p, _)| self.chrome.files.selected.contains(p))
            .cloned()
            .or_else(|| (key == "paste").then(|| (self.project.root.clone(), true)))
        else {
            return false;
        };
        self.entry_action(key, path, dir, w, cx);
        true
    }
}

#[test]
fn hover_spillover_skips_untruncated_and_clamps_long_names() {
    // 短文件名在行宽内完整可见，不伸出
    assert_eq!(
        compute_hover_spillover_layout(60., 220., 80., 500., 0., 2, 1, 90., 0., 1280.),
        None
    );

    // 深层缩进导致文件名被截断时，按行坐标和完整内容宽度原位伸出
    let layout = compute_hover_spillover_layout(
        60., 220., 80., 500., -24., 4, 3, 195., 14., 1280.,
    )
    .expect("truncated row should spill over");
    assert_eq!(layout.x, 60.);
    assert_eq!(layout.y, 80. - 24. + 4. * TREE_ROW_HEIGHT);
    assert!(layout.width > 220.);
    assert!(layout.width < TREE_SPILLOVER_MAX_WIDTH);

    // 超出滚动可视区（顶部或底部裁切）时不渲染
    assert_eq!(
        compute_hover_spillover_layout(60., 220., 80., 500., -48., 1, 3, 195., 0., 1280.),
        None
    );
    assert_eq!(
        compute_hover_spillover_layout(60., 220., 80., 200., 0., 6, 3, 195., 0., 1280.),
        None
    );

    // 极长文件名受最大宽度和窗口右边界双重夹紧
    let clamped_max =
        compute_hover_spillover_layout(60., 220., 80., 500., 0., 2, 2, 900., 0., 1440.)
            .expect("ultra-long name should clamp to max width");
    assert_eq!(clamped_max.width, TREE_SPILLOVER_MAX_WIDTH);

    let clamped_window =
        compute_hover_spillover_layout(60., 220., 80., 500., 0., 2, 2, 900., 0., 400.)
            .expect("narrow window should clamp to right margin");
    assert_eq!(clamped_window.width, 400. - 60. - TREE_SPILLOVER_EDGE_MARGIN);

    // 窗口右侧没有扩展空间时不伸出
    assert_eq!(
        compute_hover_spillover_layout(60., 220., 80., 500., 0., 2, 2, 900., 0., 290.),
        None
    );
}
