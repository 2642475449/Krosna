use std::{sync::Arc, time::Duration};

use crate::{database::Database, network_proxy::apply_proxy_to_client_builder};

include!("agent_versions_core.rs");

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
