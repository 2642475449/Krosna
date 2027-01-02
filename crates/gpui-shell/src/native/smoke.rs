use super::Workbench;
use gpui::{
    point, px, App, Entity, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Window,
};
use gpui::{EntityInputHandler, Focusable};

pub(crate) fn drag(w: &mut Window, cx: &mut App, x: f32, y: f32, dx: f32, dy: f32) {
    let position = point(px(x), px(y));
    let button = MouseButton::Left;
    w.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            click_count: 1,
            modifiers: Default::default(),
            first_mouse: false,
        }),
        cx,
    );
    let position = point(px(x + dx), px(y + dy));
    w.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(button),
            modifiers: Default::default(),
        }),
        cx,
    );
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            click_count: 1,
            modifiers: Default::default(),
        }),
        cx,
    );
}

pub(super) fn keys(w: &mut Window, cx: &mut App, keys: &[&'static str]) {
    for key in keys {
        assert!(
            w.dispatch_keystroke(Keystroke::parse(key).expect("valid key"), cx),
            "{key}"
        );
    }
}

pub(crate) static ABOUT_PAINTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn run(w: &Window, view: Entity<Workbench>) {
    if std::env::var_os("KROSNA_SMOKE_LAUNCH").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.onboarding.hydrate(true);
                this.open_launcher(cx);
            });
            check_select(w, cx, view.clone(), move |w, _| {
                w.resize(gpui::size(px(820.), px(540.)));
                w.on_next_frame(move |w, cx| check_launch_layout(w, cx, view, 0));
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_IMPORT").is_some() {
        w.on_next_frame(move |w, cx| {
            let window = w.window_handle();
            cx.spawn(async move |cx| {
                view.update(cx, |this, cx| {
                    let monitor = this.chrome.docks.open_task_monitor();
                    for _ in 0..2 {
                        let id = this.project.model.register_session(
                            crate::model::Agent::PowerShell,
                            this.project.root.clone(),
                        );
                        this.chrome
                            .docks
                            .open_aux_session(id, crate::docks::AuxKind::Terminal);
                    }
                    this.chrome.docks.activate_aux_tab(monitor);
                    assert!(this.chrome.docks.aux_has_overflow(300.));
                    cx.notify();
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(650))
                    .await;
                view.update(cx, |this, cx| {
                    this.popup(crate::shell::Popup::AuxOverflow, 320., 80., cx);
                });
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["end", "up", "home", "down", "enter"]);
                    let docks = &view.read(cx).chrome.docks;
                    assert_eq!(docks.aux_active, Some(docks.aux_tabs[1].id));
                    assert!(view.read(cx).chrome.menu.is_none());
                    println!("AUX_MENU_KEYS_OK");
                }).expect("aux tab selection");
                view.update(cx, |this, cx| {
                    this.chrome.docks.open_task_monitor();
                    this.action(crate::style::Command::Settings, cx);
                    this.select_settings_section("dataPrivacy", cx);
                });
                for i in 0..crate::style::THEMES.len() {
                    for j in 0..crate::style::LOCALES.len() {
                        view.update(cx, |this, cx| {
                            this.theme = crate::style::Theme::load(i);
                            this.labels = crate::style::locale(j);
                            this.preview_import_fixture(cx);
                        });
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(350))
                            .await;
                        view.update(cx, |this, cx| {
                            assert_eq!(this.current_settings_key(cx), "dataPrivacy");
                            assert!(this.import_preview_visible());
                            println!("IMPORT_VIEW_OK {i} {j}");
                        });
                    }
                }
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["ctrl-f"]);
                    let field = view.read(cx).tools.field().expect("search").clone();
                    assert!(field.focus_handle(cx).is_focused(w));
                    field.update(cx, |field,cx| field.set("Mono JetBrains",cx));
                    assert_eq!(view.read(cx).current_settings_key(cx), "terminal");
                    keys(w,cx,&["escape"]);
                    assert!(field.read(cx).text().is_empty());
                    assert!(field.focus_handle(cx).is_focused(w));
                    keys(w,cx,&["down"]);
                    assert_eq!(view.read(cx).current_settings_key(cx), "archived");
                    keys(w,cx,&["up"]);
                    assert_eq!(view.read(cx).current_settings_key(cx), "dataPrivacy");
                    field.update(cx, |field,cx| field.set("JetBrains",cx));
                    keys(w,cx,&["enter"]);
                    assert_eq!(view.read(cx).current_settings_key(cx), "terminal");
                    assert!(field.read(cx).text().is_empty());
                    assert!(view.read(cx).focus.is_focused(w));
                    println!("SETTINGS_KEYS_OK search escape arrows enter");
                }).expect("settings keyboard");
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_DROPDOWNS").is_some() {
        w.on_next_frame(move |w, cx| {
            let window = w.window_handle();
            view.update(cx, |this, cx| {
                this.action(crate::style::Command::Settings, cx)
            });
            cx.spawn(async move |cx| {
                for (section, menu) in [
                    ("terminal", "term-family"),
                    ("notifications", "notif-sys-threshold"),
                    ("notifications", "notif-provider"),
                    ("voiceRecognition", "voice-provider"),
                    ("hooks", "hook-events"),
                    ("agents", "agents"),
                    ("agents", "effort"),
                ] {
                    view.update(cx, |this, cx| {
                        this.tools.prefs = section;
                        this.project.preferences.notifications.remote_enabled = true;
                        if section == "agents" {
                            let d = &crate::agents::AGENT_DEFINITIONS[1];
                            this.agent_panel.rows[1] = Some(crate::agents::AgentCliInfo {
                                id: d.id,
                                name: d.name,
                                command: d.command,
                                installed: true,
                                version: None,
                                executable_path: None,
                                checked_at: 0,
                                error: None,
                            });
                            this.agent_panel.details = (menu == "effort").then_some(1);
                        }
                        this.tools.pref_scroll = gpui::ScrollHandle::new();
                        this.tools.pref_menu = Some(menu);
                        cx.notify();
                    });
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(320))
                        .await;
                    window
                        .update(cx, |_, w, cx| {
                            let bounds = view.read(cx).tools.pref_scroll.bounds();
                            let size = w.viewport_size();
                            assert!(
                                bounds.size.height > px(0.)
                                    && bounds.size.height <= px(240.)
                                    && bounds.left() >= px(0.)
                                    && bounds.top() >= px(0.)
                                    && bounds.right() <= size.width
                                    && bounds.bottom() <= size.height,
                                "{menu} {bounds:?} {size:?}"
                            );
                            keys(w, cx, &["escape"]);
                            assert!(view.read(cx).tools.pref_menu.is_none());
                            assert_eq!(
                                view.read(cx).tools.page,
                                Some(crate::style::Command::Settings)
                            );
                            println!("DROPDOWN_OK {menu} {bounds:?}");
                        })
                        .expect("dropdown");
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_COMMANDS").is_some() {
        w.on_next_frame(move |w, cx| {
            let window = w.window_handle();
            cx.spawn(async move |cx| {
                crate::quick_commands::smoke(&view, window, cx)
                    .await
                    .expect("quick commands");
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_TERMINAL_IMAGE").is_some() {
        w.on_next_frame(move |w, cx| {
            let window = w.window_handle();
            let id = view.update(cx, |this, cx| {
                this.onboarding.hydrate(true);
                let root = this.project.root.clone();
                let id = this
                    .project
                    .model
                    .create_session(crate::model::Agent::PowerShell, root);
                this.launch(id, cx);
                id
            });
            cx.spawn(async move |cx| {
                let tick = std::time::Duration::from_millis(80);
                for _ in 0..100 {
                    cx.background_executor().timer(tick).await;
                    let term = view.update(cx, |v, cx| {
                        v.terminal(id)
                            .filter(|t| t.read(cx).status == crate::terminal::Status::Live)
                            .cloned()
                    });
                    let Some(term) = term else { continue };
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    let tmp = tempfile::tempdir().expect("image directory");
                    let path = tmp.path().join(format!("{}.png", "a".repeat(64)));
                    std::fs::write(
                        &path,
                        include_bytes!("../../assets/icons/64x64.png"),
                    )
                    .expect("fixture");
                    let pos = term.update(cx, |t, cx| {
                        cx.notify();
                        t.smoke_link(&format!(
                            "@{}",
                            path.display().to_string().replace('\\', "/")
                        ))
                    });
                    cx.background_executor().timer(tick).await;
                    for (point, visible) in [(pos, true), (point(px(1.), px(1.)), false)] {
                        window
                            .update(cx, |_, w, cx| {
                                w.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: point,
                                        pressed_button: None,
                                        modifiers: Default::default(),
                                    }),
                                    cx,
                                );
                            })
                            .expect("terminal window");
                        for _ in 0..40 {
                            cx.background_executor().timer(tick).await;
                            if view.update(cx, |v, _| v.chrome.links.hover.is_some()) == visible {
                                break;
                            }
                        }
                        assert_eq!(
                            view.update(cx, |v, _| v.chrome.links.hover.is_some()),
                            visible
                        );
                    }
                    check_terminal_link(&view, &term, window, cx)
                        .await
                        .expect("terminal links");
                    println!("TERMINAL_IMAGE_OK external and project");
                    let _ = cx.update(|cx| cx.quit());
                    return;
                }
                panic!("no live terminal")
            })
            .detach();
        });
        return;
    }
    if let Some(file) = std::env::var_os("KROSNA_SMOKE_FILE_HISTORY") {
        w.on_next_frame(move |_, cx| crate::file_history::smoke(view, file.into(), cx));
        return;
    }
    if let Some(path) = std::env::var_os("KROSNA_SMOKE_LIFECYCLE") {
        let target = dunce::canonicalize(path).expect("second project");
        w.on_next_frame(move |_, cx| crate::lifecycle::smoke(view, target, cx));
        return;
    }
    if let Some(path) = std::env::var_os("KROSNA_SMOKE_PROJECT_WINDOW") {
        let target = dunce::canonicalize(path).expect("second project");
        w.on_next_frame(move |_, cx| {
            crate::project_windows::smoke(view, target, cx);
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_TAB_DRAG").is_some() {
        w.on_next_frame(move |w, cx| {
            let first = view.update(cx, |this, cx| {
                let m = &mut this.project.model;
                m.sidebar = false;
                m.open(Some("first.rs".into()));
                let first = m.pane(m.active).tab().id;
                m.open(Some("second.rs".into()));
                m.open(Some("third.rs".into()));
                m.move_to_split(m.active, 2, super::layout::Axis::X);
                cx.notify();
                first
            });
            w.on_next_frame(move |w, cx| {
                let pane = &view.read(cx).project.model.panes[0];
                let a = pane.strip.bounds_for_item(0).expect("first tab").center();
                let b = pane.strip.bounds_for_item(1).expect("second tab").center();
                drag(w, cx, a.x.into(), a.y.into(), (b.x - a.x + px(20.)).into(), 0.);
                assert_eq!(view.read(cx).project.model.panes[0].tabs[1].id, first);
                w.on_next_frame(move |w, cx| {
                    let m = &view.read(cx).project.model;
                    let a = m.panes[0].strip.bounds_for_item(1).expect("source").center();
                    let b = m.panes[1].strip.bounds_for_item(0).expect("target").center();
                    drag(w, cx, a.x.into(), a.y.into(), (b.x - a.x - px(20.)).into(), 0.);
                    let m = &view.read(cx).project.model;
                    assert_eq!(m.panes[1].tabs[0].id, first);
                    let size = w.viewport_size();
                    let (width, height) = (f32::from(size.width), f32::from(size.height));
                    let bar = m.tree.frame(width, height, None).handles[0].bar;
                    drag(w, cx, bar.x + 0.5, bar.y + 100., 35., 0.);
                    let m = &view.read(cx).project.model;
                    assert_eq!(m.tree.frame(width, height, None).handles[0].bar.x, bar.x + 35.);
                    println!("TAB_DRAG_OK reorder move resize");
                    cx.quit();
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_WATCH_RETRY").is_some() {
        w.on_next_frame(move |_, cx| {
            let root = view.read(cx).project.root.clone();
            cx.spawn(async move |cx| {
                for _ in 0..100 {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                    if view.update(cx, |this, _| this.listing.is_none() && !this.tools.git_busy) {
                        break;
                    }
                }
                view.update(cx, |this, _| this.chrome.file_busy = true);
                let file = tempfile::Builder::new()
                    .prefix("watch-retry-")
                    .tempfile_in(root)
                    .expect("watch fixture");
                let path = dunce::canonicalize(file.path()).expect("fixture path");
                cx.background_executor().timer(std::time::Duration::from_millis(650)).await;
                view.update(cx, |this, _| {
                    assert!(!this.rows.iter().any(|r| r.0 == path));
                    this.chrome.file_busy = false;
                });
                for _ in 0..100 {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                    if view.update(cx, |this, _| this.rows.iter().any(|r| r.0 == path)) {
                        println!("WATCH_RETRY_OK");
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                }
                panic!("pending file change was not replayed");
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_QUIT_SAVE").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.changed(cx);
                assert!(this.flush());
                let mut other = this.database.load(&this.project.root).expect("second window");
                this.database.save(&mut other).expect("newer snapshot");
                this.changed(cx);
                this.failure = Some("previous error".into());
                this.project.preferences.close_behavior = crate::database::CloseBehavior::Close;
                assert!(!this.confirm_quit(w, cx));
                assert_eq!(this.chrome.confirm.as_ref().expect("retry dialog").default_action, 1);
                this.resolve_confirm(Some(1), w, cx);
                assert!(this.dirty && this.chrome.confirm.is_some());
                this.resolve_confirm(None, w, cx);
                assert!(this.dirty && this.chrome.confirm.is_none());
                assert!(!this.confirm_quit(w, cx));
            });
            w.on_next_frame(move |w, cx| {
                view.update(cx, |this, cx| {
                    this.resolve_confirm(Some(0), w, cx);
                    assert!(!this.dirty);
                    println!("QUIT_SAVE_OK");
                });
            });
        });
        return;
    }
    // Run against a small fixture so the bottom of the tree is blank.
    if std::env::var_os("KROSNA_SMOKE_EDITOR_OVERLAYS").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |v, _| v.onboarding.hydrate(true));
            let window = w.window_handle();
            cx.spawn(async move |cx| {
                check_splits(&view, window, cx).await.expect("editor overlays");
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_FILE_MENU").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |v, _| {
                v.onboarding.hydrate(true);
            });
            let window = w.window_handle();
            cx.spawn(async move |cx| {
                use crate::shell::Popup;
                let _repo = super::diff::open_smoke_diff(&view, cx).expect("diff fixture");
                view.update(cx, |v, cx| {
                    v.panel = crate::Panel::Files;
                    v.project.model.sidebar = true;
                    cx.notify();
                });
                cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
                let r = view.update(cx, |v, _| v.chrome.side_rect.expect("sidebar"));
                let position = point(px(r.x + 66.), px(r.y + r.h - 50.));
                window.update(cx, |_, w, cx| {
                    w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Right, position, click_count: 1,
                        modifiers: Default::default(), first_mouse: false,
                    }), cx);
                    w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Right, position, click_count: 1,
                        modifiers: Default::default(),
                    }), cx);
                }).expect("right click");
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                view.update(cx, |v, _| {
                    assert!(matches!(v.chrome.menu, Some((Popup::File, ..))));
                    v.diff.as_ref().expect("diff").check_overlay(1);
                    assert_eq!(v.chrome.file_target, Some((v.project.root.clone(), true)));
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["up"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("refresh"));
                    keys(w, cx, &["up"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("copyProjectPath"));
                    keys(w, cx, &["escape"]);
                }).expect("root menu");
                view.update(cx, |v, cx| {
                    v.chrome.file_target = Some((v.project.root.join("src"), true));
                    v.popup(Popup::File, 100., 80., cx);
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["up", "up", "up", "right", "down"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("copyAbsolutePath"));
                }).expect("open file submenu");
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                view.update(cx, |v, _| v.diff.as_ref().expect("diff").check_overlay(2));
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["left", "enter", "escape"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("copyPath"));
                    keys(w, cx, &["escape"]);
                    assert!(view.read(cx).chrome.menu.is_none());
                }).expect("file submenu");
                cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                view.update(cx, |v, _| v.diff.as_ref().expect("diff").check_overlay(0));
                view.update(cx, |v, cx| v.popup(Popup::DiffMore, 400., 180., cx));
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                view.update(cx, |v, _| v.diff.as_ref().expect("diff").check_overlay(1));
                window.update(cx, |_, w, cx| keys(w, cx, &["escape"])).expect("diff menu");
                println!("FILE_MENU_OK");
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_SESSION_MENU").is_some() {
        w.on_next_frame(move |w, cx| {
            let (active, other) = view.update(cx, |v, cx| {
                v.onboarding.hydrate(true);
                v.panel = crate::Panel::Sessions;
                let m = &mut v.project.model;
                m.sidebar = true;
                let active = m.create_session(crate::model::Agent::Codex, v.project.root.clone());
                let other = m.register_session(crate::model::Agent::Codex, v.project.root.clone());
                cx.notify();
                (active, other)
            });
            let window = w.window_handle();
            cx.spawn(async move |cx| {
                for action in ["escape", "pin", "rename"] {
                    cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                    let r = view.update(cx, |v, _| v.chrome.side_rect.expect("sidebar"));
                    let position = point(px(r.x + 66.), px(r.y + 92.));
                    window.update(cx, |_, w, cx| {
                        w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Right, position, click_count: 1,
                            modifiers: Default::default(), first_mouse: false,
                        }), cx);
                        w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Right, position, click_count: 1,
                            modifiers: Default::default(),
                        }), cx);
                    }).expect("right click");
                    cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                    view.update(cx, |v, _| {
                        assert!(matches!(v.chrome.menu, Some((crate::shell::Popup::Session(id), ..)) if id == other));
                        let m = &v.project.model;
                        assert_eq!(m.pane(m.active).tab().session, Some(active));
                    });
                    window.update(cx, |_, w, cx| match action {
                        "escape" => keys(w, cx, &["escape"]),
                        "pin" => drag(w, cx, r.x + 100., r.y + 97. + 2.5 * crate::ui::tokens::MENU_ITEM_H, 0., 0.),
                        _ => keys(w, cx, &["down", "down", "enter"]),
                    }).expect("menu action");
                    view.update(cx, |v, _| {
                        assert!(v.chrome.menu.is_none());
                        assert_eq!(v.project.model.session(other).expect("target").pinned, action != "escape");
                        assert!(!v.project.model.session(active).expect("active").pinned);
                        assert_eq!(v.chrome.project_form.is_some(), action == "rename");
                    });
                }
                window.update(cx, |_, w, cx| keys(w, cx, &["escape"])).expect("cancel");
                assert!(view.update(cx, |v, _| v.chrome.project_form.is_none()));
                use crate::shell::Popup;
                view.update(cx, |v, cx| {
                    let pane = v.project.model.active;
                    let tab = v.project.model.pane(pane).tab().id;
                    v.popup(Popup::Tab(pane, tab), 100., 80., cx);
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["shift-tab"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("closeTab"));
                    keys(w, cx, &["tab", "down", "enter"]);
                    assert!(view.read(cx).chrome.project_form.is_some());
                    keys(w, cx, &["escape"]);
                }).expect("tab navigation");
                println!("BASE_MENUS_OK");
                let aux = view.update(cx, |v, cx| {
                    v.open_aux_file_preview(v.project.root.join("sample.rs"),
                        crate::model::Preview::Loading, true, cx);
                    let id = v.chrome.docks.active_aux().expect("file").id;
                    v.popup(Popup::AuxTab(id), 100., 80., cx);
                    id
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["enter", "shift-tab"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("aux-tab-associated"));
                    keys(w, cx, &["up", "up", "up", "up", "enter"]);
                    assert!(view.read(cx).chrome.menu.is_none());
                    let tab = view.read(cx).chrome.docks.active_aux().expect("pinned file");
                    assert_eq!(tab.id, aux);
                    assert!(!tab.temporary);
                }).expect("auxiliary menu navigation");
                println!("AUX_PIN_OK");
                view.update(cx, |v, cx| {
                    v.popup(Popup::AuxTab(aux), 100., 80., cx);
                    v.chrome.docks.close_aux_tab(aux);
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["down"]);
                    assert!(view.read(cx).chrome.menu.is_none());
                }).expect("stale auxiliary target");
                view.update(cx, |v, cx| {
                    v.show_confirm(String::new(), None, String::new(), String::new(),
                        crate::confirm::ConfirmTone::Danger, |_, _, _| panic!("held Enter confirmed"), cx);
                });
                window.update(cx, |_, w, cx| {
                    w.dispatch_event(PlatformInput::KeyDown(gpui::KeyDownEvent {
                        keystroke: Keystroke::parse("enter").expect("enter"),
                        is_held: true, prefer_character_input: false,
                    }), cx);
                    assert!(view.read(cx).chrome.confirm.is_some());
                    keys(w, cx, &["escape"]);
                    assert!(view.read(cx).chrome.confirm.is_none());
                }).expect("held confirmation key");
                println!("AUX_MENU_OK");
                view.update(cx, |v, cx| v.open_aux_file_picker(cx));
                cx.background_executor().timer(std::time::Duration::from_millis(180)).await;
                window.update(cx, |_, w, cx| {
                    let picker = view.read(cx).chrome.quick.as_ref().expect("auxiliary picker");
                    assert!(!picker.workspace());
                    assert!(picker.input.focus_handle(cx).is_focused(w));
                    keys(w, cx, &["enter"]);
                    assert!(view.read(cx).chrome.quick.is_none());
                }).expect("empty auxiliary picker");
                view.update(cx, |v, cx| {
                    v.quick_open(cx);
                    let input = v.chrome.quick.as_ref().expect("workspace picker").input.clone();
                    input.update(cx, |i, cx| i.set("missing.rs:12 ", cx));
                });
                window.update(cx, |_, w, cx| {
                    keys(w, cx, &["enter"]);
                    assert!(view.read(cx).chrome.quick.as_ref().is_some_and(|q| q.workspace()));
                    keys(w, cx, &["escape"]);
                }).expect("pending file search");
                println!("FIND_TARGETS_OK");
                view.update(cx, |v, cx| v.popup(Popup::New, 100., 80., cx));
                for _ in 0..100 {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                    if view.update(cx, |v, _| v.chrome.new_agents.is_some()) {
                        break;
                    }
                }
                let expected = crate::launch::installed_agents();
                assert_eq!(view.update(cx, |v, _| v.chrome.new_agents.clone()), Some(expected));
                println!("MENU_KEYS_OK tab file new-agents");
                println!("SESSION_MENU_OK right-click inactive escape pin rename cancel");
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_SESSION_FEEDBACK").is_some() {
        w.on_next_frame(move |_, cx| {
            view.update(cx, |this, cx| {
                use crate::{hook_ingest::CliActivity, model::Agent};
                let root = this.project.root.clone();
                let project = crate::database::projects::key(&root);
                this.window_active = true;
                let model = &mut this.project.model;
                let left = model.create_session(Agent::Codex, root.clone());
                model.split(crate::layout::Axis::X);
                let hidden = model.create_session(Agent::Codex, root.clone());
                let right = model.create_session(Agent::Codex, root.clone());
                let uuid = |id| model.session(id).expect("session").session_uuid.clone();
                let (a, b, c) = (uuid(left), uuid(hidden), uuid(right));
                let event =
                    |id: &str, revision, state: &str, kind: &str| crate::hook_ingest::HookEvent {
                        emit_status: true,
                        emit_attention: false,
                        update: crate::hook_ingest_core::AgentStatusUpdate {
                            event_id: format!("{id}-{revision}"),
                            revision,
                            session_id: id.into(),
                            project_path: root.display().to_string(),
                            session_name: String::new(),
                            agent: "codex".into(),
                            state: state.into(),
                            event_type: Some(kind.into()),
                            created_at: crate::hook_ingest_core::now_ms(),
                            duration_ms: None,
                            agent_session_id: None,
                            metadata: Default::default(),
                        },
                    };
                for id in [&a, &b] {
                    this.apply_hook_event(
                        event(id, 1, "completed", "assistant_complete"),
                        project.clone(),
                        None,
                        cx,
                    );
                }
                assert!(!this.attention.contains_key(&a));
                assert!(!this.attention[&b].failed);
                for (rev, state) in [(2, "error"), (3, "running"), (1, "completed")] {
                    this.apply_hook_event(
                        event(&c, rev, state, "assistant_complete"),
                        project.clone(),
                        None,
                        cx,
                    );
                }
                let current = this.project.model.session(right).expect("right");
                assert_eq!(this.session_feedback(current, cx), Some(CliActivity::Error));
                assert_eq!(this.session_status[&c].revision, 3);
                this.apply_hook_event(event(&c, 4, "waiting", "waiting_input"), project, None, cx);
                assert!(!this.attention.contains_key(&c));
                this.window_active = false;
                this.project.model.resume(hidden);
                this.mark_active_session_read(cx);
                assert!(this.attention.contains_key(&b));
                this.window_active = true;
                this.mark_active_session_read(cx);
                assert!(this.attention.is_empty());
                let background = root.join("background");
                this.task_snapshots.insert(
                    background.clone(),
                    vec![crate::task_monitor::CachedTaskMeta {
                        session_id: right,
                        session_uuid: c.clone(),
                        agent: Agent::Codex,
                        label: "test".into(),
                    }],
                );
                for (activity, event, detail) in [
                    (CliActivity::Error, None, Some("start")),
                    (CliActivity::Error, Some("hook_error"), Some("hook")),
                    (CliActivity::Error, Some("error"), Some("error")),
                    (
                        CliActivity::Permission,
                        Some("permission_request"),
                        Some("permission"),
                    ),
                    (
                        CliActivity::WaitingInput,
                        Some("waiting_input"),
                        Some("input"),
                    ),
                    (CliActivity::Running, None, None),
                ] {
                    let status = this.session_status.get_mut(&c).expect("right status");
                    status.activity = activity;
                    status.last_event_type = event.map(str::to_owned);
                    let projects = this.collect_monitored_projects(cx);
                    let expected = this.feedback_tip(Agent::Codex, activity, &c);
                    for path in [&root, &background] {
                        let task = projects
                            .iter()
                            .find(|p| &p.root == path)
                            .and_then(|p| p.tasks.iter().find(|t| t.session_id == right))
                            .expect("monitored session");
                        let feedback = task.feedback.expect("session feedback");
                        assert_eq!(feedback.activity, activity);
                        assert_eq!(feedback.detail, detail);
                        assert_eq!(this.format_feedback_tip(task.agent, feedback), expected);
                    }
                }
                this.session_status.remove(&c);
                let projects = this.collect_monitored_projects(cx);
                assert!(projects
                    .iter()
                    .find(|p| p.is_current)
                    .and_then(|p| p.tasks.iter().find(|t| t.session_id == right))
                    .expect("idle session")
                    .feedback
                    .is_none());
                println!("GPUI session feedback smoke passed");
            });
            cx.quit();
        });
        return;
    }

    if std::env::var_os("KROSNA_SMOKE_RESTART").is_some() {
        w.on_next_frame(move |w, cx| {
            let window = w.window_handle();
            let id = view.update(cx, |this, cx| {
                let root = this.project.root.clone();
                let id = this.project.model.create_session(crate::model::Agent::PowerShell, root);
                this.launch(id, cx);
                id
            });
            cx.spawn(async move |cx| {
                let mut restarted = false;
                for _ in 0..150 {
                    cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                    let done = window.update(cx, |_, w, cx| view.update(cx, |this, cx| {
                        let term = this.terminal(id).expect("session terminal");
                        if term.read(cx).status != crate::terminal::Status::Live {
                            return false;
                        }
                        let pane = this.project.model.active;
                        let tab = this.project.model.pane(pane).tab().id;
                        if restarted {
                            this.tab_action(pane, tab, "closeTab", w, cx);
                            assert!(this.chrome.confirm.is_none());
                            assert!(this.terminal(id).is_none());
                            assert!(!this.project.model.pane(pane).tabs.iter().any(|t| t.session == Some(id)));
                            return true;
                        }
                        let old = term.entity_id();
                        this.tab_action(pane, tab, "restartSession", w, cx);
                        assert!(this.chrome.confirm.is_none());
                        let new = this.terminal(id).expect("replacement").entity_id();
                        assert_ne!(old, new);
                        this.tab_action(pane, tab, "restartSession", w, cx);
                        assert_eq!(this.terminal(id).expect("starting").entity_id(), new);
                        restarted = true;
                        false
                    })).expect("restart window");
                    if done {
                        println!("GPUI_RESTART_OK");
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                }
                eprintln!("restart timeout");
                std::process::exit(1);
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_WORKTREE_PICKER").is_some() {
        let window = w.window_handle();
        w.on_next_frame(move |_, cx| {
            cx.spawn(async move |cx| {
                crate::branch_picker::smoke_worktrees(view, window, cx).await;
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_BRANCH_PICKER").is_some() {
        let window = w.window_handle();
        w.on_next_frame(move |_, cx| {
            cx.spawn(async move |cx| {
                crate::branch_picker::smoke(view, window, cx).await;
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_STATUS_BRANCH").is_some() {
        use crate::shell::{MenuTrigger, Popup};
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.onboarding.hydrate(true);
                this.tools.git = Some(crate::git::Snapshot {
                    branch: "feature/long-branch-name-for-status-bar".into(),
                    ahead: 12,
                    behind: 3,
                    ..Default::default()
                });
                assert!(this.git_branch_counts(cx).is_some());
                // 打开菜单后可从实际绘制的触发区定位底栏入口。
                this.popup(Popup::GitActions, 80., 80., cx);
            });
            w.on_next_frame(move |w, cx| {
                let point = view.read(cx).chrome.menu_regions.borrow().iter()
                    .find(|(_, trigger)| matches!(trigger, MenuTrigger::Branches(true)))
                    .expect("status branch trigger").0.center();
                drag(w, cx, point.x.into(), point.y.into(), 0., 0.);
                assert!(matches!(view.read(cx).chrome.menu,
                    Some((Popup::Branches { above_status: true }, ..))));
                w.on_next_frame(move |w, cx| {
                    keys(w, cx, &["escape"]);
                    assert!(view.read(cx).chrome.menu.is_none());
                    view.update(cx, |this, cx| {
                        this.tools.git = Some(crate::git::Snapshot::default());
                        assert!(this.git_branch_counts(cx).is_none());
                    });
                    println!("STATUS_BRANCH_OK");
                    cx.quit();
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_GIT_MORE").is_some() {
        use crate::shell::Popup;
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.onboarding.hydrate(true);
                this.project.model.sidebar = true;
                this.panel = super::Panel::Git;
                this.tools.git = Some(crate::git::Snapshot {
                    branch: "main".into(),
                    branches: vec!["main".into()],
                    remotes: vec![("origin".into(), "test".into(), "test".into())],
                    remote_branches: vec!["origin/main".into()],
                    ..Default::default()
                });
                this.tools.git_busy = false;
                cx.notify();
            });
            w.on_next_frame(move |w, cx| {
                let side = view.read(cx).chrome.side_rect.expect("Git sidebar");
                let x = side.x + side.w - 30.;
                let y = side.y + 28.;
                drag(w, cx, x, y, 0., 0.);
                assert!(matches!(view.read(cx).chrome.menu, Some((Popup::GitMore, ..))));
                w.on_next_frame(move |w, cx| {
                    keys(w, cx, &["down", "down"]);
                    assert_eq!(view.read(cx).chrome.menu_key, Some("gitAddRemote"));
                    keys(w, cx, &["up", "up", "enter"]);
                    assert!(view.read(cx).tools.remote_form.is_some());
                    assert!(view.read(cx).chrome.menu.is_none());
                    w.on_next_frame(move |w, cx| {
                        keys(w, cx, &["escape"]);
                        assert!(view.read(cx).tools.remote_form.is_none());
                        w.on_next_frame(move |w, cx| {
                            drag(w, cx, x, y, 0., 0.);
                            w.on_next_frame(move |w, cx| {
                                let (_, left, top) = view.read(cx).chrome.menu.expect("Git menu");
                                drag(w, cx, left + 40., top + 3. * crate::ui::tokens::MENU_ITEM_H + 60., 0., 0.);
                                assert!(view.read(cx).tools.remote_form.is_some());
                                w.on_next_frame(move |w, cx| {
                                    keys(w, cx, &["tab", "escape"]);
                                    assert!(view.read(cx).tools.remote_form.is_none());
                                    view.update(cx, |this, _| {
                                        let repo = this.tools.git.as_mut().expect("Git repo");
                                        repo.target = Some(("origin".into(), "refs/heads/main".into()));
                                        repo.upstream = Some("origin/main".into());
                                        repo.upstream_matches_head = true;
                                    });
                                    w.on_next_frame(move |w, cx| {
                                        drag(w, cx, x, y, 0., 0.);
                                        w.on_next_frame(move |w, cx| {
                                            let (_, left, top) = view.read(cx).chrome.menu.expect("Git menu");
                                            drag(w, cx, left + 40., top + 20., 0., 0.);
                                            let state = view.read(cx);
                                            assert!(state.chrome.menu.is_none());
                                            assert!(state.chrome.confirm.is_none());
                                            assert!(matches!(state.tools.git_active, Some(crate::git::Action::Fetch)));
                                            println!("GIT_MORE_OK");
                                            cx.quit();
                                        });
                                    });
                                });
                            });
                        });
                    });
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_COMMIT").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.onboarding.hydrate(true);
                this.project.model.sidebar = true;
                this.panel = super::Panel::Git;
                this.tools.git = Some(crate::git::Snapshot::default());
                // 抓取失败时提交框仍应位于原处。
                this.git_error_toast(
                    &crate::git::Action::Fetch,
                    "fatal: unable to access remote\nFailed to connect to server",
                    cx,
                );
                cx.notify();
            });
            w.on_next_frame(move |w, cx| {
                drag(w, cx, 120., 138., 0., 0.);
                w.on_next_frame(move |w, cx| {
                    let input = view.read(cx).commit_input().clone();
                    assert!(input.focus_handle(cx).is_focused(w));
                    keys(w, cx, &["a", "enter", "b", "escape"]);
                    assert_eq!(input.read(cx).text(), "a\nb");
                    w.on_next_frame(move |w, cx| {
                        assert!(!input.focus_handle(cx).is_focused(w));
                        drag(w, cx, 120., 170., 0., 0.);
                        w.on_next_frame(move |w, cx| {
                            assert!(input.focus_handle(cx).is_focused(w));
                            keys(w, cx, &["c"]);
                            assert_eq!(input.read(cx).text(), "a\nbc");
                            let side = view.read(cx).chrome.side_rect.expect("Git sidebar");
                            drag(w, cx, side.x + side.w - 24., 230., 0., 0.);
                            w.on_next_frame(move |w, cx| {
                                assert!(matches!(view.read(cx).chrome.menu,
                                    Some((crate::shell::Popup::GitActions, ..))));
                                view.update(cx, |this, _| {
                                    let repo = this.tools.git.as_mut().expect("test repo");
                                    *repo = crate::git::Snapshot::default();
                                    repo.target = Some(("origin".into(), "refs/heads/main".into()));
                                    repo.worktree = Some([7; 32]);
                                    repo.changes.push(crate::git::Change {
                                        path: "a".into(), staged: false, code: 'M',
                                    });
                                });
                                keys(w, cx, &["down", "down"]);
                                assert_eq!(view.read(cx).chrome.menu_key, Some("gitCommitAndPush"));
                                keys(w, cx, &["escape"]);
                                assert!(view.read(cx).chrome.menu.is_none());
                                w.on_next_frame(move |w, cx| {
                                    drag(w, cx, 120., 170., 0., 0.);
                                    w.on_next_frame(move |w, cx| {
                                        assert!(input.focus_handle(cx).is_focused(w));
                                        check_commit_shortcuts(w, cx, &view);
                                        println!("GIT_COMMIT_INPUT_OK");
                                        cx.quit();
                                    });
                                });
                            });
                        });
                    });
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_NOTIFICATIONS").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.action(crate::style::Command::Settings, cx);
                this.select_settings_section("notifications", cx);
                this.project.preferences.notifications.remote_enabled = true;
                cx.notify();
            });
            w.on_next_frame(move |w, cx| {
                view.update(cx, |this, cx| {
                    assert_eq!(this.tools.prefs, "notifications");
                    this.open_webhook_modal(false, cx);
                });
                w.on_next_frame(move |w, cx| {
                    let modal = view.read(cx).tools.notif_state.modal.as_ref().expect("webhook");
                    assert!(modal.webhook.read(cx).secret && modal.secret.read(cx).secret);
                    keys(w, cx, &["tab", "escape"]);
                    assert!(!view.read(cx).tools.notif_state.modal_open());
                    view.update(cx, |this, cx| {
                        this.project.preferences.notifications.remote_enabled = false;
                        this.open_webhook_modal(true, cx);
                    });
                    w.on_next_frame(move |w, cx| {
                        keys(w, cx, &["escape"]);
                        assert!(!view.read(cx).tools.notif_state.modal_open());
                        assert!(!view.read(cx).project.preferences.notifications.remote_enabled);
                        println!("NOTIFICATIONS_SETTINGS_OK");
                        cx.quit();
                    });
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_USAGE").is_some() {
        w.on_next_frame(move |_, cx| {
            cx.spawn(async move |cx| {
                let start = std::time::Instant::now();
                let mut visible = false;
                loop {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                    if view.update(cx, |this, _| {
                        if !visible && this.usage.scale != [0; 3] {
                            println!("USAGE_VISIBLE {:?}", start.elapsed());
                            visible = true;
                        }
                        !this.refreshing && this.usage_checked.is_some() && !this.usage.timestamp.is_empty()
                    }) {
                        println!("USAGE_READY {:?}", start.elapsed());
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                    assert!(start.elapsed().as_secs() < 60, "usage did not load");
                }
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_VOICE").is_some() {
        crate::voice::smoke(w, view);
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_PROJECT_MENU").is_some() {
        w.on_next_frame(move |w, cx| {
            drag(w, cx, 166., 20., 0., 0.);
            view.update(cx, |this, cx| {
                // 同时渲染当前项目的编辑按钮和最近项目的移除按钮。
                this.recent = (0..20).map(|i| this.project.root.join(format!("recent-{i}"))).collect();
                cx.notify();
            });
            w.on_next_frame(move |w, cx| {
                assert!(matches!(
                    view.read(cx).chrome.menu,
                    Some((crate::shell::Popup::Projects, ..))
                ));
                keys(w, cx, &["end", "home", "up", "down", "escape"]);
                assert!(view.read(cx).chrome.menu.is_none());
                w.on_next_frame(move |w, cx| {
                    drag(w, cx, 166., 20., 0., 0.);
                    w.on_next_frame(move |w, cx| {
                        assert!(view.read(cx).chrome.menu.is_some());
                        drag(w, cx, 620., 120., 0., 0.);
                        assert!(view.read(cx).chrome.menu.is_none());
                        println!("PROJECT_MENU_OK");
                        cx.quit();
                    });
                });
            });
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_STATUS_CENTER").is_some() {
        let window = w.window_handle();
        w.on_next_frame(move |_, cx| {
            cx.spawn(async move |cx| {
                crate::status_bar::smoke(&view, window, cx).await;
                crate::status_bar::smoke_markdown(&view, window, cx).await.expect("Markdown status");
                let _ = cx.update(|cx| cx.quit());
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_PICTURE").is_some() {
        crate::documents::picture::smoke(w, view);
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_HISTORY").is_some() {
        crate::terminal::recovery::smoke(w, view);
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_EXPLORER").is_some() {
        w.on_next_frame(move |_, cx| {
            view.update(cx, |this, cx| {
                this.action(crate::style::Command::Settings, cx);
                this.tools.prefs = "general";
                cx.notify();
            });
            cx.spawn(async move |cx| {
                for _ in 0..50 {
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                    if view.update(cx, |this, _| this.smoke_explorer_menu()) {
                        println!("EXPLORER_MENU_OK");
                        let _ = cx.update(|cx| cx.quit());
                        return;
                    }
                }
                panic!("Explorer menu read timed out");
            }).detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_SETTINGS_SECTIONS").is_some() {
        w.on_next_frame(move |w, cx| {
            w.resize(gpui::size(px(820.), px(640.)));
            view.update(cx, |this, cx| {
                this.action(crate::style::Command::Settings, cx)
            });
            cx.spawn(async move |cx| {
                for language in 0..crate::style::LOCALES.len() {
                    for key in ["hooks", "skills", "voiceRecognition", "network", "about"] {
                        view.update(cx, |this, cx| {
                            this.project.language = language;
                            this.labels = crate::style::locale(language);
                            let prefs = &this.labels["prefs"];
                            let titles = match key {
                                "voiceRecognition" => vec![
                                    &prefs[key]["layout"]["recognition"],
                                    &prefs[key]["polishingLabel"],
                                ],
                                "network" => vec![&prefs[key]["connectivityTitle"]],
                                "about" => vec![&prefs[key]["softwareInfo"]],
                                _ => vec![&prefs["menu"][key]],
                            };
                            let search = this.tools.field().expect("settings search").clone();
                            this.tools.prefs = "general";
                            for title in titles {
                                let query = title.as_str().expect("section title");
                                assert!(!query.is_empty());
                                search.update(cx, |s, cx| s.set(query, cx));
                                assert_eq!(this.current_settings_key(cx), key, "{query}");
                            }
                            search.update(cx, |s, cx| s.set("", cx));
                            if key == "network" {
                                this.tools.network.running.clear();
                                if language == 1 {
                                    this.tools
                                        .network
                                        .running
                                        .insert(crate::network_proxy::TestTarget::ALL[0]);
                                }
                            }
                            this.select_settings_section(key, cx);
                        });
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(350))
                            .await;
                        assert_eq!(view.read_with(cx, |this, _| this.tools.prefs), key);
                        println!("SETTINGS_SECTION_OK {language} {key}");
                    }
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        return;
    }
    if std::env::var_os("KROSNA_SMOKE_ABOUT").is_some() {
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                this.action(crate::style::Command::Settings, cx);
                this.tools.prefs = "about";
                cx.notify();
            });
            w.on_next_frame(|_, cx| {
                assert!(ABOUT_PAINTED.load(std::sync::atomic::Ordering::Relaxed));
                println!("ABOUT_FIRST_PAINT_OK");
                cx.quit();
            });
        });
        return;
    }
    w.on_next_frame(move |w, cx| {
        let height=f32::from(w.viewport_size().height);
        drag(w,cx,24.,height-super::layout::STATUS-28.,0.,0.);
        assert!(matches!(view.read(cx).chrome.menu,Some((crate::shell::Popup::Prefs(_), ..))));
        keys(w,cx,&["right","escape"]);
        assert!(view.read(cx).chrome.menu.is_some());
        keys(w,cx,&["down","right","home","enter"]);
        assert_eq!(view.read(cx).project.language,1);
        assert!(view.read(cx).chrome.menu.is_some());
        keys(w,cx,&["escape"]);
        assert!(view.read(cx).chrome.menu.is_none());
        println!("QUICK_SETTINGS_OK two-level keyboard language escape");
        // 等遮罩从命中测试树移除后，再验证底层侧栏拖动。
        assert!(!w.dispatch_keystroke(Keystroke::parse("ctrl-l").expect("ctrl-l"), cx));
        super::shortcuts::smoke(&view, w, cx);
        check_menu_switch(w, cx, view);
    });
}

fn check_commit_shortcuts(w: &mut Window, cx: &mut App, view: &Entity<Workbench>) {
    view.update(cx, |this, cx| {
        let repo = this.tools.git.as_mut().expect("test repo");
        *repo = crate::git::Snapshot::default();
        repo.target = Some(("origin".into(), "refs/heads/main".into()));
        repo.ahead = 2;
        this.tools.git_busy = false;
        this.tools.git_active = None;
        cx.notify();
    });
    // 干净工作区的主按钮为推送，但提交快捷键绝不能触发远程操作。
    keys(w, cx, &["ctrl-enter"]);
    assert!(view.read(cx).chrome.confirm.is_none());
    view.update(cx, |this, cx| {
        let repo = this.tools.git.as_mut().expect("test repo");
        repo.worktree = Some([7; 32]);
        repo.changes.push(crate::git::Change {
            path: "a".into(),
            staged: false,
            code: 'M',
        });
        this.tools.git_busy = false;
        this.tools.git_active = None;
        cx.notify();
    });
    keys(w, cx, &["ctrl-enter"]);
    assert!(view.read(cx).chrome.confirm.is_none());
    assert!(view.read(cx).tools.git_busy);
    view.update(cx, |this, cx| {
        this.epoch = this.epoch.wrapping_add(1);
        this.tools.git_busy = false;
        this.tools.git_active = None;
        this.tools.page = Some(crate::style::Command::Git);
        cx.notify();
    });
    keys(w, cx, &["ctrl-enter"]);
    assert!(view.read(cx).chrome.confirm.is_none());
    view.update(cx, |this, cx| {
        let repo = this.tools.git.as_mut().expect("test repo");
        repo.changes[0].staged = true;
        repo.blocked = true;
        cx.notify();
    });
    keys(w, cx, &["ctrl-enter"]);
    assert!(view.read(cx).chrome.confirm.is_none());
    view.update(cx, |this, cx| {
        this.tools.git.as_mut().expect("test repo").blocked = false;
        cx.notify();
    });
    keys(w, cx, &["ctrl-enter"]);
    assert_eq!(
        view.read(cx).chrome.confirm.as_ref().expect("panel").title,
        view.read(cx).t("gitCommit")
    );
    keys(w, cx, &["escape"]);
}

fn check_menu_switch(w: &mut Window, cx: &mut App, view: Entity<Workbench>) {
    use crate::shell::Popup;
    let y = f32::from(w.viewport_size().height) - super::layout::STATUS - 28.;
    view.update(cx, |this, cx| {
        this.popup(Popup::Prefs(Default::default()), 0., 0., cx);
        this.chrome.close_dialog = Some(false);
    });
    w.on_next_frame(move |w, cx| {
        keys(w, cx, &["escape"]);
        assert!(view.read(cx).chrome.close_dialog.is_none());
        assert!(matches!(
            view.read(cx).chrome.menu,
            Some((Popup::Prefs(_), ..))
        ));
        w.on_next_frame(move |w, cx| {
            drag(w, cx, 164., 18., 0., 0.);
            assert!(matches!(
                view.read(cx).chrome.menu,
                Some((Popup::Projects, ..))
            ));
            w.on_next_frame(move |w, cx| {
                drag(w, cx, 24., y, 0., 0.);
                assert!(matches!(
                    view.read(cx).chrome.menu,
                    Some((Popup::Prefs(_), ..))
                ));
                w.on_next_frame(move |w, cx| {
                    drag(w, cx, 24., y, 0., 0.);
                    assert!(view.read(cx).chrome.menu.is_none());
                    view.update(cx, |this, cx| this.popup(Popup::Projects, 108., 42., cx));
                    w.on_next_frame(move |w, cx| {
                        let sidebar = view.read(cx).project.model.sidebar;
                        drag(w, cx, 22., 68., 0., 0.);
                        assert!(view.read(cx).chrome.menu.is_none());
                        assert_eq!(view.read(cx).project.model.sidebar, sidebar);
                        println!("MENU_SWITCH_OK close-escape settings projects toggle outside");
                        run_workspace(w, view);
                    });
                });
            });
        });
    });
}

fn check_launch_layout(w: &mut Window, cx: &mut App, view: Entity<Workbench>, index: usize) {
    let languages = crate::style::LOCALES.len();
    let layouts = languages * crate::style::THEMES.len();
    if index == layouts {
        // 展开启动命令，再用相同的主题和语言组合检查长短命令。
        let bounds = view.read(cx).chrome.launch.as_ref().expect("launcher").scroll.bounds();
        drag(w, cx, f32::from(bounds.left()) + 60., f32::from(bounds.bottom()) - 23., 0., 0.);
        w.on_next_frame(move |w, cx| {
            let expanded = view.read(cx).chrome.launch.as_ref().expect("launcher").scroll.bounds();
            assert!(expanded.size.height > bounds.size.height);
            check_launch_layout(w, cx, view, index + 1);
        });
        return;
    }
    if index == layouts * 2 + 1 {
        keys(w, cx, &["escape"]);
        assert!(view.read(cx).chrome.launch.is_none());
        keys(w, cx, &["ctrl-n"]);
        assert!(view.read(cx).chrome.launch.is_some());
        w.on_next_frame(move |w, cx| {
            drag(w, cx, 20., 120., 0., 0.);
            assert!(view.read(cx).chrome.launch.is_none());
            println!("LAUNCH_OK {layouts} layouts collapsed expanded escape reopen outside");
            cx.quit();
        });
        return;
    }
    view.update(cx, |this, cx| {
        let layout = if index > layouts { index - layouts - 1 } else { index };
        this.theme = crate::style::Theme::load(layout / languages);
        this.labels = crate::style::locale(layout % languages);
        cx.notify();
    });
    w.on_next_frame(move |w, cx| {
        let scroll = &view.read(cx).chrome.launch.as_ref().expect("launcher").scroll;
        let bounds = scroll.bounds();
        assert!(bounds.size.height > px(0.) && bounds.bottom() < w.viewport_size().height);
        assert_eq!(scroll.max_offset(), point(px(0.), px(0.)), "layout {index}");
        // 展开时先选持久运行，再切换到完全访问，覆盖两行命令回到一行的情况。
        let y = f32::from(bounds.top()) + 96.;
        if index > layouts {
            drag(w, cx, f32::from(bounds.right()) - 170., y, 0., 0.);
            w.on_next_frame(move |w, cx| {
                let launch = view.read(cx).chrome.launch.as_ref().expect("launcher");
                assert_eq!(launch.mode_override(), Some(crate::agent_options::PermissionMode::Auto));
                assert_eq!(launch.scroll.bounds(), bounds, "persistent layout {index}");
                check_launch_modes(w, cx, view, index);
            });
        } else {
            check_launch_modes(w, cx, view, index);
        }
    });
}

fn check_launch_modes(w: &mut Window, cx: &mut App, view: Entity<Workbench>, index: usize) {
    let bounds = view.read(cx).chrome.launch.as_ref().expect("launcher").scroll.bounds();
    let y = f32::from(bounds.top()) + 96.;
    drag(w, cx, f32::from(bounds.right()) - 64., y, 0., 0.);
    w.on_next_frame(move |w, cx| {
        use crate::agent_options::PermissionMode;
        let launch = view.read(cx).chrome.launch.as_ref().expect("launcher");
        assert_eq!(launch.mode_override(), Some(PermissionMode::Yolo));
        assert_eq!(launch.scroll.bounds(), bounds, "full access layout {index}");
        drag(w, cx, f32::from(bounds.left()) + 180., y, 0., 0.);
        w.on_next_frame(move |w, cx| {
            let launch = view.read(cx).chrome.launch.as_ref().expect("launcher");
            assert_eq!(launch.mode_override(), Some(PermissionMode::Manual));
            assert_eq!(launch.scroll.bounds(), bounds, "manual layout {index}");
            check_launch_layout(w, cx, view, index + 1);
        });
    });
}

fn check_select(
    w: &Window,
    cx: &mut App,
    view: Entity<Workbench>,
    done: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    view.update(cx, |this, cx| {
        let l = this.chrome.launch.as_mut().expect("launcher");
        l.agent = crate::model::Agent::Codex;
        l.installed = Some(vec![l.agent]);
        cx.notify();
    });
    w.on_next_frame(move |w, cx| {
        let x = f32::from(w.viewport_size().width) / 2.;
        // 从正文顶端定位智能体选择器，不受预设换行影响。
        let bounds = view.read(cx).chrome.launch.as_ref().expect("launcher").scroll.bounds();
        let y = f32::from(bounds.top()) + 38.;
        drag(w, cx, x, y, 0., 0.);
        assert!(view.read(cx).chrome.launch.as_ref().expect("launcher").open);
        w.on_next_frame(move |w, cx| {
            // 第二次按下与松开之间留一帧，覆盖外部按下先收起、松开又展开的情况。
            let position = point(px(x), px(y));
            w.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    modifiers: Default::default(),
                    first_mouse: false,
                }),
                cx,
            );
            w.on_next_frame(move |w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        click_count: 1,
                        modifiers: Default::default(),
                    }),
                    cx,
                );
                assert!(!view.read(cx).chrome.launch.as_ref().expect("launcher").open);
                drag(w, cx, x, y, 0., 0.);
                assert!(view.read(cx).chrome.launch.as_ref().expect("launcher").open);
                w.on_next_frame(move |w, cx| {
                    drag(w, cx, 20., 120., 0., 0.);
                    assert!(!view.read(cx).chrome.launch.as_ref().expect("launcher").open);
                    w.on_next_frame(move |w, cx| {
                        drag(w, cx, x, y, 0., 0.);
                        assert!(view.read(cx).chrome.launch.as_ref().expect("launcher").open);
                        keys(w, cx, &["escape"]);
                        assert!(!view.read(cx).chrome.launch.as_ref().expect("launcher").open);
                        println!("SELECT_OK toggle reopen outside escape");
                        done(w, cx);
                    });
                });
            });
        });
    });
}

fn run_workspace(w: &Window, view: Entity<Workbench>) {
    w.on_next_frame(move |w, cx| {
        let edge = super::layout::RAIL + view.read(cx).project.model.width;
        drag(w, cx, edge, 160., 56., 0.);
        assert_eq!(view.read(cx).project.model.width, 304.);
        keys(
            w,
            cx,
            &["ctrl-t", "ctrl-tab", "ctrl-r", "ctrl-d", "ctrl-k"],
        );
        w.on_next_frame(move |w, cx| {
            let this = view.read(cx);
            assert_eq!(this.project.model.panes.len(), 3);
            assert_eq!(this.project.model.panes[0].tabs.len(), 2);
            assert_eq!(this.project.model.panes[0].selected, 0);
            assert_eq!(this.project.palette, 3);
            assert_eq!(this.project.language, 1);
            let size = w.viewport_size();
            let frame = |this: &Workbench| {
                this.project.model.tree.frame(
                    size.width.into(),
                    size.height.into(),
                    Some(this.project.model.width),
                )
            };
            let before = frame(this);
            let bar = before.handles[2].bar;
            drag(w, cx, bar.x + 40., bar.y + bar.h / 2., 0., 35.);
            assert_eq!(frame(view.read(cx)).handles[2].bar.y, bar.y + 35.);
            drag(w, cx, 22., 68., 0., 0.);
            assert!(!view.read(cx).project.model.sidebar);
            keys(w, cx, &["ctrl-w", "ctrl-b", "ctrl-j"]);
            assert!(view.read(cx).chrome.docks.open[1]);
            keys(w, cx, &["ctrl-j"]);
            assert!(!view.read(cx).chrome.docks.open[1]);
            view.update(cx, |this, cx| this.action(crate::style::Command::Pane, cx));
            w.on_next_frame(move |w, cx| {
                let this = view.read(cx);
                assert_eq!(this.project.model.panes.len(), 2);
                assert!(this.project.model.sidebar);
                assert_eq!(this.project.model.active, this.project.model.panes[1].id);
                keys(w,cx,&["ctrl-n"]);
                check_select(w, cx, view.clone(), move |w,cx|{
                    assert!(view.read(cx).chrome.launch.is_some());
                    view.update(cx,|this,_|{let l=this.chrome.launch.as_mut().expect("launcher");l.agent=crate::model::Agent::PowerShell;l.installed=Some(vec![l.agent]);});
                    keys(w,cx,&["enter"]);
                    view.update(cx,|this,cx|{
                        assert_eq!(this.project.model.sessions.len(),1);assert_eq!(this.project.model.sessions[0].agent,crate::model::Agent::PowerShell);
                        let root=this.project.root.clone();
                        let id=this.project.model.sessions[0].id;
                        let pane=this.project.model.active;
                        let tab=this.project.model.pane(pane).tab().id;
                        this.project.model.open(None);
                        this.tab_action(pane,tab,"pinSession",w,cx);
                        this.tab_action(pane,tab,"renameSession",w,cx);
                        let form=this.chrome.project_form.as_ref().expect("rename");
                        form.input.update(cx,|field,cx|field.set("  menu test  ",cx));
                        this.submit_project(cx);
                        this.tab_action(pane,tab,"closeOtherTabs",w,cx);
                        assert_eq!(this.project.model.pane(pane).tabs.len(),1);
                        if let Some(parent)=root.parent(){
                            this.switch(parent.to_owned(),cx);
                            assert!(this.project.model.sessions.is_empty());
                        }
                        this.switch(root,cx);
                        assert!(this.failure.is_none(),"{:?}",this.failure);
                        let m=&this.project.model;
                        assert_eq!(m.panes.len(),2);
                        assert_eq!(m.pane(m.active).tab().session,Some(id));
                        assert!(m.history_sessions().next().is_none(), "shell leaked into history");
                        let saved=m.session(id).expect("session");
                        assert!(saved.pinned);
                        assert_eq!(saved.title,"menu test");
                        println!("TAB_MENU_OK rename pin close-others persist");
                        assert_eq!(m.width,304.);
                        assert_eq!(this.project.palette,3);
                        this.popup(crate::shell::Popup::Tab(pane,tab),100.,80.,cx);
                    });

                    w.on_next_frame(move |w,cx|{
                        drag(w,cx,150.,122.,0.,0.);
                        assert!(view.read(cx).chrome.menu.is_none());
                        assert!(view.read(cx).chrome.project_form.is_some());
                        keys(w,cx,&["escape"]);
                        assert!(view.read(cx).chrome.project_form.is_none());
                        keys(w,cx,&["ctrl-shift-p"]);
                        assert!(view.read(cx).chrome.menu.is_some());
                        w.on_next_frame(move|w,cx|{
                        keys(w,cx,&["escape"]);
                        w.on_next_frame(move|w,cx|{
                        assert!(view.read(cx).chrome.menu.is_none());
                        assert!(view.read(cx).database.recent().is_ok_and(|paths|paths.contains(&view.read(cx).project.root)));
                        assert!(!view.read(cx).recent.contains(&view.read(cx).project.root));
                        let term=view.read(cx).active_terminal().expect("live terminal").clone();
                        assert!(term.focus_handle(cx).is_focused(w));
                        keys(w,cx,&["ctrl-shift-f"]);
                        w.on_next_frame(move |w,cx| {
                            assert!(matches!(view.read(cx).tools.page, Some(crate::style::Command::Search)));
                            assert!(!term.focus_handle(cx).is_focused(w));
                            keys(w,cx,&["escape"]);
                            w.on_next_frame(move |w,cx| {
                                assert!(term.focus_handle(cx).is_focused(w));
                        term.update(cx,|t,cx|{
                            t.replace_and_mark_text_in_range(None,"中文",None,w,cx);
                            assert_eq!(t.marked_text_range(w,cx),Some(0..2));
                            t.unmark_text(w,cx);
                            t.replace_text_in_range(None,"Write-Output ('GPUI-'+'中文-OK')",w,cx);
                        });
                        keys(w,cx,&["enter"]);
                        let window=w.window_handle();
                        cx.spawn(async move|cx|{
                            for _ in 0..120{
                                cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                                if term.update(cx,|t,_|t.contains_output("GPUI-中文-OK")){
                                    crate::status_bar::smoke(&view,window,cx).await;
                                    crate::terminal::paste::smoke(&view,&term,window,cx).await.expect("terminal paste and drop");
                                    check_terminal_link(&view,&term,window,cx).await.expect("terminal link flow");
                                    check_settings(&view, window, cx).await;
                                    check_explorer(&view,window,cx).await.expect("explorer gestures");
                                    check_splits(&view,window,cx).await.expect("native split editors");
                                    super::quick_commands::smoke(&view,window,cx).await.expect("quick command runner");
                                    super::diff::smoke(&view,cx).await.expect("native diff");
                                    println!("GPUI_NATIVE_OK large-save four-panes native-editor-tabs-save explorer-marquee drag-drop watcher native-diff image-diff keyboard tabs split resize theme locale sidebar projects sessions sqlite search-focus IME PowerShell");
                                    let _=cx.update(|cx|cx.quit());return
                                }
                            }
                            eprintln!("PTY echo timeout");std::process::exit(1);
                        }).detach();
                        });
                        });
                            });
                        });
                    });
                });
            });
        });
    });
}

async fn check_terminal_link(
    view: &Entity<Workbench>,
    term: &Entity<crate::terminal::Terminal>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = view.update(cx, |v, _| v.project.root.clone());
    window.update(cx, |_, w, cx| {
        term.update(cx, |t, cx| t.smoke_agent_drag(w, cx));
    })?;
    let picture = tempfile::Builder::new()
        .prefix("link-")
        .suffix(".png")
        .tempfile_in(&root)?;
    std::fs::write(
        picture.path(),
        include_bytes!("../../assets/icons/64x64.png"),
    )?;
    let position = term.update(cx, |t, cx| {
        cx.notify();
        t.smoke_link(&picture.path().file_name().expect("image").to_string_lossy())
    });
    let delay = || std::time::Duration::from_millis(40);
    cx.background_executor().timer(delay()).await;
    window.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }),
            cx,
        );
    })?;
    for _ in 0..40 {
        cx.background_executor().timer(delay()).await;
        if view.update(cx, |v, _| v.chrome.links.hover.is_some()) {
            break;
        }
    }
    assert!(
        view.update(cx, |v, _| v.chrome.links.hover.is_some()),
        "hover image"
    );
    window.update(cx, |_, w, cx| {
        drag(w, cx, position.x.into(), position.y.into(), 40., 0.)
    })?;
    cx.background_executor()
        .timer(std::time::Duration::from_millis(380))
        .await;
    assert!(
        view.update(cx, |v, _| !v.chrome.links.visible()
            && v.chrome.links.hover.is_none()),
        "drag should only select text"
    );
    println!("TERMINAL_HOVER_OK image drag-selection");
    let selected = term.update(cx, |t, _| t.selected_text().expect("drag selection"));
    for action in ["escape", "ask", "outside", "find", "select"] {
        let ask = matches!(action, "ask" | "outside");
        if ask && std::env::var_os("KROSNA_SMOKE_QUESTION").is_none() {
            continue;
        }
        window.update(cx, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            }), cx);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Right,
                position,
                click_count: 1,
                modifiers: Default::default(),
            }), cx);
        })?;
        cx.background_executor().timer(delay()).await;
        assert!(view.update(cx, |v, _| v.chrome.links.visible()));
        assert_eq!(term.update(cx, |t, _| t.selected_text()), Some(selected.clone()));
        window.update(cx, |_, w, cx| {
            if action == "outside" {
                let size = w.viewport_size();
                let (x, y, _, height) = crate::terminal_links::context_menu::menu_bounds(
                    position, size.width.into(), size.height.into(),
                );
                let row = crate::ui::tokens::MENU_ITEM_H;
                w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x + 40.), px(y + height - 14. - 1.5 * row)),
                    pressed_button: None,
                    modifiers: Default::default(),
                }), cx);
            } else if ask {
                keys(w, cx, &["up", "up", "right"]);
            } else if action == "find" {
                keys(w, cx, &["up", "enter"]);
            } else if action == "escape" {
                keys(w, cx, &["escape"]);
            } else {
                let row = crate::ui::tokens::MENU_ITEM_H;
                let size = w.viewport_size();
                let (x, y, _, height) = crate::terminal_links::context_menu::menu_bounds(
                    position, size.width.into(), size.height.into(),
                );
                drag(w, cx, x + 30., y + height - 23. - 2.5 * row, 0., 0.);
            }
        })?;
        cx.background_executor().timer(delay()).await;
        if ask {
            for _ in 0..40 {
                window.update(cx, |_, w, cx| keys(w, cx, &["enter"]))?;
                cx.background_executor().timer(delay()).await;
                if view.update(cx, |v, _| v.chrome.links.question.is_some()) {
                    break;
                }
            }
            let input = view.update(cx, |v, _| v.chrome.links.question.as_ref().expect("question composer").input.clone());
            if action == "ask" {
                // 用合成选区验证二次确认，取消后必须保留草稿，不能启动真实智能体。
                view.update(cx, |v, cx| {
                    v.open_question(crate::model::Agent::Pi, term.clone(), "password=synthetic123".into(), cx);
                });
                cx.background_executor().timer(delay()).await;
                let draft = view.update(cx, |v, _| {
                    v.chrome.links.question.as_ref().expect("sensitive draft").input.clone()
                });
                draft.update(cx, |i, cx| i.set("line one\nline two", cx));
                cx.background_executor().timer(delay()).await;
                window.update(cx, |_, w, cx| keys(w, cx, &["ctrl-enter"]))?;
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                assert!(view.update(cx, |v, _| v.chrome.confirm.is_some()));
                window.update(cx, |_, w, cx| keys(w, cx, &["escape"]))?;
                cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
                assert!(view.update(cx, |v, _| v.chrome.links.question.is_some() && v.chrome.confirm.is_none()));
                assert_eq!(draft.update(cx, |i, _| i.text()), "line one\nline two");
                window.update(cx, |_, w, cx| {
                    assert!(draft.focus_handle(cx).is_focused(w));
                    keys(w, cx, &["escape"]);
                })?;
            } else {
                window.update(cx, |_, w, cx| {
                    assert!(input.focus_handle(cx).is_focused(w));
                    keys(w, cx, &["ctrl-enter"]);
                    drag(w, cx, 6., 6., 0., 0.);
                })?;
            }
            cx.background_executor().timer(delay()).await;
            println!("TERMINAL_QUESTION_OK {action}");
        }
        assert!(view.update(cx, |v, _| !v.chrome.links.visible()));
        // 菜单关闭后，工作台在下一次渲染时才将焦点还给终端。
        for _ in 0..25 {
            if window.update(cx, |_, w, cx| term.focus_handle(cx).is_focused(w))? {
                break;
            }
            cx.background_executor().timer(delay()).await;
        }
        window.update(cx, |_, w, cx| {
            assert!(term.focus_handle(cx).is_focused(w), "terminal focus after {action}");
        })?;
        if action == "find" {
            assert_eq!(term.update(cx, |t, _| t.selected_text()), Some(selected.clone()));
            window.update(cx, |_, w, cx| keys(w, cx, &["escape"]))?;
            assert!(term.update(cx, |t, _| t.selected_text().is_none()));
            window.update(cx, |_, w, cx| {
                drag(w, cx, position.x.into(), position.y.into(), 40., 0.)
            })?;
            cx.background_executor().timer(delay()).await;
        }
    }
    assert!(term.update(cx, |t, _| t.selected_text().is_some_and(|text| {
        text.contains(&selected) && text.len() > selected.len()
    })));
    println!("TERMINAL_CONTEXT_OK drag right-click escape reopen find-selection select-viewport focus");
    let file = tempfile::Builder::new()
        .prefix("link-")
        .suffix(".txt")
        .tempfile_in(&root)?;
    std::fs::write(file.path(), "line one\nline two")?;
    let name = file
        .path()
        .file_name()
        .expect("temporary file")
        .to_string_lossy();
    let pos = term.update(cx, |t, cx| {
        cx.notify();
        t.smoke_link(&name)
    });
    cx.background_executor().timer(delay()).await;
    window.update(cx, |_, w, cx| {
        drag(w, cx, pos.x.into(), pos.y.into(), 0., 0.)
    })?;
    for _ in 0..40 {
        cx.background_executor().timer(delay()).await;
        if view.update(cx, |v, _| v.chrome.links.visible()) {
            break;
        }
    }
    assert!(
        view.update(cx, |v, _| v.chrome.links.visible()),
        "link menu at {pos:?}"
    );
    window.update(cx, |_, w, cx| keys(w, cx, &["4"]))?;
    for _ in 0..80 {
        cx.background_executor().timer(delay()).await;
        if view.update(cx, |v, _| !v.chrome.docks.aux_tabs.is_empty()) {
            break;
        }
    }
    view.update(cx, |v, cx| {
        let aux = v.chrome.docks.aux_tabs.pop().expect("side preview");
        let crate::docks::AuxContent::File(tab) = aux.content else {
            panic!("expected file tab");
        };
        assert_eq!(tab.path.as_deref(), Some(file.path()));
        assert!(matches!(tab.preview, crate::model::Preview::Text(_)));
        v.chrome.docks.aux_active = None;
        v.chrome.docks.open[0] = false;
        cx.notify();
    });
    cx.background_executor()
        .timer(std::time::Duration::from_millis(180))
        .await;
    let point = term.update(cx, |t, cx| {
        cx.notify();
        t.smoke_link(&name)
    });
    cx.background_executor().timer(delay()).await;
    window.update(cx, |_, w, cx| {
        let modifiers = gpui::Modifiers {
            control: true,
            ..Default::default()
        };
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: point,
                button: MouseButton::Left,
                click_count: 1,
                modifiers,
                first_mouse: false,
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: point,
                button: MouseButton::Left,
                click_count: 1,
                modifiers,
            }),
            cx,
        );
    })?;
    let path = dunce::canonicalize(file.path())?;
    for _ in 0..150 {
        cx.background_executor().timer(delay()).await;
        if view.update(cx, |v, _| {
            v.editors
                .open
                .get(&path)
                .is_some_and(|ed| ed.position == Some((2, 4)))
        }) {
            break;
        }
    }
    view.update(cx, |v, cx| {
        let model = &v.project.model;
        let tab = model.pane(model.active).tab();
        assert_eq!(tab.path.as_ref(), Some(&path));
        assert!(tab.temporary);
        assert_eq!(
            v.editors.open.get(&path).and_then(|ed| ed.position),
            Some((2, 4))
        );
        v.close_tab(model.active, model.pane(model.active).selected, cx);
    });
    for _ in 0..80 {
        cx.background_executor().timer(delay()).await;
        if view.update(cx, |v, _| !v.editors.open.contains_key(&path)) {
            break;
        }
    }
    println!("TERMINAL_LINK_OK mouse menu keyboard side-preview ctrl-click line-column");
    Ok(())
}

async fn check_explorer(
    view: &Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, time::Duration};
    let tmp = tempfile::tempdir()?;
    let root = dunce::canonicalize(tmp.path())?;
    fs::create_dir(root.join("dest"))?;
    fs::write(root.join("one.txt"), "one")?;
    view.update(cx, |this, cx| {
        this.switch(root.clone(), cx);
        this.panel = super::Panel::Files;
        this.project.model.sidebar = true;
        cx.notify()
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| {
            this.rows.len() == 2 && this.project.root == root
        }) {
            break;
        }
    }
    if !view.update(cx, |this, _| {
        this.project.root == root && this.rows.len() == 2
    }) {
        return Err("temporary project not ready".into());
    }
    fs::write(root.join("two.txt"), "two")?;
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| this.rows.len() == 3) {
            break;
        }
    }
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    let (x, y) = view.update(cx, |this, _| {
        assert_eq!(this.rows.len(), 3, "watcher did not pick up new file");
        let b = this.chrome.tree_scroll.0.borrow().base_handle.bounds();
        (f32::from(b.origin.x) + 50., f32::from(b.origin.y))
    });
    window.update(cx, |_, w, cx| drag(w, cx, x, y + 90., 20., -60.))?;
    cx.background_executor()
        .timer(Duration::from_millis(100))
        .await;
    view.update(cx, |this, _| {
        assert_eq!(this.chrome.files.selected.len(), 2, "marquee")
    });
    window.update(cx, |_, w, cx| keys(w, cx, &["ctrl-a"]))?;
    view.update(cx, |this, _| {
        assert_eq!(this.chrome.files.selected.len(), 3, "Ctrl+A")
    });
    window.update(cx, |_, w, cx| drag(w, cx, x, y + 90., 20., -60.))?;
    window.update(cx, |_, w, cx| drag(w, cx, x, y + 36., 0., -24.))?;
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| !this.chrome.file_busy) {
            break;
        }
    }
    if !root.join("dest/one.txt").exists() || !root.join("dest/two.txt").exists() {
        return Err("batch drop did not move both files".into());
    }
    let file = root.join("dest/one.txt");
    view.update(cx, |this, cx| this.file(file.clone(), cx));
    let loaded = |cx: &mut gpui::AsyncApp, value: &str| {
        view.update(cx,|this,_|{
        let m=&this.project.model;
        matches!(&m.pane(m.active).tab().preview,super::model::Preview::Text(text) if text.as_ref()==value)
    })
    };
    for expected in ["one", "external edit"] {
        if expected != "one" {
            fs::write(&file, expected)?
        }
        for _ in 0..100 {
            if loaded(cx, expected) {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
        }
        if !loaded(cx, expected) {
            return Err("open file did not refresh".into());
        }
    }

    use krosna_native_editor::native::{control, EmbeddedAction};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{PostMessageW, WM_CHAR},
    };
    let code = root.join("sample.test.ts");
    fs::write(&code, "const value = 42;\n")?;
    view.update(cx, |this, cx| {
        this.tree_preview(root.join("dest/two.txt"), true, cx);
        this.tree_preview(code.clone(), true, cx);
        let m = &this.project.model;
        let tab = m.pane(m.active).tab();
        assert_eq!(tab.path.as_ref(), Some(&file));
        assert!(matches!(tab.preview, super::model::Preview::Text(_)));
        assert_eq!(this.chrome.files.pending.as_ref().map(|p| &p.path), Some(&code));
    });
    let mut handle = None;
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        handle = view.update(cx, |this, _| {
            this.editors
                .open
                .get(&code)
                .filter(|e| e.position.is_some())
                .and_then(|e| e.hwnd)
        });
        if handle.is_some() {
            break;
        }
    }
    let hwnd = handle.ok_or("native TypeScript editor not mounted")?;
    let mut alpha = 0;
    for _ in 0..50 {
        cx.background_executor().timer(Duration::from_millis(20)).await;
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetLayeredWindowAttributes(
                HWND(hwnd as _), None, Some(&mut alpha), None,
            )?;
        }
        if alpha == 255 { break; }
    }
    assert_eq!(alpha, 255, "editor remains transparent after first paint");
    view.update(cx, |this, _| {
        let m = &this.project.model;
        let tab = m.pane(m.active).tab();
        assert_eq!(tab.path.as_ref(), Some(&code));
        assert!(tab.temporary && this.file_wait_label(tab.id).is_none());
        assert!(this.chrome.files.pending.is_none());
        assert!(!this.editors.open.contains_key(&root.join("dest/two.txt")));
    });
    println!("TREE_PREVIEW_OK last-selection no-loading first-paint");
    // 只向本次测试临时文件的编辑器窗口输入。
    unsafe {
        PostMessageW(HWND(hwnd as _), WM_CHAR, WPARAM('X' as usize), LPARAM(1))?;
    }
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(35))
            .await;
        if super::editor::dirty_file(&code) {
            break;
        }
    }
    if !super::editor::dirty_file(&code) {
        return Err("missing editor dirty event".into());
    }
    view.update(cx, |this, cx| this.file(file.clone(), cx));
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    view.update(cx, |this, cx| this.file(code.clone(), cx));
    cx.background_executor()
        .timer(Duration::from_millis(120))
        .await;
    if !view.update(cx, |this, _| {
        this.editors
            .open
            .get(&code)
            .is_some_and(|e| e.dirty && e.hwnd == Some(hwnd))
    }) {
        return Err("editor state lost on switch".into());
    }
    control(hwnd, EmbeddedAction::Save)?;
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if !super::editor::dirty_file(&code) {
            break;
        }
    }
    if !fs::read_to_string(&code)?.contains('X') {
        return Err("native save failed".into());
    }
    for _ in 0..2 {
        view.update(cx, |this, cx| this.action(super::style::Command::Close, cx));
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(30))
                .await;
            if view.update(cx, |this, _| {
                this.editors.open.values().all(|e| e.hwnd != Some(hwnd))
            }) {
                break;
            }
        }
    }
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        if view.update(cx, |this, _| this.editors.open.is_empty()) {
            return Ok(());
        }
    }
    return Err("editor did not close".into());
}

async fn check_splits(
    view: &Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::{layout::Axis, style::Command};
    use krosna_native_editor::native::{control, EmbeddedAction as Action};
    use std::{fs, time::Duration};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible, PostMessageW, WM_CHAR},
    };
    macro_rules! wait_for {
        ($test:expr,$msg:literal) => {{
            let mut ok = false;
            for _ in 0..400 {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                if view.update(cx, |this, _| $test(this)) {
                    ok = true;
                    break;
                }
            }
            if !ok {
                return Err($msg.into());
            }
        }};
    }
    let tmp = tempfile::tempdir()?;
    let root = dunce::canonicalize(tmp.path())?;
    fs::create_dir(root.join("clean"))?;
    let large = root.join("large.txt");
    let text = format!(
        "{}\r\n末尾",
        "中文 abcdefghijklmnopqrstuvwxyz 0123456789\r\n".repeat(210000)
    );
    assert!(text.len() > 8 * 1024 * 1024);
    fs::write(&large, &text)?;
    let other = root.join("other.ts");
    fs::write(&other, "let other = 1;\n")?;
    view.update(cx, |this, cx| {
        this.switch(root.clone(), cx);
        this.project.model.sidebar = false;
        this.file(large.clone(), cx);
    });
    wait_for!(
        |this: &Workbench| this
            .editors
            .open
            .get(&large)
            .is_some_and(|e| e.position.is_some() && !e.read_only && e.hwnd.is_some()),
        "large editor not writable"
    );
    let h = view
        .update(cx, |this, _| this.editors.open[&large].hwnd)
        .ok_or("missing window")?;
    unsafe {
        PostMessageW(HWND(h as _), WM_CHAR, WPARAM('X' as usize), LPARAM(1))?;
    }
    wait_for!(
        |_: &Workbench| super::editor::dirty_file(&large),
        "large edit lost"
    );
    view.update(cx, |this, cx| this.action(Command::Split(Axis::X), cx));
    wait_for!(
        |this: &Workbench| this.editors.mirrors.values().any(|v| v.handle().is_some()),
        "missing read-only copy"
    );
    let mirror = view.update(cx, |this, _| {
        this.editors.mirrors.values().find_map(|v| v.handle()).unwrap()
    });
    window.update(cx, |_, w, cx| {
        let x = f32::from(w.viewport_size().width) / 2. - 90.;
        view.update(cx, |this, cx| {
            let model = &this.project.model;
            let tab = model.pane(model.active).tab().id;
            this.popup(crate::shell::Popup::Tab(model.active, tab), x, 180., cx);
        });
    })?;
    let clipped = |handle: isize| unsafe {
        let mut r = RECT::default();
        windows::Win32::Graphics::Gdi::GetWindowRgnBox(HWND(handle as _), &mut r).0 != 0
    };
    let unchanged = |this: &Workbench| {
        this.editors.open.get(&large).is_some_and(|ed| ed.hwnd == Some(h) && ed.dirty)
            && this.editors.mirrors.values().any(|v| v.handle() == Some(mirror))
            && [h, mirror].iter().all(|id| unsafe { IsWindowVisible(HWND(*id as _)).as_bool() })
    };
    wait_for!(
        |this: &Workbench| unchanged(this) && clipped(h) && clipped(mirror),
        "tab menu did not clip both live split windows"
    );
    window.update(cx, |_, w, cx| keys(w, cx, &["escape"]))?;
    wait_for!(
        |this: &Workbench| unchanged(this) && !clipped(h) && !clipped(mirror) && this.chrome.menu.is_none(),
        "closing tab menu did not restore both windows"
    );
    view.update(cx, |this, cx| this.popup(crate::shell::Popup::GitActions, 220., 150., cx));
    wait_for!(
        |this: &Workbench| unchanged(this) && (clipped(h) || clipped(mirror)),
        "git actions did not clip the editor"
    );
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP};
        let point = LPARAM((32 << 16) | 120);
        PostMessageW(HWND(mirror as _), WM_LBUTTONDOWN, WPARAM(1), point)?;
        PostMessageW(HWND(mirror as _), WM_LBUTTONUP, WPARAM(0), point)?;
    }
    wait_for!(
        |this: &Workbench| unchanged(this) && !clipped(h) && !clipped(mirror) && this.chrome.menu.is_none(),
        "clicking the saved view did not dismiss the menu"
    );
    for _ in 0..2 {
        view.update(cx, |this, cx| this.action(Command::Pane, cx));
        wait_for!(
            |this: &Workbench| {
                let m = &this.project.model;
                this.editors
                    .mirrors
                    .iter()
                    .any(|(id, v)| *id != m.active && v.handle().is_some())
                    && this
                        .editors
                        .open
                        .get(&large)
                        .is_some_and(|ed| ed.hwnd == Some(h) && ed.dirty)
            },
            "dirty document lost when rotating panes"
        );
    }
    if fs::read_to_string(&large)? != text {
        return Err("split wrote dirty file".into());
    }
    view.update(cx, |this, cx| {
        this.file(other.clone(), cx);
        this.action(Command::Split(Axis::Y), cx);
        this.action(Command::Split(Axis::X), cx);
    });
    let rectangles = |this: &Workbench| {
        let mut rects = Vec::<RECT>::new();
        for h in this
            .editors
            .open
            .values()
            .filter_map(|e| e.hwnd)
            .chain(this.editors.mirrors.values().filter_map(|v| v.handle()))
        {
            let mut r = RECT::default();
            unsafe {
                if !IsWindowVisible(HWND(h as _)).as_bool()
                    || GetWindowRect(HWND(h as _), &mut r).is_err()
                {
                    return None;
                }
            }
            if r.right <= r.left
                || r.bottom <= r.top
                || rects.iter().any(|a| {
                    a.left < r.right && a.right > r.left && a.top < r.bottom && a.bottom > r.top
                })
            {
                return None;
            }
            rects.push(r);
        }
        (rects.len() == 4).then_some(rects)
    };
    wait_for!(
        |this: &Workbench| rectangles(this).is_some(),
        "four visible non-overlapping editors"
    );
    let width = || -> Result<i32, windows::core::Error> {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(HWND(h as _), &mut r)?;
        }
        Ok(r.right - r.left)
    };
    let before = width()?;
    window.update(cx, |_, w, cx| {
        let size = w.viewport_size();
        let frame =
            view.read(cx)
                .project
                .model
                .tree
                .frame(size.width.into(), size.height.into(), None);
        let bar = frame.handles[0].bar;
        drag(w, cx, bar.x + bar.w / 2., bar.y + bar.h / 2., -32., 0.);
    })?;
    wait_for!(
        |this: &Workbench| width().is_ok_and(|x| x < before) && rectangles(this).is_some(),
        "native divider resize"
    );
    // 使用真实鼠标消息路径。Focus 命令不会重复上报已经获得的焦点。
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP};
        let point = LPARAM((32 << 16) | 120);
        PostMessageW(HWND(h as _), WM_LBUTTONDOWN, WPARAM(1), point)?;
        PostMessageW(HWND(h as _), WM_LBUTTONUP, WPARAM(0), point)?;
    }
    wait_for!(
        |this: &Workbench| {
            let m = &this.project.model;
            m.pane(m.active).tab().path.as_ref() == Some(&large)
        },
        "child focus not routed"
    );
    control(h, Action::Save)?;
    wait_for!(
        |_: &Workbench| !super::editor::dirty_file(&large),
        "large save timeout"
    );
    if fs::read_to_string(&large)? != format!("X{text}") {
        return Err("large save changed bytes".into());
    }
    println!(
        "NATIVE_SPLIT_OK bytes={} width={} -> {}",
        text.len(),
        before,
        width()?
    );
    view.update(cx, |this, cx| this.switch(root.join("clean"), cx));
    wait_for!(
        |this: &Workbench| this.editors.open.is_empty() && this.editors.mirrors.is_empty(),
        "editors did not drain"
    );
    Ok(())
}

async fn check_settings(
    view: &Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    use crate::{style::Command, tools::settings::SECTIONS};
    view.update(cx, |this, cx| this.action(Command::Settings, cx));
    for &(_, key, _) in SECTIONS {
        view.update(cx, |this, cx| {
            assert!(this.tools.page == Some(Command::Settings));
            if key == "agents" {
                this.tools.prefs = key;
            } else {
                this.select_settings_section(key, cx);
            }
            if key == "terminal" {
                this.tools.pref_menu = Some("term-family");
            }
            if key == "agents" {
                for (i, d) in crate::agents::AGENT_DEFINITIONS.iter().enumerate() {
                    this.agent_panel.rows[i] = Some(crate::agents::AgentCliInfo {
                        id: d.id,
                        name: d.name,
                        command: d.command,
                        installed: i != 4,
                        version: Some("v1.2.3".into()),
                        executable_path: None,
                        checked_at: 0,
                        error: None,
                    });
                }
                this.agent_panel.quota[1] = vec![("test".into(), 89)];
                this.agent_panel.details = Some(4);
                this.select_agent(1, cx);
                assert_eq!(
                    this.agent_panel.default_agent(),
                    Some(crate::model::Agent::Codex)
                );
                this.select_agent(4, cx);
                assert_eq!(
                    this.agent_panel.default_agent(),
                    Some(crate::model::Agent::Codex)
                );
                assert_eq!(
                    crate::agent_panel::Panel::load(&this.database).default_agent(),
                    Some(crate::model::Agent::Codex)
                );
            }
            cx.notify();
        });
        cx.background_executor().timer(std::time::Duration::from_millis(65)).await;
        if matches!(key, "notifications" | "hooks") {
            if key == "hooks" {
                for _ in 0..60 {
                    let opened = window.update(cx, |_, w, cx| {
                        view.update(cx, |this, cx| this.smoke_open_hook_editor(w, cx))
                    }).expect("hook editor");
                    if opened {
                        break;
                    }
                    cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
                }
            } else {
                view.update(cx, |this, cx| this.open_webhook_modal(false, cx));
            }
            cx.background_executor().timer(std::time::Duration::from_millis(90)).await;
            window.update(cx, |_, w, cx| {
                w.dispatch_keystroke(Keystroke::parse("ctrl-n").expect("new session"), cx);
                assert!(view.read(cx).chrome.launch.is_none());
                assert!(view.read(cx).settings_modal_open());
                keys(w, cx, &["escape"]);
                assert!(!view.read(cx).settings_modal_open());
                assert_eq!(view.read(cx).tools.page, Some(Command::Settings));
            }).expect("settings shortcut isolation");
            println!("MODAL_SHORTCUT_OK {key}");
        }
        if key == "about" {
            crate::tools::check_about_escape(view, window, cx);
        }
        if key == "voiceRecognition" {
            for (provider,menu) in [(1,"voice-model"),(2,"voice-provider"),(2,"voice-target"),(0,"voice-auth")] {
                view.update(cx, |this,cx| {
                    this.voice.config.provider=provider;
                    this.tools.pref_menu=Some(menu);
                    cx.notify();
                });
                cx.background_executor().timer(std::time::Duration::from_millis(90)).await;
                window.update(cx, |_, w, cx| keys(w,cx,&["escape"])).expect("voice dropdown");
                view.update(cx, |this,_|assert!(this.tools.pref_menu.is_none()));
            }
            view.update(cx, |this,cx| {
                this.voice_action(crate::voice::Mode::Probe,None,cx);
                assert_eq!(this.voice.message,this.vt("noApiKey"));
                assert!(!this.voice.busy);
            });
            eprintln!("VOICE_SETTINGS_OK providers menus missing-key");
        }
        if key == "terminal" || key == "archived" {
            window.update(cx, |_, w, cx| {
                if key == "terminal" {
                    let input = view.read(cx).tools.field().expect("settings search").clone();
                    input.focus_handle(cx).focus(w, cx);
                    keys(w, cx, &["escape"]);
                    assert!(view.read(cx).tools.pref_menu.is_none());
                    assert!(input.focus_handle(cx).is_focused(w));
                }
                if key == "archived" {
                    let input = view.read(cx).tools.admin.query.clone();
                    input.focus_handle(cx).focus(w, cx);
                    assert!(input.focus_handle(cx).is_focused(w));
                }
                keys(w, cx, &["escape"]);
                assert_eq!(view.read(cx).tools.page, Some(Command::Settings));
                assert!(view.read(cx).tools.pref_menu.is_none());
                if key == "archived" {
                    assert!(view.read(cx).focus.is_focused(w));
                }
            }).expect("settings escape");
        }
        if key == "agents" {
            view.update(cx, |this, cx| {
                this.agent_panel.details = Some(2);
                this.agent_panel.quota[2] = vec![("Gemini".into(), 65)];
                cx.notify();
            });
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            window
                .update(cx, |_, w, cx| keys(w, cx, &["escape"]))
                .expect("agent popup escape");
            view.update(cx, |this, cx| {
                use crate::model::Agent;
                assert_eq!(this.agent_panel.details, None);
                assert!(this.tools.page == Some(Command::Settings));
                this.agent_panel.details = Some(1);
                this.set_option(1, "effort", "high", cx);
                this.set_option(1, "sandboxMode", "read-only", cx);
                let restored = crate::agent_panel::Panel::load(&this.database);
                let args = restored.options(Agent::Codex).args(Agent::Codex, false, 0);
                assert!(args.iter().any(|s| s == "read-only")
                    && args.iter().any(|s| s == "model_reasoning_effort=high"));
                // 只渲染计划，不执行安装器。
                this.agent_panel.versions[1] = crate::agent_updates::VersionCheck::Ready(
                    "2.0.0".to_owned(),
                    std::time::Instant::now(),
                );
                let plan = crate::upgrade_core::strategies("codex", "codex.cmd").expect("plan");
                this.agent_panel.update = Some(crate::agent_updates::Update {
                    index: 1,
                    choice: plan.strategies.iter().position(|s|s.available),
                    plan: Some(plan),
                    status: "idle",
                    cancel: None,
                    log: String::new(),
                });
                cx.notify();
            });
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            view.update(cx, |this, cx| {
                this.agent_panel.details = None;
                this.tools.pref_menu = Some("agent-strategies");
                cx.notify();
            });
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            window.update(cx, |_, w, cx| keys(w, cx, &["escape"])).expect("upgrade menu escape");
            view.update(cx, |this, cx| {
                assert!(this.tools.pref_menu.is_none());
                assert!(this.tools.page == Some(Command::Settings));
                assert_eq!(this.agent_panel.update.as_ref().expect("plan").status, "idle");
                this.agent_panel.update = None;
                cx.notify();
            });
            eprintln!("AGENT_SETTINGS_OK popup-escape options persist upgrade-preview");
        }
    }
    view.update(cx, |this, cx| {
        let query = this.tools.field().expect("settings search").clone();
        for (term, key) in [("JetBrains Mono", "terminal"), ("SKILL.md", "skills"), ("AGENTS.md", "claudeMd")] {
            query.update(cx, |field,cx| field.set(term,cx));
            assert_eq!(this.current_settings_key(cx), key);
        }
        query.update(cx, |field,cx| field.set("",cx));
    });
    eprintln!("SETTINGS_OK sections={} search escape focus", SECTIONS.len());
    view.update(cx, |this, cx| {
        this.tools.prefs = "general";
        this.action(Command::Settings, cx);
        assert!(this.tools.page.is_none());
    });
}
