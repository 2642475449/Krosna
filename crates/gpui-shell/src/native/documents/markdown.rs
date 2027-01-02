mod reading;
mod remote;
pub(crate) mod selection;
mod shield;
mod table;
mod visual;
use super::{model, Workbench};
use crate::{
    shell::{symbol, tip},
    style::CODE,
    ui::{self, col, row_gap},
};
use gpui::{div, img, prelude::*, px, Context, Div, HighlightStyle, SharedString};
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
use pulldown_cmark::CodeBlockKind;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use shield::Shield;
use std::{
    cell::RefCell,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default)]
pub struct Block {
    pub(super) level: u8,
    anchor: Option<String>,
    pub(crate) source_line: u32,
    quote_depth: usize,
    syntax: Vec<(Range<usize>, u8)>,
    details: Option<Details>,
    pub(super) code: bool,
    frontmatter: Option<SharedString>,
    language: Option<SharedString>,
    pub(super) quote: bool,
    pub(super) centered: bool,
    pub(super) rule: bool,
    table: Option<Box<table::Table>>,
    parts: Vec<Part>,
}

enum Details {
    Start(bool),
    End,
}

enum Part {
    Text(SharedString, Vec<Span>),
    Image(Arc<gpui::Image>, f32, f32, PathBuf),
    Shield(Shield),
    Remote(Arc<remote::Badge>, SharedString),
    RemoteImage(Arc<remote::Picture>, SharedString),
    Alt(SharedString),
    Visual(Arc<visual::Batch>, usize, visual::Kind, SharedString),
}

#[derive(Clone)]
enum Link {
    File(PathBuf, Option<String>),
    Anchor(String),
    Web(String),
    Task { offset: usize, checked: bool },
}

struct Span {
    italic: bool,
    strike: bool,
    range: Range<usize>,
    bold: bool,
    code: bool,
    link: Option<Link>,
}

struct Reader<'a> {
    root: &'a Path,
    dir: &'a Path,
    remaining: u64,
    badges: remote::Badges,
    images: remote::Pictures,
    visuals: Arc<visual::Batch>,
    blocks: Vec<Block>,
    block: Block,
    text: String,
    spans: Vec<Span>,
    bold: bool,
    inline_code: bool,
    link: Option<Link>,
    hidden: bool,
    italic: usize,
    strike: usize,
    html_table: Option<table::HtmlTable>,
}

impl Reader<'_> {
    fn append(&mut self, s: &str) {
        let start = self.text.len();
        self.text.push_str(s);
        if !s.is_empty()
            && (self.bold
                || self.inline_code
                || self.italic > 0
                || self.strike > 0
                || self.link.is_some())
        {
            self.spans.push(Span {
                range: start..self.text.len(),
                bold: self.bold,
                italic: self.italic > 0,
                strike: self.strike > 0,
                code: self.inline_code,
                link: self.link.clone(),
            });
        }
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            self.block.parts.push(Part::Text(
                std::mem::take(&mut self.text).into(),
                std::mem::take(&mut self.spans),
            ));
        }
    }

    fn finish(&mut self) {
        self.flush_text();
        let mut block = std::mem::take(&mut self.block);
        if let (true, Some(language), [Part::Text(text, _)]) =
            (block.code, &block.language, block.parts.as_slice())
        {
            if language.eq_ignore_ascii_case("mermaid") {
                if let Some(index) = self.visuals.add(visual::Kind::Mermaid, text) {
                    block.parts = vec![Part::Visual(
                        self.visuals.clone(),
                        index,
                        visual::Kind::Mermaid,
                        text.clone(),
                    )];
                }
            } else {
                block.syntax = reading::highlight(language, text);
            }
        }
        if block.details.is_some() || block.table.is_some() || block.rule || !block.parts.is_empty()
        {
            self.blocks.push(block);
        }
    }

    // 只允许项目内相对路径，拒绝 UNC、盘符和网络请求。
    fn local(&self, src: &str) -> Option<PathBuf> {
        if src.is_empty() || src.contains(':') || src.starts_with(['/', '\\']) {
            return None;
        }
        model::inside(self.root, &self.dir.join(src))
            .ok()
            .filter(|p| p.is_file())
    }

    fn picture(&mut self, src: &str, width: &str) -> Option<Part> {
        let path = self.local(src)?;
        let size = path.metadata().ok()?.len();
        if size == 0 || size > self.remaining.min(8 * 1024 * 1024) {
            return None;
        }
        self.remaining -= size;
        let bytes = std::fs::read(&path).ok()?;
        let (format, w, h) = if src.to_ascii_lowercase().ends_with(".svg") {
            let options = resvg::usvg::Options::default();
            let size = resvg::usvg::Tree::from_data(&bytes, &options).ok()?.size();
            (gpui::ImageFormat::Svg, size.width(), size.height())
        } else {
            let format = match image::guess_format(&bytes).ok()? {
                image::ImageFormat::Png => gpui::ImageFormat::Png,
                image::ImageFormat::Jpeg => gpui::ImageFormat::Jpeg,
                image::ImageFormat::WebP => gpui::ImageFormat::Webp,
                _ => return None,
            };
            let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()?;
            (format, w as f32, h as f32)
        };
        if w * h > 16_000_000. || w < 1. || h < 1. {
            return None;
        }
        let display = if width == "100%" {
            f32::MAX
        } else {
            width
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .map_or(w, |n| n as f32)
        };
        Some(Part::Image(
            Arc::new(gpui::Image::from_bytes(format, bytes)),
            display,
            h / w,
            path,
        ))
    }

    fn image(&mut self, src: &str, alt: &str, width: &str) {
        self.flush_text();
        if let Some(part) = self.picture(src, width) {
            self.block.parts.push(part);
        } else if let Some(shield) = Shield::parse(src) {
            self.block.parts.push(Part::Shield(shield));
        } else if let Some(badge) = self.badges.get(src) {
            self.block
                .parts
                .push(Part::Remote(badge, alt.to_owned().into()));
        } else if let Some(image) = self.images.get(src) {
            self.block
                .parts
                .push(Part::RemoteImage(image, alt.to_owned().into()));
        } else if !alt.is_empty() {
            self.block.parts.push(Part::Alt(alt.to_owned().into()));
        }
    }

    fn html(&mut self, source: &str) {
        let input = BufferQueue::default();
        input.push_back(source.into());
        let parser = Tokenizer::new(Html(RefCell::new(self)), Default::default());
        let _ = parser.feed(&input);
        parser.end();
    }
}

struct Html<'a, 'b>(RefCell<&'a mut Reader<'b>>);
impl TokenSink for Html<'_, '_> {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut r = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let start = tag.kind == StartTag;
                let attr = |key: &str| {
                    tag.attrs
                        .iter()
                        .find(|a| a.name.local.as_ref() == key)
                        .map_or("", |a| a.value.as_ref())
                };
                match tag.name.as_ref() {
                    "script" | "style" => r.hidden = start,
                    _ if r.hidden => {}
                    "table" if r.block.table.is_none() => {
                        if start {
                            if r.html_table.is_none() {
                                r.finish();
                                r.html_table = Some(Default::default());
                            }
                        } else if let Some(html_table) = r.html_table.take() {
                            r.block.table = html_table.finish(&r.block.parts).map(Box::new);
                            r.finish();
                        }
                    }
                    "tr" if !start && r.html_table.is_some() => {
                        if let Some(table) = &mut r.html_table {
                            table.finish_row();
                        }
                    }
                    "td" | "th" if !start && r.html_table.is_some() => {
                        r.flush_text();
                        let end = r.block.parts.len();
                        if let Some(table) = &mut r.html_table {
                            table.cell(end);
                        }
                    }
                    "details" if r.html_table.is_none() && r.block.table.is_none() => {
                        r.finish();
                        r.block.details = Some(if start {
                            Details::Start(
                                tag.attrs.iter().any(|a| a.name.local.as_ref() == "open"),
                            )
                        } else {
                            Details::End
                        });
                        if !start {
                            r.finish();
                        }
                    }
                    "summary" if !start && r.block.details.is_some() => r.finish(),
                    name @ ("p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                        if r.block.table.is_none() && r.html_table.is_none() {
                            r.finish();
                        }
                        if start {
                            r.block.centered = attr("align").eq_ignore_ascii_case("center");
                            r.block.level = name
                                .strip_prefix('h')
                                .and_then(|n| n.parse().ok())
                                .unwrap_or(0);
                        }
                    }
                    "br" if start => r.append("\n"),
                    "strong" | "b" => r.bold = start,
                    "em" | "i" => {
                        r.italic = if start {
                            r.italic + 1
                        } else {
                            r.italic.saturating_sub(1)
                        }
                    }
                    "del" | "s" => {
                        r.strike = if start {
                            r.strike + 1
                        } else {
                            r.strike.saturating_sub(1)
                        }
                    }
                    "code" => r.inline_code = start,
                    "a" => {
                        r.link = if start {
                            reading::link(&r, attr("href"))
                        } else {
                            None
                        }
                    }
                    "img" if start => r.image(attr("src"), attr("alt"), attr("width")),
                    _ => {}
                }
            }
            Token::CharacterTokens(s) if !r.hidden => {
                if r.html_table.is_some() && r.text.is_empty() && s.trim().is_empty() {
                    return TokenSinkResult::Continue;
                }
                let mut normalized = String::new();
                let mut space = r.text.is_empty() || r.text.ends_with(char::is_whitespace);
                for c in s.chars() {
                    if c.is_whitespace() {
                        if !space {
                            normalized.push(' ');
                        }
                    } else {
                        normalized.push(c);
                    }
                    space = c.is_whitespace();
                }
                r.append(&normalized);
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

// 只识别文档首行的成对分隔符。正文里的水平线和 Setext 标题交给 Markdown 解析器。
fn frontmatter(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let delimiter = |line: &str| line.trim_end_matches(['\r', '\n']) == "---";
    let first = lines.next()?;
    if !delimiter(first) {
        return None;
    }
    let start = first.len();
    let mut end = start;
    for line in lines {
        if delimiter(line) {
            let yaml = text[start..end]
                .strip_suffix('\n')
                .unwrap_or(&text[start..end]);
            return Some((
                yaml.strip_suffix('\r').unwrap_or(yaml),
                &text[end + line.len()..],
            ));
        }
        end += line.len();
    }
    None
}

pub(crate) fn markdown(text: &str, root: &Path, dir: &Path) -> Vec<Block> {
    let mut r = Reader {
        root,
        dir,
        remaining: 24 * 1024 * 1024,
        badges: Default::default(),
        images: Default::default(),
        visuals: Default::default(),
        blocks: vec![],
        block: Block::default(),
        text: String::new(),
        spans: vec![],
        bold: false,
        inline_code: false,
        link: None,
        hidden: false,
        italic: 0,
        strike: 0,
        html_table: None,
    };
    let mut first_line = 1;
    let mut first_byte = 0;
    let text = if let Some((yaml, body)) = frontmatter(text) {
        r.blocks.push(Block {
            frontmatter: Some(yaml.into()),
            ..Default::default()
        });
        first_byte = text.len() - body.len();
        first_line += text[..first_byte].bytes().filter(|&b| b == b'\n').count() as u32;
        body
    } else {
        text
    };
    let mut quote = 0usize;
    let mut lists = Vec::new();
    let mut html = String::new();
    let mut image = None;
    let mut table_rows = 0;
    let mut table_cells = 0;
    let options = Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_MATH;
    let mut previous_offset = 0;
    let mut line = first_line;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if range.start >= previous_offset {
            line += text[previous_offset..range.start]
                .bytes()
                .filter(|&b| b == b'\n')
                .count() as u32;
            previous_offset = range.start;
        }
        if r.block.source_line == 0 {
            r.block.source_line = line;
        }
        if r.blocks.len() + table_rows > 24_000 || table_cells > 80_000 {
            // 与超长文档一样回退到源码，避免对补齐的空单元格创建大量元素。
            return Vec::new();
        }
        match event {
            Event::Html(s) => html.push_str(&s),
            Event::End(TagEnd::HtmlBlock) => {
                r.html(&html);
                html.clear();
                r.finish();
                r.hidden = false;
            }
            Event::InlineHtml(s) => r.html(&s),
            Event::Start(Tag::Heading { level, id, .. }) => {
                r.block.level = level as u8;
                r.block.anchor = id.map(|id| id.into_string());
            }
            Event::Start(Tag::Emphasis) => r.italic += 1,
            Event::End(TagEnd::Emphasis) => r.italic = r.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => r.strike += 1,
            Event::End(TagEnd::Strikethrough) => r.strike = r.strike.saturating_sub(1),
            Event::Start(Tag::FootnoteDefinition(label)) => {
                r.finish();
                r.block.source_line = line;
                r.block.anchor = Some(format!("fn-{label}"));
                r.append(&format!("[{label}] "));
            }
            Event::FootnoteReference(label) => {
                let previous = r.link.replace(Link::Anchor(format!("fn-{label}")));
                r.append(&format!("[{label}]"));
                r.link = previous;
            }
            Event::InlineMath(math) | Event::DisplayMath(math) => {
                let display = text[range.clone()].starts_with("$$");
                let kind = if display {
                    visual::Kind::DisplayMath
                } else {
                    visual::Kind::InlineMath
                };
                if let Some(index) = r.visuals.add(kind, &math) {
                    r.flush_text();
                    r.block.parts.push(Part::Visual(
                        r.visuals.clone(),
                        index,
                        kind,
                        text[range].to_owned().into(),
                    ));
                } else {
                    r.append(&text[range]);
                }
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(kind)) => {
                r.block.code = true;
                if let CodeBlockKind::Fenced(info) = kind {
                    r.block.language = info
                        .split_whitespace()
                        .next()
                        .map(|s| SharedString::from(s.to_owned()));
                }
            }
            Event::Start(Tag::Strong) => r.bold = true,
            Event::End(TagEnd::Strong) => r.bold = false,
            Event::Start(Tag::Link { dest_url, .. }) => r.link = reading::link(&r, &dest_url),
            Event::End(TagEnd::Link) => r.link = None,
            Event::Start(Tag::Image { dest_url, .. }) => image = Some((dest_url, String::new())),
            Event::End(TagEnd::Image) => {
                if let Some((url, alt)) = image.take() {
                    r.image(&url, &alt, "");
                }
            }
            Event::Start(Tag::List(n)) => {
                r.finish();
                lists.push(n);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                r.append(&"  ".repeat(lists.len().min(10).saturating_sub(1)));
                if let Some(Some(n)) = lists.last_mut() {
                    r.append(&format!("{n}. "));
                    *n = n.saturating_add(1);
                } else {
                    r.append("• ");
                }
            }
            Event::Text(t) | Event::Code(t) if image.is_some() => {
                if let Some((_, alt)) = &mut image {
                    alt.push_str(&t);
                }
            }
            Event::Text(t) => r.append(&t),
            Event::Code(t) => {
                r.inline_code = true;
                r.append(&t);
                r.inline_code = false;
            }
            Event::Rule => {
                r.block.rule = true;
                r.finish();
            }
            Event::TaskListMarker(checked) => {
                let previous = r.link.replace(Link::Task {
                    offset: first_byte + range.start + 1,
                    checked,
                });
                r.append(if checked { "☑" } else { "☐" });
                r.link = previous;
                r.append(" ");
            }
            Event::SoftBreak => r.append(" "),
            Event::HardBreak => r.append("\n"),
            Event::Start(Tag::Table(align)) => {
                r.finish();
                r.block.table = Some(Box::new(table::Table::new(align)));
            }
            Event::End(TagEnd::TableCell) => {
                r.flush_text();
                if let Some(table) = &mut r.block.table {
                    table.push(&r.block.parts);
                    table_cells += 1;
                }
            }
            Event::End(TagEnd::TableRow | TagEnd::TableHead) => table_rows += 1,
            Event::End(TagEnd::Table) => r.finish(),
            Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::CodeBlock | TagEnd::Heading(_),
            ) => {
                r.block.quote = quote > 0;
                r.block.quote_depth = quote;
                r.finish();
            }
            _ => {}
        }
    }
    r.finish();
    reading::index_anchors(&mut r.blocks);
    r.blocks
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    Source,
    Split,
    #[default]
    Preview,
}

#[derive(Default, Clone)]
pub(crate) struct ViewState {
    mode: Mode,
    metadata_open: Option<bool>,
    reading: reading::State,
}

impl ViewState {
    pub(crate) fn restore_location(&mut self, blocks: &[Block], location: model::MarkdownLocation) {
        let (line, offset) = match location {
            model::MarkdownLocation::Line(line) => (line, 0.),
            model::MarkdownLocation::Position { line, offset } => (line, offset),
        };
        self.restore_line(blocks, line);
        self.reading.restore_offset.set(offset.min(0.));
    }

    pub(crate) fn restore_line(&mut self, blocks: &[Block], line: u32) {
        if let Some(index) = blocks.iter().rposition(|block| block.source_line <= line) {
            self.reading.jump(index);
        }
    }

    pub(crate) fn restore_anchor(&mut self, blocks: &[Block], anchor: &str) {
        if let Some(index) = blocks
            .iter()
            .position(|block| block.anchor.as_deref() == Some(anchor))
        {
            self.reading.jump(index);
        }
    }

    pub(crate) fn split(&self) -> bool {
        self.mode == Mode::Split
    }

    fn displayed_mode(&self, editing: bool) -> Mode {
        // 铅笔、F2 和跳转到指定行也能直接启动编辑器。
        if editing && !self.split() {
            Mode::Source
        } else {
            self.mode
        }
    }
}

impl Workbench {
    pub(crate) fn markdown_actions(
        &self,
        tab: &model::Tab,
        compact: bool,
        editable: Option<&Path>,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let id = tab.id;
        let state = self.tools.markdown.get(&id).cloned().unwrap_or_default();
        let editing = editable.is_some_and(|path| self.editors.open.contains_key(path));
        let current = state.displayed_mode(editing);
        let mut modes = ui::segmented_strip(t);
        for (key, mode, icon) in [
            ("previewModeSource", Mode::Source, "md-source"),
            ("previewModeSplit", Mode::Split, "split"),
            ("previewModePreview", Mode::Preview, "eye"),
        ] {
            let button = if compact {
                ui::segment_base(t, key, mode == current)
                    .px_0()
                    .w(px(24.))
                    .justify_center()
                    .child(symbol(icon, 16.))
                    .tooltip(tip(self.t(key), t))
            } else {
                ui::segment(t, key, self.t(key), mode == current)
            };
            let path = editable.map(Path::to_owned);
            modes = modes.child(button.on_click(cx.listener(move |this, _, w, cx| {
                this.tools.md_selection = None;
                if let Some(path) = &path {
                    if mode == Mode::Preview {
                        // 关闭可能被用户取消，等编辑器真正退出后再切换视图。
                        if let Some(editor) = this.editors.open.get_mut(path) {
                            editor.close();
                        }
                        cx.notify();
                        return;
                    }
                    if let Some(editor) = this.editors.open.get_mut(path) {
                        editor.request_focus();
                        if mode == Mode::Split {
                            if let Some(hwnd) = editor.hwnd {
                                let _ = krosna_native_editor::native::control(
                                    hwnd,
                                    krosna_native_editor::native::EmbeddedAction::MarkdownSnapshot,
                                );
                            }
                        }
                    } else {
                        this.edit(path.clone(), 1, w, cx);
                    }
                }
                this.tools.markdown.entry(id).or_default().mode = mode;
                cx.notify();
            })));
        }
        let outline = ui::icon_button(
            t,
            ("md-outline", id),
            ui::ControlSize::IconSm,
            symbol("files", 14.),
        )
        .tooltip(tip(self.t("mdOutline"), t))
        .on_click(cx.listener(move |this, _, _, cx| {
            let state = &mut this.tools.markdown.entry(id).or_default().reading;
            state.outline = !state.outline;
            cx.notify();
        }));
        let search = ui::icon_button(
            t,
            ("md-find", id),
            ui::ControlSize::IconSm,
            symbol("search", 14.),
        )
        .tooltip(tip(self.t("mdFind"), t))
        .on_click(cx.listener(move |this, _, w, cx| this.markdown_toggle_search(id, w, cx)));
        ui::row()
            .when(current != Mode::Source, |d| d.child(outline).child(search))
            .gap(px(if compact { 2. } else { 6. }))
            .child(modes)
    }

    pub(crate) fn markdown_body(
        &self,
        tab: &model::Tab,
        text: &SharedString,
        blocks: &Arc<Vec<Block>>,
        width: f32,
        editing: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let id = tab.id;
        let state = self.tools.markdown.get(&id).cloned().unwrap_or_default();
        let mode = state.displayed_mode(editing);
        let (text, blocks) = if editing && mode == Mode::Split {
            tab.path
                .as_ref()
                .and_then(|path| self.editors.open.get(path))
                .and_then(|editor| editor.markdown_live.as_ref())
                .map_or((text, blocks), |(text, blocks)| (text, blocks))
        } else {
            (text, blocks)
        };
        let mut body = div()
            .id(("md-body", id))
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0();
        let split = self.project.model.markdown_split_ratio();
        let source_width = (width * split).max(1.);
        if editing {
            // 原生编辑器子窗口覆盖此区域，右侧预览仍由 GPUI 排版。
            let error = tab
                .path
                .as_ref()
                .and_then(|p| self.editors.open.get(p))
                .and_then(|ed| ed.error.clone());
            body = body.child(
                div()
                    .min_w_0()
                    .when(mode == Mode::Split, |d| d.flex_none().w(px(source_width)))
                    .when(mode != Mode::Split, |d| d.flex_1())
                    .when_some(error, |d, e| d.child(e)),
            );
        } else if mode != Mode::Preview {
            let mut source = selection::TextMap::new(self, id, true, blocks);
            let raw = source.text(0, text, std::iter::empty());
            body = body.child(
                source.bind(
                    div()
                        .id(("md-source", id))
                        .flex_1()
                        .min_w_0()
                        .overflow_scroll()
                        .when(mode == Mode::Split, |d| d.flex_none().w(px(source_width)))
                        .p_4()
                        .font_family(CODE)
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .child(raw),
                    self,
                    cx,
                ),
            );
        }
        if mode == Mode::Split {
            body = body.child(
                div()
                    .id(("md-split-handle", id))
                    .w(px(6.))
                    .h_full()
                    .flex_none()
                    .cursor_col_resize()
                    .flex()
                    .justify_center()
                    .child(div().w(px(1.)).h_full().bg(t.card_border))
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            this.project.model.markdown_split = None;
                            this.changed(cx);
                        }
                    }))
                    .on_drag(reading::SplitDrag(id), |_, _, _, cx| {
                        cx.new(|_| reading::ResizePreview)
                    }),
            );
            body = body.on_drag_move(cx.listener(
                move |this, event: &gpui::DragMoveEvent<reading::SplitDrag>, _, cx| {
                    if event.drag(cx).0 == id {
                        let left = f32::from(event.event.position.x - event.bounds.left());
                        let next = (left / width.max(1.)).clamp(0.25, 0.75);
                        this.project.model.markdown_split = Some(next);
                        this.changed(cx);
                    }
                },
            ));
        }
        if mode != Mode::Source {
            let mut map = selection::TextMap::new(self, id, false, blocks);
            let reading = &state.reading;
            let show_outline = reading.outline && width >= 490.;
            let outline_width = if show_outline { 170. } else { 0. };
            let pane = (if mode == Mode::Split {
                width - source_width - 6.
            } else {
                width
            } - outline_width)
                .max(1.);
            let readme = tab
                .path
                .as_ref()
                .and_then(|p| p.file_stem())
                .is_some_and(|s| s.eq_ignore_ascii_case("readme"));
            let cap = if readme { 1280. } else { 980. };
            let pad = if pane < 540. { 14. } else { 26. };
            let content_width = (pane - 2. * pad).clamp(1., cap);
            let pages = blocks.len().div_ceil(reading::PAGE_BLOCKS).max(1);
            let page = reading.page.min(pages - 1);
            let page_range = page * reading::PAGE_BLOCKS..(page + 1) * reading::PAGE_BLOCKS;
            let query = reading
                .search
                .as_ref()
                .map(|input| input.read(cx).text())
                .unwrap_or_default();
            map.search(&query);
            let matches = reading::matches(blocks, &query);
            let active_match = matches.get(reading.selected_match).map(|hit| hit.block);
            let writable_path = match &tab.preview {
                model::Preview::Markdown(_, _, info) if !info.read_only => tab.path.clone(),
                _ => None,
            };
            let mut article = div()
                .id(("md-preview", id))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .track_scroll(&reading.scroll)
                .overflow_y_scroll()
                .px(px(pad))
                .pt_4()
                .when_some(writable_path, |d, path| {
                    d.on_drop(
                        cx.listener(move |this, files: &gpui::ExternalPaths, w, cx| {
                            this.markdown_drop_files(id, path.clone(), files, w, cx)
                        }),
                    )
                })
                .on_scroll(cx.listener(move |this, _, window, cx| {
                    let weak = cx.weak_entity();
                    let epoch = this.epoch;
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if this.epoch == epoch {
                                this.markdown_preview_scrolled(id, cx);
                            }
                        });
                    });
                }))
                .text_size(px(14.))
                .line_height(px(23.))
                .pb_8();
            let mut collapsed_details = Vec::new();
            let expanded = reading
                .expanded_table
                .filter(|&i| blocks.get(i).is_some_and(|block| block.table.is_some()));
            for (idx, b) in blocks.iter().enumerate() {
                if idx >= page_range.end {
                    break;
                }
                let hidden = collapsed_details.iter().any(|&collapsed| collapsed);
                if let Some(Details::End) = b.details {
                    collapsed_details.pop();
                    if page_range.contains(&idx) {
                        article = article.child(div().h(px(0.)));
                    }
                    continue;
                }
                let mut details_open = false;
                if let Some(Details::Start(default)) = b.details {
                    let forced = active_match.is_some_and(|target| {
                        target > idx
                            && blocks[idx + 1..]
                                .iter()
                                .take_while(|block| !matches!(block.details, Some(Details::End)))
                                .count()
                                >= target - idx
                    });
                    details_open = forced || (default != reading.details_toggled.contains(&idx));
                    collapsed_details.push(!details_open);
                }
                if idx < page_range.start {
                    continue;
                }
                if hidden || expanded.is_some_and(|table| idx != table) {
                    article = article.child(div().h(px(0.)));
                    continue;
                }
                let panel = || {
                    ui::panel(t)
                        .mb_4()
                        .bg(t.app)
                        .text_color(t.text)
                        .overflow_hidden()
                };
                let caption = || {
                    row_gap()
                        .h(px(31.))
                        .px_3()
                        .font_family(CODE)
                        .text_size(px(12.))
                        .text_color(t.muted)
                };
                let code = || {
                    div()
                        .px_3()
                        .py_2()
                        .font_family(CODE)
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .when(!reading.wrap_code, |d| d.whitespace_nowrap())
                };
                let block = if matches!(b.details, Some(Details::Start(_))) {
                    let title = b.plain();
                    div().child(
                        ui::menu_item(t, ("md-details", idx))
                            .child(symbol(if details_open { "down" } else { "right" }, 14.))
                            .child(if title.trim().is_empty() {
                                self.t("mdDetails")
                            } else {
                                title
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let toggled = &mut this
                                    .tools
                                    .markdown
                                    .entry(id)
                                    .or_default()
                                    .reading
                                    .details_toggled;
                                if !toggled.remove(&idx) {
                                    toggled.insert(idx);
                                }
                                cx.notify();
                            })),
                    )
                } else if let Some(yaml) = &b.frontmatter {
                    let open = state.metadata_open.unwrap_or_else(|| {
                        blocks.len() == 1 || yaml.lines().take(13).count() <= 12
                    });
                    panel()
                        .child(
                            caption()
                                .id(("metadata", id))
                                .cursor_pointer()
                                .when(open, |d| d.border_b_1().border_color(t.card_border))
                                .hover(move |d| d.bg(t.hover).text_color(t.text))
                                .child(symbol(if open { "down" } else { "right" }, 12.))
                                .child("YAML")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.tools.markdown.entry(id).or_default().metadata_open =
                                        Some(!open);
                                    cx.notify()
                                })),
                        )
                        .when(open, |d| {
                            d.child(code().id(("yaml", id)).overflow_x_scroll().child(map.text(
                                idx,
                                yaml,
                                std::iter::empty(),
                            )))
                        })
                } else if let Some(table) = &b.table {
                    self.markdown_table(
                        table,
                        &b.parts,
                        if expanded.is_some() {
                            pane - 2. * pad
                        } else {
                            content_width
                        },
                        idx,
                        &mut map,
                        cx,
                    )
                } else if b.code {
                    let source = b.plain();
                    let lines = source.lines().count();
                    let target = b
                        .language
                        .as_deref()
                        .filter(|lang| {
                            matches!(*lang, "sh" | "bash" | "zsh" | "fish" | "ps1" | "powershell")
                        })
                        .and_then(|_| self.markdown_shell_target(cx));
                    let to_terminal = target.map(|terminal| {
                        let source = source.clone();
                        ui::button(
                            t,
                            ("md-send-code", idx),
                            ui::ButtonVariant::Ghost,
                            ui::ControlSize::Compact,
                            self.t("mdSendTerminal"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let text: String = source
                                .trim_end()
                                .chars()
                                .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                                .collect();
                            if !terminal.update(cx, |terminal, cx| {
                                terminal.status.running() && terminal.prefill_prompt(&text, cx)
                            }) {
                                this.toast(ui::Toast::Warning, this.t("mdTerminalUnavailable"), cx);
                            }
                        }))
                    });
                    let numbers = ui::button(
                        t,
                        ("md-code-lines", idx),
                        ui::ButtonVariant::Ghost,
                        ui::ControlSize::Compact,
                        self.t("mdCodeLines"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let reading = &mut this.tools.markdown.entry(id).or_default().reading;
                        reading.code_lines = !reading.code_lines;
                        cx.notify();
                    }));
                    let long = source.lines().count() > 28;
                    let collapsed = long && !reading.folded_code.contains(&idx);
                    let copy = ui::button(
                        t,
                        ("md-copy-code", idx),
                        ui::ButtonVariant::Ghost,
                        ui::ControlSize::Compact,
                        self.t("copy"),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(source.clone()))
                    }));
                    let wrap = ui::button(
                        t,
                        ("md-wrap-code", idx),
                        ui::ButtonVariant::Ghost,
                        ui::ControlSize::Compact,
                        self.t("mdCodeWrap"),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let reading = &mut this.tools.markdown.entry(id).or_default().reading;
                        reading.wrap_code = !reading.wrap_code;
                        cx.notify();
                    }));
                    let fold = ui::button(
                        t,
                        ("md-fold-code", idx),
                        ui::ButtonVariant::Ghost,
                        ui::ControlSize::Compact,
                        self.t(if collapsed { "mdExpand" } else { "mdCollapse" }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let open = &mut this
                            .tools
                            .markdown
                            .entry(id)
                            .or_default()
                            .reading
                            .folded_code;
                        if !open.remove(&idx) {
                            open.insert(idx);
                        }
                        cx.notify();
                    }));
                    panel()
                        .child(
                            caption()
                                .border_b_1()
                                .border_color(t.card_border)
                                .child(div().flex_1().truncate().children(b.language.clone()))
                                .when(long, |d| d.child(fold))
                                .children(to_terminal)
                                .child(numbers)
                                .child(wrap)
                                .child(copy),
                        )
                        .when(!collapsed || active_match == Some(idx), |d| {
                            d.child(
                                ui::row()
                                    .items_start()
                                    .id(("md-code", idx))
                                    .when(!reading.wrap_code, |d| d.overflow_x_scroll())
                                    .when(reading.code_lines && !reading.wrap_code, |d| {
                                        let gutter = (1..=lines)
                                            .map(|n| n.to_string())
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        d.child(
                                            code()
                                                .text_color(t.muted)
                                                .text_right()
                                                .flex_none()
                                                .child(gutter),
                                        )
                                    })
                                    .child(self.fill_block(
                                        code().min_w_0(),
                                        b,
                                        content_width,
                                        idx,
                                        &mut map,
                                        cx,
                                    )),
                            )
                        })
                } else {
                    let level = b.level;
                    let size = match level {
                        1 => 30.,
                        2 => 23.,
                        3 => 18.,
                        _ => 16.,
                    };
                    let base = div()
                        .mb_3()
                        .when(level > 0, |d| {
                            d.text_size(px(size))
                                .line_height(px(size * 1.35))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .when(idx > 0, |d| d.mt(px(if level <= 2 { 22. } else { 14. })))
                                .when(level == 2, |d| {
                                    d.pb_2().border_b_1().border_color(t.card_border)
                                })
                        })
                        .when(b.quote, |d| {
                            d.pl(px(12. * b.quote_depth.clamp(1, 6) as f32))
                                .border_l_2()
                                .border_color(t.accent)
                                .text_color(t.muted)
                        });
                    self.fill_block(base, b, content_width, idx, &mut map, cx)
                };
                let source_line = b.source_line.max(1);
                let path = tab.path.clone();
                article = article.child(
                    div()
                        .id(("md-block", idx))
                        .w_full()
                        .max_w(px(if expanded.is_some() { pane } else { cap }))
                        .mx_auto()
                        .when(active_match == Some(idx), |d| d.bg(t.active))
                        .child(block)
                        .when(mode == Mode::Split && editing, |d| {
                            d.on_click(cx.listener(move |this, event: &gpui::ClickEvent, w, cx| {
                                if event.click_count() == 2 {
                                    if let Some(path) = &path {
                                        this.edit(path.clone(), source_line as usize, w, cx);
                                    }
                                }
                            }))
                        }),
                );
            }
            if show_outline {
                let mut outline = col()
                    .id(("md-outline-list", id))
                    .w(px(outline_width))
                    .flex_none()
                    .border_r_1()
                    .border_color(t.card_border)
                    .overflow_y_scroll()
                    .p_2();
                let current = page_range.start + reading.scroll.logical_scroll_top().0;
                let active = blocks.iter().take(current + 1).rposition(|b| b.level > 0);
                for (idx, b) in blocks.iter().enumerate().filter(|(_, b)| b.level > 0) {
                    outline = outline.child(
                        ui::menu_item(t, ("md-heading", idx))
                            .flex_none()
                            .pl(px(6. + 10. * b.level.saturating_sub(1) as f32))
                            .when(active == Some(idx), |d| d.bg(t.active))
                            .child(div().truncate().child(b.plain()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tools.markdown.entry(id).or_default().reading.jump(idx);
                                cx.notify();
                            })),
                    );
                }
                body = body.child(outline);
            }
            let mut preview = col().flex_1().min_w_0();
            if let Some(input) = &reading.search {
                preview = preview.child(
                    ui::row()
                        .id(("md-find-bar", id))
                        .gap_1()
                        .p_2()
                        .child(div().flex_1().min_w_0().child(input.clone()))
                        .child(format!(
                            "{}/{}",
                            if matches.is_empty() {
                                0
                            } else {
                                reading.selected_match + 1
                            },
                            matches.len()
                        ))
                        .children([("up", -1isize), ("down", 1)].into_iter().map(
                            |(icon, direction)| {
                                ui::icon_button(
                                    t,
                                    ("md-find-step", (direction + 1) as usize),
                                    ui::ControlSize::IconSm,
                                    symbol(icon, 14.),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.markdown_find(id, direction, cx),
                                ))
                            },
                        ))
                        .child(
                            ui::icon_button(
                                t,
                                ("md-find-close", id),
                                ui::ControlSize::IconSm,
                                symbol("close", 14.),
                            )
                            .on_click(cx.listener(
                                move |this, _, w, cx| this.markdown_toggle_search(id, w, cx),
                            )),
                        )
                        .on_key_down(cx.listener(move |this, e: &gpui::KeyDownEvent, w, cx| {
                            match e.keystroke.key.as_str() {
                                "enter" => this.markdown_find(
                                    id,
                                    if e.keystroke.modifiers.shift { -1 } else { 1 },
                                    cx,
                                ),
                                "escape" => this.markdown_toggle_search(id, w, cx),
                                _ => return,
                            }
                            cx.stop_propagation();
                        })),
                );
            }
            if pages > 1 {
                preview = preview.child(
                    ui::row()
                        .gap_1()
                        .justify_end()
                        .px_2()
                        .child(format!("{}/{}", page + 1, pages))
                        .children(
                            [
                                (page.checked_sub(1), "left"),
                                ((page + 1 < pages).then_some(page + 1), "right"),
                            ]
                            .into_iter()
                            .filter_map(|(target, icon)| {
                                let target = target?;
                                Some(
                                    ui::icon_button(
                                        t,
                                        ("md-page", target),
                                        ui::ControlSize::IconSm,
                                        symbol(icon, 14.),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            let reading = &mut this
                                                .tools
                                                .markdown
                                                .entry(id)
                                                .or_default()
                                                .reading;
                                            reading.expanded_table = None;
                                            reading.jump(target * reading::PAGE_BLOCKS);
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                        ),
                );
            }
            preview = preview.child(map.bind(article, self, cx));
            if reading.restore_offset.get() < 0. {
                let pending = reading.restore_offset.clone();
                let scroll = reading.scroll.clone();
                preview = preview.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            let index = scroll.logical_scroll_top().0;
                            let max = scroll
                                .bounds_for_item(index)
                                .map_or(0., |area| f32::from(area.size.height));
                            let amount = pending.replace(0.).max(-max);
                            if amount < 0. {
                                let mut offset = scroll.offset();
                                offset.y += px(amount);
                                scroll.set_offset(offset);
                                window.refresh();
                            }
                        },
                    )
                    .absolute()
                    .size(px(0.)),
                );
            }
            body = body.child(preview);
        }
        col().size_full().bg(t.panel).text_color(t.text).child(body)
    }

    fn fill_block(
        &self,
        row: Div,
        b: &Block,
        width: f32,
        idx: usize,
        map: &mut selection::TextMap,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        if b.rule {
            return row.h(px(1.)).bg(t.border);
        }
        let row = row.when(b.centered, |d| {
            d.flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .justify_center()
                .text_center()
                .py_2()
        });
        if let [Part::Text(text, _)] = b.parts.as_slice() {
            if !b.syntax.is_empty() {
                return row.child(map.text(
                    idx,
                    text,
                    b.syntax.iter().map(|(range, kind)| {
                        (
                            range.clone(),
                            HighlightStyle {
                                color: Some(reading::syntax_color(t, *kind)),
                                ..Default::default()
                            },
                        )
                    }),
                ));
            }
        }
        self.markdown_parts(row, &b.parts, width, idx, map, cx)
    }

    fn markdown_parts(
        &self,
        mut row: Div,
        parts: &[Part],
        width: f32,
        idx: usize,
        map: &mut selection::TextMap,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        if parts.len() > 1 {
            row = row.flex().flex_wrap().items_center().gap_2();
        }
        for part in parts {
            let fallback = |s: &SharedString| {
                div()
                    .rounded_sm()
                    .px_2()
                    .bg(t.app)
                    .text_color(t.text)
                    .child(s.clone())
            };
            match part {
                Part::Image(image, w, ratio, path) => {
                    let path = path.clone();
                    let w = w.min((width - 32.).max(1.)).min(1600. / ratio);
                    row = row.child(
                        div()
                            .id(("md-image", map.next_image()))
                            .cursor_pointer()
                            .child(
                                img(image.clone())
                                    .w(px(w))
                                    .h(px(w * ratio))
                                    .object_fit(gpui::ObjectFit::Contain),
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.file(path.clone(), cx)),
                            ),
                    );
                }
                Part::Shield(shield) => row = row.child(shield.render()),
                Part::Remote(badge, alt) => {
                    if let Some(shield) = badge.load(&self.project.preferences.network_proxy, cx) {
                        row = row.child(shield.render());
                    } else if !alt.is_empty() {
                        row = row.child(fallback(alt));
                    }
                }
                Part::Visual(batch, index, kind, source) => {
                    row = row.child(batch.render(*index, *kind, source, self, width, cx));
                }
                Part::RemoteImage(image, alt) => {
                    let image_id = map.next_image();
                    row = row.child(image.render(self, image_id, alt, width, cx));
                }
                Part::Alt(s) => row = row.child(fallback(s)),
                Part::Text(text, spans) => {
                    let styled = map.text(
                        idx,
                        text,
                        spans.iter().map(|s| {
                            (
                                s.range.clone(),
                                HighlightStyle {
                                    font_weight: s.bold.then_some(gpui::FontWeight::BOLD),
                                    font_style: s.italic.then_some(gpui::FontStyle::Italic),
                                    strikethrough: s.strike.then_some(gpui::StrikethroughStyle {
                                        thickness: px(1.),
                                        color: None,
                                    }),
                                    background_color: s.code.then(|| t.app.into()),
                                    color: if s.link.is_some() {
                                        Some(t.accent.into())
                                    } else if s.code {
                                        Some(t.text.into())
                                    } else {
                                        None
                                    },
                                    ..Default::default()
                                },
                            )
                        }),
                    );
                    let (ranges, links): (Vec<_>, Vec<_>) = spans
                        .iter()
                        .filter_map(|s| Some((s.range.clone(), s.link.clone()?)))
                        .unzip();
                    if links.is_empty() {
                        row = row.child(styled);
                    } else {
                        let view = cx.weak_entity();
                        let map_id = map.id();
                        row = row.child(
                            gpui::InteractiveText::new(
                                SharedString::from(format!("md-link-{idx}-{}", map.len())),
                                styled,
                            )
                            .on_click(ranges, move |n, w, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if !this.markdown_drag_selected() {
                                        this.markdown_follow(map_id, links[n].clone(), w, cx);
                                    }
                                });
                            }),
                        );
                    }
                }
            }
        }
        row
    }
}

impl Block {
    pub(super) fn plain(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text(s, _) | Part::Alt(s) | Part::Remote(_, s) | Part::RemoteImage(_, s) => {
                    Some(s.as_ref())
                }
                Part::Shield(shield) => Some(shield.text.as_ref()),
                Part::Visual(_, _, _, source) => Some(source.as_ref()),
                Part::Image(..) => None,
            })
            .collect()
    }
}

#[test]
fn metadata_is_literal_and_does_not_consume_body_headings() {
    let source = "\u{feff}---\r\nname: **demo**\r\ncolors:\r\n  a: '#123'\r\n---\r\n# Title\r\n\r\nSection\r\n---\r\n";
    let root = Path::new(".");
    let blocks = markdown(source, root, root);
    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[0].frontmatter.as_deref(),
        Some("name: **demo**\r\ncolors:\r\n  a: '#123'")
    );
    assert_eq!(blocks[0].level, 0);
    assert_eq!(blocks[1].level, 1);
    assert_eq!(blocks[1].plain(), "Title");
    assert_eq!(blocks[2].level, 2);
    assert_eq!(
        frontmatter("---\nkey: value\n---"),
        Some(("key: value", ""))
    );
}

#[test]
fn markdown_rules_and_unclosed_headers_keep_their_content() {
    for source in [
        "---\n\n# Intro",
        "Title\n---",
        "~~~yaml\n---\nx: y\n---\n~~~",
        "---\ntext\n  ---\n",
    ] {
        assert!(frontmatter(source).is_none());
    }
    let path = Path::new(".");
    let blocks = markdown("---\n\n# Intro", path, path);
    assert!(blocks[0].rule);
    assert_eq!(blocks[1].plain(), "Intro");
}

#[test]
fn readme_html_survives_preview() -> std::io::Result<()> {
    let root = dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let source = std::fs::read_to_string(root.join("README.md"))?;
    let blocks = markdown(&source, &root, &root);
    assert_eq!(blocks[0].level, 1);
    assert!(blocks[0].centered && blocks[0].plain().contains("Krosna"));
    assert!(matches!(
        blocks[0].parts.first(),
        Some(Part::Image(_, 56., _, _))
    ));
    assert!(blocks[1].quote);
    assert!(blocks[2].plain().contains("English"));
    assert!(blocks[2]
        .parts
        .iter()
        .any(|p| matches!(p,Part::Text(_,spans) if spans.iter().any(|s| s.link.is_some()))));
    assert!(blocks[3].plain().contains('\n'));
    assert!(blocks[4].plain().contains("Rust") && blocks[4].plain().contains("Windows"));
    assert!(matches!(blocks[5].parts.first(), Some(Part::Image(..))));
    let agents = blocks
        .iter()
        .find(|b| b.plain().contains("Claude Code") && b.centered)
        .expect("agent list");
    assert!(agents.plain().contains("Codex"));
    assert!(agents
        .parts
        .iter()
        .any(|p| matches!(p, Part::Image(_, 16., _, _))));
    Ok(())
}

#[test]
fn document_images_are_confined_to_project() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("project");
    std::fs::create_dir(&root)?;
    let root = dunce::canonicalize(root)?;
    let png = include_bytes!("../../../assets/logo.png");
    std::fs::write(root.join("local.png"), png)?;
    std::fs::write(temp.path().join("outside.png"), png)?;
    let doc=markdown("![logo](local.png) ![hidden](../outside.png)\n\n<p><script>alert(1)</script><img src='https://example.org/x' alt='A &amp; B'></p>\n\n```html\n<img src='local.png'>\n```",&root,&root);
    assert!(matches!(doc[0].parts.first(), Some(Part::Image(..))));
    assert!(doc[0].plain().contains("hidden"));
    assert_eq!(doc[1].plain(), "A & B");
    assert!(doc[2].code && doc[2].plain().contains("<img"));
    Ok(())
}
