use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
};

const INDEX: &str = r#"export interface Session {
  id: string;
  title: string;
  status: "ready" | "running";
}

export const defaults = {
  maxSessions: 4,
  historyLines: 1000,
  autoSave: false,
};

export function activeSessions(
  sessions: Session[],
) {
  return sessions;
}

export function displayName(
  session: Session,
) {
  return session.title;
}
"#;

// 每次使用独立目录，保证重新预览不会覆盖上次保存的内容。
pub fn sample() -> Result<PathBuf, Box<dyn Error>> {
    let dir = tempfile::Builder::new()
        .prefix("krosna-preview-")
        .tempdir()?;
    let repo = git2::Repository::init(dir.path())?;
    let name = Path::new("sessions.ts");
    let path = dir.path().join(name);
    fs::write(&path, INDEX)?;
    let mut index = repo.index()?;
    index.add_path(name)?;
    index.write()?;
    let worktree = INDEX
        .replace("maxSessions: 4", "maxSessions: 10")
        .replace("historyLines: 1000", "historyLines: 4096")
        .replace(
            "return sessions;",
            "return sessions.filter(\n    s => s.status === \"running\"\n  );",
        )
        .replace(
            "return session.title;",
            "return session.title.trim()\n    || \"未命名会话\";",
        );
    fs::write(&path, worktree)?;
    drop(index);
    drop(repo);
    let _ = dir.keep();
    println!("{}", path.display());
    Ok(path)
}
