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

    fn anchor_rows(&self) -> f64 {
        self.rows().min(60) as f64 * 0.30
    }

    // Keep a real source row near the upper third of the viewport in sync.
    // The seam needs both offsets, including independent EOF clamps.
    pub fn sync_diff(&mut self, s: &Session, from_peer: bool, position: f64) {
        let Some(d) = &s.diff else {
            return;
        };
        let anchor = self.anchor_rows();
        let target = d.map_row(position + anchor, from_peer) - anchor;
        if from_peer {
            self.peer_scroll = position;
            self.sticky.protect = false;
            self.seek(s, target * f64::from(self.face.height));
        } else {
            self.peer_scroll = self.clamp_peer(d, target);
        }
    }

    fn clamp_peer(&self, d: &DiffSide, position: f64) -> f64 {
        let limit = d.peer_lines as f64
            + (2. * TOP - self.content_height()) as f64 / f64::from(self.face.height);
        position.clamp(0., limit.max(0.))
    }

    pub fn jump_diff(&mut self, s: &Session, row: u64) {
        self.left = 0;
        let anchor = self.anchor_rows();
        if let Some(d) = &s.diff {
            if let Ok(i) = d.jumps.binary_search(&row) {
                if let Some(b) = d.bands.get(i) {
                    let other = if d.left { b.new.start } else { b.old.start };
                    self.peer_scroll = self.clamp_peer(d, other as f64 - anchor);
                }
            }
        }
        self.seek(s, (row as f64 - anchor) * f64::from(self.face.height));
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
        if self.width >= 320.
            && s.diff
                .as_ref()
                .is_some_and(|d| !d.left && !d.bands.is_empty())
        {
            self.snap(30.)
        } else {
            0.
        }
    }

    // An insertion has no row in the old document. Its boundary can also
    // be one past the last cached line, so draw it independently of the text.
    fn draw_insertions(&self, diff: &DiffSide) {
        let first = diff.jumps.partition_point(|&row| row < self.top);
        let pixel = 1. / self.scale;
        let start = self.snap(self.gutter - 22.) + pixel;
        let ink = &self.brushes[ADD + 2];
        unsafe { ink.SetOpacity(0.60) };
        for band in &diff.bands[first..] {
            let y = self.snap(
                (band.old.start as u64 - self.top) as f32 * self.face.height
                    - self.snap(self.offset as f32),
            );
            if y > self.content_height() {
                break;
            }
            if band.old.is_empty() && y >= 0. {
                self.fill(rect(start, y, self.width, y + pixel), ADD + 2);
            }
        }
        unsafe { ink.SetOpacity(1.) };
    }

    // Draw just the visible hunk boundaries, using native antialiased geometry.
    pub(super) fn draw_seam(&self, s: &Session) -> Result<()> {
        let Some(diff) = &s.diff else { return Ok(()) };
        if diff.left {
            self.draw_insertions(diff);
            return Ok(());
        }
        let w = self.seam_width(s);
        if w == 0. {
            return Ok(());
        }
        let h = self.face.height;
        let pixel = 1. / self.scale;
        self.fill(rect(0., 0., w, self.content_height()), FIELD);
        self.fill(rect(0., 0., w, self.content_height()), FOOTER);
        self.fill(rect(w - pixel, 0., w, self.content_height()), RULE);
        let old_y = |row: usize| {
            self.snap(((row as f64 - self.peer_scroll) * h as f64 + TOP as f64) as f32)
        };
        let new_y =
            |row: usize| (row as i64 - self.top as i64) as f32 * h - self.snap(self.offset as f32);
        let first = diff
            .bands
            .partition_point(|b| old_y(b.old.end).max(new_y(b.new.end)) < -pixel);
        for b in &diff.bands[first..] {
            let a = old_y(b.old.start);
            let c = new_y(b.new.start);
            if a.min(c) > self.content_height() + pixel {
                break;
            }
            let bottom_a = old_y(b.old.end);
            let bottom_c = new_y(b.new.end);
            let brush = if b.old.is_empty() {
                ADD
            } else if b.new.is_empty() {
                REMOVE
            } else {
                CHANGE
            };
            unsafe {
                let path = self.target.GetFactory()?.CreatePathGeometry()?;
                let sink = path.Open()?;
                let pt = |x, y| D2D_POINT_2F { x, y };
                sink.BeginFigure(pt(0., a), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLine(pt(0., bottom_a));
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(w * 0.48, bottom_a),
                    point2: pt(w * 0.52, bottom_c),
                    point3: pt(w, bottom_c),
                });
                sink.AddLine(pt(w, c));
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(w * 0.52, c),
                    point2: pt(w * 0.48, a),
                    point3: pt(0., a),
                });
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                self.target.FillGeometry(&path, &self.brushes[brush], None);
                self.target
                    .DrawGeometry(&path, &self.brushes[brush + 1], pixel, None);
            }
        }
        Ok(())
    }

    pub(super) fn draw_overview(&self, diff: &DiffSide) {
        // At most one marker per two DIPs, even when every second line changed.
        let unit = self.content_height() / diff.rows.len().max(1) as f32;
        let mut jumps = diff.jumps.as_slice();
        while let Some(&row) = jumps.first() {
            let y = self.snap(row as f32 * unit);
            let i = diff.jumps.len() - jumps.len();
            let kind = if diff.bands.get(i).is_some_and(|b| b.new.is_empty()) {
                Some(DiffKind::Removed)
            } else {
                diff.rows.get(row as usize).map(|r| r.kind)
            };
            if let Some(kind) = kind {
                let brush = match kind {
                    DiffKind::Added => ADD,
                    DiffKind::Removed => REMOVE,
                    DiffKind::Modified => CHANGE,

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
