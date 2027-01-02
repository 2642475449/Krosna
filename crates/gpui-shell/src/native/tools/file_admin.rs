use super::*;
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
#[path = "data_privacy.rs"]
mod data_privacy;
#[path = "skills_settings.rs"]
mod library;
use crate::skills::{SkillAgent, SkillInfo, SkillScope};
const PAGES_FILES: [&str; 4] = ["skills", "commands", "claudeMd", "dataPrivacy"];
const SKILLS: [&str; 3] = [".agents/skills", ".claude/skills", ".codex/skills"];
const COMMANDS_DIR: [&str; 2] = [".claude/commands", ".opencode/commands"];

struct Entry {
    skill: Option<SkillInfo>,
    user: bool,
    path: PathBuf,
    details: String,
    name: String,
    preview: String,
    exists: bool,
}
#[derive(Default)]
pub(crate) struct FileAdmin {
    pub(crate) section: String,
    entries: Vec<Entry>,
    library: library::Library,
    usage: Option<data_privacy::Usage>,
    imports: data_privacy::Imports,
    pub(crate) privacy_scroll: gpui::ScrollHandle,
    busy: bool,
    generation: u64,
    error: String,
    scope: usize,
    selected: Option<PathBuf>,
    delete: Option<PathBuf>,
    cleanup: Option<u64>,
    allowed: HashSet<PathBuf>,
}
enum FileAction {
    Scan,
    Install(crate::skills::SkillInstallRequest),
    Toggle(Box<SkillInfo>),
    Create(PathBuf, String),
    Delete(PathBuf),
    Clean(u64),
}

fn metadata(text: &str) -> (String, String) {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next() != Some("---") {
        return Default::default();
    }
    let mut name = String::new();
    let mut desc = String::new();
    let mut multiline = false;
    for line in lines {
        if line.trim_end() == "---" {
            return (name, desc);
        }
        if multiline && line.starts_with(' ') {
            if !desc.is_empty() {
                desc.push(' ');
            }
            desc.push_str(line.trim());
            continue;
        }
        multiline = false;
        if let Some((key, val)) = line.split_once(':') {
            let value = val.trim().trim_matches(['\'', '"']);
            match key {
                "name" => name = value.to_owned(),
                "description" if value.starts_with(['|', '>']) => multiline = true,
                "description" => desc = value.to_owned(),
                _ => (),
            }
        }
    }
    Default::default()
}

fn checked(root: &Path, path: &Path) -> io::Result<()> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| io::ErrorKind::PermissionDenied)?;
    let mut dir = root.to_path_buf();
    for part in relative.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_symlink() || !dunce::canonicalize(&dir)?.starts_with(root) => {
                return Err(io::ErrorKind::PermissionDenied.into())
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => (),
        }
    }
    Ok(())
}

fn read_entry(user: bool, path: PathBuf) -> io::Result<Entry> {
    let mut name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let mut details = String::new();
    let mut preview = String::new();
    let exists = path.try_exists()?;
    if exists {
        let file = fs::File::open(&path)?;
        let stat = file.metadata()?;
        let modified: chrono::DateTime<chrono::Local> = stat.modified()?.into();
        details = format!("{} B · {}", stat.len(), modified.format("%Y-%m-%d %H:%M"));
        let mut buf = Vec::new();
        file.take(32768).read_to_end(&mut buf)?;
        let text = String::from_utf8_lossy(&buf);
        let (title, description) = metadata(&text);
        if name == "SKILL.md" {
            name = if title.is_empty() {
                path.parent()
                    .and_then(Path::file_name)
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                title
            };
        }
        if !description.trim().is_empty() && name != "AGENTS.md" && name != "CLAUDE.md" {
            details = description.trim().chars().take(240).collect()
        }
        preview = text.chars().take(1200).collect();
        if stat.len() > preview.len() as u64 {
            preview.push('…')
        }
    }
    Ok(Entry {
        skill: None,
        user,
        path,
        name,
        details,
        preview,
        exists,
    })
}

fn scan(root: &Path, user: bool, key: &str) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    if key == "claudeMd" {
        let paths: &[&str] = if user {
            &[".claude/CLAUDE.md", ".codex/AGENTS.md", ".gemini/GEMINI.md"]
        } else {
            &[
                "AGENTS.md",
                "AGENTS.local.md",
                "CLAUDE.md",
                ".claude/CLAUDE.md",
                "GEMINI.md",
            ]
        };
        for name in paths {
            let path = root.join(name);
            if checked(root, &path).is_ok() {
                entries.push(read_entry(user, path)?)
            }
        }
    } else {
        let skills = key == "skills";
        let dirs: &[&str] = if skills { &SKILLS } else { &COMMANDS_DIR };
        let mut stack: Vec<_> = dirs.iter().map(|p| root.join(p)).collect();
        while let Some(dir) = stack.pop() {
            if checked(root, &dir).is_err() || !dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&dir)? {
                let path = entry?.path();
                if checked(root, &path).is_err() {
                    continue;
                }
                if path.is_dir() && (!skills || !path.join("SKILL.md").is_file()) {
                    if path.components().count() < root.components().count() + 10 {
                        stack.push(path)
                    }
                    continue;
                }
                let path = if skills { path.join("SKILL.md") } else { path };
                if path.extension().is_some_and(|v| v == "md")
                    && path.is_file()
                    && checked(root, &path).is_ok()
                {
                    entries.push(read_entry(user, path)?)
                }
            }
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

fn create(path: &Path, template: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    fs::File::create_new(path)?.write_all(template.as_bytes())
}

impl Workbench {
    // 只允许显式打开过的用户配置文件在项目之外使用编辑器。
    pub(crate) fn editor_file_root(&self, file: &Path) -> PathBuf {
        if self.standalone || self.tools.files_admin.allowed.contains(file) {
            if let Some(dir) = file.parent() {
                return dir.to_path_buf();
            }
        }
        self.project.root.clone()
    }

    pub(crate) fn sync_file_admin(&mut self, cx: &mut Context<Self>) {
        let section = self.current_settings_key(cx);
        if !PAGES_FILES.contains(&section) {
            return;
        }
        let placeholder = if section == "skills" {
            label(&self.labels["prefs"]["skills"]["skillNamePlaceholder"])
        } else {
            String::new()
        };
        self.tools
            .file_name
            .update(cx, |v, _| v.placeholder = placeholder);
        let search = if section == "skills" {
            label(&self.labels["prefs"]["skills"]["searchPlaceholder"])
        } else {
            String::new()
        };
        self.tools.file_filter.update(cx, |v, _| {
            v.search_icon = section == "skills";
            v.height = (section == "skills").then_some(32.);
            v.placeholder = search;
        });
        for input in [&self.tools.file_filter, &self.tools.file_name] {
            input.update(cx, |v, cx| {
                v.theme = self.theme;
                cx.notify()
            });
        }
        self.run_file_admin(FileAction::Scan, cx);
    }

    fn run_file_admin(&mut self, action: FileAction, cx: &mut Context<Self>) {
        let section = self.current_settings_key(cx);
        let state = &mut self.tools.files_admin;
        if state.busy && state.section == section {
            return;
        }
        if state.section != section {
            state.entries.clear();
            state.library = Default::default();
            state.scope = 0;
            state.section = section.into();
            self.tools.file_filter.update(cx, |v, cx| v.set("", cx));
            self.tools.file_name.update(cx, |v, cx| v.set("", cx));
        }
        state.cleanup = None;
        state.delete = None;
        state.selected = None;
        state.error.clear();
        state.busy = true;
        state.generation += 1;
        let generation = state.generation;
        cx.notify();
        let epoch = self.epoch;
        let root = self.project.root.clone();
        let workspace_dirs: Vec<_> = state
            .library
            .roots
            .iter()
            .filter(|r| r.scope == SkillScope::Workspace)
            .map(|r| (r.agent, r.enabled_dir.clone(), r.disabled_dir.clone()))
            .collect();
        let task = cx.background_spawn(async move {
            let mut entries = Vec::new();
            let mut open = None;
            let mut usage = None;
            let mut roots = Vec::new();
            if section == "dataPrivacy" {
                usage = Some(data_privacy::usage(
                    if let FileAction::Clean(days) = action {
                        Some(days)
                    } else {
                        None
                    },
                )?);
            } else if section == "skills" {
                let project = Some(crate::path_utils::display_path(&root));
                match action {
                    FileAction::Install(request) => {
                        if request.scope == SkillScope::Workspace {
                            for agent in &request.agents {
                                let dir = workspace_dirs
                                    .iter()
                                    .find(|r| r.0 == *agent)
                                    .and_then(|r| r.1.as_deref())
                                    .ok_or(io::ErrorKind::NotFound)?;
                                checked(&root, Path::new(dir))?;
                            }
                        }
                        let added =
                            crate::skills::install_skill(request).map_err(io::Error::other)?;
                        open = added.first().map(|s| PathBuf::from(&s.file_path));
                    }
                    FileAction::Toggle(skill) => {
                        if skill.scope == SkillScope::Workspace {
                            let (_, enabled, disabled) = workspace_dirs
                                .iter()
                                .find(|r| r.0 == skill.agent)
                                .ok_or(io::ErrorKind::NotFound)?;
                            for dir in [enabled, disabled] {
                                checked(
                                    &root,
                                    Path::new(dir.as_deref().ok_or(io::ErrorKind::NotFound)?),
                                )?;
                            }
                        }
                        library::toggle_entry(*skill, project.clone())?;
                    }
                    _ => {}
                }
                let catalog = crate::skills::list_skills(project).map_err(io::Error::other)?;
                roots = catalog.roots;
                entries = library::entries(&root, catalog.skills)?;
            } else {
                let home = dirs_next::home_dir().and_then(|p| dunce::canonicalize(p).ok());
                match action {
                    FileAction::Create(path, template) => {
                        let base = if path.starts_with(&root) {
                            &root
                        } else {
                            home.as_ref().ok_or(io::ErrorKind::NotFound)?
                        };
                        checked(base, &path)?;
                        create(&path, &template)?;
                        open = Some(path);
                    }
                    FileAction::Delete(path) => {
                        let base = if path.starts_with(&root) {
                            &root
                        } else {
                            home.as_ref().ok_or(io::ErrorKind::NotFound)?
                        };
                        checked(base, &path)?;
                        if crate::editor::dirty_file(&path) {
                            return Err(io::ErrorKind::ResourceBusy.into());
                        }
                        trash::delete(path).map_err(io::Error::other)?;
                    }
                    _ => (),
                }
                entries.extend(scan(&root, false, section)?);
                if let Some(home) = home.filter(|h| *h != root) {
                    entries.extend(scan(&home, true, section)?)
                }
            }
            Ok::<_, io::Error>((entries, usage, open, roots))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let state = &mut this.tools.files_admin;
                if this.epoch != epoch || state.generation != generation || state.section != section
                {
                    return;
                }
                state.busy = false;
                match result {
                    Ok((entries, usage, open, roots)) => {
                        state.library.roots = roots;
                        state.entries = entries;
                        state.usage = usage;
                        if let Some(path) = open {
                            state.library.adding = false;
                            this.tools.file_name.update(cx, |v, cx| v.set("", cx));
                            if this.tools.page == Some(Command::Settings)
                                && this.current_settings_key(cx) == section
                            {
                                this.open_config_document(path, cx);
                            }
                        }
                    }
                    Err(e) => state.error = e.to_string(),
                }
                cx.notify()
            });
        })
        .detach();
    }

    fn open_config_document(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !path.starts_with(&self.project.root) {
            self.tools.files_admin.allowed.insert(path.clone());
        }
        self.file(path, cx);
    }

    pub(super) fn files_page(&self, key: &str, mut page: Div, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let l = &self.labels["prefs"]["fileAdmin"];
        let state = &self.tools.files_admin;
        let refresh = button(t, "file-refresh", label(&l["refresh"]), false)
            .on_click(cx.listener(|this, _, _, cx| this.sync_file_admin(cx)));
        if state.section != key {
            return page.child(refresh);
        }
        if state.busy {
            return page.child(label(&l["loading"]));
        }
        if !state.error.is_empty() {
            page = page.child(div().text_color(t.remove).child(state.error.clone()))
        }
        if key == "dataPrivacy" {
            return self.privacy_view(page.child(refresh), cx);
        }
        if key == "skills" {
            return self.skills_page(page, cx);
        }
        let mut controls = row().flex_wrap().child(refresh);
        let mut scopes = strip(t);
        for (index, k) in ["all", "project", "user"].into_iter().enumerate() {
            scopes = scopes.child(
                segment(
                    t,
                    ("scope-files", index),
                    label(&l[k]),
                    state.scope == index,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tools.files_admin.scope = index;
                    cx.notify()
                })),
            );
        }
        controls = controls.child(scopes);
        page = page.child(controls).child(
            row()
                .child(label(&l["filter"]))
                .child(div().flex_1().child(self.tools.file_filter.clone())),
        );
        if key == "commands" {
            let user = state.scope == 2;
            let dir = if user {
                dirs_next::home_dir()
            } else {
                Some(self.project.root.clone())
            };
            let mut add = row().child(div().flex_1().child(self.tools.file_name.clone()));
            if let Some(dir) = dir {
                let folders = &COMMANDS_DIR;
                for (i, folder) in folders.iter().enumerate() {
                    let base = dir.join(folder);
                    let title = row()
                        .gap(px(6.))
                        .child(crate::shell::symbol("plus", 14.))
                        .child(folder.split('/').next().unwrap_or_default());
                    let invalid = label(&l["invalid"]);

                    let create = button(t, ("add-config", i), title, false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let name = this.tools.file_name.read(cx).text().trim().to_owned();
                            if name.is_empty()
                                || name.len() > 64
                                || !name
                                    .bytes()
                                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                            {
                                this.tools.files_admin.error = invalid.clone();
                                cx.notify();
                                return;
                            }
                            let (path, template) = (
                                base.join(format!("{name}.md")),
                                format!("# {name}\n\n$ARGUMENTS\n"),
                            );
                            this.run_file_admin(FileAction::Create(path, template), cx)
                        },
                    ));
                    add = add.child(create);
                }
            }
            page = page
                .child(block(t, label(&l[if user { "newUser" } else { "newProject" }])).child(add));
        }
        let query = self.tools.file_filter.read(cx).text().trim().to_lowercase();
        let mut shown = 0;
        for (index, entry) in state.entries.iter().enumerate() {
            if (state.scope != 0 && state.scope != 1 + usize::from(entry.user))
                || !format!("{} {} {}", entry.name, entry.details, entry.path.display())
                    .to_lowercase()
                    .contains(&query)
            {
                continue;
            }
            shown += 1;
            let path = entry.path.clone();
            let expanded = state.selected.as_ref() == Some(&path);
            let mut actions = row().flex_wrap();
            if entry.exists {
                let preview = path.clone();
                actions = actions.child(
                    button(t, ("preview-config", index), label(&l["preview"]), expanded).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.tools.files_admin.selected = (!expanded).then(|| preview.clone());
                            cx.notify()
                        }),
                    ),
                );
                let open = path.clone();
                actions = actions.child(
                    button(t, ("edit-config", index), label(&l["edit"]), false).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.open_config_document(open.clone(), cx)
                        }),
                    ),
                );
                if key == "commands" {
                    let confirmed = state.delete.as_ref() == Some(&path);
                    let remove = path.clone();
                    actions = actions.child(
                        button(
                            t,
                            ("delete-command", index),
                            label(&l[if confirmed { "confirm" } else { "delete" }]),
                            confirmed,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if confirmed {
                                this.run_file_admin(FileAction::Delete(remove.clone()), cx)
                            } else {
                                this.tools.files_admin.delete = Some(remove.clone());
                                cx.notify()
                            }
                        })),
                    );
                    if confirmed {
                        actions = actions.child(
                            button(t, "cancel-command-delete", label(&l["cancel"]), false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.tools.files_admin.delete = None;
                                    cx.notify()
                                })),
                        )
                    }
                }
            } else {
                let new = path.clone();
                let template = format!("# {}\n\n{}\n", entry.name, label(&l["guide"]));
                actions = actions.child(
                    button(t, ("new-guide", index), label(&l["create"]), false).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.run_file_admin(
                                FileAction::Create(new.clone(), template.clone()),
                                cx,
                            )
                        }),
                    ),
                );
            }
            actions = actions.child(
                button(t, ("reveal-config", index), self.t("reveal"), false).on_click(
                    move |_, _, cx| {
                        if let Some(p) = path.ancestors().find(|p| p.exists()) {
                            cx.reveal_path(p)
                        }
                    },
                ),
            );
            page = page.child(item(
                t,
                format!(
                    "{} · {}",
                    label(&l[if entry.user { "user" } else { "project" }]),
                    entry.name
                ),
                format!(
                    "{}\n{}",
                    entry.path.display(),
                    if entry.exists {
                        entry.details.clone()
                    } else {
                        label(&l["missing"])
                    }
                ),
                actions,
            ));
            if expanded {
                page = page.child(div().p_3().bg(t.panel).child(entry.preview.clone()))
            }
        }
        page.when(shown == 0, |d| d.child(label(&l["empty"])))
    }
}

#[test]
fn skill_metadata_and_scope() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let file = root.join(".agents/skills/example/SKILL.md");
    create(
        &file,
        "---\r\nname: 'example'\r\ndescription: >\r\n  中文\r\n  描述\r\n---\r\n",
    )?;
    assert!(create(&file, "other").is_err());
    let entries = scan(&root, false, "skills")?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].details, "中文 描述");
    assert!(checked(&root, &root.join("../escape")).is_err());
    Ok(())
}

#[test]
fn scan_guides_and_nested_commands() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let guides = scan(&root, false, "claudeMd")?;
    assert!(guides.iter().all(|e| !e.exists));
    create(&root.join("AGENTS.md"), &"中".repeat(20000))?;
    let guides = scan(&root, false, "claudeMd")?;
    let guide = guides
        .iter()
        .find(|e| e.exists)
        .ok_or(io::ErrorKind::NotFound)?;
    assert_eq!(guide.preview.chars().count(), 1201);
    create(&root.join(".opencode/commands/tools/test.md"), "command")?;
    let commands = scan(&root, true, "commands")?;
    assert_eq!(commands.len(), 1);
    assert!(commands[0].user);
    Ok(())
}
