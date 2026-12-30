//! Actions live in the existing diff gutter. The host owns the index/worktree
//! and decides when to confirm, apply and refresh the requested change.
use super::*;
use crate::native::{
    diff::{DiffKind, DiffSide},
    embedded, Drag, EmbeddedEvent, Window,
};
use windows::Win32::{
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const HOVER: u32 = 0x02a1;
const LEAVE: u32 = 0x02a3;
const BUTTON: f32 = 23.;

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Revert,
    Stage,
    Unstage,
}
impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Revert => "revert",
            Self::Stage => "stage",
            Self::Unstage => "unstage",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Bar {
    index: usize,
    left: f32,
    top: f32,
    height: f32,
    staged: bool,
    hot: Option<Action>,
    pressed: Option<Action>,
    tooltip: bool,
}
impl Bar {
    fn hit(&self, x: f32, y: f32) -> Option<Action> {
        if !(self.top..self.top + self.height).contains(&y) {
            return None;
        }
        let dx = x - self.left;
        if (0. ..BUTTON).contains(&dx) {
            Some(if self.staged {
                Action::Unstage
            } else {
                Action::Revert
            })
        } else if !self.staged && (BUTTON..2. * BUTTON).contains(&dx) {
            Some(Action::Stage)
        } else {
            None
        }
    }
    fn width(&self) -> f32 {
        if self.staged {
            BUTTON
        } else {
            2. * BUTTON
        }
    }
}

impl DiffSide {
    fn changed_at(&self, row: u64) -> Option<usize> {
        let row_data = self.rows.get(row as usize)?;
        if row_data.kind == DiffKind::Equal {
            return None;
        }
        self.jumps
            .partition_point(|&first| first <= row)
            .checked_sub(1)
    }
}

impl View {
    pub(in crate::native) fn diff_button(&self, x: f32, y: f32) -> bool {
        self.diff_bar.is_some_and(|b| b.hit(x, y).is_some())
    }

    // Use the same cubic as draw_seam. Invert the monotone x coordinate
    // before interpolating the two row boundaries (which may have different
    // scroll offsets or zero length). No scan of prior hunks is required.
    fn connector(&self, d: &DiffSide, x: f32, y: f32, width: f32) -> Option<usize> {
        let (mut low, mut high) = (0., 1.);
        for _ in 0..9 {
            let t = (low + high) / 2.;
            let u = 1. - t;
            let at = 3. * u * u * t * 0.48 + 3. * u * t * t * 0.52 + t * t * t;
            if at * width < x {
                low = t;
            } else {
                high = t;
            }
        }
        let t = (low + high) / 2.;
        let w = t * t * (3. - 2. * t);
        let at = |old: usize, new: usize| {
            let a = ((old as f64 - self.peer_scroll) * self.face.height as f64 + TOP as f64) as f32;
            self.snap(a) * (1. - w) + self.diff_y(new as u64) * w
        };
        let index = d
            .bands
            .partition_point(|b| at(b.old.end, b.new.end) < y - 2.);
        let band = d.bands.get(index)?;
        (at(band.old.start, band.new.start) <= y + 2.).then_some(index)
    }

    fn diff_y(&self, row: u64) -> f32 {
        (self.folds.visual(row) as i64 - self.folds.visual(self.top) as i64) as f32
            * self.face.height
            - self.snap(self.offset as f32)
    }

    fn diff_at(&self, s: &Session, x: f32, y: f32) -> Option<Bar> {
        let d = s.diff.as_ref()?;
        let staged = d.actions?;
        let h = self.face.height;
        let height = h.clamp(16., 24.);
        let top = self.sticky_height();
        let bottom = self.content_height();
        if s.prompt.is_some()
            || !(0. ..self.width - if d.left { 0. } else { 12. }).contains(&x)
            || !(top..bottom).contains(&y)
            || bottom - top < height
            || self.gutter < 50.
        {
            return None;
        }
        if let Some(b) = self
            .diff_bar
            .filter(|b| b.staged == staged && b.hit(x, y).is_some())
        {
            return Some(b);
        }
        let seam = self.seam_width(s);
        let row = self.row_at_y(y);
        let (index, center) = if x < seam {
            (self.connector(d, x, y, seam)?, y)
        } else {
            // On the side without any lines, expose the insertion/deletion
            // boundary in the gutter, without hijacking the adjacent code.
            let edge = if x < self.gutter && !d.bands.is_empty() {
                let i = d.jumps.partition_point(|&r| self.diff_y(r) < y - 3.);
                d.bands
                    .get(i)
                    .filter(|b| {
                        if d.left {
                            b.old.is_empty()
                        } else {
                            b.new.is_empty()
                        }
                    })
                    .filter(|_| self.diff_y(d.jumps[i]) <= y + 3.)
                    .map(|_| i)
            } else {
                None
            };
            if let Some(i) = edge {
                (i, self.diff_y(d.jumps[i]))
            } else {
                (d.changed_at(row)?, self.diff_y(row) + h * 0.5)
            }
        };
        let mut bar = Bar {
            index,
            staged,
            top: self.snap((center - height * 0.5).clamp(top, bottom - height)),
            height,
            left: 0.,
            hot: None,
            pressed: None,
            tooltip: false,
        };
        bar.left = self.snap(if seam > 0. {
            1.
        } else {
            (self.gutter - 24. - bar.width()).max(1.)
        });
        bar.hot = bar.hit(x, y);
        Some(bar)
    }

    pub(super) fn draw_diff_bar(&self, s: &Session) {
        let Some(bar) = self.diff_bar else { return };
        if s.prompt.is_some() || s.diff.as_ref().and_then(|d| d.actions) != Some(bar.staged) {
            return;
        }
        let px = 1. / self.scale;
        let l = bar.left;
        let r = l + bar.width();
        let t = bar.top;
        let b = t + bar.height;
        let cy = self.snap((b + t) * 0.5);
        if self.seam_width(s) == 0. {
            // Temporarily replace just this line number, preserving the mark.
            self.fill(rect(0., t, self.gutter - 22., b), FIELD);
        }
        self.rounded(rect(l, t, r, b), 4., FIELD);
        self.rounded(rect(l, t, r, b), 4., THUMB);
        self.rounded(rect(l + px, t + px, r - px, b - px), 3., FIELD);
        self.rounded(rect(l + px, t + px, r - px, b - px), 3., FOOTER);
        if !bar.staged {
            self.fill(rect(l + BUTTON, t + 3., l + BUTTON + px, b - 3.), RULE);
        }
        let button = |x: f32, action: Action| {
            let hot = bar.hot == Some(action);
            if hot {
                self.rounded(
                    rect(x + px, t + px, x + BUTTON - px, b - px),
                    3.,
                    if bar.pressed == bar.hot {
                        SELECT
                    } else {
                        MATCH
                    },
                );
            }
            let cx = self.snap(x + BUTTON * 0.5);
            let ink = if hot { ACCENT } else { FG };
            let stroke = |x1: f32, y1: f32, x2: f32, y2: f32| unsafe {
                self.target.DrawLine(
                    D2D_POINT_2F {
                        x: cx + x1,
                        y: cy + y1,
                    },
                    D2D_POINT_2F {
                        x: cx + x2,
                        y: cy + y2,
                    },
                    &self.brushes[ink],
                    1.55,
                    None,
                );
            };
            match action {
                Action::Revert => {
                    for dx in [-4.5, 0.5] {
                        stroke(dx, -4., dx + 4., 0.5);
                        stroke(dx + 4., -0.5, dx, 4.);
                    }
                }
                Action::Stage | Action::Unstage => {
                    stroke(-5., 0., 5., 0.);
                    if action == Action::Stage {
                        stroke(0., -5., 0., 5.);
                    }
                }
            }
        };
        if bar.staged {
            button(l, Action::Unstage);
        } else {
            button(l, Action::Revert);
            button(l + BUTTON, Action::Stage);
        }
        if let Some(action) = bar.hot.filter(|_| bar.tooltip && bar.pressed.is_none()) {
            let label = match action {
                Action::Revert => format!("{}    Ctrl+Alt+Z", s.locale.text("Revert change")),
                Action::Stage => s.locale.text("Stage change").into(),
                Action::Unstage => s.locale.text("Unstage change").into(),
            };
            let width = (self.measure(&label) + 22.).min(self.width - 12.);
            if width < 40. {
                return;
            }
            let x = l.min(self.width - width - 6.);
            let y = if b + 34. <= self.content_height() {
                b + 4.
            } else {
                t - 32.
            };
            if y < 0. {
                return;
            }
            self.rounded(rect(x, y, x + width, y + 28.), 5., FIELD);
            self.rounded(rect(x, y, x + width, y + 28.), 5., THUMB);
            self.rounded(
                rect(x + px, y + px, x + width - px, y + 28. - px),
                4.,
                FIELD,
            );
            self.label(&label, rect(x + 10., y, x + width - 6., y + 28.), FG);
        }
    }
}

impl Window {
    fn diff_emit(&mut self, hwnd: HWND, index: usize, action: &str, mut at: POINT) -> Result<()> {
        unsafe {
            ClientToScreen(hwnd, &mut at).ok()?;
        }
        self.view.diff_bar = None;
        self.repaint(hwnd);
        self.emit(EmbeddedEvent::DiffAction {
            index,
            action: action.into(),
            x: at.x,
            y: at.y,
        });
        Ok(())
    }

    fn diff_cursor_action(&mut self, hwnd: HWND, action: &str) -> Result<bool> {
        let s = &mut self.session;
        let Some(d) = s.diff.as_ref() else {
            return Ok(false);
        };
        let Some(staged) = d.actions else {
            return Ok(false);
        };
        if s.prompt.is_some() || (action == "revert" && staged) {
            return Ok(false);
        }
        let row = s.doc.line_of(s.head)?;
        let Some(index) = d.changed_at(row) else {
            return Ok(false);
        };
        let mut point = self.view.caret;
        point.y += (self.view.line_height() * self.view.scale).round() as i32;
        self.diff_emit(hwnd, index, action, point)?;
        Ok(true)
    }

    pub(in crate::native) fn diff_input(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Result<bool> {
        // Consume the shortcut in every diff pane. Falling through to Ctrl+Z
        // would attempt to undo a read-only history snapshot.
        if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN)
            && wp.0 == VK_Z.0 as usize
            && crate::native::pressed(VK_CONTROL)
            && crate::native::pressed(VK_MENU)
            && !crate::native::pressed(VK_SHIFT)
            && self.session.prompt.is_none()
        {
            if self.view.diff_bar.take().is_some() {
                self.repaint(hwnd);
            }
            if lp.0 & (1 << 30) == 0 {
                self.diff_cursor_action(hwnd, "revert")?;
            }
            return Ok(true);
        }
        if self.session.diff.as_ref().and_then(|d| d.actions).is_none() {
            return Ok(false);
        }
        let mut point = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let scale = self.view.scale;
        let (x, y) = (point.x as f32 / scale, point.y as f32 / scale);
        let previous = self.view.diff_bar;
        let mut handled = false;
        match msg {
            WM_MOUSEMOVE if self.drag == Drag::None => {
                let mut next = if previous.is_some_and(|b| b.pressed.is_some()) {
                    previous
                } else {
                    self.view.diff_at(&self.session, x, y)
                };
                if let Some(b) = &mut next {
                    b.hot = b.hit(x, y);
                    let prior = previous.filter(|old| old.index == b.index && old.hot == b.hot);
                    b.tooltip = prior.is_some_and(|old| old.tooltip);
                    if prior.is_none() {
                        unsafe {
                            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: if b.hot.is_some() {
                                    TME_LEAVE | TME_HOVER
                                } else {
                                    TME_LEAVE
                                },
                                hwndTrack: hwnd,
                                dwHoverTime: 320,
                            });
                        }
                    }
                }
                self.view.diff_bar = next;
                handled = true;
            }
            HOVER => {
                if let Some(b) = self
                    .view
                    .diff_bar
                    .as_mut()
                    .filter(|b| b.hit(x, y).is_some() && b.pressed.is_none())
                {
                    b.tooltip = true;
                }
                handled = true;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(b) = self
                    .view
                    .diff_bar
                    .as_mut()
                    .filter(|b| b.hit(x, y).is_some())
                {
                    if msg == WM_LBUTTONDOWN {
                        b.pressed = b.hit(x, y);
                        b.tooltip = false;
                        unsafe {
                            let _ = SetCapture(hwnd);
                        }
                    }
                    handled = true;
                } else {
                    self.view.diff_bar = None;
                }
            }
            WM_LBUTTONUP if previous.is_some_and(|b| b.pressed.is_some()) => {
                let bar = previous.unwrap();
                self.view.diff_bar = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(action) = bar.pressed.filter(|&action| bar.hit(x, y) == Some(action)) {
                    self.diff_emit(hwnd, bar.index, action.name(), point)?;
                }
                handled = true;
            }
            WM_CONTEXTMENU => {
                if lp.0 == -1 {
                    return self.diff_cursor_action(hwnd, "menu");
                }
                unsafe {
                    ScreenToClient(hwnd, &mut point).ok()?;
                }
                if let Some(bar) = self.view.diff_at(
                    &self.session,
                    point.x as f32 / scale,
                    point.y as f32 / scale,
                ) {
                    self.diff_emit(hwnd, bar.index, "menu", point)?;
                    handled = true;
                }
            }
            WM_KEYDOWN
            | WM_SYSKEYDOWN
            | WM_CAPTURECHANGED
            | WM_KILLFOCUS
            | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL
            | WM_SIZE
            | LEAVE
            | embedded::COMMAND => {
                self.view.diff_bar = None;
            }
            _ => {}
        }
        if previous != self.view.diff_bar {
            self.repaint(hwnd);
        }
        Ok(handled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        native::{tests::test_window, DiffPlan, WindowGuard},
        Document,
    };
    use std::sync::mpsc::{channel, Receiver};

    fn editor(side: DiffSide) -> Result<(WindowGuard, Window, Receiver<EmbeddedEvent>)> {
        let mut session = Session::new(Document::comparison("diff.java".into(), &side.text)?, 1)?;
        session.diff = Some(side);
        let (tx, rx) = channel();
        let (guard, window) = test_window(
            session,
            Box::new(move |ev| {
                if matches!(ev, EmbeddedEvent::DiffAction { .. }) {
                    let _ = tx.send(ev);
                }
            }),
        )?;
        Ok((guard, window, rx))
    }

    fn coordinates(x: i32, y: i32) -> LPARAM {
        LPARAM(((y as u16 as isize) << 16) | x as u16 as isize)
    }

    #[test]
    fn toolbar_is_local_to_hovered_hunk_and_keeps_gutter_width() -> Result<()> {
        for split in [false, true] {
            for mut side in DiffPlan::new(
                "a\nsame\nold\nend\n".into(),
                "b\nsame\nnew\nend\n".into(),
                split,
            )?
            .sides
            {
                let row = side.jumps[1];
                side.actions = Some(false);
                let (guard, mut e, events) = editor(side)?;
                let hwnd = guard.0;
                let width = e.view.gutter;
                let scale = e.view.scale;
                let point = |x: f32, y: f32| {
                    coordinates((x * scale).round() as i32, (y * scale).round() as i32)
                };
                let y = e.view.diff_y(row) + e.view.line_height() * 0.5;
                let body = point(width + 24., y);
                for (n, expected) in ["revert", "stage"].into_iter().enumerate() {
                    e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), body)?;
                    let bar = e.view.diff_bar.expect("hovered hunk");
                    assert_eq!(bar.index, 1);
                    assert!(bar.left + bar.width() <= width);
                    let at = point(bar.left + (n as f32 + 0.5) * BUTTON, y);
                    e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), at)?;
                    e.event(hwnd, HOVER, WPARAM(0), at)?;
                    assert!(e.view.diff_bar.unwrap().tooltip);
                    e.view.paint(&mut e.session, true)?;
                    assert_eq!(e.view.gutter, width);
                    e.event(hwnd, WM_LBUTTONDOWN, WPARAM(1), at)?;
                    assert!(events.try_recv().is_err());
                    e.event(hwnd, WM_LBUTTONUP, WPARAM(0), at)?;
                    let mut screen = POINT {
                        x: at.0 as i16 as i32,
                        y: (at.0 >> 16) as i16 as i32,
                    };
                    unsafe {
                        ClientToScreen(hwnd, &mut screen).ok()?;
                    }
                    assert_eq!(
                        events.try_recv()?,
                        EmbeddedEvent::DiffAction {
                            index: 1,
                            action: expected.into(),
                            x: screen.x,
                            y: screen.y
                        }
                    );
                    assert_eq!(e.session.head, 0);
                }
                e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), body)?;
                let bar = e.view.diff_bar.unwrap();
                e.event(hwnd, WM_LBUTTONDOWN, WPARAM(1), point(bar.left + 5., y))?;
                e.event(hwnd, WM_LBUTTONUP, WPARAM(0), body)?;
                assert!(events.try_recv().is_err(), "a drag away must cancel");
                let mut p = POINT {
                    x: body.0 as i16 as i32,
                    y: (body.0 >> 16) as i16 as i32,
                };
                unsafe {
                    ClientToScreen(hwnd, &mut p).ok()?;
                }
                e.event(hwnd, WM_CONTEXTMENU, WPARAM(0), coordinates(p.x, p.y))?;
                assert_eq!(
                    events.try_recv()?,
                    EmbeddedEvent::DiffAction {
                        index: 1,
                        action: "menu".into(),
                        x: p.x,
                        y: p.y
                    }
                );
                e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), body)?;
                e.event(hwnd, LEAVE, WPARAM(0), LPARAM(0))?;
                assert!(e.view.diff_bar.is_none());
            }
        }
        Ok(())
    }

    #[test]
    fn shortcuts_respect_snapshot_mode_and_ignore_key_repeat() -> Result<()> {
        struct Keys([u8; 256]);
        impl Drop for Keys {
            fn drop(&mut self) {
                unsafe {
                    let _ = SetKeyboardState(&self.0);
                }
            }
        }
        for mode in [None, Some(true), Some(false)] {
            let mut side = DiffPlan::new("a\nsame\n".into(), "b\nsame\n".into(), true)?
                .sides
                .pop()
                .unwrap();
            side.actions = mode;
            let (guard, mut e, events) = editor(side)?;
            let hwnd = guard.0;
            let y = e.view.diff_y(0) + e.view.line_height() / 2.;
            let at = coordinates(180, (y * e.view.scale).round() as i32);
            e.event(hwnd, WM_MOUSEMOVE, WPARAM(0), at)?;
            assert_eq!(e.view.diff_bar.is_some(), mode.is_some());
            if mode == Some(true) {
                let bar = e.view.diff_bar.unwrap();
                assert_eq!(bar.width(), BUTTON);
                let hit = coordinates(
                    ((bar.left + 10.) * e.view.scale).round() as i32,
                    (y * e.view.scale).round() as i32,
                );
                e.event(hwnd, WM_LBUTTONDOWN, WPARAM(1), hit)?;
                e.event(hwnd, WM_LBUTTONUP, WPARAM(0), hit)?;
                assert!(
                    matches!(events.try_recv()?,EmbeddedEvent::DiffAction{index:0,action,..} if action=="unstage")
                );
            }
            let mut keys = Keys([0; 256]);
            unsafe {
                GetKeyboardState(&mut keys.0)?;
            }
            let mut pressed = [0; 256];
            pressed[VK_CONTROL.0 as usize] = 0x80;
            pressed[VK_MENU.0 as usize] = 0x80;
            unsafe {
                SetKeyboardState(&pressed)?;
            }
            let z = WPARAM(VK_Z.0 as usize);
            e.event(hwnd, WM_KEYDOWN, z, LPARAM(0))?;
            if mode == Some(false) {
                assert!(
                    matches!(events.try_recv()?,EmbeddedEvent::DiffAction{index:0,action,..} if action=="revert")
                );
            }
            e.event(hwnd, WM_SYSKEYDOWN, z, LPARAM(1 << 30))?;
            e.session.select(2, false);
            e.event(hwnd, WM_KEYDOWN, z, LPARAM(0))?;
            assert!(events.try_recv().is_err());
        }
        Ok(())
    }

    #[test]
    fn empty_side_has_a_clickable_boundary_without_changing_an_equal_line() -> Result<()> {
        let mut side = DiffPlan::new("a\nremoved\nsame\n".into(), "a\nsame\n".into(), true)?
            .sides
            .pop()
            .unwrap();
        side.actions = Some(false);
        let (_guard, e, _events) = editor(side)?;
        let v = &e.view;
        let y = v.diff_y(1);
        assert_eq!(v.diff_at(&e.session, v.gutter - 10., y).unwrap().index, 0);
        assert!(v.diff_at(&e.session, v.gutter + 10., y + 3.).is_none());
        if v.seam_width(&e.session) > 0. {
            assert_eq!(
                v.diff_at(&e.session, 2., y + v.line_height() * 0.5)
                    .unwrap()
                    .index,
                0
            );
        }
        Ok(())
    }
}
