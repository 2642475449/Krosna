use super::grid::{find, selection_text};
use vt100::Parser;

#[test]
fn paged_roundtrip() {
    let mut p = Parser::new(5, 40, 100_000);
    let mut reference = Parser::new(5, 40, 0);
    let line = "\x1b[1;38;2;32;50;70m中e\u{301}🙂\x1b[0m  tail\r\n";
    reference.process(line.as_bytes());
    for _ in 0..255 {
        p.process(b"a\r\n")
    }
    p.process(line.as_bytes());
    p.process(b"next\r\n");
    p.process(format!("{}wrap\r\n", "x".repeat(40)).as_bytes());
    for _ in 0..1100 {
        p.process(b"b\r\n")
    }
    let s = p.screen_mut();
    s.set_scrollback(s.history_len() - 255);
    for c in 0..40 {
        assert_eq!(s.cell(0, c), reference.screen().cell(0, c))
    }
    assert_eq!(
        selection_text(s, ((0, 0), (1, 3))).as_deref(),
        Some("中e\u{301}🙂  tail\nnext")
    );
    assert_eq!(
        selection_text(s, ((2, 38), (3, 3))).as_deref(),
        Some("xxwrap")
    );
    let hit = find(s, "next", None, false);
    assert!(hit.is_some());
    let prev = find(s, "中", hit, true).expect("reverse");
    assert_eq!(selection_text(s, prev).as_deref(), Some("中"));
    p.process(b"new\r\n");
    assert_eq!(selection_text(p.screen(), prev).as_deref(), Some("中"));
    let len = p.screen().history_len();
    p.process(b"\x1b[?1049h");
    assert_eq!(p.screen().history_len(), 0);
    p.process(b"\x1b[?1049l");
    assert_eq!(p.screen().history_len(), len);
    p.process(b"\x1bc");
    assert_eq!(p.screen().history_bytes(), 0);
    assert_eq!(p.screen().history_len(), 0);
}
#[test]
fn paged_eviction() {
    let mut p = Parser::new(3, 40, 513);
    for i in 0..2000 {
        p.process(format!("row{i}\r\n").as_bytes())
    }
    let s = p.screen_mut();
    assert_eq!(s.history_len(), 513);
    for i in (0..513).rev() {
        s.set_scrollback(513 - i);
        assert_eq!(s.rows(0, 40).next(), Some(format!("row{}", 1485 + i)));
    }
}
#[test]
#[ignore = "large synthetic history"]
fn million_history() {
    let mut p = Parser::new(3, 160, 1_000_000);
    p.process(b"head\r\n");
    let batch = b"sample message\r\n".repeat(1000);
    for _ in 0..1000 {
        p.process(&batch)
    }
    p.process(b"tail\r\n");
    let s = p.screen_mut();
    assert_eq!(s.history_len(), 1_000_000);
    let now = std::time::Instant::now();
    assert!(find(s, "missing", None, false).is_none());
    eprintln!(
        "rows={} bytes={} miss={:?}",
        s.history_len(),
        s.history_bytes(),
        now.elapsed()
    );
    assert!(find(s, "head", None, false).is_some());
    assert!(find(s, "tail", None, true).is_some());
    // 密集宽字符强制触发字节上限，验证最旧的页先淘汰。
    let batch = ("中".repeat(80) + "\r\n").repeat(1000);
    for i in 0..110 {
        if i == 100 {
            p.process(b"recent-marker\r\n");
        }
        p.process(batch.as_bytes())
    }
    let s = p.screen_mut();
    eprintln!("dense rows={} bytes={}", s.history_len(), s.history_bytes());
    assert!(s.history_bytes() <= 96 * 1024 * 1024);
    assert!(s.history_len() < 1_000_000);
    assert!(find(s, "tail", None, false).is_none());
    assert!(find(s, "recent-marker", None, false).is_some());
    assert!(find(s, "中中", None, true).is_some());
}

#[test]
fn paged_snapshot_survives_eviction_and_resize() {
    let mut p = Parser::new(4, 48, 100_000);
    p.process(b"first\r\n");
    p.process(&b"line\r\n".repeat(100_002));
    assert_eq!(p.screen().history_len(), 100_000);
    let mut snapshot = p.screen().clone();
    p.process(&b"new\r\n".repeat(512));
    p.screen_mut().set_size(8, 64);
    assert!(find(&mut snapshot, "first", None, false).is_some());
    assert!(find(p.screen_mut(), "first", None, false).is_none());
    assert_eq!(p.screen().history_len(), 100_000);
    p.screen_mut().set_scrollback(100_000);
    assert_eq!(p.screen().rows(0, 64).count(), 8);
}

#[test]
fn resize_retains_newest_rows_and_cursor() {
    let mut p = Parser::new(3, 40, 5000);
    for i in 0..6000 {
        p.process(format!("row{i}\r\n").as_bytes());
    }
    let s = p.screen_mut();
    let cursor = s.cursor_position();
    s.set_scrollback(5000);
    s.resize_history(1000);
    assert_eq!(s.history_len(), 1000);
    assert_eq!(s.scrollback(), 1000);
    assert_eq!(s.rows(0, 40).next().as_deref(), Some("row4998"));
    s.resize_history(10000);
    s.set_scrollback(0);
    assert_eq!(s.cursor_position(), cursor);
    p.process(b"new\r\n");
    assert_eq!(p.screen().history_len(), 1001);
}
