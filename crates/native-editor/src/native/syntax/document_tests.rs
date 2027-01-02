use super::*;
use crate::Document;

fn open(ext: &str, text: &str) -> (tempfile::TempDir, Document) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("sample.{ext}"));
    std::fs::write(&path, text).unwrap();
    let doc = Document::open(&path).unwrap();
    (dir, doc)
}
fn parse(doc: &Document, old: Option<&Parsed>) -> Parsed {
    Parsed::build(doc.path(), &doc.snapshot(), old, &|| false).unwrap()
}
fn compare(doc: &Document, old: &Parsed) -> Parsed {
    let data = parse(doc, Some(old));
    let fresh = parse(doc, None);
    let snap = doc.snapshot();
    assert!(data.incremental, "{:?}", doc.path());
    assert_eq!(
        data.tree.as_ref().map(|t| t.root_node().to_sexp()),
        fresh.tree.as_ref().map(|t| t.root_node().to_sexp())
    );
    assert_eq!(
        data.query(&snap, 0..snap.len(), &|| false),
        fresh.query(&snap, 0..snap.len(), &|| false)
    );
    assert_eq!(data.headings, fresh.headings);
    assert_eq!(data.folds, fresh.folds);
    data
}
#[test]
fn transactions_match_fresh_trees_for_all_grammars() {
    for (ext, text) in [
        ("json", r#"{"key":"value","nested":[1,2]}"#),
        ("jsonl", "{\"x\":42}\n{\"x\":43}\n"),
        ("jsonc", "{ // note\n \"key\":true,\n}"),
        ("rs", "fn demo(){let s=r#\"abc\"#;/*hello*/}"),
        ("ts", "const f = () => { return 42; };"),
        ("js", "const x = \x60hello \x24{user}\x60;"),
        ("tsx", "const x = <div key='foo'/>;"),
        ("jsx", "const x = <a>text</a>;"),
        ("go", "package test\nfunc f() { println(42) }"),
        ("java", "class Test { String name = \"hello\"; }"),
        ("py", "def f():\n    return \"\"\"text\nabc\"\"\""),
        ("yaml", "name: hello\nlist:\n  - hi\n"),
        ("c", "int main(){ return 3; }"),
        ("cpp", "class A { public: int f(); };"),
    ] {
        let (_dir, mut doc) = open(ext, text);
        let mut data = parse(&doc, None);
        let mut seed = 0x9e3779b9u64;
        for i in 0..16 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let mut at = seed % (doc.len() + 1);
            while !doc.is_boundary(at).unwrap() {
                at -= 1
            }
            let end = if i % 3 == 1 && at < doc.len() {
                doc.next_char(at).unwrap()
            } else {
                at
            };
            let fragment = ["/*", "\r\n", "\u{4e2d}\u{1f980}", "\"", "", "*/", "\n", "a"][i % 8];
            let before = doc.syntax.version;
            doc.replace(at..end, fragment).unwrap();
            if before != doc.syntax.version {
                data = compare(&doc, &data);
            }
        }
        doc.undo().unwrap();
        data = compare(&doc, &data);
        doc.redo().unwrap();
        compare(&doc, &data);
    }
}
#[test]
fn batch_unicode_stale_snapshots_and_history_gap() {
    let (_dir, mut d) = open("rs", "\u{feff}fn main() {\r\n  let x = 12;\r\n}\r\n");
    let before = d.snapshot();
    let old = parse(&d, None);
    let bytes = before.read(0, 100).unwrap();
    d.replace_many(&[(3..7, "\u{4e2d}"), (15..15, "/*\u{1f980}*/\r\n")])
        .unwrap();
    assert!(before.stale());
    assert_eq!(bytes, before.read(0, 100).unwrap());
    assert!(Parsed::build(d.path(), &before, None, &|| false).is_none());
    let data = compare(&d, &old);
    d.undo().unwrap();
    assert_eq!(d.revision(), 0);
    assert_ne!(before.version, d.syntax.version);
    let data = compare(&d, &data);
    d.redo().unwrap();
    compare(&d, &data);
    for _ in 0..35 {
        d.replace(0..0, " ").unwrap();
    }
    assert!(!parse(&d, Some(&old)).incremental);
    d.save().unwrap();
    assert!(d.undo().unwrap().is_some());
    assert!(d.dirty());
}
#[test]
fn xml_restarts_at_complete_tag() {
    let (_dir, mut d) = open(
        "xml",
        "<root>\n<a>abc</a>\n<!-- xx -->\n<b key='xyz'/>\n</root>",
    );
    let old = parse(&d, None);
    d.replace(11..12, "\u{4e2d}").unwrap();
    let next = compare(&d, &old);
    d.replace(26..26, " -->").unwrap();
    compare(&d, &next);
}
#[test]
fn cross_viewport_context_survives_long_comments_and_strings() {
    for (ext, start, end, expected) in [
        ("rs", "/* outer /* nested */\n", "*/", 6),
        ("py", "s = \"\"\"\n", "\"\"\"", 1),
        ("ts", "const s = \x60\n", "\x60;", 1),
        ("java", "class C { String x = \"\"\"\n", "\"\"\"; }", 1),
        ("rs", "let s = r###\"\n", "\"###;", 1),
    ] {
        let body = "  const a = 42;  \n".repeat(4000);
        let (_dir, d) = open(ext, &format!("{start}{body}{end}"));
        let snap = d.snapshot();
        let data = parse(&d, None);
        for off in [100, 16000, 43000, 61000] {
            let spans = data.query(&snap, off..off + 100, &|| false);
            assert!(
                spans
                    .iter()
                    .any(|(r, k)| r.contains(&off) && *k == expected),
                "{ext} {off} {spans:?}"
            );
        }
    }
}
#[test]
fn checkpoint_fallback_resumes_in_long_json_string() {
    let (_dir, d) = open("json", &format!("{{\"k\":\"{}\"}}", "1".repeat(190000)));
    let snap = d.snapshot();
    let cp = super::super::checkpoints::Checkpoints::new("json");
    for at in [90000, 165000, 131071] {
        let spans = cp.scan(&snap, at..at + 100, &|| false);
        assert!(spans.iter().any(|(r, c)| r.contains(&at) && *c == 1));
    }
}
#[test]
#[ignore = "release latency measurements"]
fn benchmark_syntax() {
    for (ext, text) in [
        (
            "json",
            format!("{{\"data\":\"{}\"}}", "a".repeat(1024 * 1024)),
        ),
        ("rs", "fn demo(){let n = 42;}\n".repeat(2000)),
    ] {
        let (_dir, mut d) = open(ext, &text);
        let mut build = vec![];
        let mut edit = vec![];
        let mut query = vec![];
        for _ in 0..30 {
            let now = Instant::now();
            let data = parse(&d, None);
            build.push(now.elapsed());
            assert!(data.tree.is_some());
            d.replace(0..0, " ").unwrap();
            let now = Instant::now();
            let next = parse(&d, Some(&data));
            edit.push(now.elapsed());
            assert!(next.incremental);
            let now = Instant::now();
            std::hint::black_box(next.query(&d.snapshot(), 100..4196, &|| false));
            query.push(now.elapsed());
        }
        build.sort();
        edit.sort();
        query.sort();
        eprintln!(
            "{ext} bytes={} n=30 P95 parse={:?} edit={:?} query={:?}",
            text.len(),
            build[28],
            edit[28],
            query[28]
        );
    }
}
