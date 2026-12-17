mod comparison;
mod git_panel;
mod git_sidebar;
mod pages;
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
    graph: bool,
    folded: [bool; 3],
    selected_stage: Option<bool>,
    pub(super) raw: std::collections::HashSet<usize>,
    prefs: &'static str,
    fields: [Entity<Input>; 5],
    section: Section,
    pub(crate) git: Option<git::Snapshot>,
    pub(super) git_busy: bool,
    git_message: String,
    pub(crate) git_error: String,
    pub(crate) split: bool,
    diff_scroll: gpui::ScrollHandle,
    hunk: usize,
    conflicts: Option<Vec<git::conflict::Block>>,
    patch: String,
    selected: String,
    serial: usize,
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
        let fields = std::array::from_fn(|_| {
            let input = cx.new(|cx| Input::new(theme, "", cx));
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            input
        });
        Self {
            prefs: "general",
            fields,
            page: None,
            inline_diff: false,
            commit_focus: false,
            graph: false,
            folded: [false; 3],
            selected_stage: None,
            raw: Default::default(),
            section: Section::Changes,
            git: None,
            git_busy: false,
            git_message: String::new(),
            git_error: String::new(),
            split: true,
            diff_scroll: gpui::ScrollHandle::new(),
            hunk: 0,
            conflicts: None,
            patch: String::new(),
            selected: String::new(),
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
        *self = Self::new(theme, cx);
    }
    fn field(&self) -> Option<&Entity<Input>> {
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
fn row() -> Div {
    div().flex().items_center().flex_none().gap_2()
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub(super) fn button(
    t: Theme,
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
    selected: bool,
) -> gpui::Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .h(px(30.))
        .px_2()
        .rounded_md()
        .cursor_pointer()
        .border_1()
        .text_color(t.text)
        .border_color(if selected { t.accent } else { t.border })
        .bg(if selected { t.hover } else { t.panel })
        .hover(move |s| s.bg(t.hover).border_color(t.accent))
        .child(label)
}
fn heading(label: String) -> Div {
    div()
        .flex_none()
        .text_size(px(14.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(label)
}
fn card(t: Theme) -> Div {
    column()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(t.panel)
        .text_color(t.text)
        .border_1()
        .border_color(t.border)
}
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
            self.settings_placeholder(cx);
        }
        for input in &self.tools.fields {
            input.update(cx, |field, cx| {
                field.theme = self.theme;
                cx.notify();
            });
        }
        if self.tools.page == Some(Command::Git) && !self.tools.git_busy {
            self.git_run(git::Action::Refresh, cx);
        }
        cx.notify();
    }
    pub(super) fn page_focus(&self, w: &mut Window, cx: &mut Context<Self>) {
        if w.has_active_prompt() {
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
    pub(super) fn page_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &e.keystroke;
        if self.tools.field().is_some_and(|f| f.read(cx).composing()) {
            return false;
        }
        if k.key == "escape" {
            self.tools.page = None;
            cx.notify();
            return true;
        }
        if k.key == "enter" {
            match self.tools.page {
                Some(Command::Search) => self.search_now(cx),
                Some(Command::Commands) => {
                    self.run_prompt(self.tools.fields[3].read(cx).text(), w, cx)
                }
                Some(Command::Git) if k.modifiers.control => self.git_submit(w, cx),
                _ => return false,
            }
            return true;
        }
        if k.modifiers.control && !k.modifiers.alt {
            if let Some(&(cmd, _, _, _)) = COMMANDS
                .iter()
                .find(|item| item.2 == k.key && PAGES.contains(&item.0))
            {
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
                button(t, "dismiss", self.t("backFile"), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.tools.page = None;
                        cx.notify();
                    },
                )),
            )
            .child(heading(self.t(page.info().0)))
            .px_2()
            .border_b_1()
            .border_color(t.card_border)
            .when(left > crate::layout::RAIL, |d| d.rounded_l(px(0.)).border_l(px(0.)))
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
            Command::Settings => self.settings_view(cx),
            Command::Commands => self.commands_view(cx),
            _ => self.search_view(cx),
        };
        column()
            .absolute()
            .top(px(TITLE))
            .left(px(left))
            .right(px(crate::layout::INSET))
            .h(px((height - TITLE - crate::layout::STATUS).max(0.)))
            .rounded_lg()
            .border_1()
            .border_color(t.card_border)
            .bg(t.panel)
            .when(page != Command::Settings, |d| d.px_4().pb_4())
            .child(nav)
            .when_some(self.failure.clone(), |d, error| {
                d.child(self.translated_error(&error))
            })
            .child(body)
    }
}
