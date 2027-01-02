//! Only collapsed ranges get indexed. Nested folds remain remembered while
//! hidden inside a parent. Only the outermost spans contribute to row counts.
mod remap;
mod xml;
use super::*;

#[derive(Debug)]
struct Span {
    first: u64,
    last: u64,
    visual: u64,
}
#[derive(Default)]
pub(super) struct Folds {
    revision: u64,
    closed: BTreeMap<u64, u64>,
    spans: Vec<Span>,
    pub generation: u64,
}
impl Folds {
    fn rebuild(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.spans.clear();
        let mut skipped = 0;
        for (&first, &last) in &self.closed {
            if self.spans.last().is_some_and(|prev| prev.last >= first) {
                continue;
            }
            self.spans.push(Span {
                first,
                last,
                visual: first - skipped,
            });
            skipped += last - first;
        }
    }
    pub fn sync(&mut self, revision: u64) {
        // A revision may include disjoint edits. Do not hide stale ranges.
        if self.revision != revision {
            self.revision = revision;
            if !self.closed.is_empty() {
                self.closed.clear();
                self.rebuild();
            }
        }
    }
    pub fn logical(&self, visual: u64) -> u64 {
        let i = self.spans.partition_point(|span| span.visual < visual);
        if i == 0 {
            return visual;
        }
        let s = &self.spans[i - 1];
        visual.saturating_add(s.last - s.visual)
    }
    pub fn visual(&self, row: u64) -> u64 {
        let i = self.spans.partition_point(|span| span.first < row);
        if i == 0 {
            return row;
        }
        let s = &self.spans[i - 1];
        s.visual + row.saturating_sub(s.last)
    }
    pub fn hidden(&self, row: u64) -> bool {
        self.logical(self.visual(row)) != row
    }
    pub fn end(&self, row: u64) -> Option<u64> {
        self.closed.get(&row).copied()
    }
    pub fn reveal(&mut self, row: u64) {
        if self.hidden(row) {
            self.closed
                .retain(|&first, last| row <= first || row > *last);
            self.rebuild();
        }
    }
    fn fold(&mut self, first: u64, last: u64) {
        self.closed.retain(|&start, end| {
            *end < first
                || start > last
                || (start >= first && *end <= last)
                || (start < first && *end >= last)
        });
        self.closed.insert(first, last);
        self.rebuild();
    }
    pub(super) fn unfold(&mut self, row: u64) -> bool {
        if self.closed.remove(&row).is_none() {
            return false;
        }
        self.rebuild();
        true
    }
    pub(super) fn set_ranges(&mut self, ranges: impl IntoIterator<Item = (u64, u64)>) {
        self.closed.clear();
        for (first, last) in ranges {
            if last > first {
                self.closed.insert(first, last);
            }
        }
        self.rebuild();
    }
    pub(super) fn visual_f64(&self, row: f64) -> f64 {
        let row = row.max(0.);
        let base = row.floor() as u64;
        let frac = row - base as f64;
        self.visual(base) as f64 + if self.hidden(base) { 0. } else { frac }
    }
    pub(super) fn logical_f64(&self, visual: f64) -> f64 {
        let visual = visual.max(0.);
        let base = visual.floor() as u64;
        self.logical(base) as f64 + (visual - base as f64)
    }
}

#[derive(Default)]
struct Brackets {
    stack: Vec<u8>,
    quote: u8,
    comment: bool,
}
impl Brackets {
    fn scan(&mut self, line: &str, body: bool) -> bool {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            let next = bytes.get(i + 1).copied();
            if self.comment {
                if b == b'*' && next == Some(b'/') {
                    self.comment = false;
                    i += 1;
                }
            } else if self.quote != 0 {
                if b == b'\\' {
                    i += 1;
                } else if b == self.quote {
                    self.quote = 0;
                }
            } else if b == b'/' && next == Some(b'*') {
                self.comment = true;
                i += 1;
            } else if b == b'/' && next == Some(b'/') {
                break;
            } else if matches!(b, b'"' | b'\'' | 96) {
                self.quote = b;
            } else if matches!(b, b'{' | b'[' | b'(') {
                self.stack.push(b);
            } else if matches!(
                (self.stack.last(), b),
                (Some(b'{'), b'}') | (Some(b'['), b']') | (Some(b'('), b')')
            ) {
                self.stack.pop();
                if body && self.stack.is_empty() {
                    return true;
                }
            }
            i += 1;
        }
        if self.quote != 96 {
            self.quote = 0;
        }
        false
    }
}

/// Compute once per line layout. While scrolling, comparing cached indentation
/// should not require trimming every visible line again on each frame.
pub(super) fn indent(line: &str) -> Option<usize> {
    let mut columns = 0;
    for byte in line.bytes() {
        match byte {
            b' ' => columns += 1,
            b'\t' => columns += 4 - columns % 4,
            _ => return Some(columns),
        }
    }
    None
}

pub(super) fn candidate(line: &str, xml: bool) -> bool {
    if xml {
        return xml::candidate(line);
    }
    if line.len() > 4096 {
        return false;
    }
    let line = line.trim_end();
    if line.is_empty() {
        return false;
    }
    let mut state = Brackets::default();
    state.scan(line, false);
    !state.stack.is_empty() || state.comment || line.ends_with(':')
}

fn extent(source: &str, eof: bool) -> Option<u64> {
    let mut lines = source.split('\n');
    let header = lines.next()?;
    if header.len() > 4096 || header.trim().is_empty() {
        return None;
    }
    let base = indent(header)?;
    let mut state = Brackets::default();
    state.scan(header, false);
    let braces = !state.stack.is_empty();
    let comment = state.comment && !braces;
    let mut last = 0;
    for (index, line) in lines.enumerate() {
        let n = index as u64 + 1;
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if braces {
            if state.scan(line, true) {
                // Preserve adjoining headers, such as "} else {".
                return if t.starts_with(['}', ']', ')']) && t.ends_with('{') {
                    (n > 1).then_some(n - 1)
                } else {
                    Some(n)
                };
            }
        } else if comment {
            if t.contains("*/") {
                return Some(n);
            }
        } else if indent(line).is_some_and(|depth| depth > base) {
            last = n;
        } else {
            return (last > 0).then_some(last);
        }
    }
    (last > 0 && eof).then_some(last)
}

impl View {
    fn draw_fold_inner(&self, row: u64, line: &Line, y: f32, diff_mode: bool) -> Result<()> {
        let last = self.folds.end(row);
        if last.is_none() {
            if self.fold_hover_y.is_none() || self.left > 0 {
                return Ok(());
            }
            let opens_block = line.opener
                || (!self.xml
                    && line
                        .indent
                        .zip(self.cache.get(&(row + 1)).and_then(|next| next.indent))
                        .is_some_and(|(base, next)| next > base));
            if !opens_block {
                return Ok(());
            }
        }
        let h = self.face.height;
        if let Some(last) = last {
            let x = self
                .snap(self.gutter + line.x(line.start + line.text.len() as u64)? + self.face.cell);
            if x + 32. < self.width {
                let text = format!("… {}", last - row);
                let right = x + self.measure(&text) + 12.;
                self.rounded(rect(x, y + 2., right, y + h - 2.), 4., MATCH);
                self.label(&text, rect(x + 6., y, right, y + h), ACCENT);
            }
        }
        // The inline hidden-line count stays visible when the rail is idle.
        let show_diff_chevron = diff_mode && last.is_some();
        let Some(pointer_y) = self.fold_hover_y.or(show_diff_chevron.then_some(-1.)) else {
            return Ok(());
        };
        let hovered = (y..y + h).contains(&pointer_y);
        let center = self.snap(self.gutter - 11.);
        let mid = self.snap(y + h * 0.5);
        let points = if last.is_some() {
            [(-2., -4.), (2., 0.), (-2., 4.)]
        } else {
            [(-4., -2.), (0., 2.), (4., -2.)]
        };
        let point = |(x, y)| D2D_POINT_2F {
            x: center + x,
            y: mid + y,
        };
        for segment in points.windows(2) {
            unsafe {
                self.target.DrawLine(
                    point(segment[0]),
                    point(segment[1]),
                    &self.brushes[if hovered || last.is_some() {
                        ACCENT
                    } else {
                        MUTED
                    }],
                    1.6,
                    None,
                );
            }
        }
        Ok(())
    }
    pub(super) fn draw_fold(&self, row: u64, line: &Line, y: f32) -> Result<()> {
        self.draw_fold_inner(row, line, y, false)
    }
    pub(super) fn draw_diff_fold(&self, row: u64, line: &Line, y: f32) -> Result<()> {
        self.draw_fold_inner(row, line, y, true)
    }
    pub fn diff_fold_gap_at(&mut self, s: &mut Session, x: f32, y: f32) -> Result<Option<usize>> {
        let Some(diff) = s.diff.as_ref() else {
            return Ok(None);
        };
        if self.folds.closed.is_empty() || y < 0. || y >= self.content_height() {
            return Ok(None);
        }
        let row = self.row_at_y(y);
        let Some(last) = self.folds.end(row) else {
            return Ok(None);
        };
        let hit = (self.gutter - 22. ..self.gutter).contains(&x) || {
            let line = self.cache.get(&row);
            match line {
                Some(line) => {
                    let pill_x = self.snap(
                        self.gutter + line.x(line.start + line.text.len() as u64)? + self.face.cell,
                    );
                    let text = format!("… {}", last - row);
                    let pill_right = pill_x + self.measure(&text) + 12.;
                    (pill_x..=pill_right).contains(&x)
                }
                None => false,
            }
        };
        if !hit {
            return Ok(None);
        }
        Ok(diff
            .unchanged_gaps(super::super::diff::DIFF_FOLD_CONTEXT, false)
            .into_iter()
            .find(|&(_, first, _)| first == row)
            .map(|(gap, _, _)| gap))
    }
    pub fn next_visible(&self, row: u64, delta: i64) -> u64 {
        self.folds
            .logical(self.folds.visual(row).saturating_add_signed(delta))
    }
    pub fn fold_at(&mut self, s: &mut Session, y: f32) -> Result<bool> {
        if y < 0. || y >= self.content_height() {
            return Ok(false);
        }
        self.toggle_fold(s, self.row_at_y(y))
    }
    pub fn toggle_fold(&mut self, s: &mut Session, row: u64) -> Result<bool> {
        self.set_fold(s, row, self.folds.end(row).is_none())
    }
    pub fn set_fold(&mut self, s: &mut Session, row: u64, folded: bool) -> Result<bool> {
        self.folds.sync_doc(&s.doc);
        if row >= s.doc.line_count() {
            return Ok(false);
        }
        if !folded {
            return Ok(self.folds.unfold(row));
        }
        if self.folds.end(row).is_some() {
            return Ok(false);
        }
        let last = if let Some(end) = s.parsed().and_then(|p| p.folds.get(&row).copied()) {
            end
        } else {
            // Explicit activation alone reads beyond the viewport. Never fold a
            // partial block whose terminator lies outside this bounded scan.
            const LIMIT: usize = 1024 * 1024;
            let at = s.doc.line_start(row)?;
            let mut text = s.doc.read_text(at, LIMIT)?;
            let eof = at + text.len() as u64 == s.doc.len();
            if !eof {
                text.truncate(text.rfind('\n').unwrap_or(0));
            }
            let count = if self.xml {
                xml::extent(&text)
            } else {
                extent(&text, eof)
            };
            let Some(count) = count else {
                return Ok(false);
            };
            row + count
        };
        let head = s.doc.line_of(s.head)?;
        let anchor = s.doc.line_of(s.anchor)?;
        if (row < head && head <= last)
            || (row < anchor && anchor <= last)
            || !s.extra_ranges().is_empty()
        {
            let at = s.doc.line_end(row)?;
            s.select(at, false);
        }
        self.folds.fold(row, last);
        self.top = self.folds.logical(self.folds.visual(self.top));
        Ok(true)
    }
    pub fn expand_boundary(&mut self, s: &mut Session, backspace: bool) -> Result<bool> {
        if self.folds.closed.is_empty() {
            return Ok(false);
        }
        let generation = self.folds.generation;
        for range in std::iter::once(s.range()).chain(s.extra_ranges()) {
            if !range.is_empty() {
                continue;
            }
            let row = s.doc.line_of(range.start)?;
            if backspace
                && row > 0
                && range.start == s.doc.line_start(row)?
                && self.folds.hidden(row - 1)
            {
                self.folds.reveal(row - 1);
            } else if !backspace
                && self.folds.end(row).is_some()
                && range.start == s.doc.line_end(row)?
            {
                self.folds.unfold(row);
            }
        }
        Ok(generation != self.folds.generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outer_and_nested_folds_round_trip_and_reveal() {
        let mut f = Folds::default();
        f.fold(5, 8);
        f.fold(2, 10);
        f.fold(14, 19);
        let expected = [0, 1, 2, 11, 12, 13, 14, 20, 21];
        for (visual, row) in expected.into_iter().enumerate() {
            assert_eq!(f.logical(visual as u64), row);
            assert_eq!(f.visual(row), visual as u64);
        }
        f.unfold(2);
        assert!(f.hidden(7));
        f.reveal(6);
        assert!(!f.hidden(7));
        assert!(f.hidden(15));
        f.sync(2);
        assert!(!f.hidden(15));
    }
    #[test]
    fn folding_handles_nested_literals_comments_and_offside_blocks() {
        assert_eq!(
            extent(
                "fn foo() {\n  let x = \"}\"; // }\n  if x {\n  }\n}\n",
                true
            ),
            Some(4)
        );
        assert_eq!(
            extent("if matched:\n  yes\n\n  ok\nelse:\n  no", true),
            Some(3)
        );
        assert_eq!(extent("fn foo(){\n  a\n", false), None);
        assert_eq!(extent("/* help\n * hi\n */\n", true), Some(2));
    }
}
