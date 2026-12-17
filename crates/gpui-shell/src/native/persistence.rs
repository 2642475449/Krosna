use super::{
    style::{locale, Theme},
    Panel, Workbench,
};
use gpui::{Context, PathPromptOptions};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

impl Workbench {
    pub(super) fn hydrate(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.rows.clear();
        self.drag = None;
        self.hover = None;
        self.panel = Panel::Sessions;
        self.chrome = Default::default();
        self.theme = Theme::load(self.project.palette);
        self.tools.reset(self.theme, cx);
        self.tools.split = !self.project.preferences.unified_diff;
        self.refresh_chrome(cx);
        self.labels = locale(self.project.language);
        if let Err(e)=self.database.hide_recent(&self.project.root,false){self.failure=Some(e);}
        self.refresh_recent(cx);
        self.terminal_appearance(cx);
        if !self.project.dir.is_dir() {
            self.project.dir = self.project.root.clone();
        }
        self.navigate(self.project.dir.clone(), cx);
        let paths: BTreeSet<_> = self
            .project
            .model
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|t| t.path.clone())
            .collect();
        for path in paths {
            self.load_file(path, cx)
        }
        if self.failure.is_none() && self.project.is_new() {
            self.changed(cx);
        }
    }
    pub(super) fn pick(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.t("project").into()),
        });
        cx.spawn(async move |this, cx| {
            let result = paths.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.switch(path, cx)
                        }
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => this.failure = Some(e.to_string()),
                    Err(e) => this.failure = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn switch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.save_task = None;
        if !self.flush() {
            cx.notify();
            return;
        }
        let result = dunce::canonicalize(path)
            .and_then(|path| {
                if path.is_dir() {
                    Ok(path)
                } else {
                    Err(std::io::ErrorKind::NotADirectory.into())
                }
            })
            .map_err(|e| e.to_string())
            .and_then(|path| self.database.load(&path));
        match result {
            Ok(project) => {
                self.project = project;
                self.failure = None;
                self.hydrate(cx);
            }
            Err(e) => self.failure = Some(e),
        }
        cx.notify();
    }
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        // GPUI Task 被替换时取消旧定时器；切换项目与关闭时立即提交。
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.flush();
                cx.notify();
            });
        }));
        cx.notify();
    }
    pub(super) fn flush(&mut self) -> bool {
        if !self.dirty {
            return true;
        }
        match self.database.save(&mut self.project) {
            Ok(()) => {
                self.dirty = false;
                self.failure = None;
                true
            }
            Err(e) => {
                self.failure = Some(e);
                false
            }
        }
    }
}
impl Drop for Workbench {
    fn drop(&mut self) {
        if !self.flush() {
            eprintln!("GPUI_WORKSPACE_SAVE {:?}", self.failure);
        }
    }
}
