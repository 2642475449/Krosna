use crate::{
    diff::{changed_files, Diff},
    editor::Editor,
    terminal::Terminal,
};
use eframe::egui::{self, Context, Key, Modifiers, ViewportCommand};
use std::{
    path::PathBuf,
    thread::{self, JoinHandle},
    time::Duration,
};

fn tr(zh: bool, cn: &'static str, en: &'static str) -> &'static str {
    if zh {
        cn
    } else {
        en
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pane {
    Terminal,
    Editor,
    Diff,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Overlay {
    More,
    Files,
    CloseShell,
    Quit,
}
enum Loaded {
    Editor(Box<Editor>, Option<usize>),
    Diff(Diff),
    Files(Vec<PathBuf>),
}

pub struct Workbench {
    cwd: PathBuf,
    zh: bool,
    terms: Vec<Terminal>,
    selected: usize,
    editor: Option<Editor>,
    diff: Option<Diff>,
    files: Vec<PathBuf>,
    pending: Option<JoinHandle<Result<Loaded, String>>>,
    pane: Pane,
    show_diff: bool,
    overlay: Option<Overlay>,
    exiting: bool,
    notice: String,
    composing: bool,
    cancelled: bool,
    previous: Option<(Pane, usize)>,
}
impl Workbench {
    pub fn new(path: PathBuf) -> Self {
        let file = !path.is_dir();
        let cwd = if file {
            path.parent().unwrap_or(&path).to_owned()
        } else {
            path.clone()
        };
        // 只读取 Windows UI 语言，不修改系统设置。
        let zh =
            unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff == 4;
        let mut app = Self {
            cwd,
            zh,
            terms: vec![],
            selected: 0,
            editor: None,
            diff: None,
            files: vec![],
            pending: None,
            pane: Pane::Terminal,
            show_diff: false,
            overlay: None,
            exiting: false,
            notice: String::new(),
            composing: false,
            cancelled: false,
            previous: None,
        };
        app.spawn();
        if file {
            app.open(path);
        }
        app
    }

    fn spawn(&mut self) {
        match Terminal::new(&self.cwd) {
            Ok(t) => {
                self.selected = self.terms.len();
                self.terms.push(t);
                self.pane = Pane::Terminal;
            }
            Err(e) => self.notice = e,
        }
    }
    fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::dirty)
    }
    fn load(&mut self, f: impl FnOnce() -> Result<Loaded, String> + Send + 'static) {
        if self.pending.is_none() {
            self.notice.clear();
            self.pending = Some(thread::spawn(f));
        }
    }
    fn poll(&mut self, ctx: &Context) {
        if let Some(task) = self.pending.take() {
            if !task.is_finished() || self.overlay.is_some() {
                self.pending = Some(task);
                ctx.request_repaint_after(Duration::from_millis(30));
                return;
            }
            match task
                .join()
                .unwrap_or_else(|_| Err(tr(self.zh, "读取线程异常", "Reader failed").into()))
            {
                Ok(Loaded::Editor(mut e, line)) => {
                    // 读取期间仍可输入，提交新文档前必须再次检查。
                    if self.dirty() {
                        self.unsaved();
                        return;
                    }
                    if let Some(n) = line {
                        e.jump(n);
                    }
                    self.previous = None;
                    self.editor = Some(*e);
                    self.diff = None;
                    self.code();
                }
                Ok(Loaded::Diff(d)) => {
                    self.diff = Some(d);
                    self.show_diff = true;
                    self.pane = Pane::Diff;
                }
                Ok(Loaded::Files(files)) => {
                    self.files = files;
                    self.overlay = Some(Overlay::Files);
                }
                Err(e) => self.notice = e,
            }
        }
    }
    fn code(&mut self) {
        self.show_diff = false;
        self.pane = Pane::Editor;
    }
    fn unsaved(&mut self) {
        self.notice = tr(
            self.zh,
            "请先保存当前更改，再切换文件。",
            "Save your changes before switching files.",
        )
        .into();
    }
    fn open(&mut self, path: PathBuf) {
        if self.dirty() {
            self.unsaved();
            return;
        }
        self.load(move || Editor::open(&path).map(|e| Loaded::Editor(Box::new(e), None)));
    }
    fn browse(&mut self) {
        if self.dirty() {
            self.unsaved();
            return;
        }
        if let Some(p) = rfd::FileDialog::new().set_directory(&self.cwd).pick_file() {
            self.open(p);
        }
    }
    fn compare(&mut self) {
        if let Some(e) = &self.editor {
            let path = e.path().to_owned();
            self.load(move || Diff::open(&path).map(Loaded::Diff));
        } else {
            self.list_files();
        }
    }
    fn list_files(&mut self) {
        let cwd = self.cwd.clone();
        self.load(move || changed_files(&cwd).map(Loaded::Files));
    }
    fn save(&mut self) {
        if let Some(e) = &mut self.editor {
            self.notice = match e.save() {
                Ok(()) => {
                    self.diff = None;
                    self.code();
                    tr(self.zh, "已保存", "Saved").into()
                }
                Err(err) => {
                    self.code();
                    err
                }
            };
        }
    }
    fn shortcuts(&mut self, ctx: &Context) {
        if self.overlay.is_some() {
            return;
        }
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::F1) {
            self.overlay = Some(Overlay::More);
        } else if key(Modifiers::NONE, Key::F6) {
            self.pane = match self.pane {
                Pane::Terminal if self.show_diff => Pane::Diff,
                Pane::Terminal => Pane::Editor,
                _ => Pane::Terminal,
            };
        } else if key(Modifiers::CTRL | Modifiers::SHIFT, Key::T) {
            self.spawn();
        } else if key(Modifiers::CTRL, Key::O) {
            self.browse();
        } else if self.pane != Pane::Terminal && key(Modifiers::CTRL, Key::S) {
            self.save();
        }
    }
    fn header(&mut self, ctx: &Context, enabled: bool) {
        let zh = self.zh;
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            if !enabled {
                ui.disable();
            }
            ui.add_space(4.);
            ui.horizontal(|ui| {
                ui.strong("Krosna");
                ui.separator();
                if ui
                    .selectable_label(!self.show_diff, tr(zh, "编辑器", "Editor"))
                    .clicked()
                {
                    self.code();
                }
                if ui.selectable_label(self.show_diff, "Git Diff").clicked() {
                    self.compare();
                }
                if ui.button(tr(zh, "打开", "Open")).clicked() {
                    self.browse();
                }
                if ui
                    .add_enabled(self.dirty(), egui::Button::new(tr(zh, "保存", "Save")))
                    .clicked()
                {
                    self.save();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr(zh, "更多   F1", "More   F1")).clicked() {
                        self.overlay = Some(Overlay::More);
                    }
                    if self.pending.is_some() {
                        ui.spinner();
                    }
                    if let Some(e) = &self.editor {
                        let name = e.path().file_name().unwrap_or_default().to_string_lossy();
                        ui.add(
                            egui::Label::new(format!(
                                "{}{}",
                                if self.dirty() { "●  " } else { "" },
                                name
                            ))
                            .truncate(),
                        )
                        .on_hover_text(e.path().display().to_string());
                    }
                });
            });
            ui.add_space(4.);
        });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            if !enabled {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.strong(match self.pane {
                    Pane::Terminal => tr(zh, "终端", "Terminal"),
                    Pane::Editor => tr(zh, "编辑器", "Editor"),
                    Pane::Diff => "Git Diff",
                });
                ui.label(tr(zh, "F6 切换焦点", "F6 switch focus"));
                ui.separator();
                if self.notice.is_empty() {
                    ui.add(egui::Label::new(self.cwd.display().to_string()).truncate());
                } else {
                    if ui.small_button("×").clicked() {
                        self.notice.clear();
                    }
                    ui.add(egui::Label::new(&self.notice).truncate())
                        .on_hover_text(&self.notice);
                }
            });
        });
    }
    // IME 提交可能在菜单关闭或切换面板后才到达。已取消的组合不能发给新目标。
    fn route_input(&mut self, ctx: &Context, enabled: bool) {
        use egui::{Event, ImeEvent};
        let target = (enabled && ctx.input(|i| i.focused)).then_some((self.pane, self.selected));
        if self.previous != target && self.composing {
            self.cancelled = true;
        }
        self.previous = target;
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                match event {
                    Event::Ime(ImeEvent::Preedit(s)) if !s.is_empty() => {
                        self.composing = true;
                        self.cancelled = target.is_none();
                    }
                    Event::Ime(ImeEvent::Commit(_) | ImeEvent::Disabled) => {
                        self.composing = false;
                        return !std::mem::take(&mut self.cancelled) && target.is_some();
                    }
                    _ => {}
                }
                true
            })
        });
    }
    fn panes(&mut self, ctx: &Context, enabled: bool) {
        let zh = self.zh;
        let width = ctx.available_rect().width();
        egui::SidePanel::left("terminals")
            .default_width(width * 0.40)
            .width_range(260.0..=width.max(600.) - 340.)
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable();
                }
                ui.horizontal(|ui| {
                    if ui.button("+").on_hover_text("Ctrl+Shift+T").clicked() {
                        self.spawn();
                    }
                    if ui
                        .add_enabled(!self.terms.is_empty(), egui::Button::new("×"))
                        .on_hover_text(tr(zh, "关闭当前终端", "Close current terminal"))
                        .clicked()
                    {
                        self.overlay = Some(Overlay::CloseShell);
                    }
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        for n in 0..self.terms.len() {
                            if ui
                                .selectable_label(
                                    self.selected == n,
                                    format!("{} {}", tr(zh, "终端", "Shell"), n + 1),
                                )
                                .clicked()
                            {
                                self.selected = n;
                                self.pane = Pane::Terminal;
                            }
                        }
                    });
                });
                ui.separator();
                let over_terminal = ui.rect_contains_pointer(ui.available_rect_before_wrap());
                if enabled && ctx.input(|i| i.pointer.primary_pressed()) {
                    if over_terminal {
                        self.pane = Pane::Terminal;
                    } else if ctx.pointer_interact_pos().is_some_and(|p| {
                        p.x > ui.max_rect().right() + 12. && ui.max_rect().y_range().contains(p.y)
                    }) {
                        self.pane = if self.show_diff {
                            Pane::Diff
                        } else {
                            Pane::Editor
                        };
                    }
                }
                self.route_input(ctx, enabled && self.overlay.is_none());
                if let Some(t) = self.terms.get_mut(self.selected) {
                    let clicked = ui
                        .push_id(self.selected, |ui| {
                            t.ui(
                                ui,
                                enabled && self.overlay.is_none() && self.pane == Pane::Terminal,
                                zh,
                            )
                        })
                        .inner;
                    if enabled && clicked {
                        self.pane = Pane::Terminal;
                    }
                }
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            if !enabled {
                ui.disable();
            }
            let enabled = enabled && self.overlay.is_none();
            if enabled
                && ui.rect_contains_pointer(ui.max_rect())
                && ui.input(|i| i.pointer.primary_pressed())
            {
                self.pane = if self.show_diff {
                    Pane::Diff
                } else {
                    Pane::Editor
                };
            }
            if self.show_diff {
                if self.dirty() {
                    ui.label(tr(
                        zh,
                        "仅比较磁盘版本，未保存的编辑不在此处显示。",
                        "Disk comparison excludes unsaved edits.",
                    ));
                }
                if let Some(d) = self.diff.as_mut() {
                    if let Some(line) = d.ui(ui, enabled && self.pane == Pane::Diff, zh) {
                        if let Some(e) = &mut self.editor {
                            if e.dirty() {
                                e.jump(line);
                                self.code();
                                self.notice = tr(
                                    zh,
                                    "已保留草稿，行号可能与磁盘不同",
                                    "Draft retained. Disk line numbers may differ.",
                                )
                                .into();
                            } else {
                                let path = e.path().to_owned();
                                self.load(move || {
                                    Editor::open(&path)
                                        .map(|e| Loaded::Editor(Box::new(e), Some(line)))
                                });
                            }
                        }
                    }
                }
            } else if let Some(e) = &mut self.editor {
                if e.ui(ui, enabled && self.pane == Pane::Editor, zh) && enabled {
                    self.pane = Pane::Editor;
                }
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.32);
                    ui.heading(tr(zh, "打开工作区文件", "Open a workspace file"));
                    ui.add_space(10.);
                    if ui
                        .button(tr(zh, "选择文件    Ctrl+O", "Choose file    Ctrl+O"))
                        .clicked()
                    {
                        self.browse();
                    }
                    if ui
                        .button(tr(zh, "查看 Git 更改", "Browse Git changes"))
                        .clicked()
                    {
                        self.list_files();
                    }
                });
            }
        });
    }
    fn modal(&mut self, ctx: &Context, kind: Overlay) {
        let zh = self.zh;
        let id = egui::Id::new("actions");
        let response = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).fade_in(false))
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() * 0.48).clamp(360., 720.));
                ui.add_space(6.);
                ui.strong(match kind {
                    Overlay::More => tr(zh, "工作台操作", "Workspace actions"),
                    Overlay::Files => "Git",
                    Overlay::CloseShell => tr(zh, "关闭终端", "Close terminal"),
                    Overlay::Quit => tr(zh, "退出工作台", "Quit workbench"),
                });
                ui.separator();
                ui.vertical_centered_justified(|ui| {
                    let mut item = |cn, en| ui.button(tr(zh, cn, en)).clicked();
                    match kind {
                        Overlay::More => {
                            if item("Git · 刷新磁盘差异", "Git · Refresh disk diff") {
                                self.overlay = None;
                                self.compare();
                            }
                            if item("Git · 工作区更改", "Git · Working tree changes") {
                                self.overlay = None;
                                self.list_files();
                            }
                            if item("新建终端    Ctrl+Shift+T", "New terminal    Ctrl+Shift+T")
                            {
                                self.overlay = None;
                                self.spawn();
                            }
                            let language = ui.button(tr(zh, "English", "简体中文"));
                            #[cfg(test)]
                            ctx.data_mut(|d| {
                                d.insert_temp(egui::Id::new("language-rect"), language.rect)
                            });
                            if language.clicked() {
                                self.zh = !zh;
                                self.overlay = None;
                            }
                        }
                        Overlay::Files => {
                            ui.heading(tr(zh, "工作区更改", "Working tree changes"));
                            if self.files.is_empty() {
                                ui.label(tr(zh, "没有可打开的更改", "No changes to open"));
                            }
                            egui::ScrollArea::vertical()
                                .max_height(ctx.screen_rect().height() * 0.52)
                                .show(ui, |ui| {
                                    for i in 0..self.files.len() {
                                        let f = &self.files[i];
                                        if ui
                                            .button(
                                                f.strip_prefix(&self.cwd)
                                                    .unwrap_or(f)
                                                    .display()
                                                    .to_string(),
                                            )
                                            .clicked()
                                        {
                                            self.overlay = None;
                                            self.open(f.clone());
                                            break;
                                        }
                                    }
                                });
                        }
                        Overlay::CloseShell => {
                            ui.label(tr(
                                zh,
                                "关闭当前终端并结束其中的进程？",
                                "End this terminal session?",
                            ));
                            if ui.button(tr(zh, "结束会话", "End session")).clicked() {
                                self.terms.remove(self.selected);
                                self.selected = self.selected.saturating_sub(1);
                                self.overlay = None;
                            }
                        }
                        Overlay::Quit => {
                            ui.label(tr(
                                zh,
                                "退出将关闭所有终端。",
                                "Quitting closes all terminals.",
                            ));
                            if self.dirty() {
                                ui.strong(tr(
                                    zh,
                                    "当前文件有未保存的更改。",
                                    "This file has unsaved changes.",
                                ));
                                if ui.button(tr(zh, "保存并退出", "Save and quit")).clicked() {
                                    self.save();
                                    self.exiting = !self.dirty();
                                    self.overlay = None;
                                }
                            }
                            if ui
                                .button(if self.dirty() {
                                    tr(zh, "放弃更改并退出", "Discard changes and quit")
                                } else {
                                    tr(zh, "退出", "Quit")
                                })
                                .clicked()
                            {
                                self.exiting = true;
                            }
                        }
                    }
                    ui.separator();
                    if ui.button(tr(zh, "取消    Esc", "Cancel    Esc")).clicked() {
                        self.overlay = None;
                    }
                });
            });
        if response.should_close() {
            self.overlay = None;
        }
        if self.overlay.is_none() {
            ctx.request_repaint();
        }
    }
}
impl eframe::App for Workbench {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.exiting {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.overlay = Some(Overlay::Quit);
        }
        self.poll(ctx);
        self.shortcuts(ctx);
        self.header(ctx, self.overlay.is_none());
        self.panes(ctx, self.overlay.is_none());
        if let Some(kind) = self.overlay {
            self.modal(ctx, kind);
        }
        if self.exiting {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

#[cfg(test)]
mod tests;
