//! Office 97–2003 共用 OLE 容器。只读命名数据流，不激活嵌入对象或宏。
use super::{slides, spreadsheet, word, Preview};
use std::{path::Path, sync::Arc};
use windows::{
    core::{HSTRING, PCWSTR},
    Win32::System::Com::{
        StructuredStorage::{IStorage, StgOpenStorage},
        STGM_READ, STGM_SHARE_DENY_WRITE, STGM_SHARE_EXCLUSIVE,
    },
};

pub(super) struct Storage(IStorage);

impl Storage {
    pub(super) fn stream(&self, name: PCWSTR, mb: usize) -> Option<Vec<u8>> {
        // 调用者只传入 w! 生成的静态流名称，IStream 在当前线程内释放。
        let stream = unsafe {
            self.0
                .OpenStream(name, None, STGM_READ | STGM_SHARE_EXCLUSIVE, 0)
        }
        .ok()?;
        let mut bytes = Vec::new();
        let mut buf = [0u8; 16384];
        loop {
            let mut n = 0;
            // 缓冲区覆盖传入的整个长度，仅读取成功返回的部分。
            unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut n)) }
                .ok()
                .ok()?;
            if bytes.len() + n as usize > mb * 1024 * 1024 {
                return None;
            }
            bytes.extend_from_slice(buf.get(..n as usize)?);
            if n == 0 {
                return Some(bytes);
            }
        }
    }
}

pub(crate) fn read(path: &Path, ext: &str) -> Option<Preview> {
    if path.metadata().ok()?.len() > 128 * 1024 * 1024 {
        return None;
    }
    let path = HSTRING::from(path);
    // 使用系统复合文档接口，不需要安装 Office。
    let file = Storage(
        unsafe { StgOpenStorage(&path, None, STGM_READ | STGM_SHARE_DENY_WRITE, None, 0) }.ok()?,
    );
    Some(match ext {
        "doc" => Preview::Word(Arc::new(word::doc::read(&file)?)),
        "xls" => Preview::Spreadsheet(Arc::new(spreadsheet::xls::read(&file)?)),
        "ppt" => Preview::Slides(Arc::new(slides::ppt::read(&file)?)),
        _ => return None,
    })
}

pub(super) fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(i..)?.get(..2)?.try_into().ok()?))
}
pub(super) fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(i..)?.get(..4)?.try_into().ok()?))
}
pub(super) fn utf16(d: &[u8]) -> String {
    char::decode_utf16(d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
pub(super) fn rgb_bytes(d: &[u8]) -> Option<gpui::Rgba> {
    Some(gpui::rgb(u32::from_be_bytes([
        0,
        *d.first()?,
        *d.get(1)?,
        *d.get(2)?,
    ])))
}
