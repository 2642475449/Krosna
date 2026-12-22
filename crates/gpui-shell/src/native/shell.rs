use super::{
    git, icons,
    layout::*,
    model::Agent,
    style::*,
    ui::{self, row},
    Panel, Workbench,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{canvas, div, prelude::*, px, Context, Div, MouseButton, Window, WindowControlArea};
use std::sync::LazyLock;
pub(super) use ui::tooltip as tip;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Popup {
    Voice,
    File,
    Commit,
    Branches { above_status: bool },
    CommitProfiles,
    Prefs(crate::quick_settings::Menu),
    Projects,
    AuxAdd,
    AuxOverflow,
    AuxTab(usize),
    New,
    Session(usize),
    Tab(usize, usize),
}

const MENU_ITEM_HEIGHT: f32 = ui::tokens::MENU_ITEM_H;
pub(super) const MENU_CHROME_VERTICAL: f32 = 10.;
const BRANCH_MENU_MAX_HEIGHT: f32 = 368.;
enum Dialog {
    Close(bool),
    Confirm(crate::confirm::ConfirmView),
    Command(crate::quick_commands::Popup),
    Project(crate::projects::Form),
    Launch(crate::launch::Launcher),
    Find(crate::quick_find::FindView),
}

#[derive(Clone, Copy)]
pub(crate) enum MenuTrigger {
    Projects,
    Settings,
    AuxAdd(f32),
    AuxOverflow(f32),
    Commands,
    New(usize, f32),
    Branches(bool),
    Profiles,
}

type MenuRegions = std::rc::Rc<std::cell::RefCell<Vec<(gpui::Bounds<gpui::Pixels>, MenuTrigger)>>>;

#[derive(Default)]
pub(super) struct Chrome {
    dialog: ui::motion::DialogFade<Dialog>,
    pub search_fade: ui::motion::MenuFade<()>,
    pub side_fade: ui::motion::MenuFade<Panel>,
    pub side_rect: Option<Rect>,
    pub links: crate::terminal_links::State,
    pub checking_update: bool,
    pub update_notice: Option<(String, gpui::Task<()>)>,
    pub commands: super::quick_commands::Commands,
    pub project_form: Option<crate::projects::Form>,
    pub diff_state: std::collections::HashMap<usize, super::diff::Position>,
    pub files: super::explorer::Selection,
    pub file_clip: Option<(Vec<std::path::PathBuf>, bool)>,
    pub file_busy: bool,
    pub file_header_hovered: bool,
    pub file_target: Option<(std::path::PathBuf, bool)>,
    pub tree_scroll: gpui::UniformListScrollHandle,
    pub reveal: Option<std::path::PathBuf>,
    pub ignored: std::collections::HashSet<std::path::PathBuf>,
    pub expanded: std::collections::BTreeSet<std::path::PathBuf>,
    pub launch: Option<crate::launch::Launcher>,
    pub docks: super::docks::Docks,
    pub quick: Option<super::quick_find::QuickFind>,
    pub close_dialog: Option<bool>,
    pub confirm: Option<crate::confirm::ConfirmDialog>,
    pub session_menu_index: Option<usize>,
    pub menu: Option<(Popup, f32, f32)>,
    pub menu_regions: MenuRegions,
    pub menu_fade: ui::motion::MenuFade<(Popup, f32, f32)>,
    pub dropdown: ui::motion::MenuFade<&'static str>,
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
        "back" => r#"<path d="M20 12H4m7-7-7 7 7 7"/>"#,
        "warning" => r#"<path d="M12 3 2 21h20L12 3Zm0 6v5m0 3v.5"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6m0-10v.5"/>"#,
        "globe" => {
            r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18M5 7h14M5 17h14"/>"#
        }
        "bell" => r#"<path d="M4 17h16l-2-4V9a6 6 0 0 0-12 0v4zM10 20h4"/>"#,
        "voice" => {
            r#"<rect x="9" y="2" width="6" height="13" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v4"/>"#
        }
        "bolt" => r#"<path d="M10 3h9l-6 7h6L5 22l5-10H5Z"/>"#,
        "pet" => r#"<circle cx="12" cy="12" r="9"/><path d="M8 10h1m6 0h1m-8 4q4 5 8 0"/>"#,
        "robot" => {
            r#"<rect x="4" y="5" width="16" height="14" rx="2"/><path d="M8 10h1m6 0h1m-6 5h4M12 5V2M2 21h20"/>"#
        }
        "paste" => r#"<rect x="8" y="2" width="8" height="5" rx="1.5"/><path d="M8 4H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2h-2M8 12h8m-8 4h5"/>"#,
        "selectViewport" => r#"<path d="M3 8V5a2 2 0 0 1 2-2h3m8 0h3a2 2 0 0 1 2 2v3m0 8v3a2 2 0 0 1-2 2h-3m-8 0H5a2 2 0 0 1-2-2v-3M7 9h10M7 13h10M7 17h6"/>"#,
        "copy" => r#"<rect x="8" y="8" width="12" height="14" rx="1"/><path d="M5 17H3V2h12v3"/>"#,
        "users" => r#"<circle cx="9" cy="8" r="4"/><path d="M2 21a7 7 0 0 1 14 0m0-17a4 4 0 0 1 0 8m2 2a7 7 0 0 1 4 7"/>"#,
        "shop" => r#"<path d="M4 10v10h16V10M3 9l2-5h14l2 5M3 9a3 3 0 0 0 6 0 3 3 0 0 0 6 0 3 3 0 0 0 6 0ZM9 20v-5h6v5"/>"#,
        "grid" => r#"<path d="M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z"/>"#,
        "hook" => r#"<path d="M5 4v11a6 6 0 0 0 12 0V9l-4 4m4-4 4 4"/>"#,
        "server" => r#"<path d="M4 3h16v18H4zM4 9h16M4 15h16M7 6h1m-1 6h1m-1 6h1"/>"#,
        "shield" => r#"<path d="m12 2 9 4v7l-9 9-9-9V6zM8 12l3 3 5-6"/>"#,
        "archive" => r#"<path d="M3 5h18v4H3zM5 9v11h14V9M10 13h4"/>"#,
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
        "wrap-log" => r#"<path d="M3 5h18M3 11h14a4 4 0 0 1 0 8h-5m3-3-3 3 3 3M3 17h4"/>"#,
        "follow-log" => r#"<path d="M12 2v14m-5-5 5 5 5-5M3 21h18"/>"#,
        "stop-run" => r#"<circle cx="12" cy="12" r="9"/><path d="M6 6l12 12"/>"#,
        "notification-volume" => r#"<path d="M11 4 5 9H2v6h3l6 5zM15 9a4 4 0 0 1 0 6m3-9a8 8 0 0 1 0 12"/>"#,
        "notification-preview" => r#"<circle cx="12" cy="12" r="10"/><path d="M10 8l6 4-6 4z"/>"#,
        "play" => r#"<path fill="currentColor" d="M6 3l14 9L6 21z"/>"#,
        "sun" => {
            r#"<circle cx="12" cy="12" r="5"/><path d="M12 1v3m0 16v3M1 12h3m16 0h3M4 4l2 2m12 12 2 2M4 20l2-2M18 6l2-2"/>"#
        }
        "moon" => r#"<path d="M21 13A9 9 0 1 1 11 3a7 7 0 0 0 10 10Z"/>"#,
        "monitor" => {
            r#"<rect x="2" y="4" width="20" height="14" rx="2"/><path d="M12 18v4m-5 0h10"/>"#
        }
        "settings" => {
            r#"<circle cx="12" cy="12" r="3.3"/><path d="m10 2-.7 2.5-2 1.2-2.5-.6-2.1 3.6 1.8 2v2.6l-1.8 2 2.1 3.6 2.5-.6 2 1.2L10 22h4l.7-2.5 2-1.2 2.5.6 2.1-3.6-1.8-2v-2.6l1.8-2-2.1-3.6-2.5.6-2-1.2L14 2Z"/>"#
        }
        "create-folder" => r#"<path d="M2 20V5h8l3 3h9v12zM12 11v6m-3-3h6"/>"#,
        "open-session" => r#"<path d="M20 5v9H4m5-5-5 5 5 5"/>"#,
        "open-folder" => r#"<path d="M3 18V5h7l3 3h7v3M3 19l3-8h16l-3 8z"/>"#,
        "edit-icon" => r#"<path d="M3 21h18M5 16l1-4L17 1l4 4L10 16l-5 1zM14 4l4 4"/>"#,
        "right" => r#"<path d="m9 5 7 7-7 7"/>"#,
        "check" => r#"<path d="m4 12 6 6L21 5"/>"#,
        "trash" => r#"<path d="M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7"/>"#,
        "locate" => r#"<circle cx="12" cy="12" r="7.5"/><path d="M12 1v6m0 10v6M1 12h6m10 0h6"/>"#,
        "compress" => r#"<path d="m21 3-7 7m0-6v6h6M3 21l7-7m0 6v-6H4"/>"#,
        "download" => r#"<path d="M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5"/>"#,
        "upgrade" => r#"<path d="M12 21V3m-8 8 8-8 8 8"/>"#,
        "reload" => r#"<path d="M20 4v6h-6M20 10a8 8 0 1 0-.5 6"/>"#,
        "user" => r#"<circle cx="12" cy="8" r="3.5"/><path d="M5 19a7 7 0 0 1 14 0"/>"#,
        "history" => r#"<circle cx="12" cy="12" r="8"/><path d="M12 8v4l3 2"/>"#,
        "up" => r#"<path d="m5 16 7-7 7 7"/>"#,
        "down" => r#"<path d="m5 9 7 7 7-7"/>"#,
        "pin" => r#"<path d="m14 3 7 7-4 1-4 4-1 5-8-8 5-1 4-4zM8 16l-6 6"/>"#,
        "inbox" => r#"<path d="M3 12 6 4h12l3 8v8H3zM3 12h6l1 3h4l1-3h6"/>"#,
        "move-x" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>"#,
        "move-y" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 12h18"/>"#,
        "all" => r#"<circle cx="12" cy="12" r="9"/><path d="M9 9l6 6m0-6-6 6"/>"#,
        "duplicate" => {
            r#"<rect x="8" y="8" width="12" height="13" rx="2"/><path d="M5 16H3V3h12v2"/>"#
        }
        "external" => r#"<path d="M14 3h7v7M21 3 10 14M10 5H3v16h16v-7"/>"#,
        "eye" => {
            r#"<path d="M2 12s3.8-6.5 10-6.5S22 12 22 12s-3.8 6.5-10 6.5S2 12 2 12Z"/><circle cx="12" cy="12" r="2.8"/>"#
        }
        "clock" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 6v6l4 2"/>"#,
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
    sized_agent_icon(agent, 16.)
}
pub(super) fn sized_agent_icon(agent: Agent, side: f32) -> impl IntoElement {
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
    if agent == Agent::Grok {
        svg = svg.replace("fill=\"black\"", "fill=\"currentColor\"");
    }
    bitmap(svg, side)
}
impl Workbench {
    pub(super) fn refresh_chrome(&mut self, cx: &mut Context<Self>) {
        self.git_run(git::Action::Refresh, cx);
    }
    // 遮罩只允许切换到已绘制的菜单入口，普通按钮和终端仍然不能被穿透点击。
    pub(crate) fn menu_button(
        &self,
        button: gpui::Stateful<Div>,
        trigger: MenuTrigger,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let tracking = self.chrome.menu.is_some()
            || matches!(
                self.chrome.commands.popup,
                Some(crate::quick_commands::Popup::List(_))
            );
        button
            .when(tracking, |button| {
                let regions = self.chrome.menu_regions.clone();
                button.relative().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let visible = bounds.intersect(&window.content_mask().bounds);
                            regions.borrow_mut().push((visible, trigger));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
                this.switch_menu(Some(trigger), e.position(), cx);
            }))
    }

    pub(super) fn menu_backdrop(&self, cx: &Context<Self>) -> Div {
        ui::dismiss_backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                let target = this
                    .chrome
                    .menu_regions
                    .borrow()
                    .iter()
                    .rev()
                    .find(|(bounds, _)| bounds.contains(&e.position))
                    .map(|(_, trigger)| *trigger);
                cx.stop_propagation();
                this.switch_menu(target, e.position, cx);
            }),
        )
    }

    fn switch_menu(
        &mut self,
        target: Option<MenuTrigger>,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let previous = self.chrome.menu.take().map(|(kind, ..)| kind);
        let commands = matches!(
            self.chrome.commands.popup,
            Some(crate::quick_commands::Popup::List(_))
        );
        if commands {
            self.chrome.commands.popup = None;
        }
        cx.notify();
        let x = f32::from(position.x);
        let y = f32::from(position.y);
        let (kind, x, y) = match target {
            None => return,
            Some(MenuTrigger::Commands) => {
                if !commands {
                    self.open_command_picker(cx);
                }
                return;
            }
            Some(MenuTrigger::Settings) => {
                if matches!(previous, Some(Popup::Prefs(_))) {
                    return;
                }
                (Popup::Prefs(Default::default()), 0., 0.)
            }
            Some(MenuTrigger::Projects) => (Popup::Projects, 108., TITLE + 6.),
            Some(MenuTrigger::AuxAdd(top)) => (Popup::AuxAdd, (x - 160.).max(8.), top),
            Some(MenuTrigger::AuxOverflow(top)) => (Popup::AuxOverflow, (x - 200.).max(8.), top),
            Some(MenuTrigger::Profiles) => (Popup::CommitProfiles, x - 202., y + 14.),
            Some(MenuTrigger::Branches(above_status)) => {
                let (x, y) = if above_status {
                    (x, y)
                } else {
                    (RAIL + 12., TITLE + 42.)
                };
                (Popup::Branches { above_status }, x, y)
            }
            Some(MenuTrigger::New(pane, top)) => {
                let same = self.project.model.active == pane && previous == Some(Popup::New);
                if !same && self.project.model.panes.iter().any(|p| p.id == pane) {
                    self.project.model.active = pane;
                    self.popup(Popup::New, x, top, cx);
                }
                return;
            }
        };
        if previous != Some(kind) {
            self.popup(kind, x, y, cx);
        }
    }

    pub(super) fn popup(&mut self, menu: Popup, x: f32, y: f32, cx: &mut Context<Self>) {
        if menu == Popup::Projects {
            self.flush();
            self.refresh_recent(cx);
        }
        self.chrome.session_menu_index = None;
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
        self.launch_new(id, cx);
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
                    .h(px(32.))
                    .min_w(px(124.))
                    .when(
                        matches!(self.chrome.menu, Some((Popup::Projects, ..))),
                        |d| d.bg(t.hover),
                    )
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
                    .child(div().text_color(t.tertiary).child(symbol("down", 10.)))
                    .map(|d| self.menu_button(d, MenuTrigger::Projects, cx)),
            )
            .child(sep())
            .child(
                row()
                    .id("find-project")
                    .rounded_md()
                    .cursor_pointer()
                    .h(px(30.))
                    .gap_2()
                    .when(self.chrome.quick.is_none(), |d| {
                        d.tooltip(tip(self.t("quickFind"), t))
                    })
                    .w(px(168.))
                    .px(px(10.))
                    .justify_start()
                    .border_1()
                    .border_color(if self.chrome.quick.is_some() {
                        t.accent
                    } else {
                        t.border
                    })
                    .bg(if self.chrome.quick.is_some() {
                        t.hover
                    } else {
                        t.panel
                    })
                    .hover(move |s| s.bg(t.hover).border_color(t.accent))
                    .child(symbol("search", 12.))
                    .child(self.t("quickFind"))
                    .on_click(cx.listener(|this, _, _, cx| this.quick_open(cx))),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            );
        let aux_open = self.chrome.docks.open[0];
        bar = bar
            .child(self.command_header(cx))
            .child(
                btn("split-right")
                    .tooltip(tip(self.t("toggleDock"), t))
                    .w(px(40.))
                    .mr_1()
                    .text_color(if aux_open { t.accent } else { t.muted })
                    .border_1()
                    .border_color(if aux_open {
                        t.border.into()
                    } else {
                        gpui::transparent_black()
                    })
                    .when(aux_open, |d| d.bg(t.active))
                    .child(symbol("split", 15.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.page = None;
                        this.chrome.docks.toggle(0);
                        cx.notify();
                    })),
            );
        for (id, area, key) in [
            ("window-min", WindowControlArea::Min, "min"),
            (
                "window-max",
                WindowControlArea::Max,
                if w.is_maximized() { "restore" } else { "max" },
            ),
            ("window-close", WindowControlArea::Close, "close"),
        ] {
            let is_close = area == WindowControlArea::Close;
            let button = row()
                .id(id)
                .w(px(40.))
                .h_full()
                .justify_center()
                .window_control_area(area)
                .when(is_close, |d| {
                    d.hover(move |s| {
                        s.bg(t.window_close_hover_bg)
                            .text_color(t.window_close_text)
                    })
                    .active(move |s| {
                        s.bg(t.window_close_pressed_bg)
                            .text_color(t.window_close_text)
                    })
                })
                .when(!is_close, |d| d.hover(move |s| s.bg(t.hover)))
                .child(symbol(key, 14.));
            bar = bar.child(button);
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
            let active =
                if key == "settings" && matches!(self.chrome.menu, Some((Popup::Prefs(_), ..))) {
                    true
                } else if key == "run" {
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
                // 始终保留 1px 边框占位，避免切换激活态时内边距盒收缩导致右下角数量徽章偏移。
                .border_1()
                .border_color(if active {
                    t.border.into()
                } else {
                    gpui::transparent_black()
                })
                .when(active, |d| d.bg(t.active))
                .hover(move |s| s.bg(t.hover))
                .child(symbol(key, 22.))
                .when(!active, |d| d.tooltip(tip(hint, t)))
                .when(key == "settings", |d| self.menu_button(d, MenuTrigger::Settings, cx))
                .when(key != "settings", |d| d.on_click(cx.listener(move |this, _, _, cx| {
                    if key == "run" {
                        this.tools.page = None;
                        this.chrome.docks.toggle(1);
                        cx.notify();
                    } else if let Some(p) = section {
                        this.select_panel(p, cx)
                    } else {
                        this.action(cmd, cx)
                    }
                })));
            if key == "run" {
                let count = self
                    .chrome
                    .docks
                    .jobs
                    .iter()
                    .filter(|j| {
                        self.terminal(j.id)
                            .is_some_and(|v| v.read(cx).status.running())
                    })
                    .count();
                if count > 0 {
                    button = button.child(ui::count_badge(t, count));
                }
            }
            if key == "git" {
                if let Some(repo) = repo {
                    let count = repo.changed_files;
                    if count > 0 {
                        button = button.child(ui::count_badge(t, count));
                    }
                }
            }
            rail = rail.child(button);
        }
        rail
    }
}

impl Workbench {
    fn branch_menu_layout(branch_count: usize, h: f32, above_status: bool) -> (f32, Option<f32>) {
        let rows = 1 + branch_count;
        let content_h =
            (MENU_CHROME_VERTICAL + rows as f32 * MENU_ITEM_HEIGHT).min(BRANCH_MENU_MAX_HEIGHT);
        let max_h = if above_status {
            (h - STATUS - 10.).max(1.).min(BRANCH_MENU_MAX_HEIGHT)
        } else {
            (h - 8.).max(1.).min(BRANCH_MENU_MAX_HEIGHT)
        };
        (content_h.min(max_h), above_status.then_some(STATUS + 6.))
    }

    fn file_menu_items(&self) -> Vec<(&'static str, &'static str)> {
        let Some((path, folder)) = &self.chrome.file_target else {
            return Vec::new();
        };
        [
            ("createFile", "\u{e710}"),
            ("createFolder", "\u{e8f4}"),
            ("rename", "\u{e8ac}"),
            ("cut", "\u{e8c6}"),
            ("copy", "\u{e8c8}"),
            ("paste", "\u{e77f}"),
            ("delete", "\u{e74d}"),
            ("open", "\u{e8e5}"),
            ("editFile", "\u{e70f}"),
            ("reveal", "\u{e8b7}"),
            ("newTerminal", "\u{e756}"),
            ("copyPath", "\u{e8c8}"),
            ("copyRelativePath", "\u{e71b}"),
        ]
        .into_iter()
        .filter(|(key, _)| {
            if (path == &self.project.root && matches!(*key, "cut" | "copy" | "delete" | "rename"))
                || (*key == "paste" && self.chrome.file_clip.is_none())
            {
                return false;
            }
            !(*folder && matches!(*key, "open" | "editFile"))
        })
        .collect()
    }

    fn panel_menu_layer(
        &self,
        root: Div,
        menu: gpui::Stateful<Div>,
        cx: &Context<Self>,
    ) -> Div {
        root.when(self.chrome.menu.is_some(), |root| {
            root.child(self.menu_backdrop(cx))
        })
        .child(self.chrome.menu_fade.layer(menu))
    }

    pub(super) fn overlay(&mut self, root: Div, window: &Window, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let c = &self.chrome;
        let current = c.close_dialog.map(Dialog::Close)
            .or_else(|| c.confirm.as_ref().map(|d| Dialog::Confirm(d.into())))
            .or_else(|| c.commands.popup.clone().map(Dialog::Command))
            .or_else(|| c.project_form.clone().map(Dialog::Project))
            .or_else(|| c.launch.clone().map(Dialog::Launch))
            .or_else(|| c.quick.as_ref().map(|q| Dialog::Find(q.view.clone())));
        let active = current.is_some();
        self.chrome.dialog.update(current, window, cx.reduce_motion());
        let root = root.children(self.chrome.dialog.render(|dialog| {
            let layer = div().absolute().inset_0();
            match dialog {
                Dialog::Close(remember) => self.close_modal(*remember, layer, w, h, cx),
                Dialog::Confirm(d) => self.confirm_modal(d, layer, w, h, cx),
                Dialog::Command(p) => self.command_overlay(p, layer, w, h, cx),
                Dialog::Project(f) => self.project_modal(f, layer, w, h, cx),
                Dialog::Launch(l) => self.launch_modal(l, layer, w, h, cx),
                Dialog::Find(q) => self.find_modal(q, layer, w, h, cx),
            }
        }));
        if active {
            return root;
        }
        if let Some(p) = &self.chrome.docks.aux_picker {
            return self.aux_picker_modal(&p.view, root, w, h, cx);
        }
        if self.chrome.links.visible() {
            return self.link_overlay(root, w, h, cx);
        }
        let Some((kind, x, y)) = self.chrome.menu_fade.key() else {
            let root = self.link_overlay(root, w, h, cx);
            if let Some((msg, _)) = &self.chrome.update_notice {
                let t = self.theme;
                return root.child(
                    ui::popup_surface(t)
                        .top(px(48.))
                        .left(px(((w - 420.) / 2.).max(8.)))
                        .w(px(420f32.min((w - 16.).max(1.))))
                        .p_3()
                        .text_size(px(14.))
                        .child(div().child(msg.clone()))
                        .child(
                            div()
                                .mt_1()
                                .text_size(px(12.))
                                .child(self.quick_label("previewUpdateNote")),
                        ),
                );
            }
            return root;
        };
        let t = self.theme;
        if kind == Popup::Projects {
            let width = 360f32.min((w - 12.).max(1.));
            let max_h = (h - y - 8.).clamp(80., 620.);
            let menu = ui::popup_surface(t)
                .id("panel-menu")
                .w(px(width))
                .max_h(px(max_h))
                .overflow_hidden()
                .left(px(x.min(w - width - 6.).max(4.)))
                .top(px(y.min((h - max_h - 6.).max(4.)).max(4.)))
                .child(self.project_menu(h, max_h, cx));
            return self.panel_menu_layer(root, menu, cx);
        }
        let width = if matches!(kind, Popup::Session(_)) {
            248_f32.min((w - 12.).max(1.))
        } else if kind == Popup::AuxAdd {
            192.
        } else if kind == Popup::AuxOverflow {
            240.
        } else if matches!(kind, Popup::AuxTab(_)) {
            if self.project.language == 1 { 200. } else { 232. }
        } else if kind == Popup::Voice {
            if self.project.language == 1 { 144. } else { 184. }
        } else if matches!(kind, Popup::Tab(..)) && self.project.language != 1 {
            244.
        } else if matches!(kind, Popup::Branches { .. }) {
            320.
        } else {
            220.
        };
        let (height, anchor_bottom) = match kind {
            Popup::Voice => (MENU_CHROME_VERTICAL + MENU_ITEM_HEIGHT, None),
            Popup::CommitProfiles => (
                (MENU_CHROME_VERTICAL
                    + self.project.preferences.git.profiles.len() as f32 * MENU_ITEM_HEIGHT)
                    .min((h - 12.).clamp(1., 368.)),
                None,
            ),
            Popup::Branches { above_status } => Self::branch_menu_layout(
                self.tools.git.as_ref().map_or(0, |repo| repo.branches.len()),
                h,
                above_status,
            ),
            Popup::Prefs(menu) => return self.quick_settings_view(menu, root, w, h, cx),
            Popup::New => (
                (MENU_CHROME_VERTICAL + 48. + Agent::ALL.len() as f32 * MENU_ITEM_HEIGHT)
                    .min((h - 8.).max(1.)),
                None,
            ),
            Popup::Projects => unreachable!("handled before generic menus"),
            Popup::AuxAdd => (
                (MENU_CHROME_VERTICAL + 4. * MENU_ITEM_HEIGHT).min((h - 8.).max(1.)),
                None,
            ),
            Popup::AuxOverflow => (
                (MENU_CHROME_VERTICAL + self.chrome.docks.aux_tabs.len() as f32 * MENU_ITEM_HEIGHT)
                    .min((h - 12.).clamp(64., 420.)),
                None,
            ),
            Popup::AuxTab(tab_id) => (self.aux_tab_menu_height(tab_id).min((h - 8.).max(1.)), None),
            Popup::Commit => (MENU_CHROME_VERTICAL + MENU_ITEM_HEIGHT, None),
            Popup::File => (
                (MENU_CHROME_VERTICAL + self.file_menu_items().len() as f32 * MENU_ITEM_HEIGHT)
                    .min((h - 12.).clamp(64., 420.)),
                None,
            ),
            Popup::Session(_) => (crate::session_menu::HEIGHT.min((h - 12.).max(1.)), None),
            Popup::Tab(pane, tab) => (self.tab_menu_height(pane, tab).min((h - 8.).max(1.)), None),
        };
        let item = |id: &'static str| ui::menu_item(t, id);
        let mut menu = ui::popup_menu(t, "panel-menu", width, height)
            .left(px(x.min(w - width - 6.).max(4.)))
            .map(|d| match anchor_bottom {
                Some(bottom) => d.bottom(px(bottom)),
                None => d.top(px(y.min(h - height - 6.).max(4.))),
            });
        match kind {
            Popup::Voice => {
                menu = menu.child(self.hide_voice_item(cx));
            }
            Popup::Prefs(_) | Popup::Projects => unreachable!("handled before generic menus"),
            Popup::AuxAdd => {
                menu = self.aux_add_menu(menu, cx);
            }
            Popup::AuxOverflow => {
                menu = self.aux_overflow_menu(menu, cx);
            }
            Popup::AuxTab(tab_id) => {
                menu = self.aux_tab_menu(menu, tab_id, cx);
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
            Popup::CommitProfiles => {
                let settings = &self.project.preferences.git;
                for (i, profile) in settings.profiles.iter().enumerate() {
                    menu = menu.child(
                        ui::menu_item(t, ("git-commit-profile", i))
                            .flex_shrink_0()
                            .child(div().flex_1().truncate().child(profile.name.clone()))
                            .when(i == settings.selected, |d| {
                                d.child(ui::muted(t, self.t("gitCommitMessageProfileDefault")))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.chrome.menu = None;
                                cx.notify();
                                this.generate_commit(i, cx);
                            })),
                    );
                }
            }
            Popup::Branches { .. } => {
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
                                .px_3()
                                .cursor_pointer()
                                .hover(move |s| s.bg(if selected { t.active } else { t.hover }))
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
            Popup::Commit => {
                let Some(oid) = self.tools.graph_state.context_oid.clone() else {
                    return root;
                };
                menu = menu.child(
                    item("copy-revision")
                        .child(symbol("copy", 14.))
                        .child(self.t("gitGraphCopyRevision"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome.menu = None;
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(oid.clone()));
                            this.toast(
                                ui::Toast::Success,
                                this.t("gitGraphCopyRevisionSuccess"),
                                cx,
                            );
                            cx.notify();
                        })),
                );
            }
            Popup::File => {
                let Some((target, is_dir)) = self.chrome.file_target.clone() else {
                    return root;
                };
                for (key, glyph) in self.file_menu_items() {
                    let target = target.clone();
                    menu = menu.child(
                        item(key)
                            .child(div().font_family(ICON).child(glyph))
                            .child(self.t(key))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.chrome.menu = None;
                                match key {
                                    "createFile" | "createFolder" | "rename" | "copy" | "cut"
                                    | "paste" | "delete" => {
                                        this.entry_action(key, target.clone(), is_dir, w, cx)
                                    }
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
                                                .create_session(this.project.preferences.display.shell(), dir);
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
            Popup::Session(id) => menu = self.session_menu(menu, id, cx),
            Popup::Tab(pane, tab) => {
                menu = self.tab_menu(menu, pane, tab, cx);
            }
        }
        self.panel_menu_layer(root, menu, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_menu_anchors_above_status_bar_using_content_height() {
        let (height, bottom) = Workbench::branch_menu_layout(3, 1080., true);
        assert_eq!(height, 134.);
        assert_eq!(bottom, Some(STATUS + 6.));
    }

    #[test]
    fn branch_menu_caps_height_above_status_bar_on_short_windows() {
        let (height, bottom) = Workbench::branch_menu_layout(20, 300., true);
        assert_eq!(height, 262.);
        assert_eq!(bottom, Some(STATUS + 6.));
        assert!(300. - bottom.unwrap() - height >= 4.);
    }

    #[test]
    fn branch_menu_opens_downward_from_sidebar_with_exact_height() {
        let (height, bottom) = Workbench::branch_menu_layout(3, 800., false);
        assert_eq!(height, 134.);
        assert_eq!(bottom, None);
    }
}
