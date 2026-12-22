use crate::{
    model::{Agent, Session},
    Workbench,
};
use gpui::{AppContext, Context};
use serde::{Deserialize, Serialize};
use std::time::Duration;
mod image_title;

#[path = "../../../../src-tauri/src/commands/codex_titles_core.rs"]
mod codex;
mod shared {
    use std::{
        io::{Seek, Write},
        process::{Command, Output, Stdio},
        time::{Duration, Instant},
    };
    include!("../../../../src-tauri/src/commands/session_title_text.rs");
    include!("../../../../src-tauri/src/commands/session_title_cli.rs");

    pub(super) fn generate(prompt: &str, root: &std::path::Path) -> Option<String> {
        let exe = crate::agents::find_executable("claude")?;
        // 通过匿名临时文件传入 stdin，避免用户输入被 Windows 的脚本启动器二次解析。
        let mut input = tempfile::tempfile().ok()?;
        input
            .write_all(build_session_title_prompt(prompt).as_bytes())
            .ok()?;
        input.rewind().ok()?;
        let mut command = build_cli_command(&exe);
        command
            .current_dir(root)
            .args([
                "-p",
                "--output-format",
                "text",
                "--max-turns",
                "1",
                "--no-session-persistence",
                "--tools",
                "",
            ])
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let result = run_command_with_timeout(command, Duration::from_secs(60)).ok()?;
        if !result.status.success() {
            return None;
        }
        sanitize_ai_session_title(&String::from_utf8_lossy(&result.stdout))
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Titles {
    pub manual: bool,
    temporary: Option<String>,
    image_placeholder: bool,
    generated: Option<String>,
    native: Option<(String, String)>,
}

impl Session {
    fn manual_title(&self) -> bool {
        if self.titles.manual {
            return true;
        }
        if self.title.is_empty() {
            return false;
        }
        // 早期启动器把打开弹窗时的时间写进 title，可能比 created_at 早几秒。
        !self
            .title
            .strip_prefix(self.agent.name())
            .and_then(|s| s.strip_prefix(' '))
            .is_some_and(|s| {
                s.len() == 8 && chrono::NaiveTime::parse_from_str(s, "%H:%M:%S").is_ok()
            })
    }
    fn codex_id(&self) -> Option<&str> {
        if self.agent != Agent::Codex || self.archived || self.manual_title() {
            return None;
        }
        self.agent_session_id
            .as_deref()
            .filter(|s| crate::model::valid_session_id(s))
    }
    fn native_title(&self) -> Option<&str> {
        let (id, title) = self.titles.native.as_ref()?;
        (self.agent == Agent::Codex && self.agent_session_id.as_ref() == Some(id)).then_some(title)
    }
    pub(crate) fn display_title(&self) -> Option<&str> {
        if self.manual_title() {
            return Some(&self.title);
        }
        self.native_title()
            .or(self.titles.generated.as_deref())
            .or(self.titles.temporary.as_deref())
            .or_else(|| (!self.title.is_empty()).then_some(self.title.as_str()))
    }
    fn may_generate(&self) -> bool {
        !self.archived
            && !self.manual_title()
            && self.native_title().is_none()
            && self.titles.generated.is_none()
    }
    pub(crate) fn needs_first_title(&self) -> bool {
        self.may_generate() && (self.titles.temporary.is_none() || self.titles.image_placeholder)
    }
    fn apply_native(&mut self, id: &str, title: &str) -> bool {
        if self.codex_id() != Some(id) || self.native_title() == Some(title) {
            return false;
        }
        self.titles.native = Some((id.into(), title.into()));
        true
    }
}

#[derive(Default)]
pub(crate) struct Input {
    text: String,
    paste: bool,
    escape: String,
}

pub(crate) struct Submission {
    pub(crate) text: String,
    prompt: Option<String>,
}

fn submission(raw: &str, agent: Agent) -> Option<Submission> {
    use std::sync::LazyLock;
    static IMAGE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)@?(?:"(?:[a-z]:)?[/\\][^"\r\n]*?|(?:[a-z]:)?[/\\][^\s"]*?)terminal-paste-images[/\\][a-f0-9]{64}\.(?:png|jpg|webp|gif)"?"#,
        )
        .expect("image reference")
    });
    let shell = matches!(agent, Agent::PowerShell | Agent::Cmd);
    let raw = raw.trim();
    if raw.is_empty()
        || raw.chars().all(|c| c.is_ascii_digit())
        || raw.split_whitespace().any(|token| {
            let token = token.trim_matches(|c: char| c.is_ascii_punctuation());
            ["sk-", "ghp_", "github_pat_", "AKIA"]
                .iter()
                .any(|prefix| token.starts_with(prefix) && token.len() > 16)
        })
    {
        return None;
    }
    let clean = if shell {
        std::borrow::Cow::Borrowed(raw)
    } else {
        IMAGE.replace_all(raw, " ")
    };
    let prompt = clean.trim();
    if prompt.is_empty() {
        return Some(Submission {
            text: String::new(),
            prompt: None,
        });
    }
    if !shell && (prompt.starts_with('/') || prompt.starts_with('!')) {
        return None;
    }
    let text = shared::sanitize_fallback_session_title(prompt, !shell)?;
    Some(Submission {
        text,
        prompt: (!shell).then(|| prompt.to_owned()),
    })
}

impl Input {
    pub(crate) fn consume(&mut self, data: &str, agent: Agent) -> Option<Submission> {
        self.consume_with(data, |raw| submission(raw, agent))
    }

    // 对话时间只关心是否提交了非空文本，不应用标题的内容过滤规则。
    pub(crate) fn submitted(&mut self, data: &str) -> bool {
        let enter = matches!(data, "\r" | "\n");
        self.consume_with(data, |raw| (enter && !raw.trim().is_empty()).then_some(())).is_some()
    }

    fn consume_with<T>(&mut self, data: &str, accept: impl Fn(&str) -> Option<T>) -> Option<T> {
        for ch in data.chars() {
            if !self.escape.is_empty() {
                self.escape.push(ch);
                if self.escape.len() == 2 && matches!(ch, '[' | 'O') {
                    continue;
                }
                if ('@'..='~').contains(&ch) || self.escape.len() > 32 {
                    match self.escape.as_str() {
                        "\x1b[200~" => self.paste = true,
                        "\x1b[201~" => self.paste = false,
                        _ => {}
                    }
                    self.escape.clear();
                }
                continue;
            }
            match ch {
                '\x1b' if data != "\x1b" => self.escape.push(ch),
                '\r' | '\n' if !self.paste => {
                    let raw = std::mem::take(&mut self.text);
                    if let Some(result) = accept(&raw) {
                        return Some(result);
                    }
                }
                '\x03' | '\x15' => self.text.clear(),
                '\x08' | '\x7f' => {
                    self.text.pop();
                }
                '\x17' => {
                    let trimmed = self.text.trim_end();
                    self.text
                        .truncate(trimmed.rfind(char::is_whitespace).map_or(0, |n| {
                            n + trimmed[n..].chars().next().map_or(0, char::len_utf8)
                        }));
                }
                '\r' | '\n' | '\t' if self.text.len() < 4096 => self.text.push(' '),
                c if !c.is_control() && self.text.len() < 4096 => self.text.push(c),
                _ => {}
            }
        }
        None
    }
}

impl Workbench {
    pub(crate) fn apply_first_title(
        &mut self,
        id: usize,
        submission: &Submission,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self
            .project
            .model
            .sessions
            .iter_mut()
            .find(|s| s.id == id && s.needs_first_title())
        else {
            return;
        };
        s.titles.image_placeholder = submission.text.is_empty();
        s.titles.temporary = Some(if s.titles.image_placeholder {
            self.labels["projectIcons"]["image"]
                .as_str()
                .unwrap_or(s.agent.name())
                .to_owned()
        } else {
            submission.text.clone()
        });
        let agent = s.agent;
        let uuid = s.session_uuid.clone();
        let image_only =
            s.titles.image_placeholder && agent == Agent::Codex && s.agent_session_id.is_none();
        self.changed(cx);
        if image_only {
            let epoch = self.epoch;
            cx.spawn(async move |this, cx| {
                for seconds in [20, 40] {
                    cx.background_executor()
                        .timer(Duration::from_secs(seconds))
                        .await;
                    let Ok(true) = this.update(cx, |this, cx| {
                        if this.epoch != epoch
                            || !this.project.model.session(id).is_some_and(|s| {
                                s.titles.image_placeholder
                                    && s.agent_session_id.is_none()
                                    && s.needs_first_title()
                            })
                        {
                            return false;
                        }
                        this.recover_image_titles(Some(id), cx);
                        true
                    }) else {
                        return;
                    };
                }
            })
            .detach();
        }
        let Some(prompt) = submission.prompt.clone() else {
            return;
        };
        let epoch = self.epoch;
        let root = self.project.root.clone();
        cx.spawn(async move |this, cx| {
            for wait in [if agent == Agent::Codex { 60 } else { 0 }, 20, 60] {
                cx.background_executor()
                    .timer(Duration::from_secs(wait))
                    .await;
                loop {
                    let Ok(Some(ready)) = this.update(cx, |this, _| {
                        if this.epoch != epoch
                            || !this
                                .project
                                .model
                                .session(id)
                                .is_some_and(|s| s.session_uuid == uuid && s.may_generate())
                        {
                            return None;
                        }
                        if this.title_busy {
                            return Some(false);
                        }
                        this.title_busy = true;
                        Some(true)
                    }) else {
                        return;
                    };
                    if ready {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                }
                let path = root.clone();
                let text = prompt.clone();
                let result = cx
                    .background_spawn(async move { shared::generate(&text, &path) })
                    .await;
                let retry = result.is_none();
                let _ =
                    this.update(cx, |this, cx| {
                        this.title_busy = false;
                        if this.epoch != epoch {
                            return;
                        }
                        if let Some(title) = result {
                            if let Some(s) =
                                this.project.model.sessions.iter_mut().find(|s| {
                                    s.id == id && s.session_uuid == uuid && s.may_generate()
                                })
                            {
                                s.titles.generated = Some(title);
                                this.changed(cx);
                            }
                        }
                    });
                if !retry {
                    return;
                }
            }
        })
        .detach();
    }

    pub(crate) fn recover_image_titles(&mut self, only: Option<usize>, cx: &mut Context<Self>) {
        let candidates: Vec<_> = self
            .project
            .model
            .sessions
            .iter()
            .filter(|s| {
                only.is_none_or(|id| id == s.id)
                    && s.agent == Agent::Codex
                    && s.agent_session_id.is_none()
                    && s.needs_first_title()
                    && s.launched_once
                    && !s.session_uuid.is_empty()
            })
            .map(|s| (s.id, s.session_uuid.clone(), s.cwd.clone(), s.created_at))
            .collect();
        if candidates.is_empty() {
            return;
        }
        let epoch = self.epoch;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    candidates
                        .into_iter()
                        .filter_map(|(id, uuid, cwd, created)| {
                            let title = image_title::lookup(&uuid, &cwd, created)?;
                            Some((id, uuid, title))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                let mut changed = false;
                for (id, uuid, title) in found {
                    if let Some(s) = this.project.model.sessions.iter_mut().find(|s| {
                        s.id == id
                            && s.session_uuid == uuid
                            && s.agent_session_id.is_none()
                            && s.needs_first_title()
                    }) {
                        s.titles.image_placeholder = false;
                        s.titles.temporary = Some(title);
                        changed = true;
                    }
                }
                if changed {
                    this.changed(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn watch_titles(&mut self, cx: &mut Context<Self>) {
        let epoch = self.epoch;
        let started = std::time::Instant::now();
        self.title_task = Some(cx.spawn(async move |this, cx| loop {
            let Ok(ids) = this.update(cx, |this, _| {
                this.project
                    .model
                    .sessions
                    .iter()
                    .filter_map(|s| s.codex_id().map(str::to_owned))
                    .collect::<Vec<_>>()
            }) else {
                return;
            };
            if ids.is_empty() {
                return;
            }
            let titles = cx
                .background_spawn(async move {
                    let home =
                        crate::agent_paths::user_path(crate::agent_paths::AgentPath::Codex).ok()?;
                    codex::read_titles(&home.join("session_index.jsonl"), &ids).ok()
                })
                .await
                .unwrap_or_default();
            let Ok(Some(delay)) = this.update(cx, |this, cx| {
                if epoch != this.epoch {
                    return None;
                }
                let mut changed = false;
                let mut delay = 300;
                for s in &mut this.project.model.sessions {
                    let Some(id) = s.codex_id() else {
                        continue;
                    };
                    if let Some((key, title)) = titles.get_key_value(id) {
                        changed |= s.apply_native(key, title);
                    }
                    if s.native_title().is_none() {
                        // 首次提交后索引通常比会话文件晚几秒写入。
                        delay = if started.elapsed() < Duration::from_secs(20) {
                            1
                        } else {
                            20
                        };
                    }
                }
                if changed {
                    this.changed(cx);
                }
                Some(delay)
            }) else {
                return;
            };
            cx.background_executor()
                .timer(Duration::from_secs(delay))
                .await;
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;

    #[test]
    fn input_waits_for_enter_and_filters_navigation_and_paste_markers() {
        let mut input = Input::default();
        assert!(input.consume("\x1b[A\r", Agent::Codex).is_none());
        assert!(input
            .consume("清空\x15请帮我修复错\x7f", Agent::Codex)
            .is_none());
        assert!(input
            .consume("\x1b[200~终端\n标题\x1b[201~", Agent::Codex)
            .is_none());
        let title = input.consume("\r", Agent::Codex).expect("prompt");
        assert_eq!(title.text, "修复终端 标题");
        assert_eq!(title.prompt.as_deref(), Some("请帮我修复终端 标题"));
        let cmd = input.consume("git status\r", Agent::Cmd).expect("shell");
        assert_eq!(cmd.text, "git status");
        assert!(cmd.prompt.is_none());
        assert!(input.consume("已取消\x03\r", Agent::Claude).is_none());
    }

    #[test]
    fn ignores_credentials_and_menu_choices() {
        assert!(submission("1", Agent::Codex).is_none());
        assert!(submission("setup sk-test-only-not-a-real-secret", Agent::Codex).is_none());
    }

    #[test]
    fn image_reference_never_enters_generation_prompt() {
        let image = format!(
            r#""C:/user space/terminal-paste-images/{}.png""#,
            "b".repeat(64)
        );
        let title = submission(&image, Agent::Codex).expect("image");
        assert!(title.prompt.is_none() && title.text.is_empty());
        let mixed = submission(&format!("检查连接 {image}"), Agent::Codex).expect("mixed");
        assert_eq!(mixed.prompt.as_deref(), Some("检查连接"));
        let more = submission(
            &format!(
                "{} 诊断失败",
                image.replace("user space", "user").trim_matches('"')
            ),
            Agent::Codex,
        )
        .expect("mixed");
        assert_eq!(more.text, "诊断失败");
    }

    #[test]
    fn delayed_codex_index_replaces_first_input() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let index = dir.path().join("session_index.jsonl");
        let mut m = Model::default();
        m.create_session(Agent::Codex, ".".into());
        let s = &mut m.sessions[0];
        s.titles.temporary = Some("首条输入".into());
        s.agent_session_id = Some("current".into());
        let ids = [s.codex_id().expect("bound").to_owned()];
        std::fs::write(&index, r#"{"id":"other","thread_name":"其他会话"}"#)?;
        assert!(codex::read_titles(&index, &ids).expect("read").is_empty());
        assert_eq!(s.label(), "首条输入");
        std::fs::write(&index, r#"{"id":"current","thread_name":"新的原生标题"}"#)?;
        let titles = codex::read_titles(&index, &ids).expect("refresh");
        assert!(s.apply_native(&ids[0], &titles["current"]));
        assert_eq!(s.label(), "新的原生标题");
        Ok(())
    }

    #[test]
    fn manual_native_generated_and_temporary_priority_survives_reload() {
        let mut m = Model::default();
        m.create_session(Agent::Codex, ".".into());
        let s = &mut m.sessions[0];
        s.title = "Codex 15:08:27".into();
        assert!(s.needs_first_title());
        s.titles.temporary = Some("检查终端".into());
        assert_eq!(s.label(), "检查终端");
        s.titles.generated = Some("终端故障排查".into());
        s.agent_session_id = Some("correct".into());
        assert!(!s.apply_native("stale", "过期"));
        assert_eq!(s.label(), "终端故障排查");
        assert!(s.apply_native("correct", "原生标题"));
        assert!(!s.may_generate());
        let mut restored: Session =
            serde_json::from_value(serde_json::to_value(s).expect("save")).expect("read");
        assert_eq!(restored.label(), "原生标题");
        restored.agent_session_id = Some("new".into());
        assert_eq!(restored.label(), "终端故障排查");
        restored.title = "保留名称".into();
        assert!(!restored.apply_native("new", "不应出现"));
        assert_eq!(restored.label(), "保留名称");
        restored.titles.manual = true;
        restored.title = "Codex 15:08:27".into();
        assert!(!restored.needs_first_title());
    }

    #[test]
    #[ignore = "uses a configured Claude CLI and a synthetic prompt"]
    fn local_claude_title() {
        let dir = tempfile::tempdir().expect("temp");
        let title = shared::generate("请帮我排查终端标签页没有更新会话名称的问题", dir.path())
            .expect("Claude title");
        assert!(!title.is_empty() && title.chars().count() <= 24);
    }
}

#[test]
#[ignore = "requires a Windows desktop and a real ConPTY shell"]
fn first_command_updates_open_session_and_persists() {
    use crate::{terminal::Status, Database, Project};
    use gpui::WindowOptions;
    let dir = tempfile::tempdir().expect("project");
    let root = dunce::canonicalize(dir.path()).expect("root");
    let mut db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("db")).expect("connect");
    let mut project = Project::new(root.clone());
    let id = project.model.create_session(Agent::Cmd, root.clone());
    db.save(&mut project).expect("save");
    let (send, result) = std::sync::mpsc::channel();
    gpui_platform::application().run(move |cx| {
        let window = cx.open_window(
            WindowOptions {
                focus: false,
                ..Default::default()
            },
            move |w, cx| {
                cx.new(move |cx| {
                    let this = Workbench::new(root, db, w, cx);
                    let view = cx.entity();
                    cx.spawn(async move |_, cx| {
                        for _ in 0..100 {
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                            let sent = view.update(cx, |v, cx| {
                                let Some(term) = v.terminal(id) else {
                                    return false;
                                };
                                if term.read(cx).status != Status::Live {
                                    return false;
                                }
                                term.update(cx, |t, cx| {
                                    for part in ["echo ", "first", "\r", "echo second\r"] {
                                        t.insert_command(part.into(), cx);
                                    }
                                });
                                true
                            });
                            if sent {
                                break;
                            }
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(300))
                            .await;
                        let ok = view.update(cx, |v, _| {
                            v.flush()
                                && v.database.load(&v.project.root).is_ok_and(|p| {
                                    p.model
                                        .session(id)
                                        .is_some_and(|s| s.label() == "echo first")
                                })
                        });
                        let _ = send.send(ok);
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                    this
                })
            },
        );
        cx.spawn(async move |_| {
            window.await.expect("open");
        })
        .detach();
    });
    assert_eq!(result.try_recv(), Ok(true));
}
