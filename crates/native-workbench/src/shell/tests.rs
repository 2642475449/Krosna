use super::*;
use egui::{Event, ImeEvent};
use std::{fs, time::Instant};
use winit::platform::windows::EventLoopBuilderExtWindows;

// 与原应用的 webview_diff_lifecycle 使用同一组输入、初始窗口大小。
#[test]
#[ignore = "isolated Diff window for process sampling"]
fn diff_window() -> Result<(), Box<dyn std::error::Error>> {
    struct Probe(Diff, Instant);
    impl eframe::App for Probe {
        fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.0.ui(ui, true, true);
            });
            if self.1.elapsed() > Duration::from_millis(850) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
    let dir = tempfile::tempdir()?;
    let repo = git2::Repository::init(dir.path())?;
    let path = dir.path().join("test.yml");
    let base = "server:\n  port: 8080\n".to_owned() + &"  # 配置\n".repeat(80);
    fs::write(&path, &base)?;
    let mut index = repo.index()?;
    index.add_path(std::path::Path::new("test.yml"))?;
    index.write()?;
    fs::write(&path, base.replace("8080", "8090") + "  debug: true\n")?;
    let diff = Diff::open(&path)?;
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820., 400.])
            .with_active(false),
        ..Default::default()
    };
    eframe::run_native(
        "Krosna isolated diff",
        options,
        Box::new(move |cc| {
            crate::configure(&cc.egui_ctx);
            Ok(Box::new(Probe(diff, Instant::now())))
        }),
    )?;
    Ok(())
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn modal_and_focus_guard() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("测试.txt");
    fs::write(&file, "original")?;
    let mut app = Workbench::new(file.clone());
    let ctx = Context::default();
    let draw = |app: &mut Workbench, events: Vec<Event>| {
        let _ = ctx.run(
            egui::RawInput {
                events,
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1050., 650.),
                )),
                ..Default::default()
            },
            |ctx| {
                app.shortcuts(ctx);
                app.header(ctx, app.overlay.is_none());
                app.panes(ctx, app.overlay.is_none());
                if let Some(o) = app.overlay {
                    app.modal(ctx, o);
                }
            },
        );
    };
    let start = Instant::now();
    while app.pending.is_some() {
        assert!(start.elapsed() < Duration::from_secs(5));
        app.poll(&ctx);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.pane, Pane::Editor);
    draw(&mut app, vec![]);
    for zoom in [1., 1.25, 1.5] {
        ctx.set_zoom_factor(zoom);
        draw(&mut app, vec![]);
        draw(&mut app, vec![key(Key::F1)]);
        draw(&mut app, vec![]);
        draw(&mut app, vec![]);
        let bounds = ctx
            .memory(|m| m.area_rect(egui::Id::new("actions")))
            .ok_or("no modal")?;
        let split = ctx.screen_rect().width() * 0.4;
        assert!(bounds.left() < split && bounds.right() > split);
        let initial = app.zh;
        // 点击语言按钮并确认下层终端、编辑器都没有收到点击。
        let button = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("language-rect")))
            .ok_or("no button")?;
        let pos = egui::pos2(button.left() + 12., button.center().y);
        draw(&mut app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(
                &mut app,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
        assert_ne!(app.zh, initial, "{zoom} {button:?} {:?}", app.overlay);
        assert_eq!(app.pane, Pane::Editor);
        assert!(app.overlay.is_none() && !app.dirty());
    }
    for _ in 0..5 {
        draw(&mut app, vec![Event::Ime(ImeEvent::Preedit("ni".into()))]);
        draw(&mut app, vec![key(Key::F1)]);
        assert_eq!(app.overlay, Some(Overlay::More));
        draw(&mut app, vec![Event::Text("blocked".into())]);
        draw(&mut app, vec![key(Key::Escape)]);
        assert_eq!(app.overlay, None);
        draw(&mut app, vec![Event::Ime(ImeEvent::Commit("误".into()))]);
        assert!(!app.dirty());
    }
    draw(&mut app, vec![key(Key::F6)]);
    assert_eq!(app.pane, Pane::Terminal);
    draw(&mut app, vec![Event::Ime(ImeEvent::Preedit("ni".into()))]);
    draw(
        &mut app,
        vec![key(Key::F6), Event::Ime(ImeEvent::Commit("误".into()))],
    );
    assert!(!app.dirty());
    draw(&mut app, vec![Event::Text("valid".into())]);
    assert!(app.dirty());
    app.save();
    assert!(fs::read_to_string(file)?.contains("valid"));
    Ok(())
}

// 真实窗口、ConPTY 和临时 Git 仓库。只向自身测试窗口的 egui 事件队列注入输入。
struct Smoke {
    app: Workbench,
    path: PathBuf,
    step: u8,
    start: Instant,
    finished: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl eframe::App for Smoke {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        assert!(
            self.start.elapsed() < Duration::from_secs(20),
            "step {}: {}",
            self.step,
            self.app.notice
        );
        let mut events = vec![];
        match self.step {
            0 if self.app.editor.is_some() && self.start.elapsed() > Duration::from_secs(1) => {
                events.push(key(Key::F6));
                self.step = 1;
            }
            1 => {
                assert_eq!(self.app.pane, Pane::Terminal);
                events.push(Event::Text(
                    "[IO.File]::WriteAllText((Join-Path $pwd 'demo.txt'), 'edited by shell')"
                        .into(),
                ));
                events.push(key(Key::Enter));
                self.step = 2;
            }
            2 if fs::read_to_string(&self.path).is_ok_and(|s| s == "edited by shell") => {
                self.app.compare();
                self.step = 3;
            }
            3 if self.app.show_diff => {
                events.push(key(Key::F1));
                self.step = 4;
            }
            4 => {
                assert_eq!(self.app.overlay, Some(Overlay::More));
                self.step = 5;
            }
            5 => {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
                self.step = 6;
            }
            6 => {
                if let Some(image) = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        Event::Screenshot { image, .. } => Some(image.clone()),
                        _ => None,
                    })
                }) {
                    let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    let output = std::env::temp_dir().join("krosna-workbench-smoke.png");
                    image::save_buffer(
                        &output,
                        &pixels,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .expect("frame capture");
                    println!(
                        "{}x{} @ {} px/pt {:?}",
                        image.width(),
                        image.height(),
                        ctx.pixels_per_point(),
                        output
                    );
                    events.push(key(Key::Escape));
                    self.step = 7;
                }
            }
            7 => {
                assert_eq!(self.app.overlay, None);
                assert_eq!(self.app.pane, Pane::Diff);
                self.app.code();
                self.step = 8;
            }
            8 => {
                events.push(Event::Text("draft".into()));
                self.step = 9;
            }
            9 => {
                assert!(self.app.dirty());
                self.app.save();
                assert!(self.app.dirty());
                assert_eq!(
                    fs::read_to_string(&self.path).expect("disk"),
                    "edited by shell"
                );
                self.finished
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                self.app.exiting = true;
            }
            _ => {}
        }
        ctx.input_mut(|i| {
            i.events = events;
            i.focused = true;
        });
        self.app.update(ctx, frame);
        ctx.request_repaint_after(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "opens a Windows test window"]
fn native_smoke() -> Result<(), Box<dyn std::error::Error>> {
    // winit 每个进程只能初始化一次，不能与 diff_window 共用事件循环。
    if std::env::var_os("KROSNA_NATIVE_SMOKE_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "shell::tests::native_smoke",
                "--ignored",
                "--nocapture",
            ])
            .env("KROSNA_NATIVE_SMOKE_CHILD", "1")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let repo = git2::Repository::init(dir.path())?;
    let path = dir.path().join("demo.txt");
    fs::write(&path, "初始内容 🚀\r\nsecond line")?;
    let mut index = repo.index()?;
    index.add_path(std::path::Path::new("demo.txt"))?;
    index.write()?;
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let finished = done.clone();
    let options = eframe::NativeOptions {
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1090., 630.])
            .with_active(false),
        ..Default::default()
    };
    eframe::run_native(
        "Krosna • isolated rendering test",
        options,
        Box::new(move |cc| {
            crate::configure(&cc.egui_ctx);
            Ok(Box::new(Smoke {
                app: Workbench::new(path.clone()),
                path,
                step: 0,
                start: Instant::now(),
                finished,
            }))
        }),
    )?;
    assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    Ok(())
}
