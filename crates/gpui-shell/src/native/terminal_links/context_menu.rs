use super::{Anchor, Workbench};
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
}
use Action::*;

const ITEMS: [(Action, &str, &str, &str); 4] = [
    (Copy, "copy", "copy", "C"),
    (Paste, "paste", "paste", "V"),
    (SelectViewport, "selectViewport", "selectViewport", "A"),
    (Find, "findInTerminal", "search", "F"),
];

const DIVIDER: f32 = 9.;
const EDGE: f32 = 6.;

pub(crate) fn menu_bounds(anchor: Anchor, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let width = 256_f32.min((w - 2. * EDGE).max(1.));
    let height =
        (ui::tokens::MENU_ITEM_H * ITEMS.len() as f32 + 10. + DIVIDER).min((h - 2. * EDGE).max(1.));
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
}

impl Menu {
    pub(super) fn new(source: &Entity<Terminal>, anchor: Anchor, cx: &Context<Workbench>) -> Self {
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
        Self {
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
        match key {
            "up" | "down" | "tab" => {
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
        for (i, (action, key, icon, shortcut)) in ITEMS.into_iter().enumerate() {
            if action == SelectViewport {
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
                    .when(menu.keyboard && menu.selected == i, |row| row.bg(t.hover))
                    .child(
                        gpui::div()
                            .flex()
                            .text_color(t.muted)
                            .child(symbol(icon, 16.)),
                    )
                    .child(gpui::div().flex_1().truncate().child(self.link_label(key)))
                    .when(width >= 224., |row| {
                        row.child(
                            ui::row()
                                .gap(px(3.))
                                .text_color(t.muted)
                                .text_size(px(10.))
                                .child(ui::keycap(t, "Ctrl"))
                                .child("+")
                                .child(ui::keycap(t, shortcut)),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = &mut this.chrome.links.context {
                            if menu.keyboard || (!disabled && menu.selected != i) {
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
                cx.listener(|this, _, _, cx| this.close_terminal_context(cx)),
            );
        }
        root.child(backdrop).child(panel)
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
            for (_, key, _, _) in ITEMS {
                assert!(
                    labels["links"][key].as_str().is_some_and(|s| !s.is_empty()),
                    "{i} {key}"
                );
            }
        }
    }
}
