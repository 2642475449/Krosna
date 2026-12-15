//! Apply a visual line change without context matching. Both input strings
//! are the exact UTF-8 snapshots returned by git_diff_content.
use super::{preview, utils};
use git2::{AttrCheckFlags, AttrValue, Index, IndexTime, Repository};
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    ops::Range,
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

type Lines = [usize; 4];
const STALE: &str = "差异内容已变化，请刷新后重试";
const INVALID: &str = "所选差异范围无效，请刷新后重试";
const UNSUPPORTED: &str = "仅支持已跟踪的普通 UTF-8 文本文件";

// A caller-supplied undo snapshot alone must not authorize arbitrary new
// content. Remember only the digest of the last successful revert per file.
type Receipt = (PathBuf, [u8; 32]);
static UNDO: Mutex<VecDeque<Receipt>> = Mutex::new(VecDeque::new());

fn receipt(path: &Path, original: &str, modified: &str, range: Lines) -> Receipt {
    let mut hash = Sha256::new();
    for n in range {
        hash.update(n.to_le_bytes());
    }
    hash.update(original.len().to_le_bytes());
    hash.update(original);
    hash.update(modified);
    (path.to_owned(), hash.finalize().into())
}

#[tauri::command]
pub async fn git_apply_diff_range(
    project_path: String,
    file_path: String,
    action: String,
    original: String,
    modified: String,
    range: [usize; 4],
) -> Result<[usize; 4], String> {
    utils::run_git_write(project_path.clone(), "git_apply_diff_range", move || {
        let repo = utils::open_repo(&project_path)?;
        apply(&repo, &file_path, &action, &original, &modified, range)
    })
    .await
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// Like split_inclusive('\n'), an empty file has no lines and an EOF
// terminator is part of its line. Reject invalid coordinates before splicing.
fn span(text: &str, start: usize, count: usize) -> Result<Range<usize>, String> {
    let mut lines = text.split_inclusive('\n');
    let mut advance = |n: usize| -> Result<usize, String> {
        let mut bytes = 0;
        for _ in 0..n {
            bytes += lines.next().ok_or(INVALID)?.len();
        }
        Ok(bytes)
    };
    let byte = advance(start)?;
    Ok(byte..byte + advance(count)?)
}

fn splice(target: &str, range: Range<usize>, source: &str) -> Result<String, String> {
    // Working tree and index often have different line endings on Windows.
    // Only adapt the incoming lines; preserve every untouched byte.
    let mut text = target[..range.start].to_owned();
    let eol = |line: &str| if line.ends_with("\r\n") { "\r\n" } else { "\n" };
    let mut replaced = target[range.clone()].split_inclusive('\n');
    let mut fallback = target[range.end..]
        .split_inclusive('\n')
        .next()
        .filter(|s| s.ends_with('\n'))
        .map(eol)
        .or_else(|| {
            target[..range.start]
                .ends_with('\n')
                .then(|| eol(&target[..range.start]))
        });
    for line in source.split_inclusive('\n') {
        if let Some(previous) = replaced.next().filter(|s| s.ends_with('\n')) {
            fallback = Some(eol(previous));
        }
        if let (Some(ending), Some(body)) = (fallback, line.strip_suffix('\n')) {
            text.push_str(body.strip_suffix('\r').unwrap_or(body));
            text.push_str(ending);
        } else {
            text.push_str(line);
        }
    }
    // Never accidentally merge a last unterminated line with neighbouring
    // content. An EOF change must include that final line in the selection.
    if !text.is_empty() && !text.ends_with('\n') && range.end < target.len()
        || range.start > 0 && !target[..range.start].ends_with('\n') && !source.is_empty()
    {
        return Err(INVALID.into());
    }
    text.push_str(&target[range.end..]);
    if text == target || text.len() > preview::MAX_GIT_PREVIEW_BYTES {
        return Err(INVALID.into());
    }
    Ok(text)
}

fn checked_path(repo: &Repository, name: &str) -> Result<PathBuf, String> {
    if name.split('/').any(|part| {
        part.is_empty()
            || part == "."
            || part == ".."
            || part.eq_ignore_ascii_case(".git")
            || part.contains(['\\', ':', '\0'])
    }) {
        return Err(UNSUPPORTED.into());
    }
    let target = utils::resolve_worktree_file_path(repo, name)?;
    let mut current = repo
        .workdir()
        .ok_or(UNSUPPORTED)?
        .canonicalize()
        .map_err(error)?;
    for part in name.split('/') {
        current.push(part);
        let meta = current.symlink_metadata().map_err(error)?;
        if meta.is_symlink() {
            return Err(UNSUPPORTED.into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(UNSUPPORTED.into());
            }
        }
    }
    if !target.is_file() || target.canonicalize().map_err(error)? != target {
        return Err(UNSUPPORTED.into());
    }
    Ok(target)
}

fn check_attributes(repo: &Repository, path: &Path) -> Result<(), String> {
    for attr in ["filter", "working-tree-encoding", "ident"] {
        let value = repo
            .get_attr_bytes(path, attr, AttrCheckFlags::FILE_THEN_INDEX)
            .map_err(error)?;
        if !matches!(
            AttrValue::from_bytes(value),
            AttrValue::Unspecified | AttrValue::False
        ) {
            return Err(UNSUPPORTED.into());
        }
    }
    Ok(())
}

// Hold Git's index.lock from before reading the snapshots until publication.
// A private on-disk index avoids overwriting changes staged by another process
// between preview and update. TempPath removes only our own lock on errors.
fn lock_index(repo: &Repository) -> Result<(PathBuf, TempPath), String> {
    let index = repo.path().join("index");
    if !index.symlink_metadata().map_err(error)?.is_file() {
        return Err(UNSUPPORTED.into());
    }
    let path = repo.path().join("index.lock");
    let file = File::create_new(&path).map_err(|e| format!("无法锁定 Git 索引: {e}"))?;
    let lock = TempPath::try_from_path(path).map_err(error)?;
    drop(file);
    Ok((index, lock))
}

fn write_index(
    repo: &Repository,
    index_path: &Path,
    lock: TempPath,
    mut entry: git2::IndexEntry,
    bytes: &[u8],
) -> Result<(), String> {
    fs::copy(index_path, &lock).map_err(error)?;
    let mut index = Index::open(&lock).map_err(error)?;
    entry.id = repo.blob(bytes).map_err(error)?;
    // Invalidate stat data: the index may differ from the worktree even
    // when the selected change happened to leave the file size unchanged.
    entry.mtime = IndexTime::new(0, 0);
    entry.ctime = IndexTime::new(0, 0);
    entry.file_size = 0;
    index.add(&entry).map_err(error)?;
    index.write().map_err(error)?;
    drop(index);
    lock.persist(index_path).map_err(error)
}

fn verify_file(file: &File, expected: &str) -> Result<(), String> {
    let mut bytes = Vec::new();
    file.take(expected.len() as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes != expected.as_bytes() {
        return Err(STALE.into());
    }
    Ok(())
}

fn verified_handle(target: &Path, expected: &str) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclude writers and renames while comparing.
        options.share_mode(1);
    }
    let file = options.open(target).map_err(error)?;
    file.try_lock_shared().map_err(error)?;
    verify_file(&file, expected)?;
    Ok(file)
}

fn write_worktree(
    repo: &Repository,
    name: &str,
    target: &Path,
    expected: &str,
    replacement: &str,
) -> Result<(), String> {
    if crate::commands::native_editor::dirty_file(target) {
        return Err("文件有未保存的编辑，请先保存后刷新差异".into());
    }
    let permissions = target.metadata().map_err(error)?.permissions();
    if permissions.readonly() {
        return Err("该文件为只读".into());
    }
    let mut temp = NamedTempFile::new_in(target.parent().ok_or(UNSUPPORTED)?).map_err(error)?;
    temp.write_all(replacement.as_bytes()).map_err(error)?;
    temp.as_file().set_permissions(permissions).map_err(error)?;
    temp.as_file().sync_all().map_err(error)?;
    if checked_path(repo, name)? != target {
        return Err(STALE.into());
    }
    let _file = verified_handle(target, expected)?;
    // MoveFileExW cannot replace an open destination even when its handle
    // permits deletion. Keep the release adjacent to the atomic rename.
    #[cfg(windows)]
    drop(_file);
    temp.persist(target).map_err(error)?;
    Ok(())
}

fn apply(
    repo: &Repository,
    name: &str,
    action: &str,
    original: &str,
    modified: &str,
    range: Lines,
) -> Result<Lines, String> {
    if !matches!(action, "stage" | "unstage" | "revert" | "undo") {
        return Err(INVALID.into());
    }
    if [original, modified]
        .iter()
        .any(|s| s.len() > preview::MAX_GIT_PREVIEW_BYTES || s.contains('\0'))
    {
        return Err(UNSUPPORTED.into());
    }
    let [a, removed, b, added] = range;
    let old = span(original, a, removed)?;
    let new = span(modified, b, added)?;
    if original[old.clone()].replace("\r\n", "\n") == modified[new.clone()].replace("\r\n", "\n") {
        return Err(INVALID.into());
    }
    let target = checked_path(repo, name)?;
    let path = Path::new(name);
    let (index_path, lock) = lock_index(repo)?;
    utils::ensure_repository_allows_normal_commit(repo)?;
    check_attributes(repo, path)?;
    let mut index = repo.index().map_err(error)?;
    index.read(true).map_err(error)?;
    let entry = index.get_path(path, 0).ok_or(UNSUPPORTED)?;
    if entry.path != name.as_bytes()
        || !matches!(entry.mode, 0o100644 | 0o100755)
        || entry.flags_extended != 0
        || entry.flags & 0x8000 != 0
    {
        return Err(UNSUPPORTED.into());
    }
    let head = repo
        .head()
        .and_then(|head| head.peel_to_tree())
        .and_then(|tree| tree.get_path(path))
        .map_err(|_| UNSUPPORTED)?;
    if !matches!(head.filemode(), 0o100644 | 0o100755) {
        return Err(UNSUPPORTED.into());
    }
    let staged = action == "unstage";
    let expected = if staged { modified } else { original };
    if preview::read_blob(repo, entry.id)? != expected.as_bytes()
        || (staged && preview::read_blob(repo, head.id())? != original.as_bytes())
    {
        return Err(STALE.into());
    }
    match action {
        "stage" => {
            let output = splice(original, old, &modified[new])?;
            let _file = verified_handle(&target, modified)?;
            write_index(repo, &index_path, lock, entry, output.as_bytes())?;
            Ok([a, removed, a, added])
        }
        "unstage" => {
            let output = splice(modified, new, &original[old])?;
            write_index(repo, &index_path, lock, entry, output.as_bytes())?;
            Ok([b, removed, b, added])
        }
        "revert" | "undo" => {
            let reverted = splice(modified, new, &original[old])?;
            let proof = receipt(&target, original, modified, range);
            if action == "undo" && !UNDO.lock().contains(&proof) {
                return Err(STALE.into());
            }
            let (before, after) = if action == "undo" {
                (reverted.as_str(), modified)
            } else {
                (modified, reverted.as_str())
            };
            write_worktree(repo, name, &target, before, after)?;
            let mut receipts = UNDO.lock();
            receipts.retain(|(path, _)| *path != target);
            if action == "revert" {
                receipts.push_front(proof);
                receipts.truncate(128);
            }
            Ok([b, removed, b, added])
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NAME: &str = "src/示例 [1].txt";

    struct Fixture {
        repo: Repository,
        dir: tempfile::TempDir,
    }
    impl Fixture {
        fn new(before: &str, after: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let repo = Repository::init(dir.path()).unwrap();
            repo.config()
                .unwrap()
                .set_bool("core.autocrlf", false)
                .unwrap();
            fs::create_dir(dir.path().join("src")).unwrap();
            fs::write(dir.path().join(NAME), before).unwrap();
            fs::write(dir.path().join("other.txt"), "other").unwrap();
            let mut index = repo.index().unwrap();
            index.add_path(Path::new(NAME)).unwrap();
            index.add_path(Path::new("other.txt")).unwrap();
            index.write().unwrap();
            let tree = index.write_tree().unwrap();
            let who = git2::Signature::now("Test", "test@example.invalid").unwrap();
            repo.commit(
                Some("HEAD"),
                &who,
                &who,
                "Initial",
                &repo.find_tree(tree).unwrap(),
                &[],
            )
            .unwrap();
            fs::write(dir.path().join(NAME), after).unwrap();
            Self { repo, dir }
        }
        fn file(&self) -> PathBuf {
            self.dir.path().join(NAME)
        }
        fn work(&self) -> String {
            fs::read_to_string(self.file()).unwrap()
        }
        fn index(&self) -> String {
            let mut index = self.repo.index().unwrap();
            index.read(true).unwrap();
            let entry = index.get_path(Path::new(NAME), 0).unwrap();
            String::from_utf8(preview::read_blob(&self.repo, entry.id).unwrap()).unwrap()
        }
    }

    #[test]
    fn stage_and_unstage_only_selected_lines_keep_neighboring_staged_and_work_changes() {
        let old = "a\nb\nc\nd\n";
        let new = "inserted\r\na\r\nB\r\nC\r\nd\r\n";
        let f = Fixture::new(old, new);
        let inverse = apply(&f.repo, NAME, "stage", old, new, [1, 1, 2, 1]).unwrap();
        assert_eq!(inverse, [1, 1, 1, 1]);
        let staged = "a\nB\nc\nd\n";
        assert_eq!(f.index(), staged);
        assert_eq!(f.work(), new);
        assert!(apply(&f.repo, NAME, "stage", old, new, [2, 1, 3, 1]).is_err());
        apply(&f.repo, NAME, "stage", staged, new, [2, 1, 3, 1]).unwrap();
        let both = "a\nB\nC\nd\n";
        assert_eq!(f.index(), both);
        assert!(apply(&f.repo, NAME, "unstage", old, staged, inverse).is_err());
        apply(&f.repo, NAME, "unstage", old, both, inverse).unwrap();
        assert_eq!(f.index(), "a\nb\nC\nd\n");
        assert_eq!(f.work(), new);
        assert!(f
            .repo
            .index()
            .unwrap()
            .get_path(Path::new("other.txt"), 0)
            .is_some());
    }

    #[test]
    fn revert_and_undo_restore_exact_snapshot_and_refuse_overwriting_later_edits() {
        let old = "one\ntwo\nthree\n";
        let new = "extra\r\none\r\nTWO\r\nthree";
        let f = Fixture::new(old, new);
        let op = |action| apply(&f.repo, NAME, action, old, new, [1, 1, 2, 1]);
        assert!(op("undo").is_err());
        op("revert").unwrap();
        let reverted = "extra\r\none\r\ntwo\r\nthree";
        assert_eq!(f.work(), reverted);
        assert!(op("revert").is_err());
        op("undo").unwrap();
        assert_eq!(f.work(), new);
        op("revert").unwrap();
        fs::write(f.file(), "external update").unwrap();
        assert!(op("undo").is_err());
        assert!(op("revert").is_err());
        assert!(op("stage").is_err());
        assert_eq!(f.work(), "external update");
        assert_eq!(f.index(), old);
    }

    #[test]
    fn line_insertion_deletion_and_missing_final_newline_roundtrip() {
        for (old, new, range) in [
            ("", "new", [0, 0, 0, 1]),
            ("gone\n", "", [0, 1, 0, 0]),
            ("a\nb\n", "a\n你好\nb\n", [1, 0, 1, 1]),
            ("a\nx\nb", "a\nb", [1, 1, 1, 0]),
            ("a\r\nb\r\n", "a\r\nb", [1, 1, 1, 1]),
        ] {
            let f = Fixture::new(old, new);
            apply(&f.repo, NAME, "stage", old, new, range).unwrap();
            assert_eq!(f.index(), new);
            apply(&f.repo, NAME, "unstage", old, new, range).unwrap();
            assert_eq!(f.index(), old);
            apply(&f.repo, NAME, "revert", old, new, range).unwrap();
            assert_eq!(f.work(), old);
            apply(&f.repo, NAME, "undo", old, new, range).unwrap();
            assert_eq!(f.work(), new);
        }
    }

    #[test]
    fn mixed_endings_are_local_and_undo_requires_the_original_reverted_snapshot() {
        let old = "a\nb\nc\n";
        let new = "a\r\nB\nc\r\n";
        let f = Fixture::new(old, new);
        let range = [1, 1, 1, 1];
        apply(&f.repo, NAME, "revert", old, new, range).unwrap();
        assert_eq!(f.work(), "a\r\nb\nc\r\n");
        assert!(apply(&f.repo, NAME, "undo", old, "a\r\nforged\nc\r\n", range).is_err());
        assert_eq!(f.work(), "a\r\nb\nc\r\n");
        apply(&f.repo, NAME, "undo", old, new, range).unwrap();
        assert_eq!(f.work(), new);
    }

    #[test]
    fn stale_head_and_checkout_filters_refuse_index_changes() {
        let f = Fixture::new("one", "two");
        let range = [0, 1, 0, 1];
        assert!(apply(&f.repo, NAME, "unstage", "forged", "one", range).is_err());
        fs::write(f.dir.path().join(".gitattributes"), "*.txt filter=custom\n").unwrap();
        assert!(apply(&f.repo, NAME, "stage", "one", "two", range).is_err());
        assert_eq!(f.index(), "one");
        assert_eq!(f.work(), "two");
    }

    #[test]
    fn rejects_bad_ranges_paths_binary_content_and_an_existing_git_lock() {
        let f = Fixture::new("old", "new");
        let op = |name, range| apply(&f.repo, name, "stage", "old", "new", range);
        for name in [
            "../escape",
            ".git/config",
            "./src/示例 [1].txt",
            "src/../other.txt",
            "missing",
            "C:/outside",
        ] {
            assert!(op(name, [0, 1, 0, 1]).is_err());
        }
        for range in [
            [0, 0, 0, 0],
            [usize::MAX, 1, 0, 0],
            [0, 1, 0, usize::MAX],
            [2, 0, 0, 1],
        ] {
            assert!(op(NAME, range).is_err());
        }
        let lock = f.repo.path().join("index.lock");
        fs::write(&lock, "foreign").unwrap();
        assert!(op(NAME, [0, 1, 0, 1]).is_err());
        assert_eq!(fs::read_to_string(&lock).unwrap(), "foreign");
        fs::remove_file(lock).unwrap();
        assert_eq!(f.index(), "old");
        assert_eq!(f.work(), "new");
        fs::write(f.file(), "binary\0").unwrap();
        assert!(apply(&f.repo, NAME, "revert", "old", "binary\0", [0, 1, 0, 1]).is_err());
        assert_eq!(f.work(), "binary\0");
    }
}
