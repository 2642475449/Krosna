use crate::{
    diff::{Diff, Jump},
    document::Editor,
    terminal::Terminal,
};
use gpui::{
    div, prelude::*, px, rgb, rgba, size, App, Bounds, Context, Entity, EntityInputHandler,
    FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseMoveEvent, Subscription, Window,
    WindowBounds, WindowOptions,
};
use std::path::PathBuf;

const SURFACE: u32 = 0x151b24;
const BORDER: u32 = 0x2a3442;
const ACCENT: u32 = 0x76e2c5;
const MUTED: u32 = 0xaab9cb;

#[derive(PartialEq, Clone, Copy)]
enum Overlay {
    Menu,
    Quit,
}

struct Workspace {
    path: PathBuf,
    editor: Entity<Editor>,
    diff: Option<Entity<Diff>>,
    jump: Option<Subscription>,
    shells: Vec<Entity<Terminal>>,
    selected: usize,
    compare: bool,
    split: f32,
    dragging: bool,
    overlay: Option<Overlay>,
    modal: FocusHandle,
    restore: Option<FocusHandle>,
    status: String,
}

fn required<T>(result: Result<T, String>) -> T {
    result.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    })
}

fn control(
    id: &'static str,
    label: &'static str,
    active: bool,
) -> impl StatefulInteractiveElement + IntoElement {
    div()
        .id(id)
        .cursor_pointer()
        .rounded_md()
        .px_3()
        .py_1()
        .bg(rgb(if active { 0x1b403c } else { 0x222d3b }))
        .text_color(rgb(if active { ACCENT } else { 0xd2dbe6 }))
        .hover(|s| s.bg(rgb(0x304353)))
        .child(label)
}

impl Workspace {
    fn new(path: PathBuf, smoke: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| required(Editor::open(&path, cx)));
        let mut app = Self {
            path,
            editor,
            diff: None,
            jump: None,
            shells: vec![],
            selected: 0,
            compare: false,
            split: 0.345,
            dragging: false,
            overlay: None,
            modal: cx.focus_handle(),
            restore: None,
            status: String::new(),
        };
        app.new_shell(window, cx);
        app.refresh(window, cx);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |this, cx| {
                this.show(Overlay::Quit, w, cx);
                false
            })
            .unwrap_or(true)
        });
        if smoke {
            cx.on_next_frame(window, Self::test_menu);
        }
        app
    }
    fn test_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(self.compare && self.diff.is_some());
        self.show(Overlay::Menu, w, cx);
        cx.on_next_frame(w, |this, w, cx| {
            assert!(this.modal.is_focused(w));
            this.dismiss(w, cx);
            assert!(this.right(cx).is_focused(w));
            this.edit(Some(7), w, cx);
            assert!(this.editor.focus_handle(cx).is_focused(w));
            cx.on_next_frame(w, |this, w, cx| {
                this.editor.update(cx,|editor,cx|editor.replace_text_in_range(None,"/* 验证 */",w,cx));
                assert!(this.dirty(cx));
                assert!(this.save(cx));
                assert!(std::fs::read_to_string(&this.path).is_ok_and(|s|s.contains("/* 验证 */")));
                this.shells[0].focus_handle(cx).focus(w, cx);
                this.show(Overlay::Menu, w, cx);
                this.dismiss(w, cx);
                assert!(this.shells[0].focus_handle(cx).is_focused(w));
                this.shells[0].update(cx,|term,cx|term.replace_text_in_range(None,"'PTY'+'-OK'\r",w,cx));
                cx.spawn(async move |this,cx|{
                    for _ in 0..150{
                        cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                        if this.update(cx,|this,cx|{
                            if this.shells[0].read(cx).contains_output("PTY-OK"){
                                println!("WORKBENCH_OK diff editor save terminal echo menu");
                                cx.quit();
                                return true;
                            }
                            false
                        }).unwrap_or(true){return;}
                    }
                    eprintln!("PowerShell echo timeout");
                    std::process::exit(1);
                }).detach();
            });
            cx.notify();
        });
    }
    fn right(&self, cx: &App) -> FocusHandle {
        if let Some(diff) = self.diff.as_ref().filter(|_| self.compare) {
            diff.focus_handle(cx)
        } else {
            self.editor.focus_handle(cx)
        }
    }
    fn new_shell(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(w, cx);
        let cwd = self.path.parent().unwrap_or(&self.path);
        let term = cx.new(|cx| required(Terminal::new(cwd, cx)));
        term.focus_handle(cx).focus(w, cx);
        self.selected = self.shells.len();
        self.shells.push(term);
        cx.notify();
    }
    fn dirty(&self, cx: &App) -> bool {
        self.editor.read(cx).dirty()
    }
    fn refresh(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(w, cx);
        match Diff::open(&self.path, cx) {
            Ok(data) => {
                let diff = cx.new(|_| data);
                self.jump = Some(cx.subscribe_in(&diff, w, |this, _, jump: &Jump, w, cx| {
                    this.edit(Some(jump.0), w, cx)
                }));
                self.compare = true;
                diff.focus_handle(cx).focus(w, cx);
                self.diff = Some(diff);
                self.status = if self.dirty(cx) {
                    "磁盘差异不含未保存的修改".into()
                } else {
                    "双击差异行打开源码".into()
                };
            }
            Err(e) => {
                self.compare = false;
                self.status = e;
                self.editor.focus_handle(cx).focus(w, cx);
            }
        }
        cx.notify();
    }
    fn edit(&mut self, line: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(w, cx);
        if self.compare && !self.dirty(cx) {
            match Editor::open(&self.path, cx) {
                Ok(data) => self.editor = cx.new(|_| data),
                Err(e) => {
                    self.status = e;
                    cx.notify();
                    return;
                }
            }
        }
        self.status = if self.dirty(cx) {
            "已保留草稿".into()
        } else {
            "Ctrl+S 保存    Ctrl+Z 撤销".into()
        };
        self.compare = false;
        self.editor.focus_handle(cx).focus(w, cx);
        if let Some(n) = line {
            self.editor.update(cx, |e, cx| e.jump(n, w, cx));
        }
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let result = self.editor.update(cx, |e, cx| e.save(cx));
        let ok = result.is_ok();
        self.status = result.err().unwrap_or_else(|| "已保存".into());
        cx.notify();
        ok
    }
    fn show(&mut self, kind: Overlay, w: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_none() {
            self.restore = w.focused(cx);
        }
        self.editor.update(cx, |e, cx| e.cancel_composition(cx));
        self.shells[self.selected].update(cx, |t, cx| t.cancel_composition(cx));
        self.dragging = false;
        self.overlay = Some(kind);
        self.modal.focus(w, cx);
        cx.notify();
    }
    fn dismiss(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.take().is_some() {
            self.restore
                .take()
                .unwrap_or_else(|| self.right(cx))
                .focus(w, cx);
            cx.notify();
        }
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let ctrl = e.keystroke.modifiers.control;
        match e.keystroke.key.as_str() {
            "escape" if self.overlay.is_some() => self.dismiss(w, cx),
            _ if self.overlay.is_some() => (),
            "f1" => self.show(Overlay::Menu, w, cx),
            "f6" => {
                let term = self.shells[self.selected].focus_handle(cx);
                if term.is_focused(w) {
                    self.right(cx).focus(w, cx);
                } else {
                    term.focus(w, cx);
                }
            }
            "s" if ctrl && self.editor.focus_handle(cx).is_focused(w) => {
                self.save(cx);
            }
            "t" if ctrl && e.keystroke.modifiers.shift => self.new_shell(w, cx),
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }
    fn popup(&self, kind: Overlay, cx: &Context<Self>) -> impl IntoElement {
        let dirty = self.dirty(cx);
        let card = div()
            .w(px(490.))
            .p_5()
            .rounded_lg()
            .bg(rgb(0x202b38))
            .border_1()
            .border_color(rgb(0x45576a))
            .flex()
            .flex_col()
            .gap_3();
        let card = match kind {
            Overlay::Menu => card
                .child("工作台操作")
                .child(
                    control("refresh", "Git   ·   刷新磁盘差异", false)
                        .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
                )
                .child(
                    control("source", "打开源码", false)
                        .on_click(cx.listener(|this, _, w, cx| this.edit(None, w, cx))),
                )
                .child(
                    control("shell", "新建终端    Ctrl+Shift+T", false)
                        .on_click(cx.listener(|this, _, w, cx| this.new_shell(w, cx))),
                ),
            Overlay::Quit => card
                .child(if dirty {
                    "未保存的更改将丢失，退出将关闭所有终端。"
                } else {
                    "退出将关闭所有终端。"
                })
                .when(dirty, |c| {
                    c.child(
                        control("save-quit", "保存并退出", true).on_click(cx.listener(
                            |this, _, w, cx| {
                                if this.save(cx) {
                                    w.remove_window();
                                } else {
                                    let error = this.status.clone();
                                    this.edit(None, w, cx);
                                    this.status = error;
                                }
                            },
                        )),
                    )
                })
                .child(
                    control(
                        "quit",
                        if dirty {
                            "放弃修改并退出"
                        } else {
                            "退出工作台"
                        },
                        false,
                    )
                    .on_click(|_, w, _| w.remove_window()),
                ),
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.modal)
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x03070caf))
            .child(
                card.child(
                    control("back", "取消    Esc", false)
                        .on_click(cx.listener(|this, _, w, cx| this.dismiss(w, cx))),
                ),
            )
    }
}
impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(w.viewport_size().width).max(1.);
        let term = &self.shells[self.selected];
        let filename = self.path.file_name().unwrap_or_default().to_string_lossy();
        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .h(px(54.))
            .flex_none()
            .bg(rgb(SURFACE))
            .child(div().text_color(rgb(ACCENT)).text_lg().child("Krosna"))
            .child(div().text_color(rgb(MUTED)).child(" / "))
            .child(div().flex_1().truncate().child(format!(
                "{}{}",
                filename,
                if self.dirty(cx) { "  ●" } else { "" }
            )))
            .child(
                control("editor", "编辑器", !self.compare)
                    .on_click(cx.listener(|this, _, w, cx| this.edit(None, w, cx))),
            )
            .child(
                control("git", "Git Diff", self.compare)
                    .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
            )
            .when(!self.compare, |h| {
                h.child(
                    control("save", "保存", false).on_click(cx.listener(|this, _, _, cx| {
                        this.save(cx);
                    })),
                )
            })
            .child(control("more", "更多   F1", false).on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, w, cx| this.show(Overlay::Menu, w, cx)),
            ));
        let tabs = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(px(44.))
            .flex_none()
            .bg(rgb(0x19222e))
            .child(
                control("plus", "＋", false)
                    .on_click(cx.listener(|this, _, w, cx| this.new_shell(w, cx))),
            )
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .flex_1()
                    .overflow_x_scroll()
                    .gap_2()
                    .children((0..self.shells.len()).map(|n| {
                        div()
                            .id(("term", n))
                            .flex_none()
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .bg(rgb(if n == self.selected {
                                0x263947
                            } else {
                                SURFACE
                            }))
                            .child(format!("PowerShell  {}", n + 1))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.selected = n;
                                this.shells[n].focus_handle(cx).focus(w, cx);
                                cx.notify();
                            }))
                    })),
            );
        let right = if let Some(d) = self.diff.as_ref().filter(|_| self.compare) {
            d.clone().into_any_element()
        } else {
            self.editor.clone().into_any_element()
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Microsoft YaHei UI")
            .text_sm()
            .text_color(rgb(0xdce7f2))
            .bg(rgb(BORDER))
            .capture_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if this.dragging && e.dragging() {
                    this.split = (f32::from(e.position.x) / width).clamp(0.23, 0.65);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .mt(px(1.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(width * self.split))
                            .flex_none()
                            .bg(rgb(0x10151c))
                            .child(tabs)
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .p_2()
                                    .overflow_hidden()
                                    .child(term.clone()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(5.))
                            .flex_none()
                            .cursor_col_resize()
                            .hover(|s| s.bg(rgb(ACCENT)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.dragging = true),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .bg(rgb(SURFACE))
                            .child(right),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_4()
                    .h(px(32.))
                    .px_4()
                    .bg(rgb(0x19222e))
                    .child(div().text_color(rgb(ACCENT)).child("GPUI"))
                    .child(div().flex_1().truncate().child(self.status.clone()))
                    .child(div().text_color(rgb(MUTED)).child("F6 切换焦点     UTF-8")),
            )
            .when_some(self.overlay, |root, kind| root.child(self.popup(kind, cx)))
    }
}
pub fn run() {
    let arg = std::env::args_os().nth(2);
    let smoke = arg.as_deref() == Some(std::ffi::OsStr::new("--smoke"));
    let path = if let Some(p) = arg.filter(|_| !smoke) {
        required(std::path::absolute(p).map_err(|e| e.to_string()))
    } else {
        required(crate::preview::sample().map_err(|e| e.to_string()))
    };
    gpui_platform::application().run(move |cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1320.), px(810.)), cx);
        let task = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: !smoke,
                window_min_size: Some(size(px(900.), px(550.))),
                ..Default::default()
            },
            move |w, cx| {
                w.set_window_title("Krosna  /  Native Workbench  ·  GPUI");
                cx.new(move |cx| Workspace::new(path, smoke, w, cx))
            },
        );
        cx.spawn(async move |_| {
            required(task.await.map_err(|e| e.to_string()));
        })
        .detach();
        if !smoke {
            cx.activate(true);
        }
    });
}
