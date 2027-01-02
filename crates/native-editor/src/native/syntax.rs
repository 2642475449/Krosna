use std::{collections::HashMap, path::Path, sync::Arc};
mod checkpoints;
pub(super) mod document;
pub(super) mod scheduler;
use tree_sitter_highlight::HighlightConfiguration;

pub(in crate::native) mod xml;

// Indices shared by DirectWrite brushes and GPUI text runs. Slots 7..=11
// are reserved for the editor background, text, muted text, selection and accent.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(super) enum Token {
    Keyword,
    String,
    Number,
    Type,
    Function,
    Annotation,
    Comment,
    Property = 12,
    Builtin,
    Escape,
    Tag,
    Constant,
}

pub const EDITOR_COLOR_COUNT: usize = Token::Constant as usize + 1;

const CAPTURES: &[(&str, Token)] = &[
    ("keyword", Token::Keyword),
    ("string", Token::String),
    ("property", Token::Property),
    ("number", Token::Number),
    ("type", Token::Type),
    ("constructor", Token::Type),
    ("function", Token::Function),
    ("attribute", Token::Annotation),
    ("comment", Token::Comment),
    ("constant", Token::Constant),
    ("constant.builtin", Token::Builtin),
    ("boolean", Token::Builtin),
    ("tag", Token::Tag),
    ("escape", Token::Escape),
    ("string.escape", Token::Escape),
];

#[cfg(test)]
type Span = (u32, u32, usize);

// Read-only documents (Git blobs and fenced code) use the same query as live buffers.
pub struct Highlighter {
    xml: bool,
    config: Option<Arc<Grammar>>,
}

fn configuration(extension: &str) -> Option<Arc<Grammar>> {
    use std::sync::{Mutex, OnceLock};
    static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<Grammar>>>> = OnceLock::new();
    let registry = REGISTRY.get_or_init(Default::default);
    if let Some(config) = registry.lock().ok()?.get(extension) {
        return Some(config.clone());
    }
    let config = Arc::new(compile(extension)?);
    Some(
        registry
            .lock()
            .ok()?
            .entry(extension.to_owned())
            .or_insert(config)
            .clone(),
    )
}
struct Grammar {
    raw: HighlightConfiguration,
    kinds: Vec<Option<u8>>,
}
fn compile(extension: &str) -> Option<Grammar> {
    use tree_sitter_javascript as js;
    use tree_sitter_typescript as ts;
    const C_BUILTINS: &str = "[(true) (false) (null)] @constant.builtin";
    const JS_KEYS: &str = "(pair key: (string) @property)";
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
            [js::HIGHLIGHT_QUERY, ts::HIGHLIGHTS_QUERY, JS_KEYS].join("\n"),
        ),
        "tsx" => (
            ts::LANGUAGE_TSX,
            [
                js::HIGHLIGHT_QUERY,
                js::JSX_HIGHLIGHT_QUERY,
                ts::HIGHLIGHTS_QUERY,
                JS_KEYS,
            ]
            .join("\n"),
        ),
        "js" | "cjs" | "jsx" | "mjs" => (
            js::LANGUAGE,
            [js::HIGHLIGHT_QUERY, js::JSX_HIGHLIGHT_QUERY, JS_KEYS].join("\n"),
        ),
        "rs" => (
            tree_sitter_rust::LANGUAGE,
            // Rust groups numbers and booleans under constant.builtin upstream.
            [
                tree_sitter_rust::HIGHLIGHTS_QUERY,
                "[(integer_literal) (float_literal)] @number",
            ]
            .join("\n"),
        ),
        "py" | "pyi" => (
            tree_sitter_python::LANGUAGE,
            tree_sitter_python::HIGHLIGHTS_QUERY.into(),
        ),
        "json" | "jsonl" | "jsonc" => (
            tree_sitter_json::LANGUAGE,
            // Later matches on the same node win over the generic string rule.
            // In a clipped viewport or single history line the colon can be
            // an ERROR sibling because the opening brace is outside the slice.
            [
                tree_sitter_json::HIGHLIGHTS_QUERY,
                r#"
                (pair key: (string) @property)
                ((string) @property . (ERROR) @_separator (#eq? @_separator ":"))
            "#,
            ]
            .join("\n"),
        ),
        "go" => (
            tree_sitter_go::LANGUAGE,
            tree_sitter_go::HIGHLIGHTS_QUERY.into(),
        ),
        "c" | "h" => (
            tree_sitter_c::LANGUAGE,
            [tree_sitter_c::HIGHLIGHT_QUERY, C_BUILTINS].join("\n"),
        ),
        "cc" | "cpp" | "hpp" | "cxx" => (
            tree_sitter_cpp::LANGUAGE,
            [
                tree_sitter_c::HIGHLIGHT_QUERY,
                tree_sitter_cpp::HIGHLIGHT_QUERY,
                C_BUILTINS,
            ]
            .join("\n"),
        ),
        _ => return None,
    };
    let raw = HighlightConfiguration::new(language.into(), extension, &query, "", "").ok()?;
    let kinds: Vec<_> = raw
        .query
        .capture_names()
        .iter()
        .map(|name| {
            let mut best = None;
            let mut length = 0;
            for (target, kind) in CAPTURES {
                let n = target.split('.').count();
                if n > length && target.split('.').all(|s| name.split('.').any(|p| p == s)) {
                    best = Some(*kind as u8);
                    length = n;
                }
            }
            best
        })
        .collect();
    Some(Grammar { raw, kinds })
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
            config: configuration(&ext),
        }
    }

    pub fn spans_bytes(&mut self, text: &str) -> Vec<(std::ops::Range<usize>, u8)> {
        document::readonly(self.config.as_deref(), self.xml, text)
    }
    pub fn fenced(language: &str, text: &str) -> Vec<(std::ops::Range<usize>, u8)> {
        use std::{collections::VecDeque, sync::Mutex};
        type Entry = (String, blake3::Hash, Vec<document::Span>);
        static RECENT: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
        let name = language.to_ascii_lowercase();
        let ext = match name.as_str() {
            "javascript" => "js",
            "typescript" => "ts",
            "python" => "py",
            "rust" => "rs",
            "c++" => "cpp",
            "html" => "xml",
            other if other.len() <= 16 && other.bytes().all(|b| b.is_ascii_alphanumeric()) => other,
            _ => return vec![],
        };
        let key = blake3::hash(text.as_bytes());
        if let Some(hit) = RECENT
            .lock()
            .unwrap()
            .iter()
            .find(|(e, k, _)| e == ext && *k == key)
        {
            return hit.2.clone();
        }
        let spans = Self::new(&Path::new("snippet").with_extension(ext)).spans_bytes(text);
        if spans.len() <= 4096 {
            let mut cache = RECENT.lock().unwrap();
            if cache.len() == 32 {
                cache.pop_front();
            }
            cache.push_back((ext.to_owned(), key, spans.clone()));
        }
        spans
    }
    #[cfg(test)]
    pub(super) fn spans(&mut self, text: &str) -> Vec<Span> {
        // Byte ranges are ordered and disjoint. Convert once for DirectWrite,
        // including any unstyled gaps between tokens.
        let mut spans = Vec::new();
        let (mut byte, mut offset) = (0, 0);
        for (range, color) in self.spans_bytes(text) {
            offset += text[byte..range.start].encode_utf16().count() as u32;
            let len = text[range.clone()].encode_utf16().count() as u32;
            spans.push((offset, len, color as usize));
            byte = range.end;
            offset += len;
        }

        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_roles_match_in_editor_and_history() {
        for ext in ["json", "jsonc", "jsonl"] {
            let mut h = Highlighter::new(Path::new(&format!("file.{ext}")));
            for text in [
                r#"{"name": "krosna", "ok": true, "n": 42, "x": null}"#,
                r#"  "name": "krosna","#,
            ] {
                let bytes = h.spans_bytes(text);
                let units = h.spans(text);
                for (value, token) in [
                    (r#""name""#, Token::Property),
                    (r#""krosna""#, Token::String),
                    ("true", Token::Builtin),
                    ("42", Token::Number),
                    ("null", Token::Builtin),
                ] {
                    let Some(start) = text.find(value) else {
                        continue;
                    };
                    assert!(
                        bytes.contains(&(start..start + value.len(), token as u8)),
                        "{text}: {bytes:?}"
                    );
                    assert!(units.contains(&(start as u32, value.len() as u32, token as usize)));
                }
            }
        }
    }

    #[test]
    fn semantic_colors_across_languages() {
        for (ext, text, value, token) in [
            ("ts", "const x = {name: 'demo'};", "name", Token::Property),
            (
                "js",
                r#"const x = {"name": "demo"};"#,
                r#""name""#,
                Token::Property,
            ),
            ("tsx", "const x = <div />;", "div", Token::Tag),
            ("rs", "let x = 42;", "42", Token::Number),
            ("rs", "let x = 3.14;", "3.14", Token::Number),
            ("c", "bool ok = true;", "true", Token::Builtin),
            ("cpp", "bool ok = false;", "false", Token::Builtin),
            ("rs", "let x = true;", "true", Token::Builtin),
            ("py", "x = False", "False", Token::Builtin),
            (
                "java",
                "class A { boolean x = true; }",
                "true",
                Token::Builtin,
            ),
            ("go", "package main\nvar x = false", "false", Token::Builtin),
            ("yaml", "name: demo", "name", Token::Property),
            ("jsonc", r#"{"x": "a\nb"} // ok"#, r"\n", Token::Escape),
        ] {
            let mut h = Highlighter::new(Path::new(&format!("file.{ext}")));
            let spans = h.spans_bytes(text);
            assert!(
                spans
                    .iter()
                    .any(|(r, c)| &text[r.clone()] == value && *c == token as u8),
                "{ext}: {spans:?}"
            );
        }
    }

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
