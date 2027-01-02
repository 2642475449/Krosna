//! Disk-backed UTF-8 document. Offsets are bytes, lines and UTF-16 columns
//! are zero based. An optional UTF-8 BOM is kept outside the editable text.
mod backing;
mod piece_tree;
mod recovery;
#[cfg(windows)]
mod snapshot;
use backing::Backing;
use piece_tree::{Metrics, Piece, Tree};
use recovery::Journal;
pub use recovery::RecoveryStatus;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    ops::Range,
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::NamedTempFile;

const CHUNK: usize = 16 * 1024;
const STREAM: usize = 1024 * 1024;
const BOM: &[u8] = b"\xef\xbb\xbf";

const MAX_PATCHES: usize = 256;

struct Patch {
    at: Metrics,
    active: Metrics,
    inactive: Tree,
}
struct Change {
    patches: Vec<Patch>,
    revision: u64,
}
impl Change {
    // Every range uses the same document coordinates. Splicing from right to
    // left leaves the remaining ranges valid. Then map them to their new
    // positions for the inverse operation. This is infallible after staging.
    fn swap(&mut self, tree: &mut Tree, revision: &mut u64) -> u64 {
        for patch in self.patches.iter_mut().rev() {
            let next = patch.inactive.total();
            patch.inactive = tree.splice(
                patch.at..patch.at + patch.active,
                std::mem::take(&mut patch.inactive),
            );
            patch.active = next;
        }
        let mut removed = Metrics::default();
        let mut inserted = Metrics::default();
        for patch in &mut self.patches {
            patch.at = patch.at - removed + inserted;
            removed = removed + patch.inactive.total();
            inserted = inserted + patch.active;
        }
        std::mem::swap(&mut self.revision, revision);
        let first = &self.patches[0];
        first.at.bytes + first.active.bytes
    }
}
#[derive(PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}
fn stamp(path: &Path) -> io::Result<Stamp> {
    let m = fs::metadata(path)?;
    if !m.is_file() {
        return Err(invalid("Expected a regular file"));
    }
    Ok(Stamp {
        len: m.len(),
        modified: m.modified().ok(),
    })
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "File is read-only")
}
fn add_pieces(pieces: &mut Vec<Piece>, mut text: &str, mut start: u64, added: bool) {
    while !text.is_empty() {
        let mut take = text.len().min(CHUNK);
        while !text.is_char_boundary(take) {
            take -= 1;
        }
        let (part, rest) = text.split_at(take);
        pieces.push(Piece {
            added,
            start,
            size: Metrics::of(part),
        });
        start += take as u64;
        text = rest;
    }
}
pub struct Document {
    #[cfg(windows)]
    syntax: snapshot::History,
    journal: Option<Journal>,
    path: PathBuf,
    original: Backing,
    additions: Backing,
    tree: Tree,
    // Physical backing ranges are immutable across undo and edits. Adjacent
    // rows share one bounded lookup table even in a file of empty lines.
    line_cache: Option<(Piece, Vec<u16>)>,
    undo: Vec<Change>,
    redo: Vec<Change>,
    revision: u64,
    next_revision: u64,
    saved_revision: u64,
    stamp: Stamp,
    digest: blake3::Hash,
    bom: bool,
    pub read_only: bool,
    /// Preferred line ending for newly inserted lines. Existing text is
    /// preserved verbatim, including mixed line endings.
    pub crlf: bool,
}
impl Document {
    // Git blobs and the index are immutable inputs. The path is only a syntax hint.
    #[cfg(windows)]
    fn comparison(path: PathBuf, text: &str) -> io::Result<Self> {
        let mut original = Backing::new()?;
        original.append(text.as_bytes())?;
        let mut pieces = Vec::new();
        add_pieces(&mut pieces, text, 0, false);
        Ok(Self {
            #[cfg(windows)]
            syntax: Default::default(),
            journal: None,
            path,
            original,
            additions: Backing::new()?,
            tree: Tree::build(&pieces),
            line_cache: None,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            next_revision: 1,
            saved_revision: 0,
            stamp: Stamp {
                len: text.len() as u64,
                modified: None,
            },
            digest: blake3::hash(text.as_bytes()),
            bom: false,
            read_only: true,
            crlf: false,
        })
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_cancellable(path, || false)
    }
    /// Check for cancellation between reads. The underlying OS open itself
    /// may block, so call this method from a worker, never the UI thread.
    pub fn open_cancellable(
        path: impl AsRef<Path>,
        cancelled: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        Self::open_snapshot(path.as_ref(), None, cancelled)
    }
    fn open_snapshot(
        path: &Path,
        limit: Option<u64>,
        mut cancelled: impl FnMut() -> bool,
    ) -> io::Result<Self> {
        let path = fs::canonicalize(path)?;
        let before = stamp(&path)?;
        if cancelled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut file = File::open(&path)?;
        let length = limit.unwrap_or(before.len).min(before.len);
        let read_only = limit.is_some() || file.metadata()?.permissions().readonly();
        let mut original = Backing::new()?;
        let mut digest = blake3::Hasher::new();
        let mut pieces = Vec::new();
        let mut buf = vec![0; length.min(STREAM as u64) as usize + 4];
        let mut tail = 0;
        let mut consumed = 0;
        let mut bom = false;
        let mut eol = None;
        let mut previous_cr = false;
        while consumed < length {
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = (length - consumed).min(STREAM as u64) as usize;
            file.read_exact(&mut buf[tail..tail + n])?;
            digest.update(&buf[tail..tail + n]);
            if consumed == 0 {
                bom = buf[..n].starts_with(BOM)
            }
            let skip = if consumed == 0 && bom { BOM.len() } else { 0 };
            let bytes = &buf[skip..tail + n];
            if memchr::memchr(0, bytes).is_some() {
                return Err(invalid("Binary file is not editable text"));
            }
            let valid = match std::str::from_utf8(bytes) {
                Ok(s) => s,
                Err(e) if e.error_len().is_none() => {
                    std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap()
                }
                Err(_) => return Err(invalid("Native editor requires UTF-8 text")),
            };
            if eol.is_none() {
                if let Some(i) = memchr::memchr(b'\n', valid.as_bytes()) {
                    eol = Some(if i == 0 {
                        previous_cr
                    } else {
                        bytes[i - 1] == b'\r'
                    });
                }
                previous_cr = valid.ends_with('\r');
            }
            let start = original.append(valid.as_bytes())?;
            add_pieces(&mut pieces, valid, start, false);
            consumed += n as u64;
            let end = tail + n;
            let split = skip + valid.len();
            tail = end - split;
            buf.copy_within(split..end, 0);
        }
        if tail != 0 && length == before.len {
            return Err(invalid("Incomplete UTF-8 character at end of file"));
        }
        if stamp(&path)? != before {
            return Err(invalid("File changed while opening; retry"));
        }
        Ok(Self {
            #[cfg(windows)]
            syntax: Default::default(),
            journal: None,
            path,
            original,
            additions: Backing::new()?,
            tree: Tree::build(&pieces),
            line_cache: None,
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            next_revision: 1,
            saved_revision: 0,
            stamp: before,
            digest: digest.finalize(),
            bom,
            read_only,
            crlf: eol.unwrap_or(false),
        })
    }
    pub fn len(&self) -> u64 {
        self.tree.total().bytes
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn line_count(&self) -> u64 {
        self.tree.total().lines + 1
    }
    pub fn dirty(&self) -> bool {
        self.revision != self.saved_revision
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Live tree only. Does not count history, page caches or disk space.
    pub fn index_bytes(&self) -> usize {
        self.tree.index_bytes()
    }
    fn source(&mut self, added: bool) -> &mut Backing {
        if added {
            &mut self.additions
        } else {
            &mut self.original
        }
    }
    fn piece_text(&mut self, p: Piece) -> io::Result<String> {
        let mut bytes = Vec::with_capacity(p.size.bytes as usize);
        self.source(p.added)
            .read_into(p.start, p.size.bytes as usize, &mut bytes)?;
        String::from_utf8(bytes).map_err(|_| invalid("Invalid UTF-8 piece"))
    }
    pub fn read(&mut self, offset: u64, max: usize) -> io::Result<Vec<u8>> {
        if offset > self.len() {
            return Err(invalid("Offset beyond document"));
        }
        let count = (self.len() - offset).min(max as u64) as usize;
        let mut bytes = Vec::with_capacity(count);
        while bytes.len() < count {
            let at = offset + bytes.len() as u64;
            let (start, p) = self
                .tree
                .locate(at, |m| m.bytes)
                .ok_or_else(|| invalid("Invalid byte offset"))?;
            let within = at - start.bytes;
            let n = ((p.size.bytes - within) as usize).min(count - bytes.len());
            self.source(p.added)
                .read_into(p.start + within, n, &mut bytes)?;
        }
        Ok(bytes)
    }
    /// Read a bounded UTF-8 segment. An incomplete final scalar is omitted.
    pub fn read_text(&mut self, offset: u64, max: usize) -> io::Result<String> {
        let mut bytes = self.read(offset, max)?;
        if let Err(e) = std::str::from_utf8(&bytes) {
            if e.error_len().is_some() {
                return Err(invalid("Offset inside UTF-8 character"));
            }
            bytes.truncate(e.valid_up_to());
        }
        String::from_utf8(bytes).map_err(|_| invalid("Invalid UTF-8 text"))
    }
    pub fn is_boundary(&mut self, offset: u64) -> io::Result<bool> {
        Ok(offset <= self.len()
            && (offset == self.len() || self.read(offset, 1)?[0] & 0xc0 != 0x80))
    }
    pub fn previous_char(&mut self, offset: u64) -> io::Result<u64> {
        let end = offset.min(self.len());
        let start = end.saturating_sub(4);
        let bytes = self.read(start, 4.min((end - start) as usize))?;
        if bytes.ends_with(b"\r\n") {
            return Ok(end - 2);
        }
        Ok(start + bytes.iter().rposition(|b| b & 0xc0 != 0x80).unwrap_or(0) as u64)
    }
    pub fn next_char(&mut self, offset: u64) -> io::Result<u64> {
        let at = offset.min(self.len());
        let bytes = self.read(at, 4)?;
        if bytes.starts_with(b"\r\n") {
            return Ok(at + 2);
        }
        Ok(at
            + bytes
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(i, b)| (b & 0xc0 != 0x80).then_some(i))
                .unwrap_or(bytes.len()) as u64)
    }
    fn prefix(&mut self, at: u64) -> io::Result<Metrics> {
        if at == self.len() {
            return Ok(self.tree.total());
        }
        let (start, p) = self
            .tree
            .locate(at, |m| m.bytes)
            .ok_or_else(|| invalid("Offset beyond document"))?;
        if start.bytes == at {
            return Ok(start);
        }
        let text = self.piece_text(p)?;
        let prefix = text
            .get(..(at - start.bytes) as usize)
            .ok_or_else(|| invalid("Offset inside UTF-8 character"))?;
        Ok(start + Metrics::of(prefix))
    }
    fn newlines(&mut self, piece: Piece) -> io::Result<&[u16]> {
        const {
            assert!(CHUNK <= u16::MAX as usize);
        }
        if self.line_cache.as_ref().map(|(p, _)| *p) != Some(piece) {
            let text = self.piece_text(piece)?;
            let mut offsets = self.line_cache.take().map(|(_, v)| v).unwrap_or_default();
            offsets.clear();
            offsets.reserve(piece.size.lines as usize);
            offsets.extend(memchr::memchr_iter(b'\n', text.as_bytes()).map(|i| i as u16));
            self.line_cache = Some((piece, offsets));
        }
        Ok(&self.line_cache.as_ref().unwrap().1)
    }
    pub fn line_start(&mut self, line: u64) -> io::Result<u64> {
        if line == 0 {
            return Ok(0);
        }
        let Some((start, p)) = self.tree.locate(line - 1, |m| m.lines) else {
            return Ok(self.len());
        };
        let &pos = self
            .newlines(p)?
            .get((line - start.lines - 1) as usize)
            .ok_or_else(|| invalid("Invalid line index"))?;
        Ok(start.bytes + pos as u64 + 1)
    }
    /// Byte before the line ending, excluding both CR and LF for CRLF.
    pub fn line_end(&mut self, line: u64) -> io::Result<u64> {
        if line >= self.tree.total().lines {
            return Ok(self.len());
        }
        let next = self.line_start(line + 1)?;
        self.previous_char(next)
    }
    pub fn line_of(&mut self, offset: u64) -> io::Result<u64> {
        let Some((start, p)) = self.tree.locate(offset, |m| m.bytes) else {
            return Ok(self.tree.total().lines);
        };
        Ok(start.lines
            + self
                .newlines(p)?
                .partition_point(|&x| (x as u64) < offset - start.bytes) as u64)
    }
    pub fn position_utf16(&mut self, offset: u64) -> io::Result<(u64, u64)> {
        let at = self.prefix(offset.min(self.len()))?;
        let start = self.line_start(at.lines)?;
        Ok((at.lines, at.units - self.prefix(start)?.units))
    }
    /// Clamp to the line end and round a split surrogate pair down.
    pub fn offset_utf16(&mut self, line: u64, column: u64) -> io::Result<u64> {
        let start = self.line_start(line)?;
        if column == 0 {
            return Ok(start);
        }
        let end = self.line_end(line)?;
        let target = self.prefix(start)?.units.saturating_add(column);
        let Some((before, p)) = self.tree.locate(target, |m| m.units) else {
            return Ok(end);
        };
        if before.bytes >= end {
            return Ok(end);
        }
        if p.size.bytes == p.size.units {
            return Ok((before.bytes + (target - before.units)).min(end));
        }
        let text = self.piece_text(p)?;
        let mut units = before.units;
        for (i, ch) in text.char_indices() {
            units += ch.len_utf16() as u64;
            if units > target {
                return Ok((before.bytes + i as u64).min(end));
            }
        }
        Ok(end)
    }
    pub fn replace(&mut self, range: Range<u64>, text: &str) -> io::Result<()> {
        self.replace_many(&[(range, text)])
    }
    /// Stage sparse, ordered UTF-8 replacements as a single history and
    /// recovery entry. Never copy the text between distant selections.
    fn replace_many(&mut self, edits: &[(Range<u64>, &str)]) -> io::Result<()> {
        if self.read_only {
            return Err(denied());
        }
        if edits.len() > MAX_PATCHES {
            return Err(invalid("Too many edit ranges"));
        }
        let mut patches = Vec::with_capacity(edits.len());
        let mut previous = 0;
        for (range, text) in edits {
            if range.start < previous || range.start > range.end || range.end > self.len() {
                return Err(invalid("Invalid edit range"));
            }
            if text.as_bytes().contains(&0) {
                return Err(invalid("NUL character in text"));
            }
            let at = self.prefix(range.start)?;
            let end = if range.is_empty() {
                at
            } else {
                self.prefix(range.end)?
            };
            previous = range.end;
            if range.is_empty() && text.is_empty() {
                continue;
            }
            patches.push(Patch {
                at,
                active: end - at,
                inactive: Tree::default(),
            });
        }
        if patches.is_empty() {
            return Ok(());
        }
        let mut pieces = Vec::new();
        let mut prior = None;
        for (patch, (_, text)) in patches
            .iter_mut()
            .zip(edits.iter().filter(|(r, t)| !r.is_empty() || !t.is_empty()))
        {
            // Repeated typing across many cursors shares the same backing bytes.
            if prior != Some(*text) {
                let start = self.additions.append(text.as_bytes())?;
                pieces.clear();
                add_pieces(&mut pieces, text, start, true);
                prior = Some(*text);
            }
            patch.inactive = Tree::build(&pieces);
        }
        if let Some(journal) = &mut self.journal {
            journal.edits(self.digest, edits)?;
        }
        let mut change = Change {
            patches,
            revision: self.next_revision,
        };
        #[cfg(windows)]
        self.syntax.record(&self.tree, &change);
        change.swap(&mut self.tree, &mut self.revision);
        self.undo.push(change);
        self.next_revision += 1;
        self.redo.clear();
        Ok(())
    }
    pub fn undo(&mut self) -> io::Result<Option<u64>> {
        if self.read_only {
            return Err(denied());
        }
        let Some(mut c) = self.undo.pop() else {
            return Ok(None);
        };
        if let Err(e) = self.record_history(&c, false) {
            self.undo.push(c);
            return Err(e);
        }
        #[cfg(windows)]
        self.syntax.record(&self.tree, &c);
        let at = c.swap(&mut self.tree, &mut self.revision);
        self.redo.push(c);
        Ok(Some(at))
    }
    pub fn redo(&mut self) -> io::Result<Option<u64>> {
        if self.read_only {
            return Err(denied());
        }
        let Some(mut c) = self.redo.pop() else {
            return Ok(None);
        };
        if let Err(e) = self.record_history(&c, true) {
            self.redo.push(c);
            return Err(e);
        }
        #[cfg(windows)]
        self.syntax.record(&self.tree, &c);
        let at = c.swap(&mut self.tree, &mut self.revision);
        self.undo.push(c);
        Ok(Some(at))
    }
    pub fn find(&mut self, needle: &str, from: u64) -> io::Result<Option<u64>> {
        self.find_cancellable(needle, from, || false)
    }
    pub fn find_cancellable(
        &mut self,
        needle: &str,
        from: u64,
        mut cancelled: impl FnMut() -> bool,
    ) -> io::Result<Option<u64>> {
        if needle.is_empty() {
            return Ok(None);
        }
        if needle.len() > 65536 {
            return Err(invalid("Search query exceeds 64 KiB"));
        }
        let finder = memchr::memmem::Finder::new(needle.as_bytes());
        let mut offset = from;
        while offset < self.len() {
            if cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let bytes = self.read(offset, STREAM + needle.len() - 1)?;
            if let Some(i) = finder.find(&bytes) {
                return Ok(Some(offset + i as u64));
            }
            offset += STREAM as u64;
        }
        Ok(None)
    }
    /// Last exact match fully contained in [0, before).
    pub fn rfind(&mut self, needle: &str, before: u64) -> io::Result<Option<u64>> {
        if needle.is_empty() {
            return Ok(None);
        }
        if needle.len() > 65536 {
            return Err(invalid("Search query exceeds 64 KiB"));
        }
        let finder = memchr::memmem::FinderRev::new(needle.as_bytes());
        let mut end = before.min(self.len());
        while end > 0 {
            let start = end.saturating_sub((STREAM + needle.len() - 1) as u64);
            let bytes = self.read(start, (end - start) as usize)?;
            if let Some(i) = finder.rfind(&bytes) {
                return Ok(Some(start + i as u64));
            }
            end = end.saturating_sub(STREAM as u64);
        }
        Ok(None)
    }
    fn check_stamp(&self) -> io::Result<()> {
        if fs::symlink_metadata(&self.path)?.is_symlink() || stamp(&self.path)? != self.stamp {
            return Err(invalid("File changed on disk; save cancelled"));
        }
        Ok(())
    }
    /// Reject same-size external rewrites even if a tool restores the timestamp.
    fn verify_contents(&self) -> io::Result<()> {
        self.check_stamp()?;
        let mut input = File::open(&self.path)?;
        let mut digest = blake3::Hasher::new();
        digest.update_reader(&mut input)?;
        if digest.finalize() != self.digest {
            return Err(invalid("File changed on disk; save cancelled"));
        }
        self.check_stamp()
    }
    /// Stream to a sibling file and commit only after verifying the current
    /// disk version. Never fall back to truncating a locked destination.
    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty() {
            return Ok(());
        }
        let permissions = fs::metadata(&self.path)?.permissions();
        if self.read_only || permissions.readonly() {
            return Err(denied());
        }
        self.check_stamp()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| invalid("Missing parent directory"))?;
        let mut output = NamedTempFile::new_in(parent)?;
        let mut digest = blake3::Hasher::new();
        if self.bom {
            output.write_all(BOM)?;
            digest.update(BOM);
        }
        let mut offset = 0;
        while offset < self.len() {
            let bytes = self.read(offset, STREAM)?;
            output.write_all(&bytes)?;
            digest.update(&bytes);
            offset += bytes.len() as u64;
        }
        output.as_file().set_permissions(permissions)?;
        output.as_file().sync_all()?;
        self.verify_contents()?;
        drop(output.persist(&self.path).map_err(|e| e.error)?);
        self.stamp = stamp(&self.path)?;
        self.digest = digest.finalize();
        self.saved_revision = self.revision;
        if let Some(journal) = &mut self.journal {
            journal.clear(self.next_revision)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
pub mod native;
#[cfg(test)]
mod tests;
