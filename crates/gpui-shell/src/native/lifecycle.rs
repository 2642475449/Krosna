//! 托盘和整体退出均属于应用，不能依赖最先隐藏的工作台存活。
use super::{
    editor::Exit,
    project_windows,
    tray::{self, Tray, TrayAction},
    ui, Workbench,
};
use gpui::{App, AppContext, Context, EntityId, Global, Window};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    tray: Option<Tray>,
    generation: u64,
    exiting: bool,
    focus_order: Vec<EntityId>,
}
impl Global for State {}

pub(super) fn activated(id: EntityId, cx: &mut App) {
    let state = cx.default_global::<State>();
    if !state.exiting && state.focus_order.last() != Some(&id) {
        state.focus_order.retain(|v| *v != id);
        state.focus_order.push(id);
    }
}
fn restore_target(cx: &App) -> Option<gpui::Entity<Workbench>> {
    let views = project_windows::views(cx);
    cx.try_global::<State>()
        .and_then(|s| {
            s.focus_order
                .iter()
                .rev()
                .find_map(|id| views.iter().find(|v| v.entity_id() == *id))
        })
        .or_else(|| views.last())
        .cloned()
}

pub(super) fn refresh_labels(this: &Workbench, cx: &App) {
    if let Some(tray) = cx.try_global::<State>().and_then(|s| s.tray.as_ref()) {
        tray.update_labels(this.t("trayShowAll"), this.bg_label("trayQuit"));
    }
}

pub(super) fn exiting(cx: &App) -> bool {
    cx.try_global::<State>().is_some_and(|s| s.exiting)
}

pub(super) fn hide(
    id: EntityId,
    path: &std::path::Path,
    show: String,
    quit: String,
    cx: &mut App,
) -> Result<(), String> {
    let state = cx.default_global::<State>();
    if let Some(tray) = &state.tray {
        tray.update_labels(show, quit);
    } else {
        let (tray, rx) = Tray::start(show, quit)?;
        state.tray = Some(tray);
        state.generation += 1;
        let generation = state.generation;
        cx.spawn(async move |cx| {
            while let Ok(action) = rx.recv().await {
                cx.update(|cx| {
                    let state = cx.global::<State>();
                    if state.generation != generation || state.tray.is_none() {
                        return;
                    }
                    match action {
                        TrayAction::Show => show_all(cx),
                        TrayAction::Quit => quit_all(cx),
                        TrayAction::Project(id) => show_one(id, cx),
                    }
                });
            }
        })
        .detach();
    }
    if let Some(tray) = &cx.global::<State>().tray {
        tray.add(id, path);
    }
    Ok(())
}

pub(super) fn released(id: EntityId, cx: &mut App) {
    if cx.has_global::<State>() {
        cx.global_mut::<State>().focus_order.retain(|v| *v != id);
    }
    forget(id, cx);
}

pub(super) fn forget(id: EntityId, cx: &mut App) {
    if cx.has_global::<State>() {
        let state = cx.global_mut::<State>();
        if state.tray.as_ref().is_some_and(|tray| tray.remove(id)) {
            state.tray = None;
        }
    }
}

impl Workbench {
    pub(super) fn restore_window(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        forget(self.view_id, cx);
        tray::show_window(w);
        w.activate_window();
        cx.notify();
    }
}

fn show_one(id: EntityId, cx: &mut App) {
    if !cx
        .global::<State>()
        .tray
        .as_ref()
        .is_some_and(|tray| tray.ids().contains(&id))
    {
        return;
    }
    if let Some(view) = project_windows::views(cx)
        .into_iter()
        .find(|v| v.entity_id() == id)
    {
        let handle = view.read(cx).window;
        let _ = handle.update(cx, |this, w, cx| this.restore_window(w, cx));
    }
}

pub(super) fn show_all(cx: &mut App) {
    for v in project_windows::views(cx) {
        let handle = v.read(cx).window;
        let _ = handle.update(cx, |this, w, cx| this.restore_window(w, cx));
    }
}

fn blocked(view: &Workbench) -> Option<&'static str> {
    if view.editors.open.values().any(|e| e.dirty) {
        return Some("exitDirty");
    }
    if view
        .agent_panel
        .update
        .as_ref()
        .is_some_and(|u| u.cancel.is_some())
        || view.chrome.project_open.is_some()
        || view.chrome.close_dialog.is_some()
        || view.chrome.confirm.is_some()
        || view.chrome.project_form.is_some()
        || view.voice.busy
    {
        return Some("exitBusy");
    }
    None
}

fn abort(id: EntityId, key: &str, cx: &mut App) {
    cx.default_global::<State>().exiting = false;
    crate::persistence::wake_restore(cx);
    for view in project_windows::views(cx) {
        let handle = view.read(cx).window;
        let _ = handle.update(cx, |this, w, cx| {
            if matches!(this.editors.exit, Some(Exit::Application)) {
                this.editors.exit = None;
                cx.notify();
            }
            if this.view_id == id {
                this.restore_window(w, cx);
                let mut message = this.t(key);
                if key == "exitDirty" {
                    // 只定位修改，不替用户覆盖磁盘文件。优先保持当前未保存的标签。
                    let model = &mut this.project.model;
                    let active = model.pane(model.active).tab().path.as_ref();
                    let mut dirty = this
                        .editors
                        .open
                        .iter()
                        .filter(|(_, ed)| ed.dirty)
                        .map(|(path, _)| path)
                        .collect::<Vec<_>>();
                    dirty.sort_by_key(|path| (Some(*path) != active, *path));
                    if let Some((pane, index)) = dirty.iter().find_map(|path| {
                        model.panes.iter().find_map(|p| {
                            p.tabs
                                .iter()
                                .position(|tab| tab.path.as_ref() == Some(*path))
                                .map(|index| (p.id, index))
                        })
                    }) {
                        model.select_tab(pane, index, false);
                        this.chrome.docks.focus = None;
                    }
                    for path in dirty.iter().take(3) {
                        message.push_str(&format!(
                            "\n{}",
                            path.strip_prefix(&this.project.root)
                                .unwrap_or(path)
                                .display()
                        ));
                    }
                    if dirty.len() > 3 {
                        message.push_str(&format!(" … +{}", dirty.len() - 3));
                    }
                }
                this.toast(ui::Toast::Error, message, cx);
            }
        });
    }
}

fn snapshot(cx: &App) -> Vec<(EntityId, usize, Vec<EntityId>)> {
    project_windows::views(cx)
        .iter()
        .map(|v| {
            let this = v.read(cx);
            let mut terms = this
                .terminals
                .values()
                .flat_map(|t| t.values())
                .map(|t| t.entity_id())
                .collect::<Vec<_>>();
            terms.sort_unstable();
            (v.entity_id(), this.epoch, terms)
        })
        .collect()
}

pub(super) fn quit_all(cx: &mut App) {
    if exiting(cx) {
        return;
    }
    let views = project_windows::views(cx);
    let Some(first) = views.first().map(|v| v.entity_id()) else {
        return;
    };
    if project_windows::opening(cx) {
        abort(first, "exitBusy", cx);
        return;
    }
    for view in &views {
        let this = view.read(cx);
        if let Some(key) =
            blocked(this).or_else(|| this.editors.exit.is_some().then_some("exitBusy"))
        {
            abort(view.entity_id(), key, cx);
            return;
        }
    }
    cx.default_global::<State>().exiting = true;
    let restore = restore_target(cx).map(|v| v.entity_id());
    let expected = snapshot(cx);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut writers = vec![];
    for view in views {
        view.update(cx, |this, cx| {
            this.editors.exit = Some(Exit::Application);
            this.drain_editors();
            for terminal in this.terminals.values().flat_map(|m| m.values()) {
                if let Some(writer) = terminal.read(cx).history_writer() {
                    writers.push((this.view_id, writer));
                }
            }
            cx.notify();
        });
    }
    // 逐个要求已有的历史记录线程刷盘，避免同时复制多个大终端的滚动缓冲。
    let save = cx.background_spawn(async move {
        for (id, writer) in writers {
            let (tx, rx) = mpsc::channel();
            if writer.send(Some(tx)).is_err()
                || rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) != Ok(true)
            {
                return Err(id);
            }
        }
        Ok(())
    });
    cx.spawn(async move |cx| {
        if let Err(id) = save.await {
            cx.update(|cx| abort(id, "exitSaveFailed", cx));
            return;
        }
        loop {
            let done = cx.update(|cx| {
                if project_windows::opening(cx) || snapshot(cx) != expected {
                    abort(first, "exitBusy", cx);
                    return true;
                }
                let views = project_windows::views(cx);
                for v in &views {
                    let this = v.read(cx);
                    if let Some(key) = blocked(this) {
                        abort(v.entity_id(), key, cx);
                        return true;
                    }
                    if !matches!(this.editors.exit, Some(Exit::Application))
                        || Instant::now() >= deadline
                    {
                        abort(v.entity_id(), "exitBusy", cx);
                        return true;
                    }
                    if !this.editors.open.is_empty() {
                        return false;
                    }
                }
                // 所有窗口先保存成功，最后一个阶段才允许移除窗口或停止终端。
                for v in &views {
                    if !v.update(cx, |this, _| this.flush()) {
                        abort(v.entity_id(), "exitSaveFailed", cx);
                        return true;
                    }
                }
                if let Some(last) = views.iter().find(|v| Some(v.entity_id()) == restore) {
                    let this = last.read(cx);
                    if !this.standalone && this.database.remember_closed(&this.project.root).is_err() {
                        abort(last.entity_id(), "exitSaveFailed", cx);
                        return true;
                    }
                }
                for v in &views {
                    let handle = v.read(cx).window;
                    let _ = handle.update(cx, |this, w, cx| {
                        forget(this.view_id, cx);
                        this.terminals.clear();
                        w.remove_window();
                    });
                }
                true
            });
            if done {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        }
    })
    .detach();
}

pub(super) fn smoke(view: gpui::Entity<Workbench>, target: std::path::PathBuf, cx: &mut App) {
    let first = view.read(cx).window;
    let root = view.read(cx).project.root.clone();
    assert_ne!(root, target);
    let monitor = cx.on_window_closed(|cx, _| {
        if exiting(cx) && cx.windows().is_empty() {
            eprintln!("LIFECYCLE_SMOKE passed");
        }
    });
    monitor.detach();
    cx.spawn(async move |cx| {
        if std::env::var_os("KROSNA_SMOKE_DETACH").is_some() {
            let (sid, term) = first
                .update(cx, |this, _, cx| {
                    let sid = this
                        .project
                        .model
                        .create_session(crate::model::Agent::Cmd, root.clone());
                    this.launch(sid, cx);
                    this.changed(cx);
                    (sid, this.terminal(sid).expect("cmd").clone())
                })
                .expect("source");
            for _ in 0..100 {
                if cx.update(|cx| term.read(cx).status == crate::terminal::Status::Live) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
            }
            term.update(cx, |t, cx| {
                t.send(
                    "set KROSNA_DETACH_TEST=7429\rfor /L %i in (1,1,170) do @echo ROW_%i\r".into(),
                    cx,
                )
            });
            for _ in 0..100 {
                if cx.update(|cx| term.read(cx).contains_output("ROW_170")) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let before = cx.update(|cx| term.read(cx).smoke_history_size());
            assert!(before.0 >= 8 && before.1 == 0, "before {before:?}");
            first
                .update(cx, |this, _, cx| {
                    this.switch(target.clone(), cx);
                    assert_eq!(this.project.root, target);
                    assert!(this.owns(&root));
                    this.chrome.docks.open_task_monitor();
                    this.chrome.docks.open[0] = true;
                    cx.notify();
                })
                .expect("background");
            for _ in 0..120 {
                if cx.update(|cx| term.read(cx).smoke_history_size().1 > 0) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let after = cx.update(|cx| term.read(cx).smoke_history_size());
            assert_eq!(before.0, after.0);
            assert!(after.1 > 0, "not compacted");
            eprintln!("PARK_SMOKE rows={} packed_bytes={}", after.0, after.1);
            first
                .update(cx, |this, _, cx| {
                    this.detach_project(root.clone(), cx);
                    this.detach_project(root.clone(), cx);
                })
                .expect("move");
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            first
                .update(cx, |this, w, cx| {
                    assert!(!this.owns(&root));
                    assert!(!this.runners.contains_key(&root));
                    assert_eq!(this.other_workbenches(cx).len(), 1);
                    let new = this.owner(&root, cx).expect("owner");
                    assert_eq!(new.read(cx).terminal(sid), Some(&term));
                    assert_eq!(
                        term.read(cx).owner.as_ref().expect("binding").entity_id(),
                        new.entity_id()
                    );
                    this.quit_immediately(w, cx);
                })
                .expect("old window");
            drop(view);
            term.update(cx, |t, cx| {
                t.send("echo MOVED_%KROSNA_DETACH_TEST%\r".into(), cx)
            });
            for _ in 0..100 {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if cx.update(|cx| term.read(cx).contains_output("MOVED_7429")) {
                    cx.update(|cx| {
                        assert_eq!(project_windows::views(cx).len(), 1);
                        eprintln!("DETACH_SMOKE passed");
                        quit_all(cx);
                    });
                    return;
                }
            }
            panic!("original command shell lost");
        }
        cx.update(|cx| {
            project_windows::external_open(Some(target.clone()), cx);
            project_windows::external_open(Some(target.clone()), cx);
        });
        cx.background_executor()
            .timer(Duration::from_millis(1200))
            .await;
        if std::env::var_os("KROSNA_SMOKE_RESTORE_LIMIT").is_some() {
            cx.update(|cx| {
                let views = project_windows::views(cx);
                assert_eq!(views.len(), 2);
                for v in &views {
                    v.update(cx, |this, cx| {
                        for _ in 0..2 {
                            let id = this.project.model.create_session(
                                crate::model::Agent::Cmd,
                                this.project.root.clone(),
                            );
                            this.restore_queue.push_back(id);
                        }
                        this.advance_restore(cx);
                    });
                }
                assert_eq!(views[0].read(cx).restore_queue.len(), 0);
                assert_eq!(views[1].read(cx).restore_queue.len(), 2);
            });
            for _ in 0..200 {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if cx.update(|cx| {
                    let views = project_windows::views(cx);
                    assert_eq!(views.len(), 2);
                    views.iter().all(|v| {
                        let this = v.read(cx);
                        this.restore_queue.is_empty()
                            && this.terminals.get(&this.project.root).is_some_and(|terms| {
                                terms.len() == 2
                                    && terms.values().all(|term| {
                                        term.read(cx).status == crate::terminal::Status::Live
                                    })
                            })
                    })
                }) {
                    eprintln!("RESTORE_LIMIT_SMOKE passed");
                    cx.update(|cx| cx.quit());
                    return;
                }
            }
            panic!("two-window restore timed out");
        }
        let second = first
            .update(cx, |this, w, cx| {
                assert_eq!(this.other_workbenches(cx).len(), 1);
                this.smoke_shared_settings(cx);
                activated(this.owner(&target, cx).expect("other").entity_id(), cx);
                activated(this.view_id, cx);
                assert_eq!(
                    restore_target(cx).expect("restore").entity_id(),
                    this.view_id
                );
                this.chrome.docks.open_task_monitor();
                this.chrome.docks.open[0] = true;
                let handle = this.owner(&target, cx).expect("owner").read(cx).window;
                this.hide_to_tray(w, cx);
                handle
            })
            .expect("first");
        second
            .update(cx, |this, w, cx| {
                this.project.preferences.close_behavior =
                    crate::database::CloseBehavior::Background;
                this.hide_to_tray(w, cx);
                let state = cx.global::<State>();
                assert_eq!(state.generation, 1);
                assert_eq!(state.tray.as_ref().expect("shared tray").ids().len(), 2);
                assert!(state.tray.is_some());
            })
            .expect("second");
        cx.update(|cx| {
            project_windows::external_open(Some(target.clone()), cx);
            let ids = cx
                .global::<State>()
                .tray
                .as_ref()
                .expect("one hidden")
                .ids();
            assert_eq!(ids.len(), 1);
            show_one(ids[0], cx);
            assert!(cx.global::<State>().tray.is_none());
            first
                .update(cx, |this, w, cx| this.hide_to_tray(w, cx))
                .expect("hide again");
            project_windows::external_open(None, cx);
            assert!(cx.global::<State>().tray.is_none());
        });
        eprintln!("LIFECYCLE_SMOKE shared tray");
        first
            .update(cx, |this, _, cx| {
                this.request_monitor_close(target.clone(), cx)
            })
            .expect("monitor");
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        second
            .update(cx, |this, w, cx| {
                assert_eq!(this.chrome.close_dialog, Some(false));
                assert!(matches!(
                    this.project.preferences.close_behavior,
                    crate::database::CloseBehavior::Background
                ));
                this.quit_immediately(w, cx);
            })
            .expect("confirm");
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        first
            .update(cx, |this, _, cx| {
                assert!(this.other_workbenches(cx).is_empty());
                assert_eq!(this.project.root, root);
                let sid = this
                    .project
                    .model
                    .create_session(crate::model::Agent::Cmd, root.clone());
                this.launch(sid, cx);
                this.changed(cx);
                this.switch(target.clone(), cx);
                assert!(this.terminals.contains_key(&root));
                assert!(this
                    .collect_monitored_projects(cx)
                    .iter()
                    .any(|p| p.root == root));
                this.request_monitor_close(root.clone(), cx);
                assert!(this.chrome.confirm.is_some());
            })
            .expect("background");
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        first
            .update(cx, |this, w, cx| {
                this.resolve_confirm(Some(0), w, cx);
                assert_eq!(this.project.root, target);
                assert!(!this.terminals.contains_key(&root));
                assert!(!this.runners.contains_key(&root));
            })
            .expect("close only background");
        eprintln!("LIFECYCLE_SMOKE monitor close");
        cx.update(|cx| project_windows::external_open(Some(root.clone()), cx));
        cx.background_executor()
            .timer(Duration::from_millis(1200))
            .await;
        first
            .update(cx, |this, w, cx| {
                assert_eq!(this.other_workbenches(cx).len(), 1);
                this.hide_to_tray(w, cx);
                let mut competing = this.database.load(&target).expect("snapshot");
                this.database.save(&mut competing).expect("conflict");
                this.dirty = true;
            })
            .expect("conflict");
        cx.update(|cx| quit_all(cx));
        cx.background_executor()
            .timer(Duration::from_millis(800))
            .await;
        first
            .update(cx, |this, _, cx| {
                assert!(!exiting(cx));
                assert_eq!(this.other_workbenches(cx).len(), 1);
                assert!(this.dirty);
                this.project = this.database.load(&target).expect("reload");
                this.dirty = false;
            })
            .expect("blocked");
        eprintln!("LIFECYCLE_SMOKE conflict blocked");
        cx.update(|cx| {
            quit_all(cx);
            quit_all(cx);
        });
    })
    .detach();
}
