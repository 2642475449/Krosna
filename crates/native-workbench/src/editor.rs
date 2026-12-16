use eframe::egui::{self, Event, ImeEvent, Key, Modifiers, TextBuffer, TextEdit};
use krosna_native_editor::Document;
use std::{
    io::{self, Write},
    ops::Range,
    path::Path,
};

const PAGE: usize = 32 * 1024;

// egui 按字符移动，Document 按 UTF-8 字节定位。保留原始 CRLF 和混合换行。
struct Page {
    start: u64,
    line: u64,
    raw: String,
    text: String,
    crlf: bool,
    readonly: bool,
}

impl Page {
    fn load(doc: &mut Document, start: u64, limit: usize) -> io::Result<Self> {
        let mut raw = doc.read_text(start, limit)?;
        if start + (raw.len() as u64) < doc.len() {
            if let Some(end) = raw.rfind('\n') {
                raw.truncate(end + 1);
            } else if raw.ends_with('\r') {
                raw.pop();
            }
        }
        Ok(Self {
            start,
            line: doc.line_of(start)? + 1,
            text: raw.replace("\r\n", "\n"),
            raw,
            crlf: doc.crlf,
            readonly: doc.read_only,
        })
    }

    fn end(&self) -> u64 {
        self.start + self.raw.len() as u64
    }

    fn raw_offset(&self, index: usize) -> usize {
        self.raw
            .char_indices()
            .filter(|(i, c)| *c != '\n' || *i == 0 || self.raw.as_bytes()[*i - 1] != b'\r')
            .nth(index)
            .map_or(self.raw.len(), |(i, _)| i)
    }

    // 只把变动区交给 Piece Tree，选区替换在同一帧内形成一条撤销记录。
    fn apply(&self, doc: &mut Document, old: &str) -> io::Result<()> {
        if old == self.raw {
            return Ok(());
        }
        let prefix = old
            .chars()
            .zip(self.raw.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        let suffix = old[prefix..]
            .chars()
            .rev()
            .zip(self.raw[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        doc.replace(
            self.start + prefix as u64..self.start + (old.len() - suffix) as u64,
            &self.raw[prefix..self.raw.len() - suffix],
        )
    }
}

impl TextBuffer for Page {
    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
    fn as_str(&self) -> &str {
        &self.text
    }
    fn is_mutable(&self) -> bool {
        !self.readonly
    }
    fn insert_text(&mut self, text: &str, at: usize) -> usize {
        if self.readonly {
            return 0;
        }
        let normalized = text.replace("\r\n", "\n");
        let offset = self.raw_offset(at);
        if self.crlf {
            self.raw
                .insert_str(offset, &normalized.replace('\n', "\r\n"));
        } else {
            self.raw.insert_str(offset, &normalized);
        }
        self.text.insert_text(&normalized, at)
    }
    fn delete_char_range(&mut self, range: Range<usize>) {
        if self.readonly {
            return;
        }
        let raw = self.raw_offset(range.start)..self.raw_offset(range.end);
        self.raw.replace_range(raw, "");
        self.text.delete_char_range(range);
    }
}

pub struct Editor {
    doc: Document,
    page: Page,
    cursor: Option<usize>,
    error: Option<String>,
    disk: Option<Document>,
    preedit: String,
    bom: bool,
    copy: Option<String>,
}

impl Editor {
    pub fn open(path: &Path) -> Result<Self, String> {
        let mut doc = Document::open(path).map_err(|e| e.to_string())?;
        let page = Page::load(&mut doc, 0, PAGE).map_err(|e| e.to_string())?;
        let bom = std::fs::metadata(doc.path())
            .map_err(|e| e.to_string())?
            .len()
            == doc.len() + 3;
        Ok(Self {
            doc,
            page,
            cursor: Some(0),
            error: None,
            disk: None,
            preedit: String::new(),
            bom,
            copy: None,
        })
    }

    pub fn path(&self) -> &Path {
        self.doc.path()
    }
    pub fn dirty(&self) -> bool {
        self.doc.dirty()
    }

    pub fn save(&mut self) -> Result<(), String> {
        match self.doc.save() {
            Ok(()) => {
                self.disk = None;
                self.error = None;
                Ok(())
            }
            Err(e) => {
                self.disk = Document::open(self.path()).ok();
                self.error = Some(e.to_string());
                Err(e.to_string())
            }
        }
    }

    // 只能写入新文件。即使在选择目标路径后有其他进程创建文件，也不会覆盖。
    fn export(&mut self, path: &Path) -> io::Result<()> {
        let mut out =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        if self.bom {
            out.write_all(b"\xef\xbb\xbf")?;
        }
        let mut offset = 0;
        while offset < self.doc.len() {
            let part = self.doc.read(offset, 1024 * 1024)?;
            out.write_all(&part)?;
            offset += part.len() as u64;
        }
        out.as_file().sync_all()?;
        out.persist_noclobber(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn jump(&mut self, line: usize) {
        let line = (line.saturating_sub(1) as u64).min(self.doc.line_count() - 1);
        if let Err(e) = self.doc.line_start(line).and_then(|at| self.show_at(at)) {
            self.error = Some(e.to_string());
        }
    }

    fn show_at(&mut self, at: u64) -> io::Result<()> {
        let line = self.doc.line_of(at)?;
        let start = self.doc.line_start(line.saturating_sub(4))?;
        let start = if at - start < PAGE as u64 / 2 {
            start
        } else {
            at
        };
        let mut page = Page::load(&mut self.doc, start, PAGE)?;
        if page.end() < at {
            page = Page::load(&mut self.doc, at, PAGE)?;
        }
        self.cursor = Some(
            page.raw[..(at - page.start) as usize]
                .replace("\r\n", "\n")
                .chars()
                .count(),
        );
        self.page = page;
        Ok(())
    }

    fn history(&mut self, redo: bool) -> io::Result<()> {
        let at = if redo {
            self.doc.redo()?
        } else {
            self.doc.undo()?
        };
        if let Some(at) = at {
            self.show_at(at)?;
        }
        Ok(())
    }

    fn navigate(&mut self, back: bool) -> io::Result<()> {
        let mut start = self.page.end();
        let mut limit = PAGE;
        if back {
            start = self.page.start.saturating_sub(PAGE as u64);
            while !self.doc.is_boundary(start)? {
                start += 1;
            }
            if start > 0 && self.doc.read(start - 1, 2)? == b"\r\n" {
                start += 1;
            }
            limit = (self.page.start - start) as usize;
        }
        self.page = Page::load(&mut self.doc, start, limit)?;
        self.cursor = Some(0);
        Ok(())
    }

    fn input(&mut self, ui: &egui::Ui) {
        let (redo, undo) = ui.input_mut(|i| {
            // 候选串只作提示，不将组合中的临时文本写入撤销记录或磁盘。
            i.events.retain_mut(|event| match event {
                Event::Ime(ImeEvent::Preedit(s)) => {
                    self.preedit.clone_from(s);
                    false
                }
                Event::Ime(ImeEvent::Commit(s)) if !s.is_empty() => {
                    self.preedit.clear();
                    let committed = std::mem::take(s);
                    *event = Event::Text(committed);
                    true
                }
                Event::Ime(_) => {
                    self.preedit.clear();
                    false
                }
                _ => true,
            });
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y);
            (redo, i.consume_key(Modifiers::COMMAND, Key::Z))
        });
        if redo || undo {
            if let Err(e) = self.history(redo) {
                self.error = Some(e.to_string());
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, active: bool, zh: bool) -> bool {
        let tr = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        let area = ui.available_rect_before_wrap();
        let clicked = ui.rect_contains_pointer(area) && ui.input(|i| i.pointer.primary_pressed());
        let id = ui.make_persistent_id(("editor", self.path()));
        let active = active && ui.input(|i| i.focused);
        if active {
            self.input(ui);
        } else {
            self.preedit.clear();
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        ui.horizontal_wrapped(|ui| {
            if self.page.start > 0 || self.page.end() < self.doc.len() {
                for (back, enabled, title) in [
                    (true, self.page.start > 0, tr("上一页", "Previous")),
                    (
                        false,
                        self.page.end() < self.doc.len(),
                        tr("下一页", "Next"),
                    ),
                ] {
                    if ui.add_enabled(enabled, egui::Button::new(title)).clicked() {
                        if let Err(e) = self.navigate(back) {
                            self.error = Some(e.to_string());
                        }
                    }
                }
                ui.small(format!(
                    "{} {} / {}",
                    tr("起始行", "First line"),
                    self.page.line,
                    self.doc.line_count()
                ));
            }
            if self.doc.read_only {
                ui.label(tr("只读", "Read only"));
            }
            if !self.preedit.is_empty() {
                ui.label(&self.preedit);
            }
            if let Some(err) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
            if self.dirty() && ui.small_button(tr("另存副本", "Save a copy")).clicked() {
                if let Some(path) = rfd::FileDialog::new().save_file() {
                    match self.export(&path) {
                        Ok(()) => self.copy = Some(path.display().to_string()),
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            }
            if let Some(copy) = &self.copy {
                ui.label(format!("{} {copy}", tr("副本", "Copy")));
            }
        });
        if let Some(disk) = &mut self.disk {
            ui.label(tr("磁盘版本（只读）", "Disk version (read-only)"));
            let at = disk.line_start(self.page.line - 1);
            let preview = at.and_then(|at| disk.read_text(at, PAGE));
            egui::ScrollArea::vertical()
                .id_salt("disk")
                .max_height(ui.available_height() * 0.35)
                .show(ui, |ui| {
                    ui.monospace(
                        preview
                            .unwrap_or_else(|e| e.to_string())
                            .replace("\r\n", "\n"),
                    );
                });
            ui.separator();
            ui.label(tr("本地修改仍保留", "Local edits retained"));
        }
        let reset = self.cursor.take();
        if let Some(index) = reset {
            let mut state = egui::text_edit::TextEditState::default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(index),
                )));
            state.store(ui.ctx(), id);
        }
        if active {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("draft")
            .auto_shrink([false, false]);
        if reset.is_some() {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            let old = self.page.raw.clone();
            let gutter = self.doc.line_count().to_string().len().max(3) as i8 * 8 + 12;
            let out = TextEdit::multiline(&mut self.page)
                .id(id)
                .code_editor()
                .interactive(active)
                .cursor_at_end(false)
                .frame(false)
                .margin(egui::Margin {
                    left: gutter,
                    ..Default::default()
                })
                .desired_width(f32::INFINITY)
                .desired_rows(1)
                .show(ui);
            let mut line = self.page.line;
            let mut start = true;
            let clip = ui.clip_rect();
            for row in &out.galley.rows {
                let pos = out.galley_pos + row.pos.to_vec2() - egui::vec2(12., 0.);
                if pos.y > clip.bottom() {
                    break;
                }
                if start && pos.y + row.size.y >= clip.top() {
                    ui.painter().text(
                        pos,
                        egui::Align2::RIGHT_TOP,
                        line.to_string(),
                        egui::TextStyle::Monospace.resolve(ui.style()),
                        ui.visuals().weak_text_color(),
                    );
                }
                start = row.ends_with_newline;
                if start {
                    line += 1;
                }
            }
            if out.response.changed() {
                self.copy = None;
                if let Err(e) = self.page.apply(&mut self.doc, &old) {
                    self.page.text = old.replace("\r\n", "\n");
                    self.page.raw = old;
                    self.error = Some(e.to_string());
                }
            }
            if reset.is_some() {
                if let Some(cursor) = out.cursor_range {
                    let rect = out
                        .galley
                        .pos_from_cursor(cursor.primary)
                        .translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
            }
        });
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    // 本机热文件缓存，计时到 egui 完成布局与事件处理，不计入 GPU 提交或显示器呈现。
    #[test]
    #[ignore = "five warm-cache rounds, including 100 MiB writes"]
    fn measure_editor() -> Result<(), Box<dyn std::error::Error>> {
        use std::{io::Read, time::Instant};
        let dir = tempdir()?;
        let path = dir.path().join("sample.txt");
        let mut block = "let name = \"中文🙂\";\r\n".repeat(50_000).into_bytes();
        block.truncate(1_048_000);
        while std::str::from_utf8(&block).is_err() {
            block.pop();
        }
        block.resize(1_048_576, b'x');
        let mut csv = String::from(
            "mib,round,open_ms,first_layout_from_open_ms,edited_from_open_ms,save_ms,byte_match\n",
        );
        for size in [1, 10, 100] {
            for round in 1..=5 {
                let mut file = fs::File::create(&path)?;
                for _ in 0..size {
                    file.write_all(&block)?;
                }
                file.sync_all()?;
                drop(file);
                let ctx = egui::Context::default();
                let start = Instant::now();
                let mut editor = Editor::open(&path)?;
                let opened = start.elapsed().as_secs_f64() * 1000.;
                frame(&mut editor, &ctx, true, Vec::new());
                let layout = start.elapsed().as_secs_f64() * 1000.;
                frame(&mut editor, &ctx, true, vec![Event::Text("A".into())]);
                let edited = start.elapsed().as_secs_f64() * 1000.;
                assert!(editor.dirty());
                let start = Instant::now();
                editor.save()?;
                let saved = start.elapsed().as_secs_f64() * 1000.;
                let mut file = fs::File::open(&path)?;
                assert_eq!(file.metadata()?.len(), size * 1_048_576 + 1);
                let mut head = [0];
                file.read_exact(&mut head)?;
                assert_eq!(head[0], b'A');
                let mut buf = vec![0u8; block.len()];
                for _ in 0..size {
                    file.read_exact(&mut buf)?;
                    assert!(buf == block);
                }
                csv.push_str(&format!(
                    "{size},{round},{opened:.3},{layout:.3},{edited:.3},{saved:.3},true\n"
                ));
            }
        }
        println!("{csv}");
        if let Some(out) = std::env::var_os("KROSNA_EDITOR_CSV") {
            fs::File::create_new(out)?.write_all(csv.as_bytes())?;
        }
        Ok(())
    }

    #[test]
    fn preserves_mixed_eol_bom_and_supplementary_characters() -> Result<(), String> {
        let dir = tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("sample.txt");
        let source = "\u{feff}中文🙂\r\n第二行\n末行";
        fs::write(&path, source).map_err(|e| e.to_string())?;
        let mut editor = Editor::open(&path)?;
        let old = editor.page.raw.clone();
        editor.page.delete_char_range(2..4);
        editor.page.insert_text("测试\n", 2);
        editor
            .page
            .apply(&mut editor.doc, &old)
            .map_err(|e| e.to_string())?;
        assert!(editor.dirty());
        editor.history(false).map_err(|e| e.to_string())?;
        assert!(!editor.dirty());
        assert_eq!(editor.page.raw, old);
        editor.history(true).map_err(|e| e.to_string())?;
        editor.save()?;
        assert_eq!(
            fs::read_to_string(&path).map_err(|e| e.to_string())?,
            "\u{feff}中文测试\r\n第二行\n末行"
        );
        Ok(())
    }

    #[test]
    fn concurrent_edits_never_replace_external_text() -> Result<(), String> {
        let dir = tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("sample.txt");
        fs::write(&path, "first").map_err(|e| e.to_string())?;
        let mut a = Editor::open(&path)?;
        let mut b = Editor::open(&path)?;
        for (editor, value) in [(&mut a, "A"), (&mut b, "B")] {
            editor.page.insert_text(value, 0);
            editor
                .page
                .apply(&mut editor.doc, "first")
                .map_err(|e| e.to_string())?;
        }
        a.save()?;
        assert!(b.save().is_err());
        assert!(b.dirty() && b.disk.is_some());
        frame(&mut b, &egui::Context::default(), true, Vec::new());
        assert_eq!(b.page.text, "Bfirst");
        assert!(b.export(&path).is_err());
        let copy = dir.path().join("copy.txt");
        b.export(&copy).map_err(|e| e.to_string())?;
        assert_eq!(
            fs::read_to_string(copy).map_err(|e| e.to_string())?,
            "Bfirst"
        );
        assert_eq!(
            fs::read_to_string(path).map_err(|e| e.to_string())?,
            "Afirst"
        );
        Ok(())
    }

    fn frame(editor: &mut Editor, ctx: &egui::Context, active: bool, events: Vec<Event>) {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                editor.ui(ui, active, true);
            });
        });
    }

    #[test]
    fn ime_preedit_and_inactive_input_never_reach_document() -> Result<(), String> {
        let dir = tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("empty.txt");
        fs::write(&path, "").map_err(|e| e.to_string())?;
        let mut editor = Editor::open(&path)?;
        let ctx = egui::Context::default();
        frame(
            &mut editor,
            &ctx,
            true,
            vec![Event::Ime(ImeEvent::Preedit("zhong".into()))],
        );
        assert!(!editor.dirty());
        frame(
            &mut editor,
            &ctx,
            false,
            vec![
                Event::Ime(ImeEvent::Commit("中".into())),
                Event::Text("x".into()),
            ],
        );
        assert!(!editor.dirty());
        frame(
            &mut editor,
            &ctx,
            true,
            vec![Event::Ime(ImeEvent::Commit("文".into()))],
        );
        assert_eq!(editor.page.text, "文");
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND | Modifiers::CTRL,
        };
        frame(&mut editor, &ctx, true, vec![key(Key::Z)]);
        assert!(!editor.dirty());
        frame(&mut editor, &ctx, true, vec![key(Key::Y)]);
        assert_eq!(editor.page.text, "文");
        editor.save()?;
        assert_eq!(fs::read_to_string(path).map_err(|e| e.to_string())?, "文");
        Ok(())
    }

    #[test]
    fn paged_edit_preserves_bytes_and_jumps_to_line() -> Result<(), String> {
        let dir = tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("sample.txt");
        let source = "示例🙂\r\n".repeat(12_000);
        fs::write(&path, &source).map_err(|e| e.to_string())?;
        let mut editor = Editor::open(&path)?;
        let first = editor.page.end();
        editor.navigate(false).map_err(|e| e.to_string())?;
        assert_eq!(editor.page.start, first);
        editor.navigate(true).map_err(|e| e.to_string())?;
        assert_eq!(editor.page.start, 0);
        editor.jump(11_999);
        assert_eq!(editor.cursor, Some(16));
        let old = editor.page.raw.clone();
        editor.page.insert_text("X", 16);
        editor
            .page
            .apply(&mut editor.doc, &old)
            .map_err(|e| e.to_string())?;
        editor.save()?;
        let mut expected = source;
        expected.insert(11_998 * "示例🙂\r\n".len(), 'X');
        assert_eq!(
            fs::read_to_string(&path).map_err(|e| e.to_string())?,
            expected
        );
        Ok(())
    }
}
