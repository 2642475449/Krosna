//! Read-only, aligned text and navigation metadata. Comparison runs on full
//! LF-terminated lines, so whitespace and a missing final newline are changes.
use std::{collections::HashMap, ops::Range};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 300_000;
const TOO_MANY_ROWS: &str = "Diff exceeds 300,000 aligned rows";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DiffKind {
    Equal,
    Added,
    Removed,
    Modified,
    Gap,
}

#[derive(Debug)]
pub struct DiffRow {
    pub number: Option<u64>,
    pub kind: DiffKind,
    /// UTF-8 byte offsets relative to the displayed line, excluding its LF.
    pub spans: Vec<Range<usize>>,
}

#[derive(Default, Debug)]
pub struct DiffSide {
    pub text: String,
    pub rows: Vec<DiffRow>,
    pub jumps: Vec<u64>,
    pub(super) left: bool,
    // Only the right pane paints the center seam. Old/new heights are in rows.
    pub(super) bands: Vec<(u64, u64)>,
    // Absolute ranges of real content including any real trailing LF. A
    // synthetic line separator for alignment is outside these ranges.
    content: Vec<Range<u32>>,
}

#[derive(Debug)]
pub struct DiffPlan {
    pub added: usize,
    pub removed: usize,
    pub count: usize,
    pub sides: Vec<DiffSide>,
}

impl DiffSide {
    fn with_rows(rows: usize, bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            rows: Vec::with_capacity(rows),
            content: Vec::with_capacity(rows),
            jumps: Vec::new(),
            left: false,
            bands: Vec::new(),
        }
    }
    fn push(&mut self, index: usize, line: Option<&str>, kind: DiffKind, spans: Vec<Range<usize>>) {
        let start = self.text.len();
        self.text.push_str(line.unwrap_or_default());
        self.content.push(start as u32..self.text.len() as u32);
        self.rows.push(DiffRow {
            number: line.map(|_| index as u64 + 1),
            kind,
            spans,
        });
    }

    // Called before adding the next row. Both panes must advance even when
    // only one has a real line terminator. A unified view has no gap rows.
    fn separate(&mut self, unified: bool) {
        if let Some(previous) = self.content.last_mut() {
            if previous.start == previous.end || !self.text.ends_with('\n') {
                self.text.push('\n');
                if unified {
                    previous.end += 1;
                }
            }
        }
    }

    pub fn copy(&self, range: Range<u64>) -> String {
        let bound = |n: u64| n.min(self.text.len() as u64) as usize;
        let start = self.text.ceil_char_boundary(bound(range.start));
        let end = self.text.floor_char_boundary(bound(range.end));
        if start >= end {
            return String::new();
        }
        let first = self.content.partition_point(|r| r.end as usize <= start);
        let mut out = String::with_capacity(end - start);
        for row in &self.content[first..] {
            let from = start.max(row.start as usize);
            if from >= end {
                break;
            }
            let to = end.min(row.end as usize);
            if from < to {
                out.push_str(&self.text[from..to]);
            }
        }
        out
    }
}

fn normalize(text: String) -> Result<String, String> {
    if text.len() > MAX_BYTES {
        return Err("Diff input exceeds 16 MiB".into());
    }
    if memchr::memchr_iter(b'\n', text.as_bytes()).count()
        + usize::from(!text.is_empty() && !text.ends_with('\n'))
        > MAX_ROWS
    {
        return Err(TOO_MANY_ROWS.into());
    }
    Ok(if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text
    })
}

impl DiffPlan {
    pub fn new(original: String, modified: String, side_by_side: bool) -> Result<Self, String> {
        let original = normalize(original)?;
        let modified = normalize(modified)?;
        // split_inclusive yields no line for an empty file and no extra row at EOF.
        let old: Vec<_> = original.split_inclusive('\n').collect();
        let new: Vec<_> = modified.split_inclusive('\n').collect();
        let changes = line_changes(&old, &new);
        let added = changes.iter().map(|c| c.new.len()).sum();
        let removed = changes.iter().map(|c| c.old.len()).sum();
        let aligned = if side_by_side {
            new.len()
                + changes
                    .iter()
                    .map(|c| c.old.len().saturating_sub(c.new.len()))
                    .sum::<usize>()
        } else {
            new.len() + removed
        };
        if aligned > MAX_ROWS {
            return Err(TOO_MANY_ROWS.into());
        }

        let mut left = if side_by_side {
            DiffSide::with_rows(aligned, original.len() + aligned - old.len() + 1)
        } else {
            DiffSide::default()
        };
        let mut right = DiffSide::with_rows(
            aligned,
            if side_by_side {
                modified.len() + aligned - new.len() + 1
            } else {
                modified.len() + original.len() + 1
            },
        );
        let mut inline_budget = 2_000_000;
        let count = changes.len();
        let mut a = 0;
        let mut b = 0;
        // A final empty edit flushes the equal tail.
        for change in changes.into_iter().chain(std::iter::once(Change {
            old: old.len()..old.len(),
            new: new.len()..new.len(),
        })) {
            while a < change.old.start {
                if side_by_side {
                    left.separate(false);
                    left.push(a, Some(old[a]), DiffKind::Equal, vec![]);
                }
                right.separate(!side_by_side);
                right.push(b, Some(new[b]), DiffKind::Equal, vec![]);
                a += 1;
                b += 1;
            }
            if change.old.is_empty() && change.new.is_empty() {
                break;
            }
            let jump = right.rows.len() as u64;
            right.jumps.push(jump);
            if side_by_side {
                left.jumps.push(jump);
                right
                    .bands
                    .push((change.old.len() as u64, change.new.len() as u64));
            }
            let paired = change.old.len().min(change.new.len());
            let mut incoming = Vec::with_capacity(paired);
            for (offset, i) in change.old.clone().enumerate() {
                let spans = if offset < paired {
                    let (removed, added) = inline(old[i], new[b + offset], &mut inline_budget);
                    incoming.push(added);
                    removed
                } else {
                    vec![]
                };
                if side_by_side {
                    left.separate(false);
                    left.push(
                        i,
                        Some(old[i]),
                        if offset < paired {
                            DiffKind::Modified
                        } else {
                            DiffKind::Removed
                        },
                        spans,
                    );
                } else {
                    right.separate(true);
                    right.push(i, Some(old[i]), DiffKind::Removed, spans);
                }
            }
            let mut incoming = incoming.into_iter();
            for (offset, j) in change.new.clone().enumerate() {
                right.separate(!side_by_side);
                right.push(
                    j,
                    Some(new[j]),
                    if side_by_side && offset < paired {
                        DiffKind::Modified
                    } else {
                        DiffKind::Added
                    },
                    incoming.next().unwrap_or_default(),
                );
            }
            if side_by_side {
                while left.rows.len() != right.rows.len() {
                    let short = if left.rows.len() < right.rows.len() {
                        &mut left
                    } else {
                        &mut right
                    };
                    short.separate(false);
                    short.push(0, None, DiffKind::Gap, vec![]);
                }
            }
            a = change.old.end;
            b = change.new.end;
        }
        let sides = if side_by_side {
            left.left = true;
            // A gap at the very end can already follow a real LF, so checking
            // ends_with alone would miscount the last displayed row.
            let terminated = |s: &DiffSide| {
                s.content
                    .last()
                    .is_some_and(|r| !r.is_empty() && s.text.ends_with('\n'))
            };
            if terminated(&left) != terminated(&right) {
                if terminated(&left) {
                    right.text.push('\n');
                } else {
                    left.text.push('\n');
                }
            }
            vec![left, right]
        } else {
            vec![right]
        };
        Ok(Self {
            added,
            removed,
            count,
            sides,
        })
    }
}

#[derive(Debug)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

fn line_changes(old: &[&str], new: &[&str]) -> Vec<Change> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[start..], &new[start..]);
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[..old.len() - suffix], &new[..new.len() - suffix]);
    // Intern once: exploring different paths never repeatedly compares long lines.
    let mut ids = HashMap::new();
    let mut id = |line| {
        let next = ids.len() as u32;
        *ids.entry(line).or_insert(next)
    };
    let a: Vec<_> = old.iter().copied().map(&mut id).collect();
    let b: Vec<_> = new.iter().copied().map(&mut id).collect();
    drop(ids);
    let mut out = Vec::new();
    let mut budget = 4_000_000;
    changes(&a, &b, start, start, &mut budget, true, &mut out);
    out
}

// Trim both ends before spending a single unit of the edit budget. If a
// rewrite is too large for exact search, partition around ordered anchors.
fn changes(
    a: &[u32],
    b: &[u32],
    x: usize,
    y: usize,
    budget: &mut usize,
    anchor: bool,
    out: &mut Vec<Change>,
) {
    let prefix = a.iter().zip(b).take_while(|(l, r)| l == r).count();
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    let (a, b) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    let (x, y) = (x + prefix, y + prefix);
    if a.is_empty() && b.is_empty() {
        return;
    }
    if !a.is_empty() && !b.is_empty() {
        if let Some(script) = shortest(a, b, budget, if anchor { 768 } else { 96 }) {
            for c in script {
                out.push(Change {
                    old: x + c.old.start..x + c.old.end,
                    new: y + c.new.start..y + c.new.end,
                });
            }
            return;
        }
        if anchor {
            let matches = anchors(a, b);
            if !matches.is_empty() {
                let (mut i, mut j) = (0, 0);
                for (u, v) in matches
                    .into_iter()
                    .chain(std::iter::once((a.len(), b.len())))
                {
                    if u != i || v != j {
                        changes(&a[i..u], &b[j..v], x + i, y + j, budget, false, out);
                    }
                    i = u + 1;
                    j = v + 1;
                }
                return;
            }
        }
    }
    out.push(Change {
        old: x..x + a.len(),
        new: y..y + b.len(),
    });
}

// Myers' shortest edit path. A diagonal at distance d, column i has x-y=2i-d.
// Keep the compact triangular trace only up to the distance/work limits.
fn shortest(a: &[u32], b: &[u32], budget: &mut usize, limit: usize) -> Option<Vec<Change>> {
    if a.len().abs_diff(b.len()) > limit || *budget == 0 {
        return None;
    }
    let base = |d: usize| d * (d + 1) / 2;
    let predecessor = |trace: &[usize], d: usize, i: usize| {
        let prev = &trace[base(d - 1)..];
        let insert = i == 0 || (i < d && prev[i - 1] < prev[i]);
        let j = if insert { i } else { i - 1 };
        let x = prev[j];
        (x, x + d - 1 - 2 * j, insert)
    };
    let mut trace = vec![0];
    for d in 1..=limit.min(a.len() + b.len()) {
        if *budget < d + 1 {
            return None;
        }
        *budget -= d + 1;
        for i in 0..=d {
            let (mut x, mut y, insert) = predecessor(&trace, d, i);
            if insert {
                y += 1;
            } else {
                x += 1;
            }
            while x < a.len() && y < b.len() && a[x] == b[y] {
                if *budget == 0 {
                    return None;
                }
                *budget -= 1;
                x += 1;
                y += 1;
            }
            trace.push(x);
            if x == a.len() && y == b.len() {
                let mut script: Vec<Change> = vec![];
                for level in (1..=d).rev() {
                    let (px, py, insert) = predecessor(&trace, level, (x + level - y) / 2);
                    let end_x = px + usize::from(!insert);
                    let end_y = py + usize::from(insert);
                    if let Some(next) = script
                        .last_mut()
                        .filter(|c| c.old.start == end_x && c.new.start == end_y)
                    {
                        next.old.start = px;
                        next.new.start = py;
                    } else {
                        script.push(Change {
                            old: px..end_x,
                            new: py..end_y,
                        });
                    }
                    x = px;
                    y = py;
                }
                script.reverse();
                return Some(script);
            }
        }
    }
    None
}

// Pair occurrences in order, then retain a longest increasing subsequence
// of their positions. Each line participates once even in repetitive files.
fn anchors(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut heads = HashMap::new();
    let mut links = vec![usize::MAX; b.len()];
    for (i, &token) in b.iter().enumerate().rev() {
        if let Some(next) = heads.insert(token, i) {
            links[i] = next;
        }
    }
    let mut tails: Vec<(usize, usize)> = vec![];
    let mut nodes = vec![];
    for (i, token) in a.iter().enumerate() {
        let Some(head) = heads.get_mut(token) else {
            continue;
        };
        let j = *head;
        if j == usize::MAX {
            continue;
        }
        *head = links[j];
        let slot = tails.partition_point(|&(v, _)| v < j);
        let prior = slot.checked_sub(1).map(|k| tails[k].1);
        let node = nodes.len();
        nodes.push(((i, j), prior));
        if slot == tails.len() {
            tails.push((j, node));
        } else {
            tails[slot] = (j, node);
        }
    }
    let mut next = tails.last().map(|&(_, node)| node);
    let mut matches = Vec::with_capacity(tails.len());
    while let Some(i) = next {
        let (pair, prev) = nodes[i];
        matches.push(pair);
        next = prev;
    }
    matches.reverse();
    matches
}

type Spans = Vec<Range<usize>>;
fn inline(old: &str, new: &str, budget: &mut usize) -> (Spans, Spans) {
    let a = old.strip_suffix('\n').unwrap_or(old);
    let b = new.strip_suffix('\n').unwrap_or(new);
    let start = a
        .chars()
        .zip(b.chars())
        .take_while(|(l, r)| l == r)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(l, r)| l == r)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let (a, b) = (&a[start..a.len() - suffix], &b[start..b.len() - suffix]);
    let mut left = vec![];
    let mut right = vec![];
    if a.is_empty() || b.is_empty() || a.len() + b.len() > 4096 || *budget == 0 {
        if !a.is_empty() {
            left.push(start..start + a.len());
        }
        if !b.is_empty() {
            right.push(start..start + b.len());
        }
        return (left, right);
    }
    let tokens = |s: &str| s.chars().map(|c| c as u32).collect::<Vec<_>>();
    let mut edits = vec![];
    changes(&tokens(a), &tokens(b), 0, 0, budget, false, &mut edits);
    let bytes = |s: &str| {
        s.char_indices()
            .map(|(i, _)| start + i)
            .chain(std::iter::once(start + s.len()))
            .collect::<Vec<_>>()
    };
    let (ai, bi) = (bytes(a), bytes(b));
    for edit in edits {
        if !edit.old.is_empty() {
            left.push(ai[edit.old.start]..ai[edit.old.end]);
        }
        if !edit.new.is_empty() {
            right.push(bi[edit.new.start]..bi[edit.new.end]);
        }
    }
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use DiffKind::*;

    fn plan(a: &str, b: &str, split: bool) -> DiffPlan {
        DiffPlan::new(a.into(), b.into(), split).unwrap()
    }
    fn kinds(side: &DiffSide) -> Vec<DiffKind> {
        side.rows.iter().map(|row| row.kind).collect()
    }
    fn numbers(side: &DiffSide) -> Vec<Option<u64>> {
        side.rows.iter().map(|r| r.number).collect()
    }
    fn pieces<'a>(line: &'a str, row: &DiffRow) -> Vec<&'a str> {
        row.spans.iter().map(|r| &line[r.clone()]).collect()
    }

    #[test]
    fn split_pads_shorter_hunks_without_renumbering_real_lines() {
        fn worker<T: Send>() {}
        worker::<DiffSide>();
        let a = "old\nsame\nretired\nend\n";
        let b = "new\ninsert\nsame\nend\n";
        let p = plan(a, b, true);
        assert_eq!((p.added, p.removed, p.count), (2, 2, 2));
        let [left, right] = p.sides.as_slice() else {
            panic!()
        };
        assert_eq!(left.jumps, [0, 3]);
        assert_eq!(right.jumps, left.jumps);
        assert_eq!(left.text, "old\n\nsame\nretired\nend\n");
        assert_eq!(right.text, "new\ninsert\nsame\n\nend\n");
        assert_eq!(kinds(left), [Modified, Gap, Equal, Removed, Equal]);
        assert_eq!(kinds(right), [Modified, Added, Equal, Gap, Equal]);
        assert_eq!(numbers(left), [Some(1), None, Some(2), Some(3), Some(4)]);
        assert_eq!(numbers(right), [Some(1), Some(2), Some(3), None, Some(4)]);
        assert_eq!(left.copy(0..u64::MAX), a);
        assert_eq!(right.copy(0..u64::MAX), b);
        assert_eq!(left.copy(2..8), "d\nsam");
        assert_eq!(left.copy(4..5), "");
        assert_eq!(left.copy(3..4), "\n");
    }

    #[test]
    fn unified_orders_removals_first_and_uses_each_real_source_number() {
        let p = plan("a\nb\nc\nd\n", "A\nX\nb\nd\n", false);
        assert_eq!((p.added, p.removed, p.count), (2, 2, 2));
        let [side] = p.sides.as_slice() else { panic!() };
        assert_eq!(side.jumps, [0, 4]);
        assert_eq!(side.text, "a\nA\nX\nb\nc\nd\n");
        assert_eq!(kinds(side), [Removed, Added, Added, Equal, Removed, Equal]);
        assert_eq!(
            numbers(side),
            [Some(1), Some(1), Some(2), Some(3), Some(3), Some(4)]
        );
        assert_eq!(side.copy(0..u64::MAX), side.text);
        let p = plan("old", "new", false);
        assert_eq!(p.sides[0].copy(0..u64::MAX), "old\nnew");
    }

    #[test]
    fn missing_newline_and_blank_lines_are_real_changes() {
        assert_eq!(plan("a\r\nb\r\n", "a\nb\n", true).count, 0);
        let p = plan("last", "last\n", true);
        assert_eq!((p.added, p.removed, p.count), (1, 1, 1));
        assert_eq!(kinds(&p.sides[0]), [Modified]);
        assert_eq!(p.sides[0].text, p.sides[1].text);
        assert_eq!(p.sides[0].copy(0..5), "last");
        assert_eq!(p.sides[1].copy(0..5), "last\n");
        for a in [
            "",
            "x",
            "x\n",
            "x\n\n",
            "\n",
            "\n\n",
            " \r\n",
            "x\r\n积木\n",
            "a\nb",
            "a\nb\nc\n",
        ] {
            for b in ["", "\n", "\n\n", "x", "x\n", "\tx  ", "a\nb", "a\nb\nc\n"] {
                let p = plan(a, b, true);
                assert_eq!(p.sides[0].rows.len(), p.sides[1].rows.len());
                let height = |s: &DiffSide| s.text.matches('\n').count();
                assert_eq!(height(&p.sides[0]), height(&p.sides[1]), "{a:?} vs {b:?}");
                for (side, source) in p.sides.iter().zip([a, b]) {
                    assert_eq!(side.copy(0..u64::MAX), source.replace("\r\n", "\n"));
                    assert_eq!(
                        side.rows.iter().filter(|r| r.number.is_some()).count(),
                        source.split_inclusive('\n').count()
                    );
                }
            }
        }
    }

    #[test]
    fn inline_uses_utf8_ranges_and_distinguishes_separate_changes() {
        let a = "let 世界 = 红 + 蓝;";
        let b = "let 世界 = 🟢 + 黑;";
        for split in [true, false] {
            let p = plan(a, b, split);
            let removed = &p.sides[0].rows[0];
            let added = if split {
                &p.sides[1].rows[0]
            } else {
                &p.sides[0].rows[1]
            };
            assert_eq!(pieces(a, removed), ["红", "蓝"]);
            assert_eq!(pieces(b, added), ["🟢", "黑"]);
        }
        let p = plan("a\tb ", "a b  ", true);
        assert_eq!(pieces("a\tb ", &p.sides[0].rows[0]), ["\t"]);
        assert_eq!(pieces("a b  ", &p.sides[1].rows[0]), [" ", " "]);
    }

    #[test]
    fn small_scripts_are_minimal_and_reconstruct_both_inputs() {
        // Compare all short binary sequences with an independent LCS table.
        let words: Vec<Vec<u32>> = (1u32..128)
            .map(|mask| (0..mask.ilog2()).map(|i| (mask >> i) & 1).collect())
            .collect();
        for a in &words {
            for b in &words {
                let mut lengths = [[0usize; 7]; 7];
                for (i, l) in a.iter().enumerate() {
                    for (j, r) in b.iter().enumerate() {
                        lengths[i + 1][j + 1] = if l == r {
                            lengths[i][j] + 1
                        } else {
                            lengths[i + 1][j].max(lengths[i][j + 1])
                        };
                    }
                }
                let mut out = vec![];
                let mut budget = 4096;
                changes(a, b, 0, 0, &mut budget, true, &mut out);
                let (mut x, mut y, mut same) = (0, 0, 0);
                for (i, c) in out.iter().enumerate() {
                    if i > 0 {
                        assert!(c.old.start > x);
                    }
                    assert_eq!(a[x..c.old.start], b[y..c.new.start]);
                    same += c.old.start - x;
                    x = c.old.end;
                    y = c.new.end;
                }
                assert_eq!(a[x..], b[y..]);
                assert_eq!(same + a.len() - x, lengths[a.len()][b.len()]);
            }
        }
    }

    #[test]
    fn bounded_fallback_retains_ordered_anchors_and_rejects_oversized_results() {
        let a = "old\nsame\n".repeat(2100);
        let b = "new\nsame\n".repeat(2100);
        let p = plan(&a, &b, true);
        assert_eq!((p.count, p.added, p.removed), (2100, 2100, 2100));
        assert_eq!(p.sides[0].copy(0..u64::MAX), a);
        assert_eq!(p.sides[1].copy(0..u64::MAX), b);
        assert!(DiffPlan::new("x".repeat(MAX_BYTES + 1), String::new(), true).is_err());
        assert!(DiffPlan::new(String::new(), "\n".repeat(MAX_ROWS + 1), true).is_err());
        assert!(DiffPlan::new(
            "a\n".repeat(MAX_ROWS / 2 + 1),
            "b\n".repeat(MAX_ROWS / 2),
            false
        )
        .is_err());
    }
}
