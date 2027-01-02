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
pub(crate) mod motion;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Popup {
    Status(crate::status_bar::Menu),
    Voice,
    File,
    GitFile,
    GitMore,
    DiffMore,
    Commit,
    Branches { above_status: bool },
    CommitProfiles,
    GitActions,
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
pub(super) const BRANCH_MENU_MAX_HEIGHT: f32 = 368.;
const NEW_MENU_HEADING_HEIGHT: f32 = 24.;

fn installed_shells() -> impl Iterator<Item = &'static crate::shells::ShellProfile> {
    crate::shells::detected().iter().filter(|p| p.installed)
}
enum Dialog {
    Remote(crate::tools::git_remote::Form),
    Close(bool),
    Confirm(crate::confirm::ConfirmView),
    OpenProject(crate::project_windows::OpenPrompt),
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
    Worktrees,
    Profiles,
    GitMore(f32, f32),
    DiffMore(f32, f32),
    GitActions,
}

type MenuRegions = std::rc::Rc<std::cell::RefCell<Vec<(gpui::Bounds<gpui::Pixels>, MenuTrigger)>>>;

#[derive(Default)]
pub(super) struct Chrome {
    pub notices: crate::status_bar::History,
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
    pub file_copy_submenu: bool,
    pub tree_scroll: gpui::UniformListScrollHandle,
    pub reveal: Option<std::path::PathBuf>,
    pub ignored: std::collections::HashSet<std::path::PathBuf>,
    pub expanded: std::collections::BTreeSet<std::path::PathBuf>,
    pub launch: Option<crate::launch::Launcher>,
    pub docks: super::docks::Docks,
    pub quick: Option<super::quick_find::QuickFind>,
    pub close_dialog: Option<bool>,
    pub confirm: Option<crate::confirm::ConfirmDialog>,
    pub project_open: Option<crate::project_windows::OpenPrompt>,
    pub menu_key: Option<&'static str>,
    pub aux_menu_tab: Option<usize>,
    pub branch_picker: Option<crate::branch_picker::Picker>,
    pub menu_scroll: gpui::ScrollHandle,
    pub new_agents: Option<Vec<Agent>>,
    pub new_probe: Option<gpui::Task<()>>,
    pub menu: Option<(Popup, f32, f32)>,
    pub menu_regions: MenuRegions,
    pub menu_fade: ui::motion::MenuFade<(Popup, f32, f32)>,
    pub dropdown: ui::motion::MenuFade<&'static str>,
}
pub(super) static LOGO: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!("../../assets/icons/64x64.png"))
    )
});

pub(crate) fn bitmap(source: impl Into<String>, side: f32) -> impl IntoElement {
    let source = source.into();
    paint_bitmap(side, move |pixels, color| icons::control_icon(&source, pixels, color))
}

fn paint_bitmap(
    side: f32,
    image: impl Fn(u32, u32) -> Option<std::sync::Arc<gpui::RenderImage>> + 'static,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |rect, _, window, _| {
            let pixels = (side * window.scale_factor()).round() as u32;
            let color: u32 = window.text_style().color.to_rgb().into();
            if let Some(icon) = image(pixels, color) {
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
    let key = key.to_owned();
    paint_bitmap(side, move |pixels, color| {
        icons::control_icon(&symbol_svg(&key, side, pixels), pixels, color)
    })
}

fn symbol_svg(key: &str, side: f32, pixels: u32) -> String {
    // 24 单位画布。大图与细节较多的图案保留更多留白，短线条略加重。
    let stroke = match key {
        _ if side > 18. => 1.8,
        "open-session" | "check" | "left" | "right" | "up" | "down" => 2.25,
        _ => 2.,
    };
    // 按实际像素对齐直线中心：奇数像素描边落在半像素，偶数落在整数。
    let scale = pixels.max(1) as f32 / 24.;
    let phase = (stroke * scale).round() % 2. * 0.5;
    let snap = |v: f32| ((v * scale - phase).round() + phase) / scale;
    let aligned;
    let artwork = match key {
        "back" => r#"<path d="M20 12H4m7-7-7 7 7 7"/>"#,
        "warning" => r#"<path d="M12 3 2 21h20L12 3Zm0 6v5m0 3v.5"/>"#,
        "info" => r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v6m0-10v.5"/>"#,
        "globe" => {
            r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18M5 7h14M5 17h14"/>"#
        }
        "status-lock" => r#"<rect x="4" y="10" width="16" height="11" rx="2"/><path d="M7 10V7a5 5 0 0 1 10 0v3"/>"#,
        "status-read" => r#"<path d="m2 12 5 5L17 6m-5 10 2 2 8-10"/>"#,
        "bell" => r#"<path d="M4 17h16l-2-4V9a6 6 0 0 0-12 0v4zM10 20h4"/>"#,
        "voice" => {
            r#"<rect x="9" y="2" width="6" height="13" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v4"/>"#
        }
        "bolt" => r#"<path d="M10 3h9l-6 7h6L5 22l5-10H5Z"/>"#,
        "pet" => r#"<circle cx="12" cy="12" r="9"/><path d="M8 10h1m6 0h1m-8 4q4 5 8 0"/>"#,
        "question" => r#"<path d="M21 11.5a9 9 0 0 1-9 9 10 10 0 0 1-4-.9L3 21l1.4-5A9 9 0 1 1 21 11.5Z"/><path d="M8 12h.1m3.9 0h.1m3.9 0h.1"/>"#,
        "robot" => {
            r#"<rect x="4" y="5" width="16" height="14" rx="2"/><path d="M8 10h1m6 0h1m-6 5h4M12 5V2M2 21h20"/>"#
        }
        "paste" => r#"<rect x="8" y="2" width="8" height="5" rx="1.5"/><path d="M8 4H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2h-2M8 12h8m-8 4h5"/>"#,
        "selectViewport" => r#"<path d="M3 8V5a2 2 0 0 1 2-2h3m8 0h3a2 2 0 0 1 2 2v3m0 8v3a2 2 0 0 1-2 2h-3m-8 0H5a2 2 0 0 1-2-2v-3M7 9h10M7 13h10M7 17h6"/>"#,
        "copy" => {
            let start = snap(3.);
            let front = snap(8.);
            let size = 24. - start - front;
            let end = 24. - front;
            aligned = format!(
                r#"<rect x="{front}" y="{front}" width="{size}" height="{size}" rx="2"/><path d="M5 {end}H{start}V{start}H{end}V5"/>"#
            );
            &aligned
        }
        "users" => r#"<circle cx="9" cy="8" r="4"/><path d="M2 21a7 7 0 0 1 14 0m0-17a4 4 0 0 1 0 8m2 2a7 7 0 0 1 4 7"/>"#,
        "shop" => r#"<path d="M4 10v10h16V10M3 9l2-5h14l2 5M3 9a3 3 0 0 0 6 0 3 3 0 0 0 6 0 3 3 0 0 0 6 0ZM9 20v-5h6v5"/>"#,
        "grid" => r#"<path d="M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z"/>"#,
        "hook" => r#"<path d="M5 4v11a6 6 0 0 0 12 0V9l-4 4m4-4 4 4"/>"#,
        "server" => r#"<path d="M4 3h16v18H4zM4 9h16M4 15h16M7 6h1m-1 6h1m-1 6h1"/>"#,
        "shield" => {
            r#"<path d="M12 2.5 4.5 5.6v5.2c0 5 3.2 8.7 7.5 10.7 4.3-2 7.5-5.7 7.5-10.7V5.6L12 2.5Z"/><path d="m8.8 12.1 2.2 2.2 4.4-4.6"/>"#
        }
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
        "branch-star" => r#"<path d="m12 2 3 6.5 7 1-5 5 1.2 7L12 18l-6.2 3.5L7 14.5l-5-5 7-1Z"/>"#,
        "branch-starred" => r#"<path fill="currentColor" d="m12 2 3 6.5 7 1-5 5 1.2 7L12 18l-6.2 3.5L7 14.5l-5-5 7-1Z"/>"#,
        "branch-tag" => r#"<path d="M3 3h10l9 9-10 10-9-9Z"/><circle cx="8" cy="8" r="1.5"/>"#,
        "root-terminal" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="m7 9 3 3-3 3m6 0h4"/>"#,
        "search" => r#"<circle cx="10" cy="10" r="6"/><path d="m15 15 6 6"/>"#,
        "md-source" => r#"<path d="m7 7-5 5 5 5m10-10 5 5-5 5M14 4l-4 16"/>"#,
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
        "pause" => r#"<path fill="currentColor" d="M6 4h4v16H6zM14 4h4v16h-4z"/>"#,
        "muted-volume" => r#"<path d="M11 4 5 9H2v6h3l6 5zM16 9l6 6m0-6-6 6"/>"#,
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
        "open-session" => {
            let right = snap(20.);
            let left = 24. - right;
            let baseline = snap(14.5);
            aligned = format!(
                r#"<path d="M{right} 5V{baseline}H{left}m5-5-5 5 5 5"/>"#
            );
            &aligned
        }
        "open-folder" => r#"<path d="M3 18V5h7l3 3h7v3M3 19l3-8h16l-3 8z"/>"#,
        "edit-icon" => r#"<path d="M3 21h18M5 16l1-4L17 1l4 4L10 16l-5 1zM14 4l4 4"/>"#,
        "left" => r#"<path d="m15 5-7 7 7 7"/>"#,
        "right" => r#"<path d="m9 5 7 7-7 7"/>"#,
        "check" => r#"<path d="m4 12 6 6L21 5"/>"#,
        "more" => r#"<circle cx="5" cy="12" r="1.5" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.5" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.5" fill="currentColor" stroke="none"/>"#,
        "arrow-up" => r#"<path d="M12 20V4m-7 7 7-7 7 7"/>"#,
        "arrow-down" => r#"<path d="M12 4v16m-7-7 7 7 7-7"/>"#,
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
        "undo" => r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#,
        "file" => r#"<path d="M6 2h8l5 5v15H6ZM14 2v6h5"/>"#,
        "folder" => r#"<path d="M3 6a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>"#,
        "diff" => {
            r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6M12 10v6M9 13h6M9 18h6"/>"#
        }
        "diff-split" => r#"<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M12 4v16"/>"#,
        "diff-unified" => r#"<path d="M4 6h16M4 12h16M4 18h10"/>"#,
        "fold-unchanged" => {
            r#"<path d="M12 3v5m0 0-3-3m3 3 3-3M12 21v-5m0 0-3 3m3-3 3 3M4 12h16"/>"#
        }
        "list" => r#"<path d="M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01"/>"#,
        "file-plus" => {
            r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6M12 18v-6M9 15h6"/>"#
        }
        "scissors" => {
            r#"<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M20 4 8.12 15.88M14.47 14.48 20 20M8.12 8.12 12 12"/>"#
        }
        _ => r#"<path d="M12 4v16M4 12h16"/>"#,
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{artwork}</svg>"#
    )
}

pub(super) fn shell_icon(kind: &crate::shells::ShellKind) -> impl IntoElement {
    sized_shell_icon(kind, 16.)
}
pub(super) fn sized_shell_icon(kind: &crate::shells::ShellKind, side: f32) -> impl IntoElement {
    macro_rules! svg {
        ($name:literal) => {
            include_str!(concat!("../../assets/agents/", $name, ".svg"))
        };
    }
    let source = match kind {
        crate::shells::ShellKind::PowerShell => svg!("powershell"),
        crate::shells::ShellKind::Pwsh => svg!("pwsh"),
        crate::shells::ShellKind::Cmd => svg!("cmd"),
        crate::shells::ShellKind::GitBash => svg!("git-bash"),
        crate::shells::ShellKind::Wsl(_) => svg!("wsl"),
        crate::shells::ShellKind::Nushell => svg!("nushell"),
    };
    let svg = source[source.find("<svg").unwrap_or(0)..].to_owned();
    bitmap(svg, side)
}
pub(super) fn session_icon(session: &crate::model::Session) -> gpui::AnyElement {
    sized_session_icon(session, 16.)
}
pub(super) fn sized_session_icon(session: &crate::model::Session, side: f32) -> gpui::AnyElement {
    if matches!(session.agent, Agent::PowerShell | Agent::Cmd) {
        if let Some(kind) = session.shell_id.as_deref().and_then(crate::shells::parse_id) {
            return sized_shell_icon(&kind, side).into_any_element();
        }
    }
    sized_agent_icon(session.agent, side).into_any_element()
}
pub(super) fn agent_icon(agent: Agent) -> impl IntoElement {
    sized_agent_icon(agent, 16.)
}
pub(super) fn sized_agent_icon(agent: Agent, side: f32) -> impl IntoElement {
    macro_rules! svg {
        ($name:literal) => {
            include_str!(concat!("../../assets/agents/", $name, ".svg"))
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
        let was_trees = self.tree_picker_open();
        let previous = self.chrome.menu.take().map(|(kind, ..)| kind);
        self.chrome.file_copy_submenu = false;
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
            Some(MenuTrigger::GitMore(left, top)) => (Popup::GitMore, left, top),
            Some(MenuTrigger::DiffMore(left, top)) => (Popup::DiffMore, left, top),
            Some(MenuTrigger::GitActions) => (Popup::GitActions, x - 202., y + 16.),
            Some(MenuTrigger::Profiles) => (Popup::CommitProfiles, x - 202., y + 14.),
            Some(MenuTrigger::Worktrees) => {
                if !was_trees {
                    self.open_tree_picker(x, cx);
                }
                return;
            }
            Some(MenuTrigger::Branches(above_status)) => {
                let (x, y) = if above_status {
                    (x, y)
                } else {
                    use crate::tools::git_sidebar::{HEADER_HEIGHT, PANEL_INSET};
                    (RAIL + PANEL_INSET + 8., TITLE + PANEL_INSET + HEADER_HEIGHT)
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
        if previous != Some(kind) || was_trees {
            self.popup(kind, x, y, cx);
        }
    }

    pub(super) fn popup(&mut self, menu: Popup, x: f32, y: f32, cx: &mut Context<Self>) {
        if menu == Popup::Projects {
            self.reset_project_selection();
            self.flush();
            self.refresh_recent(cx);
        }
        self.chrome.menu_key = None;
        self.chrome.menu_scroll = Default::default();
        self.chrome.aux_menu_tab = None;
        if menu == Popup::AuxOverflow {
            if let Some(i) = self.chrome.docks.aux_tabs.iter()
                .position(|tab| Some(tab.id) == self.chrome.docks.aux_active)
            {
                self.chrome.menu_scroll.scroll_to_item(i);
            }
        }
        self.chrome.new_probe = None;
        if menu == Popup::New {
            self.chrome.new_agents = None;
            let epoch = self.epoch;
            let probe = cx.background_spawn(async { crate::launch::installed_agents() });
            self.chrome.new_probe = Some(cx.spawn(async move |this, cx| {
                let agents = probe.await;
                let _ = this.update(cx, |this, cx| {
                    if this.epoch == epoch && matches!(this.chrome.menu, Some((Popup::New, ..))) {
                        this.chrome.new_agents = Some(agents);
                        cx.notify();
                    }
                });
            }));
        }
        if matches!(menu, Popup::Branches { .. }) {
            self.open_branch_picker(cx);
        }
        self.chrome.menu = Some((menu, x, y));
        self.chrome.file_copy_submenu = false;
        self.hover = None;
        cx.notify();
    }
    pub(super) fn start_shell(&mut self, shell_id: String, cx: &mut Context<Self>) {
        self.tools.page = None;
        self.chrome.docks.focus = None;
        self.chrome.menu = None;
        let kind = crate::shells::parse_id(&shell_id).unwrap_or(crate::shells::ShellKind::PowerShell);
        let agent = if kind.is_cmd() {
            Agent::Cmd
        } else {
            Agent::PowerShell
        };
        let cwd = self.project.dir.clone();
        let id = self.project.model.create_session(agent, cwd);
        if let Some(s) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
            s.shell_id = Some(shell_id);
            if !matches!(kind, crate::shells::ShellKind::PowerShell | crate::shells::ShellKind::Cmd) {
                s.title = kind.fallback_label();
            }
        }
        self.launch_new(id, cx);
        self.changed(cx);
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
        let finding = self.chrome.quick.as_ref().is_some_and(|q| q.workspace());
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
                    .when(!finding, |d| {
                        let key = self.bindings.search_key();
                        let label = if key.is_empty() {
                            self.t("quickFind")
                        } else if key == "Double Shift" {
                            format!("{} ({})", self.t("quickFind"), self.sc("doubleShift"))
                        } else {
                            format!("{} ({key})", self.t("quickFind"))
                        };
                        d.tooltip(tip(label, t))
                    })
                    .w(px(168.))
                    .px(px(10.))
                    .justify_start()
                    .border_1()
                    .border_color(if finding {
                        t.accent
                    } else {
                        t.border
                    })
                    .bg(if finding {
                        t.hover
                    } else {
                        t.panel
                    })
                    .hover(move |s| s.border_color(t.accent))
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
    pub(super) fn select_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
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
        let git_changes = self.tools.git.as_ref().map_or(0, |repo| repo.changed_files);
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
            let count = match key {
                "git" => git_changes,
                "run" => self
                    .chrome
                    .docks
                    .jobs
                    .iter()
                    .filter(|j| {
                        self.terminal(j.id)
                            .is_some_and(|v| v.read(cx).status.running())
                    })
                    .count(),
                _ => 0,
            };
            let button = row()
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
                .child(motion::rail_icon(
                    key,
                    if active { t.accent } else { t.muted },
                ))
                .child(ui::motion::frame(move |w, cx| {
                    let p = ui::motion::change(w, cx, count, count > 0, 260);
                    let scale = 1. + ui::motion::pop(p);
                    div().absolute().inset_0().when(count > 0, |d| {
                        d.child(
                            ui::rail_count_badge(t, count)
                                .h(px(18. * scale))
                                .min_w(px(18. * scale))
                                .text_size(px(ui::tokens::TEXT_BADGE * scale))
                                .right(px(-1. - 9. * (scale - 1.)))
                                .bottom(px(-1. - 9. * (scale - 1.))),
                        )
                    })
                }))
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
            rail = rail.child(button);
        }
        rail
    }
}

impl Workbench {
    pub(super) fn branch_menu_layout(branch_count: usize, h: f32, above_status: bool) -> (f32, Option<f32>) {
        let content_h =
            (MENU_CHROME_VERTICAL + 37. + branch_count as f32 * MENU_ITEM_HEIGHT).min(BRANCH_MENU_MAX_HEIGHT);
        let max_h = if above_status {
            (h - STATUS - 10.).max(1.).min(BRANCH_MENU_MAX_HEIGHT)
        } else {
            (h - 8.).max(1.).min(BRANCH_MENU_MAX_HEIGHT)
        };
        (content_h.min(max_h), above_status.then_some(STATUS + 6.))
    }

    pub(super) fn new_menu_height(shell_count: usize, agent_count: Option<usize>, h: f32) -> f32 {
        let agent_rows = agent_count.map_or(1, |count| count.max(1));
        (MENU_CHROME_VERTICAL
            + 2. * NEW_MENU_HEADING_HEIGHT
            + (shell_count + agent_rows) as f32 * MENU_ITEM_HEIGHT)
            .min((h - 8.).max(1.))
    }

    fn file_menu_groups(&self) -> Vec<Vec<(&'static str, &'static str)>> {
        let Some((path, folder)) = &self.chrome.file_target else {
            return Vec::new();
        };
        let is_root = path == &self.project.root;
        let has_clip = self.chrome.file_clip.is_some();
        file_menu_sections(is_root, *folder, has_clip)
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
            .or_else(|| self.tools.remote_form.clone().map(Dialog::Remote))
            .or_else(|| c.project_open.as_ref().filter(|p|p.visible).cloned().map(Dialog::OpenProject))
            .or_else(|| c.commands.popup.clone().map(Dialog::Command))
            .or_else(|| c.project_form.clone().map(Dialog::Project))
            .or_else(|| c.launch.clone().map(Dialog::Launch))
            .or_else(|| c.quick.as_ref().map(|q| Dialog::Find(q.view.clone())));
        let active = current.is_some();
        self.chrome.dialog.update(current, window, cx.reduce_motion());
        let root = root.children(self.chrome.dialog.render(|dialog| {
            let layer = div().absolute().inset_0();
            match dialog {
                Dialog::Remote(form) => self.remote_modal(form, layer, w, h, cx),
                Dialog::Close(remember) => self.close_modal(*remember, layer, w, h, cx),
                Dialog::Confirm(d) => self.confirm_modal(d, layer, w, h, cx),
                Dialog::OpenProject(p) => self.open_modal(p, layer, w, h, cx),
                Dialog::Command(p) => self.command_overlay(p, layer, w, h, cx),
                Dialog::Project(f) => self.project_modal(f, layer, w, h, cx),
                Dialog::Launch(l) => self.launch_modal(l, layer, w, h, cx),
                Dialog::Find(q) => self.find_modal(q, layer, w, h, cx),
            }
        }));
        if active {
            return root;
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
                        .id("update-notice")
                        .top(px(48.))
                        .left(px(((w - 420.) / 2.).max(8.)))
                        .w(px(420f32.min((w - 16.).max(1.))))
                        .p_3()
                        .text_size(px(14.))
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            row()
                                .gap_2()
                                .justify_between()
                                .child(div().flex_1().min_w_0().child(msg.clone()))
                                .child(
                                    ui::icon_button(
                                        t,
                                        "update-notice-close",
                                        ui::ControlSize::IconSm,
                                        div().text_color(t.muted).child(symbol("close", 13.)),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.chrome.update_notice = None;
                                        cx.notify();
                                    })),
                                ),
                        )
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
        } else if kind == Popup::DiffMore {
            if self.project.language == 1 { 204. } else { 236. }
        } else if kind == Popup::GitMore {
            let tracked = self.tools.git.as_ref().is_some_and(|repo| repo.target.is_some());
            let preferred: f32 = match (self.project.language, tracked) {
                (1, true) => 280.,
                (1, false) => 136.,
                (_, true) => 352.,
                (_, false) => 200.,
            };
            preferred.min((w - 12.).max(1.))
        } else if kind == Popup::AuxOverflow {
            240.
        } else if matches!(kind, Popup::AuxTab(_)) {
            if self.project.language == 1 { 200. } else { 232. }
        } else if kind == Popup::Voice {
            if self.project.language == 1 { 144. } else { 184. }
        } else if matches!(kind, Popup::File | Popup::GitFile) {
            if self.project.language == 1 { 210. } else { 256. }
        } else if matches!(kind, Popup::Tab(..)) && self.project.language != 1 {
            244.
        } else {
            220.
        };
        let (height, anchor_bottom): (f32, Option<f32>) = match kind {
            Popup::Voice => (MENU_CHROME_VERTICAL + MENU_ITEM_HEIGHT, None),
            Popup::GitMore | Popup::GitActions => (
                (MENU_CHROME_VERTICAL + crate::tools::git_sidebar::git_menu_height(kind))
                    .min((h - 12.).max(1.)), None,
            ),
            Popup::DiffMore => {
                let groups = self.diff_menu_groups();
                let count = groups.iter().map(Vec::len).sum::<usize>() as f32;
                let dividers = groups.len().saturating_sub(1) as f32 * 9.;
                (
                    (MENU_CHROME_VERTICAL + count * MENU_ITEM_HEIGHT + dividers)
                        .min((h - 12.).clamp(48., 360.)),
                    None,
                )
            }
            Popup::CommitProfiles => (
                (MENU_CHROME_VERTICAL
                    + self.project.preferences.git.profiles.len() as f32 * MENU_ITEM_HEIGHT)
                    .min((h - 12.).clamp(1., 368.)),
                None,
            ),
            Popup::Status(menu) => {
                return self.panel_menu_layer(root, self.status_popup(menu, x, w, h, cx), cx);
            }
            Popup::Branches { above_status } => {
                return match self.branch_popup(x, y, w, h, above_status, cx) {
                    Some(menu) => self.panel_menu_layer(root, menu, cx),
                    None => root,
                };
            }
            Popup::Prefs(menu) => return self.quick_settings_view(menu, root, w, h, cx),
            Popup::New => (
                Self::new_menu_height(
                    installed_shells().count(),
                    self.chrome.new_agents.as_deref().map(<[_]>::len),
                    h,
                ),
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
            Popup::File => {
                let groups = self.file_menu_groups();
                let count = groups.iter().map(Vec::len).sum::<usize>() as f32;
                let dividers = groups.len().saturating_sub(1) as f32 * 9.;
                (
                    (MENU_CHROME_VERTICAL + count * MENU_ITEM_HEIGHT + dividers)
                        .min((h - 12.).clamp(64., 460.)),
                    None,
                )
            }
            Popup::GitFile => {
                let groups = self.git_file_menu_groups();
                let count = groups.iter().map(Vec::len).sum::<usize>() as f32;
                let dividers = groups.len().saturating_sub(1) as f32 * 9.;
                (
                    (MENU_CHROME_VERTICAL + count * MENU_ITEM_HEIGHT + dividers)
                        .min((h - 12.).clamp(64., 460.)),
                    None,
                )
            }
            Popup::Session(_) => (crate::session_menu::HEIGHT.min((h - 12.).max(1.)), None),
            Popup::Tab(pane, tab) => (self.tab_menu_height(pane, tab).min((h - 8.).max(1.)), None),
        };
        let item = |id: &'static str| ui::menu_item(t, id);
        let menu_left = x.min(w - width - 6.).max(4.);
        let menu_top = match anchor_bottom {
            Some(bottom) => (h - bottom - height).max(4.),
            None => y.min(h - height - 6.).max(4.),
        };
        let mut menu = ui::popup_menu(t, "panel-menu", width, height)
            .when(kind == Popup::AuxOverflow, |menu| menu.track_scroll(&self.chrome.menu_scroll))
            .when(matches!(kind, Popup::Tab(..) | Popup::File | Popup::GitFile | Popup::GitMore | Popup::GitActions | Popup::DiffMore | Popup::Session(_) | Popup::AuxTab(_)), |menu| {
                menu.track_scroll(&self.chrome.menu_scroll)
                    .on_mouse_move(cx.listener(|this, _, _, cx| {
                        if this.chrome.menu_key.take().is_some() {
                            cx.notify();
                        }
                    }))
            })
            .left(px(menu_left))
            .map(|d| match anchor_bottom {
                Some(bottom) => d.bottom(px(bottom)),
                None => d.top(px(menu_top)),
            });
        let mut file_copy_submenu_top = None;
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
                let heading = |key| {
                    row()
                        .flex_shrink_0()
                        .h(px(NEW_MENU_HEADING_HEIGHT))
                        .px_2()
                        .text_xs()
                        .text_color(t.muted)
                        .child(self.t(key))
                };
                let entry = |a: Agent| item(a.name())
                    .flex_shrink_0()
                    .child(agent_icon(a))
                    .child(a.name())
                    .on_click(cx.listener(move |this, _, _, cx| this.start_agent(a, cx)));
                menu = menu.child(heading("terminalMenu"));
                for (idx, profile) in installed_shells().enumerate() {
                    let shell_id = profile.id.clone();
                    let label = profile.label.clone();
                    menu = menu.child(
                        ui::menu_item(t, ("new-shell", idx))
                            .flex_shrink_0()
                            .child(shell_icon(&profile.kind))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_shell(shell_id.clone(), cx)
                            })),
                    );
                }
                menu = menu.child(heading("agentMenu"));
                match self.chrome.new_agents.as_deref() {
                    Some(agents) if !agents.is_empty() => menu = menu.children(agents.iter().copied().map(entry)),
                    agents => {
                        let key = if agents.is_none() { "detecting" } else { "noAgents" };
                        let text = self.labels["options"][key].as_str().unwrap_or_default().to_owned();
                        menu = menu.child(row().flex_shrink_0().px_3().h(px(MENU_ITEM_HEIGHT)).text_color(t.muted)
                            .child(div().flex_1().truncate().child(text.clone())).id("agent-list-state").tooltip(tip(text, t)));
                    }
                }
            }
            Popup::GitMore | Popup::GitActions => {
                menu = self.git_menu(kind, menu, cx);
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
            Popup::Status(_) | Popup::Branches { .. } => unreachable!("handled by branch picker"),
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
                let Some(_) = self.chrome.file_target.as_ref() else {
                    return root;
                };
                let mut row_offset = 0f32;
                for (gi, group) in self.file_menu_groups().into_iter().enumerate() {
                    if gi > 0 {
                        row_offset += 9.;
                        menu = menu.child(
                            div()
                                .flex_shrink_0()
                                .h(px(1.))
                                .my(px(4.))
                                .mx(px(8.))
                                .bg(t.card_border),
                        );
                    }
                    for (key, icon) in group {
                        let disabled = key == "paste" && self.chrome.file_clip.is_none();
                        let hint = match key {
                            "searchProject" => self.bindings.get("globalTextSearch"),
                            "paste" => "Ctrl+V",
                            _ => "",
                        };
                        let danger = key == "delete";
                        let is_copy_path = key == "copyPath";
                        if is_copy_path {
                            file_copy_submenu_top = Some(menu_top + 5. + row_offset);
                        }
                        row_offset += MENU_ITEM_HEIGHT;
                        let row = if danger {
                            ui::danger_menu_item(t, key)
                        } else {
                            ui::menu_item(t, key)
                        };
                        let mut item_el = row
                            .flex_shrink_0()
                            .text_size(px(ui::tokens::TEXT_BODY))
                            .when(self.chrome.menu_key == Some(key) || (is_copy_path && self.chrome.file_copy_submenu), |d| {
                                d.bg(t.hover)
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .text_color(if danger { t.danger } else { t.muted })
                                    .child(symbol(icon, 16.)),
                            )
                            .child(div().flex_1().truncate().child(self.t(key)))
                            .when(!hint.is_empty(), |d| {
                                d.child(div().text_size(px(11.)).text_color(t.muted).child(hint.to_owned()))
                            })
                            .when(is_copy_path, |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_none()
                                        .text_color(t.muted)
                                        .child(symbol("right", 13.)),
                                )
                            })
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if !*hovered {
                                    return;
                                }
                                if this.chrome.file_copy_submenu != is_copy_path {
                                    this.chrome.file_copy_submenu = is_copy_path;
                                    cx.notify();
                                }
                            }));
                        if disabled {
                            item_el = item_el.opacity(0.45).cursor_default();
                        } else if is_copy_path {
                            item_el = item_el.on_click(cx.listener(|this, _, _, cx| {
                                this.chrome.file_copy_submenu = true;
                                cx.notify();
                            }));
                        } else {
                            item_el = item_el.on_click(cx.listener(move |this, _, w, cx| {
                                this.file_menu_action(key, w, cx);
                            }));
                        }
                        menu = menu.child(item_el);
                    }
                }
            }
            Popup::GitFile => {
                let Some(_) = self.tools.git_target.as_ref() else {
                    return root;
                };
                let busy = self.tools.git_busy;
                for (gi, group) in self.git_file_menu_groups().into_iter().enumerate() {
                    if gi > 0 {
                        menu = menu.child(
                            div()
                                .flex_shrink_0()
                                .h(px(1.))
                                .my(px(4.))
                                .mx(px(8.))
                                .bg(t.card_border),
                        );
                    }
                    for (key, icon) in group {
                        let danger = key == "gitContextDiscardChanges";
                        let disabled = busy && is_git_file_write_key(key);
                        let row = if disabled {
                            ui::menu_item_with_disabled(t, key, true)
                        } else if danger {
                            ui::danger_menu_item(t, key)
                        } else {
                            ui::menu_item(t, key)
                        };
                        let mut item_el = row
                            .flex_shrink_0()
                            .text_size(px(ui::tokens::TEXT_BODY))
                            .when(!disabled && self.chrome.menu_key == Some(key), |d| d.bg(t.hover))
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .text_color(if disabled {
                                        t.tertiary
                                    } else if danger {
                                        t.danger
                                    } else {
                                        t.muted
                                    })
                                    .child(symbol(icon, 16.)),
                            )
                            .child(div().flex_1().truncate().child(self.t(key)));
                        if !disabled {
                            item_el = item_el.on_click(cx.listener(move |this, _, w, cx| {
                                this.git_file_menu_action(key, w, cx);
                            }));
                        }
                        menu = menu.child(item_el);
                    }
                }
            }
            Popup::DiffMore => {
                menu = self.diff_more_menu(menu, cx);
            }
            Popup::Session(id) => menu = self.session_menu(menu, id, cx),
            Popup::Tab(pane, tab) => {
                menu = self.tab_menu(menu, pane, tab, cx);
            }
        }
        let root = self.panel_menu_layer(root, menu, cx);
        if kind == Popup::File && self.chrome.file_copy_submenu {
            if let Some(anchor_y) = file_copy_submenu_top
            {
                let sub_w = if self.project.language == 1 { 152. } else { 184. };
                let sub_h = MENU_CHROME_VERTICAL + 2. * MENU_ITEM_HEIGHT;
                let (sub_left, sub_top) = file_copy_submenu_rect(menu_left, width, anchor_y, sub_w, sub_h, w, h);
                let mut sub = ui::popup_menu(t, "file-copy-submenu", sub_w, sub_h)
                    .left(px(sub_left))
                    .top(px(sub_top));
                for key in COPY_KEYS {
                    sub = sub.child(
                        ui::menu_item(t, key)
                            .when(self.chrome.menu_key == Some(key), |d| d.bg(t.hover))
                            .on_mouse_move(cx.listener(|this, _, _, cx| {
                                if this.chrome.menu_key.take().is_some() {
                                    cx.notify();
                                }
                            }))
                            .flex_shrink_0()
                            .text_size(px(ui::tokens::TEXT_BODY))
                            .child(div().flex_1().truncate().child(self.t(key)))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.file_menu_action(key, w, cx);
                            })),
                    );
                }
                return root.child(sub);
            }
        }
        root
    }
}

const COPY_KEYS: [&str; 2] = ["copyRelativePath", "copyAbsolutePath"];

pub(super) fn group_keys(
    groups: Vec<Vec<(&'static str, &'static str)>>,
    enabled: impl Fn(&str) -> bool,
) -> Vec<Option<&'static str>> {
    let mut keys = Vec::new();
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            keys.push(None);
        }
        keys.extend(group.into_iter().map(|(key, _)| enabled(key).then_some(key)));
    }
    keys
}

fn next_key(keys: &[Option<&'static str>], current: Option<&str>, back: bool) -> Option<(usize, &'static str)> {
    let mut entries = keys.iter().enumerate().filter_map(|(i, key)| key.map(|k| (i, k)));
    let pos = current.and_then(|k| keys.iter().position(|item| *item == Some(k)));
    if back {
        entries.clone().rev().find(|(i, _)| *i < pos.unwrap_or(keys.len())).or_else(|| entries.next_back())
    } else {
        entries.clone().find(|(i, _)| pos.is_none_or(|p| *i > p)).or_else(|| entries.next())
    }
}

impl Workbench {
    pub(super) fn copy_path(&self, path: &std::path::Path, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(path.display().to_string()));
        self.toast_copied(cx);
    }

    pub(super) fn context_menu_key(&mut self, kind: Popup, k: &gpui::Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        let sub = kind == Popup::File && self.chrome.file_copy_submenu;
        let keys = match kind {
            Popup::AuxTab(id) => {
                let keys = self.aux_keys(id);
                if keys.is_empty() {
                    self.chrome.menu = None;
                    cx.notify();
                    return;
                }
                keys
            }
            Popup::Session(id) => self.session_keys(id),
            Popup::Tab(pane, tab) => self.tab_keys(pane, tab, cx),
            Popup::File if sub => COPY_KEYS.map(Some).to_vec(),
            Popup::File => group_keys(self.file_menu_groups(), |key| {
                key != "paste" || self.chrome.file_clip.is_some()
            }),
            Popup::GitMore | Popup::GitActions => self.git_menu_keys(kind, cx),
            Popup::GitFile => {
                let busy = self.tools.git_busy;
                group_keys(self.git_file_menu_groups(), |k| !busy || !is_git_file_write_key(k))
            }
            Popup::DiffMore => {
                let busy = self.tools.git_busy;
                group_keys(self.diff_menu_groups(), |k| !busy || !matches!(k, "stage" | "unstage" | "revert" | "undo"))
            }
            _ => return,
        };
        let current = self.chrome.menu_key.filter(|key| keys.contains(&Some(*key)));
        match k.key.as_str() {
            "left" | "escape" if sub => {
                self.chrome.file_copy_submenu = false;
                self.chrome.menu_key = Some("copyPath");
            }
            "escape" => self.chrome.menu = None,
            "up" | "down" | "tab" => {
                let back = k.key == "up" || (k.key == "tab" && k.modifiers.shift);
                if let Some((i, key)) = next_key(&keys, current, back) {
                    self.chrome.menu_key = Some(key);
                    if !sub {
                        self.chrome.menu_scroll.scroll_to_item(i);
                    }
                }
            }
            "right" | "enter" if kind == Popup::File && current == Some("copyPath") => {
                self.chrome.file_copy_submenu = true;
                self.chrome.menu_key = Some(COPY_KEYS[0]);
            }
            "enter" => {
                let Some(key) = current else { return };
                match kind {
                    Popup::AuxTab(id) => self.aux_tab_action(id, key, cx),
                    Popup::Session(id) => self.session_menu_action(id, key, w, cx),
                    Popup::Tab(pane, tab) => {
                        self.chrome.menu = None;
                        self.tab_action(pane, tab, key, w, cx);
                    }
                    Popup::File => self.file_menu_action(key, w, cx),
                    Popup::GitMore | Popup::GitActions => self.git_menu_action(kind, key, w, cx),
                    Popup::GitFile => self.git_file_menu_action(key, w, cx),
                    Popup::DiffMore => self.diff_menu_action(key, w, cx),
                    _ => return,
                }
            }
            _ => return,
        }
        cx.notify();
    }

    fn file_menu_action(&mut self, key: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.chrome.menu, Some((Popup::File, ..))) {
            return;
        }
        let Some((target, is_dir)) = self.chrome.file_target.clone() else { return };
        self.chrome.menu = None;
        self.chrome.file_copy_submenu = false;
        match key {
            "createFile" | "createFolder" | "rename" | "copy" | "cut" | "paste" | "delete" => {
                self.entry_action(key, target, is_dir, w, cx)
            }
            "gitFileHistory" => self.open_file_history(target, cx),
            "openInAssociatedApp" => cx.open_with_system(&target),
            "openInFileManager" if target == self.project.root => cx.open_with_system(&target),
            "openInFileManager" => cx.reveal_path(&target),
            "searchProject" => self.action(Command::Search, cx),
            "refresh" => self.navigate(self.project.dir.clone(), cx),
            "copyProjectPath" => self.copy_path(&target, cx),
            "openRootTerminal" => {
                let agent = match self.agent_panel.default_agent().unwrap_or(self.project.preferences.agent) {
                    Agent::Cmd => Agent::Cmd,
                    _ => Agent::PowerShell,
                };
                let id = self.project.model.create_session(agent, target);
                self.launch_new(id, cx);
                self.changed(cx);
            }
            "copyRelativePath" | "copyAbsolutePath" => {
                let path = if key == "copyRelativePath" {
                    target.strip_prefix(&self.project.root).unwrap_or(&target)
                } else {
                    &target
                };
                self.copy_path(path, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn git_file_menu_groups(&self) -> Vec<Vec<(&'static str, &'static str)>> {
        let Some(change) = self.tools.git_target.as_ref() else {
            return Vec::new();
        };
        let blocked = self.tools.git.as_ref().is_some_and(|r| r.blocked);
        git_file_menu_sections(change, blocked)
    }

    fn git_file_menu_action(&mut self, key: &'static str, _w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.chrome.menu, Some((Popup::GitFile, ..))) {
            return;
        }
        let Some(change) = self.tools.git_target.clone() else {
            return;
        };
        self.chrome.menu = None;
        let root = self
            .tools
            .git
            .as_ref()
            .map_or_else(|| self.project.root.clone(), |r| r.root.clone());
        let full_path = crate::tools::git_panel::repo_entry_path(&root, &change.path);
        match key {
            "gitContextOpenChanges" => self.open_comparison(git::Action::Diff(change), cx),
            "gitContextOpenFile" if full_path.starts_with(&self.project.root) => {
                self.file(full_path, cx)
            }
            "gitFileHistory" => self.open_file_history(full_path, cx),
            "openInExplorer" if full_path.starts_with(&self.project.root) => {
                if let Some(parent) = full_path.parent().map(std::path::Path::to_owned) {
                    self.project.model.sidebar = true;
                    self.panel = Panel::Files;
                    self.chrome.reveal = Some(full_path);
                    self.navigate(parent, cx);
                    self.changed(cx);
                }
            }
            "openInFileManager" => cx.reveal_path(&full_path),
            "copyRelativePath" => {
                let rel = full_path
                    .strip_prefix(&self.project.root)
                    .unwrap_or(std::path::Path::new(&change.path));
                self.copy_path(rel, cx);
            }
            "copyAbsolutePath" => self.copy_path(&full_path, cx),
            "gitStage" | "gitUnstage" => self.git_run(git::Action::Toggle(change), cx),
            "gitRestoreFile" | "gitContextDiscardChanges" => {
                self.confirm_git_discard(change, cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

fn is_git_file_write_key(key: &str) -> bool {
    matches!(
        key,
        "gitStage" | "gitUnstage" | "gitRestoreFile" | "gitContextDiscardChanges"
    )
}

fn git_file_menu_sections(
    change: &git::Change,
    repo_blocked: bool,
) -> Vec<Vec<(&'static str, &'static str)>> {
    let unstaged_deleted = !change.staged && change.code == 'D';
    let untracked = !change.staged && change.code == 'A';
    let conflicted = change.code == 'U';
    let mut open = vec![("gitContextOpenChanges", "diff")];
    if !unstaged_deleted {
        open.push(("gitContextOpenFile", "file"));
    }
    if !untracked {
        open.push(("gitFileHistory", "clock"));
    }
    let mut locate = Vec::new();
    if !unstaged_deleted {
        locate.push(("openInExplorer", "locate"));
        locate.push(("openInFileManager", "open-folder"));
    }
    locate.push(("copyRelativePath", "copy"));
    locate.push(("copyAbsolutePath", "copy"));
    let mut groups = vec![open, locate];
    if !conflicted && !repo_blocked {
        if change.staged {
            groups.push(vec![("gitUnstage", "min")]);
        } else if unstaged_deleted {
            groups.push(vec![("gitStage", "plus"), ("gitRestoreFile", "undo")]);
        } else {
            groups.push(vec![
                ("gitStage", "plus"),
                ("gitContextDiscardChanges", "trash"),
            ]);
        }
    }
    groups
}

fn file_menu_sections(
    is_root: bool,
    folder: bool,
    has_clip: bool,
) -> Vec<Vec<(&'static str, &'static str)>> {
    if is_root {
        return vec![
            vec![("createFile", "file-plus"), ("createFolder", "create-folder")],
            vec![("paste", "paste")],
            vec![
                ("openInFileManager", "open-folder"),
                ("openRootTerminal", "root-terminal"),
                ("searchProject", "search"),
            ],
            vec![("copyProjectPath", "copy")],
            vec![("refresh", "reload")],
        ];
    }
    let raw: [&[(&'static str, &'static str)]; 3] = [
        &[("createFile", "file-plus"), ("createFolder", "create-folder")],
        &[
            ("openInAssociatedApp", "external"),
            ("openInFileManager", "open-folder"),
            ("gitFileHistory", "clock"),
            ("copy", "duplicate"),
            ("cut", "scissors"),
            ("paste", "paste"),
            ("copyPath", "copy"),
        ],
        &[("rename", "edit-icon"), ("delete", "trash")],
    ];
    raw.into_iter()
        .map(|group| {
            group
                .iter()
                .copied()
                .filter(|(key, _)| {
                    if *key == "paste" && !has_clip
                    {
                        return false;
                    }
                    !(folder && matches!(*key, "openInAssociatedApp" | "gitFileHistory"))
                })
                .collect::<Vec<_>>()
        })
        .filter(|group| !group.is_empty())
        .collect()
}

fn file_copy_submenu_rect(
    menu_left: f32,
    menu_width: f32,
    anchor_y: f32,
    sub_w: f32,
    sub_h: f32,
    window_w: f32,
    window_h: f32,
) -> (f32, f32) {
    let left = if menu_left + menu_width + sub_w <= window_w - 4. {
        menu_left + menu_width - 1.
    } else {
        (menu_left - sub_w + 1.).max(4.)
    };
    let top = (anchor_y - 5.).clamp(4., (window_h - sub_h - 6.).max(4.));
    (left, top)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_and_copy_strokes_align_at_display_scales() {
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            for (key, side) in [("open-session", 18.), ("copy", 16.)] {
                let pixels = (side * scale).round() as u32;
                let svg = symbol_svg(key, side, pixels);
                let icon = icons::control_icon(&svg, pixels, 0xffffffff).expect("icon");
                let bytes = icon.as_bytes(0).expect("pixels");
                let alpha = |x: u32, y: u32| bytes[((y * pixels + x) * 4 + 3) as usize];
                // 避开圆角、箭头和交叉点，比较横竖线段在像素网格上的切面。
                let (x, y) = if key == "copy" {
                    (pixels * 3 / 5, pixels * 3 / 5)
                } else {
                    (pixels / 2, pixels * 3 / 8)
                };
                let profile = |vertical: bool| {
                    (pixels / 2..pixels)
                        .map(|i| if vertical { alpha(i, y) } else { alpha(x, i) })
                        .filter(|&a| a > 0)
                        .collect::<Vec<_>>()
                };
                let horizontal = profile(false);
                let vertical = profile(true);
                // 抗锯齿计算存在 8 位透明度舍入误差。
                assert_eq!(horizontal.len(), vertical.len(), "{key} at {pixels}px");
                assert!(
                    horizontal.iter().zip(&vertical).all(|(a, b)| a.abs_diff(*b) <= 2),
                    "{key} at {pixels}px: {horizontal:?} vs {vertical:?}"
                );
                assert!(horizontal.iter().any(|&a| a >= 180), "{key} at {pixels}px");
            }
        }
    }

    #[test]
    fn menu_navigation_skips_disabled_and_dividers_and_wraps() {
        let keys = group_keys(vec![vec![("a", ""), ("b", "")], vec![("c", "")]], |k| k != "b");
        assert_eq!(next_key(&keys, None, false), Some((0, "a")));
        assert_eq!(next_key(&keys, Some("a"), false), Some((3, "c")));
        assert_eq!(next_key(&keys, Some("c"), false), Some((0, "a")));
        assert_eq!(next_key(&keys, Some("a"), true), Some((3, "c")));
        assert_eq!(next_key(&keys, None, true), Some((3, "c")));
        assert_eq!(next_key(&[None], None, false), None);
    }

    #[test]
    fn file_menu_groups_filter_and_keep_delete_last() {
        let file = file_menu_sections(false, false, false);
        assert_eq!(file.iter().map(Vec::len).collect::<Vec<_>>(), [2, 6, 2]);
        assert_eq!(file.last().and_then(|g| g.last()).map(|i| i.0), Some("delete"));

        let folder_with_clip = file_menu_sections(false, true, true);
        assert_eq!(
            folder_with_clip.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 5, 2]
        );

        let root_no_clip = file_menu_sections(true, true, false);
        assert_eq!(
            root_no_clip.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 1, 3, 1, 1]
        );
        assert_eq!(root_no_clip, file_menu_sections(true, true, true));
        assert!(root_no_clip
            .iter()
            .flatten()
            .all(|(k, _)| !matches!(*k, "cut" | "copy" | "delete" | "rename" | "collapseTree")));

        let (right_x, right_y) = file_copy_submenu_rect(100., 232., 300., 160., 72., 1280., 720.);
        assert_eq!((right_x, right_y), (331., 295.));
        let (left_x, bottom_y) = file_copy_submenu_rect(1020., 232., 700., 160., 72., 1280., 720.);
        assert_eq!((left_x, bottom_y), (861., 642.));

        for locale in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(locale);
            for key in file
                .iter()
                .flatten()
                .map(|(k, _)| *k)
                .chain(root_no_clip.iter().flatten().map(|(k, _)| *k))
                .chain(["copyRelativePath", "copyAbsolutePath"])
            {
                assert!(
                    labels[key].as_str().is_some_and(|s| !s.is_empty()),
                    "{locale} {key}"
                );
            }
        }
    }

    #[test]
    fn branch_menu_anchors_above_status_bar_using_content_height() {
        let (height, bottom) = Workbench::branch_menu_layout(3, 1080., true);
        assert_eq!(height, 140.);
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
        assert_eq!(height, 140.);
        assert_eq!(bottom, None);
    }

    #[test]
    fn new_menu_height_counts_installed_shells_and_clamps_to_viewport() {
        assert_eq!(Workbench::new_menu_height(4, Some(7), 800.), 399.);
        assert_eq!(Workbench::new_menu_height(4, None, 800.), 213.);
        assert_eq!(Workbench::new_menu_height(4, Some(0), 800.), 213.);
        assert_eq!(Workbench::new_menu_height(4, Some(7), 200.), 192.);
        assert_eq!(Workbench::new_menu_height(4, Some(7), 0.), 1.);
    }

    #[test]
    fn git_file_menu_groups_match_change_kind_and_locale_keys() {
        let change = |staged, code| git::Change {
            path: ".winc/run.json".into(),
            staged,
            code,
        };
        let keys = |groups: Vec<Vec<(&'static str, &'static str)>>| {
            groups
                .into_iter()
                .map(|g| g.into_iter().map(|(k, _)| k).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            keys(git_file_menu_sections(&change(false, 'D'), false)),
            vec![
                vec!["gitContextOpenChanges", "gitFileHistory"],
                vec!["copyRelativePath", "copyAbsolutePath"],
                vec!["gitStage", "gitRestoreFile"],
            ]
        );
        assert_eq!(
            keys(git_file_menu_sections(&change(false, 'M'), false)),
            vec![
                vec!["gitContextOpenChanges", "gitContextOpenFile", "gitFileHistory"],
                vec!["openInExplorer", "openInFileManager", "copyRelativePath", "copyAbsolutePath"],
                vec!["gitStage", "gitContextDiscardChanges"],
            ]
        );
        assert_eq!(
            keys(git_file_menu_sections(&change(false, 'A'), false)),
            vec![
                vec!["gitContextOpenChanges", "gitContextOpenFile"],
                vec!["openInExplorer", "openInFileManager", "copyRelativePath", "copyAbsolutePath"],
                vec!["gitStage", "gitContextDiscardChanges"],
            ]
        );
        assert_eq!(
            keys(git_file_menu_sections(&change(true, 'M'), false)),
            vec![
                vec!["gitContextOpenChanges", "gitContextOpenFile", "gitFileHistory"],
                vec!["openInExplorer", "openInFileManager", "copyRelativePath", "copyAbsolutePath"],
                vec!["gitUnstage"],
            ]
        );
        assert_eq!(
            keys(git_file_menu_sections(&change(false, 'U'), true)).len(),
            2
        );
        assert_eq!(
            keys(git_file_menu_sections(&change(false, 'D'), true)).len(),
            2
        );

        for locale in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(locale);
            for key in [
                "gitContextOpenChanges",
                "gitContextOpenFile",
                "gitFileHistory",
                "openInExplorer",
                "openInFileManager",
                "copyRelativePath",
                "copyAbsolutePath",
                "gitStage",
                "gitUnstage",
                "gitRestoreFile",
                "gitRestoreFileConfirm",
                "gitRestoreFileConfirmOk",
                "gitContextDiscardChanges",
                "gitDiscardConfirm",
                "gitDiscardConfirmOk",
                "gitDiscardUntrackedConfirm",
            ] {
                assert!(
                    labels[key].as_str().is_some_and(|s| !s.is_empty()),
                    "{locale} {key}"
                );
            }
        }
    }
}
