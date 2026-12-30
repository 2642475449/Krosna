pub mod conflict;
pub(crate) mod branch;
pub(crate) mod worktree;
pub(super) mod details;
pub(super) mod log;
pub(super) mod file_history;
pub(super) mod history_file;
#[path = "../../shared/commands/git/process.rs"]
mod process;
#[cfg(test)]
mod tests;
use git2::{BranchType, Repository, RepositoryState};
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitMode {
    Normal,
    Amend,
    Push,
    Sync,
}

#[derive(Clone, Debug)]
pub enum Action {
    Resolve(String, String, Vec<conflict::Choice>),
    Init,
    Refresh,
    Diff(Change),
    Show(String),
    ShowFile(git2::Oid, String, Option<String>),
    Toggle(Change),
    Discard([u8; 32], Change),
    StageAll,
    UnstageAll,
    Commit {
        message: String,
        stage_all: Option<[u8; 32]>,
        mode: CommitMode,
    },
    Create(String),
    Switch(String),
    Branch(branch::Operation),
    RemoveTree(worktree::Tree),
    Fetch,
    AddRemote(String, String),
    SetRemoteUrl(String, String),
    SetUpstream(String),
    Publish(String),
    Pull,
    Push,
    Sync,
    RebaseContinue,
    RebaseAbort,
}
impl Action {
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            Self::Refresh | Self::Diff(_) | Self::Show(_) | Self::ShowFile(..)
        )
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Resolve(..) => "resolveFile",
            Self::Init => "gitInitAction",
            Self::Refresh => "refresh",
            Self::Diff(_) | Self::Show(_) | Self::ShowFile(..) => "diff",
            Self::Toggle(c) => {
                if c.staged {
                    "unstage"
                } else {
                    "stage"
                }
            }
            Self::Discard(_, c) if !c.staged && c.code == 'D' => "gitRestoreFile",
            Self::Discard(..) => "gitContextDiscardChanges",
            Self::StageAll => "gitStageAll",
            Self::UnstageAll => "gitUnstage",
            Self::Commit { mode, stage_all, .. } => match mode {
                CommitMode::Amend => "gitCommitAmend",
                CommitMode::Push => "gitCommitAndPush",
                CommitMode::Sync => "gitCommitAndSync",
                CommitMode::Normal if stage_all.is_some() => "gitStageAllAndCommit",
                CommitMode::Normal => "gitCommit",
            },
            Self::Sync => "gitSyncChanges",
            Self::RebaseContinue => "gitContinueRebase",
            Self::RebaseAbort => "gitAbortRebase",
            Self::Create(_) => "createBranch",
            Self::Switch(_) => "switchBranch",
            Self::Branch(op) => op.kind.label(),
            Self::RemoveTree(tree) => tree.remove_label(),
            Self::Fetch => "gitFetchUpdates",
            Self::AddRemote(..) => "gitAddRemote",
            Self::SetRemoteUrl(..) => "gitManageRemote",
            Self::SetUpstream(_) => "gitSetUpstream",
            Self::Publish(_) => "gitPublish",
            Self::Pull => "pull",
            Self::Push => "push",
        }
    }
}
#[derive(Default)]
pub struct Snapshot {
    pub root: PathBuf,
    pub branch: String,
    pub head_oid: Option<git2::Oid>,
    pub branches: Vec<String>,
    pub worktrees: Vec<worktree::Tree>,
    pub tags: Vec<String>,
    pub tips: std::collections::HashMap<String, git2::Oid>,
    pub history: Vec<(String, String)>,
    pub changes: Vec<Change>,
    pub stats: std::collections::HashMap<(bool, String), (usize, usize)>,
    pub graph: Vec<details::Node>,
    pub graph_more: bool,
    pub changed_files: usize,
    pub upstream: Option<String>,
    pub remotes: Vec<(String, String, String)>,
    pub remote_branches: Vec<String>,
    pub upstream_matches_head: bool,
    pub ahead: usize,
    pub behind: usize,
    pub blocked: bool,
    pub finish_merge: bool,
    pub rebase_in_progress: bool,
    pub(super) target: Option<(String, String)>,
    pub(super) upstream_ref: Option<String>,
    pub stamp: String,
    pub worktree: Option<[u8; 32]>,
}
impl Snapshot {
    pub fn finish_rebase(&self) -> bool {
        self.rebase_in_progress && !self.changes.iter().any(|c| c.code == 'U')
    }
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(super) mod preferences;
#[allow(dead_code)]
pub(crate) mod ai {
    include!("../../shared/commands/git/ai_core.rs");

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

pub(super) fn git_command(dir: &Path, args: &[&str]) -> std::process::Command {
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
    command
}

fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_with_env(dir, args, &[])
}

fn run_with_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Result<String, String> {
    let mut command = git_command(dir, args);
    command.envs(envs.iter().copied());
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
const MAX_STATUS_BYTES: usize = 16 * 1024 * 1024;

fn run_status_bytes(dir: &Path) -> Result<Vec<u8>, String> {
    let mut command = git_command(
        dir,
        &["status", "--porcelain=v1", "-z", "-uall", "--no-renames"],
    );
    // 后台刷新只读状态，不争用索引锁，避免与外部 Git 操作冲突。
    command.env("GIT_OPTIONAL_LOCKS", "0");
    let mut child = command.spawn().map_err(error)?;
    let read_limited = |mut pipe: Box<dyn Read + Send>, limit: usize| -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        pipe.by_ref()
            .take((limit + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(error)?;
        let overflow = bytes.len() > limit;
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        if overflow {
            return Err("git status output too large".into());
        }
        Ok(bytes)
    };
    let mut err = child.stderr.take().ok_or("stderr")?;
    let stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = err.by_ref().take(256 * 1024).read_to_end(&mut bytes);
        let _ = std::io::copy(&mut err, &mut std::io::sink());
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let out = read_limited(
        Box::new(child.stdout.take().ok_or("stdout")?),
        MAX_STATUS_BYTES,
    );
    let status = child.wait().map_err(error)?;
    let err = stderr.join().map_err(|_| "stderr")?;
    let out = out?;
    if status.success() {
        Ok(out)
    } else {
        Err(if err.trim().is_empty() {
            String::from_utf8_lossy(&out).trim().to_owned()
        } else {
            err.trim().to_owned()
        })
    }
}

fn parse_porcelain_status(data: &[u8]) -> Result<(Vec<Change>, usize, bool), String> {
    let mut changes = Vec::new();
    let mut changed_files = 0usize;
    let mut blocked = false;
    let mut parts = data.split(|&b| b == 0);
    while let Some(entry) = parts.next() {
        if entry.is_empty() {
            continue;
        }
        if entry.len() < 4 || entry[2] != b' ' {
            return Err("Invalid git status output".into());
        }
        let (x, y) = (entry[0], entry[1]);
        let path = std::str::from_utf8(&entry[3..])
            .map_err(|_| "UTF-8".to_owned())?
            .to_owned();
        if matches!(x, b'R' | b'C') || matches!(y, b'R' | b'C') {
            let _ = parts.next();
        }
        if (x, y) == (b'!', b'!') {
            continue;
        }
        if (x, y) == (b'?', b'?') {
            changed_files += 1;
            changes.push(Change {
                path,
                staged: false,
                code: 'A',
            });
            continue;
        }
        if matches!((x, y), (b'U', _) | (_, b'U') | (b'D', b'D') | (b'A', b'A')) {
            changed_files += 1;
            blocked = true;
            changes.push(Change {
                path,
                staged: false,
                code: 'U',
            });
            continue;
        }
        let map_code = |byte: u8| match byte {
            b'A' | b'C' => Some('A'),
            b'D' => Some('D'),
            b'M' => Some('M'),
            b'R' => Some('R'),
            b'T' => Some('T'),
            _ => None,
        };
        let staged_code = map_code(x);
        let worktree_code = map_code(y);
        if staged_code.is_some() || worktree_code.is_some() {
            changed_files += 1;
            if let Some(code) = staged_code {
                changes.push(Change {
                    path: path.clone(),
                    staged: true,
                    code,
                });
            }
            if let Some(code) = worktree_code {
                changes.push(Change {
                    path,
                    staged: false,
                    code,
                });
            }
        }
    }
    Ok((changes, changed_files, blocked))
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
        head_oid: head.as_ref().and_then(|h| h.target()),
        blocked: repo.state() != RepositoryState::Clean,
        ..Default::default()
    };
    // 统一使用 git CLI 查询状态，避免 libgit2 在大小写不敏感索引场景下误报删除。
    if repo.is_worktree() || repo.worktrees().is_ok_and(|trees| !trees.is_empty()) {
        s.worktrees = worktree::list(&s.root).unwrap_or_default();
    } else {
        s.worktrees.push(worktree::Tree::main(&s));
    }
    let status_bytes = run_status_bytes(&s.root)?;
    let (changes, changed_files, has_conflicts) = parse_porcelain_status(&status_bytes)?;
    s.changes = changes;
    s.changed_files = changed_files;
    if has_conflicts {
        s.blocked = true;
    }
    for branch in repo.branches(Some(BranchType::Local)).map_err(error)? {
        let (b, _) = branch.map_err(error)?;
        if b.is_head() {
            if let Ok(u) = b.upstream() {
                s.upstream = u.name().ok().flatten().map(str::to_owned);
                if let (Some(local), Some(remote)) = (b.get().target(), u.get().target()) {
                    s.upstream_matches_head = local == remote;
                    if let Ok((ahead, behind)) = repo.graph_ahead_behind(local, remote) {
                        s.ahead = ahead;
                        s.behind = behind;
                    }
                }
            }
        }
        if let Some(name) = b.name().map_err(error)? {
            if let Some(oid) = b.get().target() {
                s.tips.insert(format!("refs/heads/{name}"), oid);
            }
            s.branches.push(name.into())
        }
    }
    s.branches.sort();
    if let Ok(names) = repo.remotes() {
        for name in names.iter().flatten() {
            let Ok(remote) = repo.find_remote(name) else { continue };
            let url = remote.url().unwrap_or_default();
            s.remotes.push((name.into(), url.into(), remote.pushurl().unwrap_or(url).into()));
        }
    }
    // 状态栏也能打开分支选择器，轻量快照同样需要远程引用和标签。
    for (prefix, names) in [("refs/remotes/", &mut s.remote_branches), ("refs/tags/", &mut s.tags)] {
        for reference in repo.references_glob(&format!("{prefix}*")).map_err(error)? {
            let reference = reference.map_err(error)?;
            if let (Some(full), Some(oid)) = (reference.name(), reference.target()) {
                if let Some(name) = full.strip_prefix(prefix) {
                    names.push(name.to_owned());
                    s.tips.insert(full.to_owned(), oid);
                }
            }
        }
        names.sort();
    }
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
        if let Some(u) = &s.upstream {
            let full = format!("refs/remotes/{u}");
            if repo.find_reference(&full).is_ok() {
                s.upstream_ref = Some(full);
            }
        }
    }
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut stamp = DefaultHasher::new();
    let state = repo.state();
    if state == RepositoryState::Merge {
        std::fs::read(repo.path().join("MERGE_HEAD"))
            .map_err(error)?
            .hash(&mut stamp);
        s.finish_merge = !s.changes.iter().any(|change| change.code == 'U');
    } else if matches!(
        state,
        RepositoryState::Rebase | RepositoryState::RebaseInteractive | RepositoryState::RebaseMerge
    ) {
        s.rebase_in_progress = true;
        if let Ok(head_bytes) = std::fs::read(repo.path().join("rebase-merge/orig-head"))
            .or_else(|_| std::fs::read(repo.path().join("rebase-apply/orig-head")))
        {
            head_bytes.hash(&mut stamp);
        }
    }
    (&s.root, &s.branch, &s.target, head.and_then(|h| h.target())).hash(&mut stamp);
    s.remotes.hash(&mut stamp);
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
pub(super) fn discard_digest(root: &Path, change: &Change) -> Result<[u8; 32], String> {
    let path = root.join(&change.path);
    if crate::editor::dirty_file(&path) {
        return Err("dirty".into());
    }
    // 目录可能包含未列出的文件，不能仅凭子模块 HEAD 判断内容未变。
    if path.is_dir() {
        return Err("stale".into());
    }
    worktree_digest(root, std::slice::from_ref(change))
}

fn is_push_rejected(err: &str) -> bool {
    let lower = err.to_ascii_lowercase();
    lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("rejected")
        || lower.contains("remote contains work")
}

fn fetch_upstream_ref(
    dir: &Path,
    remote: &str,
    reference: &str,
    upstream_ref: Option<&str>,
) -> Result<String, String> {
    if let Some(local_ref) = upstream_ref {
        let spec = format!("+{reference}:{local_ref}");
        run(dir, &["fetch", "--", remote, &spec])
    } else {
        run(dir, &["fetch", "--", remote, reference])
    }
}

// 本地提交成功后单独返回提交 OID 与远程错误，避免刷新失败或 rebase 后误报。
pub fn workflow(
    path: &Path,
    action: &Action,
    expected: &str,
) -> (Result<String, String>, Option<(Option<git2::Oid>, String)>) {
    let next = match action {
        Action::Commit { mode: CommitMode::Push, .. } => Action::Push,
        Action::Commit { mode: CommitMode::Sync, .. } => Action::Sync,
        _ => return (execute(path, action, expected), None),
    };
    let before = match inspect(path) {
        Ok(s) if s.stamp == expected && s.target.is_some() => s,
        Ok(_) => return (Err("stale".into()), None),
        Err(e) => return (Err(e), None),
    };
    let result = execute(path, action, expected);
    if result.is_err() {
        return (result, None);
    }
    let after = inspect(path);
    let created = after.as_ref().ok().and_then(|s| s.head_oid);
    let remote = after.and_then(|after| {
        if after.branch != before.branch || after.target != before.target {
            return Err("stale".into());
        }
        execute(path, &next, &after.stamp)
    });
    if let Err(ref push_err) = remote {
        if matches!(next, Action::Push) && is_push_rejected(push_err) {
            // 仅在远端拒绝推进时更新上游计数，避免离线或超时错误再次阻塞。
            if let Some((remote, reference)) = before.target {
                let _ = fetch_upstream_ref(
                    &before.root,
                    &remote,
                    &reference,
                    before.upstream_ref.as_deref(),
                );
            }
        }
    }
    (result, remote.err().map(|e| (created, e)))
}

pub(super) fn valid_remote(name: &str, url: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && !name.contains('\0')
        && git2::Remote::is_valid_name(name)
        && !url.is_empty() && !url.starts_with('-') && !url.contains(['\r', '\n', '\0'])
        && !url.split_once("::").is_some_and(|(prefix, _)| !prefix.contains(['/', ':']))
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
    let mut upstream_ref = None;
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
        let allow_rebase_action = now.rebase_in_progress
            && matches!(action, Action::RebaseAbort)
            || now.finish_rebase() && matches!(action, Action::RebaseContinue);
        if now.blocked
            && !allow_rebase_action
            && !(now.finish_merge
                && matches!(
                    action,
                    Action::Commit {
                        mode: CommitMode::Normal,
                        stage_all: None,
                        ..
                    }
                ))
        {
            return Err("conflicts".into());
        }
        if matches!(action, Action::RebaseContinue) && !now.finish_rebase() {
            return Err("conflicts".into());
        }
        if matches!(action, Action::RebaseAbort) && !now.rebase_in_progress {
            return Err("stale".into());
        }
        if matches!(action, Action::Create(_) | Action::Switch(_) | Action::Pull | Action::Sync)
            && !now.changes.is_empty()
        {
            return Err("dirty".into());
        }
        if let Action::RemoveTree(tree) = action {
            return tree.remove(&now);
        }
        if let Action::Branch(op) = action {
            return op.execute(&repo, &now);
        }
        if let Action::Toggle(c) = action {
            if !now.changes.contains(c) {
                return Err("stale".into());
            }
        }
        if let Action::Discard(_, c) = action {
            if c.code == 'U' {
                return Err("conflicts".into());
            }
            if c.staged || !now.changes.contains(c) {
                return Err("stale".into());
            }
        }
        if let Action::Commit { message: msg, stage_all: Some(reviewed), .. } = action {
            if msg.trim().is_empty() {
                return Err("message".into());
            }
            if now.worktree != Some(*reviewed) {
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
                || worktree_digest(dir, &now.changes).ok() != Some(*reviewed)
            {
                return Err("stale".into());
            }
        }
        match action {
            Action::AddRemote(name, url) | Action::SetRemoteUrl(name, url) => {
                if !valid_remote(name, url) {
                    return Err("gitInvalidRemote".into());
                }
                let op = if matches!(action, Action::AddRemote(..)) { "add" } else { "set-url" };
                return run(dir, &["remote", op, "--", name, url]);
            }
            Action::SetUpstream(_) | Action::Publish(_) => {
                let head = repo.head().map_err(|_| "gitConnectRemoteDetached")?;
                if !head.is_branch() || head.shorthand() != Some(&now.branch) {
                    return Err("gitConnectRemoteDetached".into());
                }
                if let Action::SetUpstream(name) = action {
                    let reference = format!("refs/remotes/{name}");
                    let upstream = repo.find_reference(&reference).map_err(|_| "stale")?;
                    if upstream.symbolic_target().is_some() {
                        return Err("stale".into());
                    }
                    return run(dir, &["branch", &format!("--set-upstream-to={reference}"), "--", &now.branch]);
                }
                if let Action::Publish(name) = action {
                    let (_, _, push_url) = now.remotes.iter().find(|r| &r.0 == name).ok_or("stale")?;
                    let urls = run(dir, &["remote", "get-url", "--push", "--all", "--", name])?;
                    if urls.lines().collect::<Vec<_>>() != [push_url.as_str()] {
                        return Err("gitPushTargetChanged".into());
                    }
                    let branch = format!("refs/heads/{}", now.branch);
                    return run(dir, &["push", "--set-upstream", "--", name, &format!("{branch}:{branch}")]);
                }
            }
            _ => {}
        }
        target = now.target;
        upstream_ref = now.upstream_ref;
    }
    match action {
        Action::RemoveTree(_) | Action::Branch(_) | Action::Resolve(..) | Action::AddRemote(..) | Action::SetRemoteUrl(..)
        | Action::SetUpstream(_) | Action::Publish(_) => Err("stale".into()),
        Action::Init | Action::Refresh => Ok(String::new()),
        Action::Toggle(c) => {
            if c.staged {
                run(dir, &["reset", "--quiet", "--", &c.path])
            } else {
                run(dir, &["add", "--", &c.path])
            }
        }
        Action::Discard(reviewed, c) => {
            if discard_digest(dir, c)? != *reviewed {
                return Err("stale".into());
            }
            let target = utils::resolve_worktree_file_path(&repo, &c.path)?;
            if c.code == 'A' {
                crate::explorer::core::delete_project_entry_blocking(
                    dir.display().to_string(),
                    target.display().to_string(),
                )
                .map(|()| String::new())
            } else {
                run(dir, &["restore", "--worktree", "--", &c.path])
            }
        }
        Action::StageAll => run(dir, &["add", "-A"]),
        Action::UnstageAll => run(dir, &["reset", "--quiet"]),
        Action::Commit { message: msg, mode, .. } => {
            if msg.trim().is_empty() {
                return Err("message".into());
            }
            if *mode == CommitMode::Amend {
                run(dir, &["commit", "--amend", "-m", msg.trim()])
            } else {
                run(dir, &["commit", "-m", msg.trim()])
            }
        }
        Action::Create(name) => {
            run(dir, &["check-ref-format", "--branch", name])?;
            run(dir, &["switch", "-c", name])
        }
        Action::Switch(name) => run(dir, &["switch", "--", name]),
        Action::Fetch => run(dir, &["fetch"]),
        Action::Sync => {
            let (remote, reference) = target.ok_or("noUpstream")?;
            fetch_upstream_ref(dir, &remote, &reference, upstream_ref.as_deref())?;
            let current = inspect(path)?;
            if current.stamp != expected || current.blocked || !current.changes.is_empty() {
                return Err("stale".into());
            }
            if current.behind > 0 {
                let upstream = run(dir, &["rev-parse", "@{upstream}"])?;
                if current.ahead > 0 {
                    run(dir, &["rebase", upstream.trim()])?;
                } else {
                    run(dir, &["merge", "--ff-only", upstream.trim()])?;
                }
            }
            if current.ahead == 0 {
                return Ok(String::new());
            }
            let updated = inspect(path)?;
            if updated.branch != current.branch || updated.target != current.target {
                return Err("stale".into());
            }
            execute(path, &Action::Push, &updated.stamp)
        }
        Action::RebaseContinue => {
            run_with_env(
                dir,
                &["-c", "core.editor=true", "rebase", "--continue"],
                &[("GIT_EDITOR", "true")],
            )
        }
        Action::RebaseAbort => run(dir, &["rebase", "--abort"]),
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

#[path = "../../shared/commands/git/preview.rs"]
mod preview;
#[path = "../../shared/commands/git/line_blame.rs"]
pub(super) mod line_blame;
mod utils {
    pub(super) use super::process::git_command;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use git2::{Repository, RepositoryState};
    use std::path::{Component, Path, PathBuf};
    include!("../../shared/commands/git/utils_shared.rs");
}
pub(super) mod content {
    use super::utils::{decode_text_content, git_image_data_url, resolve_worktree_file_path};
    use serde::Serialize;
    use std::path::Path;
    include!("../../shared/commands/git/types_shared.rs");
    include!("../../shared/commands/git/diff_shared.rs");
}
pub(super) fn snapshot(root: &Path, c: &Change) -> Result<content::GitDiffContentResult, String> {
    let repo = git2::Repository::open(root).map_err(error)?;
    utils::resolve_worktree_file_path(&repo, &c.path)?;
    content::read_diff_content(&repo, &c.path, None, c.staged)
}
pub(super) mod ranges {
    use super::super::editor::dirty_file;
    use super::{preview, utils};
    include!("../../shared/commands/git/range_shared.rs");
}
