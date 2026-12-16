//! 把 GPUI 工作区嵌入原无边框系统窗口，保留原窗口事件及 WebView2 控制器。
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::*,
};

fn own_window(hwnd: HWND) -> bool {
    let mut pid = 0;
    !hwnd.is_null()
        && unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != 0
        && pid == std::process::id()
}

fn size(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    (unsafe { GetClientRect(hwnd, &mut rect) } != 0 && rect.right > 0 && rect.bottom > 0)
        .then_some((rect.right, rect.bottom))
}

pub fn prepare(root: isize, host: isize) -> Result<(), String> {
    let (root, host) = (root as HWND, host as HWND);
    if !own_window(root) || !own_window(host) || root == host {
        return Err("invalid workspace".into());
    }
    // 在 GPUI 所属线程设置子窗口样式，禁止激活、移动或替换原顶层窗口。
    unsafe {
        SetWindowLongW(
            host,
            GWL_STYLE,
            (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as i32,
        );
        let ex = GetWindowLongW(host, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            host,
            GWL_EXSTYLE,
            (ex & !(WS_EX_APPWINDOW | WS_EX_TOPMOST)) as i32,
        );
        SetParent(host, root);
        if GetParent(host) != root {
            return Err("cannot mount GPUI client".into());
        }
        let (w, h) = size(root).unwrap_or((1, 1));
        if SetWindowPos(
            host,
            HWND_BOTTOM,
            0,
            0,
            w,
            h,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        ) == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        // attach 在 GPUI 构造视图时执行，首次 SetWindowPos 可能早于 resize 回调安装。
        // 等本轮构造返回再同步客户区，避免保留 GPUI 默认的显示器尺寸。
        notify_size(host as isize);
    }
    Ok(())
}

pub fn mount(root: isize, host: isize, child: isize) -> Result<(), String> {
    let (root, host, child) = (root as HWND, host as HWND, child as HWND);
    if !own_window(root) || !own_window(host) || !own_window(child) || child == host {
        return Err("invalid browser".into());
    }
    unsafe {
        if GetParent(child) != root || GetParent(host) != root {
            return Err("unexpected window hierarchy".into());
        }
        let (w, h) = size(root).ok_or("empty client area")?;
        if SetParent(child, host).is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if GetParent(child) != host
            || SetWindowPos(child, HWND_TOP, 0, 0, w, h, SWP_NOACTIVATE) == 0
        {
            SetParent(child, root);
            return Err("browser mount failed".into());
        }
    }
    Ok(())
}

fn workspace_size(minimized: bool, client: Option<(i32, i32)>) -> Option<(i32, i32)> {
    // 恢复期间 IsIconic 可能先于客户区更新，排除仍处于图标大小的矩形。
    client.filter(|&(w, h)| !minimized && w > 1 && h > 1 && (w > 256 || h > 64))
}

// 只由系统窗口提供工作区尺寸。最小化时 Windows 仍可能返回非零的图标尺寸。
pub fn fit(root: isize, host: isize, child: isize) {
    let hwnd = root as HWND;
    if !own_window(hwnd) || unsafe { GetParent(host as HWND) } != hwnd {
        return;
    }
    let Some((w, h)) = workspace_size(unsafe { IsIconic(hwnd) != 0 }, size(hwnd)) else {
        return;
    };
    if cfg!(debug_assertions) {
        eprintln!(
            "GPUI_FIT root={w}x{h} host={:?} webview={:?}",
            size(host as HWND),
            size(child as HWND)
        );
    }
    layout(root, host, w, h);
    layout(host, child, w, h);
}

pub fn layout(parent: isize, child: isize, w: i32, h: i32) {
    let (parent, child) = (parent as HWND, child as HWND);
    if w < 1
        || h < 1
        || !own_window(child)
        || unsafe { GetParent(child) } != parent
        || size(child) == Some((w, h))
    {
        return;
    }
    // 两个消息循环不能同步互等。
    unsafe {
        SetWindowPos(
            child,
            std::ptr::null_mut(),
            0,
            0,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

// 只在已绘制的原生区域让出 WebView，其他像素、弹窗和键盘焦点仍由原界面处理。
// 必须由 WebView 线程调用，成功后区域的所有权转交给 Windows。
pub fn clip(host: isize, child: isize, width: i32, height: i32, rects: &[[i32; 4]]) -> bool {
    use windows_sys::Win32::Graphics::Gdi::*;
    let child = child as HWND;
    if !own_window(child) || unsafe { GetParent(child) } != host as HWND {
        return false;
    }
    unsafe {
        if rects.is_empty() || size(child) != Some((width, height)) {
            SetWindowRgn(child, std::ptr::null_mut(), 1);
            return rects.is_empty();
        }
        // 窗口会自行裁剪客户区。保留扩展空间，避免一次缩小留下永久的小裁剪区。
        let region = CreateRectRgn(0, 0, 32768, 32768);
        if !region.is_null() {
            let complete = rects.iter().all(|&[x, y, w, h]| {
                let tile = CreateRectRgn(x, y, x + w, y + h);
                if tile.is_null() {
                    return false;
                }
                let result = CombineRgn(region, region, tile, RGN_DIFF);
                DeleteObject(tile);
                result != 0
            });
            if complete && SetWindowRgn(child, region, 1) != 0 {
                return true;
            }
            DeleteObject(region);
        }
        SetWindowRgn(child, std::ptr::null_mut(), 1);
        eprintln!("GPUI chrome fallback: failed to set WebView region");
        false
    }
}

#[test]
fn minimized_bounds_never_replace_the_workspace() {
    assert_eq!(workspace_size(true, Some((144, 18))), None);
    assert_eq!(workspace_size(false, Some((144, 18))), None);
    assert_eq!(workspace_size(false, None), None);
    assert_eq!(workspace_size(false, Some((1, 1))), None);
    assert_eq!(
        workspace_size(false, Some((2560, 1392))),
        Some((2560, 1392))
    );
}

pub fn notify_size(host: isize) {
    let host = host as HWND;
    if own_window(host) {
        if let Some((width, height)) = size(host) {
            unsafe {
                PostMessageW(
                    host,
                    WM_SIZE,
                    SIZE_RESTORED as usize,
                    ((height as isize) << 16) | width as isize,
                );
            }
        }
    }
}
