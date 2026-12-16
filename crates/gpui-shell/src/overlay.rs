//! 透明命中层只负责 GPUI 绘制。原有输入、焦点和拖放仍在下方 WebView。
use crate::{
    presentation::{Presentation, Update},
    scene, surface, terminal,
};
use gpui::{div, prelude::*, AsyncApp, Context, Entity, Window, WindowOptions};
use krosna_lib::workspace_surface::{ChromeFrame, RegionKind, SurfaceFrame, TerminalFrame};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::Arc;
use tauri::{Emitter, EventTarget};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub struct Overlay {
    hwnd: isize,
    parent: tauri::Window,
    presentation: Presentation,
    notified: u32,
    last_count: usize,
    row_counts: [usize; 6],
    pub(crate) file_hover: Option<(u32, u16)>,
    frame: Arc<ChromeFrame>,
    terminals: Arc<TerminalFrame>,
    terminal_ack: u32,
    terminal_state: u8,
    previous: Vec<[i32; 4]>,
    drew_sidebar: bool,
}

pub async fn create(
    host: isize,
    parent: tauri::Window,
    presentation: Presentation,
    cx: &mut AsyncApp,
) -> Option<Entity<Overlay>> {
    let handle = cx
        .open_window(
            WindowOptions {
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                ..Default::default()
            },
            move |window, cx| {
                let hwnd = match window.window_handle().map(|h| h.as_raw()) {
                    Ok(RawWindowHandle::Win32(w)) => w.hwnd.get(),
                    _ => 0,
                };
                if let Err(e) = setup(host, hwnd) {
                    eprintln!("GPUI overlay fallback: {e}");
                    window.on_next_frame(|w, _| w.remove_window());
                }
                cx.new(|_| Overlay {
                    hwnd,
                    parent,
                    presentation,
                    notified: 0,
                    last_count: 0,
                    row_counts: [0; 6],
                    file_hover: None,
                    frame: Arc::default(),
                    terminals: Arc::default(),
                    terminal_ack: 0,
                    terminal_state: 0,
                    previous: vec![],
                    drew_sidebar: false,
                })
            },
        )
        .await
        .map_err(|e| eprintln!("GPUI overlay fallback: {e}"))
        .ok()?;
    handle.update(cx, |_, _, cx| cx.entity()).ok()
}

fn setup(host: isize, hwnd: isize) -> Result<(), String> {
    surface::prepare(host, hwnd)?;
    unsafe {
        let h = hwnd as HWND;
        ShowWindow(h, SW_HIDE);
        let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            h,
            GWL_EXSTYLE,
            (style | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE) as i32,
        );
        if SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

impl Overlay {
    pub fn update_frame(&mut self, next: SurfaceFrame, cx: &mut Context<Self>) {
        self.terminals = next.terminals;
        let frame = next.chrome;
        let changed = self.frame.width != frame.width || self.frame.height != frame.height;
        if cfg!(debug_assertions) && changed {
            eprintln!(
                "GPUI_LAYOUT {}x{} regions={}",
                frame.width,
                frame.height,
                frame.regions.len()
            );
        }
        self.frame = frame;
        let h = self.hwnd as HWND;
        unsafe {
            let parent = GetParent(h);
            if parent.is_null() {
                return;
            }
            if changed && self.frame.width > 1 && self.frame.height > 1 {
                // GPUI 更新实体时无法重入其窗口回调，等本轮更新结束再同步客户区。
                let (width, height) = (self.frame.width, self.frame.height);
                let hwnd = self.hwnd;
                let host = parent as isize;
                surface::layout(host, hwnd, width, height);
                surface::notify_size(hwnd);
            }
        }
        cx.notify();
    }
}

fn show(h: HWND, regions: &[[i32; 4]], controls: &[[i32; 4]], voice: Option<[i32; 4]>) -> bool {
    unsafe {
        // 空区域也保持窗口可见，避免弹窗或缩放期间 GPUI 停止派发下一帧。
        let union = CreateRectRgn(0, 0, 0, 0);
        if union.is_null() {
            ShowWindow(h, SW_HIDE);
            return false;
        }
        let add = |rects: &[[i32; 4]], op| {
            rects.iter().all(|&[x, y, w, h]| {
                let r = CreateRectRgn(x, y, x + w, y + h);
                if r.is_null() {
                    return false;
                }
                let ok = CombineRgn(union, union, r, op) != 0;
                DeleteObject(r);
                ok
            })
        };
        let cut_voice = || {
            voice.is_none_or(|[x, y, w, h]| {
                let circle = CreateEllipticRgn(x, y, x + w, y + h);
                if circle.is_null() {
                    return false;
                }
                let ok = CombineRgn(union, union, circle, RGN_DIFF) != 0;
                DeleteObject(circle);
                ok
            })
        };
        if !add(regions, RGN_OR)
            || !add(controls, RGN_DIFF)
            || !cut_voice()
            || SetWindowRgn(h, union, 1) == 0
        {
            DeleteObject(union);
            ShowWindow(h, SW_HIDE);
            return false;
        }
        SetWindowPos(
            h,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_SHOWWINDOW,
        ) != 0
    }
}

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let size = window.viewport_size();
        let visible = (f32::from(size.width) * scale).round() as i32 == self.frame.width
            && (f32::from(size.height) * scale).round() as i32 == self.frame.height;
        if cfg!(debug_assertions) && !visible && self.frame.width > 1 {
            eprintln!(
                "GPUI_RESIZE {:?} @ {} -> {}x{}",
                size, scale, self.frame.width, self.frame.height
            );
        }
        let regions = if visible {
            self.frame.regions.as_slice()
        } else {
            &[]
        };
        if cfg!(debug_assertions) {
            let mut counts = [0; 6];
            counts[5] = regions.iter().map(|r| r.widgets.len()).sum();
            for list in regions.iter().flat_map(|region| &region.lists) {
                let index = match list.row_height {
                    48 => 0,
                    24 => 1,
                    28 => 2,
                    36 => 3,
                    22 => 4,
                    _ => continue,
                };
                counts[index] += list.rows.iter().flatten().count();
            }
            if counts != self.row_counts {
                self.row_counts = counts;
                let [sessions, files, git, tabs, graph, widgets] = counts;
                eprintln!("GPUI_SIDEBAR sessions={sessions} files={files} git={git} tabs={tabs} graph={graph} widgets={widgets}");
            }
        }
        let grids = if visible
            && self.terminals.width == self.frame.width
            && self.terminals.height == self.frame.height
        {
            self.terminals.grids.as_slice()
        } else {
            &[]
        };
        let voice = self.terminals.voice.filter(|_| !grids.is_empty());
        // SetWindowRgn 立即露出上一次的交换链内容。菜单关闭后先在裁剪区外画好
        // 侧栏，下一帧再扩大可见区并通知网页隐藏回退内容。连续滚动不增加延迟。
        let sidebar = regions
            .iter()
            .any(|region| region.kind == RegionKind::Sidebar);
        let prepare_sidebar = sidebar && !self.drew_sidebar;
        self.drew_sidebar = sidebar;
        if prepare_sidebar {
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }
        let rects: Vec<_> = regions
            .iter()
            .filter(|r| !prepare_sidebar || r.kind != RegionKind::Sidebar)
            .map(|r| r.rect)
            .chain(grids.iter().map(|grid| grid.rect))
            .collect();
        let controls: Vec<_> = crate::chrome::layout(&self.frame)
            .iter()
            .filter(|_| visible)
            .map(|r| r.rect)
            .collect();
        let key: Vec<_> = rects
            .iter()
            .chain(controls.iter())
            .copied()
            .chain(voice)
            .collect();
        if key != self.previous {
            if show(self.hwnd as HWND, &rects, &controls, voice) && visible {
                self.previous = key;
            } else {
                self.previous.clear();
            }
            if cfg!(debug_assertions)
                && (regions.is_empty() || self.notified == 0 || regions.len() != self.last_count)
            {
                self.last_count = regions.len();
                eprintln!(
                    "GPUI_REGIONS {:?}",
                    regions.iter().map(|r| &r.kind).collect::<Vec<_>>()
                );
            }
        }
        if visible
            && !prepare_sidebar
            && !regions.is_empty()
            && !self.previous.is_empty()
            && self.notified != self.frame.generation
        {
            let generation = self.frame.generation;
            self.notified = generation;
            let parent = self.parent.clone();
            let presentation = self.presentation.clone();
            window.on_next_frame(move |_, _| {
                presentation.update(&parent, Update::Painted(generation));
            });
        }
        if !grids.is_empty()
            && !self.previous.is_empty()
            && self.terminal_ack != self.terminals.generation
        {
            let generation = self.terminals.generation;
            self.terminal_ack = generation;
            let parent = self.parent.clone();
            window.on_next_frame(move |_, _| {
                let _ = parent.emit_to(
                    EventTarget::webview_window(parent.label()),
                    "gpui-terminals-presented",
                    generation,
                );
            });
        }
        if cfg!(debug_assertions) {
            let state = terminal::diagnostics(grids);
            if state != self.terminal_state {
                self.terminal_state = state;
                eprintln!("GPUI_TERMINAL grids={} unicode={} alternate={} selection={} scroll={} cursor={} preedit={}",
                    grids.len(), state & 2 != 0, state & 4 != 0, state & 8 != 0,
                    state & 16 != 0, state & 32 != 0, state & 64 != 0);
            }
        }
        div()
            .size_full()
            .children(
                regions
                    .iter()
                    .map(|r| scene::render(r, scale, self.file_hover))
                    .collect::<Vec<_>>(),
            )
            .when(!grids.is_empty(), |root| {
                root.child(terminal::render(self.terminals.clone(), scale))
            })
    }
}
