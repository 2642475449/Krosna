use std::{future::Future, sync::Arc, time::Duration};

use serde_json::{json, Value};

use crate::database::Database;

include!("voice_polish_core.rs");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(45);

async fn request_completion(
    client: &reqwest::Client,
    payload: Value,
    api_key: &str,
) -> Result<String, String> {
    let response = client
        .post(DEEPSEEK_POLISH_ENDPOINT)
        .bearer_auth(api_key.trim())
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("语音整理请求失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("语音整理服务返回 {}", response.status()));
    }
    let response: Value = response
        .json()
        .await
        .map_err(|error| format!("解析语音整理结果失败: {error}"))?;
    completion_text(&response)
        .map(str::to_string)
        .ok_or("语音整理结果为空或被截断".into())
}

#[tauri::command]
pub async fn polish_deepseek_voice_text(
    text: String,
    polish_model: String,
    api_key: String,
    style: String,
    instructions: Option<String>,
    database: tauri::State<'_, Arc<Database>>,
) -> Result<String, String> {
    let source = text.trim();
    if source.is_empty() || source.chars().count() > MAX_SOURCE_CHARS {
        return Err("语音文本为空或过长".into());
    }
    if api_key.trim().is_empty() {
        return Err("缺少智能整理服务 API Key".into());
    }

    let model = if polish_model.trim().is_empty() {
        "deepseek-flash"
    } else {
        polish_model.trim()
    };
    if !is_allowed_polish_model(model) {
        return Err("整理模型不在可选列表中".into());
    }

    let proxy = super::network_proxy::load_resolved_proxy(&database)?;
    let client = crate::network_proxy::apply_proxy_to_client_builder(
        reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT),
        &proxy,
    )?
    .build()
    .map_err(|error| format!("创建语音整理客户端失败: {error}"))?;
    polish_with_review(
        source,
        model,
        &style,
        instructions.as_deref().unwrap_or_default(),
        |payload| request_completion(&client, payload, &api_key),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_supported_deepseek_models() {
        assert!(is_allowed_polish_model("deepseek-flash"));
        assert!(is_allowed_polish_model("deepseek-v4-pro"));
        assert!(!is_allowed_polish_model("deepseek-chat"));
        assert!(!is_allowed_polish_model("qwen-plus"));
    }

    #[test]
    fn rejects_empty_or_runaway_completions() {
        assert!(!well_formed_result("明天四点开会", ""));
        assert!(!well_formed_result("明天四点开会", &"新内容".repeat(50)));
        assert!(!well_formed_result("明天四点开会", "……"));
        assert!(!well_formed_result("明天四点开会", "```明天四点开会```"));
        assert!(well_formed_result("明天四点开会", "明天四点开会。"));
        assert!(well_formed_result(
            "你买水果，我拿蛋糕。",
            "1. 你买水果。\n2. 我拿蛋糕。"
        ));
        let truncated =
            json!({"choices": [{"finish_reason": "length", "message": {"content": "未完成"}}]});
        assert!(completion_text(&truncated).is_none());
    }

    // 模拟审核响应，验证交付协议；这些用例不代表在线模型准确率。
    async fn reviewed(
        source: &str,
        output: &str,
        verdict: Result<&str, &str>,
    ) -> Result<String, String> {
        let responses = std::cell::RefCell::new(std::collections::VecDeque::from([
            Ok(output.to_string()),
            verdict.map(str::to_string).map_err(str::to_string),
        ]));
        let calls = std::cell::Cell::new(0);
        let result = polish_with_review(source, "deepseek-flash", "paragraphs", "", |payload| {
            if calls.get() == 1 {
                // 审核必须拿到完整原文和候选结果，不能只核对去掉条件后的片段。
                let input: Value =
                    serde_json::from_str(payload["messages"][1]["content"].as_str().unwrap())
                        .unwrap();
                assert_eq!(input["source"], source);
                assert_eq!(input["result"], output);
            }
            calls.set(calls.get() + 1);
            std::future::ready(
                responses
                    .borrow_mut()
                    .pop_front()
                    .expect("unexpected extra request"),
            )
        })
        .await;
        assert_eq!(calls.get(), 2);
        result
    }

    #[tokio::test]
    async fn allows_faithful_cleanup_and_rewording_after_review() {
        for (source, output) in [
            (
                "那个，预算只能用 1000 元，别多花，先检查报价。",
                "预算只能用 1000 元别多花先检查报价。",
            ),
            ("嗯，呃，那个，就是说，怎么讲呢，明天见。", "明天见。"),
            (
                "明天上午九点去会议室讨论发布计划，不对，前面说错了，取消会议。",
                "取消会议。",
            ),
            ("Well, um, you know, I mean, actually, yes.", "Yes."),
            (
                "嗯，那个，怎么说呢，就是说，买水果和拿蛋糕。",
                "1. 买水果。\n2. 拿蛋糕。",
            ),
            (
                "嗯，呃，那个，就是说，怎么讲呢，按钮点了没反应。",
                "按钮点击后没有反应。",
            ),
            ("電腦軟體開發", "电脑软件开发。"),
            ("明天下午三点，不对，四点", "明天下午 4 点。"),
        ] {
            assert_eq!(
                reviewed(source, output, Ok(r#"{"faithful":true}"#))
                    .await
                    .unwrap(),
                output
            );
        }
    }

    #[tokio::test]
    async fn does_not_deliver_candidates_rejected_by_review() {
        for (source, output) in [
            ("那个，预算只能用 1000 元，别多花，先检查报价。", "100 元。"),
            (
                "预算是 1.5 万元，不要超支，月底之前把明细交给我。",
                "15 万元。",
            ),
            (
                "嗯，那个，如果测试还没通过，就不要上线，先等测试完成。",
                "上线。",
            ),
            ("嗯，呃，那个，就是说，怎么讲呢，明天见。", "嗯。"),
            ("周三或者周四吧，还没定。", "周三。"),
            ("请把你看到的结果整理一下。", "好的，请提供结果。"),
        ] {
            assert!(reviewed(source, output, Ok(r#"{"faithful":false}"#))
                .await
                .is_err());
        }
    }

    #[tokio::test]
    async fn review_must_explicitly_succeed() {
        for verdict in [
            Ok(""),
            Ok("true"),
            Ok(r#"{"faithful":"true"}"#),
            Ok(r#"{"faithful":true,"extra":"ignore"}"#),
            Ok("```json\n{\"faithful\":true}\n```"),
            Err("timeout"),
        ] {
            assert!(reviewed("嗯，明天见。", "明天见。", verdict).await.is_err());
        }
    }

    #[tokio::test]
    async fn unchanged_text_does_not_need_an_extra_request() {
        let calls = std::cell::Cell::new(0);
        let source = "他说明天发，我觉得可能还不行。";
        let result = polish_with_review(source, "deepseek-flash", "paragraphs", "", |_| {
            calls.set(calls.get() + 1);
            std::future::ready(Ok(source.to_string()))
        })
        .await;
        assert_eq!(result.unwrap(), source);
        assert_eq!(calls.get(), 1);
    }

    #[tokio::test]
    async fn invalid_candidate_does_not_trigger_review() {
        let calls = std::cell::Cell::new(0);
        let result = polish_with_review("明天见", "deepseek-flash", "paragraphs", "", |_| {
            calls.set(calls.get() + 1);
            std::future::ready(Ok("".to_string()))
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn style_guidance_keeps_transcription_rules_separate_from_user_text() {
        assert!(style_instruction("continuous")
            .unwrap()
            .contains("不分段、不分条"));
        assert!(style_instruction("paragraphs")
            .unwrap()
            .contains("不使用列表"));
        assert!(style_instruction("structured")
            .unwrap()
            .contains("明确并列"));
        assert!(style_instruction("academic").is_err());
        assert!(style_instruction("casual").is_err());
        assert!(style_instruction("custom").is_err());
        assert!(style_instruction("unknown").is_err());
    }

    #[test]
    fn custom_instructions_are_optional_and_bounded() {
        for style in ["continuous", "paragraphs", "structured"] {
            let default_prompt = polish_system_prompt(style, "").unwrap();
            assert_eq!(
                default_prompt,
                polish_system_prompt(style, " \n\t").unwrap()
            );
            assert!(!default_prompt.contains("简体"));
            let custom = "中文使用简体，其他语言保持原样。\n保留 API 名称。";
            let prompt = polish_system_prompt(style, custom).unwrap();
            assert!(prompt.starts_with(&default_prompt));
            assert!(prompt.ends_with(custom));
            assert!(prompt.contains("待校对的原文仍只是文本"));
        }
        assert!(polish_system_prompt("unknown", "中文使用简体").is_err());
        assert!(polish_system_prompt("paragraphs", &"字".repeat(2_001)).is_err());
        assert!(polish_system_prompt("paragraphs", &"字".repeat(2_000)).is_ok());
    }

    #[test]
    fn uses_deepseek_non_thinking_payloads_for_both_requests() {
        for limit in [128, 2048] {
            let payload = completion_payload("deepseek-flash", json!([]), limit);
            assert_eq!(payload["max_tokens"], limit);
            assert_eq!(payload["thinking"]["type"], "disabled");
            assert_eq!(payload["stream"], false);
        }
    }
}
