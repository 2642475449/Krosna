use super::*;
use crate::{
    shell::{bitmap, symbol, tip},
    ui::{self, button as ui_button, tokens, ButtonVariant, ControlSize},
    voice::{Mode, MODELS, POLISH, STYLES},
};
use base64::{engine::general_purpose::STANDARD, Engine};
use gpui::{FontWeight, Rgba};
use std::sync::LazyLock;

static MIMO_ICON: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!(
            "../../../../../src/assets/voice-provider-icons/mimo.png"
        ))
    )
});

const OPENAI_ICON: &str = include_str!("../../../../../src/assets/voice-provider-icons/openai.svg");

static DASHSCOPE_ICON: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/x-icon;base64,{}",
        STANDARD.encode(include_bytes!(
            "../../../../../src/assets/voice-provider-icons/dashscope.ico"
        ))
    )
});

static DEEPSEEK_ICON: LazyLock<String> = LazyLock::new(|| {
    format!(
        "data:image/x-icon;base64,{}",
        STANDARD.encode(include_bytes!(
            "../../../../../src/assets/voice-provider-icons/deepseek.ico"
        ))
    )
});

const EYE_OPEN_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2.06 12.35a1 1 0 0 1 0-.7C3.42 7.68 7.36 5 12 5s8.58 2.68 9.94 6.65a1 1 0 0 1 0 .7C20.58 16.32 16.64 19 12 19s-8.58-2.68-9.94-6.65Z"/><circle cx="12" cy="12" r="3"/></svg>"##;

const EYE_CLOSED_ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M10.73 5.08A10.7 10.7 0 0 1 12 5c4.64 0 8.58 2.68 9.94 6.65a1 1 0 0 1 0 .7 10.5 10.5 0 0 1-1.67 2.69"/><path d="M6.61 6.61A10.5 10.5 0 0 0 2.06 11.65a1 1 0 0 0 0 .7C3.42 16.32 7.36 19 12 19a10.4 10.4 0 0 0 5.39-1.61"/><path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/><path d="M3 3l18 18"/></svg>"##;

#[test]
fn voice_provider_icons_render_at_selector_size() {
    for provider in 0..3 {
        let source = provider_icon_source(provider);
        assert!(
            crate::icons::control_icon(&source, 16, u32::MAX).is_some(),
            "voice provider {provider}"
        );
    }
    assert!(
        crate::icons::control_icon(&DEEPSEEK_ICON, 20, u32::MAX).is_some(),
        "deepseek icon"
    );
    for (name, icon) in [("eye-open", EYE_OPEN_ICON), ("eye-closed", EYE_CLOSED_ICON)] {
        assert!(
            crate::icons::control_icon(icon, 15, u32::MAX).is_some(),
            "{name}"
        );
    }
}

fn provider_icon_source(provider: usize) -> String {
    match provider {
        0 => MIMO_ICON.clone(),
        1 => DASHSCOPE_ICON.clone(),
        _ => OPENAI_ICON.to_owned(),
    }
}

impl Workbench {
    pub(crate) fn voice_choice(&mut self, key: &str, v: usize, cx: &mut Context<Self>) {
        let c = &mut self.voice.config;
        match key {
            "voice-provider" if c.provider != v => {
                c.provider = v;
                c.model_index = 0;
                self.voice.reset_key_field(v, cx);
            }
            "voice-model" => c.model_index = v,
            "voice-region" => c.region = v,
            "voice-auth" => c.api = v == 1,
            "voice-lang" => c.language = v,
            "voice-style" => c.style = v,
            "voice-polish-model" => c.polish_model = v,
            "voice-target" => c.terminal = v == 1,
            _ => return,
        }
        self.save_voice(None, cx);
    }

    fn voice_select(
        &self,
        key: &'static str,
        index: usize,
        options: Vec<(String, Option<String>)>,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let open = self.tools.pref_menu == Some(key);
        let (current_label, current_icon) = options
            .get(index)
            .cloned()
            .unwrap_or_else(|| (String::new(), None));
        let mut box_ = select_trigger_box(t, open).w_full().min_w_0().child(
            self.preference_trigger(key, cx)
                .h(px(36.))
                .child(
                    row()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .when_some(current_icon, |d, src| d.child(bitmap(src, 16.)))
                        .child(div().flex_1().truncate().child(current_label)),
                )
                .child(div().text_color(t.tertiary).child(crate::ui::select_arrow(open, 12.))),
        );
        if self.chrome.dropdown.key() == Some(key) {
            let mut list = select_dropdown(t, ("voice-opts", index), 240.)
                .w(px(320.));
            for (v, (text, icon)) in options.into_iter().enumerate() {
                let active = v == index;
                list = list.child(
                    row()
                        .id((key, v))
                        .h(px(32.))
                        .px_3()
                        .gap_2()
                        .cursor_pointer()
                        .when(active, |d| d.bg(t.active))
                        .hover(move |s| s.bg(if active { t.active } else { t.hover }))
                        .when_some(icon, |d, src| d.child(bitmap(src, 16.)))
                        .child(div().flex_1().truncate().child(text))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tools.pref_menu = None;
                            this.voice_choice(key, v, cx);
                        })),
                );
            }
            let target =
                gpui::Bounds::new(gpui::point(px(-1.), px(0.)), gpui::size(px(320.), px(38.)));
            box_ = box_.child(gpui::deferred(
                gpui::anchored()
                    .position_mode(gpui::AnchoredPositionMode::Local)
                    .attach(target, gpui::Anchor::BottomLeft)
                    .child(self.preference_dropdown(list, open, cx)),
            ));
        }
        box_
    }

    fn voice_field(&self, title: String, action: Option<Div>, control: impl IntoElement) -> Div {
        let t = self.theme;
        column()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(
                row()
                    .justify_between()
                    .min_h(px(20.))
                    .child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child(title),
                    )
                    .children(action),
            )
            .child(control)
    }

    fn voice_key_field(&self, id: usize, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let field_idx = if id == 3 { 2 } else { 0 };
        let input = &self.voice.fields[field_idx];
        let hidden = input.read(cx).secret;
        let has_draft = self.voice.has_key_draft(id, cx);
        let stored = self.voice.configured[id];
        let mut actions = row().gap_1();
        if stored {
            actions = actions.child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(tokens::RADIUS_SEGMENT))
                    .bg(Rgba { a: 0.12, ..t.green })
                    .text_size(px(tokens::TEXT_MICRO))
                    .text_color(t.green)
                    .child(self.vt("stored")),
            );
        }
        if has_draft {
            actions = actions.child(
                ui_button(
                    t,
                    ("save-secret", id),
                    ButtonVariant::Primary,
                    ControlSize::IconSm,
                    self.vt("apply"),
                )
                .h(px(22.))
                .px_2()
                .text_size(px(tokens::TEXT_MICRO))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_voice(if id == 3 { Mode::Polish } else { Mode::Probe }, cx);
                })),
            );
        }
        if stored {
            actions = actions.child(
                ui_button(
                    t,
                    ("forget-key", id),
                    ButtonVariant::Ghost,
                    ControlSize::IconSm,
                    self.vt("forget"),
                )
                .h(px(22.))
                .px_2()
                .text_size(px(tokens::TEXT_MICRO))
                .text_color(t.muted)
                .on_click(cx.listener(move |this, _, _, cx| this.clear_voice_key(id, cx))),
            );
        }
        let control = div()
            .relative()
            .w_full()
            .child(input.clone())
            .child(
                ui::icon_button_with_hover(
                    ("toggle-secret", id),
                    ControlSize::IconSm,
                    bitmap(if hidden { EYE_CLOSED_ICON } else { EYE_OPEN_ICON }, 15.),
                    t.hover,
                    t.text,
                )
                .size(px(24.))
                .text_color(t.muted)
                .absolute()
                .right(px(6.))
                .top(px(6.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.voice.toggle_key_visibility(id, cx);
                    cx.notify();
                })),
            );
        self.voice_field(self.vt("apiKey"), Some(actions), control)
    }

    pub(super) fn voice_settings(&self, _page: Div, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let c = &self.voice.config;
        let l = &self.labels["prefs"]["voiceRecognition"];
        let layout = &l["layout"];
        let options_l = &l["modelOptions"];
        let language = &l["language"];

        let provider_opts = ["MiMo", "DashScope", "OpenAI"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| (name.to_owned(), Some(provider_icon_source(i))))
            .collect();
        let model_opts = MODELS[c.provider]
            .iter()
            .map(|m| ((*m).to_owned(), None))
            .collect();
        let right_row2 = match c.provider {
            0 => self.voice_field(
                self.vt("polishingAuthLabel"),
                None,
                self.voice_select(
                    "voice-auth",
                    c.api as usize,
                    vec![("Token Plan".to_owned(), None), ("API".to_owned(), None)],
                    cx,
                ),
            ),
            1 => {
                let region_opts = [
                    "polishingRegionBeijing",
                    "polishingRegionSingapore",
                    "polishingRegionUs",
                ]
                .into_iter()
                .map(|k| (self.vt(k), None))
                .collect();
                let mut f = self.voice_field(
                    self.vt("region"),
                    None,
                    self.voice_select("voice-region", c.region, region_opts, cx),
                );
                if c.live() && c.region == 2 {
                    f = f.child(
                        div()
                            .text_size(px(tokens::TEXT_LABEL))
                            .text_color(t.yellow)
                            .child(self.vt("realtimeRegionHint")),
                    );
                }
                f
            }
            _ => self.voice_field(
                self.vt("baseUrlLabel"),
                Some(
                    row().child(
                        ui_button(
                            t,
                            "save-base-url",
                            ButtonVariant::Ghost,
                            ControlSize::IconSm,
                            self.vt("apply"),
                        )
                        .h(px(22.))
                        .px_2()
                        .text_size(px(tokens::TEXT_MICRO))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.apply_voice(Mode::Probe, cx);
                        })),
                    ),
                ),
                self.voice.fields[1].clone(),
            ),
        };
        let lang_row = if c.language_supported() {
            let lang_opts = ["auto", "zh", "en", "ja"]
                .into_iter()
                .map(|k| (label(&language["options"][k]), None))
                .collect();
            row()
                .items_end()
                .gap(px(20.))
                .child(self.voice_field(
                    label(&language["label"]),
                    None,
                    self.voice_select("voice-lang", c.language, lang_opts, cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .pb(px(8.))
                        .text_size(px(tokens::TEXT_LABEL))
                        .text_color(t.muted)
                        .child(label(&language["hint"])),
                )
        } else {
            row().child(
                div()
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(label(&language["unsupported"])),
            )
        };

        let mode_tag = label(&options_l[if c.live() { "realtime" } else { "nonRealtime" }]);
        let asr_section = column()
            .flex_none()
            .gap_4()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(
                row()
                    .justify_between()
                    .child(
                        row()
                            .gap_2()
                            .child(heading(label(&layout["recognition"])))
                            .child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(tokens::RADIUS_CONTROL))
                                    .border_1()
                                    .border_color(if c.live() {
                                        Rgba {
                                            a: 0.32,
                                            ..t.accent
                                        }
                                    } else {
                                        t.border
                                    })
                                    .bg(if c.live() {
                                        Rgba {
                                            a: 0.10,
                                            ..t.accent
                                        }
                                    } else {
                                        t.hover
                                    })
                                    .text_size(px(tokens::TEXT_MICRO))
                                    .text_color(if c.live() { t.accent } else { t.muted })
                                    .child(mode_tag),
                            ),
                    )
                    .child(
                        ui_button(
                            t,
                            "asr-probe",
                            ButtonVariant::Secondary,
                            ControlSize::Compact,
                            self.vt("testConnection"),
                        )
                        .tooltip(tip(self.vt("testConnectionDesc"), t))
                        .on_click(
                            cx.listener(|this, _, _, cx| this.voice_action(Mode::Probe, None, cx)),
                        ),
                    ),
            )
            .child(
                row()
                    .items_start()
                    .gap(px(20.))
                    .child(self.voice_field(
                        self.vt("serviceProvider"),
                        None,
                        self.voice_select("voice-provider", c.provider, provider_opts, cx),
                    ))
                    .child(self.voice_key_field(c.provider, cx)),
            )
            .child(
                row()
                    .items_start()
                    .gap(px(20.))
                    .child(self.voice_field(
                        self.vt("model"),
                        None,
                        self.voice_select("voice-model", c.model_index, model_opts, cx),
                    ))
                    .child(right_row2),
            )
            .child(lang_row);

        let mut polish_section = column()
            .flex_none()
            .gap_4()
            .border_t_1()
            .border_color(t.card_border)
            .pt_5()
            .child(
                row()
                    .justify_between()
                    .child(heading(self.vt("polishingLabel")))
                    .child(
                        row()
                            .gap_3()
                            .child(
                                row()
                                    .gap_2()
                                    .child(bitmap(DEEPSEEK_ICON.clone(), 20.))
                                    .child(
                                        div()
                                            .text_size(px(tokens::TEXT_BODY))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("DeepSeek"),
                                    ),
                            )
                            .child(
                                toggle(t, "voice-polish", c.polish)
                                    .tooltip(tip(self.vt("polishingDesc"), t))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.voice.config.polish = !this.voice.config.polish;
                                        this.save_voice(None, cx);
                                    })),
                            ),
                    ),
            );
        if c.polish {
            let polish_models = POLISH.iter().map(|m| ((*m).to_owned(), None)).collect();
            let style_opts = STYLES
                .iter()
                .map(|k| (label(&l["polishingStyles"][*k]), None))
                .collect();
            let show_inst = self.voice.show_instructions;
            polish_section = polish_section
                .child(
                    row()
                        .items_start()
                        .gap(px(20.))
                        .child(self.voice_key_field(3, cx))
                        .child(
                            self.voice_field(
                                self.vt("polishingModelLabel"),
                                None,
                                row()
                                    .gap_2()
                                    .w_full()
                                    .child(div().flex_1().min_w_0().child(self.voice_select(
                                        "voice-polish-model",
                                        c.polish_model,
                                        polish_models,
                                        cx,
                                    )))
                                    .child(
                                        ui_button(
                                            t,
                                            "polish-probe",
                                            ButtonVariant::Secondary,
                                            ControlSize::Regular,
                                            self.vt("testButton"),
                                        )
                                        .h(px(36.))
                                        .tooltip(tip(self.vt("polishingModelDesc"), t))
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.voice_action(Mode::Polish, None, cx)
                                            }),
                                        ),
                                    ),
                            ),
                        ),
                )
                .child(
                    row()
                        .items_start()
                        .gap(px(20.))
                        .child(self.voice_field(
                            self.vt("polishingStyleLabel"),
                            None,
                            self.voice_select("voice-style", c.style, style_opts, cx),
                        ))
                        .child(div().flex_1()),
                )
                .child(
                    column()
                        .gap_2()
                        .child(
                            row()
                                .id("voice-instructions-toggle")
                                .gap(px(6.))
                                .cursor_pointer()
                                .text_size(px(tokens::TEXT_LABEL))
                                .text_color(t.muted)
                                .hover(move |s| s.text_color(t.text))
                                .child(symbol(if show_inst { "down" } else { "right" }, 11.))
                                .child(self.vt("polishingInstructionsLabel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.voice.show_instructions = !this.voice.show_instructions;
                                    cx.notify();
                                })),
                        )
                        .when(show_inst, |d| {
                            d.child(self.voice.fields[3].clone()).child(
                                row()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(tokens::TEXT_LABEL))
                                            .text_color(t.muted)
                                            .child(label(&layout["instructionsHint"])),
                                    )
                                    .child(
                                        ui_button(
                                            t,
                                            "save-instructions",
                                            ButtonVariant::Secondary,
                                            ControlSize::Compact,
                                            self.vt("apply"),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.apply_voice(Mode::Polish, cx);
                                            }),
                                        ),
                                    ),
                            )
                        }),
                );
        } else {
            polish_section = polish_section.child(
                div()
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(label(&layout["polishOff"])),
            );
        }

        let target_opts = ["inputTargetSystem", "inputTargetTerminal"]
            .into_iter()
            .map(|k| (self.vt(k), None))
            .collect();
        let input_section = block(t, label(&layout["input"]))
            .child(self.shortcut_page(true, cx))
            .child(item(
                t,
                self.vt("triggerButton"),
                String::new(),
                toggle(t, "voice-visible", c.visible).on_click(cx.listener(|this, _, _, cx| {
                    this.voice.config.visible = !this.voice.config.visible;
                    this.save_voice(None, cx);
                })),
            ))
            .child(item(
                t,
                self.vt("inputTargetLabel"),
                String::new(),
                div().w(px(220.)).child(self.voice_select(
                    "voice-target",
                    c.terminal as usize,
                    target_opts,
                    cx,
                )),
            ))
            .child(item(
                t,
                self.vt("global"),
                self.vt(if self.voice.failed_global {
                    "conflict"
                } else {
                    "globalHint"
                }),
                toggle(t, "voice-global", c.global).on_click(cx.listener(|this, _, _, cx| {
                    this.voice.config.global = !this.voice.config.global;
                    this.save_voice(None, cx);
                })),
            ));

        column()
            .flex_none()
            .gap_5()
            .child(
                div()
                    .mt(px(-14.))
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(label(&layout["description"])),
            )
            .child(asr_section)
            .child(polish_section)
            .child(input_section)
    }
}
