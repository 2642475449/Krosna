//! 文件标签和终端链接共用图片识别、解码与视口交互。
use crate::{
    layout::Rect,
    model::{Preview, Tab},
    shell::symbol,
    ui, Workbench,
};
use gpui::{
    canvas, div, fill, img, point, prelude::*, px, size, Bounds, Context, Div, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, SharedString,
};
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
const MAX_PIXELS: u32 = 16_000_000;
const LOCAL_BYTES: u64 = 64 * 1024 * 1024;
const LOCAL_PIXELS: u64 = 48_000_000;
const MAX_EDGE: u32 = 8192;
const MODES_H: f32 = 34.;

pub(crate) fn image_name(name: &str) -> bool {
    let path = name.split(['?', '#']).next().unwrap_or_default();
    path.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg"
        )
    })
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    Source,
    Split,
    #[default]
    Preview,
}
#[derive(Clone, Copy, Default, PartialEq)]
enum Detail {
    #[default]
    Full,
    Reduced,
    Loading,
    Failed,
}

// JPEG 在反变换时直接缩小，避免为适应窗口先分配整张原图。
fn jpeg_preview(bytes: &[u8], w: u32, h: u32) -> Option<image::DynamicImage> {
    let mut decoder = jpeg_decoder::Decoder::new(bytes);
    decoder.set_max_decoding_buffer_size(40_000_000);
    let divisor = if w.max(h) > 6144 { 4 } else { 2 };
    let (width, height) = decoder
        .scale(w.div_ceil(divisor) as u16, h.div_ceil(divisor) as u16)
        .ok()?;
    let pixels = decoder.decode().ok()?;
    let (w, h) = (width.into(), height.into());
    match decoder.info()?.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => image::RgbImage::from_raw(w, h, pixels).map(Into::into),
        jpeg_decoder::PixelFormat::L8 => image::GrayImage::from_raw(w, h, pixels).map(Into::into),
        _ => None,
    }
}

#[derive(Clone, Default)]
pub(crate) struct Picture {
    pub(crate) image: Option<Arc<gpui::Image>>,
    pub(crate) rendered: Option<Arc<gpui::RenderImage>>,
    detail: Detail,
    error: Option<&'static str>,
    pub(crate) natural: [f32; 2],
    svg: Option<SharedString>,
    transparent: bool,
    mode: Mode,
    zoom: Option<f32>,
    pan: [f32; 2],
    drag: Option<Point<Pixels>>,
}
impl Picture {
    pub(crate) fn load(path: &Path) -> Self {
        let svg = path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("svg"));
        let limit = if svg { MAX_BYTES } else { LOCAL_BYTES };
        std::fs::File::open(path)
            .map_err(|_| "pictureReadError")
            .and_then(|f| Self::decode(f, svg, limit))
            .unwrap_or_else(|error| Self {
                error: Some(error),
                ..Self::default()
            })
    }

    pub(crate) fn decode(input: impl Read, svg: bool, limit: u64) -> Result<Self, &'static str> {
        const INVALID: &str = "pictureInvalid";
        const SIZE: &str = "pictureDimensions";
        let mut bytes = Vec::new();
        input
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "pictureReadError")?;
        if bytes.len() as u64 > limit {
            return Err(if svg {
                "pictureSvgLimit"
            } else {
                "pictureByteLimit"
            });
        }
        let mut pic = Self::default();
        let format = if svg {
            let text = std::str::from_utf8(&bytes).map_err(|_| INVALID)?;
            pic.svg = Some(text.to_owned().into());
            let Ok(tree) = resvg::usvg::Tree::from_data(&bytes, &Default::default()) else {
                pic.error = Some(INVALID);
                return Ok(pic);
            };
            let size = tree.size();
            if size.width().ceil() * size.height().ceil() > MAX_PIXELS as f32 {
                pic.error = Some("pictureLegacyLimit");
                return Ok(pic);
            }
            pic.natural = [size.width(), size.height()];
            pic.transparent = true;
            gpui::ImageFormat::Svg
        } else {
            use image::{metadata::Orientation as O, ImageDecoder, ImageFormat as F};
            let kind = image::guess_format(&bytes).map_err(|_| INVALID)?;
            let format = match kind {
                F::Png => gpui::ImageFormat::Png,
                F::Jpeg => gpui::ImageFormat::Jpeg,
                F::Gif => gpui::ImageFormat::Gif,
                F::WebP => gpui::ImageFormat::Webp,
                F::Bmp => gpui::ImageFormat::Bmp,
                F::Ico => gpui::ImageFormat::Ico,
                _ => return Err(INVALID),
            };
            let mut decoder = image::ImageReader::with_format(Cursor::new(&bytes), kind)
                .into_decoder()
                .map_err(|_| INVALID)?;
            let (w, h) = decoder.dimensions();
            let pixels = u64::from(w) * u64::from(h);
            if pixels == 0 {
                return Err(INVALID);
            }
            let large = pixels > u64::from(MAX_PIXELS);
            if large && (limit != LOCAL_BYTES || !matches!(kind, F::Jpeg | F::Png | F::Bmp)) {
                return Err("pictureLegacyLimit");
            }
            if pixels > LOCAL_PIXELS || w.max(h) > MAX_EDGE {
                return Err(SIZE);
            }
            let orientation = decoder.orientation().map_err(|_| INVALID)?;
            pic.natural = if matches!(
                orientation,
                O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH
            ) {
                [h as f32, w as f32]
            } else {
                [w as f32, h as f32]
            };
            pic.transparent = decoder.color_type().has_alpha();
            if large {
                let mut preview = (kind == F::Jpeg)
                    .then(|| jpeg_preview(&bytes, w, h))
                    .flatten()
                    .or_else(|| {
                        image::DynamicImage::from_decoder(decoder)
                            .ok()
                            .map(|img| img.thumbnail(3072, 3072))
                    })
                    .ok_or(INVALID)?;
                preview.apply_orientation(orientation);
                let mut rgba = preview.into_rgba8();
                for pixel in rgba.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                pic.rendered = Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
                    rgba,
                )])));
                pic.detail = Detail::Reduced;
            } else {
                image::DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
            }
            format
        };
        pic.image = Some(Arc::new(gpui::Image::from_bytes(format, bytes)));
        Ok(pic)
    }
    pub(crate) fn retain_view(&mut self, old: &Self) {
        if self.svg.is_some() {
            self.mode = old.mode;
        }
        self.zoom = old.zoom;
        self.pan = old.pan;
    }
    pub(crate) fn shows_source(&self) -> bool {
        self.mode != Mode::Preview
    }
    pub(crate) fn editor_rect(&self, mut r: Rect) -> Option<Rect> {
        if !self.shows_source() {
            return None;
        }
        r.y += MODES_H;
        r.h -= MODES_H;
        if self.mode == Mode::Split {
            r.w *= 0.5;
        }
        Some(r)
    }
    fn scale(&self, area: [f32; 2]) -> f32 {
        self.zoom.unwrap_or_else(|| {
            let max = if self.svg.is_some() { 4. } else { 1. };
            ((area[0] - 32.).max(1.) / self.natural[0])
                .min((area[1] - 32.).max(1.) / self.natural[1])
                .min(max)
        })
    }
    fn offset(&self, area: [f32; 2]) -> [f32; 2] {
        let scale = self.scale(area);
        std::array::from_fn(|i| {
            let max = ((self.natural[i] * scale - area[i]) / 2.).max(0.);
            self.pan[i].clamp(-max, max)
        })
    }
    fn magnify(&mut self, area: [f32; 2], factor: f32, anchor: [f32; 2]) {
        let old = self.scale(area);
        let next = (old * factor).clamp(0.001, 32.);
        let pan = self.offset(area);
        self.pan = std::array::from_fn(|i| anchor[i] + (pan[i] - anchor[i]) * next / old);
        self.zoom = Some(next);
        self.pan = self.offset(area);
    }
    fn reset(&mut self, zoom: Option<f32>) {
        self.zoom = zoom;
        self.pan = [0.; 2];
        self.drag = None;
    }
}
impl Workbench {
    fn picture_mut(&mut self, id: usize) -> Option<&mut Picture> {
        let tab = self
            .project
            .model
            .panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .chain(self.chrome.links.side.iter_mut())
            .chain(self.chrome.docks.aux_tabs.iter_mut().filter_map(|t| match &mut t.content {
                crate::docks::AuxContent::File(tab) => Some(tab.as_mut()),
                _ => None,
            }))
            .find(|t| t.id == id)?;
        match &mut tab.preview {
            Preview::Image(pic) => Some(pic),
            _ => None,
        }
    }

    fn change_picture(
        &mut self,
        id: usize,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Picture),
    ) {
        if let Some(pic) = self.picture_mut(id) {
            update(pic);
            if pic.detail == Detail::Reduced && pic.zoom.is_some_and(|z| z >= 0.5) {
                if let Some(original) = pic.image.clone() {
                    pic.detail = Detail::Loading;
                    let epoch = self.epoch;
                    let renderer = cx.svg_renderer();
                    let job = cx.background_spawn(async move {
                        let rendered = original.to_image_data(renderer).ok();
                        (original, rendered)
                    });
                    cx.spawn(async move |this, cx| {
                        let (original, rendered) = job.await;
                        let _ = this.update(cx, |this, cx| {
                            if this.epoch != epoch {
                                return;
                            }
                            let Some(pic) = this.picture_mut(id) else {
                                return;
                            };
                            if !pic
                                .image
                                .as_ref()
                                .is_some_and(|img| Arc::ptr_eq(img, &original))
                            {
                                return;
                            }
                            if let Some(full) = rendered {
                                pic.detail = Detail::Full;
                                if let Some(old) = pic.rendered.replace(full) {
                                    cx.drop_image(old, None);
                                }
                            } else {
                                pic.detail = Detail::Failed;
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            cx.notify();
        }
    }

    pub(crate) fn picture_view(
        &self,
        tab: &Tab,
        pic: &Picture,
        r: Rect,
        side: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let id = tab.id;
        let path = tab.path.clone().unwrap_or_default();
        let mut root = ui::col().size_full().overflow_hidden();
        let mut y = if side { 36. } else { 38. };
        if pic.svg.is_some() {
            y += MODES_H;
            let mut modes = ui::segmented_strip(t);
            for (key, mode) in [
                ("previewModeSource", Mode::Source),
                ("previewModeSplit", Mode::Split),
                ("previewModePreview", Mode::Preview),
            ] {
                modes = modes.child(ui::segment(t, key, self.t(key), pic.mode == mode).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change_picture(id, cx, |p| {
                            p.mode = mode;
                            p.drag = None;
                        })
                    }),
                ));
            }
            root = root.child(
                ui::row()
                    .flex_none()
                    .h(px(MODES_H))
                    .px_2()
                    .justify_center()
                    .child(modes),
            );
        }
        let mut body = ui::row().flex_1().min_h_0().w_full().overflow_hidden();
        if pic.shows_source() {
            // 主标签左侧由原生编辑器覆盖，侧栏仍展示只读源码。
            let mut source = div()
                .id(("svg-source", id))
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_scroll()
                .border_r_1()
                .border_color(t.border);
            if side {
                source = source.child(
                    div()
                        .p_3()
                        .font_family(crate::style::CODE)
                        .child(pic.svg.clone().unwrap_or_default()),
                );
            } else if let Some(error) = self.editors.open.get(&path).and_then(|e| e.error.clone()) {
                source = source.child(error);
            }
            body = body.child(source);
            if pic.mode == Mode::Source {
                return root.child(body);
            }
        }
        let Some(image) = pic.image.clone() else {
            return root.child(
                body.child(
                    ui::col()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .child(self.t(pic.error.unwrap_or("pictureInvalid")))
                        .child(
                            ui::button(
                                t,
                                "open-image",
                                ui::ButtonVariant::Secondary,
                                ui::ControlSize::Compact,
                                self.t("openInAssociatedApp"),
                            )
                            .on_click(move |_, _, cx| cx.open_with_system(&path)),
                        ),
                ),
            );
        };
        let width = (r.w - 2.) * if pic.mode == Mode::Split { 0.5 } else { 1. };
        let area = [width.max(1.), (r.h - y - 1.).max(1.)];
        let center = [r.x + r.w - width / 2. - 1., r.y + y + area[1] / 2.];
        let scale = pic.scale(area);
        let pan = pic.offset(area);
        let [w, h] = pic.natural.map(|v| v * scale);
        let x = ((area[0] - w) / 2. + pan[0]).round();
        let top = ((area[1] - h) / 2. + pan[1]).round();
        let mut surface = div()
            .id(("picture", id))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .when(w > area[0] || h > area[1], |d| d.cursor_move())
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let delta = f32::from(e.delta.pixel_delta(px(20.)).y);
                let anchor = [
                    f32::from(e.position.x) - center[0],
                    f32::from(e.position.y) - center[1],
                ];
                this.change_picture(id, cx, |p| {
                    p.magnify(area, (delta * 0.004).clamp(-1., 1.).exp(), anchor)
                });
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    this.change_picture(id, cx, |p| {
                        if e.click_count == 2 {
                            p.reset(p.zoom.is_none().then_some(1.));
                        } else {
                            p.drag = Some(e.position);
                        }
                    });
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.dragging() {
                    this.change_picture(id, cx, |p| {
                        if let Some(prev) = p.drag {
                            p.pan = p.offset(area);
                            p.pan[0] += f32::from(e.position.x - prev.x);
                            p.pan[1] += f32::from(e.position.y - prev.y);
                            p.pan = p.offset(area);
                            p.drag = Some(e.position);
                        }
                    });
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.change_picture(id, cx, |p| p.drag = None)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.change_picture(id, cx, |p| p.drag = None)),
            );
        if pic.transparent {
            surface = surface.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let left = x.max(0.);
                        let right = (x + w).min(area[0]);
                        let start = top.max(0.);
                        let end = (top + h).min(area[1]);
                        let tile = 12.;
                        let mut row = ((start - top) / tile).floor() as i32;
                        while top + row as f32 * tile < end {
                            let y = top + row as f32 * tile;
                            let mut col = ((left - x) / tile).floor() as i32;
                            while x + col as f32 * tile < right {
                                let a = x + col as f32 * tile;
                                if (row + col) % 2 == 0 {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            bounds.origin + point(px(a), px(y)),
                                            size(px(tile.min(right - a)), px(tile.min(end - y))),
                                        ),
                                        t.hover,
                                    ));
                                }
                                col += 1;
                            }
                            row += 1;
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        surface = surface.child(
            img(pic
                .rendered
                .clone()
                .map(gpui::ImageSource::from)
                .unwrap_or_else(|| image.into()))
            .absolute()
            .left(px(x))
            .top(px(top))
            .w(px(w))
            .h(px(h)),
        );
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_uppercase();
        let info = format!(
            "{}  {} × {}",
            ext,
            pic.natural[0].round(),
            pic.natural[1].round()
        );
        let mut controls = ui::row()
            .flex_none()
            .gap_1()
            .p_1()
            .rounded_md()
            .bg(t.panel)
            .border_1()
            .border_color(t.border)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if width > 480. || (width > 360. && pic.detail == Detail::Full) {
            controls = controls.child(
                div()
                    .px_2()
                    .text_size(px(ui::tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(info),
            );
        }
        if pic.detail != Detail::Full {
            let key = match pic.detail {
                Detail::Loading => "pictureLoading",
                Detail::Failed => "pictureFullError",
                _ => "pictureOriginal",
            };
            controls = controls.child(
                ui::button(
                    t,
                    "picture-original",
                    ui::ButtonVariant::Secondary,
                    ui::ControlSize::Compact,
                    self.t(key),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_picture(id, cx, |p| {
                        if p.detail == Detail::Failed {
                            p.detail = Detail::Reduced;
                        }
                        p.reset(Some(1.));
                    });
                })),
            );
        }
        for (key, label, factor) in [
            ("pdfZoomOut", symbol("min", 14.).into_any_element(), 0.8),
            (
                "zoomReset",
                format!("{:.0}%", scale * 100.).into_any_element(),
                0.,
            ),
            ("pdfZoomIn", symbol("plus", 14.).into_any_element(), 1.25),
            ("zoomFit", self.t("zoomFit").into_any_element(), -1.),
        ] {
            controls = controls.child(
                ui::button(
                    t,
                    key,
                    ui::ButtonVariant::Ghost,
                    ui::ControlSize::Compact,
                    label,
                )
                .tooltip(crate::shell::tip(self.t(key), t))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_picture(id, cx, |p| {
                        if factor <= 0. {
                            p.reset((factor == 0.).then_some(1.));
                        } else {
                            p.magnify(area, factor, [0.; 2]);
                        }
                    })
                })),
            );
        }
        root.child(
            body.child(
                surface.child(
                    ui::row()
                        .absolute()
                        .bottom_3()
                        .w_full()
                        .justify_center()
                        .child(controls),
                ),
            ),
        )
    }
}

pub(crate) fn smoke(w: &gpui::Window, view: gpui::Entity<Workbench>) {
    let window = w.window_handle();
    w.on_next_frame(move |_, cx| {
        cx.spawn(async move |cx| check_preview(view, window, cx).await)
            .detach();
    });
}

async fn check_preview(
    view: gpui::Entity<Workbench>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    let delay = std::time::Duration::from_millis(60);
    if let Some(name) = std::env::var_os("KROSNA_SMOKE_LARGE_IMAGE") {
        view.update(cx, |v, cx| {
            v.tree_preview(v.project.root.join(name), true, cx)
        });
        for _ in 0..500 {
            cx.background_executor().timer(delay).await;
            let done = view.update(cx, |v, cx| {
                let m = &v.project.model;
                let tab = m.pane(m.active).tab();
                let Preview::Image(pic) = &tab.preview else {
                    return false;
                };
                let size = pic.rendered.as_ref().expect("preview").size(0);
                match pic.detail {
                    Detail::Reduced => {
                        assert!(size.width.0 < pic.natural[0] as i32);
                        println!("REDUCED {}x{}", size.width.0, size.height.0);
                        v.change_picture(tab.id, cx, |p| p.reset(Some(1.)));
                        false
                    }
                    Detail::Full => {
                        assert_eq!([size.width.0 as f32, size.height.0 as f32], pic.natural);
                        println!("ORIGINAL {}x{}", size.width.0, size.height.0);
                        true
                    }
                    Detail::Loading => false,
                    Detail::Failed => panic!("full image failed"),
                }
            });
            if done {
                cx.background_executor().timer(delay * 5).await;
                println!("LARGE_PICTURE_OK");
                let _ = cx.update(|cx| cx.quit());
                return;
            }
        }
        panic!("large image timeout");
    }
    for file in ["dashscope.ico", "deepseek.ico", "openai.svg"] {
        view.update(cx, |v, cx| {
            let path = v
                .project
                .root
                .join("src/assets/voice-provider-icons")
                .join(file);
            v.tree_preview(path, true, cx);
        });
        for _ in 0..60 {
            cx.background_executor().timer(delay).await;
            if view.update(cx, |v, _| {
                let m = &v.project.model;
                let tab = m.pane(m.active).tab();
                tab.path.as_ref().is_some_and(|path| path.ends_with(file))
                    && matches!(&tab.preview, Preview::Image(p) if p.image.is_some())
            }) {
                break;
            }
        }
        cx.background_executor().timer(delay).await;
        let (center, modes_y) = window
            .update(cx, |_, w, cx| {
                let v = view.read(cx);
                let m = &v.project.model;
                let size = w.viewport_size();
                let r = m
                    .tree
                    .frame(size.width.into(), size.height.into(), Some(m.width))
                    .panes[0]
                    .1;
                let Preview::Image(pic) = &m.pane(m.active).tab().preview else {
                    panic!("image")
                };
                assert!(m
                    .pane(m.active)
                    .tab()
                    .path
                    .as_ref()
                    .is_some_and(|p| p.ends_with(file)));
                if file != "dashscope.ico" {
                    assert!(pic.rendered.is_some(), "image ready before tab switch");
                }
                pic.image
                    .as_ref()
                    .expect("image")
                    .to_image_data(cx.svg_renderer())
                    .expect("render");

                (
                    point(px(r.x + r.w / 2.), px(r.y + r.h / 2. + 19.)),
                    r.y + 38. + MODES_H / 2.,
                )
            })
            .expect("window");
        if file == "deepseek.ico" {
            continue;
        }
        if file.ends_with(".ico") {
            window
                .update(cx, |_, w, cx| {
                    for _ in 0..5 {
                        w.dispatch_event(
                            gpui::PlatformInput::Scroll(ScrollEvent {
                                position: center,
                                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(260.))),
                                ..Default::default()
                            }),
                            cx,
                        );
                    }
                })
                .expect("zoom");
            cx.background_executor().timer(delay).await;
            window
                .update(cx, |_, w, cx| {
                    crate::smoke::drag(w, cx, center.x.into(), center.y.into(), 16., 18.);
                })
                .expect("drag");
            view.update(cx, |v, _| {
                let m = &v.project.model;
                let Preview::Image(p) = &m.pane(m.active).tab().preview else {
                    panic!("image")
                };
                assert_eq!(p.natural, [32., 32.]);
                assert_eq!(p.zoom, Some(32.));
                assert!(p.pan[0] > 0. || p.pan[1] > 0., "drag");
            });
        } else {
            window
                .update(cx, |_, w, cx| {
                    crate::smoke::drag(w, cx, center.x.into(), modes_y, 0., 0.);
                })
                .expect("click split");
            for _ in 0..50 {
                cx.background_executor().timer(delay).await;
                if view.update(cx, |v, _| {
                    v.editors.open.values().any(|ed| ed.hwnd.is_some())
                }) {
                    break;
                }
            }
            let id = view.update(cx, |v, _| {
                let m = &v.project.model;
                let tab = m.pane(m.active).tab();
                assert!(
                    matches!(&tab.preview,Preview::Image(p) if p.mode==Mode::Split),
                    "split"
                );
                assert!(
                    v.editors.open.values().any(|ed| ed.hwnd.is_some()),
                    "mounted editor"
                );
                tab.id
            });
            for mode in [Mode::Source, Mode::Preview] {
                view.update(cx, |v, cx| v.change_picture(id, cx, |p| p.mode = mode));
                cx.background_executor().timer(delay).await;
            }
        }
    }
    println!("PICTURE_PREVIEW_OK ico zoom drag svg split source preview");
    let _ = cx.update(|cx| cx.quit());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_preview_scales_odd_dimensions() {
        let mut bytes = vec![];
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode_image(&image::RgbImage::new(101, 201))
            .expect("encode");
        let reduced = jpeg_preview(&bytes, 101, 201).expect("preview");
        assert_eq!((reduced.width(), reduced.height()), (51, 101));
    }
    #[test]
    fn image_errors_distinguish_limits_from_corruption() {
        assert_eq!(
            Picture::decode(&b"bad"[..], false, LOCAL_BYTES).err(),
            Some("pictureInvalid")
        );
        assert_eq!(
            Picture::decode(&b"bad"[..], false, 2).err(),
            Some("pictureByteLimit")
        );
        let mut data = Cursor::new(Vec::new());
        image::RgbImage::new(MAX_EDGE + 1, 1)
            .write_to(&mut data, image::ImageFormat::Png)
            .expect("png");
        assert_eq!(
            Picture::decode(&data.into_inner()[..], false, LOCAL_BYTES).err(),
            Some("pictureDimensions")
        );
    }
    #[test]
    fn real_ico_uses_native_decoder_with_original_size() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/assets/voice-provider-icons");
        let root = dunce::canonicalize(root).expect("assets");
        let path = root.join("dashscope.ico");
        let Preview::Image(pic) = super::super::load(&root, &path, 0, false).expect("file") else {
            panic!("image")
        };
        assert_eq!(pic.natural, [32., 32.]);
        assert_eq!(pic.scale([800., 600.]), 1.);
        let image = pic.image.expect("ICO");
        assert_eq!(
            image::guess_format(&image.bytes).ok(),
            Some(image::ImageFormat::Ico)
        );
        assert!(pic.transparent);
        assert!(Picture::load(&root.join("deepseek.ico")).image.is_some());
        assert!(image_name("https://example.com/asset.ICO?v=1#test"));
        assert!(!image_name("icon.ico.txt"));
    }
    #[test]
    fn svg_split_and_reload_keep_view() {
        let mut pic = Picture::decode(
            &include_bytes!("../../../../../src/assets/voice-provider-icons/openai.svg")[..],
            true,
            MAX_BYTES,
        )
        .expect("svg");
        assert!(pic.image.is_some() && pic.svg.is_some());
        let mut next = pic.clone();
        pic.mode = Mode::Split;
        pic.magnify([400., 200.], 1.25, [0.; 2]);
        next.retain_view(&pic);
        let rect = next
            .editor_rect(Rect {
                x: 0.,
                y: 0.,
                w: 600.,
                h: 400.,
            })
            .expect("editor");
        assert_eq!(rect.w, 300.);
        assert_eq!(rect.y, MODES_H);
        assert_eq!(next.zoom, pic.zoom);
        let broken = Picture::decode(&b"<svg"[..], true, MAX_BYTES).expect("source");
        assert!(broken.image.is_none() && broken.svg.is_some());
    }
    #[test]
    fn zoom_anchors_at_pointer_and_clamps_pan() {
        let mut p = Picture {
            natural: [500., 300.],
            ..Default::default()
        };
        let area = [250., 150.];
        assert!(p.scale(area) < 1.);
        p.reset(Some(1.));
        p.magnify(area, 2., [30., 20.]);
        assert_eq!(p.pan, [-30., -20.]);
        p.pan = [1000., -1000.];
        assert_eq!(p.offset(area), [375., -225.]);
        p.reset(None);
        assert_eq!(p.pan, [0.; 2]);
        assert!(Picture::decode(&b"binary"[..], false, MAX_BYTES).is_err());
        assert!(Picture::decode(&b"<svg/>"[..], true, 2).is_err());
    }
}
