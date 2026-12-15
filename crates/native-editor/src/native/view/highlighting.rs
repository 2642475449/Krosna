//! Keep expensive grammar compilation and parsing off the window message loop.
//! At most one bounded viewport is in flight. On completion, request only the
//! latest viewport, never replay every intermediate scroll position.
use super::{sticky, Line, View};
use crate::native::syntax::Highlighter;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::mpsc::{channel, Receiver, Sender, TryRecvError},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::DirectWrite::DWRITE_TEXT_RANGE,
    UI::WindowsAndMessaging::PostMessageW,
};

#[derive(Clone, Copy, PartialEq)]
struct Viewport {
    folds: u64,
    revision: u64,
    top: u64,
    end: u64,
    left: u64,
    pins: [Option<u64>; sticky::LIMIT],
    scrolling: bool,
}

type Spans = Vec<(u32, u32, usize)>;
struct Request {
    headings: Vec<(u64, String)>,
    context: Option<sticky::Context>,
    key: Viewport,
    source: String,
    rows: Vec<(u64, u32, u32)>,
}

impl Request {
    fn from_lines(key: Viewport, lines: &BTreeMap<u64, Line>, mut source: String) -> Self {
        let mut rows = Vec::new();
        let mut offset = source.encode_utf16().count() as u32;
        for (&row, line) in lines {
            // Avoid constructing an unbounded parser input for minified/generated files.
            if source.len() + line.text.len() >= 32768 {
                break;
            }
            let end = offset + line.text.encode_utf16().count() as u32;
            rows.push((row, offset, end));
            source.push_str(&line.text);
            source.push('\n');
            offset = end + 1;
        }
        Self {
            key,
            source,
            rows,
            headings: vec![],
            context: None,
        }
    }

    fn split(self, spans: Spans) -> Output {
        let mut rows = Vec::with_capacity(self.rows.len());
        let mut first = 0;
        for (row, from, to) in self.rows {
            let mut line = Vec::new();
            while first < spans.len() && spans[first].0 + spans[first].1 <= from {
                first += 1;
            }
            for &(start, len, index) in &spans[first..] {
                if start >= to {
                    break;
                }
                let a = from.max(start);
                let b = to.min(start + len);
                if a < b {
                    line.push((a - from, b - a, index));
                }
            }
            rows.push((row, line));
        }
        Output {
            key: self.key,
            rows,
            index: None,
        }
    }
}

struct Output {
    index: Option<sticky::Index>,
    key: Viewport,
    rows: Vec<(u64, Spans)>,
}

pub(super) struct Worker {
    requests: Sender<Request>,
    results: Receiver<Output>,
    pending: bool,
    last: Option<Viewport>,
    disabled: bool,
}

impl Worker {
    pub fn new(path: &Path, hwnd: HWND) -> Self {
        let (requests, input) = channel::<Request>();
        let (output, results) = channel();
        let path = path.to_owned();
        let handle = hwnd.0 as usize;
        let worker = std::thread::Builder::new()
            .name("editor-syntax".into())
            .spawn(move || {
                let mut engine = Highlighter::new(&path);
                while let Ok(mut request) = input.recv() {
                    let spans = engine.spans(&request.source);
                    let context = request.context.take();
                    let headings = std::mem::take(&mut request.headings);
                    let mut result = request.split(spans);
                    result.rows.extend(
                        headings
                            .into_iter()
                            .map(|(row, text)| (row, engine.spans(&text))),
                    );
                    result.index = context.map(|c| c.parse(&path));
                    if output.send(result).is_err() {
                        break;
                    }
                    // Only a wake-up is posted. The window owns the result channel.
                    unsafe {
                        let _ = PostMessageW(
                            HWND(handle as _),
                            super::super::HIGHLIGHT_READY,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            });
        Self {
            requests,
            results,
            pending: false,
            last: None,
            disabled: worker.is_err(),
        }
    }
    pub fn invalidate(&mut self) {
        self.last = None;
    }
}

impl View {
    pub(super) fn apply_highlighting(
        &mut self,
        s: &mut super::Session,
        row: u64,
        end: u64,
    ) -> super::Result<()> {
        let mut key = Viewport {
            folds: self.folds.generation,
            revision: s.doc.revision(),
            top: self.top,
            end,
            left: self.left,
            pins: Default::default(),
            scrolling: self.top > 0 || self.offset > 0.,
        };
        let worker = &mut self.syntax;
        if worker.disabled {
            return Ok(());
        }
        if worker.pending {
            match worker.results.try_recv() {
                Ok(output) => {
                    worker.pending = false;
                    if output.key.revision == key.revision && output.index.is_some() {
                        self.sticky.index = output.index;
                    }
                    if output.key.revision == key.revision
                        && output.key.left == key.left
                        && output.key.folds == key.folds
                    {
                        for (row, spans) in output.rows {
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
                    }
                    worker.last = Some(output.key);
                }
                Err(TryRecvError::Empty) => (),
                Err(TryRecvError::Disconnected) => {
                    worker.disabled = true;
                    return Ok(());
                }
            }
        }
        self.prepare_sticky(s, row)?;
        for (slot, &row) in key.pins.iter_mut().zip(self.sticky.lines.keys()) {
            *slot = Some(row);
        }
        let worker = &mut self.syntax;
        if !worker.pending && worker.last != Some(key) {
            let doc = &mut s.doc;
            // Include real source preceding the viewport for multi-line comments and strings.
            let mut prefix = String::new();
            if self.left == 0 && self.top > 0 {
                let from = doc.line_start(self.top.saturating_sub(16))?;
                let count = doc.line_start(self.top)? - from;
                if count <= 4096 {
                    prefix = doc.read_text(from, count as usize)?;
                }
            }
            let mut request = Request::from_lines(key, &self.cache, prefix);
            if key.scrolling && key.left == 0 {
                request.context = self.sticky.context(doc, key.top)?;
                request.headings = self
                    .sticky
                    .lines
                    .iter()
                    .map(|(&i, l)| (i, l.text.clone()))
                    .collect();
            }
            worker.pending = worker.requests.send(request).is_ok();
            worker.disabled = !worker.pending;
        }
        Ok(())
    }
}

#[test]
fn multiline_comment_spans_are_clipped_in_utf16_units() {
    let mut h = Highlighter::new(Path::new("sample.ts"));
    let request = Request {
        key: Viewport {
            folds: 0,
            revision: 1,
            top: 3,
            end: 5,
            left: 0,
            pins: Default::default(),
            scrolling: true,
        },
        source: "/*🦀\n中文*/\n".into(),
        rows: vec![(3, 0, 4), (4, 5, 9)],
        headings: vec![],
        context: None,
    };
    let spans = h.spans(&request.source);
    assert_eq!(
        request.split(spans).rows,
        vec![(3, vec![(0, 4, 6)]), (4, vec![(0, 4, 6)])]
    );
}
