mod comparison;
pub(crate) mod git_graph;
pub(crate) mod git_panel;
mod git_generation;
pub(crate) mod git_remote;
pub(crate) mod git_sidebar;
mod network;
mod pages;
pub(crate) mod settings;
use super::{
    git,
    input::Input,
    layout::TITLE,
    search,
    style::{Command, Theme, COMMANDS},
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Entity, Focusable, KeyDownEvent, Window};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) const PAGES: [Command; 4] = [
    Command::Git,
    Command::Search,
    Command::Commands,
    Command::Settings,
];
#[derive(Clone, Copy, PartialEq, Default)]
enum Section {
    #[default]
    Changes,
    Branches,
    History,
}

pub(super) struct Tools {
    pub page: Option<Command>,
    pub(crate) inline_diff: bool,
    pub(crate) commit_focus: bool,
    pub(crate) remote_form: Option<git_remote::Form>,
    graph: bool,
    folded: [bool; 4],
    selected_stage: Option<bool>,
    pub(super) markdown: std::collections::HashMap<usize, crate::documents::ViewState>,
    pub(super) markdown_anchor: std::cell::RefCell<Option<(std::path::PathBuf, String)>>,
    pub(super) md_selection: Option<crate::documents::Selection>,
    pub(super) show_pinned: bool,
    pub(super) show_sessions: bool,
    pub(super) show_stale: bool,
    pub(crate) explorer_menu: settings::ExplorerMenu,
    about_copied: Option<std::time::Instant>,
    about: Option<settings::AboutDetail>,
    about_gpu: settings::AboutGpu,
    profile_editor: Option<settings::ProfileEditor>,
    ext: settings::extensions::State,
    pub(crate) notif_state: settings::NotificationSettingsState,
    pub(crate) search_index: settings::SearchIndexState,
    fetch_timer: Option<gpui::Task<()>>,
    pub(super) pref_scroll: gpui::ScrollHandle,
    pref_nav: gpui::ScrollHandle,
    pub(super) pref_viewport: gpui::Size<gpui::Pixels>,
    pub(crate) pref_menu: Option<&'static str>,
    pub(crate) prefs: &'static str,
    pub(crate) network: network::State,
    files_admin: settings::FileAdmin,
    hook_filter: Entity<Input>,
    pub(super) command_filter: Entity<Input>,
    file_filter: Entity<Input>,
    file_name: Entity<Input>,
    fields: [Entity<Input>; 5],
    section: Section,
    pub(crate) git: Option<git::Snapshot>,
    pub(crate) git_target: Option<git::Change>,
    generating_commit: bool,
    pub(super) git_busy: bool,
    pub(crate) git_active: Option<git::Action>,
    pub(super) diff_loading: bool,
    pub(super) diff_loading_slow: bool,
    pub(super) diff_serial: usize,
    diff_delay_task: Option<gpui::Task<()>>,
    pub(crate) split: bool,
    diff_scroll: gpui::ScrollHandle,
    hunk: usize,
    conflicts: Option<Vec<git::conflict::Block>>,
    patch: String,
    selected: String,
    pub(crate) graph_state: git_graph::GraphState,
    serial: usize,
    pub(crate) admin: settings::SessionAdmin,
    search_filter: Entity<Input>,
    search_scroll: gpui::ScrollHandle,
    search_debounce: Option<gpui::Task<()>>,
    search_focus_init: bool,
    options: search::Options,
    results: search::Results,
    cancel: Arc<AtomicBool>,
    searching: bool,
    search_message: String,
    preview: String,
    hit: Option<usize>,
}
impl Tools {
    pub fn new(theme: Theme, cx: &mut Context<Workbench>) -> Self {
        let fields = std::array::from_fn(|index| {
            let input = cx.new(|cx| {
                if index == 0 {
                    let mut v = Input::multiline(theme, "", cx);
                    v.borderless = true;
                    v.font_size = 13.;
                    v.auto_rows = Some((2, 8));
                    v
                } else if index == 2 {
                    let mut v = Input::new(theme, "", cx);
                    v.borderless = true;
                    v.monospace = true;
                    v.font_size = 13.;
                    v.height = Some(28.);
                    v
                } else {
                    Input::new(theme, "", cx)
                }
            });
            cx.observe(&input, move |this, _, cx| {
                if index == 2 && this.tools.page == Some(Command::Search) {
                    this.schedule_search(cx);
                }
                if index == 4
                    && this.tools.page == Some(Command::Settings)
                    && matches!(this.current_settings_key(cx), "hooks" | "mcpServers")
                    && this.tools.ext.is_empty()
                {
                    this.scan_extensions(cx);
                }
                if index == 4
                    && this.tools.page == Some(Command::Settings)
                    && this.current_settings_key(cx) != this.tools.files_admin.section
                {
                    this.sync_file_admin(cx);
                }
                if index == 4
                    && this.tools.page == Some(Command::Settings)
                    && this.tools.admin.stats.is_empty()
                    && this.current_settings_key(cx) == "searchIndex"
                {
                    this.start_index_scan(false, cx);
                }
                if index == 4
                    && this.tools.page == Some(Command::Settings)
                    && this.agent_panel.checked.is_none()
                    && this.current_settings_key(cx) == "agents"
                {
                    this.scan_agents(false, cx);
                }
                cx.notify()
            })
            .detach();
            input
        });
        let search_filter = cx.new(|cx| {
            let mut v = Input::new(theme, "", cx);
            v.monospace = true;
            v.font_size = 12.;
            v.height = Some(26.);
            v
        });
        cx.observe(&search_filter, |this, _, cx| {
            if this.tools.page == Some(Command::Search) {
                this.schedule_search(cx);
            }
            cx.notify()
        })
        .detach();
        let hook_filter = cx.new(|cx| Input::new(theme, "", cx));
        cx.observe(&hook_filter, |_, _, cx| cx.notify()).detach();
        let command_filter = cx.new(|cx| {
            let mut input = Input::new(theme, "", cx);
            input.search_icon = true;
            input.height = Some(30.);
            input.font_size = 12.;
            input
        });
        cx.observe(&command_filter, |_, _, cx| cx.notify()).detach();
        let file_filter = cx.new(|cx| Input::new(theme, "", cx));
        cx.observe(&file_filter, |_, _, cx| cx.notify()).detach();
        let network = network::State::new(theme, cx);
        Self {
            network,
            files_admin: Default::default(),
            hook_filter,
            command_filter,
            file_filter,
            file_name: cx.new(|cx| Input::new(theme, "", cx)),
            admin: settings::SessionAdmin::new(theme, cx),
            search_filter,
            search_scroll: gpui::ScrollHandle::new(),
            search_debounce: None,
            search_focus_init: false,
            show_pinned: true,
            show_sessions: true,
            show_stale: false,
            profile_editor: None,
            ext: Default::default(),
            notif_state: Default::default(),
            search_index: settings::SearchIndexState::new(theme, cx),
            fetch_timer: None,
            pref_scroll: Default::default(),
            pref_nav: Default::default(),
            pref_viewport: Default::default(),
            pref_menu: None,
            prefs: "general",
            about: None,
            about_gpu: Default::default(),
            explorer_menu: Default::default(),
            about_copied: None,
            fields,
            page: None,
            inline_diff: false,
            commit_focus: false,
            remote_form: None,
            graph: false,
            folded: [false; 4],
            selected_stage: None,
            markdown: Default::default(),
            markdown_anchor: Default::default(),
            md_selection: None,
            section: Section::Changes,
            git: None,
            git_target: None,
            generating_commit: false,
            git_busy: false,
            git_active: None,
            diff_loading: false,
            diff_loading_slow: false,
            diff_serial: 0,
            diff_delay_task: None,
            split: true,
            diff_scroll: gpui::ScrollHandle::new(),
            hunk: 0,
            conflicts: None,
            patch: String::new(),
            selected: String::new(),
            graph_state: git_graph::GraphState::default(),
            serial: 0,
            options: Default::default(),
            results: Default::default(),
            cancel: Default::default(),
            searching: false,
            search_message: String::new(),
            preview: String::new(),
            hit: None,
        }
    }
    pub fn reset(&mut self, theme: Theme, cx: &mut Context<Workbench>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.search_index.cancel_job();
        *self = Self::new(theme, cx);
    }
    pub(super) fn field(&self) -> Option<&Entity<Input>> {
        let index = match self.page? {
            Command::Git => match self.section {
                Section::Changes => 0,
                Section::Branches => 1,
                Section::History => return None,
            },
            Command::Search => 2,
            Command::Commands => 3,
            Command::Settings => 4,
            _ => return None,
        };
        Some(&self.fields[index])
    }
}
pub(super) use super::ui::toggle_button as button;
use super::ui::{card, col as column, row_gap as row, subheading as heading};
impl Workbench {
    fn translated_error(&self, e: &str) -> String {
        self.labels
            .get(e)
            .and_then(|s| s.as_str())
            .unwrap_or(e)
            .to_string()
    }
    pub(super) fn open_page(&mut self, cmd: Command, cx: &mut Context<Self>) {
        self.tools.page = if self.tools.page == Some(cmd) {
            None
        } else {
            Some(cmd)
        };
        self.hover = None;
        if cmd == Command::Settings {
            self.tools.about = None;
            self.agent_panel.details = None;
            self.tools.pref_menu = None;
            self.tools.fields[4].update(cx, |input, cx| input.set("", cx));
            self.settings_placeholder(cx);
            self.sync_network_inputs(cx);
            if self.tools.page.is_some() {
                self.tools.about_gpu.prepare(cx);
                self.sync_file_admin(cx);
            }
            if self.tools.page.is_some() {
                self.sync_explorer_menu(None, cx);
            }
            if self.tools.page.is_some() && self.tools.prefs == "agents" {
                self.scan_agents(false, cx);
            } else if self.tools.page.is_some()
                && matches!(self.tools.prefs, "hooks" | "mcpServers")
            {
                self.scan_extensions(cx);
            } else if self.tools.page.is_some() && self.tools.prefs == "notifications" {
                self.load_remote_notification_status(cx);
            } else if self.tools.page.is_some() && self.tools.prefs == "searchIndex" {
                self.load_search_index(cx);
            }
        }
        if cmd == Command::Search && self.tools.page == Some(Command::Search) {
            self.tools.search_focus_init = true;
            let query_ph = self.gs("placeholder");
            let filter_ph = self.gs("includePlaceholder");
            self.tools.fields[2].update(cx, |input, cx| {
                input.placeholder = query_ph;
                input.select_all(cx);
            });
            self.tools.search_filter.update(cx, |input, cx| {
                input.placeholder = filter_ph;
                input.theme = self.theme;
                cx.notify();
            });
        }
        for input in &self.tools.fields {
            input.update(cx, |field, cx| {
                field.theme = self.theme;
                cx.notify();
            });
        }
        for input in [
            &self.tools.admin.query,
            &self.tools.admin.exclude,
            &self.tools.search_filter,
            &self.tools.network.proxy_url,
            &self.tools.network.no_proxy,
            &self.tools.search_index.quota,
        ] {
            input.update(cx, |field, cx| {
                field.theme = self.theme;
                cx.notify();
            });
        }
        if self.tools.page == Some(Command::Settings)
            && self.current_settings_key(cx) == "searchIndex"
        {
            self.load_search_index(cx);
        }
        if self.tools.page == Some(Command::Git) && !self.tools.git_busy {
            self.git_run(git::Action::Refresh, cx);
        }
        cx.notify();
    }
    pub(super) fn page_focus(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if w.has_active_prompt() {
            return;
        }
        if self.tools.page == Some(Command::Search) {
            if self.tools.search_focus_init {
                self.tools.search_focus_init = false;
                self.tools.fields[2].focus_handle(cx).focus(w, cx);
            } else if !self.tools.fields[2].focus_handle(cx).is_focused(w)
                && !self.tools.search_filter.focus_handle(cx).is_focused(w)
                && !self.focus.is_focused(w)
            {
                self.focus.focus(w, cx);
            }
            return;
        }
        if self.tools.page == Some(Command::Settings) {
            if let Some(modal) = &mut self.tools.notif_state.modal {
                if modal.focus_init {
                    modal.focus_init = false;
                    modal.webhook.focus_handle(cx).focus(w, cx);
                } else if !modal.webhook.focus_handle(cx).is_focused(w)
                    && !modal.secret.focus_handle(cx).is_focused(w)
                    && !self.focus.is_focused(w)
                {
                    self.focus.focus(w, cx);
                }
                return;
            }
            if !self.focus.contains_focused(w, cx) {
                self.focus.focus(w, cx);
            }
            return;
        }
        let focus = self
            .tools
            .field()
            .map(|f| f.focus_handle(cx))
            .unwrap_or_else(|| self.focus.clone());
        if !focus.is_focused(w) {
            focus.focus(w, cx);
        }
    }
    fn focused_settings_field(&self, w: &Window, cx: &Context<Self>) -> Option<&Entity<Input>> {
        [
            &self.tools.hook_filter,
            &self.tools.command_filter,
            &self.tools.file_filter,
            &self.tools.file_name,
            &self.tools.fields[4],
            &self.tools.admin.query,
            &self.tools.admin.exclude,
            &self.tools.search_index.quota,
        ]
        .into_iter()
        .chain(&self.voice.fields)
        .chain(self.agent_panel.extra_input.as_ref())
        .chain(self.agent_panel.preset_name_input.as_ref())
        .find(|field| field.focus_handle(cx).is_focused(w))
    }

    pub(super) fn settings_modal_open(&self) -> bool {
        self.tools.page == Some(Command::Settings)
            && (self.tools.ext.editor_open()
                || self.tools.notif_state.modal_open()
                || self.agent_panel.details.is_some())
    }

    pub(super) fn page_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &e.keystroke;
        if self.tools.page == Some(Command::Settings) {
            if self
                .focused_settings_field(w, cx)
                .is_some_and(|f| f.read(cx).composing())
            {
                return false;
            }
            if let Some(handled) = self.ext_key(k, w, cx) {
                return handled;
            }
        }
        if self.tools.field().is_some_and(|f| f.read(cx).composing())
            || (self.tools.page == Some(Command::Search)
                && self.tools.search_filter.read(cx).composing())
        {
            return false;
        }
        if self.tools.page == Some(Command::Settings) && self.tools.notif_state.modal_open() {
            if self.tools.notif_state.modal_composing(cx) {
                return false;
            }
            match k.key.as_str() {
                "escape" if !self.tools.notif_state.modal_saving() => {
                    self.tools.notif_state.modal = None;
                    cx.notify();
                    return true;
                }
                "enter" if !self.tools.notif_state.modal_saving() => {
                    self.save_webhook_modal(cx);
                    return true;
                }
                "tab" => {
                    if let Some(modal) = &self.tools.notif_state.modal {
                        if modal.webhook.focus_handle(cx).is_focused(w) {
                            modal.secret.focus_handle(cx).focus(w, cx);
                        } else {
                            modal.webhook.focus_handle(cx).focus(w, cx);
                        }
                    }
                    return true;
                }
                _ => return false,
            }
        }
        if self.tools.page == Some(Command::Settings)
            && self.tools.pref_menu.is_none()
            && !self.settings_modal_open()
            && self.settings_search_key(k, w, cx)
        {
            return true;
        }
        if k.key == "escape" {
            if self.tools.page == Some(Command::Settings) && self.tools.pref_menu.take().is_some() {
                cx.notify();
                return true;
            }
            if self.tools.page == Some(Command::Settings)
                && self.focused_settings_field(w, cx).is_some()
            {
                self.focus.focus(w, cx);
                cx.notify();
                return true;
            }
            if self.tools.page == Some(Command::Settings)
                && self.current_settings_key(cx) == "about"
                && self.tools.about.take().is_some()
            {
                self.tools.about_copied = None;
                cx.notify();
                return true;
            }
            if self.tools.page == Some(Command::Settings)
                && self.current_settings_key(cx) == "agents"
                && self.agent_panel.details.is_some()
            {
                self.close_agent_details(w, cx);
                return true;
            }
            if self.tools.page != Some(Command::Settings)
                || (self.current_settings_key(cx) != "git"
                    || self.tools.profile_editor.take().is_none())
            {
                self.tools.page = None;
            }
            cx.notify();
            return true;
        }
        if self.tools.page == Some(Command::Search) {
            if k.modifiers.alt && !k.modifiers.control {
                match k.key.as_str() {
                    "c" => {
                        self.tools.options.sensitive = !self.tools.options.sensitive;
                        self.search_now(cx);
                        return true;
                    }
                    "w" => {
                        self.tools.options.whole_word = !self.tools.options.whole_word;
                        self.search_now(cx);
                        return true;
                    }
                    "r" => {
                        self.tools.options.regex = !self.tools.options.regex;
                        self.search_now(cx);
                        return true;
                    }
                    _ => {}
                }
            }
            match k.key.as_str() {
                "up" | "down" => {
                    let count = self.tools.results.hits.len();
                    if count > 0 {
                        let cur = self.tools.hit.unwrap_or(0);
                        let next = if k.key == "down" {
                            (cur + 1) % count
                        } else {
                            (cur + count - 1) % count
                        };
                        self.tools.search_scroll.scroll_to_item(next);
                        self.select_hit(next, cx);
                        return true;
                    }
                }
                "enter" => {
                    if self.tools.hit.is_some() && !self.tools.results.hits.is_empty() {
                        self.open_selected_hit(!k.modifiers.control, w, cx);
                    } else {
                        self.search_now(cx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if k.key == "enter" {
            match self.tools.page {
                Some(Command::Git) if k.modifiers.control => self.git_submit(w, cx),
                _ => return false,
            }
            return true;
        }
        if k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift {
            if let Some(&(cmd, _, _, _)) = COMMANDS.iter().find(|item| {
                item.2 == k.key && crate::shortcuts::legacy(item.0) && PAGES.contains(&item.0)
            }) {
                self.action(cmd, cx);
                return true;
            }
        }
        false
    }
    pub(super) fn page_view(
        &self,
        page: Command,
        left: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let nav = row()
            .h(px(40.))
            .child(
                button(
                    t,
                    "dismiss",
                    row()
                        .child(crate::shell::symbol("back", 15.))
                        .child(self.t("backFile")),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tools.page = None;
                    cx.notify();
                })),
            )
            .child(div().h(px(14.)).w(px(1.)).bg(t.card_border))
            .child(heading(self.t(page.info().0)))
            .px_2()
            .border_b_1()
            .border_color(t.card_border)
            .child(div().flex_1())
            .child(
                row()
                    .id("close-page")
                    .cursor_pointer()
                    .p_2()
                    .child(crate::shell::symbol("close", 15.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools.page = None;
                        cx.notify()
                    })),
            );
        let body = match page {
            Command::Git => self.git_view(cx),
            _ => self.settings_view(height, cx),
        };
        column()
            .absolute()
            .top(px(TITLE))
            .left(px(left))
            .right(px(crate::layout::INSET))
            .h(px((height - TITLE - crate::layout::STATUS).max(0.)))
            .rounded_lg()
            .overflow_hidden()
            .border_1()
            .border_color(t.card_border)
            .when(left > crate::layout::RAIL, |d| {
                d.rounded_l(px(0.)).border_l(px(0.))
            })
            .bg(t.panel)
            .when(page != Command::Settings, |d| d.px_4().pb_4())
            .child(nav)
            .when_some(self.failure.clone(), |d, error| {
                d.child(self.translated_error(&error))
            })
            .child(body)
    }
}

pub(super) fn check_about_escape(
    view: &Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    window
        .update(cx, |_, w, cx| {
            view.update(cx, |this, cx| {
                this.tools.about = Some(settings::AboutDetail::License);
                this.focus.focus(w, cx);
            });
            assert!(w.dispatch_keystroke(gpui::Keystroke::parse("escape").expect("escape"), cx));
            assert!(view.read(cx).tools.about.is_none());
            assert_eq!(view.read(cx).tools.page, Some(Command::Settings));
        })
        .expect("about back");
}
