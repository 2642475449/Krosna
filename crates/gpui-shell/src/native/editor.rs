use super::{layout::TITLE, model, tools::button, Workbench};
use gpui::{div, prelude::*, px, Context, Div, Window, WindowControlArea};
use krosna_native_editor::native::{
    control, run_embedded, EmbeddedAction as Action, EmbeddedEvent as Event, NativeConfig,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::path::PathBuf;
use windows::Win32::{
    Foundation::{COLORREF, HWND},
    UI::WindowsAndMessaging::{
        GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, GWL_STYLE,
        LWA_ALPHA, WS_CLIPCHILDREN, WS_EX_LAYERED,
    },
};

// DirectComposition 父窗口可能没有重定向位图。让 Direct2D 子窗口使用独立的不透明图层。
fn prepare_child(hwnd: isize) -> windows::core::Result<()> {
    let child = HWND(hwnd as *mut _);
    // Ready 在编辑器线程上同步发出，此时窗口已创建且尚未显示。
    unsafe {
        let flags = GetWindowLongW(child, GWL_EXSTYLE);
        SetWindowLongW(child, GWL_EXSTYLE, flags | WS_EX_LAYERED.0 as i32);
        SetLayeredWindowAttributes(child, COLORREF(0), 255, LWA_ALPHA)
    }
}

pub(super) struct Editor {
    path: PathBuf,
    hwnd: Option<isize>,
    bounds: Option<(i32, i32, i32)>,
    dirty: bool,
    closing: bool,
    pub(super) quit: bool,
    error: Option<String>,
}

impl Workbench {
    pub(super) fn edit(
        &mut self,
        path: PathBuf,
        line: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.is_some() || self.tools.git_busy {
            return;
        }
        let Ok(RawWindowHandle::Win32(handle)) = w.window_handle().map(|h| h.as_raw()) else {
            return;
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
            font_size: 14.,
            dark: self.project.palette < 2,
            line: line.max(1) as u64,
            colors: self.theme.editor,
        };
        self.editor = Some(Editor {
            path: path.clone(),
            hwnd: None,
            bounds: None,
            dirty: false,
            closing: false,
            quit: false,
            error: None,
        });
        self.drag = None;
        self.focus.focus(w, cx);
        let root = self.project.root.clone();
        let (tx, rx) = async_channel::unbounded();
        let worker = std::thread::Builder::new()
            .name("gpui-editor".into())
            .spawn(move || {
                let open = || -> Result<(), String> {
                    let source = model::inside(&root, &path).map_err(|e| e.to_string())?;
                    if !matches!(
                        model::read(&source).map_err(|e| e.to_string())?,
                        model::Preview::Text(_)
                    ) {
                        return Err("unsupported".into());
                    }
                    let send = tx.clone();
                    run_embedded(source, config, parent, move |event| {
                        if let Event::Ready { hwnd } = event {
                            if let Err(e) = prepare_child(hwnd) {
                                let _ = send.try_send(Event::Error(e.to_string()));
                                let _ = control(hwnd, Action::Close);
                                return;
                            }
                        }
                        let _ = send.try_send(event);
                    })
                };
                if let Err(e) = open() {
                    let _ = tx.try_send(Event::Error(e));
                }
            });
        if let Err(e) = worker {
            if let Some(ed) = &mut self.editor {
                ed.error = Some(e.to_string());
            }
        }
        cx.spawn_in(w, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        let Some(ed) = &mut this.editor else { return };
                        match event {
                            Event::Ready { hwnd } => {
                                ed.hwnd = Some(hwnd);
                                if ed.closing {
                                    let _ = control(hwnd, Action::Close);
                                }
                            }
                            Event::Status { dirty, .. } => ed.dirty = dirty,
                            Event::SaveFailed => {
                                ed.error = Some(
                                    this.labels["error"].as_str().unwrap_or_default().to_owned(),
                                )
                            }
                            Event::Saved => {
                                ed.dirty = false;
                                ed.error = None;
                            }
                            Event::Error(e) => {
                                ed.error = Some(if e == "unsupported" {
                                    this.labels["unsupported"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string()
                                } else {
                                    e
                                })
                            }
                            Event::CloseCancelled => {
                                ed.closing = false;
                                ed.quit = false;
                            }
                            Event::Shortcut("close") => this.close_editor(cx),
                            _ => return,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            // 等待子窗口消息循环完全退出，再恢复项目，避免关闭时丢掉保存事件。
            let _ = this.update_in(cx, |this, w, cx| {
                if let Some(ed) = &mut this.editor {
                    if ed.hwnd.is_none() && ed.error.is_some() && !ed.closing {
                        cx.notify();
                        return;
                    }
                }
                let quit = this.editor.take().is_some_and(|ed| ed.quit);
                if quit && this.flush() && this.confirm_quit(w, cx) {
                    w.remove_window();
                    return;
                }
                this.refresh_project_files(cx);
                if this.tools.page == Some(crate::style::Command::Search) {
                    this.search_now(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &mut self.editor else { return };
        if ed.closing {
            return;
        }
        if let Some(hwnd) = ed.hwnd {
            ed.closing = control(hwnd, Action::Close).is_ok();
        } else if ed.error.is_some() {
            self.editor = None;
        } else {
            ed.closing = true;
        }
        cx.notify();
    }
    pub(super) fn editor_view(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let back = self.t("backFile");
        let save = self.t("saveFile");
        let loading = self.t("loading");
        let ed = self.editor.as_mut().expect("editor");
        let size = w.viewport_size();
        let scale = w.scale_factor();
        let y = (TITLE * scale).round() as i32;
        let width = (f32::from(size.width) * scale).round() as i32;
        let height = (f32::from(size.height) * scale).round() as i32 - y;
        let hwnd = ed.hwnd;
        if let Some(h) = hwnd {
            if ed.bounds != Some((y, width, height)) {
                let initial = ed.bounds.is_none();
                ed.bounds = Some((y, width, height));
                let _ = control(
                    h,
                    Action::Bounds {
                        occlusions: vec![],
                        x: 0,
                        y,
                        width,
                        height,
                        visible: true,
                    },
                );
                if initial {
                    let _ = control(h, Action::Focus);
                }
            }
        }
        let path = ed
            .path
            .strip_prefix(&self.project.root)
            .unwrap_or(&ed.path)
            .display();
        let mut bar = div()
            .h(px(TITLE))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .child(
                button(t, "back-editor", back, false)
                    .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .window_control_area(WindowControlArea::Drag)
                    .child(format!("{}{}", if ed.dirty { "●  " } else { "" }, path)),
            );
        if let Some(error) = &ed.error {
            bar = bar.child(div().max_w(px(440.)).truncate().child(error.clone()));
        }
        if let Some(h) = hwnd {
            bar = bar.child(
                button(t, "save-file", format!("{save}   Ctrl+S"), ed.dirty).on_click(
                    move |_, _, _| {
                        let _ = control(h, Action::Save);
                        let _ = control(h, Action::Focus);
                    },
                ),
            );
        } else if ed.error.is_none() {
            bar = bar.child(loading);
        }
        for (area, label) in [
            (WindowControlArea::Min, "−"),
            (WindowControlArea::Max, "□"),
            (WindowControlArea::Close, "×"),
        ] {
            bar = bar.child(
                div()
                    .w(px(38.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .h_full()
                    .window_control_area(area)
                    .hover(move |d| d.bg(t.hover))
                    .child(label),
            );
        }
        div()
            .size_full()
            .bg(t.app)
            .text_color(t.text)
            .font_family(super::style::UI)
            .text_size(px(13.))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .child(bar)
    }
}
