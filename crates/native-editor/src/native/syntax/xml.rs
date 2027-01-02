//! One forward scan for bounded XML fragments. A viewport need not contain a
//! document root or balanced elements. Only complete tags participate in pairing.
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::native) struct Tag {
    pub name: Range<usize>,
    pub start: usize,
    pub end: usize,
    pub closing: bool,
    pub empty: bool,
}

pub(in crate::native) fn tags(text: &str) -> Vec<Tag> {
    let mut out = Vec::new();
    scan::<false>(text, |tag| out.push(tag), |_, _| {});
    out
}

pub(super) fn spans_bytes(text: &str) -> Vec<(Range<usize>, u8)> {
    let mut out = Vec::new();
    scan::<true>(
        text,
        |_| {},
        |r, color| {
            if !r.is_empty() {
                out.push((r, color as u8));
            }
        },
    );
    out
}

#[cfg(test)]
pub(super) fn spans(text: &str) -> Vec<super::Span> {
    let mut out = Vec::new();
    let (mut byte, mut units) = (0, 0);
    scan::<true>(
        text,
        |_| {},
        |r, color| {
            if r.is_empty() {
                return;
            }
            units += text[byte..r.start].encode_utf16().count() as u32;
            let len = text[r.clone()].encode_utf16().count() as u32;
            out.push((units, len, color));
            byte = r.end;
            units += len;
        },
    );
    out
}

fn through(s: &str, from: usize, end: &str) -> usize {
    s[from..]
        .find(end)
        .map_or(s.len(), |n| from + n + end.len())
}

fn declaration_end(s: &str, mut i: usize) -> usize {
    // An internal subset may itself contain many '>' tokens, including in
    // quoted entity values or comments containing a literal ']'.
    let mut nesting = 0usize;
    while i < s.len() {
        match s.as_bytes()[i] {
            b'<' if s[i..].starts_with("<!--") => i = through(s, i + 4, "-->"),
            b'\'' | b'"' => i = quoted_end(s, i),
            b'[' => {
                nesting += 1;
                i += 1;
            }
            b']' => {
                nesting = nesting.saturating_sub(1);
                i += 1;
            }
            b'>' if nesting == 0 => return i + 1,
            _ => i += 1,
        }
    }
    i
}

fn quoted_end(s: &str, i: usize) -> usize {
    let quote = s.as_bytes()[i];
    memchr::memchr(quote, &s.as_bytes()[i + 1..]).map_or(s.len(), |n| i + 2 + n)
}

fn name_end(bytes: &[u8], mut i: usize) -> usize {
    while let Some(&ch) = bytes.get(i) {
        if !ch.is_ascii_alphanumeric() && ch < 128 && !b"_:-.".contains(&ch) {
            break;
        }
        i += 1;
    }
    i
}

fn value(s: &str, r: Range<usize>, quoted: bool, emit: &mut impl FnMut(Range<usize>, usize)) {
    let mut at = r.start;
    let text = &s[r.clone()];
    if !quoted {
        let v = text.trim();
        let boolean = matches!(v, "true" | "false");
        if boolean
            || (v.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+')
                && v.parse::<f64>().is_ok())
        {
            let start = at + text.len() - text.trim_start().len();
            emit(
                start..start + v.len(),
                if boolean {
                    super::Token::Builtin
                } else {
                    super::Token::Number
                } as usize,
            );
            return;
        }
    }
    while let Some(pos) = s[at..r.end].find("${") {
        let start = at + pos;
        let Some(len) = s[start + 2..r.end].find('}') else {
            break;
        };
        if quoted {
            emit(at..start, 1);
        }
        at = start + len + 3;
        emit(start..at, 3);
    }
    if quoted {
        emit(at..r.end, 1);
    }
}

fn scan<const HIGHLIGHT: bool>(
    s: &str,
    mut tag: impl FnMut(Tag),
    mut emit: impl FnMut(Range<usize>, usize),
) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        if b[i] != b'<' {
            i += memchr::memchr(b'<', &b[i..]).unwrap_or(b.len() - i);
            if HIGHLIGHT {
                value(s, start..i, false, &mut emit);
            }
            continue;
        }
        let tail = &s[i..];
        if tail.starts_with("<!--") {
            i = through(s, i + 4, "-->");
            emit(start..i, 6);
            continue;
        }
        if tail.starts_with("<![CDATA[") {
            i = through(s, i + 9, "]]>");
            emit(start..start + 9, 9);
            if s[start + 9..i].ends_with("]]>") {
                emit(i - 3..i, 9);
            }
            continue;
        }
        if tail.starts_with("<!") {
            i = declaration_end(s, i + 2);
            emit(start..i, 9);
            continue;
        }
        if tail.starts_with("<?") {
            i = through(s, i + 2, "?>");
            emit(start..i, 9);
            continue;
        }
        let closing = tail.starts_with("</");
        i += if closing { 2 } else { 1 };
        emit(start..i, 9);
        let name = i..name_end(b, i);
        if name.is_empty() {
            continue;
        }
        emit(name.clone(), super::Token::Tag as usize);
        i = name.end;
        while i < b.len() {
            match b[i] {
                b'<' => break,
                b'>' | b'/' if b[i] == b'>' || b.get(i + 1) == Some(&b'>') => {
                    let empty = b[i] == b'/';
                    let end = i + if empty { 2 } else { 1 };
                    emit(i..end, 9);
                    tag(Tag {
                        name,
                        start,
                        end,
                        closing,
                        empty,
                    });
                    i = end;
                    break;
                }
                b'"' | b'\'' => {
                    let end = quoted_end(s, i);
                    if HIGHLIGHT {
                        value(s, i..end, true, &mut emit);
                    }
                    i = end;
                }
                b'=' => {
                    emit(i..i + 1, 9);
                    i += 1;
                }
                _ => {
                    let end = name_end(b, i);
                    if end > i {
                        emit(i..end, 5);
                        i = end;
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::syntax::Highlighter;
    use std::path::Path;

    #[test]
    fn pairing_uses_exclusive_byte_ranges_and_ignores_markup_in_literals() {
        let s = r#"<?xml version="1.0"?>
        <!DOCTYPE p [<!ENTITY e "<bogus/>"><!-- ]> <bad> -->]>
        <p:项目
          x='a > b' y="🦀/>">
          <!-- <bad> --> <![CDATA[<bad>]]> <?demo <fake> ?>
          <dependency />
        </p:项目>"#;
        let t = tags(s);
        assert_eq!(t.len(), 3);
        assert_eq!(&s[t[0].name.clone()], "p:项目");
        assert!(!t[0].closing && !t[0].empty);
        assert!(s[t[0].start..t[0].end].ends_with("🦀/>\">"));
        assert!(t[1].empty);
        assert_eq!(&s[t[1].start..t[1].end], "<dependency />");
        assert!(t[2].closing);
        assert_eq!(&s[t[2].start..t[2].end], "</p:项目>");
    }

    #[test]
    fn maven_fragment_colors_and_utf16_offsets() {
        let s = r#"中文🦀</version><a prefix='${base}/path' foo="x">${project.version}</a>
        <flag>true</flag><count> 42 </count><!-- 注释 --><name>demo</name>"#;
        let mut h = Highlighter::new(Path::new("POM.XML"));
        let units: Vec<_> = s.encode_utf16().collect();
        let tokens: Vec<_> = h
            .spans(s)
            .into_iter()
            .map(|(at, len, color)| {
                (
                    String::from_utf16(&units[at as usize..(at + len) as usize]).unwrap(),
                    color,
                )
            })
            .collect();
        for (value, color) in [
            ("</", 9),
            ("version", super::super::Token::Tag as usize),
            ("prefix", 5),
            ("\"x\"", 1),
            ("${base}", 3),
            ("/path'", 1),
            ("${project.version}", 3),
            ("42", 2),
            ("true", super::super::Token::Builtin as usize),
            ("<!-- 注释 -->", 6),
        ] {
            assert!(
                tokens.contains(&(value.to_owned(), color)),
                "{value}: {tokens:?}"
            );
        }
        assert!(!tokens.iter().any(|(text, _)| text == "demo"));
    }

    #[test]
    fn incomplete_fragments_never_emit_incomplete_pairs() {
        for source in [
            "<!-- <foo>",
            "<![CDATA[<foo>",
            "<foo a='abc",
            "<?pi <foo>",
            "<!DOCTYPE x [ <foo>",
            "<foo",
            "<",
        ] {
            assert!(tags(source).is_empty());
            assert!(!spans(source).is_empty());
        }
        let s = "<p:项目 data='🦀${x}'><!-- 😀 --><![CDATA[ok]]></p:项目>";
        for (i, _) in s.char_indices() {
            for part in [&s[..i], &s[i..]] {
                let ranges = spans(part);
                assert!(ranges.windows(2).all(|p| p[0].0 + p[0].1 <= p[1].0));
            }
        }
    }
}
