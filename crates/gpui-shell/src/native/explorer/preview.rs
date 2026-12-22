use super::*;
use crate::model::Preview;
pub(crate) struct TreePreview {
    pub path: PathBuf,
    pub origin: usize,
    pub slow: bool,
    pub ready: Option<crate::model::Preview>,
    _read: gpui::Task<()>,
    _delay: gpui::Task<()>,
}

const FILE_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

impl Workbench {
    // 仅文件树的单击走预加载。原标签保留自己的路径和编辑器，防止误把输入传给新文件。
    pub(crate) fn tree_preview(&mut self, path: PathBuf, temporary: bool, cx: &mut Context<Self>) {
        let m = &self.project.model;
        let pane = m.pane(m.active);
        let origin = pane.tab().id;
        if self
            .chrome
            .files
            .pending
            .as_ref()
            .is_some_and(|p| p.path == path && p.origin == origin)
        {
            if !temporary {
                // 双击立即固定，随后点击其他文件也不能取消这次打开。
                self.show_file(path.clone(), true, cx);
                self.project.model.keep_file(&path);
            }
            return;
        }
        if !temporary
            || pane.tab().path.is_none()
            || pane.tabs.iter().any(|t| t.path.as_ref() == Some(&path))
        {
            self.show_file(path, temporary, cx);
            return;
        }
        let root = self.editor_file_root(&path);
        let markdown = self.project.preferences.display.markdown_source;
        let renderer = cx.svg_renderer();
        let source = path.clone();
        let epoch = self.epoch;
        let job = cx.background_spawn(async move {
            let mut preview = crate::documents::load(&root, &source, 0, markdown)
                .unwrap_or_else(|e| Preview::Error(e.to_string()));
            if let Preview::Image(pic) = &mut preview {
                if let (Some(image), None) = (&pic.image, &pic.rendered) {
                    pic.rendered = image.to_image_data(renderer).ok();
                    if pic.rendered.is_none() {
                        pic.image = None;
                    }
                }
            }
            preview
        });
        let target = path.clone();
        let read = cx.spawn(async move |this, cx| {
            let ready = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                if let Some(p) = this
                    .chrome
                    .files
                    .pending
                    .as_mut()
                    .filter(|p| p.origin == origin && p.path == target)
                {
                    p.ready = Some(ready);
                    cx.notify();
                }
            });
        });
        let delay = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FILE_DELAY).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = &mut this.chrome.files.pending {
                    p.slow = true;
                    cx.notify();
                }
            });
        });
        // 替换时取消上一轮回调和延迟提示。
        self.chrome.files.pending = Some(TreePreview {
            path,
            origin,
            slow: false,
            ready: None,
            _read: read,
            _delay: delay,
        });
        cx.notify();
    }

    pub(crate) fn advance_tree_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.chrome.files.pending else {
            return;
        };
        let m = &self.project.model;
        if m.pane(m.active).tab().id != p.origin || self.editors.exit.is_some() {
            self.chrome.files.pending = None;
            return;
        }
        let Some(ready) = &p.ready else { return };
        if matches!(ready, Preview::NativeText | Preview::Text(_)) {
            let path = p.path.clone();
            self.mount_file(path.clone(), 1, w, cx);
            if self
                .editors
                .open
                .get(&path)
                .is_some_and(|ed| ed.hwnd.is_none() && ed.error.is_none())
            {
                return;
            }
        }
        let Some(TreePreview {
            path,
            ready: Some(ready),
            ..
        }) = self.chrome.files.pending.take()
        else {
            return;
        };
        self.chrome.docks.focus = None;
        self.tools.inline_diff = false;
        self.tools.commit_focus = false;
        let m = &mut self.project.model;
        let replaced =
            m.pane(m.active)
                .tabs
                .iter()
                .find(|t| t.temporary)
                .and_then(|tab| match &tab.preview {
                    Preview::Image(pic) => pic.rendered.clone(),
                    _ => None,
                });
        if m.preview_file(path.clone()) {
            if let Some(image) = replaced {
                cx.drop_image(image, Some(w));
            }
            if let Some(pane) = m.panes.iter_mut().find(|p| p.id == m.active) {
                pane.tabs[pane.selected].preview = ready;
            }
            self.watch_files(cx);
        }
        self.changed(cx);
    }

    pub(crate) fn sync_file_wait(&mut self, cx: &mut Context<Self>) {
        let mut pending = Vec::new();
        for pane in &self.project.model.panes {
            let tab = pane.tab();
            if matches!(tab.preview, Preview::Loading)
                || (matches!(tab.preview, Preview::NativeText | Preview::Text(_))
                    && tab
                        .path
                        .as_ref()
                        .and_then(|p| self.editors.open.get(p))
                        .is_some_and(|ed| ed.hwnd.is_none() && ed.error.is_none()))
            {
                pending.push(tab.id);
            }
        }
        let waiting = &mut self.chrome.files.waiting;
        waiting.retain(|id, _| pending.contains(id));
        for id in pending {
            waiting.entry(id).or_insert_with(|| {
                let timer = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(FILE_DELAY).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some((_, slow)) = this.chrome.files.waiting.get_mut(&id) {
                            *slow = true;
                            cx.notify();
                        }
                    });
                });
                (timer, false)
            });
        }
    }

    pub(crate) fn file_wait_label(&self, id: usize) -> Option<String> {
        self.chrome
            .files
            .waiting
            .get(&id)
            .is_some_and(|(_, slow)| *slow)
            .then(|| self.t("loading"))
    }
}
