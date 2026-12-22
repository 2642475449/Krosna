use super::{Event, ResultCode};
use std::{sync::mpsc, time::Duration};
use windows::{
    core::{w, HSTRING, PWSTR},
    Win32::{
        Foundation::HWND,
        Media::Audio::*,
        Security::Credentials::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

fn target(id: usize) -> HSTRING {
    HSTRING::from(format!(
        "Krosna.GPUI.Voice.{}",
        ["MiMo", "DashScope", "OpenAI", "DeepSeek"][id]
    ))
}
pub fn secret(id: usize) -> String {
    let mut p = std::ptr::null_mut();
    // CredReadW 返回的缓冲区只在 CredFree 之前有效。
    unsafe {
        if CredReadW(&target(id), CRED_TYPE_GENERIC, 0, &mut p).is_err() || p.is_null() {
            return String::new();
        }
        let v = if (*p).CredentialBlobSize > 0 {
            String::from_utf8_lossy(std::slice::from_raw_parts(
                (*p).CredentialBlob,
                (*p).CredentialBlobSize as usize,
            ))
            .into_owned()
        } else {
            String::new()
        };
        CredFree(p.cast());
        v
    }
}
pub fn save(id: usize, key: &str) -> ResultCode<()> {
    let t = target(id);
    if key.is_empty() {
        return unsafe { CredDeleteW(&t, CRED_TYPE_GENERIC, 0) }.or_else(|e| {
            if e.code().0 as u32 == 0x80070490 {
                Ok(())
            } else {
                Err("credential")
            }
        });
    }
    if !key.bytes().all(|b| b.is_ascii_graphic()) || key.len() > 2500 {
        return Err("credential");
    }
    let mut blob = key.as_bytes().to_vec();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(t.as_ptr().cast_mut()),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    unsafe { CredWriteW(&cred, 0) }.map_err(|_| "credential")
}

pub fn foreground() -> usize {
    unsafe { GetForegroundWindow().0 as usize }
}
pub fn type_text(hwnd: usize, text: &str) -> ResultCode<()> {
    if hwnd == 0 || foreground() != hwnd {
        return Err("inputFocusChanged");
    }
    // 不向系统输入框发送回车、制表符等控制键。
    let events: Vec<_> = text
        .encode_utf16()
        .flat_map(|code| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|dw_flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wScan: code,
                        dwFlags: dw_flags,
                        ..Default::default()
                    },
                },
            })
        })
        .collect();
    if unsafe { SendInput(&events, std::mem::size_of::<INPUT>() as i32) } as usize != events.len() {
        Err("systemInputFailed")
    } else {
        Ok(())
    }
}
fn hotkey(keys: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut parts = keys.split('+');
    let key = parts.next_back()?;
    let mut mods = MOD_NOREPEAT;
    for m in parts {
        mods |= match m {
            "Ctrl" => MOD_CONTROL,
            "Alt" => MOD_ALT,
            "Shift" => MOD_SHIFT,
            "Win" => MOD_WIN,
            _ => return None,
        }
    }
    let vk = match key {
        "Space" => 32,
        "Enter" => 13,
        "Tab" => 9,
        "Backspace" => 8,
        "Insert" => 45,
        "Delete" => 46,
        "Home" => 36,
        "End" => 35,
        "Up" => 38,
        "Down" => 40,
        "Left" => 37,
        "Right" => 39,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
            k.as_bytes()[0].to_ascii_uppercase() as u32
        }
        k => {
            111 + k
                .strip_prefix('F')?
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=24).contains(v))?
        }
    };
    Some((mods, vk))
}
// 注册和释放均在同一线程。只检查已注册的语音键是否松开。
pub fn listen(rx: mpsc::Receiver<String>, tx: async_channel::Sender<Event>) {
    let mut registered = None;
    let mut pressed = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(if pressed { 15 } else { 55 })) {
            Ok(key) => {
                if registered.take().is_some() {
                    unsafe {
                        let _ = UnregisterHotKey(None, 1);
                    }
                }
                pressed = false;
                if !key.is_empty() {
                    if let Some((mods, vk)) = hotkey(&key) {
                        if unsafe { RegisterHotKey(None, 1, mods, vk) }.is_ok() {
                            registered = Some(vk);
                        }
                    }
                    let _ = tx.send_blocking(Event::Registration(key, registered.is_some()));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => (),
        }
        if let Some(vk) = registered {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool()
            {
                if !pressed {
                    pressed = true;
                    let _ = tx.send_blocking(Event::Down(foreground()));
                }
            }
            if pressed && unsafe { GetAsyncKeyState(vk as i32) } >= 0 {
                pressed = false;
                let _ = tx.send_blocking(Event::Up);
            }
        }
    }
    if registered.is_some() {
        unsafe {
            let _ = UnregisterHotKey(None, 1);
        }
    }
}

pub struct Overlay(mpsc::Sender<String>);
impl Overlay {
    pub fn new(stop: std::sync::Arc<std::sync::atomic::AtomicU8>) -> Self {
        use std::sync::atomic::Ordering;
        let (tx, rx) = mpsc::channel::<String>();
        // 窗口与消息泵独立于阻塞式网络请求，避免长请求造成悬浮提示无响应。
        std::thread::spawn(move || {
            let hud = Hud::new();
            if hud.0.is_invalid() {
                return;
            }
            while stop.load(Ordering::Acquire) != 2 {
                match rx.recv_timeout(Duration::from_millis(30)) {
                    Ok(s) => hud.show(&s),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => (),
                }
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, hud.0, 0, 0, PM_REMOVE).as_bool() {
                        match msg.message {
                            WM_LBUTTONUP => {
                                let _ = stop.compare_exchange(
                                    0,
                                    1,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                );
                            }
                            WM_RBUTTONUP => stop.store(2, Ordering::Release),
                            _ => {
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                }
            }
        });
        Self(tx)
    }
    pub fn show(&self, s: &str) {
        let _ = self.0.send(s.to_owned());
    }
}
struct Hud(HWND);
impl Hud {
    pub fn new() -> Self {
        unsafe {
            let x = GetSystemMetrics(SM_CXSCREEN) / 2 - 190;
            let y = GetSystemMetrics(SM_CYSCREEN) - 142;
            let h = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_BORDER | WINDOW_STYLE(0x301),
                x,
                y,
                380,
                46,
                None,
                None,
                None,
                None,
            )
            .unwrap_or_default();
            Self(h)
        }
    }
    pub fn show(&self, s: &str) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = SetWindowTextW(self.0, &HSTRING::from(s));
                let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
            }
        }
    }
}
impl Drop for Hud {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

// 每块 100 ms，固定分配，驱动归还后才读取。释放前同步复位并解除全部缓冲区。
const BYTES: usize = 3200;
const SIZE: u32 = std::mem::size_of::<WAVEHDR>() as u32;
pub struct Mic {
    h: HWAVEIN,
    headers: Box<[WAVEHDR; 12]>,
    audio: Box<[[u8; BYTES]; 12]>,
    prepared: usize,
    index: usize,
}
impl Mic {
    pub fn start() -> ResultCode<Self> {
        let fmt = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: 16000,
            nAvgBytesPerSec: 32000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut h = HWAVEIN::default();
        unsafe {
            if waveInOpen(Some(&mut h), WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL) != 0 {
                return Err("noMicrophone");
            }
            let mut mic = Self {
                h,
                headers: Box::new([WAVEHDR::default(); 12]),
                audio: Box::new([[0; BYTES]; 12]),
                prepared: 0,
                index: 0,
            };
            for i in 0..12 {
                let header = &mut mic.headers[i];
                header.lpData = windows::core::PSTR(mic.audio[i].as_mut_ptr());
                header.dwBufferLength = BYTES as u32;
                if waveInPrepareHeader(h, header, SIZE) != 0 {
                    return Err("noMicrophone");
                }
                mic.prepared += 1;
                if waveInAddBuffer(h, header, SIZE) != 0 {
                    return Err("noMicrophone");
                }
            }
            if waveInStart(h) != 0 {
                return Err("noMicrophone");
            }
            Ok(mic)
        }
    }
    pub fn drain(
        &mut self,
        stop: bool,
        mut accept: impl FnMut(&[u8]) -> ResultCode<()>,
    ) -> ResultCode<()> {
        unsafe {
            if stop {
                waveInReset(self.h);
            }
            for _ in 0..12 {
                let i = self.index;
                let p = self.headers.as_mut_ptr().add(i);
                if std::ptr::addr_of!((*p).dwFlags).read_unaligned() & WHDR_DONE == 0 {
                    break;
                }
                let n = (*p).dwBytesRecorded as usize;
                if n > 0 {
                    accept(&self.audio[i][..n.min(BYTES)])?;
                }
                if !stop && waveInAddBuffer(self.h, p, SIZE) != 0 {
                    return Err("noMicrophone");
                }
                self.index = (i + 1) % 12;
            }
        }
        Ok(())
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        unsafe {
            waveInReset(self.h);
            for i in 0..self.prepared {
                waveInUnprepareHeader(self.h, &mut self.headers[i], SIZE);
            }
            waveInClose(self.h);
        }
    }
}
#[test]
fn voice_keys() {
    assert_eq!(hotkey("Ctrl+Shift+V").map(|k| k.1), Some(86));
    assert_eq!(hotkey("F8").map(|k| k.1), Some(119));
    assert!(hotkey("MouseBack").is_none());
}
