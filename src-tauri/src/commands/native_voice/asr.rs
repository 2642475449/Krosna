//! 原生录音直接送入已注册的语音服务。每次实时识别有独立收件箱，迟到字幕不能串到下一次录音。
use super::{capture, Settings, Transport};
use crate::commands::{network_proxy, voice, voice_polish};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

pub(super) struct Live {
    app: AppHandle,
    id: String,
    events: mpsc::UnboundedReceiver<voice::LiveAsrEvent>,
    confirmed: String,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = voice::cancel_live_asr(self.app.state(), self.id.clone());
    }
}

impl Live {
    pub async fn start(app: &AppHandle, settings: &Settings) -> Result<Self, String> {
        let (tx, events) = mpsc::unbounded_channel();
        let session = Self {
            app: app.clone(),
            id: format!("native-{:032x}", rand::random::<u128>()),
            events,
            confirmed: String::new(),
        };
        voice::open_live_asr(
            app.state::<voice::LiveAsrSessions>().inner(),
            session.id.clone(),
            settings.api_key.clone(),
            settings.model.clone(),
            settings.region.clone(),
            settings.language_context.clone(),
            move |event| {
                let _ = tx.send(event);
            },
        )
        .await?;
        Ok(session)
    }

    pub fn send(&self, bytes: Vec<u8>) -> Result<(), String> {
        voice::send_live_asr_audio(self.app.state(), self.id.clone(), bytes)
    }

    pub fn finish(&self) -> Result<(), String> {
        voice::finish_live_asr(self.app.state(), self.id.clone())
    }

    pub async fn next(&mut self, network_error: &str) -> Result<Caption, String> {
        let event = self
            .events
            .recv()
            .await
            .ok_or_else(|| network_error.to_owned())?;
        match event.kind.as_str() {
            "result" => Ok(Caption::Partial(merge(
                &mut self.confirmed,
                event.text.as_deref().unwrap_or_default(),
                event.sentence_end == Some(true),
            ))),
            "finished" => Ok(Caption::Final(std::mem::take(&mut self.confirmed))),
            _ => Err(event.message.unwrap_or_else(|| network_error.to_owned())),
        }
    }
}

pub(super) enum Caption {
    Partial(String),
    Final(String),
}

fn merge(confirmed: &mut String, text: &str, finished: bool) -> String {
    if finished {
        confirmed.push_str(text);
        confirmed.clone()
    } else {
        format!("{confirmed}{text}")
    }
}

pub(super) async fn transcribe(
    app: &AppHandle,
    s: &Settings,
    pcm: &[u8],
) -> Result<String, String> {
    if pcm.is_empty() {
        return Err(s.labels.empty_audio.clone());
    }
    let audio = STANDARD.encode(capture::wav(pcm));
    match s.transport {
        Transport::NativeProxy => {
            voice::transcribe_audio(
                audio,
                "audio/wav".into(),
                s.model.clone(),
                s.api_key.clone(),
                Some(s.auth_mode.clone()),
                app.state(),
            )
            .await
        }
        Transport::Openai => {
            voice::transcribe_openai_audio(
                audio,
                "audio/wav".into(),
                s.model.clone(),
                s.api_key.clone(),
                Some(s.base_url.clone()),
                s.language_context.clone(),
                app.state(),
            )
            .await
        }
        Transport::Dashscope => dashscope(app, s, audio).await,
        Transport::Live => Err(s.labels.error_tooltip.clone()),
    }
}

// 与网页端 buildOpenAICompatibleAsrRequest 共用模型选择、软语种偏好和默认业务空间。
fn dashscope_payload(model: &str, context: Option<&str>, audio: &str) -> Value {
    let fun = model.starts_with("fun-asr-flash");
    let mut messages = Vec::new();
    if let Some(text) = context.filter(|_| !fun) {
        messages.push(json!({"role":"system","content":[{"type":"text","text":text}]}));
    }
    messages.push(json!({"role":"user","content":[{"type":"input_audio",
        "input_audio":{"data":format!("data:audio/wav;base64,{audio}")}}]}));
    let mut payload = json!({"model":model,"messages":messages,"stream":false,
        "asr_options":{"enable_itn":false}});
    if fun {
        payload["format"] = json!("wav");
        payload["sample_rate"] = json!("16000");
    }
    payload
}

async fn dashscope(app: &AppHandle, s: &Settings, audio: String) -> Result<String, String> {
    let database = app.state::<std::sync::Arc<crate::database::Database>>();
    let proxy = network_proxy::load_resolved_proxy(&database)?;
    let client = crate::network_proxy::apply_proxy_to_client_builder(
        reqwest::Client::builder().connect_timeout(Duration::from_secs(10)),
        &proxy,
    )?
    .build()
    .map_err(|_| s.labels.network_error.clone())?;
    let response = client
        .post("https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions")
        .bearer_auth(s.api_key.trim())
        .json(&dashscope_payload(
            &s.model,
            s.language_context.as_deref(),
            &audio,
        ))
        .send()
        .await
        .map_err(|_| s.labels.network_error.clone())?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|_| s.labels.network_error.clone())?;
    if !status.is_success() {
        return Err(voice::classify_http_error(
            status.as_u16(),
            voice::extract_api_error_message(&body),
        ));
    }
    match serde_json::from_str::<Value>(&body) {
        Ok(value) => Ok(voice::extract_completion_text(
            value.get("output").unwrap_or(&value),
        )),
        Err(_) => Ok(body.trim().into()),
    }
}

fn sanitize(text: &str, transport: Transport) -> Option<&str> {
    let text = text.trim().trim_end_matches(['/', '\\']).trim();
    let noise = matches!(
        text,
        "" | "嗯"
            | "啊"
            | "呃"
            | "哦"
            | "噢"
            | "嗯嗯"
            | "啊啊"
            | "the"
            | "um"
            | "uh"
            | "hmm"
            | "mhm"
    ) || (!matches!(transport, Transport::Dashscope | Transport::Live)
        && matches!(text, "呃呃" | "噢噢" | "uh-huh"));
    (!noise).then_some(text)
}

pub(super) async fn finalize(
    app: &AppHandle,
    s: &Settings,
    text: String,
) -> Result<String, String> {
    let source = sanitize(&text, s.transport).ok_or_else(|| s.labels.empty_audio.clone())?;
    if s.polish_enabled && !s.polish_api_key.trim().is_empty() {
        if let Ok(polished) = voice_polish::polish_deepseek_voice_text(
            source.to_owned(),
            s.polish_model.clone(),
            s.polish_api_key.clone(),
            s.polish_style.clone(),
            Some(s.polish_instructions.clone()),
            app.state(),
        )
        .await
        {
            if !polished.trim().is_empty() {
                return Ok(polished.trim().to_owned());
            }
        }
    }
    Ok(source.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_sentences_are_replaced_until_confirmed() {
        let mut text = String::new();
        assert_eq!(merge(&mut text, "测", false), "测");
        assert_eq!(merge(&mut text, "测试", true), "测试");
        assert_eq!(merge(&mut text, " a", false), "测试 a");
        assert_eq!(merge(&mut text, " audio", true), "测试 audio");
        assert_eq!(text, "测试 audio");
    }

    #[test]
    fn compatible_requests_keep_model_specific_fields() {
        let fun = dashscope_payload("fun-asr-flash-2026-06-15", Some("context"), "AA==");
        assert_eq!(fun["sample_rate"], "16000");
        assert_eq!(fun["messages"][0]["role"], "user");
        let qwen = dashscope_payload("qwen3-asr-flash", Some("context"), "AA==");
        assert_eq!(qwen["messages"][0]["content"][0]["text"], "context");
        assert_eq!(
            qwen["messages"][1]["content"][0]["input_audio"]["data"],
            "data:audio/wav;base64,AA=="
        );
        assert!(qwen.get("sample_rate").is_none());
    }

    #[test]
    fn silence_and_known_artifacts_do_not_reach_the_input_target() {
        assert_eq!(sanitize(" 你好/\\ ", Transport::NativeProxy), Some("你好"));
        assert_eq!(sanitize(" uh-huh ", Transport::Openai), None);
        assert_eq!(sanitize("嗯嗯", Transport::Live), None);
        assert_eq!(sanitize(" ", Transport::Dashscope), None);
    }
}
