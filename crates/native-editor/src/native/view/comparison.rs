//! Read-only Git snapshots share the editor's layout, font and syntax caches.
use super::*;
use crate::native::diff::{DiffKind, DiffRow, DiffSide};

const ADD: usize = HIGHLIGHT + 1;
const REMOVE: usize = ADD + 3;
const CHANGE: usize = REMOVE + 3;

pub(super) fn palette(dark: bool) -> [D2D1_COLOR_F; 9] {
    let tones = if dark {
        [0x49cf90, 0xb0bbcb, 0x72a9ff]
    } else {
        [0x12945a, 0x748298, 0x387be5]
    };
    let alpha = if dark {
        [0.15, 0.25, 0.91]
    } else {
        [0.095, 0.19, 0.88]
    };
    std::array::from_fn(|i| D2D1_COLOR_F {
        a: alpha[i % 3],
        ..color(tones[i / 3])
    })
}

impl View {
    pub fn scroll_rows(&self) -> f64 {
        self.scroll_position() / f64::from(self.face.height)
    }

    pub fn seek_rows(&mut self, s: &Session, rows: f64) {
        self.sticky.protect = false;
        self.seek(s, rows * f64::from(self.face.height));
    }

    pub fn jump_diff(&mut self, s: &Session, row: u64) {
        self.left = 0;
        self.seek_rows(s, row as f64 - f64::from(self.rows().min(60) as u32) * 0.30);
        self.sticky.protect = true;
    }

    pub(super) fn draw_change(
        &self,
        change: &DiffRow,
        line: &Line,
        y: f32,
        rail: f32,
    ) -> Result<()> {
        let h = self.face.height;
        let (brush, mark) = match change.kind {
            DiffKind::Equal => return Ok(()),
            DiffKind::Added => (ADD, "+"),
            DiffKind::Removed => (REMOVE, "−"),
            DiffKind::Modified => (CHANGE, "~"),
            DiffKind::Gap => {
                self.fill(rect(0., y, self.width, y + h), FOOTER);
                return Ok(());
            }
        };
        self.fill(rect(0., y, self.width, y + h), brush);
        self.fill(rect(rail, y, rail + 2., y + h), brush + 2);
        self.label(mark, rect(rail + 6., y, self.gutter, y + h), brush + 2);
        if !change.spans.is_empty() {
            // Partial horizontal layouts start after the original line's byte zero.
            let start = line.start - line.origin;
            for span in &change.spans {
                let a = (span.start as u64).max(start);
                let b = (span.end as u64).min(start + line.text.len() as u64);
                if a >= b {
                    continue;
                }
                let x = self.gutter + line.x(line.origin + a)?;
                let right = self.gutter + line.x(line.origin + b)?;
                if x.min(right) < self.width {
                    self.rounded(
                        rect(x.min(right), y + 1., x.max(right), y + h - 1.),
                        2.,
                        brush + 1,
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn seam_width(&self, s: &Session) -> f32 {
        if self.width >= 320. && s.diff.as_ref().is_some_and(|d| !d.bands.is_empty()) {
            self.snap(30.)
        } else {
            0.
        }
    }

    // Draw just the visible hunk boundaries, using native antialiased geometry.
    pub(super) fn draw_seam(&self, s: &Session) -> Result<()> {
        let w = self.seam_width(s);
        if w == 0. {
            return Ok(());
        }
        let Some(diff) = &s.diff else { return Ok(()) };
        let h = self.face.height;
        let pixel = 1. / self.scale;
        self.fill(rect(0., 0., w, self.content_height()), FIELD);
        self.fill(rect(0., 0., w, self.content_height()), FOOTER);
        self.fill(rect(w - pixel, 0., w, self.content_height()), RULE);
        let first = diff
            .jumps
            .partition_point(|r| *r <= self.top)
            .saturating_sub(1);
        for (&row, &(old, new)) in diff.jumps.iter().zip(&diff.bands).skip(first) {
            let y = (row as i64 - self.top as i64) as f32 * h - self.snap(self.offset as f32);
            if y > self.content_height() {
                break;
            }
            let left = y + old as f32 * h;
            let right = y + new as f32 * h;
            if left.max(right) < 0. {
                continue;
            }
            let brush = if old == 0 {
                ADD
            } else if new == 0 {
                REMOVE
            } else {
                CHANGE
            };
            if old == new {
                self.fill(rect(0., y, w, right), brush);
                self.fill(rect(0., right - pixel, w, right), brush + 1);
            } else {
                unsafe {
                    let factory = self.target.GetFactory()?;
                    let path = factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    let pt = |x, y| D2D_POINT_2F { x, y };
                    sink.BeginFigure(pt(0., y), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(pt(0., left));
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: pt(w * 0.48, left),
                        point2: pt(w * 0.52, right),
                        point3: pt(w, right),
                    });
                    sink.AddLine(pt(w, y));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    self.target.FillGeometry(&path, &self.brushes[brush], None);
                    self.target
                        .DrawGeometry(&path, &self.brushes[brush + 1], pixel, None);
                }
            }
            self.fill(rect(0., y, w, y + pixel), brush + 1);
        }
        Ok(())
    }

    pub(super) fn draw_overview(&self, diff: &DiffSide) {
        // At most one marker per two DIPs, even when every second line changed.
        let unit = self.content_height() / diff.rows.len().max(1) as f32;
        let mut jumps = diff.jumps.as_slice();
        while let Some(&row) = jumps.first() {
            let y = self.snap(row as f32 * unit);
            if let Some(change) = diff.rows.get(row as usize) {
                let brush = match change.kind {
                    DiffKind::Added => ADD,
                    DiffKind::Removed => REMOVE,
                    DiffKind::Modified => CHANGE,
                    DiffKind::Gap => REMOVE,
                    DiffKind::Equal => CHANGE,
                };
                self.fill(
                    rect(self.width - 11., y, self.width - 1., y + unit.clamp(2., 5.)),
                    brush + 2,
                );
            }
            jumps = &jumps[jumps
                .partition_point(|r| (*r as f32) * unit < y + 2.)
                .max(1)..];
        }
    }
}
