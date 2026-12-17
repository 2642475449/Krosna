use super::{git, icons, layout::*, model::Agent, style::*, Panel, Workbench};
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{canvas, div, prelude::*, px, Context, Div, MouseButton, Window, WindowControlArea};
use std::sync::LazyLock;
struct Tip(String, Theme);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .shadow_md()
            .bg(self.1.panel)
            .text_color(self.1.text)
            .border_1()
            .border_color(self.1.card_border)
            .font_family(UI)
            .text_size(px(12.))
            .px_2()
            .py_1()
            .child(self.0.clone())
    }
}
pub(super) fn tip(
    label: String,
    t: Theme,
) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView {
    move |_, cx| cx.new(|_| Tip(label.clone(), t)).into()
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Popup {
    File,
    Branches,
    Prefs,
    Palette,
    Language,
    Projects,
    New,
    Tab(usize, usize),
}
#[derive(Default)]
pub(super) struct Chrome {
    pub project_form: Option<crate::projects::Form>,
    pub file_target: Option<(std::path::PathBuf, bool)>,
    pub expanded: std::collections::BTreeSet<std::path::PathBuf>,
    pub launch: Option<crate::launch::Launcher>,
    pub docks: super::docks::Docks,
    pub quick: Option<super::quick_find::QuickFind>,
    pub menu: Option<(Popup, f32, f32)>,
}
fn row() -> Div {
    div().flex().flex_none().items_center()
}
pub(super) static LOGO: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!("../../../../src-tauri/icons/64x64.png"))
    )
});

pub(crate) fn bitmap(source: impl Into<String>, side: f32) -> impl IntoElement {
    let source = source.into();
    canvas(
        |_, _, _| (),
        move |rect, _, window, _| {
            let pixels = (side * window.scale_factor()).round() as u32;
            let color: u32 = window.text_style().color.to_rgb().into();
            if let Some(icon) = icons::control_icon(&source, pixels, color) {
                let _ = window.paint_image(rect, rect, px(0.).into(), icon, 0, false);
            }
        },
    )
    .size(px(side))
    .flex_none()
}
// 与 WorkbenchEmptyArtwork 的终端插画共享几何尺寸，颜色取当前原生主题。
pub(super) fn empty_art(t: Theme) -> impl IntoElement {
    let color = |c: gpui::Rgba| u32::from(c) >> 8;
    let muted = color(t.muted);
    let surface = color(t.app);
    bitmap(
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -16 112 112" fill="none">
 <ellipse cx="56" cy="69" rx="35" ry="3" fill="#{muted:06x}" opacity=".1"/>
 <circle cx="91" cy="21" r="3" fill="currentColor"/>
 <path d="M18 21v8m-4-4h8" stroke="currentColor"/>
 <rect x="23" y="16" width="66" height="47" rx="7" stroke="#{muted:06x}" fill="#{surface:06x}"/>
 <path d="M23 27h66" stroke="#{muted:06x}" opacity=".25"/>
 <circle cx="31" cy="22" r="1.5" fill="currentColor"/><circle cx="37" cy="22" r="1.5" fill="#{muted:06x}"/>
 <path d="m36 38 6 6-6 6m14 0h14" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>
 </svg>"##
        ),
        104.,
    )
}
pub(super) fn symbol(key: &str, side: f32) -> impl IntoElement {
    let artwork = match key {
        "sessions" => {
            r#"<rect x="3" y="4.5" width="18" height="15" rx="3"/><path d="m7 9 3 3-3 3M13 15h4"/>"#
        }
        "files" => {
            r#"<path d="M3.5 17.5V6.8A1.8 1.8 0 0 1 5.3 5H10l2 2h6.7a1.8 1.8 0 0 1 1.8 1.8v10.4a1.8 1.8 0 0 1-1.8 1.8H5.3a1.8 1.8 0 0 1-1.8-1.8ZM4 9.5h16"/>"#
        }
        "git" => {
            r#"<path d="M7 8v8M17 8v1.5c0 3-10 2-10 5"/><circle cx="7" cy="5.5" r="2.5"/><circle cx="7" cy="18.5" r="2.5"/><circle cx="17" cy="5.5" r="2.5"/>"#
        }
        "search" => r#"<circle cx="10" cy="10" r="6"/><path d="m15 15 6 6"/>"#,
        "split" => {
            r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16m3-11v6"/>"#
        }
        "run" => r#"<circle cx="12" cy="12" r="9"/><path d="m10 8 6 4-6 4z"/>"#,
        "play" => r#"<path fill="currentColor" d="M6 3l14 9L6 21z"/>"#,
        "settings" => {
            r#"<circle cx="12" cy="12" r="3.3"/><path d="m10 2-.7 2.5-2 1.2-2.5-.6-2.1 3.6 1.8 2v2.6l-1.8 2 2.1 3.6 2.5-.6 2 1.2L10 22h4l.7-2.5 2-1.2 2.5.6 2.1-3.6-1.8-2v-2.6l1.8-2-2.1-3.6-2.5.6-2-1.2L14 2Z"/>"#
        }
        "create-folder" => r#"<path d="M2 20V5h8l3 3h9v12zM12 11v6m-3-3h6"/>"#,
        "edit-icon" => r#"<path d="M3 21h18M5 16l1-4L17 1l4 4L10 16l-5 1zM14 4l4 4"/>"#,
        "right" => r#"<path d="m9 5 7 7-7 7"/>"#,
        "check" => r#"<path d="m4 12 6 6L21 5"/>"#,
        "trash" => r#"<path d="M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7"/>"#,
        "down" => r#"<path d="m5 9 7 7 7-7"/>"#,
        "close" => r#"<path d="M5 5l14 14M5 19 19 5"/>"#,
        "min" => r#"<path d="M4 12h16"/>"#,
        "max" => r#"<rect x="4" y="4" width="16" height="16"/>"#,
        "restore" => r#"<path d="M7 4h13v13M4 7h13v13H4z"/>"#,
        "file" => r#"<path d="M6 2h8l5 5v15H6ZM14 2v6h5"/>"#,
        _ => r#"<path d="M12 4v16M4 12h16"/>"#,
    };
    bitmap(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{artwork}</svg>"#
        ),
        side,
    )
}
pub(super) fn agent_icon(agent: Agent) -> impl IntoElement {
    macro_rules! svg {
        ($name:literal) => {
            include_str!(concat!("../../../../public/agents/", $name, ".svg"))
        };
    }
    let source = match agent {
        Agent::PowerShell => svg!("powershell"),
        Agent::Cmd => svg!("cmd"),
        Agent::Codex => svg!("codex"),
        Agent::Claude => svg!("claude"),
        Agent::Pi => svg!("pi"),
        Agent::Qoder => svg!("qoder"),
        Agent::Grok => svg!("grok"),
        Agent::OpenCode => svg!("opencode"),
        Agent::Antigravity => svg!("antigravity"),
    };
    let mut svg = source[source.find("<svg").unwrap_or(0)..].to_owned();
    if let (Some(start), Some(end)) = (svg.find("<style>"), svg.find("</style>")) {
        svg.replace_range(start..end + 8, "");
    }
    bitmap(svg, 16.)
}
impl Workbench {
    pub(super) fn refresh_chrome(&mut self, cx: &mut Context<Self>) {
        self.git_run(git::Action::Refresh, cx);
    }
    pub(super) fn popup(&mut self, menu: Popup, x: f32, y: f32, cx: &mut Context<Self>) {
        if menu == Popup::Projects {
            self.flush();
            self.refresh_recent(cx);
        }
        self.chrome.menu = Some((menu, x, y));
        self.hover = None;
        cx.notify();
    }
    pub(super) fn start_agent(&mut self, agent: Agent, cx: &mut Context<Self>) {
        self.tools.page = None;
        self.chrome.docks.focus = None;
        self.chrome.menu = None;
        let cwd = if matches!(agent, Agent::PowerShell | Agent::Cmd) {
            self.project.dir.clone()
        } else {
            self.project.root.clone()
        };
        let id = self.project.model.create_session(agent, cwd);
        self.launch(id, cx);
        self.changed(cx);
    }
    pub(super) fn shell_header(&self, w: &Window, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let sep = || div().h(px(16.)).w(px(1.)).mx(px(12.)).bg(t.border);
        let btn = |id: &'static str| {
            row()
                .id(id)
                .rounded_md()
                .cursor_pointer()
                .h(px(30.))
                .justify_center()
                .gap_2()
                .hover(move |s| s.bg(t.hover))
        };
        let project = self
            .project
            .root
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut bar = row()
            .w_full()
            .h(px(TITLE))
            .pl(px(16.))
            .text_size(px(12.))
            .text_color(t.muted)
            .child(bitmap(LOGO.as_str(), 16.))
            .child(
                div()
                    .mx_2()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Krosna"),
            )
            .child(sep())
            .child(
                btn("project-switch")
                    .when(self.chrome.menu.is_none(), |d| {
                        d.tooltip(tip(self.t("projects"), t))
                    })
                    .px_2()
                    .child(self.project_icon(&self.project.root, 24.))
                    .child(
                        div()
                            .max_w(px(if f32::from(w.viewport_size().width) < 960. {
                                86.
                            } else {
                                150.
                            }))
                            .truncate()
                            .text_color(t.text)
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(project),
                    )
                    .child(symbol("down", 12.))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.popup(Popup::Projects, 108., TITLE, cx)),
                    ),
            )
            .child(sep())
            .child(
                btn("find-project")
                    .when(self.chrome.quick.is_none(), |d| {
                        d.tooltip(tip(self.t("quickFind"), t))
                    })
                    .w(px(168.))
                    .px_2()
                    .justify_start()
                    .border_1()
                    .border_color(t.border)
                    .bg(t.panel)
                    .child(symbol("search", 14.))
                    .child(self.t("quickFind"))
                    .on_click(cx.listener(|this, _, _, cx| this.quick_open(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            );
        let first = self.project.preferences.commands.first().cloned();
        let title = first.clone().unwrap_or_else(|| self.t("commands"));
        bar = bar
            .child(
                btn("quick")
                    .tooltip(tip(self.t("commands"), t))
                    .px_1()
                    .child(symbol("sessions", 14.))
                    .child(div().truncate().max_w(px(86.)).child(title))
                    .child(symbol("down", 11.))
                    .on_click(cx.listener(|this, _, _, cx| this.action(Command::Commands, cx))),
            )
            .child(
                btn("play")
                    .tooltip(tip(self.t("runCommand"), t))
                    .w(px(30.))
                    .text_color(t.green)
                    .child(symbol("play", 13.))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(text) = first.clone() {
                            this.run_prompt(text, w, cx)
                        } else {
                            this.action(Command::Commands, cx)
                        }
                    })),
            )
            .child(
                btn("split-right")
                    .tooltip(tip(self.t("toggleDock"), t))
                    .w(px(40.))
                    .mr_1()
                    .child(symbol("split", 15.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.page = None;
                        this.chrome.docks.toggle(0);
                        cx.notify();
                    })),
            );
        for (area, key) in [
            (WindowControlArea::Min, "min"),
            (
                WindowControlArea::Max,
                if w.is_maximized() { "restore" } else { "max" },
            ),
            (WindowControlArea::Close, "close"),
        ] {
            bar = bar.child(
                row()
                    .w(px(40.))
                    .h_full()
                    .justify_center()
                    .window_control_area(area)
                    .hover(move |s| s.bg(t.hover))
                    .child(symbol(key, 14.)),
            );
        }
        bar
    }
    fn select_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        let m = &mut self.project.model;
        m.sidebar = self.tools.page.is_some() || !m.sidebar || self.panel != panel;
        self.tools.page = None;
        self.panel = panel;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        if panel == Panel::Git && m.sidebar {
            self.refresh_chrome(cx);
        }
        self.changed(cx);
    }
    pub(super) fn rail(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let repo = self.tools.git.as_ref();
        let mut rail = div()
            .absolute()
            .left_0()
            .top(px(TITLE))
            .bottom(px(STATUS))
            .w(px(RAIL))
            .flex()
            .flex_col()
            .items_center()
            .pt_2()
            .gap(px(6.));
        for (key, section, cmd) in [
            ("sessions", Some(Panel::Sessions), Command::Sessions),
            ("files", Some(Panel::Files), Command::Sidebar),
            ("git", Some(Panel::Git), Command::Git),
            ("run", None, Command::NewTerminal),
            ("settings", None, Command::Settings),
        ] {
            if key == "run" {
                rail = rail.child(div().flex_1());
            }
            let active = if key == "run" {
                self.chrome.docks.open[1]
            } else if let Some(page) = self.tools.page {
                page == cmd
            } else {
                self.project.model.sidebar && section == Some(self.panel)
            };
            let hint = self.t(if key == "run" { "runnerTitle" } else { key });
            let mut button = row()
                .id(key)
                .relative()
                .justify_center()
                .size(px(40.))
                .rounded_md()
                .cursor_pointer()
                .text_color(if active { t.accent } else { t.muted })
                .when(active, |d| d.bg(t.active).border_1().border_color(t.border))
                .hover(move |s| s.bg(t.hover))
                .child(symbol(key, 22.))
                .when(!active, |d| d.tooltip(tip(hint, t)))
                .on_click(cx.listener(move |this, _, w, cx| {
                    if key == "settings" {
                        this.popup(
                            Popup::Prefs,
                            54.,
                            f32::from(w.viewport_size().height) - STATUS,
                            cx,
                        )
                    } else if key == "run" {
                        this.tools.page = None;
                        this.chrome.docks.toggle(1);
                        cx.notify();
                    } else if let Some(p) = section {
                        this.select_panel(p, cx)
                    } else {
                        this.action(cmd, cx)
                    }
                }));
            if key == "git" {
                if let Some(repo) = repo {
                    let count = repo.changed_files;
                    if count > 0 {
                        button = button.child(
                            row()
                                .absolute()
                                .right_0()
                                .bottom_0()
                                .justify_center()
                                .h(px(17.))
                                .min_w(px(17.))
                                .px_1()
                                .rounded_full()
                                .bg(t.accent)
                                .text_color(t.on_primary)
                                .border_2()
                                .border_color(t.panel)
                                .text_size(px(10.))
                                .child(count.to_string()),
                        );
                    }
                }
            }
            rail = rail.child(button);
        }
        rail
    }
}

impl Workbench {
    pub(super) fn overlay(&self, root: Div, w: f32, h: f32, cx: &Context<Self>) -> Div {
        if let Some(form) = &self.chrome.project_form {
            return self.project_modal(form, root, w, h, cx);
        }
        if let Some(l) = &self.chrome.launch {
            return self.launch_modal(l, root, w, h, cx);
        }
        if let Some(q) = &self.chrome.quick {
            return self.find_modal(q, root, w, h, cx);
        }
        let Some((kind, x, y)) = self.chrome.menu else {
            return root;
        };
        let t = self.theme;
        let width = if kind == Popup::Projects {
            360f32.min((w - 12.).max(1.))
        } else if kind == Popup::Branches {
            320.
        } else {
            220.
        };
        let height = match kind {
            Popup::Branches => 368.,
            Popup::Prefs => 110.,
            Popup::Language | Popup::Palette => 150.,
            Popup::New => 344.,
            Popup::Projects => (h - y - 8.).clamp(80., 580.),
            Popup::File => 204.,
            Popup::Tab(..) => 208.,
        };
        let item = |id: &'static str| {
            row()
                .id(id)
                .w_full()
                .h(px(31.))
                .px_2()
                .gap_2()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
        };
        let top = if matches!(kind, Popup::Prefs | Popup::Language | Popup::Palette) {
            y - height
        } else {
            y
        };
        let mut menu = div()
            .absolute()
            .left(px(x.min(w - width - 6.).max(4.)))
            .top(px(top.min(h - height - 6.).max(4.)))
            .w(px(width))
            .max_h(px(height))
            .rounded_lg()
            .shadow_lg()
            .bg(t.panel)
            .border_1()
            .border_color(t.card_border)
            .p_1()
            .id("panel-menu")
            .overflow_y_scroll()
            .occlude();
        match kind {
            Popup::Prefs => {
                for (key, next, glyph) in [
                    ("theme", Some(Popup::Palette), "\u{e790}"),
                    ("language", Some(Popup::Language), "\u{e774}"),
                    ("settings", None, "\u{e713}"),
                ] {
                    let text = if next.is_none() {
                        self.t("settings")
                    } else {
                        self.labels["prefs"]["quickMenu"][key]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned()
                    };
                    menu = menu.child(
                        item(key)
                            .child(div().font_family(crate::style::ICON).child(glyph))
                            .child(div().flex_1().child(text))
                            .child(if next.is_some() { "›" } else { "Ctrl+," })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(next) = next {
                                    this.popup(next, x, y, cx)
                                } else {
                                    this.action(Command::Settings, cx)
                                }
                            })),
                    );
                }
            }
            Popup::Palette | Popup::Language => {
                let palette = kind == Popup::Palette;
                for (i, key) in (if palette {
                    &crate::style::THEMES[..]
                } else {
                    &["日本語", "简体中文", "English"][..]
                })
                .iter()
                .copied()
                .enumerate()
                {
                    let selected = if palette {
                        self.project.palette
                    } else {
                        self.project.language
                    } == i;
                    let text = if palette {
                        self.labels["prefs"]["theme"][key]["label"]
                            .as_str()
                            .unwrap_or(key)
                            .to_owned()
                    } else {
                        key.to_owned()
                    };
                    menu = menu.child(
                        item(key)
                            .when(selected, |d| d.bg(t.active))
                            .child(text)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if palette {
                                    this.project.palette = i;
                                } else {
                                    this.project.language = i;
                                }
                                this.chrome.menu = None;
                                this.update_theme(cx);
                            })),
                    );
                }
            }
            Popup::Projects => {
                menu = menu.p_0().child(self.project_menu(cx));
            }
            Popup::New => {
                for (i, a) in Agent::ALL[7..]
                    .iter()
                    .chain(&Agent::ALL[..7])
                    .copied()
                    .enumerate()
                {
                    if i == 0 || i == 2 {
                        menu =
                            menu.child(
                                row().h(px(24.)).px_2().text_xs().text_color(t.muted).child(
                                    self.t(if i == 0 { "terminalMenu" } else { "agentMenu" }),
                                ),
                            );
                    }
                    menu = menu.child(
                        item(a.name())
                            .child(agent_icon(a))
                            .child(a.name())
                            .on_click(cx.listener(move |this, _, _, cx| this.start_agent(a, cx))),
                    );
                }
            }
            Popup::Branches => {
                menu = menu.child(
                    item("create-branch")
                        .child(symbol("plus", 14.))
                        .child(self.t("createBranch"))
                        .on_click(cx.listener(|this, _, _, cx| this.branch_manager(cx))),
                );
                if let Some(repo) = &self.tools.git {
                    for (i, name) in repo.branches.iter().enumerate() {
                        let selected = repo.branch == *name;
                        let branch = name.clone();
                        menu = menu.child(
                            row()
                                .id(("checkout", i))
                                .h(px(31.))
                                .w_full()
                                .gap_2()
                                .px_2()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(move |s| s.bg(t.hover))
                                .when(selected, |d| d.bg(t.active))
                                .child(symbol("git", 14.))
                                .child(div().flex_1().truncate().child(name.clone()))
                                .when(selected, |d| d.child("✓"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.chrome.menu = None;
                                    cx.notify();
                                    if !selected {
                                        this.git_confirm(
                                            git::Action::Switch(branch.clone()),
                                            branch.clone(),
                                            w,
                                            cx,
                                        );
                                    }
                                })),
                        );
                    }
                }
            }
            Popup::File => {
                let Some((path, folder)) = &self.chrome.file_target else {
                    return root;
                };
                for (key, glyph) in [
                    ("open", "\u{e8e5}"),
                    ("editFile", "\u{e70f}"),
                    ("reveal", "\u{e8b7}"),
                    ("newTerminal", "\u{e756}"),
                    ("copyPath", "\u{e8c8}"),
                    ("copyRelativePath", "\u{e71b}"),
                ] {
                    if *folder && matches!(key, "open" | "editFile") {
                        continue;
                    }
                    let target = path.clone();
                    let is_dir = *folder;
                    menu = menu.child(
                        item(key)
                            .child(div().font_family(ICON).child(glyph))
                            .child(self.t(key))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.chrome.menu = None;
                                match key {
                                    "open" => this.file(target.clone(), cx),
                                    "editFile" => this.edit(target.clone(), 1, w, cx),
                                    "reveal" => cx.reveal_path(&target),
                                    "newTerminal" => {
                                        let dir = if is_dir {
                                            target.clone()
                                        } else {
                                            target
                                                .parent()
                                                .unwrap_or(&this.project.root)
                                                .to_path_buf()
                                        };
                                        if let Ok(dir) =
                                            crate::model::inside(&this.project.root, &dir)
                                        {
                                            let id = this
                                                .project
                                                .model
                                                .create_session(Agent::PowerShell, dir);
                                            this.tools.page = None;
                                            this.tools.inline_diff = false;
                                            this.chrome.docks.focus = None;
                                            this.launch(id, cx);
                                            this.changed(cx);
                                        }
                                    }
                                    _ => {
                                        let path = if key == "copyRelativePath" {
                                            target
                                                .strip_prefix(&this.project.root)
                                                .unwrap_or(&target)
                                        } else {
                                            &target
                                        };
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            path.to_string_lossy().to_string(),
                                        ));
                                    }
                                }
                                cx.notify()
                            })),
                    );
                }
            }
            Popup::Tab(id, index) => {
                for cmd in [
                    Command::New,
                    Command::Split(Axis::X),
                    Command::Split(Axis::Y),
                    Command::Close,
                ] {
                    let (key, shortcut, glyph) = cmd.info();
                    menu = menu.child(
                        item(key)
                            .child(div().font_family(ICON).child(glyph))
                            .child(div().flex_1().child(self.t(key)))
                            .child(div().text_xs().text_color(t.muted).child(shortcut))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.project.model.select(id, index);
                                this.action(cmd, cx);
                            })),
                    );
                }
                if let Some(session) = self.project.model.pane(id).tabs[index].session {
                    for archive in [false, true] {
                        let key = if archive { "archive" } else { "stop" };
                        menu = menu.child(item(key).child(self.t(key)).on_click(cx.listener(
                            move |this, _, w, cx| {
                                this.chrome.menu = None;
                                this.stop_terminal(session, archive, w, cx);
                                cx.notify();
                            },
                        )));
                    }
                }
            }
        }
        root.child(div().absolute().inset_0().occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.menu = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(menu)
    }
}
