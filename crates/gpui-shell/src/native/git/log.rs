use super::details::{self, Node};
use git2::{Oid, Repository};
use std::{collections::HashMap, path::Path};

pub(crate) struct Row {
    pub id: Oid,
    pub node: Node,
    pub summary: String,
    pub email: String,
    pub date: String,
    pub refs: String,
}
#[derive(Clone)]
pub(crate) struct File {
    pub path: String,
    pub old: Option<String>,
    pub status: char,
}
#[derive(Clone)]
pub(crate) struct Detail {
    pub body: String,
    pub parents: Vec<Oid>,
    pub files: Vec<File>,
    pub added: usize,
    pub removed: usize,
}

pub(crate) const PAGE: usize = 100;

pub(crate) fn history(
    root: &Path,
    anchor: Oid,
    limit: usize,
) -> Result<(Vec<Row>, bool), git2::Error> {
    let repo = Repository::open(root)?;
    let mut refs: HashMap<Oid, Vec<String>> = HashMap::new();
    for r in repo
        .references()?
        .flatten()
        .filter(|r| r.is_branch() || r.is_tag() || r.is_remote())
    {
        if let (Some(oid), Some(name)) = (r.target(), r.shorthand()) {
            refs.entry(oid).or_default().push(name.to_owned());
        }
    }
    let mut walk = repo.revwalk()?;
    walk.set_sorting(git2::Sort::TIME | git2::Sort::TOPOLOGICAL)?;
    walk.push_head()?;
    walk.push(anchor)?;
    let mut ids = walk.take(limit + 1).collect::<Result<Vec<_>, _>>()?;
    // 旧提交不在近期页面内时从它开始，避免遍历整段历史。
    if !ids.iter().take(limit.min(PAGE)).any(|id| *id == anchor) {
        let mut older = repo.revwalk()?;
        older.set_sorting(git2::Sort::TIME | git2::Sort::TOPOLOGICAL)?;
        older.push(anchor)?;
        ids = older.take(limit + 1).collect::<Result<Vec<_>, _>>()?;
    }
    let more = ids.len() > limit;
    let head = repo.head().ok();
    let head_oid = head.as_ref().and_then(|h| h.target());
    let head_branch = head.as_ref().and_then(|h| h.shorthand());
    let refs_by_oid = details::collect_refs(&repo, head_oid, head_branch);
    let commits = ids
        .into_iter()
        .take(limit)
        .map(|id| repo.find_commit(id))
        .collect::<Result<Vec<_>, _>>()?;
    let nodes = details::layout(&commits, &refs_by_oid, head_oid);
    let mut rows = Vec::with_capacity(commits.len());
    for (c, node) in commits.into_iter().zip(nodes) {
        let id = c.id();
        let date = chrono::DateTime::from_timestamp(c.time().seconds(), 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        rows.push(Row {
            id,
            node,
            summary: c.summary().unwrap_or_default().to_owned(),
            email: c.author().email().unwrap_or_default().to_owned(),
            date,
            refs: refs.remove(&id).unwrap_or_default().join(", "),
        });
    }
    Ok((rows, more))
}

pub(crate) fn inspect(root: &Path, id: Oid, current: &str) -> Result<Detail, git2::Error> {
    let repo = Repository::open(root)?;
    let c = repo.find_commit(id)?;
    let parents: Vec<_> = c.parent_ids().collect();
    let base = parents
        .first()
        .map(|p| repo.find_commit(*p)?.tree())
        .transpose()?;
    let mut diff = repo.diff_tree_to_tree(base.as_ref(), Some(&c.tree()?), None)?;
    diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)))?;
    let mut files = vec![];
    for d in diff.deltas() {
        let Some(name) = d.new_file().path() else {
            continue;
        };
        let path = name.to_string_lossy().into_owned();
        let old = d
            .old_file()
            .path()
            .filter(|p| *p != name)
            .map(|p| p.to_string_lossy().into_owned());
        let status = match d.status() {
            git2::Delta::Added => 'A',
            git2::Delta::Deleted => 'D',
            git2::Delta::Renamed => 'R',
            git2::Delta::Copied => 'C',
            git2::Delta::Typechange => 'T',
            git2::Delta::Conflicted => 'U',
            _ => 'M',
        };
        files.push(File { path, old, status });
    }
    files.sort_by_key(|f| f.path != current && f.old.as_deref() != Some(current));
    let stats = diff.stats()?;
    Ok(Detail {
        body: c.body().unwrap_or_default().trim().to_owned(),
        parents,
        files,
        added: stats.insertions(),
        removed: stats.deletions(),
    })
}

#[test]
fn log_anchors_old_commit_prioritizes_source_and_scopes_patch(
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let repo = Repository::init(root)?;
    let who = git2::Signature::now("test", "git@example.com")?;
    let mut index = repo.index()?;
    let mut parent = None;
    for file in ["z.rs", "a.rs", "b.rs"] {
        if parent.is_none() {
            std::fs::write(root.join("other.rs"), "other")?;
            index.add_path(Path::new("other.rs"))?;
        }
        std::fs::write(root.join(file), file)?;
        index.add_path(Path::new(file))?;
        let tree = repo.find_tree(index.write_tree()?)?;
        let id = repo.commit(
            Some("HEAD"),
            &who,
            &who,
            "test\n\nbody",
            &tree,
            &parent.iter().collect::<Vec<_>>(),
        )?;
        parent = Some(repo.find_commit(id)?);
    }
    let first = repo.revparse_single("HEAD~2")?.id();
    let (rows, more) = history(root, first, 1)?;
    assert_eq!(rows[0].id, first);
    assert!(!more);
    let detail = inspect(root, first, "z.rs")?;
    assert_eq!(detail.files[0].path, "z.rs");
    assert_eq!(detail.body, "body");
    let patch = super::execute(
        root,
        &super::Action::ShowFile(first, "z.rs".into(), None),
        "",
    )?;
    assert!(patch.contains("+z.rs"));
    assert!(!patch.contains("other"));
    assert!(patch.starts_with("@@ "));
    Ok(())
}
