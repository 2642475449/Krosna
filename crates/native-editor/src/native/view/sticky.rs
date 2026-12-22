//! Scope headers are indexed on the syntax thread. Never parse the buffer on
//! the window thread, and never pass the parser an entire unbounded document.
use super::*;
use crate::{native::syntax, Document};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tree_sitter::{Language, Node, ParseOptions, Parser};

pub(super) const LIMIT: usize = 3;
const BYTES: usize = 128 * 1024;
const MAX_SCOPES: usize = 4096;

fn language(path: &Path) -> Option<Language> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "java" => tree_sitter_java::LANGUAGE,
            "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            "tsx" => tree_sitter_typescript::LANGUAGE_TSX,
            "js" | "jsx" | "cjs" | "mjs" => tree_sitter_javascript::LANGUAGE,
            "py" | "pyi" => tree_sitter_python::LANGUAGE,
            "rs" => tree_sitter_rust::LANGUAGE,
            "go" => tree_sitter_go::LANGUAGE,
            "c" | "h" => tree_sitter_c::LANGUAGE,
            "cc" | "cpp" | "hpp" | "cxx" => tree_sitter_cpp::LANGUAGE,
            "json" | "jsonl" => tree_sitter_json::LANGUAGE,
            "yaml" | "yml" => tree_sitter_yaml::LANGUAGE,
            _ => return None,
        }
        .into(),
    )
}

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

#[derive(Default)]
pub(super) struct Sticky {
    pub index: Option<Index>,
    pub lines: BTreeMap<u64, Line>,
    pub protect: bool,
    pins: Vec<Pin>,
}
struct Pin {
    row: u64,
    top: f32,
    y: f32,
    bottom: f32,
}

pub(super) struct Index {
    revision: u64,
    refresh: bool,
    first: u64,
    last: u64,
    scopes: Vec<(u64, u64)>,
}
pub(super) struct Context {
    base: u64,
    text: String,
    index: Index,
}
impl Sticky {
    pub fn context(&self, doc: &mut Document, top: u64) -> Result<Option<Context>> {
        let revision = doc.revision();
        if self.index.as_ref().is_some_and(|i| {
            !i.refresh && i.revision == revision && (i.first..=i.last).contains(&top)
        }) || (!syntax::is_xml(doc.path()) && language(doc.path()).is_none())
        {
            return Ok(None);
        }
        // Align to a full line, even if the previous line is several MiB.
        let anchor = doc.line_start(top)?;
        let before = BYTES as u64 * 3 / 4;
        let base = if anchor <= before {
            0
        } else {
            (doc.line_of(anchor - before)? + 1).min(top)
        };
        let offset = doc.line_start(base)?;
        let text = doc.read_text(offset, BYTES)?;
        let end = offset + text.len() as u64;
        let first = if base == 0 {
            0
        } else {
            doc.line_of(offset + ((anchor - offset) / 2))?
        };
        let last = if end == doc.len() {
            doc.line_count() - 1
        } else {
            doc.line_of(anchor + ((end - anchor) / 2))?
        };
        Ok(Some(Context {
            base,
            text,
            index: Index {
                revision,
                refresh: false,
                first,
                last,
                scopes: vec![],
            },
        }))
    }
}

impl Context {
    pub fn parse(mut self, path: &Path) -> Index {
        let scopes = &mut self.index.scopes;
        let base = self.base;
        let text = &self.text;
        let mut add = |a: usize, b: usize| {
            if b > a + 1 && scopes.len() < MAX_SCOPES {
                scopes.push((base + a as u64, base + b as u64));
            }
        };
        if syntax::is_xml(path) {
            let mut stack = Vec::new();
            let mut line = 0;
            let mut prior = 0;
            for tag in syntax::xml::tags(text) {
                line += memchr::memchr_iter(b'\n', &text.as_bytes()[prior..tag.start]).count();
                prior = tag.start;
                if tag.empty {
                    continue;
                }
                let name = &text[tag.name];
                if tag.closing {
                    if let Some((open, start)) = stack.pop() {
                        if name == open {
                            add(start, line)
                        } else {
                            stack.clear();
                        }
                    }
                } else {
                    stack.push((name, line));
                }
            }
        } else if let Some(lang) = language(path) {
            let mut parser = Parser::new();
            if parser.set_language(&lang).is_err() {
                return self.index;
            }
            let now = Instant::now();
            let mut timeout =
                |_: &tree_sitter::ParseState| now.elapsed() > Duration::from_millis(45);
            let tree = parser.parse_with_options(
                &mut |p, _| text.as_bytes().get(p..).unwrap_or_default(),
                None,
                Some(ParseOptions::new().progress_callback(&mut timeout)),
            );
            if let Some(tree) = tree {
                // Iterative traversal avoids a stack overflow on generated input.
                let mut cursor = tree.walk();
                'walk: loop {
                    let node = cursor.node();
                    if node.is_named() && node.end_position().row > node.start_position().row + 1 {
                        if let Some(start) = heading(node) {
                            add(start, node.end_position().row);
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
            }
        }
        scopes.sort_unstable_by_key(|&(a, b)| (a, std::cmp::Reverse(b)));
        scopes.dedup_by_key(|s| s.0);
        self.index
    }
}

impl View {
    pub(in crate::native) fn sticky_height(&self) -> f32 {
        self.sticky.pins.last().map_or(0., |p| p.bottom)
    }

    pub(in crate::native) fn sticky_hit(&self, x: f32, y: f32) -> Option<u64> {
        if !(0. ..self.width - 12.).contains(&x) || self.popup.is_some() {
            return None;
        }
        self.sticky
            .pins
            .iter()
            .find(|p| (p.top..p.bottom).contains(&y))
            .map(|p| p.row)
    }

    pub(in crate::native) fn jump_sticky(&mut self, s: &mut Session, row: u64) -> Result<()> {
        if self
            .sticky
            .index
            .as_ref()
            .is_none_or(|i| i.revision != s.doc.revision())
            || row >= s.doc.line_count()
        {
            return Ok(());
        }
        let start = s.doc.line_start(row)?;
        let text = s.doc.read_text(start, 512)?;
        let indent = text
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t'))
            .count();
        s.select(start + indent as u64, false);
        self.left = 0;
        self.folds.reveal(row);
        let position = self.folds.visual(row) as f64 * f64::from(self.face.height);
        self.seek(s, position - f64::from(self.face.height) * LIMIT as f64);
        self.sticky.pins.clear();
        self.reveal(s)
    }

    fn sticky_y(&self, row: u64) -> f32 {
        let delta = self.folds.visual(row) as i128 - self.folds.visual(self.top) as i128;
        delta as f32 * self.face.height - self.snap(self.offset as f32)
    }

    pub(super) fn prepare_sticky(&mut self, s: &mut Session, active: u64) -> Result<()> {
        self.sticky.pins.clear();
        // Keep stable labels visible while the worker rechecks an edit in the
        // body. A changed declaration or newline must invalidate them at once.
        if let Some(i) = self
            .sticky
            .index
            .as_mut()
            .filter(|i| i.revision != s.doc.revision())
        {
            let transition = s
                .doc
                .undo
                .last()
                .filter(|c| c.revision == i.revision)
                .or_else(|| s.doc.redo.last().filter(|c| c.revision == i.revision));
            if transition.is_some_and(|change| {
                change.patches.len() <= 32
                    && change.patches.iter().all(|patch| {
                        patch.inactive.total().lines == 0
                            && patch.active.lines == 0
                            && i.scopes
                                .binary_search_by_key(&patch.at.lines, |scope| scope.0)
                                .is_err()
                    })
            }) {
                i.revision = s.doc.revision();
                i.refresh = true;
                for line in self.sticky.lines.values_mut() {
                    line.revision = i.revision;
                }
            }
        }
        let Some(index) = self.sticky.index.as_ref() else {
            return Ok(());
        };
        if self.width <= self.gutter + 20.
            || self.left != 0
            || self.popup.is_some()
            || index.revision != s.doc.revision()
            || (self.top == 0 && self.offset <= 0.)
        {
            self.sticky.lines.clear();
            return Ok(());
        }
        let h = self.face.height;
        let limit = LIMIT.min((self.content_height() / (h * 4.)) as usize);
        let protected = if self.sticky.protect {
            self.sticky_y(active).max(0.)
        } else {
            f32::INFINITY
        };
        let mut slot = 0.;
        for &(row, end) in &index.scopes {
            if end < self.top {
                continue;
            }
            if self.sticky.pins.len() >= limit || self.sticky_y(row) >= slot {
                break;
            }
            if self.folds.hidden(row) || self.folds.end(row).is_some() {
                continue;
            }
            // The closing row pushes its header up behind the preceding
            // header. All positions are in visual rows, excluding folded text.
            let bottom = (slot + h).min(self.sticky_y(end));
            if bottom <= slot || bottom > protected {
                continue;
            }
            self.sticky.pins.push(Pin {
                row,
                top: slot,
                y: bottom - h,
                bottom,
            });
            slot = bottom;
        }
        self.sticky.lines.retain(|row, line| {
            line.revision == s.doc.revision()
                && self.sticky.pins.iter().any(|p| p.row == *row)
                && !self.cache.contains_key(row)
        });
        for n in 0..self.sticky.pins.len() {
            let row = self.sticky.pins[n].row;
            if !self.cache.contains_key(&row) && !self.sticky.lines.contains_key(&row) {
                self.ensure_line(s, row)?;
                if let Some(line) = self.cache.remove(&row) {
                    self.sticky.lines.insert(row, line);
                }
            }
        }
        Ok(())
    }

    pub(super) fn draw_sticky(&self) {
        let height = self.sticky_height();
        if height <= 0. {
            return;
        }
        let right = self.width - 12.;
        let pixel = 1. / self.scale;
        let rail = self.snap(self.gutter - 22.);
        let bounds = rect(0., 0., right, height);
        self.fill(bounds, FIELD);
        self.fill(bounds, FOOTER);
        self.fill(rect(rail, 0., rail + pixel, height), RULE);
        for pin in &self.sticky.pins {
            let Some(line) = self
                .sticky
                .lines
                .get(&pin.row)
                .or_else(|| self.cache.get(&pin.row))
            else {
                continue;
            };
            let y = pin.y;
            unsafe {
                self.target.PushAxisAlignedClip(
                    &rect(0., pin.top, right, pin.bottom),
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
                self.target.DrawTextLayout(
                    D2D_POINT_2F {
                        x: self.snap(rail - 11. - line.number_width),
                        y,
                    },
                    &line.number,
                    &self.brushes[MUTED],
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                self.target.DrawTextLayout(
                    D2D_POINT_2F { x: self.gutter, y },
                    &line.layout,
                    &self.brushes[FG],
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                self.target.PopAxisAlignedClip();
            }
        }
        self.fill(rect(0., height - pixel, right, height), RULE);
        self.fill(rect(0., height, right, height + 2. * pixel), FOOTER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::WindowGuard;
    use std::fs;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn scopes(path: &str, src: &str) -> Vec<(u64, u64)> {
        Context {
            base: 0,
            text: src.into(),
            index: Index {
                revision: 0,
                refresh: false,
                first: 0,
                last: 0,
                scopes: vec![],
            },
        }
        .parse(Path::new(path))
        .scopes
    }

    #[test]
    fn syntax_nodes_skip_decorators_and_quoted_or_commented_braces() {
        let java="@Service\r\npublic class Api {\r\n    @Override\r\n    public void start() {\r\n        String text = \"}\";\r\n        // class Secret {\r\n    }\r\n}";
        assert_eq!(scopes("Api.java", java), vec![(1, 7), (3, 6)]);
        for (path, src) in [
            ("api.ts", "export const boot = () => {\n  return 1;\n};"),
            (
                "sample.py",
                "class App:\n    def run(self):\n        return 1\n",
            ),
            ("lib.rs", "fn example(){\n  work();\n}\n"),
            ("app.go", "package main\nfunc run() {\n fmt.Println(1)\n}\n"),
            ("lib.cpp", "int foo() {\n return 2;\n}"),
            (
                "pom.xml",
                "<project>\n  <!-- </project> -->\n  <child/>\n</project>",
            ),
            ("file.yaml", "api:\n  key: 1\n  other: 2\n"),
            ("app.json", "{\"api\": {\n  \"key\": 42\n}}"),
        ] {
            assert!(!scopes(path, src).is_empty(), "{path}");
        }
    }

    #[test]
    fn giant_lines_are_excluded_from_the_context_window() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Test.java");
        let src = format!(
            "//{}\nclass Service {{\n  void run() {{\n    work();\n  }}\n}}\n//{}",
            "巨".repeat(BYTES),
            "x".repeat(BYTES)
        );
        fs::write(&path, src)?;
        let mut doc = Document::open(&path)?;
        let mut sticky = Sticky::default();
        let context = sticky.context(&mut doc, 3)?.unwrap();
        assert_eq!(context.base, 1);
        assert!(context.text.len() <= BYTES);
        let index = context.parse(&path);
        assert_eq!(index.scopes, vec![(1, 5), (2, 4)]);
        sticky.index = Some(index);
        assert!(sticky.context(&mut doc, 4)?.is_none());
        doc.replace(0..0, "\n")?;
        assert!(sticky.context(&mut doc, 4)?.is_some());
        Ok(())
    }

    #[test]
    fn java_scroll_pins_colored_scopes_pushes_then_jumps_and_reveals() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("Api.java");
        fs::write(&file,format!("@Service\npublic class Api {{\n    @Override\n    public void start() {{\n{}    }}\n    public void stop() {{\n{}    }}\n}}\n","        work();\n".repeat(40),"        waitForIt();\n".repeat(48)))?;
        let mut s = Session::new(Document::open(&file)?, 1)?;
        let config = NativeConfig {
            locale: String::new(),
            ligatures: false,
            recovery: false,
            line: 1,
            indent: 0,
            hide_numbers: false,
            font_size: 14.,
            dark: false,
            colors: [0xabcdef; 12],
        };
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("sticky"),
                WS_POPUP,
                0,
                0,
                920,
                680,
                None,
                None,
                None,
                None,
            )?
        };
        let _guard = WindowGuard(hwnd);
        let mut v = View::new(hwnd, &config, &s)?;
        v.paint(&mut s, true)?;
        assert_eq!(v.sticky_height(), 0.);
        let h = v.line_height();
        v.seek(&s, f64::from(12. * h + TOP));
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            v.paint(&mut s, true)?;
            if v.sticky.lines.len() == 2 && v.sticky.lines.values().all(|l| !l.colors.is_empty()) {
                break;
            }
            assert!(Instant::now() < deadline, "missing Java sticky syntax");
            std::thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(v.sticky_height(), 2. * h);
        assert_eq!(v.sticky_hit(7., 1.), Some(1));
        assert_eq!(v.sticky_hit(v.gutter, h + 2.), Some(3));
        assert_eq!(v.sticky_hit(v.width - 8., 1.), None);
        assert_eq!(v.cache.keys().next(), Some(&12));
        v.seek(&s, f64::from(42.5 * h + TOP));
        v.paint(&mut s, true)?;
        assert!((v.sticky_height() - 1.5 * h).abs() <= 1.);
        assert_eq!(v.sticky_hit(v.gutter, 1.75 * h), None);
        v.scroll_pixels(&s, h);
        v.paint(&mut s, true)?;
        assert_eq!(v.sticky_height(), h);
        v.scroll_pixels(&s, 8. * h);
        v.paint(&mut s, true)?;
        let second = v.sticky_hit(v.gutter, 1.25 * h).unwrap();
        assert_eq!(second, 45);
        v.jump_sticky(&mut s, second)?;
        v.paint(&mut s, true)?;
        assert_eq!(s.doc.position_utf16(s.head)?, (45, 4));
        assert!(v.sticky_y(second) >= v.sticky_height());
        v.seek(&s, f64::from(18. * h + TOP));
        v.paint(&mut s, true)?;
        let target = s.doc.line_start(19)?;
        s.select(target, false);
        v.reveal(&mut s)?;
        v.paint(&mut s, true)?;
        assert!(v.sticky_y(19) >= v.sticky_height());
        assert!(v.toggle_fold(&mut s, 3)?);
        v.paint(&mut s, true)?;
        assert!(v.sticky.pins.iter().all(|p| p.row != 3));
        v.reset_snapshot(hwnd, &s);
        assert!(v.sticky.index.is_none());
        assert_eq!(v.sticky_height(), 0.);
        Ok(())
    }
}
