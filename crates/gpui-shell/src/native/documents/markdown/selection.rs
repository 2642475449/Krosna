use super::{Block, Workbench};
use crate::style::Theme;
use gpui::{
    prelude::*, ClipboardItem, Context, Div, HighlightStyle, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, SharedString, Stateful, StyledText, TextLayout,
};
use std::{
    ops::Range,
    rc::Rc,
    sync::{Arc, Weak},
};

type Position = (usize, usize);

#[derive(Clone)]
struct Surface {
    id: usize,
    source: bool,
    blocks: Weak<Vec<Block>>,
}
impl Surface {
    fn matches(&self, other: &Self) -> bool {
        self.id == other.id && self.source == other.source && self.blocks.ptr_eq(&other.blocks)
    }
}

pub(crate) struct Selection {
    surface: Surface,
    pieces: std::cell::RefCell<std::rc::Weak<Vec<Piece>>>,
    anchor: Position,
    head: Position,
    dragging: bool,
}

impl Selection {
    fn range(&self) -> Range<Position> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

impl Workbench {
    pub(crate) fn markdown_drag_selected(&self) -> bool {
        self.tools
            .md_selection
            .as_ref()
            .is_some_and(|s| s.anchor != s.head)
    }
    pub(crate) fn markdown_active(&self) -> bool {
        let Some(s) = self.tools.md_selection.as_ref() else {
            return false;
        };
        let matches = |tab: &crate::model::Tab| {
            tab.id == s.surface.id
                && matches!(&tab.preview, crate::model::Preview::Markdown(_, blocks, _) if s.surface.blocks.ptr_eq(&Arc::downgrade(blocks)))
        };
        let m = &self.project.model;
        let aux = self.chrome.docks.active_aux().is_some_and(
            |tab| matches!(&tab.content, crate::docks::AuxContent::File(file) if matches(file)),
        );
        matches(m.pane(m.active).tab()) || aux
    }
}

// 每帧复用实际绘制的布局，字节偏移不受软换行、缩放或滚动影响。
struct Piece {
    cell: Option<(usize, usize)>,
    block: usize,
    text: SharedString,
    layout: TextLayout,
}

fn local(range: &Range<Position>, i: usize, text: &str) -> Option<Range<usize>> {
    if i < range.start.0 || i > range.end.0 {
        return None;
    }
    let start = if i == range.start.0 { range.start.1 } else { 0 };
    let end = if i == range.end.0 {
        range.end.1
    } else {
        text.len()
    };
    (start < end && text.get(start..end).is_some()).then_some(start..end)
}

fn copy(pieces: &[Piece], range: Range<Position>) -> String {
    let mut out = String::new();
    let mut prev: Option<&Piece> = None;
    for (i, piece) in pieces.iter().enumerate() {
        if let Some(r) = local(&range, i, &piece.text) {
            if let Some(last) = prev {
                if last.block != piece.block {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                } else if let (Some((r, c)), Some((row, col))) = (last.cell, piece.cell) {
                    if row != r {
                        out.push('\n');
                    }
                    let tabs = if row == r { col.saturating_sub(c) } else { col };
                    out.extend(std::iter::repeat_n('\t', tabs));
                }
            }
            out.push_str(&piece.text[r]);
            prev = Some(piece);
        }
    }
    out
}

fn hit(pieces: &[Piece], p: Point<Pixels>) -> Option<Position> {
    let (i, piece) = pieces.iter().enumerate().min_by_key(|(_, piece)| {
        let b = piece.layout.bounds();
        let dx = p.x.clamp(b.left(), b.right()) - p.x;
        let dy = p.y.clamp(b.top(), b.bottom()) - p.y;
        (dy.abs(), dx.abs())
    })?;
    let byte = piece.layout.index_for_position(p).unwrap_or_else(|i| i);
    Some((i, piece.text.floor_char_boundary(byte)))
}

pub(super) struct TextMap {
    pub(super) cell: Option<(usize, usize)>,
    surface: Surface,
    pieces: Vec<Piece>,
    range: Range<Position>,
    theme: Theme,
    query: Option<regex::Regex>,
    next_image_id: usize,
}

impl TextMap {
    pub fn new(view: &Workbench, id: usize, source: bool, blocks: &Arc<Vec<Block>>) -> Self {
        let surface = Surface {
            id,
            source,
            blocks: Arc::downgrade(blocks),
        };
        let range = view
            .tools
            .md_selection
            .as_ref()
            .filter(|s| s.surface.matches(&surface))
            .map(Selection::range)
            .unwrap_or((0, 0)..(0, 0));
        Self {
            surface,
            cell: None,
            pieces: vec![],
            range,
            theme: view.theme,
            query: None,
            next_image_id: 0,
        }
    }

    pub(super) fn next_image(&mut self) -> usize {
        let id = self.next_image_id;
        self.next_image_id += 1;
        id
    }

    pub(super) fn search(&mut self, query: &str) {
        let query = query.trim();
        self.query = (!query.is_empty() && query.len() <= 1024)
            .then(|| {
                regex::RegexBuilder::new(&regex::escape(query))
                    .case_insensitive(true)
                    .build()
                    .ok()
            })
            .flatten();
    }

    pub(super) fn id(&self) -> usize {
        self.surface.id
    }

    pub(super) fn len(&self) -> usize {
        self.pieces.len()
    }

    pub fn text(
        &mut self,
        block: usize,
        text: &SharedString,
        styles: impl Iterator<Item = (Range<usize>, HighlightStyle)>,
    ) -> StyledText {
        let styled = StyledText::new(text.clone());
        let selected = local(&self.range, self.pieces.len(), text);
        self.pieces.push(Piece {
            cell: self.cell,
            block,
            text: text.clone(),
            layout: styled.layout().clone(),
        });
        let search = self
            .query
            .as_ref()
            .into_iter()
            .flat_map(|pattern| pattern.find_iter(text.as_ref()))
            .map(|found| {
                (
                    found.range(),
                    HighlightStyle {
                        background_color: Some(self.theme.active.into()),
                        color: Some(self.theme.text.into()),
                        ..Default::default()
                    },
                )
            });
        let styles = gpui::combine_highlights(styles, search);
        if let Some(r) = selected {
            let selection = HighlightStyle {
                background_color: Some(self.theme.accent.into()),
                color: Some(self.theme.on_primary.into()),
                ..Default::default()
            };
            // 先按选区边界拆分，再覆盖前景和背景，保留粗体等排版属性。
            let runs = gpui::combine_highlights(styles, [(r.clone(), selection)]);
            styled.with_highlights(runs.map(|(part, mut style)| {
                if r.contains(&part.start) {
                    style.color = selection.color;
                    style.background_color = selection.background_color;
                }
                (part, style)
            }))
        } else {
            styled.with_highlights(styles)
        }
    }

    pub fn bind(
        self,
        pane: Stateful<Div>,
        view: &Workbench,
        cx: &Context<Workbench>,
    ) -> Stateful<Div> {
        let pieces = Rc::new(self.pieces);
        let surface = self.surface;
        let active = view
            .tools
            .md_selection
            .as_ref()
            .filter(|s| s.surface.matches(&surface));
        let down = pieces.clone();
        let key = surface.clone();
        let pane = pane.cursor_text().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                let Some(pos) = hit(&down, e.position) else {
                    return;
                };
                this.focus.focus(w, cx);

                this.tools.md_selection = Some(Selection {
                    surface: key.clone(),
                    pieces: Rc::downgrade(&down).into(),
                    anchor: pos,
                    head: pos,
                    dragging: true,
                });
                cx.notify();
            }),
        );
        let Some(active) = active else { return pane };
        active.pieces.replace(Rc::downgrade(&pieces));
        let motion = pieces.clone();
        let end = move |this: &mut Workbench,
                        e: &gpui::MouseUpEvent,
                        _: &mut gpui::Window,
                        cx: &mut Context<Workbench>| {
            if let Some(s) = &mut this.tools.md_selection {
                if s.dragging {
                    if let Some(pos) = hit(&pieces, e.position) {
                        s.head = pos;
                        cx.notify();
                    }
                }
                s.dragging = false;
            }
        };
        pane.on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.tools.md_selection = None;
            cx.notify();
        }))
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
            if let Some(s) = &mut this.tools.md_selection {
                if s.dragging && e.dragging() {
                    if let Some(pos) = hit(&motion, e.position) {
                        if pos != s.head {
                            s.head = pos;
                            cx.notify();
                        }
                    }
                }
            }
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(end.clone()))
        .on_mouse_up_out(MouseButton::Left, cx.listener(end))
    }
}

impl Workbench {
    pub(crate) fn markdown_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.markdown_active() {
            return false;
        }
        let Some(s) = &mut self.tools.md_selection else {
            return false;
        };
        let Some(pieces) = s.pieces.borrow().upgrade() else {
            return false;
        };
        let k = &e.keystroke;
        let ctrl = k.modifiers.control && !k.modifiers.alt && !k.modifiers.shift;
        match k.key.as_str() {
            "a" if ctrl => {
                s.anchor = (0, 0);
                s.head = (pieces.len(), 0);
                s.dragging = false;
                cx.notify();
            }
            "c" if ctrl && s.anchor != s.head => {
                let text = copy(&pieces, s.range());
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            "escape" => {
                self.tools.md_selection = None;
                cx.notify();
            }
            _ => return false,
        }

        true
    }
}
#[test]
fn copy_preserves_utf8_inline_text_and_block_boundaries() {
    let piece = |block, text: &'static str| Piece {
        cell: None,
        block,
        text: text.into(),
        layout: Default::default(),
    };
    let pieces = [
        piece(0, "第一段"),
        piece(0, " link"),
        piece(1, "code\n"),
        piece(2, "最后"),
    ];
    assert_eq!(copy(&pieces, (0, 3)..(3, 3)), "一段 link\ncode\n最");
    assert_eq!(
        copy(&pieces, (0, 0)..(pieces.len(), 0)),
        "第一段 link\ncode\n最后"
    );
    assert_eq!(copy(&pieces, (1, 2)..(1, 2)), "");
    assert_eq!(copy(&pieces, (0, 1)..(0, 3)), "");
    let mut cells = [
        piece(0, "编号"),
        piece(0, "要求"),
        piece(0, "1"),
        piece(0, "通过"),
    ];
    for (piece, cell) in cells.iter_mut().zip([(0, 0), (0, 2), (1, 0), (1, 2)]) {
        piece.cell = Some(cell);
    }
    assert_eq!(copy(&cells, (0, 0)..(4, 0)), "编号\t\t要求\n1\t\t通过");
}
