/// 构造会话标题提示词。标题应概括任务，而非直接截取或重排用户原话。
fn build_session_title_prompt(prompt: &str) -> String {
    format!(
        "请根据下面这段用户首条输入，生成一个简短自然的中文会话标题。\n\
标题必须是对任务意图的语义概括，不是用户原话的节选、复制或简单调换词序。\n\
要求：\n\
1. 输出 8-16 个字，最多不超过 24 个字符\n\
2. 用一个清晰的任务短语概括用户要做什么；保留任务主题和核心对象\n\
3. 不要直接截取、拼接或重排原句；例如“帮我看看开发、调试、代码修改”应概括为“开发调试与代码修改”\n\
4. 不要使用书名号、方括号、引号、emoji 或特殊符号\n\
5. 不要出现“请帮我”“我想”“怎么”“为什么”等口语前缀\n\
6. 只输出标题本身，不要解释，不要换行前后附加内容\n\n\
用户输入：\n{}",
        prompt.trim()
    )
}

fn build_cli_command(executable_path: &str) -> Command {
    let lower_path = executable_path.to_ascii_lowercase();
    let mut command = if cfg!(target_os = "windows")
        && (lower_path.ends_with(".cmd") || lower_path.ends_with(".bat"))
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.arg("/d").arg("/c").arg(executable_path);
        cmd
    } else if cfg!(target_os = "windows") && lower_path.ends_with(".ps1") {
        let mut cmd = Command::new("powershell.exe");
        cmd.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            executable_path,
        ]);
        cmd
    } else {
        Command::new(executable_path)
    };

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    command
}

fn run_command_with_timeout(mut command: Command, timeout: Duration) -> Result<Output, String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("启动 Claude 标题提炼失败: {}", e))?;
    let started_at = Instant::now();

    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return child
                    .wait_with_output()
                    .map_err(|e| format!("读取 Claude 标题提炼结果失败: {}", e));
            }
            Ok(None) => {
                if started_at.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Claude 标题提炼超时".to_string());
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("等待 Claude 标题提炼进程失败: {}", e));
            }
        }
    }
}

fn sanitize_ai_session_title(input: &str) -> Option<String> {
    let title = sanitize_session_title(input, true, true)?;
    if is_invalid_generated_title(&title) {
        None
    } else {
        Some(title)
    }
}

fn is_invalid_generated_title(title: &str) -> bool {
    let normalized = title.trim().to_lowercase();
    if normalized.is_empty() {
        return true;
    }

    let invalid_phrases = [
        "请提供",
        "还没有看到",
        "未看到",
        "无法判断",
        "无法提炼",
        "无法生成",
        "请补充",
        "请说明",
        "请描述",
        "请告诉我",
        "我还不知道",
        "我还没有",
        "我无法",
        "无法根据",
        "根据你提供",
        "根据当前内容",
        "需要更多信息",
        "缺少信息",
        "缺少内容",
        "没有看到",
        "没有实际输入",
        "没有足够信息",
        "请先提供",
        "请提供问题",
        "请提供内容",
        "请提供更多",
        "根据您的首条输入",
        "根据你的首条输入",
        "根据首条输入",
        "根据您的输入",
        "根据你的输入",
        "这个会话的标题",
        "该会话的标题",
        "标题建议为",
        "标题可以是",
        "建议标题",
        "建议命名为",
        "这是对话的第一条消息",
        "这是会话的第一条消息",
        "这段内容更像",
        "更合适的标题是",
        "可作为标题",
        "可以作为标题",
        "标题应为",
        "标题如下",
        "首条消息",
        "首条输入",
        "title:",
        "标题:",
        "标题：",
    ];

    if invalid_phrases
        .iter()
        .any(|phrase| normalized.contains(phrase))
    {
        return true;
    }

    let invalid_endings = ["请提供问题", "请提供内容", "请补充说明", "请补充信息"];
    if invalid_endings
        .iter()
        .any(|ending| normalized.ends_with(ending))
    {
        return true;
    }

    let char_count = title.chars().count();
    let sentence_markers = [
        "根据",
        "建议",
        "标题",
        "会话",
        "输入",
        "消息",
        "内容",
        "问题",
        "如下",
        "应为",
        "建议为",
    ];
    let sentence_marker_count = sentence_markers
        .iter()
        .filter(|token| title.contains(**token))
        .count();
    if char_count > 10 && sentence_marker_count >= 3 {
        return true;
    }

    if char_count > 18
        && ["请", "问题", "内容", "输入", "提供", "看到", "实际", "补充"]
            .iter()
            .filter(|token| title.contains(**token))
            .count()
            >= 2
    {
        return true;
    }

    if looks_like_explanatory_sentence(title) {
        return true;
    }

    false
}

fn looks_like_explanatory_sentence(title: &str) -> bool {
    let char_count = title.chars().count();
    if char_count < 12 {
        return false;
    }

    let punctuation_like_count = title
        .chars()
        .filter(|ch| matches!(ch, '，' | ',' | '。' | '：' | ':' | '；' | ';'))
        .count();
    if punctuation_like_count > 0 {
        return true;
    }

    let function_word_count = [
        "根据", "这是", "这个", "可以", "作为", "建议", "因为", "需要", "如果", "没有", "看到",
        "提供",
    ]
    .iter()
    .filter(|token| title.contains(**token))
    .count();

    function_word_count >= 2
}
