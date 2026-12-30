use super::{run, Repository, Snapshot};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Checkout(String),
    Worktree {
        name: String,
        path: PathBuf,
        open: bool,
    },
    Rename(String),
    Delete,
    Merge,
}

impl Kind {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Checkout(_) => "createBranch",
            Self::Worktree { open: true, .. } => "treeCreateSwitch",
            Self::Worktree { .. } => "branchWorktree",
            Self::Rename(_) => "branchRename",
            Self::Delete => "gitDeleteBranch",
            Self::Merge => "gitMergeBranch",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Operation {
    pub source: String,
    pub oid: git2::Oid,
    pub kind: Kind,
}

pub(crate) fn worktree_path(repo: &Snapshot, name: &str) -> Option<PathBuf> {
    let mut dir = repo.root.file_name()?.to_owned();
    dir.push("-");
    dir.push(name.replace('/', "-"));
    Some(repo.root.with_file_name(dir))
}

pub(crate) fn sibling_path(repo: &Snapshot, directory: &str) -> Option<PathBuf> {
    if crate::confirm::is_invalid_entry_name(directory)
        || directory.ends_with('.')
        || directory.contains('\0')
    {
        return None;
    }
    Some(repo.root.parent()?.join(directory))
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.starts_with('-')
        && name != "HEAD"
        && !name.contains('\0')
        && git2::Branch::name_is_valid(name).unwrap_or(false)
}

impl Operation {
    pub(crate) fn update_favorites(&self, favorites: &mut BTreeSet<String>) -> bool {
        let Some(old) = self.source.strip_prefix("refs/heads/") else {
            return false;
        };
        match &self.kind {
            Kind::Rename(new) if favorites.remove(old) => {
                favorites.insert(new.clone());
                true
            }
            Kind::Delete => favorites.remove(old),
            _ => false,
        }
    }

    pub(super) fn execute(&self, repo: &Repository, now: &Snapshot) -> Result<String, String> {
        let dir = repo.workdir().ok_or("bare")?;
        let source = &self.source;
        let tip = if source == "HEAD" {
            now.head_oid
        } else {
            now.tips.get(source).copied()
        };
        if tip != Some(self.oid) {
            return Err("stale".into());
        }
        let local = || source.strip_prefix("refs/heads/").ok_or("stale");
        match &self.kind {
            Kind::Rename(name) | Kind::Checkout(name) | Kind::Worktree { name, .. } => {
                if !valid_name(name) || now.branches.contains(name) {
                    return Err("branchInvalid".into());
                }
            }
            _ => {}
        }
        if matches!(self.kind, Kind::Checkout(_) | Kind::Merge) && !now.changes.is_empty() {
            return Err("dirty".into());
        }
        match &self.kind {
            Kind::Rename(name) => run(dir, &["branch", "-m", "--", local()?, name]),
            Kind::Delete => run(dir, &["branch", "-d", "--", local()?]),
            Kind::Merge => {
                local()?;
                if !repo.head().is_ok_and(|h| h.is_branch()) {
                    return Err("gitDetached".into());
                }
                run(dir, &["merge", "--no-edit", "--", source])
            }
            Kind::Checkout(name) if source.starts_with("refs/remotes/") => {
                run(dir, &["switch", "--track", "-c", name, source])
            }
            Kind::Checkout(name) if source.starts_with("refs/tags/") => {
                run(dir, &["switch", "--no-track", "-c", name, source])
            }
            Kind::Checkout(_) => Err("stale".into()),
            Kind::Worktree { name, path, open } => {
                let expected = if *open {
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .and_then(|s| sibling_path(now, s))
                } else {
                    worktree_path(now, name)
                };
                if expected.as_ref() != Some(path)
                    || path.symlink_metadata().is_ok()
                    || path.try_exists().unwrap_or(true)
                {
                    return Err("branchPathTaken".into());
                }
                run(
                    dir,
                    &[
                        "worktree",
                        "add",
                        "-b",
                        name,
                        "--",
                        path.to_str().ok_or("branchInvalid")?,
                        &self.oid.to_string(),
                    ],
                )
            }
        }
    }
}
