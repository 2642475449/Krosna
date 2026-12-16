//! 录音工作窗口只提供状态和当前主题。悬浮窗与工作台窗口有独立的生命周期。
use parking_lot::Mutex;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VoicePhase {
    RequestingPermission,
    Recording,
    Transcribing,
    Error,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceFrame {
    pub phase: VoicePhase,
    pub level: f32,
    pub elapsed_ms: u64,
    pub status: String,
    pub live_text: String,
    pub reduced_motion: bool,
    pub background: u32,
    pub border: u32,
    pub foreground: u32,
    pub accent: u32,
}

pub struct VoicePresentation {
    pub center: (i32, i32),
    pub frame: VoiceFrame,
}

pub struct NativeVoiceOverlay {
    center: Mutex<Option<(i32, i32)>>,
    present: Box<dyn Fn(Option<VoicePresentation>) -> bool + Send + Sync>,
}

impl NativeVoiceOverlay {
    pub fn new(
        present: impl Fn(Option<VoicePresentation>) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            center: Mutex::new(None),
            present: Box::new(present),
        }
    }

    pub(crate) fn show(
        &self,
        frame: VoiceFrame,
        locate: impl FnOnce() -> Result<(i32, i32), String>,
    ) -> Result<(), String> {
        if !frame.level.is_finite()
            || !(0.0..=1.0).contains(&frame.level)
            || frame.status.len() > 2048
            || frame.live_text.len() > 2048
            || [
                frame.background,
                frame.border,
                frame.foreground,
                frame.accent,
            ]
            .iter()
            .any(|color| *color > 0xffffff)
        {
            return Err("Invalid voice overlay frame".into());
        }
        // 一次录音固定一块屏幕，重新开始时跟随新的前台窗口。
        let cached = *self.center.lock();
        let center = match cached {
            Some(center) => center,
            None => locate()?,
        };
        if !(self.present)(Some(VoicePresentation { center, frame })) {
            return Err("Native voice overlay unavailable".into());
        }
        *self.center.lock() = Some(center);
        Ok(())
    }

    pub(crate) fn hide(&self) {
        *self.center.lock() = None;
        (self.present)(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn recording() -> VoiceFrame {
        VoiceFrame {
            phase: VoicePhase::Recording,
            level: 0.6,
            elapsed_ms: 123,
            status: String::new(),
            live_text: "你好".into(),
            reduced_motion: false,
            background: 1,
            border: 2,
            foreground: 3,
            accent: 4,
        }
    }

    #[test]
    fn recording_tracks_one_monitor_until_hidden() -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let overlay =
            NativeVoiceOverlay::new(move |frame| tx.send(frame.map(|p| p.center)).is_ok());
        overlay.show(recording(), || Ok((-960, 820)))?;
        overlay.show(recording(), || Err("monitor changed".into()))?;
        overlay.hide();
        overlay.show(recording(), || Ok((123, 456)))?;
        assert_eq!(
            rx.try_iter().collect::<Vec<_>>(),
            [Some((-960, 820)), Some((-960, 820)), None, Some((123, 456))]
        );
        drop(rx);
        assert!(overlay.show(recording(), || Ok((0, 0))).is_err());
        Ok(())
    }

    #[test]
    fn invalid_frames_never_reach_the_renderer() {
        let overlay = NativeVoiceOverlay::new(|_| panic!("unexpected presentation"));
        let mut frame = recording();
        frame.live_text = "x".repeat(2049);
        assert!(overlay.show(frame, || Ok((0, 0))).is_err());
        let mut frame = recording();
        frame.level = f32::NAN;
        assert!(overlay.show(frame, || Ok((0, 0))).is_err());
        assert!(serde_json::from_str::<VoicePhase>("\"idle\"").is_err());
        assert!(serde_json::from_str::<VoicePhase>("\"done\"").is_err());
    }
}
