//! Bounded, syntax-aware symbol navigation. Lexical scopes resolve local
//! bindings. Cross-file hits are candidates, not language-server type inference.
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct NavigationResult {
    pub mode: &'static str,
    pub matches: Vec<Location>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Location {
    pub path: String,
    pub line: u64,
    pub column: u64,
    pub preview: String,
}

#[tauri::command]
pub async fn code_navigation(
    project_path: String,
    path: String,
    line: u64,
    column: u64,
    symbol: String,
    references: bool,
    content: Option<String>,
) -> Result<NavigationResult, String> {
    super::run_background_task("代码导航", move || {
        navigate(
            &project_path,
            &path,
            line,
            column,
            &symbol,
            references,
            content,
        )
    })
    .await
}

use std::{
    fs::{self, File},
    io::Read,
    ops::Range,
    path::{Component, Path},
    time::{Duration, Instant},
};
use tree_sitter::{Language, Node, ParseOptions, Parser};

const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const MAX_HITS: usize = 200;
const MAX_OCCURRENCES: usize = 2048;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Java,
    Ts,
    Tsx,
    Js,
    Python,
    Rust,
    Go,
    C,
    Cpp,
}
impl Lang {
    fn detect(path: &Path) -> Option<Self> {
        Some(
            match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
                "java" => Self::Java,
                "ts" | "mts" | "cts" => Self::Ts,
                "tsx" => Self::Tsx,
                "js" | "jsx" | "mjs" | "cjs" => Self::Js,
                "py" | "pyi" => Self::Python,
                "rs" => Self::Rust,
                "go" => Self::Go,
                "c" => Self::C,
                "cpp" | "cc" | "cxx" | "h" | "hpp" | "hxx" => Self::Cpp,
                _ => return None,
            },
        )
    }
    fn grammar(self) -> Language {
        match self {
            Self::Java => tree_sitter_java::LANGUAGE,
            Self::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
            Self::Js => tree_sitter_javascript::LANGUAGE,
            Self::Python => tree_sitter_python::LANGUAGE,
            Self::Rust => tree_sitter_rust::LANGUAGE,
            Self::Go => tree_sitter_go::LANGUAGE,
            Self::C => tree_sitter_c::LANGUAGE,
            Self::Cpp => tree_sitter_cpp::LANGUAGE,
        }
        .into()
    }
    fn family(self) -> Self {
        match self {
            Self::Tsx | Self::Js => Self::Ts,
            Self::Cpp => Self::C,
            other => other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Type,
    Function,
    Value,
}

struct Declaration {
    kind: Kind,
    scope: Range<usize>,
    local: bool,
}

struct Hit {
    start: usize,
    line: usize,
    line_start: usize,
    declaration: Option<Declaration>,
    owner: Option<String>,
    receiver: Option<String>,
    type_name: bool,
    call: bool,
    java: bool,
}

fn is_type(k: &str) -> bool {
    matches!(
        k,
        "class_declaration"
            | "class_definition"
            | "interface_declaration"
            | "record_declaration"
            | "enum_declaration"
            | "type_alias_declaration"
            | "enum_item"
            | "trait_item"
            | "struct_item"
            | "type_item"
            | "struct_specifier"
            | "class_specifier"
            | "type_spec"
    )
}

fn is_function(k: &str) -> bool {
    matches!(
        k,
        "function_item"
            | "function_signature_item"
            | "function_declaration"
            | "function_definition"
            | "method_definition"
            | "method_declaration"
            | "method_signature"
            | "constructor_declaration"
            | "arrow_function"
            | "lambda_expression"
            | "function_expression"
    )
}

fn classify(node: Node, lang: Lang) -> Option<Kind> {
    let p = node.parent()?;
    let field = |key: &str| p.child_by_field_name(key) == Some(node);
    let k = p.kind();
    if field("name") {
        if is_type(k) {
            return Some(Kind::Type);
        }
        if is_function(k) {
            return Some(Kind::Function);
        }
        if matches!(
            k,
            "variable_declarator"
                | "formal_parameter"
                | "catch_formal_parameter"
                | "enhanced_for_statement"
                | "public_field_definition"
                | "field_definition"
                | "property_signature"
                | "field_declaration"
                | "const_item"
                | "static_item"
                | "var_spec"
                | "const_spec"
                | "parameter_declaration"
                | "default_parameter"
                | "typed_default_parameter"
                | "enum_constant"
        ) {
            return Some(Kind::Value);
        }
    }
    match k {
        "let_declaration" | "parameter" | "required_parameter" | "optional_parameter"
            if field("pattern") =>
        {
            Some(Kind::Value)
        }
        "parameters" | "formal_parameters" | "typed_parameter" | "inferred_parameters" => {
            Some(Kind::Value)
        }
        "assignment" if lang == Lang::Python && field("left") => Some(Kind::Value),
        "for_statement" if lang == Lang::Python && field("left") => Some(Kind::Value),
        "expression_list"
            if lang == Lang::Go
                && p.parent().is_some_and(|g| {
                    g.kind() == "short_var_declaration" && g.child_by_field_name("left") == Some(p)
                }) =>
        {
            Some(Kind::Value)
        }
        "function_declarator" if field("declarator") => Some(Kind::Function),
        "parameter_declaration" | "declaration" | "init_declarator" | "field_declaration"
            if field("declarator") =>
        {
            Some(Kind::Value)
        }
        _ => None,
    }
}

fn analyze(lang: Lang, src: &str, node: Node) -> Option<Hit> {
    if !matches!(
        node.kind(),
        "identifier"
            | "property_identifier"
            | "type_identifier"
            | "field_identifier"
            | "shorthand_property_identifier"
            | "shorthand_property_identifier_pattern"
            | "namespace_identifier"
    ) {
        return None;
    }
    let kind = classify(node, lang);
    let parent = node.parent()?;
    let mut owner = None;
    let mut scope = None;
    let mut local = false;
    let mut ancestor = Some(parent);
    // A parameter is scoped to its function, not to the surrounding class.
    // A function name itself belongs to the enclosing scope.
    for _ in 0..96 {
        let Some(n) = ancestor else { break };
        let k = n.kind();
        if k.contains("comment")
            || matches!(
                k,
                "string_literal" | "char_literal" | "raw_string_literal" | "text_block"
            )
        {
            return None;
        }
        let declares_self = (kind.is_some() && n == parent && (is_type(k) || is_function(k)))
            || (kind == Some(Kind::Function)
                && parent.kind() == "function_declarator"
                && k == "function_definition");
        if !declares_self {
            if owner.is_none() && (is_type(k) || k == "impl_item") {
                if let Some(name) =
                    n.child_by_field_name(if k == "impl_item" { "type" } else { "name" })
                {
                    if name.byte_range().len() <= 128 {
                        owner = Some(src[name.byte_range()].to_owned());
                    }
                }
            }
            if is_function(k) || k == "closure_expression" || k == "lambda" {
                local = true;
                scope.get_or_insert_with(|| n.byte_range());
            } else if lang != Lang::Python
                && matches!(
                    k,
                    "block"
                        | "compound_statement"
                        | "statement_block"
                        | "for_statement"
                        | "enhanced_for_statement"
                        | "catch_clause"
                        | "for_expression"
                )
            {
                scope.get_or_insert_with(|| n.byte_range());
            } else if is_type(k) || k == "impl_item" {
                scope.get_or_insert_with(|| n.byte_range());
                break;
            }
        }
        ancestor = n.parent();
    }
    let start = node.start_byte();
    let pos = node.start_position();
    let before = src[..start].trim_end();
    let receiver = before
        .strip_suffix('.')
        .or_else(|| before.strip_suffix("::"))
        .and_then(|s| {
            let s = s.trim_end();
            let name = &s[s.trim_end_matches(identifier).len()..];
            (name.len() <= 128).then(|| name.to_owned())
        });
    Some(Hit {
        start,
        line: pos.row + 1,
        line_start: start - pos.column,
        owner,
        receiver,
        declaration: kind.map(|kind| Declaration {
            kind,
            scope: scope.unwrap_or(0..src.len()),
            local,
        }),
        type_name: node.kind() == "type_identifier",
        call: src[node.end_byte()..].trim_start().starts_with('('),
        java: lang == Lang::Java,
    })
}

fn identifier(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphanumeric()
}

// Java calls on an injected service frequently share a name with methods on
// unrelated services. Resolve straightforward fields, parameters and locals
// using the existing syntax tree, without guessing an expression's result type.
fn java_receivers(root: Node, src: &str, hits: &mut [Hit], deadline: Instant) {
    let mut seen = std::collections::HashSet::new();
    for name in hits.iter().filter_map(|hit| hit.receiver.clone()) {
        if name != "this" && name.starts_with(char::is_lowercase) {
            seen.insert(name);
        }
        if seen.len() >= 16 {
            break;
        }
    }
    for name in seen {
        let mut bindings = Vec::new();
        for (start, _) in src.match_indices(&name).take(128) {
            if Instant::now() >= deadline {
                return;
            }
            let end = start + name.len();
            let Some(n) = root.named_descendant_for_byte_range(start, end) else {
                continue;
            };
            if n.byte_range() != (start..end) || classify(n, Lang::Java) != Some(Kind::Value) {
                continue;
            }
            let Some(parent) = n.parent() else { continue };
            let decl = if parent.kind() == "variable_declarator" {
                parent.parent().unwrap_or(parent)
            } else {
                parent
            };
            let Some(ty) = decl.child_by_field_name("type") else {
                continue;
            };
            let ty = src[ty.byte_range()]
                .split('<')
                .next()
                .unwrap_or("")
                .rsplit('.')
                .next()
                .unwrap_or("");
            if ty.len() > 128 || !ty.starts_with(char::is_uppercase) {
                continue;
            }
            if let Some(binding) = analyze(Lang::Java, src, n) {
                bindings.push((binding, ty));
            }
        }
        for usage in hits
            .iter_mut()
            .filter(|h| h.receiver.as_deref() == Some(name.as_str()))
        {
            let best = bindings
                .iter()
                .filter_map(|(binding, ty)| {
                    let decl = binding.declaration.as_ref()?;
                    (decl.scope.contains(&usage.start)
                        && (!decl.local || binding.start < usage.start))
                        .then_some((decl.scope.len(), *ty))
                })
                .min();
            if let Some((_, ty)) = best {
                usage.receiver = Some(ty.to_owned());
            }
        }
    }
}

fn scan(src: &str, lang: Lang, symbol: &str, deadline: Instant) -> (Vec<Hit>, bool) {
    if !src.contains(symbol) {
        return (vec![], false);
    }
    let mut parser = Parser::new();
    if parser.set_language(&lang.grammar()).is_err() {
        return (vec![], true);
    }
    let mut timed_out = |_: &tree_sitter::ParseState| Instant::now() >= deadline;
    let Some(tree) = parser.parse_with_options(
        &mut |offset, _| src.as_bytes().get(offset..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut timed_out)),
    ) else {
        return (vec![], true);
    };
    let root = tree.root_node();
    let mut hits = Vec::new();
    for (i, _) in src.match_indices(symbol) {
        if hits.len() >= MAX_OCCURRENCES || Instant::now() >= deadline {
            return (hits, true);
        }
        let end = i + symbol.len();
        if src[..i].ends_with(identifier) || src[end..].starts_with(identifier) {
            continue;
        }
        let Some(node) = root.named_descendant_for_byte_range(i, end) else {
            continue;
        };
        if node.byte_range() == (i..end) {
            if let Some(hit) = analyze(lang, src, node) {
                hits.push(hit);
            }
        }
    }
    if lang == Lang::Java {
        java_receivers(root, src, &mut hits, deadline);
    }
    (hits, Instant::now() >= deadline)
}

impl Hit {
    fn location(&self, path: &str, src: &str) -> Location {
        let line = &src[self.line_start..];
        let at = self.start - self.line_start;
        let left = line[..at]
            .char_indices()
            .rev()
            .nth(79)
            .map_or(0, |(n, _)| n);
        let preview = line[left..]
            .chars()
            .take(260)
            .take_while(|c| *c != '\n' && *c != '\r')
            .collect::<String>();
        Location {
            path: path.to_owned(),
            line: self.line as u64,
            column: line[..at].encode_utf16().count() as u64 + 1,
            preview: preview.trim().to_owned(),
        }
    }

    fn accepts(&self, def: &Hit) -> bool {
        let Some(decl) = def.declaration.as_ref() else {
            return false;
        };
        if self.type_name && decl.kind != Kind::Type {
            return false;
        }
        if self.java && !self.type_name && self.call && decl.kind != Kind::Function {
            return false;
        }
        if self.receiver.is_some() && decl.local {
            return false;
        }
        if let Some(name) = self.receiver.as_deref() {
            if matches!(name, "this" | "self" | "Self") && self.owner != def.owner {
                return false;
            }
            if name.starts_with(char::is_uppercase)
                && name != "Self"
                && def.owner.as_deref().is_some_and(|owner| owner != name)
            {
                return false;
            }
        }
        true
    }
}

fn resolve<'a>(usage: &Hit, hits: &'a [Hit]) -> Option<&'a Hit> {
    hits.iter()
        .filter(|h| h.declaration.is_some())
        .filter(|h| {
            let decl = h.declaration.as_ref().unwrap();
            let inside = decl.scope.contains(&usage.start);
            let member = usage.receiver.is_some() && !decl.local && h.owner.is_some();
            (inside || member)
                && usage.accepts(h)
                && !(decl.local && decl.kind == Kind::Value && usage.start < h.start)
        })
        .min_by_key(|h| {
            let decl = h.declaration.as_ref().unwrap();
            (
                usage.call && decl.kind != Kind::Function,
                !decl.scope.contains(&usage.start),
                decl.scope.len(),
                h.start.abs_diff(usage.start),
            )
        })
}

fn read_source(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > MAX_FILE as u64 {
        return Err("Source exceeds 2 MiB".into());
    }
    let mut text = String::new();
    file.take(MAX_FILE as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > MAX_FILE || text.contains('\0') {
        return Err("Expected UTF-8 source up to 2 MiB".into());
    }
    Ok(text)
}

// Resolve the caret once. Recounting a long minified line per occurrence is quadratic.
fn offset(src: &str, line: u64, column: u64) -> Option<usize> {
    let mut row = 1;
    let mut start = 0;
    while row < line {
        start += src[start..].find('\n')? + 1;
        row += 1;
    }
    let mut units = 1;
    for (byte, c) in src[start..].char_indices() {
        if units == column {
            return Some(start + byte);
        }
        if c == '\n' || units > column {
            return None;
        }
        units += c.len_utf16() as u64;
    }
    (column == units).then_some(src.len())
}

impl NavigationResult {
    fn push(&mut self, hit: &Hit, path: &str, src: &str) {
        if self.matches.len() == MAX_HITS {
            self.truncated = true;
            return;
        }
        self.matches.push(hit.location(path, src));
    }
}

fn navigate(
    project: &str,
    path: &str,
    line: u64,
    column: u64,
    symbol: &str,
    references: bool,
    content: Option<String>,
) -> Result<NavigationResult, String> {
    if line == 0
        || column == 0
        || symbol.is_empty()
        || symbol.len() > 256
        || symbol.starts_with(char::is_numeric)
        || !symbol.chars().all(identifier)
    {
        return Err("Invalid symbol or position".into());
    }
    let path = path.replace('\\', "/");
    let relative = Path::new(&path);
    if project.trim().is_empty()
        || path.is_empty()
        || path.contains(':')
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("Expected a project-relative file".into());
    }
    let root = fs::canonicalize(project).map_err(|e| e.to_string())?;
    let current = fs::canonicalize(root.join(relative)).map_err(|e| e.to_string())?;
    if !current.starts_with(&root) || !current.is_file() {
        return Err("File is outside the project".into());
    }
    let mut result = NavigationResult {
        mode: if references {
            "references"
        } else {
            "definition"
        },
        matches: Vec::new(),
        truncated: false,
    };
    let Some(language) = Lang::detect(relative) else {
        return Ok(result);
    };
    let source = match content {
        Some(text) if text.len() <= MAX_FILE && !text.contains('\0') => text,
        Some(_) => return Err("Expected UTF-8 source up to 2 MiB".into()),
        None => read_source(&current)?,
    };
    let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
    let Some(at) = offset(source, line, column) else {
        return Ok(result);
    };
    let deadline = Instant::now() + Duration::from_millis(2200);
    let (hits, partial) = scan(source, language, symbol, deadline);
    result.truncated = partial;
    let Some(caret) = hits
        .iter()
        .find(|h| (h.start..=h.start + symbol.len()).contains(&at))
    else {
        return Ok(result);
    };
    let target = if caret.declaration.is_some() {
        Some(caret)
    } else {
        resolve(caret, &hits)
    };
    let references = references || caret.declaration.is_some();
    if references {
        result.mode = "references";
        for h in &hits {
            if h.declaration.is_some() {
                continue;
            }
            if resolve(h, &hits).map(|d| d.start) == target.map(|d| d.start) {
                result.push(h, &path, source);
                if result.matches.len() == MAX_HITS {
                    result.truncated = true;
                    break;
                }
            }
        }
        if target.is_some_and(|t| t.declaration.as_ref().is_some_and(|d| d.local)) {
            return Ok(result);
        }
    } else if let Some(def) = target {
        result.push(def, &path, source);
        return Ok(result);
    }
    if partial || result.truncated {
        return Ok(result);
    }
    let walker = ignore::WalkBuilder::new(&root)
        .follow_links(false)
        .require_git(false)
        .add_custom_ignore_filename(".rgignore")
        .max_depth(Some(64))
        .filter_entry(|e| {
            !e.file_type().is_some_and(|t| t.is_dir())
                || e.depth() == 0
                || !matches!(
                    e.file_name().to_str(),
                    Some(
                        "node_modules"
                            | "dist"
                            | "target"
                            | "build"
                            | "out"
                            | "vendor"
                            | "coverage"
                            | "__pycache__"
                            | "bin"
                            | "obj"
                    )
                )
        })
        .build();
    let mut bytes = 0;
    for (n, item) in walker.enumerate() {
        if n >= MAX_ENTRIES
            || Instant::now() >= deadline
            || bytes >= MAX_BYTES
            || result.matches.len() >= MAX_HITS
        {
            result.truncated = true;
            break;
        }
        let Ok(entry) = item else {
            result.truncated = true;
            continue;
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Some(lang) = Lang::detect(entry.path()) else {
            continue;
        };
        if lang.family() != language.family() {
            continue;
        }
        let Ok(full) = entry.path().canonicalize() else {
            result.truncated = true;
            continue;
        };
        if !full.starts_with(&root) || full == current {
            continue;
        }
        let Ok(text) = read_source(&full) else {
            result.truncated = true;
            continue;
        };
        bytes += text.len();
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let (others, partial) = scan(text, lang, symbol, deadline);
        result.truncated |= partial;
        if others.is_empty() {
            continue;
        }
        let file = full
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for h in &others {
            if references {
                if h.declaration.is_some()
                    || resolve(h, &others).is_some()
                    || target.is_some_and(|t| !h.accepts(t))
                {
                    continue;
                }
            } else if !caret.accepts(h) || h.declaration.as_ref().is_none_or(|d| d.local) {
                continue;
            }
            result.push(h, &file, text);
            if result.matches.len() >= MAX_HITS {
                result.truncated = true;
                break;
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn query(files: &[(&str, &str)], symbol: &str, references: bool) -> NavigationResult {
        let tmp = tempfile::tempdir().unwrap();
        let mut at = None;
        for &(file, src) in files {
            let path = tmp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            if let Some((prefix, _)) = src.split_once('|') {
                let line = prefix.lines().count()
                    + usize::from(prefix.ends_with('\n') || prefix.is_empty());
                let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count() + 1;
                at = Some((file, line as u64, column as u64));
            }
            fs::write(path, src.replace('|', "")).unwrap();
        }
        let (file, line, column) = at.unwrap();
        navigate(
            tmp.path().to_str().unwrap(),
            file,
            line,
            column,
            symbol,
            references,
            None,
        )
        .unwrap()
    }

    #[test]
    fn java_uses_nearest_scope_and_utf16_offsets() {
        let result=query(&[("Test.java", "class Test { int n;\r\n void f(int n){ /* 🦀 */ int x = |n; }\r\n void g(int n){} }")],"n",false);
        assert_eq!(result.mode, "definition");
        assert_eq!(result.matches.len(), 1);
        assert_eq!((result.matches[0].line, result.matches[0].column), (2, 13));
    }

    #[test]
    fn declaration_switches_to_usages_without_shadowed_or_quoted_matches() {
        let result=query(&[("sample.ts","const |name = 'name';\nfunction f(name: string) { return name; }\n// name\nconsole.log(name);")],"name",false);
        assert_eq!(result.mode, "references");
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].line, 4);
        assert!(!result.truncated);
    }

    #[test]
    fn cross_file_calls_exclude_generated_sources_and_other_languages() {
        let result = query(
            &[
                (
                    "src/Client.java",
                    "class Client { void run(){ Service.|fetch(); } }",
                ),
                (
                    "src/Service.java",
                    "class Service { static void fetch(){} }",
                ),
                ("src/Other.java", "class Other { static void fetch(){} }"),
                (
                    "target/Service.java",
                    "class Service { static void fetch(){} }",
                ),
                ("other.ts", "function fetch() {}"),
            ],
            "fetch",
            false,
        );
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "src/Service.java");
    }

    #[test]
    fn typed_java_calls_follow_the_declared_receiver_and_respect_gitignore() {
        let files=[
            ("src/Controller.java","class Controller { Service<String> service; void fetch(){} void run(){ service.|fetch(); } }"),
            ("src/Service.java","class Service { void fetch(){} }"),
            ("src/Other.java","class Other { void fetch(){} }"),
            ("generated/Service.java","class Service { void fetch(){} }"),
            (".gitignore","generated/\n"),
        ];
        let result = query(&files, "fetch", false);
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "src/Service.java");
    }

    #[test]
    fn reverse_project_search_skips_calls_to_other_objects() {
        let files = [
            (
                "src/Controller.java",
                "class C { void run(Service x, Other y){ x.fetch(); y.fetch(); } }",
            ),
            ("src/Service.java", "class Service { void |fetch(){} }"),
        ];
        let result = query(&files, "fetch", false);
        assert_eq!(result.mode, "references");
        assert_eq!(result.matches.len(), 1);
        assert_eq!(result.matches[0].path, "src/Controller.java");
    }

    #[test]
    fn force_references_skips_other_functions_and_excludes_non_tokens() {
        let result = query(
            &[(
                "x.rs",
                "fn a(){ let foo = 1; let a = |foo + foo; }\nfn b(){ let foo = 2; dbg!(foo); }",
            )],
            "foo",
            true,
        );
        assert_eq!(result.mode, "references");
        assert_eq!(result.matches.len(), 2);
        assert!(result.matches.iter().all(|m| m.line == 1));
        for src in [
            "// |foo\nfn foo(){}",
            r#"fn x(){let x = "|foo"; }"#,
            "fn |foobar(){}",
        ] {
            assert!(query(&[("x.rs", src)], "foo", false).matches.is_empty());
        }
    }

    #[test]
    fn language_declarations_are_found_in_their_own_file() {
        for (file, src) in [
            ("a.py", "def greet():\n    pass\n|greet()"),
            (
                "a.go",
                "package main\nfunc greet(){}\nfunc main(){|greet()}",
            ),
            ("a.c", "void greet(){}\nvoid f(){|greet();}"),
            ("a.cpp", "void greet(){}\nvoid f(){|greet();}"),
            ("a.js", "const greet = () => {};\n|greet();"),
            ("a.tsx", "function greet(){}\n|greet();"),
            ("a.rs", "fn greet(){}\nfn main(){|greet();}"),
        ] {
            let result = query(&[(file, src)], "greet", false);
            assert_eq!(result.matches.len(), 1, "{file}");
            assert!(result.matches[0].preview.contains("greet"));
        }
    }

    #[test]
    fn uses_edited_content_rejects_traversal_and_limits_output() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("main.py"), "").unwrap();
        let check = |file: &str, s: String| {
            navigate(
                root.path().to_str().unwrap(),
                file,
                1,
                5,
                "name",
                false,
                Some(s),
            )
        };
        let result = check(
            "main.py",
            format!("def name(): pass\n{}", "name()\n".repeat(260)),
        )
        .unwrap();
        assert!(result.truncated);
        assert_eq!(result.matches.len(), MAX_HITS);
        assert!(check("../main.py", String::new()).is_err());
        assert!(check(root.path().join("main.py").to_str().unwrap(), String::new()).is_err());
        assert!(check("main.py", "x".repeat(MAX_FILE + 1)).is_err());
    }
}
