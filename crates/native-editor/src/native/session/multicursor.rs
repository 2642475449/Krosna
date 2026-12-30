//! Additional selections survive literal text input and sparse edits. Ordinary
//! navigation uses Session::select and returns to a single active caret.
use super::super::locale::Locale;
use super::{clipboard, Range, Result, Session};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

fn overlap(a: &Range<u64>, b: &Range<u64>) -> bool {
    if a.is_empty() || b.is_empty() {
        a.start <= b.end && b.start <= a.end
    } else {
        a.start < b.end && b.start < a.end
    }
}

impl Session {
    pub fn selected_chars(&mut self) -> Result<u64> {
        self.validate_cursors();
        let mut count = 0;
        for range in std::iter::once(self.range()).chain(self.extra.iter().cloned()) {
            if !range.is_empty() {
                count += self.doc.prefix(range.end)?.chars - self.doc.prefix(range.start)?.chars;
            }
        }
        Ok(count)
    }

    pub fn cursor_count(&self) -> usize {
        if self.extra_revision == self.doc.revision() {
            1 + self.extra.len()
        } else {
            1
        }
    }
    pub fn extra_ranges(&self) -> Vec<Range<u64>> {
        if self.extra_revision == self.doc.revision() {
            self.extra.clone()
        } else {
            Vec::new()
        }
    }
    pub fn clear_extra_ranges(&mut self) {
        self.extra.clear();
        self.extra_revision = self.doc.revision();
    }
    pub(super) fn validate_cursors(&mut self) {
        if self.extra_revision != self.doc.revision() {
            self.clear_extra_ranges()
        }
    }
    pub(super) fn intersects_selection(&self, range: &Range<u64>) -> bool {
        overlap(&self.range(), range) || self.extra.iter().any(|r| overlap(r, range))
    }
    pub(super) fn add_selection(&mut self, range: Range<u64>) -> Result<()> {
        if self.extra.len() + 1 >= crate::MAX_PATCHES {
            return Err(match self.locale {
                Locale::Chinese => "最多支持 256 个光标",
                Locale::Japanese => "カーソルは最大 256 個です",
                Locale::English => "Maximum 256 cursors",
            }
            .into());
        }
        self.extra.push(self.range());
        self.anchor = range.start;
        self.head = range.end;
        self.desired_column = None;
        self.editing.clear_pairs();
        Ok(())
    }
    pub fn toggle_cursor(&mut self, at: u64) -> Result<()> {
        if self.prompt.is_some() {
            return Ok(());
        }
        self.validate_cursors();
        self.cancel_search();
        if !self.doc.is_boundary(at)? || at > 0 && self.doc.read(at - 1, 2)? == b"\r\n" {
            return Err("Invalid cursor position".into());
        }
        if let Some(i) = self.extra.iter().position(|r| overlap(r, &(at..at))) {
            self.extra.remove(i);
        } else if overlap(&self.range(), &(at..at)) {
            if let Some(other) = self.extra.pop() {
                self.anchor = other.start;
                self.head = other.end;
            }
        } else {
            self.add_selection(at..at)?;
        }
        self.desired_column = None;
        self.editing.clear_pairs();
        Ok(())
    }
    pub(super) fn select_next(&mut self) -> Result<()> {
        let range = self.range();
        if range.is_empty() {
            return self.select_word(self.head);
        }
        let size = range.end - range.start;
        if size > 65536 {
            return Err(self.locale.text("Search input exceeds 64 KiB").into());
        }
        self.needle = self.doc.read_text(range.start, size as usize)?;
        self.begin_search(false, true)
    }

    fn ordered(&self) -> Vec<Range<u64>> {
        let mut ranges = self.extra.clone();
        ranges.push(self.range());
        ranges.sort_unstable_by_key(|r| r.start);
        ranges
    }
    fn selected_text(&mut self) -> Result<Option<String>> {
        let ranges = self.ordered();
        if ranges.iter().all(Range::is_empty) {
            return Ok(None);
        }
        let mut out = String::new();
        for (i, r) in ranges.into_iter().enumerate() {
            if i != 0 {
                out.push_str("\r\n")
            }
            let n = (r.end - r.start) as usize;
            if n > clipboard::MAX_TEXT_BYTES.saturating_sub(out.len())
                || out.len() > clipboard::MAX_TEXT_BYTES
            {
                return Err(self
                    .locale
                    .text("Selection exceeds 16 MiB clipboard limit")
                    .into());
            }
            out.push_str(&self.doc.read_text(r.start, n)?);
        }
        Ok(Some(out))
    }
    fn edit_ranges(
        &mut self,
        delete: Option<(VIRTUAL_KEY, bool)>,
    ) -> Result<Vec<(Range<u64>, bool)>> {
        let primary = self.range();
        let mut ranges = Vec::with_capacity(self.cursor_count());
        for mut range in self.ordered() {
            let active = range == primary;
            if let Some((key, word)) = delete.filter(|_| range.is_empty()) {
                let back = key == VK_BACK;
                let at = if word {
                    super::super::navigation::word_edge_at(&mut self.doc, range.start, back)?
                } else if back {
                    self.doc.previous_char(range.start)?
                } else {
                    self.doc.next_char(range.end)?
                };
                range = range.start.min(at)..range.end.max(at);
            }
            ranges.push((range, active));
        }
        if delete.is_some() {
            // Multiple cursors inside one word can delete overlapping spans.
            // Merge before computing positional deltas, keeping the active flag.
            ranges.sort_unstable_by_key(|(r, _)| r.start);
            ranges.dedup_by(|(next, active), (prev, prev_active)| {
                if next.start > prev.end {
                    return false;
                }
                prev.end = prev.end.max(next.end);
                *prev_active |= *active;
                true
            });
        }
        Ok(ranges)
    }
    // A matching clipboard row count distributes rows. Ordinary typing,
    // IME commits, and other clipboard contents repeat the literal input.
    pub(super) fn replace_cursors(
        &mut self,
        text: &str,
        paste: bool,
        delete: Option<(VIRTUAL_KEY, bool)>,
    ) -> Result<()> {
        let ranges = self.edit_ranges(delete)?;
        let rows: Vec<_> = if paste {
            text.split('\n').take(ranges.len() + 1).collect()
        } else {
            vec![]
        };
        let distributed = rows.len() == ranges.len();
        let repeated = if !distributed && paste && self.doc.crlf {
            text.replace('\n', "\r\n")
        } else {
            String::new()
        };
        let repeated = if repeated.is_empty() { text } else { &repeated };
        let mut edits = Vec::with_capacity(ranges.len());
        let mut positions = Vec::with_capacity(ranges.len());
        let (mut removed, mut inserted) = (0u64, 0u64);
        let mut head = self.head;
        for (i, (range, active)) in ranges.into_iter().enumerate() {
            let replacement = if distributed { rows[i] } else { repeated };
            inserted += replacement.len() as u64;
            if inserted > clipboard::MAX_TEXT_BYTES as u64 {
                return Err(match self.locale {
                    Locale::Chinese => "多光标插入内容超过 16 MiB",
                    Locale::Japanese => "複数カーソルでの挿入が 16 MiB を超えています",
                    Locale::English => "Multi-cursor insertion exceeds 16 MiB",
                }
                .into());
            }
            let at = range
                .start
                .checked_sub(removed)
                .ok_or("Overlapping cursors")?
                + inserted;
            removed += range.end - range.start;
            if active {
                head = at
            }
            positions.push(at);
            edits.push((range, replacement));
        }
        self.doc.replace_many(&edits)?;
        self.cancel_search();
        self.editing.clear_pairs();
        self.desired_column = None;
        self.anchor = head;
        self.head = head;
        self.extra_revision = self.doc.revision();
        positions.dedup();
        self.extra = positions
            .into_iter()
            .filter(|&p| p != head)
            .map(|p| p..p)
            .collect();
        Ok(())
    }
    pub(super) fn multi_key(
        &mut self,
        hwnd: HWND,
        key: VIRTUAL_KEY,
        ctrl: bool,
        shift: bool,
    ) -> Result<bool> {
        match (ctrl, key) {
            (_, VK_ESCAPE) => self.clear_extra_ranges(),
            (true, VK_C | VK_X) => {
                if let Some(text) = self.selected_text()? {
                    clipboard::put(hwnd, &text)?;
                    if key == VK_X {
                        self.replace_cursors("", false, None)?;
                    }
                }
            }
            (true, VK_V) => {
                let text = clipboard::get(hwnd)?.replace("\r\n", "\n");
                if !text.is_empty() {
                    self.replace_cursors(&text, true, None)?;
                }
            }
            (_, VK_BACK | VK_DELETE) => self.replace_cursors("", false, Some((key, ctrl)))?,
            (false, VK_RETURN) => {
                self.replace_cursors(if self.doc.crlf { "\r\n" } else { "\n" }, false, None)?
            }
            (false, VK_TAB)
                if !shift && self.range().is_empty() && self.extra.iter().all(Range::is_empty) =>
            {
                if self.insert_spaces() {
                    let width = self.indent_columns();
                    let mut rows = Vec::with_capacity(self.cursor_count());
                    for r in self.ordered() {
                        let (_, column) = self.doc.position_utf16(r.start)?;
                        rows.push(&"    "[..width - column as usize % width]);
                    }
                    self.replace_cursors(&rows.join("\n"), true, None)?;
                } else {
                    self.replace_cursors("\t", false, None)?;
                }
            }
            // Avoid a destructive partial indent on an unsupported selection.
            (_, VK_TAB) => self.clear_extra_ranges(),
            (true, VK_F | VK_H | VK_G) => {
                self.clear_extra_ranges();
                return Ok(false);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, RecoveryStatus};
    use std::fs;

    fn sample(text: &str) -> Result<(tempfile::TempDir, Session)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.rs");
        fs::write(&path, text)?;
        Ok((dir, Session::new(Document::open(&path)?, 1)?))
    }
    fn press(s: &mut Session, key: VIRTUAL_KEY, ctrl: bool) -> Result<()> {
        assert!(s.key(HWND::default(), key, ctrl, false, 10)?);
        while s.searching() {
            s.poll_search()?;
        }
        Ok(())
    }
    fn text(s: &mut Session) -> Result<String> {
        Ok(s.doc.read_text(0, 1024)?)
    }

    #[test]
    fn next_occurrence_wraps_once_then_replaces_as_one_edit() -> Result<()> {
        let (_dir, mut s) = sample("猫 猫 猫")?;
        s.select(4, false);
        press(&mut s, VK_D, true)?;
        assert_eq!(s.range(), 4..7);
        for _ in 0..3 {
            press(&mut s, VK_D, true)?;
        }
        assert_eq!(s.range(), 0..3);
        assert_eq!(s.extra_ranges(), [4..7, 8..11]);
        assert_eq!(s.selected_text()?.unwrap(), "猫\r\n猫\r\n猫");
        s.insert_text("中🦀")?;
        assert_eq!(text(&mut s)?, "中🦀 中🦀 中🦀");
        assert_eq!(s.head, 7);
        assert_eq!(s.extra_ranges(), [15..15, 23..23]);
        press(&mut s, VK_Z, true)?;
        assert!(!s.doc.dirty());
        assert_eq!(text(&mut s)?, "猫 猫 猫");
        press(&mut s, VK_Y, true)?;
        assert_eq!(text(&mut s)?, "中🦀 中🦀 中🦀");
        Ok(())
    }

    #[test]
    fn selected_chars_counts_unicode_across_ranges() -> Result<()> {
        let (_dir, mut s) = sample("中🦀 abc")?;
        assert_eq!(s.selected_chars()?, 0);
        s.anchor = 7;
        s.head = 0;
        assert_eq!(s.selected_chars()?, 2);
        s.add_selection(8..11)?;
        assert_eq!(s.selected_chars()?, 5);
        Ok(())
    }

    #[test]
    fn cursor_toggling_surrogates_escape_and_motion() -> Result<()> {
        let (_dir, mut s) = sample("a b")?;
        s.toggle_cursor(2)?;
        s.toggle_cursor(0)?;
        assert!(s.extra_ranges().is_empty());
        s.toggle_cursor(0)?;
        for u in "😀".encode_utf16() {
            s.insert_char(u)?;
        }
        assert_eq!(text(&mut s)?, "😀a 😀b");
        assert!(s.toggle_cursor(1).is_err());
        press(&mut s, VK_ESCAPE, false)?;
        assert!(s.extra_ranges().is_empty());
        assert_eq!(s.head, 4);
        s.toggle_cursor(0)?;
        press(&mut s, VK_RIGHT, false)?;
        assert!(s.extra_ranges().is_empty());
        Ok(())
    }

    #[test]
    fn deletion_coalesces_carets_and_never_splits_crlf() -> Result<()> {
        let (_dir, mut s) = sample("a\r\n🦀b")?;
        assert!(s.toggle_cursor(2).is_err());
        s.select(3, false);
        s.toggle_cursor(7)?;
        press(&mut s, VK_BACK, false)?;
        assert_eq!(text(&mut s)?, "ab");
        assert!(s.extra_ranges().is_empty());
        assert_eq!(s.head, 1);
        press(&mut s, VK_Z, true)?;
        assert_eq!(text(&mut s)?, "a\r\n🦀b");
        s.select(1, false);
        s.toggle_cursor(3)?;
        press(&mut s, VK_DELETE, false)?;
        assert_eq!(text(&mut s)?, "ab");
        Ok(())
    }

    #[test]
    fn clipboard_rows_distribute_in_document_order_and_fallback_repeats() -> Result<()> {
        let (_dir, mut s) = sample("a\r\nb")?;
        s.select(3, false);
        s.toggle_cursor(0)?;
        s.replace_cursors("一\n二", true, None)?;
        assert_eq!(text(&mut s)?, "一a\r\n二b");
        s.replace_cursors("X\nY\nZ", true, None)?;
        assert_eq!(text(&mut s)?, "一X\r\nY\r\nZa\r\n二X\r\nY\r\nZb");
        s.doc.read_only = true;
        let old = s.extra_ranges();
        let revision = s.doc.revision();
        assert!(s.insert_text("x").is_err());
        assert_eq!(s.doc.revision(), revision);
        assert_eq!(s.extra_ranges(), old);
        Ok(())
    }

    #[test]
    fn invalid_sparse_batch_is_atomic_and_journal_survives_undo_past_save() -> Result<()> {
        let (dir, mut s) = sample("甲乙丙")?;
        let path = s.doc.path().to_owned();
        let journals = dir.path().join("journals");
        assert_eq!(s.doc.enable_recovery_in(&journals)?, RecoveryStatus::Clean);
        assert!(s.doc.replace_many(&[(0..3, "x"), (4..6, "y")]).is_err());
        assert!(s.doc.replace_many(&[(0..6, "x"), (3..6, "y")]).is_err());
        assert!(!s.doc.dirty());
        s.doc
            .replace_many(&[(0..3, "1"), (3..6, "🦀"), (9..9, "\nend")])?;
        let changed = "1🦀丙\nend";
        assert_eq!(text(&mut s)?, changed);
        drop(s);
        let mut doc = Document::open(&path)?;
        assert_eq!(doc.enable_recovery_in(&journals)?, RecoveryStatus::Pending);
        doc.restore_recovery()?;
        assert_eq!(doc.read_text(0, 128)?, changed);
        doc.save()?;
        doc.undo()?;
        assert_eq!(doc.read_text(0, 128)?, "甲乙丙");
        drop(doc);
        let mut doc = Document::open(&path)?;
        doc.enable_recovery_in(&journals)?;
        doc.restore_recovery()?;
        assert_eq!(doc.read_text(0, 128)?, "甲乙丙");
        doc.undo()?;
        assert_eq!(doc.read_text(0, 128)?, changed);
        Ok(())
    }

    #[test]
    fn overlapping_word_deletes_merge_in_both_directions() -> Result<()> {
        for (key, expected) in [(VK_BACK, "d 二"), (VK_DELETE, "w 一")] {
            let (_dir, mut s) = sample("word 一二")?;
            s.select(1, false);
            s.toggle_cursor(3)?;
            s.toggle_cursor(8)?;
            press(&mut s, key, true)?;
            assert_eq!(text(&mut s)?, expected);
            assert_eq!(s.cursor_count(), 2);
            press(&mut s, VK_Z, true)?;
            assert_eq!(text(&mut s)?, "word 一二");
            assert_eq!(s.cursor_count(), 1);
        }
        Ok(())
    }

    #[test]
    fn indent_preference_overrides_and_restores_detected_tabs() -> Result<()> {
        let (_dir, mut s) = sample("\tfoo\nbar")?;
        for width in [2, 4] {
            s.set_indent(width);
            assert_eq!(s.indent_columns(), width as usize);
            assert!(s.insert_spaces());
        }
        press(&mut s, VK_TAB, false)?;
        assert_eq!(text(&mut s)?, "    \tfoo\nbar");
        s.set_indent(0);
        assert!(!s.insert_spaces());
        Ok(())
    }

    #[test]
    fn tabs_respect_detected_style_and_per_caret_columns() -> Result<()> {
        let (_dir, mut s) = sample("\tfoo\nbar")?;
        s.toggle_cursor(5)?;
        press(&mut s, VK_TAB, false)?;
        assert_eq!(text(&mut s)?, "\t\tfoo\n\tbar");
        let (_dir, mut s) = sample("  foo\nabc")?;
        s.toggle_cursor(7)?;
        press(&mut s, VK_TAB, false)?;
        assert_eq!(text(&mut s)?, "    foo\na bc");
        Ok(())
    }

    #[test]
    fn adjacent_selection_deletions_restore_in_original_order() -> Result<()> {
        let (_dir, mut s) = sample("a中🦀\r\n")?;
        let original = text(&mut s)?;
        s.select(1, true);
        s.add_selection(1..4)?;
        s.add_selection(4..8)?;
        s.add_selection(8..10)?;
        press(&mut s, VK_DELETE, false)?;
        assert!(s.doc.is_empty());
        assert!(s.extra_ranges().is_empty());
        for _ in 0..3 {
            press(&mut s, VK_Z, true)?;
            assert_eq!(text(&mut s)?, original);
            assert_eq!(s.doc.line_start(1)?, 10);
            press(&mut s, VK_Y, true)?;
            assert!(s.doc.is_empty());
        }
        Ok(())
    }

    #[test]
    fn cursor_limit_and_insert_budget_fail_before_any_mutation() -> Result<()> {
        let (_dir, mut s) = sample(&"a".repeat(256))?;
        for n in 1..256 {
            s.toggle_cursor(n)?;
        }
        assert!(s.toggle_cursor(256).is_err());
        assert_eq!(s.extra_ranges().len(), 255);
        let before = s.doc.revision();
        assert!(s.insert_text(&"x".repeat(65537)).is_err());
        assert_eq!(s.doc.revision(), before);
        s.insert_text("!")?;
        assert_eq!(text(&mut s)?, "!a".repeat(256));
        press(&mut s, VK_Z, true)?;
        assert!(!s.doc.dirty());
        Ok(())
    }

    #[test]
    fn distant_sparse_cursors_do_not_copy_the_intervening_document() -> Result<()> {
        let (dir, _session) = sample("")?;
        let file = dir.path().join("large.ts");
        let mut source = fs::File::create(&file)?;
        use std::io::Write;
        let mut block = String::new();
        for n in 0..18_000 {
            block.push_str(&format!(
                "const value{n} = compute({n}); // sample line {n}\n"
            ))
        }
        for _ in 0..24 {
            source.write_all(block.as_bytes())?;
        }
        drop(source);
        let mut s = Session::new(Document::open(file)?, 1)?;
        let bytes = s.doc.len();
        let index = s.doc.index_bytes();
        assert!(bytes > clipboard::MAX_TEXT_BYTES as u64);
        s.toggle_cursor(bytes)?;
        s.insert_text("🦀")?;
        assert_eq!(s.doc.len(), bytes + 8);
        assert_eq!(s.doc.read_text(bytes + 4, 4)?, "🦀");
        assert!(s.doc.index_bytes() < index + 1024);
        s.doc.undo()?;
        assert_eq!(s.doc.len(), bytes);
        assert!(!s.doc.dirty());
        Ok(())
    }
}
