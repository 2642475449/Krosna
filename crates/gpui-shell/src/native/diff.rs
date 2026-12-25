use super::{editor, git, layout::Rect, tools::button, Workbench};
use gpui::{div, prelude::*, px, Context, Div, Window};
use krosna_native_editor::native::{
    control, run_diff, DiffPlan, EmbeddedAction as Action, EmbeddedEvent as Event,
};
use parking_lot::Mutex;
use std::{path::PathBuf, sync::Arc};

type Snapshot = Arc<git::content::GitDiffContentResult>;
type Undo = (Snapshot, [usize; 4]);
#[derive(Default)]
struct Children([Option<isize>; 2]);
impl Drop for Children {
    fn drop(&mut self) {
        for h in self.0.iter().flatten() {
            let _ = control(*h, Action::Discard);
        }
    }
}
pub(super) struct Position {
    index: usize,
    split: bool,
    undo: Option<Undo>,
}
pub(super) struct Diff {
    tab: usize,
    pub(super) root: PathBuf,
    pub(super) change: git::Change,
    split: bool,
    images: Option<[Option<Arc<gpui::Image>>; 2]>,
    source: Option<Snapshot>,
    plan: Option<DiffPlan>,
    children: Arc<Mutex<Children>>,
    bounds: Option<(i32, i32, i32, i32, bool)>,
    index: usize,
    error: Option<String>,
    undo: Option<Undo>,
}
impl Diff {
    fn jump(&mut self, forward: bool) {
        let Some(p) = &self.plan else { return };
        if p.count == 0 {
            return;
        }
        self.index = (self.index + if forward { 1 } else { p.count - 1 }) % p.count;
        for h in self.children.lock().0.iter().flatten() {
            let _ = control(*h, Action::DiffJump(self.index));
        }
    }
}
impl Workbench {
    pub(super) fn close_diff(&mut self, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let m = &mut self.project.model;
        let p = m.pane(m.active);
        if p.tab().diff.is_some() {
            m.close(m.active, p.selected);
            self.changed(cx);
        }
        self.diff = None;
        self.tools.inline_diff = false;
        self.git_run(git::Action::Refresh, cx);
        cx.notify()
    }
    pub(crate) fn open_diff(&mut self, change: git::Change, cx: &mut Context<Self>) {
        self.tools.inline_diff = false;
        self.tools.page = None;
        self.project.model.open_diff(change.clone());
        self.changed(cx);
        self.sync_diff(cx);
    }
    pub(super) fn sync_diff(&mut self, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let active = m.pane(m.active).tab();
        let wanted = active.diff.clone();
        let id = active.id;
        self.chrome.diff_state.retain(|id, _| {
            m.panes
                .iter()
                .any(|p| p.tabs.iter().any(|t| t.id == *id && t.diff.is_some()))
        });
        if self
            .diff
            .as_ref()
            .is_some_and(|d| d.tab != id || Some(&d.change) != wanted.as_ref())
        {
            if let Some(d) = self.diff.take() {
                self.chrome.diff_state.insert(
                    d.tab,
                    Position {
                        index: d.index,
                        split: d.split,
                        undo: d.undo,
                    },
                );
            }
        }
        if self.diff.is_none() {
            if let Some(c) = wanted {
                self.start_diff(c, cx)
            }
        }
    }
    fn start_diff(&mut self, change: git::Change, cx: &mut Context<Self>) {
        let Some(repo) = self.tools.git.as_ref() else {
            return;
        };
        let m = &self.project.model;
        let tab = m.pane(m.active).tab().id;
        let state = self.chrome.diff_state.remove(&tab).unwrap_or(Position {
            index: 0,
            split: !self.project.preferences.unified_diff,
            undo: None,
        });
        self.diff = Some(Diff {
            tab,
            root: repo.root.clone(),
            change,
            split: state.split,
            images: None,
            source: None,
            plan: None,
            children: Default::default(),
            bounds: None,
            index: state.index,
            error: None,
            undo: state.undo,
        });
        self.watch_files(cx);
        self.reload_diff(cx);
    }
    pub(super) fn reload_diff(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.diff.as_mut() else { return };
        d.children = Default::default();
        d.bounds = None;
        d.error = None;
        d.images = None;
        d.source = None;
        d.plan = None;
        let guard = Arc::downgrade(&d.children);
        let (root, change, split) = (d.root.clone(), d.change.clone(), d.split);
        let task = cx.background_spawn(async move {
            let s = git::snapshot(&root, &change)?;
            if s.content_kind.as_deref() == Some("image") {
                let pictures = [
                    picture(s.original_image.as_deref())?,
                    picture(s.modified_image.as_deref())?,
                ];
                return Ok((Arc::new(s), None, Some(pictures)));
            }
            if s.is_binary || s.content_kind.as_deref() != Some("text") {
                return Err("unsupported".to_owned());
            }
            let plan = DiffPlan::compare(
                s.original_content.clone(),
                s.modified_content.clone(),
                split,
                false,
            )?;
            Ok((Arc::new(s), Some(plan), None))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let unsupported = this.t("unsupported");
                let Some(d) = &mut this.diff else { return };
                if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                    return;
                }
                match result {
                    Ok((source, plan, images)) => {
                        d.images = images;
                        if let Some(plan) = &plan {
                            d.index = d.index.min(plan.count.saturating_sub(1));
                        }
                        d.source = Some(source);
                        d.plan = plan;
                    }
                    Err(e) => d.error = Some(if e == "unsupported" { unsupported } else { e }),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn apply_diff(&mut self, op: &'static str, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let Some(d) = &self.diff else { return };
        let (s, range) = if op == "undo" {
            let Some(last) = d.undo.clone() else { return };
            last
        } else {
            let Some(range) = d.plan.as_ref().and_then(|p| p.ranges.get(d.index)) else {
                return;
            };
            let Some(s) = d.source.clone() else { return };
            (s, *range)
        };
        let undo = (op == "revert").then(|| (s.clone(), range));
        let root = d.root.clone();
        let guard = Arc::downgrade(&d.children);
        let epoch = self.epoch;
        self.tools.git_busy = true;
        self.tools.git_active = None;
        let task = cx.background_spawn(async move {
            let repo = git2::Repository::open(root).map_err(|e| e.to_string())?;
            git::ranges::apply(
                &repo,
                &s.file_path,
                op,
                &s.original_content,
                &s.modified_content,
                range,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.git_busy = false;
                this.tools.git_active = None;
                if result.is_ok() {
                    this.refresh_chrome(cx);
                }
                let Some(d) = &mut this.diff else { return };
                if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                    return;
                }
                match result {
                    Ok(_) => {
                        d.undo = undo;
                        this.refresh_project_files(cx);
                        this.reload_diff(cx)
                    }
                    Err(e) => d.error = Some(e),
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn mount_diff(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .diff
            .as_ref()
            .and_then(|d| d.plan.as_ref())
            .is_some_and(|p| !p.sides.is_empty())
        {
            return;
        }
        let Some((parent, config)) = self.child_config(w, 1) else {
            return;
        };
        let Some(d) = &mut self.diff else { return };
        let Some(plan) = &mut d.plan else { return };
        for (i, mut side) in plan.sides.drain(..).enumerate() {
            side.actions = (d.change.code == 'M').then_some(d.change.staged);
            let config = config.clone();
            let path = d.root.join(&d.change.path);
            let weak = Arc::downgrade(&d.children);
            let guard = weak.clone();
            let (tx, rx) = async_channel::unbounded();
            let worker = std::thread::Builder::new()
                .name(format!("gpui-diff-{i}"))
                .spawn(move || {
                    let send = tx.clone();
                    let result = run_diff(
                        path,
                        config,
                        parent,
                        move |event| {
                            let Some(children) = weak.upgrade() else {
                                if let Event::Ready { hwnd } = event {
                                    let _ = control(hwnd, Action::Discard);
                                }
                                return;
                            };
                            match event {
                                Event::Ready { hwnd } => {
                                    if let Err(e) = editor::prepare_child(hwnd) {
                                        let _ = control(hwnd, Action::Discard);
                                        let _ = send.try_send(Event::Error(e.to_string()));
                                        return;
                                    }
                                    children.lock().0[i] = Some(hwnd);
                                }
                                Event::DiffScroll(v) => {
                                    if let Some(h) = children.lock().0[1 - i] {
                                        let _ = control(h, Action::DiffScroll(v));
                                    }
                                    return;
                                }
                                Event::Closed => children.lock().0[i] = None,
                                _ => {}
                            }
                            let _ = send.try_send(event);
                        },
                        side,
                    );
                    if let Err(e) = result {
                        let _ = tx.try_send(Event::Error(e));
                    }
                });
            if let Err(e) = worker {
                d.error = Some(e.to_string());
                continue;
            }
            cx.spawn_in(w, async move |this, cx| {
                while let Ok(event) = rx.recv().await {
                    if this
                        .update_in(cx, |this, w, cx| {
                            let Some(d) = &mut this.diff else { return };
                            if !guard.ptr_eq(&Arc::downgrade(&d.children)) {
                                return;
                            }
                            match event {
                                Event::DiffFailed(e) | Event::Error(e) => d.error = Some(e),
                                Event::Closed => this.close_diff(cx),
                                Event::DiffStep(forward) => d.jump(forward),
                                Event::DiffAction { index, action, .. } => {
                                    d.index = index;
                                    this.diff_prompt(&action, w, cx);
                                }
                                _ => {}
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach()
        }
    }
    fn diff_prompt(&mut self, action: &str, _w: &mut Window, cx: &mut Context<Self>) {
        if self.tools.git_busy {
            return;
        }
        let Some(d) = &self.diff else { return };
        let op = if d.change.staged { "unstage" } else { "stage" };
        if action == op {
            return self.apply_diff(op, cx);
        }
        if !matches!(action, "menu" | "revert") {
            return;
        }
        let mut choices = vec!["cancel"];
        if action == "menu" {
            choices.push(op)
        }
        if !d.change.staged {
            choices.push("revert")
        }
        let labels: Vec<_> = choices
            .iter()
            .map(|k| {
                if *k == "cancel" {
                    self.labels["cancel"].as_str().unwrap_or_default()
                } else {
                    self.labels["diffTools"][k].as_str().unwrap_or_default()
                }
            })
            .collect();
        let detail = format!("{}  #{}", d.change.path, d.index + 1);
        let cancel = self.labels["cancel"].as_str().unwrap_or_default().to_owned();
        let guard = Arc::downgrade(&d.children);
        let index = d.index;
        let actions: Vec<_> = choices
            .iter()
            .skip(1)
            .zip(labels.iter().skip(1))
            .map(|(&op_key, label_text)| {
                let guard = guard.clone();
                let tone = if op_key == "revert" {
                    crate::confirm::ConfirmTone::Danger
                } else {
                    crate::confirm::ConfirmTone::Primary
                };
                crate::confirm::ConfirmAction {
                    label: (*label_text).to_owned(),
                    tone,
                    run: Box::new(move |this, _, cx| {
                        if this.diff.as_ref().is_some_and(|d| {
                            d.index == index && guard.ptr_eq(&Arc::downgrade(&d.children))
                        }) {
                            this.apply_diff(op_key, cx)
                        }
                    }),
                }
            })
            .collect();
        let default_action = actions.len().saturating_sub(1);
        self.show_confirm_choices(
            crate::confirm::ConfirmDialog {
                title: detail,
                detail: None,
                cancel,
                actions,
                default_action,
                copy: None,
            },
            cx,
        );
    }

    pub(super) fn diff_view(&mut self, r: Rect, w: &mut Window, cx: &mut Context<Self>) -> Div {
        self.mount_diff(w, cx);
        let t = self.theme;
        let mut bar = div()
            .w_full()
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .overflow_hidden();
        let scale = w.scale_factor();
        let left = ((r.x + 1.) * scale).round() as i32;
        let y = ((r.y + 74.) * scale).round() as i32;
        let width = ((r.x + r.w - 1.) * scale).round() as i32 - left;
        let height = ((r.y + r.h - 2.) * scale).round() as i32 - y;
        let visible = diff_child_visible(
            &self.chrome,
            self.agent_panel.meter.open,
            self.tools.page.is_some(),
            self.tools.inline_diff,
        );
        let d = self.diff.as_mut().expect("diff");
        let handles = d.children.lock().0;
        let count = if d.split { 2 } else { 1 };
        if handles[..count].iter().all(Option::is_some)
            && d.bounds != Some((width, height, y, left, visible))
        {
            for (i, h) in handles.into_iter().flatten().enumerate() {
                let x = width * i as i32 / count as i32;
                let end = width * (i as i32 + 1) / count as i32;
                let _ = control(
                    h,
                    Action::Bounds {
                        occlusions: vec![],
                        x: left + x,
                        y,
                        width: (end - x).max(1),
                        height: height.max(1),
                        visible: visible && height > 0 && end > x,
                    },
                );
                if d.bounds.is_none() && d.plan.as_ref().is_some_and(|p| p.count > 0) {
                    let _ = control(h, Action::DiffJump(d.index));
                }
            }
            d.bounds = Some((width, height, y, left, visible));
        }
        let mut keys = vec!["refresh"];
        let mut title = d.change.path.clone();
        if let Some(plan) = &d.plan {
            title = format!(
                "{}  +{} −{}  {}/{}",
                title,
                plan.added,
                plan.removed,
                (d.index + 1).min(plan.count),
                plan.count
            );
            keys.extend([if d.split { "unified" } else { "split" }, "find"]);
            if plan.count > 0 {
                keys.extend(["gitPreviousChange", "gitNextChange"]);
                if d.change.code == 'M' {
                    if d.change.staged {
                        keys.push("unstage")
                    } else {
                        keys.extend(["stage", "revert"])
                    }
                }
            }
        } else if d.error.is_none() && d.images.is_none() {
            title = self.labels["loading"].as_str().unwrap_or_default().into()
        }
        if d.undo.is_some() {
            keys.push("undo")
        }
        if let Some(e) = &d.error {
            title = e.clone()
        }
        bar = bar.child(div().flex_1().min_w_0().truncate().child(title));
        for key in keys {
            let label = self.labels["diffTools"][key]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| self.labels[key].as_str().unwrap_or(key).to_owned());
            let short = match key {
                "gitPreviousChange" => crate::shell::symbol("arrow-up", 13.).into_any_element(),
                "gitNextChange" => crate::shell::symbol("arrow-down", 13.).into_any_element(),
                "refresh" => crate::shell::symbol("reload", 13.).into_any_element(),
                _ => label.clone().into_any_element(),
            };
            bar = bar.child(
                button(t, key, short, false)
                    .tooltip(super::shell::tip(label, t))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.tools.git_busy {
                            return;
                        }
                        let Some(d) = &mut this.diff else { return };
                        match key {
                            "refresh" => this.reload_diff(cx),
                            "unified" | "split" => {
                                d.split = !d.split;
                                this.reload_diff(cx)
                            }
                            "find" => {
                                if let Some(h) = d.children.lock().0.into_iter().flatten().last() {
                                    let _ = control(h, Action::DiffFind);
                                }
                            }
                            "gitPreviousChange" | "gitNextChange" => d.jump(key == "gitNextChange"),
                            "revert" => this.diff_prompt(key, w, cx),
                            _ => this.apply_diff(key, cx),
                        }
                        cx.notify();
                    })),
            );
        }
        let mut body = div()
            .absolute()
            .left(px(r.x + 1.))
            .top(px(r.y + 38.))
            .w(px((r.w - 2.).max(0.)))
            .h(px((r.h - 40.).max(0.)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(t.panel)
            .child(bar);
        if let (Some(images), Some(source)) = (&d.images, &d.source) {
            let mut cols = div().flex().flex_1().min_h_0();
            for (image, label) in images
                .iter()
                .zip([&source.original_label, &source.modified_label])
            {
                let mut col = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .p_2()
                    .gap_2()
                    .border_l_1()
                    .border_color(t.border)
                    .child(label.clone());
                if let Some(image) = image {
                    col = col.child(
                        gpui::img(image.clone())
                            .object_fit(gpui::ObjectFit::Contain)
                            .w_full()
                            .flex_1()
                            .min_h_0(),
                    )
                } else {
                    col = col.child("—")
                }
                cols = cols.child(col);
            }
            body = body.child(cols)
        }
        body
    }
}
fn picture(url: Option<&str>) -> Result<Option<Arc<gpui::Image>>, String> {
    use base64::Engine;
    use gpui::ImageFormat::*;
    let Some(url) = url else { return Ok(None) };
    let (prefix, data) = url.split_once(',').ok_or("unsupported")?;
    let format = match prefix {
        "data:image/png;base64" => Png,
        "data:image/jpeg;base64" => Jpeg,
        "data:image/gif;base64" => Gif,
        "data:image/webp;base64" => Webp,
        "data:image/svg+xml;base64" => Svg,
        _ => return Err("unsupported".into()),
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "unsupported")?;
    Ok(Some(Arc::new(gpui::Image::from_bytes(format, bytes))))
}
// 仅在独立的临时仓库中验证窗口挂载和两种布局。
pub(super) async fn smoke(
    view: &gpui::Entity<Workbench>,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join("diff.txt");
    std::fs::write(&path, "before\n").map_err(|e| e.to_string())?;
    git2::Repository::init(dir.path()).map_err(|e| e.to_string())?;
    let repo = git::inspect(dir.path())?;
    view.update(cx, |this, cx| {
        this.switch(dir.path().to_owned(), cx);
        this.tools.git = Some(repo);
        this.open_diff(
            git::Change {
                path: "diff.txt".into(),
                staged: false,
                code: 'A',
            },
            cx,
        );
    });
    // 反复重建双栏和统一视图，逐一验证子窗口能响应辅助功能查询。
    const CYCLES: usize = 6;
    for step in 0..CYCLES * 2 {
        let split = step % 2 == 0;
        let mut ready = false;
        for _ in 0..100 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(50))
                .await;
            ready = view.update(cx, |this, _| {
                let d = this.diff.as_ref().ok_or("closed")?;
                if let Some(e) = &d.error {
                    return Err(e.clone());
                }
                Ok::<_, String>(
                    d.split == split
                        && d.bounds.is_some()
                        && d.plan.as_ref().is_some_and(|p| p.added == 1),
                )
            })?;
            if ready {
                break;
            }
        }
        if !ready {
            return Err("diff startup timeout".into());
        }
        let handles = view
            .update(cx, |this, _| {
                this.diff.as_ref().map(|d| d.children.lock().0)
            })
            .ok_or("diff closed")?;
        cx.background_executor()
            .spawn(async move {
                use windows::Win32::{
                    Foundation::{HWND, LPARAM, WPARAM},
                    UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_BLOCK, WM_GETOBJECT},
                };
                for h in handles.into_iter().take(if split { 2 } else { 1 }) {
                    let hwnd = HWND(h.ok_or("missing diff window")? as _);
                    // 先释放 children 锁，等待期间宿主仍可处理来自子窗口的消息。
                    if unsafe {
                        SendMessageTimeoutW(
                            hwnd,
                            WM_GETOBJECT,
                            WPARAM(0),
                            LPARAM(-4),
                            SMTO_BLOCK,
                            2000,
                            None,
                        )
                    }
                    .0 == 0
                    {
                        return Err("diff accessibility query timed out".to_owned());
                    }
                }
                Ok::<(), String>(())
            })
            .await?;
        view.update(cx, |this, cx| {
            if step + 1 < CYCLES * 2 {
                if let Some(d) = &mut this.diff {
                    d.split = !split
                }
                this.reload_diff(cx)
            } else {
                this.project.model.open(None);
                this.changed(cx);
            }
        });
    }
    println!(
        "DIFF_ACCESSIBILITY_OK cycles={CYCLES} windows={}",
        CYCLES * 3
    );
    cx.background_executor()
        .timer(std::time::Duration::from_millis(150))
        .await;
    view.update(cx, |this, cx| {
        assert!(this.diff.is_none(), "old child survived switching away");
        let m = &mut this.project.model;
        m.select(m.active, 0);
        this.changed(cx);
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| {
            this.diff
                .as_ref()
                .is_some_and(|d| !d.split && d.bounds.is_some())
        }) {
            break;
        }
    }
    if !view.update(cx, |this, _| {
        this.diff
            .as_ref()
            .is_some_and(|d| !d.split && d.bounds.is_some())
    }) {
        return Err("diff tab did not restore".into());
    }
    let image = dir.path().join("preview.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 128, 0, 255]))
        .save(&image)
        .map_err(|e| e.to_string())?;
    let repo = git2::Repository::open(dir.path()).map_err(|e| e.to_string())?;
    let mut index = repo.index().map_err(|e| e.to_string())?;
    index
        .add_path(std::path::Path::new("preview.png"))
        .map_err(|e| e.to_string())?;
    index.write().map_err(|e| e.to_string())?;
    image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 128, 255]))
        .save(&image)
        .map_err(|e| e.to_string())?;
    view.update(cx, |this, cx| {
        this.open_diff(
            git::Change {
                path: "preview.png".into(),
                code: 'M',
                staged: false,
            },
            cx,
        )
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(50))
            .await;
        if view.update(cx, |this, _| {
            this.diff
                .as_ref()
                .and_then(|d| d.images.as_ref())
                .is_some_and(|a| matches!(a,[Some(l),Some(r)] if l.id()!=r.id()))
        }) {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            return Ok(());
        }
    }
    Err("image diff timeout".into())
}

fn diff_child_visible(
    chrome: &super::shell::Chrome,
    meter_open: bool,
    page_open: bool,
    inline_diff: bool,
) -> bool {
    !editor::editor_obscures_overlay(chrome, meter_open) && !page_open && !inline_diff
}

#[test]
fn diff_child_hides_for_confirm_and_modal_overlays() {
    let mut chrome = super::shell::Chrome::default();
    assert!(diff_child_visible(&chrome, false, false, false));
    assert!(!diff_child_visible(&chrome, true, false, false));
    assert!(!diff_child_visible(&chrome, false, true, false));
    assert!(!diff_child_visible(&chrome, false, false, true));

    chrome.confirm = Some(crate::confirm::ConfirmDialog {
        title: "gitSyncChanges".into(),
        detail: None,
        cancel: "cancel".into(),
        actions: vec![],
        default_action: 0,
        copy: None,
    });
    assert!(!diff_child_visible(&chrome, false, false, false));
    chrome.confirm = None;

    chrome.close_dialog = Some(false);
    assert!(!diff_child_visible(&chrome, false, false, false));
    chrome.close_dialog = None;

    chrome.project_open = Some(crate::project_windows::OpenPrompt {
        archive: None,
        path: PathBuf::from("demo"),
        remember: false,
        busy: false,
        visible: true,
        error: None,
    });
    assert!(!diff_child_visible(&chrome, false, false, false));
    chrome.project_open = None;

    assert!(diff_child_visible(&chrome, false, false, false));
}

#[test]
fn native_plan_stages_only_selected_range() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let repo = git2::Repository::init(root)?;
    repo.config()?.set_bool("core.autocrlf", false)?;
    let name = "sample.txt";
    let long = "x".repeat(1800);
    let original = format!("first\nmiddle\n{long}last\n");
    let modified = format!("FIRST\nmiddle\n{long}LAST\n");
    std::fs::write(root.join(name), &original)?;
    let mut index = repo.index()?;
    index.add_path(std::path::Path::new(name))?;
    index.write()?;
    let tree = repo.find_tree(index.write_tree()?)?;
    let who = git2::Signature::now("Test", "test@example.invalid")?;
    repo.commit(Some("HEAD"), &who, &who, "base", &tree, &[])?;
    std::fs::write(root.join(name), &modified)?;
    let mut c = git::Change {
        path: name.into(),
        staged: false,
        code: 'M',
    };
    let s = git::snapshot(root, &c)?;
    let plan = DiffPlan::compare(
        s.original_content.clone(),
        s.modified_content.clone(),
        true,
        false,
    )?;
    assert_eq!(plan.ranges.len(), 2);
    git::ranges::apply(
        &repo,
        name,
        "stage",
        &s.original_content,
        &s.modified_content,
        plan.ranges[0],
    )?;
    let remaining = git::snapshot(root, &c)?;
    assert_eq!(
        remaining.original_content,
        format!("FIRST\nmiddle\n{long}last\n")
    );
    assert_eq!(remaining.modified_content, modified);
    c.staged = true;
    let staged = git::snapshot(root, &c)?;
    assert_eq!(staged.original_content, original);
    assert_eq!(staged.modified_content, remaining.original_content);
    Ok(())
}
