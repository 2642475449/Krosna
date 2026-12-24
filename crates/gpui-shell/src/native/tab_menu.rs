use crate::{
    layout::{Axis, MAX_PANES},
    model::{Model, Tab},
    shell::{symbol, MENU_CHROME_VERTICAL},
    terminal::Status,
    ui::{self, tokens::MENU_ITEM_H},
    Panel, Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Stateful, Window};

type Entry = (&'static str, &'static str);
fn target(m: &Model, pane: usize, id: usize) -> Option<(usize, &Tab, usize)> {
    let p = m.panes.iter().find(|p| p.id == pane)?;
    let (index, tab) = p.tabs.iter().enumerate().find(|(_, t)| t.id == id)?;
    Some((index, tab, p.tabs.len()))
}
fn sections(m: &Model, pane: usize, id: usize) -> Vec<Vec<Entry>> {
    let Some((_, tab, count)) = target(m, pane, id) else {
        return vec![];
    };
    let mut groups = Vec::new();
    if let Some(s) = tab.session.and_then(|s| m.session(s)) {
        groups.push(vec![
            ("restartSession", "reload"),
            ("renameSession", "edit-icon"),
            (
                if s.pinned {
                    "unpinSession"
                } else {
                    "pinSession"
                },
                "pin",
            ),
            ("archiveSession", "inbox"),
        ]);
    }
    let mut close = vec![("closeTab", "close")];
    if count > 1 {
        close.extend([("closeOtherTabs", "stop-run"), ("closeAllTabs", "all")]);
    }
    groups.push(close);
    if count > 1 && m.panes.len() < MAX_PANES {
        groups.push(vec![
            ("splitMoveRight", "move-x"),
            ("splitMoveDown", "move-y"),
        ]);
    }
    if tab.path.is_some() || tab.diff.is_some() {
        groups.push(vec![
            ("copyPath", "duplicate"),
            ("openInExplorer", "locate"),
            ("gitFileHistory", "clock"),
        ]);
        let mut external = Vec::new();
        if tab.diff.is_none() {
            external.push(("reveal", "files"));
        }
        external.push(("openInAssociatedApp", "external"));
        groups.push(external);
    }
    groups
}
impl Workbench {
    fn tab_starting(&self, pane: usize, id: usize, cx: &Context<Self>) -> bool {
        target(&self.project.model, pane, id)
            .and_then(|(_, tab, _)| tab.session)
            .and_then(|s| self.terminal(s))
            .is_some_and(|v| matches!(v.read(cx).status, Status::Starting))
    }

    fn tab_disabled(&self, key: &str, starting: bool) -> bool {
        (key == "restartSession" && starting)
            || (key == "gitFileHistory" && self.tools.git_busy)
    }

    pub(super) fn tab_keys(&self, pane: usize, id: usize, cx: &Context<Self>) -> Vec<Option<&'static str>> {
        let starting = self.tab_starting(pane, id, cx);
        super::shell::group_keys(sections(&self.project.model, pane, id), |key| !self.tab_disabled(key, starting))
    }

    pub(super) fn tab_menu_height(&self, pane: usize, id: usize) -> f32 {
        let groups = sections(&self.project.model, pane, id);
        MENU_CHROME_VERTICAL
            + groups.iter().map(Vec::len).sum::<usize>() as f32 * MENU_ITEM_H
            + groups.len().saturating_sub(1) as f32 * 9.
    }
    pub(super) fn tab_menu(
        &self,
        mut menu: Stateful<Div>,
        pane: usize,
        id: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let starting = self.tab_starting(pane, id, cx);
        for (i, group) in sections(&self.project.model, pane, id).into_iter().enumerate() {
            if i > 0 {
                menu = menu.child(div().flex_shrink_0().h(px(1.)).my(px(4.)).mx(px(4.)).bg(t.card_border));
            }
            for (key, icon) in group {
                let disabled = self.tab_disabled(key, starting);
                let mut row = ui::menu_item_with_disabled(t, key, disabled)
                    .flex_shrink_0()
                    .when(!disabled && self.chrome.menu_key == Some(key), |row| row.bg(t.hover))
                    .child(
                        div()
                            .flex()
                            .text_color(if key == "unpinSession" {
                                t.accent
                            } else {
                                t.muted
                            })
                            .child(symbol(icon, 16.)),
                    )
                    .child(div().flex_1().truncate().child(self.t(key)));
                if key == "closeTab" {
                    row = row.child(self.shortcut_hint("closeTab"));
                }
                if !disabled {
                    row = row.on_click(cx.listener(move |this, _, w, cx| {
                        this.chrome.menu = None;
                        cx.notify();
                        this.tab_action(pane, id, key, w, cx);
                    }));
                }
                menu = menu.child(row);
            }
        }
        menu
    }
    pub(super) fn tab_action(
        &mut self,
        pane: usize,
        id: usize,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = &mut self.project.model;
        let Some((index, tab, _)) = target(m, pane, id) else {
            return;
        };
        let session = tab.session;
        match key {
            "splitMoveRight" | "splitMoveDown" => {
                m.move_to_split(
                    pane,
                    index,
                    if key == "splitMoveRight" {
                        Axis::X
                    } else {
                        Axis::Y
                    },
                );
                self.changed(cx);
            }
            "closeTab" => self.close_menu_tabs(pane, vec![id], w, cx),
            "closeOtherTabs" | "closeAllTabs" => {
                let keep = key == "closeOtherTabs";
                let ids = m
                    .pane(pane)
                    .tabs
                    .iter()
                    .rev()
                    .filter(|t| !keep || t.id != id)
                    .map(|t| t.id)
                    .collect::<Vec<_>>();
                if keep {
                    m.select(pane, index);
                }
                self.close_menu_tabs(pane, ids, w, cx);
                self.changed(cx);
            }
            "renameSession" | "pinSession" | "unpinSession" | "archiveSession"
            | "restartSession" => {
                let Some(s) = session else { return };
                match key {
                    "renameSession" => self.rename_session(s, cx),
                    "archiveSession" => self.stop_terminal(s, true, w, cx),
                    "restartSession" => self.restart_session(s, cx),
                    _ => self.set_pinned(s, key == "pinSession", cx),
                }
            }
            _ => {
                let Some(path) = tab
                    .path
                    .clone()
                    .or_else(|| tab.diff.as_ref().map(|d| self.project.root.join(&d.path)))
                else {
                    return;
                };
                match key {
                    "copyPath" => {
                        self.copy_path(&path, cx);
                    }
                    "reveal" => cx.reveal_path(&path),
                    "openInAssociatedApp" => cx.open_with_system(&path),
                    "gitFileHistory" => {
                        self.open_file_history(path, cx)
                    }
                    "openInExplorer" => {
                        if let Some(parent) = path.parent() {
                            m.sidebar = true;
                            self.panel = Panel::Files;
                            self.chrome.reveal = Some(path.clone());
                            self.navigate(parent.to_owned(), cx);
                            self.changed(cx);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    // 按标签顺序逐个关闭。编辑器异步确认后再继续，取消时丢弃剩余请求。
    pub(super) fn close_menu_tabs(
        &mut self,
        pane: usize,
        mut ids: Vec<usize>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some(id) = ids.pop() {
            let Some((index, tab, _)) = target(&self.project.model, pane, id) else {
                continue;
            };
            let path = tab.path.clone();
            if let Some(s) = tab.session {
                if !self.session_shared(s, id) {
                    if let Some(term) = self.terminal(s).filter(|v| v.read(cx).status.running()) {
                        let identity = term.entity_id();
                        let name = self.project.model.session(s).map(|s| s.label());
                        let title = self.t("confirmStop");
                        let cancel = self.t("cancel");
                        let confirm = self.t("closeTab");
                        self.show_confirm(
                            title,
                            name,
                            cancel,
                            confirm,
                            crate::confirm::ConfirmTone::Danger,
                            move |this, w, cx| {
                                if this.terminal(s).map(|v| v.entity_id()) != Some(identity) {
                                    return;
                                }
                                let Some((i, tab, _)) = target(&this.project.model, pane, id)
                                else {
                                    return;
                                };
                                if tab.session != Some(s) {
                                    return;
                                }
                                if !this.session_shared(s, id) {
                                    this.remove_process(s, false, cx);
                                }
                                this.close_tab(pane, i, cx);
                                this.close_menu_tabs(pane, ids, w, cx);
                            },
                            cx,
                        );
                        return;
                    }
                    self.remove_process(s, false, cx);
                }
            }
            self.close_tab(pane, index, cx);
            if let Some(path) = path {
                if target(&self.project.model, pane, id)
                    .is_some_and(|(_, t, _)| t.path.as_ref() == Some(&path))
                {
                    if let Some(ed) = self.editors.open.get_mut(&path) {
                        ed.pending_tabs = ids;
                    }
                    return;
                }
            }
        }
    }
    fn session_shared(&self, s: usize, id: usize) -> bool {
        self.project
            .model
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .any(|t| t.id != id && t.session == Some(s))
            || self.chrome.docks.contains_session(s)
    }
    pub(super) fn set_pinned(&mut self, id: usize, pinned: bool, cx: &mut Context<Self>) {
        if let Some(item) = self.project.model.sessions.iter_mut().find(|v| v.id == id) {
            item.pinned = pinned;
            self.changed(cx);
        }
    }

    fn restart_session(&mut self, id: usize, cx: &mut Context<Self>) {
        if self
            .terminal(id)
            .is_some_and(|term| matches!(term.read(cx).status, Status::Live))
        {
            self.remove_process(id, false, cx);
        }
        self.launch(id, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Agent;
    #[test]
    fn sections_follow_tab_type_and_count() {
        let mut m = Model::default();
        m.create_session(Agent::Codex, ".".into());
        let id = m.pane(1).tab().id;
        assert_eq!(
            sections(&m, 1, id).iter().map(Vec::len).collect::<Vec<_>>(),
            [4, 1]
        );
        m.open(Some("a.rs".into()));
        let file = m.pane(1).tab().id;
        m.open_diff(crate::git::Change {
            path: "a.rs".into(),
            staged: false,
            code: 'M',
        });
        let diff = m.pane(1).tab().id;
        for (tab, lens) in [
            (id, vec![4, 3, 2]),
            (file, vec![3, 2, 3, 2]),
            (diff, vec![3, 2, 3, 1]),
        ] {
            let groups = sections(&m, 1, tab);
            assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), lens);
            for locale in 0..3 {
                let labels = crate::style::locale(locale);
                for (key, _) in groups.iter().flatten() {
                    assert!(
                        labels[*key].as_str().is_some_and(|s| !s.is_empty()),
                        "{key}"
                    );
                }
            }
        }
        let keys = |tab| {
            sections(&m, 1, tab)
                .into_iter()
                .map(|g| g.into_iter().map(|(k, _)| k).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(id),
            vec![
                vec!["restartSession", "renameSession", "pinSession", "archiveSession"],
                vec!["closeTab", "closeOtherTabs", "closeAllTabs"],
                vec!["splitMoveRight", "splitMoveDown"],
            ]
        );
        assert_eq!(
            keys(file),
            vec![
                vec!["closeTab", "closeOtherTabs", "closeAllTabs"],
                vec!["splitMoveRight", "splitMoveDown"],
                vec!["copyPath", "openInExplorer", "gitFileHistory"],
                vec!["reveal", "openInAssociatedApp"],
            ]
        );
        assert_eq!(
            keys(diff),
            vec![
                vec!["closeTab", "closeOtherTabs", "closeAllTabs"],
                vec!["splitMoveRight", "splitMoveDown"],
                vec!["copyPath", "openInExplorer", "gitFileHistory"],
                vec!["openInAssociatedApp"],
            ]
        );
        m.sessions[0].pinned = true;
        assert_eq!(sections(&m, 1, id)[0][2].0, "unpinSession");
        m.close(1, 0);
        assert!(target(&m, 1, id).is_none());
        assert_eq!(target(&m, 1, file).expect("file").0, 0);
    }
    #[test]
    fn split_moves_background_tab_once_and_preserves_foreground() {
        let mut m = Model::default();
        let s = m.create_session(Agent::PowerShell, ".".into());
        let id = m.pane(1).tab().id;
        m.open(Some("b.rs".into()));
        let file = m.pane(1).tab().id;
        m.move_to_split(1, 0, Axis::Y);
        assert_eq!(m.pane(1).tab().id, file);
        assert_eq!(m.pane(m.active).tab().id, id);
        assert_eq!(m.pane(m.active).tab().session, Some(s));
        assert_eq!(m.pane(1).tabs.len(), 1);
        m.move_to_split(1, 0, Axis::X);
        assert_eq!(m.panes.len(), 2);
    }
}
