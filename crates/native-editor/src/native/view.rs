mod blame;
mod comparison;
mod diff_actions;
mod folding;
mod font;
mod highlighting;
mod popup;
mod scope;
mod selection;
mod sticky;
mod typography;
use super::{
    session::{Prompt, Session},
    NativeConfig, Result,
};
use std::collections::BTreeMap;
use typography::Typography;
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::GetClientRect},
    },
};

const FG: usize = 8;
const MUTED: usize = 9;
const SELECT: usize = 10;
const ACCENT: usize = 11;
const ACTIVE: usize = super::EDITOR_COLOR_COUNT;
const FOOTER: usize = ACTIVE + 1;
const GUIDE: usize = ACTIVE + 2;
const RULE: usize = ACTIVE + 3;
const THUMB: usize = ACTIVE + 4;
const MATCH: usize = ACTIVE + 5;
const INACTIVE: usize = ACTIVE + 6;
const FIELD: usize = ACTIVE + 7;
const SCOPE: usize = ACTIVE + 8;
const SPACE_DOT: usize = ACTIVE + 9;
const HIGHLIGHT: usize = ACTIVE + 10;
const TOP: f32 = 10.0;
const BAR: f32 = 44.0;
fn tints(config: &NativeConfig) -> [D2D1_COLOR_F; 11] {
    let tint = |index: usize, a: f32| D2D1_COLOR_F {
        a,
        ..color(config.colors[index])
    };
    // Opaque blends let connected corners overlap without darker seams.
    let mix = |a: usize, b: usize, weight: f32| {
        let a = color(config.colors[a]);
        let b = color(config.colors[b]);
        D2D1_COLOR_F {
            r: a.r + weight * (b.r - a.r),
            g: a.g + weight * (b.g - a.g),
            b: a.b + weight * (b.b - a.b),
            a: 1.,
        }
    };
    [
        tint(ACCENT, if config.dark { 0.087 } else { 0.051 }),
        tint(FG, 0.024),
        tint(FG, 0.115),
        tint(FG, 0.10),
        tint(FG, 0.27),
        tint(ACCENT, 0.16),
        mix(7, SELECT, 0.60),
        tint(7, 1.),
        tint(ACCENT, if config.dark { 0.52 } else { 0.43 }),
        tint(FG, if config.dark { 0.44 } else { 0.32 }),
        mix(SELECT, ACCENT, if config.dark { 0.08 } else { 0.055 }),
    ]
}

// Only shape the portion around the current horizontal viewport.
// Column numbers are UTF-16 units for DirectWrite, file ranges remain byte offsets.
const MAX_LINE_BYTES: usize = 16384;

fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.,
        g: ((rgb >> 8) & 255) as f32 / 255.,
        b: (rgb & 255) as f32 / 255.,
        a: 1.,
    }
}
fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

struct Line {
    origin: u64,
    indent: Option<usize>,
    opener: bool,
    number: IDWriteTextLayout,
    number_width: f32,
    guides: Vec<f32>,
    colors: Vec<(u32, u32, usize)>,
    start: u64,
    next_start: Option<u64>,
    revision: u64,
    text: String,
    layout: IDWriteTextLayout,
}

impl Line {
    // Use the shaped glyph cells so tabs, fallback fonts and bidi runs before a
    // space don't shift the markers. Selection bounds are DirectWrite units.
    fn selected_spaces(
        &self,
        start: u32,
        len: u32,
        width: f32,
        mut dot: impl FnMut(f32),
    ) -> Result<()> {
        let ascii = self.text.is_ascii();
        for (i, unit) in self
            .text
            .encode_utf16()
            .enumerate()
            .skip(start as usize)
            .take(len as usize)
        {
            if unit != 0x20 {
                continue;
            }
            let mut cell = DWRITE_HIT_TEST_METRICS::default();
            unsafe {
                self.layout
                    .HitTestTextPosition(i as u32, false, &mut 0., &mut 0., &mut cell)?;
            }
            let center = cell.left + cell.width * 0.5;
            if center < width {
                dot(center);
            } else if ascii {
                break;
            }
        }
        Ok(())
    }

    fn unit(&self, offset: u64) -> u32 {
        let i = offset
            .saturating_sub(self.start)
            .min(self.text.len() as u64) as usize;
        self.text[..i].encode_utf16().count() as u32
    }
    fn x(&self, offset: u64) -> Result<f32> {
        let mut x = 0.;
        unsafe {
            self.layout.HitTestTextPosition(
                self.unit(offset),
                false,
                &mut x,
                &mut 0.,
                &mut Default::default(),
            )?;
        }
        Ok(x)
    }
    fn offset(&self, x: f32) -> Result<u64> {
        let mut hit = DWRITE_HIT_TEST_METRICS::default();
        let mut trailing = BOOL::default();
        unsafe {
            self.layout
                .HitTestPoint(x, 1., &mut trailing, &mut BOOL::default(), &mut hit)?;
        }
        let mut remaining = hit.textPosition + if trailing.as_bool() { hit.length } else { 0 };
        for (i, c) in self.text.char_indices() {
            if remaining < c.len_utf16() as u32 {
                return Ok(self.start + i as u64);
            }
            remaining -= c.len_utf16() as u32;
        }
        Ok(self.start + self.text.len() as u64)
    }
}

pub(super) struct View {
    xml: bool,
    hide_numbers: bool,
    ligatures: bool,
    pub fold_hover_y: Option<f32>,
    scope: scope::Scope,
    sticky: sticky::Sticky,
    diff_bar: Option<diff_actions::Bar>,
    pub popup: Option<popup::Popup>,
    pub blame: blame::Blame,
    folds: folding::Folds,
    peer_folds: folding::Folds,
    offset: f64,
    peer_scroll: f64,
    dw: IDWriteFactory,
    face: Typography,
    match_key: Option<(u64, u64)>,
    pair: Option<(u64, u64)>,
    small: IDWriteTextFormat,
    target: ID2D1HwndRenderTarget,
    brushes: Vec<ID2D1SolidColorBrush>,
    background: D2D1_COLOR_F,
    syntax: highlighting::Worker,
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    footer: f32,
    pub gutter: f32,
    size: f32,
    pub top: u64,
    left: u64,
    cache: BTreeMap<u64, Line>,
    cache_left: u64,
    pub caret: POINT,
    code_font: Option<font::CodeFont>,
}

impl View {
    fn code_font(
        dw: &IDWriteFactory,
        size: f32,
        face: Option<&font::CodeFont>,
    ) -> Result<IDWriteTextFormat> {
        unsafe {
            let format = dw.CreateTextFormat(
                if face.is_some() {
                    w!("Geist Mono")
                } else {
                    w!("Consolas")
                },
                face.map(|f| &f.collection),
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(format)
        }
    }
    pub fn set_font_size(&mut self, size: f32) -> Result<()> {
        if size != self.size {
            self.face = Typography::new(&self.dw, self.code_font.as_ref(), size, self.scale)?;
            self.size = size;
            self.sticky.lines.clear();
            self.cache.clear();
            self.syntax.invalidate();
        }
        Ok(())
    }
    pub fn configure(&mut self, config: &NativeConfig) -> Result<()> {
        self.hide_numbers = config.hide_numbers;
        if self.ligatures != config.ligatures {
            self.sticky.lines.clear();
            self.cache.clear();
            self.syntax.invalidate();
            self.ligatures = config.ligatures;
        }
        self.set_font_size(config.font_size.clamp(9., 42.))?;
        self.background = color(config.colors[7]);
        unsafe {
            for (brush, rgb) in self.brushes.iter().zip(config.colors) {
                brush.SetColor(&color(rgb));
            }
            for (brush, tint) in self.brushes[ACTIVE..].iter().zip(
                tints(config)
                    .into_iter()
                    .chain(comparison::palette(config.dark)),
            ) {
                brush.SetColor(&tint);
            }
        }
        Ok(())
    }
    pub fn reset_snapshot(&mut self, hwnd: HWND, s: &Session) {
        // The preview and the full document both start at revision zero. Drop
        // outstanding highlights and layouts, but retain the device and fonts.
        self.cache.clear();
        self.match_key = None;
        self.top = 0;
        self.popup = None;
        self.offset = -f64::from(TOP);
        self.folds = Default::default();
        self.peer_folds = Default::default();
        self.scope = Default::default();
        self.sticky = Default::default();
        self.fold_hover_y = None;
        self.left = 0;
        self.xml = super::syntax::is_xml(s.doc.path());
        self.syntax = highlighting::Worker::new(hwnd);
    }
    pub fn new(hwnd: HWND, config: &NativeConfig, s: &Session) -> Result<Self> {
        unsafe {
            let scale = (GetDpiForWindow(hwnd) as f32 / 96.).max(1.);
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = d2d.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    // A short-lived text window can pay more for GPU setup than
                    // for hundreds of frames. Keep the automatic path for A/B tests.
                    r#type: if std::env::var("KROSNA_EDITOR_RENDERER").as_deref() == Ok("auto") {
                        D2D1_RENDER_TARGET_TYPE_DEFAULT
                    } else {
                        D2D1_RENDER_TARGET_TYPE_SOFTWARE
                    },
                    dpiX: 96. * scale,
                    dpiY: 96. * scale,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: 1,
                        height: 1,
                    },
                    ..Default::default()
                },
            )?;
            let size = config.font_size.clamp(9., 42.);
            let code_font = font::CodeFont::load(&dw).ok();
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let face = Typography::new(&dw, code_font.as_ref(), size, scale)?;
            let small = dw.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.,
                w!("en-us"),
            )?;
            small.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            small.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let mut brushes = Vec::new();
            for rgb in config.colors {
                brushes.push(target.CreateSolidColorBrush(&color(rgb), None)?);
            }
            for tint in tints(config)
                .into_iter()
                .chain(comparison::palette(config.dark))
            {
                brushes.push(target.CreateSolidColorBrush(&tint, None)?);
            }
            let mut view = Self {
                xml: super::syntax::is_xml(s.doc.path()),
                hide_numbers: config.hide_numbers,
                ligatures: config.ligatures,
                fold_hover_y: None,
                scope: Default::default(),
                sticky: Default::default(),
                diff_bar: None,
                popup: None,
                blame: Default::default(),
                folds: Default::default(),
                peer_folds: Default::default(),
                offset: -f64::from(TOP),
                peer_scroll: 0.,
                code_font,
                dw,
                face,
                match_key: None,
                pair: None,
                small,
                target,
                brushes,
                background: color(config.colors[7]),
                syntax: highlighting::Worker::new(hwnd),
                scale,
                width: 0.,
                height: 0.,
                footer: 0.,
                gutter: 0.,
                size,
                top: 0,
                left: 0,
                cache: BTreeMap::new(),
                cache_left: 0,
                caret: POINT::default(),
            };
            if s.diff.as_ref().is_some_and(|d| d.fold_unchanged) {
                view.apply_diff_fold(s, true);
            }
            view.resize(hwnd)?;
            Ok(view)
        }
    }

    pub fn resize(&mut self, hwnd: HWND) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(hwnd, &mut r)?;
            self.target.Resize(&D2D_SIZE_U {
                width: r.right.max(1) as u32,
                height: r.bottom.max(1) as u32,
            })?;
        }
        self.width = r.right as f32 / self.scale;
        self.height = r.bottom as f32 / self.scale;
        Ok(())
    }
    pub fn content_height(&self) -> f32 {
        (self.height - self.footer).max(0.)
    }
    pub fn rows(&self) -> u64 {
        ((self.content_height() - TOP) / self.face.height)
            .floor()
            .max(1.) as u64
    }
    pub fn row_at_y(&self, y: f32) -> u64 {
        let rows = ((y + self.snap(self.offset as f32)) / self.face.height)
            .floor()
            .max(0.) as i64;
        self.next_visible(self.top, rows)
    }
    pub fn line_height(&self) -> f32 {
        self.face.height
    }
    fn total_height(&self, s: &Session) -> f64 {
        self.folds.visual(s.doc.line_count()) as f64 * f64::from(self.face.height)
            + 2. * f64::from(TOP)
    }
    fn scroll_limit(&self, s: &Session) -> f64 {
        (self.total_height(s) - f64::from(self.content_height())).max(0.)
    }
    fn scroll_position(&self) -> f64 {
        self.folds.visual(self.top) as f64 * f64::from(self.face.height)
            + f64::from(TOP)
            + self.offset
    }
    fn seek(&mut self, s: &Session, position: f64) {
        // Keep document coordinates in f64. At several million rows the
        // spacing between adjacent f32 values exceeds a physical pixel.
        let y = position.clamp(0., self.scroll_limit(s)) - f64::from(TOP);
        let height = f64::from(self.face.height);
        let first =
            ((y / height).floor().max(0.) as u64).min(self.folds.visual(s.doc.line_count() - 1));
        self.top = self.folds.logical(first);
        self.offset = y - first as f64 * height;
    }
    pub(super) fn markdown_top(&self) -> u64 {
        self.top + 1
    }

    pub(super) fn markdown_scroll_to(&mut self, session: &Session, line: u64) {
        let line = line.saturating_sub(1).min(session.doc.line_count() - 1);
        self.seek(
            session,
            self.folds.visual(line) as f64 * f64::from(self.face.height) + f64::from(TOP),
        );
    }

    pub fn max_top(&self, s: &Session) -> u64 {
        (self.scroll_limit(s) / f64::from(self.face.height)).ceil() as u64
    }
    pub fn scroll(&mut self, s: &Session, delta: i64) {
        self.scroll_pixels(s, delta as f32 * self.face.height);
    }
    pub fn scroll_pixels(&mut self, s: &Session, dy: f32) {
        if dy != 0. {
            self.sticky.protect = false;
        }
        self.folds.sync_doc(&s.doc);
        self.seek(s, self.scroll_position() + f64::from(dy));
    }
    pub fn scroll_x(&mut self, s: &Session, delta: i64) {
        if delta > 0
            && !self.cache.values().any(|line| {
                line.x(line.start + line.text.len() as u64)
                    .is_ok_and(|x| x + self.gutter + 16. > self.width)
            })
        {
            return;
        }
        self.left = self.left.saturating_add_signed(delta).min(s.doc.len());
    }
    pub fn thumb(&self, s: &Session) -> (f32, f32) {
        let track = f64::from(self.content_height());
        let length = (track * track / self.total_height(s)).max(24.).min(track);
        let ratio = (self.scroll_position() / self.scroll_limit(s).max(1.)).clamp(0., 1.);
        (((track - length) * ratio) as f32, length as f32)
    }
    pub fn drag_scroll(&mut self, s: &Session, y: f32) {
        self.sticky.protect = false;
        let (_, length) = self.thumb(s);
        let ratio = ((y - length / 2.) / (self.content_height() - length).max(1.)).clamp(0., 1.);
        self.seek(s, f64::from(ratio) * self.scroll_limit(s));
    }
    fn ensure_line(&mut self, s: &mut Session, row: u64) -> Result<()> {
        let revision = s.doc.revision();
        if self.cache_left != self.left {
            self.cache.clear();
            self.cache_left = self.left;
        }
        if self
            .cache
            .get(&row)
            .is_some_and(|line| line.revision == revision)
        {
            return Ok(());
        }
        let start = if self.left == 0 {
            // Reuse the previous LF position while walking the viewport. This avoids
            // rescanning the same backing piece for each visible line.
            match row
                .checked_sub(1)
                .and_then(|prev| self.cache.get(&prev))
                .filter(|line| line.revision == revision)
                .and_then(|line| line.next_start)
            {
                Some(start) => start,
                None => s.doc.line_start(row)?,
            }
        } else {
            s.doc.offset_utf16(row, self.left)?
        };
        let origin = if self.left > 0 {
            s.doc.line_start(row)?
        } else {
            start
        };
        let mut text = s.doc.read_text(start, 512)?;
        if !text.contains('\n') && start + (text.len() as u64) < s.doc.len() {
            text = s.doc.read_text(start, MAX_LINE_BYTES)?;
        }
        if text.len() == MAX_LINE_BYTES
            && text.ends_with('\r')
            && s.doc.read(start + MAX_LINE_BYTES as u64, 1)? == b"\n"
        {
            text.pop();
        }
        let next_start = text.find('\n').map(|i| {
            text.truncate(i);
            if text.ends_with('\r') {
                text.pop();
            }
            start + i as u64 + 1
        });
        if let Some(line) = self.cache.get_mut(&row).filter(|line| line.text == text) {
            line.origin = origin;
            line.start = start;
            line.next_start = next_start;
            line.revision = revision;
            return Ok(());
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let layout =
                self.dw
                    .CreateTextLayout(&wide, &self.face.code, 1_000_000., self.face.height)?;
            self.face.apply(&layout, wide.len(), self.ligatures)?;
            let guides = if self.left == 0 {
                typography::guides(&layout, &text, s.indent_columns())?
            } else {
                vec![]
            };
            let digits = match &s.diff {
                Some(diff) => diff
                    .rows
                    .get(row as usize)
                    .map(|r| r.number.to_string())
                    .unwrap_or_default(),
                None => (row + 1).to_string(),
            };
            let number = self.dw.CreateTextLayout(
                &digits.encode_utf16().collect::<Vec<_>>(),
                &self.face.numbers,
                1024.,
                self.face.height,
            )?;
            self.syntax.invalidate();
            self.cache.insert(
                row,
                Line {
                    origin,
                    opener: folding::candidate(&text, self.xml),
                    indent: folding::indent(&text),
                    number,
                    number_width: self.face.digit * digits.len() as f32,
                    guides,
                    colors: Vec::new(),
                    start,
                    next_start,
                    revision,
                    text,
                    layout,
                },
            );
        }
        Ok(())
    }

    pub fn reveal(&mut self, s: &mut Session) -> Result<()> {
        let (row, col) = s.doc.position_utf16(s.head)?;
        self.folds.sync_doc(&s.doc);
        self.folds.reveal(row);
        let height = f64::from(self.face.height);
        let y = self.folds.visual(row) as f64 * height + f64::from(TOP);
        let current = self.scroll_position();
        let bottom = current + f64::from(self.content_height());
        if y < current + f64::from(self.sticky_height()) || y + height > bottom {
            self.seek(s, y - height * (self.rows() / 2) as f64);
        } else {
            self.seek(s, current);
        }
        self.sticky.protect = true;
        if col < self.left {
            self.left = col.saturating_sub(8);
        }
        let available = (self.width - self.gutter - 30.).max(1.);
        if col - self.left > MAX_LINE_BYTES as u64 / 4 {
            self.left = col.saturating_sub((available / self.size * 0.8) as u64);
        }
        self.ensure_line(s, row)?;
        let line = &self.cache[&row];
        let x = line.x(s.head)?;
        if x > available {
            let at = line.offset(x - available + self.size * 2.)?;
            let shift = line.unit(at);
            self.left = (self.left + u64::from(shift.max(1))).min(col);
        }
        Ok(())
    }
    pub fn hit(&mut self, s: &mut Session, x: f32, y: f32) -> Result<u64> {
        let row = self.row_at_y(y).min(s.doc.line_count() - 1);
        if x < self.gutter {
            return Ok(s.doc.line_start(row)?);
        }
        self.ensure_line(s, row)?;
        self.cache[&row].offset(x - self.gutter)
    }

    fn fill(&self, bounds: D2D_RECT_F, brush: usize) {
        unsafe {
            self.target.FillRectangle(&bounds, &self.brushes[brush]);
        }
    }
    fn snap(&self, dip: f32) -> f32 {
        (dip * self.scale).round() / self.scale
    }
    fn rounded(&self, bounds: D2D_RECT_F, radius: f32, brush: usize) {
        unsafe {
            self.target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: bounds,
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brushes[brush],
            );
        }
    }
    fn label(&self, text: &str, bounds: D2D_RECT_F, brush: usize) {
        unsafe {
            self.target.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                &self.small,
                &bounds,
                &self.brushes[brush],
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    pub(super) fn suspend_syntax(&mut self) {
        self.syntax.suspend();
        self.sticky.index = None;
        self.sticky.lines.clear();
    }
    pub fn paint(&mut self, s: &mut Session, focused: bool) -> Result<()> {
        self.footer = if s.prompt.is_some() || !s.message.is_empty() {
            BAR
        } else {
            0.
        };
        self.scroll_pixels(s, 0.);
        let row = s.doc.line_of(s.head)?;
        let digits = s.doc.line_count().to_string().len().max(3);
        self.gutter = self.snap(
            self.face.digit * if self.hide_numbers { 0. } else { digits as f32 }
                + 52.
                + self.seam_width(s),
        );
        let first = self.folds.visual(self.top);
        let count = ((self.content_height() + self.offset as f32) / self.face.height)
            .ceil()
            .max(1.) as u64;
        let end = self.folds.logical(first + count).min(s.doc.line_count());
        self.cache
            .retain(|&i, _| i >= self.top && i < end && !self.folds.hidden(i));
        for visual in first..first + count {
            let i = self.folds.logical(visual);
            if i >= s.doc.line_count() {
                break;
            }
            self.ensure_line(s, i)?;
        }
        self.apply_highlighting(s, row, end)?;
        if focused && s.range().is_empty() && s.prompt.is_none() {
            let key = (s.doc.revision(), s.head);
            if self.match_key != Some(key) {
                self.pair = super::navigation::matching_pair(s)?;
                self.match_key = Some(key);
            }
        } else {
            self.pair = None;
            self.match_key = None;
        }
        self.scope.refresh(
            s,
            self.xml && focused && s.range().is_empty() && s.cursor_count() == 1,
        )?;
        unsafe {
            self.target.BeginDraw();
            self.target.Clear(Some(&self.background));
            self.target.PushAxisAlignedClip(
                &rect(0., 0., self.width, self.content_height()),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            let result = self.draw_rows(s, row, focused);
            if result.is_ok() {
                self.draw_sticky();
                self.draw_blame(s, row);
                self.draw_diff_bar(s);
            }
            self.target.PopAxisAlignedClip();
            if result.is_ok() && focused {
                self.draw_popup();
            }
            if self.footer > 0. {
                self.status(s);
            }
            self.target.EndDraw(None, None)?;
            result
        }
    }
    fn draw_rows(&mut self, s: &Session, row: u64, focused: bool) -> Result<()> {
        let range = s.range();
        let h = self.face.height;
        let g = self.gutter;
        let pixel = 1. / self.scale;
        let rail = self.snap(g - 22.);
        let selection = if focused { HIGHLIGHT } else { INACTIVE };
        self.fill(rect(rail, 0., rail + pixel, self.content_height()), RULE);
        let extra = s.extra_ranges();
        let spans = self.selection_spans(&range, &extra)?;
        for (index, (&i, line)) in self.cache.iter().enumerate() {
            let y = index as f32 * h - self.snap(self.offset as f32);
            if let Some(change) = s.diff.as_ref().and_then(|diff| diff.rows.get(i as usize)) {
                self.draw_change(change, line, y, rail)?;
            }
            let active = i == row && focused && s.prompt.is_none();
            if active && range.is_empty() {
                self.fill(rect(0., y, self.width, y + h), ACTIVE);
                self.fill(rect(rail - pixel, y, rail + pixel, y + h), ACCENT);
            }
            if !self.hide_numbers {
                unsafe {
                    self.target.DrawTextLayout(
                        D2D_POINT_2F {
                            x: self.snap(rail - 11. - line.number_width),
                            y,
                        },
                        &line.number,
                        &self.brushes[if active { ACCENT } else { MUTED }],
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            self.draw_scope(i, line, y, focused)?;
            for &offset in &line.guides {
                let x = self.snap(g + offset);
                if x >= self.width {
                    break;
                }
                self.fill(rect(x, y, x + pixel, y + h), GUIDE);
            }
            let end = line.start + line.text.len() as u64;
            if let Some((before, after)) = self.pair {
                for at in [before, after] {
                    if (line.start..end).contains(&at) {
                        let x = self.snap(g + line.x(at)?);
                        self.rounded(
                            rect(x, y + pixel, x + self.face.cell, y + h - pixel),
                            2.,
                            MATCH,
                        );
                        self.fill(
                            rect(x, y + h - 2. * pixel, x + self.face.cell, y + h - pixel),
                            ACCENT,
                        );
                    }
                }
            }
            self.shade_selection(&spans, index, y, selection);
            for range in std::iter::once(&range).chain(extra.iter()) {
                if !range.is_empty() && range.end > line.start && range.start <= end {
                    let start = line.unit(range.start);
                    let len = line.unit(range.end) - start;
                    if len > 0 {
                        let radius = (self.size * 0.084).max(1. / self.scale);
                        line.selected_spaces(start, len, self.width - g, |x| unsafe {
                            self.target.FillEllipse(
                                &D2D1_ELLIPSE {
                                    point: D2D_POINT_2F {
                                        x: g + x,
                                        y: y + h * 0.5,
                                    },
                                    radiusX: radius,
                                    radiusY: radius,
                                },
                                &self.brushes[SPACE_DOT],
                            );
                        })?;
                    }
                }
            }
            unsafe {
                self.target.DrawTextLayout(
                    D2D_POINT_2F { x: g, y },
                    &line.layout,
                    &self.brushes[FG],
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
            if s.diff.is_none() {
                self.draw_fold(i, line, y)?;
            } else if self.folds.end(i).is_some() {
                self.draw_diff_fold(i, line, y)?;
            }
            if focused && s.prompt.is_none() {
                for range in &extra {
                    if (line.start..=end).contains(&range.end) {
                        let x = self.snap(g + line.x(range.end)?);
                        let inset = self.snap(self.size * 0.10);
                        self.fill(
                            rect(x, y + inset, x + self.snap(1.5), y + h - inset),
                            ACCENT,
                        );
                        self.fill(
                            rect(x, y + h - inset - pixel, x + self.face.cell, y + h - inset),
                            ACCENT,
                        );
                    }
                }
            }
            if i == row && (line.start..=end).contains(&s.head) {
                let x = self.snap(g + line.x(s.head)?);
                self.caret = POINT {
                    x: (x * self.scale) as i32,
                    y: (y * self.scale) as i32,
                };
                if focused && s.prompt.is_none() {
                    let inset = self.snap(self.size * 0.10);
                    self.fill(
                        rect(x, y + inset, x + self.snap(1.5), y + h - inset),
                        ACCENT,
                    );
                }
            }
        }
        self.draw_seam(s)?;
        if self.max_top(s) > 0 && !s.diff.as_ref().is_some_and(|d| d.left) {
            if let Some(diff) = &s.diff {
                self.draw_overview(diff);
            }
            let (y, height) = self.thumb(s);
            self.rounded(
                rect(self.width - 8., y + 2., self.width - 3., y + height - 2.),
                2.5,
                THUMB,
            );
        }
        Ok(())
    }
    fn measure(&self, text: &str) -> f32 {
        unsafe {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            self.dw
                .CreateTextLayout(
                    &text.encode_utf16().collect::<Vec<_>>(),
                    &self.small,
                    100_000.,
                    BAR,
                )
                .and_then(|layout| layout.GetMetrics(&mut metrics))
                .map_or(0., |_| metrics.widthIncludingTrailingWhitespace)
        }
    }
    fn status(&mut self, s: &Session) {
        let y = self.height - BAR;
        let pixel = 1. / self.scale;
        self.fill(rect(0., y, self.width, self.height), FOOTER);
        self.fill(rect(0., y, self.width, y + pixel), RULE);
        let Some(prompt) = s.prompt else {
            self.label(&s.message, rect(14., y, self.width - 10., self.height), FG);
            return;
        };
        let action = s.locale.text(match prompt {
            Prompt::Find => "Find",
            Prompt::Go => "Go to line",
            Prompt::FindToReplace => "Find to replace",
            Prompt::Replace => "Replace with",
        });
        let hint = if s.message.is_empty() {
            s.locale.text("Enter · Apply     Esc · Cancel")
        } else {
            &s.message
        };
        let left = (self.measure(action) + 26.).min((self.width * 0.4).max(18.));
        let hint_width = self.measure(hint);
        let show_hint = self.width - left - hint_width > 175.;
        let right =
            (self.width - 12. - if show_hint { hint_width + 16. } else { 0. }).min(left + 510.);
        self.label(action, rect(14., y, left - 6., self.height), FG);
        if show_hint {
            self.label(
                hint,
                rect(right + 16., y, self.width - 6., self.height),
                if s.message.is_empty() { MUTED } else { FG },
            );
        }
        if right <= left + 20. {
            return;
        }
        self.rounded(rect(left, y + 7., right, self.height - 7.), 5., MATCH);
        self.rounded(
            rect(
                left + pixel,
                y + 7. + pixel,
                right - pixel,
                self.height - 7. - pixel,
            ),
            4.,
            FIELD,
        );
        // Clip the left edge of a long search term while keeping the insertion
        // point and IME anchor visible. Only measure a bounded suffix.
        let start = s.input.char_indices().rev().nth(256).map_or(0, |(i, _)| i);
        let text = s.input[start..].replace(['\r', '\n'], "↵");
        let width = self.measure(&text);
        let caret = self.snap((left + 9. + width).min(right - 9.));
        let origin = caret - width;
        unsafe {
            self.target.PushAxisAlignedClip(
                &rect(left + 6., y + 8., right - 6., self.height - 8.),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
        }
        if s.input_selected {
            self.fill(rect(origin, y + 11., caret, self.height - 11.), SELECT);
        }
        self.label(&text, rect(origin, y, right, self.height), FG);
        self.fill(
            rect(caret, y + 13., caret + pixel, self.height - 13.),
            ACCENT,
        );
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        self.caret = POINT {
            x: (caret * self.scale).round() as i32,
            y: ((y + 12.) * self.scale).round() as i32,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Document;
    #[test]
    fn comparison_uses_real_numbers_and_keeps_inline_offsets_after_horizontal_scroll() -> Result<()>
    {
        use crate::native::{tests::test_window, DiffPlan};
        let prefix = "界🦀".repeat(100);
        let before = format!("first\nremoved\nshared\n{prefix}旧值\n");
        let after = format!("first\nshared\n{prefix}新值\n");
        let side = DiffPlan::new(before, after, true)?.sides.pop().unwrap();
        let doc = Document::comparison("example.java".into(), &side.text)?;
        let mut session = Session::new(doc, 1)?;
        session.diff = Some(side);
        let (_guard, mut window) = test_window(session, Box::new(|_| {}))?;
        let v = &mut window.view;
        assert_eq!(v.cache[&1].text, "shared");
        assert_eq!(v.cache[&2].number_width, v.face.digit);
        let s = &mut window.session;
        let origin = s.doc.line_start(2)?;
        v.scroll_x(s, 294);
        v.paint(s, false)?;
        let line = &v.cache[&2];
        assert_eq!(line.origin, origin);
        assert!(line.start > origin);
        assert_eq!(line.text, "界🦀界🦀新值");
        v.jump_diff(s, 2);
        v.paint(s, false)?;
        assert_eq!(v.cache[&2].start, origin);
        Ok(())
    }

    #[test]
    fn maven_viewport_paints_without_the_root_and_pairs_tags() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pom.xml");
        let prefix = format!("<project>\n{}", "    <plugin/>\n".repeat(65));
        let fragment = "    <!-- 健康监控 -->\n    <dependency>\n        <version>${lib.version}</version>\n    </dependency>\n";
        std::fs::write(&path, format!("{prefix}{fragment}</project>"))?;
        let mut s = Session::new(Document::open(&path)?, 68)?;
        s.select(
            (prefix.len() + fragment.find("dependency").unwrap()) as u64,
            false,
        );
        let config = NativeConfig {
            locale: String::new(),
            ligatures: false,
            recovery: false,
            line: 68,
            indent: 0,
            hide_numbers: false,
            font_size: 14.,
            dark: false,
            colors: [0xabcdef; crate::native::EDITOR_COLOR_COUNT],
        };
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("test"),
                WS_POPUP,
                0,
                0,
                640,
                360,
                None,
                None,
                None,
                None,
            )?;
            let mut v = View::new(hwnd, &config, &s)?;
            v.top = 62;
            let start = std::time::Instant::now();
            loop {
                v.paint(&mut s, true)?;
                if !v.cache[&67].colors.is_empty() {
                    break;
                }
                assert!(start.elapsed().as_secs() < 5, "no XML colors");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            for (row, color) in [
                (66, 6),
                (67, crate::native::syntax::Token::Tag as usize),
                (67, 9),
                (68, 3),
            ] {
                assert!(v.cache[&row].colors.iter().any(|span| span.2 == color));
            }
            let closing = (prefix.len() + fragment.rfind("dependency").unwrap()) as u64;
            assert_eq!(v.jump_xml(s.head), Some(closing));
            let opening = s.head;
            s.select(closing, false);
            v.paint(&mut s, true)?;
            assert_eq!(v.jump_xml(s.head), Some(opening));
            drop(v);
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }

    #[test]
    fn folded_viewport_preserves_pixel_offsets_and_reveals_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("fold.ts");
        std::fs::write(
            &path,
            format!(
                "function sample() {{\n{}}}\n{}",
                "  const a = 42;\n".repeat(12000),
                "after\n".repeat(200)
            ),
        )?;
        let mut s = Session::new(Document::open(&path)?, 1)?;
        let config = NativeConfig {
            locale: String::new(),
            ligatures: false,
            recovery: false,
            line: 1,
            indent: 0,
            hide_numbers: false,
            font_size: 14.,
            dark: false,
            colors: [0xabcdef; crate::native::EDITOR_COLOR_COUNT],
        };
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("test"),
                WS_POPUP,
                0,
                0,
                640,
                360,
                None,
                None,
                None,
                None,
            )?;
            let mut v = View::new(hwnd, &config, &s)?;
            v.paint(&mut s, true)?;
            assert!(v.fold_at(&mut s, TOP + 2.)?);
            v.paint(&mut s, true)?;
            assert_eq!(v.next_visible(0, 1), 12002);
            assert_eq!(v.row_at_y(TOP + v.line_height() + 1.), 12002);
            assert_eq!(v.cache.keys().nth(1), Some(&12002));
            let after = s.doc.line_start(12002)?;
            assert_eq!(v.hit(&mut s, v.gutter, TOP + v.line_height() + 1.)?, after);
            for _ in 0..16 {
                v.scroll_pixels(&s, 0.25);
            }
            v.paint(&mut s, true)?;
            assert!((v.scroll_position() - 4.).abs() < 0.001);
            assert_eq!(v.row_at_y(TOP + v.line_height() - 3.), 12002);
            s.select(after, false);
            assert!(v.expand_boundary(&mut s, true)?);
            assert_eq!(v.next_visible(0, 1), 1);
            assert!(v.toggle_fold(&mut s, 0)?);
            let inside = s.doc.line_start(100)?;
            s.select(inside, false);
            v.reveal(&mut s)?;
            v.paint(&mut s, true)?;
            assert!(v.cache.contains_key(&100));
            s.toggle_cursor(inside + 1)?;
            v.paint(&mut s, true)?;
            assert!(!s.doc.dirty());
            drop(v);
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }
    use windows::Win32::UI::WindowsAndMessaging::*;
    #[test]
    fn zoom_preserves_hit_testing_and_search_keeps_ime_in_bounds() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("sample.rs");
        std::fs::write(&path, "(中文)\n\t\tlet x = 42;\n中🦀\t  x  \n")?;
        let mut session = Session::new(Document::open(path)?, 1)?;
        let config = NativeConfig {
            indent: 0,
            hide_numbers: false,
            font_size: 13.,
            locale: "zh-CN".into(),
            dark: true,
            line: 1,
            ligatures: false,
            recovery: false,
            colors: [0x606060; crate::native::EDITOR_COLOR_COUNT],
        };
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("test"),
                WS_POPUP,
                0,
                0,
                640,
                360,
                None,
                None,
                None,
                None,
            )?;
            let mut view = View::new(hwnd, &config, &session)?;
            for size in [13., 18., 24.] {
                view.set_font_size(size)?;
                view.paint(&mut session, true)?;
                assert_eq!(view.pair, Some((0, 7)));
                assert_eq!(view.cache[&1].guides.len(), 2);
                let line = &view.cache[&2];
                let mut dots = Vec::new();
                line.selected_spaces(3, 5, 640., |x| dots.push(x))?;
                assert_eq!(dots.len(), 3);
                for (center, byte) in dots.into_iter().zip([8, 9, 11]) {
                    let left = line.x(line.start + byte)?;
                    let right = line.x(line.start + byte + 1)?;
                    assert!((center - (left + right) * 0.5).abs() < 0.1);
                }
                line.selected_spaces(4, 0, 640., |_| panic!("empty selection"))?;
                let x = view.gutter + 8. * view.face.cell;
                assert_eq!(
                    view.hit(&mut session, x, TOP + view.line_height() * 1.3)?,
                    11
                );
                assert_eq!(view.footer, 0.);
                session.prompt = Some(Prompt::Find);
                session.input = "中文🦀".repeat(240);
                session.input_selected = true;
                view.paint(&mut session, true)?;
                assert!(view.caret.x >= 0 && view.caret.x < 640);
                assert!(view.caret.y > 0 && view.caret.y < 360);
                assert_eq!(view.footer, BAR);
                assert_eq!(view.pair, None);
                session.prompt = None;
            }
            drop(view);
            DestroyWindow(hwnd)?;
        }
        Ok(())
    }
}
