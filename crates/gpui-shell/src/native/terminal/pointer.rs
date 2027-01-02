use super::*;
fn local_drag(agent: Agent, alt: bool) -> bool {
    !alt && !matches!(agent, Agent::PowerShell | Agent::Cmd)
}

impl Terminal {
    // 原生冒烟测试用真实 VT 网格和当前画布坐标派发鼠标事件。
    pub(crate) fn smoke_link(&self, name: &str) -> Point<Pixels> {
        let mut p = self.process.grid.lock().expect("smoke grid");
        p.screen_mut().set_scrollback(0);
        p.process(format!("\r\n{name}:2:4\r\n").as_bytes());
        let row = p.screen().cursor_position().0.saturating_sub(1);
        self.origin.get() + point(self.width * 2.5, self.height * (row as f32 + 0.5))
    }
    pub(crate) fn smoke_agent_drag(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let original = self.agent;
        self.agent = Agent::Claude;
        let feed = |term: &Self, bytes: &[u8]| {
            term.process.grid.lock().expect("smoke grid").process(bytes);
        };
        feed(
            self,
            b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[2J\x1b[1;1HClaude Code",
        );
        for (row, expected) in [(2., None), (0., Some("Claude Code"))] {
            let start = self.origin.get() + point(self.width * 0.5, self.height * (row + 0.5));
            let end = start + point(self.width * 20., self.height * 3.);
            self.pointer_down(
                &MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count: 1,
                    modifiers: Default::default(),
                    first_mouse: false,
                },
                w,
                cx,
            );
            assert!(self.mouse.is_none() && self.pending_click.is_some());
            self.pointer_move(
                &MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                },
                w,
                cx,
            );
            assert!(self.pending_click.is_none());
            self.pointer_up(
                &gpui::MouseUpEvent {
                    position: end,
                    button: MouseButton::Left,
                    click_count: 1,
                    modifiers: Default::default(),
                },
                w,
                cx,
            );
            let p = self.process.grid.lock().expect("smoke grid");
            assert_eq!(self.selection.is_some(), expected.is_some());
            assert_eq!(
                self.selection
                    .and_then(|r| grid::selection_text(p.screen(), r))
                    .as_deref()
                    .map(str::trim),
                expected
            );
        }
        self.agent = Agent::Codex;
        self.smoke_ctrl_c(w, cx);
        feed(
            self,
            b"\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1049l",
        );
        self.agent = original;
        println!("TERMINAL_AGENT_SELECTION_OK");
    }
    pub fn contains(&self, pos: Point<Pixels>) -> bool {
        self.process
            .visible
            .load(std::sync::atomic::Ordering::Acquire)
            && self.bounds.get().contains(&pos)
    }
    pub fn insert_files(&mut self, paths: &[PathBuf], w: &mut Window, cx: &mut Context<Self>) {
        if self.readonly || !self.status.running() {
            cx.emit(Event::PasteError("clipboardSessionChanged"));
            return;
        }
        let text = links::references_for(self.agent, self.shell_id.as_deref(), paths);
        if text.is_empty() {
            cx.emit(Event::PasteError("dropFilesFailed"));
            return;
        }
        self.focus.focus(w, cx);
        self.search = None;
        self.search_job = None;
        cx.emit(Event::Dropped);
        if self.agent == Agent::Antigravity && paths.iter().any(|p| p.is_dir()) {
            let l = |k: &str| self.labels[k].as_str().unwrap_or_default().to_owned();
            cx.emit(Event::Confirm {
                title: self.labels["links"]["antigravityDirectoryDropTitle"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                detail: self.labels["links"]["antigravityDirectoryDropContent"]
                    .as_str()
                    .map(str::to_owned),
                cancel: l("cancel"),
                confirm: l("paste"),
                text,
            });
        } else {
            self.send(text, cx)
        }
    }
    fn directory(&self) -> PathBuf {
        self.process
            .grid
            .lock()
            .ok()
            .and_then(|p| p.callbacks().1.cwd.clone())
            .unwrap_or_else(|| self.cwd.clone())
    }
    pub(super) fn link(&self, pos: Position) -> Option<links::Link> {
        if self.readonly { return None; }
        let mut p = self.process.grid.lock().ok()?;
        p.link(pos)
    }
    pub(super) fn hover_at(
        &mut self,
        link: Option<links::Link>,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.hover_link == link {
            return;
        }
        self.verified = link.as_ref().filter(|l| l.web).map(|_| true);
        self.hover_link = link.clone();
        cx.emit(Event::Hover(link.map(|l| (l, self.directory(), point))));
        cx.notify()
    }
    pub fn validate_hover(&mut self, link: &links::Link, valid: bool, cx: &mut Context<Self>) {
        if self.hover_link.as_ref() == Some(link) {
            self.verified = Some(valid);
            cx.notify()
        }
    }
    pub(super) fn context_menu(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(w, cx);
        self.activation = None;
        self.pending_click = None;
        self.press = None;
        cx.stop_propagation();
        cx.emit(Event::ContextMenu(e.position));
    }

    pub(crate) fn selected_text(&self) -> Option<String> {
        let range = self.selection?;
        let p = self.process.grid.lock().ok()?;
        grid::selection_text(p.screen(), range)
    }

    pub(crate) fn select_viewport(&mut self, cx: &mut Context<Self>) {
        if let Ok(p) = self.process.grid.lock() {
            let (rows, cols) = p.screen().size();
            self.selection = Some(((0, 0), (rows.saturating_sub(1), cols.saturating_sub(1))));
        }
        cx.notify();
    }

    pub(super) fn pointer_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(w, cx);
        self.activation = None;
        self.mouse = None;
        self.pending_click = None;
        self.press = None;
        let pos = self.hit(e.position);
        let link = if e.modifiers.alt || e.modifiers.shift {
            None
        } else {
            self.link(pos).filter(|l| {
                e.modifiers.control
                    || self.hover_link.as_ref() != Some(l)
                    || self.verified != Some(false)
            })
        };
        if let Some(link) = link {
            if e.click_count >= 2 {
                self.selection = Some(link.range);
                cx.notify();
                return;
            }
            self.press = Some((pos, link));
        } else if !e.modifiers.shift
            && !local_drag(self.agent, e.modifiers.alt)
            && self.mouse_report(pos, 0, false, cx)
        {
            self.mouse = Some(pos);
            return;
        } else if e.click_count >= 2 {
            self.selection = self
                .process
                .grid
                .lock()
                .ok()
                .and_then(|p| grid::word(p.screen(), pos));
            cx.notify();
            return;
        }
        // 智能体可能自行绘制整行选区。延迟到松开再上报单击，拖动只走本地文本选区。
        if self.press.is_none() && !e.modifiers.shift && local_drag(self.agent, e.modifiers.alt) {
            self.pending_click = Some(pos);
        }
        self.selection = Some((pos, pos));
        cx.notify()
    }
    pub(super) fn pointer_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = self.hit(e.position);
        if !e.dragging() {
            let link = if e.modifiers.alt || e.modifiers.shift {
                None
            } else {
                self.link(pos)
            };
            self.hover_at(link, e.position, cx);
            return;
        }
        if self.press.as_ref().is_some_and(|(p, _)| *p != pos) {
            self.press = None
        }
        self.hover_at(None, e.position, cx);
        if let Some(old) = self.mouse {
            if old != pos {
                self.mouse_report(pos, 32, false, cx);
                self.mouse = Some(pos);
            }
        } else if let Some((a, _)) = self.selection {
            if a != pos {
                self.pending_click = None;
            }
            self.selection = Some((a, pos));
            cx.notify()
        }
    }
    pub(super) fn pointer_up(
        &mut self,
        e: &gpui::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = self.hit(e.position);
        if self.mouse.take().is_some() {
            self.mouse_report(pos, 0, true, cx);
            return;
        }
        if let Some(start) = self.pending_click.take() {
            if pos == start && self.selection == Some((start, start)) {
                self.selection = None;
                if self.mouse_report(pos, 0, false, cx) {
                    self.mouse_report(pos, 0, true, cx);
                }
                cx.notify();
                return;
            }
        }
        if let Some((start, link)) = self.press.take() {
            if pos == start
                && self.selection == Some((pos, pos))
                && !e.modifiers.alt
                && self.link(pos).as_ref() == Some(&link)
            {
                self.selection = None;
                let anchor = e.position;
                let cwd = self.directory();
                if e.modifiers.control && !link.web {
                    cx.emit(Event::Link(link, cwd, anchor, true));
                } else {
                    // 第二次按下取消单击，保留双击选区。
                    self.activation = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(300))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.contains(anchor)
                                && this.selection.is_none()
                                && this.link(pos).as_ref() == Some(&link)
                            {
                                cx.emit(Event::Link(link, cwd, anchor, false))
                            }
                        });
                    }));
                }
                cx.notify();
                return;
            }
        }
        if self.selection.is_some_and(|(a, b)| {
            a == b
                || self.process.grid.lock().is_ok_and(|p| {
                    !(a.0.min(b.0)..=a.0.max(b.0))
                        .any(|r| grid::selected_columns(p.screen(), r, (a, b)).is_some())
                })
        }) {
            self.selection = None;
            cx.notify()
        }
    }
}

#[test]
fn agent_drags_stay_local_unless_alt_is_held() {
    for agent in [
        Agent::Claude,
        Agent::Codex,
        Agent::Antigravity,
        Agent::OpenCode,
        Agent::Qoder,
        Agent::Pi,
        Agent::Grok,
    ] {
        assert!(local_drag(agent, false));
        assert!(!local_drag(agent, true));
    }
    for shell in [Agent::PowerShell, Agent::Cmd] {
        assert!(!local_drag(shell, false));
    }
}
