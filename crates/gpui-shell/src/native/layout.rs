pub const DIVIDER: f32 = 1.;
pub const GAP: f32 = 6.;
pub const TITLE: f32 = 40.;
pub const RAIL: f32 = 48.;
pub const INSET: f32 = 12.;
pub const STATUS: f32 = 28.;
pub const MAX_PANES: usize = 4;
const MIN_W: f32 = 190.;
const MIN_H: f32 = 112.;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Axis {
    X,
    Y,
}
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    fn span(self, axis: Axis) -> f32 {
        match axis {
            Axis::X => self.w,
            Axis::Y => self.h,
        }
    }
    fn slice(self, axis: Axis, offset: f32, len: f32) -> Self {
        match axis {
            Axis::X => Self {
                x: self.x + offset,
                w: len,
                ..self
            },
            Axis::Y => Self {
                y: self.y + offset,
                h: len,
                ..self
            },
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Handle {
    pub id: usize,
    pub axis: Axis,
    pub bounds: Rect,
    pub bar: Rect,
}
impl Handle {
    pub fn hit_bounds(self) -> Rect {
        if self.id == 0 {
            return self.bar;
        }
        // 分隔线两侧各扩展 4px，拖拽区不占用窗格空间。
        self.bar.slice(self.axis, -4., DIVIDER + 8.)
    }

    pub fn offset(self, x: f32, y: f32) -> f32 {
        (match self.axis {
            Axis::X => x - self.bounds.x,
            Axis::Y => y - self.bounds.y,
        }) - if self.id == 0 { 0. } else { DIVIDER / 2. }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Node {
    Leaf(usize),
    Pair {
        id: usize,
        axis: Axis,
        ratio: f32,
        children: Box<[Node; 2]>,
    },
}
impl Node {
    pub fn reset(&mut self) {
        if let Self::Pair {
            ratio, children, ..
        } = self
        {
            *ratio = 0.5;
            for c in children.iter_mut() {
                c.reset();
            }
        }
    }
    pub fn split(&mut self, active: usize, new: usize, axis: Axis) -> bool {
        match self {
            Self::Leaf(id) if *id == active => {
                *self = Self::Pair {
                    id: new,
                    axis,
                    ratio: 0.5,
                    children: Box::new([Self::Leaf(active), Self::Leaf(new)]),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Pair { children, .. } => children.iter_mut().any(|c| c.split(active, new, axis)),
        }
    }
    pub fn remove(&mut self, target: usize) -> bool {
        let Self::Pair { children, .. } = self else {
            return false;
        };
        if let Some(i) = children
            .iter()
            .position(|c| matches!(c,Self::Leaf(id) if *id==target))
        {
            *self = std::mem::replace(&mut children[1 - i], Self::Leaf(target));
            true
        } else {
            children.iter_mut().any(|c| c.remove(target))
        }
    }
    fn min(&self, a: Axis) -> f32 {
        match self {
            Self::Leaf(_) => {
                if a == Axis::X {
                    MIN_W
                } else {
                    MIN_H
                }
            }
            Self::Pair { axis, children, .. } => {
                let (l, r) = (children[0].min(a), children[1].min(a));
                if *axis == a {
                    l + DIVIDER + r
                } else {
                    l.max(r)
                }
            }
        }
    }
    pub fn resize(&mut self, h: Handle, offset: f32) -> bool {
        let Self::Pair {
            id,
            axis,
            ratio,
            children,
        } = self
        else {
            return false;
        };
        if *id != h.id {
            return children.iter_mut().any(|c| c.resize(h, offset));
        }
        let available = h.bounds.span(*axis) - DIVIDER;
        if available > 0. {
            *ratio = (offset / available).clamp(0., 1.);
        }
        true
    }
    fn project(&self, r: Rect, out: &mut Frame) {
        match self {
            Self::Leaf(id) => out.panes.push((*id, r)),
            Self::Pair {
                id,
                axis,
                ratio,
                children,
            } => {
                let span = (r.span(*axis) - DIVIDER).max(0.);
                let (l, b) = (children[0].min(*axis), children[1].min(*axis));
                let first = if span >= l + b {
                    (span * ratio).round().clamp(l, span - b)
                } else {
                    span * l / (l + b)
                };
                out.handles.push(Handle {
                    id: *id,
                    axis: *axis,
                    bounds: r,
                    bar: r.slice(*axis, first, DIVIDER),
                });
                children[0].project(r.slice(*axis, 0., first), out);
                children[1].project(r.slice(*axis, first + DIVIDER, span - first), out);
            }
        }
    }
    pub fn frame(&self, w: f32, h: f32, sidebar: Option<f32>) -> Frame {
        let mut out = Frame::default();
        let r = Rect {
            x: RAIL,
            y: TITLE,
            w: (w - RAIL - INSET).max(0.),
            h: (h - TITLE - STATUS).max(0.),
        };
        // 侧栏在窄窗口自动收起，保留用户设置的宽度和分屏比例。
        let max = (r.w - self.min(Axis::X)).min(600.);
        let start = if let Some(width) = sidebar.filter(|_| max >= 220.) {
            let s = width.clamp(220., max);
            out.sidebar = Some(r.slice(Axis::X, 0., s));
            out.handles.push(Handle {
                id: 0,
                axis: Axis::X,
                bounds: r,
                // Keep the resize hit area centered over the shared border.
                bar: r.slice(Axis::X, s - GAP / 2., GAP),
            });
            s
        } else {
            0.
        };
        self.project(r.slice(Axis::X, start, r.w - start), &mut out);
        out
    }
}
#[derive(Default)]
pub struct Frame {
    pub sidebar: Option<Rect>,
    pub panes: Vec<(usize, Rect)>,
    pub handles: Vec<Handle>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_workspace_insets_and_sidebar_limits() {
        let tree = Node::Leaf(1);
        let f = tree.frame(1220., 780., None);
        let pane = f.panes[0].1;
        assert_eq!((pane.x, pane.y, pane.w, pane.h), (48., 40., 1160., 712.));
        for (requested, expected) in [(100., 220.), (248., 248.), (700., 600.)] {
            let frame = tree.frame(1220., 780., Some(requested));
            let side = frame.sidebar.expect("sidebar");
            assert_eq!(side.w, expected);
            let edge = side.x + side.w;
            assert_eq!(frame.panes[0].1.x, edge);
            let handle = frame.handles[0];
            assert_eq!(handle.bar.x + handle.bar.w / 2., edge);
            assert_eq!(handle.offset(edge, TITLE), expected);
        }
    }
    #[test]
    fn nested_splits_preserve_area_and_collapse() {
        let mut tree = Node::Leaf(1);
        assert!(tree.split(1, 2, Axis::X));
        assert!(tree.split(2, 3, Axis::Y));
        assert!(tree.split(1, 4, Axis::X));
        for w in [480., 900., 1200., 1855.] {
            let f = tree.frame(w, 698., Some(260.));
            let area = |r: Rect| r.w * r.h;
            let sum: f32 = f
                .panes
                .iter()
                .map(|(_, r)| area(*r))
                .chain(f.handles.iter().filter(|h| h.id != 0).map(|h| area(h.bar)))
                .chain(f.sidebar.map(area))
                .sum();
            assert!((sum - (w - RAIL - INSET) * (698. - TITLE - STATUS)).abs() < 1.);
            assert!(f.panes.iter().all(|(_, r)| r.w > 0. && r.h > 0.));
        }
        for id in [2, 4, 1] {
            assert!(tree.remove(id))
        }
        assert!(matches!(tree, Node::Leaf(3)));
        assert!(!tree.remove(3));
    }
    #[test]
    fn splits_share_one_line_with_a_wider_drag_target() {
        let mut tree = Node::Leaf(1);
        tree.split(1, 2, Axis::X);
        tree.split(2, 3, Axis::Y);
        let f = tree.frame(1100., 700., None);
        let [(_, left), (_, top), (_, bottom)] = f.panes[..] else {
            panic!("expected three panes");
        };
        assert_eq!(left.x + left.w + 1., top.x);
        assert_eq!(top.y + top.h + 1., bottom.y);
        for h in f.handles {
            assert_eq!(h.bar.span(h.axis), 1.);
            assert_eq!(h.hit_bounds().span(h.axis), 9.);
        }
    }

    #[test]
    fn drag_respects_minima_and_restores_ratio() {
        let mut tree = Node::Leaf(1);
        tree.split(1, 2, Axis::X);
        let h = tree.frame(1061., 600., None).handles[0];
        tree.resize(h, h.offset(648.5, 0.));
        assert_eq!(tree.frame(561., 600., None).panes[1].1.w, 200.);
        assert_eq!(tree.frame(1061., 600., None).panes[0].1.w, 600.);
        tree.resize(h, -500.);
        assert_eq!(tree.frame(1061., 600., None).panes[0].1.w, MIN_W);
        assert!(tree.frame(500., 600., Some(300.)).sidebar.is_none());
    }
}
