use gpui::{
    canvas, div, fill, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Point, ShapedLine, Subscription, UTF16Selection, Window,
};
use std::{cell::Cell, ops::Range, rc::Rc};

// 文本模型使用 UTF-8 字节，只有平台输入接口使用 UTF-16。畸形的半个代理对不能切开字符。
pub(crate) fn bytes(text: &str, range: Range<usize>) -> Range<usize> {
    let mut units = 0;
    let mut start = None;
    for (at, ch) in text.char_indices() {
        if units >= range.end {
            if range.is_empty() {
                return at..at;
            }
            return start.unwrap_or(at)..at;
        }
        units += ch.len_utf16();
        if units > range.start {
            start.get_or_insert(at);
        }
    }
    if range.is_empty() {
        return text.len()..text.len();
    }
    start.unwrap_or(text.len())..text.len()
}

pub(crate) fn utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    start..start + text[range].encode_utf16().count()
}

#[derive(Default)]
struct Buffer {
    value: String,
    selection: Range<usize>,
    mark: Option<Range<usize>>,
    original: Option<(String, Range<usize>)>,
}

impl Buffer {
    fn cancel(&mut self) {
        if let Some((value, selection)) = self.original.take() {
            self.value = value;
            self.selection = selection;
        }
        self.mark = None;
    }
    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        composing: bool,
        caret: Option<Range<usize>>,
    ) {
        if text.is_empty() && (composing || self.mark.is_some()) {
            self.cancel();
            return;
        }
        let text = text.replace(['\r', '\n'], " ");
        let target = range
            .map(|r| bytes(&self.value, r))
            .or_else(|| self.mark.clone())
            .unwrap_or_else(|| self.selection.clone());
        let start = target.start;
        if composing && self.original.is_none() {
            self.original = Some((self.value.clone(), self.selection.clone()));
        }
        self.value.replace_range(target, &text);
        let end = start + text.len();
        self.selection = end..end;
        self.mark = composing.then_some(start..end);
        if !composing {
            self.original = None;
        } else if let Some(r) = caret {
            let r = bytes(&text, r);
            self.selection = start + r.start..start + r.end;
        }
    }
}

use super::style::Theme;
pub struct Input {
    pub placeholder: String,
    pub theme: Theme,
    buffer: Buffer,
    focus: FocusHandle,
    line: ShapedLine,
    origin: Rc<Cell<Point<Pixels>>>,
    blur: Option<Subscription>,
}

impl Input {
    pub fn new(theme: Theme, initial: &str, cx: &mut Context<Self>) -> Self {
        let mut buffer = Buffer::default();
        buffer.replace(None, initial, false, None);
        Self {
            theme,
            placeholder: String::new(),
            buffer,
            focus: cx.focus_handle(),
            line: ShapedLine::default(),
            origin: Default::default(),
            blur: None,
        }
    }

    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer = Buffer::default();
        self.buffer.replace(None, text, false, None);
        cx.notify();
    }
    pub fn composing(&self) -> bool {
        self.buffer.mark.is_some()
    }
    pub fn text(&self) -> String {
        self.buffer
            .original
            .as_ref()
            .map_or(&self.buffer.value, |(s, _)| s)
            .clone()
    }

    pub fn cancel_composition(&mut self, cx: &mut Context<Self>) {
        self.buffer.cancel();
        cx.notify();
    }

    fn hit(&self, pos: Point<Pixels>) -> usize {
        let x = self.line.closest_index_for_x(pos.x - self.origin.get().x);
        self.buffer.value.floor_char_boundary(x)
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.buffer.mark.is_some() {
            return;
        }
        let selected = self.buffer.selection.clone();
        let s = &self.buffer.value;
        let prev = s.floor_char_boundary(selected.start.saturating_sub(1));
        let next = s.ceil_char_boundary(selected.end + 1);
        match (
            event.keystroke.modifiers.control,
            event.keystroke.key.as_str(),
        ) {
            (true, "a") => self.buffer.selection = 0..s.len(),
            (true, "c" | "x") if !selected.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(s[selected].to_owned()));
                if event.keystroke.key == "x" {
                    self.buffer.replace(None, "", false, None);
                }
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.buffer.replace(None, &text, false, None);
                }
            }
            (false, key @ ("backspace" | "delete")) => {
                if selected.is_empty() {
                    self.buffer.selection = if key == "backspace" {
                        prev..selected.end
                    } else {
                        selected.start..next
                    };
                }
                self.buffer.replace(None, "", false, None);
            }
            (false, key @ ("left" | "right" | "home" | "end")) => {
                let at = match key {
                    "home" => 0,
                    "end" => s.len(),
                    "left" => {
                        if selected.is_empty() {
                            prev
                        } else {
                            selected.start
                        }
                    }
                    _ => {
                        if selected.is_empty() {
                            next
                        } else {
                            selected.end
                        }
                    }
                };
                self.buffer.selection = at..at;
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}

impl Focusable for Input {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Input {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = &self.buffer.value;
        let r = bytes(s, r);
        *adjusted = Some(utf16(s, r.clone()));
        Some(s[r].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: utf16(&self.buffer.value, self.buffer.selection.clone()),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.buffer
            .mark
            .clone()
            .map(|r| utf16(&self.buffer.value, r))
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
        if self.focus.is_focused(window) {
            self.buffer.replace(r, text, false, None);
            cx.notify();
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        caret: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) {
            self.buffer.replace(r, text, true, caret);
            cx.notify();
        }
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let b = bytes(&self.buffer.value, r);
        let x = self.line.x_for_index(b.start);
        let width = (self.line.x_for_index(b.end) - x).max(px(1.));
        Some(Bounds::new(
            self.origin.get() + point(x, px(0.)),
            size(width, bounds.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        pos: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.buffer.value[..self.hit(pos)].encode_utf16().count())
    }
}

impl Render for Input {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.cancel_composition(cx)
            }));
        }
        let focus = self.focus.clone();
        let active = focus.is_focused(window);
        let view = cx.entity();
        let pos = self.origin.clone();
        let accent = self.theme.accent;
        let selection_bg = self.theme.border;
        let mut run = window.text_style().to_run(self.buffer.value.len());
        run.color = self.theme.text.into();
        self.line = window.text_system().shape_line(
            self.buffer.value.clone().into(),
            px(14.),
            &[run],
            None,
        );
        let line = if self.buffer.value.is_empty() && !self.placeholder.is_empty() {
            let mut hint = window.text_style().to_run(self.placeholder.len());
            hint.color = self.theme.muted.into();
            window
                .text_system()
                .shape_line(self.placeholder.clone().into(), px(14.), &[hint], None)
        } else {
            self.line.clone()
        };
        let range = self.buffer.selection.clone();
        let mark = self.buffer.mark.clone();
        div()
            .w_full()
            .h(px(36.))
            .px_3()
            .py_1()
            .cursor_text()
            .rounded_md()
            .border_1()
            .border_color(if active { accent } else { self.theme.border })
            .bg(self.theme.panel)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if this.buffer.mark.is_none() {
                        let at = this.hit(event.position);
                        this.buffer.selection = at..at;
                        window.notify_text_selection_changed(&this.focus);
                    }
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        let x = line.x_for_index(range.end);
                        let offset = (x - bounds.size.width + px(2.)).max(px(0.));
                        let origin = bounds.origin - point(offset, px(0.));
                        pos.set(origin);
                        let height = bounds.size.height;
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            if active {
                                let left = line.x_for_index(range.start);
                                let color = if range.is_empty() {
                                    accent
                                } else {
                                    selection_bg
                                };
                                window.paint_quad(fill(
                                    Bounds::new(
                                        origin + point(left, px(0.)),
                                        size((x - left).max(px(1.5)), height),
                                    ),
                                    color,
                                ));
                                if let Some(mark) = mark {
                                    let left = line.x_for_index(mark.start);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            origin + point(left, height - px(2.)),
                                            size(line.x_for_index(mark.end) - left, px(1.)),
                                        ),
                                        accent,
                                    ));
                                }
                            }
                            let _ =
                                line.paint(origin, height, gpui::TextAlign::Left, None, window, cx);
                        });
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_ranges_respect_surrogates_and_clip_out_of_bounds() {
        let text = "中🙂Q";
        assert_eq!(bytes(text, 1..3), 3..7);
        assert_eq!(utf16(text, 3..7), 1..3);
        assert_eq!(bytes(text, 2..3), 3..7);
        assert_eq!(bytes(text, 2..2), 7..7);
        assert_eq!(bytes(text, 4..99), 8..8);
    }

    #[test]
    fn cancel_restores_selection_and_commit_replaces_mark_once() {
        let mut b = Buffer::default();
        b.replace(None, "A🙂B", false, None);
        b.replace(Some(1..3), "ni", true, Some(1..1));
        assert_eq!(b.selection, 2..2);
        b.replace(None, "nihao", true, None);
        assert_eq!(b.value, "AnihaoB");
        b.cancel();
        assert_eq!(b.value, "A🙂B");
        b.replace(Some(1..3), "ni", true, None);
        b.replace(None, "你", false, None);
        b.cancel();
        assert_eq!(b.value, "A你B");
        assert!(b.mark.is_none());
    }
}
