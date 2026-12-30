//! Read-only source text and navigation metadata. Comparison runs on full
//! LF-terminated lines, so whitespace and a missing final newline are changes.
use std::{collections::HashMap, ops::Range};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 300_000;
const TOO_MANY_ROWS: &str = "Diff exceeds 300,000 rows per pane";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum DiffKind {
    Equal,
    Added,
    Removed,
    Modified,
}

#[derive(Debug)]
pub struct DiffRow {
    pub number: u64,
    pub kind: DiffKind,
    /// UTF-8 byte offsets relative to the displayed line, excluding its LF.
    pub spans: Vec<Range<usize>>,
}

#[derive(Default, Debug)]
pub struct DiffSide {
    /// None for history, Some(true) for index changes, Some(false) for worktree changes.
    pub actions: Option<bool>,
    pub fold_unchanged: bool,
    pub text: String,
    pub rows: Vec<DiffRow>,
    pub jumps: Vec<u64>,
    pub(super) left: bool,
    pub(super) bands: std::sync::Arc<[Band]>,
    pub(super) peer_lines: u64,
    pub(super) peer_rows: usize,
}

#[derive(Debug)]
pub(super) struct Band {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

#[derive(Debug)]
pub struct DiffPlan {
    /// Old start, old length, new start, new length in zero-based source lines.
    pub ranges: Vec<[usize; 4]>,
    pub added: usize,
    pub removed: usize,
    pub count: usize,
    pub sides: Vec<DiffSide>,
}

pub const DIFF_FOLD_CONTEXT: usize = 4;

fn gap_fold(start: usize, end: usize, bof: bool, eof: bool, context: usize) -> Option<(u64, u64)> {
    if end <= start {
        return None;
    }
    let keep_head = if bof { 1 } else { context };
    let keep_tail = if eof { 0 } else { context };
    // Keep line `first` visible (carrying the `… N` marker) and hide `first+1..=last`.
    let first = start + keep_head.saturating_sub(1);
    let last = end.checked_sub(keep_tail + 1)?;
    (last > first + 1).then_some((first as u64, last as u64))
}

impl DiffSide {
    /// Returns `(gap_index, first_visible_row, last_hidden_row)` for collapsible equal runs.
    /// In side-by-side mode both panes share the same `bands`, keeping fold counts identical.
    pub(super) fn unchanged_gaps(&self, context: usize, peer: bool) -> Vec<(usize, u64, u64)> {
        if self.jumps.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if !self.bands.is_empty() {
            let use_old = self.left != peer;
            let total = if peer { self.peer_rows } else { self.rows.len() };
            let mut cursor = 0usize;
            for (i, band) in self.bands.iter().enumerate() {
                let range = if use_old { &band.old } else { &band.new };
                if let Some((first, last)) = gap_fold(cursor, range.start, i == 0, false, context) {
                    out.push((i, first, last));
                }
                cursor = range.end;
            }
            if let Some((first, last)) =
                gap_fold(cursor, total, false, true, context)
            {
                out.push((self.bands.len(), first, last));
            }
            return out;
        }
        if peer {
            return out;
        }
        let mut i = 0usize;
        let mut gap = 0usize;
        while i < self.rows.len() {
            if self.rows[i].kind != DiffKind::Equal {
                i += 1;
                continue;
            }
            let start = i;
            while i < self.rows.len() && self.rows[i].kind == DiffKind::Equal {
                i += 1;
            }
            if let Some((first, last)) =
                gap_fold(start, i, start == 0, i == self.rows.len(), context)
            {
                out.push((gap, first, last));
            }
            gap += 1;
        }
        out
    }

    fn with_rows(rows: usize, bytes: usize) -> Self {
        Self {
            text: String::with_capacity(bytes),
            rows: Vec::with_capacity(rows),
            ..Default::default()
        }
    }

    fn push(&mut self, index: usize, line: &str, kind: DiffKind, spans: Vec<Range<usize>>) {
        // Unified replacements may join two final lines with no terminator.
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        self.text.push_str(line);
        self.rows.push(DiffRow {
            number: index as u64 + 1,
            kind,
            spans,
        });
    }

    // Map the reading position across a hunk. Borrow half a line from each
    // unchanged flank so a zero-length insertion never divides by zero.
    pub(super) fn map_row(&self, row: f64, from_peer: bool) -> f64 {
        let old_to_new = self.left != from_peer;
        let n = self.bands.partition_point(|b| {
            (if old_to_new { b.old.start } else { b.new.start }) as f64 - 0.5 <= row
        });
        let Some(band) = n.checked_sub(1).and_then(|i| self.bands.get(i)) else {
            return row;
        };
        let (from, to) = if old_to_new {
            (&band.old, &band.new)
        } else {
            (&band.new, &band.old)
        };
        if row >= from.end as f64 + 0.5 {
            return row + to.end as f64 - from.end as f64;
        }
        let fraction = (row - from.start as f64 + 0.5) / (from.len() as f64 + 1.);
        to.start as f64 - 0.5 + fraction * (to.len() as f64 + 1.)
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
        Self::compare(original, modified, side_by_side, false)
    }

    pub fn compare(
        original: String,
        modified: String,
        side_by_side: bool,
        ignore_trim: bool,
    ) -> Result<Self, String> {
        let original = normalize(original)?;
        let modified = normalize(modified)?;
        // split_inclusive yields no line for an empty file and no extra row at EOF.
        let old: Vec<_> = original.split_inclusive('\n').collect();
        let new: Vec<_> = modified.split_inclusive('\n').collect();
        // Compare normalized keys only. Keep the original lines for rendering and Git actions.
        let changes = if ignore_trim {
            fn keys<'a>(lines: &[&'a str]) -> Vec<&'a str> {
                lines.iter().map(|line| line.trim()).collect()
            }
            line_changes(&keys(&old), &keys(&new))
        } else {
            line_changes(&old, &new)
        };
        let added = changes.iter().map(|c| c.new.len()).sum();
        let removed = changes.iter().map(|c| c.old.len()).sum();
        let right_rows = if side_by_side {
            new.len()
        } else {
            new.len() + removed
        };
        if right_rows > MAX_ROWS {
            return Err(TOO_MANY_ROWS.into());
        }
        let mut left = if side_by_side {
            DiffSide::with_rows(old.len(), original.len())
        } else {
            DiffSide::default()
        };
        let mut right = DiffSide::with_rows(
            right_rows,
            if side_by_side {
                modified.len()
            } else {
                modified.len() + original.len() + 1
            },
        );
        let mut bands = Vec::new();
        let mut inline_budget = 2_000_000;
        let count = changes.len();
        let ranges = changes
            .iter()
            .map(|c| [c.old.start, c.old.len(), c.new.start, c.new.len()])
            .collect();
        let mut a = 0;
        let mut b = 0;
        // A final empty edit flushes the equal tail.
        for change in changes.into_iter().chain(std::iter::once(Change {
            old: old.len()..old.len(),
            new: new.len()..new.len(),
        })) {
            while a < change.old.start {
                if side_by_side {
                    left.push(a, old[a], DiffKind::Equal, vec![]);
                }
                right.push(b, new[b], DiffKind::Equal, vec![]);
                a += 1;
                b += 1;
            }
            if change.old.is_empty() && change.new.is_empty() {
                break;
            }
            let jump = right.rows.len() as u64;
            right.jumps.push(jump);
            if side_by_side {
                left.jumps.push(left.rows.len() as u64);
                bands.push(Band {
                    old: change.old.clone(),
                    new: change.new.clone(),
                });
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
                    left.push(
                        i,
                        old[i],
                        if offset < paired {
                            DiffKind::Modified
                        } else {
                            DiffKind::Removed
                        },
                        spans,
                    );
                } else {
                    right.push(i, old[i], DiffKind::Removed, spans);
                }
            }
            let mut incoming = incoming.into_iter();
            for (offset, j) in change.new.clone().enumerate() {
                right.push(
                    j,
                    new[j],
                    if side_by_side && offset < paired {
                        DiffKind::Modified
                    } else {
                        DiffKind::Added
                    },
                    incoming.next().unwrap_or_default(),
                );
            }
            a = change.old.end;
            b = change.new.end;
        }
        let sides = if side_by_side {
            left.left = true;
            left.bands = bands.into();
            right.bands = left.bands.clone();
            left.peer_rows = right.rows.len();
            right.peer_rows = left.rows.len();
            left.peer_lines = right.rows.len() as u64
                + u64::from(right.text.is_empty() || right.text.ends_with('\n'));
            right.peer_lines = left.rows.len() as u64
                + u64::from(left.text.is_empty() || left.text.ends_with('\n'));
            vec![left, right]
        } else {
            vec![right]
        };
        Ok(Self {
            ranges,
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
    fn numbers(side: &DiffSide) -> Vec<u64> {
        side.rows.iter().map(|r| r.number).collect()
    }
    fn pieces<'a>(line: &'a str, row: &DiffRow) -> Vec<&'a str> {
        row.spans.iter().map(|r| &line[r.clone()]).collect()
    }

    #[test]
    fn action_ranges_are_source_based_for_both_layouts() {
        for split in [true, false] {
            let p = plan(
                "head\r\nold\nshared\nremove\ntail\n",
                "head\nnew\nsecond\nshared\ntail\nadded\n",
                split,
            );
            assert_eq!(p.ranges, [[1, 1, 1, 2], [3, 1, 4, 0], [5, 0, 5, 1]]);
            assert_eq!(p.ranges.len(), p.count);
            for side in p.sides {
                assert_eq!(side.actions, None);
                assert_eq!(side.jumps.len(), p.count);
            }
            assert_eq!(plan("a", "a\n", split).ranges, [[0, 1, 0, 1]]);
        }
    }

    #[test]
    fn split_keeps_original_lines_and_separate_hunk_positions() {
        fn worker<T: Send>() {}
        worker::<DiffSide>();
        let a = "old\nsame\nretired\nend\n";
        let b = "new\ninsert\nsame\nend\n";
        let p = plan(a, b, true);
        assert_eq!((p.added, p.removed, p.count), (2, 2, 2));
        let [left, right] = p.sides.as_slice() else {
            panic!()
        };
        assert_eq!(left.jumps, [0, 2]);
        assert_eq!(right.jumps, [0, 3]);
        assert_eq!(left.text, a);
        assert_eq!(right.text, b);
        assert_eq!(kinds(left), [Modified, Equal, Removed, Equal]);
        assert_eq!(kinds(right), [Modified, Added, Equal, Equal]);
        assert_eq!(numbers(left), numbers(right));
        assert_eq!(&left.text[2..8], "d\nsame");
        assert_eq!(&left.text[4..5], "s");
    }

    #[test]
    fn compact_split_preserves_real_blanks_and_maps_both_directions() {
        let p = plan(
            "staged\n)\n\nbody\nold\n",
            "staged\ncached\nreverse\n)\n\nbody\nnew\n",
            true,
        );
        let [left, right] = p.sides.as_slice() else {
            panic!()
        };
        assert_eq!(left.text, "staged\n)\n\nbody\nold\n");
        assert_eq!(left.jumps, [1, 4]);
        assert_eq!(right.jumps, [1, 6]);
        for i in 0..80 {
            let row = i as f64 / 10.;
            assert!((right.map_row(left.map_row(row, false), false) - row).abs() < 1e-8);
        }
        assert_eq!(left.map_row(4., false), 6.);
    }

    #[test]
    fn trim_mode_keeps_original_text_and_source_ranges() {
        let plan = DiffPlan::compare(
            "  foo\nbefore\n".into(),
            "foo  \nafter\n".into(),
            true,
            true,
        )
        .unwrap();
        assert_eq!(plan.ranges, vec![[1, 1, 1, 1]]);
        assert!(plan.sides[0].text.starts_with("  foo"));
        assert!(plan.sides[1].text.starts_with("foo  "));
    }

    #[test]
    fn unified_orders_removals_first_and_uses_each_real_source_number() {
        let p = plan("a\nb\nc\nd\n", "A\nX\nb\nd\n", false);
        assert_eq!((p.added, p.removed, p.count), (2, 2, 2));
        let [side] = p.sides.as_slice() else { panic!() };
        assert_eq!(side.jumps, [0, 4]);
        assert_eq!(side.text, "a\nA\nX\nb\nc\nd\n");
        assert_eq!(kinds(side), [Removed, Added, Added, Equal, Removed, Equal]);
        assert_eq!(numbers(side), [1, 1, 2, 3, 3, 4]);
        let p = plan("old", "new", false);
        assert_eq!(p.sides[0].text, "old\nnew");
    }

    #[test]
    fn missing_newline_and_blank_lines_are_real_changes() {
        assert_eq!(plan("a\r\nb\r\n", "a\nb\n", true).count, 0);
        let p = plan("last", "last\n", true);
        assert_eq!((p.added, p.removed, p.count), (1, 1, 1));
        assert_eq!(kinds(&p.sides[0]), [Modified]);
        assert_ne!(p.sides[0].text, p.sides[1].text);
        assert_eq!(p.sides[0].text, "last");
        assert_eq!(p.sides[1].text, "last\n");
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
                for (side, source) in p.sides.iter().zip([a, b]) {
                    assert_eq!(side.text, source.replace("\r\n", "\n"));
                    assert_eq!(side.rows.len(), source.split_inclusive('\n').count());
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
        assert_eq!(p.sides[0].text, a);
        assert_eq!(p.sides[1].text, b);
        assert!(DiffPlan::new("x".repeat(MAX_BYTES + 1), String::new(), true).is_err());
        assert!(DiffPlan::new(String::new(), "\n".repeat(MAX_ROWS + 1), true).is_err());
        assert!(DiffPlan::new(
            "a\n".repeat(MAX_ROWS / 2 + 1),
            "b\n".repeat(MAX_ROWS / 2),
            false
        )
        .is_err());
    }

    #[test]
    fn unchanged_gaps_match_across_sides_and_keep_context() {
        let mut lines: Vec<String> = (0..30).map(|i| format!("line {i}\n")).collect();
        lines[0] = "HEAD_EDIT\n".into();
        lines[18] = "MID_EDIT\n".into();
        let before: String = (0..30).map(|i| format!("line {i}\n")).collect();
        let after: String = lines.concat();
        let split_plan = plan(&before, &after, true);
        let [left, right] = split_plan.sides.as_slice() else {
            panic!()
        };
        let lg = left.unchanged_gaps(DIFF_FOLD_CONTEXT, false);
        let rg = right.unchanged_gaps(DIFF_FOLD_CONTEXT, false);
        assert_eq!(lg, rg);
        assert_eq!(lg, vec![(1, 4, 13), (2, 22, 29)]);
        assert_eq!(left.unchanged_gaps(DIFF_FOLD_CONTEXT, true), rg);
        assert_eq!(right.unchanged_gaps(DIFF_FOLD_CONTEXT, true), lg);

        let uni = plan(&before, &after, false);
        let [u] = uni.sides.as_slice() else { panic!() };
        assert!(!u.unchanged_gaps(DIFF_FOLD_CONTEXT, false).is_empty());
        assert!(plan(&before, &before, true).sides[0]
            .unchanged_gaps(DIFF_FOLD_CONTEXT, false)
            .is_empty());
    }
}
