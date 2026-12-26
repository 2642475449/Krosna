//! Windows 默认终端 Shell 的自动探测、标识解析与启动命令构造。

use portable_pty::CommandBuilder;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellKind {
    PowerShell,
    Pwsh,
    Cmd,
    GitBash,
    Wsl(String),
    Nushell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellProfile {
    pub id: String,
    pub label: String,
    pub kind: ShellKind,
    pub installed: bool,
}

impl ShellKind {
    pub fn id(&self) -> String {
        match self {
            Self::PowerShell => "powershell".into(),
            Self::Pwsh => "pwsh".into(),
            Self::Cmd => "cmd".into(),
            Self::GitBash => "git-bash".into(),
            Self::Wsl(distro) => format!("wsl:{distro}"),
            Self::Nushell => "nushell".into(),
        }
    }

    pub fn fallback_label(&self) -> String {
        match self {
            Self::PowerShell => "PowerShell".into(),
            Self::Pwsh => "PowerShell 7".into(),
            Self::Cmd => "CMD".into(),
            Self::GitBash => "Git Bash".into(),
            Self::Wsl(distro) => format!("WSL ({distro})"),
            Self::Nushell => "Nushell".into(),
        }
    }

    pub fn is_cmd(&self) -> bool {
        matches!(self, Self::Cmd)
    }
}

pub fn parse_id(id: &str) -> Option<ShellKind> {
    let id = id.trim();
    match id {
        "powershell" => Some(ShellKind::PowerShell),
        "pwsh" => Some(ShellKind::Pwsh),
        "cmd" => Some(ShellKind::Cmd),
        "git-bash" => Some(ShellKind::GitBash),
        "nushell" => Some(ShellKind::Nushell),
        _ => id
            .strip_prefix("wsl:")
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| ShellKind::Wsl(name.to_owned())),
    }
}

fn system_path(file: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join("System32")
        .join(file)
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in names {
            for ext in ["exe", "com", "cmd", "bat"] {
                let candidate = dir.join(format!("{name}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub fn find_pwsh() -> Option<PathBuf> {
    if let Some(path) = find_in_path(&["pwsh"]) {
        return Some(path);
    }
    for env_key in ["ProgramFiles", "ProgramW6432"] {
        if let Some(base) = std::env::var_os(env_key) {
            let candidate = PathBuf::from(base).join("PowerShell").join("7").join("pwsh.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn find_git_bash() -> Option<PathBuf> {
    if let Some(git) = find_in_path(&["git"]) {
        if let Some(parent) = git.parent() {
            // 常见布局：<Git>\cmd\git.exe 或 <Git>\bin\git.exe -> <Git>\bin\bash.exe
            let direct = parent.join("bash.exe");
            if direct.is_file() {
                return Some(direct);
            }
            if let Some(root) = parent.parent() {
                let via_root = root.join("bin").join("bash.exe");
                if via_root.is_file() {
                    return Some(via_root);
                }
            }
        }
    }
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = std::env::var_os(env_key) {
            let candidate = PathBuf::from(base).join("Git").join("bin").join("bash.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(local)
            .join("Programs")
            .join("Git")
            .join("bin")
            .join("bash.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn find_nushell() -> Option<PathBuf> {
    find_in_path(&["nu"])
}

fn decode_wsl_output(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes.len() % 2 == 0 && bytes.contains(&0) {
        let words: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&words)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn parse_wsl_distros(raw: &str) -> Vec<String> {
    raw.trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.trim().trim_matches('\0').trim())
        .filter(|name| {
            !name.is_empty()
                && !name.eq_ignore_ascii_case("docker-desktop")
                && !name.eq_ignore_ascii_case("docker-desktop-data")
        })
        .map(str::to_owned)
        .collect()
}

pub fn detect_wsl_distros() -> Vec<String> {
    let wsl = system_path("wsl.exe");
    if !wsl.is_file() {
        return Vec::new();
    }
    let mut cmd = std::process::Command::new(wsl);
    cmd.args(["-l", "-q"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    parse_wsl_distros(&decode_wsl_output(&output.stdout))
}

pub fn detect() -> Vec<ShellProfile> {
    let mut list = vec![
        ShellProfile {
            id: ShellKind::PowerShell.id(),
            label: ShellKind::PowerShell.fallback_label(),
            kind: ShellKind::PowerShell,
            installed: true,
        },
        ShellProfile {
            id: ShellKind::Cmd.id(),
            label: ShellKind::Cmd.fallback_label(),
            kind: ShellKind::Cmd,
            installed: true,
        },
        {
            let kind = ShellKind::Pwsh;
            ShellProfile {
                id: kind.id(),
                label: kind.fallback_label(),
                kind,
                installed: find_pwsh().is_some(),
            }
        },
        {
            let kind = ShellKind::GitBash;
            ShellProfile {
                id: kind.id(),
                label: kind.fallback_label(),
                kind,
                installed: find_git_bash().is_some(),
            }
        },
    ];
    let distros = detect_wsl_distros();
    if distros.is_empty() {
        let kind = ShellKind::Wsl(String::new());
        list.push(ShellProfile {
            id: "wsl".into(),
            label: "WSL".into(),
            kind,
            installed: false,
        });
    } else {
        for distro in distros {
            let kind = ShellKind::Wsl(distro);
            list.push(ShellProfile {
                id: kind.id(),
                label: kind.fallback_label(),
                kind,
                installed: true,
            });
        }
    }
    let kind = ShellKind::Nushell;
    list.push(ShellProfile {
        id: kind.id(),
        label: kind.fallback_label(),
        kind,
        installed: find_nushell().is_some(),
    });
    list
}

pub fn detected() -> &'static [ShellProfile] {
    static CACHE: OnceLock<Vec<ShellProfile>> = OnceLock::new();
    CACHE.get_or_init(detect)
}

pub fn build_command(kind: &ShellKind, cwd: &Path) -> Result<CommandBuilder, String> {
    match kind {
        ShellKind::PowerShell => {
            let mut cmd = CommandBuilder::new(system_path("WindowsPowerShell/v1.0/powershell.exe"));
            cmd.arg("-NoLogo");
            Ok(cmd)
        }
        ShellKind::Pwsh => {
            let path = find_pwsh().ok_or_else(|| "PowerShell 7 (pwsh) not found".to_string())?;
            let mut cmd = CommandBuilder::new(path);
            cmd.arg("-NoLogo");
            Ok(cmd)
        }
        ShellKind::Cmd => {
            let mut cmd = CommandBuilder::new(system_path("cmd.exe"));
            cmd.arg("/d");
            Ok(cmd)
        }
        ShellKind::GitBash => {
            let path = find_git_bash().ok_or_else(|| "Git Bash not found".to_string())?;
            let mut cmd = CommandBuilder::new(path);
            cmd.env("CHERE_INVOKING", "1");
            cmd.args(["--login", "-i"]);
            Ok(cmd)
        }
        ShellKind::Wsl(distro) => {
            let wsl = system_path("wsl.exe");
            if !wsl.is_file() {
                return Err("WSL not found".to_string());
            }
            let mut cmd = CommandBuilder::new(wsl);
            cmd.args(["-d", distro, "--cd"]);
            cmd.arg(cwd);
            Ok(cmd)
        }
        ShellKind::Nushell => {
            let path = find_nushell().ok_or_else(|| "Nushell (nu) not found".to_string())?;
            Ok(CommandBuilder::new(path))
        }
    }
}

pub fn append_script_args(cmd: &mut CommandBuilder, kind: &ShellKind, script: String) {
    match kind {
        ShellKind::Cmd => {
            cmd.args(["/s", "/c", script.as_str()]);
        }
        ShellKind::PowerShell | ShellKind::Pwsh => {
            // 以数据传递，避免二次解析引号、变量及中文路径。
            cmd.env("KROSNA_RUN_SCRIPT", script);
            cmd.args([
                "-Command",
                r#"
$s = $env:KROSNA_RUN_SCRIPT
Remove-Item Env:KROSNA_RUN_SCRIPT
$global:LASTEXITCODE = 0
try {
    Write-Host "PS $PWD> $s"
    . ([scriptblock]::Create($s))
    $ok = $?
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    if (!$ok) { exit 1 }
} catch { Write-Error $_; exit 1 }
"#,
            ]);
        }
        ShellKind::GitBash | ShellKind::Nushell => {
            cmd.args(["-c", script.as_str()]);
        }
        ShellKind::Wsl(_) => {
            cmd.args(["--", "sh", "-lc", script.as_str()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_shell_ids_and_labels() {
        assert_eq!(parse_id("powershell"), Some(ShellKind::PowerShell));
        assert_eq!(parse_id("pwsh"), Some(ShellKind::Pwsh));
        assert_eq!(parse_id("cmd"), Some(ShellKind::Cmd));
        assert_eq!(parse_id("git-bash"), Some(ShellKind::GitBash));
        assert_eq!(parse_id("nushell"), Some(ShellKind::Nushell));
        assert_eq!(
            parse_id("wsl:Ubuntu-24.04"),
            Some(ShellKind::Wsl("Ubuntu-24.04".into()))
        );
        assert_eq!(parse_id("wsl:   "), None);
        assert_eq!(parse_id("unknown"), None);
        assert_eq!(
            ShellKind::Wsl("Debian".into()).fallback_label(),
            "WSL (Debian)"
        );
    }

    #[test]
    fn wsl_output_decoding_and_filtering() {
        let utf16: Vec<u8> = "\u{feff}docker-desktop\r\nUbuntu\r\ndocker-desktop-data\r\nDebian\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let decoded = decode_wsl_output(&utf16);
        assert_eq!(parse_wsl_distros(&decoded), vec!["Ubuntu", "Debian"]);
        assert_eq!(
            parse_wsl_distros("docker-desktop\nAlpine\n"),
            vec!["Alpine"]
        );
    }
}
