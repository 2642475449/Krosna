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
    assert!(execute(&root, &Action::Diff(staged.clone()), "")
        .expect("diff")
        .contains("+first"));
    apply(&root, Action::Toggle(staged));
    assert!(inspect(&root).expect("reset").changes.contains(&change));
    apply(&root, Action::Toggle(change));
    apply(&root, Action::Commit("feat(test): first".into()));
    let current = inspect(&root).expect("head");
    assert_eq!(current.history.len(), 1);
    assert_eq!(current.changes[0].path, "other.txt");
    assert!(
        execute(&root, &Action::Show(current.history[0].0.clone()), "")
            .expect("show")
            .contains("+first")
    );
    assert!(execute(&root, &Action::Create("topic".into()), &current.stamp).is_err());
    apply(&root, Action::Toggle(current.changes[0].clone()));
    apply(&root, Action::Commit("test: other".into()));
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
        execute(&root, &Action::Commit("stale".into()), &current.stamp).expect_err("stale"),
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
    apply(&root, Action::Push);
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
    apply(&root, Action::Commit("merge topic".into()));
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
    apply(&root, Action::Commit("initial".into()));
    let s = inspect_sidebar(&root).expect("history");
    assert_eq!(s.graph.len(), 1);
    assert_eq!(s.graph[0].author, "Workspace Test");
}
