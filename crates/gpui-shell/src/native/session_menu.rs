use crate::{
    shell::{symbol, Popup, MENU_CHROME_VERTICAL},
    ui, Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Stateful, Window};

const ITEMS: [(&str, &str); 6] = [
    ("openSession", "open-session"),
    ("renameSession", "edit-icon"),
    ("pinSession", "pin"),
    ("archiveSession", "inbox"),
    ("openInFileManager", "open-folder"),
    ("copyProjectPath", "copy"),
];
pub(super) const HEIGHT: f32 =
    MENU_CHROME_VERTICAL + ITEMS.len() as f32 * ui::tokens::MENU_ITEM_H + 9.;

impl Workbench {
    pub(super) fn open_sidebar_session(&mut self, id: usize, cx: &mut Context<Self>) {
        self.chrome.docks.detach(id);
        self.chrome.docks.focus = None;
        self.project.model.resume(id);
        if self.project.can_restore_tab(id) {
            self.launch(id, cx);
        }
        self.mark_active_session_read(cx);
        self.changed(cx);
    }

    fn sidebar_session_active(&self, id: usize) -> bool {
        let model = &self.project.model;
        self.chrome.docks.focus.is_none() && model.pane(model.active).tab().session == Some(id)
    }

    pub(super) fn session_menu(
        &self,
        mut menu: Stateful<Div>,
        id: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(session) = self.project.model.session(id) else {
            return menu;
        };
        let t = self.theme;
        let root = self.project.root.clone();
        for (i, (key, icon)) in ITEMS.into_iter().enumerate() {
            if key == "openInFileManager" {
                menu = menu.child(
                    div()
                        .flex_shrink_0()
                        .h(px(1.))
                        .my(px(4.))
                        .mx(px(8.))
                        .bg(t.card_border),
                );
            }
            let disabled = key == "openSession" && self.sidebar_session_active(id);
            let pinned = key == "pinSession" && session.pinned;
            let label = if pinned { "unpinSession" } else { key };
            let target = root.clone();
            menu = menu.child(
                ui::menu_item_with_disabled(t, ("session-action", i), disabled)
                    .flex_shrink_0()
                    .text_size(px(ui::tokens::TEXT_BODY))
                    .when(self.chrome.menu_key == Some(key), |row| {
                        row.bg(t.hover)
                    })
                    .child(
                        div()
                            .flex()
                            .text_color(if pinned { t.accent } else { t.muted })
                            .child(symbol(icon, 16.)),
                    )
                    .child(div().flex_1().truncate().child(self.t(label)))
                    .when(!disabled, |row| {
                        row.on_click(cx.listener(move |this, _, w, cx| {
                            if this.project.root == target {
                                this.session_menu_action(id, key, w, cx);
                            }
                        }))
                    }),
            );
        }
        menu
    }

    pub(super) fn session_keys(&self, id: usize) -> Vec<Option<&'static str>> {
        let mut keys: Vec<_> = ITEMS.iter().map(|(key, _)| Some(*key)).collect();
        if self.sidebar_session_active(id) {
            keys[0] = None;
        }
        keys.insert(4, None);
        keys
    }

    pub(super) fn session_menu_action(
        &mut self,
        id: usize,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.chrome.menu, Some((Popup::Session(target), ..)) if target == id) {
            return;
        }
        self.chrome.menu = None;
        cx.notify();
        let Some(session) = self.project.model.session(id).filter(|s| !s.archived) else {
            return;
        };
        match key {
            "openSession" if !self.sidebar_session_active(id) => self.open_sidebar_session(id, cx),
            "renameSession" => self.rename_session(id, cx),
            "pinSession" => self.set_pinned(id, !session.pinned, cx),
            "archiveSession" => self.stop_terminal(id, true, w, cx),
            "openInFileManager" => cx.open_with_system(&self.project.root),
            "copyProjectPath" => {
                self.copy_path(&self.project.root, cx);
            }
            _ => {}
        }
    }
}

#[test]
fn session_menu_labels_cover_all_languages() {
    for i in 0..crate::style::LOCALES.len() {
        let labels = crate::style::locale(i);
        for (key, _) in ITEMS.into_iter().chain([("unpinSession", "pin")]) {
            assert!(
                labels[key].as_str().is_some_and(|s| !s.is_empty()),
                "{i} {key}"
            );
        }
    }
}
