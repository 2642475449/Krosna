use super::{run, Snapshot};
use git2::{Commit, Oid};
use std::io::Read;

pub struct Node {
    pub lane: usize,
    pub incoming: usize,
    pub edges: Vec<(usize, usize)>,
    pub author: String,
}
pub(super) fn node(lanes: &mut Vec<Oid>, commit: &Commit<'_>) -> Node {
    let incoming = lanes.len();
    let lane = lanes
        .iter()
        .position(|id| *id == commit.id())
        .unwrap_or(incoming);
    let before = lanes.clone();
    if lane < incoming {
        lanes.remove(lane);
    }
    let parents: Vec<_> = commit.parent_ids().collect();
    for (offset, parent) in parents.iter().enumerate() {
        if !lanes.contains(parent) {
            lanes.insert((lane + offset).min(lanes.len()), *parent);
        }
    }
    let mut edges = vec![];
    for (i, id) in before.iter().enumerate().filter(|(i, _)| *i != lane) {
        if let Some(j) = lanes.iter().position(|p| p == id) {
            edges.push((i, j));
        }
    }
    for parent in parents {
        if let Some(j) = lanes.iter().position(|p| *p == parent) {
            edges.push((lane, j));
        }
    }
    Node {
        lane,
        incoming,
        edges,
        author: commit.author().name().unwrap_or_default().to_owned(),
    }
}

pub(super) fn counts(s: &mut Snapshot) {
    for staged in [false, true] {
        let mut args = vec![
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
        ];
        if staged {
            args.push("--cached");
        }
        args.push("--");
        if let Ok(data) = run(&s.root, &args) {
            for entry in data.split_terminator('\0') {
                let mut fields = entry.splitn(3, '\t');
                if let (Some(added), Some(deleted), Some(path)) =
                    (fields.next(), fields.next(), fields.next())
                {
                    if let (Ok(a), Ok(d)) = (added.parse(), deleted.parse()) {
                        s.stats.insert((staged, path.to_owned()), (a, d));
                    }
                }
            }
        }
    }
    // 未跟踪文件无 Git diff，限制总读取量且不跟随符号链接。
    let mut remaining: u64 = 8 * 1024 * 1024;
    for c in s
        .changes
        .iter()
        .filter(|c| !c.staged && c.code == 'A')
        .take(200)
    {
        let file = s.root.join(&c.path);
        let Ok(meta) = file.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > remaining.min(512 * 1024) {
            continue;
        }
        remaining -= meta.len();
        let mut bytes = Vec::new();
        if let Ok(file) = std::fs::File::open(file) {
            if file.take(meta.len() + 1).read_to_end(&mut bytes).is_ok()
                && bytes.len() as u64 == meta.len()
                && !bytes.contains(&0)
            {
                let n = bytes.iter().filter(|b| **b == b'\n').count()
                    + usize::from(bytes.last().is_some_and(|b| *b != b'\n'));
                s.stats.insert((false, c.path.clone()), (n, 0));
            }
        }
    }
}
