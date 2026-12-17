use super::{
    model::{self, Preview, Tab},
    style::CODE,
    Workbench,
};
use gpui::{div, img, prelude::*, px, Context, Div, RenderImage, SharedString};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{io, path::Path, sync::Arc};
use windows::{
    core::HSTRING,
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::{
        StorageFile,
        Streams::{DataReader, InMemoryRandomAccessStream},
    },
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

pub struct Page {
    index: u32,
    total: u32,
    image: Arc<RenderImage>,
    ratio: f32,
}
pub struct Block {
    level: u8,
    code: bool,
    quote: bool,
    text: SharedString,
}
fn markdown(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut value = String::new();
    let mut depth = 0usize;
    let mut quote = 0usize;
    let mut level = 0;
    let mut code = false;
    for event in Parser::new_ext(text, Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Heading { level: l, .. }) => level = l as u8,
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::Start(Tag::List(_)) => depth += 1,
            Event::End(TagEnd::List(_)) => depth = depth.saturating_sub(1),
            Event::Start(Tag::Item) => {
                value.push_str(&"  ".repeat(depth.min(10).saturating_sub(1)));
                value.push_str("• ");
            }
            Event::Text(t) | Event::Code(t) => value.push_str(&t),
            Event::TaskListMarker(done) => value.push_str(if done { "☑ " } else { "☐ " }),
            Event::SoftBreak => value.push(' '),
            Event::HardBreak => value.push('\n'),
            Event::End(TagEnd::TableCell) => value.push_str("    "),
            Event::End(
                TagEnd::Paragraph
                | TagEnd::Item
                | TagEnd::CodeBlock
                | TagEnd::Heading(_)
                | TagEnd::TableRow
                | TagEnd::TableHead,
            ) => {
                if !value.is_empty() {
                    blocks.push(Block {
                        level,
                        code,
                        quote: quote > 0,
                        text: std::mem::take(&mut value).into(),
                    });
                }
                level = 0;
                code = false;
            }
            _ => {}
        }
    }
    blocks
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // 与当前工作线程成功的 RoInitialize 成对释放。
        unsafe { RoUninitialize() }
    }
}
fn pdf(path: &Path, index: u32) -> Result<Page, Box<dyn std::error::Error>> {
    // 仅在后台线程加载单页，不执行文档脚本或打开外部链接。
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
    }
    let _apartment = Apartment;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.get()?;
    let document = PdfDocument::LoadFromFileAsync(&file)?.get()?;
    let total = document.PageCount()?;
    let page = document.GetPage(index)?;
    let size = page.Size()?;
    let ratio = size.Height / size.Width;
    if !(0.05..=20.).contains(&ratio) {
        return Err("unsupported".into());
    }
    let options = PdfPageRenderOptions::new()?;
    let width = 1440f32.min(2100. / ratio);
    options.SetDestinationWidth(width as u32)?;
    options.SetDestinationHeight((width * ratio) as u32)?;
    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .get()?;
    page.Close()?;
    let len = stream.Size()?;
    if len > 16 * 1024 * 1024 {
        return Err("unsupported".into());
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let mut bytes = vec![0; reader.LoadAsync(len as u32)?.get()? as usize];
    reader.ReadBytes(&mut bytes)?;
    let mut rgba =
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.into_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Page {
        index,
        total,
        image: Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])),
        ratio,
    })
}

pub fn load(path: &Path, index: u32) -> io::Result<Preview> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "pdf" {
        if std::fs::metadata(path)?.len() > 128 * 1024 * 1024 {
            return Ok(Preview::Unsupported);
        }
        return Ok(match pdf(path, index) {
            Ok(page) => Preview::Pdf(Arc::new(page)),
            Err(e) => Preview::Error(e.to_string()),
        });
    }
    let preview = model::read(path)?;
    if matches!(ext.as_str(), "md" | "markdown") {
        if let Preview::Text(text) = &preview {
            let blocks = markdown(text);
            if !blocks.is_empty() && blocks.len() <= 2000 {
                return Ok(Preview::Markdown(text.clone(), Arc::new(blocks)));
            }
        }
    }
    Ok(preview)
}
impl Workbench {
    fn pdf_page(&mut self, id: usize, index: u32, cx: &mut Context<Self>) {
        let Some(tab) = self
            .project
            .model
            .panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.id == id)
        else {
            return;
        };
        let Some(path) = tab.path.clone() else { return };
        let epoch = self.epoch;
        let root = self.project.root.clone();
        tab.preview = Preview::Loading;
        let task = cx.background_spawn(async move { load(&model::inside(&root, &path)?, index) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch == epoch {
                    if let Some(tab) = this
                        .project
                        .model
                        .panes
                        .iter_mut()
                        .flat_map(|p| &mut p.tabs)
                        .find(|t| t.id == id && matches!(t.preview, Preview::Loading))
                    {
                        tab.preview = result.unwrap_or_else(|e| Preview::Error(e.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn document_view(&self, tab: &Tab, width: f32, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let id = tab.id;
        let mut top = div()
            .flex()
            .items_center()
            .flex_none()
            .gap_2()
            .h(px(34.))
            .px_2()
            .bg(t.app);
        let mut scroll = div()
            .id(("doc", id))
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .p_3();
        let button = |key: &'static str, label: String| {
            div()
                .id(key)
                .flex_none()
                .rounded_md()
                .px_2()
                .py_1()
                .cursor_pointer()
                .hover(move |s| s.bg(t.hover))
                .child(label)
        };
        if let Some(path) = tab.path.clone() {
            top = top.child(
                button("folder", self.t("folder")).on_click(move |_, _, cx| cx.reveal_path(&path)),
            );
        }
        match &tab.preview {
            Preview::Markdown(text, blocks) => {
                let raw = self.tools.raw.contains(&id);
                top = top.child(
                    button("toggle", if raw { self.t("preview") } else { "</>".into() }).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if !this.tools.raw.remove(&id) {
                                this.tools.raw.insert(id);
                            }
                            cx.notify();
                        }),
                    ),
                );
                if raw {
                    scroll = scroll.child(div().font_family(CODE).child(text.clone()));
                } else {
                    for b in blocks.iter() {
                        scroll = scroll.child(
                            div()
                                .mb_2()
                                .line_height(px(if b.level > 0 { 32. } else { 22. }))
                                .when(b.level > 0, |d| {
                                    d.text_size(px(match b.level {
                                        1 => 24.,
                                        2 => 20.,
                                        _ => 16.,
                                    }))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                })
                                .when(b.code, |d| {
                                    d.p_3()
                                        .rounded_md()
                                        .font_family(CODE)
                                        .bg(t.app)
                                        .text_color(t.text)
                                })
                                .when(b.quote, |d| {
                                    d.pl_3()
                                        .border_l_2()
                                        .border_color(t.accent)
                                        .text_color(t.muted)
                                })
                                .child(b.text.clone()),
                        );
                    }
                }
            }
            Preview::Pdf(page) => {
                let index = page.index;
                let total = page.total;
                top = top
                    .child(button("previous", "‹".into()).when(index > 0, |d| {
                        d.on_click(
                            cx.listener(move |this, _, _, cx| this.pdf_page(id, index - 1, cx)),
                        )
                    }))
                    .child(format!("{} / {total}", index + 1))
                    .child(button("next", "›".into()).when(index + 1 < total, |d| {
                        d.on_click(
                            cx.listener(move |this, _, _, cx| this.pdf_page(id, index + 1, cx)),
                        )
                    }));
                let width = (width - 30.).clamp(140., 1440.);
                scroll = scroll.child(
                    img(page.image.clone())
                        .w(px(width))
                        .h(px(width * page.ratio)),
                );
            }
            _ => {}
        }
        div().flex().flex_col().size_full().child(top).child(scroll)
    }
}

#[test]
fn markdown_parses_headings_lists_and_fences() {
    let doc = markdown("# 标题\n\n- one\n- two\n\n~~~rs\nlet x = 2;\n~~~");
    assert_eq!(doc[0].level, 1);
    assert_eq!(doc[1].text.as_ref(), "• one");
    assert!(doc[3].code);
}

#[test]
fn render_two_pdf_pages() -> Result<(), Box<dyn std::error::Error>> {
    use std::fmt::Write;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("文档.pdf");
    let mut doc = String::from("%PDF-1.4\n");
    let mut offsets = String::new();
    let page =
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << >> /Contents 5 0 R >>";
    let stream = "0 0 1 rg 40 40 80 80 re f\n";
    for (i, obj) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        page,
        page,
        &format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ]
    .iter()
    .enumerate()
    {
        writeln!(offsets, "{:010} 00000 n ", doc.len())?;
        writeln!(doc, "{} 0 obj\n{obj}\nendobj", i + 1)?;
    }
    let start = doc.len();
    writeln!(doc,"xref\n0 6\n0000000000 65535 f \n{offsets}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF")?;
    std::fs::write(&path, doc)?;
    for i in 0..2 {
        let rendered = pdf(&path, i)?;
        assert_eq!((rendered.index, rendered.total), (i, 2));
        assert!((rendered.ratio - 2. / 3.).abs() < 0.01);
    }
    assert!(pdf(&path, 2).is_err());
    Ok(())
}
