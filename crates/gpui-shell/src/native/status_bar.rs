//! 状态栏只读取已加载的文档与 Git 快照，不在渲染时访问磁盘。
use crate::{
    editor::Editor,
    layout::STATUS,
    model::{Preview, Tab},
    notifications::Target,
    shell::{symbol, tip, Popup},
    ui::{self, row, ControlSize},
    Panel, Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Stateful};
use std::path::Path;

#[derive(Clone, Copy)]
pub struct Stats {
    pub chars: u64,
    pub selected: u64,
    pub complete: bool,
    pub crlf: bool,
    pub indent: Option<(bool, usize)>,
    pub read_only: bool,
}
impl Stats {
    pub fn preview(text: &str, read_only: bool) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        Self {
            selected: 0,
            complete: true,
            chars: text.chars().count() as u64,
            crlf: text
                .split_once('\n')
                .is_some_and(|(line, _)| line.ends_with('\r')),
            indent: None,
            read_only,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Menu {
    Options,
    Notices,
}
const OPTIONS: [&str; 10] = [
    "statusPath",
    "statusCount",
    "statusPosition",
    "statusEol",
    "statusEncoding",
    "statusIndent",
    "statusLanguage",
    "statusTree",
    "statusBranch",
    "statusNotices",
];
#[derive(Default)]
pub(super) struct History {
    items: Vec<Notice>,
    next: usize,
}
#[derive(Clone)]
enum Destination {
    Git,
    Session(String),
    Job(usize),
}
struct Notice {
    id: usize,
    time: String,
    title: String,
    detail: String,
    error: bool,
    unread: bool,
    destination: Destination,
}
impl History {
    fn push(&mut self, title: String, detail: String, error: bool, destination: Destination) {
        self.next += 1;
        self.items.insert(
            0,
            Notice {
                id: self.next,
                time: chrono::Local::now().format("%H:%M").to_string(),
                title,
                detail: detail.chars().take(512).collect(),
                error,
                unread: true,
                destination,
            },
        );
        self.items.truncate(50);
    }
    pub(crate) fn git(&mut self, title: String, detail: String, error: bool) {
        self.push(title, detail, error, Destination::Git)
    }
    pub(crate) fn command(&mut self, title: String, detail: String, error: bool, uuid: String) {
        self.push(title, detail, error, Destination::Session(uuid))
    }
    pub(crate) fn job(&mut self, title: String, detail: String, error: bool, id: usize) {
        if !self
            .items
            .iter()
            .any(|n| matches!(n.destination,Destination::Job(old) if old==id))
        {
            self.push(title, detail, error, Destination::Job(id));
        }
    }
    fn unread(&self) -> bool {
        self.items.iter().any(|n| n.unread)
    }
}
fn writing_document(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        return matches!(
            ext.to_ascii_lowercase().as_str(),
            "txt" | "text" | "asc" | "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdx"
                | "adoc" | "asciidoc" | "ascdoc" | "rst" | "rest" | "tex" | "latex" | "ltx"
                | "typ" | "org" | "wiki" | "mediawiki" | "textile" | "fountain" | "journal" | "norg"
        );
    }
    path.file_name().and_then(|s| s.to_str()).is_some_and(|name| {
        matches!(
            name.to_ascii_uppercase().as_str(),
            "README" | "LICENSE" | "LICENCE" | "CHANGELOG" | "CONTRIBUTING" | "AUTHORS"
                | "NOTICE" | "TODO" | "COPYING" | "INSTALL" | "NEWS"
        )
    })
}

fn character_count(path: &Path, stats: Option<Stats>, preview: &Preview) -> Option<(&'static str, u64)> {
    if let Some(s) = stats {
        if s.selected > 0 {
            return Some(("statusSelectedCharacters", s.selected));
        }
        return (s.complete && writing_document(path)).then_some(("statusCharacters", s.chars));
    }
    // 仅使用后台解析出的正文，避免将格式标记或分页时重复的页眉计入。
    let count = match preview {
        Preview::Word(doc) => doc.body_chars,
        Preview::Office(_, Some(count)) => *count,
        _ => return None,
    };
    Some(("statusCharacters", count))
}

pub(super) fn tree_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
impl Workbench {
    pub(super) fn status_progress(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let t = self.theme;
        let running = self.chrome.docks.jobs.iter().rev().find(|job| {
            !job.stopped()
                && self
                    .terminal(job.id)
                    .is_some_and(|v| v.read(cx).status.running())
        });
        let (label, job) = if let Some(a) = self.tools.git_active.as_ref().filter(|a| a.writes()) {
            (self.t(a.label()), None)
        } else {
            let job = running?;
            (job.label().to_owned(), Some(job.id))
        };
        Some(
            row()
                .id("status-progress")
                .gap_1()
                .min_w_0()
                .max_w(px((width * 0.18).min(210.)))
                .text_color(t.accent)
                .child(symbol("clock", 14.))
                .child(div().truncate().child(format!("{label}…")))
                .tooltip(tip(label, t))
                .when_some(job, |d, id| {
                    d.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.chrome.docks.jobs.iter().any(|j| j.id == id) {
                                this.focus_job(id, cx);
                            }
                        }))
                })
                .into_any_element(),
        )
    }
    pub(super) fn status_items(
        &self,
        tab: &Tab,
        ed: Option<&Editor>,
        w: f32,
        cx: &Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let t = self.theme;
        let mut items = Vec::new();
        let visible = |key: &str| !self.project.model.hidden_status.contains(key);
        let mirror = self.editors.mirrors.contains_key(&tab.id);
        let stats = match (ed, &tab.preview) {
            (Some(editor), _) => editor.stats,
            (_, Preview::Markdown(_, _, stats)) => Some(*stats),
            _ => None,
        };
        let repo = self
            .tools
            .git
            .as_ref()
            .filter(|r| !r.root.as_os_str().is_empty() && visible("statusTree"));
        let room = w - if repo.is_some() { 120. } else { 0. };
        let mut label =
            |text: String| items.push(div().flex_shrink_0().child(text).into_any_element());
        if let Some(e) = ed.and_then(|e| e.error.clone()) {
            label(e)
        }
        if !mirror && room >= 720. && visible("statusCount") {
            if let Some((key, count)) = tab.path.as_deref().and_then(|path| {
                character_count(path, stats, &tab.preview)
            }) {
                label(self.t(key).replace("{{count}}", &count.to_string()));
            }
        }
        if let Some((line, col)) = ed
            .and_then(|e| e.position)
            .filter(|_| !mirror && visible("statusPosition"))
        {
            label(format!("{line}:{col}"));
        }
        if let Some(s) = stats.filter(|_| !mirror) {
            if room >= 800. && visible("statusEol") {
                label(if s.crlf { "CRLF" } else { "LF" }.to_owned())
            }
            if room >= 750. && visible("statusEncoding") {
                label("UTF-8".to_owned())
            }
            if let Some((spaces, size)) =
                s.indent.filter(|_| room >= 920. && visible("statusIndent"))
            {
                label(
                    self.t(if spaces { "statusSpaces" } else { "statusTabs" })
                        .replace("{{count}}", &size.to_string()),
                );
            }
        }
        if mirror
            || stats.is_some_and(|s| s.read_only)
            || matches!(tab.preview, Preview::Revision(..))
        {
            items.push(
                row()
                    .id("status-lock")
                    .child(symbol("status-lock", 14.))
                    .tooltip(tip(self.t("readOnly"), t))
                    .into_any_element(),
            );
        }
        if let Some(lang) = tab
            .path
            .as_deref()
            .and_then(crate::file_icons::language)
            .filter(|_| {
                (ed.is_some() || stats.is_some()) && room >= 590. && visible("statusLanguage")
            })
        {
            items.push(div().flex_shrink_0().child(lang).into_any_element());
        }
        if let Some(repo) = repo {
            let open = self.tree_picker_open();
            let name = if repo.worktrees.iter().any(|tree| tree.main && tree.path == repo.root) {
                self.t("statusMainTree")
            } else {
                tree_name(&repo.root)
            };
            items.push(
                row()
                    .id("status-tree")
                    .h(px(22.))
                    .px_1()
                    .rounded_md()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .gap_1()
                    .when(open, |d| d.bg(t.active))
                    .hover(move |s| s.bg(if open { t.active } else { t.hover }))
                    .child(symbol("files", 14.))
                    .when(w >= 810., |d| {
                        d.child(div().max_w(px(112.)).truncate().child(name))
                    })
                    .child(symbol(if open { "up" } else { "down" }, 11.))
                    .tooltip(tip(repo.root.display().to_string(), t))
                    .map(|d| self.menu_button(d, crate::shell::MenuTrigger::Worktrees, cx))
                    .into_any_element(),
            )
        }
        items
    }
    pub(super) fn status_bell(&self, cx: &Context<Self>) -> Stateful<Div> {
        let t = self.theme;
        ui::icon_button(t, "status-bell", ControlSize::IconSm, symbol("bell", 16.))
            .relative()
            .rounded_full()
            .when(
                matches!(self.chrome.menu, Some((Popup::Status(Menu::Notices), ..))),
                |d| d.bg(t.active),
            )
            .when(self.chrome.notices.unread(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(1.))
                        .top(px(1.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(t.accent),
                )
            })
            .tooltip(tip(self.t("statusNotices"), t))
            .on_click(
                cx.listener(|this, _, _, cx| this.popup(Popup::Status(Menu::Notices), 0., 0., cx)),
            )
    }
    pub(super) fn status_popup(
        &self,
        kind: Menu,
        x: f32,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let width = (match kind {
            Menu::Notices => 362f32,
            Menu::Options => 206.,
        })
        .min((w - 16.).max(1.));
        let max_h = (h - STATUS - 16.).clamp(1., 456.);
        let left = if kind == Menu::Notices {
            w - width - 8.
        } else {
            (x - width / 2.).min(w - width - 8.)
        }
        .max(4.);
        let mut menu = ui::popup_menu(t, "status-popup", width, max_h)
            .track_scroll(&self.chrome.menu_scroll)
            .bottom(px(STATUS + 5.))
            .left(px(left))
            .text_size(px(13.))
            .text_color(t.text);
        match kind {
            Menu::Options => {
                for key in OPTIONS {
                    let checked = !self.project.model.hidden_status.contains(key);
                    menu = menu.child(
                        ui::menu_item(t, key)
                            .flex_shrink_0()
                            .child(
                                div()
                                    .w(px(16.))
                                    .when(checked, |d| d.child(symbol("check", 14.))),
                            )
                            .child(self.t(key))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let hidden = &mut this.project.model.hidden_status;
                                if !hidden.remove(key) {
                                    hidden.insert(key.to_owned());
                                }
                                this.changed(cx);
                            })),
                    );
                }
                menu = menu.child(
                    ui::menu_item(t, "status-reset")
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(t.border)
                        .child(self.t("statusReset"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.project.model.hidden_status.clear();
                            this.chrome.menu = None;
                            this.changed(cx);
                        })),
                );
            }
            Menu::Notices => {
                let history = &self.chrome.notices;
                let mut head = row()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(t.border)
                    .child(div().pl_1().flex_1().child(self.t("statusNotices")));
                for (key, icon, enabled) in [
                    ("statusReadAll", "status-read", history.unread()),
                    ("statusClear", "trash", !history.items.is_empty()),
                    ("statusClose", "close", true),
                ] {
                    head = head.child(
                        ui::icon_button(t, key, ControlSize::IconSm, symbol(icon, 15.))
                            .tooltip(tip(self.t(key), t))
                            .when(!enabled, |d| d.opacity(0.4))
                            .when(enabled, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| {
                                    match key {
                                        "statusReadAll" => this
                                            .chrome
                                            .notices
                                            .items
                                            .iter_mut()
                                            .for_each(|n| n.unread = false),
                                        "statusClear" => this.chrome.notices.items.clear(),
                                        _ => this.chrome.menu = None,
                                    }
                                    cx.notify();
                                }))
                            }),
                    );
                }
                menu = menu.child(head);
                if history.items.is_empty() {
                    menu = menu.child(
                        row()
                            .justify_center()
                            .h(px(90.))
                            .text_color(t.muted)
                            .child(self.t("statusEmpty")),
                    );
                }
                let mut list = ui::col()
                    .id("status-list")
                    .max_h(px((max_h - 48.).max(1.)))
                    .overflow_y_scroll();
                for n in &history.items {
                    let id = n.id;
                    let target = n.destination.clone();
                    let action = match &target {
                        Destination::Git => self.t("statusGit"),
                        Destination::Job(id)
                            if !self.chrome.docks.jobs.iter().any(|j| j.id == *id) =>
                        {
                            String::new()
                        }
                        Destination::Session(uuid)
                            if !self
                                .project
                                .model
                                .sessions
                                .iter()
                                .any(|s| s.session_uuid == *uuid && !s.archived) =>
                        {
                            String::new()
                        }
                        _ => self.t("statusSession"),
                    };
                    list = list.child(
                        ui::col()
                            .id(("notice", id))
                            .flex_shrink_0()
                            .px_3()
                            .py_2()
                            .gap_1()
                            .cursor_pointer()
                            .hover(move |d| d.bg(t.hover))
                            .border_b_1()
                            .border_color(t.card_border)
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_color(if n.error { t.danger } else { t.muted })
                                            .child(symbol(
                                                if matches!(target, Destination::Git) {
                                                    "git"
                                                } else {
                                                    "terminal"
                                                },
                                                15.,
                                            )),
                                    )
                                    .child(div().truncate().child(n.title.clone()))
                                    .when(n.unread, |d| {
                                        d.child(div().size(px(6.)).rounded_full().bg(t.accent))
                                    })
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(t.muted)
                                            .child(n.time.clone()),
                                    ),
                            )
                            .when(!n.detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(t.muted)
                                        .truncate()
                                        .child(n.detail.clone()),
                                )
                            })
                            .when(!action.is_empty(), |d| {
                                d.child(div().text_size(px(12.)).text_color(t.accent).child(action))
                            })
                            .tooltip(tip(n.detail.clone(), t))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                if let Some(item) =
                                    this.chrome.notices.items.iter_mut().find(|n| n.id == id)
                                {
                                    item.unread = false;
                                }
                                this.chrome.menu = None;
                                match &target {
                                    Destination::Session(uuid) => this.open_notification(
                                        Target {
                                            project: crate::database::projects::key(
                                                &this.project.root,
                                            ),
                                            uuid: uuid.clone(),
                                        },
                                        w,
                                        cx,
                                    ),
                                    Destination::Job(id)
                                        if this.chrome.docks.jobs.iter().any(|j| j.id == *id) =>
                                    {
                                        this.focus_job(*id, cx)
                                    }
                                    Destination::Git
                                        if this.panel != Panel::Git
                                            || !this.project.model.sidebar
                                            || this.tools.page.is_some() =>
                                    {
                                        this.select_panel(Panel::Git, cx)
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            })),
                    );
                }
                menu = menu.child(list);
            }
        }
        menu
    }
}

#[test]
fn status_count_follows_selection_and_file_type() {
    let mut stats = Stats::preview("中文🦀", false);
    let count = |name: &str, s| character_count(Path::new(name), Some(s), &Preview::NativeText);
    stats.complete = false;
    assert_eq!(count("loading.txt", stats), None);
    stats.complete = true;
    for name in ["notes.MD", "a.Txt", "readme", "LICENCE", "a.typ", "a.norg"] {
        assert_eq!(count(name, stats), Some(("statusCharacters", 3)));
    }
    for name in [".gitignore", "README.rs", "a.toml", "a.log", "a.rtf", "a.csv", "a.unknown"] {
        assert_eq!(count(name, stats), None);
        stats.selected = 2;
        assert_eq!(count(name, stats), Some(("statusSelectedCharacters", 2)));
        stats.selected = 0;
        assert_eq!(count(name, stats), None);
    }
}

#[test]
fn preview_status_counts_scalars_and_excludes_bom() {
    let s = Stats::preview("\u{feff}中🦀\r\n", true);
    assert_eq!(s.chars, 4);
    assert!(s.read_only && s.crlf && s.indent.is_none());
    let lf = Stats::preview("a\nb", false);
    assert!(!lf.read_only && !lf.crlf);
}
#[test]
fn notifications_keep_latest_and_bound_detail() {
    let mut log = History::default();
    assert!(!log.unread());
    for i in 0..55 {
        log.git(i.to_string(), "中".repeat(600), false);
    }
    assert_eq!(log.items.len(), 50);
    assert_eq!(log.items[0].title, "54");
    assert_eq!(log.items[0].detail.chars().count(), 512);
    assert!(log.unread());
}
pub(super) async fn smoke(
    view: &gpui::Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    use crate::smoke::{drag, keys};
    use gpui::{point, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput};
    view.update(cx, |this, cx| {
        this.onboarding.hydrate(true);
        this.chrome.notices.git("Git".into(), "main".into(), false);
        cx.notify();
    });
    for step in 0..7 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(120))
            .await;
        window
            .update(cx, |_, w, cx| {
                let x = f32::from(w.viewport_size().width) - 25.;
                let y = f32::from(w.viewport_size().height) - STATUS / 2.;
                let top = f32::from(view.read(cx).chrome.menu_scroll.bounds().top());
                match step {
                    0 => drag(w, cx, x, y, 0., 0.),
                    1 => {
                        assert!(matches!(
                            view.read(cx).chrome.menu,
                            Some((Popup::Status(Menu::Notices), ..))
                        ));
                        assert!(top > 0.);
                        drag(w, cx, x - 58., top + 23., 0., 0.);
                    }
                    2 => {
                        assert!(!view.read(cx).chrome.notices.unread());
                        assert!(!view.read(cx).chrome.notices.items.is_empty());
                        drag(w, cx, x - 30., top + 23., 0., 0.);
                    }
                    3 => {
                        assert!(view.read(cx).chrome.notices.items.is_empty());
                        keys(w, cx, &["escape"]);
                    }
                    4 => {
                        let position = point(px(165.), px(y));
                        let button = MouseButton::Right;
                        w.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button,
                                position,
                                click_count: 1,
                                modifiers: Default::default(),
                                first_mouse: false,
                            }),
                            cx,
                        );
                        w.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position,
                                click_count: 1,
                                modifiers: Default::default(),
                            }),
                            cx,
                        );
                    }
                    5 => {
                        assert!(matches!(
                            view.read(cx).chrome.menu,
                            Some((Popup::Status(Menu::Options), ..))
                        ));
                        drag(w, cx, 165., top + 20., 0., 0.);
                    }
                    _ => {
                        assert!(view
                            .read(cx)
                            .project
                            .model
                            .hidden_status
                            .contains("statusPath"));
                        drag(w, cx, 165., top + 20., 0., 0.);
                        assert!(!view
                            .read(cx)
                            .project
                            .model
                            .hidden_status
                            .contains("statusPath"));
                        keys(w, cx, &["escape"]);
                        println!("STATUS_CENTER_OK");
                    }
                }
            })
            .expect("status window");
    }
}

pub(super) async fn smoke_markdown(
    view: &gpui::Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join("status.md");
    let text = concat!(
        "# 标题🦀\r\n\r\nbody\r\n\r\n",
        "| 编号 | 需求 | 难度 | 主要验收条件 |\r\n",
        "| ---: | --- | :---: | --- |\r\n",
        "| 1 | **任务分配** | ⭐⭐⭐ | 长文本应在同一列中自动换行，不能改变下一行的列宽。 |\r\n",
        "| 2 | 导出 | ⭐⭐⭐⭐⭐ | 测试空格和行内代码 `name`。 |\r\n",
        "\r\n- [ ] 核对任务\r\n",
    );
    std::fs::write(&path, text)?;
    view.update(cx, |this, cx| {
        this.switch(root, cx);
        this.project.preferences.display.markdown_source = false;
        this.file(path.clone(), cx);
    });
    for step in 0..3 {
        let mut ready = false;
        for _ in 0..70 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(75))
                .await;
            ready=view.update(cx,|this,_|{
 let m=&this.project.model;
 let tab=m.pane(m.active).tab();
 if step==1{
 return this.editors.open.get(&path).and_then(|e|e.stats).is_some_and(|s|s.chars==text.chars().count() as u64&&s.crlf&&s.indent.is_some());
 }
 !this.editors.open.contains_key(&path)&&matches!(&tab.preview,Preview::Markdown(_,_,s) if s.crlf && s.chars==text.chars().count() as u64 && !s.read_only)
 });
            if ready {
                break;
            }
        }
        assert!(ready, "markdown status step {step}");
        if step < 2 {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(125))
                .await;
            window.update(cx, |_, w, cx| {
                let x = f32::from(w.viewport_size().width) - 30.;
                crate::smoke::drag(w, cx, x, 58., 0., 0.);
            })?;
        }
    }
    // 从源码入口输入，再切换分栏，确认复用同一缓冲区并在保存后刷新预览。
    use krosna_native_editor::native::{control, EmbeddedAction};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::WindowsAndMessaging::{GetWindowRect, PostMessageW, WM_CHAR},
    };
    let tick = std::time::Duration::from_millis(75);
    view.update(cx, |this, cx| {
        this.project.language = 1;
        this.labels = crate::style::locale(1);
        cx.notify();
    });
    cx.background_executor().timer(tick * 3).await;
    let click_mode = |offset: f32, cx: &mut gpui::AsyncApp| {
        window.update(cx, |_, w, cx| {
            let x = f32::from(w.viewport_size().width) - offset;
            crate::smoke::drag(w, cx, x, 58., 0., 0.);
        })
    };
    click_mode(150., cx)?;
    let mut handle = None;
    for _ in 0..70 {
        cx.background_executor().timer(tick).await;
        handle = view.update(cx, |v, _| {
            v.editors
                .open
                .get(&path)
                .filter(|ed| ed.position.is_some())
                .and_then(|ed| ed.hwnd)
        });
        if handle.is_some() {
            break;
        }
    }
    let hwnd = handle.ok_or("Markdown source editor missing")?;
    let width = || -> windows::core::Result<i32> {
        let mut rect = RECT::default();
        unsafe { GetWindowRect(HWND(hwnd as _), &mut rect)? };
        Ok(rect.right - rect.left)
    };
    let full_width = width()?;
    unsafe { PostMessageW(HWND(hwnd as _), WM_CHAR, WPARAM('X' as usize), LPARAM(1))? };
    for _ in 0..40 {
        cx.background_executor().timer(tick).await;
        if crate::editor::dirty_file(&path) {
            break;
        }
    }
    assert!(crate::editor::dirty_file(&path));
    click_mode(80., cx)?;
    cx.background_executor().timer(tick * 3).await;
    assert!(
        (width()? * 2 - full_width).abs() < 6,
        "Markdown split width"
    );
    assert!(crate::editor::dirty_file(&path));
    let mut live = false;
    for _ in 0..40 {
        cx.background_executor().timer(tick).await;
        live = view.update(cx, |this, _| this.editors.open.get(&path)
            .and_then(|editor| editor.markdown_live.as_ref())
            .is_some_and(|(source, _)| source.contains('X')));
        if live { break }
    }
    assert!(live, "unsaved Markdown split preview");
    assert_eq!(std::fs::read_to_string(&path)?, text);
    control(hwnd, EmbeddedAction::Save)?;
    for _ in 0..70 {
        cx.background_executor().timer(tick).await;
        if view.update(cx, |v, _| {
            let m = &v.project.model;
            matches!(&m.pane(m.active).tab().preview, Preview::Markdown(raw, _, _) if raw.contains('X'))
        }) {
            break;
        }
    }
    let saved = std::fs::read_to_string(&path)?;
    assert_eq!(saved.replace('X', ""), text);
    assert!(saved.contains('X'));
    view.update(cx, |v, _| {
        let m = &v.project.model;
        assert!(matches!(&m.pane(m.active).tab().preview, Preview::Markdown(raw, _, _) if raw.as_ref() == saved));
    });
    let offset = saved.find("[ ]").ok_or("Missing Markdown task")? as u64 + 1;
    control(hwnd, EmbeddedAction::MarkdownToggle {
        offset, checked: false, expected: saved.clone(),
    })?;
    let mut checked = false;
    for _ in 0..40 {
        cx.background_executor().timer(tick).await;
        checked = view.update(cx, |this, _| this.editors.open.get(&path)
            .and_then(|editor| editor.markdown_live.as_ref())
            .is_some_and(|(source, _)| source.contains("[x] 核对任务")));
        if checked { break; }
    }
    assert!(checked, "Markdown task toggles in the editor buffer");
    assert_eq!(std::fs::read_to_string(&path)?, saved);
    control(hwnd, EmbeddedAction::Save)?;
    for _ in 0..40 {
        cx.background_executor().timer(tick).await;
        if std::fs::read_to_string(&path)?.contains("[x] 核对任务") { break; }
    }
    assert!(std::fs::read_to_string(&path)?.contains("[x] 核对任务"));
    click_mode(30., cx)?;
    for _ in 0..40 {
        cx.background_executor().timer(tick).await;
        if view.update(cx, |v, _| !v.editors.open.contains_key(&path)) {
            break;
        }
    }
    assert!(view.update(cx, |v, _| !v.editors.open.contains_key(&path)));
    println!("STATUS_MARKDOWN_OK");
    Ok(())
}
