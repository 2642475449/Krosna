//! 列表只接收当前可见的语义行，缩进、图标、文字截断和选中态由 GPUI 布局。
pub(crate) mod git;
use crate::scene::{bounds, control_icon};
use gpui::{
    fill, point, px, rgba, size, App, Bounds, ContentMask, Corners, FontStyle, FontWeight,
    PathBuilder, Pixels, TextAlign, TruncateFrom, Window,
};
use krosna_lib::workspace_surface::{
    Feedback, GitTone, SidebarList, SidebarRow, SidebarTheme, TabTool,
};
use std::time::Instant;

fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        ((((a >> shift) & 255) * percent + ((b >> shift) & 255) * (100 - percent) + 50) / 100)
            << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn agent_icon(id: &str) -> &'static str {
    macro_rules! logo {
        ($name:literal) => {
            include_str!(concat!("../../../public/agents/", $name, ".svg"))
        };
    }
    // 只使用打包资源，不允许以会话数据拼接文件路径。
    let data = match id {
        "claude" => logo!("claude"),
        "codex" => logo!("codex"),
        "antigravity" => logo!("antigravity"),
        "opencode" => logo!("opencode"),
        "qoder" => logo!("qoder"),
        "pi" => logo!("pi"),
        "grok" => {
            static ICON: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            return ICON.get_or_init(|| {
                let src = logo!("grok");
                let path = src.find("<path").map_or("", |start| &src[start..]);
                format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">{}"#, path)
            });
        }
        "powershell" => logo!("powershell"),
        "cmd" => logo!("cmd"),
        _ => return "",
    };
    data.find("<svg").map_or("", |start| &data[start..])
}

fn chevron(open: bool) -> &'static str {
    if open {
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" d="M2 4l4 4 4-4"/></svg>"#
    } else {
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12"><path fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round" d="M4 2l4 4-4 4"/></svg>"#
    }
}

fn tool_icon(tool: TabTool) -> &'static str {
    match tool {
        TabTool::Settings => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" fill="none" stroke-linejoin="round"><path d="M10 2h4l1 3 2 1 3-.5 2 4-2 2v2l2 2-2 3-3-.5-2 1-1 3h-4l-1-3-2-1-3 .5-2-3 2-2v-2l-2-2 2-4L7 6l2-1z"/><circle cx="12" cy="12" r="3.5"/></svg>"#
        }
        TabTool::Tasks => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" fill="none"><circle cx="12" cy="12" r="10"/><path d="M12 5v7l5 3"/></svg>"#
        }
        TabTool::Market => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" fill="none"><path d="M3 10v11h18V10M2 9l2-6h16l2 6Q20 13 17 10Q14 13 12 10Q9 13 7 10Q4 13 2 9ZM9 21v-6h6v6"/></svg>"#
        }
        TabTool::History => {
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" fill="none"><path d="M2 4v6h6M2 10a10 10 0 1 1 1 7M12 6v6l5 3"/></svg>"#
        }
    }
}

const CLOSE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" stroke="currentColor" stroke-width="1.2"><path d="M1 1l8 8M9 1L1 9"/></svg>"#;
const STAGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="currentColor" stroke-width="1.5" fill="none"><path d="M1 8l5 5L15 3"/></svg>"#;
const UNSTAGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="currentColor" stroke-width="1.5"><path d="M1 8h14"/></svg>"#;

fn feedback_color(status: Feedback, theme: SidebarTheme) -> u32 {
    match status {
        Feedback::Completed => theme.green,
        Feedback::Error => theme.danger,
        Feedback::Waiting | Feedback::Permission => theme.yellow,
        _ => theme.accent,
    }
}

struct Row<'a> {
    rect: Bounds<Pixels>,
    zoom: f32,
    scale: f32,
    alpha: u8,
    italic: bool,
    mono: bool,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Row<'_> {
    fn tint(&self, color: u32, opacity: f32) -> u32 {
        (color << 8) | (opacity * self.alpha as f32).round() as u32
    }
    fn area(&self, x: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(
            point(
                self.rect.origin.x + px(x * self.zoom),
                self.rect.center().y - px(height * self.zoom / 2.),
            ),
            size(px(width * self.zoom), px(height * self.zoom)),
        )
    }
    fn icon(&mut self, source: &str, left: f32, side: f32, color: u32, opacity: f32) {
        if source.is_empty() {
            return;
        }
        let rect = self.area(left, side, side);
        let pixels = (side * self.zoom * self.scale).round() as u32;
        if let Some(image) = control_icon(source, pixels, self.tint(color, opacity)) {
            let _ = self
                .window
                .paint_image(rect, rect, px(0.).into(), image, 0, false);
        }
    }
    fn font(&self, weight: FontWeight) -> gpui::Font {
        let mut font = gpui::font(if self.mono { "Consolas" } else { "Segoe UI" });
        font.weight = weight;
        if self.italic {
            font.style = FontStyle::Italic;
        }
        font
    }

    fn measure(&self, value: &str, size: f32, weight: FontWeight) -> f32 {
        let value = value.replace(['\r', '\n', '\t'], " ");
        let mut run = self.window.text_style().to_run(value.len());
        run.font = self.font(weight);
        let line =
            self.window
                .text_system()
                .shape_line(value.into(), px(size * self.zoom), &[run], None);
        f32::from(line.width) / self.zoom
    }

    fn label(
        &mut self,
        text: &str,
        left: f32,
        right: f32,
        font: f32,
        weight: FontWeight,
        color: u32,
        align_end: bool,
    ) -> f32 {
        let available = px((right - left) * self.zoom);
        if text.is_empty() || available < px(1.) {
            return 0.;
        }
        let value = text.replace(['\r', '\n', '\t'], " ");
        let mut run = self.window.text_style().to_run(value.len());
        run.font = self.font(weight);
        run.color = rgba(self.tint(color, 1.)).into();
        let font_size = px(font * self.zoom);
        let runs = [run];
        let value = gpui::SharedString::from(value);
        // 回退字体的单字宽度是估算值。短标题优先使用实际排版结果，避免中文名误截断。
        let line = (value.len() <= 256)
            .then(|| {
                self.window
                    .text_system()
                    .shape_line(value.clone(), font_size, &runs, None)
            })
            .filter(|line| line.width <= available)
            .unwrap_or_else(|| {
                let mut wrapper = self
                    .cx
                    .text_system()
                    .line_wrapper(runs[0].font.clone(), font_size);
                let (text, runs) =
                    wrapper.truncate_line(value, available, "…", &runs, TruncateFrom::End);
                self.window
                    .text_system()
                    .shape_line(text, font_size, &runs, None)
            });
        let mut origin = self.rect.origin;
        origin.x += if align_end {
            px(right * self.zoom) - line.width
        } else {
            px(left * self.zoom)
        };
        let _ = line.paint(
            origin,
            self.rect.size.height,
            TextAlign::Left,
            None,
            self.window,
            self.cx,
        );
        f32::from(line.width) / self.zoom
    }
    fn feedback(&mut self, left: f32, status: Feedback, color: u32) {
        let tint = rgba(self.tint(color, 1.));
        if matches!(status, Feedback::Running | Feedback::Starting) {
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let angle =
                START.get_or_init(Instant::now).elapsed().as_secs_f32() * std::f32::consts::TAU;
            let mut path = PathBuilder::stroke(px(1.4 * self.zoom));
            let center = self.area(left, 16., 16.).center();
            for i in 0..=24 {
                let a = angle + i as f32 * 0.19;
                let p = center + point(px(a.cos() * 5. * self.zoom), px(a.sin() * 5. * self.zoom));
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
            if let Ok(path) = path.build() {
                self.window.paint_path(path, tint);
            }
            self.window.request_animation_frame();
        } else {
            self.window.paint_quad(
                fill(self.area(left + 5., 6., 6.), tint).corner_radii(px(3. * self.zoom)),
            );
        }
    }

    fn paint(&mut self, list: &SidebarList, index: usize, item: &SidebarRow) {
        let theme = list.theme;
        let width = f32::from(self.rect.size.width) / self.zoom;
        let hovered = list.hovered == Some(index as u16);
        match item {
            SidebarRow::Graph(graph) => self.graph(graph, theme, hovered, width),
            SidebarRow::Git {
                name,
                parent,
                old,
                change,
                added,
                removed,
                disabled,
                selected,
                staged,
                icon,
                tint,
            } => {
                if *selected || hovered {
                    let bg = if *selected { theme.active } else { theme.hover };
                    self.window.paint_quad(
                        fill(self.rect, rgba(self.tint(bg, 1.))).corner_radii(px(6. * self.zoom)),
                    );
                }
                self.icon(icon, 6., 16., *tint, 1.);
                self.mono = true;
                if hovered {
                    self.icon(
                        if *staged { UNSTAGE } else { STAGE },
                        width - 23.,
                        14.,
                        theme.muted,
                        if *disabled { 0.4 } else { 1. },
                    );
                } else {
                    let color = match change {
                        'M' => theme.yellow,
                        'A' => theme.green,
                        'D' | 'C' => theme.danger,
                        'U' => theme.subtle,
                        _ => theme.accent,
                    };
                    self.label(
                        &change.to_string(),
                        width - 21.,
                        width - 12.5,
                        11.,
                        FontWeight::SEMIBOLD,
                        color,
                        true,
                    );
                }
                let wide = width >= 400.;
                let mut end = width - 32.;
                for (value, color) in [(removed, theme.danger), (added, theme.green)] {
                    if let Some(text) = value {
                        end -= self.label(text, 34., end, 11., FontWeight::NORMAL, color, true)
                            + if wide { 6. } else { 4. };
                    }
                }
                end = if wide {
                    end.min(width - 112.)
                } else {
                    end - 2.
                };
                self.mono = false;
                let deleted = !staged && *change == 'D';
                if deleted {
                    self.alpha /= 2;
                }
                let mut x = 28.;
                if let Some(previous) = old {
                    let limit = x + (end - x) * 0.55;
                    x += self.label(
                        &format!("{previous} →"),
                        x,
                        limit,
                        11.,
                        FontWeight::NORMAL,
                        theme.subtle,
                        false,
                    ) + 4.;
                }
                x += self.label(name, x, end, 13., FontWeight::NORMAL, theme.text, false);
                if !parent.is_empty() && end > x + 12. {
                    x += 6.;
                    x += self.label(parent, x, end, 11., FontWeight::NORMAL, theme.subtle, false);
                }
                if deleted && x > 28. {
                    self.window.paint_quad(fill(
                        self.area(28., x - 28., 1.),
                        rgba(self.tint(theme.text, 1.)),
                    ));
                }
            }
            SidebarRow::Tab {
                name,
                extension,
                agent,
                tool,
                icon,
                tint,
                active,
                preview,
                file,
                dirty,
                close,
                hot,
                status,
            } => {
                if *active || hovered {
                    let bg = if *active { theme.card } else { theme.hover };
                    self.window
                        .paint_quad(fill(self.rect, rgba(self.tint(bg, 1.))));
                }
                self.window.paint_quad(fill(
                    self.area(width - 1., 1., 36.),
                    rgba(self.tint(theme.border, 0.65)),
                ));
                if *active {
                    let mut marker = self.area(0., width - 1., 2.);
                    marker.origin.y = self.rect.bottom() - marker.size.height;
                    self.window
                        .paint_quad(fill(marker, rgba(self.tint(theme.accent, 1.))));
                }
                let text = if *active || hovered {
                    theme.text
                } else {
                    theme.muted
                };
                let mut left = if *file { 10. } else { 8. };
                if let Some(id) = agent {
                    self.icon(agent_icon(id), left, 15., text, 1.);
                    left += 21.;
                } else if let Some(tool) = tool {
                    let color = if *tool == TabTool::History {
                        theme.accent
                    } else {
                        text
                    };
                    self.icon(tool_icon(*tool), left, 12., color, 1.);
                    left += 18.;
                } else if let Some(icon) = icon {
                    self.icon(icon, left, 16., tint.unwrap_or(text), 1.);
                    left += 22.;
                }
                let center = width - if *file { 17. } else { 19. };
                if *close {
                    if *hot {
                        self.window.paint_quad(
                            fill(
                                self.area(center - 10., 20., 20.),
                                rgba(self.tint(theme.muted, 0.1)),
                            )
                            .corner_radii(px(4. * self.zoom)),
                        );
                    }
                    self.icon(CLOSE, center - 5., 10., theme.subtle, 1.);
                } else if *dirty && *file {
                    self.window.paint_quad(
                        fill(
                            self.area(center - 3.5, 7., 7.),
                            rgba(self.tint(theme.accent, 1.)),
                        )
                        .corner_radii(px(3.5 * self.zoom)),
                    );
                } else if let Some(status) = status {
                    self.feedback(center - 8., *status, feedback_color(*status, theme));
                }
                self.italic = *preview;
                if *preview && agent.is_some() {
                    self.alpha = (self.alpha as f32 * 0.7) as u8;
                }
                let weight = if *active || *file {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                };
                // 文件按网页字体的固有宽度定宽，允许借用操作区前的 4px 间距补偿字体差异。
                let end = center - if *file { 12. } else { 16. };
                let suffix = extension.as_deref().unwrap_or_default();
                let reserved = if suffix.is_empty() {
                    0.
                } else {
                    self.measure(suffix, 13., weight)
                        .min((end - left).max(0.) * 0.55)
                };
                let used = self.label(name, left, end - reserved, 13., weight, text, false);
                if reserved > 0. {
                    self.label(suffix, left + used, end, 13., weight, theme.muted, false);
                }
            }
            SidebarRow::Session {
                name,
                time,
                active,
                agent,
                status,
            } => {
                if *active {
                    self.window.paint_quad(
                        fill(self.rect, rgba(self.tint(theme.active, 1.)))
                            .corner_radii(px(theme.radius as f32 * self.zoom))
                            .border_widths(px(self.zoom))
                            .border_color(rgba(self.tint(theme.accent, 0.16))),
                    );
                }
                self.icon(agent_icon(agent), 11.5, 17., theme.text, 1.);
                let end = width - 11.;
                if let Some(status) = status {
                    let color = feedback_color(*status, theme);
                    self.feedback(end - 16., *status, color);
                }
                let time_color = if *active {
                    mix(theme.accent, theme.muted, 58)
                } else {
                    theme.subtle
                };
                let time_width = self.label(
                    time,
                    37.,
                    end - 24.,
                    12.,
                    FontWeight::NORMAL,
                    time_color,
                    true,
                );
                let right = end - (time_width + 24.).max(48.) - 8.;
                self.label(
                    name,
                    37.,
                    right,
                    13.,
                    FontWeight::MEDIUM,
                    if *active { theme.text } else { theme.muted },
                    false,
                );
            }
            SidebarRow::File {
                name,
                depth,
                directory,
                expanded,
                selected,
                active,
                excluded,
                ignored,
                cut,
                before,
                after,
                icon,
                tint,
                tone,
                badge,
            } => {
                if *cut {
                    self.alpha = (self.alpha as f32 * 0.52).round() as u8;
                }
                let selected = *selected || *active;
                let base = if selected {
                    let opacity = match (list.focused, *active) {
                        (true, true) => 0.20,
                        (true, false) | (false, true) => 0.14,
                        _ => 0.10,
                    };
                    Some(self.tint(
                        if list.focused {
                            theme.accent
                        } else {
                            theme.muted
                        },
                        opacity,
                    ))
                } else if *excluded {
                    Some(self.tint(theme.yellow, if hovered { 0.15 } else { 0.09 }))
                } else if hovered {
                    Some(self.tint(theme.hover, 0.58))
                } else {
                    None
                };
                if let Some(color) = base {
                    let top = px(if *before { 0. } else { 6. * self.zoom });
                    let bottom = px(if *after { 0. } else { 6. * self.zoom });
                    let bg = self.area(4., (width - 8.).max(0.), 24.);
                    let mut quad = fill(bg, rgba(color)).corner_radii(Corners {
                        top_left: top,
                        top_right: top,
                        bottom_left: bottom,
                        bottom_right: bottom,
                    });
                    if *active && list.focused {
                        quad = quad
                            .border_widths(px(self.zoom))
                            .border_color(rgba(self.tint(theme.accent, 0.45)));
                    }
                    self.window.paint_quad(quad);
                }
                let left = 8. + *depth as f32 * 16.;
                if left >= width {
                    return;
                }
                let base = if *ignored {
                    mix(theme.yellow, theme.muted, 56)
                } else if *excluded && !selected {
                    mix(theme.yellow, theme.muted, 42)
                } else {
                    theme.text
                };
                let text = match tone {
                    Some(GitTone::Modified) => mix(theme.yellow, theme.text, 86),
                    Some(GitTone::Added) => mix(theme.green, theme.text, 84),
                    Some(GitTone::Deleted | GitTone::Conflicted) => {
                        mix(theme.danger, theme.text, 88)
                    }
                    None => base,
                };
                if *directory {
                    self.icon(
                        chevron(*expanded),
                        left + 1.,
                        10.,
                        if *excluded { base } else { theme.subtle },
                        if *excluded { 0.78 } else { 1. },
                    );
                }
                self.icon(
                    icon,
                    left + 18.,
                    16.,
                    *tint,
                    if *ignored { 0.82 } else { 1. },
                );
                let mut end = width - 10.;
                if let Some(badge) = badge {
                    end -= self.label(
                        badge,
                        left + 40.,
                        end,
                        11.,
                        FontWeight::SEMIBOLD,
                        text,
                        true,
                    ) + 5.;
                }
                self.label(name, left + 40., end, 13., FontWeight::NORMAL, text, false);
            }
        }
    }
}

pub(crate) fn row_bounds(list: &SidebarList, index: usize) -> [i32; 4] {
    if let Some(edges) = list.columns.get(index..index + 2) {
        return [
            edges[0],
            list.origin[1],
            edges[1] - edges[0],
            (list.row_height as i32 * list.scale_milli as i32 + 500) / 1000,
        ];
    }
    let edge =
        |n: usize| (n as i32 * list.row_height as i32 * list.scale_milli as i32 + 500) / 1000;
    [
        list.origin[0],
        list.origin[1] + edge(index),
        list.width,
        edge(index + 1) - edge(index),
    ]
}

pub fn paint(
    list: &SidebarList,
    scale: f32,
    viewport: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let clip = bounds(list.clip, scale).intersect(&viewport);
    let zoom = list.scale_milli as f32 / (1000. * scale);
    for (index, item) in list.rows.iter().enumerate() {
        let Some(item) = item else { continue };
        let rect = bounds(row_bounds(list, index), scale);
        let visible = rect.intersect(&clip);
        if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
            continue;
        }
        window.with_content_mask(Some(ContentMask { bounds: visible }), |window| {
            Row {
                rect,
                zoom,
                scale,
                alpha: list.alpha,
                italic: false,
                mono: false,
                window,
                cx,
            }
            .paint(list, index, item);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_icons_use_the_same_restricted_decoder_as_the_chrome() {
        for id in [
            "claude",
            "codex",
            "antigravity",
            "opencode",
            "qoder",
            "pi",
            "grok",
            "cmd",
            "powershell",
        ] {
            assert!(
                control_icon(agent_icon(id), 26, 0x123456ff).is_some(),
                "{id}"
            );
        }
        assert!(agent_icon("../unknown").is_empty());
        for icon in [
            CLOSE,
            STAGE,
            UNSTAGE,
            tool_icon(TabTool::Settings),
            tool_icon(TabTool::Tasks),
            tool_icon(TabTool::Market),
            tool_icon(TabTool::History),
        ] {
            assert!(control_icon(icon, 16, 0x123456ff).is_some());
        }
        for open in [true, false] {
            assert!(control_icon(chevron(open), 15, 0x123456ff).is_some());
        }
        let file = r#"<svg viewBox="0 0 16 16" fill="none" focusable="false"><path stroke="currentColor" d="M1 1l5 5"/></svg>"#;
        assert!(control_icon(file, 24, 0x123456ff).is_some());
    }

    #[test]
    fn fractional_dpi_keeps_row_edges_shared_across_a_live_slot() {
        let list = SidebarList {
            input: None,
            clip: [12, 30, 200, 400],
            origin: [12, -4],
            width: 200,
            scale_milli: 1333,
            row_height: 48,
            columns: vec![],
            alpha: 255,
            focused: false,
            hovered: None,
            theme: Default::default(),
            rows: vec![None; 7],
        };
        let tabs = SidebarList {
            row_height: 36,
            columns: vec![-12, 129, 258],
            origin: [12, 40],
            rows: vec![None; 2],
            ..list.clone()
        };
        assert_eq!(row_bounds(&tabs, 0), [-12, 40, 141, 48]);
        assert_eq!(row_bounds(&tabs, 1), [129, 40, 129, 48]);
        for i in 0..6 {
            let [x, y, w, h] = row_bounds(&list, i);
            assert_eq!((x, w), (12, 200));
            assert_eq!(y + h, row_bounds(&list, i + 1)[1]);
        }
    }
}
