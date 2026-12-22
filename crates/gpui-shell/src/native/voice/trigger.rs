use super::{Mode, Workbench};
use crate::{shell::Popup, ui};
use gpui::{prelude::*, px, rgba, svg, BoxShadow, Context, Div, MouseButton, Stateful};

// 与 Web VoiceTrigger 共用 Ant Design Icons 的 outlined 图形。
impl Workbench {
    pub(crate) fn voice_trigger(
        &self,
        right: f32,
        bottom: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        let recording = self.voice.recording && self.voice.mic_ready;
        let busy = self.voice.busy && !recording;
        let mut icon = svg()
            .text_color(if recording { t.danger } else { t.text })
            .size(px(16.))
            .data(if busy {
                include_bytes!("loading.svg").as_slice()
            } else if recording {
                include_bytes!("audio-muted.svg").as_slice()
            } else {
                include_bytes!("audio.svg").as_slice()
            });
        if busy {
            icon = ui::rotating_icon(icon);
        }
        // GPUI 使用高斯标准差，CSS 的模糊半径为其两倍。
        let shadow = |y, blur: f32, color: gpui::Rgba| {
            BoxShadow::new(px(0.), px(y), color.into()).blur_radius(px(blur * 0.5))
        };
        let shadows = if recording {
            vec![
                shadow(4., 20., rgba(0xf871714d)),
                shadow(2., 8., rgba(0x00000040)),
            ]
        } else {
            vec![shadow(2., 10., rgba(0x00000040))]
        };
        ui::button::icon_base("voice-toggle", ui::ControlSize::IconSm)
            .child(icon)
            .absolute()
            .right(px(right + 14.))
            .bottom(px(bottom + 14.))
            .size(px(40.))
            .rounded_full()
            .bg(if recording { rgba(0xf871711f) } else { t.panel })
            .border_1()
            .border_color(if recording {
                rgba(0xf8717173)
            } else {
                t.card_border
            })
            .text_color(if recording { t.danger } else { t.text })
            .shadow(shadows)
            .opacity(if busy { 0.8 } else { 1. })
            .when(self.chrome.menu.is_none(), |d| {
                let label = if busy {
                    self.t("cancel")
                } else {
                    let mut text = self.vt(if recording {
                        "recordingTooltip"
                    } else {
                        "idleTooltip"
                    });
                    let key = self.bindings.voice_key().trim();
                    if !key.is_empty() {
                        text.push_str(&format!(" ({key})"));
                    }
                    text
                };
                d.tooltip(ui::tooltip(label, t))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.popup(Popup::Voice, e.position.x.into(), e.position.y.into(), cx);
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                if this.voice.busy {
                    this.stop_voice(!(this.voice.recording && this.voice.mic_ready), cx);
                } else {
                    this.voice_action(Mode::Record, None, cx);
                }
            }))
    }

    pub(crate) fn hide_voice_item(&self, cx: &Context<Self>) -> Stateful<Div> {
        ui::menu_item(self.theme, "hide-voice-trigger")
            .child(
                svg()
                    .text_color(self.theme.text)
                    .data(include_bytes!("eye-invisible.svg"))
                    .size(px(14.)),
            )
            .child(self.vt("hideTrigger"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.chrome.menu = None;
                this.voice.config.visible = false;
                if this.save_voice(None, cx) {
                    this.toast(ui::Toast::Info, this.vt("triggerHidden"), cx);
                } else {
                    this.voice.config.visible = true;
                }
            }))
    }
}

// 临时数据库下用真实鼠标事件验证命中范围，不打开系统麦克风。
pub(super) fn smoke(w: &gpui::Window, view: gpui::Entity<Workbench>) {
    use crate::layout::{INSET, STATUS};
    use crate::smoke::drag;
    use gpui::{point, MouseDownEvent, PlatformInput};
    use std::sync::atomic::Ordering;

    w.on_next_frame(move |w, cx| {
        view.update(cx, |this, cx| {
            this.chrome.docks.open = [true, true];
            this.voice.busy = true;
            this.voice.recording = true;
            this.voice.mic_ready = true;
            cx.notify();
        });
        w.on_next_frame(move |w, cx| {
            let size = w.viewport_size();
            let (width, height) = (f32::from(size.width), f32::from(size.height));
            let (right, bottom) = view.read(cx).chrome.docks.sizes(width, height);
            let x = width - right - INSET - 34.;
            let y = height - bottom - STATUS - 34.;
            drag(w, cx, x, y, 0., 0.);
            assert_eq!(view.read(cx).voice.stop.load(Ordering::Acquire), 1);
            w.on_next_frame(move |w, cx| {
                drag(w, cx, x, y, 0., 0.);
                assert_eq!(view.read(cx).voice.stop.load(Ordering::Acquire), 2);
                view.update(cx, |this, cx| {
                    this.voice.busy = false;
                    cx.notify();
                });
                w.on_next_frame(move |w, cx| {
                    w.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Right,
                            position: point(px(x), px(y)),
                            click_count: 1,
                            modifiers: Default::default(),
                            first_mouse: false,
                        }),
                        cx,
                    );
                    assert!(matches!(
                        view.read(cx).chrome.menu,
                        Some((Popup::Voice, ..))
                    ));
                    w.on_next_frame(move |w, cx| {
                        drag(w, cx, x + 24., y + 20., 0., 0.);
                        view.update(cx, |this, cx| {
                            assert!(this.chrome.menu.is_none());
                            assert!(!this.voice.config.visible);
                            let saved = this
                                .database
                                .voice_settings()
                                .expect("database")
                                .expect("saved");
                            assert!(
                                !serde_json::from_str::<super::Config>(&saved)
                                    .expect("config")
                                    .visible
                            );
                            this.voice.config.visible = true;
                            assert!(this.save_voice(None, cx));
                        });
                        eprintln!("VOICE_TRIGGER_OK");
                        super::smoke_settings(w, view);
                    });
                });
            });
        });
    });
}
