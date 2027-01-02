//! Syntax belongs to a document version. Display coordinates never enter the parser.
use super::{configuration, is_xml, xml, Grammar};
use crate::snapshot::{DocumentSnapshot, Version};
use std::{
    collections::BTreeMap,
    ops::Range,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tree_sitter::{Node, ParseOptions, Parser, QueryCursor, StreamingIterator, Tree};

// Prefer the identifier row over annotations or decorators above it.
fn heading(node: Node<'_>) -> Option<usize> {
    match node.kind() {
        "class_declaration"
        | "interface_declaration"
        | "record_declaration"
        | "enum_declaration"
        | "annotation_type_declaration"
        | "constructor_declaration"
        | "compact_constructor_declaration"
        | "method_declaration"
        | "method_definition"
        | "function_declaration"
        | "generator_function_declaration"
        | "class_definition"
        | "function_definition"
        | "function_item"
        | "impl_item"
        | "trait_item"
        | "mod_item"
        | "enum_item"
        | "struct_item"
        | "type_spec"
        | "namespace_definition"
        | "class_specifier"
        | "struct_specifier"
        | "pair"
        | "block_mapping_pair"
        | "internal_module" => {}
        "variable_declarator"
            if node
                .child_by_field_name("value")
                .is_some_and(|n| matches!(n.kind(), "arrow_function" | "function_expression")) => {}
        _ => return None,
    }
    let start = node
        .child_by_field_name("name")
        .or_else(|| node.child_by_field_name("declarator"))
        .unwrap_or(node);
    Some(start.start_position().row)
}

pub(crate) type Span = (Range<usize>, u8);
const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_NODES: usize = 500_000;
const MAX_SPANS: usize = 4 * 1024 * 1024 / std::mem::size_of::<Span>();
pub(crate) struct Parsed {
    fallback: super::checkpoints::Checkpoints,
    pub version: Version,
    pub tree: Option<Tree>,
    config: Option<Arc<Grammar>>,
    pub xml: Option<Arc<Xml>>,
    pub headings: Arc<[(u64, u64)]>,
    pub folds: BTreeMap<u64, u64>,
    pub cost: usize,
    pub changes: Vec<Range<usize>>,
    pub incremental: bool,
    pub predecessor: Option<Version>,
}
pub(crate) struct Xml {
    pub source: String,
    pub pairs: Vec<(xml::Tag, xml::Tag)>,
    colors: Vec<Span>,
    tags: Vec<xml::Tag>,
}
impl Parsed {
    pub fn build(
        path: &Path,
        source: &DocumentSnapshot,
        old: Option<&Parsed>,
        cancel: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut scopes = vec![];
        let version = source.version;
        let mut result = Self {
            fallback: super::checkpoints::Checkpoints::new(&ext),
            version,
            tree: None,
            config: None,
            xml: None,
            headings: Default::default(),
            folds: BTreeMap::new(),
            cost: 0,
            changes: vec![],
            incremental: false,
            predecessor: old.map(|p| p.version),
        };
        if cancel() || source.stale() {
            return None;
        }
        if source.len() > MAX_BYTES || source.lines() > 300_000 {
            return Some(result);
        }

        if is_xml(path) {
            if source.len() > 5 * 1024 * 1024 {
                return Some(result);
            }
            let text = String::from_utf8(source.read(0, source.len()).ok()?).ok()?;
            // A complete closing '>' is a safe scanner restart, even when the
            // edit is inside CDATA, an attribute, a comment or a declaration.
            let mut tags = vec![];
            let mut colors = vec![];
            let mut restart = 0;
            if let Some(previous) = old.and_then(|p| p.xml.as_ref().zip(source.edits(p.version))) {
                let (prior, edits) = previous;
                let first = edits.iter().map(|e| e.start_byte).min().unwrap_or(0);
                let keep = prior.tags.partition_point(|t| t.end <= first);
                if keep > 0 {
                    restart = prior.tags[keep - 1].end;
                    tags.extend_from_slice(&prior.tags[..keep]);
                    let count = prior.colors.partition_point(|(r, _)| r.end <= restart);
                    colors.extend_from_slice(&prior.colors[..count]);
                    result.incremental = true;
                    result.changes.push(restart..source.len());
                }
            }
            let suffix = &text[restart..];
            for mut t in xml::tags(suffix) {
                t.name = t.name.start + restart..t.name.end + restart;
                t.start += restart;
                t.end += restart;
                tags.push(t);
            }
            colors.extend(
                xml::spans_bytes(suffix)
                    .into_iter()
                    .map(|(r, c)| (r.start + restart..r.end + restart, c)),
            );
            let mut stack: Vec<xml::Tag> = vec![];
            let mut pairs = vec![];
            let lines: Vec<_> = memchr::memchr_iter(b'\n', text.as_bytes()).collect();
            for tag in tags.iter().cloned() {
                if tag.empty {
                    continue;
                }
                if !tag.closing {
                    stack.push(tag);
                    continue;
                }
                if let Some(open) = stack.pop() {
                    if text[open.name.clone()] != text[tag.name.clone()] {
                        stack.clear();
                        continue;
                    }
                    let a = lines.partition_point(|&i| i < open.start) as u64;
                    let b = lines.partition_point(|&i| i < tag.start) as u64;
                    if b > a {
                        result.folds.insert(a, b);
                    }
                    if b > a + 1 {
                        scopes.push((a, b));
                    }
                    pairs.push((open, tag));
                }
            }
            scopes.sort_unstable();
            result.cost = text.len()
                + colors.len() * std::mem::size_of::<Span>()
                + pairs.len() * 96
                + tags.len() * 48;
            if result.cost > 32 * 1024 * 1024 {
                scopes.clear();
                result.folds.clear();
                result.cost = 0;
                return Some(result);
            }
            result.headings = std::mem::take(&mut scopes).into();
            result.xml = Some(Arc::new(Xml {
                source: text,
                pairs,
                colors,
                tags,
            }));
            return Some(result);
        }
        let Some(config) = configuration(&ext) else {
            return Some(result);
        };
        let mut parser = Parser::new();
        parser.set_language(&config.raw.language).ok()?;
        let prior = old.and_then(|old| {
            let mut tree = old.tree.clone()?;
            for edit in source.edits(old.version)? {
                tree.edit(&edit);
                result.changes.push(edit.start_byte..edit.new_end_byte);
            }
            Some(tree)
        });
        let start = Instant::now();
        let limit = Duration::from_millis(if source.len() > 1024 * 1024 {
            1200
        } else {
            500
        });
        let mut failed = false;
        let tree = loop {
            let slice = Instant::now();
            let mut stop = |_: &tree_sitter::ParseState| {
                source.stale() || cancel() || slice.elapsed() >= Duration::from_millis(8)
            };
            let tree = parser.parse_with_options(
                &mut |at, _| {
                    source.read(at, 16384).unwrap_or_else(|_| {
                        failed = true;
                        vec![]
                    })
                },
                prior.as_ref(),
                Some(ParseOptions::new().progress_callback(&mut stop)),
            );
            if failed || cancel() || source.stale() {
                return None;
            }
            if let Some(tree) = tree {
                break tree;
            }
            if start.elapsed() > limit || slice.elapsed() < Duration::from_millis(8) {
                return Some(result);
            }
            std::thread::yield_now();
        };
        let count = tree.root_node().descendant_count();
        if count > MAX_NODES {
            return Some(result);
        }
        result.cost = count * 64;
        if let Some(prev) = prior {
            result.incremental = true;
            result
                .changes
                .extend(prev.changed_ranges(&tree).map(|r| r.start_byte..r.end_byte));
        }
        let mut cursor = tree.walk();
        let mut visited = 0;
        'walk: loop {
            visited += 1;
            if visited % 1024 == 0 && (cancel() || source.stale()) {
                return None;
            }
            let node = cursor.node();
            let a = node.start_position().row as u64;
            let b = node.end_position().row as u64;
            if b > a {
                if node.is_named() && !node.is_error() && node.parent().is_some() {
                    if let Some(row) = heading(node) {
                        if b > row as u64 + 1 {
                            scopes.push((row as u64, b))
                        }
                    }
                    if !node.has_error()
                        && (matches!(
                            node.kind(),
                            "block"
                                | "object"
                                | "array"
                                | "class_body"
                                | "statement_block"
                                | "declaration_list"
                                | "arguments"
                                | "parameters"
                                | "list"
                                | "dictionary"
                                | "tuple"
                                | "block_mapping"
                                | "block_sequence"
                                | "block_comment"
                        ) || heading(node).is_some())
                    {
                        result.folds.entry(a).or_insert(b);
                    }
                }
                if cursor.goto_first_child() {
                    continue;
                }
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    break 'walk;
                }
            }
        }
        scopes.sort_unstable_by_key(|&(a, b)| (a, std::cmp::Reverse(b)));
        scopes.dedup_by_key(|s| s.0);
        drop(cursor);
        result.cost += scopes.capacity() * 16 + result.folds.len() * 48;
        if result.cost > 32 * 1024 * 1024 {
            scopes.clear();
            result.folds.clear();
            result.cost = 0;
            return Some(result);
        }
        result.headings = std::mem::take(&mut scopes).into();
        result.tree = Some(tree);
        result.config = Some(config);
        Some(result)
    }
    pub fn query(
        &self,
        source: &DocumentSnapshot,
        range: Range<usize>,
        cancel: &dyn Fn() -> bool,
    ) -> Vec<Span> {
        if range.is_empty() || source.version != self.version || source.stale() {
            return vec![];
        }
        if let Some(xml) = &self.xml {
            let first = xml.colors.partition_point(|(r, _)| r.end <= range.start);
            return xml.colors[first..]
                .iter()
                .take_while(|(r, _)| r.start < range.end)
                .cloned()
                .collect();
        }
        let (Some(tree), Some(config)) = (&self.tree, &self.config) else {
            return self.fallback.scan(source, range, cancel);
        };
        let mut page = Vec::new();
        let mut base = 0;
        query(tree, config, range, &|| source.stale() || cancel(), |r| {
            if r.len() > 65536 {
                return vec![];
            }
            if r.start < base || r.end > base + page.len() {
                base = r.start;
                page = source.read(base, 16384.max(r.len())).unwrap_or_default();
            }
            page.get(r.start - base..r.end - base)
                .unwrap_or_default()
                .to_owned()
        })
    }
    // A change within a declaration can change captures anywhere in that
    // declaration. Reuse only complete top-level siblings preceding it.
    pub fn stable_prefix(&self) -> usize {
        if !self.incremental {
            return 0;
        }
        let Some(first) = self.changes.iter().map(|r| r.start).min() else {
            return 0;
        };
        let Some(tree) = &self.tree else { return first };
        let root = tree.root_node();
        let Some(child) = root.first_named_child_for_byte(first.saturating_sub(1)) else {
            return 0;
        };
        child.start_byte().min(first)
    }
    pub fn code(&self, at: usize) -> Option<bool> {
        let mut node = self
            .tree
            .as_ref()?
            .root_node()
            .descendant_for_byte_range(at, at)?;
        loop {
            let kind = node.kind();
            if kind.contains("comment") || kind.contains("string") || kind == "char_literal" {
                return Some(!(node.start_byte() < at && at < node.end_byte()));
            }
            if kind == "template_substitution" || kind == "interpolation" {
                return Some(true);
            }
            if node.is_error() {
                return None;
            }
            let Some(parent) = node.parent() else {
                return Some(true);
            };
            node = parent;
        }
    }
    pub fn pair(&self, at: usize) -> Option<(u64, u64)> {
        let token = self
            .tree
            .as_ref()?
            .root_node()
            .descendant_for_byte_range(at, at + 1)?;
        if !matches!(token.kind(), "(" | ")" | "[" | "]" | "{" | "}") {
            return None;
        }
        let parent = token.parent()?;
        let left = parent.child(0)?;
        let right = parent.child(parent.child_count().checked_sub(1)?)?;
        if left.is_missing()
            || right.is_missing()
            || !matches!(
                (left.kind(), right.kind()),
                ("(", ")") | ("[", "]") | ("{", "}")
            )
        {
            return None;
        }
        if token == left {
            Some((at as u64, right.start_byte() as u64))
        } else if token == right {
            Some((at as u64, left.start_byte() as u64))
        } else {
            None
        }
    }
}

// Capture order is significant: later patterns override equal nodes, and nested
// captures (escapes, template substitutions) temporarily override their parent.
fn query(
    tree: &Tree,
    config: &Grammar,
    range: Range<usize>,
    cancel: &dyn Fn() -> bool,
    mut read: impl FnMut(Range<usize>) -> Vec<u8>,
) -> Vec<Span> {
    let kinds = &config.kinds;
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(range.clone());
    let start = Instant::now();
    let interrupted = std::cell::Cell::new(false);
    let mut stop = |_: &tree_sitter::QueryCursorState| {
        interrupted.set(cancel() || start.elapsed() > Duration::from_millis(500));
        interrupted.get()
    };
    let mut captures = cursor.captures_with_options(
        &config.raw.query,
        tree.root_node(),
        |node: Node| std::iter::once(read(node.byte_range())),
        tree_sitter::QueryCursorOptions::new().progress_callback(&mut stop),
    );
    let mut items = vec![];
    while let Some((m, i)) = captures.next() {
        let cap = m.captures[*i];
        let Some(kind) = kinds[cap.index as usize] else {
            continue;
        };
        let r = cap.node.byte_range();
        if r.end <= range.start || r.start >= range.end || r.is_empty() {
            continue;
        }
        items.push((r.start, std::cmp::Reverse(r.end), m.pattern_index, kind));
        if items.len() > MAX_SPANS {
            return vec![];
        }
    }
    if interrupted.get() {
        return vec![];
    }
    items.sort_by_key(|&(a, b, i, _)| (a, b, i));
    let mut out = vec![];
    let mut active: Vec<(usize, u8)> = vec![];
    let mut pos = range.start;
    for (a, std::cmp::Reverse(b), _, kind) in items.into_iter().chain(std::iter::once((
        range.end,
        std::cmp::Reverse(range.end),
        0,
        0,
    ))) {
        let a = a.max(range.start);
        let b = b.min(range.end);
        while let Some(&(end, c)) = active.last() {
            let to = end.min(a);
            if pos < to {
                out.push((pos..to, c));
                pos = to;
            }
            if end > a {
                break;
            }
            active.pop();
        }
        pos = a;
        active.push((b, kind));
    }
    out
}
pub(super) fn readonly(config: Option<&Grammar>, xml: bool, text: &str) -> Vec<Span> {
    if text.len() > MAX_BYTES {
        return vec![];
    }
    if xml {
        return if text.len() <= 5 * 1024 * 1024 {
            xml::spans_bytes(text)
        } else {
            vec![]
        };
    }
    let Some(config) = config else { return vec![] };
    let mut parser = Parser::new();
    if parser.set_language(&config.raw.language).is_err() {
        return vec![];
    }
    let start = Instant::now();
    let mut stop = |_: &tree_sitter::ParseState| start.elapsed() > Duration::from_millis(1200);
    let Some(tree) = parser.parse_with_options(
        &mut |at, _| text.as_bytes().get(at..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut stop)),
    ) else {
        return vec![];
    };
    if tree.root_node().descendant_count() > MAX_NODES {
        return vec![];
    }
    query(&tree, config, 0..text.len(), &|| false, |r| {
        text.as_bytes()[r].to_owned()
    })
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
