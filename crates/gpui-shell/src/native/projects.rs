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
    cache: SharedIcons,
    inspection: crate::recent::Inspection,
    generation: u64,
    selected: usize,
    scroll: [gpui::ScrollHandle; 2],
}
#[derive(Default)]
struct Images {
    loaded: bool,
    icons: HashMap<String, Icon>,
    logos: HashMap<String, String>,
    generation: u64,
}
#[derive(Default, Clone)]
struct SharedIcons(std::rc::Rc<std::cell::RefCell<Images>>);
impl gpui::Global for SharedIcons {}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    RenameSession(usize),
    Entry(&'static str),
    Create,
    Clone,
    Icon,
}
#[derive(Clone)]
pub(super) struct Form {
    action: Action,
    path: PathBuf,
    icon: Icon,
    pub input: Entity<Input>,
    dir_input: Option<Entity<Input>>,
    branch_input: Option<Entity<Input>>,
    shallow: bool,
    show_options: bool,
    pub busy: bool,
    error: Option<String>,
    validation_error: bool,
    invalid_input: usize,
    invalid_dir: usize,
}
impl Form {
    pub(super) fn any_focused(&self, w: &gpui::Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(&self.input, cx).is_focused(w)
            || self
                .dir_input
                .as_ref()
                .is_some_and(|i| gpui::Focusable::focus_handle(i, cx).is_focused(w))
            || self
                .branch_input
                .as_ref()
                .is_some_and(|i| gpui::Focusable::focus_handle(i, cx).is_focused(w))
    }
    pub(super) fn composing(&self, cx: &gpui::App) -> bool {
        self.input.read(cx).composing()
            || self
                .dir_input
                .as_ref()
                .is_some_and(|i| i.read(cx).composing())
            || self
                .branch_input
                .as_ref()
                .is_some_and(|i| i.read(cx).composing())
    }
}
use super::ui::{
    self, button as ui_button, button_state, modal_backdrop, modal_footer, modal_header,
    modal_shell, row, tokens, ButtonVariant, ControlSize,
};
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn detect(root: &Path) -> Option<String> {
    for file in [
        "crates/gpui-shell/assets/icons/64x64.png",
        "crates/gpui-shell/assets/logo.png",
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
        self.projects.cache = cx.default_global::<SharedIcons>().clone();
        let load_icons = !self.projects.cache.0.borrow().loaded;
        let paths = match self.database.project_history(load_icons) {
            Ok((paths, icons)) => {
                if load_icons {
                    let mut cache = self.projects.cache.0.borrow_mut();
                    cache.icons = icons;
                    cache.loaded = true;
                }
                paths
            }
            Err(e) => {
                self.failure = Some(e);
                vec![]
            }
        };
        let batch = {
            let mut cache = self.projects.cache.0.borrow_mut();
            cache.generation += 1;
            cache.generation
        };
        self.projects.generation = batch;
        let mut open = vec![self.project.root.clone()];
        for peer in self.other_workbenches(cx) {
            let other = peer.read(cx);
            open.push(other.project.root.clone());
            open.extend(
                other
                    .terminals
                    .iter()
                    .filter(|(_, terms)| terms.values().any(|term| term.read(cx).status.running()))
                    .map(|(path, _)| path.clone()),
            );
        }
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
            let report = crate::recent::Inspection::inspect(&paths);
            let mut paths = paths;
            report.filter(&mut paths);
            let logos = paths
                .into_iter()
                .filter(|p| !report.unavailable.contains(&key(p)))
                .filter_map(|p| Some((key(&p), detect(&p)?)))
                .collect();
            (report, logos)
        });
        cx.spawn(async move |this, cx| {
            let (report, logos) = fetch.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch == epoch && this.projects.generation == batch {
                    // 后台移除失效路径时，选择跟随项目，避免回车打开另一项。
                    let selected = this.projects.selected.checked_sub(this.projects.open.len())
                        .and_then(|i| this.recent.get(i)).cloned();
                    report.filter(&mut this.recent);
                    if let Some(path) = selected {
                        this.projects.selected = this.recent.iter().position(|p| *p == path)
                            .map_or(0, |i| this.projects.open.len() + i);
                    }
                    this.projects.inspection = report;
                    this.clamp_project_selection();
                    let mut cache = this.projects.cache.0.borrow_mut();
                    let updated = cache.generation == batch;
                    if updated {
                        cache.logos = logos;
                    }
                    drop(cache);
                    if updated {
                        this.share(cx, |_, _| {});
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn clamp_project_selection(&mut self) {
        let len = self.projects.open.len() + self.recent.len();
        self.projects.selected = self.projects.selected.min(len.saturating_sub(1));
    }
    pub(super) fn remove_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        match self.database.hide_recent(path, true) {
            Ok(()) => {
                self.forget_recent(path);
                self.share(cx, |peer, _| peer.forget_recent(path));
            }
            Err(e) => self.failure = Some(e),
        }
        cx.notify();
    }
    fn forget_recent(&mut self, path: &Path) {
        let hidden = key(path);
        self.recent.retain(|p| key(p) != hidden);
        self.clamp_project_selection();
    }
    pub(super) fn store_project_icon(
        &self,
        path: &Path,
        icon: &Icon,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.database.save_icon(path, icon)?;
        self.projects
            .cache
            .0
            .borrow_mut()
            .icons
            .insert(key(path), icon.clone());
        self.share(cx, |_, _| {});
        cx.notify();
        Ok(())
    }
    pub(super) fn icon_pref(&self, path: &Path) -> Icon {
        self.projects
            .cache
            .0
            .borrow()
            .icons
            .get(&key(path))
            .cloned()
            .unwrap_or_else(|| fallback(path))
    }
    pub(super) fn project_icon(&self, path: &Path, side: f32) -> Div {
        let icon = self.icon_pref(path);
        let t = self.theme;
        let radius = if side <= 24. { 5. } else { 7. };
        let base = row()
            .size(px(side))
            .justify_center()
            .rounded(px(radius))
            .overflow_hidden()
            .text_color(t.text);
        let cache = self.projects.cache.0.borrow();
        let image = match icon.mode.as_str() {
            "auto" | "" => cache.logos.get(&key(path)),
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
        let tint = gpui::Rgba { a: 0.42, ..color };
        let border = gpui::Rgba { a: 0.68, ..color };
        base.border_1()
            .border_color(border)
            .bg(tint)
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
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
    pub(super) fn reset_project_selection(&mut self) {
        self.projects.selected = 0;
        self.projects.scroll = Default::default();
    }

    pub(super) fn project_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let total = self.projects.open.len() + self.recent.len();
        match key {
            "escape" => {
                self.chrome.menu = None;
                self.projects.selected = 0;
            }
            "up" | "down" | "home" | "end" if total > 0 => {
                let index = match key {
                    "home" => 0,
                    "end" => total - 1,
                    "up" => (self.projects.selected + total - 1) % total,
                    _ => (self.projects.selected + 1) % total,
                };
                self.projects.selected = index;
                let open = self.projects.open.len();
                if index < open {
                    self.projects.scroll[0].scroll_to_item(index);
                } else {
                    self.projects.scroll[1].scroll_to_item(index - open);
                }
            }
            "enter" if total > 0 => {
                let target = self
                    .projects
                    .open
                    .iter()
                    .chain(&self.recent)
                    .nth(self.projects.selected)
                    .cloned();
                self.chrome.menu = None;
                self.projects.selected = 0;
                if let Some(path) = target.filter(|p| p != &self.project.root) {
                    self.open_project(path, cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    pub(super) fn project_menu(&self, viewport_h: f32, max_h: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let action_hover = gpui::Rgba { a: 0.10, ..t.text };
        let danger_tint = gpui::Rgba {
            a: 0.12,
            ..t.danger
        };
        let current_hover = ui::mix_color(t.active, t.accent, 0.10);
        let mut quick = ui::col().w_full().p(px(6.));
        for (index, (k, icon)) in [
            ("createProject", "create-folder"),
            ("openProjectTitle", "files"),
            ("cloneRepo", "git"),
        ]
        .into_iter()
        .enumerate()
        {
            quick = quick.child(
                ui::menu_item(t, k)
                    .h(px(32.))
                    .px(px(10.))
                    .gap(px(10.))
                    .rounded(px(tokens::RADIUS_CONTROL))
                    .text_color(t.muted)
                    .child(symbol(icon, 15.))
                    .child(
                        div()
                            .flex_1()
                            .text_color(t.text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(self.launcher(k)),
                    )
                    .child(div().text_color(t.tertiary).child(symbol("right", 10.)))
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
        let open_max_h = 220f32.min(viewport_h * 0.32).max(46.);
        let top_h = 108.;
        let section_chrome_h = 39.;
        let open_content_h = if self.projects.open.is_empty() {
            0.
        } else {
            let rows = self.projects.open.len() as f32;
            section_chrome_h + (rows * 46. + (rows - 1.).max(0.) * 2.).min(open_max_h)
        };
        let recent_max_h = 308f32
            .min(viewport_h * 0.48)
            .min((max_h - top_h - open_content_h - section_chrome_h).max(46.));
        let mut menu = ui::col()
            .w_full()
            .text_size(px(tokens::TEXT_BODY))
            .child(quick);
        for (open, paths) in [(true, &self.projects.open), (false, &self.recent)] {
            if open && paths.is_empty() {
                continue;
            }
            let mut section = ui::col()
                .w_full()
                .p(px(6.))
                .border_t_1()
                .border_color(t.card_border)
                .child(
                    row()
                        .justify_between()
                        .px(px(10.))
                        .pt(px(4.))
                        .pb(px(5.))
                        .text_color(t.muted)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(tokens::TEXT_LABEL))
                        .child(if open {
                            self.t("projectSwitcherCurrentProject")
                        } else {
                            self.project_label("common", "recent")
                        })
                        .when(!paths.is_empty(), |d| {
                            d.child(ui::mono(t, paths.len().to_string()).text_color(t.tertiary))
                        }),
                );
            if paths.is_empty() {
                section = section.child(
                    div()
                        .px(px(10.))
                        .py(px(12.))
                        .text_size(px(tokens::TEXT_LABEL))
                        .text_color(t.tertiary)
                        .child(self.launcher("noRecentProjects")),
                );
                menu = menu.child(section);
                continue;
            }
            let mut list = ui::col()
                .id(if open {
                    "project-open-list"
                } else {
                    "project-recent-list"
                })
                .w_full()
                .gap(px(2.))
                .overflow_y_scroll()
                .track_scroll(&self.projects.scroll[usize::from(!open)])
                .max_h(px(if open { open_max_h } else { recent_max_h }));
            for (i, path) in paths.iter().enumerate() {
                let current = open && i == 0;
                let id = if open {
                    i
                } else {
                    self.projects.open.len() + i
                };
                let highlighted = self.projects.selected == id;
                let target = path.clone();
                let edit = path.clone();
                let hide = path.clone();
                let title = if !open && self.projects.inspection.unavailable.contains(&key(path)) {
                    format!("{} · {}", name(path), self.t("projectUnavailable"))
                } else {
                    name(path)
                };
                let hover_bg = if current { current_hover } else { t.hover };
                list = list.child(
                    row()
                        .id(("project-row", id))
                        .relative()
                        .group("project-row")
                        .w_full()
                        .h(px(46.))
                        .rounded(px(tokens::RADIUS_CONTROL))
                        .flex_none()
                        .when(highlighted, |d| d.bg(t.active))
                        .hover(move |s| s.bg(hover_bg))
                        .child(
                            row()
                                .id(("switch-path", id))
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .px(px(10.))
                                .gap(px(10.))
                                .rounded(px(tokens::RADIUS_CONTROL))
                                .when(!current, |d| d.cursor_pointer())
                                .child(self.project_icon(path, 28.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            row()
                                                .gap(px(6.))
                                                .min_w_0()
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(tokens::TEXT_BODY))
                                                        .font_weight(if current {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .line_height(px(18.))
                                                        .child(title.clone()),
                                                )
                                                .when(current, |d| {
                                                    d.child(
                                                        div()
                                                            .flex_none()
                                                            .text_color(t.accent)
                                                            .child(symbol("check", 12.)),
                                                    )
                                                }),
                                        )
                                        .child(
                                            ui::mono(t, path.display().to_string())
                                                .truncate()
                                                .line_height(px(16.))
                                                .text_color(if current {
                                                    t.muted
                                                } else {
                                                    t.tertiary
                                                }),
                                        ),
                                )
                                .tooltip(tip(path.display().to_string(), t))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.chrome.menu = None;
                                    this.projects.selected = 0;
                                    if !current {
                                        this.open_project(target.clone(), cx);
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            row()
                                .absolute()
                                .right_0()
                                .top_0()
                                .bottom_0()
                                .pr(px(6.))
                                .pl(px(12.))
                                .gap(px(2.))
                                .rounded_r(px(tokens::RADIUS_CONTROL))
                                .bg(hover_bg)
                                .invisible()
                                .group_hover("project-row", |s| s.visible())
                                .when(
                                    open && !current && self.background_owner(path, cx).is_some(),
                                    |d| {
                                        let path = path.clone();
                                        d.child(
                                            ui::icon_button(
                                                t,
                                                ("detach-project", id),
                                                ControlSize::IconSm,
                                                symbol("external", 13.),
                                            )
                                            .tooltip(tip(self.t("detachProject"), t))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.detach_project(path.clone(), cx);
                                                }),
                                            ),
                                        )
                                    },
                                )
                                .child(
                                    ui::icon_button_with_hover(
                                        ("edit-project", id),
                                        ControlSize::IconSm,
                                        symbol("edit-icon", 13.),
                                        action_hover,
                                        t.text,
                                    )
                                    .text_color(t.muted)
                                    .tooltip(tip(
                                        self.project_label("projectIcons", "edit")
                                            .replace("{{name}}", &title),
                                        t,
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.start_form(Action::Icon, edit.clone(), cx)
                                        },
                                    )),
                                )
                                .when(!open, |d| {
                                    d.child(
                                        ui::icon_button_with_hover(
                                            ("hide-recent", id),
                                            ControlSize::IconSm,
                                            symbol("trash", 13.),
                                            danger_tint,
                                            t.danger,
                                        )
                                        .text_color(t.muted)
                                        .tooltip(tip(self.launcher("removeRecentProject"), t))
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.remove_recent(&hide, cx);
                                            }),
                                        ),
                                    )
                                }),
                        ),
                );
            }
            menu = menu.child(section.child(list));
        }
        menu
    }

    pub(super) fn entry_form(&mut self, key: &'static str, path: PathBuf, cx: &mut Context<Self>) {
        self.start_form(Action::Entry(key), path, cx)
    }
    pub(super) fn rename_session(&mut self, id: usize, cx: &mut Context<Self>) {
        self.start_form(Action::RenameSession(id), self.project.root.clone(), cx)
    }
    fn start_form(&mut self, action: Action, path: PathBuf, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        let icon = self.icon_pref(&path);
        let title;
        let initial = if let Action::RenameSession(id) = action {
            let Some(s) = self.project.model.session(id) else {
                return;
            };
            title = s.label();
            title.as_str()
        } else if action == Action::Entry("rename") {
            path.file_name()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
        } else if action == Action::Icon {
            icon.emoji.as_str()
        } else {
            ""
        };
        let placeholder = match action {
            Action::Create => self.launcher("directoryNamePlaceholder"),
            Action::Clone => "https://github.com/user/repository.git".to_owned(),
            _ => String::new(),
        };
        let input = cx.new(|cx| {
            let mut v = Input::new(self.theme, initial, cx);
            v.placeholder = placeholder;
            v
        });
        let (dir_input, branch_input) = if action == Action::Clone {
            let dir_ph = self.launcher("directoryNamePlaceholder");
            let branch_ph = self.launcher("branchPlaceholder");
            (
                Some(cx.new(|cx| {
                    let mut v = Input::new(self.theme, "", cx);
                    v.placeholder = dir_ph;
                    v
                })),
                Some(cx.new(|cx| {
                    let mut v = Input::new(self.theme, "", cx);
                    v.placeholder = branch_ph;
                    v
                })),
            )
        } else {
            (None, None)
        };
        for field in std::iter::once(&input)
            .chain(dir_input.iter())
            .chain(branch_input.iter())
        {
            let mut revision = field.read(cx).revision();
            cx.observe(field, move |this, field, cx| {
                let current = field.read(cx).revision();
                if revision == current {
                    return;
                }
                revision = current;
                if let Some(form) = &mut this.chrome.project_form {
                    if form.validation_error
                        && (form.input == field
                            || form.dir_input.as_ref() == Some(&field)
                            || form.branch_input.as_ref() == Some(&field))
                    {
                        form.error = None;
                        form.validation_error = false;
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        self.chrome.project_form = Some(Form {
            action,
            path,
            icon,
            input,
            dir_input,
            branch_input,
            shallow: false,
            show_options: false,
            busy: false,
            error: None,
            validation_error: false,
            invalid_input: 0,
            invalid_dir: 0,
        });
        cx.notify();
    }
    fn browse_parent(&mut self, cx: &mut Context<Self>) {
        let prompt_key = if self
            .chrome
            .project_form
            .as_ref()
            .is_some_and(|f| f.action == Action::Create)
        {
            "createChooseLocation"
        } else {
            "cloneChooseLocation"
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.launcher(prompt_key).into()),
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
        if let Action::RenameSession(id) = f.action {
            if value.is_empty() {
                f.invalid_input += 1;
                self.chrome.project_form = Some(f);
                cx.notify();
                return;
            }
            if f.path == self.project.root {
                if let Some(s) = self.project.model.sessions.iter_mut().find(|s| s.id == id) {
                    s.title = value;
                    s.titles.manual = true;
                    self.changed(cx);
                }
            }
            cx.notify();
            return;
        }
        if let Action::Entry(key) = f.action {
            self.mutate_entry(key, f.path, value, cx);
            return;
        }
        if f.action == Action::Icon {
            if !value.is_empty() {
                f.icon.mode = "emoji".into();
                f.icon.emoji = value.chars().take(12).collect();
            }
            if let Err(e) = self.store_project_icon(&f.path, &f.icon, cx) {
                f.error = Some(e);
                self.chrome.project_form = Some(f);
            } else {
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
        let custom_dir = f
            .dir_input
            .as_ref()
            .map(|i| i.read(cx).text().trim().to_owned())
            .filter(|s| !s.is_empty());
        let branch = f
            .branch_input
            .as_ref()
            .map(|i| i.read(cx).text().trim().to_owned())
            .filter(|s| !s.is_empty());
        let shallow = f.shallow;
        let dest = if clone {
            if let Some(dir) = &custom_dir {
                destination(&f.path, &value, true).and_then(|_| destination(&f.path, dir, false))
            } else {
                destination(&f.path, &value, true)
            }
        } else {
            destination(&f.path, &value, false)
        };
        let Some(path) = dest else {
            f.validation_error = true;
            if clone && custom_dir.is_some() && destination(&f.path, &value, true).is_some() {
                f.invalid_dir += 1;
            } else {
                f.invalid_input += 1;
            }
            f.error = Some(self.launcher(if clone {
                "cloneFailed"
            } else {
                "directoryNamePlaceholder"
            }));
            self.chrome.project_form = Some(f);
            cx.notify();
            return;
        };
        let input = f.input.clone();
        let epoch = self.epoch;
        f.busy = true;
        f.validation_error = false;
        f.error = None;
        self.chrome.project_form = Some(f);
        cx.notify();
        let task = cx.background_spawn(async move {
            prepare_project_with_opts(
                &path,
                clone.then_some(value.as_str()),
                branch.as_deref(),
                shallow,
            )?;
            Ok::<_, String>(path)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || !this.chrome.project_form.as_ref().is_some_and(|f| f.input == input) {
                    return;
                }
                match result {
                    Ok(path) => {
                        this.chrome.project_form = None;
                        this.open_project(path, cx);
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
            Action::RenameSession(_) => (
                self.t("renameSession"),
                self.t("sessions"),
                self.project_label("common", "save"),
            ),
            Action::Entry(key) => (
                self.t(key),
                f.path.display().to_string(),
                self.project_label("common", "confirm"),
            ),
            Action::Icon => (
                self.project_label("projectIcons", "title"),
                self.project_label("projectIcons", "emojiLabel"),
                self.project_label("common", "save"),
            ),
        };
        let width = match f.action {
            Action::Clone => (w - 24.).clamp(120., 560.),
            Action::Create => (w - 24.).clamp(120., 520.),
            _ => (w - 24.).clamp(120., 448.),
        };
        let input_text = f.input.read(cx).text();
        let can_submit = match f.action {
            Action::Create | Action::Clone | Action::RenameSession(_) => {
                !input_text.trim().is_empty()
            }
            _ => true,
        };
        let field_label = |text| crate::ui::field_label(t, text, crate::ui::FieldSize::Label);
        let header = modal_header(t)
            .px_5()
            .py_3()
            .justify_between()
            .child(
                ui::col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(ui::heading(title))
                    .when(f.action == Action::Clone, |d| {
                        d.child(
                            div()
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary)
                                .child(self.launcher("cloneSubtitle")),
                        )
                    }),
            )
            .when(!f.busy, |d| {
                d.child(
                    ui::icon_button(
                        t,
                        "close-project-form",
                        ControlSize::IconSm,
                        symbol("close", 13.),
                    )
                    .text_color(t.muted)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chrome.project_form = None;
                        cx.notify();
                    })),
                )
            });
        let mut body = ui::col()
            .id("project-form-body")
            .flex_1()
            .overflow_y_scroll()
            .p_5()
            .gap_4();
        let location_field = |this: &Self| {
            ui::col()
                .gap(px(6.))
                .child(field_label(this.launcher("cloneLocation")))
                .child(
                    row()
                        .gap_2()
                        .child(
                            ui::mono(t, f.path.display().to_string())
                                .flex_1()
                                .truncate()
                                .px_3()
                                .py(px(8.))
                                .rounded(px(tokens::RADIUS_CONTROL))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.app)
                                .text_color(t.text),
                        )
                        .when(!f.busy, |d| {
                            d.child(
                                ui_button(
                                    t,
                                    "browse-parent",
                                    ButtonVariant::Secondary,
                                    ControlSize::Regular,
                                    this.launcher("browse"),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.browse_parent(cx))),
                            )
                        }),
                )
        };
        if f.action == Action::Create {
            body = body.child(location_field(self)).child(
                ui::col()
                    .gap(px(6.))
                    .child(field_label(label))
                    .child(ui::motion::shake(
                        "project-name",
                        f.invalid_input,
                        f.input.clone(),
                    )),
            );
        } else {
            body = body.child(
                ui::col()
                    .gap(px(6.))
                    .child(field_label(label))
                    .child(ui::motion::shake(
                        "project-name",
                        f.invalid_input,
                        f.input.clone(),
                    )),
            );
        }
        if f.action == Action::Clone {
            body = body.child(location_field(self));
            if let Some(dir_input) = &f.dir_input {
                let preview = {
                    let custom = dir_input.read(cx).text();
                    let trimmed = custom.trim();
                    if !trimmed.is_empty() {
                        destination(&f.path, trimmed, false)
                    } else {
                        destination(&f.path, input_text.trim(), true)
                    }
                };
                body = body.child(
                    ui::col()
                        .gap(px(6.))
                        .child(field_label(self.launcher("directoryName")))
                        .child(ui::motion::shake(
                            "project-dir",
                            f.invalid_dir,
                            dir_input.clone(),
                        ))
                        .when_some(preview, |d, dest| {
                            d.child(
                                ui::mono(
                                    t,
                                    self.launcher("cloneDestination")
                                        .replace("{{path}}", &dest.display().to_string()),
                                )
                                .truncate()
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.tertiary),
                            )
                        }),
                );
            }
            let show_opts = f.show_options;
            let mut opts_section = ui::col().gap_2().child(
                row()
                    .id("toggle-clone-options")
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(px(tokens::TEXT_LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .hover(move |s| s.text_color(t.text))
                    .child(symbol(if show_opts { "down" } else { "right" }, 11.))
                    .child(self.launcher("cloneOptions"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = &mut this.chrome.project_form {
                            f.show_options = !f.show_options;
                        }
                        cx.notify();
                    })),
            );
            if show_opts {
                let mut inner = ui::col()
                    .gap_3()
                    .p_3()
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .bg(t.app)
                    .border_1()
                    .border_color(t.card_border);
                if let Some(branch_input) = &f.branch_input {
                    inner = inner.child(
                        ui::col()
                            .gap(px(6.))
                            .child(field_label(self.launcher("branchOptional")))
                            .child(branch_input.clone()),
                    );
                }
                inner = inner.child(ui::setting_row(
                    t,
                    self.launcher("shallowClone"),
                    self.launcher("shallowCloneHint"),
                    ui::toggle(t, "shallow-clone-toggle", f.shallow).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(f) = &mut this.chrome.project_form {
                                f.shallow = !f.shallow;
                            }
                            cx.notify();
                        },
                    )),
                ));
                opts_section = opts_section.child(inner);
            }
            body = body.child(opts_section);
        }
        if editing {
            let mut colors = row().gap_1().mt_1();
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
            body = body.child(
                ui::col()
                    .gap(px(6.))
                    .child(field_label(
                        self.project_label("projectIcons", "fallbackColor"),
                    ))
                    .child(colors),
            );
        }
        if f.busy && f.action == Action::Clone {
            let accent_bg = gpui::Rgba {
                a: 0.08,
                ..t.accent
            };
            let accent_border = gpui::Rgba {
                a: 0.35,
                ..t.accent
            };
            body = body.child(
                ui::col()
                    .gap(px(2.))
                    .px_3()
                    .py_2()
                    .rounded(px(tokens::RADIUS_OVERLAY))
                    .bg(accent_bg)
                    .border_1()
                    .border_color(accent_border)
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent)
                            .child(self.launcher("cloningRepository")),
                    )
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .text_color(t.muted)
                            .child(self.launcher("cloningHint")),
                    ),
            );
        }
        if let Some(e) = &f.error {
            body = body.child(ui::form_error(t, e.clone()));
        }
        let mut footer = modal_footer(t).justify_end();
        if !f.busy {
            if editing {
                footer = footer.child(
                    ui_button(
                        t,
                        "reset-icon",
                        ButtonVariant::Secondary,
                        ControlSize::Regular,
                        self.project_label("projectIcons", "reset"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(f) = &mut this.chrome.project_form {
                            f.icon = fallback(&f.path);
                            f.input.update(cx, |input, cx| input.set("", cx));
                            cx.notify();
                        }
                    })),
                );
            }
            footer = footer.child(
                ui_button(
                    t,
                    "cancel-form",
                    ButtonVariant::Secondary,
                    ControlSize::Regular,
                    self.project_label("common", "cancel"),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chrome.project_form = None;
                    cx.notify();
                })),
            );
        }
        let submit_disabled = f.busy || !can_submit;
        footer = footer.child(
            button_state(
                t,
                "submit-form",
                ButtonVariant::Primary,
                ControlSize::Regular,
                submit_disabled,
                submit,
            )
            .when(!submit_disabled, |d| {
                d.on_click(cx.listener(|this, _, _, cx| this.submit_project(cx)))
            }),
        );
        let modal = modal_shell(t, width)
            .id("project-form")
            .relative()
            .flex()
            .flex_col()
            .max_h(px((h - 32.).max(160.)))
            .child(header)
            .child(body)
            .child(footer);
        let dismissible = !f.busy && !editing;
        root.child(
            modal_backdrop()
                .flex()
                .items_center()
                .justify_center()
                .when(dismissible, |d| {
                    d.on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.chrome.project_form = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                })
                .child(ui::motion::dialog(modal)),
        )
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
fn clone_project(
    source: &str,
    path: &Path,
    branch: Option<&str>,
    shallow: bool,
) -> Result<(), String> {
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
    cmd.arg("clone");
    if shallow {
        cmd.args(["--depth", "1"]);
    }
    if let Some(b) = branch.filter(|s| !s.is_empty()) {
        cmd.args(["--branch", b]);
    }
    let output = cmd
        .args(["--", source])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(stderr)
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

fn prepare_project_with_opts(
    path: &Path,
    source: Option<&str>,
    branch: Option<&str>,
    shallow: bool,
) -> Result<(), String> {
    if let Some(source) = source {
        clone_project(source, path, branch, shallow)
    } else {
        std::fs::create_dir(path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
fn prepare_project(path: &Path, source: Option<&str>) -> Result<(), String> {
    prepare_project_with_opts(path, source, None, false)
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
