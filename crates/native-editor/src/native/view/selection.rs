use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    row: usize,
    left: f32,
    right: f32,
}

// Join touching bidi runs and the extra cell used for a selected newline.
fn merge(spans: &mut Vec<Span>) {
    spans.sort_unstable_by(|a, b| a.row.cmp(&b.row).then_with(|| a.left.total_cmp(&b.left)));
    spans.dedup_by(|next, prev| {
        if next.row != prev.row || next.left > prev.right {
            return false;
        }
        prev.right = prev.right.max(next.right);
        true
    });
}

fn covered(spans: &[Span], row: usize, x: f32) -> bool {
    let i = spans.partition_point(|s| s.row < row || (s.row == row && s.right < x));
    spans.get(i).is_some_and(|s| s.row == row && s.left <= x)
}

impl View {
    pub(super) fn selection_spans(
        &self,
        primary: &Range<u64>,
        extra: &[Range<u64>],
    ) -> Result<Vec<Span>> {
        let mut spans = Vec::new();
        for range in std::iter::once(primary)
            .chain(extra)
            .filter(|r| !r.is_empty())
        {
            for (row, line) in self.cache.values().enumerate() {
                let end = line.start + line.text.len() as u64;
                if range.end <= line.start || range.start > end {
                    continue;
                }
                let mut add = |x: f32, width: f32| {
                    let left = self.snap(self.gutter + x);
                    let right = self.snap(self.gutter + x + width);
                    if right > left {
                        spans.push(Span { row, left, right });
                    }
                };
                let start = line.unit(range.start);
                let len = line.unit(range.end) - start;
                if len > 0 {
                    let mut boxes = [DWRITE_HIT_TEST_METRICS::default(); 32];
                    let mut count = 0;
                    let test = |out: &mut [DWRITE_HIT_TEST_METRICS], count: &mut u32| unsafe {
                        line.layout
                            .HitTestTextRange(start, len, 0., 0., Some(out), count)
                    };
                    let mut overflow;
                    let hits = if test(&mut boxes, &mut count).is_ok() {
                        &boxes[..count as usize]
                    } else {
                        overflow = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
                        test(&mut overflow, &mut count)?;
                        &overflow[..count as usize]
                    };
                    for b in hits {
                        add(b.left, b.width);
                    }
                }
                if range.end > end {
                    add(line.x(end)?, self.face.cell);
                }
            }
        }
        merge(&mut spans);
        Ok(spans)
    }

    pub(super) fn shade_selection(&self, spans: &[Span], row: usize, y: f32, brush: usize) {
        let first = spans.partition_point(|s| s.row < row);
        let top = self.snap(y);
        let bottom = self.snap(y + self.face.height);
        for span in spans[first..].iter().take_while(|s| s.row == row) {
            let (l, r) = (span.left, span.right);
            let radius = (self.size * 0.26).clamp(2.5, 5.).min((r - l) * 0.5);
            self.rounded(rect(l, top, r, bottom), radius, brush);
            // Only square off corners that continue into an adjacent visual row.
            for (other, edge) in [(row.checked_sub(1), top), (Some(row + 1), bottom - radius)] {
                let Some(other) = other else { continue };
                for (x, sample) in [(l, l + radius * 0.5), (r - radius, r - radius * 0.5)] {
                    if covered(spans, other, sample) {
                        self.fill(rect(x, edge, x + radius, edge + radius), brush);
                    }
                }
            }
        }
    }
}

#[test]
fn selected_newlines_join_text_and_only_shared_corners_connect() {
    let span = |row, left, right| Span { row, left, right };
    let mut spans = vec![
        span(0, 30., 38.),
        span(0, 10., 30.),
        span(1, 0., 20.),
        span(1, 42., 50.),
    ];
    merge(&mut spans);
    assert_eq!(
        spans,
        [span(0, 10., 38.), span(1, 0., 20.), span(1, 42., 50.)]
    );
    assert!(covered(&spans, 1, 12.));
    assert!(!covered(&spans, 1, 36.));
    assert!(!covered(&spans, 0, 2.));
    assert!(covered(&spans, 0, 18.));
    assert!(!covered(&spans, 2, 18.));
}
