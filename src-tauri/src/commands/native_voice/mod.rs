//! 预览版只有一个进程级语音服务，工作区关闭或切换不会转移麦克风所有权。
mod asr;
mod capture;
mod session;

use crate::voice_surface::{NativeVoiceOverlay, VoiceFrame, VoicePhase};
use parking_lot::Mutex;
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_global_shortcut::ShortcutState;
use tokio::sync::mpsc;

#[derive(Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Transport {
    NativeProxy,
    Openai,
    Dashscope,
    Live,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Theme {
    foreground: u32,
    background: u32,
    border: u32,
    error: u32,
    primary: u32,
    reduced_motion: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Labels {
    startup_timeout: String,
    transcribing: String,
    compact_transcribing: String,
    error_tooltip: String,
    permission_denied: String,
    no_microphone: String,
    no_api_key: String,
    not_supported: String,
    network_error: String,
    timeout: String,
    empty_audio: String,
    system_input_failed: String,
    input_focus_changed: String,
    input_unconfirmed: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum InputTarget {
    System,
    Terminal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    api_key: String,
    auth_mode: String,
    model: String,
    region: String,
    base_url: String,
    language_context: Option<String>,
    transport: Transport,
    polish_enabled: bool,
    polish_model: String,
    polish_api_key: String,
    polish_style: String,
    polish_instructions: String,
    input_target: InputTarget,
    labels: Labels,
    theme: Theme,
}

#[derive(Clone, Copy, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Press,
    Release,
    Toggle,
    Cancel,
    Sync,
}

#[derive(Clone)]
pub struct Worker {
    settings: Arc<Mutex<Option<Arc<Settings>>>>,
    phase: Arc<Mutex<&'static str>>,
    actions: mpsc::UnboundedSender<Action>,
}

pub fn install(app: &AppHandle) {
    let (actions, rx) = mpsc::unbounded_channel();
    let worker = Worker {
        settings: Arc::default(),
        phase: Arc::new(Mutex::new("idle")),
        actions,
    };
    app.manage(worker.clone());
    let app = app.clone();
    tauri::async_runtime::spawn(async move { worker.run(app, rx).await });
}

pub fn handle_shortcut(app: &AppHandle, event: ShortcutState) -> bool {
    let Some(worker) = app.try_state::<Worker>() else {
        return false;
    };
    let _ = worker.actions.send(match event {
        ShortcutState::Pressed => Action::Press,
        ShortcutState::Released => Action::Release,
    });
    true
}

#[tauri::command]
pub fn configure_native_voice(
    window: WebviewWindow,
    worker: State<'_, Worker>,
    settings: Settings,
) -> Result<(), String> {
    require_workspace(&window)?;
    let first = worker.settings.lock().replace(Arc::new(settings)).is_none();
    if cfg!(debug_assertions) && first {
        eprintln!("GPUI_VOICE configured");
    }
    Ok(())
}

#[tauri::command]
pub fn control_native_voice(
    window: WebviewWindow,
    worker: State<'_, Worker>,
    action: Action,
) -> Result<(), String> {
    require_workspace(&window)?;
    if action == Action::Sync {
        let phase = *worker.phase.lock();
        if cfg!(debug_assertions) {
            eprintln!("GPUI_VOICE sync {} {phase}", window.label());
        }
        return window
            .emit_to(window.label(), "voice-worker-phase", phase)
            .map_err(|e| e.to_string());
    }
    worker.actions.send(action).map_err(|e| e.to_string())
}

fn require_workspace(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" || window.label().starts_with("project:") {
        Ok(())
    } else {
        Err("Invalid voice workspace".into())
    }
}

impl Worker {
    async fn run(self, app: AppHandle, mut rx: mpsc::UnboundedReceiver<Action>) {
        let mut settle = None;
        loop {
            let action = if let Some(deadline) = settle {
                tokio::select! {
                    event = rx.recv() => event,
                    _ = tokio::time::sleep_until(deadline) => Some(Action::Cancel),
                }
            } else {
                rx.recv().await
            };
            match action {
                None => break,
                Some(Action::Cancel) => {
                    self.hide(&app, "idle");
                    settle = None;
                }
                Some(Action::Press | Action::Toggle) => {
                    let Some(settings) = self.settings.lock().clone() else {
                        continue;
                    };
                    let result = session::run(&app, &self, &settings, &mut rx).await;
                    match result {
                        Ok(None) => {
                            self.hide(&app, "idle");
                            settle = None;
                        }
                        Ok(Some(text)) => {
                            self.hide(&app, "done");
                            deliver(&app, &settings, text).await;
                            settle = Some(tokio::time::Instant::now() + Duration::from_secs(2));
                        }
                        Err(error) => {
                            self.show(&app, VoicePhase::Error, 0, 0., "", &error);
                            settle =
                                Some(tokio::time::Instant::now() + Duration::from_millis(2600));
                        }
                    }
                }
                Some(Action::Release | Action::Sync) => {}
            }
        }
        self.hide(&app, "idle");
    }

    fn phase(&self, app: &AppHandle, next: &'static str) {
        let previous = std::mem::replace(&mut *self.phase.lock(), next);
        if previous != next {
            if cfg!(debug_assertions) {
                eprintln!("GPUI_VOICE phase {next}");
            }
            let _ = app.emit("voice-worker-phase", next);
        }
    }

    fn hide(&self, app: &AppHandle, phase: &'static str) {
        app.state::<NativeVoiceOverlay>().hide();
        self.phase(app, phase);
    }

    fn show(
        &self,
        app: &AppHandle,
        phase: VoicePhase,
        elapsed_ms: u64,
        level: f32,
        live: &str,
        error: &str,
    ) {
        let Some(settings) = self.settings.lock().clone() else {
            return;
        };
        let (name, frame) = settings.frame(phase, elapsed_ms, level, live, error);
        let changed = *self.phase.lock() != name;
        self.phase(app, name);
        if app
            .state::<NativeVoiceOverlay>()
            .show(frame, || super::window::native_voice_center(app))
            .is_err()
            && changed
        {
            notify_error(app, "overlay_show_failed", &settings.labels.error_tooltip);
        }
    }
}

fn single_line(text: &str) -> String {
    text.chars()
        .take(256)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

impl Settings {
    fn frame(
        &self,
        phase: VoicePhase,
        elapsed_ms: u64,
        level: f32,
        live: &str,
        error: &str,
    ) -> (&'static str, VoiceFrame) {
        let (name, status, accent) = match phase {
            VoicePhase::RequestingPermission => ("requesting_permission", "", self.theme.primary),
            VoicePhase::Recording => ("recording", "", self.theme.error),
            VoicePhase::Transcribing => (
                "transcribing",
                if live.is_empty() {
                    self.labels.compact_transcribing.as_str()
                } else {
                    self.labels.transcribing.as_str()
                },
                self.theme.primary,
            ),
            VoicePhase::Error => (
                "error",
                if error.trim().is_empty() {
                    self.labels.error_tooltip.as_str()
                } else {
                    error
                },
                self.theme.error,
            ),
        };
        (
            name,
            VoiceFrame {
                phase,
                elapsed_ms,
                level: level.clamp(0., 1.),
                live_text: single_line(live),
                status: single_line(status),
                reduced_motion: self.theme.reduced_motion,
                accent,
                background: self.theme.background,
                border: self.theme.border,
                foreground: self.theme.foreground,
            },
        )
    }
}

fn notify_error(app: &AppHandle, code: &str, message: &str) {
    let _ = app.emit(
        "voice-worker-error",
        serde_json::json!({ "code": code, "message": message }),
    );
}

async fn deliver(app: &AppHandle, settings: &Settings, text: String) {
    let windows = app.webview_windows();
    let mut workspaces = windows.values().filter(|w| require_workspace(w).is_ok());
    match settings.input_target {
        InputTarget::Terminal => {
            // 只投递到当前焦点窗口，由既有逻辑再次确认终端是否可接收文字。
            if let Some(target) = workspaces.find(|w| w.is_focused().unwrap_or(false)) {
                let _ = target.emit_to(
                    target.label(),
                    "voice-worker-result",
                    serde_json::json!({ "text": text }),
                );
            }
        }
        InputTarget::System => {
            let Some(window) = workspaces.next() else {
                return;
            };
            if let Err(reason) =
                super::system_input::send_text_to_focused_window(window.clone(), text).await
            {
                let message = match reason.as_str() {
                    "settings.voice.inputFocusChanged" => &settings.labels.input_focus_changed,
                    "settings.voice.inputUnconfirmed" => &settings.labels.input_unconfirmed,
                    _ => &settings.labels.system_input_failed,
                };
                notify_error(app, "system_input_failed", message);
            }
        }
    }
}
