//! 浮窗只占胶囊形状的区域，鼠标和键盘始终交给下方应用。
use crate::surface;
use gpui::{Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, rc::Rc};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

// 中心由后台按前台应用的工作区计算。多留一些垂直空间，容纳高 DPI 下的波形。
const WIDTH: i32 = 520;
const HEIGHT: i32 = 192;

#[derive(Clone)]
pub(super) struct Popup {
    hwnd: isize,
    clip: Rc<Cell<Option<[i32; 4]>>>,
}

impl Popup {
    #[cfg(test)]
    pub(super) fn visible_clip(&self) -> Option<[i32; 4]> {
        let h = self.hwnd as HWND;
        let required =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        unsafe {
            let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if IsWindowVisible(h) == 0
                || GetForegroundWindow() == h
                || style & required != required
                || style & WS_EX_APPWINDOW != 0
            {
                return None;
            }
        }
        self.clip.get()
    }

    pub(super) fn create(window: &Window, (x, y): (i32, i32)) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let hwnd = handle.hwnd.get();
        let h = hwnd as HWND;
        unsafe {
            SetWindowLongW(h, GWL_STYLE, WS_POPUP as i32);
            let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            SetWindowLongW(
                h,
                GWL_EXSTYLE,
                ((style & !WS_EX_APPWINDOW)
                    | WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE) as i32,
            );
            if SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA) == 0 {
                return None;
            }
            // 首次布局完成前不要露出矩形底色。
            let empty = CreateRectRgn(0, 0, 0, 0);
            if empty.is_null() {
                return None;
            }
            if SetWindowRgn(h, empty, 0) == 0 {
                DeleteObject(empty);
                return None;
            }
            if SetWindowPos(
                h,
                HWND_TOPMOST,
                x - WIDTH / 2,
                y - HEIGHT / 2,
                WIDTH,
                HEIGHT,
                SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            ) == 0
            {
                return None;
            }
        }
        surface::notify_size(hwnd);
        Some(Self {
            hwnd,
            clip: Rc::default(),
        })
    }

    pub(super) fn restore(&self) {
        let h = self.hwnd as HWND;
        unsafe {
            if IsWindowVisible(h) == 0 || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0
            {
                SetWindowPos(
                    h,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    pub(super) fn clip_to(&self, bounds: Bounds<Pixels>, scale: f32) {
        let [x, y, w, h] = [
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.width,
            bounds.size.height,
        ]
        .map(|n| (f32::from(n) * scale).round() as i32);
        let rect = [x, y, w, h];
        if self.clip.get() == Some(rect)
            || w < 1
            || h < 1
            || x < 0
            || y < 0
            || x + w > WIDTH + 1
            || y + h > HEIGHT + 1
        {
            return;
        }
        unsafe {
            let region = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, h, h);
            if region.is_null() {
                return;
            }
            // 成功后区域所有权由系统接管。
            if SetWindowRgn(self.hwnd as HWND, region, 1) == 0 {
                DeleteObject(region);
                return;
            }
        }
        self.clip.set(Some(rect));
    }
}
