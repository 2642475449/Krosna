//! WebView 只传物理像素几何与样式。绘制顺序和裁剪范围由同一张 GPUI 画布维护。
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{
    canvas, fill, point, prelude::*, px, rgba, size, AnyElement, Bounds, ContentMask, FontStyle,
    FontWeight, Pixels, RenderImage, TextAlign,
};
use image::{Frame, ImageFormat, ImageReader, Limits, RgbaImage};
use krosna_lib::workspace_surface::Region;
use resvg::{tiny_skia, usvg};
use std::{cell::RefCell, collections::VecDeque, io::Cursor, sync::Arc};

const PNG: &str = "data:image/png;base64,";
const MAX_SVG: usize = 96 * 1024;
const MAX_DATA: usize = 192 * 1024;
const MAX_SIDE: u32 = 256;
const CACHE_BYTES: usize = 8 * 1024 * 1024;
const CACHE_ITEMS: usize = 128;

pub(crate) fn bounds([x, y, w, h]: [i32; 4], scale: f32) -> Bounds<Pixels> {
    let logical = |n: i32| px(n as f32 / scale);
    Bounds::new(point(logical(x), logical(y)), size(logical(w), logical(h)))
}

pub fn control_icon(svg: &str, side: u32, color: u32) -> Option<Arc<RenderImage>> {
    ICONS.with(|cache| cache.borrow_mut().load(svg, side, side, color))
}

pub fn render(region: &Region, scale: f32, file_hover: Option<(u32, u16)>) -> AnyElement {
    let items = region.items.clone();
    let widgets = region.widgets.clone();
    let mut lists = region.lists.clone();
    for list in &mut lists {
        if let Some(input) = list.input.as_ref().filter(|_| list.row_height == 24) {
            list.hovered = file_hover
                .filter(|(route, _)| *route == input.route)
                .map(|(_, i)| i);
        }
    }
    canvas(
        |_, _, _| (),
        move |viewport, _, window, cx| {
            if !scale.is_finite() || scale <= 0. {
                return;
            }
            for item in items {
                let rect = bounds(item.rect, scale);
                let clip = bounds(item.clip, scale).intersect(&viewport);
                let visible = rect.intersect(&clip);
                if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                    continue;
                }
                let radius = px(item.radius.max(0) as f32 / scale)
                    .min(rect.size.width * 0.5)
                    .min(rect.size.height * 0.5);
                let color = rgba(item.color);
                window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
                    if !item.icon.is_empty() {
                        if let Some(icon) = ICONS.with(|cache| {
                            cache.borrow_mut().load(
                                &item.icon,
                                item.rect[2] as u32,
                                item.rect[3] as u32,
                                item.color,
                            )
                        }) {
                            let _ = window.paint_image(rect, rect, radius.into(), icon, 0, false);
                        }
                    } else if item.text.is_empty() {
                        window.paint_quad(fill(rect, color).corner_radii(radius));
                    } else {
                        // shape_line 只能接收单行。坐标始终使用原始左端，裁剪不改变字形起点。
                        let label = item.text.replace(['\r', '\n'], " ");
                        let mut run = window.text_style().to_run(label.len());
                        run.font = gpui::font("Segoe UI");
                        run.font.weight = FontWeight(item.weight.clamp(1, 1000) as f32);
                        if item.italic {
                            run.font.style = FontStyle::Italic;
                        }
                        run.color = color.into();
                        let line = window.text_system().shape_line(
                            label.into(),
                            px(item.font.clamp(1, 512) as f32 / scale),
                            &[run],
                            None,
                        );
                        let _ = line.paint(
                            rect.origin,
                            rect.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                });
            }
            for widget in &widgets {
                crate::sidebar::git::paint_widget(widget, scale, viewport, window, cx);
            }
            for list in &lists {
                crate::sidebar::paint(list, scale, viewport, window, cx);
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

thread_local! {
    static ICONS:RefCell<IconCache>=RefCell::new(IconCache::default());
}

struct Entry {
    source: String,
    target: (u32, u32, u32),
    image: Option<Arc<RenderImage>>,
    bytes: usize,
}

#[derive(Default)]
struct IconCache {
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl IconCache {
    fn load(&mut self, source: &str, w: u32, h: u32, color: u32) -> Option<Arc<RenderImage>> {
        let png = source.starts_with(PNG);
        if !(1..=MAX_SIDE).contains(&w)
            || !(1..=MAX_SIDE).contains(&h)
            || source.len() > if png { MAX_DATA } else { MAX_SVG }
        {
            return None;
        }
        let target = (w, h, if png { color & 255 } else { color });
        if let Some(i) = self
            .entries
            .iter()
            .position(|e| e.target == target && e.source == source)
        {
            let entry = self.entries.remove(i)?;
            let image = entry.image.clone();
            self.entries.push_front(entry);
            return image;
        }
        let data = if let Some(payload) = source.strip_prefix(PNG) {
            decode_png(payload, w, h)
        } else {
            rasterize_svg(source, w, h, color)
        };
        let bytes = source.len() + data.as_ref().map_or(0, |d| d.len());
        let image = data.map(|mut buffer| {
            // 图元本身的透明度已在 SVG / PNG 中，额外合成父级透明度。
            let opacity = (color & 255) as u16;
            if opacity < 255 {
                for pixel in buffer.pixels_mut() {
                    pixel[3] = ((u16::from(pixel[3]) * opacity + 127) / 255) as u8;
                }
            }
            Arc::new(RenderImage::new(vec![Frame::new(buffer)]))
        });
        // 同时限制像素内存与条目，失败也缓存以免每帧重复解析无效资源。
        while self.entries.len() >= CACHE_ITEMS || self.bytes + bytes > CACHE_BYTES {
            self.bytes -= self.entries.pop_back()?.bytes;
        }
        self.bytes += bytes;
        self.entries.push_front(Entry {
            source: source.into(),
            target,
            image: image.clone(),
            bytes,
        });
        image
    }
}

fn decode_png(payload: &str, w: u32, h: u32) -> Option<RgbaImage> {
    let data = STANDARD.decode(payload).ok()?;
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let mut buffer = reader
        .decode()
        .ok()?
        .resize_exact(w, h, image::imageops::FilterType::Triangle)
        .into_rgba8();
    for pixel in buffer.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(buffer)
}

fn rasterize_svg(source: &str, w: u32, h: u32, color: u32) -> Option<RgbaImage> {
    use usvg::roxmltree::{Document, ParsingOptions};
    let doc = Document::parse_with_options(
        source,
        ParsingOptions {
            allow_dtd: false,
            // 前端允许 1024 个图元，另计文档和 svg 根节点。
            nodes_limit: 1026,
            entity_resolver: None,
        },
    )
    .ok()?;
    if doc.root_element().tag_name().name() != "svg" {
        return None;
    }
    for node in doc.descendants().filter(|node| node.is_element()) {
        // 只接受图标需要的矢量图元。禁止 use 展开、滤镜、嵌套图像和外部资源。
        if node.ancestors().count() > 24
            || !matches!(
                node.tag_name().name(),
                "svg"
                    | "g"
                    | "path"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "line"
                    | "polygon"
                    | "polyline"
                    | "title"
                    | "desc"
                    | "defs"
                    | "clipPath"
                    | "linearGradient"
                    | "radialGradient"
                    | "stop"
                    | "mask"
            )
        {
            return None;
        }
        for a in node.attributes() {
            if a.name() == "href" || a.name().starts_with("on") {
                return None;
            }
            let value = a.value().to_ascii_lowercase();
            if value.contains("@import")
                || value.split("url(").skip(1).any(|s| {
                    !s.trim_start()
                        .trim_start_matches(['\'', '"'])
                        .starts_with('#')
                })
            {
                return None;
            }
        }
    }
    let opts = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        style_sheet: Some(format!("svg {{color: #{:06x};}}", color >> 8)),
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&doc, &opts).ok()?;
    let mut pixels = tiny_skia::Pixmap::new(w, h)?;
    let natural = tree.size();
    let transform =
        tiny_skia::Transform::from_scale(w as f32 / natural.width(), h as f32 / natural.height());
    if !transform.is_valid() {
        return None;
    }
    resvg::render(&tree, transform, &mut pixels.as_mut());
    // tiny-skia 提供预乘透明度的 RGBA，GPUI RenderImage 需要直通透明度的 BGRA。
    for pixel in pixels.data_mut().chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for value in &mut pixel[..3] {
                *value = ((u16::from(*value) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    RgbaImage::from_raw(w, h, pixels.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><path fill="currentColor" d="M0 0h1v1H0Z"/></svg>"#;

    #[test]
    fn logical_pixels_and_clip() {
        let rect = bounds([-5, 10, 100, 25], 1.25);
        let visible = rect.intersect(&bounds([0, 15, 500, 100], 1.25));
        assert_eq!(visible.origin, point(px(0.), px(12.)));
        assert_eq!(visible.size, size(px(76.), px(16.)));
    }

    #[test]
    fn svg_current_color_is_straight_bgra_and_cached() -> Result<(), String> {
        let mut cache = IconCache::default();
        let a = cache.load(ICON, 8, 8, 0xff000080).ok_or("svg")?;
        let b = cache.load(ICON, 8, 8, 0xff000080).ok_or("svg cache")?;
        let c = cache.load(ICON, 8, 8, 0x00ff00ff).ok_or("svg tint")?;
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&b, &c));
        assert_eq!(&a.as_bytes(0).ok_or("pixels")?[..4], &[0, 0, 255, 128]);
        assert_eq!(&c.as_bytes(0).ok_or("pixels")?[..4], &[0, 255, 0, 255]);
        Ok(())
    }

    #[test]
    fn png_source_and_target_limits() -> Result<(), String> {
        let mut cache = IconCache::default();
        for width in [1, 1025] {
            let mut cursor = Cursor::new(Vec::new());
            let pixels = RgbaImage::from_pixel(width, 1, image::Rgba([123, 45, 67, 255]));
            pixels
                .write_to(&mut cursor, ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            let uri = format!("{PNG}{}", STANDARD.encode(cursor.into_inner()));
            let icon = cache.load(&uri, 1, 1, 255);
            if width == 1 {
                let img = icon.ok_or("png")?;
                assert_eq!(img.as_bytes(0), Some(&[67, 45, 123, 255][..]));
                let faded = cache.load(&uri, 1, 1, 128).ok_or("faded png")?;
                assert_eq!(faded.as_bytes(0), Some(&[67, 45, 123, 128][..]));
            } else {
                assert!(icon.is_none());
            }
        }
        assert!(cache.load(ICON, 257, 1, 0).is_none());
        assert!(cache.load(&"x".repeat(MAX_DATA + 1), 1, 1, 0).is_none());
        Ok(())
    }

    #[test]
    fn untrusted_resources_do_not_resolve() {
        let mut cache = IconCache::default();
        for source in [
            r#"<svg><image href="file:///private.png"/></svg>"#,
            r#"<svg><use href="https://example.org/i.svg"/></svg>"#,
            r#"<svg><path fill="url(https://example.org/s)"/></svg>"#,
            r#"<!DOCTYPE svg><svg/>"#,
            r#"<svg><script/></svg>"#,
            r#"<svg><filter/></svg>"#,
            "data:image/png;base64,broken",
        ] {
            assert!(cache.load(source, 8, 8, 0).is_none());
        }
        for i in 0..=CACHE_ITEMS {
            cache.load(&i.to_string(), 8, 8, 0);
        }
        assert_eq!(cache.entries.len(), CACHE_ITEMS);
        assert!(cache.bytes <= CACHE_BYTES);
    }
}
