use super::*;
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

impl Menu {
    fn editor(s: &Session) -> Result<Self> {
        let menu = Self(unsafe { CreatePopupMenu()? });
        let editable = !s.doc.read_only;
        let selection = !s.range().is_empty() || s.extra_ranges().iter().any(|r| !r.is_empty());
        let paste = editable && unsafe { IsClipboardFormatAvailable(13) }.is_ok();
        let items = [
            (VK_X, "Cut", editable && selection),
            (VK_C, "Copy", selection),
            (VK_V, "Paste", paste),
            (VK_A, "Select all", !s.doc.is_empty()),
            (VK_D, "Add next occurrence", !s.doc.is_empty()),
            (
                VK_J,
                "Show suggestions",
                editable && !selection && s.extra_ranges().is_empty(),
            ),
            (VK_F, "Find", true),
            (VK_H, "Replace", editable),
            (VK_G, "Go to line", true),
            (VK_S, "Save", editable && s.doc.dirty()),
        ];
        for (key, name, enabled) in items {
            if key == VK_F || key == VK_S {
                unsafe {
                    AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
                }
            }
            let text = HSTRING::from(format!(
                "{}\tCtrl+{}",
                s.locale.text(name),
                char::from(key.0 as u8)
            ));
            let flags = if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            unsafe {
                AppendMenuW(menu.0, flags, key.0 as usize, &text)?;
            }
        }
        if s.diff.is_some() {
            return Ok(menu);
        }
        unsafe {
            AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            for (id, label, key) in [
                (256, "Go to definition", "F12"),
                (257, "Find references", "Shift+F12"),
            ] {
                let text = HSTRING::from(format!("{}\t{}", s.locale.text(label), key));
                AppendMenuW(menu.0, MF_STRING, id, &text)?;
            }
        }
        Ok(menu)
    }
}

impl Window {
    pub(super) fn context_menu(&mut self, hwnd: HWND, point: LPARAM) -> Result<()> {
        self.session.prompt = None;
        self.session.cancel_search();
        let mut at = self.view.caret;
        unsafe {
            if point.0 == -1 {
                at.y += (self.config.font_size * self.view.scale) as i32;
                ClientToScreen(hwnd, &mut at).ok()?;
            } else {
                at = POINT {
                    x: point.0 as i16 as i32,
                    y: (point.0 >> 16) as i16 as i32,
                };
                let mut client = at;
                ScreenToClient(hwnd, &mut client).ok()?;
                let hit = self.view.hit(
                    &mut self.session,
                    client.x as f32 / self.view.scale,
                    client.y as f32 / self.view.scale,
                )?;
                let selection = self.session.range();
                if (hit < selection.start || hit > selection.end)
                    && !self
                        .session
                        .extra_ranges()
                        .iter()
                        .any(|r| r.start <= hit && hit <= r.end)
                {
                    self.session.select(hit, false);
                }
            }
            let _ = SetFocus(hwnd);
            self.focused = GetFocus() == hwnd;
            self.status()?;
            self.view.paint(&mut self.session, self.focused)?;
            let menu = Menu::editor(&self.session)?;
            // Return the menu ID directly so WM_COMMAND can't re-enter a borrowed editor.
            let choice = TrackPopupMenu(
                menu.0,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                at.x,
                at.y,
                0,
                hwnd,
                None,
            )
            .0;
            if choice == 0 {
                return Ok(());
            }
            if matches!(choice, 256 | 257) {
                return self.navigate_symbol(self.session.head, choice == 257);
            }
            let key = VIRTUAL_KEY(choice as u16);
            if key == VK_J {
                return self.show_suggestions(hwnd, true);
            }
            if key == VK_S {
                self.save()?;
            } else {
                self.session.key(hwnd, key, true, false, self.view.rows())?;
            }
        }
        self.changed(hwnd)
    }
}

#[test]
fn context_menu_localizes_and_disables_destructive_actions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("file.txt");
    std::fs::write(&path, "中文")?;
    let mut session = Session::new(Document::open(&path)?, 1)?;
    session.locale = locale::Locale::Chinese;
    let menu = Menu::editor(&session)?;
    unsafe {
        let mut text = [0u16; 64];
        let count = GetMenuStringW(menu.0, VK_C.0 as u32, Some(&mut text), MF_BYCOMMAND);
        assert_eq!(String::from_utf16(&text[..count as usize])?, "复制\tCtrl+C");
        assert_ne!(
            GetMenuState(menu.0, VK_X.0 as u32, MF_BYCOMMAND) & MF_GRAYED.0,
            0
        );
        session.select(3, true);
        let menu = Menu::editor(&session)?;
        assert_eq!(
            GetMenuState(menu.0, VK_X.0 as u32, MF_BYCOMMAND) & MF_GRAYED.0,
            0
        );
    }
    Ok(())
}
