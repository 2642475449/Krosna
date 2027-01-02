//! Implicit AVL sequence. A subtree's prefix totals are sufficient to split it
//! on any character boundary without touching either backing file.
use super::CHUNK;
use std::ops::{Add, Range, Sub};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Metrics {
    pub bytes: u64,
    pub lines: u64,
    pub units: u64,
    pub chars: u64,
}

impl Metrics {
    pub fn of(text: &str) -> Self {
        let bytes = text.len() as u64;
        Self {
            bytes,
            lines: memchr::memchr_iter(b'\n', text.as_bytes()).count() as u64,
            chars: text.chars().count() as u64,
            units: if text.is_ascii() {
                bytes
            } else {
                text.encode_utf16().count() as u64
            },
        }
    }
}
impl Add for Metrics {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes + rhs.bytes,
            lines: self.lines + rhs.lines,
            units: self.units + rhs.units,
            chars: self.chars + rhs.chars,
        }
    }
}
impl Sub for Metrics {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes - rhs.bytes,
            lines: self.lines - rhs.lines,
            units: self.units - rhs.units,
            chars: self.chars - rhs.chars,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub added: bool,
    pub start: u64,
    pub size: Metrics,
}

#[derive(Clone, Default)]
pub(super) struct Tree(Option<Arc<Node>>);

#[derive(Clone)]
struct Node {
    piece: Piece,
    left: Tree,
    right: Tree,
    total: Metrics,
    height: usize,
    count: usize,
}

impl Node {
    fn update(&mut self) {
        self.total = self.left.total() + self.piece.size + self.right.total();
        self.height = 1 + self.left.height().max(self.right.height());
        self.count = 1 + self.left.count() + self.right.count();
    }
    fn rotate_left(mut self) -> Self {
        let mut r = Arc::unwrap_or_clone(self.right.0.take().unwrap());
        self.right = r.left;
        self.update();
        r.left = Tree(Some(Arc::new(self)));
        r.update();
        r
    }
    fn rotate_right(mut self) -> Self {
        let mut l = Arc::unwrap_or_clone(self.left.0.take().unwrap());
        self.left = l.right;
        self.update();
        l.right = Tree(Some(Arc::new(self)));
        l.update();
        l
    }
    fn balance(mut self) -> Tree {
        self.update();
        if self.left.height() > self.right.height() + 1 {
            let l = Arc::unwrap_or_clone(self.left.0.take().unwrap());
            self.left = Tree(Some(Arc::new(if l.right.height() > l.left.height() {
                l.rotate_left()
            } else {
                l
            })));
            self = self.rotate_right();
        } else if self.right.height() > self.left.height() + 1 {
            let r = Arc::unwrap_or_clone(self.right.0.take().unwrap());
            self.right = Tree(Some(Arc::new(if r.left.height() > r.right.height() {
                r.rotate_right()
            } else {
                r
            })));
            self = self.rotate_left();
        }
        Tree(Some(Arc::new(self)))
    }
}

impl Tree {
    pub fn total(&self) -> Metrics {
        self.0.as_ref().map_or(Metrics::default(), |n| n.total)
    }
    fn height(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    fn count(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.count)
    }
    pub fn index_bytes(&self) -> usize {
        self.count() * std::mem::size_of::<Node>()
    }
    /// Locate the piece containing a byte, UTF-16 unit or newline, zero-based.
    pub fn locate(&self, index: u64, key: fn(Metrics) -> u64) -> Option<(Metrics, Piece)> {
        let mut node = self.0.as_ref();
        let mut before = Metrics::default();
        while let Some(n) = node {
            let start = before + n.left.total();
            if index < key(start) {
                node = n.left.0.as_ref();
            } else if index < key(start + n.piece.size) {
                return Some((start, n.piece));
            } else {
                before = start + n.piece.size;
                node = n.right.0.as_ref();
            }
        }
        None
    }
    pub fn build(pieces: &[Piece]) -> Self {
        if pieces.is_empty() {
            return Self::default();
        }
        let mid = pieces.len() / 2;
        Self::join(
            Self::build(&pieces[..mid]),
            pieces[mid],
            Self::build(&pieces[mid + 1..]),
        )
    }
    // Descend the taller spine before joining. Split may leave trees whose
    // heights differ by much more than a single AVL rotation can repair.
    fn join(left: Self, piece: Piece, right: Self) -> Self {
        if left.height() > right.height() + 1 {
            let mut n = Arc::unwrap_or_clone(left.0.unwrap());
            n.right = Self::join(n.right, piece, right);
            n.balance()
        } else if right.height() > left.height() + 1 {
            let mut n = Arc::unwrap_or_clone(right.0.unwrap());
            n.left = Self::join(left, piece, n.left);
            n.balance()
        } else {
            let mut n = Node {
                piece,
                left,
                right,
                total: Metrics::default(),
                height: 1,
                count: 1,
            };
            n.update();
            Self(Some(Arc::new(n)))
        }
    }
    fn pop_last(self) -> (Self, Piece) {
        let mut n = Arc::unwrap_or_clone(self.0.unwrap());
        if n.right.0.is_none() {
            return (n.left, n.piece);
        }
        let (tree, p) = n.right.pop_last();
        n.right = tree;
        (n.balance(), p)
    }
    fn concat(self, right: Self) -> Self {
        if right.0.is_none() {
            return self;
        }
        if self.0.is_none() {
            return right;
        }
        let (left, mut last) = self.pop_last();
        let (_, first) = right.locate(0, |m| m.bytes).unwrap();
        // Consecutive insertions share one piece without collapsing undo steps.
        if last.added == first.added
            && last.start + last.size.bytes == first.start
            && last.size.bytes + first.size.bytes <= CHUNK as u64
        {
            last.size = last.size + first.size;
            let (_, rest) = right.split(first.size);
            Self::join(left, last, rest)
        } else {
            Self::join(left, last, right)
        }
    }
    fn split(self, at: Metrics) -> (Self, Self) {
        if at.bytes == 0 {
            return (Self::default(), self);
        }
        if at.bytes == self.total().bytes {
            return (self, Self::default());
        }
        let n = Arc::unwrap_or_clone(self.0.unwrap());
        let start = n.left.total();
        let end = start + n.piece.size;
        if at.bytes <= start.bytes {
            let (a, b) = n.left.split(at);
            (a, Self::join(b, n.piece, n.right))
        } else if at.bytes >= end.bytes {
            let (a, b) = n.right.split(at - end);
            (Self::join(n.left, n.piece, a), b)
        } else {
            let size = at - start;
            let l = Piece { size, ..n.piece };
            let r = Piece {
                start: n.piece.start + size.bytes,
                size: end - at,
                ..n.piece
            };
            (
                Self::join(n.left, l, Self::default()),
                Self::join(Self::default(), r, n.right),
            )
        }
    }
    pub fn splice(&mut self, range: Range<Metrics>, replacement: Self) -> Self {
        let (prefix, right) = std::mem::take(self).split(range.end);
        let (left, removed) = prefix.split(range.start);
        *self = left.concat(replacement).concat(right);
        removed
    }
    #[cfg(test)]
    pub fn validate(&self) {
        if let Some(n) = &self.0 {
            assert!(n.left.height().abs_diff(n.right.height()) <= 1);
            assert_eq!(n.height, 1 + n.left.height().max(n.right.height()));
            assert_eq!(n.total, n.left.total() + n.piece.size + n.right.total());
            assert!(n.piece.size.bytes > 0 && n.piece.size.bytes <= CHUNK as u64);
            n.left.validate();
            n.right.validate();
        }
    }
}
