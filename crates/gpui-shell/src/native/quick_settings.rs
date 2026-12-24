use super::{
    layout::{RAIL, STATUS},
    shell::{symbol, Popup},
    style::Command,
    Workbench,
};
use gpui::{div, prelude::*, px, Context, Div, Window};
use semver::Version;

const MODES: [(&str, usize, &str); 3] = [
    ("light", 2, "sun"),
    ("dark", 0, "moon"),
    ("system", 4, "monitor"),
];
const LANGS: [(&str, usize); 3] = [("zh_CN", 1), ("en", 2), ("ja", 0)];

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Menu {
    main: usize,
    child: Option<usize>,
    keyboard: bool,
}
impl Menu {
    fn navigate(&mut self, key: &str) {
        let (i, len) = match &mut self.child {
            Some(i) => (i, 3),
            None => (&mut self.main, 4),
        };
        *i = match key {
            "up" => (*i + len - 1) % len,
            "down" => (*i + 1) % len,
            "home" => 0,
            "end" => len - 1,
            _ => return,
        };
        self.keyboard = true;
    }
}

use super::ui::row;
impl Workbench {
    pub(super) fn quick_label(&self, key: &str) -> String {
        self.labels["prefs"]["quickMenu"][key]
            .as_str()
            .unwrap_or(key)
            .to_owned()
    }
    fn choice_index(&self, main: usize) -> usize {
        if main == 0 {
            if self.project.preferences.follow_system {
                2
            } else if self.project.palette < 2 {
                1
            } else {
                0
            }
        } else {
            LANGS
                .iter()
                .position(|(_, i)| *i == self.project.language)
                .unwrap_or_default()
        }
    }
    fn choice_label(&self, main: usize, i: usize) -> String {
        let prefs = &self.labels["prefs"];
        let label = if main == 0 {
            &prefs["general"]["appearance"][MODES[i].0]
        } else {
            &prefs["languageName"][LANGS[i].0]
        };
        label.as_str().unwrap_or_default().to_owned()
    }
    fn activate_pref(
        &mut self,
        mut menu: Menu,
        sub: bool,
        i: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sub {
            if menu.main == 0 {
                self.apply_theme_mode(MODES[i].1, w, cx);
            } else {
                self.project.language = LANGS[i].1;
                self.update_theme(cx);
            }
            menu.child = None;
        } else {
            match i {
                0 | 1 => {
                    menu.child = if menu.main == i && menu.child.is_some() {
                        None
                    } else {
                        Some(self.choice_index(i))
                    };
                    menu.main = i;
                }
                2 => {
                    self.chrome.menu = None;
                    if self.tools.page != Some(Command::Settings) {
                        self.action(Command::Settings, cx);
                    }
                    cx.notify();
                    return;
                }
                _ => {
                    self.chrome.menu = None;
                    self.check_version(w, cx);
                    return;
                }
            }
        }
        self.popup(Popup::Prefs(menu), 0., 0., cx)
    }
    pub(super) fn quick_settings_key(
        &mut self,
        mut menu: Menu,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        menu.keyboard = true;
        match key {
            "left" | "escape" if menu.child.is_some() => menu.child = None,
            "escape" | "tab" => {
                self.chrome.menu = None;
                cx.notify();
                return;
            }
            "right" if menu.main < 2 && menu.child.is_none() => {
                menu.child = Some(self.choice_index(menu.main))
            }
            "enter" | "space" => {
                return self.activate_pref(
                    menu,
                    menu.child.is_some(),
                    menu.child.unwrap_or(menu.main),
                    w,
                    cx,
                )
            }
            "up" | "down" | "home" | "end" => menu.navigate(key),
            _ => return,
        }
        self.popup(Popup::Prefs(menu), 0., 0., cx)
    }
    pub(super) fn quick_settings_view(
        &self,
        menu: Menu,
        root: Div,
        w: f32,
        h: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let x = RAIL + 3.;
        let width = 224f32.min((w - x - 8.).max(1.));
        let y = (h - STATUS - 8. - 163.).max(4.);
        let panel = |x: f32, y: f32, width: f32| {
            super::ui::popup_surface(t)
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .py(px(4.))
                .text_size(px(14.))
        };
        let item = |sub: bool, i: usize, highlight: bool| {
            row()
                .id((
                    if sub {
                        "quick-setting-option"
                    } else {
                        "quick-setting"
                    },
                    i,
                ))
                .w_full()
                .h(px(36.))
                .px(px(16.))
                .gap(px(8.))
                .cursor_pointer()
                .when(highlight, |d| d.bg(t.hover))
                .hover(move |s| s.bg(t.hover))
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.activate_pref(
                        Menu {
                            keyboard: false,
                            ..menu
                        },
                        sub,
                        i,
                        w,
                        cx,
                    )
                }))
        };
        let mut main = panel(x, y, width);
        for (i, key) in ["theme", "language", "settings", "checkVersion"]
            .into_iter()
            .enumerate()
        {
            if i == 2 {
                main = main.child(div().h(px(1.)).my(px(4.)).bg(t.sidebar_border));
            }
            let expanded = menu.main == i && menu.child.is_some();
            let label = match i {
                2 => self.t("settings"),
                3 if self.chrome.checking_update => self.quick_label("checkingForUpdate"),
                _ => self.quick_label(key),
            };
            let mut entry = item(false, i, expanded || (menu.keyboard && menu.main == i))
                .when(i == 3 && self.chrome.checking_update, |d| {
                    d.child(crate::ui::rotating_icon(
                        gpui::svg()
                            .data(include_bytes!("voice/loading.svg").as_slice())
                            .size(px(12.))
                            .text_color(t.muted),
                    ))
                })
                .child(div().flex_1().truncate().child(label));
            if i < 2 {
                entry = entry.child(
                    row()
                        .gap(px(6.))
                        .text_color(t.muted)
                        .text_size(px(12.))
                        .child(self.choice_label(i, self.choice_index(i)))
                        .child(
                            div()
                                .text_color(if expanded { t.accent } else { t.muted })
                                .child(super::shell::symbol("right", 11.)),
                        ),
                );
            } else if i == 2 {
                entry = entry.child(self.shortcut_hint("openSettings"));
            }
            main = main.child(entry);
        }
        let backdrop = self.menu_backdrop(cx);
        let arrow = super::shell::bitmap(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 0 0 8l8 8z"/></svg>"#,
            16.,
        );
        let pointer = div()
            .absolute()
            .left(px(x - 6.))
            .top(px(y + 138.))
            .text_color(t.panel)
            .child(arrow);
        let fade = &self.chrome.menu_fade;
        let mut root = root.when(self.chrome.menu.is_some(), |d| d.child(backdrop))
            .child(fade.layer(pointer)).child(fade.layer(main));
        if let Some(focus) = menu.child {
            let sw = 192f32.min((w - x - 8.).max(1.));
            let (sx, sy) = if x + width + 4. + sw <= w - 4. {
                (x + width + 4., y)
            } else {
                (x, (y - 122.).max(4.))
            };
            let mut child = panel(sx, sy, sw);
            let selected = self.choice_index(menu.main);
            for i in 0..3 {
                let mut entry = item(true, i, menu.keyboard && focus == i);
                if menu.main == 0 {
                    entry = entry.child(
                        div()
                            .flex()
                            .text_color(if i == selected { t.accent } else { t.muted })
                            .child(symbol(MODES[i].2, 14.)),
                    );
                }
                entry = entry.child(
                    div()
                        .flex_1()
                        .truncate()
                        .child(self.choice_label(menu.main, i)),
                );
                if selected == i {
                    entry = entry.child(div().text_color(t.accent).child(symbol("check", 14.)));
                }
                child = child.child(entry);
            }
            root = root.child(fade.layer(child));
        }
        root
    }

    fn check_version(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.chrome.checking_update {
            return;
        }
        self.chrome.update_notice = None;
        self.chrome.checking_update = true;
        let direct = self.project.preferences.disable_proxy;
        let task = cx.background_spawn(async move { latest_release(direct) });
        cx.spawn_in(w, async move |this, cx| {
            let latest = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.chrome.checking_update = false;
                let current = env!("CARGO_PKG_VERSION");
                let msg = match latest {
                    Some(v) if Version::parse(current).is_ok_and(|old| v > old) => this
                        .quick_label("updateAvailable")
                        .replace("{{version}}", &v.to_string()),
                    Some(_) => this.quick_label("upToDate").replace("{{version}}", current),
                    None => this.quick_label("updateCheckFailed"),
                };
                let delay = cx.background_executor().timer(std::time::Duration::from_secs(6));
                let dismiss = cx.spawn(async move |this, cx| {
                    delay.await;
                    let _ = this.update(cx, |this, cx| {
                        this.chrome.update_notice = None;
                        cx.notify();
                    });
                });
                this.chrome.update_notice = Some((msg, dismiss));
                cx.notify();
            });
        })
        .detach();
    }
}

// 仅查询仓库配置的正式版版本号，预览版不下载或安装更新包。
fn latest_release(direct: bool) -> Option<Version> {
    use std::os::windows::process::CommandExt;
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../src-tauri/tauri.conf.json")).ok()?;
    let curl = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/curl.exe");
    for endpoint in config["plugins"]["updater"]["endpoints"]
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str())
    {
        let mut cmd = std::process::Command::new(&curl);
        cmd.creation_flags(0x08000000).args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "6",
            "--max-filesize",
            "1048576",
        ]);
        if direct {
            cmd.args(["--noproxy", "*"]);
        }
        if let Ok(out) = cmd.arg(endpoint).output() {
            if out.status.success() {
                if let Some(version) = release_version(&out.stdout) {
                    return Some(version);
                }
            }
        }
    }
    None
}
fn release_version(bytes: &[u8]) -> Option<Version> {
    let manifest: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    Version::parse(manifest["version"].as_str()?.trim_start_matches('v')).ok()
}

#[test]
fn menu_wraps_inside_current_level() {
    let mut menu = Menu::default();
    menu.navigate("up");
    assert_eq!(menu.main, 3);
    menu.navigate("down");
    assert_eq!(menu.main, 0);
    menu.child = Some(0);
    menu.navigate("up");
    assert_eq!(menu.child, Some(2));
    menu.navigate("home");
    assert_eq!(menu.child, Some(0));
    assert_eq!(menu.main, 0);
}
#[test]
fn updater_only_accepts_semantic_versions() {
    assert_eq!(
        release_version(br#"{"version":"v1.10.2"}"#),
        Some(Version::new(1, 10, 2))
    );
    assert!(release_version(br#"{"version":"invalid"}"#).is_none());
    assert!(release_version(b"{}").is_none());
}
