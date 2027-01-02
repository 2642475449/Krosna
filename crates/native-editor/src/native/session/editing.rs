//! Keyboard-only transformations. IME commits, clipboard text and search input
//! bypass delimiter completion. Each transformation is one document edit.
use super::{clipboard, Document, Range, Result, Session};

const CONTEXT: usize = 8192;
const SPACES: &str = "        ";
const INDENT: [char; 2] = [' ', '\t'];

#[derive(Clone, Copy, PartialEq)]
enum Language {
    Plain,
    Py,
    Yaml,
    Rust,
    Go,
    Js,
    Json,
    Braces,
}

struct Pair {
    open: u64,
    close: u64,
    ch: char,
}
pub(super) struct Editing {
    language: Language,
    detected: &'static str,
    step: &'static str,
    revision: u64,
    pairs: Vec<Pair>,
}

fn leading(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches(INDENT).len()]
}
fn closer(c: char) -> Option<char> {
    Some(match c {
        '(' => ')',
        '{' => '}',
        '[' => ']',
        '\'' | '"' | '`' => c,
        _ => return None,
    })
}

impl Editing {
    pub(super) fn detect(doc: &mut Document) -> Result<Self> {
        let ext = doc
            .path()
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let language = match ext.as_str() {
            "py" | "pyi" | "pyw" => Language::Py,
            "yaml" | "yml" => Language::Yaml,
            "rs" => Language::Rust,
            "go" => Language::Go,
            "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "mts" | "cts" => Language::Js,
            "json" | "jsonc" => Language::Json,
            "cpp" | "hpp" | "c" | "h" | "java" | "cs" | "kt" | "swift" | "css" | "scss"
            | "dart" | "php" | "zig" => Language::Braces,
            _ => Language::Plain,
        };
        // Inspect a bounded prefix once. Prefer the existing style over the
        // language default, ignoring blank rows and one-space comment margins.
        let sample = doc.read_text(0, 32 * 1024)?;
        let mut tabs = 0;
        let mut spaces = 0;
        let mut two = false;
        for line in sample.lines().take(512) {
            let white = leading(line);
            if white.len() == line.len() {
                continue;
            }
            if white.starts_with('\t') {
                tabs += 1
            } else if white.len() >= 2 && white.len().is_multiple_of(2) {
                spaces += 1;
                two |= white.len() % 4 == 2;
            }
        }
        let step = if tabs > spaces {
            "\t"
        } else if spaces > 0 {
            if two {
                "  "
            } else {
                "    "
            }
        } else {
            match language {
                Language::Js | Language::Yaml | Language::Json => "  ",
                Language::Go | Language::Plain => "\t",
                _ => "    ",
            }
        };
        Ok(Self {
            language,
            detected: step,
            step,
            revision: doc.revision(),
            pairs: Vec::new(),
        })
    }
    pub(super) fn clear_pairs(&mut self) {
        self.pairs.clear()
    }
    pub(super) fn validate(&mut self, revision: u64) {
        if self.revision != revision {
            self.clear_pairs();
            self.revision = revision;
        }
    }
    pub(super) fn changed(&mut self, range: Range<u64>, inserted: u64, revision: u64) {
        self.revision = revision;
        // Only keep pairs containing the entire edit. Unrelated cursor
        // positions must never delete or skip existing source characters.
        self.pairs.retain_mut(|pair| {
            if pair.open >= range.start || pair.close < range.end {
                return false;
            }
            pair.close = pair.close - (range.end - range.start) + inserted;
            true
        })
    }
    fn code_context(&self, prefix: &str) -> bool {
        let hash = matches!(self.language, Language::Py | Language::Yaml);
        let mut quote = None;
        let mut chars = prefix.chars().peekable();
        while let Some(c) = chars.next() {
            if let Some(q) = quote {
                if c == '\\' {
                    chars.next();
                } else if c == q {
                    quote = None
                }
            } else if hash && c == '#'
                || !hash && c == '/' && matches!(chars.peek(), Some('/' | '*'))
            {
                return false;
            } else if c == '"'
                || c == '\'' && self.language != Language::Rust
                || c == '`' && matches!(self.language, Language::Js | Language::Go)
            {
                quote = Some(c);
            }
        }
        quote.is_none()
    }
}

impl Session {
    pub fn set_indent(&mut self, width: u8) {
        self.editing.step = match width {
            2 => "  ",
            4 => "    ",
            _ => self.editing.detected,
        };
    }

    pub fn insert_spaces(&self) -> bool {
        self.editing.step != "\t"
    }

    pub fn indent_columns(&self) -> usize {
        if self.editing.step == "  " {
            2
        } else {
            4
        }
    }
    fn before(&mut self, at: u64) -> Result<(String, bool)> {
        let row = self.doc.line_of(at)?;
        let start = self.doc.line_start(row)?;
        let length = at - start;
        Ok((
            self.doc
                .read_text(start, length.min(CONTEXT as u64) as usize)?,
            length <= CONTEXT as u64,
        ))
    }
    pub(super) fn type_delimiter(&mut self, c: char) -> Result<bool> {
        use Language::*;
        self.editing.validate(self.doc.revision());
        let language = self.editing.language;
        if language == Plain || !matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '\'' | '"' | '`') {
            return Ok(false);
        }
        let range = self.range();
        if range.is_empty() {
            if let Some(i) = self
                .editing
                .pairs
                .iter()
                .position(|p| p.close == self.head && p.ch == c)
            {
                self.editing.pairs.remove(i);
                self.select(self.head + 1, false);
                return Ok(true);
            }
        }
        let Some(close) = closer(c) else {
            return Ok(false);
        };
        if c == '\'' && matches!(language, Rust | Json)
            || c == '`' && !matches!(language, Js | Go)
            || c == '(' && matches!(language, Json | Yaml)
        {
            return Ok(false);
        }
        if range.is_empty() {
            let (prefix, complete) = self.before(range.start)?;
            if !complete
                || self.parsed().and_then(|p| p.code(range.start as usize)) == Some(false)
                || !self.editing.code_context(&prefix)
                || prefix.ends_with('\\')
            {
                return Ok(false);
            }
            if c == close && prefix.ends_with(|x: char| x.is_alphanumeric() || x == '_') {
                return Ok(false);
            }
            if let Some(next) = self.doc.read_text(self.head, 4)?.chars().next() {
                if !next.is_whitespace() && !matches!(next, ')' | ']' | '}' | ',' | ';' | ':') {
                    return Ok(false);
                }
            }
        }
        let n = (range.end - range.start) as usize;
        self.check_size(n)?;
        let selection = self.doc.read_text(range.start, n)?;
        let backwards = self.anchor > self.head;
        self.replace(&format!("{c}{selection}{close}"))?;
        let first = range.start + 1;
        let last = range.end + 1;
        if self.editing.pairs.len() >= 128 {
            self.editing.pairs.remove(0);
        }
        self.editing.pairs.push(Pair {
            open: range.start,
            close: last,
            ch: close,
        });
        self.select(if backwards { last } else { first }, false);
        self.select(if backwards { first } else { last }, true);
        Ok(true)
    }
    pub(super) fn remove_empty_pair(&mut self) -> Result<bool> {
        self.editing.validate(self.doc.revision());
        if self
            .editing
            .pairs
            .iter()
            .any(|p| p.open + 1 == self.head && p.close == self.head)
        {
            self.replace_range(self.head - 1..self.head + 1, "")?;
            return Ok(true);
        }
        Ok(false)
    }
    pub(super) fn smart_home(&mut self, row: u64) -> Result<u64> {
        let start = self.doc.line_start(row)?;
        let s = self.doc.read_text(start, CONTEXT)?;
        let first = start + leading(&s).len() as u64;
        Ok(if first == self.head { start } else { first })
    }
    pub(super) fn newline(&mut self) -> Result<()> {
        let range = self.range();
        let (prefix, complete) = self.before(range.start)?;
        let eol = if self.doc.crlf { "\r\n" } else { "\n" };
        let indent = leading(&prefix);
        let left = prefix.trim_end();
        let code = complete
            && self.editing.language != Language::Plain
            && self.parsed().and_then(|p| p.code(range.start as usize)) != Some(false)
            && self.editing.code_context(left);
        let bracket = left
            .chars()
            .last()
            .filter(|c| matches!(c, '{' | '[' | '('))
            .and_then(closer);
        let colon =
            matches!(self.editing.language, Language::Py | Language::Yaml) && left.ends_with(':');
        let extra = if code && (bracket.is_some() || colon) {
            self.editing.step
        } else {
            ""
        };
        let mut text = format!("{eol}{indent}{extra}");
        let at = range.start + text.len() as u64;
        if code && bracket.is_some() && self.doc.read_text(range.end, 1)?.chars().next() == bracket
        {
            text.push_str(eol);
            text.push_str(indent);
        }
        self.replace(&text)?;
        self.select(at, false);
        Ok(())
    }
    fn check_size(&self, n: usize) -> Result<()> {
        if n > clipboard::MAX_TEXT_BYTES {
            use super::super::locale::Locale;
            return Err(match self.locale {
                Locale::English => "Selection exceeds 16 MiB. Edit a smaller selection.",
                Locale::Chinese => "选区超过 16 MiB，请缩小范围后再编辑。",
                Locale::Japanese => "選択範囲が 16 MiB を超えています。範囲を小さくしてください。",
            }
            .into());
        }
        Ok(())
    }
    pub(super) fn indent(&mut self, dedent: bool) -> Result<()> {
        let range = self.range();
        let step = self.editing.step;
        let width = self.indent_columns();
        if range.is_empty() && !dedent {
            if step == "\t" {
                return self.replace(step);
            }
            let (_, col) = self.doc.position_utf16(self.head)?;
            return self.replace(&SPACES[..width - col as usize % width]);
        }
        let first = self.doc.line_of(range.start)?;
        // A selection ending at column zero excludes that final line.
        let last = self
            .doc
            .line_of(range.end.saturating_sub(1).max(range.start))?;
        let start = self.doc.line_start(first)?;
        let last_start = self.doc.line_start(last)?;
        // Only touch the prefix on the final row, even on a giant single line.
        let suffix = self.doc.read_text(last_start, width)?;
        let end = last_start + leading(&suffix).len() as u64;
        self.check_size((end - start) as usize)?;
        let original = self.doc.read_text(start, (end - start) as usize)?;
        let mut changed = String::with_capacity(original.len());
        let mut anchor = self.anchor;
        let mut head = self.head;
        for (i, line) in original.split('\n').enumerate() {
            if i > 0 {
                changed.push('\n')
            }
            let pos = start + changed.len() as u64;
            let remove = if !dedent {
                0
            } else if line.starts_with('\t') {
                1
            } else {
                line.bytes().take(width).take_while(|b| *b == b' ').count()
            };
            let add = if dedent { "" } else { step };
            for point in [&mut anchor, &mut head] {
                if *point >= pos {
                    *point = pos + (*point - pos).saturating_sub(remove as u64) + add.len() as u64;
                }
            }
            changed.push_str(add);
            changed.push_str(&line[remove..]);
            self.check_size(changed.len())?;
        }
        if original != changed {
            self.replace_range(start..end, &changed)?;
            self.select(anchor, false);
            self.select(head, true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

    fn sample(ext: &str, text: &str) -> Result<(tempfile::TempDir, Session)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(format!("edit.{ext}"));
        fs::write(&path, text)?;
        let mut session = Session::new(Document::open(&path)?, 1)?;
        session.select(session.doc.len(), false);
        Ok((dir, session))
    }
    fn type_chars(s: &mut Session, text: &str) -> Result<()> {
        for c in text.encode_utf16() {
            s.insert_char(c)?;
        }
        Ok(())
    }
    fn press(s: &mut Session, key: VIRTUAL_KEY, shift: bool) -> Result<()> {
        assert!(s.key(HWND::default(), key, key == VK_Z, shift, 20)?);
        Ok(())
    }
    fn text(s: &mut Session) -> Result<String> {
        Ok(s.doc.read_text(0, 65536)?)
    }

    #[test]
    fn enter_preserves_crlf_indents_pair_and_undo_is_one_step() -> Result<()> {
        let (_dir, mut s) = sample("ts", "fn()\r\n  if (ok) ")?;
        type_chars(&mut s, "{")?;
        press(&mut s, VK_RETURN, false)?;
        assert_eq!(text(&mut s)?, "fn()\r\n  if (ok) {\r\n    \r\n  }");
        assert_eq!(s.doc.position_utf16(s.head)?, (2, 4));
        press(&mut s, VK_Z, false)?;
        assert_eq!(text(&mut s)?, "fn()\r\n  if (ok) {}");
        Ok(())
    }

    #[test]
    fn colon_and_comment_context_and_existing_tab_style() -> Result<()> {
        for (ext, source, spacing) in [
            ("py", "def 代码():", "    "),
            ("yaml", "key:", "  "),
            ("rs", "    // {", "    "),
            ("ts", "\tif (x) {", "\t\t"),
            ("txt", "a:", ""),
        ] {
            let (_dir, mut s) = sample(ext, source)?;
            press(&mut s, VK_RETURN, false)?;
            assert_eq!(text(&mut s)?, format!("{source}\n{spacing}"));
        }
        Ok(())
    }

    #[test]
    fn paired_closers_skip_only_generated_text_and_keep_ime_literal() -> Result<()> {
        let (_dir, mut s) = sample("ts", "")?;
        type_chars(&mut s, "([")?;
        assert_eq!(text(&mut s)?, "([])");
        press(&mut s, VK_BACK, false)?;
        assert_eq!(text(&mut s)?, "()");
        s.insert_text("中文(😀")?;
        let before = s.doc.revision();
        type_chars(&mut s, ")")?;
        assert_eq!(s.doc.revision(), before);
        assert_eq!(text(&mut s)?, "(中文(😀)");
        s.insert_text("()")?;
        press(&mut s, VK_LEFT, false)?;
        press(&mut s, VK_BACK, false)?;
        assert_eq!(text(&mut s)?, "(中文(😀))");
        Ok(())
    }
    #[test]
    fn quote_context_does_not_pair_comments_literals_or_rust_lifetimes() -> Result<()> {
        for (ext, source, ch) in [
            ("rs", "&", "'"),
            ("ts", "// ", "("),
            ("js", "let x = \"", "{"),
            ("txt", "", "["),
        ] {
            let (_dir, mut s) = sample(ext, source)?;
            type_chars(&mut s, ch)?;
            assert_eq!(text(&mut s)?, format!("{source}{ch}"));
        }
        let (_dir, mut s) = sample("js", "")?;
        type_chars(&mut s, "\"🦀\"")?;
        assert_eq!(text(&mut s)?, "\"🦀\"");
        Ok(())
    }
    #[test]
    fn external_edit_invalidates_tracked_pair() -> Result<()> {
        let (_dir, mut s) = sample("ts", "")?;
        type_chars(&mut s, "(")?;
        s.doc.replace(0..2, "ab")?;
        press(&mut s, VK_BACK, false)?;
        assert_eq!(text(&mut s)?, "b");
        Ok(())
    }
    #[test]
    fn wrapping_unicode_preserves_reverse_selection() -> Result<()> {
        let (_dir, mut s) = sample("rs", "例🦀")?;
        s.select(0, true);
        type_chars(&mut s, "[")?;
        assert_eq!(text(&mut s)?, "[例🦀]");
        assert_eq!((s.anchor, s.head), (8, 1));
        press(&mut s, VK_Z, false)?;
        assert!(!s.doc.dirty());
        Ok(())
    }
    #[test]
    fn multiline_tabs_exclude_column_zero_and_preserve_reverse_selection() -> Result<()> {
        let source = "中\r\n🦀\r\nz";
        let (_dir, mut s) = sample("ts", source)?;
        let last = s.doc.line_start(2)?;
        s.select(last, false);
        s.select(0, true);
        press(&mut s, VK_TAB, false)?;
        assert_eq!(text(&mut s)?, "  中\r\n  🦀\r\nz");
        assert_eq!((s.anchor, s.head), (last + 4, 2));
        press(&mut s, VK_TAB, true)?;
        assert_eq!(text(&mut s)?, source);
        assert_eq!((s.anchor, s.head), (last, 0));
        press(&mut s, VK_Z, false)?;
        assert_eq!(text(&mut s)?, "  中\r\n  🦀\r\nz");
        press(&mut s, VK_Z, false)?;
        assert!(!s.doc.dirty());
        Ok(())
    }
    #[test]
    fn home_toggles_between_indentation_and_start() -> Result<()> {
        let (_dir, mut s) = sample("rs", "    let 中")?;
        press(&mut s, VK_HOME, false)?;
        assert_eq!(s.head, 4);
        press(&mut s, VK_HOME, true)?;
        assert_eq!(s.range(), 0..4);
        press(&mut s, VK_TAB, true)?;
        assert_eq!(text(&mut s)?, "let 中");
        assert_eq!(s.range(), 0..0);
        Ok(())
    }
}
