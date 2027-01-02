//! 同一用户的常规启动共享一个工作台进程。锁由系统随进程释放，目录通知只负责唤醒。
use gpui::App;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

pub(super) struct Primary {
    _watch: RecommendedWatcher,
    inbox: tempfile::TempDir,
    wake: async_channel::Receiver<()>,
    _lock: File,
}

pub(super) fn acquire(path: Option<&Path>) -> io::Result<Option<Primary>> {
    let dir = dirs_next::data_local_dir()
        .ok_or_else(|| io::Error::other("LOCALAPPDATA"))?
        .join("com.krosna.gpui.native")
        .join("instance");
    start(&dir, path)
}

fn start(dir: &Path, path: Option<&Path>) -> io::Result<Option<Primary>> {
    fs::create_dir_all(dir)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("lock"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut submitted = None;
    loop {
        match lock.try_lock() {
            Ok(()) => {
                let inbox = tempfile::Builder::new().prefix("inbox-").tempdir_in(dir)?;
                let (tx, wake) = async_channel::bounded(1);
                let mut watch =
                    notify::recommended_watcher(move |_: notify::Result<notify::Event>| {
                        let _ = tx.try_send(());
                    })
                    .map_err(io::Error::other)?;
                watch
                    .watch(inbox.path(), RecursiveMode::NonRecursive)
                    .map_err(io::Error::other)?;
                let name = inbox
                    .path()
                    .file_name()
                    .and_then(|s| s.to_str())
                    .ok_or_else(|| io::Error::other("instance directory"))?;
                let mut info = tempfile::NamedTempFile::new_in(dir)?;
                write!(info, "{} {name}", std::process::id())?;
                info.persist(dir.join("active")).map_err(|e| e.error)?;
                return Ok(Some(Primary {
                    inbox,
                    _watch: watch,
                    wake,
                    _lock: lock,
                }));
            }
            Err(fs::TryLockError::WouldBlock) => {}
            Err(fs::TryLockError::Error(e)) => return Err(e),
        }
        if let Ok(info) = fs::read_to_string(dir.join("active")) {
            if let Some((pid, name)) = info.split_once(' ') {
                let inbox = dir.join(name);
                if name.starts_with("inbox-")
                    && Path::new(name).file_name() == Some(name.as_ref())
                    && inbox.is_dir()
                {
                    if let Some((prev, request)) = &submitted {
                        if prev == &info && !Path::new(request).try_exists()? {
                            return Ok(None);
                        }
                    }
                    if submitted.as_ref().is_none_or(|(prev, _)| prev != &info) {
                        let path = path.map(dunce::canonicalize).transpose()?;
                        if path.as_ref().is_some_and(|p| !p.is_dir() && !p.is_file()) {
                            return Err(io::ErrorKind::NotFound.into());
                        }
                        if let Ok(pid) = pid.parse::<u32>() {
                            unsafe {
                                let _ = AllowSetForegroundWindow(pid);
                            }
                        }
                        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
                        serde_json::to_writer(&mut temp, &path)?;
                        let request = inbox.join(format!("{:032x}.json", rand::random::<u128>()));
                        temp.persist_noclobber(&request).map_err(|e| e.error)?;
                        submitted = Some((info, request));
                    }
                }
            }
        }
        if Instant::now() >= deadline {
            if let Some((_, file)) = submitted {
                let _ = fs::remove_file(file);
            }
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Krosna did not acknowledge the launch request",
            ));
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

impl Primary {
    fn receive(&self, mut deliver: impl FnMut(Option<PathBuf>)) {
        let Ok(files) = fs::read_dir(self.inbox.path()) else {
            return;
        };
        for entry in files.flatten() {
            let file = entry.path();
            if file.extension() != Some("json".as_ref())
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let Ok(data) = fs::read(&file) else {
                continue;
            };
            if let Ok(path) = serde_json::from_slice::<Option<PathBuf>>(&data) {
                if path
                    .as_ref()
                    .is_none_or(|p| p.is_absolute() && (p.is_dir() || p.is_file()))
                {
                    deliver(path);
                }
            }
            let _ = fs::remove_file(file);
        }
    }
    pub(super) fn listen(self, cx: &mut App) {
        cx.spawn(async move |cx| {
            while self.wake.recv().await.is_ok() {
                self.receive(|path| {
                    cx.update(|cx| crate::project_windows::external_open(path, cx))
                });
            }
        })
        .detach();
    }
}

#[test]
fn separate_process_forwards_once_and_releases_lock() {
    const CHILD: &str = "KROSNA_TEST_INSTANCE_CHILD";
    if let Some(dir) = std::env::var_os(CHILD) {
        let root = PathBuf::from(dir);
        let note = root.join("note.md");
        assert!(start(&root, Some(Path::new(".")))
            .expect("forward dir")
            .is_none());
        assert!(start(&root, Some(&note)).expect("forward file").is_none());
        assert!(start(&root, None).expect("activate").is_none());
        return;
    }
    let dir = tempfile::tempdir().expect("temp");
    let note = dir.path().join("note.md");
    fs::write(&note, "# hello").expect("note");
    let primary = start(dir.path(), None).expect("start").expect("primary");
    let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "instance::separate_process_forwards_once_and_releases_lock",
        ])
        .env(CHILD, dir.path())
        .current_dir(dir.path())
        .spawn()
        .expect("secondary");
    let mut requests = Vec::new();
    while child.try_wait().expect("wait").is_none() {
        if primary.wake.try_recv().is_ok() {
            primary.receive(|r| requests.push(r));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(child.wait().expect("child").success());
    assert_eq!(
        requests,
        vec![
            Some(dunce::canonicalize(dir.path()).expect("path")),
            Some(dunce::canonicalize(&note).expect("note path")),
            None,
        ]
    );
    drop(primary);
    assert!(start(dir.path(), None).expect("restart").is_some());
}
