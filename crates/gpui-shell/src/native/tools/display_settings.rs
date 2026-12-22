use super::*;
use crate::hook_ingest::CliActivity;

impl Workbench {
    pub(super) fn display_keywords(&self, group: &str) -> String {
        self.labels["prefs"]["nativeDisplay"][group]
            .as_object()
            .into_iter()
            .flat_map(|o| o.iter())
            .filter(|(key, _)| group != "terminal" || !matches!(key.as_str(), "preview" | "sample"))
            .map(|(_, value)| label(value))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) fn terminal_controls(&self, fonts: Div, cx: &Context<Self>) -> Div {
        let d = &self.project.preferences.display;
        let t = self.theme;
        let l = &self.labels["prefs"]["nativeDisplay"]["terminal"];
        let text = |k: &str| label(&l[k]);
        crate::ui::col()
            .flex_none()
            .gap_4()
            .child(item(
                t,
                text("shell"),
                String::new(),
                self.choice(
                    "shell-default",
                    vec![(0, text("ps")), (1, text("cmd"))],
                    d.cmd as usize,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("family"),
                text("fallback"),
                self.choice(
                    "term-family",
                    vec![
                        (0, text("auto")),
                        (1, text("mono")),
                        (2, text("consolas")),
                        (3, text("jet")),
                    ],
                    d.font,
                    cx,
                ),
            ))
            .child(item(t, self.t("fontSize"), String::new(), fonts))
            .child(item(
                t,
                text("height"),
                String::new(),
                self.choice(
                    "term-leading",
                    vec![
                        (0, text("auto")),
                        (12, "1.2".into()),
                        (14, "1.4".into()),
                        (16, "1.6".into()),
                        (18, "1.8".into()),
                    ],
                    d.leading,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("cursor"),
                String::new(),
                self.choice(
                    "term-cursor",
                    vec![(0, text("bar")), (1, text("line")), (2, text("box"))],
                    d.cursor,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("blink"),
                String::new(),
                toggle(t, "term-blink", d.blink).on_click(cx.listener(|this, _, _, cx| {
                    let d = &mut this.project.preferences.display;
                    d.blink = !d.blink;
                    this.terminal_appearance(cx);
                    this.changed(cx);
                })),
            ))
    }

    pub(super) fn editor_controls(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let d = &self.project.preferences.display;
        let text = |k: &str| label(&self.labels["prefs"]["nativeDisplay"]["editor"][k]);
        block(t, text("title"))
            .child(item(
                t,
                text("size"),
                String::new(),
                self.choice(
                    "edit-size",
                    (10..=26).map(|n| (n, n.to_string())).collect(),
                    d.editor_size as usize,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("indent"),
                String::new(),
                self.choice(
                    "edit-indent",
                    vec![(0, text("detect")), (2, "2".into()), (4, "4".into())],
                    d.indent as usize,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("numbers"),
                String::new(),
                toggle(t, "edit-lines", !d.hide_numbers).on_click(cx.listener(|this, _, _, cx| {
                    let d = &mut this.project.preferences.display;
                    d.hide_numbers = !d.hide_numbers;
                    this.changed(cx);
                })),
            ))
            .child(item(
                t,
                text("markdown"),
                String::new(),
                self.choice(
                    "md-view",
                    vec![(0, text("preview")), (1, text("source"))],
                    d.markdown_source as usize,
                    cx,
                ),
            ))
    }

    pub(crate) fn pet_icon(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let d = &self.project.preferences.display;
        let mut color = match d.pet_skin {
            1 => t.green,
            2 => t.yellow,
            _ => t.accent,
        };
        if d.pet_activity {
            let mut priority = 0;
            for s in self.project.model.sessions.iter().filter(|s| !s.archived) {
                priority = priority.max(
                    match self.resolve_activity_for(&self.project.root, s.id, &s.session_uuid, cx) {
                        Some(CliActivity::Error) => 3,
                        Some(CliActivity::Permission | CliActivity::WaitingInput) => 2,
                        Some(CliActivity::Starting | CliActivity::Running) => 1,
                        _ => 0,
                    },
                );
            }
            color = match priority {
                3 => t.danger,
                2 => t.yellow,
                1 => t.green,
                _ => color,
            };
        }
        let mut cat = column().flex_none();
        for line in [
            " #     # ",
            " ##   ## ",
            " ####### ",
            "#########",
            "##.###.##",
            "####+####",
            " ####### ",
        ] {
            let mut pixels = row().gap_0();
            for c in line.chars() {
                pixels = pixels.child(div().size(px(d.pet_size.clamp(1, 3) as f32)).when(
                    c != ' ',
                    |v| {
                        v.bg(match c {
                            '.' => t.panel,
                            '+' => t.text,
                            _ => color,
                        })
                    },
                ));
            }
            cat = cat.child(pixels);
        }
        cat
    }

    pub(super) fn pet_controls(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let p = &self.project.preferences;
        let d = &p.display;
        let text = |k: &str| label(&self.labels["prefs"]["nativeDisplay"]["pet"][k]);
        block(t, text("preview"))
            .child(item(
                t,
                label(&self.labels["prefs"]["pixelPet"]["enabled"]),
                self.t("petHelp"),
                row()
                    .child(self.pet_icon(cx))
                    .child(
                        toggle(t, "pet", p.show_pet).on_click(cx.listener(|this, _, _, cx| {
                            this.project.preferences.show_pet = !this.project.preferences.show_pet;
                            this.changed(cx);
                        })),
                    ),
            ))
            .child(item(
                t,
                text("skin"),
                String::new(),
                self.choice(
                    "pet-skin",
                    vec![(0, text("theme")), (1, text("mint")), (2, text("gold"))],
                    d.pet_skin,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("size"),
                String::new(),
                self.choice(
                    "pet-size",
                    vec![(1, text("small")), (2, text("normal")), (3, text("large"))],
                    d.pet_size,
                    cx,
                ),
            ))
            .child(item(
                t,
                text("activity"),
                text("colors"),
                toggle(t, "pet-activity", d.pet_activity).on_click(cx.listener(
                    |this, _, _, cx| {
                        let d = &mut this.project.preferences.display;
                        d.pet_activity = !d.pet_activity;
                        this.changed(cx);
                    },
                )),
            ))
    }
}
