use super::*;
use gpui::{div, App, PathPromptOptions, Render};
use std::{io, rc::Rc};
use ui::{ButtonVariant, ControlSize};

pub(super) fn resolve(
    db: &Database,
    explicit: Option<PathBuf>,
    temporary: bool,
) -> io::Result<Option<PathBuf>> {
    let candidate = if temporary {
        Some(explicit.unwrap_or_else(|| ".".into()))
    } else if explicit.is_some() {
        explicit
    } else if let Some(last) = db
        .window_value("last_closed")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        // 已明确关闭的项目离线时，不静默启动其他项目的终端。
        Some(last)
    } else {
        db.startup_fallback().unwrap_or_else(|error| {
            eprintln!("Failed to read native project history: {error}");
            None
        })
    };
    let Some(path) = candidate else {
        return Ok(None);
    };
    match dunce::canonicalize(path) {
        Ok(p) if p.is_dir() => Ok(Some(p)),
        Ok(_) if temporary => Err(io::ErrorKind::NotADirectory.into()),
        Err(e) if temporary => Err(e),
        _ => Ok(None),
    }
}

struct Launcher {
    db: Rc<Database>,
    recent: Vec<PathBuf>,
    inspection: recent::Inspection,
    busy: bool,
    queued: std::collections::VecDeque<PathBuf>,
    error: Option<String>,
    theme: Theme,
    labels: std::sync::Arc<serde_json::Value>,
}
pub(super) fn launch(database: Database, instance: Option<crate::instance::Primary>, cx: &mut App) {
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(640.), px(520.)), cx)),
            window_min_size: Some(size(px(400.), px(320.))),
            ..Default::default()
        },
        move |w, cx| {
            w.set_window_title("Krosna");
            let (paths, _) = database.project_history(false).unwrap_or_default();
            let mut seen = std::collections::HashSet::new();
            let recent: Vec<_> = paths
                .into_iter()
                .filter(|p| p.is_absolute() && seen.insert(database::projects::key(p)))
                .take(12)
                .collect();
            let general = database.general().ok().flatten();
            cx.new(|cx: &mut Context<Launcher>| {
                let candidates = recent.clone();
                let task =
                    cx.background_spawn(async move { recent::Inspection::inspect(&candidates) });
                cx.spawn(async move |this, cx| {
                    let report = task.await;
                    let _ = this.update(cx, |this, cx| {
                        report.filter(&mut this.recent);
                        this.inspection = report;
                        cx.notify();
                    });
                })
                .detach();
                Launcher {
                    inspection: Default::default(),
                    db: Rc::new(database),
                    recent,
                    busy: false,
                    queued: Default::default(),
                    error: None,
                    theme: Theme::load(general.map_or(2, |g| g.palette)),
                    labels: style::locale(general.map_or(1, |g| g.language)),
                }
            })
        },
    );
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            eprintln!("{e}");
            cx.update(|cx| cx.quit());
        } else if let Some(primary) = instance {
            cx.update(|cx| primary.listen(cx));
        }
    })
    .detach();
    cx.activate(true);
}

pub(super) fn forward(path: Option<PathBuf>, cx: &mut App) {
    if let Some(handle) = cx.windows().iter().find_map(|w| w.downcast::<Launcher>()) {
        let _ = handle.update(cx, |this, w, cx| {
            w.activate_window();
            if let Some(path) = path {
                if path.is_file() {
                    let Some(parent) = path.parent().map(std::path::Path::to_path_buf) else {
                        return;
                    };
                    let db = this.db.clone();
                    let opts = project_windows::standalone_options(cx);
                    let task = cx.open_window(opts, move |w, cx| {
                        cx.new(|cx| {
                            let mut wb = Workbench::from_project(
                                Project::new(parent),
                                db,
                                None,
                                w,
                                cx,
                            );
                            wb.standalone = true;
                            wb.onboarding.hydrate(true);
                            wb.project.model.sidebar = false;
                            wb.open_standalone_file(path, cx);
                            wb
                        })
                    });
                    cx.spawn(async move |_, _cx| {
                        let _ = task.await;
                    })
                    .detach();
                } else if this.busy {
                    if !this.queued.contains(&path) {
                        this.queued.push_back(path);
                    }
                } else {
                    this.open(path, w, cx);
                }
            }
        });
    }
}

impl Launcher {
    fn open(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let loaded = dunce::canonicalize(path)
            .map_err(|e| e.to_string())
            .and_then(|root| {
                if !root.is_dir() {
                    return Err(io::Error::from(io::ErrorKind::NotADirectory).to_string());
                }
                self.db.load(&root)
            });
        let project = match loaded {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        let opts = project_windows::options(&project.root, &self.db, false, cx);
        let db = self.db.clone();
        let task = cx.open_window(opts, move |w, cx| {
            cx.new(|cx| Workbench::from_project(project, db, None, w, cx))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| match result {
                Ok(_) => {
                    let requests = std::mem::take(&mut this.queued);
                    w.remove_window();
                    cx.defer(move |cx| {
                        for path in requests {
                            project_windows::external_open(Some(path), cx);
                        }
                    });
                }
                Err(e) => {
                    this.busy = false;
                    this.error = Some(e.to_string());
                    this.next_request(w, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn next_request(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        while !self.busy {
            let Some(path) = self.queued.pop_front() else {
                break;
            };
            self.open(path, w, cx);
        }
    }
    fn pick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let task = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy = false;
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.open(path, w, cx)
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => this.error = Some(e.to_string()),
                    Err(e) => this.error = Some(e.to_string()),
                }
                this.next_request(w, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let label = |key: &str| {
            self.labels["projectLauncher"][key]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        };
        let mut list = ui::col()
            .id("launcher-recent")
            .flex_1()
            .overflow_y_scroll()
            .gap_1();
        for (i, path) in self.recent.iter().cloned().enumerate() {
            list = list.child(
                ui::col()
                    .id(("recent", i))
                    .flex_none()
                    .rounded(px(ui::tokens::RADIUS_CONTROL))
                    .p_2()
                    .gap_1()
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .child(ui::subheading({
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        if self
                            .inspection
                            .unavailable
                            .contains(&database::projects::key(&path))
                        {
                            format!(
                                "{} · {}",
                                name,
                                self.labels["projectUnavailable"]
                                    .as_str()
                                    .unwrap_or_default()
                            )
                        } else {
                            name.into_owned()
                        }
                    }))
                    .child(
                        ui::mono(t, path.display().to_string())
                            .truncate()
                            .text_color(t.muted),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.open(path.clone(), w, cx))),
            );
        }
        ui::col()
            .size_full()
            .bg(t.app)
            .text_color(t.text)
            .p_6()
            .gap_4()
            .child(
                ui::row_gap()
                    .justify_between()
                    .child(ui::heading("Krosna".into()))
                    .child(
                        ui::button_state(
                            t,
                            "launcher-pick",
                            ButtonVariant::Primary,
                            ControlSize::Regular,
                            self.busy,
                            label("openProjectTitle"),
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.pick(w, cx))),
                    ),
            )
            .when_some(self.error.clone(), |d, e| {
                d.child(div().text_color(t.text).child(e))
            })
            .child(ui::muted(
                t,
                if self.recent.is_empty() {
                    label("noRecentProjects")
                } else {
                    self.labels["common"]["recent"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                },
            ))
            .child(list)
    }
}

#[test]
fn startup_without_close_record_uses_native_open_order_then_saved_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("workspace.sqlite3");
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    for root in [&a, &b] {
        std::fs::create_dir(root).expect("project");
    }
    let open =
        || Database::connect(rusqlite::Connection::open(&file).expect("sqlite")).expect("db");
    let db = open();
    db.save(&mut Project::new(a.clone())).expect("legacy save");
    assert_eq!(
        resolve(&db, None, false).expect("upgrade"),
        Some(dunce::canonicalize(&a).expect("a"))
    );
    db.record_open(&b).expect("open B");
    db.record_open(&dir.path().join("missing"))
        .expect("offline");
    drop(db);
    let db = open();
    assert_eq!(
        resolve(&db, None, false).expect("restart"),
        Some(dunce::canonicalize(&b).expect("b"))
    );
    db.hide_recent(&b, true).expect("hide B");
    assert_eq!(
        resolve(&db, None, false).expect("hidden"),
        Some(dunce::canonicalize(&a).expect("a"))
    );
    db.record_open(&b).expect("reopen B");
    db.remember_closed(&a).expect("closed A");
    drop(db);
    assert_eq!(
        resolve(&open(), None, false).expect("last closed"),
        Some(dunce::canonicalize(&a).expect("a"))
    );
}

#[test]
fn startup_prefers_explicit_then_last_closed_and_never_guesses_a_different_project() {
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite")).expect("db");
    let a = tempfile::tempdir().expect("project A");
    let b = tempfile::tempdir().expect("project B");
    let path = |p: &std::path::Path| dunce::canonicalize(p).expect("project");
    assert!(resolve(&db, None, false).expect("first").is_none());
    db.remember_closed(a.path()).expect("close A");
    db.remember_closed(b.path()).expect("close B");
    db.set_open_mode(2).expect("settings");
    assert_eq!(
        resolve(&db, None, false).expect("last"),
        Some(path(b.path()))
    );
    assert_eq!(
        resolve(&db, Some(path(a.path())), false).expect("explicit"),
        Some(path(a.path()))
    );
    assert_eq!(
        resolve(&db, None, true).expect("temporary"),
        Some(path(std::path::Path::new(".")))
    );
    drop(b);
    assert!(resolve(&db, None, false).expect("missing").is_none());
}

#[test]
#[ignore = "requires a Windows desktop"]
fn missing_project_launcher_opens_one_workbench() {
    let project = tempfile::tempdir().expect("tempdir");
    let root = dunce::canonicalize(project.path()).expect("root");
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite")).expect("db");
    let missing = root.join("missing");
    db.remember_closed(&missing).expect("last");
    assert!(resolve(&db, None, false).expect("resolve").is_none());
    gpui_platform::application().run(move |cx| {
        launch(db, None, cx);
        cx.spawn(async move |cx| {
            let mut picked = false;
            for _ in 0..100 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = cx.update(|cx| {
                    let windows = cx.windows();
                    if !picked {
                        if let Some(launcher) =
                            windows.iter().find_map(|w| w.downcast::<Launcher>())
                        {
                            launcher
                                .update(cx, |this, w, cx| {
                                    this.open(missing.clone(), w, cx);
                                    assert!(this.error.is_some() && !this.busy);
                                    this.open(root.clone(), w, cx);
                                    assert!(this.busy);
                                })
                                .expect("choose");
                            picked = true;
                        }
                    } else if windows.len() == 1 {
                        if let Some(workbench) = windows[0].downcast::<Workbench>() {
                            workbench
                                .update(cx, |this, _, _| assert_eq!(this.project.root, root))
                                .expect("workbench");
                            cx.quit();
                            return true;
                        }
                    }
                    false
                });
                if done {
                    return;
                }
            }
            panic!("launcher did not hand off");
        })
        .detach();
    });
}
