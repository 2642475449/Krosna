use crate::input::{bytes, utf16};
use gpui::{
    canvas, div, fill, point, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Point, ScrollEvent, ShapedLine, Subscription, UTF16Selection, Window,
};
use krosna_native_editor::Document;
use std::{io, ops::Range, path::Path};

const HEIGHT: f32 = 23.;
const GUTTER: f32 = 64.;

struct Draft {
    doc: Document,
    cursor: u64,
    anchor: u64,
}

impl Draft {
    fn range(&self) -> Range<u64> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    fn move_to(&mut self, at: u64, extend: bool) {
        self.cursor = at;
        if !extend {
            self.anchor = at;
        }
    }

    fn replace(&mut self, value: &str) -> io::Result<()> {
        let target = self.range();
        let start = target.start;
        let mut value = value.replace("\r\n", "\n").replace('\r', "\n");
        if self.doc.crlf {
            value = value.replace('\n', "\r\n");
        }
        self.doc.replace(target, &value)?;
        self.move_to(start + value.len() as u64, false);
        Ok(())
    }

    fn history(&mut self, redo: bool) -> io::Result<()> {
        let at = if redo {
            self.doc.redo()?
        } else {
            self.doc.undo()?
        };
        if let Some(at) = at {
            self.move_to(at, false);
        }
        Ok(())
    }

    fn row(&mut self, n: u64) -> io::Result<(u64, String)> {
        let start = self.doc.line_start(n)?;
        let end = self.doc.line_end(n)?;
        Ok((start, self.doc.read_text(start, (end - start) as usize)?))
    }
}

struct Row {
    start: u64,
    origin: Point<Pixels>,
    line: ShapedLine,
}

pub struct Editor {
    draft: Draft,
    focus: FocusHandle,
    blur: Option<Subscription>,
    top: u64,
    rows: Vec<Row>,
    painted_revision: u64,
    scroll_x: Pixels,
    reveal: bool,
    // 预编辑串只参与当前行的排版。未确认的输入不改变文档、撤销记录或磁盘。
    mark: String,
    mark_cursor: usize,
    error: Option<String>,
}

impl Editor {
    pub fn open(path: &Path, cx: &App) -> Result<Self, String> {
        Ok(Self {
            draft: Draft {
                doc: Document::open(path).map_err(|e| e.to_string())?,
                cursor: 0,
                anchor: 0,
            },
            focus: cx.focus_handle(),
            blur: None,
            top: 0,
            rows: Vec::new(),
            painted_revision: 0,
            scroll_x: px(0.),
            reveal: true,
            mark: String::new(),
            mark_cursor: 0,
            error: None,
        })
    }

    pub fn dirty(&self) -> bool {
        self.draft.doc.dirty()
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let saved = self.draft.doc.save().map_err(|e| e.to_string());
        self.error = saved.as_ref().err().cloned();
        cx.notify();
        saved
    }

    pub fn jump(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_composition(cx);
        let line = (line.saturating_sub(1) as u64).min(self.draft.doc.line_count() - 1);
        match self.draft.doc.line_start(line) {
            Ok(at) => {
                self.top = line.saturating_sub(4);
                self.draft.move_to(at, false);
                self.focus.focus(window, cx);
                self.reveal = true;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub fn cancel_composition(&mut self, cx: &mut Context<Self>) {
        if !self.mark.is_empty() {
            self.rows.clear();
        }
        self.mark.clear();
        self.mark_cursor = 0;
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.mark.is_empty() {
            return;
        }
        let result = self.edit(e, cx);
        match result {
            Ok(false) => return,
            Ok(true) => self.reveal = true,
            Err(e) => self.error = Some(e.to_string()),
        }
        window.prevent_default();
        cx.stop_propagation();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn edit(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> io::Result<bool> {
        let d = &mut self.draft;
        let key = e.keystroke.key.as_str();
        let shift = e.keystroke.modifiers.shift;
        match (e.keystroke.modifiers.control, key) {
            (true, "z" | "y") => d.history(key == "y" || shift)?,
            (true, "a") => {
                d.anchor = 0;
                d.cursor = d.doc.len();
            }
            (true, "c" | "x") if d.cursor != d.anchor => {
                let r = d.range();
                let s = d.doc.read_text(r.start, (r.end - r.start) as usize)?;
                cx.write_to_clipboard(ClipboardItem::new_string(s));
                if key == "x" {
                    d.replace("")?;
                }
            }
            (true, "v") => {
                if let Some(s) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    d.replace(&s)?;
                }
            }
            (false, "enter") => d.replace("\n")?,
            (false, "tab") => d.replace("    ")?,
            (false, "backspace" | "delete") => {
                if d.cursor == d.anchor {
                    d.anchor = if key == "delete" {
                        d.doc.next_char(d.cursor)?
                    } else {
                        d.doc.previous_char(d.cursor)?
                    };
                }
                d.replace("")?;
            }
            (false, "left" | "right" | "up" | "down" | "home" | "end") => {
                let (line, col) = d.doc.position_utf16(d.cursor)?;
                let at = match key {
                    "left" => d.doc.previous_char(d.cursor)?,
                    "right" => d.doc.next_char(d.cursor)?,
                    "up" => d.doc.offset_utf16(line.saturating_sub(1), col)?,
                    "down" => d
                        .doc
                        .offset_utf16((line + 1).min(d.doc.line_count() - 1), col)?,
                    "home" => d.doc.line_start(line)?,
                    _ => d.doc.line_end(line)?,
                };
                d.move_to(at, shift);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        let height = px(HEIGHT);
        let count = ((bounds.size.height / height).floor() as u64).max(1);
        let current = self.draft.doc.line_of(self.draft.cursor)?;
        let total = self.draft.doc.line_count();
        if self.reveal {
            self.top = self
                .top
                .min(current)
                .max((current + 1).saturating_sub(count));
        }
        self.top = self.top.min(total.saturating_sub(count));
        let active = self.focus.is_focused(window);
        let selection = self.draft.range();
        self.rows.clear();
        self.painted_revision = self.draft.doc.revision();
        let shape = |s: String, color: u32| {
            let mut run = window.text_style().to_run(s.len());
            run.font = gpui::font("Consolas");
            run.color = rgb(color).into();
            window
                .text_system()
                .shape_line(s.into(), px(15.), &[run], None)
        };
        let mut numbers = Vec::new();
        for n in self.top..(self.top + count + 1).min(total) {
            let (start, mut text) = self.draft.row(n)?;
            let y = height * (n - self.top) as f32;
            let origin = bounds.origin + point(px(GUTTER), y);
            if n == current && !self.mark.is_empty() {
                text.insert_str((self.draft.cursor - start) as usize, &self.mark);
            }
            let line = shape(text, 0xdce7f2);
            if n == current && self.reveal {
                let x = line.x_for_index((self.draft.cursor - start) as usize + self.mark_cursor);
                let width = (bounds.size.width - px(GUTTER + 12.)).max(px(1.));
                self.scroll_x = self.scroll_x.min(x).max(x - width);
            }
            self.rows.push(Row {
                start,
                origin,
                line,
            });
            numbers.push(shape(
                (n + 1).to_string(),
                if current == n { 0x7ce3cb } else { 0x91a4b8 },
            ));
        }
        self.reveal = false;
        for (index, (row, number)) in self.rows.iter_mut().zip(numbers).enumerate() {
            let y = row.origin.y;
            let here = self.top + index as u64 == current;
            if active && here {
                window.paint_quad(fill(
                    Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, height)),
                    rgb(0x202d3d),
                ));
            }
            let _ = number.paint(
                point(row.origin.x - px(14.) - number.width(), y),
                height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
            row.origin.x -= self.scroll_x;
            let clip = Bounds::new(
                point(bounds.origin.x + px(GUTTER), y),
                size((bounds.size.width - px(GUTTER)).max(px(0.)), height),
            );
            window.with_content_mask(Some(gpui::ContentMask { bounds: clip }), |window| {
                let x = |at: u64| row.line.x_for_index(at.saturating_sub(row.start) as usize);
                if !selection.is_empty()
                    && selection.end > row.start
                    && selection.start <= row.start + row.line.len() as u64
                {
                    let left = x(selection.start);
                    window.paint_quad(fill(
                        Bounds::new(
                            row.origin + point(left, px(0.)),
                            size((x(selection.end) - left).max(px(2.)), height),
                        ),
                        rgb(0x27516e),
                    ));
                }
                if active && here {
                    let at = self.draft.cursor;
                    let caret = x(at + self.mark_cursor as u64);
                    window.paint_quad(fill(
                        Bounds::new(
                            row.origin + point(caret, px(2.)),
                            size(px(1.5), height - px(4.)),
                        ),
                        rgb(0x7ce3cb),
                    ));
                    if !self.mark.is_empty() {
                        window.paint_quad(fill(
                            Bounds::new(
                                row.origin + point(x(at), height - px(2.)),
                                size(x(at + self.mark.len() as u64) - x(at), px(1.)),
                            ),
                            rgb(0x7ce3cb),
                        ));
                    }
                }
                let _ = row
                    .line
                    .paint(row.origin, height, gpui::TextAlign::Left, None, window, cx);
            });
        }
        Ok(())
    }

    fn hit(&self, pos: Point<Pixels>) -> Option<u64> {
        if self.painted_revision != self.draft.doc.revision() {
            return None;
        }
        let row = self.rows.iter().rev().find(|r| r.origin.y <= pos.y)?;
        let index = row.line.closest_index_for_x(pos.x - row.origin.x);
        Some(row.start + row.line.text.floor_char_boundary(index) as u64)
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.cancel_composition(cx)
            }));
        }
        let view = cx.entity();
        let focus = self.focus.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x151b24))
            .text_color(rgb(0xdce7f2))
            .cursor_text()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if this.mark.is_empty() {
                        if let Some(at) = this.hit(e.position) {
                            this.draft.move_to(at, e.modifiers.shift);
                            this.reveal = true;
                            window.notify_text_selection_changed(&this.focus);
                        }
                    }
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(HEIGHT));
                let rows = delta.y / px(HEIGHT);
                if rows != 0. {
                    this.top = this
                        .top
                        .saturating_add_signed((-rows.signum() * rows.abs().ceil()) as i64);
                }
                this.scroll_x = (this.scroll_x - delta.x).max(px(0.));
                cx.notify();
            }))
            .when_some(self.error.clone(), |el, msg| {
                el.child(div().text_color(rgb(0xffb9a7)).child(msg))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, view.clone()),
                            cx,
                        );
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            view.update(cx, |this, cx| {
                                if let Err(e) = this.paint(bounds, window, cx) {
                                    this.error = Some(e.to_string());
                                }
                            });
                        });
                    },
                )
                .w_full()
                .flex_1(),
            )
    }
}

// Windows 输入法只需要活动行上下文。平台范围相对该行，以 UTF-16 计数。
impl Editor {
    fn active_row(&mut self) -> Option<(u64, String)> {
        let line = self.draft.doc.line_of(self.draft.cursor).ok()?;
        let (start, mut text) = self.draft.row(line).ok()?;
        text.insert_str((self.draft.cursor - start) as usize, &self.mark);
        Some((start, text))
    }

    fn select_ime(&mut self, range: Option<Range<usize>>) {
        if let Some(r) = range {
            if let Some((start, text)) = self.active_row() {
                let r = bytes(&text, r);
                let at = self.draft.cursor;
                let len = self.mark.len() as u64;
                let to_disk = |i: usize| {
                    let byte = start + i as u64;
                    if byte <= at {
                        byte
                    } else {
                        byte.saturating_sub(len).max(at)
                    }
                };
                self.draft.anchor = to_disk(r.start);
                self.draft.cursor = to_disk(r.end);
            }
        }
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (_, text) = self.active_row()?;
        let b = bytes(&text, r);
        *adjusted = Some(utf16(&text, b.clone()));
        Some(text[b].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let (start, text) = self.active_row()?;
        let at = (self.draft.cursor - start) as usize + self.mark_cursor;
        Some(UTF16Selection {
            range: utf16(&text, at..at),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if self.mark.is_empty() {
            return None;
        }
        let row = self
            .rows
            .iter()
            .rev()
            .find(|r| r.start <= self.draft.cursor)?;
        let at = (self.draft.cursor - row.start) as usize;
        let start = row.line.text.get(..at)?.encode_utf16().count();
        Some(start..start + self.mark.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.cancel_composition(cx);
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        if text.is_empty() && !self.mark.is_empty() {
            self.cancel_composition(cx);
            return;
        }
        self.select_ime(r);
        self.cancel_composition(cx);
        if let Err(e) = self.draft.replace(text) {
            self.error = Some(e.to_string());
        }
        self.reveal = true;
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        caret: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        self.select_ime(r);
        self.mark = text.replace(['\r', '\n'], " ");
        self.mark_cursor = caret.map_or(self.mark.len(), |r| bytes(&self.mark, r).end);
        self.reveal = true;
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let row = self
            .rows
            .iter()
            .rev()
            .find(|r| r.start <= self.draft.cursor)?;
        let range = bytes(&row.line.text, r);
        let x = row.line.x_for_index(range.start);
        Some(Bounds::new(
            row.origin + point(x, px(0.)),
            size(
                (row.line.x_for_index(range.end) - x).max(px(1.)),
                px(HEIGHT),
            ),
        ))
    }
    fn character_index_for_point(
        &mut self,
        pos: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.hit(pos)?;
        let (start, line) = self.active_row()?;
        Some(
            line.get(..at.checked_sub(start)? as usize)?
                .encode_utf16()
                .count(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn multiline_edits_restore_crlf_and_history() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.txt");
        let old = "标题🙂\r\nbody\nend";
        fs::write(&path, old)?;
        let mut draft = Draft {
            doc: Document::open(&path)?,
            cursor: 0,
            anchor: 0,
        };
        let at = draft.doc.line_start(1)?;
        draft.move_to(at, false);
        draft.move_to(at + 4, true);
        draft.replace("替换\n第二行")?;
        assert!(draft.doc.dirty());
        assert_eq!(draft.row(2)?.1, "第二行");
        draft.history(false)?;
        assert!(!draft.doc.dirty());
        assert_eq!(draft.doc.read_text(0, 128)?, old);
        draft.history(true)?;
        draft.doc.save()?;
        assert_eq!(fs::read_to_string(path)?, "标题🙂\r\n替换\r\n第二行\nend");
        Ok(())
    }

    #[test]
    fn external_edit_keeps_both_versions() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample.txt");
        fs::write(&path, "file")?;
        let mut draft = Draft {
            doc: Document::open(&path)?,
            cursor: 0,
            anchor: 0,
        };
        draft.replace("local ")?;
        fs::write(&path, "external")?;
        assert!(draft.doc.save().is_err());
        assert!(draft.doc.dirty());
        assert_eq!(draft.row(0)?.1, "local file");
        assert_eq!(fs::read_to_string(path)?, "external");
        Ok(())
    }
}
