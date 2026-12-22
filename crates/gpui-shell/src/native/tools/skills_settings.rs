use super::*;
use crate::skills::{self, SkillConflictStatus, SkillInstallRequest};
use crate::ui::{self, muted, ButtonVariant as Variant, ControlSize as Size};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Library {
    pub(super) adding: bool,
    status: Option<bool>,
    filter: Option<SkillAgent>,
    targets: Vec<SkillAgent>,
    global: bool,
    pub(super) roots: Vec<skills::SkillRootInfo>,
}

pub(super) fn entries(root: &Path, skills: Vec<SkillInfo>) -> io::Result<Vec<Entry>> {
    // 保留原生版能识别的嵌套目录及旧 .codex 入口。
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for skill in skills {
        let path = PathBuf::from(&skill.file_path);
        seen.insert(path.clone());
        let mut entry = read_entry(skill.scope == SkillScope::User, path)?;
        entry.name = skill.name.clone();
        if !skill.description.is_empty() {
            entry.details = skill.description.clone();
        }
        entry.skill = Some(skill);
        result.push(entry);
    }
    for (dir, user) in [
        (Some(root.to_owned()), false),
        (dirs_next::home_dir(), true),
    ] {
        if let Some(dir) = dir {
            for entry in scan(&dir, user, "skills")? {
                if seen.insert(entry.path.clone()) {
                    result.push(entry)
                }
            }
        }
    }
    result.sort_by_key(|entry| entry.user);
    Ok(result)
}

pub(super) fn toggle_entry(skill: SkillInfo, project: Option<String>) -> io::Result<()> {
    let path = Path::new(&skill.file_path);
    if crate::editor::dirty_file(path) {
        return Err(io::ErrorKind::ResourceBusy.into());
    }
    let current = skills::get_skill_detail(
        skill.agent,
        skill.scope,
        skill.folder_name.clone(),
        skill.enabled,
        project.clone(),
    )
    .map_err(io::Error::other)?
    .skill;
    if current.resolved_file_path != skill.resolved_file_path
        || current.content_fingerprint != skill.content_fingerprint
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    skills::set_skill_enabled(
        skill.agent,
        skill.scope,
        skill.folder_name,
        skill.enabled,
        !skill.enabled,
        project,
    )
    .map_err(io::Error::other)?;
    Ok(())
}

fn matches_agent(entry: &Entry, agent: Option<SkillAgent>) -> bool {
    agent.is_none_or(|agent| {
        entry.skill.as_ref().map_or_else(
            || {
                let path = &entry.path;
                match agent {
                    SkillAgent::Codex => path
                        .ancestors()
                        .any(|p| p.ends_with(".codex/skills") || p.ends_with(".agents/skills")),
                    SkillAgent::Claude => path.ancestors().any(|p| p.ends_with(".claude/skills")),
                    _ => false,
                }
            },
            |s| s.effective_agents.contains(&agent),
        )
    })
}

fn group_key(entry: &Entry) -> &Path {
    entry
        .skill
        .as_ref()
        .map(|s| Path::new(&s.resolved_file_path))
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(&entry.path)
}

fn enabled(entry: &Entry) -> bool {
    entry.skill.as_ref().is_none_or(|s| s.enabled)
}

// 先对同一个目录入口应用所有条件，再合并指向同一个文件的链接。
fn library_view<'a>(
    entries: &'a [Entry],
    filter: Option<SkillAgent>,
    status: Option<bool>,
    scope: usize,
    query: &str,
) -> ([usize; 3], Vec<Vec<&'a Entry>>) {
    let mut indices = HashMap::new();
    let mut groups: Vec<Vec<&Entry>> = Vec::new();
    for entry in entries {
        if !matches_agent(entry, filter) || status.is_some_and(|s| s != enabled(entry)) {
            continue;
        }
        let key = group_key(entry);
        if !query.is_empty()
            && !format!(
                "{} {} {} {}",
                entry.name,
                entry.details,
                entry.path.display(),
                key.display()
            )
            .to_lowercase()
            .contains(query)
        {
            continue;
        }
        let index = *indices.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[index].push(entry);
    }
    let mut counts = [groups.len(), 0, 0];
    for group in &mut groups {
        for user in [false, true] {
            counts[1 + usize::from(user)] += usize::from(group.iter().any(|e| e.user == user));
        }
        group.retain(|e| scope == 0 || scope == 1 + usize::from(e.user));
    }
    groups.retain(|g| !g.is_empty());
    (counts, groups)
}

const AGENTS: [(SkillAgent, Agent); 7] = [
    (SkillAgent::Claude, Agent::Claude),
    (SkillAgent::Codex, Agent::Codex),
    (SkillAgent::Antigravity, Agent::Antigravity),
    (SkillAgent::Opencode, Agent::OpenCode),
    (SkillAgent::Qoder, Agent::Qoder),
    (SkillAgent::Pi, Agent::Pi),
    (SkillAgent::Grok, Agent::Grok),
];

impl Workbench {
    fn open_skill_root(&mut self, cx: &mut Context<Self>) {
        let state = &self.tools.files_admin;
        let agent = state.library.filter.unwrap_or(SkillAgent::Codex);
        let scope = if state.scope == 2 {
            SkillScope::User
        } else {
            SkillScope::Workspace
        };
        let Some(dir) = state
            .library
            .roots
            .iter()
            .find(|r| r.agent == agent && r.scope == scope)
            .and_then(|r| r.enabled_dir.as_ref())
            .map(PathBuf::from)
        else {
            return;
        };
        let epoch = self.epoch;
        let generation = state.generation;
        let root = self.project.root.clone();
        let task = cx.background_spawn(async move {
            if scope == SkillScope::Workspace {
                checked(&root, &dir)?;
            }
            fs::create_dir_all(&dir)?;
            Ok::<_, io::Error>(dir)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch
                    || this.tools.files_admin.generation != generation
                    || this.tools.page != Some(Command::Settings)
                    || this.current_settings_key(cx) != "skills"
                {
                    return;
                }
                match result {
                    Ok(path) => cx.open_with_system(&path),
                    Err(e) => {
                        this.tools.files_admin.error = format!(
                            "{} · {e}",
                            label(&this.labels["prefs"]["skills"]["openDirectoryFailed"])
                        );
                        cx.notify()
                    }
                }
            });
        })
        .detach();
    }

    fn install_selected(&mut self, import: bool, cx: &mut Context<Self>) {
        let state = &self.tools.files_admin;
        let l = &self.labels["prefs"]["skills"];
        if state.library.targets.is_empty() {
            self.tools.files_admin.error = label(&l["selectTargets"]);
            cx.notify();
            return;
        }
        let mut request = SkillInstallRequest {
            agents: state.library.targets.clone(),
            scope: if state.library.global {
                SkillScope::User
            } else {
                SkillScope::Workspace
            },
            name: self.tools.file_name.read(cx).text().trim().to_owned(),
            description: label(&self.labels["prefs"]["fileAdmin"]["template"]),
            source_directory: None,
            project_path: Some(crate::path_utils::display_path(&self.project.root)),
        };
        if !import {
            if request.name.is_empty() {
                self.tools.files_admin.error = label(&l["enterSkillName"]);
                cx.notify();
                return;
            }
            self.run_file_admin(FileAction::Install(request), cx);
            return;
        }
        let epoch = self.epoch;
        let generation = state.generation;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(label(&l["selectImportDirectory"]).into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picker.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch
                    || this.tools.files_admin.generation != generation
                    || this.tools.page != Some(Command::Settings)
                    || this.current_settings_key(cx) != "skills"
                {
                    return;
                }
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            request.source_directory = Some(crate::path_utils::display_path(path));
                            this.run_file_admin(FileAction::Install(request), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        this.tools.files_admin.error =
                            label(&this.labels["prefs"]["skills"]["loadFailed"]);
                        cx.notify()
                    }
                }
            });
        })
        .detach()
    }

    pub(super) fn skills_page(&self, mut page: Div, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let l = &self.labels["prefs"]["skills"];
        let f = &self.labels["prefs"]["fileAdmin"];
        let state = &self.tools.files_admin;
        let lib = &state.library;
        let name = |a: SkillAgent| label(&l["agents"][a.key()]);
        let prefs = &self.labels["prefs"];
        let common = &self.labels["common"];
        let query = self.tools.file_filter.read(cx).text().trim().to_lowercase();
        let (counts, groups) =
            library_view(&state.entries, lib.filter, lib.status, state.scope, &query);
        let actions = row()
            .flex_wrap()
            .child(
                ui::button(
                    t,
                    "skill-market",
                    Variant::Secondary,
                    Size::Regular,
                    row()
                        .child(symbol("shop", 15.))
                        .child(label(&prefs["skillMarket"]["title"])),
                )
                .on_click(|_, _, cx| cx.open_url("https://skills.sh/")),
            )
            .child(
                ui::button(
                    t,
                    "file-refresh",
                    Variant::Secondary,
                    Size::Regular,
                    row()
                        .child(symbol("reload", 14.))
                        .child(label(&f["refresh"])),
                )
                .on_click(cx.listener(|this, _, _, cx| this.sync_file_admin(cx))),
            )
            .child(
                ui::button(
                    t,
                    "add-skill",
                    Variant::Primary,
                    Size::Regular,
                    row()
                        .child(symbol("plus", 15.))
                        .child(label(&l["addSkill"])),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let state = &mut this.tools.files_admin;
                    let lib = &mut state.library;
                    if !lib.adding {
                        lib.global = state.scope == 2;
                        lib.targets = lib.filter.into_iter().collect();
                        state.selected = None;
                    }
                    lib.adding = !lib.adding;
                    cx.notify()
                })),
            );
        page = page.child(
            row()
                .flex_wrap()
                .justify_between()
                .child(
                    column()
                        .gap_2()
                        .child(
                            row()
                                .gap_1()
                                .child(ui::heading(section_title(&self.labels, "skills")))
                                .child(muted(t, groups.len().to_string()).text_size(px(14.))),
                        )
                        .child(muted(t, label(&l["libraryDescription"]))),
                )
                .child(actions),
        );
        let mut filters = row().mt_1().flex_wrap().gap(px(3.));
        for (i, pair) in std::iter::once(None).chain(AGENTS.map(Some)).enumerate() {
            let filter = pair.map(|(a, _)| a);
            let title = match pair {
                None => row().child(label(&l["allAgents"])),
                Some((a, icon)) => row()
                    .gap(px(6.))
                    .child(crate::shell::sized_agent_icon(icon, 14.))
                    .child(name(a)),
            };
            filters = filters.child(
                ui::button(t, ("skill-filter", i), Variant::Ghost, Size::Regular, title)
                    .text_size(px(12.))
                    .px(px(5.))
                    .border_1()
                    .border_color(t.panel)
                    .when(lib.filter == filter, |d| {
                        d.bg(t.active).border_color(t.accent).text_color(t.text)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let state = &mut this.tools.files_admin;
                        state.library.filter = filter;
                        state.selected = None;
                        cx.notify()
                    })),
            );
        }
        let mut scopes = ui::row().border_b_1().border_color(t.border);
        let scope_names = [
            label(&l["allScopes"]),
            label(&prefs["scope"]["workspaceShort"]),
            label(&prefs["scope"]["userShort"]),
        ];
        for (i, title) in scope_names.iter().enumerate() {
            scopes = scopes.child(
                row()
                    .id(("scope-files", i))
                    .h(px(40.))
                    .px_3()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if state.scope == i { t.accent } else { t.panel })
                    .hover(move |d| d.bg(t.hover))
                    .child(title.clone())
                    .child(
                        div()
                            .rounded(px(5.))
                            .px_1()
                            .text_size(px(10.))
                            .bg(t.hover)
                            .text_color(t.text)
                            .child(counts[i].to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let state = &mut this.tools.files_admin;
                        state.scope = i;
                        state.selected = None;
                        cx.notify()
                    })),
            );
        }
        let mut status = strip(t);
        for (i, (value, title)) in [
            (None, label(&prefs["shared"]["allStatus"])),
            (Some(true), label(&common["enabled"])),
            (Some(false), label(&common["disabled"])),
        ]
        .into_iter()
        .enumerate()
        {
            status = status.child(
                segment(t, ("skill-status", i), title, lib.status == value).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let state = &mut this.tools.files_admin;
                        state.library.status = value;
                        state.selected = None;
                        cx.notify()
                    },
                )),
            );
        }
        page = page.child(filters).child(scopes).child(
            row()
                .flex_wrap()
                .gap_3()
                .mt_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(200.))
                        .child(self.tools.file_filter.clone()),
                )
                .child(status)
                .child(
                    ui::button(
                        t,
                        "skill-root",
                        Variant::Ghost,
                        Size::Regular,
                        row().child(symbol("files", 15.)).child(label(
                            &l[if lib.filter.is_none() {
                                "openSharedDirectory"
                            } else {
                                "openEnabledDir"
                            }],
                        )),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.open_skill_root(cx))),
                ),
        );
        if lib.adding {
            let mut scopes = strip(t);
            for (i, key) in ["project", "user"].into_iter().enumerate() {
                scopes = scopes.child(
                    segment(
                        t,
                        ("install-scope", i),
                        label(&f[key]),
                        lib.global == (i == 1),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tools.files_admin.library.global = i == 1;
                        cx.notify()
                    })),
                );
            }
            let mut targets = row().gap_1().flex_wrap();
            for (i, a) in SkillAgent::ALL.into_iter().enumerate() {
                targets = targets.child(
                    button(t, ("target-agent", i), name(a), lib.targets.contains(&a)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let targets = &mut this.tools.files_admin.library.targets;
                            if targets.contains(&a) {
                                targets.retain(|v| *v != a)
                            } else {
                                targets.push(a)
                            }
                            cx.notify()
                        }),
                    ),
                );
            }
            let destinations = lib
                .roots
                .iter()
                .filter(|r| {
                    lib.targets.contains(&r.agent) && (r.scope == SkillScope::User) == lib.global
                })
                .filter_map(|r| r.enabled_dir.as_deref())
                .collect::<std::collections::BTreeSet<_>>();
            page = page.child(
                block(t, label(&l["addSkill"]))
                    .child(item(t, label(&l["targetAgents"]), String::new(), scopes))
                    .child(targets)
                    .when(!destinations.is_empty(), |d| {
                        d.child(muted(t, label(&l["copyInstallHint"]))).children(
                            destinations
                                .into_iter()
                                .map(|dir| div().child(dir.to_owned())),
                        )
                    })
                    .child(muted(t, label(&l["importDirectoryHint"])))
                    .child(
                        row()
                            .gap_2()
                            .child(div().flex_1().child(self.tools.file_name.clone()))
                            .child(
                                button(t, "create-skill", label(&l["newSkill"]), false).on_click(
                                    cx.listener(|this, _, _, cx| this.install_selected(false, cx)),
                                ),
                            )
                            .child(
                                button(t, "import-skill", label(&l["importLocal"]), false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.install_selected(true, cx)
                                    })),
                            ),
                    ),
            );
        }
        if groups.is_empty() {
            return page.child(muted(t, label(&l["emptyFiltered"])));
        }
        let mut list = column().flex_none();
        let tag = |title: String| {
            div()
                .text_size(px(11.))
                .px_2()
                .py(px(2.))
                .rounded(px(4.))
                .bg(t.app)
                .text_color(t.text)
                .child(title)
        };
        for (i, group) in groups.into_iter().enumerate() {
            let e = group[0];
            let key = group_key(e).to_owned();
            let expanded = state.selected.as_ref() == Some(&key);
            let mut title = row().gap_2().child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .truncate()
                    .child(e.name.clone()),
            );
            for user in [false, true] {
                if group.iter().any(|e| e.user == user) {
                    title = title.child(tag(scope_names[1 + usize::from(user)].clone()));
                }
            }
            if !group.iter().any(|e| enabled(e)) {
                title = title.child(tag(label(&common["disabled"])))
            }
            if group
                .iter()
                .any(|e| e.skill.as_ref().is_some_and(|s| s.entry_is_link))
            {
                title = title.child(tag(label(&l["connectionLinked"])))
            }
            let conflict = group.iter().filter_map(|e| e.skill.as_ref()).find_map(|s| {
                match s.conflict_status {
                    SkillConflictStatus::None => None,
                    SkillConflictStatus::IdenticalCopy => Some("identicalCopy"),
                    SkillConflictStatus::DivergedCopy => Some("divergedCopy"),
                    SkillConflictStatus::RuntimeConflict => Some("runtimeConflict"),
                }
            });
            if let Some(k) = conflict {
                title = title.child(tag(label(&l[k])))
            }
            let description = if e.details.is_empty() {
                label(&prefs["shared"]["noDescription"])
            } else {
                e.details.replace(['\r', '\n'], " ")
            };
            list = list.child(
                row()
                    .id(("skill-detail", i))
                    .h(px(70.))
                    .px_2()
                    .gap_3()
                    .border_b_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .when(expanded, |d| d.bg(t.active))
                    .hover(move |d| d.bg(t.hover))
                    .child(
                        column()
                            .min_w_0()
                            .flex_1()
                            .gap_1()
                            .child(title)
                            .child(muted(t, description).truncate()),
                    )
                    .child(muted(t, label(&l["manageSkill"])).flex_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let state = &mut this.tools.files_admin;
                        state.selected = (!expanded).then(|| key.clone());
                        state.library.adding = false;
                        cx.notify()
                    })),
            );
            if !expanded {
                continue;
            }
            let mut detail = column().flex_none().px_2().py_3().gap_3();
            for (j, entry) in group.iter().enumerate() {
                let open = entry.path.clone();
                let reveal = open.clone();
                let mut actions = row()
                    .flex_wrap()
                    .child(
                        button(t, ("skill-edit", j), label(&f["edit"]), false).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.open_config_document(open.clone(), cx)
                            }),
                        ),
                    )
                    .child(
                        button(t, ("skill-dir", j), label(&l["openSkillDirectory"]), false)
                            .on_click(move |_, _, cx| {
                                if let Some(dir) = reveal.parent() {
                                    cx.open_with_system(dir)
                                }
                            }),
                    );
                detail = detail.child(muted(t, entry.path.display().to_string()));
                if let Some(skill) = &entry.skill {
                    detail = detail.child(
                        label(&l["toggleAffects"]).replace(
                            "{{agents}}",
                            &skill
                                .effective_agents
                                .iter()
                                .copied()
                                .map(name)
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                    );
                    if skill.entry_is_link {
                        detail = detail.child(format!(
                            "{} · {}",
                            label(&l["realFile"]),
                            skill.resolved_file_path
                        ))
                    }
                    for other in &skill.conflicting_paths {
                        detail = detail.child(muted(t, other.clone()))
                    }
                    let skill = skill.clone();
                    actions = actions
                        .child(muted(
                            t,
                            label(&common[if skill.enabled { "enabled" } else { "disabled" }]),
                        ))
                        .child(toggle(t, ("skill-toggle", j), skill.enabled).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.run_file_admin(FileAction::Toggle(Box::new(skill.clone())), cx)
                            }),
                        ));
                }
                detail = detail.child(actions);
            }
            list = list.child(
                detail.child(
                    div()
                        .p_3()
                        .bg(t.app)
                        .text_color(t.text)
                        .child(e.preview.clone()),
                ),
            );
        }
        page.child(list)
    }
}

#[test]
fn library_counts_filter_locations_before_grouping() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let skill = skills::create_skill(
        SkillAgent::Codex,
        SkillScope::Workspace,
        "sample".into(),
        None,
        Some(crate::path_utils::display_path(&root)),
    )
    .map_err(io::Error::other)?;
    let mut local = read_entry(false, PathBuf::from(&skill.file_path))?;
    local.skill = Some(skill.clone());
    let mut linked = read_entry(true, local.path.clone())?;
    let mut other = skill.clone();
    other.scope = SkillScope::User;
    other.enabled = false;
    other.entry_is_link = true;
    other.effective_agents = vec![SkillAgent::Claude];
    linked.skill = Some(other);
    let entries = [local, linked];
    let (counts, groups) = library_view(&entries, None, None, 0, "sample");
    assert_eq!(counts, [1, 1, 1]);
    assert_eq!(groups[0].len(), 2);
    assert_eq!(
        library_view(&entries, None, Some(false), 0, "").0,
        [1, 0, 1]
    );
    assert!(
        library_view(&entries, Some(SkillAgent::Claude), Some(true), 0, "")
            .1
            .is_empty()
    );
    let (counts, groups) = library_view(&entries, Some(SkillAgent::Pi), None, 2, "");
    assert_eq!(counts, [1, 1, 0]);
    assert!(groups.is_empty());
    assert_eq!(
        library_view(&entries, None, None, 0, "missing").0,
        [0, 0, 0]
    );
    Ok(())
}

#[test]
fn shared_skill_filter_and_toggle_roundtrip() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let project = Some(crate::path_utils::display_path(&root));
    let skill = skills::create_skill(
        SkillAgent::Codex,
        SkillScope::Workspace,
        "sample".into(),
        None,
        project.clone(),
    )
    .map_err(io::Error::other)?;
    let mut entry = read_entry(false, PathBuf::from(&skill.file_path))?;
    entry.skill = Some(skill.clone());
    assert!(matches_agent(&entry, Some(SkillAgent::Pi)));
    assert!(!matches_agent(&entry, Some(SkillAgent::Claude)));
    toggle_entry(skill.clone(), project.clone())?;
    let disabled = root.join(".agents/skills-disabled/sample/SKILL.md");
    assert!(disabled.is_file());
    let off = skills::get_skill_detail(
        skill.agent,
        skill.scope,
        skill.folder_name.clone(),
        false,
        project.clone(),
    )
    .map_err(io::Error::other)?
    .skill;
    toggle_entry(off, project.clone())?;
    fs::write(&skill.file_path, "external edit")?;
    assert!(toggle_entry(skill.clone(), project).is_err());
    assert!(!disabled.exists());
    assert_eq!(fs::read_to_string(&skill.file_path)?, "external edit");
    Ok(())
}
