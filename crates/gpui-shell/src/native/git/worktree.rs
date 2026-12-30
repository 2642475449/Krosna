use super::{parse_porcelain_status, run, run_status_bytes, Snapshot};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub oid: String,
    pub main: bool,
    pub missing: bool,
    pub locked: bool,
    pub bare: bool,
}

impl Tree {
    pub(super) fn main(repo: &Snapshot) -> Self {
        Self {
            path: repo.root.clone(),
            branch: (repo.branch != "HEAD").then(|| repo.branch.clone()),
            oid: repo.head_oid.map(|id| id.to_string()).unwrap_or_default(),
            main: true,
            missing: false,
            locked: false,
            bare: false,
        }
    }

    pub fn remove_label(&self) -> &'static str {
        if self.missing {
            "treeClean"
        } else {
            "treeRemove"
        }
    }

    pub fn removable(&self, root: &Path) -> bool {
        !self.main && !self.locked && !self.bare && self.path != root
    }

    pub fn changes(&self) -> Option<usize> {
        if self.missing || self.bare || !self.path.join(".git").exists() {
            return None;
        }
        let bytes = run_status_bytes(&self.path).ok()?;
        Some(parse_porcelain_status(&bytes).ok()?.1)
    }

    pub(super) fn remove(&self, now: &Snapshot) -> Result<String, String> {
        if !self.removable(&now.root)
            || !now.worktrees.contains(self)
            || self.path.try_exists().map_err(super::error)? == self.missing
        {
            return Err("stale".into());
        }
        // 仅移除确认过的目标。忽略文件也可能是本地配置，保留并提示用户处理。
        if !self.missing
            && (!self.path.join(".git").is_file()
                || !run(
                    &self.path,
                    &["status", "--porcelain=v1", "--ignored", "-z", "-uall"],
                )?
                .is_empty())
        {
            return Err("treeDirty".into());
        }
        run(
            &now.root,
            &[
                "worktree",
                "remove",
                "--",
                self.path.to_str().ok_or("stale")?,
            ],
        )
    }
}

pub(crate) fn list(root: &Path) -> Result<Vec<Tree>, String> {
    let output = run(root, &["worktree", "list", "--porcelain", "-z"])?;
    if !output.ends_with("\0\0") {
        return Err("stale".into());
    }
    output
        .split_terminator("\0\0")
        .enumerate()
        .map(|(i, record)| {
            let mut lines = record.split('\0');
            let path = PathBuf::from(
                lines
                    .next()
                    .and_then(|s| s.strip_prefix("worktree "))
                    .ok_or("stale")?,
            );
            let field = |prefix: &str| {
                lines
                    .clone()
                    .find_map(|s| s.strip_prefix(prefix))
                    .map(str::to_owned)
            };
            Ok(Tree {
                main: i == 0,
                missing: !path.is_dir(),
                path,
                branch: field("branch refs/heads/"),
                oid: field("HEAD ").unwrap_or_default(),
                locked: lines
                    .clone()
                    .any(|s| s == "locked" || s.starts_with("locked ")),
                bare: lines.clone().any(|s| s == "bare"),
            })
        })
        .collect()
}
