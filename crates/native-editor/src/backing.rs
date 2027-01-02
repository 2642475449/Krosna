//! Immutable source snapshot and append-only edit log. Cache by physical
//! offset, so an edit never invalidates unrelated line/character lookups.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

const PAGE: usize = 64 * 1024;
const SLOTS: usize = 4;

struct Page {
    start: u64,
    bytes: Vec<u8>,
}

pub(super) struct Backing {
    file: File,
    // A separately opened handle has an independent seek position on Windows.
    reader: std::sync::Arc<std::sync::Mutex<File>>,
    len: u64,
    pages: [Option<Page>; SLOTS],
}
impl Backing {
    pub fn new() -> io::Result<Self> {
        let temp = tempfile::NamedTempFile::new()?;
        let reader = std::sync::Arc::new(std::sync::Mutex::new(temp.reopen()?));
        Ok(Self {
            file: temp.into_file(),
            reader,
            len: 0,
            pages: std::array::from_fn(|_| None),
        })
    }
    pub fn reader(&self) -> std::sync::Arc<std::sync::Mutex<File>> {
        self.reader.clone()
    }
    pub fn append(&mut self, bytes: &[u8]) -> io::Result<u64> {
        let start = self.len;
        if bytes.is_empty() {
            return Ok(start);
        }
        // A partial write on a full disk leaves an unreachable tail. A later
        // retry begins at the last acknowledged logical offset.
        self.file.seek(SeekFrom::Start(start))?;
        self.file.write_all(bytes)?;
        self.len += bytes.len() as u64;
        if let Some(page) = &mut self.pages[(start / PAGE as u64) as usize % SLOTS] {
            if page.start + page.bytes.len() as u64 == start {
                let take = bytes.len().min(PAGE - page.bytes.len());
                page.bytes.extend_from_slice(&bytes[..take]);
            }
        }
        Ok(start)
    }
    pub fn read_into(
        &mut self,
        mut offset: u64,
        mut count: usize,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        debug_assert!(offset + count as u64 <= self.len);
        while count > 0 {
            let id = offset / PAGE as u64;
            let start = id * PAGE as u64;
            let slot = &mut self.pages[id as usize % SLOTS];
            if slot.as_ref().map(|p| p.start) != Some(start) {
                let mut bytes = slot.take().map(|p| p.bytes).unwrap_or_default();
                bytes.resize((self.len - start).min(PAGE as u64) as usize, 0);
                self.file.seek(SeekFrom::Start(start))?;
                self.file.read_exact(&mut bytes)?;
                *slot = Some(Page { start, bytes });
            }
            let bytes = &slot.as_ref().unwrap().bytes[(offset - start) as usize..];
            let take = bytes.len().min(count);
            debug_assert!(take > 0);
            out.extend_from_slice(&bytes[..take]);
            count -= take;
            offset += take as u64;
        }
        Ok(())
    }
}
