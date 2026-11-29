use std::{sync::Arc, time::Duration};

use crate::{database::Database, network_proxy::apply_proxy_to_client_builder};

#[derive(Debug, Clone, PartialEq, Eq)]
enum VersionFormat {
    JsonField(&'static str),
    PlainText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VersionSource {
    urls: Vec<String>,
    format: VersionFormat,
}

fn version_source(agent_id: &str) -> Result<VersionSource, String> {
    let package = match agent_id {
        "claude" => "@anthropic-ai/claude-code",
        "codex" => "@openai/codex",
        "opencode" => "opencode-ai",
        "pi" => "@earendil-works/pi-coding-agent",
        "qoder" => {
            return Ok(VersionSource {
                urls: vec![
                    "https://static.qoder.com.cn/qoder-cli-cn/channels/manifest.json".into(),
                ],
                format: VersionFormat::JsonField("latest"),
            })
        }
        "antigravity" => {
            let os = match std::env::consts::OS {
                "windows" => "windows",
                "macos" => "darwin",
                "linux" => "linux",
                _ => return Err("Unsupported platform".into()),
            };
            let arch = match std::env::consts::ARCH {
                "x86_64" => "amd64",
                "aarch64" => "arm64",
                _ => return Err("Unsupported architecture".into()),
            };
            return Ok(VersionSource {
                urls: vec![format!(
                    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/{os}_{arch}.json"
                )],
                format: VersionFormat::JsonField("version"),
            });
        }
        "grok" => {
            return Ok(VersionSource {
                urls: vec![
                    "https://x.ai/cli/stable".into(),
                    "https://storage.googleapis.com/grok-build-public-artifacts/cli/stable".into(),
                ],
                format: VersionFormat::PlainText,
            })
        }
        _ => return Err("Unknown agent".into()),
    };
    Ok(VersionSource {
        urls: vec![format!("https://registry.npmjs.org/{package}/latest")],
        format: VersionFormat::JsonField("version"),
    })
}

fn parse_plain_text_version(raw: &str) -> Result<String, String> {
    raw.lines()
        .next()
        .map(str::trim)
        .filter(|version| !version.is_empty() && version.len() <= 128 && !version.contains('<'))
        .map(str::to_owned)
        .ok_or_else(|| "Invalid version response".into())
}

fn parse_version(value: &serde_json::Value, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|version| !version.is_empty() && version.len() <= 128)
        .map(str::to_owned)
        .ok_or_else(|| "Invalid version response".into())
}

/// 仅请求官方版本元数据，不下载或执行安装程序。
#[tauri::command]
pub async fn check_agent_latest_version(
    agent_id: String,
    database: tauri::State<'_, Arc<Database>>,
) -> Result<String, String> {
    let source = version_source(&agent_id)?;
    let proxy = super::network_proxy::load_resolved_proxy(&database)?;
    let client = apply_proxy_to_client_builder(
        reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent("Krosna version check"),
        &proxy,
    )?
    .build()
    .map_err(|error| error.to_string())?;
    let mut last_error = String::from("Invalid version response");
    for url in source.urls {
        let response = match client
            .get(&url)
            .send()
            .await
            .and_then(|res| res.error_for_status())
        {
            Ok(response) => response,
            Err(error) => {
                last_error = error.to_string();
                continue;
            }
        };
        let parsed = match source.format {
            VersionFormat::JsonField(field) => match response.json::<serde_json::Value>().await {
                Ok(value) => parse_version(&value, field),
                Err(error) => Err(error.to_string()),
            },
            VersionFormat::PlainText => match response.text().await {
                Ok(text) => parse_plain_text_version(&text),
                Err(error) => Err(error.to_string()),
            },
        };
        match parsed {
            Ok(version) => return Ok(version),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_agents_have_https_sources_and_unknown_ids_are_rejected() {
        for agent in super::super::agents::AGENT_DEFINITIONS {
            let source = version_source(agent.id).expect("known agent");
            assert!(!source.urls.is_empty());
            for url in source.urls {
                assert!(url.starts_with("https://"));
            }
        }
        assert!(version_source("https://example.com").is_err());
    }

    #[test]
    fn plain_text_versions_trim_and_reject_html_or_empty() {
        assert_eq!(parse_plain_text_version(" 1.0.92 \n"), Ok("1.0.92".into()));
        assert!(parse_plain_text_version("   ").is_err());
        assert!(parse_plain_text_version("<html>blocked</html>").is_err());
    }

    #[test]
    fn manifests_require_nonempty_string_versions() {
        assert_eq!(
            parse_version(&serde_json::json!({"latest": " 1.2.3 "}), "latest"),
            Ok("1.2.3".into())
        );
        for value in [
            serde_json::json!({}),
            serde_json::json!({"version": 123}),
            serde_json::json!({"version": " "}),
        ] {
            assert!(parse_version(&value, "version").is_err());
        }
    }
}
