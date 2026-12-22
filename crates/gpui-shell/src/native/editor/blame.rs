use super::{control, Action, Context, Editor, PathBuf, Workbench};
use crate::git::line_blame::{self, Block, PatchKey};
use gpui::{AppContext, Task};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct State {
    pub(super) single: bool,
    line: Option<u64>,
    first: Option<u64>,
    block: Option<Block>,
    until: Option<Instant>,
    load: Option<Task<()>>,
    patch: Option<Task<()>>,
    patches: VecDeque<(PatchKey, Vec<String>)>,
}

impl State {
    pub(super) fn invalidate(&mut self) {
        self.line = None;
        self.first = None;
        self.block = None;
        self.until = None;
        self.load = None;
        self.patch = None;
    }

    // 同一块内移动光标时沿用正在进行的查询，完成时再取最新行。
    fn select(&mut self, line: Option<u64>, now: Instant) -> bool {
        if self.line == line && self.until.is_none_or(|end| now < end) {
            return false;
        }
        self.patch = None;
        let Some(row) = line else {
            self.invalidate();
            return false;
        };
        let first = line_blame::block_start(row);
        if self.first == Some(first) && self.until.is_none_or(|end| now < end) {
            self.line = line;
            return false;
        }
        self.invalidate();
        self.line = line;
        self.first = Some(first);
        true
    }

    fn finish(&mut self, block: Option<Block>) {
        let ttl = if block.is_some() { 60 } else { 3 };
        self.until = Some(Instant::now() + Duration::from_secs(ttl));
        self.block = block;
    }
}

impl Editor {
    fn blame_line(&self) -> Option<u64> {
        if self.dirty || self.read_only || self.closing || !self.blame.single || !self.bounds?.4 {
            return None;
        }
        self.position.map(|p| p.0)
    }

    fn publish_blame(&self) {
        let (Some(hwnd), Some(line)) = (self.hwnd, self.blame_line()) else {
            return;
        };
        let info = self
            .blame
            .block
            .as_ref()
            .and_then(|b| b.lookup(line))
            .map(|v| v.0);
        let _ = control(hwnd, Action::Blame { line, info });
    }

    pub(super) fn sync_blame(&mut self, epoch: usize, cx: &mut Context<Workbench>) {
        let Some(hwnd) = self.hwnd else { return };
        let line = self.blame_line();
        let previous = self.blame.line;
        if !self.blame.select(line, Instant::now()) {
            if previous != line && self.blame.block.is_some() {
                self.publish_blame();
            }
            return;
        }
        let Some(line) = line else { return };
        let path = self.path.clone();
        // 任务由该编辑器持有，切块、修改、隐藏或关闭都会取消旧回写。
        self.blame.load = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let file = path.clone();
            let block = cx
                .background_spawn(async move { line_blame::load(&file, line) })
                .await;
            let _ = this.update(cx, |this, _| {
                if this.epoch != epoch {
                    return;
                }
                let Some(ed) = this.editors.open.get_mut(&path) else {
                    return;
                };
                if ed.hwnd != Some(hwnd)
                    || ed.blame.first != Some(line_blame::block_start(line))
                    || ed.blame_line().is_none()
                {
                    return;
                }
                ed.blame.finish(block);
                ed.publish_blame();
            });
        }));
    }

    pub(super) fn commit_target(&self, hash: &str) -> Option<(PathBuf, String)> {
        let (info, root, path) = self.blame.block.as_ref()?.lookup(self.blame_line()?)?;
        (info.hash == hash).then(|| (root.into(), path))
    }

    fn patch_key(&self, line: u64, hash: &str) -> Option<PatchKey> {
        if self.blame_line()? != line {
            return None;
        }
        self.blame.block.as_ref()?.patch_key(line, hash)
    }

    pub(super) fn request_patch(
        &mut self,
        epoch: usize,
        line: u64,
        hash: String,
        cx: &mut Context<Workbench>,
    ) {
        let (Some(hwnd), Some(key)) = (self.hwnd, self.patch_key(line, &hash)) else {
            return;
        };
        if let Some((_, rows)) = self.blame.patches.iter().find(|(k, _)| k == &key) {
            let _ = control(
                hwnd,
                Action::BlamePatch {
                    line,
                    hash,
                    rows: rows.clone(),
                },
            );
            return;
        }
        let path = self.path.clone();
        self.blame.patch = Some(cx.spawn(async move |this, cx| {
            let (key, rows) = cx
                .background_spawn(async move {
                    let rows = line_blame::patch(&key).unwrap_or_default();
                    (key, rows)
                })
                .await;
            let _ = this.update(cx, |this, _| {
                if this.epoch != epoch {
                    return;
                }
                let Some(ed) = this.editors.open.get_mut(&path) else {
                    return;
                };
                if ed.hwnd != Some(hwnd) || ed.patch_key(line, &hash).as_ref() != Some(&key) {
                    return;
                }
                ed.blame.patches.push_front((key, rows.clone()));
                ed.blame.patches.truncate(16);
                let _ = control(hwnd, Action::BlamePatch { line, hash, rows });
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_share_pending_block_until_invalidated_or_expired() {
        let mut state = State::default();
        let now = Instant::now();
        assert!(state.select(Some(9), now));
        assert!(!state.select(Some(1024), now));
        assert_eq!(state.line, Some(1024));
        assert!(state.select(Some(1025), now));
        state.finish(None);
        assert!(!state.select(Some(1026), now));
        assert!(state.select(Some(1026), now + Duration::from_secs(4)));
        assert!(!state.select(None, now));
        assert_eq!(state.first, None);
        assert!(state.select(Some(1026), now));
        state.invalidate();
        assert!(state.select(Some(1026), now));
    }
}
