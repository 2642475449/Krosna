use super::*;
use crate::native::syntax::xml::{tags, Tag};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Scope {
    key: Option<(u64, u64)>,
    names: Option<[Range<u64>; 2]>,
    guide: Option<(u64, u64, usize)>,
    window: Option<Window>,
}

struct Window {
    revision: u64,
    base: u64,
    source: String,
    pairs: Vec<(Tag, Tag)>,
}

impl Window {
    fn covers(&self, s: &Session) -> bool {
        let end = self.base + self.source.len() as u64;
        self.revision == s.doc.revision()
            && (self.base == 0 || self.base + 16384 <= s.head)
            && (end == s.doc.len() || end >= s.head + 16384)
    }

    fn parse(s: &mut Session) -> Result<Self> {
        let mut base = s.head.saturating_sub(32768);
        while !s.doc.is_boundary(base)? {
            base += 1
        }
        let source = s.doc.read_text(base, 65536)?;
        let mut stack = Vec::new();
        let mut pairs = Vec::new();
        for tag in tags(&source) {
            if tag.empty {
                continue;
            }
            if !tag.closing {
                stack.push(tag);
            } else if let Some(open) = stack.pop() {
                if source[open.name.clone()] == source[tag.name.clone()] {
                    pairs.push((open, tag));
                } else {
                    stack.clear();
                }
            }
        }
        Ok(Self {
            revision: s.doc.revision(),
            base,
            source,
            pairs,
        })
    }
}

impl Scope {
    pub(super) fn refresh(&mut self, s: &mut Session, active: bool) -> Result<()> {
        if !active {
            *self = Self::default();
            return Ok(());
        }
        let key = (s.doc.revision(), s.head);
        if self.key == Some(key) {
            return Ok(());
        }
        self.names = None;
        self.guide = None;
        let parsed = s.parsed();
        let (base, source, pairs) = if let Some(xml) = parsed.as_ref().and_then(|p| p.xml.as_ref())
        {
            (0, &xml.source, &xml.pairs)
        } else {
            if self.window.as_ref().is_none_or(|w| !w.covers(s)) {
                self.window = Some(Window::parse(s)?);
            }
            let window = self.window.as_ref().unwrap();
            (window.base, &window.source, &window.pairs)
        };
        let head = (s.head - base) as usize;
        // Closing offsets are ordered, so the innermost match comes first.
        let first = pairs.partition_point(|(_, close)| close.end < head);
        for (open, tag) in &pairs[first..] {
            if open.start > head {
                continue;
            }
            let abs = |r: &Range<usize>| base + r.start as u64..base + r.end as u64;
            if self.names.is_none() && (head <= open.end || head >= tag.start) {
                self.names = Some([abs(&open.name), abs(&tag.name)]);
            }
            let a = s.doc.line_of(base + open.start as u64)?;
            let b = s.doc.line_of(base + tag.start as u64)?;
            if b > a {
                let line_start = s.doc.line_start(a)?;
                if line_start >= base {
                    let indent = folding::indent(&source[(line_start - base) as usize..open.end]);
                    if let Some(col) = indent {
                        self.guide = Some((a, b, col));
                    }
                }
                break;
            }
        }
        self.key = Some(key);
        Ok(())
    }
}

impl View {
    pub(in crate::native) fn jump_xml(&self, head: u64) -> Option<u64> {
        if self.scope.key?.1 != head {
            return None;
        }
        let [a, b] = self.scope.names.as_ref()?;
        Some(if head.abs_diff(a.start) <= head.abs_diff(b.start) {
            b.start
        } else {
            a.start
        })
    }
    pub(super) fn draw_scope(&self, row: u64, line: &Line, y: f32, focused: bool) -> Result<()> {
        if self.left != 0 {
            return Ok(());
        }
        let pixel = 1. / self.scale;
        let h = self.face.height;
        let g = self.gutter;
        // Blank lines inherit the deeper adjacent indent. The opening row
        // itself may have no guides, so using the shallower side leaves gaps.
        if line.indent.is_none() {
            let prev = self
                .cache
                .range(..row)
                .rev()
                .find_map(|(_, l)| l.indent.map(|_| &l.guides));
            let next = self
                .cache
                .range(row + 1..)
                .find_map(|(_, l)| l.indent.map(|_| &l.guides));
            if let (Some(a), Some(b)) = (prev, next) {
                for &offset in if a.len() > b.len() { a } else { b } {
                    let x = self.snap(g + offset);
                    self.fill(rect(x, y, x + pixel, y + h), GUIDE);
                }
            }
        }
        if !focused {
            return Ok(());
        }
        if let Some((a, b, col)) = self.scope.guide {
            if row > a && row < b && line.indent.is_none_or(|n| n > col) {
                let x = self.snap(g + col as f32 * self.face.cell);
                self.fill(rect(x, y, x + pixel, y + h), SCOPE);
            }
        }
        if let Some(names) = &self.scope.names {
            for name in names {
                if name.start >= line.start && name.end <= line.start + line.text.len() as u64 {
                    let x = self.snap(g + line.x(name.start)?);
                    let end = self.snap(g + line.x(name.end)?);
                    self.rounded(rect(x - 2., y + pixel, end + 2., y + h - pixel), 3., MATCH);
                    self.fill(rect(x, y + h - 2. * pixel, end, y + h - pixel), SCOPE);
                }
            }
        }
        Ok(())
    }
}

#[test]
fn matches_nested_names_ignoring_comments_and_empty_elements() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("pom.xml");
    let src="<project>\r\n    <build>\r\n        <!-- 中文 </build> -->\r\n        <build><plugin/></build>\r\n    </build>\r\n</project>";
    std::fs::write(&file, src)?;
    let mut s = Session::new(crate::Document::open(file)?, 1)?;
    let mut scope = Scope::default();
    s.select(src.find("build").unwrap() as u64, false);
    scope.refresh(&mut s, true)?;
    let [a, b] = scope.names.as_ref().unwrap();
    assert_eq!(a.start, src.find("build").unwrap() as u64);
    assert_eq!(b.start, src.rfind("build").unwrap() as u64);
    assert_eq!(scope.guide, Some((1, 4, 4)));
    Ok(())
}
