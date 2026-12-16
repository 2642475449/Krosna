//! 只有透明画布和工作区都就绪，网页才可以隐藏回退控件。
use std::sync::{Arc, Mutex};
use tauri::{Emitter, EventTarget};

#[derive(Clone, Default)]
pub struct Presentation(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    layout: Option<(u32, usize)>,
    clipped: usize,
    painted: Option<u32>,
}

pub enum Update {
    Layout(Option<u32>, usize),
    Clipped(usize),
    Painted(u32),
}

impl State {
    fn accept(&mut self, update: Update) -> Option<u32> {
        match update {
            Update::Layout(frame, epoch) => self.layout = frame.map(|id| (id, epoch)),
            Update::Clipped(epoch) => self.clipped = epoch,
            Update::Painted(id) => self.painted = Some(id),
        }
        // 同一裁剪区可跨帧复用。窗口尺寸不符时，只有画布绘制完成也不能交接。
        if self.layout == Some((self.painted?, self.clipped)) {
            self.painted.take()
        } else {
            None
        }
    }
}

impl Presentation {
    pub fn update(&self, window: &tauri::Window, update: Update) {
        let ready = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .accept(update);
        if let Some(id) = ready {
            if let Err(e) = window.emit_to(
                EventTarget::webview_window(window.label()),
                "gpui-presented",
                id,
            ) {
                eprintln!("GPUI frame notification: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{State, Update::*};

    #[test]
    fn overlay_alone_cannot_hide_controls_on_a_size_mismatch() {
        let mut state = State::default();
        assert_eq!(state.accept(Layout(None, 1)), None);
        assert_eq!(state.accept(Clipped(1)), None);
        assert_eq!(state.accept(Painted(8)), None);
        assert_eq!(state.accept(Layout(Some(8), 2)), None);
        assert_eq!(state.accept(Clipped(2)), Some(8));
        assert_eq!(state.accept(Layout(Some(8), 2)), None);
    }

    #[test]
    fn only_the_current_frame_with_an_applied_mask_can_be_acknowledged() {
        let mut state = State::default();
        assert_eq!(state.accept(Layout(Some(1), 1)), None);
        assert_eq!(state.accept(Painted(1)), None);
        assert_eq!(state.accept(Layout(Some(2), 2)), None);
        assert_eq!(state.accept(Clipped(1)), None);
        assert_eq!(state.accept(Clipped(2)), None);
        assert_eq!(state.accept(Painted(2)), Some(2));
        assert_eq!(state.accept(Painted(3)), None);
        assert_eq!(state.accept(Layout(Some(3), 2)), Some(3));
    }
}
