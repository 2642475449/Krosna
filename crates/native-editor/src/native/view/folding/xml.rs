//! A cached single-line hint controls the marker. Only explicit folding scans
//! the bounded source, matching full qualified names rather than indentation.
use crate::native::syntax::xml::tags;

fn literal(line: &str) -> Option<&'static str> {
    if line.starts_with("<!--") {
        Some("-->")
    } else if line.starts_with("<![CDATA[") {
        Some("]]>")
    } else if line.starts_with("<?") {
        Some("?>")
    } else {
        None
    }
}

pub(super) fn candidate(line: &str) -> bool {
    let text = line.trim_start();
    if !text.contains('<') {
        return false;
    }
    if let Some(end) = literal(text) {
        if !text.contains(end) {
            return true;
        }
    }
    let mut stack = Vec::new();
    let mut after = 0;
    for t in tags(text) {
        after = t.end;
        if t.empty {
            continue;
        }
        let name = &text[t.name];
        if t.closing {
            if let Some(expected) = stack.pop() {
                if name != expected {
                    return false;
                }
            }
        } else {
            stack.push(name);
        }
    }
    // A start tag whose attributes continue on the next line is not yet
    // present in the tokenizer's list of complete tags.
    !stack.is_empty()
        || text[after..]
            .trim_start()
            .strip_prefix('<')
            .is_some_and(|tail| {
                !tail.contains('>')
                    && tail.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == ':')
            })
}

fn last_row(text: &str, end: usize) -> Option<u64> {
    let row = memchr::memchr_iter(b'\n', &text.as_bytes()[..end]).count() as u64;
    // Never hide an adjoining sibling or the enclosing element's closing tag.
    let suffix = text[end..].split('\n').next().unwrap_or_default();
    let last = row.saturating_sub(u64::from(!suffix.trim().is_empty()));
    (last > 0).then_some(last)
}

pub(super) fn extent(source: &str) -> Option<u64> {
    let header = source.split('\n').next()?.trim_start();
    if let Some(end) = literal(header) {
        if !header.contains(end) {
            return last_row(source, source.find(end)? + end.len());
        }
    }
    let first_end = source.find('\n')?;
    let mut stack = Vec::new();
    for tag in tags(source) {
        if stack.is_empty() && tag.start >= first_end {
            return None;
        }
        if !tag.empty {
            let name = &source[tag.name];
            if tag.closing {
                let Some(expected) = stack.pop() else {
                    continue;
                };
                if name != expected {
                    return None;
                }
            } else {
                stack.push(name);
            }
        }
        if stack.is_empty() && tag.end > first_end {
            return last_row(source, tag.end);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qualified_tags_ignore_text_literals_and_match_repeated_names() {
        let source="<a:item attr=\"x>y\">\r\n<a:item>\r\n<![CDATA[</a:item>]]>\r\n</a:item>\r\n<!-- </a:item> -->\r\n<a:item/>\r\n</a:item>\r\n<next/>";
        assert_eq!(extent(source), Some(6));
        assert_eq!(extent("<x>\n<x>\n</x>"), None);
        assert_eq!(extent("<x>\n<X>\n</x>\n</X>"), None);
        assert_eq!(extent("<x>\n<y/>\n</x><sibling/>"), Some(1));
    }
    #[test]
    fn markers_are_cached_for_real_blocks_only() {
        assert!(!candidate("    <child attr=\"yes\" />"));
        assert!(!candidate(" <foo>text</foo>"));
        assert!(!candidate("  </foo>"));
        assert!(!candidate("<!-- <foo> -->"));
        assert!(candidate(" <a:b attr=\"x\">"));
        assert!(candidate("<item"));
        assert!(candidate("<ok/><root>"));
        assert_eq!(extent("<item\n name=\"a>b\"\n/>\n<next/>"), Some(2));
        assert_eq!(extent("<ok/><root>\ntext\n</root>"), Some(2));
        assert_eq!(extent("<item/>\n<next>\n</next>"), None);
        assert_eq!(extent("<!-- note\n<fake/>\n-->"), Some(2));
        assert_eq!(extent("<![CDATA[\n<a>\n]]>"), Some(2));
    }
}
