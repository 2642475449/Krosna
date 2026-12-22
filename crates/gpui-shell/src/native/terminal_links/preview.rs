use super::*;
use crate::documents::picture::{image_name, Picture};
use std::io::Read;
const LIMIT: u64 = 8 * 1024 * 1024;

pub(super) fn local(path: &Path) -> Option<Arc<gpui::Image>> {
    let svg = path.extension().is_some_and(|s| s.eq_ignore_ascii_case("svg"));
    Picture::decode(std::fs::File::open(path).ok()?, svg, 16 * 1024 * 1024).ok()?.image
}
// 悬停只访问公网图片，固定已检查的解析结果，避免跳转到内网服务。
pub(super) fn remote(raw: &str) -> Option<Arc<gpui::Image>> {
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
    Picture::decode(response, url.path().to_lowercase().ends_with(".svg"), LIMIT).ok()?.image
}

// 在侧栏提取 OOXML 正文，限制累计解压量；复杂格式仍可交给系统程序。
fn office(path: &Path) -> Option<gpui::SharedString> {
    use quick_xml::events::Event;
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > 128 * 1024 * 1024 {
        return None;
    }
    let mut archive = zip::ZipArchive::new(file).ok()?;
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
    (!text.trim().is_empty()).then(|| text.into())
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
    if matches!(
        ext.as_str(),
        "docx" | "pptx" | "xlsx" | "docm" | "pptm" | "xlsm" | "odt" | "odp" | "ods"
    ) {
        return Some(office(path).map_or(Preview::Unsupported, Preview::Office));
    }
    None
}

impl Workbench {
    pub(crate) fn link_side(&self, tab: &Tab, r: crate::layout::Rect, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let path = tab.path.clone().unwrap_or_default();
        let bar = ui::row()
            .flex_none()
            .h(px(36.))
            .px_2()
            .gap_2()
            .border_b_1()
            .border_color(t.card_border)
            .child(
                div().flex_1().truncate().child(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
            )
            .child(
                ui::icon_button(
                    t,
                    "open-side",
                    ui::ControlSize::IconSm,
                    crate::shell::symbol("folder", 14.),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.file(path.clone(), cx))),
            )
            .child(
                ui::icon_button(
                    t,
                    "close-side",
                    ui::ControlSize::IconSm,
                    crate::shell::symbol("close", 14.),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.chrome.links.side = None;
                    this.chrome.docks.open[0] = this.chrome.docks.session[0].is_some();
                    cx.notify();
                })),
            );
        let body = div()
            .id("side-link-preview")
            .flex_1()
            .min_h_0()
            .overflow_scroll();
        let body = match &tab.preview {
            Preview::Image(image) => body.overflow_hidden()
                .child(self.picture_view(tab, image, r, true, cx)),
            Preview::Pdf(_) | Preview::Markdown(..) => body
                .overflow_hidden()
                .child(self.document_view(tab, r.w, cx)),
            Preview::Text(text) | Preview::Office(text) => body
                .p_3()
                .font_family(crate::style::CODE)
                .child(text.clone()),
            Preview::Loading => body.child(self.t("loading")),
            Preview::Error(msg) => body.child(msg.clone()),
            _ => body.child(self.t("unsupported")),
        };
        ui::rect(r)
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(t.panel)
            .text_color(t.text)
            .border_1()
            .border_color(t.card_border)
            .child(bar)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(matches!(special(&path),Some(Preview::Office(v)) if v.contains("第一行\nhello")));
        let image = d.path().join("图片.png");
        std::fs::write(
            &image,
            include_bytes!("../../../../../src-tauri/icons/64x64.png"),
        )?;
        assert!(matches!(special(&image), Some(Preview::Image(_))));
        assert!(image_name("https://example.org/a.JPG?v=2"));
        assert!(remote("http://127.0.0.1/a.jpg").is_none());
        Ok(())
    }
}
