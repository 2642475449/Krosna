//! 只保存解析后的画面。回放用断开输入通道的独立终端，永不写入 PTY。
use super::{
    pty::{Grid, Process},
    Terminal,
};
use crate::Workbench;
use gpui::{App, AppContext, Context, Entity, Task};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

const LINES: usize = 5000;
const MAX: usize = 8 << 20;
const TOTAL: u64 = 128 << 20;

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u8,
    rows: u16,
    cols: u16,
    data: String,
}

fn capture(mut screen: vt100::Screen) -> Option<Vec<u8>> {
    let (rows, cols) = screen.size();
    let limit = screen.history_len().min(LINES);
    let mut lines = std::collections::VecDeque::new();
    let mut offset = 0;
    let mut count = rows as usize;
    let mut bytes = 0;
    let mut nonempty = false;
    loop {
        screen.set_scrollback(offset);
        let chunk = screen
            .rows_formatted(0, cols)
            .take(count)
            .enumerate()
            .map(|(i, row)| (row, screen.row_wrapped(i as u16)))
            .collect::<Vec<_>>();
        for (row, wrapped) in chunk.into_iter().rev() {
            nonempty |= !row.is_empty();
            let mut line = String::from_utf8(row).ok()?;
            if !lines.is_empty() {
                line.push_str("\x1b[0m");
                if !wrapped {
                    line.push_str("\r\n");
                }
            }
            bytes += line.len();
            lines.push_front(line);
        }
        if offset == limit || bytes >= MAX {
            break;
        }
        count = (limit - offset).min(rows as usize);
        offset += count;
    }
    if !nonempty {
        return None;
    }
    loop {
        let data = lines.iter().map(String::as_str).collect();
        let encoded = serde_json::to_vec(&Snapshot {
            version: 1,
            rows,
            cols,
            data,
        })
        .ok()?;
        if encoded.len() <= MAX {
            return Some(encoded);
        }
        if lines.len() <= rows as usize {
            return None;
        }
        let drop_count = (lines.len() / 4).max(1).min(lines.len() - rows as usize);
        lines.drain(..drop_count);
    }
}

fn key(root: &Path, uuid: &str) -> String {
    let path = crate::path_utils::normalize_input_path(&root.to_string_lossy());
    let mut hash = Sha256::new();
    hash.update(crate::path_utils::display_path(path).as_bytes());
    hash.update([0]);
    hash.update(uuid.as_bytes());
    format!("{:x}.json", hash.finalize())
}

fn directory(legacy: bool) -> Option<PathBuf> {
    if legacy {
        dirs_next::data_dir().map(|p| p.join("com.krosna.desktop/workspace-recovery"))
    } else {
        dirs_next::data_local_dir().map(|p| p.join("com.krosna.gpui.native/workspace-recovery"))
    }
}
fn regular_dir(dir: &Path) -> io::Result<()> {
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}
fn load(dir: &Path, name: &str) -> io::Result<Process> {
    regular_dir(dir)?;
    let path = dir.join(name);
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > MAX as u64 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let s: Snapshot = serde_json::from_reader(fs::File::open(path)?.take(MAX as u64 + 1))?;
    if s.version != 1
        || !(2..=4096).contains(&s.cols)
        || !(1..=4096).contains(&s.rows)
        || usize::from(s.cols) * usize::from(s.rows) > 1_048_576
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Process::history(s.rows, s.cols, LINES, s.data.as_bytes()))
}
fn read(root: &Path, uuid: &str) -> io::Result<Option<Process>> {
    let name = key(root, uuid);
    for dir in [directory(false), directory(true)].into_iter().flatten() {
        match load(&dir, &name) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => return other.map(Some),
        }
    }
    Ok(None)
}
fn save(dir: &Path, name: &str, data: &[u8], limit: u64) -> io::Result<()> {
    static IO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = IO.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(dir)?;
    regular_dir(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(data)?;
    file.persist(dir.join(name)).map_err(|e| e.error)?;
    let mut entries = Vec::new();
    let mut total = data.len() as u64;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let filename = entry.file_name();
        let Some(n) = filename.to_str() else { continue };
        if n == name
            || !n
                .strip_suffix(".json")
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_file() {
            total += meta.len();
            entries.push((meta.modified().ok(), entry.path(), meta.len()));
        }
    }
    entries.sort_unstable();
    for (_, path, len) in entries {
        if total <= limit {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
    Ok(())
}

pub(crate) type HistoryWriter = mpsc::Sender<Option<mpsc::Sender<bool>>>;

pub(super) struct Recorder {
    stop: HistoryWriter,
    worker: Option<thread::JoinHandle<()>>,
}
impl Recorder {
    fn start(root: PathBuf, uuid: String, grid: Grid, output: Arc<AtomicBool>) -> Option<Self> {
        Self::in_directory(directory(false)?, key(&root, &uuid), grid, output)
    }
    fn in_directory(
        dir: PathBuf,
        name: String,
        grid: Grid,
        output: Arc<AtomicBool>,
    ) -> Option<Self> {
        let (stop, rx) = mpsc::channel::<Option<mpsc::Sender<bool>>>();
        let worker = thread::Builder::new()
            .name("terminal-history".into())
            .spawn(move || {
                let mut saved = None;
                loop {
                    let (done, reply) = match rx.recv_timeout(Duration::from_secs(5)) {
                        Ok(Some(reply)) => (false, Some(reply)),
                        Err(mpsc::RecvTimeoutError::Timeout) => (false, None),
                        _ => (true, None),
                    };
                    let mut ok = true;
                    if output.load(Ordering::Acquire) {
                        let Ok(parser) = grid.lock() else { break };
                        let revision = parser.revision;
                        if saved != Some(revision) {
                            let screen = parser.screen().clone();
                            drop(parser);
                            if let Some(data) = capture(screen) {
                                if save(&dir, &name, &data, TOTAL).is_ok() {
                                    saved = Some(revision);
                                } else {
                                    ok = false;
                                }
                            }
                        }
                    }
                    if let Some(reply) = reply {
                        let _ = reply.send(ok);
                    }
                    if done {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            stop,
            worker: Some(worker),
        })
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop.send(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Terminal {
    pub(crate) fn history_writer(&self) -> Option<HistoryWriter> {
        self.recorder.as_ref().map(|r| r.stop.clone())
    }
    pub(crate) fn record_history(&mut self, root: &Path, uuid: &str) {
        self.recorder = Recorder::start(
            root.to_owned(),
            uuid.to_owned(),
            self.process.grid.clone(),
            self.process.output.clone(),
        );
    }
    pub(super) fn has_output(&self) -> bool {
        self.process.output.load(Ordering::Acquire)
    }
}

pub(crate) enum Preview {
    Loading { _task: Task<()> },
    Missing,
    Failed,
    Ready(Entity<Terminal>),
}
impl Workbench {
    pub(crate) fn update_recording(&self, cx: &mut Context<Self>) {
        for s in self.project.model.history_sessions() {
            if let Some(term) = self.terminal(s.id) {
                term.update(cx, |t, _| {
                    if !self.project.preferences.restore_tabs {
                        t.recorder = None;
                    } else if t.recorder.is_none()
                        && !s.session_uuid.is_empty()
                        && t.status.running()
                    {
                        t.record_history(&self.project.root, &s.session_uuid);
                    }
                });
            }
        }
    }
    pub(crate) fn active_preview(&self) -> Option<&Entity<Terminal>> {
        let m = &self.project.model;
        if self.chrome.docks.focus.is_some() {
            return None;
        }
        match self.history.get(&m.pane(m.active).tab().session?)? {
            Preview::Ready(view) => Some(view),
            _ => None,
        }
    }
    pub(crate) fn sync_history(&mut self, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let visible: HashSet<_> = m
            .panes
            .iter()
            .filter_map(|p| p.tab().session)
            .filter(|&id| {
                self.project.preferences.restore_tabs
                    && !self.terminal(id).is_some_and(|t| t.read(cx).has_output())
            })
            .collect();
        self.history.retain(|id, _| visible.contains(id));
        for id in visible {
            let Some(s) = m.session(id) else { continue };
            if matches!(
                s.agent,
                crate::model::Agent::PowerShell | crate::model::Agent::Cmd
            ) {
                continue;
            }
            // 预览覆盖了正在连接的终端，仍需接收首段输出通知。
            if let Some(term) = self.terminal(id) {
                term.read(cx).set_visible(true);
            }
            if self.history.contains_key(&id) || s.session_uuid.is_empty() || s.archived {
                continue;
            }
            let uuid = s.session_uuid.clone();
            let root = self.project.root.clone();
            let epoch = self.epoch;
            let task = cx.spawn(async move |this, cx| {
                let lookup = uuid.clone();
                let result = cx
                    .background_spawn(async move { read(&root, &lookup) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.epoch != epoch {
                        return;
                    }
                    let Some(s) = this
                        .project
                        .model
                        .session(id)
                        .filter(|s| s.session_uuid == uuid)
                    else {
                        return;
                    };
                    let preview = match result {
                        Ok(Some(process)) => Preview::Ready(cx.new(|cx| {
                            Terminal::from_process(
                                process,
                                s.cwd.clone(),
                                s.agent,
                                this.project.palette,
                                this.labels.clone(),
                                &this.project.preferences,
                                true,
                                cx,
                            )
                        })),
                        Ok(None) => Preview::Missing,
                        Err(_) => Preview::Failed,
                    };
                    this.history.insert(id, preview);
                    cx.notify();
                });
            });
            self.history.insert(id, Preview::Loading { _task: task });
        }
    }
    pub(crate) fn delete_history(&self, ids: &HashSet<usize>, cx: &App) {
        let root = self.project.root.clone();
        let uuids: Vec<_> = self
            .project
            .model
            .sessions
            .iter()
            .filter(|s| ids.contains(&s.id) && s.archived && !s.session_uuid.is_empty())
            .map(|s| s.session_uuid.clone())
            .collect();
        cx.background_spawn(async move {
            if let Ok(dir) = crate::database::clipboard::directory() {
                let _ = crate::database::clipboard::release(&dir, &uuids);
            }
            if let Some(dir) = directory(false).filter(|p| regular_dir(p).is_ok()) {
                for uuid in uuids {
                    let _ = fs::remove_file(dir.join(key(&root, &uuid)));
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_round_trip_restores_ansi_and_scrolled_output() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut parser = vt100::Parser::new(3, 12, LINES);
        assert!(capture(parser.screen().clone()).is_none());
        parser.process("one\r\ntwo\r\nthree\r\nfour\r\n\x1b[31m中文\x1b[0m\r\nlast".as_bytes());
        parser.screen_mut().set_scrollback(2);
        let data = capture(parser.screen().clone()).expect("snapshot");
        let name = key(dir.path(), "abc");
        save(dir.path(), &name, &data, TOTAL)?;
        let process = load(dir.path(), &name)?;
        assert!(!process.status().running());
        assert!(process.input.try_send("x".into()).is_err());
        let mut grid = process.grid.lock().expect("grid");
        assert_eq!(grid.screen().contents(), "four\n中文\nlast");
        assert_eq!(
            grid.screen().cell(1, 0).expect("cell").fgcolor(),
            vt100::Color::Idx(1)
        );
        grid.screen_mut().set_scrollback(LINES);
        assert_eq!(grid.screen().contents(), "one\ntwo\nthree");
        Ok(())
    }
    #[test]
    fn exit_acknowledges_history_write_failures_before_stopping() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let invalid = dir.path().join("file");
        fs::write(&invalid, b"file")?;
        let p = Process::history(3, 20, LINES, b"output");
        p.output.store(true, Ordering::Release);
        let recorder = Recorder::in_directory(
            invalid.clone(),
            "session".into(),
            p.grid.clone(),
            p.output.clone(),
        )
        .expect("recorder");
        for expected in [false, true] {
            let (tx, rx) = mpsc::channel();
            recorder.stop.send(Some(tx)).expect("flush");
            assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(expected));
            if !expected {
                fs::remove_file(&invalid)?;
            }
        }
        Ok(())
    }
    #[test]
    fn closing_flushes_and_empty_relaunch_preserves_history() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let name = key(dir.path(), "session");
        for (received, data) in [(true, "saved"), (false, "")] {
            let p = Process::history(3, 20, LINES, data.as_bytes());
            p.output.store(received, Ordering::Release);
            let recorder = Recorder::in_directory(
                dir.path().into(),
                name.clone(),
                p.grid.clone(),
                p.output.clone(),
            )
            .expect("recorder");
            drop(recorder);
            let preview = load(dir.path(), &name)?;
            assert_eq!(
                preview
                    .grid
                    .lock()
                    .expect("grid")
                    .screen()
                    .contents()
                    .trim(),
                "saved"
            );
        }
        Ok(())
    }
    #[test]
    fn history_caps_rows_and_keeps_wrapped_text() {
        let mut p = vt100::Parser::new(2, 5, 6000);
        for _ in 0..5100 {
            p.process(b"a\r\n");
        }
        p.process(b"abcdefgh");
        let data = capture(p.screen().clone()).expect("capture");
        let s: Snapshot = serde_json::from_slice(&data).expect("snapshot");
        let mut replay = vt100::Parser::new(2, 5, 6000);
        replay.process(s.data.as_bytes());
        assert_eq!(replay.screen().history_len(), LINES);
        assert_eq!(replay.screen().contents(), "abcdefgh");
    }
    #[test]
    fn history_reads_legacy_and_evicts_only_managed_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let a = key(dir.path(), "first");
        let b = key(dir.path(), "second");
        assert_ne!(a, b);
        assert_ne!(a, key(&dir.path().join("other"), "first"));
        let data =
            br#"{"version":1,"rows":3,"cols":20,"data":"old","scrollback":5000,"viewportY":0}"#;
        fs::write(dir.path().join("other.json"), b"keep")?;
        save(dir.path(), &a, data, TOTAL)?;
        let old = load(dir.path(), &a)?;
        assert_eq!(
            old.grid.lock().expect("grid").screen().contents().trim(),
            "old"
        );
        save(dir.path(), &b, data, data.len() as u64)?;
        assert!(!dir.path().join(a).exists());
        assert!(dir.path().join("other.json").exists());
        fs::write(
            dir.path().join(&b),
            br#"{"version":1,"rows":0,"cols":20,"data":"old"}"#,
        )?;
        assert!(load(dir.path(), &b).is_err());
        Ok(())
    }
}

pub(crate) fn smoke(w: &gpui::Window, view: Entity<Workbench>) {
    w.on_next_frame(move |_, cx| {
        let (id, path) = view.update(cx, |this, cx| {
            let root = this.project.root.clone();
            let id = this
                .project
                .model
                .create_session(crate::model::Agent::Grok, root.clone());
            let uuid = &this
                .project
                .model
                .session(id)
                .expect("session")
                .session_uuid;
            let dir = directory(false).expect("data directory");
            fs::create_dir_all(&dir).expect("cache");
            regular_dir(&dir).expect("cache directory");
            let path = dir.join(key(&root, uuid));
            let mut file = fs::File::create_new(&path).expect("unique test snapshot");
            file.write_all(br#"{"version":1,"cols":80,"rows":24,"data":"\u001b[31mhistory test"}"#)
                .expect("fixture");
            cx.notify();
            (id, path)
        });
        cx.spawn(async move |cx| {
            for _ in 0..60 {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if view.update(cx, |this, cx| {
                    assert!(this.terminal(id).is_none());
                    this.active_preview().is_some_and(|v| {
                        let t = v.read(cx);
                        t.readonly
                            && t.bounds.get().size.height > gpui::px(0.)
                            && t.process
                                .grid
                                .lock()
                                .is_ok_and(|g| g.screen().contents().contains("history test"))
                    })
                }) {
                    fs::remove_file(path).expect("remove fixture");
                    println!("HISTORY_PREVIEW_OK");
                    let _ = cx.update(|cx| cx.quit());
                    return;
                }
            }
            let _ = fs::remove_file(path);
            panic!("history preview timed out");
        })
        .detach();
    });
}
