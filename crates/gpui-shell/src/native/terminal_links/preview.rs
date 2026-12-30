use super::*;
use crate::documents::picture::{image_name, Picture};
use std::io::Read;
const LIMIT: u64 = 10 * 1024 * 1024;

pub(crate) enum Thumbnail {
    Scaled(Arc<gpui::RenderImage>, [f32; 2]),
    Original(Arc<gpui::Image>, [f32; 2]),
}
impl Thumbnail {
    pub(super) fn source(&self) -> gpui::ImageSource {
        match self {
            Self::Scaled(i, _) => i.clone().into(),
            Self::Original(i, _) => i.clone().into(),
        }
    }
    pub(super) fn bounds(&self, anchor: Anchor, w: f32, h: f32) -> [f32; 4] {
        let [iw, ih] = match self {
            Self::Scaled(_, size) | Self::Original(_, size) => *size,
        };
        let scale = (310f32.min(w - 26.) / iw)
            .min(230f32.min(h - 26.) / ih)
            .clamp(0., 1.);
        let (width, height) = ((iw * scale).max(1.), (ih * scale).max(1.));
        let place = |p: Pixels, size: f32, space: f32| {
            let p = f32::from(p);
            let start = if p + 14. + size + 18. <= space {
                p + 14.
            } else {
                p - size - 24.
            };
            start.clamp(8., (space - size - 18.).max(8.))
        };
        [
            place(anchor.x, width, w),
            place(anchor.y, height, h),
            width,
            height,
        ]
    }
}

pub(super) fn supported(name: &str) -> bool {
    image_name(name)
        || name
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("avif"))
}

// 在后台按显示尺寸解码，避免将整张高分辨率截图放进 GPU 缓存。
fn scaled(bytes: &[u8]) -> Option<Thumbnail> {
    use windows::{
        Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
        Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() }
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED).ok()? };
    let _apartment = Apartment;
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0).ok()?).ok()?;
    writer.WriteBytes(bytes).ok()?;
    writer.StoreAsync().ok()?.get().ok()?;
    writer.DetachStream().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;
    let (w, h) = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
    let (ow, oh) = (
        decoder.OrientedPixelWidth().ok()?,
        decoder.OrientedPixelHeight().ok()?,
    );
    if w.min(h) == 0
        || ow.min(oh) == 0
        || w.max(h) > 16384
        || u64::from(w) * u64::from(h) > 48_000_000
    {
        return None;
    }
    let scale = (620. / ow as f32).min(460. / oh as f32).min(1.);
    let resize = |n: u32| ((n as f32 * scale).round() as u32).max(1);
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(resize(w)).ok()?;
    transform.SetScaledHeight(resize(h)).ok()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .get()
        .ok()?
        .DetachPixelData()
        .ok()?;
    let rgba = image::RgbaImage::from_raw(resize(ow), resize(oh), pixels.to_vec())?;
    Some(Thumbnail::Scaled(
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(rgba)])),
        [ow as f32, oh as f32],
    ))
}
fn decode(input: impl Read, name: &str, limit: u64) -> Option<Thumbnail> {
    let mut bytes = Vec::new();
    input.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return None;
    }
    let svg = name.to_ascii_lowercase().ends_with(".svg");
    if !svg && !bytes.starts_with(b"GIF8") {
        if let Some(img) = scaled(&bytes) {
            return Some(img);
        }
    }
    // GIF 保留动画，SVG 沿用原生矢量绘制。系统缺少编解码器时回退到内置解码。
    let pic = Picture::decode(bytes.as_slice(), svg, limit).ok()?;
    Some(Thumbnail::Original(pic.image?, pic.natural))
}
// 解析器已规范化绝对路径；粘贴缓存和用户引用的本机图片不一定在项目内。
pub(super) fn unique_local(paths: &[PathBuf]) -> Option<PathBuf> {
    let [path] = paths else {
        return None;
    };
    let raw = path.to_string_lossy();
    (path.is_absolute() && !raw.starts_with(r"\\") && !raw.starts_with("//") && supported(&raw))
        .then(|| path.clone())
}
pub(super) fn local(path: &Path) -> Option<Thumbnail> {
    let name = path.file_name()?.to_str()?;
    if !supported(name) || !path.is_file() {
        return None;
    }
    decode(std::fs::File::open(path).ok()?, name, 16 * 1024 * 1024)
}
// 悬停只访问公网图片，固定已检查的解析结果，避免跳转到内网服务。
pub(super) fn remote(raw: &str) -> Option<Thumbnail> {
    use std::net::ToSocketAddrs;
    let url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.domain()?;
    let addr = (host, url.port_or_known_default()?)
        .to_socket_addrs()
        .ok()?
        .find(|a| match a.ip() {
            std::net::IpAddr::V4(ip) => {
                !ip.is_private()
                    && !ip.is_loopback()
                    && !ip.is_link_local()
                    && !ip.is_documentation()
                    && !matches!(
                        ip.octets(),
                        [0 | 224..=255, ..] | [100, 64..=127, ..] | [198, 18..=19, ..]
                    )
            }
            std::net::IpAddr::V6(ip) => {
                matches!(ip.segments()[0], 0x2000..=0x3fff) && ip.segments()[0] != 0x2002
            }
        })?;
    let response = reqwest::blocking::Client::builder()
        .no_proxy()
        .resolve(host, addr)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?
        .get(raw)
        .send()
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    decode(response, url.path(), LIMIT)
}

fn office(path: &Path, ext: &str) -> Option<Preview> {
    use crate::documents::{slides, spreadsheet, word};
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > 128 * 1024 * 1024 {
        return None;
    }
    let mut archive = zip::ZipArchive::new(file).ok()?;
    match ext {
        "docx" | "docm" => word::read(&mut archive).map(|doc| Preview::Word(Arc::new(doc))),
        "xlsx" | "xlsm" => spreadsheet::read(&mut archive).map(|book| Preview::Spreadsheet(Arc::new(book))),
        "pptx" | "pptm" => slides::read(&mut archive).map(|deck| Preview::Slides(Arc::new(deck))),
        _ => None,
    }.or_else(|| office_text(&mut archive, ext))
}

// 其他 Office 格式及无法排版的文档仍可提取正文。
fn office_text(archive: &mut zip::ZipArchive<std::fs::File>, ext: &str) -> Option<Preview> {
    use quick_xml::events::Event;
    let mut names: Vec<_> = archive
        .file_names()
        .filter(|s| {
            matches!(
                *s,
                "word/document.xml" | "xl/sharedStrings.xml" | "content.xml"
            ) || ((s.starts_with("ppt/slides/slide") || s.starts_with("xl/worksheets/sheet"))
                && s.ends_with(".xml"))
        })
        .map(str::to_owned)
        .collect();
    names.sort_by_key(|s| (s.len(), s.clone()));
    let mut body_chars = None;
    let mut remaining = LIMIT;
    let mut text = String::new();
    let mut strings = vec![];
    for name in names {
        let mut xml = String::new();
        archive
            .by_name(&name)
            .ok()?
            .take(remaining + 1)
            .read_to_string(&mut xml)
            .ok()?;
        remaining = remaining.checked_sub(xml.len() as u64)?;
        if matches!(ext, "docx" | "docm") && name == "word/document.xml"
            || matches!(ext, "odt" | "ott") && name == "content.xml"
        {
            body_chars = crate::documents::word::fallback_chars(&xml, name == "content.xml");
        }
        let mut reader = quick_xml::Reader::from_str(&xml);
        let mut shared = false;
        let mut item = String::new();
        loop {
            match reader.read_event().ok()? {
                Event::Eof => break,
                Event::Start(e) if e.local_name().as_ref() == b"c" => {
                    shared = e
                        .attributes()
                        .flatten()
                        .any(|a| a.key.as_ref() == b"t" && a.value.as_ref() == b"s")
                }
                Event::Text(t) => {
                    let v = t.decode().ok()?;
                    if name == "xl/sharedStrings.xml" {
                        item.push_str(&v)
                    } else if shared {
                        text.push_str(strings.get(v.parse::<usize>().ok()?).map(String::as_str)?)
                    } else {
                        text.push_str(&v)
                    }
                }
                Event::End(e) => match e.local_name().as_ref() {
                    b"si" => strings.push(std::mem::take(&mut item)),
                    b"p" | b"row" | b"tr" => text.push('\n'),
                    b"c" => {
                        shared = false;
                        text.push('\t')
                    }
                    _ => {}
                },
                _ => {}
            }
            if text.len() > 1024 * 1024 {
                return None;
            }
        }
        text.push('\n')
    }
    (!text.trim().is_empty()).then(|| Preview::Office(text.into(), body_chars))
}

pub(crate) fn special(path: &Path) -> Option<Preview> {
    if image_name(&path.to_string_lossy()) {
        return Some(Preview::Image(Picture::load(path)));
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if let Some(item) = crate::documents::media::Media::from_path(path, &ext) {
        return Some(Preview::Media(item));
    }
    if matches!(ext.as_str(), "doc" | "xls" | "ppt") {
        return Some(crate::documents::legacy::read(path, &ext).unwrap_or(Preview::Unsupported));
    }
    if matches!(
        ext.as_str(),
        "docx" | "pptx" | "xlsx" | "docm" | "pptm" | "xlsm" | "odt" | "ott" | "odp" | "ods"
    ) {
        return Some(office(path, &ext).unwrap_or(Preview::Unsupported));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires Windows AV1 and HEIF image extensions"]
    fn avif_thumbnail_uses_system_codec() {
        use base64::Engine;
        // 320×160 的纯色 AVIF 样本。
        let bytes = base64::engine::general_purpose::STANDARD.decode(
            "AAAAIGZ0eXBhdmlmAAAAAGF2aWZtaWYxbWlhZk1BMUIAAADrbWV0YQAAAAAAAAAhaGRscgAAAAAAAAAAcGljdAAAAAAAAAAAAAAAAAAAAAAOcGl0bQAAAAAAAQAAAB5pbG9jAAAAAEQAAAEAAQAAAAEAAAETAAAAOAAAAChpaW5mAAAAAAABAAAAGmluZmUCAAAAAAEAAGF2MDFDb2xvcgAAAABqaXBycAAAAEtpcGNvAAAAFGlzcGUAAAAAAAABQAAAAKAAAAAQcGl4aQAAAAADCAgIAAAADGF2MUOBAAwAAAAAE2NvbHJuY2x4AAEADQAGgAAAABdpcG1hAAAAAAAAAAEAAQQBAoMEAAAAQG1kYXQSAAoKGCHn8+0QENBoQDIoETHh4ZlAgggnlAAAAMIRaNaU8g1tYq+p28qROTlU1MOtIiqSKB300A=="
        ).expect("fixture");
        let thumb = decode(bytes.as_slice(), "sample.avif", LIMIT).expect("AVIF thumbnail");
        let [_, _, w, h] = thumb.bounds(Default::default(), 400., 300.);
        assert_eq!([w, h], [310., 155.]);
    }
    #[test]
    fn local_preview_accepts_unique_external_images_and_fits_window() -> std::io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = dunce::canonicalize(tmp.path())?;
        let project = root.join("project");
        std::fs::create_dir(&project)?;
        for app in ["com.krosna.desktop", "com.krosna.gpui.native"] {
            let folder = root.join(app).join("terminal-paste-images");
            std::fs::create_dir_all(&folder)?;
            let path = folder.join(format!("{}.png", "a".repeat(64)));
            std::fs::write(
                &path,
                include_bytes!("../../../assets/icons/64x64.png"),
            )?;
            let matches = resolve(
                &project,
                &project,
                &path.to_string_lossy(),
                &Cache::default(),
            );
            let image = local(&unique_local(&matches).expect("unique")).expect("preview");
            assert!(matches!(image, Thumbnail::Scaled(..)));
            let [x, y, w, h] = image.bounds(gpui::point(px(120.), px(60.)), 130., 70.);
            assert_eq!(w, h);
            assert!(x >= 8. && y >= 8. && x + w + 10. <= 130. && y + h + 10. <= 70.);
            assert!(unique_local(&[path.clone(), path.clone()]).is_none());
            std::fs::write(&path, b"invalid image")?;
            assert!(local(&path).is_none());
        }
        assert!(unique_local(&[PathBuf::from(r"\\host\share\file.png")]).is_none());
        assert!(supported("https://example.org/file.AVIF?query"));
        Ok(())
    }

    #[test]
    fn docx_text_and_image_preview() -> Result<(), Box<dyn std::error::Error>> {
        use std::io::Write;
        let d = tempfile::tempdir()?;
        let path = d.path().join("sample.docx");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path)?);
        writer.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )?;
        writer.write_all(
            "<w:document><w:p><w:t>第一行</w:t></w:p><w:p><w:t>hello</w:t></w:p></w:document>"
                .as_bytes(),
        )?;
        writer.finish()?;
        assert!(matches!(special(&path),Some(Preview::Office(v, _)) if v.contains("第一行\nhello")));
        let image = d.path().join("图片.png");
        std::fs::write(
            &image,
            include_bytes!("../../../assets/icons/64x64.png"),
        )?;
        assert!(matches!(special(&image), Some(Preview::Image(_))));
        assert!(image_name("https://example.org/a.JPG?v=2"));
        assert!(remote("http://127.0.0.1/a.jpg").is_none());
        Ok(())
    }
}
