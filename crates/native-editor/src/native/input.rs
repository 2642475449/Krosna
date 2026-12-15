use super::*;

pub(super) const SUGGEST_TIMER: usize = 3;
impl Window {
    pub(super) fn dismiss_pending_timer(&mut self, hwnd: HWND) {
        if self.suggest_pending {
            self.suggest_pending = false;
            unsafe {
                let _ = KillTimer(hwnd, SUGGEST_TIMER);
            }
        }
    }
    pub(super) fn dismiss_suggestions(&mut self, hwnd: HWND) {
        self.completion = None;
        self.dismiss_pending_timer(hwnd);
        if self.view.popup.take().is_some() {
            self.repaint(hwnd)
        }
    }
    pub(super) fn schedule_suggestions(&mut self, hwnd: HWND) {
        if self.focused && self.session.prompt.is_none() && !self.session.doc.read_only {
            self.suggest_pending = unsafe { SetTimer(hwnd, SUGGEST_TIMER, 105, None) } != 0;
        }
    }
    pub(super) fn show_suggestions(&mut self, hwnd: HWND, explicit: bool) -> Result<()> {
        if !self.focused
            || self.loading
            || self.session.doc.read_only
            || self.session.prompt.is_some()
            || self.session.searching()
            || self.session.head != self.session.anchor
            || !self.session.extra_ranges().is_empty()
        {
            return Ok(());
        }
        self.dismiss_suggestions(hwnd);
        self.completion = completion::request(hwnd, &mut self.session, explicit)?;
        Ok(())
    }
    pub(super) fn finish_suggestions(&mut self, hwnd: HWND) -> Result<()> {
        let Some(pending) = &self.completion else {
            return Ok(());
        };
        let Some(items) = pending.poll(&self.session) else {
            return Ok(());
        };
        let explicit = pending.explicit;
        self.completion = None;
        if let Some(items) = items {
            self.session.message.clear();
            self.view.reveal(&mut self.session)?;
            self.view.offer(&self.session, items, explicit);
            self.repaint(hwnd);
        } else if explicit {
            self.session.message = self.session.locale.text("No suggestions").into();
            self.repaint(hwnd);
        }
        Ok(())
    }
    pub(super) fn editor_key(&mut self, hwnd: HWND, key: VIRTUAL_KEY, ctrl: bool) -> Result<bool> {
        if matches!(key, VK_CONTROL | VK_SHIFT | VK_MENU) {
            return Ok(false);
        }
        let shift = pressed(VK_SHIFT);
        if self.view.popup.is_some() && !ctrl && !shift {
            match key {
                VK_UP | VK_DOWN => {
                    self.view.move_popup(if key == VK_UP { -1 } else { 1 });
                    self.repaint(hwnd);
                    return Ok(true);
                }
                VK_TAB | VK_RETURN
                    if self
                        .view
                        .accept_popup(&mut self.session, key == VK_RETURN, None)? =>
                {
                    self.changed(hwnd)?;
                    return Ok(true);
                }
                VK_ESCAPE => {
                    self.dismiss_suggestions(hwnd);
                    return Ok(true);
                }
                _ => {}
            }
        }
        self.dismiss_suggestions(hwnd);
        let s = &mut self.session;
        if self.loading || s.prompt.is_some() {
            return Ok(false);
        }
        if ctrl && matches!(key, VK_SPACE | VK_J) {
            self.show_suggestions(hwnd, true)?;
            return Ok(true);
        }
        if ctrl && shift && matches!(key, VK_OEM_4 | VK_OEM_6) {
            let row = s.doc.line_of(s.head)?;
            let folded = key == VK_OEM_4;
            s.clear_extra_ranges();
            self.view.set_fold(s, row, folded)?;
            self.status()?;
            self.repaint(hwnd);
            return Ok(true);
        }
        if matches!(key, VK_BACK | VK_DELETE) && self.view.expand_boundary(s, key == VK_BACK)? {
            self.repaint(hwnd);
            return Ok(true);
        }
        if !ctrl && matches!(key, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT) {
            let row = s.doc.line_of(s.head)?;
            let delta = match key {
                VK_UP => -1,
                VK_DOWN => 1,
                VK_PRIOR => -(self.view.rows() as i64),
                _ => self.view.rows() as i64,
            };
            let target = self
                .view
                .next_visible(row, delta)
                .min(s.doc.line_count() - 1);
            if target != row.saturating_add_signed(delta).min(s.doc.line_count() - 1) {
                s.move_lines(target as i64 - row as i64, shift)?;
                self.changed(hwnd)?;
                return Ok(true);
            }
        }
        if ctrl
            && matches!(key, VK_LEFT | VK_RIGHT | VK_L | VK_OEM_5)
            && !s.extra_ranges().is_empty()
        {
            s.clear_extra_ranges();
            self.repaint(hwnd);
        }
        Ok(false)
    }
}
