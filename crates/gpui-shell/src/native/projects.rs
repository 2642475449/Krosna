use super::{
    database::projects::{key, Icon},
    input::Input,
    shell::{bitmap, symbol, tip},
    Workbench,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{div, prelude::*, px, Context, Div, Entity, FontWeight, PathPromptOptions};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Switcher {
    open: Vec<PathBuf>,
    icons: HashMap<String, Icon>,
    logos: HashMap<String, String>,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Create,
    Clone,
    Icon,
}
pub(super) struct Form {
    action: Action,
    path: PathBuf,
    icon: Icon,
    pub input: Entity<Input>,
    pub busy: bool,
    error: Option<String>,
}
fn row() -> Div {
    div().flex().items_center().flex_none()
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn detect(root: &Path) -> Option<String> {
    for file in [
        "src-tauri/icons/64x64.png",
        "src-tauri/icons/128x128.png",
        "public/logo.png",
        "logo.png",
        "public/favicon.png",
    ] {
        let path = root.join(file);
        if path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 262144)
        {
            if let Ok(bytes) = std::fs::read(path) {
                if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                    return Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)));
                }
            }
        }
    }
    None
}
fn fallback(path: &Path) -> Icon {
    let hash = key(path).encode_utf16().fold(0x811c9dc5u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(0x01000193)
    });
    Icon {
        mode: "auto".into(),
        color: ((hash ^ (hash >> 16)) % 12) as usize,
        ..Default::default()
    }
}
impl Workbench {
    pub(super) fn refresh_recent(&mut self, cx: &mut Context<Self>) {
        let (paths, icons) = match self.database.project_history() {
            Ok(v) => v,
            Err(e) => {
                self.failure = Some(e);
                (vec![], HashMap::new())
            }
        };
        self.projects.icons = icons;
        let mut open = vec![self.project.root.clone()];
        for (path, terms) in &self.terminals {
            if terms.values().any(|term| term.read(cx).status.running()) {
                open.push(path.clone());
            }
        }
        let mut seen = HashSet::new();
        open.retain(|p| seen.insert(key(p)));
        self.recent = paths
            .into_iter()
            .filter(|p| p.is_absolute() && seen.insert(key(p)))
            .take(20)
            .collect();
        self.projects.open = open;
        let paths: Vec<_> = self
            .projects
            .open
            .iter()
            .chain(&self.recent)
            .cloned()
            .collect();
        let epoch = self.epoch;
        let fetch = cx.background_spawn(async move {
            paths
                .into_iter()
                .filter_map(|p| Some((key(&p), detect(&p)?)))
                .collect()
        });
        cx.spawn(async move |this, cx| {
            let logos = fetch.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch == epoch {
                    this.projects.logos = logos;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn icon_pref(&self, path: &Path) -> Icon {
        self.projects
            .icons
            .get(&key(path))
            .cloned()
            .unwrap_or_else(|| fallback(path))
    }
    pub(super) fn project_icon(&self, path: &Path, side: f32) -> Div {
        let icon = self.icon_pref(path);
        let t = self.theme;
        let base = row()
            .size(px(side))
            .justify_center()
            .rounded_md()
            .overflow_hidden()
            .text_color(t.text);
        let image = match icon.mode.as_str() {
            "auto" | "" => self.projects.logos.get(&key(path)),
            "image" => icon
                .image
                .as_ref()
                .filter(|v| v.starts_with("data:image/png;base64,")),
            _ => None,
        };
        if let Some(source) = image {
            return base.child(bitmap(source.clone(), side));
        }
        if icon.mode == "emoji" && !icon.emoji.is_empty() {
            return base.text_size(px(side * 0.7)).child(icon.emoji);
        }
        let color = t.project_colors[icon.color % 12];
        let mut tint = color;
        tint.a = 0.32;
        base.border_1()
            .border_color(color)
            .bg(tint)
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .child(
                name(path)
                    .chars()
                    .take(2)
                    .collect::<String>()
                    .to_uppercase(),
            )
    }
    fn project_label(&self, group: &str, k: &str) -> String {
        self.labels[group][k]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
    fn launcher(&self, k: &str) -> String {
        self.project_label("projectLauncher", k)
    }
    pub(super) fn project_menu(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let mut menu = div().w_full().py(px(6.)).text_size(px(12.));
        for (index, (k, icon)) in [
            ("createProject", "create-folder"),
            ("openProjectTitle", "files"),
            ("cloneRepo", "git"),
        ]
        .into_iter()
        .enumerate()
        {
            menu = menu.child(
                row()
                    .id(k)
                    .mx(px(6.))
                    .px(px(10.))
                    .h(px(32.))
                    .gap(px(10.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.hover))
                    .text_color(t.muted)
                    .child(symbol(icon, 15.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.launcher(k)),
                    )
                    .child(symbol("right", 10.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chrome.menu = None;
                        match index {
                            1 => this.pick(cx),
                            _ => this.start_form(
                                if index == 0 {
                                    Action::Create
                                } else {
                                    Action::Clone
                                },
                                this.project
                                    .root
                                    .parent()
                                    .unwrap_or(&this.project.root)
                                    .to_owned(),
                                cx,
                            ),
                        }
                        cx.notify();
                    })),
            );
        }
        for (open, paths) in [(true, &self.projects.open), (false, &self.recent)] {
            menu = menu.child(
                div()
                    .mt(px(6.))
                    .border_t_1()
                    .border_color(t.card_border)
                    .child(
                        row()
                            .h(px(31.))
                            .px(px(16.))
                            .text_color(t.muted)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(11.))
                            .child(if open {
                                self.t("project")
                            } else {
                                self.project_label("common", "recent")
                            }),
                    ),
            );
            if paths.is_empty() {
                menu = menu.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_color(t.muted)
                        .child(self.launcher("noRecentProjects")),
                );
            }
            for (i, path) in paths.iter().enumerate() {
                let selected = open && i == 0;
                let target = path.clone();
                let edit = path.clone();
                let hide = path.clone();
                let title = name(path);
                let id = if open {
                    i
                } else {
                    self.projects.open.len() + i
                };
                menu = menu.child(
                    row()
                        .id(("project-row", id))
                        .group("project-row")
                        .mx(px(6.))
                        .px(px(10.))
                        .h(px(44.))
                        .rounded_md()
                        .when(selected, |d| d.bg(t.active))
                        .hover(move |s| s.bg(t.hover))
                        .child(
                            row()
                                .id(("switch-path", id))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .gap(px(10.))
                                .cursor_pointer()
                                .child(self.project_icon(path, 28.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::MEDIUM)
                                                .line_height(px(16.))
                                                .child(title.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .line_height(px(14.))
                                                .text_size(px(10.))
                                                .text_color(t.muted)
                                                .child(path.display().to_string()),
                                        ),
                                )
                                .tooltip(tip(path.display().to_string(), t))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.chrome.menu = None;
                                    if !selected {
                                        this.switch(target.clone(), cx);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            row()
                                .id(("edit-project", id))
                                .size(px(24.))
                                .rounded_md()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(t.muted)
                                .hover(move |s| s.bg(t.panel).text_color(t.accent))
                                .child(symbol("edit-icon", 14.))
                                .tooltip(tip(
                                    self.project_label("projectIcons", "edit")
                                        .replace("{{name}}", &title),
                                    t,
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start_form(Action::Icon, edit.clone(), cx)
                                })),
                        )
                        .when(!open, |d| {
                            d.child(
                                row()
                                    .id(("hide-recent", id))
                                    .ml(px(5.))
                                    .size(px(24.))
                                    .justify_center()
                                    .cursor_pointer()
                                    .invisible()
                                    .group_hover("project-row", |s| s.visible())
                                    .text_color(t.muted)
                                    .hover(move |s| s.text_color(t.remove))
                                    .child(symbol("trash", 14.))
                                    .tooltip(tip(self.launcher("removeRecentProject"), t))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        match this.database.hide_recent(&hide, true) {
                                            Ok(()) => this.recent.retain(|path| path != &hide),
                                            Err(e) => this.failure = Some(e),
                                        }
                                        cx.notify();
                                    })),
                            )
                        })
                        .when(selected, |d| {
                            d.child(
                                row()
                                    .w(px(28.))
                                    .justify_center()
                                    .text_color(t.accent)
                                    .child(symbol("check", 14.)),
                            )
                        }),
                );
            }
        }
        menu
    }

    fn start_form(&mut self, action: Action, path: PathBuf, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        let icon = self.icon_pref(&path);
        let initial = if action == Action::Icon {
            icon.emoji.as_str()
        } else {
            ""
        };
        let input = cx.new(|cx| Input::new(self.theme, initial, cx));
        self.chrome.project_form = Some(Form {
            action,
            path,
            icon,
            input,
            busy: false,
            error: None,
        });
        cx.notify();
    }
    fn browse_parent(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.launcher("cloneLocation").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = picker.await {
                let _ = this.update(cx, |this, cx| {
                    if let (Some(path), Some(form)) = (paths.pop(), &mut this.chrome.project_form) {
                        form.path = path;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    pub(super) fn submit_project(&mut self, cx: &mut Context<Self>) {
        let Some(mut f) = self.chrome.project_form.take() else {
            return;
        };
        let value = f.input.read(cx).text().trim().to_owned();
        if f.action == Action::Icon {
            if !value.is_empty() {
                f.icon.mode = "emoji".into();
                f.icon.emoji = value.chars().take(12).collect();
            }
            if let Err(e) = self.database.save_icon(&f.path, &f.icon) {
                f.error = Some(e);
                self.chrome.project_form = Some(f);
            } else {
                self.projects.icons.insert(key(&f.path), f.icon);
                self.popup(
                    super::shell::Popup::Projects,
                    108.,
                    super::layout::TITLE,
                    cx,
                );
            }
            cx.notify();
            return;
        }
        let clone = f.action == Action::Clone;
        let dest = destination(&f.path, &value, clone);
        let Some(path) = dest else {
            f.error = Some(self.launcher(if clone {
                "cloneFailed"
            } else {
                "directoryNamePlaceholder"
            }));
            self.chrome.project_form = Some(f);
            cx.notify();
            return;
        };
        f.busy = true;
        f.error = None;
        self.chrome.project_form = Some(f);
        cx.notify();
        let task = cx.background_spawn(async move {
            prepare_project(&path, clone.then_some(value.as_str()))?;
            Ok::<_, String>(path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(path) => {
                        this.chrome.project_form = None;
                        this.switch(path, cx);
                    }
                    Err(e) => {
                        let msg = if e.is_empty() {
                            this.launcher("cloneFailed")
                        } else {
                            e
                        };
                        if let Some(f) = &mut this.chrome.project_form {
                            f.busy = false;
                            f.error = Some(msg);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn project_modal(
        &self,
        f: &Form,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let editing = f.action == Action::Icon;
        let (title, label, submit) = match f.action {
            Action::Create => (
                self.launcher("createProject"),
                self.launcher("directoryName"),
                self.launcher("createAndOpen"),
            ),
            Action::Clone => (
                self.launcher("cloneTitle"),
                self.launcher("repositoryUrl"),
                self.launcher(if f.busy { "cloning" } else { "cloneAction" }),
            ),
            Action::Icon => (
                self.project_label("projectIcons", "title"),
                self.project_label("projectIcons", "emojiLabel"),
                self.project_label("common", "save"),
            ),
        };
        let width = (w - 24.).clamp(120., 448.);
        let mut mask = gpui::black();
        mask.a = 0.32;
        let button = |key: &'static str, text: String| {
            row()
                .id(key)
                .px_3()
                .h(px(30.))
                .rounded_md()
                .border_1()
                .border_color(t.card_border)
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
                .child(text)
        };
        let mut modal = div()
            .id("project-form")
            .absolute()
            .left(px((w - width) / 2.))
            .top(px(((h - 320.) / 2.).max(8.)))
            .w(px(width))
            .max_h(px((h - 16.).max(80.)))
            .overflow_y_scroll()
            .bg(t.panel)
            .rounded_lg()
            .shadow_lg()
            .p_5()
            .occlude()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(div().mt_3().mb_1().text_color(t.muted).child(label))
            .child(
                div()
                    .border_1()
                    .border_color(t.card_border)
                    .rounded_md()
                    .child(f.input.clone()),
            );
        if editing {
            let mut colors = row().gap_1().mt_2();
            for (i, c) in t.project_colors.into_iter().enumerate() {
                colors = colors.child(
                    div()
                        .id(("color", i))
                        .rounded_full()
                        .size(px(22.))
                        .bg(c)
                        .cursor_pointer()
                        .when(f.icon.color == i, |d| d.border_2().border_color(t.text))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(f) = &mut this.chrome.project_form {
                                f.icon = Icon {
                                    mode: "initials".into(),
                                    color: i,
                                    ..Default::default()
                                };
                                f.input.update(cx, |input, cx| input.set("", cx));
                                cx.notify();
                            }
                        })),
                );
            }
            modal = modal
                .child(
                    div()
                        .mt_3()
                        .text_color(t.muted)
                        .child(self.project_label("projectIcons", "fallbackColor")),
                )
                .child(colors);
        } else {
            modal = modal
                .child(
                    div()
                        .mt_3()
                        .text_color(t.muted)
                        .child(self.launcher("cloneLocation")),
                )
                .child(
                    row()
                        .mt_1()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(f.path.display().to_string()),
                        )
                        .when(!f.busy, |d| {
                            d.child(
                                button("browse-parent", self.launcher("browse"))
                                    .on_click(cx.listener(|this, _, _, cx| this.browse_parent(cx))),
                            )
                        }),
                );
        }
        if let Some(e) = &f.error {
            modal = modal.child(div().mt_2().text_color(t.remove).child(e.clone()));
        }
        let mut actions = row().mt_4().gap_2().justify_end();
        if !f.busy {
            if editing {
                actions = actions.child(
                    button("reset-icon", self.project_label("projectIcons", "reset")).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(f) = &mut this.chrome.project_form {
                                f.icon = fallback(&f.path);
                                f.input.update(cx, |input, cx| input.set("", cx));
                                cx.notify();
                            }
                        }),
                    ),
                );
            }
            actions = actions.child(
                button("cancel-form", self.project_label("common", "cancel")).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.chrome.project_form = None;
                        cx.notify();
                    }),
                ),
            );
        }
        actions = actions.child(
            button("submit-form", submit)
                .bg(t.accent)
                .text_color(t.on_primary)
                .hover(move |s| s.bg(t.accent))
                .when(!f.busy, |d| {
                    d.on_click(cx.listener(|this, _, _, cx| this.submit_project(cx)))
                }),
        );
        root.child(div().absolute().inset_0().occlude().bg(mask))
            .child(modal.child(actions))
    }
}
fn destination(parent: &Path, value: &str, clone: bool) -> Option<PathBuf> {
    let folder = if clone {
        if !(value.starts_with("https://")
            || value.starts_with("ssh://")
            || value.starts_with("git@")
            || Path::new(value).is_absolute())
        {
            return None;
        }
        value
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\', ':'])
            .next()?
            .trim_end_matches(".git")
    } else {
        value
    };
    if folder.is_empty()
        || folder.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || folder.ends_with(['.', ' '])
        || folder.chars().any(char::is_control)
    {
        return None;
    }
    Some(parent.join(folder))
}
fn clone_project(source: &str, path: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).to_string());
    }
    let status = cmd
        .args(["clone", "--", source])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0")
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(String::new())
    }
}
#[test]
fn project_paths() {
    let base = Path::new("base");
    for bad in [".", "..", "x/y", "a\\b", "C:tmp", ""] {
        assert!(destination(base, bad, false).is_none());
    }
    assert_eq!(
        destination(base, "https://example.com/org/repo.git", true),
        Some(base.join("repo"))
    );
    assert_eq!(key(Path::new("A\\B")), key(Path::new("a/b")));
    assert!(destination(base, "--upload-pack=x", true).is_none());
}

fn prepare_project(path: &Path, source: Option<&str>) -> Result<(), String> {
    if let Some(source) = source {
        clone_project(source, path)
    } else {
        std::fs::create_dir(path).map_err(|e| e.to_string())
    }
}

#[test]
fn create_and_clone_preserve_existing_folders() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("local repo");
    prepare_project(&root, None).expect("create");
    assert!(prepare_project(&root, None).is_err());
    let repo = git2::Repository::init(&root).expect("init");
    drop(repo);
    let dest = temp.path().join("copy");
    let source = root.to_str().expect("local");
    prepare_project(&dest, Some(source)).expect("clone");
    assert!(git2::Repository::open(&dest).is_ok());
    assert!(prepare_project(&dest, Some(source)).is_err());
}
