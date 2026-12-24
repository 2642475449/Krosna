use super::*;
use crate::{agent_panel::ORDER, git::preferences::DEFAULTS};

pub(crate) struct ProfileEditor {
    index: Option<usize>,
    name: Entity<Input>,
    instructions: Entity<Input>,
    make_default: bool,
    error: Option<&'static str>,
}
fn card(t: Theme) -> Div {
    super::card(t).flex_none().p_3()
}
impl Workbench {
    pub(crate) fn schedule_fetch(&mut self, cx: &mut Context<Self>) {
        self.tools.fetch_timer = None;
        let settings = &self.project.preferences.git;
        if !settings.auto_fetch {
            return;
        }
        let interval = std::time::Duration::from_secs(settings.minutes.clamp(1, 60) as u64 * 60);
        self.tools.fetch_timer = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(interval).await;
            let Ok(repo) = this.update(cx, |this, _| {
                this.tools
                    .git
                    .as_ref()
                    .filter(|repo| !this.tools.git_busy && repo.upstream.is_some())
                    .map(|repo| (repo.root.clone(), this.tools.serial))
            }) else {
                break;
            };
            let Some((root, serial)) = repo else { continue };
            let result = cx
                .background_spawn(async move { git::background_fetch(&root) })
                .await;
            if this
                .update(cx, |this, cx| {
                    if this.tools.serial != serial || this.tools.git_busy {
                        return;
                    }
                    match result {
                        Ok(_) if !this.tools.inline_diff && this.tools.patch.is_empty() => {
                            this.refresh_chrome(cx)
                        }
                        Err(e) => this.git_error_toast(&git::Action::Fetch, &e, cx),
                        _ => {}
                    }
                })
                .is_err()
            {
                break;
            }
        }));
    }
    fn edit_profile(&mut self, index: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let s = &self.project.preferences.git;
        let p = index.and_then(|i| s.profiles.get(i));
        let name = cx.new(|cx| Input::new(self.theme, p.map_or("", |p| &p.name), cx));
        let instructions =
            cx.new(|cx| Input::multiline(self.theme, p.map_or("", |p| &p.instructions), cx));
        name.focus_handle(cx).focus(w, cx);
        self.tools.pref_menu = None;
        self.tools.profile_editor = Some(ProfileEditor {
            index,
            name,
            instructions,
            make_default: index == Some(s.selected),
            error: None,
        });
        cx.notify()
    }
    fn profile_form(&self, e: &ProfileEditor, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let l = &self.labels["prefs"]["agents"]["gitProfiles"];
        let mut presets = row().flex_wrap();
        for (i, p) in DEFAULTS.iter().enumerate() {
            presets = presets.child(
                button(t, ("preset", i), label(&l["presets"][&p.id]), false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(e) = &this.tools.profile_editor {
                            e.instructions
                                .update(cx, |input, cx| input.set(&DEFAULTS[i].instructions, cx));
                        }
                    },
                )),
            );
        }
        card(t)
            .child(heading(label(
                &l[if e.index.is_some() {
                    "editTitle"
                } else {
                    "createTitle"
                }],
            )))
            .child(label(&l["name"]))
            .child(e.name.clone())
            .child(presets)
            .child(label(&l["instructions"]))
            .child(e.instructions.clone())
            .when_some(e.error, |d, key| {
                d.child(div().text_color(t.remove).child(label(&l[key])))
            })
            .child(
                row()
                    .flex_wrap()
                    .when(
                        e.index != Some(self.project.preferences.git.selected),
                        |d| {
                            d.child(label(&l["makeDefault"])).child(
                                toggle(t, "make-default", e.make_default).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(e) = &mut this.tools.profile_editor {
                                            e.make_default = !e.make_default;
                                            cx.notify()
                                        }
                                    },
                                )),
                            )
                        },
                    )
                    .child(div().flex_1())
                    .child(
                        button(t, "cancel-profile", self.t("cancel"), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.tools.profile_editor = None;
                                cx.notify()
                            },
                        )),
                    )
                    .child(button(t, "save-profile", label(&l["save"]), true).on_click(
                        cx.listener(|this, _, _, cx| {
                            let Some(e) = &mut this.tools.profile_editor else {
                                return;
                            };
                            match this.project.preferences.git.save(
                                e.index,
                                &e.name.read(cx).text(),
                                &e.instructions.read(cx).text(),
                                e.make_default,
                            ) {
                                Ok(()) => {
                                    this.tools.profile_editor = None;
                                    this.changed(cx)
                                }
                                Err(key) => {
                                    e.error = Some(key);
                                    cx.notify()
                                }
                            }
                        }),
                    )),
            )
    }
    fn delete_profile(&mut self, i: usize, _w: &mut Window, cx: &mut Context<Self>) {
        let l = &self.labels["prefs"]["agents"]["gitProfiles"];
        let title = label(&l["deleteTitle"]);
        let detail = label(&l["deleteDescription"]);
        let cancel = self.t("cancel");
        let delete = self.t("delete");
        let epoch = self.epoch;
        self.show_confirm(
            title,
            Some(detail),
            cancel,
            delete,
            crate::confirm::ConfirmTone::Danger,
            move |this, _, cx| {
                if this.epoch == epoch {
                    this.project.preferences.git.remove(i);
                    this.changed(cx);
                }
            },
            cx,
        );
    }
    pub(super) fn git_settings(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let s = &self.project.preferences.git;
        let a = &self.labels["prefs"]["agents"];
        let l = &a["gitProfiles"];
        let g = &a["gitGenerator"];
        let title = row()
            .justify_between()
            .child(heading(section_title(&self.labels, "git")));
        if let Some(e) = &self.tools.profile_editor {
            return column()
                .gap_4()
                .child(title)
                .child(self.profile_form(e, cx));
        }
        let changed = DEFAULTS.iter().any(|p| !s.profiles.contains(p));
        let actions = row().when(changed, |d| {
            d.child(
                button(t, "reset-git-profiles", label(&l["resetBuiltIn"]), false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.project.preferences.git.restore_defaults();
                        this.changed(cx)
                    }),
                ),
            )
        });
        let title = title.child(
            actions.child(
                crate::ui::button(
                    t,
                    "new-profile",
                    crate::ui::ButtonVariant::Primary,
                    crate::ui::ControlSize::Regular,
                    crate::shell::symbol("plus", 14.),
                )
                .px_4()
                .gap(px(6.))
                .child(label(&l["add"]))
                .on_click(cx.listener(|this, _, w, cx| this.edit_profile(None, w, cx))),
            ),
        );
        let options = [1, 3, 5, 10, 20, 30, 60]
            .into_iter()
            .map(|n| {
                (
                    n,
                    self.t("gitFetchMinutes")
                        .replace("{{count}}", &n.to_string()),
                )
            })
            .collect();
        let names = s
            .profiles
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.name.clone()))
            .collect();
        let controls = card(t).bg(t.app).child(
            row()
                .flex_wrap()
                .gap_4()
                .child(row().child(self.t("gitAutoFetch")).child(
                    toggle(t, "auto-fetch", s.auto_fetch).on_click(cx.listener(
                        |this, _, _, cx| {
                            let s = &mut this.project.preferences.git;
                            s.auto_fetch = !s.auto_fetch;
                            this.schedule_fetch(cx);
                            this.changed(cx)
                        },
                    )),
                ))
                .child(
                    row()
                        .child(self.t("gitAutoFetchInterval"))
                        .child(self.choice("git-interval", options, s.minutes, cx)),
                )
                .child(
                    row()
                        .child(label(&l["defaultSelectLabel"]))
                        .child(self.choice("git-default", names, s.selected, cx)),
                ),
        );
        let inherit = self
            .default_cli()
            .map(|a| label(&g["inheritDefault"]).replace("{{agent}}", a.name()))
            .unwrap_or_else(|| label(&g["inheritDefaultUnset"]));
        let agents = std::iter::once((0, inherit))
            .chain(
                ORDER
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (i + 1, a.name().to_owned())),
            )
            .collect();
        let selected = ORDER
            .iter()
            .position(|a| Some(*a) == s.agent)
            .map_or(0, |i| i + 1);
        let generator = card(t)
            .child(heading(label(&g["title"])))
            .child(
                row()
                    .flex_wrap()
                    .child(label(&g["agent"]))
                    .child(self.choice("git-agent", agents, selected, cx)),
            )
            .child(div().text_color(t.muted).child(label(&g["cliManagedHint"])));
        let line = || row().px_4().py_3();
        let mut table = card(t).p_0().gap_0().child(
            line()
                .bg(t.app)
                .rounded_t_lg()
                .text_color(t.muted)
                .child(div().flex_1().child(label(&l["layout"]["title"])))
                .child(div().w(px(84.)).child(label(&l["columns"]["source"])))
                .child(
                    div()
                        .w(px(142.))
                        .text_right()
                        .child(label(&l["columns"]["actions"])),
                ),
        );
        for (i, p) in s.profiles.iter().enumerate() {
            let original = DEFAULTS.iter().find(|d| d.id == p.id);
            let summary = if original == Some(p) {
                label(&l["layout"]["summaries"][&p.id])
            } else {
                p.instructions.lines().next().unwrap_or_default().to_owned()
            };
            let source = match original {
                None => "custom",
                Some(d) if d != p => "modified",
                _ => "builtIn",
            };
            table = table.child(
                line()
                    .border_t_1()
                    .border_color(t.card_border)
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child(
                                row()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(p.name.clone()),
                                    )
                                    .when(i == s.selected, |d| {
                                        d.child(
                                            crate::ui::row()
                                                .flex_none()
                                                .gap(px(4.))
                                                .rounded_md()
                                                .px_2()
                                                .bg(t.active)
                                                .text_color(t.text)
                                                .child(crate::shell::symbol("check", 11.))
                                                .child(label(&l["default"])),
                                        )
                                    }),
                            )
                            .child(div().truncate().text_color(t.muted).child(summary)),
                    )
                    .child(div().w(px(84.)).child(label(&l[source])))
                    .child(
                        row()
                            .w(px(142.))
                            .justify_end()
                            .child(
                                button(t, ("edit-profile", i), self.t("edit"), false).on_click(
                                    cx.listener(move |this, _, w, cx| {
                                        this.edit_profile(Some(i), w, cx)
                                    }),
                                ),
                            )
                            .when(s.profiles.len() > 1, |d| {
                                d.child(
                                    button(t, ("delete-profile", i), self.t("delete"), false)
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            this.delete_profile(i, w, cx)
                                        })),
                                )
                            }),
                    ),
            );
        }
        column()
            .flex_none()
            .gap_4()
            .child(title)
            .child(controls)
            .child(generator)
            .child(table)
    }
}
