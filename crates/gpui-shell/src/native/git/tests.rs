use super::*;
use std::fs;
fn repo() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().expect("temp");
    let root = dunce::canonicalize(tmp.path()).expect("root");
    run(&root, &["init", "-q", "-b", "main"]).expect("init");
    for (key, value) in [
        ("user.name", "Workspace Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "disabled-hooks"),
        ("core.autocrlf", "false"),
    ] {
        run(&root, &["config", "--local", key, value]).expect("test config");
    }
    (tmp, root)
}
fn apply(root: &Path, op: Action) {
    let current = inspect(root).expect("snapshot");
    execute(root, &op, &current.stamp).expect("git operation");
}
#[test]
fn combined_commit_rejects_new_and_rewritten_files_before_staging() {
    let (_tmp, root) = repo();
    let path = root.join("reviewed");
    fs::write(&path, "one").expect("fixture");
    let reviewed = inspect_sidebar(&root).expect("review");
    let action = commit("combined", reviewed.worktree);
    fs::write(&path, "two").expect("same size edit");
    assert_eq!(execute(&root, &action, &reviewed.stamp), Err("stale".into()));
    fs::write(&path, "one").expect("restore");
    fs::write(root.join("extra"), "late").expect("new file");
    assert_eq!(execute(&root, &action, &reviewed.stamp), Err("stale".into()));
    let current = inspect(&root).expect("snapshot");
    assert!(current.history.is_empty());
    assert!(current.changes.iter().all(|c| !c.staged));
    apply(&root, commit("ok", current.worktree));
    fs::remove_file(&path).expect("delete");
    let current = inspect(&root).expect("deletion");
    apply(&root, commit("delete", current.worktree));
    assert!(inspect(&root).expect("clean").changes.is_empty());
}

#[test]
fn index_only_commit_ignores_late_worktree_edits() {
    let (_tmp, root) = repo();
    let path = root.join("file");
    fs::write(&path, "reviewed").expect("fixture");
    apply(&root, Action::StageAll);
    let current = inspect(&root).expect("snapshot");
    fs::write(&path, "late").expect("rewrite");
    execute(&root, &commit("ok", None), &current.stamp).expect("commit");
    assert_eq!(run(&root, &["show", "HEAD:file"]).expect("blob"), "reviewed");
}

#[test]
fn staged_only_commit_diff_branch_and_history() {
    let (_tmp, root) = repo();
    let path = "中文 [one] & file.txt";
    fs::write(root.join(path), "first\n").expect("file");
    fs::write(root.join("other.txt"), "keep\n").expect("file");
    let change = Change {
        path: path.into(),
        staged: false,
        code: 'A',
    };
    let staged = Change {
        staged: true,
        ..change.clone()
    };
    apply(&root, Action::Toggle(change.clone()));
    let current = inspect(&root).expect("index");
    assert!(current.changes.contains(&staged));
    let diff = snapshot(&root, &staged).expect("diff");
    assert!(diff.original_content.is_empty());
    assert_eq!(diff.modified_content, "first\n");
    apply(&root, Action::Toggle(staged));
    assert!(inspect(&root).expect("reset").changes.contains(&change));
    apply(&root, Action::Toggle(change));
    apply(&root, commit("feat(test): first", None));
    let current = inspect(&root).expect("head");
    assert_eq!(current.history.len(), 1);
    let history = file_history::history(&root.join(path), "", true, 100, 0).expect("history");
    assert_eq!(history.rows[0].title, "feat(test): first");
    assert!(file_history::history(&root.join("other.txt"), "", true, 100, 0)
        .expect("untracked").rows.is_empty());
    assert_eq!(current.changes[0].path, "other.txt");
    assert!(
        execute(&root, &Action::Show(current.history[0].0.clone()), "")
            .expect("show")
            .contains("+first")
    );
    assert!(execute(&root, &Action::Create("topic".into()), &current.stamp).is_err());
    apply(&root, Action::Toggle(current.changes[0].clone()));
    apply(&root, commit("test: other", None));
    apply(&root, Action::Create("topic".into()));
    assert_eq!(inspect(&root).expect("branch").branch, "topic");
    apply(&root, Action::Switch("main".into()));
    assert_eq!(inspect(&root).expect("branch").branch, "main");
}
#[test]
fn stale_index_does_not_commit_another_windows_changes() {
    let (_tmp, root) = repo();
    fs::write(root.join("test"), "first").expect("write");
    run(&root, &["add", "test"]).expect("add");
    let current = inspect(&root).expect("snapshot");
    fs::write(root.join("test"), "newer").expect("write");
    run(&root, &["add", "test"]).expect("add");
    assert_eq!(
        execute(&root, &commit("stale", None), &current.stamp).expect_err("stale"),
        "stale"
    );
    assert!(inspect(&root).expect("status").history.is_empty());
}

#[test]
fn local_upstream_uses_only_the_tracked_branch() {
    let (_tmp, root) = repo();
    let remote = tempfile::tempdir().expect("remote");
    let bare = Repository::init_bare(remote.path()).expect("bare");
    run(
        &root,
        &[
            "remote",
            "add",
            "origin",
            remote.path().to_str().expect("path"),
        ],
    )
    .expect("remote");
    run(&root, &["commit", "--allow-empty", "-m", "first"]).expect("first");
    run(&root, &["push", "-u", "origin", "main:destination"]).expect("track");
    run(&root, &["branch", "other"]).expect("branch");
    run(
        &root,
        &[
            "config",
            "--local",
            "remote.origin.push",
            "refs/heads/*:refs/heads/*",
        ],
    )
    .expect("config");
    run(&root, &["commit", "--allow-empty", "-m", "next"]).expect("next");
    let pending = inspect(&root).expect("status bar before push");
    assert!(!pending.upstream_matches_head);
    assert_eq!((pending.ahead, pending.behind), (1, 0));
    apply(&root, Action::Push);
    let pushed = inspect(&root).expect("status bar after push");
    assert!(pushed.upstream_matches_head);
    assert_eq!((pushed.ahead, pushed.behind), (0, 0));
    apply(&root, Action::Fetch);
    apply(&root, Action::Pull);
    assert_eq!(
        bare.refname_to_id("refs/heads/destination")
            .expect("destination")
            .to_string(),
        inspect(&root).expect("snapshot").history[0].0
    );
    assert!(bare.find_reference("refs/heads/other").is_err());
}

#[test]
fn resolve_real_conflict_checks_worktree_and_stages_only_selected_file() {
    let (_tmp, root) = repo();
    let file = "hello.txt";
    let save = |s: &str| {
        fs::write(root.join(file), s).expect("write");
        run(&root, &["add", "--", file]).expect("add");
        run(&root, &["commit", "-m", s]).expect("commit");
    };
    save("base\n");
    apply(&root, Action::Create("topic".into()));
    save("right\n");
    apply(&root, Action::Switch("main".into()));
    save("left\n");
    assert!(run(&root, &["merge", "topic"]).is_err());
    let now = inspect(&root).expect("conflict");
    let source = execute(&root, &Action::Diff(now.changes[0].clone()), "").expect("read");
    let action = Action::Resolve(file.into(), source.clone(), vec![conflict::Choice::Both]);
    fs::write(root.join(file), "other edit").expect("external");
    assert_eq!(
        execute(&root, &action, &now.stamp).expect_err("external"),
        "fileChanged"
    );
    fs::write(root.join(file), source).expect("restore");
    fs::write(root.join("keep"), "untouched").expect("other");
    apply(&root, action);
    assert_eq!(
        run(&root, &["show", ":hello.txt"]).expect("index"),
        "left\nright\n"
    );
    assert!(run(&root, &["ls-files", "-u"])
        .expect("resolved")
        .is_empty());
    assert_eq!(
        run(&root, &["diff", "--cached", "--name-only"]).expect("names"),
        "hello.txt\n"
    );
    assert!(inspect(&root).expect("ready").finish_merge);
    apply(&root, commit("merge topic", None));
    assert_eq!(
        Repository::open(&root).expect("repo").state(),
        RepositoryState::Clean
    );
}

#[test]
fn sidebar_distinguishes_untracked_index_and_worktree() {
    let (_tmp, root) = repo();
    let path = "nested file.txt";
    fs::write(root.join(path), "first\nlast").expect("write");
    let s = inspect_sidebar(&root).expect("untracked");
    assert_eq!(s.stats[&(false, path.into())], (2, 0));
    apply(&root, Action::Toggle(s.changes[0].clone()));
    fs::write(root.join(path), "first\nchanged").expect("modify");
    let s = inspect_sidebar(&root).expect("both");
    assert_eq!(s.stats[&(true, path.into())], (2, 0));
    assert_eq!(s.stats[&(false, path.into())], (1, 1));
    apply(&root, commit("initial", None));
    let s = inspect_sidebar(&root).expect("history");
    assert_eq!(s.graph.len(), 1);
    assert_eq!(s.graph[0].author, "Workspace Test");
}

#[test]
fn graph_layout_preserves_fork_join_colors_and_worktrees() {
    let (_tmp, root) = repo();
    fs::write(root.join("a.txt"), "base\n").expect("write");
    run(&root, &["add", "a.txt"]).expect("add");
    run(&root, &["commit", "-m", "base"]).expect("base");

    run(&root, &["checkout", "-q", "-b", "feature"]).expect("branch");
    fs::write(root.join("b.txt"), "feat\n").expect("write");
    run(&root, &["add", "b.txt"]).expect("add");
    run(&root, &["commit", "-m", "feat"]).expect("feat");

    run(&root, &["checkout", "-q", "main"]).expect("main");
    fs::write(root.join("c.txt"), "main\n").expect("write");
    run(&root, &["add", "c.txt"]).expect("add");
    run(&root, &["commit", "-m", "main"]).expect("main");

    run(&root, &["merge", "-q", "--no-ff", "feature", "-m", "merge feature"]).expect("merge");
    run(&root, &["branch", "worktree-temp-1"]).expect("wt1");
    run(&root, &["branch", "worktree-temp-2"]).expect("wt2");
    run(&root, &["tag", "v1.0.0"]).expect("tag");

    let s = inspect_sidebar(&root).expect("snapshot");
    assert!(s.graph.len() >= 4);
    let head = &s.graph[0];
    assert!(head.head);
    assert!(head.merge);
    assert!(!head.continuing_lanes.is_empty());
    assert!(head
        .links
        .iter()
        .any(|link| link.kind == details::LinkKind::Fork));
    assert!(head
        .refs
        .iter()
        .any(|r| r.name == "main" && r.kind == details::RefKind::Branch));
    assert!(head
        .refs
        .iter()
        .any(|r| r.name == "v1.0.0" && r.kind == details::RefKind::Tag));
    assert_eq!(head.worktrees.len(), 2);

    let base = s.graph.last().expect("base node");
    assert!(base
        .links
        .iter()
        .any(|link| link.kind == details::LinkKind::Join));
}

#[test]
fn graph_badge_colors_meet_wcag_aa_in_all_themes() {
    use crate::style::Theme;
    let palette = [
        0xffb000, 0xdc267f, 0x994f00, 0x40b0a6, 0xb66dff, details::HEAD_COLOR,
        details::REMOTE_COLOR, details::TAG_COLOR,
    ];
    let lum = |c: gpui::Rgba| {
        let ch = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    };
    let ratio = |a: gpui::Rgba, b: gpui::Rgba| {
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    };
    for theme_idx in 0..4 {
        let t = Theme::load(theme_idx);
        for color in palette {
            let (bg, fg) = details::badge_colors(color, t.text, t.panel);
            assert!(
                ratio(fg, bg) >= 4.5,
                "theme {theme_idx} color {color:#06x} contrast below 4.5"
            );
        }
    }
}

#[test]
fn file_history_tracks_renames_deletion_and_scoped_changes() -> Result<(), String> {
    let (_tmp, root) = repo();
    let commit = |title: &str| {
        run(&root, &["add", "-A"])?;
        run(&root, &["commit", "-qm", title])
    };
    let old = root.join("old name.ts");
    let new = root.join("新名字.ts");
    fs::write(&old, "a\nb\nc\n").map_err(error)?;
    commit("add")?;
    fs::rename(&old, &new).map_err(error)?;
    commit("move")?;
    fs::write(&new, "a\nB\nc\n").map_err(error)?;
    fs::write(root.join("other"), "other").map_err(error)?;
    commit("modify")?;
    let page = file_history::history(&new, "main", true, 2, 0)?;
    assert!(page.more);
    assert_eq!(page.rows.len(), 2);
    let next = file_history::history(&new, "main", true, 2, 2)?;
    assert!(!next.more);
    assert_eq!(next.rows.len(), 1);
    assert_eq!(next.rows[0].kind, 'A');
    let c = file_history::content(&root, &page.rows[0])?;
    assert_eq!(c.detail.files.len(), 2);
    assert_eq!(c.version.iter().map(|&i| c.lines[i].text.as_str()).collect::<Vec<_>>(), ["a", "B", "c"]);
    assert_eq!(c.marks.len(), 2);
    let renamed = &page.rows[1];
    assert_eq!(renamed.old, "old name.ts");
    assert_eq!(file_history::content(&root, renamed)?.lines.len(), 3);
    fs::remove_file(&new).map_err(error)?;
    commit("delete")?;
    let page = file_history::history(&new, "", true, 100, 0)?;
    assert_eq!(page.rows.iter().map(|r| r.kind).collect::<String>(), "DMRA");
    assert!(file_history::content(&root, &page.rows[0])?.version.is_empty());
    assert_eq!(file_history::content(&root, &page.rows[3])?.version.len(), 3);
    Ok(())
}

#[test]
fn file_history_highlights_rust_lifetimes_without_broken_string_span() {
    let mut h = krosna_native_editor::native::SyntaxHighlighter::new(Path::new("sample.rs"));
    let line = "pub fn demo<'a>(s: &'a str) -> usize { 42 }";
    let spans = h.spans_bytes(line);
    // "42" 必须是数字高亮(2)，不能被 `'a` 误吞进字符串高亮(1)。
    let num_at = line.find("42").expect("42");
    assert!(
        spans.iter().any(|(r, c)| r.start == num_at && *c == 2),
        "expected number span for 42, got {spans:?}"
    );
    assert!(
        !spans
            .iter()
            .any(|(r, c)| *c == 1 && r.start <= num_at && r.end > num_at),
        "lifetime falsely swallowed trailing code as string: {spans:?}"
    );
}


fn commit(message: &str, stage_all: Option<[u8; 32]>) -> Action {
    Action::Commit { message: message.into(), stage_all, mode: CommitMode::Normal }
}

#[test]
fn sync_rebases_diverged_history_and_partial_push_preserves_commit() -> Result<(), String> {
    let (_tmp, root) = repo();
    let (_peer, peer) = repo();
    let remote = tempfile::tempdir().expect("remote");
    let bare = Repository::init_bare(remote.path()).map_err(error)?;
    for dir in [&root, &peer] {
        run(dir, &["remote", "add", "origin", remote.path().to_str().expect("path")])?;
    }
    run(&root, &["commit", "--allow-empty", "-m", "base"])?;
    run(&root, &["push", "-u", "origin", "main:topic"])?;
    run(&peer, &["fetch", "origin"])?;
    run(&peer, &["reset", "--hard", "origin/topic"])?;
    fs::write(peer.join("other"), "remote").map_err(error)?;
    run(&peer, &["add", "other"])?;
    run(&peer, &["commit", "-m", "remote"])?;
    run(&peer, &["push", "origin", "main:topic"])?;

    fs::write(root.join("local"), "local").map_err(error)?;
    let before = inspect(&root)?;
    let op = Action::Commit {
        message: "local".into(),
        stage_all: before.worktree,
        mode: CommitMode::Push,
    };
    let (local, partial) = workflow(&root, &op, &before.stamp);
    local?;
    let (created_oid, _) = partial.expect("partial remote failure");
    let local_oid = run(&root, &["rev-parse", "HEAD"])?.trim().to_owned();
    assert_eq!(created_oid.map(|id| id.to_string()), Some(local_oid));
    assert!(inspect(&root)?.changes.is_empty());
    apply(&root, Action::Sync);
    let after = inspect(&root)?;
    assert_eq!((after.ahead, after.behind), (0, 0));
    assert_eq!(fs::read_to_string(root.join("other")).map_err(error)?, "remote");
    assert_eq!(bare.refname_to_id("refs/heads/topic").map_err(error)?.to_string(),
        run(&root, &["rev-parse", "HEAD"])?.trim());
    assert_eq!(run(&root, &["rev-list", "--count", "HEAD"])?.trim(), "3");
    Ok(())
}

#[test]
fn push_rejection_filter_skips_network_errors() {
    assert!(is_push_rejected("! [rejected] main -> main (fetch first)"));
    assert!(is_push_rejected("error: non-fast-forward updates were rejected"));
    assert!(is_push_rejected("Updates were rejected because the remote contains work"));
    assert!(!is_push_rejected("fatal: unable to access 'https://example.invalid/': Could not resolve host"));
    assert!(!is_push_rejected("fatal: Authentication failed"));
    assert!(!is_push_rejected("fatal: operation timed out"));
}

#[test]
fn rebase_conflict_supports_abort_and_continue() -> Result<(), String> {
    let (_tmp, root) = repo();
    let (_peer, peer) = repo();
    let remote = tempfile::tempdir().expect("remote");
    let _bare = Repository::init_bare(remote.path()).map_err(error)?;
    for dir in [&root, &peer] {
        run(dir, &["remote", "add", "origin", remote.path().to_str().expect("path")])?;
    }
    fs::write(root.join("shared.txt"), "base\n").map_err(error)?;
    run(&root, &["add", "shared.txt"])?;
    run(&root, &["commit", "-m", "base"])?;
    run(&root, &["push", "-u", "origin", "main"])?;

    run(&peer, &["fetch", "origin"])?;
    run(&peer, &["reset", "--hard", "origin/main"])?;
    fs::write(peer.join("shared.txt"), "remote\n").map_err(error)?;
    run(&peer, &["add", "shared.txt"])?;
    run(&peer, &["commit", "-m", "remote"])?;
    run(&peer, &["push", "origin", "main"])?;

    fs::write(root.join("shared.txt"), "local\n").map_err(error)?;
    run(&root, &["add", "shared.txt"])?;
    run(&root, &["commit", "-m", "local"])?;

    let before = inspect(&root)?;
    assert!(execute(&root, &Action::Sync, &before.stamp).is_err());
    let conflicted = inspect(&root)?;
    assert!(conflicted.rebase_in_progress);
    assert!(!conflicted.finish_rebase());
    assert!(execute(&root, &Action::RebaseContinue, &conflicted.stamp).is_err());

    // Abort restores clean pre-rebase state.
    execute(&root, &Action::RebaseAbort, &conflicted.stamp)?;
    let aborted = inspect(&root)?;
    assert!(!aborted.rebase_in_progress);
    assert!(!aborted.blocked);
    assert_eq!(fs::read_to_string(root.join("shared.txt")).map_err(error)?, "local\n");

    // Retry sync, resolve conflict, stage, and continue rebase.
    assert!(execute(&root, &Action::Sync, &aborted.stamp).is_err());
    fs::write(root.join("shared.txt"), "merged\n").map_err(error)?;
    run(&root, &["add", "shared.txt"])?;
    let ready = inspect(&root)?;
    assert!(ready.rebase_in_progress);
    assert!(ready.finish_rebase());
    execute(&root, &Action::RebaseContinue, &ready.stamp)?;
    let done = inspect(&root)?;
    assert!(!done.rebase_in_progress);
    assert!(!done.blocked);
    assert_eq!(fs::read_to_string(root.join("shared.txt")).map_err(error)?, "merged\n");
    Ok(())
}

#[test]
fn discard_restores_modified_and_deleted_files_and_preserves_staged_index() -> Result<(), String> {
    let (_tmp, root) = repo();
    let nested = root.join("nested");
    let deleted_file = nested.join("run.json");
    let tracked = root.join("other.txt");
    fs::create_dir_all(&nested).map_err(error)?;
    fs::write(&deleted_file, "original\n").map_err(error)?;
    fs::write(&tracked, "base\n").map_err(error)?;
    run(&root, &["add", "-A"])?;
    run(&root, &["commit", "-m", "initial"])?;

    // Modify tracked file and discard -> restores committed content.
    fs::write(&tracked, "dirty\n").map_err(error)?;
    let s = inspect(&root)?;
    let mod_change = s
        .changes
        .iter()
        .find(|c| !c.staged && c.path == "other.txt" && c.code == 'M')
        .cloned()
        .expect("modified change");
    execute(
        &root,
        &Action::Discard(discard_digest(&root, &mod_change)?, mod_change),
        &s.stamp,
    )?;
    assert_eq!(fs::read_to_string(&tracked).map_err(error)?, "base\n");
    assert!(inspect(&root)?.changes.is_empty());

    // Delete file and parent dir -> discard recreates both from index.
    fs::remove_dir_all(&nested).map_err(error)?;
    let s = inspect(&root)?;
    let del_change = s
        .changes
        .iter()
        .find(|c| !c.staged && c.path == "nested/run.json" && c.code == 'D')
        .cloned()
        .expect("deleted change");
    assert_eq!(del_change.code, 'D');
    assert_eq!(Action::Discard(discard_digest(&root, &del_change)?, del_change.clone()).label(), "gitRestoreFile");
    execute(&root, &Action::Discard(discard_digest(&root, &del_change)?, del_change), &s.stamp)?;
    assert_eq!(fs::read_to_string(&deleted_file).map_err(error)?, "original\n");
    assert!(inspect(&root)?.changes.is_empty());

    // Both staged and unstaged edits on the same file -> discard keeps staged version.
    fs::write(&tracked, "staged\n").map_err(error)?;
    run(&root, &["add", "other.txt"])?;
    fs::write(&tracked, "unstaged\n").map_err(error)?;
    let s = inspect(&root)?;
    let staged_change = s
        .changes
        .iter()
        .find(|c| c.staged && c.path == "other.txt")
        .cloned()
        .expect("staged change");
    let unstaged_change = s
        .changes
        .iter()
        .find(|c| !c.staged && c.path == "other.txt")
        .cloned()
        .expect("unstaged change");
    assert_eq!(
        execute(&root, &Action::Discard([0; 32], staged_change), &s.stamp),
        Err("stale".into())
    );
    assert_eq!(
        execute(
            &root,
            &Action::Discard(
                discard_digest(&root, &unstaged_change)?,
                unstaged_change.clone()
            ),
            "bad-stamp"
        ),
        Err("stale".into())
    );
    execute(
        &root,
        &Action::Discard(discard_digest(&root, &unstaged_change)?, unstaged_change),
        &s.stamp,
    )?;
    assert_eq!(fs::read_to_string(&tracked).map_err(error)?, "staged\n");
    let after = inspect(&root)?;
    assert_eq!(after.changes.len(), 1);
    assert!(after.changes[0].staged);
    Ok(())
}

#[test]
fn discard_restores_deleted_file_on_unborn_branch_from_index() -> Result<(), String> {
    let (_tmp, root) = repo();
    let sub = root.join("sub");
    let file = sub.join("item.txt");
    fs::create_dir_all(&sub).map_err(error)?;
    fs::write(&file, "idx\n").map_err(error)?;
    run(&root, &["add", "sub/item.txt"])?;
    fs::remove_dir_all(&sub).map_err(error)?;
    let s = inspect(&root)?;
    let del_change = s
        .changes
        .iter()
        .find(|c| !c.staged && c.path == "sub/item.txt" && c.code == 'D')
        .cloned()
        .expect("deleted change");
    execute(
        &root,
        &Action::Discard(discard_digest(&root, &del_change)?, del_change),
        &s.stamp,
    )?;
    assert_eq!(fs::read_to_string(&file).map_err(error)?, "idx\n");
    Ok(())
}

#[test]
fn discard_rejects_conflict_and_untracked_escape() -> Result<(), String> {
    let (_tmp, root) = repo();
    let file = root.join("c.txt");
    fs::write(&file, "base\n").map_err(error)?;
    run(&root, &["add", "c.txt"])?;
    run(&root, &["commit", "-m", "base"])?;
    run(&root, &["checkout", "-q", "-b", "topic"])?;
    fs::write(&file, "right\n").map_err(error)?;
    run(&root, &["add", "c.txt"])?;
    run(&root, &["commit", "-m", "right"])?;
    run(&root, &["checkout", "-q", "main"])?;
    fs::write(&file, "left\n").map_err(error)?;
    run(&root, &["add", "c.txt"])?;
    run(&root, &["commit", "-m", "left"])?;
    assert!(run(&root, &["merge", "topic"]).is_err());

    let s = inspect(&root)?;
    let conflict_change = s.changes[0].clone();
    assert_eq!(conflict_change.code, 'U');
    assert_eq!(
        execute(&root, &Action::Discard([0; 32], conflict_change), &s.stamp),
        Err("conflicts".into())
    );
    Ok(())
}

#[test]
#[ignore = "requires Windows desktop recycle bin"]
fn discard_untracked_file_moves_to_trash() -> Result<(), String> {
    let (_tmp, root) = repo();
    let file = root.join("temp-untracked.txt");
    fs::write(&file, "junk\n").map_err(error)?;
    let s = inspect(&root)?;
    let untracked = s
        .changes
        .iter()
        .find(|c| !c.staged && c.path == "temp-untracked.txt" && c.code == 'A')
        .cloned()
        .expect("untracked change");
    execute(
        &root,
        &Action::Discard(discard_digest(&root, &untracked)?, untracked),
        &s.stamp,
    )?;
    assert!(!file.exists());
    Ok(())
}

#[test]
fn discard_rejects_later_edits_in_nested_project() -> Result<(), String> {
    let (_tmp, root) = repo();
    let project = root.join("sub");
    fs::create_dir(&project).map_err(error)?;
    let file = project.join("audit.txt");
    fs::write(&file, "base").map_err(error)?;
    run(&root, &["add", "sub/audit.txt"])?;
    run(&root, &["commit", "-m", "base"])?;
    fs::write(&file, "first edit").map_err(error)?;
    let s = inspect(&project)?;
    let c = s.changes[0].clone();
    let action = Action::Discard(discard_digest(&s.root, &c)?, c.clone());
    fs::write(&file, "newer edit").map_err(error)?;
    assert_eq!(execute(&project, &action, &s.stamp), Err("stale".into()));
    assert_eq!(fs::read_to_string(&file).map_err(error)?, "newer edit");
    assert_eq!(
        crate::tools::git_panel::repo_entry_path(&s.root, &c.path),
        file
    );
    Ok(())
}

#[test]
fn remote_menu_config_publish_and_track() -> Result<(), String> {
    let (_tmp, root) = repo();
    let remote = tempfile::tempdir().map_err(error)?;
    run(remote.path(), &["init", "--bare", "-q"])?;
    run(&root, &["commit", "--allow-empty", "-m", "initial"])?;
    let url = remote.path().to_str().ok_or("path")?.to_owned();
    apply(&root, Action::AddRemote("origin".into(), "initial-path".into()));
    let stale = inspect(&root)?;
    apply(&root, Action::SetRemoteUrl("origin".into(), url.clone()));
    let publish = Action::Publish("origin".into());
    assert_eq!(execute(&root, &publish, &stale.stamp), Err("stale".into()));
    let current = inspect_sidebar(&root)?;
    assert_eq!(current.remotes[0].1, url);
    assert!(current.upstream.is_none());
    execute(&root, &publish, &current.stamp)?;
    assert_eq!(inspect(&root)?.upstream.as_deref(), Some("origin/main"));
    run(&root, &["branch", "--unset-upstream"])?;
    apply(&root, Action::Fetch);
    let updated = inspect_sidebar(&root)?;
    assert!(updated.remote_branches.contains(&"origin/main".to_owned()));
    execute(&root, &Action::SetUpstream("origin/main".into()), &updated.stamp)?;
    assert_eq!(inspect(&root)?.upstream.as_deref(), Some("origin/main"));
    run(&root, &["switch", "--detach"])?;
    assert_eq!(execute(&root, &publish, &inspect(&root)?.stamp), Err("gitConnectRemoteDetached".into()));
    Ok(())
}

#[test]
fn invalid_remote_inputs_are_rejected() {
    assert!(!valid_remote("", "repo"));
    assert!(!valid_remote("-bad", "repo"));
    assert!(!valid_remote("origin", ""));
    assert!(!valid_remote("origin", "ext::test"));
    assert!(valid_remote("origin", "git@example.invalid:team/repo.git"));
}

#[test]
fn parse_porcelain_status_handles_conflicts_staged_unstaged_renames_and_untracked() {
    let raw = concat!(
        "?? sql/中文 [new].sql\0",
        "MM src/app.rs\0",
        "A  added.txt\0",
        " D deleted.txt\0",
        "T  mode.sh\0",
        " A intent.txt\0",
        "R  new_name.txt\0old_name.txt\0",
        "UU conflict_uu.txt\0",
        "DD conflict_dd.txt\0",
        "AA conflict_aa.txt\0",
        "!! ignored.log\0",
    );
    let (changes, changed_files, blocked) =
        parse_porcelain_status(raw.as_bytes()).expect("parse status");
    assert!(blocked);
    assert_eq!(changed_files, 10);
    assert_eq!(
        changes,
        vec![
            Change {
                path: "sql/中文 [new].sql".into(),
                staged: false,
                code: 'A',
            },
            Change {
                path: "src/app.rs".into(),
                staged: true,
                code: 'M',
            },
            Change {
                path: "src/app.rs".into(),
                staged: false,
                code: 'M',
            },
            Change {
                path: "added.txt".into(),
                staged: true,
                code: 'A',
            },
            Change {
                path: "deleted.txt".into(),
                staged: false,
                code: 'D',
            },
            Change {
                path: "mode.sh".into(),
                staged: true,
                code: 'T',
            },
            Change {
                path: "intent.txt".into(),
                staged: false,
                code: 'A',
            },
            Change {
                path: "new_name.txt".into(),
                staged: true,
                code: 'R',
            },
            Change {
                path: "conflict_uu.txt".into(),
                staged: false,
                code: 'U',
            },
            Change {
                path: "conflict_dd.txt".into(),
                staged: false,
                code: 'U',
            },
            Change {
                path: "conflict_aa.txt".into(),
                staged: false,
                code: 'U',
            },
        ]
    );
    assert!(parse_porcelain_status(b"M\0").is_err());
    assert_eq!(
        parse_porcelain_status(b" M \xff\0").expect_err("utf8"),
        "UTF-8"
    );
}

#[cfg(target_os = "windows")]
#[test]
fn inspect_matches_git_cli_for_case_colliding_index_entries() {
    let (_tmp, root) = repo();
    run(&root, &["config", "--local", "core.ignorecase", "true"]).expect("ignorecase");
    let upper = root.join("AcademicPostAction.java");
    fs::write(&upper, "public class AcademicPostAction {}\n").expect("write");
    run(&root, &["add", "AcademicPostAction.java"]).expect("add upper");
    let blob = run(&root, &["hash-object", "-w", "AcademicPostAction.java"])
        .expect("hash")
        .trim()
        .to_owned();
    run(
        &root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},academicPostAction.java"),
        ],
    )
    .expect("add lower");
    run(&root, &["commit", "-m", "both casings"]).expect("commit");
    fs::write(root.join("note.sql"), "select 1;\n").expect("untracked");

    assert_eq!(
        run(&root, &["status", "--porcelain"]).expect("cli status"),
        "?? note.sql\n"
    );
    let s = inspect_sidebar(&root).expect("inspect sidebar");
    assert_eq!(s.changed_files, 1);
    assert_eq!(
        s.changes,
        vec![Change {
            path: "note.sql".into(),
            staged: false,
            code: 'A',
        }]
    );
}

#[test]
fn picker_manages_local_branches_and_checks_source_tip() -> Result<(), String> {
    use branch::{Kind, Operation};
    let (_tmp, root) = repo();
    run(&root, &["commit", "--allow-empty", "-m", "first"])?;
    run(&root, &["branch", "topic/old"])?;
    let before = inspect(&root)?;
    let source = "refs/heads/topic/old".to_string();
    let rename = Operation {
        oid: before.tips[&source],
        source: source.clone(),
        kind: Kind::Rename("topic/new".into()),
    };
    let mut stars = std::collections::BTreeSet::from(["topic/old".to_string()]);
    execute(&root, &Action::Branch(rename.clone()), &before.stamp)?;
    assert!(rename.update_favorites(&mut stars));
    assert!(stars.contains("topic/new"));
    apply(&root, Action::Switch("topic/new".into()));
    run(&root, &["commit", "--allow-empty", "-m", "feature"])?;
    apply(&root, Action::Switch("main".into()));
    let current = inspect(&root)?;
    let mut operation = Operation {
        source: "refs/heads/topic/new".into(),
        kind: Kind::Delete,
        ..rename
    };
    assert_eq!(
        execute(&root, &Action::Branch(operation.clone()), &current.stamp),
        Err("stale".into())
    );
    operation.oid = current.tips[&operation.source];
    assert!(execute(&root, &Action::Branch(operation.clone()), &current.stamp).is_err());
    apply(
        &root,
        Action::Branch(Operation {
            kind: Kind::Merge,
            ..operation.clone()
        }),
    );
    assert_eq!(inspect(&root)?.head_oid, Some(operation.oid));
    apply(&root, Action::Branch(operation.clone()));
    assert!(operation.update_favorites(&mut stars) && stars.is_empty());
    assert!(!inspect(&root)?.branches.contains(&"topic/new".to_string()));
    Ok(())
}

#[test]
fn picker_creates_isolated_worktree_and_checks_out_remote_and_tag() -> Result<(), String> {
    use branch::{Kind, Operation};
    let (tmp, root) = repo();
    let nested = root.join("project");
    fs::create_dir(&nested).map_err(error)?;
    run(&nested, &["init", "-q", "-b", "main"])?;
    run(
        &nested,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ],
    )?;
    let remote = tmp.path().join("remote.git");
    Repository::init_bare(&remote).map_err(error)?;
    run(
        &nested,
        &["remote", "add", "origin", remote.to_str().ok_or("path")?],
    )?;
    run(&nested, &["push", "origin", "main:feature/demo"])?;
    run(&nested, &["tag", "release/v1"])?;
    let s = inspect(&nested)?;
    assert!(s.remote_branches.contains(&"origin/feature/demo".into()));
    assert_eq!(s.tags, ["release/v1"]);
    let oid = s.head_oid.ok_or("missing commit")?;
    let path = branch::worktree_path(&s, "feature/test").ok_or("path")?;
    assert_eq!(path, root.join("project-feature-test"));
    assert_eq!(
        branch::sibling_path(&s, "custom dir"),
        Some(root.join("custom dir"))
    );
    for invalid in ["", "..", "../sibling", "x/y", "C:\\work", "."] {
        assert!(branch::sibling_path(&s, invalid).is_none());
    }
    let work = Action::Branch(Operation {
        source: "HEAD".into(),
        oid,
        kind: Kind::Worktree {
            open: false,
            name: "feature/test".into(),
            path: path.clone(),
        },
    });
    apply(&nested, work.clone());
    let linked = inspect(&path)?;
    assert_eq!(linked.branch, "feature/test");
    assert_eq!(
        linked.worktrees.iter().map(|t| &t.path).collect::<Vec<_>>(),
        [&nested, &path]
    );
    assert_eq!(inspect(&nested)?.worktrees, linked.worktrees);
    assert_eq!(inspect(&nested)?.branch, "main");
    assert!(execute(&nested, &work, &inspect(&nested)?.stamp).is_err());
    let custom = root.join("custom dir");
    apply(
        &nested,
        Action::Branch(Operation {
            source: "HEAD".into(),
            oid,
            kind: Kind::Worktree {
                name: "custom/test".into(),
                path: custom.clone(),
                open: true,
            },
        }),
    );
    assert_eq!(inspect(&custom)?.branch, "custom/test");
    for (source, name) in [
        ("refs/remotes/origin/feature/demo", "feature/demo"),
        ("refs/tags/release/v1", "from-tag"),
    ] {
        apply(
            &nested,
            Action::Branch(Operation {
                source: source.into(),
                oid,
                kind: Kind::Checkout(name.into()),
            }),
        );
        let current = inspect(&nested)?;
        assert_eq!(current.branch, name);
        if name == "feature/demo" {
            assert_eq!(current.upstream.as_deref(), Some("origin/feature/demo"));
        }
    }
    Ok(())
}

#[test]
fn worktree_picker_preserves_missing_and_detached_entries_and_removes_only_clean_targets(
) -> Result<(), String> {
    let (_tmp, root) = repo();
    run(&root, &["commit", "--allow-empty", "-m", "base"])?;
    assert!(inspect(&root)?.worktrees[0].main);
    for name in ["linked space", "gone", "other"] {
        run(&root, &["worktree", "add", "--detach", name])?;
    }
    for name in ["gone", "other"] {
        fs::rename(root.join(name), root.join(format!("{name}-moved"))).map_err(error)?;
    }
    let s = inspect(&root)?;
    let find = |name: &str| {
        s.worktrees
            .iter()
            .find(|t| t.path == root.join(name))
            .cloned()
            .ok_or("missing")
    };
    let live = find("linked space")?;
    assert!(live.branch.is_none() && !live.oid.is_empty());
    assert!(!live.removable(&live.path));
    assert!(!s.worktrees[0].removable(&root));
    let gone = find("gone")?;
    assert!(gone.missing);
    apply(&root, Action::RemoveTree(gone));
    let after = inspect(&root)?;
    assert!(after.worktrees.contains(&find("other")?));
    assert_eq!(after.worktrees.len(), 3);
    let file = live.path.join("local.txt");
    fs::write(&file, "save").map_err(error)?;
    assert_eq!(live.changes(), Some(1));
    let action = Action::RemoveTree(live.clone());
    assert!(execute(&root, &action, &inspect(&root)?.stamp).is_err());
    assert!(file.exists());
    fs::write(root.join(".git/info/exclude"), "local.txt\n").map_err(error)?;
    assert_eq!(live.changes(), Some(0));
    assert_eq!(
        execute(&root, &action, &inspect(&root)?.stamp),
        Err("treeDirty".into())
    );
    assert!(file.exists());
    fs::remove_file(file).map_err(error)?;
    run(&root, &["worktree", "lock", "linked space"])?;
    assert!(execute(&root, &action, &inspect(&root)?.stamp).is_err());
    run(&root, &["worktree", "unlock", "linked space"])?;
    apply(&root, action);
    assert!(!live.path.exists());
    Ok(())
}
