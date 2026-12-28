//! GPUI 原生透明语音悬浮胶囊（对齐旧版 VoiceOverlayWindow + VoiceStatusCapsule）。
use super::platform;
use crate::{
    style::{ui_font, Theme},
    ui,
};
use gpui::{
    div, prelude::*, px, size, svg, AnyWindowHandle, App, AppContext, Bounds, Context, DisplayId,
    Entity, FontWeight, Global, Pixels, Point, Render, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions,
};
use std::time::{Duration, Instant};

const OVERLAY_WIDTH: f32 = 520.;
const OVERLAY_HEIGHT: f32 = 64.;
const OVERLAY_BOTTOM_MARGIN: f32 = 88.;
const MAX_CAPTION_CHARS: usize = 256;
const ENTER_DURATION: Duration = Duration::from_millis(180);
const SHAKE_DURATION: Duration = Duration::from_millis(350);
pub const ERROR_SETTLE: Duration = Duration::from_millis(2600);
pub const MAX_RECORD_SECS: u64 = 60;

/// 与旧版 VoiceButton.tsx 的 WAVEFORM_PROFILE 保持一致。
pub const WAVEFORM_PROFILE: [f32; 11] = [
    0.42, 0.62, 0.8, 1.0, 0.7, 0.9, 0.74, 1.0, 0.8, 0.62, 0.42,
];

/// 与旧版 VoiceButton.tsx 在 showText=true（expanded=false）下的三柱波形保持一致。
pub const TEXT_WAVEFORM_PROFILE: [f32; 3] = [0.58, 1.0, 0.58];

const AUDIO_MUTED_SVG: &[u8] = include_bytes!("audio-muted.svg");
const LOADING_SVG: &[u8] = include_bytes!("loading.svg");
const CLOSE_CIRCLE_SVG: &[u8] = include_bytes!("close-circle.svg");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    RequestingPermission,
    Recording,
    Transcribing,
    Error,
}

#[derive(Clone)]
pub struct Snapshot {
    pub phase: Phase,
    pub level: f32,
    pub elapsed_ms: u64,
    pub status: String,
    pub live_text: String,
    pub theme: Theme,
}

/// 供 main.rs 的 on_window_closed 识别语音浮窗，避免主窗口关闭后残留进程。
pub struct VoiceOverlaySlot(pub Option<AnyWindowHandle>);
impl Global for VoiceOverlaySlot {}

/// 16 kHz / 16-bit 单声道 PCM 帧 RMS 能量，归一化到 0.0..=1.0。
pub fn pcm_level(pcm: &[u8]) -> f32 {
    let samples = pcm.len() / 2;
    if samples == 0 {
        return 0.;
    }
    let energy: f32 = pcm
        .chunks_exact(2)
        .map(|b| {
            let s = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.;
            s * s
        })
        .sum();
    (energy / samples as f32).sqrt().clamp(0., 1.)
}

pub fn clamp_level(level: f32) -> f32 {
    if !level.is_finite() {
        return 0.;
    }
    (level * 2.25).clamp(0., 1.)
}

pub fn smooth_level(current: f32, target: f32, reduced_motion: bool) -> f32 {
    if reduced_motion {
        return target;
    }
    let next = current + (target - current) * 0.18;
    if (target - next).abs() < 0.003 {
        target
    } else {
        next
    }
}

pub fn bar_heights(smoothed_level: f32) -> [f32; 11] {
    let base = 3.0;
    let amplitude = 24.0;
    let level = smoothed_level.clamp(0., 1.);
    WAVEFORM_PROFILE.map(|weight| (base + 0.16 * amplitude + level * weight * amplitude).clamp(3., 26.))
}

/// 文本态（showText=true）下的三柱音量条高度，对齐 VoiceButton.tsx。
pub fn text_bar_heights(smoothed_level: f32) -> [f32; 3] {
    let base = 4.0;
    let amplitude = 14.0;
    let level = smoothed_level.clamp(0., 1.);
    TEXT_WAVEFORM_PROFILE
        .map(|weight| (base + 0.2 * amplitude + level * weight * amplitude).clamp(3., 18.))
}

pub fn format_elapsed(elapsed_ms: u64) -> String {
    let secs = elapsed_ms / 1000;
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

pub fn single_line(text: &str) -> String {
    text.chars()
        .take(MAX_CAPTION_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn overlay_bounds(
    work_area: Bounds<Pixels>,
    width: f32,
    height: f32,
    bottom_margin: f32,
) -> Bounds<Pixels> {
    let work_x = f32::from(work_area.origin.x);
    let work_y = f32::from(work_area.origin.y);
    let work_w = f32::from(work_area.size.width);
    let work_h = f32::from(work_area.size.height);
    let x = work_x + (work_w - width) * 0.5;
    let y = (work_y + work_h - height - bottom_margin).max(work_y);
    Bounds {
        origin: Point::new(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

fn error_shake_offset(elapsed: Duration, reduced_motion: bool) -> f32 {
    if reduced_motion || elapsed >= SHAKE_DURATION {
        return 0.;
    }
    let t = elapsed.as_secs_f32() / SHAKE_DURATION.as_secs_f32();
    if t < 0.25 {
        -3. * (t / 0.25)
    } else if t < 0.75 {
        -3. + 6. * ((t - 0.25) / 0.5)
    } else {
        3. * (1. - (t - 0.75) / 0.25)
    }
}

fn enter_opacity(elapsed: Duration, reduced_motion: bool) -> f32 {
    if reduced_motion || elapsed >= ENTER_DURATION {
        return 1.;
    }
    let t = (elapsed.as_secs_f32() / ENTER_DURATION.as_secs_f32()).clamp(0., 1.);
    // 轻微缓出，对齐 cubic-bezier(0.22, 1, 0.36, 1)。
    1. - (1. - t).powi(3)
}

pub struct VoiceOverlayView {
    snapshot: Snapshot,
    smoothed_level: f32,
    enter_at: Instant,
    error_at: Option<Instant>,
    reduced_motion: bool,
}

impl VoiceOverlayView {
    fn new(snapshot: Snapshot) -> Self {
        let now = Instant::now();
        let error_at = (snapshot.phase == Phase::Error).then_some(now);
        Self {
            snapshot,
            smoothed_level: 0.,
            enter_at: now,
            error_at,
            reduced_motion: !ui::motion_enabled(),
        }
    }

    fn apply(&mut self, snapshot: Snapshot) {
        let now = Instant::now();
        if snapshot.phase == Phase::Error && self.snapshot.phase != Phase::Error {
            self.error_at = Some(now);
        } else if snapshot.phase != Phase::Error {
            self.error_at = None;
        }
        if snapshot.phase != Phase::Recording {
            self.smoothed_level = 0.;
        }
        self.reduced_motion = !ui::motion_enabled();
        self.snapshot = snapshot;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.snapshot.theme = theme;
    }
}

impl Render for VoiceOverlayView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let s = &self.snapshot;
        let t = s.theme;

        let target = if s.phase == Phase::Recording {
            clamp_level(s.level)
        } else {
            0.
        };
        let next_smoothed = smooth_level(self.smoothed_level, target, self.reduced_motion);
        let level_moving = s.phase == Phase::Recording
            && !self.reduced_motion
            && (next_smoothed - target).abs() >= 0.003;
        self.smoothed_level = next_smoothed;

        let enter_elapsed = now.duration_since(self.enter_at);
        let enter_active = !self.reduced_motion && enter_elapsed < ENTER_DURATION;
        let opacity = enter_opacity(enter_elapsed, self.reduced_motion);

        let shake_active = self
            .error_at
            .is_some_and(|at| !self.reduced_motion && now.duration_since(at) < SHAKE_DURATION);
        let shake_x = self
            .error_at
            .map(|at| error_shake_offset(now.duration_since(at), self.reduced_motion))
            .unwrap_or(0.);

        if level_moving || enter_active || shake_active {
            window.request_animation_frame();
        }

        let live = single_line(&s.live_text);
        let show_text = s.phase == Phase::Error || !live.is_empty();

        let mut capsule = ui::row()
            .justify_center()
            .flex_none()
            .max_w(px(OVERLAY_WIDTH - 16.))
            .overflow_hidden()
            .rounded_full()
            .bg(t.panel)
            .border_1()
            .border_color(t.card_border)
            .opacity(opacity);

        if show_text {
            capsule = capsule.pl(px(12.)).pr(px(16.)).py(px(8.)).gap(px(10.));
        } else {
            let min_w = match s.phase {
                Phase::Recording => 116.,
                Phase::Transcribing => 88.,
                Phase::RequestingPermission | Phase::Error => 48.,
            };
            capsule = capsule.min_w(px(min_w)).px(px(13.)).py(px(9.)).gap(px(8.));
        }

        if shake_x != 0. {
            capsule = capsule.ml(px(shake_x));
        }

        match s.phase {
            Phase::RequestingPermission => {
                capsule = capsule.child(ui::rotating_icon(
                    svg().data(LOADING_SVG).size(px(18.)).text_color(t.accent),
                ));
            }
            Phase::Recording => {
                if show_text {
                    capsule = capsule
                        .child(
                            svg()
                                .flex_none()
                                .data(AUDIO_MUTED_SVG)
                                .size(px(18.))
                                .text_color(t.danger),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .max_w(px(360.))
                                .truncate()
                                .text_size(px(13.))
                                .text_color(t.text)
                                .child(live),
                        )
                        .child(
                            div()
                                .flex_none()
                                .w(px(1.))
                                .h(px(14.))
                                .bg(gpui::Rgba { a: 0.45, ..t.danger }),
                        );
                }
                let eq = if show_text {
                    let mut eq = ui::row()
                        .justify_center()
                        .flex_none()
                        .gap(px(3.))
                        .w(px(18.))
                        .h(px(18.));
                    for h in text_bar_heights(self.smoothed_level) {
                        eq = eq.child(
                            div()
                                .w(px(3.))
                                .h(px(h))
                                .rounded(px(1.5))
                                .bg(t.danger)
                                .opacity(0.9),
                        );
                    }
                    eq
                } else {
                    let mut eq = ui::row()
                        .justify_center()
                        .flex_none()
                        .gap(px(2.))
                        .w(px(44.))
                        .h(px(26.));
                    for h in bar_heights(self.smoothed_level) {
                        eq = eq.child(
                            div()
                                .w(px(2.))
                                .h(px(h))
                                .rounded_full()
                                .bg(t.danger)
                                .opacity(0.95),
                        );
                    }
                    eq
                };
                capsule = capsule.child(eq).child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.danger)
                        .child(format_elapsed(s.elapsed_ms)),
                );
            }
            Phase::Transcribing => {
                capsule = capsule.child(ui::rotating_icon(
                    svg().data(LOADING_SVG).size(px(18.)).text_color(t.accent),
                ));
                if !live.is_empty() {
                    capsule = capsule.child(
                        div()
                            .min_w_0()
                            .max_w(px(360.))
                            .truncate()
                            .text_size(px(13.))
                            .text_color(t.text)
                            .child(live),
                    );
                } else {
                    capsule = capsule.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(s.status.clone()),
                    );
                }
            }
            Phase::Error => {
                capsule = capsule
                    .child(
                        svg()
                            .flex_none()
                            .data(CLOSE_CIRCLE_SVG)
                            .size(px(18.))
                            .text_color(t.danger),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(360.))
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text)
                            .child(single_line(&s.status)),
                    );
            }
        }

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font(ui_font(window))
            .child(capsule)
    }
}

pub struct OverlayController {
    handle: Option<AnyWindowHandle>,
    view: Option<Entity<VoiceOverlayView>>,
    opening: bool,
    pending: Option<Snapshot>,
    locked_display: Option<(DisplayId, Bounds<Pixels>)>,
    generation: u64,
}

impl Default for OverlayController {
    fn default() -> Self {
        Self {
            handle: None,
            view: None,
            opening: false,
            pending: None,
            locked_display: None,
            generation: 0,
        }
    }
}

impl Drop for OverlayController {
    fn drop(&mut self) {
        // 实际的窗口关闭由 hide() 或 main.rs 的 on_window_closed 处理。
        let _ = self.handle.take();
    }
}

fn pick_display(cx: &App) -> Option<(DisplayId, Bounds<Pixels>)> {
    let displays = cx.displays();
    if let Some((fg_x, fg_y)) = platform::foreground_window_center() {
        let fg_x = fg_x as f32;
        let fg_y = fg_y as f32;
        // 若主窗口所在显示器与前景窗口同处一套 DPI 缩放，先按当前坐标直接命中；否则回退主显示器。
        if let Some(d) = displays.iter().find(|d| {
            let b = d.bounds();
            let x = f32::from(b.origin.x);
            let y = f32::from(b.origin.y);
            let w = f32::from(b.size.width);
            let h = f32::from(b.size.height);
            fg_x >= x && fg_x < x + w && fg_y >= y && fg_y < y + h
        }) {
            return Some((
                d.id(),
                overlay_bounds(
                    d.visible_bounds(),
                    OVERLAY_WIDTH,
                    OVERLAY_HEIGHT,
                    OVERLAY_BOTTOM_MARGIN,
                ),
            ));
        }
    }
    cx.primary_display()
        .or_else(|| displays.into_iter().next())
        .map(|d| {
            (
                d.id(),
                overlay_bounds(
                    d.visible_bounds(),
                    OVERLAY_WIDTH,
                    OVERLAY_HEIGHT,
                    OVERLAY_BOTTOM_MARGIN,
                ),
            )
        })
}

impl OverlayController {
    pub(crate) fn show_overlay(
        &mut self,
        snapshot: Snapshot,
        workbench: Entity<super::Workbench>,
        cx: &mut Context<super::Workbench>,
    ) {
        if let Some(handle) = self.handle {
            if let Some(view) = &self.view {
                let updated = view.clone();
                let snap = snapshot.clone();
                if handle
                    .update(cx, |_, window, cx| {
                        updated.update(cx, |v, cx| {
                            v.apply(snap);
                            cx.notify();
                        });
                        configure_window_style(window);
                    })
                    .is_ok()
                {
                    return;
                }
            }
            self.handle = None;
            self.view = None;
            cx.set_global(VoiceOverlaySlot(None));
        }

        self.pending = Some(snapshot);
        if self.opening {
            return;
        }
        self.opening = true;
        let locked = self.locked_display.or_else(|| pick_display(cx));
        self.locked_display = locked;
        let (display_id, bounds) = locked.unwrap_or_else(|| {
            (
                DisplayId::new(0),
                Bounds {
                    origin: Point::new(px(100.), px(100.)),
                    size: size(px(OVERLAY_WIDTH), px(OVERLAY_HEIGHT)),
                },
            )
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: locked.is_some().then_some(display_id),
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let initial = self.pending.clone();
        let task = cx.open_window(options, move |window, cx| {
            configure_window_style(window);
            let snap = initial.unwrap_or_else(|| Snapshot {
                phase: Phase::RequestingPermission,
                level: 0.,
                elapsed_ms: 0,
                status: String::new(),
                live_text: String::new(),
                theme: Theme::load(0),
            });
            cx.new(move |_| VoiceOverlayView::new(snap))
        });
        cx.spawn(async move |_, cx| {
            let Ok(window_handle) = task.await else {
                let _ = workbench.update(cx, |this, _| {
                    this.voice.overlay.opening = false;
                });
                return;
            };
            let _ = workbench.update(cx, |this, cx| {
                this.voice.overlay.opening = false;
                let Some(latest) = this.voice.overlay.pending.take() else {
                    let _ = window_handle.update(cx, |_, w, _| w.remove_window());
                    return;
                };
                let entity = window_handle
                    .update(cx, |view, window, cx| {
                        configure_window_style(window);
                        view.apply(latest);
                        cx.notify();
                        cx.entity()
                    })
                    .ok();
                let any_handle: AnyWindowHandle = window_handle.into();
                this.voice.overlay.handle = Some(any_handle);
                this.voice.overlay.view = entity;
                cx.set_global(VoiceOverlaySlot(Some(any_handle)));
            });
        })
        .detach();
    }

    pub fn update_theme(&mut self, theme: Theme, cx: &mut App) {
        if let Some(pending) = &mut self.pending {
            pending.theme = theme;
        }
        if let (Some(handle), Some(view)) = (self.handle, &self.view) {
            let updated = view.clone();
            let _ = handle.update(cx, |_, _, cx| {
                updated.update(cx, |v, cx| {
                    v.set_theme(theme);
                    cx.notify();
                });
            });
        }
    }

    pub fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn hide(&mut self, cx: &mut App) {
        self.next_generation();
        self.pending = None;
        self.opening = false;
        self.locked_display = None;
        self.view = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.update(cx, |_, w, _| w.remove_window());
        }
        cx.set_global(VoiceOverlaySlot(None));
    }
}

fn configure_window_style(window: &Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(RawWindowHandle::Win32(handle)) =
            HasWindowHandle::window_handle(window).map(|h| h.as_raw())
        {
            platform::configure_overlay_hwnd(handle.hwnd.get(), true);
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_level_computes_rms_and_handles_empty() {
        assert_eq!(pcm_level(&[]), 0.);
        assert_eq!(pcm_level(&[0; 320]), 0.);
        let samples = [0, 64, 0, 192];
        assert!((pcm_level(&samples) - 0.5).abs() < 1e-4);
        let full = [0xff, 0x7f, 0x00, 0x80];
        assert!(pcm_level(&full) <= 1.0 && pcm_level(&full) > 0.99);
    }

    #[test]
    fn waveform_smoothing_and_bar_heights_match_spec() {
        assert_eq!(clamp_level(f32::NAN), 0.);
        assert_eq!(clamp_level(0.5), 1.0);
        assert_eq!(smooth_level(0.0, 1.0, true), 1.0);
        let step = smooth_level(0.0, 1.0, false);
        assert!((step - 0.18).abs() < 1e-5);
        assert_eq!(smooth_level(0.998, 1.0, false), 1.0);

        let idle = bar_heights(0.0);
        assert_eq!(idle.len(), 11);
        assert!((idle[0] - 6.84).abs() < 1e-3);
        let peak = bar_heights(1.0);
        assert_eq!(peak[3], 26.0);
        assert_eq!(peak[0], peak[10]);

        let text_idle = text_bar_heights(0.0);
        assert_eq!(text_idle.len(), 3);
        assert!((text_idle[0] - 6.8).abs() < 1e-3);
        let text_peak = text_bar_heights(1.0);
        assert_eq!(text_peak[1], 18.0);
        assert_eq!(text_peak[0], text_peak[2]);
        assert!(text_peak[1] > text_peak[0]);
    }

    #[test]
    fn format_elapsed_and_single_line_truncate_cleanly() {
        assert_eq!(format_elapsed(0), "00:00");
        assert_eq!(format_elapsed(1_900), "00:01");
        assert_eq!(format_elapsed(65_000), "01:05");
        assert_eq!(format_elapsed(600_000), "10:00");

        let long = format!("你\n好\t{}", "a".repeat(300));
        let cleaned = single_line(&long);
        assert!(!cleaned.contains('\n') && !cleaned.contains('\t'));
        assert_eq!(cleaned.chars().count(), MAX_CAPTION_CHARS);
    }

    #[test]
    fn overlay_bounds_centers_in_work_area_including_negative_monitors() {
        let primary = Bounds {
            origin: Point::new(px(0.), px(0.)),
            size: size(px(1920.), px(1032.)),
        };
        let b = overlay_bounds(primary, 520., 64., 88.);
        assert_eq!(f32::from(b.origin.x), 700.);
        assert_eq!(f32::from(b.origin.y), 880.);

        let secondary = Bounds {
            origin: Point::new(px(-1920.), px(0.)),
            size: size(px(1920.), px(1040.)),
        };
        let b2 = overlay_bounds(secondary, 520., 64., 88.);
        assert_eq!(f32::from(b2.origin.x), -1220.);
        assert_eq!(f32::from(b2.origin.y), 888.);

        let tiny = Bounds {
            origin: Point::new(px(0.), px(40.)),
            size: size(px(800.), px(100.)),
        };
        let b3 = overlay_bounds(tiny, 520., 64., 88.);
        assert_eq!(f32::from(b3.origin.y), 40.);
    }
}
