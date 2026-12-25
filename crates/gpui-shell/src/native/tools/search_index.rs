use super::*;
use crate::{
    database::search_index::{SearchIndexStorageSettings, DEFAULT_SEARCH_INDEX_QUOTA_BYTES},
    search_index::{
        self, format_bytes, IndexJob, IndexState, ProjectSearchIndexStatus,
        SearchIndexStorageStatus, BYTES_PER_GIB,
    },
    shell::symbol,
    ui::{self, button_state, tokens, ButtonVariant, ControlSize, Toast},
};
use chrono::{Local, TimeZone};
use gpui::{FontWeight, Rgba, Task};
use std::{path::PathBuf, time::Duration};

pub(crate) struct SearchIndexState {
    pub(crate) quota: Entity<Input>,
    status: Option<ProjectSearchIndexStatus>,
    storage: Option<SearchIndexStorageStatus>,
    loading: bool,
    load_error: bool,
    saving: bool,
    storage_loading: bool,
    storage_saving: bool,
    clearing: bool,
    deleting: bool,
    job: Option<IndexJob>,
    poll_task: Option<Task<()>>,
    loaded_once: bool,
    revision: u64,
}

impl SearchIndexState {
    pub(crate) fn new(theme: Theme, cx: &mut Context<Workbench>) -> Self {
        let quota = cx.new(|cx| {
            let mut v = Input::new(theme, "", cx);
            v.borderless = true;
            v.height = Some(28.);
            v.font_size = 13.;
            v.set("5.00", cx);
            v
        });
        Self {
            quota,
            status: None,
            storage: None,
            loading: false,
            load_error: false,
            saving: false,
            storage_loading: false,
            storage_saving: false,
            clearing: false,
            deleting: false,
            job: None,
            poll_task: None,
            loaded_once: false,
            revision: 0,
        }
    }

    pub(crate) fn cancel_job(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.poll_task = None;
    }

    fn active_build(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(ProjectSearchIndexStatus::is_active)
    }

    fn quota_text(bytes: u64) -> String {
        format!("{:.2}", bytes as f64 / BYTES_PER_GIB)
    }
}

fn format_timestamp(ms: u64) -> String {
    Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map(|dt| dt.format("%Y/%m/%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn parse_quota_bytes(text: &str) -> Option<u64> {
    let value: f64 = text.trim().parse().ok()?;
    if !value.is_finite() || !(0.25..=1024.0).contains(&value) {
        return None;
    }
    Some((value * BYTES_PER_GIB).round() as u64)
}

fn status_badge_colors(t: Theme, state: &IndexState, load_error: bool) -> (Rgba, Rgba, Rgba) {
    let accent = if load_error {
        t.yellow
    } else {
        match state {
            IndexState::Ready => t.green,
            IndexState::Preflight | IndexState::Building => t.accent,
            IndexState::Paused | IndexState::Unsupported => t.yellow,
            IndexState::Failed => t.danger,
            IndexState::Disabled => t.muted,
        }
    };
    let bg = Rgba { a: 0.14, ..accent };
    let border = Rgba { a: 0.35, ..accent };
    // 浅色主题下对绿/黄等亮语义色适当加深以保证 ≥4.5:1 文字对比度。
    let fg = if t.is_light() {
        ui::mix_color(accent, t.text, 0.50)
    } else {
        ui::mix_color(accent, t.text, 0.25)
    };
    (bg, border, fg)
}

fn loading_icon(size: f32, color: Rgba) -> impl IntoElement {
    ui::rotating_icon(
        gpui::svg()
            .data(include_bytes!("../voice/loading.svg").as_slice())
            .size(px(size))
            .text_color(color),
    )
}

impl Workbench {
    pub(super) fn si_text(&self, key: &str) -> String {
        label(&self.labels["prefs"]["searchIndex"][key])
    }

    pub(crate) fn current_search_index_storage(&self) -> Result<SearchIndexStorageSettings, String> {
        self.database.load_search_index_storage()
    }

    pub(crate) fn load_search_index(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.loading && self.tools.search_index.storage_loading {
            return;
        }
        let storage_settings = match self.current_search_index_storage() {
            Ok(s) => s,
            Err(err) => {
                let msg = self.si_text("storageLoadFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let cache_root = match search_index::resolve_cache_root(&storage_settings) {
            Ok(root) => root,
            Err(err) => {
                let msg = self.si_text("storageLoadFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let project_path = self.project.root.clone();
        let key = search_index::project_key(&project_path);
        let enabled = self
            .database
            .load_project_search_index_enabled(&key)
            .unwrap_or(false);
        let quota_bytes = storage_settings.quota_bytes;
        let epoch = self.epoch;
        let revision = self.tools.search_index.revision.wrapping_add(1);
        self.tools.search_index.revision = revision;
        self.tools.search_index.storage_loading = true;
        self.tools.search_index.load_error = false;

        let active_job_status = self.tools.search_index.job.as_ref().map(IndexJob::snapshot);
        if active_job_status.is_none() {
            self.tools.search_index.loading = true;
        }

        let root_for_storage = cache_root.clone();
        let project_for_status = project_path.clone();
        let task = cx.background_spawn(async move {
            let storage = search_index::storage_status(&root_for_storage, quota_bytes);
            let status = if let Some(active) = active_job_status {
                active
            } else if enabled {
                search_index::load_ready_status(&cache_root, &project_for_status, true)
                    .unwrap_or_else(|| ProjectSearchIndexStatus {
                        enabled: true,
                        ..ProjectSearchIndexStatus::disabled(&project_for_status)
                    })
            } else {
                ProjectSearchIndexStatus::disabled(&project_for_status)
            };
            (storage, status)
        });

        cx.spawn(async move |this, cx| {
            let (storage, status) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || this.tools.search_index.revision != revision {
                    return;
                }
                let state = &mut this.tools.search_index;
                state.loading = false;
                state.storage_loading = false;
                state.loaded_once = true;
                let quota_text = SearchIndexState::quota_text(storage.quota_bytes);
                state.quota.update(cx, |input, cx| {
                    input.set(&quota_text, cx);
                    cx.notify();
                });
                state.storage = Some(storage);
                if state.job.is_none() {
                    state.status = Some(status);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn refresh_search_index_storage(&mut self, cx: &mut Context<Self>) {
        let Ok(settings) = self.current_search_index_storage() else {
            return;
        };
        let Ok(cache_root) = search_index::resolve_cache_root(&settings) else {
            return;
        };
        let quota_bytes = settings.quota_bytes;
        let epoch = self.epoch;
        let task =
            cx.background_spawn(async move { search_index::storage_status(&cache_root, quota_bytes) });
        cx.spawn(async move |this, cx| {
            let storage = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                let quota_text = SearchIndexState::quota_text(storage.quota_bytes);
                this.tools.search_index.quota.update(cx, |input, cx| {
                    input.set(&quota_text, cx);
                    cx.notify();
                });
                this.tools.search_index.storage = Some(storage);
                this.tools.search_index.storage_loading = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn start_project_index_build(&mut self, cx: &mut Context<Self>) {
        let Ok(settings) = self.current_search_index_storage() else {
            return;
        };
        let Ok(cache_root) = search_index::resolve_cache_root(&settings) else {
            return;
        };
        self.tools.search_index.cancel_job();
        let project_path = self.project.root.clone();
        let job = IndexJob::new(&project_path);
        self.tools.search_index.status = Some(job.snapshot());
        self.tools.search_index.load_error = false;
        self.tools.search_index.job = Some(job.clone());
        let epoch = self.epoch;
        let quota_bytes = settings.quota_bytes;

        let poll_job = job.clone();
        self.tools.search_index.poll_task = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let snap = poll_job.snapshot();
            let done = !matches!(
                snap.state,
                IndexState::Preflight | IndexState::Building | IndexState::Paused
            );
            let alive = this
                .update(cx, |this, cx| {
                    if this.epoch != epoch {
                        return false;
                    }
                    this.tools.search_index.status = Some(snap);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !alive || done {
                break;
            }
        }));

        let worker_job = job.clone();
        let task = cx.background_spawn(async move {
            search_index::build_project_index(&cache_root, &project_path, quota_bytes, &worker_job)
        });
        cx.spawn(async move |this, cx| {
            let final_status = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                let is_current = this
                    .tools
                    .search_index
                    .job
                    .as_ref()
                    .is_some_and(|j| std::sync::Arc::ptr_eq(&j.cancel, &job.cancel));
                if !is_current {
                    return;
                }
                this.tools.search_index.job = None;
                this.tools.search_index.poll_task = None;
                if final_status.state != IndexState::Disabled {
                    this.tools.search_index.status = Some(final_status);
                }
                this.refresh_search_index_storage(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn set_search_index_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.tools.search_index.saving || self.tools.search_index.loading {
            return;
        }
        let key = search_index::project_key(&self.project.root);
        self.tools.search_index.saving = true;
        if let Err(err) = self
            .database
            .save_project_search_index_enabled(&key, enabled)
        {
            self.tools.search_index.saving = false;
            let msg = self.si_text("saveFailed").replace("{{error}}", &err);
            self.toast(Toast::Error, msg, cx);
            cx.notify();
            return;
        }
        self.tools.search_index.saving = false;
        self.tools.search_index.load_error = false;
        if enabled {
            self.toast(Toast::Success, self.si_text("enabledSuccess"), cx);
            self.start_project_index_build(cx);
        } else {
            self.tools.search_index.cancel_job();
            self.tools.search_index.status =
                Some(ProjectSearchIndexStatus::disabled(&self.project.root));
            self.toast(Toast::Success, self.si_text("disabledSuccess"), cx);
            cx.notify();
        }
    }

    fn rebuild_search_index(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.active_build() {
            return;
        }
        self.toast(Toast::Success, self.si_text("rebuildStarted"), cx);
        self.start_project_index_build(cx);
    }

    fn toggle_pause_search_index(&mut self, cx: &mut Context<Self>) {
        let Some(job) = &self.tools.search_index.job else {
            return;
        };
        let currently_paused = self
            .tools
            .search_index
            .status
            .as_ref()
            .is_some_and(|s| s.state == IndexState::Paused);
        let next = job.set_paused(!currently_paused);
        let toast_key = if next.state == IndexState::Paused {
            "pausedSuccess"
        } else {
            "resumedSuccess"
        };
        self.tools.search_index.status = Some(next);
        self.toast(Toast::Success, self.si_text(toast_key), cx);
        cx.notify();
    }

    fn confirm_delete_project_index(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.active_build() || self.tools.search_index.deleting {
            return;
        }
        let title = self.si_text("deleteConfirmTitle");
        let desc = self.si_text("deleteConfirmDescription");
        let cancel = self.t("cancel");
        let ok = self.si_text("deleteIndex");
        let epoch = self.epoch;
        self.show_confirm(
            title,
            Some(desc),
            cancel,
            ok,
            crate::confirm::ConfirmTone::Danger,
            move |this, _, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.delete_current_project_index(cx);
            },
            cx,
        );
    }

    fn delete_current_project_index(&mut self, cx: &mut Context<Self>) {
        let Ok(settings) = self.current_search_index_storage() else {
            return;
        };
        let Ok(cache_root) = search_index::resolve_cache_root(&settings) else {
            return;
        };
        let key = search_index::project_key(&self.project.root);
        if let Err(err) = self.database.save_project_search_index_enabled(&key, false) {
            let msg = self.si_text("deleteFailed").replace("{{error}}", &err);
            self.toast(Toast::Error, msg, cx);
            return;
        }
        self.tools.search_index.cancel_job();
        self.tools.search_index.deleting = true;
        let epoch = self.epoch;
        let project_path = self.project.root.clone();
        let quota_bytes = settings.quota_bytes;
        let task = cx.background_spawn(async move {
            search_index::delete_project_index(&cache_root, &key)?;
            Ok::<_, String>(search_index::storage_status(&cache_root, quota_bytes))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.search_index.deleting = false;
                match res {
                    Ok(storage) => {
                        this.tools.search_index.storage = Some(storage);
                        this.tools.search_index.status =
                            Some(ProjectSearchIndexStatus::disabled(&project_path));
                        this.toast(Toast::Success, this.si_text("deleteSuccess"), cx);
                    }
                    Err(err) => {
                        let msg = this.si_text("deleteFailed").replace("{{error}}", &err);
                        this.toast(Toast::Error, msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose_search_index_folder(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.storage_saving || self.tools.search_index.active_build() {
            return;
        }
        let epoch = self.epoch;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.si_text("chooseStorageFolder").into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picker.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                if let Ok(Ok(Some(paths))) = picked {
                    if let Some(dir) = paths.first() {
                        let next_root = search_index::selected_cache_root(dir);
                        this.apply_search_index_cache_root(next_root, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn apply_search_index_cache_root(&mut self, next_root: PathBuf, cx: &mut Context<Self>) {
        let current = match self.current_search_index_storage() {
            Ok(s) => s,
            Err(err) => {
                let msg = self.si_text("storageSaveFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let old_root = match search_index::resolve_cache_root(&current) {
            Ok(r) => r,
            Err(err) => {
                let msg = self.si_text("storageSaveFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let quota_bytes = parse_quota_bytes(&self.tools.search_index.quota.read(cx).text())
            .unwrap_or(current.quota_bytes);
        self.tools.search_index.storage_saving = true;
        let epoch = self.epoch;
        let dest = next_root.clone();
        let task = cx.background_spawn(async move {
            search_index::relocate_index_root(&old_root, &dest)?;
            Ok::<_, String>(search_index::storage_status(&dest, quota_bytes))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.search_index.storage_saving = false;
                match res {
                    Ok(storage) => {
                        let updated = SearchIndexStorageSettings {
                            cache_root: Some(storage.cache_root.clone()),
                            quota_bytes,
                        };
                        if let Err(err) = this.database.save_search_index_storage(&updated) {
                            let msg = this.si_text("storageSaveFailed").replace("{{error}}", &err);
                            this.toast(Toast::Error, msg, cx);
                        } else {
                            let quota_text = SearchIndexState::quota_text(quota_bytes);
                            this.tools.search_index.quota.update(cx, |input, cx| {
                                input.set(&quota_text, cx);
                                cx.notify();
                            });
                            this.tools.search_index.storage = Some(storage);
                            this.toast(Toast::Success, this.si_text("storageMoved"), cx);
                        }
                    }
                    Err(err) => {
                        let msg = this.si_text("storageSaveFailed").replace("{{error}}", &err);
                        this.toast(Toast::Error, msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_search_index_quota(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.storage_saving || self.tools.search_index.active_build() {
            return;
        }
        let current = match self.current_search_index_storage() {
            Ok(s) => s,
            Err(err) => {
                let msg = self.si_text("storageSaveFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let text = self.tools.search_index.quota.read(cx).text();
        let quota_bytes = parse_quota_bytes(&text).unwrap_or(DEFAULT_SEARCH_INDEX_QUOTA_BYTES);
        let cache_root = match search_index::resolve_cache_root(&current) {
            Ok(r) => r,
            Err(err) => {
                let msg = self.si_text("storageSaveFailed").replace("{{error}}", &err);
                self.toast(Toast::Error, msg, cx);
                return;
            }
        };
        let updated = SearchIndexStorageSettings {
            cache_root: current.cache_root.clone(),
            quota_bytes,
        };
        if let Err(err) = self.database.save_search_index_storage(&updated) {
            let msg = self.si_text("storageSaveFailed").replace("{{error}}", &err);
            self.toast(Toast::Error, msg, cx);
            return;
        }
        self.tools.search_index.storage_saving = true;
        let epoch = self.epoch;
        let task = cx.background_spawn(async move {
            let _ = search_index::enforce_storage_quota(&cache_root, quota_bytes, None);
            search_index::storage_status(&cache_root, quota_bytes)
        });
        cx.spawn(async move |this, cx| {
            let storage = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.search_index.storage_saving = false;
                let quota_text = SearchIndexState::quota_text(storage.quota_bytes);
                this.tools.search_index.quota.update(cx, |input, cx| {
                    input.set(&quota_text, cx);
                    cx.notify();
                });
                this.tools.search_index.storage = Some(storage);
                this.toast(Toast::Success, this.si_text("quotaSaved"), cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn confirm_clear_search_index_cache(&mut self, cx: &mut Context<Self>) {
        if self.tools.search_index.storage_loading
            || self.tools.search_index.storage_saving
            || self.tools.search_index.active_build()
            || self.tools.search_index.clearing
        {
            return;
        }
        let title = self.si_text("clearCacheConfirmTitle");
        let desc = self.si_text("clearCacheConfirmDescription");
        let cancel = self.t("cancel");
        let ok = self.si_text("clearCache");
        let epoch = self.epoch;
        self.show_confirm(
            title,
            Some(desc),
            cancel,
            ok,
            crate::confirm::ConfirmTone::Danger,
            move |this, _, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.clear_search_index_cache(cx);
            },
            cx,
        );
    }

    fn clear_search_index_cache(&mut self, cx: &mut Context<Self>) {
        let Ok(settings) = self.current_search_index_storage() else {
            return;
        };
        let Ok(cache_root) = search_index::resolve_cache_root(&settings) else {
            return;
        };
        self.tools.search_index.cancel_job();
        self.tools.search_index.clearing = true;
        let epoch = self.epoch;
        let project_path = self.project.root.clone();
        let key = search_index::project_key(&project_path);
        let enabled = self
            .database
            .load_project_search_index_enabled(&key)
            .unwrap_or(false);
        let quota_bytes = settings.quota_bytes;
        let task = cx.background_spawn(async move {
            search_index::clear_cache(&cache_root)?;
            Ok::<_, String>(search_index::storage_status(&cache_root, quota_bytes))
        });
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch {
                    return;
                }
                this.tools.search_index.clearing = false;
                match res {
                    Ok(storage) => {
                        this.tools.search_index.storage = Some(storage);
                        this.tools.search_index.status = Some(ProjectSearchIndexStatus {
                            enabled,
                            ..ProjectSearchIndexStatus::disabled(&project_path)
                        });
                        this.toast(Toast::Success, this.si_text("cacheCleared"), cx);
                    }
                    Err(err) => {
                        let msg = this.si_text("clearFailed").replace("{{error}}", &err);
                        this.toast(Toast::Error, msg, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn search_index_page(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let state = &self.tools.search_index;
        let status = state.status.as_ref();
        let enabled = status.is_some_and(|s| s.enabled);
        let active_build = state.active_build();
        let paused = status.is_some_and(|s| s.state == IndexState::Paused);
        let busy_toggle = state.loading || state.saving;

        let tag_label = if state.loading {
            Some((self.si_text("loading"), IndexState::Disabled, false))
        } else if state.load_error {
            Some((self.si_text("statusUnavailable"), IndexState::Disabled, true))
        } else {
            match status.map(|s| &s.state) {
                Some(IndexState::Preflight) => {
                    Some((self.si_text("preflight"), IndexState::Preflight, false))
                }
                Some(IndexState::Building) => {
                    Some((self.si_text("building"), IndexState::Building, false))
                }
                Some(IndexState::Paused) => {
                    Some((self.si_text("paused"), IndexState::Paused, false))
                }
                Some(IndexState::Ready) if enabled => {
                    Some((self.si_text("ready"), IndexState::Ready, false))
                }
                Some(IndexState::Failed) => {
                    Some((self.si_text("failed"), IndexState::Failed, false))
                }
                Some(IndexState::Unsupported) => {
                    Some((self.si_text("unsupported"), IndexState::Unsupported, false))
                }
                _ => Some((self.si_text("available"), IndexState::Disabled, false)),
            }
        };

        let description = if !enabled {
            self.si_text("instantSearchDescription")
        } else {
            match status.map(|s| &s.state) {
                Some(IndexState::Preflight) => self.si_text("preflightDescription"),
                Some(IndexState::Building) => self.si_text("buildingDescription"),
                Some(IndexState::Paused) => self.si_text("pausedDescription"),
                Some(IndexState::Ready) => self.si_text("readyDescription"),
                Some(IndexState::Unsupported) => self.si_text("unsupportedDescription"),
                Some(IndexState::Failed) => {
                    let err = status
                        .and_then(|s| s.error.as_deref())
                        .unwrap_or("Unknown error");
                    self.si_text("failedDescription").replace("{{error}}", err)
                }
                _ => self.si_text("instantSearchDescription"),
            }
        };

        let title_with_tag = ui::row()
            .flex_wrap()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(tokens::TEXT_BODY))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(self.si_text("instantSearchTitle")),
            )
            .when_some(tag_label, |d, (text, st, err)| {
                let (bg, border, fg) = status_badge_colors(t, &st, err);
                d.child(
                    div()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .text_size(px(tokens::TEXT_MICRO))
                        .text_color(fg)
                        .child(text),
                )
            });

        let mut repo_section = block(t, self.si_text("repositories")).child(
            ui::row()
                .justify_between()
                .gap_4()
                .py_3()
                .child(
                    ui::col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(title_with_tag)
                        .child(
                            div()
                                .text_size(px(tokens::TEXT_LABEL))
                                .text_color(t.muted)
                                .child(description),
                        ),
                )
                .child(
                    toggle(t, "search-index-enabled", enabled)
                        .when(busy_toggle, |d| d.opacity(0.55).cursor_default())
                        .when(!busy_toggle, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.set_search_index_enabled(!enabled, cx);
                            }))
                        }),
                ),
        );

        if enabled {
            if let Some(status) = status {
                let mut stats = ui::row()
                    .flex_wrap()
                    .gap_x(px(20.))
                    .gap_y(px(4.))
                    .text_size(px(tokens::TEXT_MICRO))
                    .text_color(t.tertiary);
                if status.is_active() {
                    let total = status.total_files.unwrap_or(status.processed_files);
                    stats = stats.child(
                        self.si_text("indexedFiles")
                            .replace("{{indexed}}", &status.processed_files.to_string())
                            .replace("{{total}}", &total.to_string()),
                    );
                } else {
                    stats = stats
                        .child(
                            self.si_text("searchableFiles")
                                .replace("{{count}}", &status.indexed_files.to_string()),
                        )
                        .child(
                            self.si_text("candidateFiles").replace(
                                "{{count}}",
                                &status
                                    .total_files
                                    .unwrap_or(status.processed_files)
                                    .to_string(),
                            ),
                        )
                        .child(
                            self.si_text("skippedNonTextFiles")
                                .replace("{{count}}", &status.skipped_files.to_string()),
                        );
                    if status.index_size_bytes > 0 {
                        stats = stats.child(
                            self.si_text("indexSize")
                                .replace("{{size}}", &format_bytes(status.index_size_bytes)),
                        );
                    }
                    if let Some(updated_at) = status.updated_at {
                        stats = stats.child(
                            self.si_text("updatedAt")
                                .replace("{{time}}", &format_timestamp(updated_at)),
                        );
                    }
                }

                let progress_ratio = if status.state == IndexState::Building {
                    status
                        .total_files
                        .filter(|&n| n > 0)
                        .map(|total| (status.processed_files as f32 / total as f32).clamp(0.02, 1.0))
                } else {
                    None
                };

                let mut actions = ui::row_gap()
                    .child(
                        button_state(
                            t,
                            "search-index-rebuild",
                            ButtonVariant::Secondary,
                            ControlSize::Compact,
                            active_build,
                            ui::row_gap()
                                .child(if active_build {
                                    loading_icon(12., t.tertiary).into_any_element()
                                } else {
                                    div()
                                        .text_color(t.text)
                                        .child(symbol("reload", 12.))
                                        .into_any_element()
                                })
                                .child(self.si_text("rebuild")),
                        )
                        .when(!active_build, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.rebuild_search_index(cx);
                            }))
                        }),
                    )
                    .when(active_build || paused, |d| {
                        d.child(
                            button_state(
                                t,
                                "search-index-pause",
                                ButtonVariant::Secondary,
                                ControlSize::Compact,
                                false,
                                self.si_text(if paused { "resume" } else { "pause" }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_pause_search_index(cx);
                            })),
                        )
                    })
                    .child(
                        button_state(
                            t,
                            "search-index-delete",
                            ButtonVariant::Danger,
                            ControlSize::Compact,
                            active_build || state.deleting,
                            ui::row_gap()
                                .child(symbol("trash", 12.))
                                .child(self.si_text("deleteIndex")),
                        )
                        .when(!active_build && !state.deleting, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_delete_project_index(cx);
                            }))
                        }),
                    );

                let _ = &mut actions;
                repo_section = repo_section.child(
                    ui::col()
                        .gap_3()
                        .py_3()
                        .border_t_1()
                        .border_color(t.card_border)
                        .child(stats)
                        .when_some(progress_ratio, |d, ratio| {
                            d.child(
                                div()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(t.hover)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(gpui::relative(ratio))
                                            .rounded_full()
                                            .bg(t.accent),
                                    ),
                            )
                        })
                        .child(actions),
                );
            }
        }

        let cache_root_display = if state.storage_loading {
            self.si_text("loading")
        } else {
            state
                .storage
                .as_ref()
                .map(|s| s.cache_root.clone())
                .unwrap_or_default()
        };
        let storage_used = state.storage.as_ref().map_or(0, |s| s.used_bytes);
        let storage_quota = state
            .storage
            .as_ref()
            .map_or(DEFAULT_SEARCH_INDEX_QUOTA_BYTES, |s| s.quota_bytes)
            .max(1);
        let storage_projects = state.storage.as_ref().map_or(0, |s| s.project_count);
        let storage_ratio = (storage_used as f64 / storage_quota as f64).clamp(0.0, 1.0) as f32;
        let storage_fill = if storage_ratio >= 0.95 {
            t.danger
        } else if storage_ratio >= 0.8 {
            t.yellow
        } else {
            t.accent
        };
        let storage_disabled =
            state.storage_loading || state.storage_saving || active_build || state.clearing;
        let clear_disabled = storage_disabled || storage_used == 0;

        let storage_section = block(t, self.si_text("storage"))
            .child(
                ui::col()
                    .gap_2()
                    .py_3()
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(self.si_text("storageLocation")),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .rounded(px(tokens::RADIUS_CONTROL))
                            .bg(t.app)
                            .border_1()
                            .border_color(t.card_border)
                            .font_family(crate::style::CODE)
                            .text_size(px(tokens::TEXT_MICRO))
                            .text_color(t.muted)
                            .child(cache_root_display),
                    )
                    .child(
                        ui::row().pt_1().child(
                            button_state(
                                t,
                                "search-index-change-folder",
                                ButtonVariant::Secondary,
                                ControlSize::Compact,
                                active_build || state.storage_saving || state.clearing,
                                ui::row_gap()
                                    .child(if state.storage_saving {
                                        loading_icon(12., t.tertiary).into_any_element()
                                    } else {
                                        div()
                                            .text_color(t.text)
                                            .child(symbol("files", 13.))
                                            .into_any_element()
                                    })
                                    .child(self.si_text("changeStorageFolder")),
                            )
                            .when(!active_build && !state.storage_saving && !state.clearing, |d| {
                                d.on_click(cx.listener(|this, _, _, cx| {
                                    this.choose_search_index_folder(cx);
                                }))
                            }),
                        ),
                    ),
            )
            .child(
                ui::col()
                    .gap_2()
                    .py_3()
                    .border_t_1()
                    .border_color(t.card_border)
                    .child(
                        ui::row()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(tokens::TEXT_BODY))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text)
                                    .child(self.si_text("storageLimit")),
                            )
                            .child(
                                div()
                                    .font_family(crate::style::CODE)
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(t.muted)
                                    .child(format!(
                                        "{} / {}",
                                        format_bytes(storage_used),
                                        format_bytes(storage_quota)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded_full()
                            .bg(t.hover)
                            .overflow_hidden()
                            .when(storage_ratio > 0., |d| {
                                d.child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(storage_ratio.max(0.02)))
                                        .rounded_full()
                                        .bg(storage_fill),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .text_color(t.muted)
                            .child(
                                self.si_text("storageLimitDescription")
                                    .replace("{{used}}", &format_bytes(storage_used))
                                    .replace("{{projects}}", &storage_projects.to_string()),
                            ),
                    )
                    .child(
                        ui::row_gap()
                            .pt_1()
                            .child(
                                ui::row()
                                    .h(px(28.))
                                    .rounded(px(tokens::RADIUS_CONTROL))
                                    .border_1()
                                    .border_color(t.border)
                                    .bg(t.panel)
                                    .overflow_hidden()
                                    .child(div().w(px(76.)).px_2().child(state.quota.clone()))
                                    .child(
                                        ui::row()
                                            .h_full()
                                            .px_2()
                                            .border_l_1()
                                            .border_color(t.border)
                                            .bg(t.hover)
                                            .text_size(px(tokens::TEXT_LABEL))
                                            .text_color(t.text)
                                            .child("GiB"),
                                    ),
                            )
                            .child(
                                button_state(
                                    t,
                                    "search-index-save-quota",
                                    ButtonVariant::Secondary,
                                    ControlSize::Compact,
                                    storage_disabled,
                                    self.si_text("saveStorageLimit"),
                                )
                                .when(!storage_disabled, |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| {
                                        this.save_search_index_quota(cx);
                                    }))
                                }),
                            ),
                    ),
            )
            .child(
                ui::row()
                    .justify_between()
                    .gap_4()
                    .py_3()
                    .border_t_1()
                    .border_color(t.card_border)
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(self.si_text("clearCache")),
                    )
                    .child(
                        button_state(
                            t,
                            "search-index-clear-cache",
                            ButtonVariant::Danger,
                            ControlSize::Compact,
                            clear_disabled,
                            ui::row_gap()
                                .child(symbol("trash", 12.))
                                .child(self.si_text("clearCache")),
                        )
                        .when(!clear_disabled, |d| {
                            d.on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_clear_search_index_cache(cx);
                            }))
                        }),
                    ),
            );

        column()
            .flex_none()
            .gap_5()
            .child(repo_section)
            .child(storage_section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quota_gib_within_supported_bounds() {
        assert_eq!(parse_quota_bytes("5"), Some(5 * 1024 * 1024 * 1024));
        assert_eq!(
            parse_quota_bytes("0.25"),
            Some((0.25 * BYTES_PER_GIB).round() as u64)
        );
        assert_eq!(parse_quota_bytes("0.1"), None);
        assert_eq!(parse_quota_bytes("2048"), None);
        assert_eq!(parse_quota_bytes("abc"), None);
    }

    #[test]
    fn status_badge_colors_meet_wcag_contrast_across_themes() {
        let lum = |c: Rgba| {
            let ch = |v: f32| {
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
        };
        let blend = |top: Rgba, bottom: Rgba| Rgba {
            r: top.r * top.a + bottom.r * (1. - top.a),
            g: top.g * top.a + bottom.g * (1. - top.a),
            b: top.b * top.a + bottom.b * (1. - top.a),
            a: 1.,
        };
        for i in 0..4 {
            let t = Theme::load(i);
            for st in [
                IndexState::Ready,
                IndexState::Building,
                IndexState::Paused,
                IndexState::Failed,
                IndexState::Disabled,
            ] {
                let (bg, _, fg) = status_badge_colors(t, &st, false);
                let actual_bg = blend(bg, t.panel);
                let (la, lb) = (lum(fg), lum(actual_bg));
                let ratio = (la.max(lb) + 0.05) / (la.min(lb) + 0.05);
                assert!(
                    ratio >= 4.5,
                    "theme {i} state {st:?} contrast {ratio:.2} < 4.5"
                );
            }
        }
    }
}
