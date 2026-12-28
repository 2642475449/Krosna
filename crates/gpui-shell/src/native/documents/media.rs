//! 工作台与侧栏共用的本地媒体预览。只在可见时创建播放器。
mod playback;
mod video;
mod viewer;
mod waveform;

use gpui::{Context, RenderImage};
use parking_lot::Mutex;
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
};

const TICKS: i64 = 10_000_000;

#[derive(Clone)]
pub struct Media {
    path: Arc<PathBuf>,
    video: bool,
    saved: Arc<Mutex<Settings>>,
}
#[derive(Clone, Copy)]
struct Settings {
    position: i64,
    volume: f64,
    muted: bool,
}
impl Media {
    pub(crate) fn from_path(path: &Path, ext: &str) -> Option<Self> {
        let video = match ext {
            "mp3" | "wav" | "flac" | "m4a" | "aac" | "wma" | "ogg" | "oga" | "opus" | "aif"
            | "aiff" => false,
            "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "mpg" | "mpeg" | "3gp"
            | "m2ts" => true,
            _ => return None,
        };
        Some(Self {
            path: Arc::new(path.to_owned()),
            video,
            saved: Arc::new(Mutex::new(Settings {
                position: 0,
                volume: 0.75,
                muted: false,
            })),
        })
    }
}
#[derive(Clone, Copy, Default, PartialEq)]
struct Status {
    position: i64,
    duration: i64,
    playing: bool,
    seekable: bool,
}
enum Update {
    Progress(Status, Option<Arc<RenderImage>>),
    Wave(Arc<[f32]>),
    Failed,
}
enum Command {
    Play(bool),
    Seek(i64),
    Sound(f64, bool),
}

struct State {
    commands: mpsc::Sender<Command>,
    saved: Arc<Mutex<Settings>>,
    status: Option<Status>,
    image: Option<Arc<RenderImage>>,
    wave: Option<Arc<[f32]>>,
    failed: bool,
    drag: Option<(Track, f32)>,
}
#[derive(Clone, Copy, PartialEq)]
enum Track {
    Time,
    Wave,
    Volume,
}
impl State {
    fn start(media: Media, cx: &mut Context<Self>) -> Self {
        let (commands, input) = mpsc::channel();
        // 背压限制到一帧。标签切走时关闭通道，唤醒工作线程并释放播放器。
        let (tx, rx) = async_channel::bounded(1);
        let stop = rx.clone();
        cx.on_release(move |s, cx| {
            stop.close();
            if let Some(image) = s.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        let saved = media.saved.clone();
        let failed = std::thread::Builder::new()
            .name("media-preview".into())
            .spawn(move || {
                if let Err(e) = playback::run(media, input, &tx) {
                    log::debug!("media preview: {e}");
                    let _ = tx.send_blocking(Update::Failed);
                }
            })
            .is_err();
        cx.spawn(async move |weak, cx| {
            while let Ok(update) = rx.recv().await {
                if weak
                    .update(cx, |state, cx| {
                        match update {
                            Update::Progress(status, image) => {
                                state.saved.lock().position = status.position;
                                state.status = Some(status);
                                if let Some(image) = image {
                                    if let Some(old) = state.image.replace(image) {
                                        cx.drop_image(old, None);
                                    }
                                }
                            }
                            Update::Wave(wave) => state.wave = Some(wave),
                            Update::Failed => state.failed = true,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            commands,
            saved,
            status: None,
            image: None,
            wave: None,
            failed,
            drag: None,
        }
    }
    fn toggle(&self) {
        if let Some(s) = self.status {
            let _ = self.commands.send(Command::Play(!s.playing));
        }
    }
    fn sound(&self, volume: f64, muted: bool) {
        let mut saved = self.saved.lock();
        saved.volume = volume;
        saved.muted = muted;
        let _ = self.commands.send(Command::Sound(volume, muted));
    }
    fn change(&mut self, track: Track, fraction: f32, release: bool) {
        let f = fraction.clamp(0., 1.);
        self.drag = (!release).then_some((track, f));
        if track == Track::Volume {
            self.sound(f as f64, false);
        } else if release {
            if let Some(s) = self.status.as_mut().filter(|s| s.seekable) {
                s.position = (s.duration as f64 * f as f64).round() as i64;
                let _ = self.commands.send(Command::Seek(s.position));
            }
        }
    }
}

#[test]
fn media_detection_preserves_source_files_and_project_scope() -> std::io::Result<()> {
    use crate::{
        documents::{load, load_side},
        model::Preview,
    };
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    for ext in ["mp3", "wav", "flac", "m4a", "mov", "MP4", "webm", "mkv"] {
        let path = root.join(format!("clip.{ext}"));
        std::fs::write(&path, [0, 1, 2])?;
        assert!(matches!(load(&root, &path, 0, false)?, Preview::Media(_)));
        assert!(matches!(load_side(&root, &path, false)?, Preview::Media(_)));
        assert!(load(&root.join("other"), &path, 0, false).is_err());
    }
    assert!(Media::from_path(&root, "ts").is_none());
    Ok(())
}

#[test]
fn playback_commands_keep_drag_local_until_release_and_bound_volume() {
    let (commands, rx) = mpsc::channel();
    let mut state = State {
        commands,
        saved: Arc::new(Mutex::new(Settings {
            position: 0,
            volume: 0.75,
            muted: true,
        })),
        status: Some(Status {
            duration: 12 * TICKS,
            position: 0,
            seekable: true,
            playing: false,
        }),
        image: None,
        wave: None,
        failed: false,
        drag: None,
    };
    state.toggle();
    assert!(matches!(rx.try_recv(), Ok(Command::Play(true))));
    state.change(Track::Wave, 0.25, false);
    assert!(rx.try_recv().is_err());
    state.change(Track::Wave, 0.75, true);
    assert!(matches!(rx.try_recv(),Ok(Command::Seek(n)) if n==9*TICKS));
    assert!(state.drag.is_none());
    state.change(Track::Volume, 1.2, true);
    assert!(matches!(rx.try_recv(), Ok(Command::Sound(1., false))));
    assert!(!state.saved.lock().muted);
    state.status = Some(Status {
        playing: true,
        ..Default::default()
    });
    state.toggle();
    assert!(matches!(rx.try_recv(), Ok(Command::Play(false))));
    state.change(Track::Time, 0.4, true);
    assert!(rx.try_recv().is_err());
}
