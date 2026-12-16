use super::{
    asr::{self, Caption, Live},
    capture::{self, Failure, Packet},
    Action, Settings, Transport, VoicePhase, Worker,
};
use std::{future::Future, time::Duration};
use tauri::AppHandle;
use tokio::{
    sync::mpsc,
    time::{self, Instant},
};

type Controls = mpsc::UnboundedReceiver<Action>;

#[derive(Debug, PartialEq)]
enum Decision {
    Ignore,
    Stop,
    Cancel,
}

fn decision(action: Action, phase: VoicePhase) -> Decision {
    match (action, phase) {
        (Action::Release | Action::Toggle, VoicePhase::Recording) => Decision::Stop,
        (Action::Release, VoicePhase::RequestingPermission)
        | (Action::Cancel | Action::Toggle, _) => Decision::Cancel,
        _ => Decision::Ignore,
    }
}

// 放开按键、取消和超时都会直接丢弃尚未完成的请求，晚到的识别结果没有回填路径。
async fn interruptible<T>(
    controls: &mut Controls,
    phase: VoicePhase,
    limit: Duration,
    timeout: &str,
    task: impl Future<Output = Result<T, String>>,
) -> Result<Option<T>, String> {
    let timed = time::timeout(limit, task);
    tokio::pin!(timed);
    loop {
        tokio::select! {
            biased;
            action = controls.recv() => {
                let Some(action) = action else { return Ok(None); };
                if decision(action, phase) == Decision::Cancel { return Ok(None); }
            }
            result = &mut timed => return result.map_err(|_| timeout.to_owned())?.map(Some),
        }
    }
}

fn device_error(settings: &Settings, reason: Failure) -> String {
    match reason {
        Failure::Permission => &settings.labels.permission_denied,
        Failure::NoDevice => &settings.labels.no_microphone,
        Failure::Unavailable => &settings.labels.not_supported,
    }
    .clone()
}

async fn open(
    app: &AppHandle,
    settings: &Settings,
) -> Result<(Option<Live>, mpsc::Receiver<Packet>), String> {
    let live = if settings.transport == Transport::Live {
        Some(Live::start(app, settings).await?)
    } else {
        None
    };
    let mut audio = capture::start().map_err(|e| device_error(settings, e))?;
    match audio.recv().await {
        Some(Packet::Ready) => Ok((live, audio)),
        Some(Packet::Error(reason)) => Err(device_error(settings, reason)),
        _ => Err(settings.labels.not_supported.clone()),
    }
}

async fn next_caption(live: &mut Option<Live>, error: &str) -> Result<Caption, String> {
    match live {
        Some(stream) => stream.next(error).await,
        None => std::future::pending().await,
    }
}

pub(super) async fn run(
    app: &AppHandle,
    worker: &Worker,
    settings: &Settings,
    controls: &mut Controls,
) -> Result<Option<String>, String> {
    if settings.api_key.trim().is_empty() {
        return Err(settings.labels.no_api_key.clone());
    }
    worker.show(app, VoicePhase::RequestingPermission, 0, 0., "", "");
    let Some((mut live, audio)) = interruptible(
        controls,
        VoicePhase::RequestingPermission,
        Duration::from_secs(20),
        &settings.labels.startup_timeout,
        open(app, settings),
    )
    .await?
    else {
        return Ok(None);
    };

    let Some(Recording {
        wave,
        caption,
        elapsed,
        final_live,
    }) = record(
        settings,
        controls,
        audio,
        &mut live,
        |elapsed, level, caption| {
            worker.show(app, VoicePhase::Recording, elapsed, level, caption, "");
        },
    )
    .await?
    else {
        return Ok(None);
    };
    worker.show(app, VoicePhase::Transcribing, elapsed, 0., &caption, "");
    interruptible(
        controls,
        VoicePhase::Transcribing,
        Duration::from_secs(120),
        &settings.labels.timeout,
        async {
            let text = if let Some(text) = final_live {
                text
            } else if let Some(stream) = live.as_mut() {
                if !wave.is_empty() {
                    stream.send(wave)?;
                }
                stream.finish()?;
                loop {
                    match stream.next(&settings.labels.network_error).await? {
                        Caption::Partial(text) => {
                            worker.show(app, VoicePhase::Transcribing, elapsed, 0., &text, "")
                        }
                        Caption::Final(text) => break text,
                    }
                }
            } else {
                asr::transcribe(app, settings, &wave).await?
            };
            asr::finalize(app, settings, text).await
        },
    )
    .await
}

#[derive(Default)]
struct Recording {
    wave: Vec<u8>,
    caption: String,
    elapsed: u64,
    final_live: Option<String>,
}

// 这里独占接收端。无论停止、取消还是网络报错，返回时都通知采集线程释放设备。
async fn record(
    settings: &Settings,
    controls: &mut Controls,
    mut audio: mpsc::Receiver<Packet>,
    live: &mut Option<Live>,
    mut meter: impl FnMut(u64, f32, &str),
) -> Result<Option<Recording>, String> {
    let mut result = Recording::default();
    let mut level = 0f32;
    let mut received = 0;
    let started = Instant::now();
    let mut tick = time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let deadline = started + Duration::from_secs(60);
    meter(0, 0., "");
    loop {
        tokio::select! {
            biased;
            action = controls.recv() => match decision(action.unwrap_or(Action::Cancel), VoicePhase::Recording) {
                Decision::Cancel => return Ok(None),
                Decision::Stop => break,
                Decision::Ignore => {}
            },
            _ = time::sleep_until(deadline) => break,
            _ = tick.tick() => {
                meter(started.elapsed().as_millis() as u64, level, &result.caption);
                level = 0.;
            }
            event = next_caption(live, &settings.labels.network_error) => match event? {
                Caption::Partial(text) => result.caption = text,
                Caption::Final(text) => { result.final_live = Some(text); break; }
            },
            packet = audio.recv() => match packet {
                Some(Packet::Audio(pcm)) => {
                    let bytes = &pcm[..pcm.len().min(capture::MAX_BYTES - received)];
                    level = level.max(capture::level(bytes));
                    received += bytes.len();
                    result.wave.extend_from_slice(bytes);
                    if let Some(stream) = live.as_ref() {
                        if result.wave.len() >= capture::BYTES_PER_SECOND / 5 {
                            stream.send(std::mem::take(&mut result.wave))?;
                        }
                    }
                    if received == capture::MAX_BYTES { break; }
                }
                Some(Packet::Error(reason)) => return Err(device_error(settings, reason)),
                _ => return Err(settings.labels.not_supported.clone()),
            },
        }
    }
    result.elapsed = started.elapsed().as_millis() as u64;
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Settings {
        serde_json::from_value(serde_json::json!({
            "apiKey":"", "authMode":"token-plan", "model":"mimo-v2.5-asr", "region":"beijing",
            "baseUrl":"", "languageContext":null, "transport":"native-proxy", "polishEnabled":false,
            "polishModel":"", "polishApiKey":"", "polishInstructions":"", "polishStyle":"paragraphs",
            "inputTarget":"terminal",
            "labels":{"startupTimeout":"wait","transcribing":"live","compactTranscribing":"busy",
                "errorTooltip":"error","permissionDenied":"denied","noMicrophone":"device",
                "noApiKey":"key","notSupported":"unsupported","networkError":"network",
                "timeout":"timeout","emptyAudio":"empty","systemInputFailed":"failed",
                "inputFocusChanged":"focus","inputUnconfirmed":"unknown"},
            "theme":{"background":1,"foreground":2,"border":3,"error":4,"primary":5,"reducedMotion":true}
        })).expect("valid worker settings")
    }

    #[test]
    fn frame_preserves_theme_and_limits_only_the_caption() {
        let settings = fixture();
        let original = "字\n📝".repeat(200);
        let (phase, frame) = settings.frame(VoicePhase::Recording, 100, 2., &original, "");
        assert_eq!(phase, "recording");
        assert_eq!(frame.accent, 4);
        assert_eq!(frame.live_text.chars().count(), 256);
        assert!(!frame.live_text.contains('\n'));
        assert_eq!(frame.level, 1.);
        assert_eq!(original.chars().count(), 600);
        let (_, frame) = settings.frame(VoicePhase::Transcribing, 0, 0., "", "");
        assert_eq!(frame.status, "busy");
        assert_eq!(frame.accent, 5);
        let (_, frame) = settings.frame(VoicePhase::Error, 0, 0., "", "");
        assert_eq!(frame.status, "error");
    }

    #[test]
    fn synthetic_audio_is_kept_on_release_and_discarded_on_cancel() {
        tauri::async_runtime::block_on(async {
            for action in [Action::Release, Action::Toggle, Action::Cancel] {
                let (keys, mut controls) = mpsc::unbounded_channel();
                let (input, rx) = mpsc::channel(2);
                let pcm = [0, 64, 0, 192].repeat(320);
                assert!(input.try_send(Packet::Audio(pcm.clone())).is_ok());
                let result = time::timeout(
                    Duration::from_secs(2),
                    record(&fixture(), &mut controls, rx, &mut None, |_, level, _| {
                        if level > 0. {
                            assert_eq!(level, 0.5);
                            let _ = keys.send(action);
                        }
                    }),
                )
                .await
                .expect("received a meter tick")
                .expect("capture completed");
                assert!(input.is_closed());
                if action == Action::Cancel {
                    assert!(result.is_none());
                } else {
                    assert_eq!(result.expect("has audio").wave, pcm);
                }
            }
        });
    }

    #[test]
    fn capture_failure_never_returns_a_partial_recording() {
        tauri::async_runtime::block_on(async {
            let (_keys, mut controls) = mpsc::unbounded_channel();
            let (input, audio) = mpsc::channel(2);
            assert!(input.try_send(Packet::Audio(vec![0; 320])).is_ok());
            assert!(input.try_send(Packet::Error(Failure::NoDevice)).is_ok());
            let result = record(&fixture(), &mut controls, audio, &mut None, |_, _, _| {}).await;
            assert!(matches!(result, Err(error) if error == "device"));
            assert!(input.is_closed());
        });
    }

    #[test]
    fn hold_release_toggle_and_escape_are_phase_aware() {
        use VoicePhase::*;
        assert_eq!(
            decision(Action::Release, RequestingPermission),
            Decision::Cancel
        );
        assert_eq!(decision(Action::Press, Recording), Decision::Ignore);
        assert_eq!(decision(Action::Release, Recording), Decision::Stop);
        assert_eq!(decision(Action::Toggle, Recording), Decision::Stop);
        assert_eq!(decision(Action::Toggle, Transcribing), Decision::Cancel);
        assert_eq!(decision(Action::Release, Transcribing), Decision::Ignore);
        for phase in [RequestingPermission, Recording, Transcribing] {
            assert_eq!(decision(Action::Cancel, phase), Decision::Cancel);
        }
    }

    #[test]
    fn cancellation_wins_over_a_late_transcription() {
        tauri::async_runtime::block_on(async {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let _ = tx.send(Action::Cancel);
            let late = interruptible(
                &mut rx,
                VoicePhase::Transcribing,
                Duration::from_secs(1),
                "timeout",
                async { Ok("late") },
            )
            .await;
            assert_eq!(late, Ok(None));
            let _ = tx.send(Action::Release);
            let next = interruptible(
                &mut rx,
                VoicePhase::Transcribing,
                Duration::from_secs(1),
                "timeout",
                async { Ok("next") },
            )
            .await;
            assert_eq!(next, Ok(Some("next")));
        });
    }
}
