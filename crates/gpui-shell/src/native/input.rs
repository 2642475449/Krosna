use gpui::{
    canvas, div, fill, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context,
    ElementInputHandler, EntityInputHandler, FocusHandle, Focusable, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Point, ScrollDelta, ScrollEvent, ShapedLine, Subscription,
    UTF16Selection, Window, WrappedLine,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

const LINE_HEIGHT: f32 = 22.;
const PADDING_Y: f32 = 4.;
const SCROLLBAR_WIDTH: f32 = 3.;
const WRAP_RIGHT_GUTTER: f32 = 6.;

fn clamp_rows(content_rows: usize, auto_rows: (usize, usize)) -> usize {
    let min = auto_rows.0.max(1);
    let max = auto_rows.1.max(min);
    content_rows.clamp(min, max)
}

fn vertical_chrome(borderless: bool) -> f32 {
    PADDING_Y * 2. + if borderless { 0. } else { 2. }
}

fn multiline_height(visible_rows: usize, borderless: bool) -> f32 {
    visible_rows as f32 * LINE_HEIGHT + vertical_chrome(borderless)
}

fn rows_that_fit(canvas_height: f32) -> usize {
    // 预留 0.5px 误差，避免分数缩放下整行高度被 floor 少算一行。
    ((canvas_height + 0.5) / LINE_HEIGHT).floor().max(1.) as usize
}

fn scroll_step(delta: ScrollDelta) -> isize {
    match delta {
        ScrollDelta::Lines(p) => {
            if p.y.abs() < f32::EPSILON {
                0
            } else if p.y > 0. {
                -(p.y.ceil() as isize)
            } else {
                (-p.y).ceil() as isize
            }
        }
        ScrollDelta::Pixels(p) => {
            let rows = -f32::from(p.y) / LINE_HEIGHT;
            if rows.abs() < f32::EPSILON {
                0
            } else if rows > 0. {
                rows.ceil() as isize
            } else {
                -((-rows).ceil() as isize)
            }
        }
    }
}

fn scroll_thumb(
    total_rows: usize,
    visible_rows: usize,
    scroll_top: usize,
    track_height: f32,
) -> Option<(f32, f32)> {
    if total_rows <= visible_rows || visible_rows == 0 || track_height <= 0. {
        return None;
    }
    let ratio = visible_rows as f32 / total_rows as f32;
    let thumb_h = (track_height * ratio).max(16.).min(track_height);
    let max_scroll = (total_rows - visible_rows) as f32;
    let progress = (scroll_top.min(total_rows - visible_rows) as f32 / max_scroll).clamp(0., 1.);
    let thumb_y = (track_height - thumb_h) * progress;
    Some((thumb_y, thumb_h))
}

fn shape_wrapped_layout(
    value: &str,
    font_size: Pixels,
    monospace: bool,
    text_style: &gpui::TextStyle,
    text_color: gpui::Rgba,
    wrap_width: Option<Pixels>,
    window: &Window,
) -> WrappedLayout {
    let mut layout = WrappedLayout::default();
    let mut para_start = 0;
    for text in value.split('\n') {
        let mut run = text_style.to_run(text.len());
        if monospace {
            run.font.family = CODE.into();
        }
        run.color = text_color.into();
        // 逐段调用 shape_text，避免多段文本在 GPUI 0.3 中段偏移计算偏差。
        let shaped = window
            .text_system()
            .shape_text(
                text.to_owned().into(),
                font_size,
                &[run],
                wrap_width,
                None,
            )
            .ok()
            .and_then(|mut lines| lines.drain(..).next())
            .unwrap_or_default();
        layout.push_paragraph(para_start, text.len(), shaped);
        para_start += text.len() + 1;
    }
    layout
}

struct VisualRow {
    start: usize,
    end: usize,
    para_ix: usize,
}

struct WrappedPara {
    start: usize,
    first_row: usize,
    row_count: usize,
    line: WrappedLine,
}

#[derive(Default)]
struct WrappedLayout {
    paras: Vec<WrappedPara>,
    rows: Vec<VisualRow>,
    visible_rows: usize,
}

impl WrappedLayout {
    fn push_paragraph(&mut self, para_start: usize, text_len: usize, line: WrappedLine) {
        let para_ix = self.paras.len();
        let first_row = self.rows.len();
        let mut local_start = 0;
        for boundary in line.wrap_boundaries() {
            let run = &line.unwrapped_layout.runs[boundary.run_ix];
            let local_end = run.glyphs[boundary.glyph_ix].index.min(text_len);
            self.rows.push(VisualRow {
                start: para_start + local_start,
                end: para_start + local_end,
                para_ix,
            });
            local_start = local_end;
        }
        let row_count = line.wrap_boundaries().len() + 1;
        self.rows.push(VisualRow {
            start: para_start + local_start,
            end: para_start + text_len,
            para_ix,
        });
        self.paras.push(WrappedPara {
            start: para_start,
            first_row,
            row_count,
            line,
        });
    }

    fn row_for_index(&self, offset: usize) -> usize {
        self.rows
            .partition_point(|row| row.start <= offset)
            .saturating_sub(1)
    }

    fn x_for_index(&self, row: &VisualRow, offset: usize) -> Pixels {
        let para = &self.paras[row.para_ix];
        let layout = &para.line.unwrapped_layout;
        let local_row_start = row.start - para.start;
        let local_idx = offset.saturating_sub(para.start).min(para.line.len());
        layout.x_for_index(local_idx) - layout.x_for_index(local_row_start)
    }

    fn hit_in_row(&self, row_ix: usize, rel_x: Pixels) -> usize {
        let row = &self.rows[row_ix];
        let para = &self.paras[row.para_ix];
        let layout = &para.line.unwrapped_layout;
        let start_x = layout.x_for_index(row.start - para.start);
        let end_x = layout.x_for_index(row.end - para.start);
        let target_x = rel_x + start_x;
        if target_x <= start_x {
            row.start
        } else if target_x >= end_x {
            row.end
        } else {
            (para.start + layout.closest_index_for_x(target_x)).min(row.end)
        }
    }
}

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
    revision: u64,
    multiline: bool,
    max_len: Option<usize>,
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
        let text = if self.multiline {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\r', '\n'], " ")
        };
        let target = range
            .map(|r| bytes(&self.value, r))
            .or_else(|| self.mark.clone())
            .unwrap_or_else(|| self.selection.clone());
        let text = if !composing {
            if let Some(limit) = self.max_len {
                let kept = self.value[..target.start].chars().count()
                    + self.value[target.end..].chars().count();
                let avail = limit.saturating_sub(kept);
                text.chars().take(avail).collect::<String>()
            } else {
                text
            }
        } else {
            text
        };
        let start = target.start;
        if composing && self.original.is_none() {
            self.original = Some((self.value.clone(), self.selection.clone()));
        }
        if !composing {
            self.revision = self.revision.wrapping_add(1);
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

use super::style::{Theme, CODE};
pub struct Input {
    pub secret: bool,
    pub search_icon: bool,
    pub borderless: bool,
    pub pad_x: Option<f32>,
    pub monospace: bool,
    pub font_size: f32,
    pub height: Option<f32>,
    pub auto_rows: Option<(usize, usize)>,
    pub trailing_pad: f32,
    pub placeholder: String,
    pub invalid: bool,
    pub theme: Theme,
    buffer: Buffer,
    focus: FocusHandle,
    wrapped: Rc<RefCell<WrappedLayout>>,
    wrap_width: Rc<Cell<Option<Pixels>>>,
    line: ShapedLine,
    origin: Rc<Cell<Point<Pixels>>>,
    scroll_top: Rc<Cell<usize>>,
    follow_caret: Rc<Cell<bool>>,
    blur: Option<Subscription>,
}

impl Input {
    pub fn new(theme: Theme, initial: &str, cx: &mut Context<Self>) -> Self {
        let mut buffer = Buffer::default();
        buffer.replace(None, initial, false, None);
        Self {
            theme,
            secret: false,
            search_icon: false,
            borderless: false,
            pad_x: None,
            monospace: false,
            font_size: 14.,
            height: None,
            auto_rows: None,
            trailing_pad: 0.,
            placeholder: String::new(),
            invalid: false,
            buffer,
            focus: cx.focus_handle(),
            wrapped: Default::default(),
            wrap_width: Default::default(),
            line: ShapedLine::default(),
            origin: Default::default(),
            scroll_top: Default::default(),
            follow_caret: Rc::new(Cell::new(true)),
            blur: None,
        }
    }

    pub fn multiline(theme: Theme, text: &str, cx: &mut Context<Self>) -> Self {
        let mut v = Self::new(theme, "", cx);
        v.buffer.multiline = true;
        v.set(text, cx);
        v
    }
    #[allow(dead_code)]
    pub fn set_max_len(&mut self, limit: Option<usize>) {
        self.buffer.max_len = limit;
    }
    fn reset_buffer(&mut self, text: &str) {
        self.buffer = Buffer {
            revision: self.buffer.revision,
            multiline: self.buffer.multiline,
            max_len: self.buffer.max_len,
            ..Default::default()
        };
        self.buffer.replace(None, text, false, None);
        self.scroll_top.set(0);
    }
    pub fn set(&mut self, text: &str, cx: &mut Context<Self>) {
        self.reset_buffer(text);
        self.follow_caret.set(true);
        cx.notify();
    }
    pub fn set_at_top(&mut self, text: &str, cx: &mut Context<Self>) {
        self.reset_buffer(text);
        self.buffer.selection = 0..0;
        self.follow_caret.set(false);
        cx.notify();
    }
    pub(super) fn select_prefix(&mut self, end: usize) {
        self.buffer.selection = 0..self.buffer.value.floor_char_boundary(end);
    }
    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        self.buffer.selection = 0..self.buffer.value.len();
        cx.notify();
    }
    pub(crate) fn revision(&self) -> u64 {
        self.buffer.revision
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
        if self.buffer.multiline {
            let layout = self.wrapped.borrow();
            if !layout.rows.is_empty() {
                let rel = pos - self.origin.get();
                let visual_row =
                    self.scroll_top.get() + (f32::from(rel.y) / LINE_HEIGHT).floor().max(0.) as usize;
                let row_ix = visual_row.min(layout.rows.len() - 1);
                return self
                    .buffer
                    .value
                    .floor_char_boundary(layout.hit_in_row(row_ix, rel.x).min(self.buffer.value.len()));
            }
        }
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
            (false, "enter") if !self.buffer.multiline => {
                cx.emit(InputCommit);
                return;
            }
            (false, "enter") if self.buffer.multiline => {
                self.buffer.replace(None, "\n", false, None)
            }
            (false, key @ ("up" | "down")) if self.buffer.multiline => {
                let layout = self.wrapped.borrow();
                if layout.rows.is_empty() {
                    return;
                }
                let i = layout.row_for_index(selected.end);
                let x = layout.x_for_index(&layout.rows[i], selected.end);
                let target_ix = if key == "up" {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(layout.rows.len() - 1)
                };
                let at = self
                    .buffer
                    .value
                    .floor_char_boundary(layout.hit_in_row(target_ix, x).min(s.len()));
                drop(layout);
                self.buffer.selection = at..at;
            }
            (true, "a") => self.buffer.selection = 0..s.len(),
            (true, "c" | "x") if self.secret => return,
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
        self.follow_caret.set(true);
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
            self.follow_caret.set(true);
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
            self.follow_caret.set(true);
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
        if self.buffer.multiline {
            let layout = self.wrapped.borrow();
            if !layout.rows.is_empty() {
                let row_ix = layout.row_for_index(b.start);
                let x = layout.x_for_index(&layout.rows[row_ix], b.start);
                let y = px((row_ix as isize - self.scroll_top.get() as isize) as f32 * LINE_HEIGHT);
                return Some(Bounds::new(
                    self.origin.get() + point(x, y),
                    size(px(1.), px(LINE_HEIGHT)),
                ));
            }
        }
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

pub(crate) struct InputCommit;
impl gpui::EventEmitter<InputCommit> for Input {}

impl Render for Input {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&self.focus, window, |this, _, cx| {
                this.cancel_composition(cx);
                cx.emit(InputCommit);
            }));
        }
        let focus = self.focus.clone();
        let active = focus.is_focused(window);
        let view = cx.entity();
        let pos = self.origin.clone();
        let accent = self.theme.accent;
        let selection_bg = self.theme.border;
        let multiline = self.buffer.multiline;
        let font_size = px(self.font_size);
        let monospace = self.monospace;
        let text_style = window.text_style();
        let text_color = self.theme.text;
        let muted_color = self.theme.muted;
        let make_run = |len: usize, color: gpui::Rgba| {
            let mut run = text_style.to_run(len);
            if monospace {
                run.font.family = CODE.into();
            }
            run.color = color.into();
            run
        };
        let value = if multiline {
            Some(self.buffer.value.clone())
        } else {
            let run = make_run(self.buffer.value.len(), text_color);
            self.line = window.text_system().shape_line(
                if self.secret {
                    "*".repeat(self.buffer.value.len()).into()
                } else {
                    self.buffer.value.replace('\n', " ").into()
                },
                font_size,
                &[run],
                None,
            );
            None
        };
        let placeholder = if self.buffer.value.is_empty() && !self.placeholder.is_empty() {
            Some(self.placeholder.clone())
        } else {
            None
        };
        let hint_line = if !multiline {
            placeholder.as_ref().map(|p| {
                let hint = make_run(p.len(), muted_color);
                window
                    .text_system()
                    .shape_line(p.clone().into(), font_size, &[hint], None)
            })
        } else {
            None
        };
        let line = hint_line.unwrap_or_else(|| self.line.clone());
        let range = self.buffer.selection.clone();
        let mark = self.buffer.mark.clone();
        let borderless = self.borderless;
        let auto_rows = if multiline { self.auto_rows } else { None };
        let cached_wrap_width = self.wrap_width.get();
        let precomputed_layout = if multiline && auto_rows.is_some() {
            value.as_deref().map(|v| {
                shape_wrapped_layout(
                    v,
                    font_size,
                    monospace,
                    &text_style,
                    text_color,
                    cached_wrap_width,
                    window,
                )
            })
        } else {
            None
        };
        let rendered_rows = auto_rows.map(|bounds| {
            let content_rows = precomputed_layout
                .as_ref()
                .map_or(1, |layout| layout.rows.len());
            clamp_rows(content_rows, bounds)
        });
        let box_h = if let Some(rows) = rendered_rows {
            multiline_height(rows, borderless)
        } else {
            self.height.unwrap_or(if multiline {
                122.
            } else if self.search_icon {
                30.
            } else {
                36.
            })
        };
        let wrapped = self.wrapped.clone();
        let wrap_width_cell = self.wrap_width.clone();
        let scroll_top = self.scroll_top.clone();
        let follow_caret = self.follow_caret.clone();
        let scrollbar_color = gpui::Rgba {
            a: 0.35,
            ..muted_color
        };
        let view_for_resize = view.clone();
        div()
            .w_full()
            .flex_none()
            .h(px(box_h))
            .cursor_text()
            .when(!borderless, |d| {
                d.pl_3()
                    .pr(px(12. + self.trailing_pad))
                    .py(px(PADDING_Y))
                    .rounded_md()
                    .border_1()
                    .border_color(if self.invalid {
                        self.theme.danger
                    } else if active {
                        accent
                    } else {
                        self.theme.border
                    })
                    .bg(self.theme.panel)
            })
            .when(borderless, |d| {
                if let Some(pad) = self.pad_x {
                    d.px(px(pad)).py(px(PADDING_Y))
                } else {
                    d.px_1().py(px(PADDING_Y))
                }
            })
            .when(self.search_icon, |d| {
                d.flex()
                    .items_center()
                    .px_2()
                    .gap_1()
                    .child(crate::shell::symbol("search", 15.))
            })
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .when(multiline, |d| {
                d.on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                    let step = scroll_step(event.delta);
                    if step == 0 {
                        return;
                    }
                    let layout = this.wrapped.borrow();
                    let visible_rows = layout.visible_rows.max(1);
                    let max_scroll = layout.rows.len().saturating_sub(visible_rows);
                    let current = this.scroll_top.get();
                    let next = (current as isize + step).clamp(0, max_scroll as isize) as usize;
                    this.scroll_top.set(next);
                    this.follow_caret.set(false);
                    cx.stop_propagation();
                    cx.notify();
                }))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    if this.buffer.mark.is_none() {
                        let at = this.hit(event.position);
                        this.buffer.selection = at..at;
                        this.follow_caret.set(true);
                        window.notify_text_selection_changed(&this.focus);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx);
                        if let Some(value) = &value {
                            // 依据当前画布实际宽度实时软换行，并预留光标与滚动条宽度。
                            let wrap_width = if bounds.size.width > px(WRAP_RIGHT_GUTTER + 2.) {
                                Some(bounds.size.width - px(WRAP_RIGHT_GUTTER))
                            } else {
                                None
                            };
                            let width_changed = match (cached_wrap_width, wrap_width) {
                                (Some(prev), Some(curr)) => (f32::from(prev - curr)).abs() > 0.5,
                                (None, None) => false,
                                _ => true,
                            };
                            if width_changed {
                                wrap_width_cell.set(wrap_width);
                            }
                            let rows_fit = rows_that_fit(f32::from(bounds.size.height));
                            let mut layout = match (width_changed, precomputed_layout) {
                                (false, Some(layout)) => layout,
                                _ => shape_wrapped_layout(
                                    value,
                                    font_size,
                                    monospace,
                                    &text_style,
                                    text_color,
                                    wrap_width,
                                    window,
                                ),
                            };
                            layout.visible_rows = rows_fit;
                            if let (Some(row_bounds), Some(prev_rows)) = (auto_rows, rendered_rows)
                            {
                                let next_rows = clamp_rows(layout.rows.len(), row_bounds);
                                if width_changed && next_rows != prev_rows {
                                    window.on_next_frame(move |_, cx| {
                                        let _ = view_for_resize.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            }
                            let caret_row = layout.row_for_index(range.end);
                            let mut top = scroll_top.get();
                            if follow_caret.get() {
                                if caret_row < top {
                                    top = caret_row;
                                } else if caret_row >= top + rows_fit {
                                    top = caret_row + 1 - rows_fit;
                                }
                            }
                            top = top.min(layout.rows.len().saturating_sub(rows_fit));
                            scroll_top.set(top);
                            pos.set(bounds.origin);
                            let hint_wrapped = placeholder.as_ref().and_then(|p| {
                                let mut run = text_style.to_run(p.len());
                                if monospace {
                                    run.font.family = CODE.into();
                                }
                                run.color = muted_color.into();
                                window
                                    .text_system()
                                    .shape_text(
                                        p.clone().into(),
                                        font_size,
                                        &[run],
                                        wrap_width,
                                        None,
                                    )
                                    .ok()
                                    .and_then(|mut lines| lines.drain(..).next())
                            });
                            let row_end = (top + rows_fit).min(layout.rows.len());
                            window.with_content_mask(
                                Some(gpui::ContentMask { bounds }),
                                |window| {
                                    if let Some(hint) = &hint_wrapped {
                                        let _ = hint.paint(
                                            bounds.origin,
                                            px(LINE_HEIGHT),
                                            gpui::TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    }
                                    if active {
                                        if range.is_empty() {
                                            if caret_row >= top && caret_row < row_end {
                                                let x = layout
                                                    .x_for_index(&layout.rows[caret_row], range.end);
                                                let y = px((caret_row - top) as f32 * LINE_HEIGHT);
                                                window.paint_quad(fill(
                                                    Bounds::new(
                                                        bounds.origin + point(x, y),
                                                        size(px(1.5), px(LINE_HEIGHT)),
                                                    ),
                                                    accent,
                                                ));
                                            }
                                        } else {
                                            for row_ix in top..row_end {
                                                let row = &layout.rows[row_ix];
                                                if range.start < row.end && range.end > row.start {
                                                    let x1 = layout.x_for_index(
                                                        row,
                                                        range.start.max(row.start),
                                                    );
                                                    let x2 = layout.x_for_index(
                                                        row,
                                                        range.end.min(row.end),
                                                    );
                                                    let y = px((row_ix - top) as f32 * LINE_HEIGHT);
                                                    window.paint_quad(fill(
                                                        Bounds::new(
                                                            bounds.origin + point(x1, y),
                                                            size(
                                                                (x2 - x1).max(px(1.5)),
                                                                px(LINE_HEIGHT),
                                                            ),
                                                        ),
                                                        selection_bg,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    for para in &layout.paras {
                                        let para_end = para.first_row + para.row_count;
                                        if para_end <= top {
                                            continue;
                                        }
                                        if para.first_row >= row_end {
                                            break;
                                        }
                                        let at = bounds.origin
                                            + point(
                                                px(0.),
                                                px((para.first_row as isize - top as isize) as f32
                                                    * LINE_HEIGHT),
                                            );
                                        let _ = para.line.paint(
                                            at,
                                            px(LINE_HEIGHT),
                                            gpui::TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                    }
                                    if let Some((thumb_y, thumb_h)) = scroll_thumb(
                                        layout.rows.len(),
                                        rows_fit,
                                        top,
                                        f32::from(bounds.size.height),
                                    ) {
                                        window.paint_quad(
                                            fill(
                                                Bounds::new(
                                                    point(
                                                        bounds.right() - px(SCROLLBAR_WIDTH),
                                                        bounds.origin.y + px(thumb_y),
                                                    ),
                                                    size(px(SCROLLBAR_WIDTH), px(thumb_h)),
                                                ),
                                                scrollbar_color,
                                            )
                                            .corner_radii(px(SCROLLBAR_WIDTH * 0.5)),
                                        );
                                    }
                                },
                            );
                            *wrapped.borrow_mut() = layout;
                            return;
                        }
                        let x = line.x_for_index(range.end);
                        let offset = (x - bounds.size.width + px(2.)).max(px(0.));
                        let origin = bounds.origin - point(offset, px(0.));
                        pos.set(origin);
                        let height = bounds.size.height;
                        let caret_h = px((f32::from(font_size) * 1.35).ceil().min(f32::from(height)));
                        let caret_y = ((height - caret_h) * 0.5).max(px(0.));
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
                                        origin + point(left, caret_y),
                                        size((x - left).max(px(1.5)), caret_h),
                                    ),
                                    color,
                                ));
                                if let Some(mark) = mark {
                                    let left = line.x_for_index(mark.start);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            origin + point(left, caret_y + caret_h - px(1.)),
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
    fn editing_back_to_the_same_draft_advances_revision() {
        let mut buffer = Buffer::default();
        let initial = buffer.revision;
        buffer.replace(None, "x", false, None);
        buffer.replace(Some(0..1), "", false, None);
        assert!(buffer.value.is_empty());
        assert_ne!(initial, buffer.revision);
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

    #[test]
    fn max_len_clamps_unicode_chars_without_breaking_boundaries() {
        let mut b = Buffer {
            max_len: Some(4),
            ..Default::default()
        };
        b.replace(None, "中文🙂测试", false, None);
        assert_eq!(b.value, "中文🙂测");
        b.replace(Some(1..3), "XYZ", false, None);
        assert_eq!(b.value, "中XY测");
    }

    #[test]
    fn wrapped_row_lookup_places_boundary_offsets_on_next_visual_row() {
        let layout = WrappedLayout {
            rows: vec![
                VisualRow {
                    start: 0,
                    end: 6,
                    para_ix: 0,
                },
                VisualRow {
                    start: 6,
                    end: 12,
                    para_ix: 0,
                },
                VisualRow {
                    start: 13,
                    end: 13,
                    para_ix: 1,
                },
            ],
            ..Default::default()
        };
        assert_eq!(layout.row_for_index(0), 0);
        assert_eq!(layout.row_for_index(5), 0);
        assert_eq!(layout.row_for_index(6), 1);
        assert_eq!(layout.row_for_index(12), 1);
        assert_eq!(layout.row_for_index(13), 2);
    }

    #[test]
    fn auto_rows_clamps_and_matches_rows_that_fit_with_chrome() {
        assert_eq!(clamp_rows(0, (2, 8)), 2);
        assert_eq!(clamp_rows(1, (2, 8)), 2);
        assert_eq!(clamp_rows(5, (2, 8)), 5);
        assert_eq!(clamp_rows(12, (2, 8)), 8);
        assert_eq!(clamp_rows(0, (0, 0)), 1);

        for borderless in [true, false] {
            for rows in 2..=8 {
                let h = multiline_height(rows, borderless);
                let canvas_h = h - vertical_chrome(borderless);
                assert_eq!(rows_that_fit(canvas_h), rows);
                assert_eq!(rows_that_fit(canvas_h - 0.2), rows);
            }
        }
    }

    #[test]
    fn scroll_step_scales_with_delta_direction_and_magnitude() {
        assert_eq!(scroll_step(ScrollDelta::Lines(point(0., 0.))), 0);
        assert_eq!(scroll_step(ScrollDelta::Lines(point(0., -1.))), 1);
        assert_eq!(scroll_step(ScrollDelta::Lines(point(0., -3.))), 3);
        assert_eq!(scroll_step(ScrollDelta::Lines(point(0., 2.))), -2);
        assert_eq!(scroll_step(ScrollDelta::Pixels(point(px(0.), px(-6.)))), 1);
        assert_eq!(scroll_step(ScrollDelta::Pixels(point(px(0.), px(-50.)))), 3);
        assert_eq!(scroll_step(ScrollDelta::Pixels(point(px(0.), px(44.)))), -2);
    }

    #[test]
    fn scroll_thumb_tracks_overflow_and_bounds() {
        assert_eq!(scroll_thumb(8, 8, 0, 176.), None);
        assert_eq!(scroll_thumb(5, 8, 0, 176.), None);
        let (y0, h0) = scroll_thumb(16, 8, 0, 176.).expect("overflow thumb");
        assert!((y0 - 0.).abs() < 0.01);
        assert!((h0 - 88.).abs() < 0.01);
        let (y_mid, _) = scroll_thumb(16, 8, 4, 176.).expect("overflow thumb");
        assert!((y_mid - 44.).abs() < 0.01);
        let (y_end, _) = scroll_thumb(16, 8, 8, 176.).expect("overflow thumb");
        assert!((y_end - 88.).abs() < 0.01);
        let (_, tiny_h) = scroll_thumb(500, 8, 0, 176.).expect("min thumb");
        assert!((tiny_h - 16.).abs() < 0.01);
    }
}
