//! 共用终端事件通道。普通 PowerShell 的完成检测只解析显式 OSC 133 标记。
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Report {
    Activity(super::activity::Signal),
    Integration(bool),
    Finished(Duration, Option<i32>),
}

pub(super) struct Watcher {
    sender: async_channel::Sender<Report>,
    start: Option<Instant>,
    enabled: Option<bool>,
}

impl Watcher {
    pub(super) fn new(sender: async_channel::Sender<Report>) -> Self {
        Self {
            sender,
            start: None,
            enabled: None,
        }
    }

    pub(super) fn receive(&mut self, params: &[&[u8]], now: Instant) {
        match params {
            [b"133", b"A", b"krosna=1", mode, ..] => {
                let enabled = *mode == b"command-lifecycle=enabled";
                if self.enabled != Some(enabled) {
                    self.enabled = Some(enabled);
                    self.start = None;
                    let _ = self.sender.try_send(Report::Integration(enabled));
                }
            }
            [b"133", b"C", ..] if self.enabled == Some(true) => self.start = Some(now),
            [b"133", b"D", tail @ ..] => {
                let Some(start) = self.start.take() else {
                    return;
                };
                let exit = tail
                    .first()
                    .and_then(|v| std::str::from_utf8(v).ok())
                    .and_then(|s| s.parse().ok());
                let _ = self
                    .sender
                    .try_send(Report::Finished(now.saturating_duration_since(start), exit));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_pairs_explicit_markers_after_integration() {
        let (tx, rx) = async_channel::bounded(8);
        let mut watcher = Watcher::new(tx);
        let now = Instant::now();
        let start: &[&[u8]] = &[b"133", b"C"];
        let end: &[&[u8]] = &[b"133", b"D", b"7"];
        watcher.receive(start, now);
        watcher.receive(end, now);
        assert!(rx.is_empty());
        watcher.receive(
            &[b"133", b"A", b"krosna=1", b"command-lifecycle=enabled"],
            now,
        );
        assert_eq!(rx.try_recv(), Ok(Report::Integration(true)));
        watcher.receive(start, now);
        watcher.receive(end, now + Duration::from_secs(30));
        watcher.receive(end, now);
        assert_eq!(
            rx.try_recv(),
            Ok(Report::Finished(Duration::from_secs(30), Some(7)))
        );
        assert!(rx.is_empty());
        watcher.receive(start, now);
        watcher.receive(&[b"133", b"D", b""], now);
        assert_eq!(rx.try_recv(), Ok(Report::Finished(Duration::ZERO, None)));
    }
}
