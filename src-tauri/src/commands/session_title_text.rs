pub(crate) fn sanitize_fallback_session_title(input: &str, is_agent_session: bool) -> Option<String> {
    sanitize_session_title(input, false, is_agent_session)
}

fn sanitize_session_title(
    input: &str,
    is_ai_result: bool,
    is_agent_session: bool,
) -> Option<String> {
    let source = if is_ai_result {
        input.lines().next().unwrap_or(input)
    } else {
        input
            .split(|c| matches!(c, '\r' | '\n' | '。' | '！' | '？' | ';' | '；'))
            .next()
            .unwrap_or(input)
    };

    // Remove ANSI escape sequences (CSI and SS3)
    let ansi_cleaned = strip_ansi_sequences(source);

    let collapsed = collapse_whitespace(ansi_cleaned.trim());
    let compressed = if is_agent_session || is_ai_result {
        // 与前端 terminalTitle.ts 保持一致：普通终端保留命令和路径标题，
        // 智能体会话移除纯资源地址、代码块和独立命令参数。
        let outside_code = extract_text_outside_code_fences(&collapsed)?;
        if is_resource_only_text(&outside_code) {
            return None;
        }
        let compressed = drop_command_flag_tokens(&compress_resource_tokens(&outside_code));
        if compressed.trim().is_empty() {
            return None;
        }
        compressed
    } else {
        collapsed
    };

    let mut cleaned = String::new();
    let mut previous_space = false;
    for ch in compressed.chars() {
        if is_allowed_title_char(ch) {
            if ch.is_whitespace() {
                if !previous_space {
                    cleaned.push(' ');
                }
                previous_space = true;
            } else {
                cleaned.push(ch);
                previous_space = false;
            }
        } else if !previous_space {
            cleaned.push(' ');
            previous_space = true;
        }
    }

    let mut title = cleaned
        .trim()
        .trim_matches(|c: char| "-_/&+.#:% ".contains(c))
        .to_string();

    while let Some(stripped) = strip_title_meta_prefix(&title) {
        title = stripped.to_string();
    }

    while let Some(stripped) = strip_spoken_prefix(&title) {
        title = stripped.to_string();
    }

    title = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string();

    if title.is_empty() || looks_like_noise_title(&title) {
        return None;
    }

    let truncated = truncate_title_at_boundary(&title, 24);
    if truncated.is_empty() {
        None
    } else {
        Some(truncated)
    }
}

fn strip_ansi_sequences(input: &str) -> String {
    let mut result = String::new();
    let mut chars = input.chars();
    let mut in_sequence = false;

    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            in_sequence = true;
            continue;
        }

        if in_sequence {
            // CSI sequences end with @-~, SS3 sequences are just ESC O + char
            if ('@'..='~').contains(&ch) || ch == '|' {
                in_sequence = false;
            }
            continue;
        }

        result.push(ch);
    }

    result
}

fn strip_title_meta_prefix(input: &str) -> Option<&str> {
    [
        "会话标题",
        "标题生成请求",
        "Session Title",
        "session title",
        "标题",
        "Title",
        "title",
    ]
    .into_iter()
    .find_map(|prefix| {
        input.strip_prefix(prefix).map(|stripped| {
            stripped.trim_start_matches(|c: char| c == ':' || c == '：' || c.is_whitespace())
        })
    })
}

fn strip_spoken_prefix(input: &str) -> Option<&str> {
    [
        "请帮我",
        "帮我",
        "我想要",
        "我想",
        "请问",
        "请",
        "麻烦你",
        "麻烦",
        "如何",
        "怎么",
        "为什么",
        "帮忙",
        "看下",
        "看一下",
    ]
    .into_iter()
    .find_map(|prefix| input.strip_prefix(prefix).map(str::trim_start))
}

fn is_allowed_title_char(ch: char) -> bool {
    ch.is_alphanumeric()
        || ch.is_whitespace()
        || matches!(ch, '-' | '_' | '/' | '&' | '+' | '.' | '#' | ':' | '%')
}

fn looks_like_noise_title(title: &str) -> bool {
    let normalized = title.trim().to_lowercase();
    if normalized.is_empty() {
        return true;
    }

    let invalid_phrases = [
        "会话标题",
        "标题生成",
        "生成请求",
        "session title",
        "title generation",
        "generation request",
        "根据你的输入",
        "根据您的输入",
        "建议标题",
        "标题建议",
    ];
    if invalid_phrases
        .iter()
        .any(|phrase| normalized.contains(phrase))
    {
        return true;
    }

    let tokens: Vec<&str> = title
        .split_whitespace()
        .filter(|token| !token.is_empty())
        .collect();
    let single_char_tokens = tokens
        .iter()
        .filter(|token| token.chars().count() == 1)
        .count();
    if tokens.len() >= 4 && (single_char_tokens as f32 / tokens.len() as f32) >= 0.6 {
        return true;
    }

    let unique_tokens = tokens
        .iter()
        .map(|token| token.to_lowercase())
        .collect::<std::collections::BTreeSet<_>>();
    if tokens.len() >= 5 && unique_tokens.len() <= 2 {
        return true;
    }

    let has_han = title.chars().any(is_han_char);
    if !has_han && tokens.len() >= 4 && single_char_tokens >= 3 {
        return true;
    }

    false
}

fn is_han_char(ch: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&ch)
        || ('\u{3400}'..='\u{4DBF}').contains(&ch)
        || ('\u{F900}'..='\u{FAFF}').contains(&ch)
}

fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

const TITLE_BOUNDARY_CHARS: [char; 12] = [
    ' ', ',', '，', '、', ';', '；', ':', '：', '!', '！', '?', '？',
];

fn truncate_title_at_boundary(title: &str, max_chars: usize) -> String {
    let chars: Vec<char> = title.chars().collect();
    if chars.len() <= max_chars {
        return title.to_string();
    }

    let min_cut = max_chars / 2;
    let mut index = max_chars - 1;
    loop {
        if TITLE_BOUNDARY_CHARS.contains(&chars[index]) {
            let cut = chars[..index].iter().collect::<String>();
            let cut = cut.trim();
            if !cut.is_empty() {
                return cut.to_string();
            }
        }
        if index <= min_cut {
            break;
        }
        index -= 1;
    }

    chars[..max_chars]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
}

fn find_fence_marker(input: &str) -> Option<(usize, usize)> {
    for (index, ch) in input.char_indices() {
        if ch != '`' && ch != '~' {
            continue;
        }
        let marker = ch.to_string().repeat(3);
        if input[index..].starts_with(marker.as_str()) {
            return Some((index, marker.len()));
        }
    }
    None
}

/// 代码块之外的描述文本；返回 None 表示整段输入只有代码块。
fn extract_text_outside_code_fences(source: &str) -> Option<String> {
    if !source.contains("```") && !source.contains("~~~") {
        return Some(source.to_string());
    }

    let mut outside = String::new();
    let mut rest = source;
    let mut in_outside = true;
    loop {
        match find_fence_marker(rest) {
            Some((index, len)) => {
                if in_outside {
                    outside.push_str(&rest[..index]);
                    outside.push(' ');
                }
                rest = &rest[index + len..];
                in_outside = !in_outside;
            }
            None => {
                if in_outside {
                    outside.push_str(rest);
                }
                break;
            }
        }
    }

    let collapsed = collapse_whitespace(outside.trim());
    if collapsed.is_empty() {
        None
    } else {
        Some(collapsed)
    }
}

fn strip_surrounding_quotes(value: &str) -> &str {
    let trimmed = value.trim();
    for (open, close) in [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')] {
        if trimmed.starts_with(open) && trimmed.ends_with(close) && trimmed.chars().count() >= 2 {
            let inner = &trimmed[open.len_utf8()..trimmed.len() - close.len_utf8()];
            if !inner.is_empty() && !inner.contains('\r') && !inner.contains('\n') {
                return inner.trim();
            }
        }
    }
    trimmed
}

fn contains_forbidden_path_chars(value: &str) -> bool {
    value
        .chars()
        .any(|ch| matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

fn has_windows_path_prefix(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return !contains_forbidden_path_chars(&value[2..]);
    }
    value.starts_with("\\\\") && !contains_forbidden_path_chars(value)
}

fn has_root_like_prefix(value: &str) -> bool {
    ["/", "~/", "~\\", "./", ".\\", "../", "..\\"]
        .into_iter()
        .any(|prefix| {
            value
                .strip_prefix(prefix)
                .map_or(false, |rest| !rest.is_empty())
        })
}

fn is_bare_relative_path(value: &str) -> bool {
    let segments: Vec<&str> = value.split(['/', '\\']).collect();
    if segments.len() < 2 {
        return false;
    }
    if !segments.iter().all(|segment| {
        !segment.is_empty()
            && segment.chars().all(|ch| {
                ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '.' | '&' | '+' | '-' | '_')
            })
    }) {
        return false;
    }
    let last = segments[segments.len() - 1];
    last.contains('.') || segments.len() >= 3
}

fn is_path_like_text(value: &str) -> bool {
    let unquoted = strip_surrounding_quotes(value);
    if unquoted.is_empty() {
        return false;
    }
    has_windows_path_prefix(unquoted)
        || has_root_like_prefix(unquoted)
        || is_bare_relative_path(unquoted)
}

fn is_url_token(token: &str) -> bool {
    let lowered = token.to_ascii_lowercase();
    let rest = if let Some(rest) = lowered.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lowered.strip_prefix("http://") {
        rest
    } else if let Some(rest) = lowered.strip_prefix("www.") {
        rest
    } else {
        return false;
    };
    !rest.is_empty() && !token.chars().any(char::is_whitespace)
}

fn is_resource_only_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_url_token(trimmed) || is_path_like_text(trimmed) {
        return true;
    }
    trimmed
        .split_whitespace()
        .all(|token| is_url_token(token) || is_path_like_text(token))
}

fn trim_trailing_punct(value: &str) -> &str {
    value.trim_end_matches(|ch| {
        matches!(
            ch,
            ')' | ']' | '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '”' | '’'
        )
    })
}

fn trim_leading_openers(value: &str) -> &str {
    value.trim_start_matches(|ch| matches!(ch, '(' | '[' | '"' | '\'' | '“' | '‘'))
}

fn summarize_url(url: &str) -> String {
    let cleaned = trim_trailing_punct(url);
    let without_scheme = match cleaned.find("://") {
        Some(index) => &cleaned[index + 3..],
        None => cleaned,
    };
    let without_www = if without_scheme.to_ascii_lowercase().starts_with("www.") {
        &without_scheme[4..]
    } else {
        without_scheme
    };
    let host_and_path = without_www.split(['?', '#']).next().unwrap_or(without_www);
    let segments: Vec<&str> = host_and_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.is_empty() {
        return host_and_path.trim_end_matches('/').to_string();
    }
    if segments.len() == 1 {
        return segments[0].to_string();
    }
    let last = segments[segments.len() - 1];
    let repo = last.strip_suffix(".git").unwrap_or(last);
    if !repo.is_empty() {
        return repo.to_string();
    }
    segments[segments.len() - 2].to_string()
}

fn summarize_path(path: &str) -> String {
    let cleaned = strip_surrounding_quotes(path);
    let trimmed_sep = cleaned.trim_end_matches(['/', '\\']);
    let bytes = trimmed_sep.as_bytes();
    if trimmed_sep.is_empty()
        || (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return String::new();
    }
    trimmed_sep
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .last()
        .unwrap_or("")
        .to_string()
}

fn summarize_resource(value: &str) -> String {
    if is_url_token(value) {
        summarize_url(value)
    } else {
        summarize_path(value)
    }
}

fn find_quoted_span(input: &str) -> Option<(usize, usize, usize, usize)> {
    for (index, ch) in input.char_indices() {
        let close = match ch {
            '"' => '"',
            '\'' => '\'',
            '“' => '”',
            '‘' => '’',
            _ => continue,
        };
        let inner_start = index + ch.len_utf8();
        if let Some(relative) = input[inner_start..].find(close) {
            let inner_end = inner_start + relative;
            if inner_end > inner_start {
                let end = inner_end + close.len_utf8();
                return Some((index, end, ch.len_utf8(), close.len_utf8()));
            }
        }
    }
    None
}

/// 把路径/URL 压缩为文件名、仓库名等有意义片段，保留周围自然语言。
fn compress_resource_tokens(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((start, end, open_len, close_len)) = find_quoted_span(rest) {
        result.push_str(&rest[..start]);
        let inner = &rest[start + open_len..end - close_len];
        if is_url_token(inner) || is_path_like_text(inner) {
            result.push_str(&summarize_resource(inner));
        } else {
            result.push_str(&rest[start..end]);
        }
        rest = &rest[end..];
    }
    result.push_str(rest);

    collapse_whitespace(
        &result
            .split_whitespace()
            .map(|token| {
                let core = trim_leading_openers(trim_trailing_punct(token));
                if !core.is_empty() && (is_url_token(core) || is_path_like_text(core)) {
                    return summarize_resource(core);
                }
                token.to_string()
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn is_command_flag_token(token: &str) -> bool {
    let rest = if let Some(rest) = token.strip_prefix("--") {
        rest
    } else if let Some(rest) = token.strip_prefix('-') {
        rest
    } else {
        return false;
    };
    let mut chars = rest.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {
            chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-'))
        }
        _ => false,
    }
}

fn drop_command_flag_tokens(text: &str) -> String {
    text.split_whitespace()
        .filter(|token| !is_command_flag_token(token))
        .collect::<Vec<_>>()
        .join(" ")
}
