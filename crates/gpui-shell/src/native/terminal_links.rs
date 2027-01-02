use crate::{
    model::{self, Preview, Tab},
    shell::symbol,
    style::CODE,
    terminal::{links::Link, Event},
    ui, Workbench,
};
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, Pixels, Point, Rgba, Window,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
pub(crate) mod context_menu;
mod preview;
mod question;
pub(crate) use preview::special;
type Anchor = Point<Pixels>;

#[derive(Default)]
pub(super) struct State {
    context: Option<context_menu::Menu>,
    pub(super) question: Option<question::Draft>,
    menu: Option<Menu>,
    pub(super) hover: Option<(Anchor, preview::Thumbnail)>,
    hover_task: Option<gpui::Task<()>>,
    lookup: Option<gpui::Task<()>>,
    ready: Option<(Request, PathBuf, Preview)>,
    pub side: Option<Tab>,
    cache: Arc<parking_lot::Mutex<Option<Index>>>,
}
struct Index {
    created: std::time::Instant,
    names: std::collections::HashMap<String, Vec<PathBuf>>,
}
type Cache = Arc<parking_lot::Mutex<Option<Index>>>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Default,
    System,
    Explorer,
    Side,
    Copy,
}
const FILE: &[(Mode, &str, &str, &str)] = &[
    (
        Mode::Default,
        "bolt",
        "fileLinkActionDefaultTitle",
        "fileLinkActionDefaultSub",
    ),
    (
        Mode::System,
        "external",
        "fileLinkActionSystemTitle",
        "fileLinkActionSystemSub",
    ),
    (
        Mode::Explorer,
        "files",
        "fileLinkActionExplorerTitle",
        "fileLinkActionExplorerSub",
    ),
    (
        Mode::Side,
        "eye",
        "fileLinkActionPreviewTitle",
        "fileLinkActionPreviewSub",
    ),
];
const WEB: &[(Mode, &str, &str, &str)] = &[
    (Mode::Default, "external", "openLinkConfirmOk", ""),
    (Mode::Copy, "copy", "openLinkCopyUrl", ""),
];
#[derive(Clone)]
struct Request {
    link: Link,
    cwd: PathBuf,
    anchor: Anchor,
    mode: Mode,
}
struct Menu {
    request: Request,
    paths: Vec<PathBuf>,
    selected: usize,
    scroll: gpui::ScrollHandle,
}
impl Menu {
    fn actions(&self) -> &'static [(Mode, &'static str, &'static str, &'static str)] {
        if self.request.link.web {
            WEB
        } else {
            FILE
        }
    }
    fn len(&self) -> usize {
        if self.paths.is_empty() {
            self.actions().len()
        } else {
            self.paths.len()
        }
    }
}
impl State {
    pub(super) fn dismiss_menus(&mut self) {
        self.menu = None;
        self.context = None;
    }

    pub fn visible(&self) -> bool {
        self.question.is_some() || self.context.is_some() || self.menu.is_some()
    }
    pub(super) fn clear_hover(&mut self, cx: &mut Context<Workbench>) {
        self.hover_task = None;
        self.release_image(cx);
    }
    fn release_image(&mut self, cx: &mut Context<Workbench>) {
        if let Some((_, image)) = self.hover.take() {
            if let preview::Thumbnail::Scaled(rendered, _) = image {
                cx.drop_image(rendered, None);
            }
            cx.notify();
        }
    }
}

fn resolve(root: &Path, cwd: &Path, text: &str, cache: &Cache) -> Vec<PathBuf> {
    let raw = Path::new(text);
    let home = raw
        .strip_prefix("~")
        .ok()
        .and_then(|rest| dirs_next::home_dir().map(|p| p.join(rest)));
    let path = home.as_deref().unwrap_or(raw);
    for base in [cwd, root] {
        let direct = base.join(path);
        if let Ok(real) = dunce::canonicalize(&direct) {
            if real.is_file() || real.is_dir() {
                return vec![real];
            }
        }
    }
    if raw.file_name() != Some(raw.as_os_str()) || text.contains(['\\', '/']) {
        return vec![];
    }
    // 独立工作台没有 Tauri 服务，按需共享后台文件名索引。打开前重新验证候选。
    let mut guard = cache.lock();
    if guard
        .as_ref()
        .is_none_or(|i| i.created.elapsed() > Duration::from_secs(10))
    {
        let mut names = std::collections::HashMap::<String, Vec<PathBuf>>::new();
        for entry in crate::search::walker(root, true)
            .flatten()
            .filter(|e| e.depth() > 0)
        {
            if !entry.file_type().is_some_and(|f| f.is_file() || f.is_dir()) {
                continue;
            }
            names
                .entry(entry.file_name().to_string_lossy().to_lowercase())
                .or_default()
                .push(entry.into_path());
        }
        *guard = Some(Index {
            created: std::time::Instant::now(),
            names,
        });
    }
    let mut result: Vec<_> = guard
        .as_ref()
        .and_then(|i| i.names.get(&text.to_lowercase()))
        .into_iter()
        .flatten()
        .filter_map(|path| model::inside(root, path).ok())
        .collect();
    result.sort();
    result.dedup();
    result
}

fn resolve_link(root: &Path, cwd: &Path, link: &Link, cache: &Cache) -> Vec<PathBuf> {
    let result = resolve(root, cwd, &link.target, cache);
    if result.is_empty() {
        if let Some(fallback) = &link.fallback {
            return resolve(root, cwd, fallback, cache);
        }
    }
    result
}

impl Workbench {
    fn link_label(&self, key: &str) -> String {
        self.labels["links"][key]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
    pub(super) fn terminal_event(
        &mut self,
        source: &gpui::Entity<crate::terminal::Terminal>,
        event: &Event,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.chrome.links;
        match event {
            Event::CommandFinished(..)
            | Event::State
            | Event::Input(_)
            | Event::Title(_)
            | Event::Dropped
            | Event::Confirm { .. } => return,
            Event::ContextMenu(anchor) => {
                state.clear_hover(cx);
                state.lookup = None;
                state.ready = None;
                state.menu = None;
                state.context = Some(context_menu::Menu::new(source, *anchor, cx));
            }
            Event::PasteProgress => cx.notify(),
            Event::PasteError(key) => {
                self.toast(crate::ui::Toast::Warning, self.link_label(key), cx);
            }
            Event::Hover(value) => {
                if value.is_none() && state.hover.is_some() {
                    // 沿用旧版移出宽限期，再次命中链接会取消此任务。
                    state.hover_task = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_millis(120)).await;
                        let _ = this.update(cx, |this, cx| this.chrome.links.release_image(cx));
                    }));
                    return;
                }
                state.clear_hover(cx);
                if state.visible() {
                    return;
                }
                // 不因悬停访问网络共享；显式点击仍可定位 UNC 文件。
                if value.as_ref().is_some_and(|(l, cwd, _)| {
                    !l.web
                        && (l.target.starts_with(r"\\")
                            || l.target.starts_with("//")
                            || cwd.to_string_lossy().starts_with(r"\\"))
                }) {
                    return;
                }
                if let Some((link, cwd, anchor)) = value.clone() {
                    let root = self.project.root.clone();
                    let cache = state.cache.clone();
                    let source = source.downgrade();
                    let epoch = self.epoch;
                    state.hover_task = Some(cx.spawn(async move |this, cx| {
                        let mut path = None;
                        if !link.web {
                            cx.background_executor()
                                .timer(Duration::from_millis(45))
                                .await;
                            let candidate = link.clone();
                            let paths = cx
                                .background_spawn(async move {
                                    let paths = resolve_link(&root, &cwd, &candidate, &cache);
                                    let image = preview::unique_local(&paths);
                                    (!paths.is_empty(), image)
                                })
                                .await;
                            let _ = source
                                .update(cx, |term, cx| term.validate_hover(&link, paths.0, cx));
                            path = paths.1;
                        }
                        if !preview::supported(&link.target) || (!link.web && path.is_none()) {
                            return;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                        let image = cx
                            .background_spawn(async move {
                                if link.web {
                                    preview::remote(&link.target)
                                } else {
                                    preview::local(&path?)
                                }
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.epoch != epoch
                                || source.upgrade().is_none()
                                || this.chrome.links.visible()
                            {
                                return;
                            }
                            this.chrome.links.hover = image.map(|img| (anchor, img));
                            cx.notify();
                        });
                    }));
                }
            }
            Event::Link(link, cwd, anchor, direct) => {
                state.clear_hover(cx);
                state.lookup = None;
                state.ready = None;
                let request = Request {
                    link: link.clone(),
                    cwd: cwd.clone(),
                    anchor: *anchor,
                    mode: Mode::Default,
                };
                if *direct {
                    self.resolve_request(request, cx)
                } else {
                    self.link_menu(request, vec![], cx)
                }
            }
        }
        cx.notify()
    }
    fn link_menu(&mut self, request: Request, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.chrome.links.menu = Some(Menu {
            request,
            paths,
            selected: 0,
            scroll: Default::default(),
        });
        cx.notify()
    }
    fn resolve_request(&mut self, request: Request, cx: &mut Context<Self>) {
        let root = self.project.root.clone();
        let cache = self.chrome.links.cache.clone();
        let r = request.clone();
        let markdown_source = self.project.preferences.display.markdown_source;
        let epoch = self.epoch;
        let task = cx.background_spawn(async move {
            let paths = resolve_link(&root, &r.cwd, &r.link, &cache);
            let preview = match paths.as_slice() {
                [p] if p.starts_with(&root)
                    && p.is_file()
                    && matches!(r.mode, Mode::Side | Mode::Default) =>
                {
                    if r.link.location.is_none() || r.mode == Mode::Side {
                        crate::documents::load_side(&root, p, markdown_source)
                    } else {
                        crate::documents::load(&root, p, 0, markdown_source)
                    }
                        .unwrap_or_else(|e| Preview::Error(e.to_string()))
                }
                _ => Preview::Empty,
            };
            (paths, preview)
        });
        self.chrome.links.lookup = Some(cx.spawn(async move |this, cx| {
            let (mut paths, preview) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                if paths.len() > 1 {
                    this.link_menu(request, paths, cx)
                } else if let Some(path) = paths.pop() {
                    this.chrome.links.ready = Some((request, path, preview));
                } else if request.mode == Mode::Copy {
                    cx.write_to_clipboard(ClipboardItem::new_string(request.link.target));
                    this.toast(crate::ui::Toast::Success, this.link_label("fileLinkPathCopied"), cx);
                } else {
                    this.toast(
                        crate::ui::Toast::Warning,
                        this.link_label("linkedFileMissing")
                            .replace("{{path}}", &request.link.target),
                        cx,
                    )
                }
                cx.notify()
            });
        }));
    }
    pub(super) fn finish_link(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((request, path, preview)) = self.chrome.links.ready.take() else {
            return;
        };
        let location = request.link.location;
        match request.mode {
            Mode::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    path.to_string_lossy().into_owned(),
                ));
                self.toast(crate::ui::Toast::Success, self.link_label("fileLinkPathCopied"), cx);
            }
            Mode::Explorer => cx.reveal_path(&path),
            Mode::System => cx.open_with_system(&path),
            _ if matches!(preview, Preview::Empty | Preview::Unsupported) => {
                cx.open_with_system(&path)
            }
            _ if request.mode == Mode::Side
                || matches!(
                    preview,
                    Preview::Pdf(_) | Preview::Image(_) | Preview::Office(_, _) | Preview::Word(_)
                        | Preview::Spreadsheet(_) | Preview::Slides(_) | Preview::Media(_)
                )
                || (location.is_none() && matches!(preview, Preview::Markdown(..))) =>
            {
                self.open_aux_file_preview(path, preview, true, cx);
            }
            _ => {
                if let Some((line, column)) = location {
                    self.edit_location(path, line, column, w, cx)
                } else {
                    self.show_file(path, true, cx)
                }
            }
        }
    }
    fn choose_link(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.chrome.links.menu.take() else {
            return;
        };
        let mut request = menu.request.clone();
        if let Some(path) = menu.paths.get(index) {
            request.link.fallback = None;
            request.link.target = path.to_string_lossy().into_owned()
        } else if let Some((mode, _, _, _)) = menu.actions().get(index) {
            request.mode = *mode
        } else {
            return;
        }
        if request.link.web {
            if request.mode == Mode::Copy {
                cx.write_to_clipboard(ClipboardItem::new_string(request.link.target))
            } else {
                cx.open_url(&request.link.target)
            }
        } else {
            self.resolve_request(request, cx)
        }
        cx.notify()
    }
    fn copy_link_target(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.chrome.links.menu.take() else {
            return;
        };
        let mut request = menu.request;
        request.mode = Mode::Copy;
        if request.link.web {
            cx.write_to_clipboard(ClipboardItem::new_string(request.link.target));
            self.toast(crate::ui::Toast::Success, self.link_label("fileLinkPathCopied"), cx);
        } else {
            self.resolve_request(request, cx);
        }
        cx.notify()
    }
    pub(super) fn link_key(&mut self, e: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(m) = &mut self.chrome.links.menu else {
            return false;
        };
        let n = m.len();
        let k = e.keystroke.key.as_str();
        match k {
            "escape" => self.chrome.links.menu = None,
            "up" | "down" | "tab" => {
                let back = k == "up" || (k == "tab" && e.keystroke.modifiers.shift);
                m.selected = (m.selected + if back { n - 1 } else { 1 }) % n;
                m.scroll.scroll_to_item(m.selected);
            }
            "enter" => {
                let i = m.selected;
                self.choose_link(i, cx)
            }
            _ => {
                if let Some(i) = k.parse::<usize>().ok().filter(|i| (1..=n).contains(i)) {
                    self.choose_link(i - 1, cx)
                }
            }
        }
        cx.notify();
        cx.stop_propagation();
        true
    }
    pub(super) fn link_overlay(&self, root: Div, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let s = &self.chrome.links;
        if let Some(draft) = &s.question {
            return self.question_overlay(root, draft, w, h, cx);
        }
        if let Some(menu) = &s.context {
            return self.terminal_context_overlay(root, menu, w, h, cx);
        }
        let Some(m) = &s.menu else {
            if let Some((a, image)) = &s.hover {
                let [x, y, width, height] = image.bounds(*a, w, h);
                return root.child(
                    ui::popup_surface(t)
                        .left(px(x))
                        .top(px(y))
                        .p_1()
                        .child(
                            gpui::img(image.source())
                                .w(px(width))
                                .h(px(height))
                                .object_fit(gpui::ObjectFit::Contain),
                        ),
                );
            }
            return root;
        };
        let link = &m.request.link;
        let width = if !m.paths.is_empty() { 440f32 } else { 372f32 }.min(w - 24.);
        let max_panel_h = 480f32.min(h - 32.);
        let est_h = (m.len() as f32 * 44. + 64.).min(max_panel_h);
        let x = (f32::from(m.request.anchor.x) + 6.).clamp(8., w - width - 8.);
        let y = (f32::from(m.request.anchor.y) + 8.).clamp(8., h - est_h - 8.);
        let location_badge = link.location.map(|(l, c)| {
            if c > 0 {
                format!(":{l}:{c}")
            } else {
                format!(":{l}")
            }
        });
        let header_title = if !m.paths.is_empty() {
            self.link_label("fileLinkChooseTitle")
        } else if link.web {
            self.link_label("openLinkConfirmTitle")
        } else {
            Path::new(&link.target)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| self.link_label("fileLinkOpenTitle"))
        };
        let active_border = Rgba {
            a: 0.26,
            ..t.accent
        };
        let mut list = ui::col()
            .id("link-actions")
            .track_scroll(&m.scroll)
            .max_h(px((max_panel_h - 68.).max(120.)))
            .overflow_y_scroll()
            .p(px(4.))
            .gap(px(1.));
        for i in 0..m.len() {
            let selected = i == m.selected;
            let (icon_name, primary, secondary) = if let Some(path) = m.paths.get(i) {
                let rel = path.strip_prefix(&self.project.root).unwrap_or(path);
                let primary = rel
                    .file_name()
                    .unwrap_or(rel.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                let secondary = rel
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.link_label("fileLinkProjectRoot"));
                ("file", primary, secondary)
            } else {
                let (mode, icon_name, title_key, sub_key) = m.actions()[i];
                let sub = if mode == Mode::Default {
                    if let Some((line, _)) = link.location {
                        self.link_label("fileLinkActionDefaultLineSub")
                            .replace("{{line}}", &line.to_string())
                    } else if !sub_key.is_empty() {
                        self.link_label(sub_key)
                    } else {
                        String::new()
                    }
                } else if !sub_key.is_empty() {
                    self.link_label(sub_key)
                } else {
                    String::new()
                };
                (icon_name, self.link_label(title_key), sub)
            };
            let badge = ui::row()
                .justify_center()
                .size(px(24.))
                .rounded(px(ui::tokens::RADIUS_CONTROL))
                .when(selected, |d| d.bg(t.accent).text_color(t.on_primary))
                .when(!selected, |d| d.bg(t.app).text_color(t.muted))
                .child(symbol(icon_name, 13.));
            let key_hint = if selected {
                "↵".to_owned()
            } else {
                (i + 1).to_string()
            };
            list = list.child(
                ui::row()
                    .id(("link-action", i))
                    .w_full()
                    .px(px(8.))
                    .py(px(5.))
                    .gap(px(8.))
                    .rounded(px(ui::tokens::RADIUS_CONTROL))
                    .border_1()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(t.active).border_color(active_border))
                    .when(!selected, |d| {
                        d.border_color(t.panel).hover(move |s| s.bg(t.hover))
                    })
                    .child(badge)
                    .child(
                        ui::col()
                            .flex_1()
                            .gap_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(ui::tokens::TEXT_BODY))
                                    .line_height(px(17.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(primary),
                            )
                            .when(!secondary.is_empty(), |d| {
                                d.child(
                                    div()
                                        .truncate()
                                        .text_size(px(ui::tokens::TEXT_LABEL))
                                        .line_height(px(15.))
                                        .text_color(t.muted)
                                        .child(secondary),
                                )
                            }),
                    )
                    .child(ui::keycap(t, key_hint))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_link(i, cx))),
            );
        }
        let copy_tip = self.link_label(if link.web {
            "openLinkCopyUrl"
        } else {
            "fileLinkCopyPath"
        });
        let header = ui::row()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(t.card_border)
            .child(
                ui::col()
                    .flex_1()
                    .gap(px(2.))
                    .child(
                        ui::row()
                            .gap(px(6.))
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_family(CODE)
                                    .text_size(px(ui::tokens::TEXT_BODY))
                                    .line_height(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(header_title),
                            )
                            .when_some(location_badge, |d, badge| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .px(px(5.))
                                        .rounded(px(ui::tokens::RADIUS_CONTROL))
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.active)
                                        .font_family(CODE)
                                        .text_size(px(ui::tokens::TEXT_LABEL))
                                        .line_height(px(17.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text)
                                        .child(badge),
                                )
                            }),
                    )
                    .child(
                        div()
                            .font_family(CODE)
                            .text_size(px(ui::tokens::TEXT_LABEL))
                            .line_height(px(17.))
                            .text_color(t.muted)
                            .child(link.target.clone()),
                    ),
            )
            .when(m.paths.is_empty(), |d| {
                d.child(
                    ui::row()
                        .id("copy-link-target")
                        .justify_center()
                        .size(px(28.))
                        .rounded(px(ui::tokens::RADIUS_CONTROL))
                        .bg(t.panel)
                        .border_1()
                        .border_color(t.border)
                        .text_color(t.muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(t.text).border_color(t.accent))
                        .tooltip(ui::tooltip(copy_tip, t))
                        .child(symbol("copy", 13.))
                        .on_click(cx.listener(|this, _, _, cx| this.copy_link_target(cx))),
                )
            });
        let panel = ui::popup_surface(t)
            .top(px(y))
            .left(px(x))
            .w(px(width))
            .max_h(px(max_panel_h))
            .rounded(px(ui::tokens::RADIUS_PANEL))
            .overflow_hidden()
            .child(header)
            .child(list);
        root.child(ui::dismiss_backdrop().on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.links.menu = None;
                cx.stop_propagation();
                cx.notify()
            }),
        ))
        .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_respect_cwd_root_duplicates_and_missing_explicit_names() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dunce::canonicalize(dir.path())?;
        let cwd = root.join("src");
        let cache = Default::default();
        for d in ["src", "a", "b"] {
            std::fs::create_dir(root.join(d))?;
        }
        for f in [
            "src/test.rs",
            "test.rs",
            "a/mod.rs",
            "b/mod.rs",
            "readme.md",
        ] {
            std::fs::write(root.join(f), "hello")?;
        }
        assert_eq!(
            resolve(&root, &cwd, "test.rs", &cache),
            [cwd.join("test.rs")]
        );
        assert_eq!(
            resolve(&root, &cwd, "readme.md", &cache),
            [root.join("readme.md")]
        );
        assert_eq!(
            resolve(&root, &cwd, "mod.rs", &cache),
            [root.join("a/mod.rs"), root.join("b/mod.rs")]
        );
        assert!(resolve(&root, &cwd, "missing/mod.rs", &cache).is_empty());
        Ok(())
    }
    #[test]
    fn menu_translations_exist() {
        for i in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(i);
            for (_, _, title, sub) in FILE.iter().chain(WEB) {
                assert!(labels["links"][title].is_string(), "{i} {title}");
                if !sub.is_empty() {
                    assert!(labels["links"][sub].is_string(), "{i} {sub}");
                }
            }
            for extra in ["fileLinkCopyPath", "fileLinkActionDefaultLineSub"] {
                assert!(labels["links"][extra].is_string(), "{i} {extra}");
            }
        }
    }
}
