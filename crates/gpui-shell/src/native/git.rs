pub mod conflict;
pub(super) mod details;
pub(super) mod log;
#[path = "../../../../src-tauri/src/commands/git/process.rs"]
mod process;
#[cfg(test)]
mod tests;
use git2::{BranchType, Repository, RepositoryState, Status, StatusOptions};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Stdio,
};
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Change {
    pub path: String,
    pub staged: bool,
    pub code: char,
}
#[derive(Clone, Debug)]
pub enum Action {
    Resolve(String, String, Vec<conflict::Choice>),
    Init,
    Refresh,
    Diff(Change),
    Show(String),
    ShowFile(git2::Oid, String, Option<String>),
    FileHistory(PathBuf),
    Toggle(Change),
    StageAll,
    UnstageAll,
    Commit(String),
    StageAllAndCommit(String, Option<[u8; 32]>),
    Create(String),
    Switch(String),
    Fetch,
    Pull,
    Push,
}
impl Action {
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            Self::Refresh | Self::Diff(_) | Self::Show(_) | Self::ShowFile(..) | Self::FileHistory(_)
        )
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Resolve(..) => "resolveFile",
            Self::Init => "gitInitAction",
            Self::Refresh => "refresh",
            Self::Diff(_) | Self::Show(_) | Self::ShowFile(..) | Self::FileHistory(_) => "diff",
            Self::Toggle(c) => {
                if c.staged {
                    "unstage"
                } else {
                    "stage"
                }
            }
            Self::StageAll => "gitStageAll",
            Self::UnstageAll => "gitUnstage",
            Self::Commit(_) => "gitCommit",
            Self::StageAllAndCommit(..) => "gitStageAllAndCommit",
            Self::Create(_) => "createBranch",
            Self::Switch(_) => "switchBranch",
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
        }
    }
}
#[derive(Default)]
pub struct Snapshot {
    pub root: PathBuf,
    pub branch: String,
    pub branches: Vec<String>,
    pub history: Vec<(String, String)>,
    pub changes: Vec<Change>,
    pub stats: std::collections::HashMap<(bool, String), (usize, usize)>,
    pub graph: Vec<details::Node>,
    pub graph_more: bool,
    pub changed_files: usize,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub blocked: bool,
    pub finish_merge: bool,
    target: Option<(String, String)>,
    pub stamp: String,
    pub worktree: Option<[u8; 32]>,
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(super) mod preferences;
#[allow(dead_code)]
pub(crate) mod ai {
    include!("../../../../src-tauri/src/commands/git/ai_core.rs");

    fn open_repo(path: &str) -> Result<git2::Repository, String> {
        git2::Repository::discover(path).map_err(super::error)
    }

    fn run_git_text_command(path: &str, args: &[&str]) -> Result<String, String> {
        super::run(std::path::Path::new(path), args)
    }

    struct BranchInfo {
        branch_name: String,
    }

    fn resolve_branch_info(repo: &git2::Repository) -> Result<BranchInfo, git2::Error> {
        Ok(BranchInfo {
            branch_name: repo.head()?.shorthand().unwrap_or("HEAD").to_owned(),
        })
    }
}

pub(crate) const GRAPH_PAGE_SIZE: usize = 100;

fn collect_graph(
    repo: &Repository,
    branch: &str,
    head_oid: Option<git2::Oid>,
    limit: usize,
) -> Result<(Vec<(String, String)>, Vec<details::Node>, bool), String> {
    let mut walk = repo.revwalk().map_err(error)?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .map_err(error)?;
    walk.push_head().map_err(error)?;
    for glob in ["refs/heads/*", "refs/remotes/*", "refs/tags/*"] {
        let _ = walk.push_glob(glob);
    }
    let mut commits = Vec::new();
    for oid in walk.take(limit.saturating_add(1)) {
        let commit = repo.find_commit(oid.map_err(error)?).map_err(error)?;
        commits.push(commit);
    }
    let more = commits.len() > limit;
    commits.truncate(limit);
    let refs = details::collect_refs(repo, head_oid, (!branch.is_empty()).then_some(branch));
    let history = commits
        .iter()
        .map(|commit| {
            (
                commit.id().to_string(),
                commit.summary().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let graph = details::layout(&commits, &refs, head_oid);
    Ok((history, graph, more))
}

pub(crate) fn graph_page(
    path: &Path,
    limit: usize,
) -> Result<(Vec<(String, String)>, Vec<details::Node>, bool), String> {
    let repo = Repository::discover(path).map_err(error)?;
    let head = repo.head().ok();
    let branch = head
        .as_ref()
        .and_then(|h| h.shorthand().map(str::to_owned))
        .unwrap_or_default();
    let head_oid = head.as_ref().and_then(|h| h.target());
    if head.is_none() {
        return Ok((Vec::new(), Vec::new(), false));
    }
    collect_graph(&repo, &branch, head_oid, limit)
}

pub(super) fn background_fetch(root: &Path) -> Result<String, String> {
    run(root, &["fetch", "--quiet", "--no-recurse-submodules"])
}

fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = process::git_command();
    command
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .args(["--no-pager", "--literal-pathspecs", "-c", "color.ui=false"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(key);
    }
    let mut child = command.spawn().map_err(error)?;
    // 限制预览体积，同时持续排空两个管道。
    let read = |mut pipe: Box<dyn Read + Send>| {
        let mut bytes = vec![];
        let _ = pipe.by_ref().take(256 * 1024).read_to_end(&mut bytes);
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let err = child.stderr.take().ok_or("stderr")?;
    let stderr = std::thread::spawn(move || read(Box::new(err)));
    let out = read(Box::new(child.stdout.take().ok_or("stdout")?));
    let status = child.wait().map_err(error)?;
    let err = stderr.join().map_err(|_| "stderr")?;
    if status.success() {
        Ok(out)
    } else {
        Err(format!("{err}{out}").trim().to_owned())
    }
}
pub fn inspect(path: &Path) -> Result<Snapshot, String> {
    inspect_inner(path, false)
}
pub fn inspect_sidebar(path: &Path) -> Result<Snapshot, String> {
    inspect_inner(path, true)
}
fn inspect_inner(path: &Path, details: bool) -> Result<Snapshot, String> {
    let repo = Repository::discover(path).map_err(|e| {
        if e.code() == git2::ErrorCode::NotFound {
            "noRepo".into()
        } else {
            error(e)
        }
    })?;
    let root = repo.workdir().ok_or("bare")?.to_owned();
    let head = repo.head().ok();
    let branch = head
        .as_ref()
        .and_then(|h| h.shorthand().map(str::to_owned))
        .or_else(|| {
            repo.find_reference("HEAD")
                .ok()?
                .symbolic_target()?
                .strip_prefix("refs/heads/")
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let mut s = Snapshot {
        root,
        branch,
        blocked: repo.state() != RepositoryState::Clean,
        ..Default::default()
    };
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .renames_head_to_index(false);
    for entry in repo.statuses(Some(&mut opts)).map_err(error)?.iter() {
        let status = entry.status();
        let path = entry.path().ok_or("UTF-8")?.to_owned();
        s.changed_files += 1;
        if status.is_conflicted() {
            s.blocked = true;
            s.changes.push(Change {
                path,
                staged: false,
                code: 'U',
            });
            continue;
        }
        for (staged, flags) in [
            (
                true,
                [
                    Status::INDEX_NEW,
                    Status::INDEX_DELETED,
                    Status::INDEX_MODIFIED,
                    Status::INDEX_TYPECHANGE,
                ],
            ),
            (
                false,
                [
                    Status::WT_NEW,
                    Status::WT_DELETED,
                    Status::WT_MODIFIED,
                    Status::WT_TYPECHANGE,
                ],
            ),
        ] {
            if let Some(i) = flags.iter().position(|flag| status.intersects(*flag)) {
                s.changes.push(Change {
                    path: path.clone(),
                    staged,
                    code: ['A', 'D', 'M', 'T'][i],
                });
            }
        }
    }
    for branch in repo.branches(Some(BranchType::Local)).map_err(error)? {
        let (b, _) = branch.map_err(error)?;
        if b.is_head() {
            if let Ok(u) = b.upstream() {
                s.upstream = u.name().ok().flatten().map(str::to_owned);
                if let (Some(local), Some(remote)) = (b.get().target(), u.get().target()) {
                    if let Ok((ahead, behind)) = repo.graph_ahead_behind(local, remote) {
                        s.ahead = ahead;
                        s.behind = behind;
                    }
                }
            }
        }
        if let Some(name) = b.name().map_err(error)? {
            s.branches.push(name.into())
        }
    }
    s.branches.sort();
    if head.is_some() {
        let head_oid = head.as_ref().and_then(|h| h.target());
        let (history, graph, more) = collect_graph(&repo, &s.branch, head_oid, GRAPH_PAGE_SIZE)?;
        s.history = history;
        s.graph = graph;
        s.graph_more = more;
    }
    if details {
        details::counts(&mut s);
    }
    let index = repo.index().map_err(error)?;
    if s.upstream.is_some() {
        let config = repo.config().map_err(error)?;
        let key = format!("branch.{}", s.branch);
        let remote = config.get_string(&format!("{key}.remote")).map_err(error)?;
        let merge = config.get_string(&format!("{key}.merge")).map_err(error)?;
        if remote != "." && merge.starts_with("refs/heads/") && repo.find_remote(&remote).is_ok() {
            s.target = Some((remote, merge));
        }
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut stamp = DefaultHasher::new();
    if repo.state() == RepositoryState::Merge {
        std::fs::read(repo.path().join("MERGE_HEAD"))
            .map_err(error)?
            .hash(&mut stamp);
        s.finish_merge = !s.changes.iter().any(|change| change.code == 'U');
    }
    (&s.root, &s.branch, &s.target, head.and_then(|h| h.target())).hash(&mut stamp);
    for entry in index.iter() {
        (entry.path, entry.mode, entry.id).hash(&mut stamp);
    }
    s.stamp = format!("{:016x}", stamp.finish());
    if !s.blocked && !s.changes.is_empty() && !s.changes.iter().any(|c| c.staged) {
        s.worktree = worktree_digest(&s.root, &s.changes).ok();
    }
    Ok(s)
}

// 仅一键提交使用工作区指纹，普通提交仍只校验暂存区和分支。
fn worktree_digest(root: &Path, changes: &[Change]) -> Result<[u8; 32], String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for change in changes {
        hash.update((change.path.len() as u64).to_le_bytes());
        hash.update(change.path.as_bytes());
        hash.update([change.code as u8]);
        let path = root.join(&change.path);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && change.code == 'D' => continue,
            Ok(meta) if meta.is_symlink() => {
                hash.update(b"link");
                let target = std::fs::read_link(path).map_err(error)?;
                hash.update((target.as_os_str().len() as u64).to_le_bytes());
                hash.update(target.as_os_str().as_encoded_bytes());
            }
            Ok(meta) if meta.is_file() => {
                hash.update(b"file");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    hash.update(meta.permissions().mode().to_le_bytes());
                }
                let oid = git2::Oid::hash_file(git2::ObjectType::Blob, path).map_err(error)?;
                hash.update(oid.as_bytes());
            }
            Ok(meta) if meta.is_dir() => {
                let submodule = Repository::open(path).map_err(error)?;
                let head = submodule.head().map_err(error)?.target().ok_or("stale")?;
                hash.update(b"gitlink");
                hash.update(head.as_bytes());
            }
            _ => return Err("stale".into()),
        }
    }
    Ok(hash.finalize().into())
}
pub fn execute(path: &Path, action: &Action, expected: &str) -> Result<String, String> {
    if matches!(action, Action::Init) {
        return run(path, &["init"]);
    }
    let repo = Repository::discover(path).map_err(|e| {
        if e.code() == git2::ErrorCode::NotFound {
            "noRepo".into()
        } else {
            error(e)
        }
    })?;
    let dir = repo.workdir().ok_or("bare")?;
    let mut target = None;
    if action.writes() {
        let now = inspect(path)?;
        if now.stamp != expected {
            return Err("stale".into());
        }
        if let Action::Resolve(file, source, choices) = action {
            if !now.changes.iter().any(|c| c.code == 'U' && c.path == *file) {
                return Err("stale".into());
            }
            return conflict::apply(dir, file, source, choices);
        }
        if now.blocked && !(now.finish_merge && matches!(action, Action::Commit(_))) {
            return Err("conflicts".into());
        }
        if matches!(action, Action::Create(_) | Action::Switch(_) | Action::Pull)
            && !now.changes.is_empty()
        {
            return Err("dirty".into());
        }
        if let Action::Toggle(c) = action {
            if !now.changes.contains(c) {
                return Err("stale".into());
            }
        }
        if let Action::StageAllAndCommit(msg, reviewed) = action {
            if msg.trim().is_empty() {
                return Err("message".into());
            }
            if reviewed.is_none() || now.worktree != *reviewed {
                return Err("stale".into());
            }
            run(dir, &["add", "-A"])?;
            // 暂存期间仍可能有外部写入，发现变化后保留暂存区供用户复查。
            let staged = inspect(path)?;
            if staged.blocked
                || staged.branch != now.branch
                || staged.changes.len() != now.changes.len()
                || staged.changes.iter().zip(&now.changes)
                    .any(|(a, b)| !a.staged || a.path != b.path)
                || worktree_digest(dir, &now.changes).ok() != *reviewed
            {
                return Err("stale".into());
            }
            return run(dir, &["commit", "-m", msg.trim()]);
        }
        target = now.target;
    }
    match action {
        Action::Resolve(..) => Err("stale".into()),
        Action::Init | Action::Refresh => Ok(String::new()),
        Action::Toggle(c) => {
            if c.staged {
                run(dir, &["reset", "--quiet", "--", &c.path])
            } else {
                run(dir, &["add", "--", &c.path])
            }
        }
        Action::StageAll => run(dir, &["add", "-A"]),
        Action::UnstageAll => run(dir, &["reset", "--quiet"]),
        Action::Commit(msg) => {
            if msg.trim().is_empty() {
                return Err("message".into());
            }
            run(dir, &["commit", "-m", msg.trim()])
        }
        Action::StageAllAndCommit(..) => Err("stale".into()),
        Action::Create(name) => {
            run(dir, &["check-ref-format", "--branch", name])?;
            run(dir, &["switch", "-c", name])
        }
        Action::Switch(name) => run(dir, &["switch", "--", name]),
        Action::Fetch => run(dir, &["fetch"]),
        Action::Pull | Action::Push => {
            let (remote, reference) = target.ok_or("noUpstream")?;
            if matches!(action, Action::Push) {
                run(
                    dir,
                    &[
                        "push",
                        "--no-follow-tags",
                        "--",
                        &remote,
                        &format!("HEAD:{reference}"),
                    ],
                )
            } else {
                run(dir, &["pull", "--ff-only", "--", &remote, &reference])
            }
        }
        Action::FileHistory(file) => {
            let rel = file.strip_prefix(dir).map_err(error)?;
            let rel = rel.to_str().ok_or("invalid path")?;
            run(
                dir,
                &[
                    "log",
                    "--follow",
                    "--max-count=100",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--format=%h  %ad  %an  %s",
                    "--date=short",
                    "--",
                    rel,
                ],
            )
        }
        Action::ShowFile(oid, file, old) => {
            let commit = repo.find_commit(*oid).map_err(error)?;
            let id = oid.to_string();
            let mut args = vec!["diff-tree", "--root", "-p", "-M", "--no-commit-id",
                "--no-ext-diff", "--no-textconv"];
            let parent;
            if let Some(base) = commit.parent_ids().next() {
                parent = base.to_string();
                args.push(&parent);
            }
            args.extend([id.as_str(), "--", file]);
            if let Some(old) = old {
                args.push(old);
            }
            let patch = run(dir, &args)?;
            // 文件名已在标题栏显示。无文本块时仍保留二进制或重命名说明。
            Ok(match patch.find("\n@@ ") {
                Some(start) => patch[start + 1..].to_owned(),
                None => patch,
            })
        }
        Action::Show(hash) => {
            git2::Oid::from_str(hash).map_err(error)?;
            run(
                dir,
                &[
                    "show",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--format=medium",
                    hash,
                    "--",
                ],
            )
        }
        Action::Diff(c) => {
            if c.code == 'U' {
                return conflict::read(dir, &c.path);
            }
            // 普通差异由原生 DiffPlan 处理，此入口只读取冲突源文件。
            Err("unsupported".into())
        }
    }
}

#[path = "../../../../src-tauri/src/commands/git/preview.rs"]
mod preview;
#[path = "../../../../src-tauri/src/commands/git/line_blame.rs"]
pub(super) mod line_blame;
mod utils {
    pub(super) use super::process::git_command;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use git2::{Repository, RepositoryState};
    use std::path::{Component, Path, PathBuf};
    include!("../../../../src-tauri/src/commands/git/utils_shared.rs");
}
pub(super) mod content {
    use super::utils::{decode_text_content, git_image_data_url, resolve_worktree_file_path};
    use serde::Serialize;
    use std::path::Path;
    include!("../../../../src-tauri/src/commands/git/types_shared.rs");
    include!("../../../../src-tauri/src/commands/git/diff_shared.rs");
}
pub(super) fn snapshot(root: &Path, c: &Change) -> Result<content::GitDiffContentResult, String> {
    let repo = git2::Repository::open(root).map_err(error)?;
    utils::resolve_worktree_file_path(&repo, &c.path)?;
    content::read_diff_content(&repo, &c.path, None, c.staged)
}
pub(super) mod ranges {
    use super::super::editor::dirty_file;
    use super::{preview, utils};
    include!("../../../../src-tauri/src/commands/git/range_shared.rs");
}
