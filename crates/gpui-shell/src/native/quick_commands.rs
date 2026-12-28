use crate::ui::JoinRows;
use super::{
    input::Input,
    layout::Rect,
    model::Agent,
    shell::{agent_icon, symbol, tip},
    terminal::Status,
    tools::button,
    Workbench,
};
use gpui::{
    div, prelude::*, px, Context, Div, Entity, Focusable, KeyDownEvent, MouseButton,
    PathPromptOptions, Window,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
const LEGACY_PROJECT_DIRECTORY: &str = ".termflow";
include!("../../shared/migrate_project_file.rs");
include!("../../shared/commands/quick_command_file.rs");

fn agent(c: &CommandDefinition) -> Option<Agent> {
    crate::agent_panel::catalog()
        .find(|(id, _)| Some(*id) == c.agent_id.as_deref())
        .map(|(_, a)| a)
}

// 标题优先，正文只作字面匹配，避免长脚本产生无关的模糊命中。
fn ranked_commands(
    commands: &[CommandDefinition],
    query: &str,
    usage: impl Fn(&CommandDefinition) -> u64,
) -> Vec<CommandDefinition> {
    let query = query.trim().to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let mut matcher = crate::quick_find::EntryMatcher::default();
    let mut matches = Vec::new();
    'command: for c in commands {
        let mut score = 0usize;
        if !words.is_empty() && c.label.to_lowercase() != query {
            let mut body = None;
            for word in &words {
                let title = matcher.label_tier(&c.label, word);
                let tier = match title {
                    Some(t @ 0..=2) => t,
                    _ if body
                        .get_or_insert_with(|| {
                            format!("{} {}", c.agent_id.as_deref().unwrap_or(""), c.command)
                                .to_lowercase()
                        })
                        .contains(*word) =>
                    {
                        3
                    }
                    Some(_) => 4,
                    None => continue 'command,
                };
                score += usize::from(tier) + 1;
            }
        }
        matches.push(((score, std::cmp::Reverse(usage(c))), c));
    }
    matches.sort_by_key(|(rank, _)| *rank);
    matches.into_iter().map(|(_, c)| c.clone()).collect()
}

fn command_agents(mut found: Vec<Agent>) -> Vec<Agent> {
    found.sort_by_key(|a| *a != Agent::Codex);
    found
}

fn refresh_binding(draft: &mut CommandDefinition, editing: bool, installed: &[Agent]) {
    if !editing && draft.agent_id.is_none() {
        draft.agent_id = installed
            .first()
            .copied()
            .and_then(command_id)
            .map(String::from);
    }
}

fn command_id(a: Agent) -> Option<&'static str> {
    crate::agent_panel::catalog()
        .find(|(_, value)| *value == a)
        .map(|(id, _)| id)
}

// 按项目隔离窗口写锁，避免在仓库中留下锁文件。
fn command_lock(project: &Path) -> Result<fs::File, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    project.hash(&mut hash);
    let dir = std::env::temp_dir().join("com.krosna.desktop");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(format!("commands-{:016x}.lock", hash.finish())))
        .map_err(|e| e.to_string())?;
    file.try_lock().map_err(|e| e.to_string())?;
    Ok(file)
}

fn flatten(s: &str) -> String {
    s.split(['\r', '\n'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}
fn script(root: &Path, path: &Path, shell: &str) -> String {
    use crate::shells::ShellKind;
    let name = path
        .strip_prefix(root)
        .map(|p| format!(".\\{}", p.display()))
        .unwrap_or_else(|_| path.display().to_string());
    let program = match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        "py" => "python",
        "js" | "ts" => "node",
        "sh" | "bash" => "bash",
        "ps1" => "powershell -ExecutionPolicy Bypass -File",
        _ => "&",
    };
    let kind = crate::shells::parse_id(shell);
    let prefix = if program == "&" { "" } else { program };
    match kind {
        Some(ShellKind::Cmd) => format!(r#"{prefix} "{name}""#).trim_start().into(),
        Some(ShellKind::GitBash | ShellKind::Wsl(_)) => {
            let mut name = name.replace('\\', "/");
            if name.as_bytes().get(1) == Some(&b':') {
                let drive = name[..1].to_ascii_lowercase();
                let mount = if matches!(kind, Some(ShellKind::Wsl(_))) {
                    "/mnt"
                } else {
                    ""
                };
                name = format!("{mount}/{drive}{}", &name[2..]);
            }
            let prefix = if prefix.starts_with("powershell ") {
                "pwsh -File"
            } else {
                prefix
            };
            format!("{prefix} '{}'", name.replace('\'', "'\\''"))
                .trim_start()
                .into()
        }
        Some(ShellKind::Nushell) => {
            let path = serde_json::to_string(&name).unwrap_or_default();
            if prefix.is_empty() {
                format!("^{path}")
            } else {
                format!("^{prefix} {path}")
            }
        }
        _ => format!("{program} '{}'", name.replace('\'', "''")),
    }
}
fn load(root: &Path, legacy: &[String]) -> Result<Vec<CommandDefinition>, String> {
    let path = project_file(&root.to_string_lossy())?;
    let mut items = read_project_file(&path)?.unwrap_or_default();
    for (i, body) in legacy.iter().enumerate() {
        if !items
            .iter()
            .any(|c| c.command == *body && c.action == "terminal-command")
        {
            items.push(CommandDefinition {
                id: format!("gpui-{i}"),
                label: body.chars().take(80).collect(),
                command: body.clone(),
                action: "terminal-command".into(),
                agent_id: None,
                append_enter: true,
            });
        }
    }
    Ok(items)
}
use super::ui::{
    self, button as ui_button, button_state, col, modal_backdrop, modal_footer,
    modal_header, modal_shell, row_gap as row, tokens, ButtonVariant, ControlSize,
};
#[derive(Default)]
pub(super) struct Commands {
    probe: Option<gpui::Task<()>>,
    instance: std::sync::Arc<()>,
    items: Vec<CommandDefinition>,
    pub popup: Option<Popup>,
    return_query: Option<Entity<Input>>,
    index: usize,
    scroll: gpui::ScrollHandle,
    last: Option<Instant>,
    error: Option<String>,
    invalid_label: usize,
    invalid_body: usize,
}
#[derive(Clone)]
pub(super) enum Popup {
    List(Entity<Input>),
    Edit {
        draft: CommandDefinition,
        label: Entity<Input>,
        body: Entity<Input>,
        advanced: bool,
        focus_init: bool,
        installed: Vec<Agent>,
    },
    Delete(CommandDefinition),
}
pub(super) struct Job {
    pub id: usize,
    def: CommandDefinition,
    stopped: bool,
}
impl Commands {
    fn open_dialog(&mut self, dialog: Popup) {
        self.probe = None;
        self.instance = std::sync::Arc::new(());
        self.return_query = match self.popup.take() {
            Some(Popup::List(query)) => Some(query),
            _ => None,
        };
        self.error = None;
        self.popup = Some(dialog);
    }

    fn dismiss(&mut self) {
        self.probe = None;
        self.popup = self.return_query.take().map(Popup::List);
        self.error = None;
    }
}

impl Workbench {
    fn qc(&self, key: &str) -> String {
        self.labels["qc"][key].as_str().unwrap_or(key).into()
    }
    fn runner(&self, key: &str) -> String {
        self.labels["runner"][key].as_str().unwrap_or(key).into()
    }
    pub(super) fn reload_commands(&mut self) {
        let state = &mut self.chrome.commands;
        match load(&self.project.root, &self.project.preferences.commands) {
            Ok(items) => {
                state.items = items;
                state.error = None;
            }
            Err(e) => {
                state.items.clear();
                state.error = Some(e);
            }
        }
    }
    fn selected_command(&self) -> Option<&CommandDefinition> {
        let items = &self.chrome.commands.items;
        items
            .iter()
            .find(|v| v.id == self.project.preferences.selected_command)
            .or_else(|| {
                items
                    .iter()
                    .max_by_key(|c| {
                        self.project
                            .preferences
                            .command_usage
                            .get(&c.id)
                            .copied()
                            .unwrap_or_default()
                    })
                    .filter(|c| self.project.preferences.command_usage.contains_key(&c.id))
            })
            .or_else(|| items.first())
    }
    fn results(&self, cx: &Context<Self>) -> Vec<CommandDefinition> {
        let Some(Popup::List(q)) = &self.chrome.commands.popup else {
            return vec![];
        };
        self.command_results(q, cx)
    }
    fn command_results(&self, q: &Entity<Input>, cx: &Context<Self>) -> Vec<CommandDefinition> {
        ranked_commands(&self.chrome.commands.items, &q.read(cx).text(), |c| {
            self.project.preferences.command_usage.get(&c.id).copied().unwrap_or(0)
        })
    }

    fn filtered_commands(&self, q: &Entity<Input>, cx: &Context<Self>) -> Vec<CommandDefinition> {
        ranked_commands(&self.chrome.commands.items, &q.read(cx).text(), |_| 0)
    }
    pub(super) fn show_commands(&mut self, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        self.chrome.quick = None;
        self.reload_commands();
        let q = cx.new(|cx| {
            let mut q = Input::new(self.theme, "", cx);
            q.placeholder = self.qc("searchPlaceholder");
            q.search_icon = true;
            q
        });
        // 失焦、选区变化也会通知观察者，只有搜索内容改变才重置高亮行。
        let mut previous = String::new();
        cx.observe(&q, move |this, query, cx| {
            let text = query.read(cx).text();
            if text != previous {
                previous = text;
                this.chrome.commands.scroll.scroll_to_item(0);
                this.chrome.commands.index = 0;
                cx.notify();
            }
        })
        .detach();
        self.chrome.commands.scroll = Default::default();
        self.chrome.commands.probe = None;
        self.chrome.commands.return_query = None;
        self.chrome.commands.popup = Some(Popup::List(q));
        self.chrome.commands.index = 0;
        cx.notify();
    }
    pub(super) fn command_settings(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.chrome.commands;
        let root = &self.project.root;
        let project = root
            .file_name()
            .unwrap_or(root.as_os_str())
            .to_string_lossy();
        let query = &self.tools.command_filter;
        let items = self.filtered_commands(query, cx);
        let count = self
            .qc("commandCount")
            .replace("{{count}}", &items.len().to_string());
        let header = row()
            .justify_between()
            .child(
                col()
                    .flex_1()
                    .gap_1()
                    .child(ui::heading(self.qc("settingsTitle")))
                    .child(ui::muted(
                        t,
                        self.qc("settingsDescription")
                            .replace("{{project}}", &project),
                    )),
            )
            .child(
                ui_button(
                    t,
                    "settings-add-command",
                    ButtonVariant::Primary,
                    ControlSize::Regular,
                    row()
                        .child(symbol("plus", 14.))
                        .child(self.qc("addCommand")),
                )
                .on_click(cx.listener(|this, _, _, cx| this.edit_command(None, cx))),
            );
        let toolbar = row()
            .gap_3()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(div().w(px(220.)).child(query.clone()))
            .child(
                ui_button(
                    t,
                    "refresh-commands",
                    ButtonVariant::Secondary,
                    ControlSize::Compact,
                    row().child(symbol("reload", 14.)).child(self.qc("refresh")),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reload_commands();
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(ui::muted(t, count));
        let page = col().flex_none().gap_5().child(header).child(toolbar);
        if let Some(error) = &state.error {
            return page.child(ui::muted(t, error.clone()).text_color(t.remove));
        }
        let mut list = col()
            .flex_none()
            .rounded(px(tokens::RADIUS_OVERLAY))
            .border_1()
            .border_color(t.card_border)
            .bg(t.app)
            .overflow_hidden();
        if items.is_empty() {
            let key = if state.items.is_empty() {
                "noProjectCommands"
            } else {
                "noMatches"
            };
            list = list.child(ui::muted(t, self.qc(key)).py_6().text_center());
        }
        for (i, command) in items.into_iter().enumerate() {
            let prompt = command.action == "agent-prompt";
            let edit = command.clone();
            let preview = if prompt {
                command
                    .command
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                flatten(&command.command)
            };
            let title = row()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_size(px(tokens::TEXT_BODY))
                        .child(command.label.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .rounded_full()
                        .px_2()
                        .py(px(2.))
                        .bg(t.active)
                        .text_color(t.text)
                        .text_size(px(tokens::TEXT_MICRO))
                        .child(self.qc(if prompt {
                            "actionAgent"
                        } else {
                            "actionTerminal"
                        })),
                );
            list = list.child(
                row()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .when(i > 0, |d| d.border_t_1().border_color(t.card_border))
                    .hover(move |d| d.bg(t.hover))
                    .child(
                        div()
                            .flex_none()
                            .text_color(t.muted)
                            .child(symbol(if prompt { "robot" } else { "sessions" }, 18.)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap_1()
                            .child(title)
                            .child(ui::mono(t, preview).truncate()),
                    )
                    .child(
                        ui::icon_button(
                            t,
                            ("settings-edit-command", i),
                            ControlSize::Compact,
                            symbol("edit-icon", 16.),
                        )
                        .text_color(t.muted)
                        .tooltip(tip(self.qc("editCommand"), t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_command(Some(edit.clone()), cx)
                        })),
                    )
                    .child(
                        ui::icon_button(
                            t,
                            ("settings-delete-command", i),
                            ControlSize::Compact,
                            symbol("trash", 16.),
                        )
                        .text_color(t.remove)
                        .tooltip(tip(self.qc("deleteConfirmTitle"), t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chrome
                                .commands
                                .open_dialog(Popup::Delete(command.clone()));
                            cx.notify();
                        })),
                    ),
            );
        }
        page.child(list)
    }
    fn select_command(&mut self, id: String, cx: &mut Context<Self>) {
        self.chrome.commands.error = None;
        self.project.preferences.selected_command = id;
        self.chrome.commands.probe = None;
        self.chrome.commands.return_query = None;
        self.chrome.commands.popup = None;
        self.changed(cx)
    }
    pub(crate) fn review_import_command(
        &mut self,
        mut command: CommandDefinition,
        cx: &mut Context<Self>,
    ) {
        self.reload_commands();
        if let Some(error) = self.chrome.commands.error.clone() {
            self.toast(crate::ui::Toast::Error, error, cx);
            return;
        }
        if self.chrome.commands.items.iter().any(|v| {
            v.command == command.command
                && v.agent_id == command.agent_id
                && v.action == command.action
                && v.append_enter == command.append_enter
        }) {
            self.toast(crate::ui::Toast::Info, self.t("legacyDuplicate"), cx);
            return;
        }
        let stem = command.label.chars().take(74).collect::<String>();
        let mut index = 1;
        while self
            .chrome
            .commands
            .items
            .iter()
            .any(|v| v.label == command.label)
        {
            index += 1;
            command.label = format!("{stem} ({index})");
        }
        command.id = format!("cmd-{}", crate::model::new_uuid());
        self.tools.page = None;
        self.edit_command(Some(command), cx);
    }

    fn edit_command(&mut self, item: Option<CommandDefinition>, cx: &mut Context<Self>) {
        let draft = item.unwrap_or_else(|| CommandDefinition {
            id: format!(
                "cmd-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ),
            label: String::new(),
            command: String::new(),
            agent_id: None,
            action: "terminal-command".into(),
            append_enter: true,
        });
        let label = cx.new(|cx| {
            let mut q = Input::new(self.theme, &draft.label, cx);
            q.placeholder = self.qc("labelPlaceholder");
            q.set_max_len(Some(80));
            q
        });
        let body_placeholder = self.qc(if draft.action == "agent-prompt" {
            "promptPlaceholder"
        } else {
            "commandPlaceholder"
        });
        let body = cx.new(|cx| {
            let mut q = Input::multiline(self.theme, &draft.command, cx);
            q.monospace = true;
            q.font_size = 14.;
            q.height = Some(140.);
            q.placeholder = body_placeholder;
            q.set_max_len(Some(4000));
            q
        });
        for field in [&label, &body] {
            let mut revision = field.read(cx).revision();
            cx.observe(field, move |this, input, cx| {
                let current = input.read(cx).revision();
                if revision == current {
                    return;
                }
                revision = current;
                if let Some(Popup::Edit { label, body, .. }) = &this.chrome.commands.popup {
                    if *label == input || *body == input {
                        if this.chrome.commands.error.as_ref() == Some(&this.qc("incomplete")) {
                            this.chrome.commands.error = None;
                        }
                        cx.notify();
                    }
                }
            })
            .detach();
        }
        let prompt = draft.action == "agent-prompt";
        self.chrome.commands.open_dialog(Popup::Edit {
            label,
            body,
            draft,
            installed: Vec::new(),
            advanced: false,
            focus_init: true,
        });
        if prompt {
            self.probe_command(false, cx);
        }
        cx.notify()
    }

    fn probe_command(&mut self, submit: bool, cx: &mut Context<Self>) {
        let state = &mut self.chrome.commands;
        let Some(Popup::Edit {
            draft, label, body, ..
        }) = &state.popup
        else {
            return;
        };
        if state.probe.is_some() {
            return;
        }
        let snapshot = (
            draft.clone(),
            label.read(cx).revision(),
            body.read(cx).revision(),
        );
        let input = label.clone();
        let instance = state.instance.clone();
        let epoch = self.epoch;
        let job = cx.background_spawn(async { command_agents(crate::launch::installed_agents()) });
        state.probe = Some(cx.spawn(async move |this, cx| {
            let found = job.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.chrome.commands;
                let Some(Popup::Edit {
                    draft,
                    label,
                    body,
                    installed,
                    ..
                }) = &mut state.popup
                else {
                    return;
                };
                if !std::sync::Arc::ptr_eq(&instance, &state.instance)
                    || *label != input
                    || draft.action != "agent-prompt"
                {
                    return;
                }
                state.probe = None;
                cx.notify();
                if this.epoch != epoch {
                    return;
                }
                *installed = found;
                if submit {
                    if snapshot
                        == (
                            draft.clone(),
                            label.read(cx).revision(),
                            body.read(cx).revision(),
                        )
                        && agent(draft).is_some_and(|a| installed.contains(&a))
                    {
                        this.commit_command(cx);
                    }
                } else {
                    refresh_binding(
                        draft,
                        state.items.iter().any(|c| c.id == draft.id),
                        installed,
                    );
                }
            });
        }));
        cx.notify();
    }

    fn save_command(&mut self, cx: &mut Context<Self>) {
        if let Some(Popup::Edit {
            draft, installed, ..
        }) = &self.chrome.commands.popup
        {
            if draft.action == "agent-prompt" {
                if agent(draft).is_some_and(|a| installed.contains(&a)) {
                    self.probe_command(true, cx);
                }
                return;
            }
        }
        self.commit_command(cx);
    }

    fn commit_command(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.chrome.commands.popup,
            Some(Popup::Edit { .. } | Popup::Delete(_))
        ) {
            return;
        }
        let result = (|| -> Result<String, String> {
            let path = project_file(&self.project.root.to_string_lossy())?;
            let _lock = command_lock(&path)?;
            let mut items = load(&self.project.root, &self.project.preferences.commands)?;
            if items != self.chrome.commands.items {
                return Err(self.qc("projectChanged"));
            }
            let mut selected = self.project.preferences.selected_command.clone();
            match &self.chrome.commands.popup {
                Some(Popup::Edit {
                    draft,
                    label,
                    body,
                    installed,
                    ..
                }) => {
                    let mut d = draft.clone();
                    d.label = label.read(cx).text().trim().into();
                    d.command = body.read(cx).text().trim_end().into();
                    if d.command.trim().is_empty() || d.label.is_empty() || d.command.contains('\0')
                    {
                        if d.label.is_empty() {
                            self.chrome.commands.invalid_label += 1;
                        }
                        if d.command.trim().is_empty() || d.command.contains('\0') {
                            self.chrome.commands.invalid_body += 1;
                        }
                        return Err(self.qc("incomplete"));
                    }
                    if d.action == "agent-prompt"
                        && !agent(&d).is_some_and(|a| installed.contains(&a))
                    {
                        return Err(self.qc("agentRequired"));
                    }
                    if d.action == "terminal-command" {
                        d.agent_id = None;
                    }
                    selected = d.id.clone();
                    if let Some(v) = items.iter_mut().find(|v| v.id == d.id) {
                        *v = d;
                    } else {
                        items.push(d);
                    }
                }
                Some(Popup::Delete(d)) => {
                    if !items.contains(d) {
                        return Err(self.qc("projectChanged"));
                    }
                    items.retain(|v| v.id != d.id);
                    if selected == d.id {
                        selected = items.first().map(|v| v.id.clone()).unwrap_or_default();
                    }
                }
                _ => return Err(self.qc("incomplete")),
            }
            write_file(&path, &items)?;
            self.project.preferences.commands.clear();
            self.chrome.commands.items = items;
            Ok(selected)
        })();
        match result {
            Ok(id) => self.select_command(id, cx),
            Err(e) => {
                self.chrome.commands.error = Some(e);
                cx.notify();
            }
        }
    }
    fn pick_script(&mut self, cx: &mut Context<Self>) {
        let Some(Popup::Edit { body, .. }) = &self.chrome.commands.popup else {
            return;
        };
        let token = body.entity_id();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.qc("browseScript").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = paths.await;
            let _ = this.update(cx, |this, cx| {
                let Some(Popup::Edit { body, label, .. }) = &this.chrome.commands.popup else {
                    return;
                };
                if token != body.entity_id() {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            body.update(cx, |v, cx| {
                                v.set(
                                    &script(
                                        &this.project.root,
                                        path,
                                        &this.project.preferences.display.shell_id(),
                                    ),
                                    cx,
                                )
                            });
                            if label.read(cx).text().is_empty() {
                                label.update(cx, |v, cx| {
                                    v.set(
                                        &path.file_stem().unwrap_or_default().to_string_lossy(),
                                        cx,
                                    )
                                });
                            }
                        }
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => this.chrome.commands.error = Some(e.to_string()),
                    Err(e) => this.chrome.commands.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn command_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if w.has_active_prompt() {
            return;
        }
        let f = match &mut self.chrome.commands.popup {
            Some(Popup::List(q)) if self.chrome.commands.items.len() > 1 => q.focus_handle(cx),
            // 单条命令时没有搜索框，焦点必须留在已挂载的键盘事件树中。
            Some(Popup::List(_)) => self.focus.clone(),
            Some(Popup::Edit {
                label,
                body,
                focus_init,
                ..
            }) => {
                if *focus_init {
                    *focus_init = false;
                    label.focus_handle(cx)
                } else if label.focus_handle(cx).is_focused(w)
                    || body.focus_handle(cx).is_focused(w)
                    || self.focus.is_focused(w)
                {
                    return;
                } else {
                    self.focus.clone()
                }
            }
            _ => self.focus.clone(),
        };
        if !f.is_focused(w) {
            f.focus(w, cx)
        }
    }
    pub(super) fn command_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        match &self.chrome.commands.popup {
            Some(Popup::List(q)) if q.read(cx).composing() => return,
            Some(Popup::Edit { label, body, .. })
                if label.read(cx).composing() || body.read(cx).composing() =>
            {
                return
            }
            _ => {}
        }
        if k.key == "escape" {
            self.chrome.commands.dismiss();
        } else if let Some(Popup::List(_)) = &self.chrome.commands.popup {
            let items = self.results(cx);
            let len = items.len().max(1);
            let i = self.chrome.commands.index;
            match k.key.as_str() {
                "down" => self.chrome.commands.index = (i + 1) % len,
                "up" => self.chrome.commands.index = (i + len - 1) % len,
                "enter" => {
                    if let Some(v) = items.get(i) {
                        if k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift {
                            if !e.is_held {
                                self.run_command(v.clone(), cx);
                            }
                        } else {
                            self.select_command(v.id.clone(), cx);
                        }
                    }
                }
                _ => return,
            }
        } else if let Some(Popup::Edit { body, label, .. }) = &self.chrome.commands.popup {
            if k.key == "tab" {
                if body.focus_handle(cx).is_focused(w) {
                    label.focus_handle(cx).focus(w, cx)
                } else {
                    body.focus_handle(cx).focus(w, cx)
                }
            } else if (k.modifiers.control || k.modifiers.platform)
                && matches!(k.key.as_str(), "enter" | "s")
            {
                self.save_command(cx)
            } else {
                return;
            }
        } else if matches!(self.chrome.commands.popup, Some(Popup::Delete(_))) && k.key == "enter" {
            if !e.is_held { self.save_command(cx); }
        } else {
            return;
        }
        if matches!(k.key.as_str(), "up" | "down") {
            self.chrome
                .commands
                .scroll
                .scroll_to_item(self.chrome.commands.index);
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
    }
    pub(super) fn open_command_picker(&mut self, cx: &mut Context<Self>) {
        self.show_commands(cx);
        if self.chrome.commands.items.is_empty() && self.chrome.commands.error.is_none() {
            self.chrome.commands.popup = None;
            self.edit_command(None, cx);
        }
    }

    pub(super) fn command_header(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let current = self.selected_command().cloned();
        let title = current
            .as_ref()
            .map(|c| c.label.clone())
            .unwrap_or_else(|| self.qc("addCommand"));
        let mut bar = row().gap_1().child(
            row()
                .id("quick")
                .cursor_pointer()
                .px_2()
                .h(px(30.))
                .rounded_md()
                .hover(move |s| s.bg(t.hover))
                .tooltip(tip(self.qc("selectCommand"), t))
                .when_some(current.as_ref().and_then(agent), |d, a| {
                    d.child(agent_icon(a))
                })
                .when(current.as_ref().and_then(agent).is_none(), |d| {
                    d.child(symbol(
                        if current.is_some() {
                            "sessions"
                        } else {
                            "plus"
                        },
                        14.,
                    ))
                })
                .child(div().max_w(px(120.)).truncate().child(title))
                .child(symbol("down", 11.))
                .map(|d| self.menu_button(d, crate::shell::MenuTrigger::Commands, cx)),
        );
        if let Some(c) = current {
            bar = bar.child(
                row()
                    .id("play")
                    .size(px(30.))
                    .justify_center()
                    .rounded_md()
                    .text_color(t.green)
                    .cursor_pointer()
                    .hover(move |s| s.bg(gpui::Rgba { a: 0.15, ..t.green }))
                    .active(move |s| s.bg(gpui::Rgba { a: 0.24, ..t.green }))
                    .tooltip(tip(format!("{} · {}", c.label, c.command), t))
                    .child(symbol("play", 14.))
                    .on_click(cx.listener(move |this, _, _, cx| this.run_command(c.clone(), cx))),
            );
        }
        bar
    }
    pub(super) fn command_overlay(&self, popup: &Popup, root: Div, w: f32, h: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let mut box_ = super::ui::popup_surface(t).overflow_hidden();
        match popup {
            Popup::List(q) => {
                let width = 292f32.min(w - 16.);
                box_ = box_
                    .top(px(40.))
                    .left(px((w - width - 198.).max(8.)))
                    .w(px(width))
                    .max_h(px((h - 52.).min(360.)));
                if self.chrome.commands.items.len() > 1 {
                    box_ = box_.child(div().px_2().pt_2().pb_1().child(q.clone()));
                }
                let items = self.command_results(q, cx);
                let mut list = col()
                    .id("command-options")
                    .track_scroll(&self.chrome.commands.scroll)
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .px_1()
                    .py_1()
                    .when(items.is_empty(), |d| {
                        d.py_4()
                            .text_size(px(12.))
                            .text_color(t.tertiary)
                            .flex()
                            .justify_center()
                            .child(self.qc(if q.read(cx).text().trim().is_empty() { "noCommands" } else { "noMatches" }))
                    });
                let danger_hover = gpui::Rgba {
                    a: 0.12,
                    ..t.remove
                };
                let active_rest = gpui::Rgba {
                    a: 0.55,
                    ..t.active
                };
                let selected = self
                    .selected_command()
                    .and_then(|v| items.iter().position(|c| v.id == c.id));
                let highlighted_index = self.chrome.commands.index;
                let count = items.len();
                for (i, c) in items.into_iter().enumerate() {
                    let active = selected == Some(i);
                    let highlighted = i == self.chrome.commands.index;
                    let id = c.id.clone();
                    let edit = c.clone();
                    let run = c.clone();
                    let kind_prefix = if c.action == "agent-prompt" {
                        match agent(&c) {
                            Some(a) => format!("{} · {} · ", self.qc("actionAgent"), a.name()),
                            None => format!("{} · ", self.qc("actionAgent")),
                        }
                    } else {
                        format!("{} · ", self.qc("actionTerminal"))
                    };
                    let cmd_preview = c.command.replace('\n', " ");
                    list = list.child(
                        row()
                            .id(("command-row", i))
                            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                if *over && this.chrome.commands.index != i {
                                    this.chrome.commands.index = i;
                                    cx.notify();
                                }
                            }))
                            .w_full()
                            .min_h(px(34.))
                            .px(px(10.))
                            .py(px(6.))
                            .join_rows(
                                "command-row",
                                i,
                                |j| {
                                    if selected == Some(j) {
                                        Some(active_rest)
                                    } else {
                                        (j == highlighted_index && j < count).then_some(t.hover)
                                    }
                                },
                                t.hover,
                            )
                            .cursor_pointer()
                            .when(active && highlighted, |d| d.bg(t.active))
                            .when(active && !highlighted, |d| d.bg(active_rest))
                            .when(!active && highlighted, |d| d.bg(t.hover))
                            .hover(move |s| s.bg(if active { t.active } else { t.hover }))
                            .when_some(agent(&c), |d, a| d.child(agent_icon(a)))
                            .when(agent(&c).is_none(), |d| {
                                d.child(div().text_color(t.muted).child(symbol("sessions", 14.)))
                            })
                            .child(
                                col()
                                    .flex_1()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(17.))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text)
                                            .child(c.label.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(16.))
                                            .font_family(super::style::CODE)
                                            .text_color(t.tertiary)
                                            .child(format!("{kind_prefix}{cmd_preview}")),
                                    ),
                            )
                            .child(
                                super::ui::row()
                                    .gap(px(2.))
                                    .child(
                                        ui::icon_button(t, ("run-command", i), ControlSize::IconSm, symbol("play", 13.))
                                            .when(!highlighted, |d| d.invisible())
                                            .tooltip(tip(format!("{} · Ctrl+Enter", self.t("runCommand")), t))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.run_command(run.clone(), cx);
                                            })),
                                    )
                                    .child(
                                        super::ui::row()
                                            .id(("edit-command", i))
                                            .justify_center()
                                            .size(px(22.))
                                            .rounded(px(4.))
                                            .text_color(t.muted)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(t.hover).text_color(t.text))
                                            .when(!highlighted, |d| d.invisible())
                                            .tooltip(tip(self.qc("editCommand"), t))
                                            .child(symbol("edit-icon", 12.))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.edit_command(Some(edit.clone()), cx)
                                            })),
                                    )
                                    .child(
                                        super::ui::row()
                                            .id(("delete-command", i))
                                            .justify_center()
                                            .size(px(22.))
                                            .rounded(px(4.))
                                            .text_color(t.remove)
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(danger_hover))
                                            .when(!highlighted, |d| d.invisible())
                                            .tooltip(tip(self.qc("deleteConfirmTitle"), t))
                                            .child(symbol("trash", 12.))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.chrome.commands.open_dialog(Popup::Delete(c.clone()));
                                                cx.notify()
                                            })),
                                    )
                                    .when(active, |d| {
                                        d.child(
                                            div()
                                                .ml(px(2.))
                                                .text_color(t.accent)
                                                .child(symbol("check", 12.)),
                                        )
                                    }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_command(id.clone(), cx)
                            })),
                    );
                }
                box_ = box_.child(list).child(
                    div()
                        .px_2()
                        .py(px(6.))
                        .border_t_1()
                        .border_color(t.card_border)
                        .child(
                            row()
                                .id("new-command")
                                .w_full()
                                .h(px(26.))
                                .px_2()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_size(px(12.))
                                .text_color(t.text)
                                .hover(move |s| s.bg(t.hover))
                                .child(symbol("plus", 12.))
                                .child(self.qc("addCommand"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.edit_command(None, cx)),
                                ),
                        ),
                );
            }
            Popup::Edit {
                draft,
                label,
                body,
                installed,
                advanced,
                ..
            } => {
                let width = 560f32.min((w - 24.).max(240.));
                let prompt = draft.action == "agent-prompt";
                let editing = self.chrome.commands.items.iter().any(|v| v.id == draft.id);
                let label_text = label.read(cx).text();
                let body_text = body.read(cx).text();
                let probing = self.chrome.commands.probe.is_some();
                let can_save = !probing
                    && !body_text.contains('\0')
                    && !label_text.trim().is_empty()
                    && !body_text.trim().is_empty()
                    && (!prompt || agent(draft).is_some_and(|a| installed.contains(&a)));
                let field_label =
                    |text| crate::ui::field_label(t, text, crate::ui::FieldSize::Body);
                let header = modal_header(t)
                    .px_5()
                    .py_3()
                    .justify_between()
                    .child(ui::heading(self.qc(if editing {
                        "editCommand"
                    } else {
                        "addCommand"
                    })))
                    .child(
                        ui::icon_button(
                            t,
                            "close-command-edit",
                            ControlSize::IconSm,
                            symbol("close", 13.),
                        )
                        .text_color(t.muted)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chrome.commands.dismiss();
                            cx.notify();
                        })),
                    );
                let mut types = ui::segmented_strip(t);
                for (kind, key) in [
                    ("terminal-command", "actionTerminal"),
                    ("agent-prompt", "actionAgent"),
                ] {
                    types = types.child(
                        ui::segment(t, key, self.qc(key), draft.action == kind).on_click(
                            cx.listener(move |this, _, _, cx| {
                                let next_ph = this.qc(if kind == "agent-prompt" {
                                    "promptPlaceholder"
                                } else {
                                    "commandPlaceholder"
                                });
                                if let Some(Popup::Edit {
                                    draft,
                                    installed,
                                    body,
                                    ..
                                }) = &mut this.chrome.commands.popup
                                {
                                    if draft.action == kind {
                                        return;
                                    }
                                    draft.action = kind.into();
                                    installed.clear();
                                    body.update(cx, |v, cx| {
                                        v.placeholder = next_ph;
                                        cx.notify();
                                    });
                                    this.chrome.commands.instance = std::sync::Arc::new(());
                                    this.chrome.commands.probe = None;
                                    this.chrome.commands.error = None;
                                    if kind == "agent-prompt" {
                                        this.probe_command(false, cx);
                                    }
                                    cx.notify()
                                }
                            }),
                        ),
                    );
                }
                let mut form = col()
                    .id("command-form")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_5()
                    .gap_4()
                    .child(
                        col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(tokens::TEXT_BODY))
                                    .text_color(t.muted)
                                    .child(self.qc("dialogDescription")),
                            )
                            .child(
                                ui::mono(t, self.project.root.display().to_string())
                                .truncate()
                                .text_color(t.tertiary),
                            )
                            .child(
                                ui::muted(t, self.qc("projectStorageHint"))
                                .text_color(t.tertiary),
                            ),
                    )
                    .child(
                        col()
                            .gap(px(6.))
                            .child(field_label(self.qc("label")))
                            .child(ui::motion::shake(
                                "command-label",
                                self.chrome.commands.invalid_label,
                                label.clone(),
                            )),
                    )
                    .child(
                        col()
                            .gap(px(6.))
                            .child(field_label(self.qc("action")))
                            .child(row().child(types)),
                    );
                if prompt {
                    let mut agent_block = col().gap(px(6.)).child(field_label(self.qc("agent")));
                    if probing {
                        agent_block = agent_block.child(ui::muted(t, self.t("loading")));
                    } else if installed.is_empty() {
                        agent_block = agent_block.child(
                            ui::muted(t, self.qc("noInstalledAgents")).text_color(t.tertiary),
                        );
                    } else {
                        let mut agents = row().flex_wrap();
                        for &a in installed {
                            if let Some(key) = command_id(a) {
                                agents = agents.child(
                                    button(
                                        t,
                                        key,
                                        row().child(agent_icon(a)).child(a.name()),
                                        agent(draft) == Some(a),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(Popup::Edit { draft, .. }) =
                                                &mut this.chrome.commands.popup
                                            {
                                                draft.agent_id = Some(key.into());
                                                cx.notify()
                                            }
                                        },
                                    )),
                                );
                            }
                        }
                        agent_block = agent_block.child(agents);
                        if !agent(draft).is_some_and(|a| installed.contains(&a)) {
                            agent_block = agent_block.child(ui::muted(t, self.qc("agentRequired")));
                        }
                    }
                    form = form.child(agent_block);
                }
                form = form
                    .child(
                        col()
                            .gap(px(6.))
                            .child(
                                row()
                                    .justify_between()
                                    .child(field_label(self.qc(if prompt {
                                        "promptText"
                                    } else {
                                        "commandText"
                                    })))
                                    .when(!prompt, |d| {
                                        d.child(
                                            ui_button(
                                                t,
                                                "script",
                                                ButtonVariant::Ghost,
                                                ControlSize::IconSm,
                                                ui::row()
                                                    .gap_1()
                                                    .text_size(px(tokens::TEXT_LABEL))
                                                    .text_color(t.accent)
                                                    .child(symbol("files", 13.))
                                                    .child(self.qc("browseScript")),
                                            )
                                            .px_2()
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.pick_script(cx)),
                                            ),
                                        )
                                    }),
                            )
                            .child(ui::motion::shake(
                                "command-body",
                                self.chrome.commands.invalid_body,
                                body.clone(),
                            )),
                    )
                    .child(
                        col()
                            .gap_2()
                            .child(
                                ui::row()
                                    .id("advanced-command")
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .text_size(px(tokens::TEXT_LABEL))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.muted)
                                    .hover(move |s| s.text_color(t.text))
                                    .child(symbol(if *advanced { "down" } else { "right" }, 11.))
                                    .child(self.qc("advanced"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(Popup::Edit { advanced, .. }) =
                                            &mut this.chrome.commands.popup
                                        {
                                            *advanced = !*advanced;
                                            cx.notify()
                                        }
                                    })),
                            )
                            .when(*advanced, |d| {
                                d.child(
                                    div()
                                        .p_3()
                                        .rounded(px(tokens::RADIUS_OVERLAY))
                                        .bg(t.app)
                                        .border_1()
                                        .border_color(t.card_border)
                                        .child(ui::setting_row(
                                            t,
                                            self.qc("appendEnter"),
                                            self.qc("appendEnterHint"),
                                            ui::toggle(t, "append", draft.append_enter).on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    if let Some(Popup::Edit { draft, .. }) =
                                                        &mut this.chrome.commands.popup
                                                    {
                                                        draft.append_enter = !draft.append_enter;
                                                        cx.notify()
                                                    }
                                                }),
                                            ),
                                        )),
                                )
                            }),
                    );
                if let Some(e) = &self.chrome.commands.error {
                    form = form.child(ui::form_error(t, e.clone()));
                }
                let footer = modal_footer(t)
                    .justify_end()
                    .child(
                        ui_button(
                            t,
                            "cancel-command",
                            ButtonVariant::Secondary,
                            ControlSize::Regular,
                            self.qc("cancel"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chrome.commands.dismiss();
                            cx.notify()
                        })),
                    )
                    .child(
                        button_state(
                            t,
                            "save-command",
                            ButtonVariant::Primary,
                            ControlSize::Regular,
                            !can_save,
                            ui::row().gap(px(6.)).child(self.qc("save")).child(
                                div()
                                    .text_size(px(tokens::TEXT_BADGE))
                                    .font_family(crate::style::CODE)
                                    .opacity(0.8)
                                    .child("Ctrl+↵"),
                            ),
                        )
                        .when(can_save, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| this.save_command(cx)))
                        }),
                    );
                let modal = modal_shell(t, width)
                    .relative()
                    .flex()
                    .flex_col()
                    .max_h(px((h - 32.).max(200.)))
                    .child(header)
                    .child(form)
                    .child(footer);
                return root.child(
                    modal_backdrop()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.chrome.commands.dismiss();
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(ui::motion::dialog(modal)),
                );
            }
            Popup::Delete(c) => {
                let width = 460f32.min((w - 24.).max(240.));
                let close = ui::icon_button(
                    t,
                    "close-command-delete",
                    ControlSize::IconSm,
                    symbol("close", 13.),
                )
                .text_color(t.muted)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chrome.commands.dismiss();
                    cx.notify();
                }));
                let target = c.clone();
                let instance = self.chrome.commands.instance.clone();
                let footer = modal_footer(t)
                    .justify_end()
                    .child(
                        ui_button(
                            t,
                            "cancel-command",
                            ButtonVariant::Secondary,
                            ControlSize::Regular,
                            self.qc("cancel"),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chrome.commands.dismiss();
                            cx.notify()
                        })),
                    )
                    .child(
                        ui_button(
                            t,
                            "save-command",
                            ButtonVariant::DangerSolid,
                            ControlSize::Regular,
                            self.t("delete"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if std::sync::Arc::ptr_eq(&instance, &this.chrome.commands.instance)
                                && matches!(&this.chrome.commands.popup, Some(Popup::Delete(d)) if d == &target) {
                                this.save_command(cx);
                            }
                        })),
                    );
                let modal = ui::confirm_content(
                    t,
                    width,
                    h,
                    self.qc("deleteConfirmTitle"),
                    Some(
                        self.qc("deleteConfirmContent")
                            .replace("{{label}}", &c.label),
                    ),
                    self.chrome.commands.error.clone(),
                    close,
                    footer,
                )
                .relative();
                return root.child(
                    modal_backdrop()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.chrome.commands.dismiss();
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(ui::motion::dialog(modal)),
                );
            }
        }
        if let Some(e) = &self.chrome.commands.error {
            box_ = box_.child(div().px_3().py_2().text_color(t.danger).child(e.clone()));
        }
        root.child(self.menu_backdrop(cx)).child(box_)
    }

    fn run_command(&mut self, c: CommandDefinition, cx: &mut Context<Self>) {
        if self
            .chrome
            .commands
            .last
            .is_some_and(|t| t.elapsed().as_millis() < 300)
        {
            return;
        }
        if !load(&self.project.root, &self.project.preferences.commands)
            .is_ok_and(|items| items.contains(&c))
        {
            self.show_commands(cx);
            self.chrome.commands.error = Some(self.qc("projectChanged"));
            return;
        }
        if c.command.trim().is_empty() || c.command.contains('\0') {
            self.edit_command(Some(c), cx);
            return;
        }
        if c.action == "terminal-command" {
            let id = self.project.preferences.display.shell_id();
            if !crate::shells::detected()
                .iter()
                .any(|s| s.id == id && s.installed)
            {
                self.toast(
                    crate::ui::Toast::Error,
                    format!("{id} · {}", self.t("notInstalled")),
                    cx,
                );
                return;
            }
        }
        self.chrome.commands.last = Some(Instant::now());
        self.tools.page = None;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        self.chrome.files.focused = false;
        self.chrome.commands.popup = None;
        if c.action == "agent-prompt" {
            let Some(a) = agent(&c).filter(|a| crate::launch::installed_agents().contains(a)) else {
                self.edit_command(Some(c), cx);
                return;
            };
            let root = self.project.root.clone();
            let id = self.project.model.create_session(a, root.clone());
            if let Some(session) = self.project.model.sessions.iter_mut().find(|v| v.id == id) {
                session.title = c.label.clone();
                session.titles.manual = true;
                let mode = self.agent_panel.permission_mode(a);
                let raw = self.agent_panel.extra_args(a).to_owned();
                session.permission_mode = Some(mode);
                session.yolo = mode == crate::agent_options::PermissionMode::Yolo;
                session.options = self.agent_panel.options(a);
                session.extra_args =
                    crate::agent_options::tokenize_extra_args(&raw).unwrap_or_default();
                session.extra_args_raw = raw;
            }
            self.chrome.docks.focus = None;
            let text = c.command.trim().to_owned();
            self.launch_term(id, root, a, 0, c.append_enter.then(|| text.clone()), cx);
            if !c.append_enter {
                if let Some(term) = self.terminal(id) {
                    let weak = term.downgrade();
                    let epoch = self.epoch;
                    cx.spawn(async move |this, cx| {
                        for _ in 0..120 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(100))
                                .await;
                            match weak.update(cx, |t, cx| t.prefill_prompt(&text, cx)) {
                                Ok(false) => {}
                                _ => return,
                            }
                        }
                        let _ = this.update(cx, |this, cx| {
                            if this.epoch == epoch {
                                this.failure = Some(this.runner("terminalNotReady"));
                                cx.notify()
                            }
                        });
                    })
                    .detach();
                }
            }
        } else {
            let old = self
                .chrome
                .docks
                .jobs
                .iter()
                .find(|j| j.def.id == c.id)
                .map(|j| j.id);
            if let Some(id) = old {
                if self
                    .terminal(id)
                    .is_some_and(|v| v.read(cx).status.running())
                {
                    self.focus_job(id, cx);
                    self.select_command(c.id, cx);
                    return;
                }
            }
            self.chrome.docks.serial += 1;
            let id = usize::MAX - self.chrome.docks.serial;
            let shell = self.project.preferences.display.shell();
            let body = if shell == Agent::Cmd {
                c.command
                    .lines()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" & ")
            } else {
                c.command.replace("\r\n", "\n")
            };
            self.launch_term(
                id,
                self.project.root.clone(),
                shell,
                0,
                c.append_enter.then(|| body.clone()),
                cx,
            );
            let Some(term) = self.terminal(id).cloned() else {
                return;
            };
            if !c.append_enter {
                term.update(cx, |v, cx| v.insert_command(body, cx));
            }
            term.update(cx, |v, cx| {
                v.runner_wrap = Some(self.project.preferences.runner_wrap);
                cx.notify()
            });
            let job = Job {
                id,
                def: c.clone(),
                stopped: false,
            };
            if let Some(old) = old {
                if let Some(terms) = self.terminals.get_mut(&self.project.root) {
                    terms.remove(&old);
                }
                if let Some(slot) = self.chrome.docks.jobs.iter_mut().find(|j| j.id == old) {
                    *slot = job;
                }
            } else {
                if self.chrome.docks.jobs.len() >= 8 {
                    if let Some(done) = self
                        .chrome
                        .docks
                        .jobs
                        .iter()
                        .find(|j| {
                            self.terminal(j.id)
                                .is_none_or(|t| !t.read(cx).status.running())
                        })
                        .map(|j| j.id)
                    {
                        self.close_job(done, cx);
                    }
                }
                self.chrome.docks.jobs.push(job);
            }
            self.focus_job(id, cx);
        }
        self.project.preferences.command_usage.insert(
            c.id.clone(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        );
        self.select_command(c.id, cx)
    }
    fn focus_job(&mut self, id: usize, cx: &mut Context<Self>) {
        self.chrome.files.focused = false;
        self.tools.commit_focus = false;
        let d = &mut self.chrome.docks;
        d.open[1] = true;
        d.focus = Some(id);
        d.session[1] = Some(id);
        cx.notify()
    }
    pub(super) fn close_job(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(terms) = self.terminals.get_mut(&self.project.root) {
            terms.remove(&id);
        }
        let d = &mut self.chrome.docks;
        d.jobs.retain(|j| j.id != id);
        if d.session[1] == Some(id) {
            d.session[1] = d.jobs.last().map(|j| j.id);
            d.focus = d.session[1];
            d.open[1] = d.focus.is_some();
        }
        cx.notify()
    }
    fn stop_job(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.terminal(id) {
            t.read(cx).stop();
        }
        if let Some(j) = self.chrome.docks.jobs.iter_mut().find(|j| j.id == id) {
            j.stopped = true;
        }
        cx.notify()
    }
    pub(super) fn runner_bar(&self, _r: Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let docks = &self.chrome.docks;
        let current = docks.session[1];
        let mut tabs = row().id("job-tabs").flex_1().min_w_0().overflow_x_scroll();
        let jobs = docks
            .jobs
            .iter()
            .enumerate()
            .filter_map(|(i, job)| Some((i, job, self.terminal(job.id)?)))
            .collect::<Vec<_>>();
        let selected = jobs.iter().position(|(_, job, _)| current == Some(job.id));
        for (index, (i, j, term)) in jobs.into_iter().enumerate() {
            let id = j.id;
            let active = selected == Some(index);
            let status = &term.read(cx).status;
            let (key, color) = if j.stopped {
                ("stopped", t.muted)
            } else {
                match status {
                    Status::Starting => ("starting", t.accent),
                    Status::Live => ("running", t.accent),
                    Status::Exited(0) => ("success", t.green),
                    _ => ("error", t.remove),
                }
            };
            let mut hint = self.labels["runner"]["status"][key]
                .as_str()
                .unwrap_or(key)
                .to_owned();
            if let Status::Exited(code) = status {
                hint = hint.replace("{{code}}", &code.to_string());
            }
            if let Status::Failed(e) = status {
                hint = e.clone();
            }
            tabs = tabs.child(ui::motion::enter(
                ("runner-tab-enter", id),
                crate::ui::form::join_items(
                    row().id(("job", id)),
                    gpui::Axis::Horizontal,
                    "runner-tab",
                    index,
                    |k| (Some(k) == selected).then_some(t.active),
                    t.hover,
                )
                .h(px(26.))
                .px_2()
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
                .when(active, |d| d.bg(t.active))
                .tooltip(tip(format!("{} · {}", j.def.label, hint), t))
                .child(
                    div()
                        .text_color(color)
                        .child(ui::motion::frame(move |w, cx| {
                            let scale = ui::motion::status_scale(
                                w,
                                cx,
                                key,
                                matches!(key, "success" | "error"),
                            );
                            let icon = match key {
                                "success" => "check",
                                "running" | "starting" => "run",
                                "stopped" => "min",
                                _ => "close",
                            };
                            crate::shell::motion::glyph(icon, 12.)
                                .text_color(color)
                                .with_transformation(gpui::Transformation::scale(gpui::size(
                                    scale, scale,
                                )))
                        })),
                )
                .child(div().truncate().max_w(px(150.)).child(j.def.label.clone()))
                .child(
                    row()
                        .id(("close-job", i))
                        .size(px(16.))
                        .justify_center()
                        .rounded_sm()
                        .hover(move |s| s.bg(t.border))
                        .child(symbol("close", 13.))
                        .tooltip(tip(self.runner("closeTab"), t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_job(id, cx)
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.focus_job(id, cx))),
            ));
        }
        let mut bar = row()
            .gap_1()
            .h(px(40.))
            .px_2()
            .border_b_1()
            .border_color(t.card_border)
            .child(tabs);
        if let Some(id) = current {
            for (key, icon) in [
                ("rerun", "reload"),
                ("stop", "stop-run"),
                ("clear", "trash"),
                ("search", "search"),
                ("autoScroll", "follow-log"),
                ("wordWrap", "wrap-log"),
                ("collapse", "min"),
            ] {
                let selected = match key {
                    "autoScroll" => self.terminal(id).is_some_and(|v| v.read(cx).follow),
                    "wordWrap" => self.project.preferences.runner_wrap,
                    _ => false,
                };
                let enabled = key != "stop"
                    || self
                        .terminal(id)
                        .is_some_and(|v| v.read(cx).status.running());
                bar = bar.child(
                    row()
                        .id(format!("runner-{key}"))
                        .size(px(26.))
                        .rounded_md()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(if enabled { t.muted } else { t.tertiary })
                        .when(selected, |d| d.bg(t.active).text_color(t.accent))
                        .hover(move |s| s.bg(t.hover))
                        .tooltip(tip(self.runner(key), t))
                        .child(symbol(icon, 15.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !enabled {
                                return;
                            }
                            match key {
                                "stop" => this.stop_job(id, cx),
                                "rerun" => {
                                    if let Some(c) = this
                                        .chrome
                                        .docks
                                        .jobs
                                        .iter()
                                        .find(|j| j.id == id)
                                        .map(|j| j.def.clone())
                                    {
                                        if this
                                            .terminal(id)
                                            .is_some_and(|v| v.read(cx).status.running())
                                        {
                                            this.stop_job(id, cx);
                                            let epoch = this.epoch;
                                            cx.spawn(async move |this, cx| {
                                                for _ in 0..100 {
                                                    cx.background_executor()
                                                        .timer(std::time::Duration::from_millis(60))
                                                        .await;
                                                    if this
                                                        .update(cx, |this, cx| {
                                                            if this.epoch != epoch
                                                                || this.terminal(id).is_none()
                                                            {
                                                                return true;
                                                            }
                                                            if this.terminal(id).is_some_and(|t| {
                                                                t.read(cx).status.running()
                                                            }) {
                                                                return false;
                                                            }
                                                            this.chrome.commands.last = None;
                                                            this.run_command(c.clone(), cx);
                                                            true
                                                        })
                                                        .unwrap_or(true)
                                                    {
                                                        return;
                                                    }
                                                }
                                            })
                                            .detach();
                                        } else {
                                            this.chrome.commands.last = None;
                                            this.run_command(c, cx);
                                        }
                                    }
                                }
                                "wordWrap" => {
                                    let wrap = !this.project.preferences.runner_wrap;
                                    this.project.preferences.runner_wrap = wrap;
                                    for j in &this.chrome.docks.jobs {
                                        if let Some(term) = this.terminal(j.id) {
                                            term.update(cx, |v, cx| {
                                                v.runner_wrap = Some(wrap);
                                                cx.notify()
                                            });
                                        }
                                    }
                                    this.changed(cx);
                                }
                                "autoScroll" => {
                                    if let Some(term) = this.terminal(id) {
                                        term.update(cx, |v, cx| v.toggle_follow(cx));
                                    }
                                }
                                "search" | "clear" => {
                                    this.focus_job(id, cx);
                                    if let Some(term) = this.terminal(id) {
                                        term.update(cx, |v, cx| {
                                            if key == "search" {
                                                v.find_output(cx)
                                            } else {
                                                v.clear_output(cx)
                                            }
                                        });
                                    }
                                }
                                "collapse" => this.chrome.docks.toggle(1),
                                _ => return,
                            }
                            cx.notify()
                        })),
                );
            }
        } else {
            bar = bar.child(
                button(t, "runner-collapse", symbol("min", 15.), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.chrome.docks.toggle(1);
                        cx.notify()
                    },
                )),
            );
        }
        bar
    }
}

pub(super) async fn smoke(
    view: &Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    use std::time::Duration;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dunce::canonicalize(tmp.path()).map_err(|e| e.to_string())?;
    let pause = || Duration::from_millis(160);
    view.update(cx, |this, cx| {
        this.switch(root.clone(), cx);
        this.action(crate::style::Command::Settings, cx);
        this.select_settings_section("quickCommands", cx);
    });
    cx.background_executor().timer(pause()).await;
    view.update(cx, |this, cx| this.edit_command(None, cx));
    cx.background_executor().timer(pause()).await;
    view.update(cx, |this, cx| {
        if let Some(Popup::Edit { label, body, .. }) = &this.chrome.commands.popup {
            label.update(cx, |v, cx| v.set("冒烟测试", cx));
            body.update(cx, |v, cx| {
                v.set(
                    "Write-Output 'GPUI_RUN_OK'\nSet-Content -Path result.txt -Value 'ok'",
                    cx,
                )
            });
        }
    });
    cx.background_executor().timer(pause()).await;
    window
        .update(cx, |_, w, cx| {
            assert!(w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-s").expect("ctrl-s"), cx));
        })
        .map_err(|e| e.to_string())?;
    let items = load(&root, &[])?;
    if items.len() != 1 || !items[0].command.contains('\n') {
        return Err(view.update(cx, |this, _| format!(
            "save form: count={}, project={}, editing={}, error={:?}",
            items.len(), this.project.root == root,
            matches!(this.chrome.commands.popup, Some(Popup::Edit { .. })),
            this.chrome.commands.error
        )));
    }
    view.update(cx, |this, cx| {
        let query = &this.tools.command_filter;
        query.update(cx, |input, cx| input.set("冒烟 gpui_run", cx));
        assert_eq!(this.filtered_commands(query, cx), items);
        query.update(cx, |input, cx| input.set("no such command", cx));
        assert!(this.filtered_commands(query, cx).is_empty());
    });
    cx.background_executor().timer(pause()).await;
    view.update(cx, |this, cx| {
        this.tools.command_filter.update(cx, |input, cx| input.set("", cx));
        this.reload_commands();
        assert_eq!(this.chrome.commands.items, items);
    });
    cx.background_executor().timer(pause()).await;
    view.update(cx, |this, cx| {
        this.action(crate::style::Command::Settings, cx);
        this.show_commands(cx);
    });
    println!("COMMAND_SETTINGS_OK");
    // 单条命令没有搜索框，等待工作台获得焦点再发送 Enter。
    let mut focused = false;
    for _ in 0..60 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        focused = window
            .update(cx, |_, w, cx| {
                let this = view.read(cx);
                matches!(&this.chrome.commands.popup, Some(Popup::List(_)))
                    && this.focus.is_focused(w)
            })
            .map_err(|e| e.to_string())?;
        if focused {
            break;
        }
    }
    if !focused {
        return Err("command picker focus timeout".into());
    }
    window
        .update(cx, |_, w, cx| {
            assert!(w.dispatch_keystroke(gpui::Keystroke::parse("enter").expect("enter"), cx));
        })
        .map_err(|e| e.to_string())?;
    if view.update(cx, |this, _| {
        this.chrome.commands.popup.is_some()
            || this.project.preferences.selected_command != items[0].id
    }) {
        return Err("Enter did not select the command".into());
    }
    if root.join("result.txt").exists()
        || view.update(cx, |this, _| !this.chrome.docks.jobs.is_empty())
    {
        return Err("selection ran command".into());
    }
    view.update(cx, |this, cx| this.show_commands(cx));
    cx.background_executor().timer(pause()).await;
    window.update(cx, |_, w, cx| crate::smoke::keys(w, cx, &["ctrl-enter"]))
        .map_err(|e| e.to_string())?;
    for _ in 0..200 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if view.update(cx, |this, cx| {
            this.active_terminal().is_some_and(|v| {
                v.read(cx).status == Status::Exited(0) && v.read(cx).contains_output("GPUI_RUN_OK")
            })
        }) {
            break;
        }
    }
    if !root.join("result.txt").is_file()
        || !view.update(cx, |this, cx| {
            this.active_terminal().is_some_and(|v| {
                v.read(cx).status == Status::Exited(0) && v.read(cx).contains_output("GPUI_RUN_OK")
            })
        })
    {
        return Err("runner output/exit".into());
    }
    let adjacent = root.join("second");
    fs::create_dir(&adjacent).map_err(|e| e.to_string())?;
    view.update(cx, |this, cx| this.switch(adjacent, cx));
    cx.background_executor().timer(pause()).await;
    view.update(cx, |this, cx| {
        assert!(this.chrome.docks.jobs.is_empty());
        this.switch(root.clone(), cx);
        assert_eq!(this.chrome.docks.jobs.len(), 1);
        assert_eq!(this.project.preferences.selected_command, items[0].id);
        this.run_command(items[0].clone(), cx);
        assert_eq!(this.chrome.docks.jobs.len(), 1);
        assert_eq!(this.chrome.docks.serial, 2);
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if view.update(cx, |this, cx| {
            this.active_terminal()
                .is_some_and(|t| t.read(cx).status == Status::Exited(0))
        }) {
            break;
        }
    }
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    view.update(cx, |this, cx| {
        this.edit_command(None, cx);
        if let Some(Popup::Edit { label, body, .. }) = &this.chrome.commands.popup {
            label.update(cx, |v, cx| v.set("stop", cx));
            body.update(cx, |v, cx| v.set("Start-Sleep -Seconds 60", cx));
        }
        this.save_command(cx);
        this.run_command(this.selected_command().expect("selection").clone(), cx);
    });
    cx.background_executor()
        .timer(Duration::from_millis(500))
        .await;
    let id = view.update(cx, |this, cx| {
        assert_eq!(this.chrome.docks.jobs.len(), 2);
        let id = this.chrome.docks.jobs[1].id;
        this.run_command(this.selected_command().expect("active command").clone(), cx);
        assert_eq!(this.chrome.docks.jobs.len(), 2);
        assert_eq!(this.chrome.docks.session[1], Some(id));
        this.chrome.docks.toggle(1);
        this.chrome.docks.toggle(1);
        this.stop_job(id, cx);
        id
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
        if view.update(cx, |this, cx| {
            this.terminal(id)
                .is_some_and(|t| !t.read(cx).status.running())
        }) {
            break;
        }
    }
    view.update(cx, |this, cx| {
        assert!(this
            .terminal(id)
            .is_some_and(|t| !t.read(cx).status.running()));
        this.close_job(id, cx);
        let first = this.chrome.docks.jobs[0].id;
        this.focus_job(first, cx);
        assert!(this
            .active_terminal()
            .is_some_and(|t| t.read(cx).contains_output("GPUI_RUN_OK")));
        this.close_job(first, cx);
        this.show_commands(cx);
        let Some(Popup::List(query)) = this.chrome.commands.popup.clone() else {
            panic!("command list");
        };
        query.update(cx, |q, cx| q.set("s", cx));
    });
    for delete in [false, true] {
        cx.background_executor().timer(pause()).await;
        view.update(cx, |this, cx| {
            assert!(this.results(cx).len() >= 2);
            this.chrome.commands.index = 1;
            if delete {
                this.chrome
                    .commands
                    .open_dialog(Popup::Delete(items[0].clone()));
                cx.notify();
            } else {
                this.edit_command(Some(items[0].clone()), cx);
            }
        });
        cx.background_executor().timer(pause()).await;
        window.update(cx, |_, w, cx| {
            assert!(w.dispatch_keystroke(gpui::Keystroke::parse("escape").expect("escape"), cx));
            let Some(Popup::List(query)) = &view.read(cx).chrome.commands.popup else {
                panic!("cancel should restore command list");
            };
            assert_eq!(query.read(cx).text(), "s");
            assert_eq!(view.read(cx).chrome.commands.index, 1);
        }).map_err(|e| e.to_string())?;
    }
    println!("COMMAND_BACK_OK edit delete query");
    let before = load(&root, &[])?;
    let project = project_file(&root.to_string_lossy())?;
    let lock = command_lock(&project)?;
    view.update(cx, |this, cx| {
        this.chrome
            .commands
            .open_dialog(Popup::Delete(items[0].clone()));
        this.save_command(cx);
        assert!(this.chrome.commands.error.is_some());
        assert!(matches!(this.chrome.commands.popup, Some(Popup::Delete(_))));
    });
    drop(lock);
    assert_eq!(load(&root, &[])?, before);
    let mut external = before.clone();
    external[0].label.push('!');
    write_file(&project, &external)?;
    view.update(cx, |this, cx| {
        this.save_command(cx);
        assert_eq!(this.chrome.commands.error, Some(this.qc("projectChanged")));
        assert_eq!(this.chrome.commands.items, before);
    });
    assert_eq!(load(&root, &[])?, external);
    write_file(&project, &before)?;
    cx.background_executor().timer(pause()).await;
    window
        .update(cx, |_, w, cx| {
            w.dispatch_event(
                gpui::PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("enter").expect("enter"),
                    is_held: true,
                    prefer_character_input: false,
                }),
                cx,
            );
            assert!(matches!(
                view.read(cx).chrome.commands.popup,
                Some(Popup::Delete(_))
            ));
            crate::smoke::keys(w, cx, &["enter"]);
            let this = view.read(cx);
            assert!(this.chrome.commands.popup.is_none());
            assert!(this.chrome.commands.error.is_none());
            assert_eq!(this.project.preferences.selected_command, before[1].id);
        })
        .map_err(|e| e.to_string())?;
    assert_eq!(load(&root, &[])?, before[1..]);
    view.update(cx, |this, cx| {
        this.reload_commands();
        this.chrome.commands.open_dialog(Popup::Delete(before[1].clone()));
        this.save_command(cx);
        assert!(this.project.preferences.selected_command.is_empty());
        assert!(this.selected_command().is_none());
    });
    assert!(load(&root, &[])?.is_empty());
    println!("COMMAND_CONFLICT_OK lock external retry");
    // 文件格式允许旧提示没有绑定。检测完成后也不能自动改绑或由快捷键绕过校验。
    let mut unbound = before[0].clone();
    unbound.action = "agent-prompt".into();
    unbound.agent_id = None;
    write_file(&project, &[unbound.clone()])?;
    view.update(cx, |this, cx| {
        this.reload_commands();
        this.edit_command(Some(unbound.clone()), cx);
        this.chrome.commands.dismiss();
        this.edit_command(Some(unbound.clone()), cx);
    });
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if view.update(cx, |this, _| this.chrome.commands.probe.is_none()) {
            break;
        }
    }
    cx.background_executor().timer(pause()).await;
    window
        .update(cx, |_, w, cx| {
            let state = &view.read(cx).chrome.commands;
            assert!(state.probe.is_none());
            assert!(
                matches!(&state.popup, Some(Popup::Edit { draft, installed, .. })
            if draft == &unbound && !installed.contains(&Agent::Cmd)
                && !installed.contains(&Agent::PowerShell))
            );
            crate::smoke::keys(w, cx, &["ctrl-s", "ctrl-enter"]);
            assert!(matches!(
                view.read(cx).chrome.commands.popup,
                Some(Popup::Edit { .. })
            ));
            crate::smoke::keys(w, cx, &["escape"]);
        })
        .map_err(|e| e.to_string())?;
    assert_eq!(load(&root, &[])?, vec![unbound]);
    println!("COMMAND_BINDING_OK reopen ctrl-s ctrl-enter");
    println!("QUICK_RUN_OK select save multiline exit stop tabs delete project-switch rerun");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_matches_command_schema_and_default_order() -> Result<(), String> {
        use Agent::*;
        let expected = [
            ("codex", Codex),
            ("claude", Claude),
            ("antigravity", Antigravity),
            ("opencode", OpenCode),
            ("qoder", Qoder),
            ("pi", Pi),
            ("grok", Grok),
        ];
        for (id, a) in expected {
            assert_eq!(command_id(a), Some(id));
            let item = CommandDefinition {
                id: id.into(),
                action: "agent-prompt".into(),
                agent_id: Some(id.into()),
                label: id.into(),
                command: "test".into(),
                append_enter: true,
            };
            assert_eq!(agent(&item), Some(a));
            validate(&[item])?;
        }
        for mask in 0..128 {
            let mut found = vec![Cmd, PowerShell];
            let wanted: Vec<_> = expected
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, (_, a))| *a)
                .collect();
            found.extend(wanted.iter().rev().copied());
            found.extend(wanted.iter().copied());
            assert_eq!(
                command_agents(crate::agent_panel::available(&found)),
                wanted
            );
        }
        Ok(())
    }

    #[test]
    fn unavailable_prompt_never_rebinds_silently() {
        let mut draft = CommandDefinition {
            id: "old".into(),
            action: "agent-prompt".into(),
            agent_id: None,
            label: "a".into(),
            command: "b".into(),
            append_enter: true,
        };
        refresh_binding(&mut draft, true, &[Agent::Claude]);
        assert_eq!(draft.agent_id, None);
        refresh_binding(&mut draft, false, &[]);
        assert_eq!(draft.agent_id, None);
        refresh_binding(&mut draft, false, &[Agent::Codex, Agent::Claude]);
        assert_eq!(agent(&draft), Some(Agent::Codex));
        for editing in [true, false] {
            refresh_binding(&mut draft, editing, &[Agent::Claude]);
            assert_eq!(agent(&draft), Some(Agent::Codex));
        }
    }

    #[test]
    fn native_writers_exclude_each_other() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let file = tmp.path().join(FILE_NAME);
        let guard = command_lock(&file)?;
        assert!(command_lock(&file).is_err());
        drop(guard);
        assert!(command_lock(&file).is_ok());
        Ok(())
    }

    #[test]
    fn original_file_roundtrip_and_legacy() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = tmp.path();
        let mut items = load(root, &["first".to_string()])?;
        items.push(CommandDefinition {
            id: "test".into(),
            action: "agent-prompt".into(),
            agent_id: Some("codex".into()),
            label: "中文".into(),
            command: "one\ntwo".into(),
            append_enter: false,
        });
        let file = project_file(&root.to_string_lossy())?;
        write_file(&file, &items)?;
        assert_eq!(load(root, &[])?, items);
        items.push(items[0].clone());
        assert!(write_file(&file, &items).is_err());
        assert_eq!(load(root, &[])?.len(), 2);
        fs::write(file, b"bad").map_err(|e| e.to_string())?;
        assert!(load(root, &[]).is_err());
        Ok(())
    }
    #[test]
    fn commands_are_isolated_by_project() -> Result<(), String> {
        let a = tempfile::tempdir().map_err(|e| e.to_string())?;
        let b = tempfile::tempdir().map_err(|e| e.to_string())?;
        let local = load(a.path(), &["pwd".into()])?;
        let first = project_file(&a.path().to_string_lossy())?;
        let second = project_file(&b.path().to_string_lossy())?;
        let _first_lock = command_lock(&first)?;
        let _second_lock = command_lock(&second)?;
        write_file(&first, &local)?;
        assert!(load(b.path(), &[])?.is_empty());
        write_file(&second, &load(b.path(), &["ls".into()])?)?;
        assert_eq!(load(a.path(), &[])?, local);
        Ok(())
    }
    #[test]
    fn script_and_lines() {
        let root = Path::new("root");
        let file = Path::new("root/脚本 a'b.py");
        assert_eq!(script(root, file, "cmd"), r#"python ".\脚本 a'b.py""#);
        assert_eq!(script(root, file, "git-bash"), r"python './脚本 a'\''b.py'");
        assert_eq!(
            script(root, file, "wsl:Ubuntu"),
            r"python './脚本 a'\''b.py'"
        );
        assert_eq!(script(root, file, "nushell"), r#"^python ".\\脚本 a'b.py""#);
        assert_eq!(flatten(" a \r\n  \nb \rc   "), "a; b; c");
        assert_eq!(
            script(Path::new("root"), Path::new("root/a b'c.py"), "powershell"),
            r"python '.\a b''c.py'"
        );
    }
}

pub(crate) fn legacy_commands() -> Result<Vec<CommandDefinition>, String> {
    let base = dirs_next::data_dir()
        .ok_or("APPDATA")?
        .join("com.krosna.desktop");
    let mut items =
        read_project_file(&base.join("global-quick-commands.json"))?.unwrap_or_default();
    let db = base.join("krosna.db");
    if db.try_exists().map_err(|e| e.to_string())? {
        use rusqlite::OptionalExtension;
        let conn =
            rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| e.to_string())?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key='quickCommands.terminalCommands'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(raw) = raw {
            for mut v in
                serde_json::from_str::<Vec<serde_json::Value>>(&raw).map_err(|e| e.to_string())?
            {
                if v["scope"]["type"] != "global" {
                    continue;
                }
                if let Some(o) = v.as_object_mut() {
                    o.remove("scope");
                }
                if let Ok(c) = serde_json::from_value::<CommandDefinition>(v) {
                    if validate(std::slice::from_ref(&c)).is_ok() && !items.contains(&c) {
                        items.push(c)
                    }
                }
            }
        }
    }
    Ok(items)
}

#[test]
fn picker_ranks_titles_and_abbreviations_without_fuzzy_script_matches() {
    let command = |label: &str, body: &str| CommandDefinition {
        id: label.into(),
        label: label.into(),
        command: body.into(),
        agent_id: None,
        action: "terminal-command".into(),
        append_enter: true,
    };
    let items = [
        command("Build frontend", "pnpm run build"),
        command("Build", "cargo build"),
        command("Run", "build from release"),
        command("测试后端", "cargo test"),
    ];
    let recent = |c: &CommandDefinition| if c.id == "Run" { 20 } else { 0 };
    assert_eq!(ranked_commands(&items, " ", recent)[0].id, "Run");
    assert_eq!(ranked_commands(&items, "BUILD", recent)[0].id, "Build");
    assert_eq!(
        ranked_commands(&items, "bfe", recent),
        vec![items[0].clone()]
    );
    assert_eq!(
        ranked_commands(&items, "测端 cargo", recent),
        vec![items[3].clone()]
    );
    assert!(ranked_commands(&items, "cgts", recent).is_empty());
}
