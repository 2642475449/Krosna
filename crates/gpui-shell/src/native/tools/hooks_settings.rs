use super::*;
use crate::{
    agent_paths::{user_path, AgentPath},
    qoder_config::qoder_user_config_root,
};
use serde_json::json;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
#[path = "hooks_view.rs"]
mod hooks_view;
#[path = "mcp_settings.rs"]
mod mcp;
#[derive(Default)]
pub(crate) struct State {
    sources: Vec<Source>,
    busy: bool,
    message: String,
    editor: Option<Editor>,
    editor_fade: crate::ui::motion::DialogFade<(Editor, Kind, PathBuf)>,
    agent: Option<Agent>,
    project: bool,
    event: Option<String>,
    expanded: [bool; 2],
    collapsed_matches: [bool; 2],
    detail: Option<(usize, usize)>,
}
impl State {
    pub(crate) fn editor_open(&self) -> bool {
        self.editor.is_some()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Edit,
    Delete,
    Migrate(usize),
}
#[derive(Clone)]
struct Editor {
    index: usize,
    existing: Option<Entry>,
    operation: Operation,
    fields: Vec<Entity<Input>>,
    error: String,
}
#[derive(Clone)]
struct Source {
    path: PathBuf,
    user: bool,
    agent: Agent,
    kind: Kind,
    raw: Option<String>,
    entries: Vec<Entry>,
    error: String,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Hook,
    Plugin,
    Mcp(&'static str),
    Toml,
}
#[derive(Clone)]
struct Entry {
    name: String,
    value: Value,
    pointer: String,
    managed: bool,
}
fn hook_matches(entry: &Entry, path: &Path, event: Option<&str>, query: &str) -> bool {
    event.is_none_or(|name| entry.name == name)
        && (query.is_empty()
            || format!(
                "{} {} {} {}",
                entry.name,
                entry.value,
                path.display(),
                entry.value["command"].as_str().unwrap_or_default()
            )
            .to_lowercase()
            .contains(query))
}
fn collect_hooks(v: &Value, ptr: &str, event: &str, out: &mut Vec<Entry>) {
    if let Some(list) = v.as_array() {
        for (i, e) in list.iter().enumerate() {
            let p = format!("{ptr}/{i}");
            let name = e["event"].as_str().unwrap_or(event);
            if e.get("hooks").is_some() {
                let start = out.len();
                collect_hooks(&e["hooks"], &format!("{p}/hooks"), name, out);
                // 继承注册组条件，仅用于展示和搜索。写回仍按原文的 JSON 指针定位。
                for entry in &mut out[start..] {
                    if let Some(matcher) = e.get("matcher") {
                        if entry.value.get("matcher").is_none() {
                            entry.value["matcher"] = matcher.clone();
                        }
                    }
                    if e["enabled"] == false || e["disabled"] == true {
                        entry.value["enabled"] = json!(false);
                    }
                }
            } else if e.is_object() {
                let managed = e["command"].as_str().is_some_and(|c| {
                    c.contains("krosna-agent-hook.cjs") || c.contains("krosna-hook.cjs")
                });
                out.push(Entry {
                    name: name.into(),
                    value: e.clone(),
                    pointer: p,
                    managed,
                });
            }
        }
    } else if let Some(map) = v.as_object() {
        for (k, e) in map {
            collect_hooks(
                e,
                &format!("{ptr}/{}", k.replace('~', "~0").replace('/', "~1")),
                k,
                out,
            );
        }
    }
}
fn parse(raw: &str, kind: Kind) -> Result<Vec<Entry>, String> {
    if kind == Kind::Toml {
        return mcp::parse_toml(raw);
    }
    let mut out = vec![];
    let doc = json_doc(raw)?;
    match kind {
        Kind::Hook => {
            for k in ["hooks", "groups"] {
                collect_hooks(&doc[k], &format!("/{k}"), k, &mut out);
            }
        }
        Kind::Mcp(key) => {
            if let Some(map) = doc.get(key) {
                for (name, value) in map.as_object().ok_or("invalid")? {
                    out.push(Entry {
                        name: name.clone(),
                        value: value.clone(),
                        pointer: String::new(),
                        managed: false,
                    });
                }
            }
        }
        _ => {}
    }
    Ok(out)
}
fn json_doc(raw: &str) -> Result<Value, String> {
    let raw = raw.trim_start_matches('\u{feff}').trim();
    if raw.is_empty() {
        return Ok(json!({}));
    }
    let v: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("invalid".into());
    }
    Ok(v)
}
fn scan(root: &Path) -> Vec<Source> {
    use Agent::*;
    use Kind::*;
    let mut sources = vec![];
    let mut push = |path: PathBuf, user, agent, kind| {
        let mut s = Source {
            path,
            user,
            agent,
            kind,
            raw: None,
            entries: vec![],
            error: String::new(),
        };
        match fs::read_to_string(&s.path) {
            Ok(raw) => {
                if kind == Plugin {
                    let name = s
                        .path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    s.entries.push(Entry {
                        managed: name == "krosna-agent-status.js",
                        name,
                        value: Value::Null,
                        pointer: String::new(),
                    });
                } else {
                    match parse(&raw, kind) {
                        Ok(entries) => s.entries = entries,
                        Err(e) => s.error = e,
                    }
                }
                s.raw = Some(raw);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => s.error = e.to_string(),
        }
        sources.push(s);
    };
    for user in [true, false] {
        let base = |a, p: &str| {
            if user {
                user_path(a).ok()
            } else {
                Some(root.join(p))
            }
        };
        if let Some(dir) = base(AgentPath::Claude, ".claude") {
            push(dir.join("settings.json"), user, Claude, Hook);
            if dir.join("settings.local.json").exists() {
                push(dir.join("settings.local.json"), user, Claude, Hook)
            }
        }
        if let Some(dir) = base(AgentPath::Codex, ".codex") {
            push(dir.join("hooks.json"), user, Codex, Hook);
            push(dir.join("config.toml"), user, Codex, Toml);
        }
        if let Some(dir) = if user {
            qoder_user_config_root().ok()
        } else {
            Some(root.join(".qoder"))
        } {
            push(dir.join("settings.json"), user, Qoder, Hook);
            if user {
                push(dir.join("settings.json"), true, Qoder, Mcp("mcpServers"))
            }
        }
        if let Some(dir) = base(AgentPath::Grok, ".grok") {
            let hooks = dir.join("hooks");
            push(hooks.join("krosna-agent-status.json"), user, Grok, Hook);
            for p in files(&hooks, &["json"]) {
                if !p.ends_with("krosna-agent-status.json") {
                    push(p, user, Grok, Hook)
                }
            }
        }
        if let Some(dir) = if user {
            dirs_next::home_dir()
        } else {
            Some(root.into())
        } {
            push(
                dir.join(if user {
                    ".gemini/config/hooks.json"
                } else {
                    ".agents/hooks.json"
                }),
                user,
                Antigravity,
                Hook,
            );
            push(
                dir.join(if user {
                    ".gemini/config/mcp_config.json"
                } else {
                    ".agents/mcp_config.json"
                }),
                user,
                Antigravity,
                Mcp("mcpServers"),
            );
        }
        for (a, ap, rel, sub) in [
            (OpenCode, AgentPath::OpenCode, ".opencode", "plugins"),
            (Pi, AgentPath::Pi, ".pi", "extensions"),
        ] {
            if let Some(dir) = base(ap, rel) {
                let plugins = dir.join(sub);
                push(plugins.join("krosna-agent-status.js"), user, a, Plugin);
                for p in files(&plugins, &["js", "ts", "mjs"]) {
                    if !p.ends_with("krosna-agent-status.js") {
                        push(p, user, a, Plugin)
                    }
                }
                if a == OpenCode {
                    let p = ["opencode.jsonc", "opencode.json"]
                        .iter()
                        .map(|n| dir.join(n))
                        .chain(
                            ["opencode.jsonc", "opencode.json"]
                                .iter()
                                .filter(|_| !user)
                                .map(|n| root.join(n)),
                        )
                        .find(|p| p.is_file())
                        .unwrap_or_else(|| dir.join("opencode.json"));
                    push(p, user, a, Mcp("mcp"));
                }
            }
        }
        if let Some(p) = if user {
            user_path(AgentPath::ClaudeState).ok()
        } else {
            Some(root.join(".mcp.json"))
        } {
            push(p, user, Claude, Mcp("mcpServers"))
        }
    }
    sources
}
fn files(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut list: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.contains(&e))
        })
        .collect();
    list.sort();
    list
}
// 仅匹配旧版实际生成的命令，不按路径子串删除用户脚本。
fn legacy_default(event: &str, action: &Value) -> bool {
    if !crate::agent_hooks::CLAUDE_EVENTS.contains(&event) {
        return false;
    }
    let Some(command) = action["command"]
        .as_str()
        .and_then(|s| s.strip_prefix("node "))
    else {
        return false;
    };
    let Some((path, arg)) = command.rsplit_once(' ') else {
        return false;
    };
    if path.contains([';', '&', '|', '\n', '\r']) {
        return false;
    }
    let path = path.trim_matches('"').replace('\\', "/");
    path.ends_with("/krosna-hook.cjs") && arg.eq_ignore_ascii_case(event)
}

fn migrate_defaults(project: &mut Value, global: &Value) -> usize {
    let Some(events) = project.get_mut("hooks").and_then(Value::as_object_mut) else {
        return 0;
    };
    let mut removed = 0;
    events.retain(|event, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let Some(replacements) = global["hooks"][event].as_array() else {
            return true;
        };
        let covered = replacements.iter().any(|g| {
            g["enabled"] != false
                && g["disabled"] != true
                && matches!(g["matcher"].as_str(), None | Some("" | "*"))
                && g["hooks"].as_array().is_some_and(|actions| {
                    actions.iter().any(|a| {
                        a["enabled"] != false
                            && a["disabled"] != true
                            && (legacy_default(event, a)
                                || a["command"].as_str().is_some_and(|c| {
                                    c.starts_with("node ")
                                        && c.ends_with("krosna-agent-hook.cjs\" claude")
                                }))
                    })
                })
        });
        if !covered {
            return true;
        }
        let before = groups.len();
        groups.retain_mut(|group| {
            let Some(actions) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let len = actions.len();
            actions.retain(|a| !legacy_default(event, a));
            removed += len - actions.len();
            len == 0 || !actions.is_empty()
        });
        before == 0 || !groups.is_empty()
    });
    removed
}

fn change(
    source: &Source,
    entry: Option<&Entry>,
    next: Option<(&str, &Value)>,
) -> Result<(), String> {
    let path = &source.path;
    if path.is_symlink() {
        return Err("changed".into());
    }
    if source.kind == Kind::Plugin {
        if next.is_some()
            || entry.is_none()
            || !path.is_file()
            || fs::read_to_string(path).as_ref().ok() != source.raw.as_ref()
        {
            return Err("changed".into());
        }
        return trash::delete(path).map_err(|e| e.to_string());
    }
    let raw = source.raw.as_deref().unwrap_or_default();
    let output = if source.kind == Kind::Toml {
        mcp::update_toml(raw, entry, next)?
    } else {
        let mut doc = json_doc(raw)?;
        match source.kind {
            Kind::Hook => {
                let (ptr, idx) = entry
                    .ok_or("invalid")?
                    .pointer
                    .rsplit_once('/')
                    .ok_or("invalid")?;
                let i: usize = idx.parse().map_err(|_| "invalid")?;
                let arr = doc
                    .pointer_mut(ptr)
                    .and_then(Value::as_array_mut)
                    .ok_or("invalid")?;
                if i >= arr.len() {
                    return Err("changed".into());
                }
                arr.remove(i);
            }
            Kind::Mcp(key) => {
                if doc.get(key).is_none() {
                    doc[key] = json!({})
                }
                let map = doc[key].as_object_mut().ok_or("invalid")?;
                if let Some(e) = entry {
                    map.remove(&e.name);
                }
                if let Some((name, value)) = next {
                    if map.contains_key(name) {
                        return Err("nameExists".into());
                    }
                    map.insert(name.into(), value.clone());
                }
            }
            _ => return Err("invalid".into()),
        }
        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n"
    };
    persist_config(source, output)
}

fn persist_config(source: &Source, output: String) -> Result<(), String> {
    let path = &source.path;
    let dir = path.parent().ok_or("invalid")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    tmp.write_all(output.as_bytes())
        .map_err(|e| e.to_string())?;
    if let Some(original) = &source.raw {
        if fs::read_to_string(path).as_ref().ok() != Some(original) {
            return Err("changed".into());
        }
        tmp.as_file()
            .set_permissions(fs::metadata(path).map_err(|e| e.to_string())?.permissions())
            .map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
    } else {
        tmp.persist_noclobber(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Workbench {
    pub(super) fn ext(&self, k: &str) -> String {
        let prefs = &self.labels["prefs"];
        for group in ["extAdmin", "mcpServers", "hooks"] {
            if let Some(s) = prefs[group][k].as_str() {
                return s.to_owned();
            }
        }
        k.into()
    }
    pub(crate) fn scan_extensions(&mut self, cx: &mut Context<Self>) {
        let placeholder = label(&self.labels["prefs"]["hooks"]["searchPlaceholder"]);
        self.tools.hook_filter.update(cx, |input, cx| {
            input.theme = self.theme;
            input.search_icon = true;
            input.height = Some(32.);
            input.placeholder = placeholder;
            cx.notify()
        });
        if self.tools.ext.editor.is_none() {
            self.extension_task(|_| Ok(String::new()), cx)
        }
    }
    fn extension_task(
        &mut self,
        task: impl FnOnce(&Path) -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.tools.ext.busy {
            return;
        }
        let root = self.project.root.clone();
        let epoch = self.epoch;
        self.tools.ext.busy = true;
        let job = cx.background_spawn(async move {
            let msg = task(&root);
            (scan(&root), msg)
        });
        cx.spawn(async move |this, cx| {
            let (sources, msg) = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.ext.busy = false;
                match msg {
                    Err(e) if this.tools.ext.editor.is_some() => {
                        let error = this.ext(&e);
                        if let Some(ed) = &mut this.tools.ext.editor {
                            ed.error = error;
                        }
                    }
                    result => {
                        this.tools.ext.detail = None;
                        this.tools.ext.event = None;
                        this.tools.ext.sources = sources;
                        this.tools.ext.editor = None;
                        this.tools.ext.message = match result {
                            Ok(s) => s,
                            Err(e) => this.ext(&e),
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub(crate) fn smoke_open_hook_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let state = &self.tools.ext;
        let Some(index) = state.sources.iter().position(|s| s.kind == Kind::Hook) else {
            return false;
        };
        if state.busy {
            return false;
        }
        self.edit_ext(index, None, Operation::Edit, w, cx);
        true
    }

    fn edit_ext(
        &mut self,
        index: usize,
        existing: Option<Entry>,
        operation: Operation,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tools.ext.busy {
            return;
        }
        let mut fields = vec![];
        if operation == Operation::Edit {
            let s = &self.tools.ext.sources[index];
            let name = existing
                .as_ref()
                .map(|e| e.name.as_str())
                .unwrap_or_default();
            let default = if s.kind == Kind::Mcp("mcp") {
                json!({"type":"local","command":[""]})
            } else {
                json!({"command":"","args":[]})
            };
            let value = existing.as_ref().map(|e| &e.value).unwrap_or(&default);
            let text = serde_json::to_string_pretty(value).unwrap_or_default();
            fields.push(cx.new(|cx| Input::new(self.theme, name, cx)));
            fields.push(cx.new(|cx| {
                let mut v = Input::multiline(self.theme, &text, cx);
                v.height = Some(156.);
                v.monospace = true;
                v
            }));
            fields[usize::from(existing.is_some())]
                .focus_handle(cx)
                .focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        self.tools.ext.editor = Some(Editor {
            index,
            existing,
            operation,
            fields,
            error: String::new(),
        });
        cx.notify()
    }
    fn save_ext(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = &self.tools.ext.editor else {
            return;
        };
        let source = self.tools.ext.sources[ed.index].clone();
        let entry = ed.existing.clone();
        let operation = ed.operation;
        let success = self.ext("migrationSuccess");
        let next = if operation != Operation::Edit {
            None
        } else {
            Some((
                ed.fields[0].read(cx).text().trim().to_owned(),
                ed.fields[1].read(cx).text(),
            ))
        };
        self.extension_task(
            move |root| {
                if !source.user {
                    let parent = source
                        .path
                        .ancestors()
                        .find(|p| p.exists())
                        .ok_or("changed")?;
                    let root = dunce::canonicalize(root).map_err(|e| e.to_string())?;
                    if !dunce::canonicalize(parent).is_ok_and(|p| p.starts_with(root)) {
                        return Err("changed".into());
                    }
                }
                if let Operation::Migrate(expected) = operation {
                    if source.user
                        || source.agent != Agent::Claude
                        || source.path != root.join(".claude/settings.json")
                        || source.path.is_symlink()
                        || crate::editor::dirty_file(&source.path)
                    {
                        return Err("changed".into());
                    }
                    let raw = source.raw.as_deref().ok_or("changed")?;
                    if fs::read_to_string(&source.path).as_deref().ok() != Some(raw) {
                        return Err("changed".into());
                    }
                    let global_path = user_path(AgentPath::Claude)?.join("settings.json");
                    if dunce::canonicalize(&global_path).ok()
                        == dunce::canonicalize(&source.path).ok()
                        || crate::editor::dirty_file(&global_path)
                    {
                        return Err("changed".into());
                    }
                    crate::agent_hooks::repair_agent_hook(Agent::Claude)?;
                    let global = fs::read_to_string(global_path).map_err(|e| e.to_string())?;
                    let mut doc = json_doc(raw)?;
                    let removed = migrate_defaults(&mut doc, &json_doc(&global)?);
                    if removed != expected {
                        return Err("changed".into());
                    }
                    persist_config(
                        &source,
                        serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n",
                    )?;
                    return Ok(success.replace("{{count}}", &removed.to_string()));
                }
                let next = if let Some((name, text)) = &next {
                    if name.is_empty() || name.chars().any(char::is_whitespace) {
                        return Err("nameRequired".into());
                    }
                    let value = json_doc(text)?;
                    mcp::validate(source.kind, &value)?;
                    Some((name.as_str(), value))
                } else {
                    None
                };
                change(
                    &source,
                    entry.as_ref(),
                    next.as_ref().map(|(name, value)| (*name, value)),
                )?;
                Ok(String::new())
            },
            cx,
        )
    }
    pub(crate) fn ext_key(
        &mut self,
        k: &gpui::Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let ed = self.tools.ext.editor.as_ref()?;
        if ed.fields.iter().any(|f| f.read(cx).composing()) {
            return Some(false);
        }
        match k.key.as_str() {
            "escape" => {
                if !self.tools.ext.busy {
                    self.tools.ext.editor = None;
                    self.focus.focus(w, cx);
                    cx.notify();
                }
            }
            "tab" if !ed.fields.is_empty() => ed.fields
                [usize::from(ed.fields[0].focus_handle(cx).is_focused(w))]
            .focus_handle(cx)
            .focus(w, cx),
            _ => return Some(false),
        }
        Some(true)
    }
    pub(crate) fn ext_modal(
        &mut self,
        w: &Window,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let state = &mut self.tools.ext;
        if self.tools.page != Some(crate::style::Command::Settings) {
            state.editor_fade = Default::default();
            return None;
        }
        let view = state.editor.as_ref().and_then(|ed| {
            let source = state.sources.get(ed.index)?;
            Some((ed.clone(), source.kind, source.path.clone()))
        });
        state.editor_fade.update(view, w, cx.reduce_motion());
        self.tools
            .ext
            .editor_fade
            .render(|(ed, kind, path)| self.ext_dialog(ed, *kind, path, width, height, cx))
    }

    fn ext_dialog(
        &self,
        ed: &Editor,
        kind: Kind,
        path: &Path,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        use crate::ui::{modal_backdrop, modal_footer, modal_header, modal_shell};
        use gpui::MouseButton;
        let state = &self.tools.ext;
        let t = self.theme;
        let title = if matches!(ed.operation, Operation::Migrate(_)) {
            "migrationTitle"
        } else if ed.operation == Operation::Delete {
            if matches!(kind, Kind::Hook | Kind::Plugin) {
                "deleteHook"
            } else {
                "confirmDeleteTitle"
            }
        } else if ed.existing.is_some() {
            "editServer"
        } else {
            "addServer"
        };
        let mut body = column().p_5().gap_2().id("ext-content").overflow_y_scroll();
        if let Operation::Migrate(count) = ed.operation {
            body = body
                .child(
                    self.ext("migrationDesc")
                        .replace("{{count}}", &count.to_string()),
                )
                .child(path.display().to_string());
        } else if ed.operation == Operation::Delete {
            if let Some(e) = &ed.existing {
                body = body
                    .child(e.name.clone())
                    .child(path.display().to_string())
                    .when(kind == Kind::Hook, |d| d.child(e.value.to_string()))
                    .when(e.managed, |d| d.child(self.ext("defaultHookNotice")));
            }
        } else {
            body = body
                .child(self.ext("serverName"))
                .child(ed.fields[0].clone())
                .child(self.ext("config"))
                .child(ed.fields[1].clone());
        }
        if !ed.error.is_empty() {
            body = body.child(ed.error.clone())
        }
        let cancel = button(t, "ext-cancel", self.ext("cancel"), false).on_click(cx.listener(
            |this, _, w, cx| {
                if !this.tools.ext.busy {
                    this.tools.ext.editor = None;
                    this.focus.focus(w, cx);
                    cx.notify()
                }
            },
        ));
        let accept = crate::ui::button_state(
            t,
            "ext-save",
            if ed.operation == Operation::Delete {
                crate::ui::ButtonVariant::DangerSolid
            } else {
                crate::ui::ButtonVariant::Primary
            },
            crate::ui::ControlSize::Regular,
            state.busy,
            crate::ui::row_gap()
                .when(state.busy, |d| {
                    d.child(crate::ui::rotating_icon(
                        gpui::svg()
                            .data(include_bytes!("../voice/loading.svg").as_slice())
                            .size(px(12.))
                            .text_color(t.tertiary),
                    ))
                })
                .child(self.ext(if state.busy {
                    "checking"
                } else if matches!(ed.operation, Operation::Migrate(_)) {
                    "migrateToGlobal"
                } else if ed.operation == Operation::Delete {
                    "confirmDelete"
                } else {
                    "save"
                })),
        )
        .when(!state.busy, |d| {
            d.on_click(cx.listener(|this, _, _, cx| this.save_ext(cx)))
        });
        let shell = modal_shell(t, (width - 32.).clamp(220., 580.))
            .relative()
            .flex()
            .flex_col()
            .max_h(px((height - 32.).max(190.)))
            .child(
                modal_header(t)
                    .h(px(48.))
                    .flex_none()
                    .child(self.ext(title)),
            )
            .child(body)
            .child(
                modal_footer(t)
                    .flex_none()
                    .justify_end()
                    .child(cancel)
                    .child(accept),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        modal_backdrop()
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| {
                    cx.stop_propagation();
                    if !this.tools.ext.busy {
                        this.tools.ext.editor = None;
                        this.focus.focus(w, cx);
                        cx.notify()
                    }
                }),
            )
            .child(shell)
    }
    fn open_extension_file(&mut self, path: &PathBuf, cx: &mut Context<Self>) {
        if crate::model::inside(&self.project.root, &path).is_ok() {
            self.file(path.clone(), cx)
        } else {
            #[cfg(windows)]
            if std::process::Command::new(
                PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default())
                    .join("System32/notepad.exe"),
            )
            .arg(path)
            .spawn()
            .is_ok()
            {
                return;
            }
            cx.reveal_path(path);
        }
    }
    pub(super) fn mcp_page(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools.ext;
        let mut page = column().gap_4();
        let refresh = button(
            t,
            "refresh-ext",
            self.ext(if state.busy {
                "checking"
            } else {
                "refreshList"
            }),
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| this.scan_extensions(cx)));
        page = page.child(row().child(refresh));
        if !state.message.is_empty() {
            page = page.child(state.message.clone())
        }
        for (i, s) in state.sources.iter().enumerate() {
            if matches!(s.kind, Kind::Hook | Kind::Plugin) {
                continue;
            }
            let mut controls = row();
            let path = s.path.clone();
            if s.raw.is_some() {
                controls = controls.child(
                    button(t, ("open-ext", i), self.ext("openConfigFile"), false).on_click(
                        cx.listener(move |this, _, _, cx| this.open_extension_file(&path, cx)),
                    ),
                );
            }
            let agent = s.agent;
            if s.error.is_empty() {
                controls = controls.child(
                    button(t, ("new-ext", i), self.ext("addServer"), false).on_click(cx.listener(
                        move |this, _, w, cx| this.edit_ext(i, None, Operation::Edit, w, cx),
                    )),
                );
            }
            let scope = self.ext(if s.user { "user" } else { "project" });
            let status = if !s.error.is_empty() {
                self.ext(&s.error)
            } else if s.entries.is_empty() {
                self.ext("notSet")
            } else {
                self.ext("configured")
            };
            let mut group = block(t, format!("{} · {} · {}", agent.name(), scope, status)).child(
                item(t, s.path.display().to_string(), String::new(), controls),
            );
            for (j, e) in s.entries.iter().enumerate() {
                let id = i * 100000 + j;
                let name = e.name.clone();
                let mut actions = row();
                let desc = {
                    let edit = e.clone();
                    let probe = e.clone();
                    let pass = self.ext("basicPassed");
                    let fail = self.ext("basicFailed");
                    actions = actions
                        .child(
                            button(t, ("test-ext", id), self.ext("testServer"), false).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    let e = probe.clone();
                                    let (ok, err) = (pass.clone(), fail.clone());
                                    this.extension_task(
                                        move |root| {
                                            Ok(format!(
                                                "{} · {}",
                                                e.name,
                                                if mcp::probe(root, &e.value) { ok } else { err }
                                            ))
                                        },
                                        cx,
                                    )
                                }),
                            ),
                        )
                        .child(
                            button(t, ("edit-ext", id), self.ext("editServer"), false).on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.edit_ext(i, Some(edit.clone()), Operation::Edit, w, cx)
                                }),
                            ),
                        );
                    let (kind, target) = mcp::target(&e.value);
                    format!("{kind} · {target}")
                };
                {
                    let entry = e.clone();
                    actions = actions.child(
                        button(t, ("del-ext", id), self.ext("confirmDelete"), false).on_click(
                            cx.listener(move |this, _, w, cx| {
                                this.edit_ext(i, Some(entry.clone()), Operation::Delete, w, cx)
                            }),
                        ),
                    );
                }
                group = group.child(item(t, name, desc, actions));
            }
            page = page.child(group);
        }
        page
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_preserves_custom_actions_and_uncovered_events() {
        let mut project = json!({"hooks":{"Stop":[{"hooks":[{"command":"node /hooks/krosna-hook.cjs stop"},{"command":"echo custom"}]}],"SessionEnd":[{"hooks":[{"command":"node /hooks/krosna-hook.cjs sessionend"}]}]}});
        let global = json!({"hooks":{"Stop":[{"hooks":[{"command":"node \"/hooks/krosna-agent-hook.cjs\" claude"}]}]}});
        assert_eq!(migrate_defaults(&mut project, &global), 1);
        assert_eq!(
            project["hooks"]["Stop"][0]["hooks"],
            json!([{"command":"echo custom"}])
        );
        assert!(project["hooks"]["SessionEnd"].is_array());
        assert_eq!(migrate_defaults(&mut project, &global), 0);
    }
    #[test]
    fn hook_filters_include_group_conditions_and_disabled_state() {
        let raw = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","enabled":false,"hooks":[{"command":"echo demo"}]}]}}"#;
        let entries = parse(raw, Kind::Hook).expect("parse");
        let e = &entries[0];
        assert_eq!(e.value["enabled"], false);
        let path = Path::new("MyProject/settings.json");
        assert!(hook_matches(e, path, Some("PreToolUse"), "bash"));
        assert!(hook_matches(e, path, None, "myproject"));
        assert!(!hook_matches(e, path, Some("Stop"), "demo"));
        assert!(!hook_matches(e, path, None, "missing"));
    }
    #[test]
    fn nested_commands() {
        let raw = r#"{"hooks":{"Stop":[{"hooks":[{"command":"node krosna-agent-hook.cjs"},{"command":"other"}]}]}}"#;
        let hooks = parse(raw, Kind::Hook).expect("hooks");
        assert!(hooks[0].managed && !hooks[1].managed);
        assert_eq!(hooks[1].pointer, "/hooks/Stop/0/hooks/1");
    }
    #[test]
    fn json_server_roundtrip() {
        let dir = tempfile::tempdir().expect("temp");
        let root = dir.path();
        let path = root.join(".mcp.json");
        fs::write(&path, r#"{"x":42}"#).expect("write");
        let source = Source {
            path: path.clone(),
            agent: Agent::Claude,
            user: false,
            kind: Kind::Mcp("mcpServers"),
            raw: fs::read_to_string(&path).ok(),
            entries: vec![],
            error: String::new(),
        };
        change(&source, None, Some(("a", &json!({"command":"node"})))).expect("add");
        let v = json_doc(&fs::read_to_string(path).expect("read")).expect("config");
        assert_eq!(v["x"], 42);
        assert_eq!(v["mcpServers"]["a"]["command"], "node");
        assert!(change(&source, None, None).is_err());
    }
}
