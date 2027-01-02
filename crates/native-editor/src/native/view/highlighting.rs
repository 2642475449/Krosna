//! Only byte ranges cross the view boundary. A page is a query result, never
//! a standalone source fragment. Layout clipping happens after tokenization.
use super::{sticky, Line, View};
use crate::{
    native::syntax::{
        document::{Parsed, Span},
        scheduler,
    },
    snapshot::{DocumentSnapshot, Version},
};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::DirectWrite::DWRITE_TEXT_RANGE,
    UI::WindowsAndMessaging::PostMessageW,
};
type Viewport = (u64, u64, u64, u64, bool, Vec<u64>);
type Spans = Vec<(u32, u32, usize)>;

struct Page {
    range: Range<usize>,
    spans: Vec<Span>,
}
impl Page {
    fn contains(&self, r: &Range<usize>) -> bool {
        self.range.start <= r.start && self.range.end >= r.end
    }
    fn clip(&self, start: usize, text: &str) -> Spans {
        let end = start + text.len();
        let mut units = 0;
        let mut byte = 0;
        let mut out = vec![];
        let first = self.spans.partition_point(|(r, _)| r.end <= start);
        for (r, kind) in &self.spans[first..] {
            if r.start >= end {
                break;
            }
            let a = r.start.max(start) - start;
            let b = r.end.min(end) - start;
            if a >= b || a < byte || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
                continue;
            }
            units += text[byte..a].encode_utf16().count() as u32;
            let len = text[a..b].encode_utf16().count() as u32;
            out.push((units, len, *kind as usize));
            units += len;
            byte = b;
        }
        out
    }
}
struct Output {
    version: Version,
    parsed: Option<Arc<Parsed>>,
    pages: Vec<Page>,
}
struct Work {
    source: DocumentSnapshot,
    ranges: Vec<Range<usize>>,
    previous: Option<Arc<Parsed>>,
}
pub(super) struct Worker {
    hwnd: isize,
    closed: Arc<AtomicBool>,
    results: Receiver<Output>,
    send: Sender<Output>,
    failed: bool,
    pending: bool,
    queued: Arc<std::sync::Mutex<Option<Work>>>,
    version: Option<Version>,
    active: Option<Arc<Parsed>>,
    last: Option<Viewport>,
    pages: VecDeque<Page>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
    }
}
impl Worker {
    pub fn new(hwnd: HWND) -> Self {
        let (send, results) = channel();
        Self {
            hwnd: hwnd.0 as isize,
            closed: Default::default(),
            results,
            send,
            pending: false,
            failed: false,
            queued: Default::default(),
            active: None,
            version: None,
            last: None,
            pages: VecDeque::new(),
        }
    }
    pub(super) fn suspend(&mut self) {
        if self.active.is_some() || self.pending || !self.pages.is_empty() {
            *self = Self::new(HWND(self.hwnd as _));
        }
    }
    pub fn invalidate(&mut self) {
        self.last = None
    }
    fn request(
        &mut self,
        path: std::path::PathBuf,
        source: DocumentSnapshot,
        ranges: Vec<Range<usize>>,
        editing: bool,
    ) {
        let work = Work {
            source,
            ranges,
            previous: self.active.clone(),
        };
        let mut queued = self.queued.lock().unwrap();
        if self.pending {
            if queued.is_some() {
                *queued = Some(work)
            }
            return;
        }
        *queued = Some(work);
        drop(queued);
        let queue = self.queued.clone();
        let closed = self.closed.clone();
        let send = self.send.clone();
        let hwnd = self.hwnd;

        self.pending = scheduler::submit(if editing { 0 } else { 1 }, move || {
            let cancel = || closed.load(Ordering::Acquire);
            if cancel() {
                return;
            }
            let Work {
                source,
                ranges,
                previous,
            } = queue.lock().unwrap().take().unwrap();
            let version = source.version;
            let parsed = previous
                .as_ref()
                .filter(|p| p.version == version)
                .cloned()
                .or_else(|| scheduler::parse(&path, &source, previous.as_deref(), &cancel));
            let mut pages = vec![];
            if let Some(data) = &parsed {
                for range in ranges {
                    if cancel() || source.stale() {
                        break;
                    }
                    let mut spans = data.query(&source, range.clone(), &cancel);
                    if spans.len() * std::mem::size_of::<Span>() > 4 * 1024 * 1024 {
                        spans = vec![]
                    }
                    spans.shrink_to_fit();
                    pages.push(Page { range, spans });
                }
            }
            // Keep every visible range represented even if a dense query runs
            // out of space. Otherwise evicted pages would request one another forever.
            let mut remaining = 4 * 1024 * 1024 / std::mem::size_of::<Span>();
            for page in &mut pages {
                if page.spans.len() > remaining {
                    page.spans = vec![]
                }
                remaining -= page.spans.len();
            }
            if !cancel()
                && send
                    .send(Output {
                        version,
                        parsed,
                        pages,
                    })
                    .is_ok()
            {
                unsafe {
                    let _ = PostMessageW(
                        HWND(hwnd as _),
                        super::super::HIGHLIGHT_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        });
        self.failed = !self.pending;
    }
}
fn bounds(line: &Line) -> Range<usize> {
    let a = line.start as usize;
    a..a + line.text.len()
}

impl View {
    fn apply_colors(&mut self, rows: Vec<(u64, Spans)>) -> super::Result<()> {
        for (row, spans) in rows {
            let Some(line) = self
                .cache
                .get_mut(&row)
                .or_else(|| self.sticky.lines.get_mut(&row))
            else {
                continue;
            };
            if line.colors == spans {
                continue;
            }
            unsafe {
                if !line.colors.is_empty() {
                    line.layout.SetDrawingEffect(
                        &self.brushes[super::FG],
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: line.text.encode_utf16().count() as u32,
                        },
                    )?;
                }
                for &(start, length, color) in &spans {
                    line.layout.SetDrawingEffect(
                        &self.brushes[color],
                        DWRITE_TEXT_RANGE {
                            startPosition: start,
                            length,
                        },
                    )?;
                }
            }
            line.colors = spans;
        }
        Ok(())
    }

    pub(super) fn apply_highlighting(
        &mut self,
        s: &mut super::Session,
        row: u64,
        end: u64,
    ) -> super::Result<()> {
        let version = s.doc.syntax.version;
        let worker = &mut self.syntax;
        if worker.version != Some(version) {
            worker.version = Some(version);
            worker.failed = false;
            if worker.active.is_none() {
                worker.active = s.parsed();
            }
            worker.invalidate();
        }
        if let Ok(output) = worker.results.try_recv() {
            worker.pending = false;
            worker.invalidate();
            if output.version == version {
                if let Some(parsed) = output.parsed {
                    if worker.active.as_ref().is_some_and(|p| p.version != version) {
                        let stable =
                            if parsed.predecessor == worker.active.as_ref().map(|p| p.version) {
                                parsed.stable_prefix()
                            } else {
                                0
                            };
                        worker.pages.retain(|page| page.range.end <= stable);
                    }
                    if s.parsed().is_none() || self.sticky.index.is_none() {
                        self.sticky.index = Some(sticky::Index::shared(
                            s.doc.revision(),
                            parsed.headings.clone(),
                        ));
                        self.match_key = None;
                        self.scope = Default::default();
                    }
                    s.syntax = Arc::downgrade(&parsed);
                    worker.active = Some(parsed);
                } else {
                    worker.failed = true;
                    worker.pages.clear();
                }
                for page in output.pages {
                    worker.pages.push_back(page);
                }
                while worker.pages.len() > 4
                    || worker.pages.len() > 1
                        && worker
                            .pages
                            .iter()
                            .map(|p| p.spans.capacity() * std::mem::size_of::<Span>())
                            .sum::<usize>()
                            > 4 * 1024 * 1024
                {
                    worker.pages.pop_front();
                }
            }
        }
        self.prepare_sticky(s, row)?;
        let worker = &mut self.syntax;
        let key = (
            self.top,
            end,
            self.left,
            self.folds.generation,
            self.offset > 0.,
            self.sticky.lines.keys().copied().collect::<Vec<_>>(),
        );
        if worker.last.as_ref() == Some(&key) {
            return Ok(());
        }
        let mut colors = vec![];
        let mut visible = Vec::new();
        let mut missing = false;
        for (&row, line) in self.cache.iter().chain(&self.sticky.lines) {
            let r = bounds(line);
            if r.is_empty() {
                continue;
            }
            if let Some(page) = worker.pages.iter().rev().find(|p| {
                worker.active.as_ref().is_some_and(|a| a.version == version) && p.contains(&r)
            }) {
                colors.push((row, page.clip(r.start, &line.text)));
            } else {
                colors.push((row, vec![]));
                missing = true;
            }
            visible.push(r);
        }
        if !worker.failed
            && !missing
            && worker.active.as_ref().is_none_or(|p| p.version != version)
            && !worker.pending
        {
            // All rows can be blank (or completely scrolled off the left edge).
            // The document still needs a versioned tree for structural operations.
            worker.request(
                s.doc.path().to_owned(),
                s.doc.snapshot(),
                vec![],
                version.1 != 0,
            );
        }
        if !worker.failed && missing {
            // Budget the entire visible set together on a miss. Otherwise a
            // newly loaded page can evict a still-visible pinned declaration
            // and the two pages will keep requesting each other.
            visible.sort_by_key(|r| r.start);
            let mut ranges: Vec<Range<usize>> = vec![];
            for r in visible {
                if let Some(last) = ranges.last_mut().filter(|l| r.start <= l.end + 16384) {
                    last.end = last.end.max(r.end);
                } else {
                    ranges.push(r);
                }
            }
            // Keep up to four disjoint pages (folds and pinned declarations).
            if ranges.len() > 4 {
                let end = ranges.last().unwrap().end;
                ranges.truncate(4);
                ranges[3].end = end;
            }
            for r in &mut ranges {
                let pad = r.len().clamp(4096, 65536);
                r.start = r.start.saturating_sub(pad);
                r.end = (r.end + pad).min(s.doc.len() as usize);
            }
            worker.request(
                s.doc.path().to_owned(),
                s.doc.snapshot(),
                ranges,
                s.parsed().is_none() && version.1 != 0,
            );
        }
        worker.last = Some(key);
        self.apply_colors(colors)
    }
}

#[test]
fn multiline_comment_spans_are_clipped_in_utf16_units() {
    let page = Page {
        range: 0..20,
        spans: vec![(0..20, 6)],
    };
    assert_eq!(page.clip(0, "/*\u{1f980}"), vec![(0, 4, 6)]);
    assert_eq!(page.clip(7, "\u{4e2d}\u{6587}*/"), vec![(0, 4, 6)]);
}
#[test]
fn horizontal_scroll_only_clips_syntax_colors() -> super::Result<()> {
    use crate::native::{session::Session, tests::test_window};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("package.json");
    // Column four splits a surrogate pair. Hidden UTF-16 lengths differ
    // between this key, short lines and the command string below.
    let json = format!(
        "{{\r\n  \"\u{1f980}\u{4e2d}name\": \"krosna\",\r\n  \"private\": true,\r\n  \"scripts\": {{\r\n    \"dev\": \"cargo +1.100.1 {}\"\r\n  }}\r\n}}\r\n",
        "build ".repeat(200)
    );
    std::fs::write(&path, json)?;
    let session = Session::new(crate::Document::open(&path)?, 1)?;
    let (_guard, mut window) = test_window(session, Box::new(|_| {}))?;
    let view = &mut window.view;
    let session = &mut window.session;
    let mut original = std::collections::BTreeMap::new();
    for left in [0, 4, 8, 17, 0] {
        view.scroll_x(session, left - view.left as i64);
        assert_eq!(view.left, left as u64);
        let start = std::time::Instant::now();
        loop {
            view.paint(session, false)?;
            if !original.is_empty() {
                assert!(
                    !view.syntax.pending,
                    "horizontal scroll should reuse syntax immediately"
                );
            }
            if !view.syntax.pending {
                break;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!view.cache[&4].colors.is_empty());
        for (&row, line) in &view.cache {
            let mut colors = vec![None; line.text.encode_utf16().count()];
            for &(start, len, token) in &line.colors {
                colors[start as usize..(start + len) as usize].fill(Some(token));
            }
            let full = original.entry(row).or_insert_with(|| colors.clone());
            assert_eq!(
                colors,
                &full[full.len() - colors.len()..],
                "row {row}, left {left}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
fn drain(view: &mut View, session: &mut super::Session) -> super::Result<()> {
    let start = std::time::Instant::now();
    loop {
        view.paint(session, false)?;
        if !view.syntax.pending {
            return Ok(());
        }
        assert!(start.elapsed().as_secs() < 8, "syntax timeout");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn scrolling_folding_theme_and_eviction_preserve_content() -> super::Result<()> {
    use crate::native::{session::Session, tests::test_window};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.rs");
    let mut text = String::from("fn demo() {\n/*\n");
    text.push_str(&"let a = 42;\n".repeat(51000));
    text.push_str("*/\n}\n");
    std::fs::write(&path, &text)?;
    let session = Session::new(crate::Document::open(&path)?, 1)?;
    let (_guard, mut window) = test_window(session, Box::new(|_| {}))?;
    let v = &mut window.view;
    let s = &mut window.session;
    drain(v, s)?;
    let original = s.parsed().unwrap();
    assert!(original.tree.is_some());
    for row in [5000, 50000, 10, 0] {
        v.top = row;
        drain(v, s)?;
        assert!(Arc::ptr_eq(&original, &s.parsed().unwrap()));
        if row > 0 {
            assert_eq!(v.cache[&row].colors, vec![(0, 11, 6)])
        }
    }
    assert!(v.set_fold(s, 0, true)?);
    drain(v, s)?;
    assert!(v.set_fold(s, 0, false)?);
    for size in [13., 16., 18., 14.] {
        window.config.font_size = size;
        window.config.dark = !window.config.dark;
        window.config.colors[1] ^= 0xaaaaaa;
        v.configure(&window.config)?;
        drain(v, s)?;
        assert!(Arc::ptr_eq(&original, &s.parsed().unwrap()));
    }
    s.doc.replace(0..0, "// unsaved\n")?;
    v.paint(s, false)?;
    s.doc.replace(0..0, "// newest\n")?;
    drain(v, s)?;
    assert_eq!(s.parsed().unwrap().version, s.doc.syntax.version);
    v.suspend_syntax();
    s.syntax = Default::default();
    assert!(s.doc.dirty());
    s.doc.undo()?;
    s.doc.undo()?;
    assert_eq!(s.doc.read_text(0, text.len())?, text);
    s.doc.redo()?;
    drain(v, s)?;
    assert!(s.doc.dirty());
    assert_eq!(s.parsed().unwrap().version, s.doc.syntax.version);
    Ok(())
}

#[test]
#[ignore = "release native paint benchmark, uses a hidden HWND"]
fn benchmark_first_paint() -> super::Result<()> {
    use crate::native::{opening, session::Session, tests::test_window};
    use std::{io::Write, time::Instant};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.ts");
    for (name, line) in [
        ("mixed", "const x = '\u{4e2d}\u{1f980}'; // example\n"),
        ("dense", "x;\n"),
        ("single", "a"),
        ("nested", "if (x) { if (y) { if (z) { f(); } } }\n"),
    ] {
        let mut mb = line.repeat(1048576 / line.len());
        mb.push_str(&" ".repeat(1048576 - mb.len()));
        let mut file = std::fs::File::create(&path)?;
        let mut count = 0;
        for size in [1, 5, 16, 20, 100, 300, 500] {
            for _ in count..size {
                file.write_all(mb.as_bytes())?;
            }
            file.flush()?;
            count = size;
            let mut timings = vec![];
            for _ in 0..30 {
                let start = Instant::now();
                let (doc, opening) = opening::start(&path)?;
                let (_guard, window) = test_window(Session::new(doc, 1)?, Box::new(|_| {}))?;
                timings.push(start.elapsed());
                drop(window);
                drop(opening);
            }
            timings.sort();
            eprintln!(
                "{name} {size}MiB n=30 hidden first paint p95={:?}",
                timings[28]
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "release input and scroll benchmark, hidden HWND"]
fn benchmark_interaction() -> super::Result<()> {
    use crate::native::{session::Session, tests::test_window};
    use std::time::Instant;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.rs");
    std::fs::write(&path, "fn example(){ let value = 123; }\n".repeat(2000))?;
    let session = Session::new(crate::Document::open(&path)?, 1)?;
    let (_guard, mut window) = test_window(session, Box::new(|_| {}))?;
    let v = &mut window.view;
    let s = &mut window.session;
    drain(v, s)?;
    let mut typing = vec![];
    let mut scroll = vec![];
    let mut highlights = vec![];
    for _ in 0..30 {
        let start = Instant::now();
        s.insert_char(32)?;
        v.paint(s, true)?;
        typing.push(start.elapsed());
        drain(v, s)?;
        highlights.push(start.elapsed());
        assert!(s.parsed().unwrap().incremental);
    }
    let tree = s.parsed().unwrap();
    for _ in 0..120 {
        let start = Instant::now();
        v.scroll(s, 3);
        v.paint(s, true)?;
        scroll.push(start.elapsed());
        drain(v, s)?;
        assert!(Arc::ptr_eq(&tree, &s.parsed().unwrap()));
    }
    typing.sort();
    highlights.sort();
    scroll.sort();
    eprintln!(
        "P95 input to paint {:?}, syntax ready {:?}, scroll paint {:?}, frames >16.7ms {}/120",
        typing[28],
        highlights[28],
        scroll[113],
        scroll.iter().filter(|t| t.as_micros() > 16700).count()
    );
    Ok(())
}
