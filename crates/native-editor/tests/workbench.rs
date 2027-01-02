//! Windows integration test with a real message-pumping parent on a separate
//! thread from the editor. KROSNA_BENCH_MIB=300 exercises a larger fixture.
#![cfg(windows)]
use krosna_native_editor::native::{
    control, run_embedded, EmbeddedAction as Action, EmbeddedEvent as Event, NativeConfig,
};
use std::{
    fs::File,
    io::Write,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const ROW_BYTES: usize = 64;
const ROWS: usize = 1024 * 1024 / ROW_BYTES;
const INSERT: &str = "你好🦀";

struct Parent(HWND);
impl Drop for Parent {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    thread::sleep(Duration::from_millis(1));
}

// Keep both the fixture generator and independent verification bounded to a
// single block. Target the first line of the final MiB, far beyond the preview.
fn fixture(path: &std::path::Path, mib: usize) -> Result<blake3::Hash> {
    let mut block = Vec::with_capacity(1024 * 1024);
    for row in 0..ROWS {
        write!(
            block,
            "const sample_{row} = {row} + compute({row}); // 样本"
        )?;
        block.resize((row + 1) * ROW_BYTES - 2, b' ');
        block.extend_from_slice(b"\r\n");
    }
    let mut expected = blake3::Hasher::new();
    let mut output = File::create(path)?;
    for index in 0..mib {
        if index + 1 == mib {
            expected.update(INSERT.as_bytes());
        }
        output.write_all(&block)?;
        expected.update(&block);
    }
    Ok(expected.finalize())
}

#[test]
fn embedded_preview_to_full_edit_preserves_every_other_byte() -> Result<()> {
    let mib = std::env::var("KROSNA_BENCH_MIB")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(9, 1024);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("中文 sample.ts");
    let expected = fixture(&path, mib)?;
    let line = ((mib - 1) * ROWS + 1) as u64;
    let config = NativeConfig {
        locale: "zh-CN".into(),
        line,
        indent: 0,
        hide_numbers: false,
        font_size: 15.,
        dark: true,
        ligatures: false,
        recovery: false,
        colors: [
            0xc398ff, 0x99dfbd, 0xffbf87, 0x79c3ee, 0xd5ba92, 0xba91ff, 0x9eafc9, 0x131722,
            0xe4edf9, 0x9eafc9, 0x303c56, 0x8198ff, 0xc7a4ff, 0x65d6e3, 0xf69a95, 0xf3a6d0,
            0xf7c494,
        ],
    };
    // Hidden parent keeps the test isolated from the user's active application.
    let parent = Parent(unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Workbench test"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            0,
            0,
            1100,
            720,
            None,
            None,
            None,
            None,
        )?
    });
    let owner = parent.0 .0 as isize;
    let (tx, rx) = mpsc::channel();
    let source = path.clone();
    let start = Instant::now();
    let editor = thread::spawn(move || {
        run_embedded(source, config, owner, move |event| {
            let _ = tx.send(event);
        })
    });
    let next = || -> Result<Event> {
        loop {
            match rx.try_recv() {
                Ok(Event::Error(e)) => return Err(e.into()),
                Ok(event) => return Ok(event),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("Editor exited before expected event".into())
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if start.elapsed() > Duration::from_secs(180) {
                return Err("Editor timed out".into());
            }
            pump();
        }
    };
    let Event::Ready { hwnd } = next()? else {
        panic!("Missing initial child window")
    };
    let child = HWND(hwnd as *mut _);
    unsafe {
        assert_eq!(GetParent(child)?, parent.0);
        let style = GetWindowLongPtrW(child, GWL_STYLE) as u32;
        assert_ne!(style & WS_CHILD.0, 0);
        assert_eq!(style & WS_VISIBLE.0, 0);
    }
    control(
        hwnd,
        Action::Bounds {
            x: 24,
            y: 42,
            width: 955,
            height: 584,
            visible: true,
            occlusions: vec![],
        },
    )?;
    assert!(matches!(
        next()?,
        Event::Status {
            line: 1,
            column: 1,
            crlf: true,
            dirty: false,
            tab_size: 2,
            cursor_count: 1,
            read_only: true,
            insert_spaces: true,
            ..
        }
    ));
    let preview = start.elapsed();
    assert!(
        matches!(next()?,Event::Status{line:n,column:1,crlf:true,dirty:false,read_only:false,..} if n==line)
    );
    let full = start.elapsed();
    let input = Instant::now();
    unsafe {
        for unit in INSERT.encode_utf16() {
            PostMessageW(child, WM_CHAR, WPARAM(unit as usize), LPARAM(1))?;
        }
    }
    for col in [2, 3, 5] {
        assert!(
            matches!(next()?,Event::Status{line:n,column:c,crlf:true,dirty:true,..} if n==line && c==col)
        );
    }
    let edited = input.elapsed();
    let saving = Instant::now();
    control(hwnd, Action::Save)?;
    assert!(matches!(next()?,Event::Status{line:n,column:5,dirty:false,crlf:true,..} if n==line));
    assert!(matches!(next()?, Event::Saved));
    let saved = saving.elapsed();
    control(hwnd, Action::Close)?;
    assert!(matches!(next()?, Event::Closed));
    while !editor.is_finished() {
        if start.elapsed() > Duration::from_secs(180) {
            return Err("Editor thread did not exit".into());
        }
        pump();
    }
    editor.join().expect("editor thread panicked")?;
    assert!(!unsafe { IsWindow(child) }.as_bool());
    let file = File::open(path)?;
    assert_eq!(
        file.metadata()?.len(),
        (mib * 1024 * 1024 + INSERT.len()) as u64
    );
    let actual = blake3::Hasher::new().update_reader(file)?.finalize();
    assert_eq!(actual, expected);
    eprintln!("WS_CHILD {mib} MiB, preview status {preview:?}, full status {full:?}, WM_CHAR to dirty status {edited:?}, save {saved:?}, full digest verified");
    Ok(())
}

#[test]
fn paired_git_snapshots_scroll_and_jump_without_touching_workspace() -> Result<()> {
    use krosna_native_editor::native::{run_diff, DiffPlan};
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_F7;

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("示例.java");
    std::fs::write(&path, "unrelated unsaved work")?;
    let source = (0..90)
        .map(|i| format!("  int value{i} = {i}; // 中文🦀\n"))
        .collect::<String>();
    let target = source
        .replace("value5 = 5", "value5 = 9")
        .replace("  int value70", "  // 新增\n  int value70");
    let plan = DiffPlan::new(source, target, true)?;
    assert_eq!(plan.count, 2);
    let parent = Parent(unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("Git Diff"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            0,
            0,
            1100,
            720,
            None,
            None,
            None,
            None,
        )?
    });
    let owner = parent.0 .0 as isize;
    let (tx, rx) = mpsc::channel();
    let mut handles = vec![];
    for (i, side) in plan.sides.into_iter().enumerate() {
        let config = NativeConfig {
            locale: "zh-CN".into(),
            line: 1,
            indent: 0,
            hide_numbers: false,
            font_size: 14.,
            dark: false,
            ligatures: false,
            recovery: true,
            colors: [0xabcdef; krosna_native_editor::native::EDITOR_COLOR_COUNT],
        };
        let tx = tx.clone();
        let hint = path.clone();
        handles.push(thread::spawn(move || {
            run_diff(
                hint,
                config,
                owner,
                move |event| {
                    let _ = tx.send((i, event));
                },
                side,
            )
        }));
    }
    let start = Instant::now();
    let next = || -> Result<(usize, Event)> {
        loop {
            match rx.try_recv() {
                Ok((_, Event::DiffFailed(e) | Event::Error(e))) => return Err(e.into()),
                Ok(event) => return Ok(event),
                Err(mpsc::TryRecvError::Disconnected) => return Err("Diff closed early".into()),
                _ => {}
            }
            if start.elapsed() > Duration::from_secs(15) {
                return Err("Diff timed out".into());
            }
            pump();
        }
    };
    let mut windows = [0isize; 2];
    let mut ready = 0;
    while ready < 2 {
        let (side, event) = next()?;
        match event {
            Event::Ready { hwnd } => {
                windows[side] = hwnd;
                assert_eq!(unsafe { GetParent(HWND(hwnd as *mut _))? }, parent.0);
                control(
                    hwnd,
                    Action::Bounds {
                        x: side as i32 * 500,
                        y: 0,
                        width: 500,
                        height: 360,
                        visible: true,
                        occlusions: vec![],
                    },
                )?;
            }
            Event::Status {
                dirty: false,
                read_only: true,
                ..
            } => ready += 1,
            _ => panic!("Unexpected diff event {event:?}"),
        }
    }
    for hwnd in windows {
        control(hwnd, Action::DiffJump(1))?;
        control(hwnd, Action::Save)?;
        control(hwnd, Action::Reload)?;
        unsafe {
            PostMessageW(
                HWND(hwnd as *mut _),
                WM_CHAR,
                WPARAM('x' as usize),
                LPARAM(0),
            )?;
        }
    }
    let wheel = |hwnd: isize| unsafe {
        PostMessageW(
            HWND(hwnd as *mut _),
            WM_MOUSEWHEEL,
            WPARAM((-120i16 as u16 as usize) << 16),
            LPARAM(0),
        )
    };
    wheel(windows[0])?;
    let (0, Event::DiffScroll(first)) = next()? else {
        panic!("missing scroll")
    };
    assert!(first > 50.);
    control(windows[1], Action::DiffScroll(first))?;
    wheel(windows[1])?;
    let (1, Event::DiffScroll(second)) = next()? else {
        panic!("missing peer scroll")
    };
    // The right pane has one real extra row before the scroll anchor.
    assert!(
        (second - first - 1. - 3.).abs() < 0.01,
        "{first} -> {second}"
    );
    control(windows[0], Action::DiffScroll(second))?;
    wheel(windows[0])?;
    let (0, Event::DiffScroll(third)) = next()? else {
        panic!("missing return scroll")
    };
    assert!(
        (third - first - 6.).abs() < 0.01,
        "{first} -> {second} -> {third}"
    );
    unsafe {
        PostMessageW(
            HWND(windows[1] as *mut _),
            WM_KEYDOWN,
            WPARAM(VK_F7.0 as usize),
            LPARAM(0),
        )?;
    }
    assert!(matches!(next()?, (1, Event::DiffStep(_))));
    for hwnd in windows {
        control(hwnd, Action::Discard)?;
    }
    while !handles.iter().all(|thread| thread.is_finished()) {
        if start.elapsed() > Duration::from_secs(15) {
            return Err("Diff shutdown timed out".into());
        }
        pump();
    }
    for handle in handles {
        handle.join().unwrap()?;
    }
    assert_eq!(std::fs::read_to_string(path)?, "unrelated unsaved work");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
