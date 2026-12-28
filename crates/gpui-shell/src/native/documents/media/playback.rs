use super::{video::Video, waveform, Command, Media, Status, Update, TICKS};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{Error, Result, HSTRING},
    Foundation::{TimeSpan, TypedEventHandler},
    Media::{
        Core::MediaSource,
        Playback::{MediaPlaybackState, MediaPlayer},
    },
    Storage::StorageFile,
    Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
};

struct Player(MediaPlayer);
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.Pause();
        let _ = self.0.Close();
    }
}

pub(super) fn run(
    media: Media,
    commands: mpsc::Receiver<Command>,
    tx: &async_channel::Sender<Update>,
) -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _apartment = super::super::Apartment;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(media.path.as_path()))?.get()?;
    if tx.is_closed() {
        return Ok(());
    }
    let source = MediaSource::CreateFromStorageFile(&file)?;
    let owner = Player(MediaPlayer::new()?);
    let player = &owner.0;
    player.SetAutoPlay(false)?;
    player.CommandManager()?.SetIsEnabled(false)?;
    let saved = *media.saved.lock();
    player.SetVolume(saved.volume)?;
    player.SetIsMuted(saved.muted)?;
    let session = player.PlaybackSession()?;
    let failed = Arc::new(AtomicBool::new(false));
    let ended = Arc::new(AtomicBool::new(false));
    let opened = Arc::new(AtomicBool::new(false));
    let frame = Arc::new(AtomicBool::new(false));
    // 系统回调只发信号，绘制、读取播放位置和关闭播放器在此线程串行完成。
    let flag = failed.clone();
    player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        Ok(())
    }))?;
    let flag = ended.clone();
    player.MediaEnded(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        Ok(())
    }))?;
    let flag = opened.clone();
    player.MediaOpened(&TypedEventHandler::new(move |_, _| {
        flag.store(true, Ordering::Release);
        Ok(())
    }))?;
    if media.video {
        player.SetIsVideoFrameServerEnabled(true)?;
        let flag = frame.clone();
        player.VideoFrameAvailable(&TypedEventHandler::new(move |_, _| {
            flag.store(true, Ordering::Release);
            Ok(())
        }))?;
    }
    player.SetSource(&source)?;
    let start = Instant::now();
    let mut video = None;
    let mut ready = false;
    let mut last = None;
    let mut last_frame = None;
    let mut done = false;
    let mut retry = 0;
    loop {
        if tx.is_closed() {
            return Ok(());
        }
        if failed.load(Ordering::Acquire) || (!ready && start.elapsed() > Duration::from_secs(15)) {
            return Err(Error::empty());
        }
        if opened.load(Ordering::Acquire) {
            let duration = session.NaturalDuration()?.Duration.max(0);
            let seekable = session.CanSeek()? && duration > 0;
            if !ready {
                if seekable && saved.position > 0 && saved.position < duration {
                    session.SetPosition(TimeSpan {
                        Duration: saved.position,
                    })?;
                }
                if !media.video && (1..=TICKS * 900).contains(&duration) {
                    let path = media.path.clone();
                    let sender = tx.clone();
                    let _ =
                        std::thread::Builder::new()
                            .name("media-wave".into())
                            .spawn(move || {
                                let _ = waveform::load(&path, duration, &sender);
                            });
                }
                ready = true;
            }
            if media.video && video.is_none() {
                let (width, height) = (session.NaturalVideoWidth()?, session.NaturalVideoHeight()?);
                if width > 0 && height > 0 {
                    video = Some(Video::new(width, height)?);
                } else if start.elapsed() > Duration::from_secs(4) {
                    return Err(Error::empty());
                }
            }
            if ended.swap(false, Ordering::AcqRel) {
                done = true;
                player.Pause()?;
            }
            let playing = session.PlaybackState()? == MediaPlaybackState::Playing;
            let pos = if done {
                duration
            } else {
                session.Position()?.Duration.max(0)
            };
            let status = Status {
                position: pos,
                duration,
                playing,
                seekable,
            };
            let mut image = None;
            if let Some(v) = &video {
                let elapsed = last_frame
                    .map(|t: Instant| t.elapsed())
                    .unwrap_or(Duration::MAX);
                if elapsed >= Duration::from_millis(30)
                    && (frame.swap(false, Ordering::AcqRel) || last_frame.is_none())
                {
                    match v.frame(player) {
                        Ok(pic) => {
                            image = Some(pic);
                            last_frame = Some(Instant::now());
                            retry = 0;
                        }
                        Err(_) if retry < 20 => {
                            retry += 1;
                            frame.store(true, Ordering::Release);
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
            // 解码轮询不触发额外重绘。视频按新帧更新，暂停和跳转仍立即同步。
            if image.is_some()
                || last.is_none_or(|old: Status| {
                    status != old
                        && (!media.video
                            || !playing
                            || !old.playing
                            || old.position.abs_diff(pos) >= (TICKS / 5) as u64)
                })
            {
                if tx.send_blocking(Update::Progress(status, image)).is_err() {
                    return Ok(());
                }
                last = Some(status);
            }
        }
        let interval = if media.video
            && (!ready || last.is_some_and(|s| s.playing) || frame.load(Ordering::Relaxed))
        {
            12
        } else {
            90
        };
        match commands.recv_timeout(Duration::from_millis(interval)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Ok(Command::Play(true)) => {
                if done {
                    session.SetPosition(TimeSpan { Duration: 0 })?;
                    done = false;
                }
                player.Play()?;
            }
            Ok(Command::Play(false)) => player.Pause()?,
            Ok(Command::Seek(pos)) => {
                if let Some(status) = last.filter(|s| s.seekable) {
                    done = false;
                    session.SetPosition(TimeSpan {
                        Duration: pos.clamp(0, status.duration),
                    })?;
                }
            }
            Ok(Command::Sound(volume, muted)) => {
                player.SetIsMuted(muted)?;
                player.SetVolume(volume)?;
            }
        }
    }
}
