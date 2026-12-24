//! GPUI 原生工作台本地 Hook 接收服务，复用 `src-tauri/src/hook_ingest_core.rs` 状态机。
use crate::hook_ingest_core::{
    AgentStatusUpdate, HookIngestConfig, HookIngressPayload, HookStatusRuntime,
};
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_BODY_BYTES: usize = 512 * 1024;
const MAX_HEADER_LINES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CliActivity {
    Starting,
    Running,
    Permission,
    WaitingInput,
    Completed {
        unread: bool,
        seen_until_ms: Option<i64>,
    },
    Error,
}

#[derive(Clone, Debug)]
pub(crate) struct SessionRuntimeStatus {
    pub activity: CliActivity,
    pub revision: u64,
    pub last_event_type: Option<String>,
    pub updated_at: i64,
    #[allow(dead_code)]
    pub duration_ms: Option<i64>,
}

pub(crate) fn status_from_update(
    update: &AgentStatusUpdate,
    is_foreground: bool,
    now: i64,
) -> Option<SessionRuntimeStatus> {
    let activity = match update.state.as_str() {
        "running" => CliActivity::Running,
        "waiting" => match update.event_type.as_deref() {
            Some("permission_request") => CliActivity::Permission,
            Some("waiting_input") => CliActivity::WaitingInput,
            _ => return None,
        },
        "completed" => {
            if is_foreground {
                CliActivity::Completed {
                    unread: false,
                    seen_until_ms: Some(update.created_at.min(now).saturating_add(2_000)),
                }
            } else {
                CliActivity::Completed {
                    unread: true,
                    seen_until_ms: None,
                }
            }
        }
        "error" => CliActivity::Error,
        _ => return None,
    };
    Some(SessionRuntimeStatus {
        activity,
        revision: update.revision,
        last_event_type: update.event_type.clone(),
        updated_at: update.created_at,
        duration_ms: update.duration_ms,
    })
}

#[derive(Debug, Clone)]
pub(crate) struct HookEvent {
    pub update: AgentStatusUpdate,
    #[allow(dead_code)]
    pub emit_status: bool,
    #[allow(dead_code)]
    pub emit_attention: bool,
}

#[derive(Clone)]
pub(crate) struct HookIngestServer {
    pub config: Arc<HookIngestConfig>,
    pub runtime: Arc<HookStatusRuntime>,
}

fn generate_token() -> String {
    let mut hasher = Sha256::new();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(crate::model::new_uuid().as_bytes());
    hasher.update(crate::model::new_uuid().as_bytes());
    let first = hasher.finalize();

    let mut second = Sha256::new();
    second.update(first);
    second.update(crate::model::new_uuid().as_bytes());
    let second = second.finalize();

    let mut out = String::with_capacity(64);
    for byte in first.iter().chain(second.iter()).take(32) {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

impl HookIngestServer {
    pub(crate) fn start() -> Result<(Self, async_channel::Receiver<HookEvent>), String> {
        Self::start_with_quiet_ms(None)
    }

    fn start_with_quiet_ms(
        quiet_override_ms: Option<u64>,
    ) -> Result<(Self, async_channel::Receiver<HookEvent>), String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("无法分配本地 Hook 接收端口: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("无法读取本地 Hook 接收端口: {e}"))?
            .port();
        let config = Arc::new(HookIngestConfig {
            port,
            token: generate_token(),
        });
        let runtime = Arc::new(HookStatusRuntime::default());
        let (tx, rx) = async_channel::bounded::<HookEvent>(256);

        let thread_config = config.clone();
        let thread_runtime = runtime.clone();
        let _ = thread::Builder::new()
            .name("native-hook-ingest".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    handle_connection(
                        stream,
                        &thread_config,
                        &thread_runtime,
                        &tx,
                        quiet_override_ms,
                    );
                }
            });

        Ok((Self { config, runtime }, rx))
    }
}

fn write_response(stream: &mut TcpStream, status: u16, reason: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Write);
}

fn drain_unread<R: Read>(reader: &mut R, len: Option<usize>) {
    if let Some(n) = len.filter(|&n| n > 0 && n <= 64 * 1024) {
        let mut discard = vec![0u8; n];
        let _ = reader.read_exact(&mut discard);
    }
}

fn read_chunked_body<R: BufRead>(reader: &mut R) -> Result<Vec<u8>, ()> {
    let mut out = Vec::new();
    loop {
        let mut size_line = String::new();
        if reader.read_line(&mut size_line).map_err(|_| ())? == 0 {
            return Err(());
        }
        let hex = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(hex, 16).map_err(|_| ())?;
        if size == 0 {
            let mut trailer = String::new();
            let _ = reader.read_line(&mut trailer);
            break;
        }
        if out.len().saturating_add(size) > MAX_BODY_BYTES {
            return Err(());
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..]).map_err(|_| ())?;
        let mut crlf = [0u8; 2];
        reader.read_exact(&mut crlf).map_err(|_| ())?;
    }
    Ok(out)
}

fn route_diagnostic(method: &str, path: &str) -> String {
    // 不记录查询参数、未知路径中的标识符或请求头。
    let method = match method {
        "GET" | "POST" | "PUT" | "DELETE" | "HEAD" | "OPTIONS" | "PATCH" => method,
        _ => "other",
    };
    let path = match path.split(['?', '#']).next().unwrap_or_default() {
        p @ ("/api/v1/runtime" | "/internal/session-events" | "/internal/claude-rate-limits" | "/") => p,
        _ => "<unknown>",
    };
    format!("hook ingest rejected: status=404 method={method} path={path}")
}

fn handle_connection(
    stream: TcpStream,
    config: &HookIngestConfig,
    runtime: &HookStatusRuntime,
    tx: &async_channel::Sender<HookEvent>,
    quiet_override_ms: Option<u64>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);

    let mut request_line = String::new();
    if reader
        .read_line(&mut request_line)
        .ok()
        .filter(|&n| n > 0)
        .is_none()
    {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut token = None::<String>;
    let mut content_length = None::<usize>;
    let mut chunked = false;
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if trimmed.is_empty() {
                    break;
                }
                if let Some((name, value)) = trimmed.split_once(':') {
                    let name = name.trim();
                    let value = value.trim();
                    if name.eq_ignore_ascii_case("x-krosna-token") {
                        token = Some(value.to_owned());
                    } else if name.eq_ignore_ascii_case("content-length") {
                        content_length = value.parse::<usize>().ok();
                    } else if name.eq_ignore_ascii_case("transfer-encoding")
                        && value.to_ascii_lowercase().contains("chunked")
                    {
                        chunked = true;
                    }
                }
            }
            Err(_) => {
                write_response(&mut writer, 400, "Bad Request", "bad_request");
                return;
            }
        }
    }

    if method != "POST" || path != "/internal/session-events" {
        drain_unread(&mut reader, content_length);
        crate::log_limit::warn(&route_diagnostic(method, path));
        write_response(&mut writer, 404, "Not Found", "not_found");
        return;
    }
    if token.as_deref() != Some(config.token.as_str()) {
        drain_unread(&mut reader, content_length);
        crate::log_limit::warn("hook ingest rejected: status=401");
        write_response(&mut writer, 401, "Unauthorized", "unauthorized");
        return;
    }

    let body_bytes = if chunked {
        match read_chunked_body(&mut reader) {
            Ok(bytes) => bytes,
            Err(()) => {
                crate::log_limit::warn("hook ingest rejected: status=400 reason=bad_chunked");
                write_response(&mut writer, 400, "Bad Request", "bad_request");
                return;
            }
        }
    } else {
        let len = content_length.unwrap_or(0);
        if len > MAX_BODY_BYTES {
            crate::log_limit::warn("hook ingest rejected: status=413");
            write_response(&mut writer, 413, "Payload Too Large", "payload_too_large");
            return;
        }
        let mut buf = vec![0u8; len];
        if reader.read_exact(&mut buf).is_err() {
            crate::log_limit::warn("hook ingest rejected: status=400 reason=short_body");
            write_response(&mut writer, 400, "Bad Request", "bad_request");
            return;
        }
        buf
    };

    let Ok(payload) = serde_json::from_slice::<HookIngressPayload>(&body_bytes) else {
        crate::log_limit::warn("hook ingest rejected: status=400 reason=bad_json");
        write_response(&mut writer, 400, "Bad Request", "bad_json");
        return;
    };

    let tx = tx.clone();
    let emit = move |update: AgentStatusUpdate, emit_status: bool, emit_attention: bool| {
        let _ = tx.try_send(HookEvent {
            update,
            emit_status,
            emit_attention,
        });
    };
    if let Some(quiet_ms) = quiet_override_ms {
        runtime.ingest_with_quiet_ms(payload, quiet_ms, emit);
    } else {
        runtime.ingest(payload, emit);
    }
    write_response(&mut writer, 200, "OK", "ok");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post_raw(port: u16, path: &str, token: Option<&str>, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        let auth = token
            .map(|t| format!("x-krosna-token: {t}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).expect("write");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read");
        let status = resp
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
        (status, body)
    }

    #[test]
    fn route_diagnostics_exclude_private_request_data() {
        assert_eq!(
            route_diagnostic("POST", "/api/v1/runtime?token=private"),
            "hook ingest rejected: status=404 method=POST path=/api/v1/runtime"
        );
        assert!(!route_diagnostic("private", "/other/private").contains("private"));
    }

    #[test]
    fn rejects_unauthorized_and_invalid_requests() {
        let (server, _rx) = HookIngestServer::start_with_quiet_ms(Some(0)).expect("start");
        assert_eq!(
            post_raw(server.config.port, "/internal/session-events", None, "{}").0,
            401
        );
        assert_eq!(
            post_raw(
                server.config.port,
                "/internal/session-events",
                Some("wrong"),
                "{}"
            )
            .0,
            401
        );
        assert_eq!(
            post_raw(
                server.config.port,
                "/unknown",
                Some(&server.config.token),
                "{}"
            )
            .0,
            404
        );
        assert_eq!(
            post_raw(
                server.config.port,
                "/internal/session-events",
                Some(&server.config.token),
                "not-json"
            )
            .0,
            400
        );
    }

    #[test]
    fn ingests_lifecycle_and_provider_session_id() {
        let (server, rx) = HookIngestServer::start_with_quiet_ms(Some(0)).expect("start");
        let port = server.config.port;
        let token = server.config.token.clone();

        let running_body = serde_json::json!({
            "agent": "claude",
            "state": "running",
            "event_type": "UserPromptSubmit",
            "event_id": "evt-1",
            "session_id": "sess-uuid-1",
            "project_path": "E:\\repo",
            "created_at": 1000,
            "provider_session_id": "11111111-2222-3333-4444-555555555555"
        })
        .to_string();
        assert_eq!(
            post_raw(port, "/internal/session-events", Some(&token), &running_body),
            (200, "ok".into())
        );
        let first = rx.recv_blocking().expect("running event");
        assert_eq!(first.update.session_id, "sess-uuid-1");
        assert_eq!(first.update.state, "running");
        assert_eq!(
            first.update.agent_session_id.as_deref(),
            Some("11111111-2222-3333-4444-555555555555")
        );

        let complete_body = serde_json::json!({
            "agent": "claude",
            "state": "completed",
            "event_type": "Stop",
            "event_id": "evt-2",
            "session_id": "sess-uuid-1",
            "project_path": "E:\\repo",
            "created_at": 2500
        })
        .to_string();
        assert_eq!(
            post_raw(port, "/internal/session-events", Some(&token), &complete_body),
            (200, "ok".into())
        );
        let done = rx.recv_blocking().expect("completed event");
        assert_eq!(done.update.state, "completed");
        assert_eq!(done.update.event_type.as_deref(), Some("assistant_complete"));
        assert_eq!(done.update.duration_ms, Some(1500));
        assert!(done.emit_attention);
    }

    #[test]
    fn codex_keep_alive_payload_maps_to_running_and_completed() {
        let (server, rx) = HookIngestServer::start_with_quiet_ms(Some(0)).expect("start");
        let body = serde_json::json!({
            "agent": "codex",
            "state": "running",
            "event_type": "user_prompt_submit",
            "event_id": "codex:sess-codex:UserPromptSubmit:1000",
            "session_id": "sess-codex",
            "project_path": "E:\\repo",
            "source": "codex",
            "created_at": 1000,
            "provider_session_id": "11111111-2222-3333-4444-555555555555",
            "payload": {}
        })
        .to_string();
        let mut stream = TcpStream::connect(("127.0.0.1", server.config.port)).expect("connect");
        let req = format!(
            "POST /internal/session-events HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-KROSNA-TOKEN: {}\r\nConnection: keep-alive\r\n\r\n{body}",
            server.config.port,
            body.len(),
            server.config.token
        );
        stream.write_all(req.as_bytes()).expect("write");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read");
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        let ev = rx.recv_blocking().expect("running event");
        let status = status_from_update(&ev.update, true, 1000).expect("status");
        assert_eq!(status.activity, CliActivity::Running);

        let stop = serde_json::json!({
            "agent": "codex",
            "state": "completed",
            "event_type": "assistant_complete",
            "event_id": "codex:sess-codex:Stop:2500",
            "session_id": "sess-codex",
            "project_path": "E:\\repo",
            "source": "codex",
            "created_at": 2500,
            "payload": {}
        })
        .to_string();
        assert_eq!(
            post_raw(server.config.port, "/internal/session-events", Some(&server.config.token), &stop),
            (200, "ok".into())
        );
        let done = rx.recv_blocking().expect("completed event");
        let fg = status_from_update(&done.update, true, 2900).expect("fg status");
        assert_eq!(
            fg.activity,
            CliActivity::Completed {
                unread: false,
                seen_until_ms: Some(4500),
            }
        );
        let bg = status_from_update(&done.update, false, 2500).expect("bg status");
        assert_eq!(
            bg.activity,
            CliActivity::Completed {
                unread: true,
                seen_until_ms: None,
            }
        );
    }
}
