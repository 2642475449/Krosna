use super::*;
use crate::input::Input;
use gpui::{Entity, Focusable, ScrollHandle, Window};
use std::collections::{HashMap, HashSet};

pub(super) struct SplitDrag(pub usize);
pub(super) struct ResizePreview;
impl gpui::Render for ResizePreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub(super) const PAGE_BLOCKS: usize = 240;

#[derive(Clone, Default)]
pub(super) struct State {
    pub scroll: ScrollHandle,
    pub page: usize,
    pub restore_offset: std::rc::Rc<std::cell::Cell<f32>>,
    pub outline: bool,
    pub search: Option<Entity<Input>>,
    pub selected_match: usize,
    pub wrap_code: bool,
    pub code_lines: bool,
    pub folded_code: HashSet<usize>,
    pub details_toggled: HashSet<usize>,
    pub table_pages: HashMap<usize, usize>,
    pub table_widths: HashMap<(usize, usize), f32>,
    pub expanded_table: Option<usize>,
}

impl State {
    pub fn jump(&mut self, index: usize) {
        self.restore_offset.set(0.);
        if self.expanded_table.is_some_and(|table| table != index) {
            self.expanded_table = None;
        }
        let page = index / PAGE_BLOCKS;
        if self.page != page {
            self.page = page;
            self.scroll = ScrollHandle::default();
        }
        self.scroll.scroll_to_top_of_item(index % PAGE_BLOCKS);
    }
}

pub(super) fn link(reader: &Reader<'_>, target: &str) -> Option<Link> {
    if let Ok(url) = url::Url::parse(target) {
        return matches!(url.scheme(), "http" | "https").then(|| Link::Web(url.into()));
    }
    let (path, fragment) = target
        .split_once('#')
        .map_or((target, None), |(path, fragment)| {
            (path, (!fragment.is_empty()).then(|| decode(fragment)))
        });
    if path.is_empty() {
        return fragment.map(Link::Anchor);
    }
    let path = reader.local(&decode(path))?;
    Some(Link::File(path, fragment))
}

fn decode(input: &str) -> String {
    let mut decoded = Vec::with_capacity(input.len());
    let mut bytes = input.as_bytes().iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut rest = bytes.clone();
            if let Some(high) = rest.next().and_then(|c| (c as char).to_digit(16)) {
                if let Some(low) = rest.next().and_then(|c| (c as char).to_digit(16)) {
                    decoded.push((high * 16 + low) as u8);
                    bytes = rest;
                    continue;
                }
            }
        }
        decoded.push(byte);
    }
    String::from_utf8(decoded).unwrap_or_else(|_| input.to_owned())
}

fn slug(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some('-')
            } else if ch.is_alphanumeric() || matches!(ch, '_' | '-') {
                Some(ch)
            } else {
                None
            }
        })
        .collect()
}

pub(super) fn index_anchors(blocks: &mut [Block]) {
    let mut used = HashSet::new();
    for block in blocks {
        let base = match block.anchor.take() {
            Some(explicit) => explicit,
            None if block.level > 0 => slug(&block.plain()),
            None => continue,
        };
        let mut anchor = base.clone();
        let mut suffix = 1;
        while !used.insert(anchor.clone()) {
            anchor = format!("{base}-{suffix}");
            suffix += 1;
        }
        block.anchor = Some(anchor);
    }
}

pub(super) fn highlight(language: &str, text: &str) -> Vec<(Range<usize>, u8)> {
    let extension = match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => "rs",
        "javascript" | "js" | "jsx" => "js",
        "typescript" | "ts" => "ts",
        "python" | "py" => "py",
        "c++" | "cpp" | "cxx" => "cpp",
        "html" | "xml" | "svg" => "xml",
        "yaml" | "yml" => "yaml",
        "java" => "java",
        "go" => "go",
        "json" => "json",
        "c" => "c",
        "tsx" => "tsx",
        _ => return Vec::new(),
    };
    krosna_native_editor::native::SyntaxHighlighter::new(
        &Path::new("snippet").with_extension(extension),
    )
    .spans_bytes(text)
}

pub(super) fn syntax_color(t: crate::style::Theme, kind: u8) -> gpui::Hsla {
    gpui::rgb(t.editor[usize::from(kind).min(6)]).into()
}

impl Workbench {
    pub(super) fn markdown_shell_target(
        &self,
        cx: &gpui::App,
    ) -> Option<Entity<crate::terminal::Terminal>> {
        let mut candidates = self
            .terminals
            .get(&self.project.root)?
            .values()
            .filter(|terminal| terminal.read(cx).status.running());
        let terminal = candidates.next()?;
        candidates.next().is_none().then(|| terminal.clone())
    }
    pub(super) fn markdown_follow(
        &mut self,
        id: usize,
        link: Link,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match link {
            Link::Web(url) => cx.open_url(&url),
            Link::File(path, fragment) => {
                self.tools
                    .markdown_anchor
                    .replace(fragment.map(|fragment| (path.clone(), fragment)));
                self.file(path, cx);
                let model = &self.project.model;
                let tab = model.pane(model.active).tab();
                if matches!(tab.preview, model::Preview::Markdown(..)) {
                    if let Some((_, anchor)) = self.tools.markdown_anchor.get_mut().take() {
                        let id = tab.id;
                        self.markdown_jump_anchor(id, &anchor, cx);
                    }
                }
            }
            Link::Task { offset, checked } => {
                let Some(tab) = self
                    .project
                    .model
                    .panes
                    .iter()
                    .flat_map(|pane| &pane.tabs)
                    .find(|tab| tab.id == id)
                else {
                    return;
                };
                let model::Preview::Markdown(source, _, info) = &tab.preview else {
                    return;
                };
                let Some(path) = tab.path.clone().filter(|_| !info.read_only) else {
                    return;
                };
                let source = self
                    .editors
                    .open
                    .get(&path)
                    .and_then(|ed| ed.markdown_live.as_ref())
                    .map_or(source, |(source, _)| source);
                self.markdown_edit_action(
                    id,
                    path,
                    krosna_native_editor::native::EmbeddedAction::MarkdownToggle {
                        offset: offset as u64,
                        checked,
                        expected: source.to_string(),
                    },
                    w,
                    cx,
                );
            }
            Link::Anchor(anchor) => self.markdown_jump_anchor(id, &anchor, cx),
        }
    }

    pub(super) fn markdown_edit_action(
        &mut self,
        id: usize,
        path: PathBuf,
        action: krosna_native_editor::native::EmbeddedAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tools.markdown.entry(id).or_default().mode = Mode::Split;
        if !self.editors.open.contains_key(&path) {
            self.edit(path.clone(), 1, w, cx);
        }
        if let Some(editor) = self.editors.open.get_mut(&path) {
            if let Some(hwnd) = editor
                .hwnd
                .filter(|_| editor.stats.is_some_and(|stats| stats.complete))
            {
                let _ = krosna_native_editor::native::control(hwnd, action);
            } else {
                editor.markdown_pending = Some(action);
            }
        }
        cx.notify();
    }

    pub(crate) fn markdown_paste_image(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.open.get(path) else {
            return;
        };
        let Some(hwnd) = editor.hwnd else { return };
        let revision = editor.markdown_revision();
        let position = editor.position;
        let epoch = self.epoch;
        let image = cx.read_from_clipboard().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(image) => Some(image.clone()),
                _ => None,
            })
        });
        let Some(image) = image else {
            self.toast(ui::Toast::Error, self.t("clipboardImageInvalid"), cx);
            return;
        };
        let root = self.editor_file_root(path);
        let Some(dir) = path.parent().map(|parent| parent.join("assets")) else {
            return;
        };
        let saved = cx.background_spawn(async move {
            use std::io::Write;
            let (bytes, ext) = crate::terminal::paste::encode_image(image)?;
            let parent = dir.parent().ok_or("clipboardImageInvalid")?;
            model::inside(&root, parent).map_err(|_| "clipboardImageInvalid")?;
            if let Err(error) = std::fs::create_dir(&dir) {
                if error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err("clipboardImageInvalid");
                }
            }
            let dir = model::inside(&root, &dir).map_err(|_| "clipboardImageInvalid")?;
            let file = tempfile::Builder::new()
                .prefix("image-")
                .suffix(&format!(".{ext}"))
                .tempfile_in(dir)
                .map_err(|_| "clipboardImageInvalid")?;
            let mut file = file;
            file.write_all(&bytes)
                .map_err(|_| "clipboardImageInvalid")?;
            Ok::<_, &'static str>(file)
        });
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                let file = match saved {
                    Ok(file) => file,
                    Err(key) => {
                        this.toast(ui::Toast::Error, this.t(key), cx);
                        return;
                    }
                };
                let current = this.editors.open.get(&path).is_some_and(|editor| {
                    editor.hwnd == Some(hwnd)
                        && editor.markdown_revision() == revision
                        && editor.position == position
                });
                if !current {
                    this.toast(ui::Toast::Warning, this.t("stale"), cx);
                    return;
                }
                let Some(name) = file
                    .path()
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
                else {
                    return;
                };
                let Ok((_, saved_path)) = file.keep() else {
                    this.toast(ui::Toast::Error, this.t("clipboardImageInvalid"), cx);
                    return;
                };
                let result = krosna_native_editor::native::control(
                    hwnd,
                    krosna_native_editor::native::EmbeddedAction::MarkdownInsert(format!(
                        "![](assets/{name})"
                    )),
                );
                if result.is_err() {
                    let _ = std::fs::remove_file(saved_path);
                    this.toast(ui::Toast::Error, this.t("stale"), cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn markdown_drop_files(
        &mut self,
        id: usize,
        path: PathBuf,
        files: &gpui::ExternalPaths,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.editor_file_root(&path);
        let Some(parent) = path.parent() else { return };
        let mut links = Vec::new();
        for target in files.paths() {
            let Ok(target) = model::inside(&root, target) else {
                continue;
            };
            let Some(relative) = relative_link(parent, &target) else {
                continue;
            };
            let Some(label) = target.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };
            let label = label
                .replace('\\', "\\\\")
                .replace('[', "\\[")
                .replace(']', "\\]");
            links.push(format!("[{label}]({relative})"));
        }
        if !links.is_empty() {
            self.markdown_edit_action(
                id,
                path,
                krosna_native_editor::native::EmbeddedAction::MarkdownInsert(links.join(
                    "
",
                )),
                w,
                cx,
            );
        }
    }

    pub(crate) fn markdown_search_focused(&self, w: &Window, cx: &gpui::App) -> bool {
        self.tools.markdown.values().any(|state| {
            state
                .reading
                .search
                .as_ref()
                .is_some_and(|input| input.focus_handle(cx).is_focused(w))
        })
    }

    fn markdown_jump_anchor(&mut self, id: usize, anchor: &str, cx: &mut Context<Self>) {
        if let Some(index) = self.markdown_blocks(id).and_then(|blocks| {
            blocks
                .iter()
                .position(|block| block.anchor.as_deref() == Some(anchor))
        }) {
            self.tools
                .markdown
                .entry(id)
                .or_default()
                .reading
                .jump(index);
            cx.notify();
        }
    }

    pub(super) fn markdown_blocks(&self, id: usize) -> Option<&[Block]> {
        let m = &self.project.model;
        let tab = m
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter())
            .find(|tab| tab.id == id)
            .or_else(|| {
                self.chrome
                    .docks
                    .active_aux()
                    .and_then(|tab| match &tab.content {
                        crate::docks::AuxContent::File(file) if file.id == id => {
                            Some(file.as_ref())
                        }
                        _ => None,
                    })
            })?;
        if let Some(blocks) = tab
            .path
            .as_ref()
            .and_then(|path| self.editors.open.get(path))
            .and_then(|editor| editor.markdown_live.as_ref())
            .map(|(_, blocks)| blocks)
        {
            return Some(blocks);
        }
        match &tab.preview {
            model::Preview::Markdown(_, blocks, _) => Some(blocks),
            _ => None,
        }
    }

    pub(crate) fn markdown_toggle_search(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.tools.markdown.entry(id).or_default().reading;
        if state.search.take().is_some() {
            self.focus.focus(w, cx);
        } else {
            let theme = self.theme;
            let label = self.t("mdFind");
            let input = cx.new(|cx| {
                let mut input = Input::new(theme, "", cx);
                input.search_icon = true;
                input.placeholder = label;
                input
            });
            let mut previous = String::new();
            cx.observe(&input, move |this, field, cx| {
                let query = field.read(cx).text();
                if previous == query {
                    return;
                }
                previous = query;
                if let Some(state) = this.tools.markdown.get_mut(&id).map(|s| &mut s.reading) {
                    if state.search.as_ref() == Some(&field) {
                        state.selected_match = 0;
                        this.markdown_find(id, 0, cx);
                    }
                }
            })
            .detach();
            input.focus_handle(cx).focus(w, cx);
            self.tools.markdown.entry(id).or_default().reading.search = Some(input);
        }
        cx.notify();
    }

    pub(crate) fn markdown_source_scrolled(
        &mut self,
        path: &Path,
        line: u64,
        cx: &mut Context<Self>,
    ) {
        let line = u32::try_from(line).unwrap_or(u32::MAX);
        let tabs: Vec<_> = self
            .project
            .model
            .panes
            .iter()
            .map(|pane| pane.tab())
            .filter(|tab| tab.path.as_deref() == Some(path))
            .map(|tab| tab.id)
            .collect();
        for id in tabs {
            let index = self
                .markdown_blocks(id)
                .and_then(|blocks| blocks.iter().rposition(|block| block.source_line <= line));
            if let (Some(state), Some(index)) = (
                self.tools
                    .markdown
                    .get_mut(&id)
                    .filter(|state| state.split()),
                index,
            ) {
                state.reading.jump(index);
            }
        }
        cx.notify();
    }

    pub(super) fn markdown_preview_scrolled(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(state) = self.tools.markdown.get(&id) else {
            return;
        };
        if state.reading.expanded_table.is_some() {
            return;
        }
        let Some(line) = self
            .markdown_blocks(id)
            .and_then(|blocks| {
                blocks.get(
                    state.reading.page * PAGE_BLOCKS + state.reading.scroll.logical_scroll_top().0,
                )
            })
            .map(|block| block.source_line.max(1))
        else {
            return;
        };
        let Some(path) = self
            .project
            .model
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .find(|tab| tab.id == id)
            .and_then(|tab| tab.path.clone())
        else {
            return;
        };
        if state.split() {
            if let Some(hwnd) = self.editors.open.get(&path).and_then(|editor| editor.hwnd) {
                let _ = krosna_native_editor::native::control(
                    hwnd,
                    krosna_native_editor::native::EmbeddedAction::MarkdownScrollTo(u64::from(line)),
                );
            }
        }
        let offset = f32::from(state.reading.scroll.logical_scroll_top().1).min(0.);
        let location = model::MarkdownLocation::Position { line, offset };
        if self.project.model.markdown_locations.insert(path, location) != Some(location) {
            self.changed(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn markdown_find(&mut self, id: usize, direction: isize, cx: &mut Context<Self>) {
        let Some(state) = self.tools.markdown.get(&id).map(|s| &s.reading) else {
            return;
        };
        let Some(field) = &state.search else { return };
        let query = field.read(cx).text();
        let matches = matches(self.markdown_blocks(id).unwrap_or_default(), &query);
        if !matches.is_empty() {
            let index = (state.selected_match as isize + direction)
                .rem_euclid(matches.len() as isize) as usize;
            if let Some(state) = self.tools.markdown.get_mut(&id) {
                let hit = matches[index];
                state.reading.jump(hit.block);
                if let Some(page) = hit.table_page {
                    state.reading.table_pages.insert(hit.block, page);
                }
                state.reading.selected_match = index;
            }
        }
        cx.notify();
    }
}

#[derive(Clone, Copy)]
pub(super) struct SearchHit {
    pub block: usize,
    table_page: Option<usize>,
}

pub(super) fn matches(blocks: &[Block], query: &str) -> Vec<SearchHit> {
    let query = query.trim();
    if query.is_empty() || query.len() > 1024 {
        return Vec::new();
    }
    let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build()
    else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for (block, content) in blocks.iter().enumerate() {
        if let Some(table) = &content.table {
            hits.extend(
                table
                    .search_pages(&content.parts, &pattern)
                    .into_iter()
                    .map(|table_page| SearchHit {
                        block,
                        table_page: Some(table_page),
                    }),
            );
        } else {
            hits.extend(pattern.find_iter(&content.plain()).map(|_| SearchHit {
                block,
                table_page: None,
            }));
        }
    }
    hits
}

#[test]
fn headings_and_footnotes_have_stable_anchors() {
    let root = Path::new(".");
    let blocks = markdown(
        "# 中文 标题\n\n# 中文 标题\n\nText[^id].\n\n[^id]: *说明* ~~旧~~",
        root,
        root,
    );
    assert_eq!(blocks[0].anchor.as_deref(), Some("中文-标题"));
    assert_eq!(blocks[1].anchor.as_deref(), Some("中文-标题-1"));
    assert_eq!(blocks[3].anchor.as_deref(), Some("fn-id"));
    assert_eq!(decode("%E4%B8%AD%E6%96%87"), "中文");
    assert_eq!(matches(&blocks, "说明")[0].block, 3);
}

fn relative_link(parent: &Path, target: &Path) -> Option<String> {
    let common = parent
        .components()
        .zip(target.components())
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return None;
    }
    let mut parts = vec!["..".to_owned(); parent.components().count() - common];
    for component in target.components().skip(common) {
        let raw = component.as_os_str().to_str()?;
        let mut encoded = String::new();
        for byte in raw.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'~') {
                encoded.push(char::from(byte));
            } else {
                use std::fmt::Write;
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
        parts.push(encoded);
    }
    Some(parts.join("/"))
}

#[test]
fn task_offsets_address_the_marker_after_frontmatter() {
    let root = Path::new(".");
    let source = "---\ntitle: 测试\n---\n\n- [ ] 交付\n";
    let doc = markdown(source, root, root);
    let marker = doc
        .iter()
        .flat_map(|block| &block.parts)
        .find_map(|part| match part {
            Part::Text(_, spans) => spans.iter().find_map(|span| match span.link.as_ref() {
                Some(Link::Task { offset, checked }) => Some((*offset, *checked)),
                _ => None,
            }),
            _ => None,
        });
    assert_eq!(marker, Some((source.find("[ ]").unwrap() + 1, false)));
}

#[test]
fn long_documents_are_indexed_past_the_old_block_limit() {
    let root = Path::new(".");
    let mut source = "正文。\n\n".repeat(2_100);
    source.push_str("## 最后一节\n");
    let doc = markdown(&source, root, root);
    assert_eq!(doc.len(), 2_101);
    assert_eq!(matches(&doc, "最后一节")[0].block, 2_100);
    let mut state = State::default();
    state.jump(2_100);
    assert_eq!(state.page, 8);
}

#[test]
fn links_encode_relative_unicode_and_reserved_characters() {
    assert_eq!(
        relative_link(
            Path::new("project/docs"),
            Path::new("project/assets/图 #1.png")
        )
        .as_deref(),
        Some("../assets/%E5%9B%BE%20%231.png")
    );
}
