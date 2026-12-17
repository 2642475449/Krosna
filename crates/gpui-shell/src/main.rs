#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chrome;
mod icons;
mod overlay;
mod presentation;
mod scene;
mod sidebar;
mod sidebar_input;
mod surface;
mod terminal;
mod voice;
use gpui::{div, prelude::*, App, Context, Window, WindowOptions};
use krosna_lib::workspace_surface::{ChromeFrame, SurfaceFrame};
use presentation::{Presentation, Update};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::{
    atomic::{AtomicIsize, AtomicUsize, Ordering},
    Arc,
};
use tauri::{Emitter, EventTarget, Listener, Manager, Webview, WindowEvent, Wry};

fn workspace(label: &str) -> bool {
    label == "main" || label.starts_with("project:")
}

struct Workspace {
    browser: Arc<AtomicIsize>,
    host: isize,
    parent: tauri::Window,
    frame: Arc<ChromeFrame>,
    mask: Vec<[i32; 4]>,
    pointer: sidebar_input::Pointer,
    clip_epoch: Arc<AtomicUsize>,
    presentation: Presentation,
    last_draw: Option<Arc<ChromeFrame>>,
    presented: u32,
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let host = self.host;
        let browser = self.browser.clone();
        let scale = window.scale_factor();
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) * scale).round() as i32;
        let height = (f32::from(viewport.height) * scale).round() as i32;
        let visible = width == self.frame.width && height == self.frame.height;
        let tiles = if visible {
            chrome::layout(&self.frame)
        } else {
            Vec::new()
        };
        // 列表仍在透明画布上绘制。工作区只接收已确认列表的鼠标事件。
        let mut mask: Vec<_> = tiles.iter().map(|tile| tile.rect).collect();
        if visible {
            mask.extend(sidebar_input::regions(&self.frame).map(|list| list.clip));
        }
        let mut elements = Vec::with_capacity(tiles.len());
        if mask != self.mask {
            // 交还控件时先恢复网页裁剪，并保留上一帧的静态底图直至窗口消息生效。
            let adding = mask.iter().any(|rect| !self.mask.contains(rect));
            if let Some(old) = self
                .last_draw
                .as_ref()
                .filter(|old| old.width == width && old.height == height)
            {
                for tile in chrome::layout(old) {
                    if !mask.contains(&tile.rect) {
                        elements.push(chrome::render(&tile, scale, &self.parent, false, false));
                    }
                }
            }
            self.mask = mask.clone();
            let epoch = self.clip_epoch.clone();
            let requested = epoch.fetch_add(1, Ordering::AcqRel) + 1;
            let child = browser.load(Ordering::Acquire);
            let parent = self.parent.clone();
            let presentation = self.presentation.clone();
            let apply = move || {
                let target = parent.clone();
                if let Err(error) = parent.run_on_main_thread(move || {
                    if epoch.load(Ordering::Acquire) != requested {
                        return;
                    }
                    let applied = surface::clip(host, child, width, height, &mask);
                    if applied {
                        presentation.update(&target, Update::Clipped(requested));
                    }
                    if cfg!(debug_assertions) {
                        eprintln!(
                            "GPUI_CONTROLS {} {width}x{height} count={} applied={applied}",
                            target.label(),
                            mask.len()
                        );
                    }
                    if !applied && !mask.is_empty() {
                        let event = std::collections::BTreeMap::from([("phase", "fallback")]);
                        if let Err(error) = target.emit_to(
                            EventTarget::webview_window(target.label()),
                            "gpui-control",
                            event,
                        ) {
                            eprintln!("GPUI control fallback: {error}");
                        }
                    }
                }) {
                    eprintln!("GPUI control layout: {error}");
                }
            };
            if adding {
                window.on_next_frame(move |_, _| apply());
            } else {
                apply();
            }
        }
        self.presentation.update(
            &self.parent,
            Update::Layout(
                visible.then_some(self.frame.generation),
                self.clip_epoch.load(Ordering::Acquire),
            ),
        );
        let regions = if visible {
            self.frame.regions.as_slice()
        } else {
            &[]
        };
        if !visible && self.frame.generation == 1 {
            eprintln!(
                "GPUI size mismatch {}x{} got {}x{}",
                width, height, self.frame.width, self.frame.height
            );
        }
        if visible && self.frame.generation != self.presented {
            let generation = self.frame.generation;
            if self.presented == 0 && !regions.is_empty() {
                eprintln!(
                    "GPUI_CHROME {} controls={} regions={:?}",
                    self.parent.label(),
                    tiles.len(),
                    regions
                        .iter()
                        .map(|r| (&r.kind, r.items.len()))
                        .collect::<Vec<_>>()
                );
            }
            self.presented = generation;
        }
        elements.extend(tiles.iter().map(|tile| {
            chrome::render(tile, scale, &self.parent, window.is_window_hovered(), true)
        }));
        self.last_draw = (!tiles.is_empty()).then(|| self.frame.clone());
        div()
            .size_full()
            .children(elements)
            .child(sidebar_input::listen(
                self.pointer.clone(),
                self.frame.clone(),
                self.parent.clone(),
                scale,
                visible,
            ))
    }
}

fn attach(view: Webview<Wry>, window: &mut Window, cx: &mut App) -> gpui::Entity<Workspace> {
    let browser = Arc::new(AtomicIsize::new(0));
    let host = match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    };
    let root = view.window().hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let (send, recv) = async_channel::bounded::<SurfaceFrame>(1);
    let target = view.window();
    let entity = cx.new(|cx: &mut Context<Workspace>| {
        let pointer = sidebar_input::Pointer::default();
        let handle = pointer.clone();
        let presentation = Presentation::default();
        let overlay_presentation = presentation.clone();
        cx.spawn(async move |this, cx| {
            let layer = overlay::create(host, target, overlay_presentation, cx).await;
            handle.connect(layer.clone());
            while let Ok(frame) = recv.recv().await {
                if this
                    .update(cx, |workspace, cx| {
                        if !Arc::ptr_eq(&workspace.frame, &frame.chrome) {
                            if (workspace.frame.width, workspace.frame.height)
                                != (frame.chrome.width, frame.chrome.height)
                            {
                                surface::notify_size(workspace.host);
                            }
                            workspace.frame = frame.chrome.clone();
                            cx.notify();
                        }
                        if let Some(layer) = &layer {
                            layer.update(cx, |overlay, cx| overlay.update_frame(frame, cx));
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Workspace {
            parent: view.window(),
            frame: Arc::default(),
            mask: Vec::new(),
            pointer,
            clip_epoch: Arc::new(AtomicUsize::new(0)),
            presentation,
            last_draw: None,
            presented: 0,
            host,
            browser: browser.clone(),
        }
    });
    let label = view.label().to_owned();
    if let Err(e) = surface::prepare(root, host) {
        eprintln!("GPUI fallback {label}: {e}");
        window.on_next_frame(|w, _| w.remove_window());
        return entity;
    }
    let parent = view.window();
    let name = label.clone();
    if let Err(e) = view.with_webview(move |platform| {
        // 只移动 WebView2 控制器明确返回的当前应用容器，不查找或接管其他窗口。
        let mut hwnd = Default::default();
        if let Err(e) = unsafe { platform.controller().ParentWindow(&mut hwnd) } {
            eprintln!("GPUI WebView2 {name}: {e}");
            return;
        }
        let child = hwnd.0 as isize;
        if let Err(e) = surface::mount(root, host, child) {
            eprintln!("GPUI fallback {name}: {e}");
            return;
        }
        browser.store(child, Ordering::Release);
        if let Err(e) = krosna_lib::workspace_surface::register(&parent, host, move |frame| {
            let _ = send.force_send(frame);
        }) {
            eprintln!("Native editor fallback {name}: {e}");
        }
        eprintln!("GPUI_MOUNTED {name} root={root} gpui={host} webview={child}");
        surface::fit(root, host, child);
        parent.on_window_event(move |event| match event {
            WindowEvent::Resized(_)
            | WindowEvent::Focused(true)
            | WindowEvent::ScaleFactorChanged { .. } => surface::fit(root, host, child),
            WindowEvent::Destroyed => browser.store(0, Ordering::Release),
            _ => {}
        });
    }) {
        eprintln!("GPUI fallback {label}: {e}");
    }
    entity
}

fn main() {
    krosna_lib::runtime_cli::use_gpui_profile();
    if let Some(code) = krosna_lib::runtime_cli::try_run() {
        std::process::exit(code);
    }
    let (send, recv) = async_channel::unbounded::<Webview<Wry>>();
    // 这个通道只保留最新状态，取消录音可以直接覆盖尚未显示的字幕。
    let (voice_tx, voice_rx) = async_channel::bounded(1);
    // Tauri 保留系统窗口、IPC、托盘和启动入口。GPUI 有自己的 Windows 消息循环。
    std::thread::Builder::new()
        .name("gpui-workspaces".into())
        .spawn(move || {
            gpui_platform::application().run(move |cx| {
                voice::start(voice_rx, cx);
                cx.spawn(async move |cx| {
                    while let Ok(view) = recv.recv().await {
                        let options = WindowOptions {
                            titlebar: None,
                            show: false,
                            focus: false,
                            is_resizable: false,
                            is_minimizable: false,
                            is_movable: false,
                            ..Default::default()
                        };
                        if let Err(e) = cx
                            .open_window(options, move |w, cx| attach(view, w, cx))
                            .await
                        {
                            eprintln!("GPUI fallback: {e}");
                        }
                    }
                })
                .detach();
            });
        })
        .expect("GPUI UI thread");
    let plugin = tauri::plugin::Builder::<Wry>::new("gpui-workspaces")
        .setup(move |app, _| {
            app.manage(krosna_lib::voice_surface::NativeVoiceOverlay::new(
                move |frame| voice_tx.force_send(frame).is_ok(),
            ));
            if cfg!(debug_assertions) {
                app.listen("gpui-render-diagnostic", |event| {
                    eprintln!(
                        "GPUI_RENDER {}",
                        event.payload().chars().take(200).collect::<String>()
                    );
                });
            }
            Ok(())
        })
        .js_init_script("window.__KROSNA_GPUI__ = true;")
        .on_webview_ready(move |view| {
            if workspace(view.label()) && send.try_send(view).is_err() {
                eprintln!("GPUI unavailable, keeping the original WebView host");
            }
        })
        .build();
    krosna_lib::run_gpui(plugin);
}

#[test]
fn only_workspace_windows_get_a_surface() {
    assert!(workspace("main"));
    assert!(workspace("project:ab12"));
    for label in [
        "voice-overlay",
        "voice-worker",
        "settings",
        "project-preview",
    ] {
        assert!(!workspace(label));
    }
}
