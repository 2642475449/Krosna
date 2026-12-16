mod diff;
mod document;
mod input;
#[path = "../../src/preview.rs"]
mod preview;
mod terminal;
mod workbench;
use gpui::{
    div, prelude::*, px, rgb, rgba, size, App, Bounds, Context, Entity, EntityInputHandler,
    FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseMoveEvent, Window, WindowBounds,
    WindowOptions,
};
use input::Input;

struct Probe {
    fields: [Entity<Input>; 2],
    menu: FocusHandle,
    restore: Option<usize>,
    split: f32,
    dragging: bool,
    check: Option<u8>,
}

impl Probe {
    fn focused(&self, window: &Window, cx: &App) -> Option<usize> {
        self.fields
            .iter()
            .position(|e| e.focus_handle(cx).is_focused(window))
    }
    fn focus(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        for field in &self.fields {
            field.update(cx, |input, cx| input.cancel_composition(cx));
        }
        self.restore = None;
        self.fields[n].focus_handle(cx).focus(window, cx);
        cx.notify();
    }
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.restore.is_some() {
            return;
        }
        self.dragging = false;
        let n = self.focused(window, cx).unwrap_or(0);
        self.restore = Some(n);
        self.fields[n].update(cx, |input, cx| input.cancel_composition(cx));
        self.menu.focus(window, cx);
        cx.notify();
    }
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(n) = self.restore {
            self.focus(n, window, cx);
        }
    }
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" if self.restore.is_some() => self.close(window, cx),
            "f1" if self.restore.is_none() => self.open(window, cx),
            "f6" if self.restore.is_none() => {
                self.focus(1 - self.focused(window, cx).unwrap_or(0), window, cx)
            }
            _ if self.restore.is_none() => return,
            _ => {}
        }
        cx.stop_propagation();
        window.prevent_default();
    }
    fn smoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.check else { return };
        let n = (step / 3 % 2) as usize;
        match step % 3 {
            0 => {
                self.focus(n, window, cx);
                self.fields[n].update(cx, |input, cx| {
                    input.replace_text_in_range(None, "中文🙂", window, cx);
                    input.replace_and_mark_text_in_range(None, "pinyin", None, window, cx);
                });
                self.open(window, cx);
            }
            1 => {
                assert!(self.menu.is_focused(window));
                assert_eq!(self.focused(window, cx), None);
                for field in &self.fields {
                    field.update(cx, |input, cx| {
                        assert!(input.marked_text_range(window, cx).is_none());
                        let before = input.text();
                        input.replace_text_in_range(None, "blocked", window, cx);
                        assert_eq!(input.text(), before);
                    });
                }
                self.close(window, cx);
            }
            _ => {
                assert_eq!(self.focused(window, cx), Some(n));
                assert_eq!(
                    self.fields[n].read(cx).text().matches("中文🙂").count(),
                    (step / 6 + 1) as usize
                );
            }
        }
        if step >= 29 {
            println!(
                "GPUI_OK focus=10 commit=10 preedit_cancel=10 blocked=20 scale={}",
                window.scale_factor()
            );
            self.check = None;
            cx.quit();
        } else {
            self.check = Some(step + 1);
            cx.on_next_frame(window, Self::smoke);
            cx.notify();
        }
    }
}
fn button(id: &'static str, label: &'static str) -> impl StatefulInteractiveElement + IntoElement {
    div()
        .id(id)
        .rounded_md()
        .px_4()
        .py_2()
        .bg(rgb(0x265952))
        .text_color(rgb(0xecfff8))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x38756b)))
        .child(label)
}
impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let left = px(width * self.split);
        let panel = |n: usize| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap_4()
                .p_5()
                .bg(rgb(0x191e25))
                .child(if n == 0 {
                    "左侧输入区  /  A"
                } else {
                    "右侧输入区  /  B"
                })
                .child(self.fields[n].clone())
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x101519))
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(0xd9e5ed))
            .capture_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if this.dragging && e.dragging() {
                    this.split = (f32::from(e.position.x) / width.max(1.)).clamp(0.28, 0.72);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .child("Krosna    /    GPUI     ·     F6 切换焦点")
                    .child(button("more", "更多    F1").on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.open(window, cx)),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().w(left).h_full().child(panel(0)))
                    .child(
                        div()
                            .w(px(7.))
                            .h_full()
                            .cursor_col_resize()
                            .bg(rgb(0x394752))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.dragging = true),
                            ),
                    )
                    .child(panel(1)),
            )
            .when(self.restore.is_some(), |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .track_focus(&self.menu)
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(rgba(0x00000099))
                        .child(
                            div()
                                .w(px((width * 0.56).max(300.)))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .rounded_lg()
                                .p_5()
                                .bg(rgb(0x26303a))
                                .child("输入焦点  /  Focus")
                                .child(button("back", "回到原输入区    Esc").on_click(
                                    cx.listener(|this, _, window, cx| this.close(window, cx)),
                                ))
                                .child(button("switch", "切换到另一栏").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.focus(1 - this.restore.unwrap_or(0), window, cx)
                                    },
                                ))),
                        ),
                )
            })
    }
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--workbench")) {
        return workbench::run();
    }
    let smoke = std::env::args().any(|a| a == "--smoke");
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(940.), px(480.)), cx);
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: !smoke,
                ..Default::default()
            },
            move |window, cx| {
                cx.new(|cx| {
                    let fields = [
                        cx.new(|cx| Input::new("Krosna  ", cx)),
                        cx.new(|cx| Input::new("GPUI  ", cx)),
                    ];
                    fields[0].focus_handle(cx).focus(window, cx);
                    if smoke {
                        cx.on_next_frame(window, Probe::smoke);
                    }
                    Probe {
                        fields,
                        menu: cx.focus_handle(),
                        restore: None,
                        split: 0.5,
                        dragging: false,
                        check: smoke.then_some(0),
                    }
                })
            },
        );
        cx.spawn(async move |_| {
            if let Err(e) = result.await {
                eprintln!("GPUI: {e:?}");
                std::process::exit(1);
            }
        })
        .detach();
        if !smoke {
            cx.activate(true);
        }
    });
}
