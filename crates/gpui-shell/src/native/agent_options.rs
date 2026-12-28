use crate::model::Agent;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    #[default]
    Manual,
    Auto,
    Yolo,
    Custom,
}

impl PermissionMode {
    pub fn key(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
            Self::Yolo => "yolo",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options(pub BTreeMap<String, String>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub permission: PermissionMode,
    #[serde(default)]
    pub options: Options,
    #[serde(default)]
    pub extra_args_raw: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgSource {
    Binary,
    System,
    Permission,
    Option,
    Extra,
}

impl ArgSource {
    pub fn key(self) -> &'static str {
        match self {
            Self::Binary => "bin",
            Self::System => "sys",
            Self::Permission => "perm",
            Self::Option => "opt",
            Self::Extra => "extra",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgToken {
    pub text: String,
    pub source: ArgSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgNotice {
    pub level: NoticeLevel,
    pub key: &'static str,
    pub detail: String,
    pub previous: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TokenizeError {
    UnclosedQuote(char),
    NullByte,
    Newline,
}

impl TokenizeError {
    pub fn key(&self) -> &'static str {
        match self {
            Self::UnclosedQuote(_) => "unclosedQuote",
            Self::NullByte => "nullByte",
            Self::Newline => "newline",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            Self::UnclosedQuote(q) => q.to_string(),
            Self::NullByte | Self::Newline => String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedLaunch {
    pub args: Vec<String>,
    pub tokens: Vec<ArgToken>,
    pub notices: Vec<ArgNotice>,
    pub overridden: BTreeSet<&'static str>,
    pub error: Option<TokenizeError>,
    pub extra_count: usize,
}

impl ResolvedLaunch {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    pub fn command_preview(&self, command: &str) -> String {
        let mut parts = Vec::with_capacity(self.args.len() + 1);
        parts.push(command.to_owned());
        for arg in &self.args {
            parts.push(format_arg(arg));
        }
        parts.join(" ")
    }

    pub fn tokens_with_binary(&self, command: &str) -> Vec<ArgToken> {
        let mut all = Vec::with_capacity(self.tokens.len() + 1);
        all.push(ArgToken {
            text: command.to_owned(),
            source: ArgSource::Binary,
        });
        all.extend(self.tokens.iter().cloned());
        all
    }
}

pub struct Field(
    pub &'static str,
    pub &'static str,
    pub &'static [&'static str],
);

pub struct QuickChip {
    pub id: &'static str,
    pub label_key: Option<&'static str>,
    pub label_literal: &'static str,
    pub tokens: &'static [&'static str],
}

pub fn supports_yolo(a: Agent) -> bool {
    matches!(
        a,
        Agent::Claude | Agent::Codex | Agent::Antigravity | Agent::Qoder | Agent::Grok
    )
}

pub fn available_modes(a: Agent) -> &'static [PermissionMode] {
    match a {
        Agent::Codex => &[
            PermissionMode::Manual,
            PermissionMode::Auto,
            PermissionMode::Yolo,
            PermissionMode::Custom,
        ],
        Agent::Claude | Agent::Antigravity | Agent::Qoder | Agent::Grok => &[
            PermissionMode::Manual,
            PermissionMode::Yolo,
            PermissionMode::Custom,
        ],
        _ => &[PermissionMode::Custom],
    }
}

pub fn permission_mode_args(a: Agent, mode: PermissionMode) -> &'static [&'static str] {
    match mode {
        PermissionMode::Manual | PermissionMode::Custom => &[],
        PermissionMode::Auto => match a {
            Agent::Codex => &["--approve-for-me"],
            _ => &[],
        },
        PermissionMode::Yolo => match a {
            Agent::Claude | Agent::Antigravity => &["--dangerously-skip-permissions"],
            Agent::Codex => &["--dangerously-bypass-approvals-and-sandbox"],
            Agent::Qoder => &["--permission-mode", "bypass_permissions"],
            Agent::Grok => &["--always-approve"],
            _ => &[],
        },
    }
}

pub fn fields(a: Agent) -> &'static [Field] {
    match a {
        Agent::Claude => &[Field(
            "effort",
            "effort",
            &["inherit", "low", "medium", "high", "xhigh", "max"],
        )],
        Agent::Codex => &[
            Field(
                "effort",
                "effort",
                &[
                    "inherit",
                    "low",
                    "medium",
                    "high",
                    "xhigh",
                    "max",
                    "persistent",
                ],
            ),
            Field("approvalMode", "approvalMode", &["on-request", "never"]),
            Field(
                "sandboxMode",
                "sandboxMode",
                &["workspace-write", "read-only"],
            ),
        ],
        Agent::Antigravity => &[
            Field(
                "mode",
                "antigravityMode",
                &["inherit", "accept-edits", "plan"],
            ),
            Field("sandbox", "antigravitySandbox", &["false", "true"]),
        ],
        Agent::Qoder => &[Field(
            "permissionMode",
            "qoderPermissionMode",
            &[
                "inherit",
                "default",
                "accept_edits",
                "plan",
                "dont_ask",
                "auto",
            ],
        )],
        Agent::Grok => &[
            Field(
                "permissionMode",
                "grokPermissionMode",
                &[
                    "inherit",
                    "default",
                    "acceptEdits",
                    "plan",
                    "auto",
                    "dontAsk",
                ],
            ),
            Field(
                "sandbox",
                "grokSandboxMode",
                &["inherit", "off", "workspace", "read-only", "strict"],
            ),
        ],
        _ => &[],
    }
}

pub fn quick_chips(a: Agent) -> &'static [QuickChip] {
    match a {
        Agent::Codex => &[
            QuickChip {
                id: "persistent",
                label_key: None,
                label_literal: "persistent",
                tokens: &["-c", "model_reasoning_effort=persistent"],
            },
            QuickChip {
                id: "prevent-idle-sleep",
                label_key: Some("chipIdleSleep"),
                label_literal: "prevent_idle_sleep",
                tokens: &["--enable", "prevent_idle_sleep"],
            },
            QuickChip {
                id: "fast-tier",
                label_key: None,
                label_literal: "fast",
                tokens: &["--service-tier", "fast"],
            },
            QuickChip {
                id: "search",
                label_key: None,
                label_literal: "--search",
                tokens: &["--search"],
            },
            QuickChip {
                id: "worktree",
                label_key: None,
                label_literal: "--worktree",
                tokens: &["--worktree"],
            },
            QuickChip {
                id: "no-read-memories",
                label_key: Some("chipNoMemories"),
                label_literal: "--no-read-memories",
                tokens: &["--no-read-memories"],
            },
        ],
        Agent::Claude => &[
            QuickChip {
                id: "verbose",
                label_key: None,
                label_literal: "--verbose",
                tokens: &["--verbose"],
            },
            QuickChip {
                id: "chrome",
                label_key: None,
                label_literal: "--chrome",
                tokens: &["--chrome"],
            },
            QuickChip {
                id: "plan",
                label_key: None,
                label_literal: "plan",
                tokens: &["--permission-mode", "plan"],
            },
        ],
        Agent::OpenCode => &[QuickChip {
            id: "print-logs",
            label_key: None,
            label_literal: "--print-logs",
            tokens: &["--print-logs"],
        }],
        _ => &[],
    }
}

pub fn builtin_presets(a: Agent) -> Vec<LaunchPreset> {
    match a {
        Agent::Codex => {
            let mut persistent_opts = Options::default();
            persistent_opts.0.insert("effort".into(), "persistent".into());
            vec![
                LaunchPreset {
                    id: "builtin:manual".into(),
                    name: "manual".into(),
                    builtin: true,
                    permission: PermissionMode::Manual,
                    options: Options::default(),
                    extra_args_raw: String::new(),
                },
                LaunchPreset {
                    id: "builtin:auto".into(),
                    name: "auto".into(),
                    builtin: true,
                    permission: PermissionMode::Auto,
                    options: Options::default(),
                    extra_args_raw: String::new(),
                },
                LaunchPreset {
                    id: "builtin:persistent".into(),
                    name: "persistent".into(),
                    builtin: true,
                    permission: PermissionMode::Auto,
                    options: persistent_opts,
                    extra_args_raw: "--enable prevent_idle_sleep".into(),
                },
                LaunchPreset {
                    id: "builtin:yolo".into(),
                    name: "yolo".into(),
                    builtin: true,
                    permission: PermissionMode::Yolo,
                    options: Options::default(),
                    extra_args_raw: String::new(),
                },
            ]
        }
        Agent::Claude | Agent::Antigravity | Agent::Qoder | Agent::Grok => vec![
            LaunchPreset {
                id: "builtin:manual".into(),
                name: "manual".into(),
                builtin: true,
                permission: PermissionMode::Manual,
                options: Options::default(),
                extra_args_raw: String::new(),
            },
            LaunchPreset {
                id: "builtin:yolo".into(),
                name: "yolo".into(),
                builtin: true,
                permission: PermissionMode::Yolo,
                options: Options::default(),
                extra_args_raw: String::new(),
            },
        ],
        _ => vec![],
    }
}

pub fn format_arg(arg: &str) -> String {
    if arg.is_empty() || arg.chars().any(|c| c.is_whitespace() || c == '"') {
        let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        arg.to_owned()
    }
}

pub fn join_args(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| format_arg(t))
        .collect::<Vec<_>>()
        .join(" ")
}

/// 安全 argv 分词器：支持单/双引号与反斜杠转义，不做任何 shell 变量或管道展开。
pub fn tokenize_extra_args(raw: &str) -> Result<Vec<String>, TokenizeError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            if matches!(chars[i], '\r' | '\n') {
                return Err(TokenizeError::Newline);
            }
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let mut cur = String::new();
        let mut quote: Option<char> = None;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '\0' {
                return Err(TokenizeError::NullByte);
            }
            if matches!(ch, '\r' | '\n') {
                return Err(TokenizeError::Newline);
            }
            if let Some(q) = quote {
                if ch == '\\'
                    && q == '"'
                    && i + 1 < chars.len()
                    && matches!(chars[i + 1], '"' | '\\')
                {
                    cur.push(chars[i + 1]);
                    i += 2;
                } else if ch == q {
                    quote = None;
                    i += 1;
                } else {
                    cur.push(ch);
                    i += 1;
                }
            } else if ch.is_whitespace() {
                break;
            } else if matches!(ch, '"' | '\'') {
                quote = Some(ch);
                i += 1;
            } else if ch == '\\'
                && i + 1 < chars.len()
                && matches!(chars[i + 1], '"' | '\'' | '\\')
            {
                cur.push(chars[i + 1]);
                i += 2;
            } else {
                cur.push(ch);
                i += 1;
            }
        }
        if let Some(q) = quote {
            return Err(TokenizeError::UnclosedQuote(q));
        }
        tokens.push(cur);
    }
    Ok(tokens)
}

pub fn token_seq_index(tokens: &[String], seq: &[&str]) -> Option<usize> {
    if seq.is_empty() || tokens.len() < seq.len() {
        return None;
    }
    (0..=tokens.len() - seq.len())
        .find(|&i| seq.iter().enumerate().all(|(j, s)| tokens[i + j] == *s))
}

pub fn toggle_chip_raw(raw: &str, seq: &[&str]) -> Result<String, TokenizeError> {
    let mut tokens = tokenize_extra_args(raw)?;
    if let Some(idx) = token_seq_index(&tokens, seq) {
        tokens.drain(idx..idx + seq.len());
    } else {
        tokens.extend(seq.iter().map(|s| (*s).to_owned()));
    }
    Ok(join_args(&tokens))
}

fn has_shell_meta(tokens: &[String]) -> bool {
    tokens
        .iter()
        .any(|t| t.contains(';') || t.contains('|') || t.contains('`') || t.contains("$("))
}

fn is_codex_reasoning_effort_config(value: &str) -> bool {
    value
        .split_once('=')
        .is_some_and(|(k, _)| k.trim() == "model_reasoning_effort")
}

fn detect_extra_keys(agent: Agent, tokens: &[String], notices: &mut Vec<ArgNotice>) -> BTreeSet<&'static str> {
    let mut keys = BTreeSet::new();
    for (i, t) in tokens.iter().enumerate() {
        let next = tokens.get(i + 1).map(String::as_str).unwrap_or("");
        match agent {
            Agent::Codex => {
                if (matches!(t.as_str(), "-c" | "--config") && is_codex_reasoning_effort_config(next))
                    || t.strip_prefix("-c")
                        .is_some_and(|rest| is_codex_reasoning_effort_config(rest))
                    || t.strip_prefix("--config=")
                        .is_some_and(is_codex_reasoning_effort_config)
                    || t == "--effort"
                    || t.starts_with("--effort=")
                {
                    keys.insert("effort");
                }
                if matches!(t.as_str(), "--sandbox" | "-s") || t.starts_with("--sandbox=") {
                    keys.insert("sandboxMode");
                }
                if matches!(t.as_str(), "--ask-for-approval" | "-a")
                    || t.starts_with("--ask-for-approval=")
                {
                    keys.insert("approvalMode");
                }
                if matches!(
                    t.as_str(),
                    "--approve-for-me" | "--dangerously-bypass-approvals-and-sandbox"
                ) {
                    keys.insert("permission");
                }
                if t == "--no-daemon" {
                    keys.insert("no-daemon");
                }
                if i == 0 && matches!(t.as_str(), "exec" | "e" | "review" | "cloud") {
                    notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "subcommand",
                        detail: t.clone(),
                        previous: None,
                    });
                }
                if matches!(t.as_str(), "--remote" | "--cloud") {
                    notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "hookBreak",
                        detail: t.clone(),
                        previous: None,
                    });
                }
            }
            Agent::Claude => {
                if t == "--effort" || t.starts_with("--effort=") {
                    keys.insert("effort");
                }
                if t == "--dangerously-skip-permissions" {
                    keys.insert("permission");
                }
            }
            Agent::Antigravity => {
                if t == "--dangerously-skip-permissions" {
                    keys.insert("permission");
                }
                if t == "--mode" || t.starts_with("--mode=") {
                    keys.insert("mode");
                }
                if t == "--sandbox" {
                    keys.insert("sandbox");
                }
            }
            Agent::Qoder => {
                if t == "--permission-mode" || t.starts_with("--permission-mode=") {
                    keys.insert("permissionMode");
                    if t == "--permission-mode=bypass_permissions"
                        || (t == "--permission-mode" && next == "bypass_permissions")
                    {
                        keys.insert("permission");
                    }
                }
            }
            Agent::Grok => {
                if t == "--always-approve" {
                    keys.insert("permission");
                }
                if t == "--permission-mode" || t.starts_with("--permission-mode=") {
                    keys.insert("permissionMode");
                }
                if t == "--sandbox" || t.starts_with("--sandbox=") {
                    keys.insert("sandbox");
                }
            }
            _ => {}
        }
    }
    keys
}

pub fn resolve_launch(
    agent: Agent,
    mode: PermissionMode,
    options: &Options,
    extra_raw: &str,
    effort_override: usize,
) -> ResolvedLaunch {
    match tokenize_extra_args(extra_raw) {
        Ok(tokens) => resolve_launch_tokens(agent, mode, options, &tokens, effort_override),
        Err(err) => {
            let mut res = ResolvedLaunch::default();
            res.notices.push(ArgNotice {
                level: NoticeLevel::Error,
                key: err.key(),
                detail: err.detail(),
                previous: None,
            });
            res.error = Some(err);
            res
        }
    }
}

pub fn resolve_launch_tokens(
    agent: Agent,
    mode: PermissionMode,
    options: &Options,
    extra_tokens: &[String],
    effort_override: usize,
) -> ResolvedLaunch {
    let mut res = ResolvedLaunch {
        extra_count: extra_tokens.len(),
        ..Default::default()
    };
    let push = |out: &mut ResolvedLaunch, text: String, source: ArgSource| {
        out.args.push(text.clone());
        out.tokens.push(ArgToken { text, source });
    };

    let keys = detect_extra_keys(agent, extra_tokens, &mut res.notices);
    if has_shell_meta(extra_tokens) {
        res.notices.push(ArgNotice {
            level: NoticeLevel::Info,
            key: "shellMetaSafe",
            detail: String::new(),
            previous: None,
        });
    }

    // 0. 系统不变量：Windows 下 Codex 必须前置 --no-daemon，保证 Hook 继承 PTY 会话与端口。
    let dedupe_no_daemon = cfg!(windows) && agent == Agent::Codex;
    if dedupe_no_daemon {
        push(&mut res, "--no-daemon".into(), ArgSource::System);
        if keys.contains("no-daemon") {
            res.notices.push(ArgNotice {
                level: NoticeLevel::Info,
                key: "noDaemonDedup",
                detail: "--no-daemon".into(),
                previous: None,
            });
        }
    }

    // 1. 权限模式参数（可被 extra_args 显式覆盖）
    let mode_args = permission_mode_args(agent, mode);
    if !mode_args.is_empty() {
        if keys.contains("permission") {
            res.overridden.insert("permission");
            res.notices.push(ArgNotice {
                level: NoticeLevel::Warn,
                key: "overridePermission",
                detail: mode_args.join(" "),
                previous: None,
            });
        } else {
            for &arg in mode_args {
                push(&mut res, arg.into(), ArgSource::Permission);
            }
        }
    } else if mode == PermissionMode::Manual && keys.contains("permission") {
        res.notices.push(ArgNotice {
            level: NoticeLevel::Warn,
            key: "manualHighPrivilege",
            detail: String::new(),
            previous: None,
        });
    }

    // 2. 结构化字段
    let is_yolo = mode == PermissionMode::Yolo;
    let is_managed_perm = matches!(
        mode,
        PermissionMode::Auto | PermissionMode::Yolo | PermissionMode::Custom
    );
    for f in fields(agent) {
        let v = options.value(f);
        if f.0 == "effort" && agent == Agent::Codex {
            let level = crate::model::effort(effort_override).unwrap_or(v);
            if matches!(
                level,
                "low" | "medium" | "high" | "xhigh" | "max" | "persistent"
            ) {
                if keys.contains("effort") {
                    res.overridden.insert("effort");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "model_reasoning_effort".into(),
                        previous: Some(level.into()),
                    });
                } else {
                    push(&mut res, "-c".into(), ArgSource::Option);
                    push(
                        &mut res,
                        format!("model_reasoning_effort={level}"),
                        ArgSource::Option,
                    );
                }
            }
            continue;
        }
        if v == f.2[0] {
            continue;
        }
        match f.0 {
            "effort" => {
                if keys.contains("effort") {
                    res.overridden.insert("effort");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "--effort".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--effort".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            "approvalMode" if !is_managed_perm => {
                if keys.contains("approvalMode") {
                    res.overridden.insert("approvalMode");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "approvalMode".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--ask-for-approval".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            "sandboxMode" if !is_managed_perm => {
                if keys.contains("sandboxMode") {
                    res.overridden.insert("sandboxMode");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "sandboxMode".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--sandbox".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            "permissionMode" if !is_managed_perm => {
                if keys.contains("permissionMode") {
                    res.overridden.insert("permissionMode");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "permissionMode".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--permission-mode".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            "mode" => {
                if keys.contains("mode") {
                    res.overridden.insert("mode");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "--mode".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--mode".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            "sandbox" if agent == Agent::Antigravity => {
                if keys.contains("sandbox") {
                    res.overridden.insert("sandbox");
                } else {
                    push(&mut res, "--sandbox".into(), ArgSource::Option);
                }
            }
            "sandbox" => {
                if keys.contains("sandbox") {
                    res.overridden.insert("sandbox");
                    res.notices.push(ArgNotice {
                        level: NoticeLevel::Warn,
                        key: "overrideOption",
                        detail: "--sandbox".into(),
                        previous: Some(v.into()),
                    });
                } else {
                    push(&mut res, "--sandbox".into(), ArgSource::Option);
                    push(&mut res, v.into(), ArgSource::Option);
                }
            }
            _ => (),
        }
    }

    if agent == Agent::Codex
        && is_yolo
        && (keys.contains("sandboxMode") || keys.contains("approvalMode"))
    {
        res.notices.push(ArgNotice {
            level: NoticeLevel::Warn,
            key: "yoloSandboxConflict",
            detail: String::new(),
            previous: None,
        });
    }

    // 3. 附加参数（保持顺序，Windows Codex 自动去重 --no-daemon）
    for tok in extra_tokens {
        if dedupe_no_daemon && tok == "--no-daemon" {
            continue;
        }
        push(&mut res, tok.clone(), ArgSource::Extra);
    }

    res
}

impl Options {
    // 持久化内容只能选择静态参数，不能作为命令文本执行。
    pub fn value(&self, f: &Field) -> &'static str {
        f.2.iter()
            .copied()
            .find(|v| self.0.get(f.0).is_some_and(|s| s == *v))
            .unwrap_or(f.2[0])
    }

    pub fn args(&self, a: Agent, yolo: bool, effort: usize) -> Vec<String> {
        let mode = if yolo {
            PermissionMode::Yolo
        } else {
            PermissionMode::Manual
        };
        resolve_launch_tokens(a, mode, self, &[], effort).args
    }
}

#[test]
fn validates_options_and_session_override() {
    let mut o: [Options; 7] = Default::default();
    for (i, key, value) in [
        (0, "effort", "max"),
        (1, "approvalMode", "never"),
        (1, "sandboxMode", "read-only"),
        (1, "effort", "low"),
        (2, "sandbox", "true"),
        (6, "sandbox", "bad;evil"),
    ] {
        o[i].0.insert(key.into(), value.into());
    }
    let codex = o[1].args(Agent::Codex, true, 3);
    let prefix: &[&str] = if cfg!(windows) { &["--no-daemon"] } else { &[] };
    assert!(codex.starts_with(&prefix.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()));
    let rest = &codex[prefix.len()..];
    assert_eq!(
        rest,
        [
            "--dangerously-bypass-approvals-and-sandbox",
            "-c",
            "model_reasoning_effort=high"
        ]
    );
    assert!(o[1].args(Agent::Codex, false, 0).iter().any(|s| s == "read-only"));
    assert_eq!(o[0].args(Agent::Claude, false, 0), ["--effort", "max"]);
    assert_eq!(o[2].args(Agent::Antigravity, false, 0), ["--sandbox"]);
    assert!(o[6].args(Agent::Grok, false, 0).is_empty());
}

#[test]
fn tokenizes_and_resolves_extra_args_safely() {
    assert_eq!(
        tokenize_extra_args(r#"-c model_reasoning_effort="persistent" --add-dir 'my docs' --note "a\"b""#)
            .expect("tokens"),
        vec![
            "-c",
            "model_reasoning_effort=persistent",
            "--add-dir",
            "my docs",
            "--note",
            "a\"b"
        ]
    );
    assert_eq!(
        tokenize_extra_args(r#"-c model_reasoning_effort="persistent"#),
        Err(TokenizeError::UnclosedQuote('"'))
    );
    assert_eq!(tokenize_extra_args("a\nb"), Err(TokenizeError::Newline));
    assert_eq!(tokenize_extra_args("a\0b"), Err(TokenizeError::NullByte));

    let mut opts = Options::default();
    opts.0.insert("effort".into(), "high".into());
    opts.0.insert("sandboxMode".into(), "read-only".into());
    let resolved = resolve_launch(
        Agent::Codex,
        PermissionMode::Auto,
        &opts,
        "-c model_reasoning_effort=persistent --enable prevent_idle_sleep --no-daemon",
        0,
    );
    assert!(resolved.ok());
    assert!(resolved.overridden.contains("effort"));
    assert!(!resolved.args.iter().any(|a| a == "model_reasoning_effort=high"));
    assert!(!resolved.args.iter().any(|a| a == "read-only"));
    assert!(resolved.args.iter().any(|a| a == "--approve-for-me"));
    assert!(resolved.args.iter().any(|a| a == "model_reasoning_effort=persistent"));
    assert!(resolved.args.iter().any(|a| a == "prevent_idle_sleep"));
    let nd_count = resolved.args.iter().filter(|a| a.as_str() == "--no-daemon").count();
    assert_eq!(nd_count, 1);

    let custom = resolve_launch(
        Agent::Codex,
        PermissionMode::Custom,
        &opts,
        "--sandbox read-only",
        0,
    );
    assert!(!custom.args.iter().any(|a| a == "--approve-for-me"));
    assert!(!custom.args.iter().any(|a| a == "--dangerously-bypass-approvals-and-sandbox"));
    assert!(custom.args.iter().any(|a| a == "--sandbox"));
    assert_eq!(
        custom.args.iter().filter(|a| a.as_str() == "read-only").count(),
        1
    );

    let sub = resolve_launch(Agent::Codex, PermissionMode::Manual, &Options::default(), "exec --search", 0);
    assert!(sub.notices.iter().any(|n| n.key == "subcommand"));
}

#[test]
fn toggles_chips_and_handles_opencode_extra_args() {
    let raw = toggle_chip_raw("", &["--enable", "prevent_idle_sleep"]).expect("add");
    assert_eq!(raw, "--enable prevent_idle_sleep");
    let raw = toggle_chip_raw(&raw, &["--search"]).expect("add second");
    assert_eq!(raw, "--enable prevent_idle_sleep --search");
    let raw = toggle_chip_raw(&raw, &["--enable", "prevent_idle_sleep"]).expect("remove");
    assert_eq!(raw, "--search");

    let oc = resolve_launch(Agent::OpenCode, PermissionMode::Custom, &Options::default(), "--print-logs", 0);
    assert_eq!(oc.args, ["--print-logs"]);
    let built = builtin_presets(Agent::Codex);
    assert_eq!(built.len(), 4);
    assert_eq!(built[2].permission, PermissionMode::Auto);
    assert_eq!(built[2].extra_args_raw, "--enable prevent_idle_sleep");
}
