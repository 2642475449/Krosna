//! Bounded working-tree attribution. One Git walk covers neighbouring lines.
//! The editor owns the snapshot and invalidates it on edits and reloads.
#![cfg(windows)]

use super::utils::git_command;
use chrono::{DateTime, FixedOffset};
use git2::{AttrCheckFlags, AttrValue, ObjectType, Oid, Repository};
use krosna_native_editor::native::BlameInfo;
use std::{
    io::{Read, Seek},
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_SOURCE: u64 = 8 * 1024 * 1024;
const MAX_COMMIT: usize = 256 * 1024;
const TIMEOUT: Duration = Duration::from_millis(1500);

pub(crate) const LINES: u64 = 1024;

pub(crate) fn block_start(line: u64) -> u64 {
    line.saturating_sub(1) / LINES * LINES + 1
}

pub(crate) struct Block {
    first: u64,
    lines: Vec<Option<Origin>>,
    commits: Vec<BlameInfo>,
    root: String,
    relative: String,
}

#[derive(Clone)]
struct Origin {
    index: u16,
    original: u32,
    path: Arc<str>,
    previous: Option<(Oid, Arc<str>)>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PatchKey {
    root: String,
    commit: Oid,
    original: u32,
    path: Arc<str>,
    previous: Option<(Oid, Arc<str>)>,
}

impl Block {
    pub(crate) fn lookup(&self, line: u64) -> Option<(BlameInfo, String, String)> {
        let index = self
            .lines
            .get(line.checked_sub(self.first)? as usize)?
            .as_ref()?;
        let info = self.commits.get(index.index as usize)?;
        Some((info.clone(), self.root.clone(), self.relative.clone()))
    }

    pub(crate) fn patch_key(&self, line: u64, hash: &str) -> Option<PatchKey> {
        let origin = self
            .lines
            .get(line.checked_sub(self.first)? as usize)?
            .as_ref()?;
        if self.commits.get(origin.index as usize)?.hash != hash {
            return None;
        }
        Some(PatchKey {
            root: self.root.clone(),
            commit: Oid::from_str(hash).ok()?,
            original: origin.original,
            path: origin.path.clone(),
            previous: origin.previous.clone(),
        })
    }
}

/// Query working-tree coordinates so local insertions do not shift attribution.
/// A zero object ID denotes an uncommitted line and remains an empty slot.
pub(crate) fn load(path: &Path, line: u64) -> Option<Block> {
    let first = block_start(line);
    if line == 0 || !path.is_absolute() {
        return None;
    }
    let initial = path.metadata().ok()?;
    if !initial.is_file()
        || initial.len() == 0
        || initial.len() > MAX_SOURCE
        || line > initial.len()
    {
        return None;
    }
    let parent = crate::path_utils::normalize_path_buf(path.parent()?.to_owned());
    let repo = Repository::discover(&parent).ok()?;
    let root = repo.workdir()?.canonicalize().ok()?;
    let canonical = path.canonicalize().ok()?;
    let relative = canonical.strip_prefix(&root).ok()?;
    // Blame normally applies the clean filter. Avoid executing repository
    // helpers (e.g. LFS) as a side effect of moving the caret.
    let filter = repo
        .get_attr_bytes(relative, "filter", AttrCheckFlags::FILE_THEN_INDEX)
        .ok()?;
    if !matches!(
        AttrValue::from_bytes(filter),
        AttrValue::Unspecified | AttrValue::False
    ) {
        return None;
    }
    let odb = repo.odb().ok()?;
    let head = repo.head().ok()?.target()?;
    let (size, kind) = odb.read_header(head).ok()?;
    if kind != ObjectType::Commit || size > MAX_COMMIT {
        return None;
    }
    let base = repo
        .find_commit(head)
        .ok()?
        .tree()
        .ok()?
        .get_path(relative)
        .ok()?;
    let (size, kind) = odb.read_header(base.id()).ok()?;
    if kind != ObjectType::Blob || size > MAX_SOURCE as usize {
        return None;
    }

    let mut output = tempfile::tempfile().ok()?;
    let mut child = git_command()
        .current_dir(parent)
        .args([
            "--no-pager",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.deltaBaseCacheLimit=8m",
            "-c",
            "core.quotePath=false",
            "blame",
            "--no-textconv",
            "--incremental",
            "-L",
        ])
        .arg(format!("{first},+{LINES}"))
        .arg("--")
        .arg(path.file_name()?)
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOC_LIMIT", "64m")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        // A pipe can fill on a long summary. Incremental mode omits source
        // text and groups consecutive lines with the same commit.
        .stdout(output.try_clone().ok()?)
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(8)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    if output.metadata().ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    output.rewind().ok()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes).ok()?;
    let mut block = Block {
        first,
        lines: vec![None; LINES as usize],
        commits: Vec::new(),
        root: crate::path_utils::display_path(root),
        relative: relative.to_str()?.replace(std::path::MAIN_SEPARATOR, "/"),
    };
    // Incremental records arrive in commit order, not file order. Multiple
    // disjoint ranges often reference the same commit (especially imports).
    let mut known = std::collections::HashMap::new();
    let mut records = bytes.split(|&c| c == b'\n');
    while let Some(header) = records.next() {
        let Some((oid, original, row, count)) = parse_header(header) else {
            continue;
        };
        // Git always terminates each group with the path at that revision.
        // Working-tree names and row numbers may refer to different content.
        let mut previous = None;
        let path: Arc<str> = loop {
            let field = records.next()?;
            if let Some(name) = field.strip_prefix(b"filename ") {
                break String::from_utf8_lossy(name).into();
            }
            if let Some(value) = field.strip_prefix(b"previous ") {
                let (parent, name) = std::str::from_utf8(value).ok()?.split_once(' ')?;
                previous = Some((Oid::from_str(parent).ok()?, Arc::from(name)));
            }
        };
        let offset = usize::try_from(row.checked_sub(first)?).ok()?;
        let range = block.lines.get_mut(offset..offset.checked_add(count)?)?;
        let index = known.entry(oid).or_insert_with(|| {
            let info = commit_info(&repo, &odb, oid)?;
            let index = block.commits.len() as u16;
            block.commits.push(info);
            Some(index)
        });
        if let Some(index) = *index {
            for (i, slot) in range.iter_mut().enumerate() {
                *slot = Some(Origin {
                    index,
                    original: original.checked_add(i as u32)?,
                    path: path.clone(),
                    previous: previous.clone(),
                });
            }
        }
    }
    // A checkout or save may have occurred while the command was walking
    // history. Discard stale metadata and let the next request refresh it.
    let current = path.metadata().ok()?;
    if initial.len() != current.len()
        || initial.modified().ok() != current.modified().ok()
        || repo.head().ok()?.target()? != head
    {
        return None;
    }
    Some(block)
}

fn commit_info(repo: &Repository, odb: &git2::Odb<'_>, oid: Oid) -> Option<BlameInfo> {
    let (size, kind) = odb.read_header(oid).ok()?;
    if size > MAX_COMMIT || kind != ObjectType::Commit {
        return None;
    }
    let commit = repo.find_commit(oid).ok()?;
    let author = commit.author();
    let when = author.when();
    let zone = FixedOffset::east_opt(when.offset_minutes().checked_mul(60)?)?;
    let date = DateTime::from_timestamp(when.seconds(), 0)?
        .with_timezone(&zone)
        .format("%Y-%m-%d")
        .to_string();
    Some(BlameInfo {
        hash: oid.to_string(),
        author: bounded(author.name_bytes(), 64),
        date,
        summary: bounded(commit.summary_bytes().unwrap_or_default(), 256),
        body: bounded(commit.body_bytes().unwrap_or_default(), 1024),
    })
}

fn parse_header(bytes: &[u8]) -> Option<(Oid, u32, u64, usize)> {
    if bytes.get(40) != Some(&b' ') || bytes.len() > 110 {
        return None;
    }
    let mut fields = std::str::from_utf8(bytes).ok()?.split_ascii_whitespace();
    let oid = Oid::from_str(fields.next()?).ok()?;
    let original = fields.next()?.parse::<u32>().ok()?;
    let row = fields.next()?.parse::<u64>().ok()?;
    let count = fields.next()?.parse::<usize>().ok()?;
    (!oid.is_zero() && fields.next().is_none() && count > 0).then_some((oid, original, row, count))
}

fn source<'a>(repo: &'a Repository, oid: Oid, path: &str) -> Option<Option<git2::Blob<'a>>> {
    let odb = repo.odb().ok()?;
    let (size, kind) = odb.read_header(oid).ok()?;
    if kind != ObjectType::Commit || size > MAX_COMMIT {
        return None;
    }
    let tree = repo.find_commit(oid).ok()?.tree().ok()?;
    let entry = match tree.get_path(Path::new(path)) {
        Ok(entry) => entry,
        Err(e) if e.code() == git2::ErrorCode::NotFound => return Some(None),
        _ => return None,
    };
    let (size, kind) = odb.read_header(entry.id()).ok()?;
    if kind != ObjectType::Blob || size > 1024 * 1024 {
        return None;
    }
    let blob = repo.find_blob(entry.id()).ok()?;
    if blob.is_binary() || blob.content().split(|&c| c == b'\n').take(35001).count() > 35000 {
        return None;
    }
    Some(Some(blob))
}

/// Only run on hover. Buffer diff keeps this independent of Git filters,
/// external diff programs, network access and the current working tree.
pub(crate) fn patch(key: &PatchKey) -> Option<Vec<String>> {
    let repo = Repository::open(&key.root).ok()?;
    let new = source(&repo, key.commit, &key.path)??;
    let old = if let Some((parent, path)) = &key.previous {
        Some(source(&repo, *parent, path)??)
    } else {
        let commit = repo.find_commit(key.commit).ok()?;
        if commit.parent_count() == 0 {
            None
        } else {
            source(&repo, commit.parent_id(0).ok()?, &key.path)?
        }
    };
    let diff = git2::Patch::from_buffers(
        old.as_ref().map_or(&[][..], |b| b.content()),
        None,
        new.content(),
        None,
        Some(git2::DiffOptions::new().context_lines(0)),
    )
    .ok()?;
    for i in 0..diff.num_hunks() {
        let (hunk, count) = diff.hunk(i).ok()?;
        let Some(offset) = key
            .original
            .checked_sub(hunk.new_start())
            .filter(|n| *n < hunk.new_lines())
        else {
            continue;
        };
        let mut removed = Vec::new();
        let mut added = Vec::new();
        for j in 0..count {
            match diff.line_in_hunk(i, j).ok()?.origin() {
                '-' => removed.push(j),
                '+' => added.push(j),
                _ => (),
            }
        }
        // Keep the attributed addition in view, including large replacements.
        let mut rows = Vec::new();
        let n_old = removed.len().min(6 - added.len().min(3));
        for (indices, limit) in [(&removed, n_old), (&added, 6 - n_old)] {
            let start = (offset as usize)
                .saturating_sub(limit / 2)
                .min(indices.len().saturating_sub(limit));
            for &j in indices.iter().skip(start).take(limit) {
                let line = diff.line_in_hunk(i, j).ok()?;
                let mut value = format!("{} ", line.origin());
                let text = std::str::from_utf8(line.content())
                    .ok()?
                    .trim_end_matches(['\r', '\n']);
                let mut chars = text.chars();
                for ch in chars.by_ref().take(160) {
                    if ch == '\t' {
                        value.push_str("    ")
                    } else if !ch.is_control() {
                        value.push(ch)
                    }
                }
                if chars.next().is_some() {
                    value.push('…');
                }
                rows.push(value);
            }
        }
        return Some(rows);
    }
    None
}

fn bounded(bytes: &[u8], count: usize) -> String {
    String::from_utf8_lossy(bytes)
        .trim()
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(count)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn lookup(path: &Path, line: u64) -> Option<(BlameInfo, String, String)> {
        load(path, line)?.lookup(line)
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = git_command()
            .current_dir(dir)
            .args([
                "-c",
                "core.autocrlf=false",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=NUL",
            ])
            .args(args)
            .env("GIT_AUTHOR_NAME", "Editor Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Editor Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .env("GIT_AUTHOR_DATE", "2024-01-01T00:15:00+08:00")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn current_line_in_subdirectory_tracks_insertions_and_skips_uncommitted_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        let subdir = root.join("one").join("two");
        fs::create_dir_all(&subdir).unwrap();
        let path = subdir.join("文件 [test].rs");
        fs::write(&path, "first\nsecond\nthird\n").unwrap();
        git(root, &["add", "--all"]);
        git(
            root,
            &[
                "commit",
                "-qm",
                "Initial summary",
                "-m",
                "Body line\n第二行",
            ],
        );
        let hash = git(root, &["rev-parse", "HEAD"]);
        fs::write(&path, "added\nfirst\nchanged\nthird\n").unwrap();
        let (info, workdir, relative) =
            lookup(&path.canonicalize().unwrap(), 2).expect("original line after insertion");
        assert_eq!(
            workdir,
            crate::path_utils::display_path(root.canonicalize().unwrap())
        );
        assert_eq!(relative, "one/two/文件 [test].rs");
        assert_eq!(info.hash, hash);
        assert_eq!(info.author, "Editor Test");
        assert_eq!(info.date, "2024-01-01");
        assert_eq!(info.summary, "Initial summary");
        assert_eq!(info.body, "Body line\n第二行");
        assert!(lookup(&path, 1).is_none());
        assert!(lookup(&path, 3).is_none());
        git(root, &["add", "--all"]);
        assert!(lookup(&path, 3).is_none());
        git(root, &["commit", "-qm", "Second revision"]);
        let block = load(&path, 2).unwrap();
        assert_eq!(block.commits.len(), 2);
        assert_eq!(block.lookup(1).unwrap().0.summary, "Second revision");
        assert_eq!(block.lookup(2).unwrap().0.hash, hash);
        assert_eq!(block.lookup(3).unwrap().0.summary, "Second revision");
        assert_eq!(block.lookup(4).unwrap().0.hash, hash);
        assert!(block.lookup(5).is_none());
        let revision = block.lookup(3).unwrap().0.hash;
        assert!(block.patch_key(3, &hash).is_none());
        assert_eq!(
            patch(&block.patch_key(3, &revision).unwrap()).unwrap(),
            ["- second", "+ changed"]
        );
        assert_eq!(
            patch(&block.patch_key(2, &hash).unwrap()).unwrap(),
            ["+ first", "+ second", "+ third"]
        );
        fs::write(&path, "local\nadded\nfirst\nchanged\nthird\n").unwrap();
        let shifted = load(&path, 4).unwrap();
        assert_eq!(
            patch(&shifted.patch_key(4, &revision).unwrap()).unwrap(),
            ["- second", "+ changed"]
        );
        fs::write(&path, "added\nfirst\nchanged\nthird\n").unwrap();
        assert_eq!(lookup(&path, 3).unwrap().0.summary, "Second revision");
        assert_eq!(lookup(&path, 4).unwrap().0.hash, hash);
        fs::write(subdir.join(".gitattributes"), "*.rs filter=external\n").unwrap();
        assert!(lookup(&path, 2).is_none());
    }

    #[test]
    fn patch_follows_rename_and_centers_long_hunks_on_original_line() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        let file = root.join("old.rs");
        let rows = (0..33).map(|i| format!("row {i}\n")).collect::<String>();
        fs::write(&file, &rows).unwrap();
        git(root, &["add", "--all"]);
        git(root, &["commit", "-qm", "Original"]);
        let old = git(root, &["rev-parse", "HEAD"]);
        let path = root.join("新文件.rs");
        fs::rename(file, &path).unwrap();
        fs::write(&path, rows.replace("row 21\n", "    changed\n")).unwrap();
        git(root, &["add", "--all"]);
        git(root, &["commit", "-qm", "Move"]);
        let new = git(root, &["rev-parse", "HEAD"]);
        let block = load(&path, 22).unwrap();
        let rows = patch(&block.patch_key(22, &new).unwrap()).unwrap();
        assert_eq!(rows, ["- row 21", "+     changed"]);
        let rows = patch(&block.patch_key(32, &old).unwrap()).unwrap();
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().any(|row| row == "+ row 31"));
        fs::write(&path, "generated\n".repeat(36000)).unwrap();
        git(root, &["add", "--all"]);
        git(root, &["commit", "-qm", "Generated"]);
        let oversized = git(root, &["rev-parse", "HEAD"]);
        let block = load(&path, 1).unwrap();
        assert!(patch(&block.patch_key(1, &oversized).unwrap()).is_none());
    }

    #[test]
    fn block_lookup_reuses_commit_data_across_lines() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        let path = root.join("Fixture.java");
        fs::write(&path, "    return result;\n".repeat(1500)).unwrap();
        git(root, &["add", "--all"]);
        git(root, &["commit", "-qm", "Initial import"]);
        let started = Instant::now();
        let block = load(&path, 38).unwrap();
        let cold = started.elapsed();
        assert_eq!(block.commits.len(), 1);
        let started = Instant::now();
        for i in 0..10000 {
            std::hint::black_box(block.lookup(1 + i % LINES).unwrap());
        }
        eprintln!(
            "Git block load {cold:?}, mean cached lookup {:?}",
            started.elapsed() / 10000
        );
        assert!(block.lookup(1025).is_none());
        let next = load(&path, 1025).unwrap();
        assert!(next.lookup(1024).is_none());
        assert_eq!(next.lookup(1500).unwrap().0.summary, "Initial import");
        assert!(next.lookup(1501).is_none());
    }

    #[test]
    fn unsupported_or_untracked_inputs_are_silent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local.rs");
        fs::write(&path, "file").unwrap();
        assert!(lookup(&path, 1).is_none());
        git(dir.path(), &["init", "-q"]);
        assert!(lookup(&path, 1).is_none());
        assert!(lookup(&path, 0).is_none());
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_SOURCE + 1)
            .unwrap();
        assert!(lookup(&path, 1).is_none());
        assert!(parse_header(b"0000000000000000000000000000000000000000 1 1 1").is_none());
        assert!(parse_header(b"1234567890123456789012345678901234567890 1 2 0").is_none());
        assert_eq!(bounded("  甲\r\n乙🦀   ".as_bytes(), 3), "甲\n乙");
    }
}
