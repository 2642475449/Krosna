//! GPUI 原生工作台网络代理配置解析、PTY 环境变量注入与 7 目标连通性测试。
use reqwest::{NoProxy, Proxy, Url};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const DEFAULT_NO_PROXY: &str = "localhost,127.0.0.1,::1";
const TEST_TIMEOUT: Duration = Duration::from_secs(8);

pub(crate) fn https_client(
    settings: &NetworkProxySettings,
    timeout: Duration,
) -> Result<reqwest::blocking::Client, String> {
    https_client_builder(settings, timeout)?
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
}

pub(crate) fn https_client_builder(
    settings: &NetworkProxySettings,
    timeout: Duration,
) -> Result<reqwest::blocking::ClientBuilder, String> {
    let resolved = resolve_proxy(settings)?;
    let mut builder = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .no_proxy();
    if let Some(url) = resolved.https_proxy {
        let proxy = Proxy::https(url).map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy.no_proxy(NoProxy::from_string(&resolved.no_proxy)));
    }
    Ok(builder)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TestTarget {
    GoogleOAuth,
    GitHub,
    OpenAI,
    Claude,
    Gemini,
    Glm,
    Qwen,
}

impl TestTarget {
    pub const ALL: [Self; 7] = [
        Self::GoogleOAuth,
        Self::GitHub,
        Self::OpenAI,
        Self::Claude,
        Self::Gemini,
        Self::Glm,
        Self::Qwen,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::GoogleOAuth => "googleOAuth",
            Self::GitHub => "github",
            Self::OpenAI => "openai",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::Glm => "glm",
            Self::Qwen => "qwen",
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Self::GoogleOAuth => "https://oauth2.googleapis.com/token",
            Self::GitHub => "https://api.github.com",
            Self::OpenAI => "https://api.openai.com/v1/models",
            Self::Claude => "https://api.anthropic.com/v1/messages",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/models",
            Self::Glm => "https://open.bigmodel.cn/api/paas/v4",
            Self::Qwen => {
                "https://dashscope.aliyuncs.com/api/v1/services/aigc/text-generation/generation"
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NetworkProxySettings {
    pub mode: String,
    pub custom_proxy_url: String,
    pub no_proxy: String,
}

impl Default for NetworkProxySettings {
    fn default() -> Self {
        Self {
            mode: "system".into(),
            custom_proxy_url: String::new(),
            no_proxy: DEFAULT_NO_PROXY.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProxy {
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub no_proxy: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub success: bool,
    pub latency_ms: u64,
    pub error: Option<String>,
}

pub fn normalize_no_proxy(value: &str) -> String {
    let mut entries: Vec<String> = value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    for required in ["localhost", "127.0.0.1", "::1"] {
        if !entries.iter().any(|e| e == required) {
            entries.push(required.into());
        }
    }
    entries.join(",")
}

pub fn normalize_settings(settings: &NetworkProxySettings) -> NetworkProxySettings {
    NetworkProxySettings {
        mode: match settings.mode.trim() {
            "disabled" => "disabled",
            "custom" => "custom",
            _ => "system",
        }
        .into(),
        custom_proxy_url: settings.custom_proxy_url.trim().to_string(),
        no_proxy: normalize_no_proxy(&settings.no_proxy),
    }
}

fn normalize_proxy_url(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("请输入代理地址".into());
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url = Url::parse(&candidate).map_err(|e| format!("代理地址无效: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("仅支持 HTTP 和 HTTPS 代理".into());
    }
    if url.host_str().is_none() {
        return Err("代理地址缺少主机名".into());
    }
    Ok(url.to_string().trim_end_matches('/').to_string())
}

fn parse_windows_proxy_server(raw: &str) -> (Option<String>, Option<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if !trimmed.contains('=') {
        let parsed = normalize_proxy_url(trimmed).ok();
        return (parsed.clone(), parsed);
    }
    let mut http = None;
    let mut https = None;
    for part in trimmed.split(';') {
        if let Some((scheme, addr)) = part.split_once('=') {
            let s = scheme.trim().to_ascii_lowercase();
            let a = addr.trim();
            if s == "http" {
                http = normalize_proxy_url(a).ok();
            } else if s == "https" {
                https = normalize_proxy_url(a).ok();
            }
        }
    }
    if https.is_none() {
        https = http.clone();
    }
    if http.is_none() {
        http = https.clone();
    }
    (http, https)
}

#[cfg(target_os = "windows")]
fn read_windows_system_proxy() -> (Option<String>, Option<String>) {
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;

    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut u8,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let enable_name = wide("ProxyEnable");
    let mut enabled: u32 = 0;
    let mut enabled_len: u32 = std::mem::size_of::<u32>() as u32;
    // SAFETY: 传入栈上对齐的 u32 缓冲区与以 NUL 结尾的 UTF-16 路径。
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            enable_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut enabled as *mut u32).cast::<u8>(),
            &mut enabled_len,
        )
    };
    if rc != 0 || enabled == 0 {
        return (None, None);
    }

    let server_name = wide("ProxyServer");
    let mut buf = vec![0u16; 512];
    let mut byte_len: u32 = (buf.len() * 2) as u32;
    // SAFETY: 缓冲区大小与 byte_len 匹配，仅读取当前用户代理配置。
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            server_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast::<u8>(),
            &mut byte_len,
        )
    };
    if rc != 0 || byte_len < 2 {
        return (None, None);
    }
    let words = (byte_len as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..words])
        .trim_end_matches('\0')
        .to_string();
    parse_windows_proxy_server(&text)
}

#[cfg(not(target_os = "windows"))]
fn read_windows_system_proxy() -> (Option<String>, Option<String>) {
    (None, None)
}

fn read_env_proxy() -> (Option<String>, Option<String>) {
    let http = std::env::var("HTTP_PROXY")
        .or_else(|_| std::env::var("http_proxy"))
        .ok()
        .and_then(|v| normalize_proxy_url(&v).ok());
    let https = std::env::var("HTTPS_PROXY")
        .or_else(|_| std::env::var("https_proxy"))
        .ok()
        .and_then(|v| normalize_proxy_url(&v).ok());
    (http, https)
}

pub fn resolve_proxy(settings: &NetworkProxySettings) -> Result<ResolvedProxy, String> {
    let s = normalize_settings(settings);
    match s.mode.as_str() {
        "disabled" => Ok(ResolvedProxy {
            http_proxy: None,
            https_proxy: None,
            no_proxy: s.no_proxy,
        }),
        "custom" => {
            let url = normalize_proxy_url(&s.custom_proxy_url)?;
            Ok(ResolvedProxy {
                http_proxy: Some(url.clone()),
                https_proxy: Some(url),
                no_proxy: s.no_proxy,
            })
        }
        _ => {
            let (mut http, mut https) = read_windows_system_proxy();
            if http.is_none() && https.is_none() {
                let (eh, ehs) = read_env_proxy();
                http = eh;
                https = ehs;
            }
            Ok(ResolvedProxy {
                http_proxy: http,
                https_proxy: https,
                no_proxy: s.no_proxy,
            })
        }
    }
}

pub(crate) type ResolvedNetworkProxy = ResolvedProxy;

pub(crate) fn apply_proxy_to_command(cmd: &mut std::process::Command, proxy: &ResolvedProxy) {
    for (key, value) in [
        ("HTTP_PROXY", proxy.http_proxy.as_ref()),
        ("HTTPS_PROXY", proxy.https_proxy.as_ref()),
        (
            "ALL_PROXY",
            proxy.https_proxy.as_ref().or(proxy.http_proxy.as_ref()),
        ),
        ("NO_PROXY", Some(&proxy.no_proxy)),
    ] {
        if let Some(value) = value {
            cmd.env(key, value).env(key.to_ascii_lowercase(), value);
        } else {
            cmd.env_remove(key).env_remove(key.to_ascii_lowercase());
        }
    }
}

pub fn apply_to_pty_command(
    cmd: &mut portable_pty::CommandBuilder,
    settings: &NetworkProxySettings,
) {
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        cmd.env_remove(key);
    }
    let Ok(resolved) = resolve_proxy(settings) else {
        return;
    };
    if let Some(v) = resolved.http_proxy.as_deref() {
        cmd.env("HTTP_PROXY", v);
        cmd.env("http_proxy", v);
    }
    if let Some(v) = resolved.https_proxy.as_deref() {
        cmd.env("HTTPS_PROXY", v);
        cmd.env("https_proxy", v);
    }
    if let Some(v) = resolved
        .https_proxy
        .as_deref()
        .or(resolved.http_proxy.as_deref())
    {
        cmd.env("ALL_PROXY", v);
        cmd.env("all_proxy", v);
    }
    cmd.env("NO_PROXY", &resolved.no_proxy);
    cmd.env("no_proxy", &resolved.no_proxy);
}

pub fn run_connectivity_test(target: TestTarget, settings: &NetworkProxySettings) -> TestResult {
    let resolved = match resolve_proxy(settings) {
        Ok(r) => r,
        Err(e) => {
            return TestResult {
                success: false,
                latency_ms: 0,
                error: Some(e),
            }
        }
    };
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(TEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(3))
        .no_proxy();
    let no_proxy = NoProxy::from_string(&resolved.no_proxy);
    if let Some(v) = resolved.http_proxy.as_deref() {
        match Proxy::http(v) {
            Ok(p) => builder = builder.proxy(p.no_proxy(no_proxy.clone())),
            Err(e) => {
                return TestResult {
                    success: false,
                    latency_ms: 0,
                    error: Some(format!("HTTP 代理无效: {e}")),
                }
            }
        }
    }
    if let Some(v) = resolved.https_proxy.as_deref() {
        match Proxy::https(v) {
            Ok(p) => builder = builder.proxy(p.no_proxy(no_proxy)),
            Err(e) => {
                return TestResult {
                    success: false,
                    latency_ms: 0,
                    error: Some(format!("HTTPS 代理无效: {e}")),
                }
            }
        }
    }
    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => {
            return TestResult {
                success: false,
                latency_ms: 0,
                error: Some(format!("创建测试客户端失败: {e}")),
            }
        }
    };

    let started = Instant::now();
    match client
        .get(target.url())
        .header(reqwest::header::USER_AGENT, "Krosna network diagnostics")
        .send()
    {
        Ok(_resp) => TestResult {
            success: true,
            latency_ms: started.elapsed().as_millis() as u64,
            error: None,
        },
        Err(e) => TestResult {
            success: false,
            latency_ms: started.elapsed().as_millis() as u64,
            error: Some(e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_no_proxy_and_proxy_urls() {
        assert_eq!(
            normalize_no_proxy("example.com, localhost"),
            "example.com,localhost,127.0.0.1,::1"
        );
        assert_eq!(
            normalize_proxy_url("127.0.0.1:7897").as_deref(),
            Ok("http://127.0.0.1:7897")
        );
        assert!(normalize_proxy_url("").is_err());
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7891"),
            (
                Some("http://127.0.0.1:7890".into()),
                Some("http://127.0.0.1:7891".into())
            )
        );
    }

    #[test]
    fn all_seven_targets_have_https_urls() {
        assert_eq!(TestTarget::ALL.len(), 7);
        for target in TestTarget::ALL {
            assert!(target.url().starts_with("https://"));
        }
    }
}
