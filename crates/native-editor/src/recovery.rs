//! Optional, per-document write-ahead journal. Only explicitly enabled
//! documents acquire a lock or write recovery data. File names contain no
//! project paths. Payloads are plaintext in the user's private data directory.
use super::{invalid, Change, Document};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    ops::Range,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const MAGIC: &[u8; 8] = b"KROSNAJ1";
const HEADER: u64 = 40;
const FRAME: usize = 33;
const LIMIT: u64 = 64 * 1024 * 1024;
const EDIT: u8 = 1;
const UNDO: u8 = 2;
const REDO: u8 = 3;
const BATCH: u8 = 4;
const HASH: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStatus {
    Clean,
    Pending,
    Conflict,
}

pub(super) struct Journal {
    file: File,
    status: RecoveryStatus,
    // Undo/redo of edits older than the last save must be recorded as
    // replacements. The clean file on disk does not have that old history.
    first_revision: u64,
    chain: blake3::Hash,
    synced: Instant,
}

fn private_directory() -> io::Result<PathBuf> {
    #[cfg(windows)]
    let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|s| PathBuf::from(s).join(".local/state")));
    let base = base
        .filter(|p| p.is_absolute())
        .ok_or_else(|| invalid("Missing user data directory"))?;
    Ok(base.join("Krosna").join("native-recovery"))
}

impl Journal {
    fn open(
        dir: &Path,
        path: &Path,
        digest: blake3::Hash,
        first_revision: u64,
    ) -> io::Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true).read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            builder.mode(0o700);
            options.mode(0o600);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        builder.create(dir)?;
        if fs::symlink_metadata(dir)?.is_symlink() {
            return Err(invalid("Unsafe recovery directory"));
        }
        let id = blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex();
        let target = dir.join(format!("{id}.journal"));
        if let Ok(metadata) = fs::symlink_metadata(&target) {
            if !metadata.is_file() {
                return Err(invalid("Unsafe recovery file"));
            }
        }
        let mut file = options.open(target)?;
        #[cfg(not(windows))]
        file.try_lock().map_err(io::Error::from)?;
        let size = file.metadata()?.len();
        let status = if size == 0 {
            RecoveryStatus::Clean
        } else if !(HEADER..=LIMIT).contains(&size) {
            RecoveryStatus::Conflict
        } else {
            let mut header = [0; HEADER as usize];
            file.read_exact(&mut header)?;
            if &header[..8] == MAGIC && &header[8..] == digest.as_bytes() {
                RecoveryStatus::Pending
            } else {
                RecoveryStatus::Conflict
            }
        };
        Ok(Self {
            file,
            status,
            first_revision,
            chain: digest,
            synced: Instant::now(),
        })
    }
    pub(super) fn clear(&mut self, first_revision: u64) -> io::Result<()> {
        self.status = RecoveryStatus::Conflict;
        self.file.set_len(0)?;
        self.file.sync_data()?;
        self.first_revision = first_revision;
        self.status = RecoveryStatus::Clean;
        Ok(())
    }
    pub(super) fn edits(
        &mut self,
        digest: blake3::Hash,
        edits: &[(Range<u64>, &str)],
    ) -> io::Result<()> {
        if let [(range, text)] = edits {
            return self.append(digest, EDIT, range.clone(), text.as_bytes());
        }
        let mut bytes = Vec::new();
        for (range, text) in edits {
            if bytes.len() + 24 + text.len() > LIMIT as usize {
                return Err(invalid("Recovery batch exceeds journal capacity"));
            }
            encode_range(&mut bytes, range.clone(), text.len() as u64);
            bytes.extend_from_slice(text.as_bytes());
        }
        self.append(digest, BATCH, 0..edits.len() as u64, &bytes)
    }
    fn append(
        &mut self,
        digest: blake3::Hash,
        op: u8,
        range: Range<u64>,
        bytes: &[u8],
    ) -> io::Result<()> {
        if self.status != RecoveryStatus::Clean {
            return Err(invalid("Resolve pending recovery before editing"));
        }
        let start = self.file.seek(SeekFrom::End(0))?;
        let needed =
            (FRAME + HASH) as u64 + bytes.len() as u64 + if start == 0 { HEADER } else { 0 };
        if start + needed > LIMIT {
            return Err(invalid(
                "Recovery journal reached 64 MiB. Save before continuing.",
            ));
        }
        if start == 0 {
            self.chain = digest
        }
        let mut frame = [0u8; FRAME];
        frame[0] = op;
        frame[1..9].copy_from_slice(&range.start.to_le_bytes());
        frame[9..17].copy_from_slice(&range.end.to_le_bytes());
        frame[17..25].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        // Authenticate the length before trusting it to locate the trailer.
        // A corrupted length must not be mistaken for an incomplete write.
        let head = frame_hash(self.chain, &frame[..25], &[]);
        frame[25..].copy_from_slice(&head.as_bytes()[..8]);
        let next = frame_hash(self.chain, &frame, bytes);
        let result = (|| {
            if start == 0 {
                self.file.write_all(MAGIC)?;
                self.file.write_all(digest.as_bytes())?;
            }
            self.file.write_all(&frame)?;
            self.file.write_all(bytes)?;
            self.file.write_all(next.as_bytes())?;
            // File writes are unbuffered at the Rust layer. Bound additional
            // hardware flushes during bursts without delaying each keystroke.
            if start == 0 || self.synced.elapsed() >= Duration::from_secs(1) {
                self.file.sync_data()?;
                self.synced = Instant::now();
            }
            Ok(())
        })();
        if let Err(e) = result {
            if self.file.set_len(start).is_err() {
                self.status = RecoveryStatus::Conflict
            }
            return Err(e);
        }
        self.chain = next;
        Ok(())
    }
    fn replay(&mut self, doc: &mut Document) -> io::Result<()> {
        if self.status != RecoveryStatus::Pending {
            return Err(invalid("No compatible recovery data"));
        }
        doc.verify_contents()?;
        let size = self.file.metadata()?.len();
        self.file.seek(SeekFrom::Start(HEADER))?;
        let mut chain = doc.digest;
        let mut consumed = HEADER;
        while size - consumed >= (FRAME + HASH) as u64 {
            let mut header = [0; FRAME];
            self.file.read_exact(&mut header)?;
            let start = u64::from_le_bytes(header[1..9].try_into().unwrap());
            let end = u64::from_le_bytes(header[9..17].try_into().unwrap());
            let head = frame_hash(chain, &header[..25], &[]);
            if header[25..] != head.as_bytes()[..8] {
                return Err(invalid("Damaged recovery header"));
            }
            let len = u64::from_le_bytes(header[17..25].try_into().unwrap());
            if len > LIMIT {
                return Err(invalid("Invalid recovery record size"));
            }
            let total = len + (FRAME + HASH) as u64;
            if size - consumed < total {
                break;
            }
            let mut data = vec![0; len as usize];
            self.file.read_exact(&mut data)?;
            let mut checksum = [0; HASH];
            self.file.read_exact(&mut checksum)?;
            chain = frame_hash(chain, &header, &data);
            if chain.as_bytes() != &checksum {
                return Err(invalid("Recovery data is damaged"));
            }
            match header[0] {
                EDIT => doc.replace(
                    start..end,
                    std::str::from_utf8(&data).map_err(|_| invalid("Invalid recovery text"))?,
                )?,
                UNDO if doc.undo()?.is_some() => {}
                REDO if doc.redo()?.is_some() => {}
                BATCH if start == 0 && (1..=super::MAX_PATCHES as u64).contains(&end) => {
                    let mut edits = Vec::new();
                    let mut tail = data.as_slice();
                    for _ in 0..end {
                        if tail.len() < 24 {
                            return Err(invalid("Incomplete recovery range"));
                        }
                        let from = u64::from_le_bytes(tail[..8].try_into().unwrap());
                        let to = u64::from_le_bytes(tail[8..16].try_into().unwrap());
                        let n = u64::from_le_bytes(tail[16..24].try_into().unwrap());
                        if n > (tail.len() - 24) as u64 {
                            return Err(invalid("Incomplete recovery text"));
                        }
                        let (text, rest) = tail[24..].split_at(n as usize);
                        edits.push((
                            from..to,
                            std::str::from_utf8(text)
                                .map_err(|_| invalid("Invalid recovery text"))?,
                        ));
                        tail = rest;
                    }
                    if !tail.is_empty() {
                        return Err(invalid("Invalid recovery batch size"));
                    }
                    doc.replace_many(&edits)?;
                }
                _ => return Err(invalid("Invalid recovery operation")),
            }
            consumed += total;
        }
        // A crash can interrupt the last write. Only committed frames survive.
        if consumed < size {
            self.file.set_len(consumed)?
        }
        self.chain = chain;
        self.status = RecoveryStatus::Clean;
        Ok(())
    }
}

fn encode_range(bytes: &mut Vec<u8>, range: Range<u64>, length: u64) {
    bytes.extend_from_slice(&range.start.to_le_bytes());
    bytes.extend_from_slice(&range.end.to_le_bytes());
    bytes.extend_from_slice(&length.to_le_bytes());
}
fn frame_hash(previous: blake3::Hash, header: &[u8], data: &[u8]) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    hash.update(previous.as_bytes());
    hash.update(header);
    hash.update(data);
    hash.finalize()
}

impl Document {
    /// Opt in immediately after open. Resolve Pending/Conflict explicitly
    /// before accepting edits. Closing without a decision preserves the journal.
    pub fn enable_recovery(&mut self) -> io::Result<RecoveryStatus> {
        self.enable_recovery_in(&private_directory()?)
    }
    pub(super) fn enable_recovery_in(&mut self, dir: &Path) -> io::Result<RecoveryStatus> {
        if self.next_revision != 1 || self.journal.is_some() {
            return Err(invalid("Enable recovery once, before editing"));
        }
        let journal = Journal::open(dir, &self.path, self.digest, self.next_revision)?;
        let status = journal.status;
        self.journal = Some(journal);
        Ok(status)
    }
    /// Restore in memory only. Saving still verifies the on-disk base.
    pub fn restore_recovery(&mut self) -> io::Result<()> {
        let mut journal = self
            .journal
            .take()
            .ok_or_else(|| invalid("Recovery disabled"))?;
        if journal.status != RecoveryStatus::Pending {
            self.journal = Some(journal);
            return Err(invalid("No compatible recovery data"));
        }
        let result = journal.replay(self);
        if result.is_err() {
            // Replay is only possible on a freshly opened document.
            while let Some(mut c) = self.undo.pop() {
                c.swap(&mut self.tree, &mut self.revision);
            }
            self.redo.clear();
            self.next_revision = 1;
        }
        self.journal = Some(journal);
        result
    }
    /// A clean disk reload can transfer the exclusive lock without a gap.
    pub fn transfer_recovery_to(&mut self, next: &mut Document) -> io::Result<()> {
        if self.path != next.path
            || self.dirty()
            || next.next_revision != 1
            || next.journal.is_some()
        {
            return Err(invalid(
                "Recovery transfer requires a clean reload of the same path",
            ));
        }
        if let Some(journal) = &mut self.journal {
            if journal.status != RecoveryStatus::Clean {
                return Err(invalid("Resolve pending recovery before reloading"));
            }
            journal.clear(next.next_revision)?;
            next.journal = self.journal.take();
        } else if !next.read_only && next.enable_recovery()? != RecoveryStatus::Clean {
            return Err(invalid("Reopen the file to resolve pending recovery"));
        }
        Ok(())
    }
    /// Called only on explicit discard of a draft or a dirty window close.
    /// A dirty window must close immediately after discarding its journal.
    pub fn discard_recovery(&mut self) -> io::Result<()> {
        if let Some(journal) = &mut self.journal {
            journal.clear(self.next_revision)?;
        }
        if self.dirty() {
            self.journal = None;
        }
        Ok(())
    }
    pub(super) fn record_history(&mut self, c: &Change, redo: bool) -> io::Result<()> {
        let Some(journal) = &self.journal else {
            return Ok(());
        };
        let edit_revision = if redo { c.revision } else { self.revision };
        if edit_revision >= journal.first_revision {
            return self.journal.as_mut().unwrap().append(
                self.digest,
                if redo { REDO } else { UNDO },
                0..0,
                &[],
            );
        }
        let mut bytes = Vec::new();
        for patch in &c.patches {
            let n = patch.inactive.total().bytes;
            if n + bytes.len() as u64 + 24 > LIMIT {
                return Err(invalid("History entry exceeds recovery journal capacity"));
            }
            encode_range(
                &mut bytes,
                patch.at.bytes..patch.at.bytes + patch.active.bytes,
                n,
            );
            let base = bytes.len();
            while ((bytes.len() - base) as u64) < n {
                let (_, p) = patch
                    .inactive
                    .locate((bytes.len() - base) as u64, |m| m.bytes)
                    .ok_or_else(|| invalid("Invalid undo piece"))?;
                self.source(p.added)
                    .read_into(p.start, p.size.bytes as usize, &mut bytes)?;
            }
        }
        self.journal
            .as_mut()
            .unwrap()
            .append(self.digest, BATCH, 0..c.patches.len() as u64, &bytes)
    }
}
