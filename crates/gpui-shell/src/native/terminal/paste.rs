use super::*;
use crate::database::clipboard;
use gpui::ClipboardEntry;
use std::{collections::VecDeque, io::Cursor, path::Path};

const MAX_IMAGE: usize = 10 * 1024 * 1024;
const INVALID: &str = "clipboardImageInvalid";
const LARGE: &str = "clipboardImageTooLarge";
enum Pending {
    Text(String),
    Image(gpui::Image),
}

#[derive(Default)]
pub(super) struct Paste {
    pub session: String,
    pub cache: Option<PathBuf>,
    pub busy: bool,
    queue: VecDeque<Pending>,
}
impl Paste {
    pub(super) fn enqueue(&mut self, text: String) {
        self.queue.push_back(Pending::Text(text));
    }
}

// Windows 截图工具经常只提供 CF_DIB，GPUI 将其转换为 BMP。
fn save_image(root: &Path, session: &str, image: gpui::Image) -> Result<PathBuf, &'static str> {
    let (bytes, ext) = encode_image(image)?;
    clipboard::save(root, session, &bytes, ext)
}

pub(crate) fn encode_image(image: gpui::Image) -> Result<(Vec<u8>, &'static str), &'static str> {
    use image::ImageFormat as F;
    let bytes = image.bytes;
    let reader = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|_| INVALID)?;
    let kind = reader.format().ok_or(INVALID)?;
    let ext = match kind {
        F::Png | F::Bmp => "png",
        F::Jpeg => "jpg",
        F::WebP => "webp",
        F::Gif => "gif",
        _ => return Err("clipboardImageUnsupported"),
    };
    if kind != F::Bmp && bytes.len() > MAX_IMAGE {
        return Err(LARGE);
    }
    let (w, h) = reader.into_dimensions().map_err(|_| INVALID)?;
    if w.checked_mul(h).is_none_or(|n| n > 40_000_000) {
        return Err(LARGE);
    }
    let decoded = image::load_from_memory_with_format(&bytes, kind).map_err(|_| INVALID)?;
    let bytes = if kind == F::Bmp {
        let mut png = Cursor::new(Vec::new());
        decoded.write_to(&mut png, F::Png).map_err(|_| INVALID)?;
        png.into_inner()
    } else {
        bytes
    };
    if bytes.len() > MAX_IMAGE {
        return Err(LARGE);
    }
    Ok((bytes, ext))
}
impl Terminal {
    pub(crate) fn preparing_image(&self) -> bool {
        self.paste.busy
    }

    pub(super) fn paste_item(
        &mut self,
        item: Option<ClipboardItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.readonly {
            return;
        }
        let Some(s) = self.clipboard_text(item, window, cx) else {
            return;
        };
        let s = s
            .replace('\x1b', "")
            .replace("\r\n", "\n")
            .replace('\n', "\r");
        let text = if self
            .process
            .grid
            .lock()
            .is_ok_and(|p| p.screen().bracketed_paste())
        {
            format!("\x1b[200~{s}\x1b[201~")
        } else if s.contains('\r') {
            let label = |key: &str| self.labels[key].as_str().unwrap_or_default().to_owned();
            let _ = window;
            cx.emit(Event::Confirm {
                title: label("pasteConfirm"),
                detail: None,
                cancel: label("cancel"),
                confirm: label("paste"),
                text: s,
            });
            String::new()
        } else {
            s
        };
        self.send(text, cx);
    }

    fn clipboard_text(
        &mut self,
        item: Option<ClipboardItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let Some(item) = item else {
            cx.emit(Event::PasteError("clipboardEmpty"));
            return None;
        };
        if item
            .entries()
            .iter()
            .any(|e| matches!(e, ClipboardEntry::Image(_)))
        {
            if matches!(self.agent, Agent::PowerShell | Agent::Cmd) {
                cx.emit(Event::PasteError("clipboardImageAgentOnly"));
            } else if self.status != Status::Live || self.paste.session.is_empty() {
                cx.emit(Event::PasteError("clipboardSessionChanged"));
            } else if let Some(image) = item.into_entries().find_map(|e| match e {
                ClipboardEntry::Image(i) => Some(i),
                _ => None,
            }) {
                self.paste.queue.push_back(Pending::Image(image));
                self.drain_paste(cx);
            }
            return None;
        }
        if let Some(paths) = item.entries().iter().find_map(|e| match e {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
            _ => None,
        }) {
            self.insert_files(paths, window, cx);
            return None;
        }
        let text = item.text();
        if text.is_none() {
            cx.emit(Event::PasteError("clipboardEmpty"));
        }
        text
    }
    // 每个终端独立排队。截图落盘期间的输入（尤其是回车）不能抢先到达 PTY。
    fn drain_paste(&mut self, cx: &mut Context<Self>) {
        if self.paste.busy {
            return;
        }
        while let Some(next) = self.paste.queue.pop_front() {
            match next {
                Pending::Text(s) => self.write_now(s, cx),
                Pending::Image(image) => {
                    let session = self.paste.session.clone();
                    let cache = self.paste.cache.clone();
                    self.paste.busy = true;
                    cx.emit(Event::PasteProgress);
                    let work = cx.background_spawn(async move {
                        let root = cache.ok_or("clipboardPasteFailed")?;
                        save_image(&root, &session, image)
                    });
                    cx.spawn(async move |this, cx| {
                        let result = work.await;
                        let _ = this.update(cx, |this, cx| {
                            this.paste.busy = false;
                            cx.emit(Event::PasteProgress);
                            if this.process.status() != Status::Live {
                                this.paste.queue.clear();
                                cx.emit(Event::PasteError("clipboardSessionChanged"));
                            } else {
                                match result {
                                    Ok(path) => {
                                        let text = format!(
                                            " {} ",
                                            links::references_for(
                                                this.agent,
                                                this.shell_id.as_deref(),
                                                &[path],
                                            )
                                        );
                                        if !this.prefill_prompt(&text, cx) {
                                            this.write_now(text, cx);
                                        }
                                    }
                                    Err(error) => cx.emit(Event::PasteError(error)),
                                }
                                this.drain_paste(cx);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                    break;
                }
            }
        }
    }
}

// 用临时目录和输入接收器验证实际拖放事件，不改系统剪贴板，不把测试路径写入用户的 Shell。
pub(crate) async fn smoke(
    view: &gpui::Entity<crate::Workbench>,
    term: &gpui::Entity<Terminal>,
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) -> Result<(), Box<dyn std::error::Error>> {
    use gpui::{ExternalPaths, FileDropEvent, PlatformInput};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("test images");
    let path = tmp.path().join("中文 test.txt");
    std::fs::write(&path, b"file")?;
    let (tx, rx) = std::sync::mpsc::sync_channel(16);
    let (input, agent, paste) = term.update(cx, |t, _| {
        let input = std::mem::replace(&mut t.process.input, tx);
        let agent = std::mem::replace(&mut t.agent, Agent::Claude);
        let paste = std::mem::take(&mut t.paste);
        t.paste.session = "smoke".into();
        t.paste.cache = Some(root.clone());
        (input, agent, paste)
    });
    let panel = view.update(cx, |v, cx| {
        let old = std::mem::replace(&mut v.panel, crate::Panel::Files);
        cx.notify();
        old
    });
    let wait = std::time::Duration::from_millis(70);
    cx.background_executor().timer(wait).await;
    let pos = term.update(cx, |t, _| t.bounds.get().center());
    window.update(cx, |_, w, cx| {
        for event in [
            FileDropEvent::Entered {
                position: pos,
                paths: ExternalPaths(vec![path.clone(), tmp.path().to_owned()].into()),
            },
            FileDropEvent::Pending { position: pos },
            FileDropEvent::Submit { position: pos },
        ] {
            w.dispatch_event(PlatformInput::FileDrop(event), cx);
        }
    })?;
    let external = rx.try_recv().expect("external paths reached PTY");
    assert_eq!(
        external,
        links::references(Agent::Claude, &[path.clone(), tmp.path().to_owned()])
    );
    cx.background_executor().timer(wait).await;
    let (from, expected) = view.update(cx, |v, _| {
        let b = v.chrome.tree_scroll.0.borrow().base_handle.bounds();
        let p = b.origin + point(px(46.), px(12.));
        (p, links::references(Agent::Claude, &[v.rows[0].0.clone()]))
    });
    window.update(cx, |_, w, cx| {
        crate::smoke::drag(
            w,
            cx,
            from.x.into(),
            from.y.into(),
            (pos.x - from.x).into(),
            (pos.y - from.y).into(),
        );
    })?;
    let tree = rx.try_recv().expect("tree drag reached PTY");
    assert_eq!(tree, expected);
    window.update(cx, |_, w, cx| {
        for event in [
            FileDropEvent::Entered {
                position: pos,
                paths: ExternalPaths(vec![path.clone()].into()),
            },
            FileDropEvent::Submit { position: pos },
        ] {
            w.dispatch_event(PlatformInput::FileDrop(event), cx);
        }
    })?;
    assert_eq!(
        rx.try_recv().expect("mouse mode drop"),
        links::references(Agent::Claude, &[path])
    );
    assert!(rx.try_recv().is_err());
    window.update(cx, |_, w, cx| {
        term.update(cx, |t, cx| {
            let mut item = ClipboardItem::new_string("ignore accompanying text".into());
            item.entries
                .push(ClipboardEntry::Image(gpui::Image::from_bytes(
                    gpui::ImageFormat::Png,
                    include_bytes!("../../../assets/icons/64x64.png").to_vec(),
                )));
            t.paste_item(Some(item), w, cx);
            t.send("after image".into(), cx);
        });
    })?;
    for _ in 0..60 {
        cx.background_executor().timer(wait).await;
        if term.update(cx, |t, _| !t.paste.busy) {
            break;
        }
    }
    let image = rx.try_recv().expect("clipboard image");
    assert!(image.contains(" @\"") && image.contains(".png\" ") && !image.contains('\r'));
    assert_eq!(rx.try_recv()?, "after image");
    term.update(cx, |t, _| {
        t.process.input = input;
        t.agent = agent;
        t.paste = paste;
    });
    view.update(cx, |v, cx| {
        v.panel = panel;
        cx.notify();
    });
    println!("TERMINAL_PASTE_OK external tree image ordered-input");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_bitmap_converts_to_png_and_reuses_content() -> Result<(), Box<dyn std::error::Error>>
    {
        let root = tempfile::tempdir()?;
        let mut data = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(6, 5).write_to(&mut data, image::ImageFormat::Bmp)?;
        let img = gpui::Image::from_bytes(gpui::ImageFormat::Bmp, data.into_inner());
        let file = save_image(root.path(), "a", img.clone())?;
        assert_eq!(image::image_dimensions(&file)?, (6, 5));
        assert_eq!(file.extension().and_then(|x| x.to_str()), Some("png"));
        assert_eq!(save_image(root.path(), "b", img)?, file);
        Ok(())
    }
    #[test]
    fn rejects_invalid_clipboard_bytes() {
        let img = gpui::Image::from_bytes(gpui::ImageFormat::Png, b"bad".to_vec());
        assert_eq!(save_image(Path::new("."), "a", img), Err(INVALID));
    }
}
