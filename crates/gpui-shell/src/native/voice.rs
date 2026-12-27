//! 语音配置独立于工作区。凭据只写入 Windows 凭据管理器。
mod live;
mod overlay;
mod platform;
mod service;
mod trigger;
use super::{database::Database, input::Input, style::Theme, Workbench};
use gpui::{AppContext, Context, Entity};
pub(crate) use overlay::VoiceOverlaySlot;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
type ResultCode<T> = Result<T, &'static str>;
pub const MODELS: [&[&str]; 3] = [
    &["mimo-v2.5-asr"],
    &[
        "qwen-audio-3.0-asr-flash-streaming",
        "fun-asr-realtime-2026-02-28",
        "qwen3-asr-flash",
        "fun-asr-flash-2026-06-15",
    ],
    &["gpt-4o-transcribe", "gpt-4o-mini-transcribe"],
];
pub const POLISH: [&str; 2] = ["deepseek-flash", "deepseek-v4-pro"];
pub const STYLES: [&str; 3] = ["continuous", "paragraphs", "structured"];
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub provider: usize,
    pub model_index: usize,
    pub region: usize,
    pub api: bool,
    pub base: String,
    pub language: usize,
    pub polish: bool,
    pub polish_model: usize,
    pub style: usize,
    pub instructions: String,
    pub terminal: bool,
    pub visible: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            provider: 0,
            model_index: 0,
            region: 0,
            api: false,
            base: String::new(),
            language: 0,
            polish: true,
            polish_model: 0,
            style: 0,
            instructions: String::new(),
            terminal: false,
            visible: true,
        }
    }
}
impl Config {
    fn normalize(&mut self) {
        self.provider = self.provider.min(2);
        self.model_index = self.model_index.min(MODELS[self.provider].len() - 1);
        self.region = self.region.min(2);
        self.language = self.language.min(3);
        self.style = self.style.min(2);
        self.polish_model = self.polish_model.min(1);
    }
    pub fn model(&self) -> &'static str {
        MODELS[self.provider][self.model_index]
    }
    pub fn live(&self) -> bool {
        self.provider == 1 && self.model_index < 2
    }
    pub fn language_supported(&self) -> bool {
        self.provider == 2 || self.model().starts_with("qwen")
    }
    fn lang(&self) -> &'static str {
        if self.language_supported() {
            ["auto", "zh", "en", "ja"][self.language]
        } else {
            "auto"
        }
    }
    fn context(&self) -> &'static str {
        [
            "",
            "这是一段以简体中文为主的语音，可能夹杂英文单词、日文、缩写和代码术语。",
            "The audio is mainly English, with possible Chinese, Japanese, abbreviations and code terms.",
            "日本語を中心とした音声で、英単語、中国語、略語、コード用語が混在する場合があります。",
        ][self.language]
    }
}
enum Event {
    Down(usize),
    Up,
    Registration(String, bool),
}
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Record,
    Probe,
    Polish,
}
pub struct Voice {
    pub config: Config,
    pub fields: [Entity<Input>; 4],
    pub configured: [bool; 4],
    loaded_stored: [Option<String>; 2],
    pub message: String,
    pub failed_global: bool,
    isolated: bool,
    pub busy: bool,
    pub recording: bool,
    mic_ready: bool,
    stop: Arc<AtomicU8>,
    started: Instant,
    pub held: bool,
    pub show_instructions: bool,
    pub local_key: Option<String>,
    pub overlay: overlay::OverlayController,
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.stop.store(2, Ordering::Release);
    }
}
const STORED_MASK: &str = "••••••••••••";

struct Hotkey {
    tx: mpsc::Sender<String>,
    binding: String,
    failed: bool,
}
impl gpui::Global for Hotkey {}
impl Hotkey {
    fn start(cx: &mut gpui::App) {
        let (tx, rx) = mpsc::channel();
        let (events, pump) = async_channel::unbounded();
        std::thread::spawn(move || platform::listen(rx, events));
        cx.set_global(Self {
            tx,
            binding: String::new(),
            failed: false,
        });
        cx.spawn(async move |cx| {
            while let Ok(event) = pump.recv().await {
                cx.update(|cx| {
                    let views = crate::project_windows::views(cx);
                    match event {
                        Event::Registration(key, ok) => {
                            let hotkey = cx.global_mut::<Self>();
                            if key != hotkey.binding {
                                return;
                            }
                            hotkey.failed = !ok;
                            for view in views {
                                view.update(cx, |_, cx| cx.notify());
                            }
                        }
                        Event::Down(hwnd) if !cx.global::<Self>().binding.is_empty() => {
                            if let Some(view) = views
                                .iter()
                                .find(|v| v.read(cx).window_active)
                                .or_else(|| views.last())
                            {
                                view.update(cx, |this, cx| {
                                    let start = !this.voice.busy;
                                    this.voice_action(Mode::Record, Some(hwnd), cx);
                                    this.voice.held = start && this.voice.recording;
                                });
                            }
                        }
                        Event::Up => {
                            if let Some(view) = views.iter().find(|v| v.read(cx).voice.held) {
                                view.update(cx, |this, cx| {
                                    this.voice.held = false;
                                    if this.voice.recording
                                        && this.voice.started.elapsed()
                                            >= Duration::from_millis(350)
                                    {
                                        this.stop_voice(false, cx);
                                    }
                                });
                            }
                        }
                        _ => (),
                    }
                });
            }
        })
        .detach();
    }
}

impl Voice {
    fn key_slot(id: usize) -> (usize, usize) {
        if id == 3 {
            (2, 1)
        } else {
            (0, 0)
        }
    }

    pub(super) fn has_key_draft(&self, id: usize, cx: &Context<Workbench>) -> bool {
        let (field, slot) = Self::key_slot(id);
        let text = self.fields[field].read(cx).text();
        let trimmed = text.trim();
        !trimmed.is_empty() && self.loaded_stored[slot].as_deref() != Some(trimmed)
    }

    pub(super) fn toggle_key_visibility(&mut self, id: usize, cx: &mut Context<Workbench>) {
        let (field, slot) = Self::key_slot(id);
        let hidden = self.fields[field].read(cx).secret;
        let text = self.fields[field].read(cx).text();
        if hidden {
            if text.is_empty() && self.configured[id] {
                let stored = platform::secret(id);
                if !stored.is_empty() {
                    self.loaded_stored[slot] = Some(stored.clone());
                    self.fields[field].update(cx, |input, cx| {
                        input.secret = false;
                        input.set(&stored, cx);
                    });
                    return;
                }
            }
            self.fields[field].update(cx, |input, cx| {
                input.secret = false;
                cx.notify();
            });
        } else if self.configured[id] && self.loaded_stored[slot].as_deref() == Some(text.trim()) {
            self.reset_key_field(id, cx);
        } else {
            self.fields[field].update(cx, |input, cx| {
                input.secret = true;
                cx.notify();
            });
        }
    }

    pub(super) fn reset_key_field(&mut self, id: usize, cx: &mut Context<Workbench>) {
        let (field, slot) = Self::key_slot(id);
        self.loaded_stored[slot] = None;
        self.fields[field].update(cx, |input, cx| {
            input.secret = true;
            // 掩码只作占位，不能进入编辑缓冲区或作为密钥提交。
            input.placeholder = if self.configured[id] {
                STORED_MASK.into()
            } else {
                String::new()
            };
            input.set("", cx);
        });
    }

    pub fn new(db: &Database, t: Theme, cx: &mut Context<Workbench>) -> Self {
        let mut config: Config = db
            .voice_settings()
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        config.normalize();
        let fields = std::array::from_fn(|i| {
            cx.new(|cx| {
                let mut v = match i {
                    1 => Input::new(t, &config.base, cx),
                    3 => Input::multiline(t, &config.instructions, cx),
                    _ => Input::new(t, "", cx),
                };
                v.secret = i == 0 || i == 2;
                if v.secret {
                    v.trailing_pad = 28.;
                }
                if i == 3 {
                    v.set_max_len(Some(2000));
                }
                v
            })
        });
        let isolated =
            std::env::args_os().any(|a| a == "--smoke" || a == "--temporary" || a == "--demo");
        let mut voice = Self {
            config,
            fields,
            configured: std::array::from_fn(|i| !isolated && !platform::secret(i).is_empty()),
            loaded_stored: [None, None],
            message: String::new(),
            failed_global: false,
            isolated,
            busy: false,
            recording: false,
            mic_ready: false,
            stop: Default::default(),
            started: Instant::now(),
            held: false,
            show_instructions: false,
            local_key: None,
            overlay: overlay::OverlayController::default(),
        };
        for id in [voice.config.provider, 3] {
            voice.reset_key_field(id, cx);
        }
        for i in [0, 2] {
            cx.subscribe(
                &voice.fields[i],
                move |this, _, _: &super::input::InputCommit, cx| {
                    let id = if i == 2 { 3 } else { this.voice.config.provider };
                    this.commit_voice_key(id, cx);
                },
            )
            .detach();
        }
        voice
    }
}
impl Workbench {
    pub fn vt(&self, key: &str) -> String {
        let p = &self.labels["prefs"];
        ["voiceNative", "voiceRecognition", "voice"]
            .iter()
            .find_map(|g| p[g][key].as_str())
            .unwrap_or(key)
            .into()
    }
    pub fn voice_release(
        &mut self,
        e: &gpui::KeyUpEvent,
        _: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.voice.local_key.as_deref() == Some(e.keystroke.key.as_str()) {
            self.voice.local_key = None;
            if self.voice.recording && self.voice.started.elapsed() >= Duration::from_millis(350) {
                self.stop_voice(false, cx);
            }
        }
    }
    pub fn sync_voice(&mut self, cx: &mut Context<Self>) {
        if self.voice.isolated || (!self.window_active && cx.has_global::<Hotkey>()) {
            return;
        }
        let key = self.bindings.global_voice_key();
        if !cx.has_global::<Hotkey>() {
            if key.is_empty() {
                return;
            }
            Hotkey::start(cx);
        }
        if cx.global::<Hotkey>().binding != key {
            let hotkey = cx.global_mut::<Hotkey>();
            hotkey.binding = key.into();
            hotkey.failed = hotkey.tx.send(key.into()).is_err();
        }
        self.voice.failed_global = cx.global::<Hotkey>().failed;
    }
    fn share_voice(&self, cx: &mut Context<Self>) {
        self.share(cx, |peer, cx| {
            let v = &mut peer.voice;
            let next = &self.voice.config;
            for (idx, old, new) in [
                (1, &v.config.base, &next.base),
                (3, &v.config.instructions, &next.instructions),
            ] {
                if old != new && v.fields[idx].read(cx).text() == *old {
                    v.fields[idx].update(cx, |input, cx| input.set(new, cx));
                }
            }
            let switched = v.config.provider != next.provider;
            v.config.clone_from(next);
            v.configured = self.voice.configured;
            // 密钥只在原窗口提交；切换服务商时清空旧输入，避免跨服务商误用。
            for id in [next.provider, 3] {
                if (id != 3 && switched) || !v.has_key_draft(id, cx) {
                    v.reset_key_field(id, cx);
                }
            }
        });
    }
    pub fn apply_voice(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self.save_voice(Some(mode), cx) {
            self.toast(crate::ui::Toast::Success, self.voice.message.clone(), cx);
        }
    }
    pub fn save_voice(&mut self, fields: Option<Mode>, cx: &mut Context<Self>) -> bool {
        self.save_voice_with(fields, platform::save, cx)
    }
    fn save_voice_with(
        &mut self,
        fields: Option<Mode>,
        save: impl FnOnce(usize, &str) -> ResultCode<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        let v = &mut self.voice;
        if let Some(mode) = fields {
            if mode == Mode::Probe && v.config.provider == 2 {
                let base = v.fields[1].read(cx).text().trim().to_owned();
                if service::openai_url(&base).is_err() {
                    self.voice.message = self.vt("badUrl");
                    self.toast(crate::ui::Toast::Error, self.voice.message.clone(), cx);
                    cx.notify();
                    return false;
                }
                v.config.base = base;
            }
            let id = if mode == Mode::Polish {
                3
            } else {
                v.config.provider
            };
            if !self.write_voice_key(id, save, cx) {
                return false;
            }
            if mode == Mode::Polish {
                let v = &mut self.voice;
                v.config.instructions = v.fields[3].read(cx).text();
            }
        }
        let ok = serde_json::to_string(&self.voice.config)
            .is_ok_and(|s| self.database.save_voice_settings(&s).is_ok());
        self.voice.message = self.vt(if ok { "saved" } else { "saveError" });
        if ok {
            self.share_voice(cx);
        } else {
            self.toast(crate::ui::Toast::Error, self.voice.message.clone(), cx);
        }
        cx.notify();
        ok
    }
    pub(super) fn commit_voice_key(&mut self, id: usize, cx: &mut Context<Self>) -> bool {
        if self.voice.isolated || !self.voice.has_key_draft(id, cx) {
            return true;
        }
        if !self.write_voice_key(id, platform::save, cx) {
            return false;
        }
        self.share_voice(cx);
        cx.notify();
        true
    }

    fn write_voice_key(
        &mut self,
        id: usize,
        save: impl FnOnce(usize, &str) -> ResultCode<()>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.voice.has_key_draft(id, cx) {
            return true;
        }
        let (field, _) = Voice::key_slot(id);
        let key = self.voice.fields[field].read(cx).text();
        if save(id, key.trim()).is_err() {
            self.voice.message = self.vt("credential");
            self.toast(crate::ui::Toast::Error, self.voice.message.clone(), cx);
            cx.notify();
            return false;
        }
        self.voice.configured[id] = true;
        self.voice.reset_key_field(id, cx);
        true
    }

    pub fn stop_voice(&mut self, cancel: bool, cx: &mut Context<Self>) {
        self.voice
            .stop
            .store(if cancel { 2 } else { 1 }, Ordering::Release);
        self.voice.recording = false;
        self.voice.message = self.vt(if cancel { "cancelled" } else { "transcribing" });
        cx.notify()
    }
    pub fn voice_action(&mut self, mode: Mode, hwnd: Option<usize>, cx: &mut Context<Self>) {
        if self.voice.busy {
            if self.voice.recording && mode == Mode::Record {
                self.stop_voice(false, cx);
            }
            return;
        }
        if mode != Mode::Record && !self.save_voice(Some(mode), cx) {
            return;
        }
        let c = self.voice.config.clone();
        let term = if mode == Mode::Record && c.terminal {
            self.active_terminal().cloned()
        } else {
            None
        };
        let error = if mode == Mode::Record && c.terminal && term.is_none() {
            Some("noActiveTerminal")
        } else if mode == Mode::Polish && !self.voice.configured[3] {
            Some("polishingKeyMissing")
        } else if mode != Mode::Polish && !self.voice.configured[c.provider] {
            Some("noApiKey")
        } else if mode != Mode::Polish && c.live() && c.region == 2 {
            Some("realtimeRegionHint")
        } else {
            None
        };
        if let Some(k) = error {
            self.voice.message = self.vt(k);
            if mode == Mode::Record {
                let msg = self.voice.message.clone();
                self.failure = Some(msg.clone());
                self.show_voice_error(msg, cx);
            } else {
                self.toast(crate::ui::Toast::Warning, self.voice.message.clone(), cx);
            }
            cx.notify();
            return;
        }
        let target = hwnd.unwrap_or_else(platform::foreground);
        let epoch = self.epoch;
        let flag = Arc::new(AtomicU8::new(0));
        self.voice.stop = flag.clone();
        self.voice.started = Instant::now();
        self.voice.busy = true;
        self.voice.recording = mode == Mode::Record;
        self.voice.mic_ready = false;
        self.voice.message = self.vt(if mode == Mode::Record {
            "recordingTooltip"
        } else {
            "testing"
        });
        let proxy = self.project.preferences.network_proxy.clone();
        let labels = [
            self.vt("compactTranscribing"),
            self.vt("polishingTestSample"),
        ];
        if mode == Mode::Record {
            self.voice.overlay.next_generation();
            let wb = cx.entity();
            let snap = overlay::Snapshot {
                phase: overlay::Phase::RequestingPermission,
                level: 0.,
                elapsed_ms: 0,
                status: String::new(),
                live_text: String::new(),
                theme: self.theme,
            };
            self.voice.overlay.show_overlay(snap, wb, cx);
        }
        let (complete, task) = async_channel::bounded(1);
        let (progress, events) = async_channel::bounded(32);
        std::thread::spawn(move || {
            let _ = complete.send_blocking(run(c, mode, proxy, labels, flag, progress));
        });
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = events.recv().await {
                let _ = this.update(cx, |this, cx| match msg {
                    VoiceEvent::MicReady(ready) => {
                        if this.voice.recording {
                            this.voice.mic_ready = ready;
                            if !ready {
                                this.voice.recording = false;
                                this.voice.message = this.vt("transcribing");
                            }
                            cx.notify();
                        }
                    }
                    VoiceEvent::Overlay {
                        phase,
                        elapsed_ms,
                        level,
                        live_text,
                        status,
                    } => {
                        if mode == Mode::Record
                            && this.epoch == epoch
                            && this.voice.stop.load(Ordering::Acquire) != 2
                        {
                            let wb = cx.entity();
                            this.voice.overlay.show_overlay(
                                overlay::Snapshot {
                                    phase,
                                    level,
                                    elapsed_ms,
                                    status,
                                    live_text,
                                    theme: this.theme,
                                },
                                wb,
                                cx,
                            );
                        }
                    }
                });
            }
            let result = task.recv().await.unwrap_or(Err("testError"));
            let _ = this.update(cx, |this, cx| {
                this.voice.busy = false;
                this.voice.recording = false;
                this.voice.held = false;
                this.voice.local_key = None;
                let result = if this.epoch != epoch || this.voice.stop.load(Ordering::Acquire) == 2
                {
                    Err("cancelled")
                } else {
                    result
                };
                let outcome = result.and_then(|(text, fallback)| {
                    if mode == Mode::Probe {
                        return Ok(this.vt("testSuccess"));
                    }
                    if mode == Mode::Polish {
                        return Ok(text);
                    }
                    let safe = clean_input(&text);
                    if safe.is_empty() {
                        return Err("emptyAudio");
                    }
                    if let Some(term) = term {
                        if this.active_terminal() != Some(&term) || !term.read(cx).status.running()
                        {
                            return Err("inputFocusChanged");
                        }
                        term.update(cx, |t, cx| {
                            let multiline = text
                                .replace("\r\n", "\n")
                                .chars()
                                .filter(|ch| *ch == '\n' || !ch.is_control())
                                .collect::<String>();
                            if !t.prefill_prompt(&multiline, cx) {
                                t.insert_command(safe, cx)
                            }
                        });
                    } else {
                        platform::type_text(target, &safe)?;
                    }
                    Ok(this.vt(if fallback { "fallback" } else { "doneTooltip" }))
                });
                if mode != Mode::Record && this.epoch == epoch {
                    match &outcome {
                        Ok(_) => this.toast(
                            crate::ui::Toast::Success,
                            this.vt(if mode == Mode::Probe {
                                "testSuccess"
                            } else {
                                "polishingTestSuccess"
                            }),
                            cx,
                        ),
                        Err("cancelled") => {}
                        Err(key) => this.toast(crate::ui::Toast::Error, this.vt(key), cx),
                    }
                }
                this.voice.message = match outcome {
                    Ok(msg) => {
                        if mode == Mode::Record {
                            this.voice.overlay.hide(cx);
                        }
                        msg
                    }
                    Err(e) => {
                        let msg = this.vt(e);
                        if mode == Mode::Record {
                            if e == "cancelled" {
                                this.voice.overlay.hide(cx);
                            } else {
                                this.failure = Some(msg.clone());
                                this.show_voice_error(msg.clone(), cx);
                            }
                        }
                        msg
                    }
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn show_voice_error(&mut self, msg: String, cx: &mut Context<Self>) {
        let err_gen = self.voice.overlay.next_generation();
        let wb = cx.entity();
        self.voice.overlay.show_overlay(
            overlay::Snapshot {
                phase: overlay::Phase::Error,
                level: 0.,
                elapsed_ms: 0,
                status: msg,
                live_text: String::new(),
                theme: self.theme,
            },
            wb,
            cx,
        );
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(overlay::ERROR_SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                if this.voice.overlay.generation() == err_gen {
                    this.voice.overlay.hide(cx);
                }
            });
        })
        .detach();
    }
}
enum VoiceEvent {
    MicReady(bool),
    Overlay {
        phase: overlay::Phase,
        elapsed_ms: u64,
        level: f32,
        live_text: String,
        status: String,
    },
}
fn clean_input(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned()
}
fn run(
    c: Config,
    mode: Mode,
    proxy: crate::network_proxy::NetworkProxySettings,
    labels: [String; 2],
    stop: Arc<AtomicU8>,
    progress: async_channel::Sender<VoiceEvent>,
) -> ResultCode<(String, bool)> {
    let proxy = crate::network_proxy::resolve_proxy(&proxy).map_err(|_| "networkError")?;
    let client = service::client(&proxy)?;
    if mode == Mode::Polish {
        return service::polish(&c, &platform::secret(3), &client, &labels[1]).map(|s| (s, false));
    }
    let key = platform::secret(c.provider);
    if key.is_empty() {
        return Err("noApiKey");
    }
    let mut pcm = Vec::new();
    let mut stream = None;
    if mode == Mode::Record {
        if stop.load(Ordering::Acquire) == 2 {
            return Err("cancelled");
        }
        let mut mic = platform::Mic::start()?;
        let _ = progress.try_send(VoiceEvent::MicReady(true));
        if c.live() {
            stream = Some(live::start(
                c.clone(),
                key.clone(),
                proxy,
                stop.clone(),
                mode,
            ));
        }
        let start = Instant::now();
        let mut partial = String::new();
        let mut peak_level = 0f32;
        let mut frame = 0u64;
        loop {
            let state = stop.load(Ordering::Acquire);
            if state == 2 {
                return Err("cancelled");
            }
            let done = state == 1 || start.elapsed().as_secs() >= overlay::MAX_RECORD_SECS;
            mic.drain(done, |chunk| {
                peak_level = peak_level.max(overlay::pcm_level(chunk));
                if let Some(s) = &stream {
                    s.tx.send(chunk.to_vec()).map_err(|_| "networkError")?;
                } else {
                    pcm.extend(chunk);
                }
                Ok(())
            })?;
            if let Some(s) = &stream {
                if let Ok(result) = s.result.try_recv() {
                    return Err(result.err().unwrap_or("networkError"));
                }
                for text in s.progress.try_iter() {
                    partial = overlay::single_line(&text);
                }
            }
            if done {
                break;
            }
            if frame % 5 == 0 {
                let _ = progress.try_send(VoiceEvent::Overlay {
                    phase: overlay::Phase::Recording,
                    elapsed_ms: start.elapsed().as_millis() as u64,
                    level: peak_level,
                    live_text: partial.clone(),
                    status: String::new(),
                });
                peak_level = 0.;
            }
            frame += 1;
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(mic);
        let _ = progress.try_send(VoiceEvent::MicReady(false));
        let _ = progress.try_send(VoiceEvent::Overlay {
            phase: overlay::Phase::Transcribing,
            elapsed_ms: start.elapsed().as_millis() as u64,
            level: 0.,
            live_text: partial,
            status: labels[0].clone(),
        });
    } else if c.live() {
        stream = Some(live::start(
            c.clone(),
            key.clone(),
            proxy,
            stop.clone(),
            mode,
        ));
    } else {
        pcm.resize(32000, 0);
    }
    if stop.load(Ordering::Acquire) == 2 {
        return Err("cancelled");
    }
    let text = if let Some(s) = stream {
        if mode == Mode::Record {
            let _ = s.tx.send(Vec::new());
        }
        s.result
            .recv_timeout(Duration::from_secs(40))
            .map_err(|_| "timeout")??
    } else {
        if pcm.len() < 1600 {
            return Err("emptyAudio");
        }
        service::recognize(&c, &key, &client, &pcm, mode == Mode::Probe)?
    };
    if mode == Mode::Probe {
        return Ok((text, false));
    }
    if text.trim().is_empty() {
        return Err("emptyAudio");
    }
    if c.polish && stop.load(Ordering::Acquire) != 2 {
        let polish = platform::secret(3);
        if !polish.is_empty() {
            // 与旧版胶囊保持一致：润色期间统一保持「识别中」文案。
            return Ok(match service::polish(&c, &polish, &client, &text) {
                Ok(s) => (s, false),
                Err(_) => (text, true),
            });
        }
    }
    Ok((text, false))
}
#[test]
fn safe_delivery() {
    assert_eq!(clean_input("a\r\nb\x1b\t"), "a  b");
}

#[test]
fn legacy_global_switch_is_ignored() -> serde_json::Result<()> {
    let config: Config = serde_json::from_str(r#"{"global":false,"terminal":true,"visible":false}"#)?;
    assert!(config.terminal && !config.visible);
    assert!(serde_json::to_value(config)?.get("global").is_none());
    Ok(())
}

#[test]
fn saved_voice_preferences_and_model_switching() -> std::result::Result<(), String> {
    let db = Database::connect(rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?)?;
    assert!(db.voice_settings()?.is_none());
    let mut c = Config {
        language: 3,
        style: 2,
        ..Default::default()
    };
    assert_eq!(c.lang(), "auto");
    c.provider = 1;
    assert!(c.live() && c.language_supported());
    assert_eq!(c.lang(), "ja");
    c.model_index = 1;
    assert!(c.live() && !c.language_supported());
    c.provider = 2;
    let json = serde_json::to_string(&c).map_err(|e| e.to_string())?;
    assert!(!json.contains("key"));
    db.save_voice_settings(&json)?;
    let loaded: Config =
        serde_json::from_str(&db.voice_settings()?.ok_or("missing")?).map_err(|e| e.to_string())?;
    assert_eq!(loaded.model(), "gpt-4o-mini-transcribe");
    assert_eq!(loaded.style, 2);
    Ok(())
}

pub(super) fn smoke(w: &gpui::Window, view: Entity<Workbench>) {
    if std::env::var("KROSNA_SMOKE_VOICE").as_deref() == Ok("settings") {
        return smoke_settings(w, view);
    }
    trigger::smoke(w, view);
}

fn smoke_settings(w: &gpui::Window, view: Entity<Workbench>) {
    w.on_next_frame(move |w, cx| {
        view.update(cx, |this, cx| {
            this.action(crate::style::Command::Settings, cx);
            this.select_settings_section("voiceRecognition", cx);
            this.voice_choice("voice-provider", 1, cx);
            this.voice.fields[0].update(cx, |f, cx| f.set(" mock-asr ", cx));
            this.voice.fields[2].update(cx, |f, cx| f.set("mock-polish", cx));
        });
        w.on_next_frame(move |w, cx| {
            view.update(cx, |this, cx| {
                assert!(this.save_voice_with(
                    Some(Mode::Probe),
                    |id, key| {
                        assert_eq!((id, key), (1, "mock-asr"));
                        Ok(())
                    },
                    cx
                ));
                let field = this.voice.fields[0].read(cx);
                assert!(field.text().is_empty() && field.secret);
                assert_eq!(field.placeholder, STORED_MASK);
                assert_eq!(this.voice.fields[2].read(cx).text(), "mock-polish");
                assert!(!this.write_voice_key(3, |_, _| Err("credential"), cx));
                assert_eq!(this.voice.fields[2].read(cx).text(), "mock-polish");
                assert!(this.write_voice_key(
                    3,
                    |id, key| {
                        assert_eq!((id, key), (3, "mock-polish"));
                        Ok(())
                    },
                    cx
                ));
                assert_eq!(this.voice.fields[2].read(cx).placeholder, STORED_MASK);
                assert!(this.save_voice_with(
                    Some(Mode::Probe),
                    |_, _| panic!("mask submitted"),
                    cx
                ));
            });
            w.on_next_frame(move |_, cx| {
                view.update(cx, |this, cx| {
                    this.voice_choice("voice-provider", 0, cx);
                    assert!(this.voice.fields[0].read(cx).placeholder.is_empty());
                    this.voice_choice("voice-provider", 1, cx);
                    this.select_settings_section("terminal", cx);
                    this.select_settings_section("voiceRecognition", cx);
                    assert_eq!(this.voice.fields[0].read(cx).placeholder, STORED_MASK);
                    this.voice.configured[1] = false;
                    this.voice.reset_key_field(1, cx);
                    assert!(this.voice.fields[0].read(cx).placeholder.is_empty());
                    this.voice_action(Mode::Probe, None, cx);
                    assert_eq!(this.voice.message, this.vt("noApiKey"));
                });
                eprintln!("VOICE_KEY_OK");
                cx.quit();
            });
        });
    });
}
