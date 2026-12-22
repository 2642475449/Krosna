use super::{Config, ResultCode};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::{future::Future, io::Read, time::Duration};
include!("../../../../../src-tauri/src/commands/voice_polish_core.rs");

pub(super) fn client(proxy: &crate::network_proxy::ResolvedProxy) -> ResultCode<Client> {
    let mut b = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    for (https, url) in [(false, &proxy.http_proxy), (true, &proxy.https_proxy)] {
        if let Some(url) = url {
            let p = if https {
                reqwest::Proxy::https(url)
            } else {
                reqwest::Proxy::http(url)
            }
            .map_err(|_| "networkError")?;
            b = b.proxy(p.no_proxy(reqwest::NoProxy::from_string(&proxy.no_proxy)));
        }
    }
    b.build().map_err(|_| "networkError")
}
fn response(req: RequestBuilder) -> ResultCode<Value> {
    let r = req.send().map_err(|_| "networkError")?;
    let status = r.status().as_u16();
    parse_response(status, r)
}
fn parse_response(status: u16, r: impl Read) -> ResultCode<Value> {
    if !(200..300).contains(&status) {
        return Err(match status {
            400 => {
                let v: Value =
                    serde_json::from_reader(r.take(2_000_000)).map_err(|_| "testError")?;
                if v["code"] == "CLIENT_ERROR" && v["message"] == "ASR_RESPONSE_HAVE_NO_WORDS" {
                    "emptyAudio"
                } else {
                    "testError"
                }
            }
            401 | 403 => "testFailed",
            429 => "rate",
            _ => "testError",
        });
    }
    let v: Value = serde_json::from_reader(r.take(2_000_000)).map_err(|_| "testError")?;
    if v.get("error").is_some() || v.get("code").is_some() {
        return Err("testError");
    }
    Ok(v)
}
fn wav(samples: &[u8]) -> Vec<u8> {
    let n = samples.len() as u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + n).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(16000u32.to_le_bytes());
    out.extend(32000u32.to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(n.to_le_bytes());
    out.extend(samples);
    out
}
pub(super) fn openai_url(base: &str) -> ResultCode<String> {
    let base = base.trim().trim_end_matches('/');
    let base = if base.is_empty() {
        "https://api.openai.com/v1"
    } else {
        base
    };
    let u = url::Url::parse(base).map_err(|_| "badUrl")?;
    if !(u.scheme() == "https"
        || u.scheme() == "http"
            && matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
        || u.query().is_some()
        || u.fragment().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("badUrl");
    }
    Ok(if base.ends_with("/audio/transcriptions") {
        base.to_owned()
    } else {
        format!("{base}/audio/transcriptions")
    })
}
fn request(c: &Config, key: &str, client: &Client, audio: &[u8]) -> ResultCode<RequestBuilder> {
    let model = c.model();
    let lang = c.lang();
    let data = wav(audio);
    if c.provider == 2 {
        let boundary = format!(
            "krosna{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut body = Vec::new();
        for (name, text) in [
            ("model", model),
            ("response_format", "json"),
            ("prompt", c.context()),
        ] {
            if !text.is_empty() {
                body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{text}\r\n").bytes())
            }
        }
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").bytes());
        body.extend(data);
        body.extend(format!("\r\n--{boundary}--\r\n").bytes());
        return Ok(client
            .post(openai_url(&c.base)?)
            .bearer_auth(key)
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body));
    }
    let data = format!("data:audio/wav;base64,{}", STANDARD.encode(data));
    if c.provider == 0 {
        let r = if c.api {
            client
                .post("https://api.xiaomimimo.com/v1/chat/completions")
                .header("api-key", key)
        } else {
            client
                .post("https://token-plan-cn.xiaomimimo.com/v1/chat/completions")
                .bearer_auth(key)
        };
        return Ok(r.json(&json!({"model":model,"messages":[{"role":"user","content":[{"type":"input_audio","input_audio":{"data":data}}]}],"asr_options":{"language":lang}})));
    }
    let host = ["dashscope", "dashscope-intl", "dashscope-us"][c.region];
    let mut messages = vec![];
    let mut params = json!({"asr_options":{"enable_itn":false}});
    if model.starts_with("fun-asr") {
        params["format"] = json!("wav");
        params["sample_rate"] = json!("16000");
    } else if lang != "auto" {
        messages.push(json!({"role":"system","content":[{"text":c.context()}]}))
    }
    messages.push(json!({"role":"user","content":[{"audio":data}]}));
    Ok(client
        .post(format!(
            "https://{host}.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation"
        ))
        .bearer_auth(key)
        .json(&json!({"model":model,"input":{"messages":messages},"parameters":params})))
}
pub(super) fn recognize(
    c: &Config,
    key: &str,
    client: &Client,
    audio: &[u8],
    test: bool,
) -> ResultCode<String> {
    recognition_text(c, response(request(c, key, client, audio)?), test)
}
fn recognition_text(c: &Config, result: ResultCode<Value>, test: bool) -> ResultCode<String> {
    let fun_flash = c.provider == 1 && c.model().starts_with("fun-asr-flash");
    // Fun-ASR Flash 对连接测试使用的静音 WAV 返回无词错误，实际录音仍提示未识别到语音。
    let v = match result {
        Err("emptyAudio") if test && fun_flash => return Ok(String::new()),
        other => other?,
    };
    let p = match c.provider {
        0 => "/choices/0/message/content",
        1 if fun_flash && v.pointer("/output/sentence/text").is_some() => "/output/sentence/text",
        1 => "/output/choices/0/message/content",
        _ => "/text",
    };
    let value = v.pointer(p).ok_or("testError")?;
    let text = if let Some(a) = value.as_array() {
        a.iter().filter_map(|v| v["text"].as_str()).collect()
    } else {
        value.as_str().ok_or("testError")?.to_owned()
    };
    let text = text.trim().to_owned();
    if text.is_empty() && !test {
        Err("emptyAudio")
    } else {
        Ok(text)
    }
}
pub(super) fn polish(c: &Config, key: &str, client: &Client, source: &str) -> ResultCode<String> {
    let model = super::POLISH[c.polish_model];
    if source.chars().count() > MAX_SOURCE_CHARS || !is_allowed_polish_model(model) {
        return Err("polishFail");
    }
    // 请求运行在录音工作线程；立即就绪的 Future 复用原版审核流程。
    let mut f = std::pin::pin!(polish_with_review(
        source,
        model,
        super::STYLES[c.style],
        &c.instructions,
        |payload| {
            let result = response(
                client
                    .post(DEEPSEEK_POLISH_ENDPOINT)
                    .bearer_auth(key)
                    .json(&payload),
            )
            .and_then(|v| completion_text(&v).map(str::to_owned).ok_or("polishFail"));
            std::future::ready(result.map_err(str::to_owned))
        }
    ));
    match f
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(Ok(s)) => Ok(s),
        _ => Err("polishFail"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fun_flash_sentence_and_silent_probe() {
        let mut c = Config {
            provider: 1,
            model_index: 3,
            ..Default::default()
        };
        let v = json!({"output":{"sentence":{"text":"你好"}}});
        assert_eq!(recognition_text(&c, Ok(v), false).as_deref(), Ok("你好"));
        let silent = || {
            parse_response(
                400,
                &br#"{"code":"CLIENT_ERROR","message":"ASR_RESPONSE_HAVE_NO_WORDS"}"#[..],
            )
        };
        assert_eq!(recognition_text(&c, silent(), true), Ok(String::new()));
        assert_eq!(recognition_text(&c, silent(), false), Err("emptyAudio"));
        assert_eq!(
            recognition_text(&c, parse_response(401, &b""[..]), true),
            Err("testFailed")
        );
        assert_eq!(
            recognition_text(&c, parse_response(400, &b"{}"[..]), true),
            Err("testError")
        );
        c.model_index = 2;
        assert!(recognition_text(&c, silent(), true).is_err());
    }
    #[test]
    fn requests_and_loopback() -> std::result::Result<(), Box<dyn std::error::Error>> {
        use std::{io::Write, net::TcpListener};
        let client = Client::builder().no_proxy().build()?;
        let mut c = Config::default();
        let r = request(&c, "fake", &client, &[0; 320])?.build()?;
        assert!(r.headers().contains_key("authorization"));
        c.api = true;
        assert!(request(&c, "fake", &client, &[])?
            .build()?
            .headers()
            .contains_key("api-key"));
        c.provider = 1;
        c.region = 1;
        c.model_index = 2;
        let r = request(&c, "fake", &client, &[])?.build()?;
        assert_eq!(r.url().host_str(), Some("dashscope-intl.aliyuncs.com"));
        let server = TcpListener::bind("127.0.0.1:0")?;
        c.provider = 2;
        c.model_index = 0;
        c.base = format!("http://{}/v1", server.local_addr()?);
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().expect("loopback");
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .expect("timeout");
            let mut data = vec![];
            while !data.ends_with(b"--\r\n") {
                let mut buf = [0; 4096];
                let n = stream.read(&mut buf).expect("read");
                assert!(n > 0);
                data.extend(&buf[..n]);
            }
            let s = String::from_utf8_lossy(&data);
            assert!(
                s.starts_with("POST /v1/audio/transcriptions ")
                    && s.contains("RIFF")
                    && s.contains("gpt-4o-transcribe")
            );
            stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{\"text\":\"voice ok\"}").expect("write");
        });
        assert_eq!(
            recognize(&c, "fake", &client, &[0; 320], false)?,
            "voice ok"
        );
        worker.join().expect("worker");
        assert!(openai_url("http://example.org").is_err());
        Ok(())
    }
}
