use super::Result;
use windows::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
};

const CF_UNICODETEXT: u32 = 13;
pub const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn has_image_without_text() -> bool {
    use windows::{core::w, Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW}};
    unsafe {
        let png = RegisterClipboardFormatW(w!("PNG"));
        IsClipboardFormatAvailable(13).is_err() &&
            ([2, 8, 17].iter().any(|&kind| IsClipboardFormatAvailable(kind).is_ok())
                || (png != 0 && IsClipboardFormatAvailable(png).is_ok()))
    }
}

struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn put(hwnd: HWND, text: &str) -> Result<()> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(hwnd)?;
        let _clipboard = Clipboard;
        let block = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)?;
        let data = GlobalLock(block).cast::<u16>();
        if data.is_null() {
            let _ = GlobalFree(block);
            return Err("Couldn't lock clipboard buffer".into());
        }
        data.copy_from_nonoverlapping(units.as_ptr(), units.len());
        let _ = GlobalUnlock(block);
        // SetClipboardData takes ownership only on success.
        if let Err(e) =
            EmptyClipboard().and_then(|_| SetClipboardData(CF_UNICODETEXT, HANDLE(block.0)))
        {
            let _ = GlobalFree(block);
            return Err(e.into());
        }
    }
    Ok(())
}

pub fn get(hwnd: HWND) -> Result<String> {
    unsafe {
        OpenClipboard(hwnd)?;
        let _clipboard = Clipboard;
        let block = HGLOBAL(GetClipboardData(CF_UNICODETEXT)?.0);
        let count = GlobalSize(block) / 2;
        if count > MAX_TEXT_BYTES + 1 {
            return Err("Clipboard text exceeds 16M characters".into());
        }
        let data = GlobalLock(block).cast::<u16>();
        if data.is_null() {
            return Err("Clipboard is unavailable".into());
        }
        let buf = std::slice::from_raw_parts(data, count);
        let text = String::from_utf16(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(count)]);
        let _ = GlobalUnlock(block);
        Ok(text?)
    }
}
