//! Completion list drawn on the editor target, using the same DPI and clip.
use super::*;
use crate::native::completion::Suggestions;

#[derive(Default, Clone, Copy)]
struct Layout {
    x: f32,
    y: f32,
    width: f32,
    row: f32,
    count: usize,
}
impl Layout {
    fn place(width: f32, height: f32, x: f32, y: f32, line: f32, items: usize) -> Self {
        let row = (line + 4.).max(24.);
        let below = height - y - line - 14.;
        let above = y - 14.;
        let desired = items.min(7);
        let up = below < row * desired as f32 && above > below;
        let room = if up { above } else { below };
        let count = desired.min((room / row) as usize);
        if width < 140. || count == 0 || y + line < 0. || y >= height {
            return Self::default();
        }
        let w = (width - 16.).min(352.);
        Self {
            x: (x - 10.).clamp(8., width - w - 8.),
            y: if up {
                y - 8. - row * count as f32
            } else {
                y + line + 6.
            },
            width: w,
            row,
            count,
        }
    }
    fn index(self, x: f32, y: f32) -> Option<usize> {
        if self.count == 0 || x < self.x || x >= self.x + self.width || y < self.y {
            return None;
        }
        let n = ((y - self.y) / self.row) as usize;
        (n < self.count).then_some(n)
    }
}
pub(in crate::native) struct Popup {
    suggestions: Suggestions,
    head: u64,
    revision: u64,
    selected: usize,
    first: usize,
    explicit: bool,
    layout: Layout,
}
impl View {
    fn completion_label(&self, text: &str, bounds: D2D_RECT_F) -> Result<()> {
        let width = bounds.right - bounds.left;
        if width <= 0. || text.is_empty() {
            return Ok(());
        }
        let units: Vec<_> = text.encode_utf16().collect();
        unsafe {
            // DrawText uses the font's default substitutions. Explicit layouts
            // keep operators identical to their spelling in the source lines.
            let layout =
                self.dw
                    .CreateTextLayout(&units, &self.face.code, width, self.face.height)?;
            self.face.apply(&layout, units.len(), self.ligatures)?;
            self.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: bounds.left,
                    y: bounds.top,
                },
                &layout,
                &self.brushes[FG],
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }

    pub(in crate::native) fn offer(
        &mut self,
        s: &Session,
        suggestions: Suggestions,
        explicit: bool,
    ) {
        if !suggestions.items.is_empty() {
            self.popup = Some(Popup {
                suggestions,
                head: s.head,
                revision: s.doc.revision(),
                selected: 0,
                first: 0,
                explicit,
                layout: Layout::default(),
            });
        }
    }
    pub(in crate::native) fn popup_index(&self, x: f32, y: f32) -> Option<usize> {
        let popup = self.popup.as_ref()?;
        Some(popup.first + popup.layout.index(x, y)?)
    }
    pub(in crate::native) fn move_popup(&mut self, delta: isize) {
        if let Some(p) = &mut self.popup {
            p.selected = (p.selected as isize + delta)
                .rem_euclid(p.suggestions.items.len() as isize) as usize;
            p.explicit = true;
        }
    }
    pub(in crate::native) fn accept_popup(
        &mut self,
        s: &mut Session,
        enter: bool,
        index: Option<usize>,
    ) -> Result<bool> {
        let Some(p) = self.popup.take() else {
            return Ok(false);
        };
        // An implicit suggestion must never consume an ordinary newline.
        if enter && !p.explicit
            || p.head != s.head
            || s.head != s.anchor
            || p.revision != s.doc.revision()
            || s.prompt.is_some()
            || !s.extra_ranges().is_empty()
        {
            return Ok(false);
        }
        let Some(item) = p.suggestions.items.get(index.unwrap_or(p.selected)) else {
            return Ok(false);
        };
        let start = p.suggestions.start;
        s.doc.replace(start..s.head, &item.label)?;
        s.select(start + item.label.len() as u64, false);
        Ok(true)
    }
    pub(super) fn draw_popup(&mut self) {
        let Some(p) = self.popup.as_mut() else { return };
        let layout = Layout::place(
            self.width,
            self.height,
            self.caret.x as f32 / self.scale,
            self.caret.y as f32 / self.scale,
            self.face.height,
            p.suggestions.items.len(),
        );
        if layout.count == 0 {
            self.popup = None;
            return;
        }
        p.layout = layout;
        p.first = p
            .first
            .min(p.selected)
            .max((p.selected + 1).saturating_sub(layout.count))
            .min(p.suggestions.items.len() - layout.count);
        let Layout {
            x,
            y,
            width,
            row,
            count,
        } = layout;
        let bottom = y + row * count as f32;
        let right = x + width;
        let px = 1. / self.scale;
        self.rounded(rect(x - px, y - 3., right + px, bottom + 6.), 7., RULE);
        self.rounded(
            rect(x - px, y - 4. - px, right + px, bottom + 4. + px),
            6.,
            THUMB,
        );
        self.rounded(rect(x, y - 4., right, bottom + 4.), 6., FIELD);
        let p = self.popup.as_ref().unwrap();
        for (i, item) in p
            .suggestions
            .items
            .iter()
            .enumerate()
            .skip(p.first)
            .take(count)
        {
            let top = y + (i - p.first) as f32 * row;
            if p.selected == i {
                self.rounded(rect(x + 4., top, right - 4., top + row), 4., SELECT);
                self.rounded(rect(x + 5., top + 5., x + 7., top + row - 5.), 1., ACCENT);
            }
            let show_key = i == p.selected && !p.explicit && width > 230.;
            let edge = if show_key { right - 49. } else { right - 13. };
            if show_key {
                self.rounded(
                    rect(right - 42., top + 4., right - 10., top + row - 4.),
                    3.,
                    FIELD,
                );
                self.label(
                    "Tab",
                    rect(right - 36., top, right - 11., top + row),
                    ACCENT,
                );
            }
            let detail_width = self.measure(&item.detail).min(width * 0.35);
            let split = edge - detail_width;
            let y = self.snap(top + (row - self.face.height) / 2.);
            let bounds = rect(x + 14., y, split - 8., y + self.face.height);
            if self.completion_label(&item.label, bounds).is_err() {
                self.label(&item.label, bounds, FG);
            }
            self.label(
                &item.detail,
                rect(split, top, edge + 1., top + row),
                if i == p.selected { ACCENT } else { MUTED },
            );
        }
        let total = p.suggestions.items.len();
        if total > count {
            let unit = row * count as f32 / total as f32;
            let y = y + unit * p.first as f32;
            self.rounded(
                rect(right - 4., y, right - 2., y + unit * count as f32),
                1.,
                THUMB,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flips_above_caret_and_keeps_hits_inside_panel() {
        let l = Layout::place(300., 210., 298., 180., 22., 12);
        assert!(
            l.x >= 0. && l.x + l.width <= 300. && l.y > 0. && l.y + l.row * (l.count as f32) < 180.
        );
        assert_eq!(l.index(l.x + 8., l.y + 3.), Some(0));
        assert_eq!(l.index(l.x - 1., l.y), None);
        assert_eq!(Layout::place(90., 20., 30., 10., 22., 3).count, 0);
    }
}
