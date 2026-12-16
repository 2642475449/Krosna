//! 独立 GPUI 语音状态浮窗。只有录音、权限、转写和报错期间才分配 GPU 窗口。
mod popup;

use gpui::{
    canvas, div, point, prelude::*, px, rgb, App, Context, Div, FontWeight, PathBuilder, Window,
    WindowHandle, WindowKind, WindowOptions,
};
use krosna_lib::voice_surface::{VoiceFrame, VoicePhase, VoicePresentation};
use popup::Popup;
use std::{f32::consts::TAU, time::Instant};

struct Capsule {
    popup: Option<Popup>,
    frame: VoiceFrame,
    started: Instant,
    last_tick: Instant,
    level: f32,
}

pub fn start(rx: async_channel::Receiver<Option<VoicePresentation>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut current: Option<((i32, i32), WindowHandle<Capsule>)> = None;
        while let Ok(next) = rx.recv().await {
            if let Some((center, handle)) = current.take() {
                if next.as_ref().is_some_and(|p| p.center == center) {
                    if let Some(presentation) = next {
                        let updated = handle.update(cx, |view, _, cx| {
                            view.frame = presentation.frame;
                            if let Some(popup) = &view.popup {
                                popup.restore();
                            }
                            cx.notify();
                        });
                        if updated.is_ok() {
                            current = Some((center, handle));
                        }
                        continue;
                    }
                }
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }

            let Some(VoicePresentation { center, frame }) = next else {
                continue;
            };
            let options = WindowOptions {
                kind: WindowKind::PopUp,
                titlebar: None,
                show: false,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                is_movable: false,
                ..Default::default()
            };
            let result = cx
                .open_window(options, move |window, cx| {
                    let popup = Popup::create(window, center);
                    if popup.is_none() {
                        eprintln!("GPUI voice overlay initialization failed");
                        window.on_next_frame(|window, _| window.remove_window());
                    }
                    cx.new(|_| Capsule {
                        popup,
                        frame,
                        started: Instant::now(),
                        last_tick: Instant::now(),
                        level: 0.,
                    })
                })
                .await;
            match result {
                Ok(handle) => current = Some((center, handle)),
                Err(error) => eprintln!("GPUI voice overlay: {error}"),
            }
        }
        if let Some((_, handle)) = current {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    })
    .detach();
}

fn time_label(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn waveform(level: f32, expanded: bool, accent: u32) -> Div {
    let (profile, base, amplitude, width, gap): (&[f32], f32, f32, f32, f32) = if expanded {
        (
            &[0.42, 0.62, 0.8, 1., 0.7, 0.9, 0.74, 1., 0.8, 0.62, 0.42],
            6.84,
            24.,
            2.,
            2.,
        )
    } else {
        (&[0.58, 1., 0.58], 6.8, 14., 3., 3.)
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(gap))
        .w(px(if expanded { 44. } else { 18. }))
        .h(px(if expanded { 26. } else { 18. }))
        .children(profile.iter().map(|weight| {
            div()
                .w(px(width))
                .h(px(base + level * weight * amplitude))
                .rounded_full()
                .bg(rgb(accent))
        }))
}

fn phase_icon(frame: &VoiceFrame, angle: f32) -> Div {
    let phase = frame.phase;
    let error = phase == VoicePhase::Error;
    let color = rgb(if error {
        frame.background
    } else {
        frame.accent
    });
    div()
        .flex_none()
        .size(px(18.))
        .when(error, |icon| icon.rounded_full().bg(rgb(frame.accent)))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let p = |x: f32, y: f32| point(center.x + px(x), center.y + px(y));
                    let mut path = PathBuilder::stroke(px(1.5));
                    match phase {
                        VoicePhase::Error => {
                            path.move_to(p(-3.5, -3.5));
                            path.line_to(p(3.5, 3.5));
                            path.move_to(p(-3.5, 3.5));
                            path.line_to(p(3.5, -3.5));
                        }
                        VoicePhase::Recording => {
                            path.move_to(p(-3., -2.));
                            path.line_to(p(-3., -5.));
                            for i in 0..=12 {
                                let t = i as f32 * TAU / 24.;
                                path.line_to(p(-3. * t.cos(), -5. - 3. * t.sin()));
                            }
                            path.line_to(p(3., 0.));
                            path.move_to(p(-6., -1.));
                            for i in 0..=10 {
                                let t = i as f32 * TAU / 24.;
                                path.line_to(p(-6. * t.cos(), -1. + 6. * t.sin()));
                            }
                            path.move_to(p(0., 5.));
                            path.line_to(p(0., 8.));
                            path.move_to(p(-7., -7.));
                            path.line_to(p(7., 7.));
                        }
                        VoicePhase::RequestingPermission | VoicePhase::Transcribing => {
                            path.move_to(p(7.5 * angle.cos(), 7.5 * angle.sin()));
                            for i in 1..=24 {
                                let t = angle + TAU * i as f32 / 32.;
                                path.line_to(p(7.5 * t.cos(), 7.5 * t.sin()));
                            }
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
}

impl Render for Capsule {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = &self.frame;
        let recording = frame.phase == VoicePhase::Recording;
        let busy = matches!(
            frame.phase,
            VoicePhase::RequestingPermission | VoicePhase::Transcribing
        );
        let compact = frame.live_text.is_empty() && frame.phase != VoicePhase::Error;
        let animate = !frame.reduced_motion && !cx.reduce_motion();
        let target = (frame.level * 2.25).clamp(0., 1.);
        let elapsed = self.last_tick.elapsed().as_secs_f32();
        self.last_tick = Instant::now();
        if animate && recording && (target - self.level).abs() > 0.005 {
            self.level += (target - self.level) * (1. - (-elapsed * 14.).exp());
            window.request_animation_frame();
        } else {
            self.level = target;
        }
        let angle = if animate && busy {
            window.request_animation_frame();
            self.started.elapsed().as_secs_f32() * TAU
        } else {
            0.
        };
        let min_width = match (frame.phase, compact) {
            (VoicePhase::Recording, true) => 116.,
            (VoicePhase::Transcribing, true) => 88.,
            _ => 48.,
        };
        let mut capsule = div()
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(min_width))
            .max_w(px(
                (f32::from(window.viewport_size().width) - 16.).max(min_width)
            ))
            .gap(px(if compact { 8. } else { 10. }))
            .pl(px(if compact { 13. } else { 12. }))
            .pr(px(if compact { 13. } else { 16. }))
            .py(px(if compact { 9. } else { 8. }))
            .rounded_full()
            .border_1()
            .border_color(rgb(frame.border))
            .bg(rgb(frame.background))
            .font_family("Segoe UI")
            .line_height(px(18.))
            .text_color(rgb(frame.foreground));
        if !recording || !compact {
            capsule = capsule.child(phase_icon(frame, angle));
        }
        if !frame.status.is_empty() {
            capsule = capsule.child(
                div()
                    .min_w(px(0.))
                    .max_w(px(360.))
                    .truncate()
                    .text_size(px(if compact { 11. } else { 12. }))
                    .font_weight(if compact {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .child(frame.status.clone()),
            );
        }
        if !frame.live_text.is_empty() {
            capsule = capsule.child(
                div()
                    .min_w(px(0.))
                    .max_w(px(360.))
                    .truncate()
                    .text_size(px(13.))
                    .child(frame.live_text.clone()),
            );
        }
        if recording {
            if !compact {
                capsule = capsule.child(
                    div()
                        .flex_none()
                        .w(px(1.))
                        .h(px(14.))
                        .bg(rgb(frame.accent).opacity(0.45)),
                );
            }
            capsule = capsule
                .child(waveform(self.level, compact, frame.accent))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(frame.accent))
                        .child(time_label(frame.elapsed_ms)),
                );
        }
        let popup = self.popup.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .on_children_prepainted(move |children, window, _| {
                if let (Some(popup), Some(bounds)) = (&popup, children.first()) {
                    popup.clip_to(*bounds, window.scale_factor());
                }
            })
            .child(capsule)
    }
}

#[test]
fn time_label_tracks_whole_seconds_across_minute_boundaries() {
    assert_eq!(time_label(999), "00:00");
    assert_eq!(time_label(59_999), "00:59");
    assert_eq!(time_label(60_000), "01:00");
    assert_eq!(time_label(6_008_001), "100:08");
}

#[test]
#[ignore = "需要交互式 Windows 桌面，显示模拟语音浮窗，不调用麦克风"]
fn native_voice_popup_lifecycle() {
    use gpui::QuitMode;
    use std::{sync::mpsc, time::Duration};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let demo = std::env::var("KROSNA_GPUI_VOICE_DEMO").as_deref() == Ok("1");
    let (results, checks) = mpsc::channel();
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let (tx, rx) = async_channel::bounded(1);
            start(rx, cx);
            cx.spawn(async move |cx| {
                let center = unsafe {
                    (
                        GetSystemMetrics(SM_CXSCREEN) / 2,
                        GetSystemMetrics(SM_CYSCREEN) - 192,
                    )
                };
                for (phase, text) in [
                    (VoicePhase::RequestingPermission, ""),
                    (VoicePhase::Recording, ""),
                    (VoicePhase::Recording, "测试 Native 录音波形和中英文字幕"),
                    (VoicePhase::Transcribing, "测试 Native 录音波形和中英文字幕"),
                    (VoicePhase::Error, ""),
                ] {
                    let status = match phase {
                        VoicePhase::Error => "模拟错误",
                        VoicePhase::Transcribing => "识别中",
                        _ => "",
                    };
                    let frame = VoiceFrame {
                        phase,
                        level: 0.36,
                        elapsed_ms: 61300,
                        status: status.into(),
                        live_text: text.into(),
                        reduced_motion: false,
                        background: 0xffffff,
                        border: 0xe0e5ed,
                        foreground: 0x20242c,
                        accent: if matches!(phase, VoicePhase::Recording | VoicePhase::Error) {
                            0xef4444
                        } else {
                            0x4263eb
                        },
                    };
                    let _ = tx.send(Some(VoicePresentation { center, frame })).await;
                    let mut rect = None;
                    for _ in 0..20 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        rect = cx.update(|cx| {
                            let windows = cx.windows();
                            let [handle] = windows.as_slice() else {
                                return None;
                            };
                            let view = handle.downcast::<Capsule>()?.read(cx).ok()?;
                            if view.frame.phase != phase || view.frame.live_text != text {
                                return None;
                            }
                            view.popup.as_ref()?.visible_clip()
                        });
                        if rect.is_some() {
                            break;
                        }
                    }
                    let _ = results.send(rect);
                    if demo {
                        cx.background_executor()
                            .timer(Duration::from_millis(2100))
                            .await;
                    }
                }
                let _ = tx.send(None).await;
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                cx.update(|cx| {
                    if cx.windows().is_empty() {
                        let _ = results.send(None);
                    }
                    cx.quit();
                });
            })
            .detach();
        });
    let states: Vec<_> = checks.try_iter().collect();
    assert_eq!(states.len(), 6, "{states:?}");
    assert!(states[..5].iter().all(Option::is_some), "{states:?}");
    assert!(
        states[0].map(|r| r[2]) < states[1].map(|r| r[2]),
        "{states:?}"
    );
    assert!(
        states[1].map(|r| r[2]) < states[2].map(|r| r[2]),
        "{states:?}"
    );
    assert!(states[5].is_none());
}
