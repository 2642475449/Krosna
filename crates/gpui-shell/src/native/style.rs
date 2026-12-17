use super::layout::Axis;
use gpui::{rgb, Rgba};

pub const UI: &str = "Microsoft YaHei UI";
pub const CODE: &str = "Consolas";
pub const ICON: &str = "Segoe MDL2 Assets";
pub const THEMES: [&str; 4] = ["dark-starry", "dark-mocha", "light-glass", "light-warm"];
const CSS: &str = include_str!("../../../../src/styles/themes.css");
pub const LOCALES: [&str; 3] = [
    include_str!("../../../../src/locales/ja-JP.json"),
    include_str!("../../../../src/locales/zh-CN.json"),
    include_str!("../../../../src/locales/en-US.json"),
];

#[derive(Clone, Copy)]
pub struct Theme {
    pub project_colors: [Rgba; 12],
    pub editor: [u32; 12],
    pub on_primary: Rgba,
    pub card_border: Rgba,
    pub active: Rgba,
    pub yellow: Rgba,
    pub green: Rgba,
    pub app: Rgba,
    pub panel: Rgba,
    pub hover: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub add: Rgba,
    pub remove: Rgba,
}
impl Theme {
    pub fn load(index: usize) -> Self {
        // 仅解析四套主题中明确声明的十六进制颜色，避免与前端配色分叉。
        let block = CSS
            .split_once(&format!("[data-theme=\"{}\"] {{", THEMES[index]))
            .expect("theme")
            .1
            .split('}')
            .next()
            .expect("block");
        let token = |key: &str| {
            let prefix = format!("--cs-{key}:");
            let hex = block
                .lines()
                .find_map(|line| line.trim().strip_prefix(&prefix))
                .expect("theme token")
                .trim()
                .trim_end_matches(';')
                .trim_start_matches('#');
            u32::from_str_radix(hex, 16).expect("theme color")
        };
        let color = |key: &str| rgb(token(key));
        Self {
            project_colors: [
                "green", "purple", "blue", "amber", "pink", "cyan", "red", "orange", "lime",
                "teal", "indigo", "copper",
            ]
            .map(|name| color(&format!("project-icon-{name}"))),
            editor: [
                "code-keyword",
                "code-string",
                "code-number",
                "code-type",
                "code-function",
                "code-annotation",
                "code-comment",
                "bg-card-solid",
                "text-primary",
                "text-tertiary",
                "bg-active",
                "primary",
            ]
            .map(token),
            on_primary: color("text-on-primary"),
            card_border: color("border-card"),
            active: color("bg-active"),
            yellow: color("accent-yellow"),
            green: color("accent-green"),
            app: color("bg-app"),
            add: color(if index < 2 {
                "code-string"
            } else {
                "code-number"
            }),
            remove: color(if index < 2 { "danger" } else { "code-string" }),
            panel: color("bg-card-solid"),
            hover: color("bg-hover"),
            border: color("border"),
            text: color("text-primary"),
            muted: color("text-secondary"),
            accent: color("primary"),
        }
    }
}
pub fn locale(index: usize) -> serde_json::Value {
    let mut json: serde_json::Value = serde_json::from_str(LOCALES[index]).expect("translations");
    let mut labels = json["nativeLayout"].take();
    for key in [
        "quickSearchRecentEmpty",
        "quickSearchEmpty",
        "quickSearchPlaceholder",
    ] {
        labels[key] = json["titleBar"][key].take();
    }
    labels["runnerTitle"] = json["bottomRunner"]["title"].take();
    labels["runnerEmpty"] = json["bottomRunner"]["noActiveRun"].take();
    labels["toggleDock"] = json["auxiliaryDock"]["toggle"].take();
    labels["notInstalled"] = json["newSessionMenu"]["notInstalled"].take();
    labels["detecting"] = json["newSession"]["detecting"].take();
    labels["copyPath"] = json["common"]["copyPath"].take();
    labels["reveal"] = json["tabBar"]["openInSystemFileManager"].take();
    labels["indexLabel"] = json["statusBar"]["backgroundTasks"]["indexCompact"].take();
    for k in [
        "gitGraphPanel",
        "gitPreviousChange",
        "gitNextChange",
        "gitGraphPlaceholder",
        "gitChangesPanel",
        "gitUntrackedSection",
        "gitCommitPlaceholderShort",
        "gitWorktreeBranches",
        "copyRelativePath",
    ] {
        labels[k] = json["sidebar"][k].take();
    }
    labels["home"] = json["home"]["overview"].take();
    for key in ["projectLauncher", "projectIcons", "common"] {
        labels[key] = json[key].take();
    }
    labels["prefs"] = json["settings"].take();
    labels
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Git,
    Search,
    Settings,
    Commands,
    NewTerminal,
    OpenProject,
    Projects,
    Sessions,
    Sidebar,
    New,
    Close,
    Next,
    Pane,
    Split(Axis),
    Theme,
    Language,
    Reset,
}
pub const COMMANDS: [(Command, &str, &str, &str); 18] = [
    (Command::Git, "git", "g", "\u{e8f1}"),
    (Command::Search, "search", "f", "\u{e721}"),
    (Command::Commands, "commands", "e", "\u{e756}"),
    (Command::Settings, "settings", ",", "\u{e713}"),
    (Command::NewTerminal, "newTerminal", "y", "\u{e756}"),
    (Command::OpenProject, "project", "o", "\u{e8da}"),
    (Command::Projects, "projects", "p", "\u{e81c}"),
    (Command::Sessions, "sessions", "n", "\u{e8f2}"),
    (Command::Sidebar, "sidebar", "b", "\u{e700}"),
    (Command::New, "newTab", "t", "\u{e710}"),
    (Command::Split(Axis::X), "right", "r", "\u{e89f}"),
    (Command::Split(Axis::Y), "down", "d", "\u{e8c4}"),
    (Command::Close, "close", "w", "\u{e711}"),
    (Command::Next, "next", "tab", "\u{e72a}"),
    (Command::Pane, "pane", "j", "\u{e7c4}"),
    (Command::Theme, "theme", "k", "\u{e790}"),
    (Command::Language, "language", "l", "\u{e774}"),
    (Command::Reset, "reset", "0", "\u{e777}"),
];
impl Command {
    pub fn info(self) -> (&'static str, String, &'static str) {
        let (_, key, shortcut, glyph) = COMMANDS
            .iter()
            .find(|c| c.0 == self)
            .expect("registered command");
        (key, format!("Ctrl+{}", shortcut.to_uppercase()), glyph)
    }
}
#[test]
fn resources_cover_every_theme_and_command() {
    for i in 0..THEMES.len() {
        let t = Theme::load(i);
        assert_ne!(t.text, t.panel);
    }
    for i in 0..LOCALES.len() {
        let l = locale(i);
        for key in [
            "quickSearchPlaceholder",
            "quickSearchEmpty",
            "quickSearchRecentEmpty",
            "runnerTitle",
            "runnerEmpty",
            "toggleDock",
            "quickFind",
            "terminalMenu",
            "agentMenu",
            "emptySessions",
            "openChanges",
            "runCommand",
        ] {
            assert!(l[key].is_string(), "{i} {key}");
        }
        for (_, key, _, _) in COMMANDS {
            assert!(l[key].is_string());
        }
    }
}
