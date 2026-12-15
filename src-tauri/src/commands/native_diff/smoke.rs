//! An isolated WebView2 with real command handlers and child HWNDs.
//! Run alone because a Tauri event loop is process-global.
use super::*;
use serde_json::json;
use std::time::Duration;
use windows::{
    core::w,
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

fn children(parent: isize) -> Vec<isize> {
    let mut found = Vec::new();
    let mut after = HWND::default();
    while let Ok(child) =
        unsafe { FindWindowExW(HWND(parent as _), after, w!("KrosnaNativeEditor"), None) }
    {
        if child.0.is_null() {
            break;
        }
        found.push(child.0 as isize);
        after = child;
    }
    found
}

async fn wait_for(mut check: impl FnMut() -> bool) -> Result<(), String> {
    for _ in 0..200 {
        if check() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Err("Native view did not reach expected state".into())
}

async fn exercise(window: WebviewWindow) -> Result<(), String> {
    let parent = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    for split in [true, false] {
        let id = format!("compare-{split}");
        let base = "server:\n  port: 8080\n".to_owned() + &"  # 配置\n".repeat(80);
        let target = base.replace("8080", "8090") + "  debug: true\n";
        let config = json!({"font_size":14.0,"dark":true,"line":1,"colors":[
            0x72abff,0xf77272,0xb7e387,0x7cd4f2,0xfadc86,0xd68fff,
            0x92a7bc,0x182432,0xf4f8ff,0x92a7bc,0x304967,0x5599ff]});
        let summary = open_native_diff(
            window.clone(),
            id.clone(),
            "test.yml".into(),
            base,
            target,
            split,
            Some(false),
            None,
            config,
        )
        .await?;
        if summary.count != 2 || summary.added != 2 || summary.removed != 1 {
            return Err("Unexpected hunk data".into());
        }
        let hwnds = children(parent);
        if hwnds.len() != if split { 2 } else { 1 } {
            return Err("Missing native children".into());
        }
        for (visible, width) in [(true, 800), (false, 800), (true, 801)] {
            let bounds = serde_json::from_value(
                json!({"x":0,"y":0,"width":width,"height":360,"visible":visible}),
            )
            .unwrap();
            update_native_diff(window.clone(), id.clone(), Some(bounds), None, None, None).await?;
            wait_for(|| {
                if split && visible {
                    let mut panes = [RECT::default(); 2];
                    for (&hwnd, rect) in hwnds.iter().zip(&mut panes) {
                        if unsafe { GetWindowRect(HWND(hwnd as _), rect) }.is_err() {
                            return false;
                        }
                    }
                    panes.sort_by_key(|r| r.left);
                    if panes[0].right != panes[1].left || panes[1].right - panes[0].left != width {
                        return false;
                    }
                }
                hwnds
                    .iter()
                    .all(|h| unsafe { IsWindowVisible(HWND(*h as _)).as_bool() == visible })
            })
            .await?;
        }
        unsafe {
            PostMessageW(HWND(hwnds[0] as _), WM_KEYDOWN, WPARAM(0x76), LPARAM(0))
                .map_err(|e| e.to_string())?;
        }
        wait_for(|| platform::current_index(window.label(), &id) == Some(1)).await?;
        update_native_diff(window.clone(), id.clone(), None, None, None, Some(true)).await?;
        close_native_diff(window.clone(), id).await;
        wait_for(|| children(parent).is_empty()).await?;
    }
    Ok(())
}

#[test]
#[ignore = "creates a temporary WebView2 window, run separately"]
fn webview_diff_lifecycle() {
    let profile = tempfile::tempdir().unwrap();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = format!("com.krosna.diffprobe.p{}", std::process::id());
    let app = tauri::Builder::default()
        .any_thread()
        .setup(move |app| {
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "probe",
                tauri::WebviewUrl::External("about:blank".parse()?),
            )
            .inner_size(820., 400.)
            .title("Krosna Git Diff test")
            .focused(false)
            .data_directory(profile.path().into())
            .build()?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _profile = profile;
                let result = tokio::time::timeout(Duration::from_secs(30), exercise(window)).await;
                eprintln!("Git diff WebView2 lifecycle: {result:?}");
                handle.exit(if matches!(result, Ok(Ok(()))) { 0 } else { 1 });
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    assert_eq!(app.run_return(|_, _| {}), 0);
}
