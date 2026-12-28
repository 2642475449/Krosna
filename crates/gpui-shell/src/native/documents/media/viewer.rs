use super::*;
use crate::{layout, shell::symbol, style::Theme, ui, Workbench};
use gpui::{
    canvas, div, fill, img, point, prelude::*, px, size, App, Bounds, Div, Entity, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Window,
};
use std::{cell::Cell, rc::Rc};

struct Labels {
    play: String,
    pause: String,
    mute: String,
    unmute: String,
    seek: String,
    volume: String,
    loading: String,
    failed: String,
    external: String,
}
#[derive(IntoElement)]
struct Viewer {
    media: Media,
    t: Theme,
    area: layout::Rect,
    labels: Labels,
}

impl Media {
    pub(crate) fn view(&self, id: usize, area: layout::Rect, workbench: &Workbench) -> Div {
        let tr = |key| workbench.t(key);
        let labels = Labels {
            play: tr("mediaPlay"),
            pause: tr("mediaPause"),
            mute: tr("mediaMute"),
            unmute: tr("mediaUnmute"),
            seek: tr("mediaSeek"),
            volume: tr("mediaVolume"),
            loading: tr("mediaLoading"),
            failed: tr("mediaUnavailable"),
            external: tr("openInAssociatedApp"),
        };
        div()
            .size_full()
            .child(div().id(("media", id)).size_full().child(Viewer {
                media: self.clone(),
                t: workbench.theme,
                area,
                labels,
            }))
    }
}

fn time(ticks: i64) -> String {
    let total = ticks.max(0) / TICKS;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}
fn ratio(position: Pixels, bounds: Bounds<Pixels>) -> f32 {
    (f32::from(position - bounds.origin.x) / f32::from(bounds.size.width).max(1.)).clamp(0., 1.)
}

fn track(
    state: &Entity<State>,
    kind: Track,
    t: Theme,
    value: f32,
    label: String,
    wave: Option<Arc<[f32]>>,
    enabled: bool,
) -> impl IntoElement {
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    let value = value.clamp(0., 1.);
    let bar = canvas(
        move |b, _, _| measured.set(b),
        move |b, _, window, _| {
            let width = f32::from(b.size.width);
            let height = f32::from(b.size.height);
            let idle = ui::mix_color(t.panel, t.muted, 0.4);
            let mut paint = |x: f32, w: f32, h: f32, color| {
                let origin = b.origin + point(px(x), px((height - h) / 2.));
                window.paint_quad(
                    fill(Bounds::new(origin, size(px(w), px(h))), color)
                        .corner_radii(px(w.min(h) / 2.)),
                );
            };
            if let Some(data) = wave {
                let count = ((width / 4.) as usize).clamp(1, data.len());
                let step = width / count as f32;
                for i in 0..count {
                    let level = data[i * data.len() / count..(i + 1) * data.len() / count]
                        .iter()
                        .copied()
                        .fold(0., f32::max);
                    let color = if (i as f32) < count as f32 * value {
                        t.accent
                    } else {
                        ui::mix_color(t.panel, t.muted, 0.62)
                    };
                    paint(
                        step * i as f32,
                        step * 0.64,
                        (level * height).max(3.),
                        color,
                    );
                }
            } else if width > 10. {
                let x = 5. + (width - 10.) * value;
                paint(0., width, 4., idle);
                if enabled {
                    paint(0., x, 4., t.accent);
                    paint(x - 5., 10., 10., t.accent);
                }
            }
        },
    )
    .size_full();
    let id = match kind {
        Track::Time => "position",
        Track::Wave => "wave",
        Track::Volume => "level",
    };
    let root = div()
        .id(id)
        .h(px(if kind == Track::Wave { 96. } else { 22. }))
        .w_full()
        .child(bar);
    if !enabled {
        return root;
    }
    let change = {
        let state = state.clone();
        move |x: Pixels, first: bool, release: bool, cx: &mut App| {
            state.update(cx, |s, cx| {
                if first || s.drag.is_some_and(|(k, _)| k == kind) {
                    s.change(kind, ratio(x, bounds.get()), release);
                    cx.notify();
                }
            });
        }
    };
    let down = change.clone();
    let motion = change.clone();
    let end =
        move |e: &MouseUpEvent, _: &mut Window, cx: &mut App| change(e.position.x, false, true, cx);
    root.cursor_pointer()
        .tooltip(ui::tooltip(label, t))
        .on_mouse_down(MouseButton::Left, move |e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            down(e.position.x, true, false, cx)
        })
        .on_mouse_move(move |e: &MouseMoveEvent, _, cx| {
            if e.dragging() {
                motion(e.position.x, false, false, cx)
            }
        })
        .on_mouse_up(MouseButton::Left, end.clone())
        .on_mouse_up_out(MouseButton::Left, end)
}

impl RenderOnce for Viewer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            media,
            t,
            labels,
            area,
        } = self;
        let state = window.use_keyed_state(
            ("playback", Arc::as_ptr(&media.saved) as usize),
            cx,
            |_, cx| State::start(media.clone(), cx),
        );
        let s = state.read(cx);
        let name = media
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut root = ui::col()
            .size_full()
            .bg(t.panel)
            .text_color(t.text)
            .overflow_hidden();
        if s.failed {
            let path = media.path;
            root = root
                .items_center()
                .justify_center()
                .gap_3()
                .px_4()
                .child(ui::heading(name).max_w_full().truncate())
                .child(ui::muted(t, labels.failed).text_center())
                .child(
                    ui::button(
                        t,
                        "media-external",
                        ui::ButtonVariant::Secondary,
                        ui::ControlSize::Compact,
                        labels.external,
                    )
                    .on_click(move |_, _, cx| cx.open_with_system(path.as_path())),
                );
            return root;
        }
        let Some(status) = s.status else {
            return root
                .items_center()
                .justify_center()
                .child(ui::muted(t, labels.loading));
        };
        let settings = *s.saved.lock();
        let elapsed = s
            .drag
            .filter(|(k, _)| *k != Track::Volume)
            .map(|(_, f)| (status.duration as f64 * f as f64) as i64)
            .unwrap_or(status.position);
        let fraction = elapsed as f32 / status.duration.max(1) as f32;
        let trigger = {
            let state = state.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| state.read(cx).toggle()
        };
        let mut body = ui::col()
            .flex_1()
            .items_center()
            .justify_center()
            .overflow_hidden();
        if media.video {
            body = body.bg(t.app).child(
                div()
                    .id("video-frame")
                    .size_full()
                    .cursor_pointer()
                    .when_some(s.image.clone(), |d, frame| {
                        d.child(img(frame).size_full().object_fit(gpui::ObjectFit::Contain))
                    })
                    .on_click(trigger.clone()),
            );
        } else {
            let mut content = ui::col()
                .w_full()
                .max_w(px(680.))
                .px_4()
                .items_center()
                .gap_4();
            if area.h >= 210. {
                content = content.child(ui::heading(name).max_w_full().truncate());
            }
            if let Some(wave) = &s.wave {
                content = content.child(track(
                    &state,
                    Track::Wave,
                    t,
                    fraction,
                    labels.seek.clone(),
                    Some(wave.clone()),
                    status.seekable,
                ));
            } else {
                content = content.child(
                    div()
                        .text_color(t.accent)
                        .child(symbol("notification-volume", 34.)),
                );
            }
            body = body.child(content);
        }
        let (icon, tip) = if status.playing {
            ("pause", labels.pause)
        } else {
            ("play", labels.play)
        };
        let muted = settings.muted || settings.volume == 0.;
        let (sound, hint) = if muted {
            ("muted-volume", labels.unmute)
        } else {
            ("notification-volume", labels.mute)
        };
        let toggle = state.clone();
        let volume = if muted { 0. } else { settings.volume as f32 };
        let volume_hint = format!("{}  {:.0}%", labels.volume, volume * 100.);
        let progress = track(
            &state,
            Track::Time,
            t,
            fraction,
            labels.seek,
            None,
            status.seekable,
        );
        let mut controls = ui::row()
            .w_full()
            .h(px(34.))
            .gap_1()
            .child(
                ui::icon_button(t, "media-play", ui::ControlSize::Regular, symbol(icon, 16.))
                    .tooltip(ui::tooltip(tip, t))
                    .on_click(trigger),
            )
            .child(ui::mono(t, format!("{} / {}", time(elapsed), time(status.duration))).truncate())
            .child(div().flex_1())
            .child(
                ui::icon_button(
                    t,
                    "media-mute",
                    ui::ControlSize::Regular,
                    symbol(sound, 16.),
                )
                .tooltip(ui::tooltip(hint, t))
                .on_click(move |_, _, cx| {
                    let level = if settings.volume == 0. {
                        0.75
                    } else {
                        settings.volume
                    };
                    toggle.read(cx).sound(level, !muted);
                    cx.notify(toggle.entity_id());
                }),
            );
        if area.w >= 300. {
            controls = controls.child(div().w(px(if area.w < 365. { 54. } else { 88. })).child(
                track(&state, Track::Volume, t, volume, volume_hint, None, true),
            ));
        }
        root.child(body).child(
            ui::col()
                .flex_none()
                .w_full()
                // 为工作台右下角的悬浮语音按钮留出点击空间。
                .pl_3()
                .pr(px(62.))
                .pb_2()
                .border_t_1()
                .border_color(t.card_border)
                .child(progress)
                .child(controls),
        )
    }
}

#[test]
fn timestamps_handle_hours_and_negative_values() {
    assert_eq!(time(-1), "00:00");
    assert_eq!(time(61 * TICKS), "01:01");
    assert_eq!(time(3661 * TICKS), "1:01:01");
}
