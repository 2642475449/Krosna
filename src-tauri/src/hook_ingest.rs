use crate::claude_rate_limits::{ingest_status_line_rate_limits, ClaudeRateLimitStore};
use crate::events::{emit_session_event, SessionEvent, SessionEventSeverity, SessionEventType};
use crate::hook_ingest_core::{agent_label, now_ms, AgentStatusUpdate, HookIngressPayload};
pub use crate::hook_ingest_core::{HookIngestConfig, HookStatusRuntime};
use crate::pty::PtyManager;
use log::{error, info};
use serde_json::json;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use tauri::{AppHandle, Emitter};

pub fn create_ingest_config() -> Result<(HookIngestConfig, TcpListener), String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("无法分配本地 Hook 接收端口: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("无法读取本地 Hook 接收端口: {e}"))?
        .port();
    let token = format!(
        "{:032x}{:032x}",
        rand::random::<u128>(),
        rand::random::<u128>()
    );
    Ok((HookIngestConfig { port, token }, listener))
}

pub fn start_ingest_server(
    app: AppHandle,
    config: Arc<HookIngestConfig>,
    listener: TcpListener,
    manager: Arc<PtyManager>,
    claude_rate_limits: Arc<ClaudeRateLimitStore>,
    status_runtime: Arc<HookStatusRuntime>,
) {
    thread::spawn(move || {
        let server = match tiny_http::Server::from_listener(listener, None) {
            Ok(server) => server,
            Err(error) => {
                let message = format!("Hook 接收服务启动失败: {error}");
                error!("{message}");
                notify_ingest_failure(&app, &message);
                return;
            }
        };
        info!("hook ingest server listening on 127.0.0.1:{}", config.port);

        // 日志查询不能占住 Hook 接收循环；慢客户端最多占用两个工作线程和四个排队位。
        let (runtime_sender, runtime_receiver) =
            std::sync::mpsc::sync_channel::<tiny_http::Request>(4);
        let runtime_receiver = Arc::new(Mutex::new(runtime_receiver));
        for _ in 0..2 {
            let receiver = runtime_receiver.clone();
            let app = app.clone();
            let config = config.clone();
            let manager = manager.clone();
            thread::spawn(move || loop {
                let next = match receiver.lock() {
                    Ok(receiver) => receiver.recv(),
                    Err(_) => return,
                };
                match next {
                    Ok(request) => {
                        crate::runtime_cli::handle_request(request, &app, &config, &manager)
                    }
                    Err(_) => return,
                }
            });
        }

        for mut request in server.incoming_requests() {
            let request_path = request.url().to_string();
            if request_path == crate::runtime_cli::API_PATH {
                if let Err(error) = runtime_sender.try_send(request) {
                    let request = match error {
                        std::sync::mpsc::TrySendError::Full(request)
                        | std::sync::mpsc::TrySendError::Disconnected(request) => request,
                    };
                    let _ = request.respond(
                        tiny_http::Response::from_string(
                            r#"{"protocolVersion":1,"ok":false,"error":{"code":"runtime_busy"}}"#,
                        )
                        .with_status_code(503),
                    );
                }
                continue;
            }
            if request.method() != &tiny_http::Method::Post
                || !matches!(
                    request_path.as_str(),
                    "/internal/session-events" | "/internal/claude-rate-limits"
                )
            {
                let _ = request
                    .respond(tiny_http::Response::from_string("not_found").with_status_code(404));
                continue;
            }

            let token_ok = request
                .headers()
                .iter()
                .find(|header| header.field.equiv("x-krosna-token"))
                .map(|header| header.value.as_str() == config.token)
                .unwrap_or(false);
            if !token_ok {
                let _ = request.respond(
                    tiny_http::Response::from_string("unauthorized").with_status_code(401),
                );
                continue;
            }

            let mut body = String::new();
            if request.as_reader().read_to_string(&mut body).is_err() {
                let _ = request
                    .respond(tiny_http::Response::from_string("bad_request").with_status_code(400));
                continue;
            }

            if request_path == "/internal/claude-rate-limits" {
                let response =
                    match ingest_status_line_rate_limits(&app, &claude_rate_limits, &body) {
                        Ok(()) => tiny_http::Response::from_string("ok").with_status_code(200),
                        Err(error) => {
                            error!("invalid Claude rate-limit payload: {error}");
                            tiny_http::Response::from_string("bad_json").with_status_code(400)
                        }
                    };
                let _ = request.respond(response);
                continue;
            }

            match serde_json::from_str::<HookIngressPayload>(&body) {
                Ok(payload) => {
                    let app = app.clone();
                    status_runtime.ingest(payload, move |update, emit_status, emit_attention| {
                        if emit_status {
                            let _ = app.emit("agent-status", &update);
                        }
                        if emit_attention {
                            emit_attention_event(&app, &update);
                        }
                    });
                    let _ = request
                        .respond(tiny_http::Response::from_string("ok").with_status_code(200));
                }
                Err(error) => {
                    error!("invalid agent hook payload: {error}");
                    let _ = request.respond(
                        tiny_http::Response::from_string("bad_json").with_status_code(400),
                    );
                }
            }
        }
    });
}

fn emit_attention_event(app: &AppHandle, update: &AgentStatusUpdate) {
    let (event_type, title, severity) = match update.event_type.as_deref() {
        Some("assistant_complete") => (
            SessionEventType::AssistantComplete,
            format!("{} 已完成本轮响应", agent_label(&update.agent)),
            SessionEventSeverity::Info,
        ),
        Some("permission_request") => (
            SessionEventType::PermissionRequest,
            format!("{} 正在等待你的授权", agent_label(&update.agent)),
            SessionEventSeverity::Warning,
        ),
        Some("waiting_input") => (
            SessionEventType::WaitingInput,
            format!("{} 正在等待你的操作", agent_label(&update.agent)),
            SessionEventSeverity::Warning,
        ),
        Some("hook_error") => (
            SessionEventType::HookError,
            format!("{} 状态连接发生错误", agent_label(&update.agent)),
            SessionEventSeverity::Error,
        ),
        _ => (
            SessionEventType::ProcessError,
            format!("{} 会话发生错误", agent_label(&update.agent)),
            SessionEventSeverity::Error,
        ),
    };
    emit_session_event(
        app,
        &SessionEvent {
            id: update.event_id.clone(),
            revision: Some(update.revision),
            session_id: update.session_id.clone(),
            project_path: update.project_path.clone(),
            session_name: update.session_name.clone(),
            event_type,
            title,
            body: update.session_name.clone(),
            severity,
            source: format!("{}_hook", update.agent),
            requires_attention: true,
            actionable: true,
            dedupe_key: Some(update.event_id.clone()),
            created_at: update.created_at,
            metadata: update.metadata.clone(),
        },
    );
}

fn notify_ingest_failure(app: &AppHandle, message: &str) {
    emit_session_event(
        app,
        &SessionEvent {
            id: format!("hook-ingest-fail:{}", now_ms()),
            revision: None,
            session_id: "__system__".to_string(),
            project_path: String::new(),
            session_name: "Krosna 系统".to_string(),
            event_type: SessionEventType::HookError,
            title: "Hook 接收服务启动失败".to_string(),
            body: message.to_string(),
            severity: SessionEventSeverity::Error,
            source: "hook_ingest".to_string(),
            requires_attention: true,
            actionable: false,
            dedupe_key: Some("hook-ingest-fail".to_string()),
            created_at: now_ms(),
            metadata: json!({ "kind": "ingest_startup_failure" }),
        },
    );
}
