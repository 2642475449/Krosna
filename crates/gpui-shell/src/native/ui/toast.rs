use super::{col, icon_button, popup_surface, row, tokens, ControlSize};
use crate::{layout::STATUS, shell::symbol, style::Theme, Workbench};
use gpui::{canvas, div, prelude::*, px, Context, MouseButton, Rgba, Task, Window};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toast {
    Success,
    Info,
    Warning,
    Error,
}

impl Toast {
    fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Success => 3,
            Self::Info => 5,
            Self::Warning | Self::Error => 8,
        })
    }
}

struct Notice {
    id: usize,
    kind: Toast,
    text: String,
    remaining: Duration,
    running_since: Option<Instant>,
}

impl Notice {
    fn advance(&mut self, now: Instant) {
        if let Some(start) = self.running_since {
            self.running_since = Some(now);
            self.remaining = self.remaining.saturating_sub(now.duration_since(start));
        }
    }

    fn hover(&mut self, over: bool, now: Instant) {
        self.advance(now);
        self.running_since = (!over).then_some(now);
    }
}

#[derive(Default)]
pub(crate) struct Toasts {
    items: Vec<Notice>,
    paste_progress: Option<String>,
    update_progress: Option<String>,
    next: usize,
    timer: Option<Task<()>>,
    theme: Option<Theme>,
}

fn normalize_text(text: &str) -> String {
    let mut normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if let Some((offset, _)) = normalized.char_indices().nth(300) {
        normalized.truncate(offset);
        normalized.push('…');
    }
    normalized
}

impl Toasts {
    fn push(&mut self, kind: Toast, text: String, now: Instant) {
        if self.items.len() == 3 {
            self.items.remove(0);
        }
        self.next += 1;
        // 规范化换行并限制长消息排版开销；裸 \r 会导致 DirectWrite 同行叠字。
        let text = normalize_text(&text);
        self.items.push(Notice {
            id: self.next,
            kind,
            text,
            remaining: kind.duration(),
            running_since: Some(now),
        });
    }

    fn dismiss(&mut self, id: usize) {
        self.items.retain(|item| item.id != id);
    }

    fn tick(&mut self, now: Instant) {
        self.items.retain_mut(|item| {
            item.advance(now);
            !item.remaining.is_zero()
        });
    }

    // 仅刷新通知实体；没有倒计时运行时停止唤醒窗口。
    fn schedule(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if !self.items.iter().any(|item| item.running_since.is_some()) {
            self.timer = None;
        } else if self.timer.is_none() {
            self.timer = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if this
                    .update(cx, |this, cx| {
                        this.tick(Instant::now());
                        this.schedule(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }));
        }
    }
}

impl Workbench {
    pub(crate) fn copied(&self, key: &str) -> bool {
        self.copy_feedback
            .as_ref()
            .is_some_and(|(active, _)| active == key)
    }

    // 后一次复制替换并取消前一次的复位任务。
    pub(crate) fn confirm_copy(&mut self, key: String, cx: &mut Context<Self>) {
        let reset = cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.copy_feedback = None;
                cx.notify();
            });
        });
        self.copy_feedback = Some((key, reset));
        cx.notify();
    }

    pub(crate) fn toast_copied(&self, cx: &mut Context<Self>) {
        if let Some(message) = self.labels["common"]["copied"].as_str() {
            self.toast(Toast::Success, message.to_owned(), cx);
        }
    }

    pub(crate) fn toast(&self, kind: Toast, text: String, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            return;
        }
        self.toasts.update(cx, |stack, cx| {
            stack.theme = Some(self.theme);
            stack.push(kind, text, Instant::now());
            stack.schedule(cx);
        });
    }

    pub(crate) fn toast_layer(&self, cx: &mut Context<Self>) -> gpui::Entity<Toasts> {
        // 跟随当前终端的实际处理状态，切换会话时不会留下过期通知。
        let progress = self
            .active_terminal()
            .filter(|term| term.read(cx).preparing_image())
            .and_then(|_| self.labels["links"]["clipboardImagePreparing"].as_str());
        let update_progress = self
            .chrome
            .checking_update
            .then(|| self.quick_label("checkingForUpdate"));
        let stack = self.toasts.read(cx);
        if stack.paste_progress.as_deref() != progress
            || stack.update_progress != update_progress
            || stack.theme.is_some_and(|t| t.panel != self.theme.panel)
        {
            self.toasts.update(cx, |stack, cx| {
                stack.paste_progress = progress.map(str::to_owned);
                stack.update_progress = update_progress;
                stack.theme = Some(self.theme);
                cx.notify();
            });
        }
        self.toasts.clone()
    }
}

// 图标外圈展示剩余时间，不占用正文宽度。
fn countdown(color: Rgba, fraction: f32, glyph: &'static str) -> impl IntoElement {
    row()
        .relative()
        .size(px(24.))
        .justify_center()
        .rounded_full()
        .bg(Rgba { a: 0.09, ..color })
        .text_color(color)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    super::motion::arc(bounds, window, fraction, 1.6, color);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
        .child(symbol(glyph, 14.))
}

impl Render for Toasts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layer = col()
            .absolute()
            .bottom(px(STATUS + 12.))
            .right(px(16.))
            .items_end()
            .gap(px(8.));
        let Some(t) = self.theme else { return layer };
        for item in &self.items {
            let id = item.id;
            let (color, glyph) = match item.kind {
                Toast::Success => (t.green, "check"),
                Toast::Info => (t.accent, "info"),
                Toast::Warning => (t.yellow, "warning"),
                Toast::Error => (t.danger, "close"),
            };
            let fraction = item.remaining.as_secs_f32() / item.kind.duration().as_secs_f32();
            let elapsed = item.kind.duration().saturating_sub(item.remaining);
            let opacity = (elapsed.as_secs_f32() / 0.16)
                .min(item.remaining.as_secs_f32() / 0.14)
                .clamp(0., 1.);
            let close = icon_button(
                t,
                ("toast-close", id),
                ControlSize::IconSm,
                symbol("close", 13.),
            )
            .size(px(22.))
            .opacity(if item.running_since.is_none() { 1. } else { 0. })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.dismiss(id);
                this.schedule(cx);
            }));
            layer = layer.child(
                popup_surface(t)
                    .relative()
                    .id(("toast", id))
                    .rounded(px(12.))
                    .opacity(if item.running_since.is_some() {
                        opacity
                    } else {
                        1.
                    })
                    .shadow_md()
                    .min_w(px(128.))
                    .max_w(px(356.))
                    .on_mouse_down(MouseButton::Left, |_, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if let Some(item) = this.items.iter_mut().find(|n| n.id == id) {
                            item.hover(*over, Instant::now());
                            this.schedule(cx);
                        }
                    }))
                    .child(
                        row()
                            .pl(px(12.))
                            .pr(px(6.))
                            .py(px(10.))
                            .gap(px(6.))
                            .child(countdown(color, fraction, glyph))
                            .child(
                                div()
                                    .ml(px(4.))
                                    .flex_shrink(1.)
                                    .min_w_0()
                                    .overflow_hidden()
                                    .line_clamp(5)
                                    .text_size(px(tokens::TEXT_BODY))
                                    .line_height(px(20.))
                                    .child(item.text.clone()),
                            )
                            .child(close),
                    ),
            );
        }
        for text in [&self.paste_progress, &self.update_progress]
            .into_iter()
            .flatten()
        {
            layer = layer.child(
                popup_surface(t)
                    .relative()
                    .rounded(px(12.))
                    .shadow_md()
                    .px(px(14.))
                    .py(px(10.))
                    .child(
                        row()
                            .gap(px(10.))
                            .text_size(px(tokens::TEXT_BODY))
                            .line_height(px(24.))
                            .child(div().text_color(t.accent).child(symbol("info", 16.)))
                            .child(text.clone()),
                    ),
            );
        }
        layer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_pauses_only_one_clock_and_resume_preserves_remaining_time() {
        let start = Instant::now();
        let mut stack = Toasts::default();
        stack.push(Toast::Success, "a".into(), start);
        stack.push(Toast::Info, "b".into(), start);
        stack.items[0].hover(true, start + Duration::from_secs(1));
        stack.tick(start + Duration::from_secs(6));
        assert_eq!(stack.items.len(), 1);
        assert_eq!(stack.items[0].remaining, Duration::from_secs(2));
        stack.items[0].hover(false, start + Duration::from_secs(7));
        stack.tick(start + Duration::from_secs(9));
        assert!(stack.items.is_empty());
    }

    #[test]
    fn long_unicode_message_is_bounded() {
        let mut stack = Toasts::default();
        stack.push(Toast::Error, "错误".repeat(500), Instant::now());
        assert_eq!(stack.items[0].text, format!("{}…", "错误".repeat(150)));
    }

    #[test]
    fn carriage_returns_are_normalized_to_newlines() {
        let mut stack = Toasts::default();
        stack.push(
            Toast::Error,
            "同步更改 · Rebasing (1/4)\rerror: could not apply\r\nhint: resolve".into(),
            Instant::now(),
        );
        assert_eq!(
            stack.items[0].text,
            "同步更改 · Rebasing (1/4)\nerror: could not apply\nhint: resolve"
        );
    }

    #[test]
    fn stack_evicts_oldest_and_ignores_stale_close() {
        let mut stack = Toasts::default();
        for kind in [Toast::Success, Toast::Warning, Toast::Error, Toast::Info] {
            stack.push(kind, "test".into(), Instant::now());
        }
        stack.dismiss(1);
        assert_eq!(stack.items.len(), 3);
        stack.dismiss(3);
        assert_eq!(stack.items.iter().map(|n| n.id).collect::<Vec<_>>(), [2, 4]);
    }
}

#[test]
#[ignore = "requires a Windows desktop"]
fn toast_interaction_in_window() {
    use crate::{style::Command, Database};
    use gpui::{point, size, Bounds, MouseMoveEvent, PlatformInput, WindowBounds, WindowOptions};

    let dir = tempfile::tempdir().expect("project");
    let root = dunce::canonicalize(dir.path()).expect("root");
    let db =
        Database::connect(rusqlite::Connection::open_in_memory().expect("sqlite")).expect("db");
    let (send, result) = std::sync::mpsc::channel();
    gpui_platform::application().run(move |cx| {
        let bounds = Bounds::centered(None, size(px(840.), px(560.)), cx);
        let window = cx.open_window(
            WindowOptions {
                focus: false,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(move |cx| {
                    let mut this = Workbench::new(root, db, w, cx);
                    this.action(Command::Settings, cx);
                    this.select_settings_section("voiceRecognition", cx);
                    let palette = if std::env::var_os("KROSNA_TEST_LIGHT").is_some() {
                        2
                    } else {
                        0
                    };
                    this.apply_theme_mode(palette, w, cx);
                    this.git_error_toast(&crate::git::Action::Refresh, "noRepo", cx);
                    assert!(this.toasts.read(cx).items.is_empty());
                    let reason = "fatal: unable to access remote\nFailed to connect to server";
                    this.git_error_toast(&crate::git::Action::Fetch, reason, cx);
                    let notices = &this.toasts.read(cx).items;
                    assert_eq!(notices.len(), 1);
                    assert_eq!(notices[0].kind, Toast::Error);
                    assert!(notices[0].text.contains(reason));
                    this.voice.message = this.vt("networkError");
                    this.toast(Toast::Error, this.voice.message.clone(), cx);
                    this.toast(Toast::Info, this.vt("saved"), cx);
                    let id = this.project.model.create_session(
                        crate::model::Agent::Antigravity,
                        this.project.root.clone(),
                    );
                    this.stop_terminal(id, true, w, cx);
                    let notices = &this.toasts.read(cx).items;
                    assert_eq!(notices.len(), 3);
                    assert_eq!(notices[2].kind, Toast::Success);
                    assert_eq!(notices[2].text, this.t("sessionArchived"));
                    assert!(!notices[2].text.is_empty());
                    let stack = this.toasts.clone();
                    let window = w.window_handle();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(1600))
                            .await;
                        window
                            .update(cx, |_, w, cx| {
                                let size = w.viewport_size();
                                w.dispatch_event(
                                    PlatformInput::MouseMove(MouseMoveEvent {
                                        position: point(
                                            size.width - px(110.),
                                            size.height - px(68.),
                                        ),
                                        pressed_button: None,
                                        modifiers: Default::default(),
                                    }),
                                    cx,
                                );
                            })
                            .expect("move");
                        let hovered = stack.update(cx, |s, _| {
                            s.items.len() == 3 && s.items[2].running_since.is_none()
                        });
                        let focus_preserved = window
                            .update(cx, |_, w, cx| {
                                let focus = w.focused(cx);
                                let size = w.viewport_size();
                                crate::smoke::drag(
                                    w,
                                    cx,
                                    f32::from(size.width) - 34.,
                                    f32::from(size.height) - 68.,
                                    0.,
                                    0.,
                                );
                                focus == w.focused(cx)
                            })
                            .expect("click");
                        let remaining = stack.update(cx, |s, _| s.items.len());
                        let _ = send.send((hovered, focus_preserved, remaining));
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                    this
                })
            },
        );
        cx.spawn(async move |_| {
            window.await.expect("window");
        })
        .detach();
    });
    assert_eq!(
        result.try_recv().expect("interaction result"),
        (true, true, 2)
    );
}
