//! 终端逻辑行按 UTF-8 字节解析，命中范围按 VT 单元格返回。
use super::{Agent, Position};
use regex::Regex;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use vt100::Screen;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub target: String,
    pub location: Option<(u32, u32)>,
    pub fallback: Option<String>,
    pub range: (Position, Position),
    pub web: bool,
}

static LOCATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?::|#L)([0-9]+)(?:(?::|C)([0-9]+))?$").expect("location"));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?ix)
    (?:https?|file)://[^\s<>"'`，。；]+
    |(?:[a-z]:[\\/]|\\\\|[~.]{0,2}[/\\])(?:[^\s"'`<>|?*:，。；]+[\x20\t]+)+[^\s"'`<>|?*:，。；]+\.[\w-]+(?:(?::|\#L)\d+(?:(?::|C)\d+)?)?
    |[^\s"'`<>|，。；：]+
"#).expect("tokens")
});
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""([^"]+)"|'([^']+)'|`([^`]+)`"#).expect("quoted"));
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:[\w@+()（）.-]*\.[\w-]+|makefile|dockerfile|license|readme|justfile|gemfile|cargo\.lock)$").expect("file name")
});

fn parse(raw: &str, explicit: bool, range: (Position, Position)) -> Option<Link> {
    if raw.is_empty() || raw.chars().any(|c| c.is_control() || c == '�') {
        return None;
    }
    let mut target = raw.to_owned();
    let mut location = None;
    let mut web = false;
    if raw.contains("://") {
        let mut url = url::Url::parse(raw).ok()?;
        match url.scheme() {
            "http" | "https" if url.host_str().is_some() => web = true,
            "file" if url.query().is_none() => {
                if url.path().match_indices('%').any(|(i, _)| {
                    !url.path()
                        .as_bytes()
                        .get(i + 1..i + 3)
                        .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
                }) {
                    return None;
                }
                let fragment = url.fragment().map(str::to_owned);
                url.set_fragment(None);
                target = url
                    .to_file_path()
                    .ok()?
                    .into_os_string()
                    .into_string()
                    .ok()?;
                if target.chars().any(char::is_control) {
                    return None;
                }
                if let Some(f) = fragment {
                    if !f.starts_with('L') || !LOCATION.is_match(&format!("#{f}")) {
                        return None;
                    }
                    target.push('#');
                    target.push_str(&f);
                }
            }
            _ => return None,
        }
    }
    if !web {
        if let Some(c) = LOCATION.captures(&target) {
            let line = c[1].parse::<u32>().ok()?.max(1);
            let col = c
                .get(2)
                .map_or(Some(1), |m| m.as_str().parse::<u32>().ok())?;
            location = Some((line, col.max(1)));
            target.truncate(c.get(0)?.start());
        }
        if target.starts_with('/') && target.as_bytes().get(2) == Some(&b':') {
            target.remove(0);
        }
        if target.is_empty()
            || target.contains(':')
                && !(target.as_bytes().get(1) == Some(&b':')
                    && target[2..].starts_with(['\\', '/'])
                    && !target[2..].contains(':'))
        {
            return None;
        }
        if !explicit && target.chars().all(|c| c.is_ascii_digit() || c == '.') {
            return None;
        }
        if !explicit
            && !target.contains(['\\', '/'])
            && !NAME.is_match(&target)
            && location.is_none()
        {
            return None;
        }
        if matches!(target.as_str(), "/" | "\\" | "//" | "./" | ".." | ".") {
            return None;
        }
    }
    Some(Link {
        target,
        location,
        web,
        range,
        fallback: None,
    })
}

#[derive(Default)]
pub struct Osc {
    start: Option<(usize, u16, String)>,
    spans: std::collections::VecDeque<(usize, u16, String, String)>,
    pub cwd: Option<PathBuf>,
}

fn base(screen: &mut Screen) -> usize {
    screen.history_len().saturating_sub(screen.scrollback())
}
impl Osc {
    pub fn receive(&mut self, screen: &mut Screen, params: &[&[u8]]) {
        if let [b"7", uri] = params {
            self.cwd = url::Url::parse(std::str::from_utf8(uri).unwrap_or_default())
                .ok()
                .and_then(|u| u.to_file_path().ok());
            return;
        }
        let [b"8", _, rest @ ..] = params else { return };
        let Ok(uri) = String::from_utf8(rest.join(&b';')) else {
            return;
        };
        let offset = screen.scrollback();
        screen.set_scrollback(0);
        let top = base(screen);
        let (row, col) = screen.cursor_position();
        if let Some((y, x, url)) = self.start.take() {
            if let Some(start) = y.checked_sub(top).filter(|n| *n <= row as usize) {
                let label = screen.contents_between(start as u16, x, row, col);
                if !label.is_empty() && label.len() <= 8192 {
                    if self.spans.len() >= 512 {
                        self.spans.pop_front();
                    }
                    self.spans.push_back((y, x, label, url));
                }
            }
        }
        if !uri.is_empty() && uri.len() <= 8192 {
            self.start = Some((top + row as usize, col, uri));
        }
        screen.set_scrollback(offset);
    }
}

// 全屏 CLI 会自行折行并补上左右边距。只连接靠近行边界、样式连续的路径，
// 避免把普通换行、列表缩进或两个独立链接当作文件名的一部分。
fn link_wrap(screen: &Screen, row: u16) -> Option<(u16, u16)> {
    let (rows, cols) = screen.size();
    if row + 1 >= rows {
        return None;
    }
    let occupied = |r, c| {
        screen
            .cell(r, c)
            .is_some_and(|v| v.is_wide_continuation() || (v.has_contents() && v.contents() != " "))
    };
    let end = (cols.saturating_sub(5)..cols)
        .rev()
        .find(|&c| occupied(row, c))?;
    let start = (0..cols.min(9)).find(|&c| occupied(row + 1, c))?;
    let left_col = if screen.cell(row, end)?.is_wide_continuation() {
        end.checked_sub(1)?
    } else {
        end
    };
    let left = screen.cell(row, left_col)?;
    let right = screen.cell(row + 1, start)?;
    if !left.underline() || !right.underline() || left.fgcolor() != right.fgcolor() {
        return None;
    }
    let styled = |r, c| {
        occupied(r, c)
            && screen
                .cell(r, c)
                .is_some_and(|v| v.underline() || v.is_wide_continuation())
    };
    let from = (0..left_col)
        .rev()
        .find(|&c| !styled(row, c))
        .map_or(0, |c| c + 1);
    let to = (start..cols).find(|&c| !styled(row + 1, c)).unwrap_or(cols);
    let head = screen.contents_between(row, from, row, end + 1);
    let tail = screen.contents_between(row + 1, start, row + 1, to);
    if !head.contains(['/', '\\', '.'])
        || [
            "~/", "~\\", "./", "../", "\\\\", "http://", "https://", "file://",
        ]
        .iter()
        .any(|prefix| tail.starts_with(prefix))
        || tail.as_bytes().get(1) == Some(&b':')
    {
        return None;
    }
    let filename = |s: &str| {
        s.rsplit(['/', '\\'])
            .next()
            .is_some_and(|name| NAME.is_match(name))
    };
    if filename(&head) && filename(&tail) {
        return None;
    }
    Some((end + 1, start))
}

// 保留软换行，跳过宽字符续格及宽字符换行前的空占位。
pub fn hit(screen: &Screen, pos: Position, osc: &Osc, top: usize) -> Option<Link> {
    let (rows, cols) = screen.size();
    // vt100 在宽字符被迫挪到下一行时不会设置 wrapped，识别空出来的最后一格。
    let wrapped = |r: u16| {
        // 全屏 CLI 会用空格补满整行，VT 仍会标记软换行。不要把这些独立行
        // 拼成超过解析上限的整屏文本。短空格和跨行文件名仍按软换行处理。
        const PADDING: u16 = 8;
        if screen.row_wrapped(r) {
            return cols < PADDING
                || !(cols - PADDING..cols)
                    .all(|c| screen.cell(r, c).is_some_and(|cell| cell.contents() == " "));
        }
        cols > 1
            && r + 1 < rows
            && screen
                .cell(r, cols - 1)
                .is_some_and(|v| !v.has_contents() && !v.is_wide_continuation())
            && screen
                .cell(r, cols - 2)
                .is_some_and(|v| v.has_contents() || v.is_wide_continuation())
            && screen.cell(r + 1, 0).is_some_and(|v| v.is_wide())
    };
    let mut first = pos.0;
    while first > 0 && (wrapped(first - 1) || link_wrap(screen, first - 1).is_some()) {
        first -= 1
    }
    let mut text = String::new();
    let mut cells = Vec::new();
    let mut start_col = 0;
    for r in first..rows {
        let continuation = link_wrap(screen, r);
        let end_col = continuation.map_or(cols, |(end, _)| end);
        if r == pos.0 && !(start_col..end_col).contains(&pos.1) {
            return None;
        }
        for c in start_col..end_col {
            let cell = screen.cell(r, c)?;
            if cell.is_wide_continuation() {
                continue;
            }
            if c + 1 == cols
                && !cell.has_contents()
                && wrapped(r)
                && screen.cell(r + 1, 0).is_some_and(|v| v.is_wide())
            {
                continue;
            }
            cells.push((text.len(), (r, c)));
            text.push_str(if cell.has_contents() {
                cell.contents()
            } else {
                " "
            });
        }
        if text.len() > 16384 {
            return None;
        }
        start_col = continuation.map_or(0, |(_, start)| start);
        if continuation.is_none() && !wrapped(r) {
            break;
        }
    }
    let byte = cells.iter().rev().find(|(_, p)| *p <= pos)?.0;
    let range = |a: usize, b: usize| {
        let start = cells.iter().find(|(i, _)| *i == a)?.1;
        let mut end = cells.iter().rev().find(|(i, _)| *i < b)?.1;
        if screen.cell(end.0, end.1)?.is_wide() {
            end.1 += 1
        }
        Some((start, end))
    };
    for (row, col, label, url) in osc.spans.iter().rev() {
        if !(top + first as usize..=top + pos.0 as usize).contains(row) {
            continue;
        }
        if let Some(&(a, _)) = cells
            .iter()
            .find(|(_, p)| *p == ((*row - top) as u16, *col))
        {
            let b = a + label.len();
            if (a..b).contains(&byte) && text[a..].starts_with(label) {
                if let Some(mut link) = parse(url, true, range(a, b)?) {
                    if !link.web {
                        link.fallback = parse(label, false, link.range)
                            .filter(|l| !l.web && l.target != link.target)
                            .map(|l| l.target);
                    }
                    return Some(link);
                }
            }
        }
    }
    // Markdown 标签与目标共享可点击范围，括号允许嵌套。
    for (mid, _) in text.match_indices("](").take(128) {
        let mut brackets = 1;
        let Some((a, _)) = text[..mid].char_indices().rev().find(|(_, c)| {
            if *c == ']' {
                brackets += 1
            }
            if *c == '[' {
                brackets -= 1
            }
            brackets == 0
        }) else {
            continue;
        };
        let mut depth = 1;
        for (i, c) in text[mid + 2..].char_indices() {
            if c == '(' {
                depth += 1
            }
            if c == ')' {
                depth -= 1
            }
            if depth == 0 {
                let b = mid + 2 + i;
                if (a..=b).contains(&byte) {
                    let raw = text[mid + 2..b]
                        .split(" \"")
                        .next()?
                        .trim()
                        .trim_matches(['<', '>']);
                    return parse(raw, true, range(a, b + 1)?);
                }
                break;
            }
        }
    }
    for captures in QUOTED.captures_iter(&text) {
        let m = captures.iter().skip(1).flatten().next()?;
        if m.range().contains(&byte) {
            return parse(m.as_str(), true, range(m.start(), m.end())?);
        }
    }
    for m in TOKEN.find_iter(&text) {
        if !m.range().contains(&byte) {
            continue;
        }
        let mut s = m
            .as_str()
            .trim_start_matches(['(', '[', '{'])
            .trim_end_matches([',', ';', '.', ']', '}', '!', '?']);
        while s.ends_with(')') && s.matches(')').count() > s.matches('(').count() {
            s = &s[..s.len() - 1]
        }
        // 区分带空格的绝对路径和相邻的多个文件引用。
        if let Some((head, _)) = s.split_once(' ') {
            if head
                .rsplit(['/', char::from(92)])
                .next()
                .is_some_and(|name| NAME.is_match(name))
            {
                let offset = byte - m.start();
                let before = m.as_str()[..offset]
                    .rfind(char::is_whitespace)
                    .map_or(0, |i| i + 1);
                let after = m.as_str()[offset..]
                    .find(char::is_whitespace)
                    .map_or(m.as_str().len(), |i| offset + i);
                if before >= after {
                    return None;
                }
                return parse(
                    &m.as_str()[before..after],
                    false,
                    range(m.start() + before, m.start() + after)?,
                );
            }
        }
        if !s.contains("://") {
            if let Some(i) = s.find(['\\', '/']) {
                // 中文提示词紧贴 Windows 盘符时只保留实际路径。
                if i >= 2
                    && s.as_bytes()[i - 1] == b':'
                    && s.as_bytes()[i - 2].is_ascii_alphabetic()
                {
                    s = &s[i - 2..];
                }
            }
            s = s.trim_start_matches('@');
        }
        let a = m.start() + m.as_str().find(s)?;
        if !(a..a + s.len()).contains(&byte) {
            return None;
        }
        return parse(s, false, range(a, a + s.len())?);
    }
    None
}

pub fn at(p: &mut vt100::Parser<super::pty::Reports>, pos: Position) -> Option<Link> {
    let top = if p.callbacks().1.spans.is_empty() {
        0
    } else {
        base(p.screen_mut())
    };
    hit(p.screen(), pos, &p.callbacks().1, top)
}

fn windows_to_mount_path(raw: &str, prefix: &str) -> String {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = raw[2..].replace('\\', "/");
        if rest.is_empty() {
            return format!("{prefix}{drive}");
        }
        if rest.starts_with('/') {
            return format!("{prefix}{drive}{rest}");
        }
        return format!("{prefix}{drive}/{rest}");
    }
    raw.replace('\\', "/")
}

fn posix_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn references(agent: Agent, paths: &[PathBuf]) -> String {
    references_for(agent, None, paths)
}

pub fn references_for(agent: Agent, shell_id: Option<&str>, paths: &[PathBuf]) -> String {
    let shell_kind = if matches!(agent, Agent::PowerShell | Agent::Cmd) {
        shell_id.and_then(crate::shells::parse_id)
    } else {
        None
    };
    paths
        .iter()
        .filter_map(|p| {
            let raw = p.to_string_lossy().replace(char::is_control, " ");
            let raw = raw.trim();
            if raw.is_empty() {
                return None;
            }
            if let Some(kind) = &shell_kind {
                return Some(match kind {
                    crate::shells::ShellKind::PowerShell
                    | crate::shells::ShellKind::Pwsh
                    | crate::shells::ShellKind::Nushell => {
                        format!("'{}'", raw.replace('\'', "''"))
                    }
                    crate::shells::ShellKind::Cmd => {
                        format!("\"{}\"", raw.replace('"', "\"\""))
                    }
                    crate::shells::ShellKind::GitBash => {
                        posix_quote(&windows_to_mount_path(raw, "/"))
                    }
                    crate::shells::ShellKind::Wsl(_) => {
                        posix_quote(&windows_to_mount_path(raw, "/mnt/"))
                    }
                });
            }
            if agent == Agent::PowerShell {
                return Some(format!("'{}'", raw.replace('\'', "''")));
            }
            if agent == Agent::Cmd {
                return Some(format!("\"{}\"", raw.replace('"', "\"\"")));
            }
            let mut value = raw.replace('\\', "/");
            if value.contains(|c: char| c.is_whitespace() || "\"'`$;&|<>()".contains(c)) {
                value = format!("\"{}\"", value.replace('"', "\\\""))
            }
            Some(match agent {
                Agent::Claude | Agent::Antigravity | Agent::OpenCode => format!("@{value}"),
                Agent::Codex | Agent::Qoder if Path::new(p).is_dir() => {
                    format!("{value} (directory)")
                }
                _ => value,
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn padded_cli_rows_keep_file_links_on_large_screens() {
        let mut p = vt100::Parser::new(79, 243, 0);
        for row in 0..79 {
            let text = match row {
                49 => "  • 高清预览图 (previews/sample/v1.png)",
                50 => "  • 参数化建模源码 (models/sample/model.py)",
                _ => "status",
            };
            p.process(text.as_bytes());
            let col = p.screen().cursor_position().1;
            p.process(&vec![b' '; usize::from(243 - col)]);
        }
        let screen = p.screen();
        assert!(screen.row_wrapped(49));
        for (row, path) in [
            (49, "previews/sample/v1.png"),
            (50, "models/sample/model.py"),
        ] {
            let link = hit(screen, (row, 26), &Osc::default(), 0).expect("relative path");
            assert_eq!(link.target, path);
            let ((start_row, start), (end_row, end)) = link.range;
            assert_eq!((start_row, end_row), (row, row));
            assert_eq!(screen.contents_between(row, start, row, end + 1), path);
        }
    }
    fn pick(text: &str, width: u16, pos: Position) -> Option<Link> {
        let mut p = vt100::Parser::new(16, width, 0);
        p.process(text.as_bytes());
        hit(p.screen(), pos, &Default::default(), 0)
    }
    #[test]
    fn indented_cli_link_keeps_the_extension_on_the_next_row() {
        let head = "~/.example/session/scratch/md-icon-prototype.";
        let width = head.len() as u16 + 10;
        for boundary in ["\r\n", "  \r\n", "  "] {
            let text = format!("  原型: \x1b[4m{head}\x1b[0m{boundary}  \x1b[4mhtml\x1b[0m");
            for pos in [(0, 8), (0, width - 3), (1, 2), (1, 5)] {
                let link = pick(&text, width, pos).expect("wrapped HTML path");
                assert_eq!(link.target, format!("{head}html"));
                assert_eq!(link.range, ((0, 8), (1, 5)));
            }
            assert!(pick(&text, width, (1, 0)).is_none());
        }
    }

    #[test]
    fn adjacent_underlined_files_keep_separate_targets() {
        let text = "\x1b[4m~/src/first.rs\x1b[0m\r\n  \x1b[4msecond.rs\x1b[0m";
        assert_eq!(pick(text, 16, (0, 4)).expect("first").target, "~/src/first.rs");
        assert_eq!(pick(text, 16, (1, 4)).expect("second").target, "second.rs");
    }

    #[test]
    fn bare_filename_with_fullwidth_parentheses_is_clickable_across_cells() {
        let name = "问题清单（15项）.docx";
        let text = format!("  {name}。");
        for col in 2..23 {
            let link = pick(&text, 40, (0, col)).expect("document link");
            assert_eq!(link.target, name);
            assert_eq!(link.range, ((0, 2), (0, 22)));
        }
        assert!(pick(&text, 40, (0, 23)).is_none());
    }
    #[test]
    fn agent_pasted_image_references_survive_terminal_wrap() {
        for app in ["com.krosna.desktop", "com.krosna.gpui.native"] {
            let path = format!(
                "C:/Users/user/AppData/Local/{app}/terminal-paste-images/{}.png",
                "a".repeat(64)
            );
            let text = format!("> @{path}");
            for pos in [(0, 5), (1, 8), (2, 11)] {
                assert_eq!(pick(&text, 48, pos).expect("image link").target, path);
            }
        }
        let quoted = r#"@"C:/Test Data/截图.png""#;
        assert_eq!(
            pick(quoted, 40, (0, 12)).expect("quoted").target,
            "C:/Test Data/截图.png"
        );
    }
    #[test]
    fn quoted_cjk_wrap_and_wide_continuation() {
        let text = r#"see "C:\中文 目录\文件 (1).rs:13:6""#;
        for pos in [(0, 8), (1, 1), (2, 1)] {
            let l = pick(text, 11, pos).expect("file");
            assert_eq!(l.target, r"C:\中文 目录\文件 (1).rs");
            assert_eq!(l.location, Some((13, 6)));
        }
    }
    #[test]
    fn links_handle_spaces_markdown_and_boundaries() {
        assert_eq!(
            pick(r"C:\Program Files\My App\app.ts:4:8", 80, (0, 12))
                .expect("win")
                .location,
            Some((4, 8))
        );
        let l = pick("[读源码](src/path (copy).rs#L15C9)", 12, (0, 3)).expect("md");
        assert_eq!(l.target, "src/path (copy).rs");
        assert_eq!(l.location, Some((15, 9)));
        assert_eq!(
            pick("see https://example.com/a?x=1&y=2。", 16, (1, 1))
                .expect("url")
                .target,
            "https://example.com/a?x=1&y=2"
        );
        assert!(pick("ordinary text", 40, (0, 2)).is_none());
        assert!(pick("javascript:alert(1)", 40, (0, 2)).is_none());
        assert!(pick("ftp://host/foo.txt", 40, (0, 7)).is_none());
    }
    #[test]
    fn osc_links_preserve_target_and_ignore_replaced_text() {
        let (tx, _) = std::sync::mpsc::sync_channel(1);
        let mut p = vt100::Parser::new_with_callbacks(
            4,
            20,
            20,
            super::super::pty::Reports(tx, Default::default(), None, None),
        );
        for bytes in b"\x1b]8;;https://example.org/a;b\x1b\\click here\x1b]8;;\x1b\\\r\n".chunks(3)
        {
            p.process(bytes);
        }
        assert_eq!(
            at(&mut p, (0, 1)).expect("osc").target,
            "https://example.org/a;b"
        );
        p.process(b"\x1b[Hchanged");
        assert!(at(&mut p, (0, 1)).is_none());
    }
    #[test]
    fn invalid_uri_and_nested_markdown() {
        assert!(pick("file:///C:/bad%ZZ.txt", 80, (0, 2)).is_none());
        assert!(pick("1.8.40", 80, (0, 1)).is_none());
        assert_eq!(
            pick("./one.rs ./two.rs", 80, (0, 12))
                .expect("second")
                .target,
            "./two.rs"
        );
        assert_eq!(
            pick("[outer [inner]](src/main.rs)", 80, (0, 2))
                .expect("nested")
                .target,
            "src/main.rs"
        );
        assert_eq!(
            pick("请看D:/docs/报告.docx", 80, (0, 8))
                .expect("drive")
                .target,
            "D:/docs/报告.docx"
        );
        assert_eq!(
            pick("report(final).custom", 80, (0, 1))
                .expect("name")
                .target,
            "report(final).custom"
        );
    }
    #[test]
    fn file_uri_and_path_references() {
        let l = pick("file:///C:/dev/a%20b.rs#L20C4", 50, (0, 5)).expect("file");
        assert!(l.target.ends_with("a b.rs"));
        assert_eq!(l.location, Some((20, 4)));
        let paths = [PathBuf::from("p'q"), PathBuf::from("a b")];
        assert_eq!(references(Agent::PowerShell, &paths), "'p''q' 'a b'");
        assert_eq!(references(Agent::Claude, &paths), "@\"p'q\" @\"a b\"");
        assert_eq!(references(Agent::Cmd, &paths), "\"p'q\" \"a b\"");
        assert_eq!(
            references_for(Agent::PowerShell, Some("git-bash"), &[PathBuf::from(r"E:\my dir\a'b.txt")]),
            "'/e/my dir/a'\\''b.txt'"
        );
        assert_eq!(
            references_for(Agent::PowerShell, Some("wsl:Ubuntu"), &[PathBuf::from(r"E:\my dir\file.txt")]),
            "'/mnt/e/my dir/file.txt'"
        );
        assert_eq!(
            references_for(Agent::PowerShell, Some("pwsh"), &paths),
            "'p''q' 'a b'"
        );
        assert_eq!(
            references_for(Agent::PowerShell, Some("nushell"), &paths),
            "'p''q' 'a b'"
        );
    }
}
