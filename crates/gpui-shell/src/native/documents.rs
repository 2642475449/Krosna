pub(crate) mod picture;
pub(crate) mod media;
pub(crate) mod legacy;
pub(crate) mod word;
mod ooxml;
pub(crate) mod spreadsheet;
pub(crate) mod slides;
#[cfg(test)]
mod office_tests;
use super::{
    model::{self, Preview, Tab},
    Workbench,
};
use gpui::{div, img, prelude::*, px, Context, Div, RenderImage};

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
mod markdown;
use markdown::markdown;
pub(crate) use markdown::ViewState;
pub(crate) use markdown::selection::Selection;
pub use markdown::Block;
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

pub(crate) fn is_csv(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
}

// CSV 主标签保留文本编辑器，侧栏预览读取已保存的文件。
pub(crate) fn load_side(root: &Path, path: &Path, source: bool) -> io::Result<Preview> {
    if is_csv(path) {
        if let Some(book) = spreadsheet::load_csv(&model::inside(root, path)?) {
            return Ok(Preview::Spreadsheet(Arc::new(book)));
        }
    }
    load(root, path, 0, source)
}

pub fn load(root: &Path, path: &Path, index: u32, source: bool) -> io::Result<Preview> {
    let path = &model::inside(root, path)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some(preview) = crate::terminal_links::special(path) {
        return Ok(preview);
    }
    if ext == "pdf" {
        if std::fs::metadata(path)?.len() > 128 * 1024 * 1024 {
            return Ok(Preview::Unsupported);
        }
        return Ok(match pdf(path, index) {
            Ok(page) => Preview::Pdf(Arc::new(page)),
            Err(e) => Preview::Error(e.to_string()),
        });
    }
    let preview = model::read_text(path, true)?;
    if !source && matches!(ext.as_str(), "md" | "markdown") {
        if let Preview::Text(text) = &preview {
            let blocks = markdown(text, root, path.parent().unwrap_or(root));
            if !blocks.is_empty() && blocks.len() <= 2000 {
                return Ok(Preview::Markdown(text.clone(), Arc::new(blocks),
                    crate::status_bar::Stats::preview(text, std::fs::metadata(path)?.permissions().readonly())));
            }
        }
    }
    Ok(preview)
}
fn page_controls(
    t: crate::style::Theme,
    hints: &[String],
    current: usize,
    total: usize,
    change: impl Fn(usize, &mut gpui::Window, &mut gpui::App) + Clone + 'static,
) -> Div {
    use crate::{shell::symbol, ui};
    let jump = |icon: &'static str, label: &str, target: usize| {
        let change = change.clone();
        ui::icon_button(t, icon, ui::ControlSize::IconSm,
            div().text_color(if current == target {t.tertiary} else {t.text}).child(symbol(icon, 14.)))
            .tooltip(ui::tooltip(label.to_owned(), t))
            .when(current == target, |d| d.cursor_default())
            .when(current != target, |d| d.on_click(move |_, w, cx| change(target, w, cx)))
    };
    ui::row().text_size(px(ui::tokens::TEXT_LABEL))
        .child(jump("left", &hints[0], current.saturating_sub(1)))
        .child(div().px_1().child(format!("{} / {}", current + 1, total)))
        .child(jump("right", &hints[1], (current + 1).min(total - 1)))
}

impl Workbench {
    fn pdf_page(&mut self, id: usize, index: u32, cx: &mut Context<Self>) {
        let Some(tab) = self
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
            .find(|t| t.id == id)
        else {
            return;
        };
        let Some(path) = tab.path.clone() else { return };
        let epoch = self.epoch;
        let root = self.project.root.clone();
        tab.preview = Preview::Loading;
        let requested_path = path.clone();
        let task = cx.background_spawn(async move { load(&root, &path, index, false) });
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
                        .chain(this.chrome.links.side.iter_mut())
                        .chain(this.chrome.docks.aux_tabs.iter_mut().filter_map(|t| match &mut t.content {
                            crate::docks::AuxContent::File(tab) => Some(tab.as_mut()),
                            _ => None,
                        }))
                        .find(|t| {
                            t.id == id
                                && t.path.as_ref() == Some(&requested_path)
                                && matches!(t.preview, Preview::Loading)
                        })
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
    pub(super) fn document_view(&self, tab: &Tab, area: crate::layout::Rect, cx: &Context<Self>) -> Div {
        let width = area.w;
        let t = self.theme;
        let id = tab.id;
        if let Preview::Media(item) = &tab.preview {
            return item.view(id, area, self);
        }
        if let Preview::Spreadsheet(book) = &tab.preview {
            return book.view(id, t);
        }
        if let Preview::Slides(deck) = &tab.preview {
            return deck.view(id, area, self);
        }
        if let Preview::Markdown(text, blocks, _) = &tab.preview {
            // The auxiliary dock has its own tab actions. Keep its document controls local.
            let toolbar = crate::ui::row()
                .h(px(40.))
                .px_3()
                .justify_end()
                .border_b_1()
                .border_color(t.card_border)
                .child(self.markdown_actions(tab, false, None, cx));
            return crate::ui::col()
                .size_full()
                .child(toolbar)
                .child(div().flex_1().min_h_0().child(self.markdown_body(tab, text, blocks, width, false, cx)));
        }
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
            Preview::Pdf(page) => {
                let index = page.index;
                let total = page.total;
                top = top
                    .child(
                        crate::ui::icon_button(
                            t,
                            "previous",
                            crate::ui::ControlSize::IconSm,
                            div()
                                .text_color(if index > 0 { t.text } else { t.tertiary })
                                .child(crate::shell::symbol("left", 14.)),
                        )
                        .when(index == 0, |d| d.cursor_default())
                        .when(index > 0, |d| {
                            d.on_click(
                                cx.listener(move |this, _, _, cx| this.pdf_page(id, index - 1, cx)),
                            )
                        }),
                    )
                    .child(format!("{} / {total}", index + 1))
                    .child(
                        crate::ui::icon_button(
                            t,
                            "next",
                            crate::ui::ControlSize::IconSm,
                            div()
                                .text_color(if index + 1 < total {
                                    t.text
                                } else {
                                    t.tertiary
                                })
                                .child(crate::shell::symbol("right", 14.)),
                        )
                        .when(index + 1 >= total, |d| d.cursor_default())
                        .when(index + 1 < total, |d| {
                            d.on_click(
                                cx.listener(move |this, _, _, cx| this.pdf_page(id, index + 1, cx)),
                            )
                        }),
                    );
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
fn markdown_default_view_respects_source_preference() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dunce::canonicalize(dir.path())?;
    let path = root.join("example.md");
    std::fs::write(&path, "# Heading")?;
    assert!(matches!(load(&root, &path, 0, false)?, Preview::Markdown(..)));
    assert!(matches!(load(&root, &path, 0, true)?, Preview::Text(_)));
    Ok(())
}

#[test]
fn markdown_parses_headings_lists_and_fences() {
    let doc = markdown(
        "# 标题\n\n- one\n- two\n\n~~~rs\nlet x = 2;\n~~~",
        Path::new("."),
        Path::new("."),
    );
    assert_eq!(doc[0].level, 1);
    assert_eq!(doc[1].plain(), "• one");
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
