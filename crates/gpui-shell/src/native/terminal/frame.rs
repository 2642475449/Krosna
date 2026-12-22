//! 仅保留一个视口。持锁期间复制变化的单元格，释放锁后合并文字段并按需排版。
use super::{build_row, grid, Palette, Position, Screen, Span};
use gpui::{Pixels, ShapedLine, TextRun};
use std::{cell::OnceCell, ops::RangeInclusive};

#[derive(Default)]
struct Row {
    cells: Vec<vt100::Cell>,
    selected: Option<RangeInclusive<u16>>,
    dirty: bool,
    spans: Vec<Span>,
    lines: Vec<OnceCell<Box<ShapedLine>>>,
}

#[derive(Default)]
pub(super) struct Frame {
    rows: Vec<Row>,
    revision: Option<u64>,
    selection: Option<(Position, Position)>,
    palette: Option<Palette>,
    metrics: Option<(f32, f32, Pixels, TextRun)>,
    pub cursor: Position,
    pub visible: bool,
}
impl Frame {
    pub fn discard(&mut self) {
        if self.revision.is_some() {
            *self = Self::default();
        }
    }

    // Some(false) 使用上一帧，调用方在下一帧重试。锁中毒时停止绘制。
    pub fn try_capture(
        &mut self,
        grid: &super::pty::Grid,
        stopped_rows: Option<u16>,
        follow: bool,
        selection: Option<(Position, Position)>,
        palette: Palette,
    ) -> Option<bool> {
        let mut p = match grid.try_lock() {
            Ok(p) => p,
            Err(std::sync::TryLockError::WouldBlock) => return Some(false),
            Err(std::sync::TryLockError::Poisoned(_)) => return None,
        };
        let (rows, cols) = p.screen().size();
        if let Some(height) = stopped_rows.filter(|&v| v != rows) {
            // 缩小只读视口时先将顶部行移入回滚区，避免丢失底部输出。
            if height < rows {
                p.process(format!("\x1b[{}S", rows - height).as_bytes());
            }
            p.screen_mut().set_size(height, cols);
        }
        if follow && p.screen().scrollback() != 0 {
            p.screen_mut().set_scrollback(0);
        }
        self.capture(p.screen(), p.revision, selection, palette);
        Some(true)
    }

    pub fn capture(
        &mut self,
        screen: &Screen,
        revision: u64,
        selection: Option<(Position, Position)>,
        palette: Palette,
    ) {
        let changed = self.revision != Some(revision);
        let recolor = self.palette != Some(palette);
        if !changed && !recolor && selection == self.selection {
            return;
        }
        self.revision = Some(revision);
        self.palette = Some(palette);
        self.selection = selection;
        self.cursor = screen.cursor_position();
        self.visible = !screen.hide_cursor() && screen.scrollback() == 0;
        let (rows, cols) = screen.size();
        // 普通日志向上滚动时，优先复用移位后的行。随后仍逐格校验，重复行不会造成误判。
        if changed && self.rows.len() == rows as usize && rows > 2 {
            let matches = |i: usize, y: u16| {
                self.rows[i]
                    .cells
                    .iter()
                    .eq((0..cols).filter_map(|x| screen.cell(y, x)))
            };
            if !matches(0, 0) {
                if let Some(shift) =
                    (1..(rows as usize - 1).min(9)).find(|&i| matches(i, 0) && matches(i + 1, 1))
                {
                    self.rows.rotate_left(shift);
                    for (y, row) in self.rows.iter_mut().enumerate() {
                        for span in &mut row.spans {
                            span.row = y as u16;
                        }
                    }
                }
            }
        }
        self.rows.resize_with(rows as usize, Row::default);
        for (i, row) in self.rows.iter_mut().enumerate() {
            let y = i as u16;
            let selected = selection.and_then(|range| grid::selected_columns(screen, y, range));
            row.dirty |= recolor || selected != row.selected;
            row.selected = selected;
            if changed {
                let cells = (0..cols).filter_map(|x| screen.cell(y, x));
                if !row.cells.iter().eq(cells.clone()) {
                    row.cells.clear();
                    row.cells.extend(cells.cloned());
                    row.dirty = true;
                }
            }
        }
    }
    pub fn prepare(&mut self, font_size: f32, scale: f32, width: Pixels, run: &TextRun) {
        let Some(palette) = self.palette else { return };
        let metrics = (font_size, scale, width, run.clone());
        let reshape = self.metrics.as_ref() != Some(&metrics);
        if reshape {
            self.metrics = Some(metrics)
        }
        // ShapedLine 内含较大的装饰数组，每个视口最多保留 512 个排版结果。
        let mut remaining = 512usize;
        for (i, row) in self.rows.iter_mut().enumerate() {
            if row.dirty {
                row.spans.clear();
                build_row(
                    &mut row.spans,
                    i as u16,
                    row.cells.iter(),
                    row.selected.clone(),
                    palette,
                );
            }
            if row.dirty || reshape {
                row.lines.clear();
            }
            let count = remaining.min(row.spans.len());
            row.lines.resize_with(count, OnceCell::new);
            remaining -= count;
            row.dirty = false;
        }
    }
    pub fn spans(&self) -> impl Iterator<Item = (&Span, Option<&OnceCell<Box<ShapedLine>>>)> {
        self.rows.iter().flat_map(|row| {
            row.spans
                .iter()
                .enumerate()
                .map(|(i, span)| (span, row.lines.get(i)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::snapshot;
    use gpui::px;
    use std::time::Instant;

    fn verify(
        f: &mut Frame,
        s: &Screen,
        rev: u64,
        selection: Option<(Position, Position)>,
        theme: usize,
    ) -> usize {
        let palette = Palette::new(theme);
        f.capture(s, rev, selection, palette);
        let count = f.rows.iter().filter(|r| r.dirty).count();
        f.prepare(14., 1., px(8.), &TextRun::default());
        let expected = snapshot(s, selection, palette);
        assert!(f.spans().map(|(span, _)| span).eq(expected.iter()));
        assert_eq!(s.cursor_position(), f.cursor);
        count
    }

    #[test]
    fn incremental_matches_full_across_output_selection_scroll_and_resize() {
        let mut p = vt100::Parser::new(6, 40, 100);
        p.process("hello\r\n中文 😀\r\n\x1b[31mred".as_bytes());
        let mut f = Frame::default();
        assert_eq!(verify(&mut f, p.screen(), 0, None, 0), 6);
        assert_eq!(verify(&mut f, p.screen(), 0, None, 0), 0);
        f.rows[0].lines[0].get_or_init(Default::default);
        p.process(b"!");
        assert_eq!(verify(&mut f, p.screen(), 1, None, 0), 1);
        assert!(f.rows[0].lines[0].get().is_some());
        f.prepare(16., 1.5, px(10.), &TextRun::default());
        assert!(f.rows[0].lines[0].get().is_none());
        let sel = Some(((1, 1), (2, 3)));
        assert_eq!(verify(&mut f, p.screen(), 1, sel, 0), 2);
        assert_eq!(verify(&mut f, p.screen(), 1, sel, 1), 6);
        p.process(b"\x1b[H");
        assert_eq!(verify(&mut f, p.screen(), 2, sel, 1), 0);
        p.process(&b"\r\nline".repeat(20));
        verify(&mut f, p.screen(), 3, None, 1);
        p.screen_mut().set_scrollback(18);
        verify(&mut f, p.screen(), 4, None, 1);
        p.screen_mut().set_size(4, 24);
        verify(&mut f, p.screen(), 5, None, 1);
        p.process(b"\x1b[?1049halternate");
        verify(&mut f, p.screen(), 6, None, 1);
    }

    #[test]
    fn contended_grid_keeps_last_frame_and_recovers() {
        use crate::terminal::pty::{Reports, VersionedGrid};
        let reports = Reports(std::sync::mpsc::sync_channel(1).0, Default::default(), None, None);
        let grid = std::sync::Arc::new(std::sync::Mutex::new(VersionedGrid::new(
            vt100::Parser::new_with_callbacks(5, 40, 0, reports),
        )));
        let mut f = Frame::default();
        grid.lock().expect("grid").process(b"A");
        for (ready, text) in [(true, "A"), (false, "A"), (true, "AB")] {
            let guard = (!ready).then(|| {
                let mut p = grid.lock().expect("grid");
                p.process(b"B");
                p
            });
            assert_eq!(
                f.try_capture(&grid, None, false, None, Palette::new(0)),
                Some(ready)
            );
            f.prepare(14., 1., px(8.), &TextRun::default());
            assert_eq!(f.rows[0].spans[0].text, text);
            drop(guard);
        }
    }
    #[test]
    fn scrolling_reuses_shifted_lines_and_repositions_spans() {
        let mut p = vt100::Parser::new(5, 40, 100);
        p.process(b"A\r\nB\r\nC\r\nD\r\nE");
        let mut f = Frame::default();
        verify(&mut f, p.screen(), 0, None, 0);
        f.rows[1].lines[0].get_or_init(Default::default);
        p.process(b"\r\nF");
        assert_eq!(verify(&mut f, p.screen(), 1, None, 0), 1);
        assert!(f.rows[0].lines[0].get().is_some());
    }

    #[test]
    fn shape_slots_are_bounded_even_for_dense_unicode() {
        let mut p = vt100::Parser::new(20, 120, 0);
        p.process("中".repeat(1000).as_bytes());
        let mut f = Frame::default();
        verify(&mut f, p.screen(), 1, None, 0);
        assert_eq!(f.spans().filter(|(_, slot)| slot.is_some()).count(), 512);
    }

    #[test]
    #[ignore = "synthetic CPU snapshot comparison"]
    fn snapshot_cost() {
        use std::hint::black_box;
        let palette = Palette::new(0);
        for mode in ["idle", "edit", "scroll"] {
            let mut p = vt100::Parser::new(48, 160, 1000);
            let line = "\x1b[32mOK\x1b[0m terminal 中文 sample ".repeat(4);
            p.process(format!("{line}\r\n").repeat(47).as_bytes());
            let mut f = Frame::default();
            verify(&mut f, p.screen(), 0, None, 0);
            let mut full = Vec::new();
            let mut cached = Vec::new();
            for i in 1..=320 {
                match mode {
                    "edit" => p.process(format!("\x1b[10;1H{i:04}").as_bytes()),
                    "scroll" => p.process(format!("{i:04} {line}\r\n").as_bytes()),
                    _ => {}
                }
                let s = p.screen();
                let t = Instant::now();
                let expected = black_box(snapshot(s, None, palette));
                let a = t.elapsed().as_nanos();
                let t = Instant::now();
                f.capture(s, if mode == "idle" { 0 } else { i }, None, palette);
                f.prepare(14., 1., px(8.), &TextRun::default());
                black_box(&f);
                let b = t.elapsed().as_nanos();
                assert!(f.spans().map(|(v, _)| v).eq(expected.iter()));
                if i > 20 {
                    full.push(a);
                    cached.push(b);
                }
            }
            for (path, mut times) in [("full", full), ("cached", cached)] {
                times.sort_unstable();
                println!("{mode} {path} ns median={} p95={}", times[149], times[284]);
            }
        }
    }
}
