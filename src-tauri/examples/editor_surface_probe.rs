//! Visible WebView2 composition smoke test. Only samples the synthetic test panel.
#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use krosna_native_editor::native::{
        control, run_embedded, EmbeddedAction as Action, EmbeddedEvent as Event, NativeConfig,
    };
    use std::{sync::mpsc, thread, time::Duration};
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    use windows::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    let dir = tempfile::tempdir()?;
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir.path().join("profile"));
    let passed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let success = passed.clone();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = format!("com.krosna.editorprobe.p{}", std::process::id());
    let builder = tauri::Builder::default();
    let setup = move |app: &mut tauri::App| -> Result<(), Box<dyn std::error::Error>> {
        let path = dir.path().join("Sample.java");
        std::fs::write(
            &path,
            "public class Sample {\n    // 示例\n    private int value = 42;\n}\n",
        )?;
        let window =
            WebviewWindowBuilder::new(app, "probe", WebviewUrl::External("about:blank".parse()?))
                .title("Krosna editor display test")
                .inner_size(420., 240.)
                .decorations(false)
                .always_on_top(true)
                .focused(false)
                .data_directory(dir.path().join("profile"))
                .build()?;
        let parent = window.hwnd()?.0 as isize;
        let app = app.handle().clone();
        thread::spawn(move || {
            let _profile = dir;
            let check = || -> Result<(), String> {
                let (tx, rx) = mpsc::channel();
                let config = NativeConfig {
                    indent: 0,
                    hide_numbers: false,
                    locale: "en".into(),
                    font_size: 15.,
                    line: 1,
                    dark: true,
                    recovery: false,
                    ligatures: false,
                    colors: [
                        0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff, 0xffffff,
                        0x182432, 0xffffff, 0xffffff, 0x223344, 0xffffff,
                    ],
                };
                let light = NativeConfig {
                    dark: false,
                    colors: [
                        0x2546c7, 0xa33219, 0x097954, 0x0e7490, 0x8b4513, 0x9333ea, 0x6b7280,
                        0xffffff, 0x20242c, 0x596b88, 0xe5eafa, 0x4263eb,
                    ],
                    ..config.clone()
                };
                let saved_path = path.clone();
                let editor = thread::spawn(move || {
                    run_embedded(path, config, parent, move |e| {
                        let _ = tx.send(e);
                    })
                });
                let Ok(Event::Ready { hwnd }) = rx.recv_timeout(Duration::from_secs(10)) else {
                    return Err("not ready".into());
                };
                let wait = || thread::sleep(Duration::from_millis(400));
                wait();
                window
                    .eval("document.body.style.background='#fcf1db';")
                    .map_err(|e| e.to_string())?;
                wait();
                let pixel = |x, y| unsafe {
                    let mut point = POINT { x, y };
                    assert!(ClientToScreen(HWND(parent as _), &mut point).as_bool());
                    let dc = GetDC(None);
                    let value = GetPixel(dc, point.x, point.y).0;
                    ReleaseDC(None, dc);
                    value
                };
                let show = |visible| {
                    control(
                        hwnd,
                        Action::Bounds {
                            x: 20,
                            y: 20,
                            width: 360,
                            height: 180,
                            visible,
                            occlusions: vec![krosna_native_editor::native::Occlusion {
                                x: 240,
                                y: 24,
                                width: 90,
                                height: 50,
                            }],
                        },
                    )
                };
                let base = pixel(300, 140);
                show(true)?;
                wait();
                let first = pixel(300, 140);
                window
                    .eval("document.body.style.background='#bbeeff';")
                    .map_err(|e| e.to_string())?;
                wait();
                let redraw = pixel(300, 140);
                let menu = pixel(300, 60);
                // Seek a light foreground stroke in the first Java line.
                let ink = (30..68)
                    .step_by(3)
                    .any(|y| (90..250).step_by(5).any(|x| pixel(x, y) & 255 > 100));
                show(false)?;
                wait();
                let hidden = pixel(300, 140);
                show(true)?;
                wait();
                let restored = pixel(300, 140);
                control(hwnd, Action::Configure(light))?;
                wait();
                let light_ink = (30..68)
                    .step_by(3)
                    .any(|y| (90..250).step_by(5).any(|x| pixel(x, y) & 255 < 180));
                let paper = pixel(300, 166);
                eprintln!("light background={paper:06x} ink={light_ink}");
                eprintln!("base={base:06x} first={first:06x} redraw={redraw:06x} hidden={hidden:06x} restored={restored:06x} menu={menu:06x} ink={ink}");
                // Exercise native input, the idle timer, worker wake-up and Tab
                // acceptance against only this synthetic Java document.
                control(hwnd, Action::Reveal(2))?;
                control(hwnd, Action::Focus)?;
                wait();
                let post = |msg, code| unsafe {
                    PostMessageW(HWND(hwnd as _), msg, WPARAM(code), LPARAM(1))
                        .map_err(|e| e.to_string())
                };
                for unit in "pri".encode_utf16() {
                    post(WM_CHAR, unit as usize)?;
                }
                wait();
                post(WM_KEYDOWN, 9)?;
                control(hwnd, Action::Save)?;
                loop {
                    match rx
                        .recv_timeout(Duration::from_secs(4))
                        .map_err(|e| e.to_string())?
                    {
                        Event::Saved => break,
                        Event::Error(e) => return Err(e),
                        _ => {}
                    }
                }
                let contents = std::fs::read_to_string(saved_path).map_err(|e| e.to_string())?;
                let completed = contents.lines().nth(1) == Some("private    // 示例");
                eprintln!("completion accepted={completed}");
                control(hwnd, Action::CloseIfClean)?;
                editor.join().unwrap()?;
                if !completed {
                    return Err("Java completion or Tab acceptance failed".into());
                }
                if !ink
                    || !light_ink
                    || paper != 0xffffff
                    || menu != 0xffeebb
                    || [first, redraw, restored] != [0x322418; 3]
                    || hidden != 0xffeebb
                    || base != 0xdbf1fc
                {
                    return Err("unexpected surface colors".into());
                }
                Ok(())
            };
            let result = check();
            eprintln!("editor display: {result:?}");
            success.store(result.is_ok(), std::sync::atomic::Ordering::Release);
            app.exit(if result.is_ok() { 0 } else { 1 });
        });
        Ok(())
    };
    builder.setup(setup).run(context)?;
    if !passed.load(std::sync::atomic::Ordering::Acquire) {
        return Err("editor display failed".into());
    }
    Ok(())
}
