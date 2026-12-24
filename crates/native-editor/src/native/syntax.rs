use std::{collections::HashMap, path::Path};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter as Engine};

pub(in crate::native) mod xml;

type Span = (u32, u32, usize);

// The renderer supplies bounded visible fragments. Never parse or retain an entire large file.
pub struct Highlighter {
    xml: bool,
    engine: Engine,
    config: Option<HighlightConfiguration>,
    cache: HashMap<String, Vec<Span>>,
}

fn configuration(extension: &str) -> Option<HighlightConfiguration> {
    use tree_sitter_javascript as js;
    use tree_sitter_typescript as ts;
    let (language, query) = match extension {
        "java" => (
            tree_sitter_java::LANGUAGE,
            tree_sitter_java::HIGHLIGHTS_QUERY.into(),
        ),
        "yaml" | "yml" => (
            tree_sitter_yaml::LANGUAGE,
            tree_sitter_yaml::HIGHLIGHTS_QUERY.into(),
        ),
        "ts" | "mts" | "cts" => (
            ts::LANGUAGE_TYPESCRIPT,
            [js::HIGHLIGHT_QUERY, ts::HIGHLIGHTS_QUERY].join("\n"),
        ),
        "tsx" => (
            ts::LANGUAGE_TSX,
            [
                js::HIGHLIGHT_QUERY,
                js::JSX_HIGHLIGHT_QUERY,
                ts::HIGHLIGHTS_QUERY,
            ]
            .join("\n"),
        ),
        "js" | "cjs" | "jsx" | "mjs" => (
            js::LANGUAGE,
            [js::HIGHLIGHT_QUERY, js::JSX_HIGHLIGHT_QUERY].join("\n"),
        ),
        "rs" => (
            tree_sitter_rust::LANGUAGE,
            tree_sitter_rust::HIGHLIGHTS_QUERY.into(),
        ),
        "py" | "pyi" => (
            tree_sitter_python::LANGUAGE,
            tree_sitter_python::HIGHLIGHTS_QUERY.into(),
        ),
        "json" | "jsonl" => (
            tree_sitter_json::LANGUAGE,
            tree_sitter_json::HIGHLIGHTS_QUERY.into(),
        ),
        "go" => (
            tree_sitter_go::LANGUAGE,
            tree_sitter_go::HIGHLIGHTS_QUERY.into(),
        ),
        "c" | "h" => (
            tree_sitter_c::LANGUAGE,
            tree_sitter_c::HIGHLIGHT_QUERY.into(),
        ),
        "cc" | "cpp" | "hpp" | "cxx" => (
            tree_sitter_cpp::LANGUAGE,
            [
                tree_sitter_c::HIGHLIGHT_QUERY,
                tree_sitter_cpp::HIGHLIGHT_QUERY,
            ]
            .join("\n"),
        ),
        _ => return None,
    };
    let mut config =
        HighlightConfiguration::new(language.into(), extension, &query, "", "").ok()?;
    config.configure(&[
        "keyword",
        "string",
        "number",
        "type",
        "function",
        "attribute",
        "comment",
        "constant",
        "boolean",
        "constructor",
        "tag",
        "escape",
        "property",
    ]);
    Some(config)
}

pub(super) fn is_xml(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            [
                "xml", "pom", "xsd", "xsl", "xslt", "svg", "xhtml", "wsdl", "fxml",
            ]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
        })
}

impl Highlighter {
    pub fn new(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        Self {
            xml: is_xml(path),
            engine: Engine::new(),
            config: configuration(&ext),
            cache: HashMap::new(),
        }
    }

    pub fn spans_bytes(&mut self, text: &str) -> Vec<(std::ops::Range<usize>, u8)> {
        if text.is_empty() || text.len() > 32768 {
            return Vec::new();
        }
        if self.xml {
            return xml::spans(text)
                .into_iter()
                .filter_map(|(utf16_start, utf16_len, color)| {
                    let mut byte_start = None;
                    let mut byte_end = None;
                    let mut units = 0u32;
                    for (bi, ch) in text.char_indices() {
                        if units == utf16_start {
                            byte_start = Some(bi);
                        }
                        units += ch.len_utf16() as u32;
                        if units == utf16_start + utf16_len {
                            byte_end = Some(bi + ch.len_utf8());
                            break;
                        }
                    }
                    Some((byte_start?..byte_end?, color.min(6) as u8))
                })
                .collect();
        }
        let Some(config) = self.config.as_ref() else {
            return Vec::new();
        };
        let Ok(events) = self
            .engine
            .highlight(config, text.as_bytes(), None, |_| None)
        else {
            return Vec::new();
        };
        let mut stack = Vec::new();
        let mut spans = Vec::new();
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(h)) => stack.push(match h.0 {
                    7 | 8 => 2,
                    9 | 12 => 3,
                    10 => 0,
                    11 => 1,
                    index => index.min(6),
                } as u8),
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    if let Some(&color) = stack.last() {
                        if start < end && text.is_char_boundary(start) && text.is_char_boundary(end)
                        {
                            spans.push((start..end, color));
                        }
                    }
                }
                Err(_) => return Vec::new(),
            }
        }
        spans
    }

    pub(super) fn spans(&mut self, text: &str) -> Vec<Span> {
        if text.is_empty() || text.len() > 32768 {
            return Vec::new();
        }
        if self.xml {
            return xml::spans(text);
        }
        let Some(config) = self.config.as_ref() else {
            return Vec::new();
        };
        if let Some(hit) = self.cache.get(text) {
            return hit.clone();
        }
        let Ok(events) = self
            .engine
            .highlight(config, text.as_bytes(), None, |_| None)
        else {
            return Vec::new();
        };
        let mut stack = Vec::new();
        let mut spans = Vec::new();
        let mut offset = 0;
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(h)) => stack.push(match h.0 {
                    7 | 8 => 2,
                    9 | 12 => 3,
                    10 => 0,
                    11 => 1,
                    index => index,
                }),
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let Some(source) = text.get(start..end) else {
                        return Vec::new();
                    };
                    let len = source.encode_utf16().count() as u32;
                    if let Some(&color) = stack.last() {
                        spans.push((offset, len, color));
                    }
                    offset += len;
                }
                Err(_) => return Vec::new(),
            }
        }
        if self.cache.len() >= 512 {
            self.cache.clear();
        }
        if text.len() <= 1024 {
            self.cache.insert(text.to_owned(), spans.clone());
        }
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grammar_queries_compile_and_match() {
        for ext in ["ts", "tsx", "jsx", "rs", "go", "py", "json", "c", "cpp"] {
            let mut h = Highlighter::new(Path::new(&format!("file.{ext}")));
            assert!(h.config.is_some(), "{ext}");
            assert!(!h.spans("42").is_empty(), "{ext}");
        }
    }
    #[test]
    fn highlights_spring_annotations_and_build_configuration() {
        for (name, text, expected) in [
            (
                "Main.java",
                "@SpringBootApplication public class Main {}",
                "SpringBootApplication",
            ),
            ("pom.xml", "<project><name>demo</name></project>", "project"),
            ("application.yml", "server:\n  port: 8080", "8080"),
        ] {
            let mut h = Highlighter::new(Path::new(name));
            let start = text.find(expected).unwrap() as u32;
            assert!(
                h.spans(text)
                    .iter()
                    .any(|&(at, len, _)| at <= start && at + len >= start + expected.len() as u32),
                "{name}"
            );
        }
    }
    #[test]
    fn offsets_are_directwrite_utf16_units() {
        let mut h = Highlighter::new(Path::new("file.rs"));
        let line = "let x = \"中文🦀\"; // ok";
        let offset = line.split("//").next().unwrap().encode_utf16().count() as u32;
        assert!(h.spans(line).contains(&(offset, 5, 6)));
        assert_eq!(h.spans(line), h.spans(line));
        assert!(h.spans(&"a".repeat(32769)).is_empty());
    }
}
