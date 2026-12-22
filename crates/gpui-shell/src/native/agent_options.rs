use crate::{agent_panel::permission_args, model::Agent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Options(pub BTreeMap<String, String>);
pub struct Field(
    pub &'static str,
    pub &'static str,
    pub &'static [&'static str],
);
pub fn fields(a: Agent) -> &'static [Field] {
    match a {
        Agent::Claude => &[Field(
            "effort",
            "effort",
            &["inherit", "low", "medium", "high", "xhigh", "max"],
        )],
        Agent::Codex => &[
            Field("effort", "effort", &["inherit", "low", "medium", "high"]),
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
impl Options {
    // 持久化内容只能选择静态参数，不能作为命令文本执行。
    pub fn value(&self, f: &Field) -> &'static str {
        f.2.iter()
            .copied()
            .find(|v| self.0.get(f.0).is_some_and(|s| s == *v))
            .unwrap_or(f.2[0])
    }
    pub fn args(&self, a: Agent, yolo: bool, effort: usize) -> Vec<&'static str> {
        let mut out = Vec::new();
        // 与旧版 Windows 启动方式一致，让 Hook 继承当前 PTY 的会话 ID 和回调端口。
        if cfg!(windows) && a == Agent::Codex {
            out.push("--no-daemon");
        }
        out.extend_from_slice(permission_args(a, yolo));
        for f in fields(a) {
            let v = self.value(f);
            if f.0 == "effort" && a == Agent::Codex {
                match crate::model::effort(effort).unwrap_or(v) {
                    "low" => out.extend(["-c", "model_reasoning_effort=low"]),
                    "medium" => out.extend(["-c", "model_reasoning_effort=medium"]),
                    "high" => out.extend(["-c", "model_reasoning_effort=high"]),
                    _ => (),
                }
                continue;
            }
            if v == f.2[0] {
                continue;
            }
            match f.0 {
                "effort" => out.extend(["--effort", v]),
                "approvalMode" if !yolo => out.extend(["--ask-for-approval", v]),
                "sandboxMode" if !yolo => out.extend(["--sandbox", v]),
                "mode" => out.extend(["--mode", v]),
                "permissionMode" if !yolo => out.extend(["--permission-mode", v]),
                "sandbox" if a == Agent::Antigravity => out.push("--sandbox"),
                "sandbox" => out.extend(["--sandbox", v]),
                _ => (),
            }
        }
        out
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
    assert_eq!(codex.starts_with(&["--no-daemon"]), cfg!(windows));
    assert_eq!(
        codex.strip_prefix(&["--no-daemon"]).unwrap_or(&codex),
        [
            "--dangerously-bypass-approvals-and-sandbox",
            "-c",
            "model_reasoning_effort=high"
        ]
    );
    assert!(o[1].args(Agent::Codex, false, 0).contains(&"read-only"));
    assert_eq!(o[0].args(Agent::Claude, false, 0), ["--effort", "max"]);
    assert_eq!(o[2].args(Agent::Antigravity, false, 0), ["--sandbox"]);
    assert!(o[6].args(Agent::Grok, false, 0).is_empty());
}
