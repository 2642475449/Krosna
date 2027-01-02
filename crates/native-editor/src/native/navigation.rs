use super::{Result, Session};

impl super::Window {
    pub(super) fn navigate_symbol(&mut self, at: u64, references: bool) -> Result<()> {
        let parsed = self.session.parsed();
        if parsed.as_ref().and_then(|p| p.code(at as usize)) == Some(false) {
            return Ok(());
        }
        let doc = &mut self.session.doc;
        if doc.len() > 2 * 1024 * 1024 {
            self.emit(super::EmbeddedEvent::Navigate(
                r#"{"tooLarge":true}"#.into(),
            ));
            return Ok(());
        }
        let mut base = at.saturating_sub(1024);
        while !doc.is_boundary(base)? {
            base += 1;
        }
        let text = doc.read_text(base, 2048)?;
        let index = (at - base) as usize;
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
        let start = text[..index].trim_end_matches(word).len();
        let end = text.len() - text[index..].trim_start_matches(word).len();
        let (start, end) = parsed
            .as_ref()
            .and_then(|p| p.tree.as_ref())
            .and_then(|t| {
                t.root_node()
                    .descendant_for_byte_range(at as usize, at as usize + 1)
            })
            .filter(|n| {
                n.kind().contains("identifier")
                    && n.start_byte() >= base as usize
                    && n.end_byte() <= base as usize + text.len()
            })
            .map(|n| (n.start_byte() - base as usize, n.end_byte() - base as usize))
            .unwrap_or((start, end));
        let symbol = &text[start..end];
        if symbol.is_empty() || symbol.len() > 256 || symbol.starts_with(char::is_numeric) {
            return Ok(());
        }
        let (line, column) = doc.position_utf16(base + start as u64)?;
        let content = if doc.dirty() {
            Some(doc.read_text(0, doc.len() as usize)?)
        } else {
            None
        };
        self.emit(super::EmbeddedEvent::Navigate(serde_json::json!({
            "line":line+1,"column":column+1,"symbol":symbol,"references":references,"content":content
        }).to_string()));
        Ok(())
    }
}

/// Keep UI-thread work bounded even for enormous generated files.
pub(super) fn matching_pair(s: &mut Session) -> Result<Option<(u64, u64)>> {
    if s.prompt.is_some() || s.anchor != s.head {
        return Ok(None);
    }
    let base = s.head.saturating_sub(1);
    let near = s.doc.read(base, 2)?;
    let bracket = |b: &u8| b"()[]{}".contains(b);
    let target = if near.get((s.head - base) as usize).is_some_and(bracket) {
        s.head
    } else if s.head > 0 && near.first().is_some_and(bracket) {
        s.head - 1
    } else {
        return Ok(None);
    };
    if let Some(parsed) = s.parsed() {
        if parsed.code(target as usize) == Some(false) {
            return Ok(None);
        }
        if let Some(pair) = parsed.pair(target as usize) {
            return Ok(Some(pair));
        }
    }
    let mut start = target.saturating_sub(32768);
    if start > 0 {
        let row = s.doc.line_of(start)?;
        start = s.doc.line_start(row + 1)?;
        if start > target {
            return Ok(None);
        }
    }
    let ext = s
        .doc
        .path()
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let hash = matches!(
        ext.as_str(),
        "py" | "pyi" | "yaml" | "yml" | "sh" | "toml" | "rb"
    );
    let slash = !hash && !matches!(ext.as_str(), "json" | "xml" | "html");
    let bytes = s.doc.read(start, 65536)?;
    Ok(scan(&bytes, (target - start) as usize, hash, slash)
        .map(|other| (target, start + other as u64)))
}
fn scan(bytes: &[u8], target: usize, hash: bool, slash: bool) -> Option<usize> {
    let mut stack = Vec::new();
    let mut quote = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == quote || (b == b'\n' && quote != 96) {
                quote = 0
            }
        } else if matches!(b, b'"' | b'\'' | 96) {
            quote = b
        } else if (hash && b == b'#') || (slash && bytes[i..].starts_with(b"//")) {
            i += memchr::memchr(b'\n', &bytes[i..])?;
        } else if slash && bytes[i..].starts_with(b"/*") {
            i += memchr::memmem::find(&bytes[i + 2..], b"*/")? + 4;
            continue;
        } else if matches!(b, b'(' | b'[' | b'{') {
            stack.push((b, i))
        } else if matches!(b, b')' | b']' | b'}') {
            match stack.pop() {
                Some((open, pos))
                    if matches!((open, b), (b'(', b')') | (b'[', b']') | (b'{', b'}')) =>
                {
                    if pos == target {
                        return Some(i);
                    }
                    if i == target {
                        return Some(pos);
                    }
                }
                _ => stack.clear(),
            }
        }
        i += 1;
    }
    None
}

/// Include the terminator even when dragging upward over CRLF lines.
pub(super) fn select_lines(s: &mut Session, anchor: u64, row: u64) -> Result<()> {
    let last = s.doc.line_count() - 1;
    let (anchor, row) = (anchor.min(last), row.min(last));
    let (a, b) = if row >= anchor {
        (anchor, row + 1)
    } else {
        (anchor + 1, row)
    };
    let a = s.doc.line_start(a)?;
    let b = s.doc.line_start(b)?;
    s.select(a, false);
    s.select(b, true);
    Ok(())
}
// Bound a single movement through minified input, and never split a CRLF.
pub(super) fn word_edge_at(doc: &mut crate::Document, at: u64, left: bool) -> Result<u64> {
    let mut start = if left { at.saturating_sub(65536) } else { at };
    while !doc.is_boundary(start)? {
        start += 1;
    }
    let text = doc.read_text(start, if left { (at - start) as usize } else { 65536 })?;
    let mut chars: Box<dyn Iterator<Item = char>> = if left {
        Box::new(text.chars().rev())
    } else {
        Box::new(text.chars())
    };
    let Some(first) = chars.next() else {
        return Ok(at);
    };
    if matches!(first, '\r' | '\n') {
        return Ok(if left {
            doc.previous_char(at)?
        } else {
            doc.next_char(at)?
        });
    }
    let group = |c: char| {
        if c.is_whitespace() {
            0
        } else if c.is_alphanumeric() || matches!(c, '_' | '$') {
            1
        } else {
            2
        }
    };
    let mut n = first.len_utf8();
    for c in chars {
        if matches!(c, '\r' | '\n') || group(c) != group(first) {
            break;
        }
        n += c.len_utf8();
    }
    Ok(if left { at - n as u64 } else { at + n as u64 })
}
pub(super) fn word(s: &mut Session, left: bool, extend: bool, delete: bool) -> Result<()> {
    if delete {
        let mut range = s.range();
        if range.is_empty() {
            let at = word_edge_at(&mut s.doc, s.head, left)?;
            range = at.min(s.head)..at.max(s.head);
        }
        if !range.is_empty() {
            s.doc.replace(range.clone(), "")?;
            s.select(range.start, false);
        }
    } else {
        let at = word_edge_at(&mut s.doc, s.head, left)?;
        s.select(at, extend);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn word_selection_and_deletion_are_unicode_safe() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.java");
        std::fs::write(&path, "变量_id\r\nnext")?;
        let mut s = Session::new(crate::Document::open(path)?, 1)?;
        word(&mut s, false, true, false)?;
        assert_eq!(s.range(), 0..9);
        word(&mut s, false, false, false)?;
        assert_eq!(s.head, 11);
        word(&mut s, true, false, true)?;
        assert_eq!(s.doc.read_text(0, 64)?, "变量_idnext");
        s.doc.undo()?;
        assert_eq!(s.doc.read_text(0, 64)?, "变量_id\r\nnext");
        Ok(())
    }
    #[test]
    fn ignores_quoted_and_commented_delimiters() {
        let text = br#"{ "["; /* } */ if (value[0]) { } // }
}"#;
        assert_eq!(scan(text, 0, false, true), Some(text.len() - 1));
        assert_eq!(scan(text, text.len() - 1, false, true), Some(0));
        assert_eq!(scan(text, 3, false, true), None);
        assert_eq!(scan(b"([)]", 0, false, true), None);
        assert_eq!(scan(b"(x // y) # )", 0, true, false), Some(7));
    }
    #[test]
    fn selects_crlf_lines_and_matches_across_unicode() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Sample.java");
        std::fs::write(&file, "类 {\r\n  你好();\r\n}")?;
        let mut s = Session::new(crate::Document::open(file)?, 1)?;
        let end = s.doc.len();
        s.select(4, false);
        assert_eq!(matching_pair(&mut s)?, Some((4, end - 1)));
        s.select(end, false);
        assert_eq!(matching_pair(&mut s)?, Some((end - 1, 4)));
        select_lines(&mut s, 1, 0)?;
        assert_eq!(s.head, 0);
        assert_eq!(s.anchor, end - 1);
        select_lines(&mut s, 1, 99)?;
        assert_eq!(s.head, end);
        assert_eq!(s.anchor, 7);
        Ok(())
    }
}
