//! 与 src/constants/shortcuts.ts、src/lib/appShortcuts.ts 共用动作名及默认规则。
use crate::{
    database::Database,
    style::Command,
    ui::{
        self,
        ButtonVariant::Secondary,
        ControlSize::{Compact, Regular},
    },
    Workbench,
};
use gpui::{
    div, prelude::*, px, Context, Div, Focusable, KeyDownEvent, Modifiers, MouseButton,
    NavigationDirection, Window,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const DOUBLE: &str = "Double Shift";
const SEARCH: &str = "searchEverywhere";
const VOICE: &str = "voiceInput";
const KEYS: [(&str, &str); 10] = [
    (SEARCH, DOUBLE),
    ("globalTextSearch", "Ctrl+Shift+F"),
    ("newSession", "Ctrl+N"),
    ("toggleBottomRunner", "Ctrl+J"),
    ("toggleSidebar", "Ctrl+B"),
    ("closeTab", "Ctrl+W"),
    ("nextTab", "Ctrl+Tab"),
    ("openSettings", "Ctrl+,"),
    ("clearInput", "Ctrl+L"),
    (VOICE, "Ctrl+Shift+V"),
];
type Overrides = BTreeMap<String, String>;

#[derive(Default)]
struct Shift {
    pressed: bool,
    last: Option<Instant>,
}
impl Shift {
    fn update(&mut self, m: Modifiers, now: Instant) -> bool {
        if m.alt || m.control || m.platform {
            *self = Self::default();
            return false;
        }
        if m.shift {
            self.pressed = true;
            return false;
        }
        if !std::mem::take(&mut self.pressed) {
            return false;
        }
        if self
            .last
            .take()
            .is_some_and(|t| now.duration_since(t) <= Duration::from_millis(320))
        {
            return true;
        }
        self.last = Some(now);
        false
    }
}
fn chord(m: Modifiers, key: &str) -> String {
    let mut s = String::new();
    for (on, label) in [
        (m.control, "Ctrl+"),
        (m.alt, "Alt+"),
        (m.shift, "Shift+"),
        (m.platform, "Win+"),
    ] {
        if on {
            s.push_str(label);
        }
    }
    let mut chars = key.chars();
    if let Some(first) = chars.next() {
        s.push(first.to_ascii_uppercase());
        s.push_str(chars.as_str());
    }
    s
}
fn valid(m: Modifiers, k: &str) -> bool {
    if matches!(
        k,
        "" | "escape" | "unidentified" | "dead" | "process" | "shift" | "control" | "alt" | "meta"
    ) {
        return false;
    }
    if m.control && !m.alt && !m.shift && !m.platform && matches!(k, "a" | "c" | "v") {
        return false;
    }
    m.control
        || m.alt
        || m.platform
        || matches!(k, "MouseBack" | "MouseForward")
        || k.strip_prefix('f')
            .and_then(|v| v.parse::<u8>().ok())
            .is_some_and(|i| (1..=24).contains(&i))
}
#[derive(Default)]
pub(super) struct Bindings {
    values: Overrides,
    recording: Option<&'static str>,
    shift: Shift,
}
impl Bindings {
    pub fn load(db: &Database) -> Result<Self, String> {
        let values = serde_json::from_str(&db.shortcut_settings()?).map_err(|e| e.to_string())?;
        Ok(Self {
            values,
            ..Default::default()
        })
    }
    pub(super) fn voice_key(&self) -> &str {
        if self.recording.is_some() {
            ""
        } else {
            self.get(VOICE)
        }
    }
    pub(super) fn global_voice_key(&self) -> &str {
        let key = self.voice_key();
        // 鼠标侧键只在工作台内处理，不交给 Windows 注册。
        match key.rsplit('+').next() {
            Some("MouseBack" | "MouseForward") => "",
            _ => key,
        }
    }
    pub(super) fn search_key(&self) -> &str {
        self.get(SEARCH)
    }
    pub(super) fn get(&self, id: &str) -> &str {
        self.values
            .get(id)
            .map(String::as_str)
            .unwrap_or_else(|| default_key(id))
    }
    fn lookup(&self, keys: &str) -> Option<&'static str> {
        KEYS.iter()
            .find_map(|&(id, _)| (!keys.is_empty() && self.get(id) == keys).then_some(id))
    }
    fn change(&self, id: &str, keys: &str) -> Result<Overrides, &'static str> {
        if let Some(other) = self.lookup(keys).filter(|&other| other != id) {
            return Err(other);
        }
        let mut next = self.values.clone();
        if keys == default_key(id) {
            next.remove(id);
        } else {
            next.insert(id.into(), keys.into());
        }
        Ok(next)
    }
    pub fn cancel(&mut self) {
        self.recording = None;
        self.shift = Shift::default();
    }
}
fn default_key(id: &str) -> &'static str {
    KEYS.iter().find(|v| v.0 == id).map_or("", |v| v.1)
}
pub(super) fn legacy(cmd: Command) -> bool {
    !matches!(
        cmd,
        Command::Sessions
            | Command::Sidebar
            | Command::Close
            | Command::Next
            | Command::Settings
            | Command::Pane
            | Command::Language
    )
}
impl Workbench {
    pub(super) fn sc(&self, k: &str) -> String {
        self.labels["prefs"]["shortcuts"][k]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
    pub(crate) fn save_binding(&mut self, change: Option<(&str, &str)>, cx: &mut Context<Self>) {
        let next = match change {
            None => Overrides::new(),
            Some((id, key)) => match self.bindings.change(id, key) {
                Ok(v) => v,
                Err(other) => {
                    self.toast(
                        ui::Toast::Warning,
                        self.sc("conflict").replace("{{action}}", &self.sc(other)),
                        cx,
                    );
                    cx.notify();
                    return;
                }
            },
        };
        match serde_json::to_string(&next)
            .map_err(|e| e.to_string())
            .and_then(|s| self.database.save_shortcuts(&s))
        {
            Ok(()) => {
                self.bindings.cancel();
                self.bindings.values = next;
                self.share(cx, |other, _| {
                    other.bindings.cancel();
                    other.bindings.values.clone_from(&self.bindings.values);
                });
                if change.is_none_or(|(id, key)| key == default_key(id)) {
                    self.toast(ui::Toast::Success, self.sc("resetSuccess"), cx);
                }
            }
            Err(e) => self.toast(ui::Toast::Error, e, cx),
        }
        cx.notify();
    }
    pub(super) fn shortcut_search(&self) -> Vec<String> {
        KEYS.iter()
            .map(|&(id, _)| format!("{} {}", self.sc(id), self.bindings.get(id)))
            .collect()
    }
    pub(super) fn shortcut_hint(&self, id: &str) -> Div {
        let mut row = ui::row()
            .gap(px(3.))
            .text_color(self.theme.muted)
            .text_size(px(10.));
        let keys = self.bindings.get(id);
        if keys == DOUBLE {
            return row.child(ui::keycap(self.theme, self.sc("doubleShift")));
        }
        if keys.is_empty() {
            return row;
        }
        let mut rest = keys;
        while let Some((part, tail)) = rest.split_once('+').filter(|(part, _)| !part.is_empty()) {
            row = row.child(ui::keycap(self.theme, part)).child("+");
            rest = tail;
        }
        row.child(ui::keycap(self.theme, rest))
    }
    fn record(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let was = self.bindings.recording == Some(id);
        self.bindings.cancel();
        self.bindings.recording = (!was).then_some(id);
        cx.notify();
    }
    pub(super) fn shortcut_page(&self, voice_only: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let locked = self.bindings.recording.is_some();
        let mut body = ui::col().flex_none();
        if !voice_only {
            let reset = ui::button_state(
                t,
                "reset-shortcuts",
                Secondary,
                Regular,
                locked,
                self.sc("resetAll"),
            )
            .when(!locked, |d| {
                d.on_click(cx.listener(|this, _, _, cx| this.save_binding(None, cx)))
            });
            body = body
                .child(
                    ui::row()
                        .justify_between()
                        .child(ui::heading(
                            self.labels["prefs"]["menu"]["shortcuts"]
                                .as_str()
                                .unwrap_or_default()
                                .to_string(),
                        ))
                        .child(reset),
                )
                .child(
                    div()
                        .my_4()
                        .text_color(t.muted)
                        .child(self.sc("description")),
                );
        }
        for (id, default) in KEYS {
            if voice_only && id != VOICE {
                continue;
            }
            let active = self.bindings.recording == Some(id);
            let keys = self.bindings.get(id);
            let label = if active {
                div().child(self.sc("recording"))
            } else if keys.is_empty() {
                div().child(self.sc("unassigned"))
            } else {
                self.shortcut_hint(id)
            };
            let capture = ui::button(t, ("shortcut", id_index(id)), Secondary, Regular, label)
                .w(px(180.))
                .px_1()
                .overflow_hidden()
                .when(active, |d| d.border_color(t.accent).bg(t.active))
                .on_click(cx.listener(move |this, _, _, cx| this.record(id, cx)));
            let action = |key: &'static str, value: &'static str, disabled: bool| {
                ui::button_state(
                    t,
                    (key, id_index(id)),
                    Secondary,
                    Compact,
                    disabled,
                    self.sc(key),
                )
                .px_2()
                .text_size(px(12.))
                .when(!disabled, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.save_binding(Some((id, value)), cx)
                    }))
                })
            };
            body = body.child(
                ui::row_gap()
                    .border_t_1()
                    .border_color(t.card_border)
                    .py_3()
                    .child(div().flex_1().min_w_0().child(self.sc(id)))
                    .child(capture)
                    .child(action("clear", "", locked || keys.is_empty()))
                    .child(action("reset", default, locked || keys == default)),
            );
        }
        body.child(
            div()
                .border_t_1()
                .border_color(t.card_border)
                .pt_3()
                .text_size(px(12.))
                .text_color(t.muted)
                .child(self.sc("recordHint")),
        )
    }
}
fn id_index(id: &str) -> usize {
    KEYS.iter().position(|v| v.0 == id).expect("known shortcut")
}

impl Workbench {
    pub(super) fn sync_recording(&mut self, cx: &Context<Self>) {
        if self.bindings.recording.is_some() {
            let section = if self.tools.page == Some(Command::Settings) {
                self.current_settings_key(cx)
            } else {
                ""
            };
            if !matches!(section, "shortcuts" | "voiceRecognition")
                || (section == "voiceRecognition"
                    && self.bindings.recording.is_some_and(|id| id != VOICE))
            {
                self.bindings.cancel();
            }
        }
    }
    fn can_route(&self, w: &Window) -> bool {
        !w.has_active_prompt()
            && !self.onboarding.open
            && !self.settings_modal_open()
            && self.chrome.close_dialog.is_none()
            && self.chrome.confirm.is_none()
            && self.chrome.project_open.is_none()
            && self.chrome.menu.is_none()
            && self.chrome.quick.is_none()
            && self.chrome.launch.is_none()
            && self.chrome.project_form.is_none()
            && !self.chrome.links.visible()
            && self.chrome.commands.popup.is_none()
    }
    pub(super) fn modifiers(
        &mut self,
        e: &gpui::ModifiersChangedEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_route(w) {
            self.bindings.cancel();
            return;
        }
        let m = e.modifiers;
        if self.bindings.shift.update(m, Instant::now()) {
            if let Some(action) = self.bindings.recording {
                if action == SEARCH {
                    self.save_binding(Some((SEARCH, DOUBLE)), cx);
                }
            } else if self.bindings.get(SEARCH) == DOUBLE {
                self.quick_open(cx);
            }
        }
    }
    pub(super) fn side_button(
        &mut self,
        e: &gpui::MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bindings.shift = Shift::default();
        let key = match e.button {
            MouseButton::Navigate(NavigationDirection::Back) => "MouseBack",
            MouseButton::Navigate(NavigationDirection::Forward) => "MouseForward",
            _ => return,
        };
        if self.dispatch_binding(e.modifiers, key, false, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
        }
    }
    pub(super) fn shortcut_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.bindings.shift = Shift::default();
        let k = &e.keystroke;
        if self.dispatch_binding(k.modifiers, &k.key, e.is_held, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return true;
        }
        false
    }
    fn dispatch_binding(
        &mut self,
        m: Modifiers,
        k: &str,
        held: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_route(w) {
            return false;
        }
        if let Some(action) = self.bindings.recording {
            if k == "escape" {
                self.bindings.cancel();
                cx.notify();
            } else if !held {
                if valid(m, k) {
                    self.save_binding(Some((action, &chord(m, k))), cx);
                } else {
                    self.toast(ui::Toast::Warning, self.sc("invalid"), cx);
                    cx.notify();
                }
            }
            return true;
        }
        if !valid(m, k) {
            return false;
        }
        let Some(id) = self.bindings.lookup(&chord(m, k)) else {
            return false;
        };
        let term = self
            .active_terminal()
            .filter(|t| t.focus_handle(cx).is_focused(w))
            .cloned();
        if term.as_ref().is_some_and(|t| t.read(cx).composing())
            || self.tools.field().is_some_and(|i| i.read(cx).composing())
        {
            return false;
        }
        if id == "clearInput" && term.is_none() {
            return false;
        }
        if held {
            return true;
        }
        match id {
            SEARCH => self.quick_open(cx),
            "globalTextSearch" => self.action(Command::Search, cx),
            "newSession" => self.action(Command::Sessions, cx),
            "toggleBottomRunner" => {
                self.tools.page = None;
                self.chrome.docks.toggle(1);
                cx.notify();
            }
            "toggleSidebar" => {
                self.project.model.sidebar = !self.project.model.sidebar;
                self.changed(cx);
            }
            "nextTab" => self.action(Command::Next, cx),
            "openSettings" => self.action(Command::Settings, cx),
            "closeTab" => {
                if self.tools.page.is_some() {
                    self.tools.page = None;
                    cx.notify();
                } else if self.tools.inline_diff {
                    self.tools.inline_diff = false;
                    cx.notify();
                } else if let Some(job) = self.chrome.docks.focus.filter(|id| {
                    term.is_some() && self.chrome.docks.jobs.iter().any(|j| j.id == *id)
                }) {
                    self.close_job(job, cx);
                } else {
                    self.action(Command::Close, cx);
                }
            }
            "clearInput" => {
                if let Some(t) = term {
                    t.update(cx, |t, cx| t.insert_command("\x15".into(), cx));
                }
            }
            VOICE => {
                let start = !self.voice.busy;
                self.voice_action(crate::voice::Mode::Record, None, cx);
                if start && self.voice.recording && !k.starts_with("Mouse") {
                    self.voice.local_key = Some(k.to_owned());
                }
            }
            _ => return false,
        }
        true
    }
}
// 仅从 --smoke 的隔离数据库执行。
pub(super) fn smoke(view: &gpui::Entity<Workbench>, w: &mut Window, cx: &mut gpui::App) {
    let press = |key: &'static str, w: &mut Window, cx: &mut gpui::App| {
        w.dispatch_keystroke(gpui::Keystroke::parse(key).expect("shortcut"), cx)
    };
    let before = view.read(cx).project.model.sidebar;
    view.update(cx, |v, cx| {
        v.tools.prefs = "shortcuts";
        v.action(Command::Settings, cx);
        v.record("toggleSidebar", cx);
    });
    assert!(press("ctrl-n", w, cx));
    assert_eq!(view.read(cx).bindings.recording, Some("toggleSidebar"));
    assert!(press("alt-b", w, cx));
    assert_eq!(view.read(cx).bindings.get("toggleSidebar"), "Alt+B");
    assert_eq!(
        Bindings::load(&view.read(cx).database)
            .expect("reload")
            .get("toggleSidebar"),
        "Alt+B"
    );
    view.update(cx, |v, cx| v.record("nextTab", cx));
    w.dispatch_event(
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button: MouseButton::Navigate(NavigationDirection::Back),
            position: gpui::point(px(150.), px(100.)),
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    assert_eq!(view.read(cx).bindings.get("nextTab"), "Alt+MouseBack");
    view.update(cx, |v, cx| v.record("closeTab", cx));
    assert!(press("escape", w, cx));
    assert!(view.read(cx).bindings.recording.is_none());
    assert!(press("escape", w, cx));
    assert!(!press("ctrl-b", w, cx));
    assert!(press("alt-b", w, cx));
    assert_ne!(view.read(cx).project.model.sidebar, before);
    view.update(cx, |v, cx| v.save_binding(None, cx));
    assert!(press("ctrl-b", w, cx));
    assert_eq!(view.read(cx).project.model.sidebar, before);
    view.update(cx, |v, _| v.tools.prefs = "general");
    for shift in [true, false, true, false] {
        w.dispatch_event(
            gpui::PlatformInput::ModifiersChanged(gpui::ModifiersChangedEvent {
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
                ..Default::default()
            }),
            cx,
        );
    }
    assert!(view.read(cx).chrome.quick.is_some(), "double shift");
    assert!(press("escape", w, cx));
    assert!(view.read(cx).chrome.quick.is_none());
    println!("SHORTCUTS_OK conflict capture cancel rebind reload reset");
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bindings_follow_original_defaults_and_labels() {
        let src = include_str!("../../assets/shortcuts.ts");
        for (id, key) in KEYS {
            assert!(
                src.replace(" + ", "+")
                    .replace(": ", ":")
                    .replace(", keys", ",keys")
                    .contains(&format!("id:\"{id}\",keys:\"{key}\"")),
                "{id}"
            );
            for i in 0..crate::style::LOCALES.len() {
                assert!(crate::style::locale(i)["prefs"]["shortcuts"][id].is_string());
            }
        }
    }
    #[test]
    fn guard_terminal_input_and_mouse() {
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        for k in ["a", "c", "v", "escape", "process", "dead"] {
            assert!(!valid(ctrl, k));
        }
        for k in ["a", "backspace", "enter", "f25"] {
            assert!(!valid(Default::default(), k));
        }
        for k in ["MouseBack", "MouseForward", "f1", "f24"] {
            assert!(valid(Default::default(), k));
        }
        assert_eq!(chord(ctrl, "MouseBack"), "Ctrl+MouseBack");
        assert_eq!(chord(ctrl, "tab"), "Ctrl+Tab");
    }
    #[test]
    fn global_voice_key_tracks_keyboard_binding_and_pauses_during_capture() {
        let mut b = Bindings::default();
        assert_eq!(b.global_voice_key(), "Ctrl+Shift+V");
        b.values = b.change(VOICE, "Ctrl+Q").expect("custom voice shortcut");
        assert_eq!(b.global_voice_key(), "Ctrl+Q");
        b.recording = Some(VOICE);
        assert_eq!(b.global_voice_key(), "");
        b.cancel();
        assert_eq!(b.global_voice_key(), "Ctrl+Q");
        for key in ["MouseBack", "Alt+MouseForward", ""] {
            b.values = b.change(VOICE, key).expect("local or cleared");
            assert_eq!(b.global_voice_key(), "");
            assert_eq!(b.voice_key(), key);
        }
    }
    #[test]
    fn clear_reassign_conflicting_restore_and_voice() {
        let mut b = Bindings::default();
        b.values = b.change("newSession", "").expect("clear");
        assert_eq!(b.lookup("Ctrl+N"), None);
        b.values = b.change(VOICE, "Ctrl+N").expect("voice");
        assert_eq!(b.change("newSession", "Ctrl+N").expect_err("taken"), VOICE);
        b.values = b.change(VOICE, default_key(VOICE)).expect("reset voice");
        b.values = b.change("newSession", "Ctrl+N").expect("reset");
        assert!(b.values.is_empty());
    }
    #[test]
    fn double_shift_requires_two_isolated_releases() {
        let mut s = Shift::default();
        let t = Instant::now();
        let down = Modifiers {
            shift: true,
            ..Default::default()
        };
        let up = Modifiers::default();
        for ms in [0, 350, 600] {
            let now = t + Duration::from_millis(ms);
            assert!(!s.update(down, now));
            assert!(!s.update(down, now));
            assert_eq!(s.update(up, now), ms == 600);
        }
        assert!(!s.update(up, t + Duration::from_millis(650)));
    }
}
