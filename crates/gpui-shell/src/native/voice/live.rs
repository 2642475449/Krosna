use super::{Config, Mode, ResultCode};
use serde_json::{json, Value};
use std::{ffi::c_void, ptr::null, sync::mpsc, time::Duration};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::Networking::WinHttp::*,
};
struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> ResultCode<Self> {
        if p.is_null() {
            Err("networkError")
        } else {
            Ok(Self(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn send(h: *mut c_void, b: &[u8], binary: bool) -> ResultCode<()> {
    let ty = if binary {
        WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE
    } else {
        WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE
    };
    if unsafe { WinHttpWebSocketSend(h, ty, Some(b)) } != 0 {
        Err("networkError")
    } else {
        Ok(())
    }
}
fn read(h: *mut c_void) -> ResultCode<Value> {
    let mut data = Vec::new();
    loop {
        let mut buf = [0u8; 8192];
        let mut n = 0;
        let mut ty = WINHTTP_WEB_SOCKET_BUFFER_TYPE::default();
        if unsafe { WinHttpWebSocketReceive(h, buf.as_mut_ptr().cast(), 8192, &mut n, &mut ty) }
            != 0
            || ty == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE
        {
            return Err("networkError");
        }
        data.extend(&buf[..n as usize]);
        if data.len() > 1_000_000 {
            return Err("testError");
        }
        if ty == WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
            break;
        }
    }
    serde_json::from_slice(&data).map_err(|_| "testError")
}
#[derive(Default)]
struct Transcript {
    committed: String,
    partial: String,
}
impl Transcript {
    fn apply(&mut self, v: &Value) -> ResultCode<bool> {
        match v["header"]["event"].as_str() {
            Some("task-failed") => return Err("testError"),
            Some("task-finished") => return Ok(true),
            Some("result-generated") => {
                let s = &v["payload"]["output"]["sentence"];
                if let Some(t) = s["text"].as_str().filter(|s| !s.is_empty()) {
                    self.partial = t.into();
                    if s["sentence_end"] == true {
                        self.committed.push_str(t);
                        self.partial.clear();
                    }
                }
            }
            _ => (),
        }
        Ok(false)
    }
    fn text(&self) -> String {
        format!("{}{}", self.committed, self.partial)
    }
}
fn check_start(reply: &Value) -> ResultCode<()> {
    let header = &reply["header"];
    if header["event"] == "task-started" {
        return Ok(());
    }
    Err(match header["error_code"].as_str() {
        Some("InvalidApiKey" | "InvalidApiKeyError" | "AuthenticationError") => "testFailed",
        Some("Throttling" | "Throttling.RateQuota") => "rate",
        _ => "testError",
    })
}

pub struct Stream {
    pub tx: mpsc::Sender<Vec<u8>>,
    pub progress: mpsc::Receiver<String>,
    pub result: mpsc::Receiver<ResultCode<String>>,
}
pub fn start(
    c: Config,
    key: String,
    proxy: crate::network_proxy::ResolvedProxy,
    stop: std::sync::Arc<std::sync::atomic::AtomicU8>,
    mode: Mode,
) -> Stream {
    let (tx, rx) = mpsc::channel();
    let (out, result) = mpsc::channel();
    let (updates, progress) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = out.send(run(c, key, proxy, rx, updates, stop, mode));
    });
    Stream {
        tx,
        progress,
        result,
    }
}
// WinHTTP 要求 IPv6 字面量带方括号，否则默认的 ::1 会让 WinHttpOpen 返回参数无效。
fn winhttp_bypass(no_proxy: &str) -> HSTRING {
    let mut bypass = String::new();
    for host in no_proxy.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !bypass.is_empty() {
            bypass.push(';');
        }
        if host.parse::<std::net::Ipv6Addr>().is_ok() {
            bypass.push('[');
            bypass.push_str(host);
            bypass.push(']');
        } else {
            bypass.push_str(host);
        }
    }
    HSTRING::from(bypass)
}

fn run(
    c: Config,
    key: String,
    proxy: crate::network_proxy::ResolvedProxy,
    rx: mpsc::Receiver<Vec<u8>>,
    updates: mpsc::Sender<String>,
    stop: std::sync::Arc<std::sync::atomic::AtomicU8>,
    mode: Mode,
) -> ResultCode<String> {
    let host = match c.region {
        0 => w!("dashscope.aliyuncs.com"),
        1 => w!("dashscope-intl.aliyuncs.com"),
        _ => return Err("realtimeRegionHint"),
    };
    let addr = HSTRING::from(
        proxy
            .https_proxy
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches("http://"),
    );
    let bypass = winhttp_bypass(&proxy.no_proxy);
    let (access, proxy, bypass_ptr) = if addr.is_empty() {
        (WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null())
    } else {
        (
            WINHTTP_ACCESS_TYPE_NAMED_PROXY,
            PCWSTR(addr.as_ptr()),
            PCWSTR(bypass.as_ptr()),
        )
    };
    let (_session, _conn, _req, ws) = unsafe {
        let session = Handle::new(WinHttpOpen(w!("Krosna"), access, proxy, bypass_ptr, 0))?;
        WinHttpSetTimeouts(session.0, 5000, 10000, 10000, 15000).map_err(|_| "networkError")?;
        let conn = Handle::new(WinHttpConnect(session.0, host, 443, 0))?;
        let req = Handle::new(WinHttpOpenRequest(
            conn.0,
            w!("GET"),
            w!("/api-ws/v1/inference"),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(Some(req.0), WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, None)
            .map_err(|_| "networkError")?;
        let headers: Vec<u16> = format!("Authorization: Bearer {key}\r\n")
            .encode_utf16()
            .collect();
        WinHttpSendRequest(req.0, Some(&headers), None, 0, 0, 0).map_err(|_| "networkError")?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|_| "networkError")?;
        let mut status = 0u32;
        let mut size = std::mem::size_of_val(&status) as u32;
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(std::ptr::addr_of_mut!(status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|_| "networkError")?;
        match status {
            101 => (),
            401 | 403 => return Err("testFailed"),
            429 => return Err("rate"),
            _ => return Err("networkError"),
        }
        let ws = Handle::new(WinHttpWebSocketCompleteUpgrade(req.0, 0))?;
        (session, conn, req, ws)
    };
    let id = format!(
        "{:032x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let mut input = json!({});
    if c.model_index == 0 && !c.context().is_empty() {
        input["context"] =
            json!([{"role":"user","content":[{"type":"input_text","text":c.context()}]}])
    }
    let start = json!({"header":{"action":"run-task","task_id":id,"streaming":"duplex"},"payload":{"task_group":"audio","task":"asr","function":"recognition","model":c.model(),"parameters":{"format":"pcm","sample_rate":16000,"max_sentence_silence":600},"input":input}});
    send(ws.0, start.to_string().as_bytes(), false)?;
    check_start(&read(ws.0)?)?;
    let finish = json!({"header":{"action":"finish-task","task_id":id,"streaming":"duplex"},"payload":{"input":{}}}).to_string();
    // 服务已确认鉴权和模型。连接测试不等待空音频的识别结果。
    if mode == Mode::Probe {
        let _ = send(ws.0, finish.as_bytes(), false);
        unsafe {
            WinHttpWebSocketShutdown(ws.0, 1000, None, 0);
        }
        return Ok(String::new());
    }
    let (tx, done) = mpsc::channel();
    // WinHTTP 允许一个发送与一个接收并发，接收线程持有套接字直到读取完成。
    let socket = std::sync::Arc::new(ws);
    let reader = socket.clone();
    std::thread::spawn(move || {
        let mut state = Transcript::default();
        let result = loop {
            match read(reader.0).and_then(|v| state.apply(&v)) {
                Ok(true) => break Ok(state.text()),
                Ok(false) => {
                    let _ = updates.send(state.text());
                }
                Err(e) => break Err(e),
            }
        };
        let _ = tx.send(result);
    });
    loop {
        if stop.load(std::sync::atomic::Ordering::Acquire) == 2 {
            unsafe {
                WinHttpWebSocketShutdown(socket.0, 1000, None, 0);
            }
            return Err("cancelled");
        }
        if let Ok(r) = done.try_recv() {
            return r;
        }
        match rx.recv_timeout(Duration::from_millis(80)) {
            Ok(pcm) if pcm.is_empty() => break,
            Ok(pcm) => send(socket.0, &pcm, true)?,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                unsafe {
                    WinHttpWebSocketShutdown(socket.0, 1000, None, 0);
                }
                return Err("cancelled");
            }
            _ => (),
        }
    }
    send(socket.0, finish.as_bytes(), false)?;
    let result = done
        .recv_timeout(Duration::from_secs(20))
        .map_err(|_| "timeout")?;
    unsafe {
        WinHttpWebSocketShutdown(socket.0, 1000, None, 0);
    }
    result
}
// 仅套接字跨线程使用。Arc 令 CloseHandle 晚于最后一次读取。
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
#[test]
fn partial_results_replace_instead_of_duplicate() {
    let mut t = Transcript::default();
    for (text, end) in [("测", false), ("测试", true), ("完成", true)] {
        assert!(t.apply(&json!({"header":{"event":"result-generated"},"payload":{"output":{"sentence":{"text":text,"sentence_end":end}}}})).is_ok());
    }
    assert_eq!(t.text(), "测试完成");
}

#[test]
fn live_probe_requires_task_acceptance() {
    assert_eq!(
        check_start(&json!({"header":{"event":"task-started"}})),
        Ok(())
    );
    for (code, expected) in [
        ("InvalidApiKey", "testFailed"),
        ("Throttling", "rate"),
        ("InvalidParameter", "testError"),
    ] {
        let reply = json!({"header":{"event":"task-failed","error_code":code}});
        assert_eq!(check_start(&reply), Err(expected));
    }
    assert_eq!(check_start(&json!({})), Err("testError"));
}

#[test]
fn winhttp_accepts_default_proxy_exclusions() {
    let bypass = winhttp_bypass(crate::network_proxy::DEFAULT_NO_PROXY);
    assert_eq!(bypass.to_string_lossy(), "localhost;127.0.0.1;[::1]");
    assert_eq!(
        winhttp_bypass(" [::1],,2001:db8::10,*.example.org,localhost:80").to_string_lossy(),
        "[::1];[2001:db8::10];*.example.org;localhost:80"
    );
    // 仅创建会话，不连接代理或外部服务。
    let session = unsafe {
        WinHttpOpen(
            w!("Krosna"),
            WINHTTP_ACCESS_TYPE_NAMED_PROXY,
            w!("127.0.0.1:8080"),
            PCWSTR(bypass.as_ptr()),
            0,
        )
    };
    let _session = Handle::new(session).expect("WinHTTP proxy session");
}

#[test]
#[ignore = "requires DashScope network access"]
fn dashscope_transport_reaches_authentication() {
    let proxy = crate::network_proxy::resolve_proxy(&Default::default()).expect("system proxy");
    let c = Config {
        provider: 1,
        ..Default::default()
    };
    let stream = start(
        c,
        "sk-invalid-transport-test".into(),
        proxy,
        Default::default(),
        Mode::Probe,
    );
    assert_eq!(
        stream.result.recv_timeout(Duration::from_secs(30)),
        Ok(Err("testFailed"))
    );
}
