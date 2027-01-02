use super::*;
use std::fs;
use std::io::Write;

pub(super) fn test_window(
    mut session: Session,
    listener: embedded::Listener,
) -> Result<(WindowGuard, Window)> {
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("editor input"),
            WS_POPUP,
            0,
            0,
            640,
            360,
            None,
            None,
            None,
            None,
        )?
    };
    let _guard = WindowGuard(hwnd);
    let config = NativeConfig {
        locale: String::new(),
        ligatures: false,
        recovery: false,
        line: 1,
        indent: 0,
        hide_numbers: false,
        font_size: 14.,
        dark: false,
        colors: [0xabcdef; crate::native::EDITOR_COLOR_COUNT],
    };
    let mut view = View::new(hwnd, &config, &session)?;
    view.paint(&mut session, false)?;
    let editor = Window {
        embedded: embedded::Connection::new(hwnd, listener),
        loading: false,
        session,
        view,
        config,
        drag: Drag::None,
        focused: false,
        wheel: [0; 3],
        suggest_pending: false,
        completion: None,
        shutdown_revision: None,
    };
    Ok((_guard, editor))
}

#[test]
fn rapid_fold_clicks_toggle_on_every_press() -> Result<()> {
    let (_dir, session) = sample("fn example() {\n    work();\n}\nafter\n")?;
    let (guard, mut editor) = test_window(session, Box::new(|_| {}))?;
    let hwnd = guard.0;
    let view = &editor.view;
    let x = ((view.gutter - 11.) * view.scale).round() as isize;
    let y = (view.line_height() * view.scale).round() as isize;
    let point = LPARAM((y << 16) | x);
    for (press, next_row) in [
        (WM_LBUTTONDOWN, 3),
        (WM_LBUTTONDBLCLK, 1),
        (WM_LBUTTONDOWN, 3),
    ] {
        editor.event(hwnd, press, WPARAM(1), point)?;
        editor.event(hwnd, WM_LBUTTONUP, WPARAM(0), point)?;
        assert_eq!(editor.view.next_visible(0, 1), next_row, "press {press}");
    }
    assert!(!editor.session.doc.dirty());
    Ok(())
}

#[test]
fn blame_hover_and_click_are_scoped_to_clean_visible_line() -> Result<()> {
    let (_dir, session) = sample(&format!(
        "let a = 1;\n{}\n{}",
        "x".repeat(500),
        "b\n".repeat(100)
    ))?;
    let (send, recv) = std::sync::mpsc::channel();
    let (request, requests) = std::sync::mpsc::channel();
    let (guard, mut e) = test_window(
        session,
        Box::new(move |event| match event {
            EmbeddedEvent::OpenCommit(hash) => {
                let _ = send.send(hash);
            }
            EmbeddedEvent::BlamePatch { line, hash } => {
                let _ = request.send((line, hash));
            }
            _ => {}
        }),
    )?;
    let hwnd = guard.0;
    let info = BlameInfo {
        hash: "0123456789abcdef".repeat(3),
        author: "张三".into(),
        date: "2026-12-14".into(),
        summary: "修复光标".into(),
        body: "More details 🌱\n".repeat(120),
    };
    let send_blame = |e: &mut Window, line, info| -> Result<()> {
        control(hwnd.0 as isize, EmbeddedAction::Blame { line, info })?;
        e.event(hwnd, embedded::COMMAND, WPARAM(0), LPARAM(0))?;
        e.view.paint(&mut e.session, true)
    };
    e.suggest_pending = true;
    send_blame(&mut e, 1, Some(info.clone()))?;
    assert!(e.suggest_pending);
    e.suggest_pending = false;
    let y = e.view.line_height();
    let x = (0..640)
        .find(|x| e.view.blame.hit(*x as f32, y).is_some())
        .expect("inline hint") as f32
        + 8.;
    let detail = y + 48.;
    let scale = e.view.scale;
    let point =
        |y: f32| LPARAM((((y * scale).round() as isize) << 16) | (x * scale).round() as isize);
    assert_eq!(e.view.blame.hit(x, detail), None);
    e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), point(y))?;
    e.event(hwnd, 0x02A1, WPARAM(0), point(y))?;
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, detail), Some(info.hash.as_str()));
    let (line, hash) = requests.try_recv()?;
    assert_eq!(line, 1);
    assert_eq!(hash, info.hash);
    control(
        hwnd.0 as isize,
        EmbeddedAction::BlamePatch {
            line,
            hash,
            rows: vec!["- let a = 0;".into(), "+ let a = 1;".into()],
        },
    )?;
    e.event(hwnd, embedded::COMMAND, WPARAM(0), LPARAM(0))?;
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, detail), Some(info.hash.as_str()));
    assert!(e.view.blame.patch_request().is_none());
    e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), point(detail))?;
    e.event(hwnd, WM_LBUTTONDOWN, WPARAM(1), point(detail))?;
    assert_eq!(recv.try_recv()?, info.hash);
    assert_eq!(e.session.head, 0);
    e.event(hwnd, 0x02A3, WPARAM(0), LPARAM(0))?;
    assert_eq!(e.view.blame.hit(x, detail), None);
    e.event(hwnd, WM_LBUTTONDOWN, WPARAM(1), point(y))?;
    assert_eq!(recv.try_recv()?, info.hash);
    e.session.select(1, true);
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    e.session.select(0, false);
    e.session.prompt = Some(session::Prompt::Find);
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    e.session.prompt = None;
    e.view.blame.loading = true;
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    e.view.blame.loading = false;
    e.view.scroll_pixels(&e.session, 200.);
    e.view.paint(&mut e.session, true)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    e.view.scroll_pixels(&e.session, -200.);
    send_blame(&mut e, 2, None)?;
    assert_eq!(e.view.blame.hit(x, y), Some(info.hash.as_str()));
    send_blame(&mut e, 1, None)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    let second = e.session.doc.line_start(1)?;
    e.session.select(second, false);
    send_blame(&mut e, 2, Some(info.clone()))?;
    assert!((0..640).all(|x| e.view.blame.hit(x as f32, y * 2.).is_none()));
    e.session.select(0, false);
    send_blame(&mut e, 1, Some(info.clone()))?;
    e.session.insert_text("x")?;
    e.changed(hwnd)?;
    assert_eq!(e.view.blame.hit(x, y), None);
    send_blame(&mut e, 1, Some(info))?;
    assert_eq!(e.view.blame.hit(x, y), None);
    Ok(())
}

#[test]
fn gutter_and_fold_rail_use_arrow_until_first_code_pixel() {
    for (scale, boundary) in [(1., 74), (1.25, 93), (1.5, 111), (2., 148)] {
        let gutter = boundary as f32 / scale;
        for x in [0, boundary / 2, boundary - 1] {
            assert_eq!(editor_cursor(x, scale, gutter), IDC_ARROW);
        }
        assert_eq!(editor_cursor(boundary, scale, gutter), IDC_IBEAM);
        assert_eq!(editor_cursor(boundary + 40, scale, gutter), IDC_IBEAM);
    }
}

fn sample(text: &str) -> Result<(tempfile::TempDir, Session)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("native.rs");
    fs::write(&path, text)?;
    Ok((dir, Session::new(Document::open(&path)?, 1)?))
}

fn type_text(s: &mut Session, text: &str) -> Result<()> {
    for unit in text.encode_utf16() {
        s.insert_char(unit)?;
    }
    Ok(())
}

fn key(s: &mut Session, key: VIRTUAL_KEY, ctrl: bool) -> Result<()> {
    assert!(s.key(HWND::default(), key, ctrl, false, 10)?);
    Ok(())
}

#[test]
fn selection_unicode_navigation_undo_save() -> Result<()> {
    let (_dir, mut s) = sample("one\r\n二🦀\r\nthree")?;
    key(&mut s, VK_END, false)?;
    key(&mut s, VK_DOWN, false)?;
    assert_eq!(s.head, 12);
    key(&mut s, VK_BACK, false)?;
    assert_eq!(s.head, 8);
    key(&mut s, VK_Z, true)?;
    assert!(!s.doc.dirty());
    key(&mut s, VK_RIGHT, false)?;
    assert_eq!(s.head, 14);
    s.select_word(15)?;
    type_text(&mut s, "中文😀")?;
    key(&mut s, VK_RETURN, false)?;
    key(&mut s, VK_S, true)?;
    assert_eq!(
        fs::read_to_string(s.doc.path())?,
        "one\r\n二🦀\r\n中文😀\r\n"
    );
    Ok(())
}

#[test]
fn prompt_replace_next_go_to_line() -> Result<()> {
    let (_dir, mut s) = sample("a b\na b\n")?;
    key(&mut s, VK_H, true)?;
    type_text(&mut s, "a")?;
    key(&mut s, VK_RETURN, false)?;
    assert_eq!(s.range(), 0..1);
    type_text(&mut s, "二")?;
    key(&mut s, VK_RETURN, false)?;
    assert_eq!(s.range(), 6..7);
    key(&mut s, VK_ESCAPE, false)?;
    key(&mut s, VK_G, true)?;
    type_text(&mut s, "3")?;
    key(&mut s, VK_RETURN, false)?;
    assert_eq!(s.head, s.doc.len());
    assert_eq!(s.doc.read_text(0, 100)?, "二 b\na b\n");
    Ok(())
}

#[test]
fn hidden_hwnd_directwrite_hit_test_and_direct2d_paint() -> Result<()> {
    let (_dir, mut s) = sample(&format!(
        "let value = \"中文🦀\";\r\n\n{}\n",
        "a".repeat(65536)
    ))?;
    let config = NativeConfig {
        ligatures: false,
        recovery: false,
        locale: "zh-CN".into(),
        indent: 0,
        hide_numbers: false,
        font_size: 14.,
        dark: true,
        line: 1,
        colors: [0xefece9; crate::native::EDITOR_COLOR_COUNT],
    };
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!(""),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            620,
            440,
            None,
            None,
            None,
            None,
        )?;
        let mut v = View::new(hwnd, &config, &s)?;
        v.reveal(&mut s)?;
        v.paint(&mut s, true)?;
        assert_eq!(v.hit(&mut s, v.gutter, 10.)?, 0);
        assert_eq!(v.hit(&mut s, 500., 10.)?, s.doc.line_end(0)?);
        s.select(3, true);
        v.paint(&mut s, true)?;
        let end = s.doc.line_end(2)?;
        s.select(end, false);
        v.reveal(&mut s)?;
        v.paint(&mut s, true)?;
        assert!(v.caret.x > 0 && v.caret.x < 620);
        drop(v);
        DestroyWindow(hwnd)?;
    }
    Ok(())
}

#[test]
#[ignore = "manual release-mode measurement of preview, activation, and paint calls"]
fn benchmark_viewport() -> Result<()> {
    use std::time::{Duration, Instant};
    let mib = std::env::var("KROSNA_BENCH_MIB")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(300);
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("source.ts");
    let mut file = fs::File::create(&path)?;
    let block = crate::tests::code_sample(1024 * 1024 - 16);
    for i in 0..mib {
        write!(file, "{i:015}\n{block}")?;
    }
    drop(file);
    let config = NativeConfig {
        ligatures: false,
        recovery: false,
        locale: "zh-CN".into(),
        indent: 0,
        hide_numbers: false,
        font_size: 14.,
        dark: true,
        line: 1,
        colors: [0xefece9; crate::native::EDITOR_COLOR_COUNT],
    };
    for pass in 1..=2 {
        let start = Instant::now();
        // Match run_window: source I/O overlaps hidden HWND creation.
        let input = path.clone();
        let worker = std::thread::spawn(move || opening::start(&input));
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!(""),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1100,
                760,
                None,
                None,
                None,
                None,
            )?
        };
        let created = start.elapsed();
        let (first, pending) = worker.join().unwrap()?;
        let mut session = Session::new(first, 1)?;
        let source = start.elapsed();
        let mut view = View::new(hwnd, &config, &session)?;
        let device = start.elapsed();
        view.reveal(&mut session)?;
        view.paint(&mut session, true)?;
        let preview = start.elapsed();
        eprintln!(
            "window={created:?} waitingForSource={:?} device={:?} paint={:?}",
            source - created,
            device - source,
            preview - device
        );
        if let Some(mut task) = pending {
            loop {
                if let Some(doc) = task.poll()? {
                    session = Session::new(doc, 1)?;
                    view.reset_snapshot(hwnd, &session);
                    view.reveal(&mut session)?;
                    view.paint(&mut session, true)?;
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let ready = start.elapsed();
        let mut scroll = Vec::new();
        for _ in 0..200 {
            let frame = Instant::now();
            view.scroll(&session, 3);
            view.paint(&mut session, true)?;
            scroll.push(frame.elapsed());
        }
        scroll.sort_unstable();
        let mut fine = Vec::new();
        for _ in 0..200 {
            let frame = Instant::now();
            view.scroll_pixels(&session, 3.75);
            view.paint(&mut session, true)?;
            fine.push(frame.elapsed());
        }
        fine.sort_unstable();
        eprintln!(
            "pixel scroll paint P50={:?} P95={:?} P99={:?}",
            fine[99], fine[189], fine[197]
        );
        eprintln!("hidden HWND pass={pass} MiB={mib} firstPaint={preview:?} fullPaint={ready:?} scrollPaintP95={:?}", scroll[189]);
        drop(view);
        unsafe {
            DestroyWindow(hwnd)?;
        }
    }
    Ok(())
}

#[test]
fn search_slices_wrap_reverse_and_cancel() -> Result<()> {
    let block = 256 * 1024;
    let text = format!("{}目标{}目标", "a".repeat(block - 2), "b".repeat(9 * block));
    let (_dir, mut s) = sample(&text)?;
    key(&mut s, VK_F, true)?;
    s.insert_text("目标")?;
    key(&mut s, VK_RETURN, false)?;
    assert_eq!(s.range(), (block - 2) as u64..(block + 4) as u64);
    key(&mut s, VK_F3, false)?;
    assert!(s.searching());
    let here = s.range();
    key(&mut s, VK_ESCAPE, false)?;
    assert!(!s.searching());
    s.poll_search()?;
    assert_eq!(s.head, here.end);
    key(&mut s, VK_F3, false)?;
    while s.searching() {
        s.poll_search()?;
    }
    assert_eq!(s.head, text.len() as u64);
    s.key(HWND::default(), VK_F3, false, true, 20)?;
    while s.searching() {
        s.poll_search()?;
    }
    assert_eq!(s.range(), here);
    s.select(here.start + 3, false);
    key(&mut s, VK_F3, false)?;
    while s.searching() {
        s.poll_search()?;
    }
    assert_eq!(s.head, text.len() as u64);
    key(&mut s, VK_F3, false)?;
    while s.searching() {
        s.poll_search()?;
    }
    assert_eq!(s.range(), here);
    Ok(())
}

#[test]
fn ime_result_is_one_undoable_edit_and_prompts_do_not_mutate_document() -> Result<()> {
    let (_dir, mut s) = sample("编辑器")?;
    s.locale = locale::Locale::from_tag("zh-CN");
    key(&mut s, VK_A, true)?;
    s.insert_text("输入法🦀")?;
    assert_eq!(s.doc.read_text(0, 40)?, "输入法🦀");
    key(&mut s, VK_Z, true)?;
    assert!(!s.doc.dirty());
    key(&mut s, VK_F, true)?;
    s.insert_text("未找到")?;
    key(&mut s, VK_RETURN, false)?;
    while s.searching() {
        s.poll_search()?;
    }
    assert_eq!(s.message, "未找到匹配项");
    assert_eq!(s.doc.read_text(0, 40)?, "编辑器");
    Ok(())
}

#[test]
fn embedded_editor_is_a_hidden_child_and_obeys_host_commands() -> Result<()> {
    use std::{
        sync::mpsc::channel,
        time::{Duration, Instant},
    };
    use EmbeddedAction as A;
    use EmbeddedEvent as E;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("host.txt");
    fs::write(&path, "first\r\nsecond\r\n")?;
    let parent = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("test parent"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            820,
            680,
            None,
            None,
            None,
            None,
        )?
    };
    let owner = parent.0 as isize;
    let config = NativeConfig {
        ligatures: false,
        recovery: false,
        locale: "zh-CN".into(),
        indent: 0,
        hide_numbers: false,
        font_size: 14.,
        dark: true,
        line: 1,
        colors: [0x77ccbb; crate::native::EDITOR_COLOR_COUNT],
    };
    let (tx, rx) = channel();
    let initial = config.clone();
    let source = path.clone();
    let (check_tx, check_rx) = channel();
    let thread = std::thread::spawn(move || {
        run_embedded(source, initial, owner, move |event| {
            if let E::Ready { hwnd } = event {
                let _ = check_tx.send(probe_accessibility_wait(hwnd));
            }
            let _ = tx.send(event);
        })
    });
    // Creating and positioning a WS_CHILD may send synchronous notifications to its parent.
    let pump = || unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let start = Instant::now();
    let next = || loop {
        if let Ok(event) = rx.try_recv() {
            return event;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30) && !thread.is_finished(),
            "No editor event"
        );
        pump();
    };
    let E::Ready { hwnd } = next() else {
        panic!("Expected child HWND")
    };
    assert_eq!(
        check_rx.try_recv()?,
        (true, true),
        "COM wait must dispatch accessibility messages"
    );
    let child = HWND(hwnd as *mut _);
    assert!(matches!(
        next(),
        E::Status {
            line: 1,
            column: 1,
            dirty: false,
            chars: 15,
            selected: 0,
            complete: true,
            crlf: true,
            tab_size: 4,
            cursor_count: 1,
            read_only: false,
            insert_spaces: false
        }
    ));
    unsafe {
        assert_eq!(GetParent(child)?, parent);
        let style = GetWindowLongPtrW(child, GWL_STYLE) as u32;
        assert_ne!(style & WS_CHILD.0, 0);
        assert_eq!(style & WS_VISIBLE.0, 0);
    }
    let bounds = |visible| A::Bounds {
        occlusions: Vec::new(),
        x: 32,
        y: 44,
        width: 516,
        height: 347,
        visible,
    };
    let mut clipped = bounds(true);
    if let A::Bounds { occlusions, .. } = &mut clipped {
        occlusions.push(Occlusion {
            x: 40,
            y: 10,
            width: 90,
            height: 80,
        });
        occlusions.push(Occlusion {
            x: 90,
            y: 20,
            width: 80,
            height: 90,
        });
    }
    control(hwnd, clipped)?;
    control(
        hwnd,
        A::Configure(NativeConfig {
            locale: "ja-JP".into(),
            font_size: 18.,
            ..config
        }),
    )?;
    control(hwnd, A::Reveal(2))?;
    assert!(matches!(
        next(),
        E::Status {
            line: 2,
            column: 1,
            dirty: false,
            ..
        }
    ));
    unsafe {
        let mut client = RECT::default();
        GetClientRect(child, &mut client)?;
        assert_eq!((client.right, client.bottom), (516, 347));
        assert_ne!(GetWindowLongPtrW(child, GWL_STYLE) as u32 & WS_VISIBLE.0, 0);
        let region = CreateRectRgn(0, 0, 0, 0);
        assert_ne!(GetWindowRgn(child, region), RGN_ERROR);
        assert!(PtInRegion(region, 5, 5).as_bool());
        assert!(!PtInRegion(region, 55, 25).as_bool());
        assert!(!PtInRegion(region, 100, 45).as_bool());
        assert!(!PtInRegion(region, 140, 70).as_bool());
        assert!(PtInRegion(region, 200, 100).as_bool());
        let _ = DeleteObject(region);
    }
    control(hwnd, bounds(true))?;
    control(hwnd, A::Reveal(1))?;
    assert!(matches!(next(), E::Status { line: 1, .. }));
    control(hwnd, A::Reveal(2))?;
    assert!(matches!(next(), E::Status { line: 2, .. }));
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        // No region assigned means all of the child is available again.
        assert_eq!(GetWindowRgn(child, region), RGN_ERROR);
        let _ = DeleteObject(region);
        PostMessageW(child, WM_CHAR, WPARAM('!' as usize), LPARAM(0))?;
    }
    assert!(matches!(
        next(),
        E::Status {
            line: 2,
            column: 2,
            dirty: true,
            ..
        }
    ));
    control(hwnd, bounds(false))?;
    control(hwnd, A::CloseIfClean)?;
    assert!(matches!(next(), E::CloseCancelled));
    assert_eq!(
        unsafe { GetWindowLongPtrW(child, GWL_STYLE) } as u32 & WS_VISIBLE.0,
        0
    );
    control(hwnd, A::Reload)?;
    assert!(matches!(next(), E::ReloadFailed));
    assert!(matches!(next(), E::Error(_)));
    control(hwnd, A::Save)?;
    assert!(matches!(next(), E::Status { dirty: false, .. }));
    assert!(matches!(next(), E::Saved));
    assert_eq!(fs::read_to_string(&path)?, "first\r\n!second\r\n");
    fs::write(&path, "externally changed")?;
    control(hwnd, A::Reload)?;
    assert!(matches!(
        next(),
        E::Status {
            line: 1,
            dirty: false,
            crlf: false,
            ..
        }
    ));
    assert!(matches!(next(), E::Reloaded));
    unsafe {
        PostMessageW(child, WM_CHAR, WPARAM('X' as usize), LPARAM(0))?;
    }
    assert!(matches!(next(), E::Status { dirty: true, .. }));
    fs::write(&path, "another writer")?;
    control(hwnd, A::Save)?;
    assert!(matches!(next(), E::SaveFailed));
    assert!(matches!(next(), E::Error(_)));
    control(hwnd, A::Discard)?;
    loop {
        pump();
        if let Ok(event) = rx.try_recv() {
            assert!(matches!(event, E::Closed));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(30));
    }
    assert!(control(hwnd, A::Save).is_err());
    while !thread.is_finished() {
        pump();
    }
    thread.join().unwrap()?;
    assert_eq!(fs::read_to_string(&path)?, "another writer");
    unsafe {
        assert!(!IsWindow(child).as_bool());
        DestroyWindow(parent)?;
    }
    Ok(())
}

#[test]
fn java_completion_folding_multiple_selection_and_undo_share_one_document() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Controller.java");
    let original="class Controller {\r\n    String name;\r\n    void check() {\r\n        name.tri\r\n    }\r\n}\r\n";
    fs::write(&path, original)?;
    let mut s = Session::new(Document::open(&path)?, 1)?;
    let config = NativeConfig {
        indent: 0,
        hide_numbers: false,
        font_size: 14.,
        dark: false,
        locale: "zh-CN".into(),
        ligatures: false,
        recovery: false,
        line: 1,
        colors: [0x445566; crate::native::EDITOR_COLOR_COUNT],
    };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Completion test"),
            WS_POPUP,
            0,
            0,
            560,
            310,
            None,
            None,
            None,
            None,
        )?
    };
    let _guard = WindowGuard(hwnd);
    let mut v = View::new(hwnd, &config, &s)?;
    let at = s.doc.line_end(3)?;
    s.select(at, false);
    v.reveal(&mut s)?;
    let suggestions = completion::suggest(&mut s, true)?.ok_or("missing trim")?;
    assert_eq!(suggestions.items[0].label, "trim");
    v.offer(&s, suggestions, false);
    v.paint(&mut s, true)?;
    assert!(!v.accept_popup(&mut s, true, None)?);
    assert!(!s.doc.dirty());
    let suggestions = completion::suggest(&mut s, true)?.unwrap();
    v.offer(&s, suggestions, true);
    v.paint(&mut s, true)?;
    assert!(v.accept_popup(&mut s, true, None)?);
    assert_eq!(s.doc.read_text(0, 1024)?, original.replace(".tri", ".trim"));
    key(&mut s, VK_Z, true)?;
    assert_eq!(s.doc.read_text(0, 1024)?, original);
    assert!(v.set_fold(&mut s, 2, true)?);
    assert_eq!(v.next_visible(2, 1), 5);
    let first = original.find("name").unwrap() as u64;
    s.select(first, false);
    key(&mut s, VK_D, true)?;
    key(&mut s, VK_D, true)?;
    assert_eq!(s.cursor_count(), 2);
    v.reveal(&mut s)?;
    v.paint(&mut s, true)?;
    assert_eq!(v.next_visible(2, 1), 3);
    s.insert_text("名称")?;
    assert_eq!(s.doc.read_text(0, 1024)?, original.replace("name", "名称"));
    key(&mut s, VK_Z, true)?;
    assert!(!s.doc.dirty());
    assert_eq!(s.doc.read_text(0, 1024)?, original);
    Ok(())
}

#[test]
fn symbol_request_preserves_dirty_buffer_and_utf16_column() -> Result<()> {
    let (_dir, mut session) = sample("😀 名称();")?;
    session.select(session.doc.len(), false);
    type_text(&mut session, "!")?;
    let (send, recv) = std::sync::mpsc::channel();
    let (guard, mut editor) = test_window(
        session,
        Box::new(move |event| {
            if let EmbeddedEvent::Navigate(json) = event {
                let _ = send.send(json);
            }
        }),
    )?;
    editor.navigate_symbol(8, true)?;
    let request: serde_json::Value = serde_json::from_str(&recv.try_recv()?)?;
    assert_eq!(request["symbol"], "名称");
    assert_eq!(request["column"], 4);
    assert_eq!(request["content"], "😀 名称();!");
    assert_eq!(request["references"], true);
    control(guard.0 .0 as isize, EmbeddedAction::RevealAt(1, 4))?;
    editor.event(guard.0, embedded::COMMAND, WPARAM(0), LPARAM(0))?;
    assert_eq!(editor.session.head, 5);
    assert!(editor.session.doc.dirty());
    Ok(())
}

// 模拟取词钩子在子窗口线程等待 COM 返回时，宿主反向查询该窗口。
// 超时只用于限制回归测试的最长等待时间。
fn probe_accessibility_wait(hwnd: isize) -> (bool, bool) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Com::CoWaitForMultipleHandles;
    let caller = std::thread::spawn(move || unsafe {
        std::thread::sleep(std::time::Duration::from_millis(30));
        SendMessageTimeoutW(
            HWND(hwnd as _),
            WM_GETOBJECT,
            WPARAM(0),
            LPARAM(-4),
            SMTO_BLOCK,
            1500,
            None,
        )
        .0 != 0
    });
    let pumped =
        unsafe { CoWaitForMultipleHandles(0, 2500, &[HANDLE(caller.as_raw_handle())]) }.is_ok();
    (pumped, caller.join().unwrap_or(false))
}
