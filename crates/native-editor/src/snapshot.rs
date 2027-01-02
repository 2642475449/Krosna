//! Immutable roots and independent backing readers. No editor file cursor or
//! undo entry crosses the syntax worker boundary.
use super::{Change, Document, Metrics, Tree};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tree_sitter::{InputEdit, Point};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) struct Version(pub u64, pub u64);

struct Transaction {
    before: Tree,
    edits: Vec<(Metrics, Metrics, Tree)>,
}
pub(super) struct History {
    pub version: Version,
    recent: VecDeque<Arc<Transaction>>,
    pub generation: Arc<AtomicU64>,
}
impl Default for History {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            version: Version(NEXT.fetch_add(1, Ordering::Relaxed), 0),
            recent: Default::default(),
            generation: Default::default(),
        }
    }
}
impl History {
    pub fn record(&mut self, tree: &Tree, change: &Change) {
        self.version.1 += 1;
        self.generation.store(self.version.1, Ordering::Release);
        if tree.total().bytes > 20 * 1024 * 1024 || change.patches.len() > 64 {
            self.recent.clear();
            return;
        }
        if self.recent.len() == 32 {
            self.recent.pop_front();
        }
        self.recent.push_back(Arc::new(Transaction {
            before: tree.clone(),
            edits: change
                .patches
                .iter()
                .rev()
                .map(|p| (p.at, p.active, p.inactive.clone()))
                .collect(),
        }));
    }
}
#[derive(Clone)]
pub(crate) struct DocumentSnapshot {
    pub version: Version,
    pub generation: Arc<AtomicU64>,
    tree: Tree,
    readers: [Arc<Mutex<File>>; 2],
    recent: VecDeque<Arc<Transaction>>,
}
impl Document {
    pub(crate) fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            version: self.syntax.version,
            generation: self.syntax.generation.clone(),
            tree: self.tree.clone(),
            readers: [self.original.reader(), self.additions.reader()],
            recent: self.syntax.recent.clone(),
        }
    }
}
impl DocumentSnapshot {
    pub fn len(&self) -> usize {
        self.tree.total().bytes as usize
    }
    pub fn lines(&self) -> u64 {
        self.tree.total().lines + 1
    }
    pub fn stale(&self) -> bool {
        self.generation.load(Ordering::Acquire) != self.version.1
    }
    fn bytes(&self, added: bool, start: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut data = vec![0; len];
        let mut file = self.readers[added as usize]
            .lock()
            .map_err(|_| io::Error::other("snapshot reader"))?;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut data)?;
        Ok(data)
    }
    pub fn read(&self, mut at: usize, limit: usize) -> io::Result<Vec<u8>> {
        let end = at.saturating_add(limit).min(self.len());
        let mut out = Vec::with_capacity(end.saturating_sub(at));
        while at < end {
            let (base, p) = self
                .tree
                .locate(at as u64, |m| m.bytes)
                .ok_or_else(|| io::Error::other("missing piece"))?;
            let offset = at as u64 - base.bytes;
            let size = (end - at).min((p.size.bytes - offset) as usize);
            out.extend(self.bytes(p.added, p.start + offset, size)?);
            at += size;
        }
        Ok(out)
    }
    fn start(&self, t: &Tree, row: u64) -> io::Result<usize> {
        if row == 0 {
            return Ok(0);
        }
        let Some((base, p)) = t.locate(row - 1, |m| m.lines) else {
            return Ok(t.total().bytes as usize);
        };
        let bytes = self.bytes(p.added, p.start, p.size.bytes as usize)?;
        let col = memchr::memchr_iter(b'\n', &bytes)
            .nth((row - base.lines - 1) as usize)
            .ok_or_else(|| io::Error::other("line index"))?;
        Ok(base.bytes as usize + col + 1)
    }
    pub fn edits(&self, old: Version) -> Option<Vec<InputEdit>> {
        if old.0 != self.version.0 {
            return None;
        }
        let count = self.version.1.checked_sub(old.1)? as usize;
        let mut out = vec![];
        for txn in self
            .recent
            .iter()
            .skip(self.recent.len().checked_sub(count)?)
        {
            for (at, removed, insert) in &txn.edits {
                let end = *at + *removed;
                let start_byte = at.bytes as usize;
                let old_end_byte = end.bytes as usize;
                let start_position = Point::new(
                    at.lines as usize,
                    start_byte - self.start(&txn.before, at.lines).ok()?,
                );
                let old_end_position = Point::new(
                    end.lines as usize,
                    old_end_byte - self.start(&txn.before, end.lines).ok()?,
                );
                let size = insert.total();
                let col = if size.lines == 0 {
                    start_position.column + size.bytes as usize
                } else {
                    size.bytes as usize - self.start(insert, size.lines).ok()?
                };
                out.push(InputEdit {
                    start_byte,
                    old_end_byte,
                    new_end_byte: start_byte + size.bytes as usize,
                    start_position,
                    old_end_position,
                    new_end_position: Point::new((at.lines + size.lines) as usize, col),
                });
            }
        }
        Some(out)
    }
}
