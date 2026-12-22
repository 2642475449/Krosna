use super::{recover, Document, Result, Session, HWND, WINDOW};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
};

pub(super) const TIMER: usize = 2;
const THRESHOLD: u64 = 8 * 1024 * 1024;
const PREVIEW: u64 = 64 * 1024;

pub(super) struct Opening {
    cancel: Arc<AtomicBool>,
    job: Option<JoinHandle<io::Result<Document>>>,
}

pub(super) fn start(path: &Path) -> io::Result<(Document, Option<Opening>)> {
    if path.metadata()?.len() <= THRESHOLD {
        return Ok((Document::open(path)?, None));
    }
    // Draw the beginning while a second, independent snapshot is verified. No edits
    // are accepted before the full document and any recovery journal are ready.
    let prefix = Document::open_snapshot(path, Some(PREVIEW), || false)?;
    let path = path.to_owned();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let job = thread::Builder::new()
        .name("editor-open".into())
        .spawn(move || Document::open_cancellable(path, || stop.load(Ordering::Relaxed)))?;
    Ok((
        prefix,
        Some(Opening {
            cancel,
            job: Some(job),
        }),
    ))
}

impl Opening {
    pub fn poll(&mut self) -> Result<Option<Document>> {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            let job = self.job.take().ok_or("Missing open task")?;
            return Ok(Some(job.join().map_err(|_| "Open task failed")??));
        }
        Ok(None)
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(job) = self.job.take() {
            // Run destructors for partially written temporary files before process exit.
            let _ = job.join();
        }
    }
}

pub(super) fn activate(hwnd: HWND, mut doc: Document) -> Result<()> {
    let (recovery, locale, line) = WINDOW
        .with(|slot| {
            let slot = slot.borrow();
            slot.as_ref()
                .map(|w| (w.config.recovery, w.session.locale, w.config.line))
        })
        .ok_or("Window closed")?;
    if recovery && !doc.read_only {
        recover(&mut doc, locale)?;
    }
    let mut session = Session::new(doc, line)?;
    session.locale = locale;
    WINDOW.with(|slot| {
        let mut slot = slot.borrow_mut();
        let window = slot.as_mut().ok_or("Window closed")?;
        if window.embedded.pending_column > 1 {
            let row = (line.max(1) - 1).min(session.doc.line_count() - 1);
            let at = session
                .doc
                .offset_utf16(row, u64::from(window.embedded.pending_column - 1))?;
            session.select(at, false);
        }
        session.set_indent(window.config.indent);
        window.session = session;
        window.view.reset_snapshot(hwnd, &window.session);
        window.loading = false;
        window.view.blame.loading = false;
        window.changed(hwnd)
    })
}

#[test]
fn preview_is_read_only_and_never_becomes_the_save_baseline() -> Result<()> {
    use std::io::Write;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("test.rs");
    let mut f = std::fs::File::create(&path)?;
    f.write_all(&vec![b'a'; PREVIEW as usize - 1])?;
    f.write_all("🦀\n".as_bytes())?;
    drop(f);
    let mut prefix = Document::open_snapshot(&path, Some(PREVIEW), || false)?;
    assert_eq!(prefix.len(), PREVIEW - 1);
    assert!(prefix.replace(0..0, "b").is_err());
    assert_eq!(Document::open(&path)?.len(), PREVIEW + 4);
    Ok(())
}
