use super::{run, Snapshot};
use git2::{Commit, Oid, Repository};
use gpui::{rgb, Rgba};
use std::collections::HashMap;
use std::io::Read;

pub const HEAD_COLOR: u32 = 0x59a4f9;
pub const REMOTE_COLOR: u32 = 0xb180d7;
pub const TAG_COLOR: u32 = 0xea5c00;
const COLOR_REGISTRY: [u32; 5] = [0xffb000, 0xdc267f, 0x994f00, 0x40b0a6, 0xb66dff];
const WORKTREE_BRANCH_PREFIX: &str = "worktree-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    Head,
    Branch,
    Remote,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphRef {
    pub name: String,
    pub kind: RefKind,
    pub color: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Line,
    Join,
    Fork,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphLink {
    pub kind: LinkKind,
    pub from: usize,
    pub to: usize,
    pub color: u32,
}

pub struct Node {
    pub lane: usize,
    pub columns: usize,
    pub color: u32,
    pub head: bool,
    pub merge: bool,
    pub links: Vec<GraphLink>,
    pub continuing_lanes: Vec<u32>,
    pub refs: Vec<GraphRef>,
    pub worktrees: Vec<String>,
    pub author: String,
    pub timestamp_secs: i64,
}

#[derive(Clone)]
struct Lane {
    id: Oid,
    color: u32,
}

fn ref_rank(kind: RefKind) -> u8 {
    match kind {
        RefKind::Head => 0,
        RefKind::Branch => 1,
        RefKind::Remote => 2,
        RefKind::Tag => 3,
    }
}

fn is_symbolic_remote_head(shorthand: Option<&str>) -> bool {
    shorthand.is_some_and(|name| name.ends_with("/HEAD"))
}

pub(super) fn collect_refs(
    repo: &Repository,
    head_oid: Option<Oid>,
    head_branch: Option<&str>,
) -> HashMap<Oid, Vec<(String, RefKind)>> {
    let mut map: HashMap<Oid, Vec<(String, RefKind)>> = HashMap::new();
    if let Ok(references) = repo.references() {
        for reference in references.flatten() {
            if reference.is_remote() && is_symbolic_remote_head(reference.shorthand()) {
                continue;
            }
            let Some(oid) = reference
                .target()
                .or_else(|| reference.peel_to_commit().ok().map(|c| c.id()))
            else {
                continue;
            };
            let Some(name) = reference.shorthand().or_else(|| reference.name()) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let kind = if reference.is_branch() {
                RefKind::Branch
            } else if reference.is_remote() {
                RefKind::Remote
            } else if reference.is_tag() {
                RefKind::Tag
            } else {
                continue;
            };
            map.entry(oid).or_default().push((name.to_owned(), kind));
        }
    }
    if let Some(oid) = head_oid {
        let detached = head_branch.is_none_or(str::is_empty);
        if detached {
            map.entry(oid)
                .or_default()
                .push(("HEAD".to_owned(), RefKind::Head));
        }
    }
    for entries in map.values_mut() {
        entries.sort_by(|a, b| ref_rank(a.1).cmp(&ref_rank(b.1)).then_with(|| a.0.cmp(&b.0)));
    }
    map
}

fn ref_color(name: &str, kind: RefKind, branch_colors: &HashMap<String, u32>) -> Option<u32> {
    match kind {
        RefKind::Head => Some(HEAD_COLOR),
        RefKind::Remote => Some(REMOTE_COLOR),
        RefKind::Tag => Some(TAG_COLOR),
        RefKind::Branch => branch_colors.get(name).copied(),
    }
}

fn commit_label_color(
    oid: Oid,
    refs_by_oid: &HashMap<Oid, Vec<(String, RefKind)>>,
    branch_colors: &HashMap<String, u32>,
) -> Option<u32> {
    let refs = refs_by_oid.get(&oid)?;
    refs.iter()
        .find_map(|(name, kind)| ref_color(name, *kind, branch_colors))
}

fn build_branch_colors(
    commits: &[Commit<'_>],
    refs_by_oid: &HashMap<Oid, Vec<(String, RefKind)>>,
) -> HashMap<String, u32> {
    let mut colors = HashMap::new();
    let mut index = 0usize;
    for commit in commits {
        let Some(refs) = refs_by_oid.get(&commit.id()) else {
            continue;
        };
        for (name, kind) in refs {
            if *kind != RefKind::Branch || colors.contains_key(name) {
                continue;
            }
            colors.insert(name.clone(), COLOR_REGISTRY[index % COLOR_REGISTRY.len()]);
            index += 1;
        }
    }
    colors
}

fn geometry(
    oid: Oid,
    parents: &[Oid],
    input: &[Lane],
    output: &[Lane],
    fallback: u32,
) -> (usize, usize, u32, Vec<GraphLink>) {
    let source = input.iter().position(|item| item.id == oid);
    let lane = source.unwrap_or(input.len());
    let columns = input.len().max(output.len()).max(lane + 1).max(1);
    let continues = !parents.is_empty();
    let color = (continues.then(|| output.get(lane).map(|item| item.color)).flatten())
        .or_else(|| input.get(lane).map(|item| item.color))
        .unwrap_or(fallback);
    let mut links = Vec::new();
    let mut next = 0usize;
    for (from, item) in input.iter().enumerate() {
        if item.id == oid {
            if from != lane {
                links.push(GraphLink {
                    kind: LinkKind::Join,
                    from,
                    to: lane,
                    color: item.color,
                });
            } else if continues {
                next += 1;
            }
        } else if output.get(next).is_some_and(|out| out.id == item.id) {
            links.push(GraphLink {
                kind: LinkKind::Line,
                from,
                to: next,
                color: item.color,
            });
            next += 1;
        }
    }
    for parent in parents.iter().skip(1) {
        if let Some(to) = output.iter().rposition(|item| item.id == *parent) {
            links.push(GraphLink {
                kind: LinkKind::Fork,
                from: lane,
                to,
                color: output[to].color,
            });
        }
    }
    if let Some(src) = source {
        links.push(GraphLink {
            kind: LinkKind::Up,
            from: lane,
            to: lane,
            color: input[src].color,
        });
    }
    if continues {
        links.push(GraphLink {
            kind: LinkKind::Down,
            from: lane,
            to: lane,
            color,
        });
    }
    (lane, columns, color, links)
}

/// 按旧版 VS Code SCM History 泳道模型计算所有提交行的连线、颜色与引用徽标。
pub(super) fn layout(
    commits: &[Commit<'_>],
    refs_by_oid: &HashMap<Oid, Vec<(String, RefKind)>>,
    head_oid: Option<Oid>,
) -> Vec<Node> {
    let branch_colors = build_branch_colors(commits, refs_by_oid);
    let commit_set: std::collections::HashSet<Oid> = commits.iter().map(Commit::id).collect();
    let mut input: Vec<Lane> = Vec::new();
    let mut color_index = 0usize;
    let mut nodes = Vec::with_capacity(commits.len());

    for commit in commits {
        let oid = commit.id();
        let parents: Vec<Oid> = commit.parent_ids().collect();
        let mut output: Vec<Lane> = Vec::with_capacity(input.len() + parents.len());
        let mut first_parent_added = false;
        let label_color = commit_label_color(oid, refs_by_oid, &branch_colors);

        for item in &input {
            if item.id != oid {
                output.push(item.clone());
            } else if !first_parent_added {
                if let Some(&first_parent) = parents.first() {
                    output.push(Lane {
                        id: first_parent,
                        color: label_color.unwrap_or(item.color),
                    });
                    first_parent_added = true;
                }
            }
        }

        for (i, &parent) in parents.iter().enumerate().skip(usize::from(first_parent_added)) {
            let color = if i == 0 {
                label_color
            } else if commit_set.contains(&parent) {
                commit_label_color(parent, refs_by_oid, &branch_colors)
            } else {
                None
            }
            .unwrap_or_else(|| {
                let c = COLOR_REGISTRY[color_index % COLOR_REGISTRY.len()];
                color_index += 1;
                c
            });
            output.push(Lane { id: parent, color });
        }

        let (lane, columns, color, links) =
            geometry(oid, &parents, &input, &output, HEAD_COLOR);
        let head = head_oid == Some(oid)
            || refs_by_oid
                .get(&oid)
                .is_some_and(|refs| refs.iter().any(|(_, kind)| *kind == RefKind::Head));

        let mut refs = Vec::new();
        let mut worktrees = Vec::new();
        if let Some(entries) = refs_by_oid.get(&oid) {
            for (name, kind) in entries {
                if *kind == RefKind::Branch && name.starts_with(WORKTREE_BRANCH_PREFIX) {
                    worktrees.push(name.clone());
                } else {
                    refs.push(GraphRef {
                        name: name.clone(),
                        kind: *kind,
                        color: ref_color(name, *kind, &branch_colors).unwrap_or(color),
                    });
                }
            }
        }

        let continuing_lanes: Vec<u32> = output.iter().map(|item| item.color).collect();

        nodes.push(Node {
            lane,
            columns,
            color,
            head,
            merge: parents.len() > 1,
            links,
            continuing_lanes,
            refs,
            worktrees,
            author: commit.author().name().unwrap_or_default().to_owned(),
            timestamp_secs: commit.time().seconds(),
        });
        input = output;
    }

    nodes
}

fn channel_luminance(c: f32) -> f32 {
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Rgba) -> f32 {
    0.2126 * channel_luminance(c.r)
        + 0.7152 * channel_luminance(c.g)
        + 0.0722 * channel_luminance(c.b)
}

pub(super) fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = luminance(a);
    let lb = luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub fn mix_rgba(a: Rgba, b: Rgba, weight_a: f32) -> Rgba {
    let weight_b = 1. - weight_a;
    Rgba {
        r: a.r * weight_a + b.r * weight_b,
        g: a.g * weight_a + b.g * weight_b,
        b: a.b * weight_a + b.b * weight_b,
        a: 1.,
    }
}

/// 为引用徽标选择与泳道色对比度达标（≥ 4.5:1）的前景与背景色。
pub(crate) fn badge_colors(value: u32, text: Rgba, card: Rgba) -> (Rgba, Rgba) {
    let base = rgb(value);
    let use_text = contrast_ratio(text, base) >= contrast_ratio(card, base);
    let (ink, target) = if use_text { (text, card) } else { (card, text) };
    for step in 0..10 {
        let candidate = mix_rgba(base, target, (10 - step) as f32 / 10.);
        if contrast_ratio(ink, candidate) >= 4.5 {
            return (candidate, ink);
        }
    }
    (target, ink)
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
