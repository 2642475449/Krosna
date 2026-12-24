use super::{Anchor, Workbench};
use crate::{model::Agent, shell::sized_agent_icon};
use crate::{shell::symbol, terminal::Terminal, ui};
use gpui::{
    prelude::*, px, ClipboardItem, Context, Div, Entity, KeyDownEvent, MouseButton, WeakEntity,
    Window,
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Copy,
    Paste,
    SelectViewport,
    Find,
    Ask,
}
use Action::*;

const ITEMS: [(Action, &str, &str); 5] = [
    (Copy, "copy", "copy"),
    (Paste, "paste", "paste"),
    (SelectViewport, "selectViewport", "selectViewport"),
    (Ask, "askInSidebar", "question"),
    (Find, "findInTerminal", "search"),
];

const DIVIDER: f32 = 9.;
const EDGE: f32 = 6.;

pub(crate) fn menu_bounds(anchor: Anchor, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let width = 184_f32.min((w - 2. * EDGE).max(1.));
    let height = (ui::tokens::MENU_ITEM_H * ITEMS.len() as f32 + 10. + 2. * DIVIDER)
        .min((h - 2. * EDGE).max(1.));
    let x = f32::from(anchor.x);
    let y = f32::from(anchor.y);
    let left = if x + width + EDGE > w { x - width } else { x };
    let top = if y + height + EDGE > h { y - height } else { y };
    (
        left.min(w - width - EDGE).max(EDGE),
        top.min(h - height - EDGE).max(EDGE),
        width,
        height,
    )
}

pub(super) struct Menu {
    anchor: Anchor,
    source: WeakEntity<Terminal>,
    text: Option<String>,
    writable: bool,
    selected: usize,
    keyboard: bool,
    agents: Option<Vec<Agent>>,
    submenu: Option<usize>,
    probe: Option<gpui::Task<()>>,
    request: std::sync::Arc<()>,
}

impl Menu {
    pub(super) fn new(
        source: &Entity<Terminal>,
        anchor: Anchor,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let terminal = source.read(cx);
        // 输出可能在菜单打开期间滚动，复制应保留右击时的文本。
        let text = terminal.selected_text();
        let writable = terminal.status.running();
        let selected = if text.is_some() {
            0
        } else if writable {
            1
        } else {
            2
        };
        let request = std::sync::Arc::new(());
        let probe = text.as_ref().filter(|s| !s.trim().is_empty()).map(|_| {
            let token = request.clone();
            let job = cx.background_spawn(async { crate::launch::installed_agents() });
            cx.spawn(async move |this, cx| {
                let found = job.await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(menu) = &mut this.chrome.links.context {
                        if !std::sync::Arc::ptr_eq(&menu.request, &token) { return; }
                        menu.agents = Some(found);
                        cx.notify();
                    }
                });
            })
        });
        Self {
            agents: None,
            submenu: None,
            probe,
            request,
            anchor,
            source: source.downgrade(),
            text,
            writable,
            selected,
            keyboard: false,
        }
    }

    fn enabled(&self, action: Action) -> bool {
        match action {
            Ask => self.probe.is_some(),
            Copy => self.text.is_some(),
            Paste => self.writable,
            SelectViewport | Find => true,
        }
    }
}

impl Workbench {
    fn close_terminal_context(&mut self, cx: &mut Context<Self>) {
        self.chrome.links.context = None;
        cx.stop_propagation();
        cx.notify();
    }

    fn terminal_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if action == Ask {
            if let Some(menu) = &mut self.chrome.links.context {
                if menu.enabled(Ask) {
                    menu.submenu = Some(0);
                    cx.notify();
                }
            }
            return;
        }
        let Some(menu) = self.chrome.links.context.take() else {
            return;
        };
        cx.notify();
        let Some(source) = menu.source.upgrade() else {
            return;
        };
        if self.active_terminal() != Some(&source) || !menu.enabled(action) {
            return;
        }
        match action {
            Ask => unreachable!(),
            Copy => {
                if let Some(text) = menu.text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            Paste => source.update(cx, |term, cx| {
                if term.status.running() {
                    term.paste_clipboard(w, cx);
                }
            }),
            Find => source.update(cx, |term, cx| term.find_from_menu(menu.text, cx)),
            SelectViewport => source.update(cx, Terminal::select_viewport),
        }
    }

    fn choose_question_agent(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.chrome.links.context.as_ref() else {
            return;
        };
        let Some(&agent) = menu.agents.as_ref().and_then(|a| a.get(index)) else {
            return;
        };
        let Some(menu) = self.chrome.links.context.take() else {
            return;
        };
        cx.notify();
        if let (Some(source), Some(text)) = (menu.source.upgrade(), menu.text) {
            if self.active_terminal() == Some(&source) {
                self.open_question(agent, source, text, cx);
            }
        }
    }

    pub(crate) fn terminal_context_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = &mut self.chrome.links.context else {
            return false;
        };
        let key = e.keystroke.key.as_str();
        let ctrl = e.keystroke.modifiers.control;
        let count = menu.agents.as_ref().map_or(0, Vec::len);
        match key {
            "left" | "escape" if menu.submenu.is_some() => {
                menu.submenu = None;
                menu.keyboard = true;
            }
            "enter" if menu.submenu.is_some() => {
                let i = menu.submenu.unwrap_or_default();
                self.choose_question_agent(i, cx);
            }
            "right" if ITEMS[menu.selected].0 == Ask => {
                menu.submenu = Some(0);
                menu.keyboard = true;
            }
            "up" | "down" | "tab" if menu.submenu.is_some() && count > 0 => {
                let back = key == "up" || (key == "tab" && e.keystroke.modifiers.shift);
                menu.keyboard = true;
                menu.submenu = Some(
                    (menu.submenu.unwrap_or_default() + if back { count - 1 } else { 1 }) % count,
                );
            }
            "up" | "down" | "tab" => {
                menu.submenu = None;
                menu.keyboard = true;
                let back = key == "up" || (key == "tab" && e.keystroke.modifiers.shift);
                let step = if back { ITEMS.len() - 1 } else { 1 };
                loop {
                    menu.selected = (menu.selected + step) % ITEMS.len();
                    if menu.enabled(ITEMS[menu.selected].0) {
                        break;
                    }
                }
            }
            "enter" => {
                let action = ITEMS[menu.selected].0;
                self.terminal_action(action, w, cx);
            }
            "c" if ctrl => self.terminal_action(Copy, w, cx),
            "v" if ctrl => self.terminal_action(Paste, w, cx),
            "f" if ctrl => self.terminal_action(Find, w, cx),
            "a" if ctrl => self.terminal_action(SelectViewport, w, cx),
            "escape" => self.chrome.links.context = None,
            _ => {}
        }
        cx.stop_propagation();
        w.prevent_default();
        cx.notify();
        true
    }

    pub(super) fn terminal_context_overlay(
        &self,
        root: Div,
        menu: &Menu,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let (x, y, width, height) = menu_bounds(menu.anchor, w, h);
        let mut panel = ui::popup_menu(t, "terminal-context", width, height)
            .text_size(px(ui::tokens::TEXT_BODY))
            .left(px(x))
            .top(px(y));
        for (i, (action, key, icon)) in ITEMS.into_iter().enumerate() {
            if action == Ask || action == Find {
                panel = panel.child(
                    gpui::div()
                        .flex_shrink_0()
                        .h(px(1.))
                        .my(px(4.))
                        .mx(px(8.))
                        .bg(t.card_border),
                );
            }
            let disabled = !menu.enabled(action);
            panel = panel.child(
                ui::menu_item_with_disabled(t, ("terminal-action", i), disabled)
                    .flex_shrink_0()
                    .when(
                        (menu.keyboard && menu.selected == i)
                            || (action == Ask && menu.submenu.is_some()),
                        |row| row.bg(t.hover),
                    )
                    .child(
                        gpui::div()
                            .flex()
                            .text_color(t.muted)
                            .child(symbol(icon, 16.)),
                    )
                    .child(gpui::div().flex_1().truncate().child(self.link_label(key)))
                    .when(action == Ask, |row| row.child(symbol("right", 14.)))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = &mut this.chrome.links.context {
                            let open = action == Ask && !disabled;
                            if menu.keyboard
                                || menu.submenu.is_some() != open
                                || (!disabled && menu.selected != i)
                            {
                                menu.submenu = open.then_some(0);
                                menu.keyboard = false;
                                if !disabled {
                                    menu.selected = i;
                                }
                                cx.notify();
                            }
                        }
                    }))
                    .when(!disabled, |row| {
                        row.on_click(cx.listener(move |this, _, w, cx| {
                            this.terminal_action(action, w, cx);
                        }))
                    }),
            );
        }
        let mut backdrop = ui::dismiss_backdrop();
        for button in [MouseButton::Left, MouseButton::Right] {
            backdrop = backdrop.on_mouse_down(
                button,
                cx.listener(|this, _, _, cx| {
                    this.close_terminal_context(cx);
                    cx.stop_propagation();
                }),
            );
        }
        let root = root.child(backdrop).child(panel);
        let Some(selected) = menu.submenu else {
            return root;
        };
        let agents = menu.agents.as_deref().unwrap_or_default();
        let sw = 200f32.min((w - 2. * EDGE).max(1.));
        let sh = (ui::tokens::MENU_ITEM_H * agents.len().max(1) as f32 + 10.)
            .min((h - 2. * EDGE).max(1.));
        let left = if x + width + sw + EDGE <= w {
            x + width - 2.
        } else {
            (x - sw + 2.).max(EDGE)
        };
        let top = (y + DIVIDER + 3. * ui::tokens::MENU_ITEM_H)
            .min(h - sh - EDGE)
            .max(EDGE);
        let mut sub = ui::popup_menu(t, "question-agents", sw, sh)
            .left(px(left))
            .top(px(top))
            .text_size(px(ui::tokens::TEXT_BODY));
        if agents.is_empty() {
            let key = if menu.agents.is_none() {
                "detecting"
            } else {
                "noAgents"
            };
            sub = sub.child(
                ui::menu_item_with_disabled(t, "agent-status", true).child(
                    self.labels["options"][key]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ),
            );
        }
        for (i, &agent) in agents.iter().enumerate() {
            sub = sub.child(
                ui::menu_item(t, ("ask-agent", i))
                    .flex_shrink_0()
                    .when(menu.keyboard && selected == i, |r| r.bg(t.hover))
                    .child(sized_agent_icon(agent, 16.))
                    .child(agent.name())
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_question_agent(i, cx))),
            );
        }
        root.child(sub)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_inside_small_windows_and_flips_at_edges() {
        for (w, h) in [(800., 600.), (230., 125.)] {
            for (x, y) in [(0., 0.), (w / 2., h / 2.), (w, h)] {
                let (left, top, width, height) = menu_bounds(gpui::point(px(x), px(y)), w, h);
                assert!(left >= EDGE && left + width <= w - EDGE);
                assert!(top >= EDGE && top + height <= h - EDGE);
            }
        }
    }

    #[test]
    fn translated_action_labels_exist() {
        for i in 0..crate::style::LOCALES.len() {
            let labels = crate::style::locale(i);
            for (_, key, _) in ITEMS {
                assert!(
                    labels["links"][key].as_str().is_some_and(|s| !s.is_empty()),
                    "{i} {key}"
                );
            }
        }
    }
}
