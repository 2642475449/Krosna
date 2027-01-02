use super::layout::Axis;
use gpui::{rgb, Rgba};

/// 沿用 Web 版的拉丁字体优先级，明确指定中文回退，其他缺字交给系统。
pub fn ui_font(window: &gpui::Window) -> gpui::Font {
    static FONT: std::sync::OnceLock<gpui::Font> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        let names = window.text_system().all_font_names();
        let family = if names.iter().any(|name| name == "Inter") {
            "Inter"
        } else {
            "Segoe UI"
        };
        let mut font = gpui::font(family);
        font.fallbacks = Some(gpui::FontFallbacks::from_fonts(vec![
            "Microsoft YaHei UI".into(),
            "Noto Sans CJK SC".into(),
        ]));
        font
    })
    .clone()
}

pub const CODE: &str = "Consolas";
#[allow(dead_code)]
pub const ICON: &str = "Segoe MDL2 Assets";
pub const THEMES: [&str; 4] = ["dark-starry", "dark-mocha", "light-glass", "light-warm"];
const CSS: &str = include_str!("../../assets/themes.css");
pub const LOCALES: [&str; 3] = [
    include_str!("../../assets/locales/ja-JP.json"),
    include_str!("../../assets/locales/zh-CN.json"),
    include_str!("../../assets/locales/en-US.json"),
];

#[derive(Clone, Copy)]
pub struct Theme {
    pub about_footer: Rgba,
    pub about_flow: [Rgba; 6],
    pub project_colors: [Rgba; 12],
    pub editor: [u32; krosna_native_editor::native::EDITOR_COLOR_COUNT],
    pub on_primary: Rgba,
    pub sidebar_border: Rgba,
    pub folder: Rgba,
    pub tertiary: Rgba,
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
    pub danger: Rgba,
    pub window_close_hover_bg: Rgba,
    pub window_close_pressed_bg: Rgba,
    pub window_close_text: Rgba,
    pub add: Rgba,
    pub remove: Rgba,
    pub diff_stat_add: Rgba,
    pub diff_stat_del: Rgba,
}
impl Theme {
    pub fn is_light(&self) -> bool {
        0.2126 * self.panel.r + 0.7152 * self.panel.g + 0.0722 * self.panel.b > 0.5
    }
    pub fn load(index: usize) -> Self {
        // 直接读取四套主题中声明的颜色，避免与前端配色分叉。
        let block = CSS
            .split_once(&format!("[data-theme=\"{}\"] {{", THEMES[index]))
            .expect("theme")
            .1
            .split('}')
            .next()
            .expect("block");
        let value = |key: &str| {
            let prefix = format!("--cs-{key}:");
            block
                .lines()
                .find_map(|line| line.trim().strip_prefix(&prefix))
                .expect("theme token")
                .trim()
                .trim_end_matches(';')
        };
        let token = |key: &str| {
            let hex = value(key).trim_start_matches('#');
            u32::from_str_radix(hex, 16).expect("theme color")
        };
        let color = |key: &str| rgb(token(key));
        let mut footer = value("about-flow-footer")
            .trim_start_matches("rgba(")
            .trim_end_matches(')')
            .split(',')
            .map(|v| v.trim().parse::<f32>().expect("theme channel"));
        let mut channel = || footer.next().expect("rgba channel");
        Self {
            about_footer: Rgba {
                r: channel() / 255.,
                g: channel() / 255.,
                b: channel() / 255.,
                a: channel(),
            },
            about_flow: [
                "about-flow-base",
                "about-flow-pale",
                "about-flow-vivid",
                "about-flow-cobalt",
                "about-flow-deep",
                "about-flow-highlight",
            ]
            .map(color),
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
                "code-property",
                "code-builtin",
                "code-escape",
                "code-tag",
                "code-constant",
            ]
            .map(token),
            on_primary: color("text-on-primary"),
            sidebar_border: color("border-sidebar"),
            folder: color("folder-icon"),
            tertiary: color("text-tertiary"),
            card_border: color("border-card"),
            active: color("bg-active"),
            yellow: color("accent-yellow"),
            green: color("accent-green"),
            app: color("bg-app"),
            add: color("git-add"),
            remove: color("git-remove"),
            diff_stat_add: color("diff-stat-add"),
            diff_stat_del: color("diff-stat-del"),
            panel: color("bg-card-solid"),
            hover: color("bg-hover"),
            border: color("border"),
            text: color("text-primary"),
            muted: color("text-secondary"),
            accent: color("primary"),
            danger: color("danger"),
            window_close_hover_bg: color("window-close-hover-bg"),
            window_close_pressed_bg: color("window-close-pressed-bg"),
            window_close_text: color("window-close-text"),
        }
    }
}
pub fn locale(index: usize) -> std::sync::Arc<serde_json::Value> {
    use std::sync::{Arc, OnceLock};
    static CACHE: [OnceLock<Arc<serde_json::Value>>; LOCALES.len()] =
        [const { OnceLock::new() }; LOCALES.len()];
    CACHE[index].get_or_init(|| Arc::new(parse_locale(index))).clone()
}

fn parse_locale(index: usize) -> serde_json::Value {
    let mut json: serde_json::Value = serde_json::from_str(LOCALES[index]).expect("translations");
    let mut labels = json["nativeLayout"].take();
    labels["noticeUnits"] = serde_json::json!({
        "seconds": json["scheduledTasks"]["durationSeconds"],
        "minutes": json["statusBar"]["quota"]["minutes"],
        "hours": json["statusBar"]["quota"]["hours"]
    });
    labels["links"] = json["terminal"].clone();
    labels["sessionFeedback"] = json["sessionFeedback"].take();
    for key in ["sessionLastActivity", "sessionCreatedAt"] {
        labels[key] = json["sidebar"][key].take();
    }
    labels["taskMonitor"] = json["taskMonitor"].take();
    for key in [
        "quickSearchRecentEmpty",
        "quickSearchRecentUnavailable",
        "quickSearchEmpty",
        "quickSearchIndexUnavailable",
        "quickSearchPlaceholder",
        "quickSearchLimit",
        "quickSearchCount",
        "projectSwitcherCurrentProject",
    ] {
        labels[key] = json["titleBar"][key].take();
    }
    labels["collapseSidebar"] = json["titleBar"]["collapseSidebar"].take();
    labels["locateActiveFile"] = json["sidebar"]["locateActiveFile"].take();
    labels["collapseTree"] = json["sidebar"]["collapseAll"].take();
    labels["qc"] = json["quickCommands"].clone();
    labels["runner"] = json["bottomRunner"].clone();
    labels["runnerTitle"] = json["bottomRunner"]["title"].take();
    labels["runnerEmpty"] = json["bottomRunner"]["noActiveRun"].take();
    labels["toggleDock"] = json["auxiliaryDock"]["toggle"].clone();
    labels["auxiliaryDock"] = json["auxiliaryDock"].take();
    labels["notInstalled"] = json["newSessionMenu"]["notInstalled"].take();
    labels["detecting"] = json["newSession"]["detecting"].clone();
    for (group, keys) in [
        ("tabBar", "allTabs restartSession restartSessionTitle splitMoveRight splitMoveDown closeTab closeOtherTabs closeAllTabs"),
        ("sidebar", "openSession copyProjectPath renameSession pinSession unpinSession pinnedSection sessionsSection archiveSession sessionArchived gitFileHistory"),
        ("common", "refresh openRootTerminal searchProject openInFileManager openInExplorer openInAssociatedApp"),
        ("fileTabs", "openInBrowser previewModeSource previewModeSplit previewModePreview zoomReset zoomFit pictureReadError pictureInvalid pictureByteLimit pictureSvgLimit pictureDimensions pictureLegacyLimit pictureLoading pictureOriginal pictureFullError pdfZoomIn pdfZoomOut mediaPlay mediaPause mediaMute mediaUnmute mediaVolume mediaSeek mediaLoading mediaUnavailable pdfPreviousPage pdfNextPage openFailed binaryUnsupported"),
    ] {
        for key in keys.split_whitespace() {
            labels[key] = json[group][key].clone();
        }
    }
    labels["logTitle"] = json["gitFileHistory"]["logTitle"].clone();
    labels["historyLimit"] = json["filePreview"]["tooLargeGitDiff"].clone();
    labels["logText"] = json["gitFileHistory"].clone();
    labels["logFiles"] = json["sidebar"]["gitGraphTooltipFilesChanged"].clone();
    labels["copyPath"] = json["common"]["copyPath"].take();
    labels["reveal"] = json["tabBar"]["openInSystemFileManager"].take();
    labels["indexLabel"] = json["statusBar"]["backgroundTasks"]["indexCompact"].take();
    for k in [
        "gitGraphPanel",
        "gitGraphWorktreeCount",
        "gitGraphLoading",
        "gitGraphLoadFailed",
        "gitGraphTooltipLoading",
        "gitGraphTooltipFilesChanged",
        "gitGraphTooltipInsertions",
        "gitGraphTooltipDeletions",
        "gitGraphLoadingMore",
        "gitGraphAllLoaded",
        "gitGraphFilesLoading",
        "gitGraphFilesLoadFailed",
        "gitGraphFilesEmpty",
        "gitGraphFileDiffFailed",
        "gitGraphCopyRevision",
        "gitGraphCopyRevisionSuccess",
        "gitGraphCopyRevisionFailed",
        "gitPreviousChange",
        "gitNextChange",
        "gitGraphPlaceholder",
        "gitChangesPanel",
        "gitConflictsSection",
        "gitRebaseBlockedByConflicts",
        "gitStagedSection",
        "gitChangesSection",
        "gitUntrackedSection",
        "gitCommitPlaceholderShort",
        "gitWorktreeBranches",
        "copyRelativePath",
        "copyAbsolutePath",
        "gitInitTitle",
        "gitInitDescription",
        "gitInitAction",
        "gitCommit",
        "gitStageAllAndCommit",
        "gitCommitAmend",
        "gitCommitAndPush",
        "gitCommitAndSync",
        "gitCommitRemotePartial",
        "gitSyncChanges",
        "gitStageAllCommitConfirmContent",
        "gitStageAll",
        "gitStage",
        "gitUnstage",
        "gitRestoreFile",
        "gitRestoreFileConfirm",
        "gitRestoreFileConfirmOk",
        "gitDiscardConfirm",
        "gitDiscardConfirmOk",
        "gitDiscardUntrackedConfirm",
        "gitContextOpenChanges",
        "gitContextOpenFile",
        "gitContextDiscardChanges",
        "gitGenerateShort",
        "gitGenerateCommitMessage",
        "gitGenerateCommitMessageAgentRequired",
        "gitGenerateCommitMessageSuccessWithProfile",
        "gitGenerateCommitMessageDraftPreserved",
        "gitGenerateCommitMessageFailed",
        "gitGenerateCommitMessageRetryHint",
        "gitGenerateCommitMessageLoading",
        "gitChooseCommitMessageProfile",
        "gitCommitMessageProfileDefault",
        "gitCommitMessageProfileRequired",
        "gitGenerationExitCode",
        "gitGenerationErrors",
        "gitCommitShortcut",
        "gitCommitScopeStagedOnly",
        "gitCommitScopeStaged",
        "gitCommitScopeAll",
        "gitDetached",
        "gitNoChanges",
    ] {
        labels[k] = json["sidebar"][k].take();
    }
    for (key, source) in [
        ("gitAddRemote", "add"), ("gitManageRemote", "manage"),
        ("gitSetUpstream", "upstream"), ("gitPublish", "publish"),
        ("gitPublishHint", "publishHint"), ("gitUpstreamHint", "upstreamHint"),
        ("gitConfigHint", "configHint"), ("gitRemoteSave", "save"),
    ] {
        labels[key] = json["sidebar"]["remoteActions"][source].clone();
    }
    for key in ["gitRemoteName", "gitRemoteUrl", "gitConnectRemoteDetached", "gitInvalidRemote",
        "gitPushTargetChanged", "gitNoRemote", "gitNoRemoteBranches"] {
        labels[key] = json["sidebar"][key].clone();
    }
    for key in ["gitBranchSearchPlaceholder", "gitBranchCreateFromQuery", "gitBranchNamePlaceholder",
        "gitBranchNoMatch", "gitCheckoutRemoteBranch", "gitBranchDeleteConfirm",
        "gitDeleteBranch", "gitMergeBranch"] {
        labels[key] = json["sidebar"][key].clone();
    }
    labels["gitFetchSynced"] = json["sidebar"]["remoteActions"]["fetchSynced"].clone();
    labels["gitFetchCounts"] = json["sidebar"]["remoteActions"]["fetchCounts"].clone();
    labels["gitFetchWorking"] = json["sidebar"]["remoteActions"]["fetchWorking"].clone();
    labels["gitFetchUpdates"] = json["sidebar"]["remoteActions"]["fetch"].clone();
    labels["gitMore"] = json["diffTools"]["more"].clone();
    labels["gitSyncHint"] = json["sidebar"]["remoteActions"]["statusHint"].clone();
    labels["gitSync"] = json["sidebar"]["remoteActions"]["sync"].clone();
    labels["gitPullShort"] = json["sidebar"]["remoteActions"]["pull"].clone();
    let rebase_op = json["sidebar"]["gitOperationRebase"]
        .as_str()
        .unwrap_or("rebase")
        .to_owned();
    labels["gitContinueRebase"] = serde_json::Value::String(
        json["sidebar"]["gitContinueOperation"]
            .as_str()
            .unwrap_or("Continue {{operation}}")
            .replace("{{operation}}", &rebase_op),
    );
    labels["gitAbortRebase"] = serde_json::Value::String(
        json["sidebar"]["gitAbortOperation"]
            .as_str()
            .unwrap_or("Abort {{operation}}")
            .replace("{{operation}}", &rebase_op),
    );
    for key in [
        "createFile",
        "createFolder",
        "resourceDeleteConfirm",
        "resourceDeleteConfirmMultiple",
    ] {
        labels[key] = json["sidebar"][key].clone();
    }
    for key in ["rename", "cut", "copy", "paste", "delete", "edit"] {
        labels[key] = json["common"][key].clone();
    }
    for key in ["clipboardImageInvalid", "clipboardImageTooLarge", "clipboardImageUnsupported"] {
        labels[key] = json["terminal"][key].clone();
    }
    labels["diffTools"] = json["diffTools"].take();
    labels["globalSearch"] = json["globalSearch"].clone();
    labels["position"] = json["globalSearch"]["position"].take();
    labels["home"] = json["home"]["overview"].take();
    for key in ["projectLauncher", "projectIcons", "common"] {
        labels[key] = json[key].take();
    }
    for key in [
        "gitAutoFetch",
        "gitAutoFetchInterval",
        "gitFetchMinutes",
        "gitRefreshSettingsHint",
    ] {
        labels[key] = json["sidebar"][key].clone();
    }
    labels["options"] = json["newSession"].take();
    labels["statusSpaces"] = json["statusBar"]["file"]["spaces"].clone();
    labels["statusTabs"] = json["statusBar"]["file"]["tabs"].clone();
    labels["statusBar"] = json["statusBar"].clone();
    labels["prefs"] = json["settings"].take();
    labels["onboarding"] = json["onboarding"].take();
    labels["sounds"] = json["sounds"].take();
    labels["background"] = json["background"].take();
    labels["fileCopyConfirm"] = json["fileCopyConfirm"].take();
    for key in ["copyExternalSuccess", "copyExternalFailed"] {
        labels[key] = json["sidebar"][key].clone();
    }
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
            "allTabs",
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
            "rename",
            "cut",
            "copy",
            "paste",
            "delete",
            "createFile",
            "createFolder",
            "resourceDeleteConfirm",
            "copyExternalSuccess",
            "copyExternalFailed",
        ] {
            assert!(l[key].is_string(), "{i} {key}");
        }
        for key in [
            "modalTitleSingle",
            "modalTitleFolder",
            "folderName",
            "expandAfterCopy",
            "copyAction",
            "sourceError",
            "modalTitleMultiple",
            "sourceSummary",
            "newName",
            "destinationLabel",
            "pathHint",
            "openAfterCopy",
            "chooseDirectory",
            "invalidName",
            "nameExists",
            "namesExist",
            "destinationRequired",
            "nameRequired",
        ] {
            assert!(
                l["fileCopyConfirm"][key]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()),
                "{i} fileCopyConfirm.{key}"
            );
        }
        for key in [
            "toggle",
            "add",
            "collapse",
            "terminal",
            "file",
            "sideTask",
            "newSideTask",
            "pin",
            "openInWorkspace",
            "closeProcessesTitle",
            "closeProcessesDescription",
            "binaryFile",
            "sessionUnavailable",
            "openFile",
            "filePlaceholder",
            "fileHint",
            "noFiles",
        ] {
            assert!(l["auxiliaryDock"][key].is_string(), "{i} auxiliaryDock.{key}");
        }
        for (_, key, _, _) in COMMANDS {
            assert!(l[key].is_string());
        }
    }
}

#[test]
fn literal_translations_exist_in_all_locales() {
    fn collect(
        dir: &std::path::Path,
        re: &regex::Regex,
        keys: &mut std::collections::BTreeSet<String>,
    ) {
        for entry in std::fs::read_dir(dir).expect("native sources") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                collect(&path, re, keys);
            } else if path.extension().is_some_and(|s| s == "rs") {
                let src = std::fs::read_to_string(path).expect("Rust source");
                keys.extend(re.captures_iter(&src).map(|c| c[1].to_owned()));
            }
        }
    }
    let mut keys = std::collections::BTreeSet::new();
    collect(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/native"),
        &regex::Regex::new(r#"\.t\(\s*"([\w.]+)"\s*\)"#).expect("regex"),
        &mut keys,
    );
    keys.extend(
        [
            "legacyNew",
            "legacyMerge",
            "legacyUndo",
            "legacyImport",
            "legacyScan",
            "closeTab",
            "closeOtherTabs",
            "closeAllTabs",
        ]
        .map(String::from),
    );
    for i in 0..LOCALES.len() {
        let labels = locale(i);
        for key in &keys {
            assert!(
                labels[key].as_str().is_some_and(|s| !s.trim().is_empty()),
                "{i} {key}"
            );
        }
    }
}

#[test]
fn syntax_colors_are_readable_in_every_theme() {
    let luminance = |color: Rgba| {
        let channel = |v: f32| {
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    };
    for (index, name) in THEMES.iter().enumerate() {
        let t = Theme::load(index);
        let bg = luminance(t.panel);
        for &color in t.editor[..7].iter().chain(&t.editor[12..]) {
            let fg = luminance(rgb(color));
            assert!((fg.max(bg) + 0.05) / (fg.min(bg) + 0.05) >= 4.5, "{name} {color:#x}");
        }
        let mut colors = std::collections::HashSet::new();
        for slot in [1, 2, 12, 13] {
            assert!(colors.insert(t.editor[slot]), "{name} JSON color collision");
        }
        assert!(t.add.g > t.add.r && t.remove.r > t.remove.g);
    }
}
