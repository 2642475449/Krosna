//! Local completions use a bounded, disposable syntax tree of the *edited* document.
//! Never load a project index or scan the full file on the window thread.
use super::{locale::Locale, Result, Session};
use std::{
    collections::HashMap,
    sync::{mpsc, OnceLock},
    time::{Duration, Instant},
};
use tree_sitter::{Node, ParseOptions, Parser};

pub(super) struct Suggestions {
    pub start: u64,
    pub items: Vec<Item>,
}
pub(super) struct Item {
    pub label: String,
    pub detail: String,
}

fn ident(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphanumeric()
}

fn word(text: &str) -> &str {
    &text[text.trim_end_matches(ident).len()..]
}

struct Snapshot {
    source: String,
    ext: String,
    head: usize,
    absolute: u64,
    explicit: bool,
    locale: Locale,
}
impl Snapshot {
    fn resolve(self) -> Option<Suggestions> {
        let items = complete(
            &self.source,
            self.head,
            &self.ext,
            self.explicit,
            self.locale,
        )?;
        Some(Suggestions {
            start: self.absolute - word(&self.source[..self.head]).len() as u64,
            items,
        })
    }
}
fn snapshot(s: &mut Session, explicit: bool) -> Result<Option<Snapshot>> {
    if s.prompt.is_some() || s.head != s.anchor || s.head > s.doc.len() {
        return Ok(None);
    }
    if !explicit && s.parsed().and_then(|p| p.code(s.head as usize)) == Some(false) {
        return Ok(None);
    }
    let mut base = s.head.saturating_sub(16384);
    while !s.doc.is_boundary(base)? {
        base += 1;
    }
    let source = s.doc.read_text(base, 24576)?;
    let head = (s.head - base) as usize;
    if !source.is_char_boundary(head) {
        return Ok(None);
    }
    let ext = s
        .doc
        .path()
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Ok(Some(Snapshot {
        source,
        ext,
        head,
        absolute: s.head,
        explicit,
        locale: s.locale,
    }))
}

#[cfg(test)]
pub(super) fn suggest(s: &mut Session, explicit: bool) -> Result<Option<Suggestions>> {
    Ok(snapshot(s, explicit)?.and_then(Snapshot::resolve))
}

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
pub(super) const READY: u32 = WM_APP + 3;
struct Job {
    hwnd: isize,
    snapshot: Snapshot,
    reply: mpsc::Sender<Option<Suggestions>>,
}
pub(super) struct Pending {
    pub explicit: bool,
    head: u64,
    revision: u64,
    reply: mpsc::Receiver<Option<Suggestions>>,
}
impl Pending {
    pub fn poll(&self, s: &Session) -> Option<Option<Suggestions>> {
        if self.head != s.head
            || s.head != s.anchor
            || self.revision != s.doc.revision()
            || s.cursor_count() != 1
        {
            return Some(None);
        }
        self.reply.try_recv().ok()
    }
}
// A bounded process-wide worker avoids one idle parser thread per open tab.
// A dropped receiver cancels delivery. Window messages carry no pointers.
pub(super) fn request(hwnd: HWND, s: &mut Session, explicit: bool) -> Result<Option<Pending>> {
    static QUEUE: OnceLock<Option<mpsc::SyncSender<Job>>> = OnceLock::new();
    let Some(snapshot) = snapshot(s, explicit)? else {
        return Ok(None);
    };
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Job>(8);
        std::thread::Builder::new()
            .name("editor-completion".into())
            .spawn(move || {
                for job in rx {
                    let suggestions = job.snapshot.resolve();
                    if job.reply.send(suggestions).is_ok() {
                        unsafe {
                            let _ = PostMessageW(HWND(job.hwnd as _), READY, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            })
            .ok()?;
        Some(tx)
    });
    let (tx, reply) = mpsc::channel();
    let job = Job {
        hwnd: hwnd.0 as isize,
        snapshot,
        reply: tx,
    };
    if queue.as_ref().is_none_or(|q| q.try_send(job).is_err()) {
        return Ok(None);
    }
    Ok(Some(Pending {
        head: s.head,
        revision: s.doc.revision(),
        explicit,
        reply,
    }))
}

fn complete<'a>(
    src: &'a str,
    head: usize,
    ext: &str,
    explicit: bool,
    locale: Locale,
) -> Option<Vec<Item>> {
    let (before, after) = src.split_at(head);
    let prefix = word(before);
    // Accept replaces only the prefix. Never duplicate an existing identifier tail.
    if after.starts_with(ident) || prefix.len() > 128 || prefix.starts_with(char::is_numeric) {
        return None;
    }
    let lhs = before[..before.len() - prefix.len()]
        .trim_end()
        .strip_suffix('.')
        .map(str::trim_end);
    if !explicit && prefix.chars().take(2).count() < 2 && lhs.is_none() {
        return None;
    }
    let (language, keywords) = match ext {
        "java" => (
            tree_sitter_java::LANGUAGE,
            "abstract assert boolean break byte case catch char class continue default do
             double else enum extends false final finally float for if implements import
             instanceof int interface long native new null package private protected public
             record return short static super switch synchronized this throw throws true
             try var void volatile while yield String Object Integer Long List Map Set
             ArrayList HashMap HashSet System Math Optional",
        ),
        "ts" | "mts" | "cts" | "tsx" | "js" | "mjs" | "cjs" | "jsx" => (
            match ext {
                "tsx" => tree_sitter_typescript::LANGUAGE_TSX,
                "ts" | "cts" | "mts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
                _ => tree_sitter_javascript::LANGUAGE,
            },
            "async await break case catch class const continue default delete else export
             extends false finally for function if import in instanceof let new null of
             return static super switch this throw true try typeof undefined var while
             yield console Promise",
        ),
        "rs" => (
            tree_sitter_rust::LANGUAGE,
            "async await break const continue crate dyn else enum false fn for if impl in
             let loop match mod move mut pub ref return self static struct super trait true
             type unsafe use where while Option Some None Result Ok Err String Vec",
        ),
        "py" | "pyi" => (
            tree_sitter_python::LANGUAGE,
            "and as assert async await break class continue def del elif else except False
             finally for from global if import in is lambda None not or pass raise return
             self True try while with yield print",
        ),
        "go" => (
            tree_sitter_go::LANGUAGE,
            "break case chan const continue default defer else fallthrough for func go goto
             if import interface map package range return select struct switch type var nil
             true false",
        ),
        "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" => (
            if ext == "c" {
                tree_sitter_c::LANGUAGE
            } else {
                tree_sitter_cpp::LANGUAGE
            },
            "auto bool break case char const continue default double else enum extern false
             float for if int long return short signed sizeof static struct switch true
             typedef union unsigned void volatile while",
        ),
        _ => return None,
    };
    let mut parser = Parser::new();
    parser.set_language(&language.into()).ok()?;
    let now = Instant::now();
    let mut timeout = |_: &tree_sitter::ParseState| {
        now.elapsed() > Duration::from_millis(if explicit { 30 } else { 10 })
    };
    let tree = parser.parse_with_options(
        &mut |offset, _| src.as_bytes().get(offset..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut timeout)),
    )?;
    let mut index = Index {
        src,
        head,
        java: ext == "java",
        current: "",
        symbols: Vec::new(),
        observed: Vec::new(),
    };
    index.scan(tree.root_node(), "", 0)?;
    let (keyword, name) = match locale {
        Locale::English => ("keyword", "identifier"),
        Locale::Chinese => ("关键字", "标识符"),
        Locale::Japanese => ("キーワード", "識別子"),
    };
    let mut matches: HashMap<&str, _> = HashMap::new();
    let mut add = |label: &'a str, detail: &'a str, rank: u8| {
        if label.is_empty() || label == prefix || label.len() > 128 {
            return;
        }
        let Some(start) = label.get(..prefix.len()) else {
            return;
        };
        if !start.eq_ignore_ascii_case(prefix) {
            return;
        }
        let score = (start != prefix, rank);
        let old = matches.entry(label).or_insert((score, detail));
        if score < old.0 {
            *old = (score, detail);
        }
    };
    if let Some(lhs) = lhs {
        let receiver = word(lhs);
        if receiver.is_empty() && !lhs.ends_with('"') && !lhs.ends_with("()") {
            return None;
        }
        if index.java {
            if let Some((ty, static_only)) = index.receiver(lhs, 0) {
                for sym in &index.symbols {
                    if sym.owner == ty && sym.member && static_only == sym.is_static {
                        add(sym.label, sym.ty, 0);
                    }
                }
                for candidate in builtin(ty, static_only).split_whitespace() {
                    add(candidate, ty, 1);
                }
            }
        }
        for (obj, label) in index.observed {
            if !receiver.is_empty() && obj == receiver && receiver.len() <= 128 {
                add(label, receiver, 2);
            }
        }
    } else {
        for sym in index.symbols.iter().rev() {
            if sym.owner.is_empty() || sym.owner == index.current {
                add(
                    sym.label,
                    if sym.ty.is_empty() { name } else { sym.ty },
                    u8::from(sym.member),
                );
            }
        }
        for key in keywords.split_whitespace() {
            add(
                key,
                if key.starts_with(char::is_uppercase) {
                    name
                } else {
                    keyword
                },
                3,
            );
        }
    }
    let mut ranked: Vec<_> = matches.into_iter().collect();
    ranked.sort_unstable_by_key(|&(label, (score, _))| (score, label));
    if ranked.is_empty() {
        return None;
    }
    Some(
        ranked
            .into_iter()
            .take(48)
            .map(|(label, (_, detail))| Item {
                label: label.to_owned(),
                detail: detail.to_owned(),
            })
            .collect(),
    )
}

struct Symbol<'a> {
    label: &'a str,
    ty: &'a str,
    owner: &'a str,
    member: bool,
    is_static: bool,
}
struct Index<'a> {
    src: &'a str,
    head: usize,
    java: bool,
    current: &'a str,
    symbols: Vec<Symbol<'a>>,
    observed: Vec<(&'a str, &'a str)>,
}
impl<'a> Index<'a> {
    // Resolve simple field and zero-argument method chains. Stop at expressions
    // that need overload resolution or an external symbol index.
    fn receiver(&self, lhs: &'a str, depth: usize) -> Option<(&'a str, bool)> {
        if depth > 8 {
            return None;
        }
        if lhs.ends_with('"') {
            return Some(("String", false));
        }
        let lhs = lhs.strip_suffix("()").unwrap_or(lhs).trim_end();
        let label = word(lhs);
        if label.is_empty() || label.len() > 128 {
            return None;
        }
        if label == "this" {
            return Some((self.current, false));
        }
        let parent = lhs[..lhs.len() - label.len()].trim_end().strip_suffix('.');
        let (owner, static_only) = match parent {
            Some(expr) => self.receiver(expr.trim_end(), depth + 1)?,
            None => (self.current, false),
        };
        if owner == "System" && matches!(label, "out" | "err") {
            return Some(("PrintStream", false));
        }
        if let Some(s) = self
            .symbols
            .iter()
            .rev()
            .filter(|s| {
                s.owner == owner
                    && s.label == label
                    && !s.ty.is_empty()
                    && (parent.is_none() || s.member)
                    && (!static_only || s.is_static)
            })
            .min_by_key(|s| s.member)
        {
            return Some((s.ty, false));
        }
        parent.is_none().then_some((label, true))
    }
    // Scope pruning also avoids descending into unrelated method bodies.
    fn scan(&mut self, n: Node, mut owner: &'a str, depth: usize) -> Option<()> {
        if depth > 64 {
            return Some(());
        }
        let src = self.src;
        let text = |node: Node| &src[node.byte_range()];
        let field =
            |node: Node, key: &str| node.child_by_field_name(key).map(text).unwrap_or_default();
        let active = n.start_byte() <= self.head && self.head <= n.end_byte();
        let k = n.kind();
        if k.contains("comment")
            || k.contains("string")
            || matches!(k, "character_literal" | "char_literal" | "template_string")
        {
            return (!active).then_some(());
        }
        if k == "identifier" || k.ends_with("_identifier") {
            if !active && text(n).len() <= 128 {
                if let Some(lhs) = src[..n.start_byte()].trim_end().strip_suffix('.') {
                    // In incomplete expressions the parser may attach the next
                    // statement to the dot at the caret, e.g. "service.\n if".
                    if !(lhs.len() < self.head && self.head <= n.start_byte()) {
                        self.observed.push((word(lhs.trim_end()), text(n)));
                    }
                } else if !self.java {
                    self.symbols.push(Symbol {
                        label: text(n),
                        ty: "",
                        owner,
                        member: false,
                        is_static: false,
                    });
                }
            }
            return Some(());
        }
        if self.java {
            match k {
                "class_declaration"
                | "record_declaration"
                | "interface_declaration"
                | "enum_declaration" => {
                    owner = field(n, "name");
                    if active {
                        self.current = owner;
                    }
                    self.symbols.push(Symbol {
                        label: owner,
                        ty: "",
                        owner: "",
                        member: false,
                        is_static: false,
                    });
                }
                "method_declaration"
                | "field_declaration"
                | "constant_declaration"
                | "local_variable_declaration"
                | "formal_parameter"
                | "enhanced_for_statement"
                | "catch_formal_parameter"
                | "resource"
                | "enum_constant" => {
                    let member = matches!(
                        k,
                        "method_declaration"
                            | "field_declaration"
                            | "constant_declaration"
                            | "enum_constant"
                    );
                    if !member
                        && (n.start_byte() >= self.head
                            || (k == "enhanced_for_statement" && !active))
                    {
                        return Some(());
                    }
                    let ty = field(n, "type");
                    let is_static = matches!(k, "constant_declaration" | "enum_constant")
                        || n.child(0).is_some_and(|m| {
                            m.kind() == "modifiers"
                                && text(m).split_whitespace().any(|t| t == "static")
                        });
                    let mut declare = |node: Node| {
                        let label = field(node, "name");
                        if label.is_empty()
                            || label.len() > 128
                            || (!member && node.start_byte() >= self.head)
                        {
                            return;
                        }
                        let ty = if ty == "var" {
                            match node.child_by_field_name("value") {
                                Some(value) if value.kind() == "string_literal" => "String",
                                Some(value) => field(value, "type"),
                                None => "",
                            }
                        } else {
                            ty
                        };
                        let ty = if ty.ends_with("[]") {
                            "[]"
                        } else {
                            ty.split('<')
                                .next()
                                .unwrap_or_default()
                                .rsplit('.')
                                .next()
                                .unwrap_or_default()
                        };
                        self.symbols.push(Symbol {
                            label,
                            ty: if ty.len() <= 128 { ty } else { "" },
                            owner,
                            member,
                            is_static,
                        });
                    };
                    if matches!(
                        k,
                        "field_declaration" | "constant_declaration" | "local_variable_declaration"
                    ) {
                        let mut c = n.walk();
                        for child in n.children_by_field_name("declarator", &mut c) {
                            declare(child);
                        }
                    } else {
                        declare(n);
                    }
                    if k == "method_declaration" && !active {
                        return Some(());
                    }
                }
                "block"
                | "for_statement"
                | "catch_clause"
                | "constructor_declaration"
                | "lambda_expression"
                | "try_with_resources_statement"
                    if !active =>
                {
                    return Some(())
                }
                _ => {}
            }
        }
        let mut cursor = n.walk();
        for child in n.named_children(&mut cursor) {
            self.scan(child, owner, depth + 1)?;
        }
        Some(())
    }
}

fn builtin(ty: &str, static_only: bool) -> &'static str {
    match (ty, static_only) {
        ("System", true) => {
            "out err in currentTimeMillis nanoTime arraycopy getProperty getenv exit"
        }
        ("Math", true) => "abs max min ceil floor round pow sqrt random sin cos tan PI E",
        ("String", true) => "format join valueOf copyValueOf",
        ("String", false) => {
            "length isEmpty isBlank charAt chars contains equals equalsIgnoreCase
             startsWith endsWith indexOf lastIndexOf matches replace replaceAll split
             substring subSequence strip trim toLowerCase toUpperCase getBytes toCharArray
             compareTo concat lines toString
             hashCode"
        }
        ("PrintStream", false) => "print println printf format flush write close append",
        ("StringBuilder" | "StringBuffer", false) => {
            "append insert delete reverse setLength length charAt toString"
        }
        ("List" | "ArrayList" | "LinkedList", false) => {
            "add addAll clear contains containsAll forEach get indexOf isEmpty iterator
             remove removeAll set size sort stream subList
             toArray"
        }
        ("Collection" | "Set" | "HashSet", false) => {
            "add addAll clear contains containsAll forEach isEmpty iterator remove
             removeAll size stream
             toArray"
        }
        ("Map" | "HashMap" | "TreeMap", false) => {
            "put putAll putIfAbsent computeIfAbsent containsKey containsValue get
             getOrDefault entrySet keySet values remove size clear isEmpty
             forEach"
        }
        ("List" | "Map" | "Set", true) => "of copyOf",
        ("Optional", false) => {
            "get isPresent isEmpty ifPresent map flatMap filter orElse orElseGet orElseThrow"
        }
        ("[]", false) => "length clone",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn java(src: &str) -> Vec<String> {
        let head = src.find('|').unwrap();
        complete(&src.replace('|', ""), head, "java", false, Locale::English)
            .unwrap_or_default()
            .into_iter()
            .map(|x| x.label)
            .collect()
    }

    #[test]
    fn user_types_and_shadowed_locals() {
        let results = java("class User { String name; void notifyUser(){} } class A { String user; void f(User user){ user.n|; } }");
        assert_eq!(results, ["name", "notifyUser"]);
        assert_eq!(
            java("class A { int field; void f(String fish){this.fi|;} void finish(){} }"),
            ["field", "finish"]
        );
        assert_eq!(
            java("class A { static int count; int cost; void f(){A.co|;} }"),
            ["count"]
        );
    }

    #[test]
    fn chained_members_and_scope_boundaries() {
        assert_eq!(java("class User { String name; } class A { User getUser(){return null;} void f(){getUser().name.sub|} }"),["subSequence","substring"]);
        assert_eq!(
            java("class A { String name; void f(List<String> name){ this.name.sub| } }"),
            ["subSequence", "substring"]
        );
        assert_eq!(
            java("class A { void f(String name){ name.le| } }"),
            ["length"]
        );
        assert!(java("class A { void f(){for(String foobarName : list){} foobar|} }").is_empty());
    }

    #[test]
    fn local_scope_and_libraries() {
        assert_eq!(java("class C { void a(String dataset){} void b(){ int dataCount; {int dataOther;} dat|; int dataLater; } }"),["dataCount"]);
        assert_eq!(
            java("class C { void b(List<String> names){names.ge|;} }"),
            ["get"]
        );
        assert_eq!(
            java("class C { void b(){var name=\"test\"; name.sub|;} }"),
            ["subSequence", "substring"]
        );
        assert!(java("class C { void b(){System.out.|} }").contains(&"println".to_owned()));
        assert_eq!(
            java("class C { void b(){String[] names; names.le|;} }"),
            ["length"]
        );
    }

    #[test]
    fn explicit_completion_and_member_reuse() {
        let src = "const result = request.headers; request.he";
        let items = complete(src, src.len(), "ts", false, Locale::Japanese).unwrap();
        assert_eq!(items[0].label, "headers");
        assert_eq!(items[0].detail, "request");
        let items = complete("p", 1, "java", true, Locale::Japanese).unwrap();
        assert!(items
            .iter()
            .any(|item| item.label == "private" && item.detail == "キーワード"));
        assert!(
            complete("", 0, "java", true, Locale::English)
                .unwrap()
                .len()
                <= 48
        );
    }

    #[test]
    fn suppress_noisy_or_unsafe_completions() {
        assert!(
            !java("class C { void f(){ service.|\n if (service.ok()) {} } }")
                .contains(&"if".to_owned())
        );
        assert!(java("class C { // pri|\n}").is_empty());
        assert!(java("class C { String s=\"pri|\"; }").is_empty());
        assert!(java("class C { pri|vate int n; }").is_empty());
        assert!(java("class C { p| }").is_empty());
        assert!(java("class C { pri| }").contains(&"private".to_owned()));
    }

    #[test]
    fn edited_multibyte_document_offsets_and_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("example.ts");
        let before = format!("{}const 用户名称 = 1;\n", " ".repeat(40000));
        std::fs::write(&path, &before)?;
        let mut s = Session::new(crate::Document::open(path)?, 1)?;
        s.doc
            .replace(before.len() as u64..before.len() as u64, "用户")?;
        s.select(s.doc.len(), false);
        s.locale = Locale::Chinese;
        let list = suggest(&mut s, false)?.unwrap();
        assert_eq!(list.start, before.len() as u64);
        assert_eq!(list.items[0].label, "用户名称");
        assert_eq!(list.items[0].detail, "标识符");
        s.anchor = 0;
        assert!(suggest(&mut s, true)?.is_none());
        Ok(())
    }
}
