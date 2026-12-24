//! Windows 系统托盘支持：隐藏到托盘后保留后台终端，支持左键恢复与右键菜单退出。
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    sync::{
        atomic::{AtomicIsize, Ordering},
        Arc, Mutex,
    },
    thread,
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW,
                LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow,
                SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage, GWLP_USERDATA,
                IDI_APPLICATION, MF_STRING, MSG, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN,
                TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
                WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
            },
        },
    },
};

const WM_TRAY: u32 = WM_APP + 42;
const CMD_SHOW: usize = 1001;
const CMD_QUIT: usize = 1002;
const TRAY_UID: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Project(gpui::EntityId),
    Quit,
}

#[derive(Clone)]
struct Menu {
    show: String,
    quit: String,
    projects: std::collections::BTreeMap<gpui::EntityId, String>,
}
struct TrayContext {
    tx: async_channel::Sender<TrayAction>,
    labels: Arc<Mutex<Menu>>,
}

pub struct Tray {
    hwnd: Arc<AtomicIsize>,
    labels: Arc<Mutex<Menu>>,
}

impl Tray {
    pub fn start(
        show_label: String,
        quit_label: String,
    ) -> Result<(Self, async_channel::Receiver<TrayAction>), String> {
        let (tx, rx) = async_channel::unbounded();
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let labels = Arc::new(Mutex::new(Menu {
            show: show_label,
            quit: quit_label,
            projects: Default::default(),
        }));
        let slot = hwnd_slot.clone();
        let shared_labels = labels.clone();
        let (ready, status) = std::sync::mpsc::sync_channel(0);
        thread::Builder::new()
            .name("krosna-native-tray".into())
            .spawn(move || run_tray_loop(tx, slot, shared_labels, ready))
            .map_err(|e| e.to_string())?;
        status
            .recv_timeout(std::time::Duration::from_secs(3))
            .map_err(|e| e.to_string())?;
        Ok((
            Self {
                hwnd: hwnd_slot,
                labels,
            },
            rx,
        ))
    }

    pub fn add(&self, id: gpui::EntityId, path: &std::path::Path) {
        let mut menu = self.labels.lock().unwrap_or_else(|e| e.into_inner());
        menu.projects
            .insert(id, path.display().to_string().replace('&', "&&"));
    }
    pub fn remove(&self, id: gpui::EntityId) -> bool {
        let mut menu = self.labels.lock().unwrap_or_else(|e| e.into_inner());
        menu.projects.remove(&id);
        menu.projects.is_empty()
    }
    pub fn ids(&self) -> Vec<gpui::EntityId> {
        self.labels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .projects
            .keys()
            .copied()
            .collect()
    }
    pub fn update_labels(&self, show_label: String, quit_label: String) {
        if let Ok(mut guard) = self.labels.lock() {
            guard.show = show_label;
            guard.quit = quit_label;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let raw = self.hwnd.swap(0, Ordering::AcqRel);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(HWND(raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text).encode_wide().chain(Some(0)).collect()
}

fn window_hwnd(window: &gpui::Window) -> Option<HWND> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn hide_window(window: &gpui::Window) {
    if let Some(hwnd) = window_hwnd(window) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

pub fn show_window(window: &gpui::Window) {
    if let Some(hwnd) = window_hwnd(window) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            if windows::Win32::UI::WindowsAndMessaging::IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn run_tray_loop(
    tx: async_channel::Sender<TrayAction>,
    hwnd_slot: Arc<AtomicIsize>,
    labels: Arc<Mutex<Menu>>,
    ready: std::sync::mpsc::SyncSender<()>,
) {
    unsafe {
        let Ok(hinstance) = GetModuleHandleW(None) else {
            return;
        };
        let class_name = wide("KrosnaNativeTrayWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) else {
            return;
        };
        let ctx = Box::into_raw(Box::new(TrayContext { tx, labels }));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx as isize);
        hwnd_slot.store(hwnd.0 as isize, Ordering::Release);

        let icon = LoadIconW(hinstance, PCWSTR(1 as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: icon,
            ..Default::default()
        };
        for (dst, src) in nid.szTip.iter_mut().zip(wide("Krosna")) {
            *dst = src;
        }
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() || ready.send(()).is_err() {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyWindow(hwnd);
            hwnd_slot.store(0, Ordering::Release);
            let _ = Box::from_raw(ctx);
            return;
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        hwnd_slot.store(0, Ordering::Release);
        let _ = Box::from_raw(ctx);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY => {
            let event = (lparam.0 & 0xffff) as u32;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TrayContext;
            if !ptr.is_null() {
                let ctx = &*ptr;
                match event {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        let _ = ctx.tx.try_send(TrayAction::Show);
                    }
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        show_context_menu(hwnd, ctx);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_context_menu(hwnd: HWND, ctx: &TrayContext) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let items = ctx.labels.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let show_w = wide(&items.show);
    let quit_w = wide(&items.quit);
    let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(show_w.as_ptr()));
    const PROJECT: usize = 2000;
    for (index, path) in items.projects.values().enumerate() {
        let text = wide(path);
        let _ = AppendMenuW(menu, MF_STRING, PROJECT + index, PCWSTR(text.as_ptr()));
    }
    let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_w.as_ptr()));
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let selected = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    match selected.0 as usize {
        CMD_SHOW => {
            let _ = ctx.tx.try_send(TrayAction::Show);
        }
        command if command >= PROJECT => {
            if let Some(id) = items.projects.keys().nth(command - PROJECT) {
                let _ = ctx.tx.try_send(TrayAction::Project(*id));
            }
        }
        CMD_QUIT => {
            let _ = ctx.tx.try_send(TrayAction::Quit);
        }
        _ => {}
    }
}
