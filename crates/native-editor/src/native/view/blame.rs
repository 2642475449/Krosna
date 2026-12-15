use super::*;
use crate::native::BlameInfo;

struct Entry {
    line: u64,
    info: BlameInfo,
    caption: String,
    patch: Option<Vec<String>>,
    inline: std::cell::RefCell<Option<Inline>>,
}

struct Inline {
    available: f32,
    height: f32,
    width: f32,
    layout: IDWriteTextLayout,
}

#[derive(Default)]
pub(in crate::native) struct Blame {
    pub loading: bool,
    entry: Option<Entry>,
    hint: Option<D2D_RECT_F>,
    card: Option<D2D_RECT_F>,
    tracking: bool,
    expanded: bool,
}

fn limited(s: &str, limit: usize, multiline: bool) -> String {
    let mut chars = s.chars().map(|c| {
        if multiline && c == '\n' || !c.is_control() {
            c
        } else {
            ' '
        }
    });
    let mut value: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        value.push('…');
    }
    value
}

impl Blame {
    pub fn update(&mut self, line: u64, info: Option<BlameInfo>) {
        self.dismiss();
        self.hint = None;
        self.entry = info
            .filter(|i| {
                (7..=64).contains(&i.hash.len())
                    && i.hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && i.hash.bytes().any(|b| b != b'0')
            })
            .map(|mut info| {
                info.author = limited(&info.author, 64, false);
                info.date = limited(&info.date, 16, false);
                info.summary = limited(&info.summary, 256, false);
                info.body = limited(&info.body, 1024, true);
                let caption = format!("{}  ·  {}", info.author, info.date);
                Entry {
                    line,
                    info,
                    caption,
                    patch: None,
                    inline: Default::default(),
                }
            });
    }
    pub fn retain(&mut self, line: u64, dirty: bool) {
        if self.entry.as_ref().is_some_and(|e| dirty || e.line != line) {
            self.update(line, None);
        }
    }
    pub fn hit(&self, x: f32, y: f32) -> Option<&str> {
        if self
            .hint
            .iter()
            .chain(self.card.iter())
            .any(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y))
        {
            return self.entry.as_ref().map(|e| e.info.hash.as_str());
        }
        None
    }
    pub fn track(&mut self, over: bool) -> bool {
        let previous = std::mem::replace(&mut self.tracking, over);
        over && !previous
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if self.hit(x, y).is_some() {
            return true;
        }
        // Allow a small gap between the row and its popup without turning
        // underlying code into a link.
        self.expanded
            && self.card.is_some()
            && self.card.iter().chain(self.hint.iter()).any(|r| {
                (r.left - 4. ..r.right + 4.).contains(&x)
                    && (r.top - 4. ..r.bottom + 4.).contains(&y)
            })
    }
    pub fn patch_request(&self) -> Option<(u64, String)> {
        let entry = self.entry.as_ref()?;
        (self.expanded && entry.patch.is_none()).then(|| (entry.line, entry.info.hash.clone()))
    }
    pub fn patch_reply(&mut self, line: u64, hash: &str, rows: Vec<String>) -> bool {
        let Some(entry) = self
            .entry
            .as_mut()
            .filter(|e| e.line == line && e.info.hash == hash)
        else {
            return false;
        };
        entry.patch = Some(
            rows.iter()
                .take(6)
                .map(|row| limited(row, 160, false))
                .collect(),
        );
        self.expanded
    }
    pub fn hover(&mut self, x: f32, y: f32) -> bool {
        if self.tracking && self.hit(x, y).is_some() {
            self.expanded = true;
            return true;
        }
        false
    }
    pub fn dismiss(&mut self) -> bool {
        self.card = None;
        self.tracking = false;
        std::mem::take(&mut self.expanded)
    }
}

impl View {
    pub(super) fn draw_blame(&mut self, s: &Session, row: u64) {
        let hint = self.blame_bounds(s, row);
        self.blame.hint = hint.as_ref().map(|(bounds, _)| *bounds);
        self.blame.card = None;
        let Some((bounds, layout)) = hint else {
            self.blame.dismiss();
            return;
        };
        let entry = self.blame.entry.as_ref().unwrap();
        let color = if self.blame.expanded { ACCENT } else { MUTED };
        unsafe {
            self.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: bounds.left,
                    y: bounds.top,
                },
                &layout,
                &self.brushes[color],
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        if self.blame.expanded {
            self.blame.card = self.blame_detail(bounds, entry).ok().flatten();
        }
    }

    fn blame_bounds(&self, s: &Session, row: u64) -> Option<(D2D_RECT_F, IDWriteTextLayout)> {
        let entry = self.blame.entry.as_ref()?;
        if self.blame.loading
            || row + 1 != entry.line
            || self.left != 0
            || self.popup.is_some()
            || s.doc.dirty()
            || s.prompt.is_some()
            || s.searching()
            || s.cursor_count() != 1
            || !s.range().is_empty()
            || self.folds.end(row).is_some()
        {
            return None;
        }
        let line = self.cache.get(&row)?;
        if line.next_start.is_none() && line.start + (line.text.len() as u64) < s.doc.len() {
            return None;
        }
        let y = self.cache.range(..row).count() as f32 * self.face.height
            - self.snap(self.offset as f32);
        let bottom = y + self.face.height;
        if y < self.sticky_height() || bottom > self.content_height() {
            return None;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            line.layout.GetMetrics(&mut metrics).ok()?;
        }
        let x = self.snap(self.gutter + metrics.widthIncludingTrailingWhitespace + 24.);
        let available = self.width - 16. - x;
        if available < 54. {
            return None;
        }
        let height = self.face.height;
        let mut cached = entry.inline.borrow_mut();
        if cached
            .as_ref()
            .is_none_or(|l| l.available != available || l.height != height)
        {
            let caption = if entry.info.summary.trim().is_empty()
                || available < self.measure(&entry.caption) + 42.
            {
                &entry.caption
            } else {
                &format!("{}  ·  {}", entry.caption, entry.info.summary.trim())
            };
            unsafe {
                let layout = self
                    .dw
                    .CreateTextLayout(
                        &caption.encode_utf16().collect::<Vec<_>>(),
                        &self.small,
                        available,
                        height,
                    )
                    .ok()?;
                let ellipsis = self.dw.CreateEllipsisTrimmingSign(&self.small).ok()?;
                layout
                    .SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &ellipsis,
                    )
                    .ok()?;
                layout.GetMetrics(&mut metrics).ok()?;
                let width = (metrics.width.ceil() + 2.).min(available);
                *cached = Some(Inline {
                    available,
                    height,
                    width,
                    layout,
                });
            }
        }
        let inline = cached.as_ref()?;
        Some((rect(x, y, x + inline.width, bottom), inline.layout.clone()))
    }

    fn blame_detail(&self, hint: D2D_RECT_F, entry: &Entry) -> Result<Option<D2D_RECT_F>> {
        let w = (self.width - 32.).min(496.);
        let below = self.content_height() - hint.bottom - 12.;
        let above = hint.top - self.sticky_height() - 12.;
        let max = below.max(above).min(312.);
        if max < 76. || w < 200. {
            return Ok(None);
        }
        let i = &entry.info;
        let rows = entry.patch.as_deref().unwrap_or_default();
        let row_h = self.face.height.max(18.);
        let capacity = ((max - 84.) / row_h) as usize;
        let count = capacity.min(rows.len());
        let patch_h = if count == 0 {
            0.
        } else {
            count as f32 * row_h + 8.
        };
        let message_h = (max - patch_h).min(160.);
        let text = if i.body.trim().is_empty() {
            i.summary.clone()
        } else {
            format!("{}\n\n{}", i.summary, i.body.trim())
        };
        unsafe {
            let layout = self.dw.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &self.small,
                w - 28.,
                message_h - 48.,
            )?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let height = (metrics.height.ceil() + 48.).clamp(76., message_h) + patch_h;
            let left = hint.left.min(self.width - 16. - w);
            // Keep the near edge fixed when an asynchronous patch arrives.
            let top = if below >= above {
                hint.bottom + 4.
            } else {
                hint.top - height - 4.
            };
            let right = left + w;
            let bottom = top + height;
            let card = rect(left, top, right, bottom);
            self.rounded(card, 7., FIELD);
            self.rounded(card, 7., THUMB);
            let px = 1. / self.scale;
            let inside = rect(left + px, top + px, right - px, bottom - px);
            self.rounded(inside, 6., FIELD);
            self.rounded(inside, 6., FOOTER);
            self.label(
                &entry.caption,
                rect(left + 14., top + 3., right - 90., top + 33.),
                FG,
            );
            self.label(
                &format!("{} ↗", &i.hash[..8.min(i.hash.len())]),
                rect(right - 84., top + 3., right - 8., top + 33.),
                ACCENT,
            );
            self.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: left + 14.,
                    y: top + 36.,
                },
                &layout,
                &self.brushes[MUTED],
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
            if count > 0 {
                let dark = self.brushes[FIELD].GetColor().g < 0.5;
                let add = self
                    .target
                    .CreateSolidColorBrush(&color(if dark { 0x64da9d } else { 0x126533 }), None)?;
                let del = self
                    .target
                    .CreateSolidColorBrush(&color(if dark { 0xff9494 } else { 0xab2436 }), None)?;
                let split = rows.partition_point(|row| row.starts_with('-'));
                let start = split.saturating_sub(count / 2).min(rows.len() - count);
                for (idx, row) in rows[start..start + count].iter().enumerate() {
                    let y = bottom - patch_h + idx as f32 * row_h;
                    let brush = if row.starts_with('-') { &del } else { &add };
                    brush.SetOpacity(0.11);
                    self.target
                        .FillRectangle(&rect(left + px, y, right - px, y + row_h), brush);
                    brush.SetOpacity(1.);
                    self.target.DrawText(
                        &row.encode_utf16().collect::<Vec<_>>(),
                        &self.face.code,
                        &rect(left + 14., y, right - 12., y + row_h),
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Ok(Some(card))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gap_keeps_hover_without_grabbing_clicks_and_late_replies_stay_hidden() {
        let mut blame = Blame::default();
        let hash = "abc1234";
        blame.update(
            3,
            Some(BlameInfo {
                hash: hash.into(),
                author: String::new(),
                date: String::new(),
                summary: String::new(),
                body: String::new(),
            }),
        );
        blame.hint = Some(rect(32., 40., 154., 60.));
        blame.track(true);
        assert!(blame.hover(40., 50.));
        assert_eq!(blame.patch_request(), Some((3, hash.into())));
        blame.card = Some(rect(32., 64., 256., 184.));
        assert!(blame.contains(64., 62.));
        assert_eq!(blame.hit(64., 62.), None);
        assert!(!blame.contains(64., 190.));
        assert!(!blame.patch_reply(2, hash, vec![]));
        assert!(!blame.patch_reply(3, "def4321", vec![]));
        assert!(blame.patch_request().is_some());
        blame.dismiss();
        assert!(!blame.patch_reply(3, hash, vec!["+ hello".into()]));
        assert!(!blame.contains(64., 70.));
        blame.track(true);
        assert!(blame.hover(40., 50.));
        assert!(blame.patch_request().is_none());
    }
}
