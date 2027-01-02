use super::{clipboard, Result};
use crate::Document;
use std::ops::Range;
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};
mod editing;
mod multicursor;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Prompt {
    Find,
    Go,
    FindToReplace,
    Replace,
}

struct Search {
    remaining: Range<u64>,
    wrap: Option<Range<u64>>,
    reverse: bool,
    revision: u64,
    add_selection: bool,
}

pub(super) struct Session {
    pub syntax: std::sync::Weak<super::syntax::document::Parsed>,
    pub locale: super::locale::Locale,
    pub doc: Document,
    pub diff: Option<super::DiffSide>,
    pub anchor: u64,
    pub head: u64,
    pub prompt: Option<Prompt>,
    pub message: String,
    pub input: String,
    pub input_selected: bool,
    needle: String,
    search: Option<Search>,
    desired_column: Option<u64>,
    high: Option<u16>,
    editing: editing::Editing,
    extra: Vec<Range<u64>>,
    extra_revision: u64,
}

impl Session {
    pub fn new(mut doc: Document, line: u64) -> Result<Self> {
        let head = doc.line_start(line.saturating_sub(1).min(doc.line_count() - 1))?;
        let editing = editing::Editing::detect(&mut doc)?;
        Ok(Self {
            syntax: Default::default(),
            diff: None,
            extra: Vec::new(),
            extra_revision: doc.revision(),
            editing,
            locale: Default::default(),
            doc,
            anchor: head,
            head,
            prompt: None,
            message: String::new(),
            input: String::new(),
            input_selected: false,
            needle: String::new(),
            search: None,
            desired_column: None,
            high: None,
        })
    }

    pub fn parsed(&self) -> Option<std::sync::Arc<super::syntax::document::Parsed>> {
        self.syntax
            .upgrade()
            .filter(|p| p.version == self.doc.syntax.version)
    }
    pub fn range(&self) -> Range<u64> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }

    pub fn select(&mut self, at: u64, extend: bool) {
        self.clear_extra_ranges();
        self.cancel_search();
        self.head = at;
        if !extend {
            self.anchor = at;
        }
        self.desired_column = None;
    }

    fn replace(&mut self, text: &str) -> Result<()> {
        self.replace_range(self.range(), text)
    }

    fn replace_range(&mut self, range: Range<u64>, text: &str) -> Result<()> {
        let after = range.start + text.len() as u64;
        self.editing.validate(self.doc.revision());
        self.doc.replace(range.clone(), text)?;
        self.editing
            .changed(range, text.len() as u64, self.doc.revision());
        self.select(after, false);
        Ok(())
    }

    pub(super) fn move_lines(&mut self, delta: i64, extend: bool) -> Result<()> {
        let (row, col) = self.doc.position_utf16(self.head)?;
        let target = row
            .saturating_add_signed(delta)
            .min(self.doc.line_count() - 1);
        let col = self.desired_column.unwrap_or(col);
        let at = self.doc.offset_utf16(target, col)?;
        self.select(at, extend);
        self.desired_column = Some(col);
        Ok(())
    }

    pub fn select_word(&mut self, at: u64) -> Result<()> {
        let mut start = at.saturating_sub(4096);
        while !self.doc.is_boundary(start)? {
            start += 1;
        }
        let s = self.doc.read_text(start, 8192)?;
        let i = (at - start) as usize;
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let before = s[..i].trim_end_matches(word).len();
        let after = s.len() - s[i..].trim_start_matches(word).len();
        self.select(start + before as u64, false);
        self.select(start + after as u64, true);
        Ok(())
    }

    pub fn save(&mut self) -> Result<()> {
        self.doc.save()?;
        self.message = self.locale.text("Saved").into();
        Ok(())
    }

    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    pub fn cancel_search(&mut self) {
        if self.search.take().is_some() {
            self.message.clear();
        }
    }

    fn find(&mut self, reverse: bool) -> Result<()> {
        self.clear_extra_ranges();
        self.begin_search(reverse, false)
    }
    fn begin_search(&mut self, reverse: bool, add_selection: bool) -> Result<()> {
        if self.needle.is_empty() {
            return Ok(());
        }
        let overlap = self.needle.len() as u64 - 1;
        let (remaining, wrap) = if reverse {
            (
                0..self.range().start,
                self.range().start.saturating_sub(overlap)..self.doc.len(),
            )
        } else {
            (
                self.range().end..self.doc.len(),
                0..(self.range().end + overlap).min(self.doc.len()),
            )
        };
        self.search = Some(Search {
            remaining,
            wrap: Some(wrap),
            reverse,
            revision: self.doc.revision(),
            add_selection,
        });
        self.poll_search()
    }

    // Return control to the message pump after a short slice, even on a miss.
    // The overlap catches matches crossing block boundaries in either direction.
    pub fn poll_search(&mut self) -> Result<()> {
        let Some(mut job) = self.search.take() else {
            return Ok(());
        };
        if job.revision != self.doc.revision() {
            self.message.clear();
            return Ok(());
        }
        let start = Instant::now();
        const BLOCK: u64 = 256 * 1024;
        let mut blocks = 0;
        let overlap = self.needle.len() as u64 - 1;
        loop {
            if job.remaining.is_empty() {
                if let Some(tail) = job.wrap.take() {
                    job.remaining = tail;
                    continue;
                }
                self.message = self.locale.text("No match").into();
                return Ok(());
            }
            let Range { start: lo, end: hi } = job.remaining;
            let (offset, end) = if job.reverse {
                job.remaining.end = hi.saturating_sub(BLOCK);
                (hi.saturating_sub(BLOCK + overlap).max(lo), hi)
            } else {
                job.remaining.start = lo + BLOCK;
                (lo, (lo + BLOCK + overlap).min(hi))
            };
            let bytes = self.doc.read(offset, (end - offset) as usize)?;
            let found = if job.add_selection {
                memchr::memmem::find_iter(&bytes, self.needle.as_bytes()).find(|i| {
                    let at = offset + *i as u64;
                    !self.intersects_selection(&(at..at + self.needle.len() as u64))
                })
            } else if job.reverse {
                memchr::memmem::rfind(&bytes, self.needle.as_bytes())
            } else {
                memchr::memmem::find(&bytes, self.needle.as_bytes())
            };
            if let Some(i) = found {
                let at = offset + i as u64;
                if job.add_selection {
                    self.add_selection(at..at + self.needle.len() as u64)?;
                } else {
                    self.select(at, false);
                    self.select(at + self.needle.len() as u64, true);
                }
                self.message = if job.wrap.is_none() {
                    if job.reverse {
                        self.locale.text("Wrapped to end")
                    } else {
                        self.locale.text("Wrapped to start")
                    }
                } else {
                    ""
                }
                .into();
                return Ok(());
            }
            blocks += 1;
            if start.elapsed() >= Duration::from_millis(3) || blocks == 8 {
                self.message = self.locale.text("Searching…   Esc · Cancel").into();
                self.search = Some(job);
                return Ok(());
            }
        }
    }

    fn submit(&mut self, prompt: Prompt) -> Result<()> {
        match prompt {
            Prompt::Go => {
                let line = self.input.parse::<u64>().unwrap_or(0);
                if line == 0 || line > self.doc.line_count() {
                    return Err(self.locale.text("Line outside document").into());
                }
                let row = if let Some(diff) = self.diff.as_ref().filter(|d| d.bands.is_empty()) {
                    diff.rows
                        .iter()
                        .position(|r| r.number == line)
                        .ok_or(self.locale.text("Line outside document"))?
                        as u64
                } else {
                    line - 1
                };
                let at = self.doc.line_start(row)?;
                self.select(at, false);
                self.prompt = None;
            }
            Prompt::Find | Prompt::FindToReplace => {
                if !self.input.is_empty() {
                    self.needle.clone_from(&self.input);
                }
                if self.needle.is_empty() {
                    return Err(self.locale.text("Type a search string").into());
                }
                let range = self.range();
                let replacing_selection = prompt == Prompt::FindToReplace
                    && range.end - range.start == self.needle.len() as u64
                    && self.doc.read(range.start, self.needle.len())? == self.needle.as_bytes();
                if !replacing_selection {
                    self.find(false)?;
                }
                if prompt == Prompt::FindToReplace {
                    self.input.clear();
                    self.input_selected = false;
                    self.prompt = Some(Prompt::Replace);
                } else {
                    self.prompt = None;
                }
            }
            Prompt::Replace => {
                let range = self.range();
                if range.end - range.start == self.needle.len() as u64
                    && self.doc.read(range.start, self.needle.len())? == self.needle.as_bytes()
                {
                    self.replace(&self.input.clone())?;
                }
                self.find(false)?;
            }
        }
        Ok(())
    }

    pub fn insert_char(&mut self, unit: u16) -> Result<()> {
        let c = match unit {
            0xd800..=0xdbff => {
                self.high = Some(unit);
                return Ok(());
            }
            0xdc00..=0xdfff => {
                let Some(high) = self.high.take() else {
                    return Ok(());
                };
                char::decode_utf16([high, unit]).next().unwrap()?
            }
            _ => {
                self.high = None;
                char::from_u32(unit as u32).unwrap()
            }
        };
        if c.is_control() {
            return Ok(());
        }
        self.validate_cursors();
        if self.prompt.is_none() && self.extra.is_empty() && self.type_delimiter(c)? {
            self.message.clear();
            return Ok(());
        }
        self.insert_text(c.encode_utf8(&mut [0; 4]))
    }

    pub fn insert_text(&mut self, text: &str) -> Result<()> {
        self.validate_cursors();
        self.high = None;
        self.message.clear();
        if self.prompt.is_some() {
            if self.input_selected {
                self.input.clear();
                self.input_selected = false;
            }
            if self.input.len() + text.len() > 65536 {
                return Err(self.locale.text("Search input exceeds 64 KiB").into());
            }
            self.input.push_str(text);
        } else if !self.extra.is_empty() {
            self.replace_cursors(text, false, None)?;
        } else {
            self.replace(text)?;
        }
        Ok(())
    }

    pub fn key(
        &mut self,
        hwnd: HWND,
        key: VIRTUAL_KEY,
        ctrl: bool,
        shift: bool,
        rows: u64,
    ) -> Result<bool> {
        if self.searching() {
            if self.prompt == Some(Prompt::Replace) && key == VK_RETURN {
                return Ok(true);
            }
            if matches!(key, VK_SHIFT | VK_CONTROL | VK_MENU) {
                return Ok(false);
            }
            if self.prompt != Some(Prompt::Replace) || key == VK_ESCAPE {
                self.cancel_search();
            }
        }
        self.message.clear();
        if let Some(prompt) = self.prompt {
            match (ctrl, key) {
                (_, VK_ESCAPE) => self.prompt = None,
                (_, VK_BACK) => {
                    if self.input_selected {
                        self.input.clear();
                        self.input_selected = false;
                    } else {
                        self.input.pop();
                    }
                }
                (_, VK_RETURN) => self.submit(prompt)?,
                (true, VK_V) => {
                    let text = clipboard::get(hwnd)?;
                    self.insert_text(&text)?;
                }
                (true, VK_A) => self.input_selected = true,
                (true, VK_C) if self.input_selected => clipboard::put(hwnd, &self.input)?,
                _ => return Ok(false),
            }
            return Ok(true);
        }
        self.validate_cursors();
        if ctrl && key == VK_D {
            self.select_next()?;
            return Ok(true);
        }
        if !self.extra.is_empty() && self.multi_key(hwnd, key, ctrl, shift)? {
            return Ok(true);
        }
        let range = self.range();
        match (ctrl, key) {
            (true, VK_S) => self.save()?,
            (true, VK_A) => {
                self.select(0, false);
                self.select(self.doc.len(), true);
            }
            (true, VK_Z | VK_Y) => {
                let at = if shift || key == VK_Y {
                    self.doc.redo()?
                } else {
                    self.doc.undo()?
                };
                if let Some(i) = at {
                    self.editing.clear_pairs();
                    self.select(i, false);
                }
            }
            (true, VK_C | VK_X) => {
                let n = (range.end - range.start) as usize;
                if n == 0 {
                    return Ok(false);
                }
                if n > clipboard::MAX_TEXT_BYTES {
                    return Err(self
                        .locale
                        .text("Selection exceeds 16 MiB clipboard limit")
                        .into());
                }
                let text = self.doc.read_text(range.start, n)?;
                clipboard::put(hwnd, &text)?;
                if key == VK_X {
                    self.replace("")?;
                }
            }
            (true, VK_V) => {
                let mut text = clipboard::get(hwnd)?.replace("\r\n", "\n");
                if self.doc.crlf {
                    text = text.replace('\n', "\r\n");
                }
                self.replace(&text)?;
            }
            (true, VK_F | VK_G | VK_H) => {
                self.input.clear();
                if key != VK_G {
                    let len = range.end - range.start;
                    if len > 0 && len <= 65536 {
                        self.input = self.doc.read_text(range.start, len as usize)?;
                    } else {
                        self.input.clone_from(&self.needle);
                    }
                }
                self.input_selected = !self.input.is_empty();
                self.prompt = Some(match key {
                    VK_G => Prompt::Go,
                    VK_H => Prompt::FindToReplace,
                    _ => Prompt::Find,
                });
            }
            (_, VK_F3) => self.find(shift)?,
            (_, VK_HOME | VK_END) => {
                let at = if ctrl {
                    if key == VK_HOME {
                        0
                    } else {
                        self.doc.len()
                    }
                } else {
                    let row = self.doc.line_of(self.head)?;
                    if key == VK_HOME {
                        self.smart_home(row)?
                    } else {
                        self.doc.line_end(row)?
                    }
                };
                self.select(at, shift);
            }
            (_, VK_LEFT | VK_RIGHT) => {
                let at = match (key == VK_LEFT, shift || range.is_empty()) {
                    (true, false) => range.start,
                    (false, false) => range.end,
                    (true, true) => self.doc.previous_char(self.head)?,
                    (false, true) => self.doc.next_char(self.head)?,
                };
                self.select(at, shift);
            }
            (_, VK_UP) => self.move_lines(-1, shift)?,
            (_, VK_DOWN) => self.move_lines(1, shift)?,
            (_, VK_PRIOR) => self.move_lines(-(rows as i64), shift)?,
            (_, VK_NEXT) => self.move_lines(rows as i64, shift)?,
            (false, VK_RETURN) => self.newline()?,
            (false, VK_TAB) => self.indent(shift)?,
            (false, VK_DELETE | VK_BACK) => {
                if key == VK_BACK && range.is_empty() && self.remove_empty_pair()? {
                    return Ok(true);
                }
                if range.is_empty() {
                    self.anchor = if key == VK_BACK {
                        self.doc.previous_char(self.head)?
                    } else {
                        self.doc.next_char(self.head)?
                    };
                }
                self.replace("")?;
            }
            (_, VK_ESCAPE) => self.select(self.head, false),
            _ => return Ok(false),
        }
        Ok(true)
    }
}
