const FILE_NAME: &str = "quick-commands.json";
const MAX_FILE_BYTES: u64 = 1024 * 1024;
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandDefinition {
    id: String,
    pub(crate) label: String,
    action: String,
    command: String,
    #[serde(default = "default_append_enter")]
    append_enter: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
}

fn default_append_enter() -> bool {
    true
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProjectCommandFile {
    version: u32,
    commands: Vec<CommandDefinition>,
}

fn validate(commands: &[CommandDefinition]) -> Result<(), String> {
    if commands.len() > 40 {
        return Err("快捷命令数量不能超过 40 条".into());
    }
    let mut ids = HashSet::new();
    for command in commands {
        if command.id.trim().is_empty()
            || command.id.chars().count() > 80
            || !ids.insert(&command.id)
        {
            return Err("快捷命令 ID 为空、过长或重复".into());
        }
        if command.label.chars().count() > 80 || command.command.chars().count() > 4000 {
            return Err("快捷命令名称或正文过长".into());
        }
        if command.action != "terminal-command" && command.action != "agent-prompt" {
            return Err("快捷命令类型无效".into());
        }
        if let Some(agent) = &command.agent_id {
            if ![
                "claude",
                "codex",
                "antigravity",
                "opencode",
                "qoder",
                "pi",
                "grok",
            ]
            .contains(&agent.as_str())
            {
                return Err("快捷命令绑定的智能体类型无效".into());
            }
        }
    }
    Ok(())
}

fn project_file(project_path: &str) -> Result<PathBuf, String> {
    if project_path.trim().is_empty() {
        return Err("快捷命令需要项目路径".into());
    }
    let root =
        fs::canonicalize(project_path).map_err(|error| format!("无法打开项目目录: {error}"))?;
    if !root.is_dir() {
        return Err("项目路径不是目录".into());
    }
    migrate_project_file(&root, FILE_NAME)?;
    let directory = root.join(".krosna");
    let file = directory.join(FILE_NAME);
    // 不沿用指向项目外部的配置目录或文件。
    for path in [&directory, &file] {
        if path.exists() {
            let resolved = fs::canonicalize(path).map_err(|error| error.to_string())?;
            if !resolved.starts_with(&root) {
                return Err(".krosna 配置路径必须位于项目目录内".into());
            }
        } else if fs::symlink_metadata(path).is_ok() {
            return Err(".krosna 配置路径包含无效链接".into());
        }
    }
    Ok(file)
}

fn write_file(path: &Path, commands: &[CommandDefinition]) -> Result<(), String> {
    validate(commands)?;
    let directory = path.parent().ok_or("配置文件路径无效")?;
    fs::create_dir_all(directory).map_err(|error| format!("无法创建 .krosna 目录: {error}"))?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(&ProjectCommandFile {
        version: 1,
        commands: commands.to_vec(),
    })
    .map_err(|error| error.to_string())?;
    let file = temporary.as_file_mut();
    file.write_all(&bytes)
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.sync_all())
        .map_err(|error| format!("无法保存快捷命令: {error}"))?;
    temporary.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

fn read_project_file(path: &Path) -> Result<Option<Vec<CommandDefinition>>, String> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法读取快捷命令配置: {error}")),
    };
    if metadata.len() > MAX_FILE_BYTES {
        return Err("快捷命令配置文件过大".into());
    }
    let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let file: ProjectCommandFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("快捷命令配置格式错误: {error}"))?;
    if file.version != 1 {
        return Err("不支持此快捷命令配置版本".into());
    }
    validate(&file.commands)?;
    Ok(Some(file.commands))
}
