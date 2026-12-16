//! Git 区域复用侧栏的文字、图标和裁剪。图形只根据可见行的轨道编号绘制。
use super::{bounds, chevron, mix, tool_icon, Row, STAGE};
use gpui::{
    fill, point, px, rgba, size, App, Bounds, ContentMask, Corners, FontWeight, PathBuilder,
    Pixels, TextAlign, Window,
};
use krosna_lib::workspace_surface::{
    git::{
        GitAction, GitHot, GitWidget, GitWidgetFrame, GraphLink, GraphNote, GraphRow, GraphStroke,
    },
    Feedback, SidebarTheme, TabTool,
};

const BRANCH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="currentColor" stroke-width="1.45" fill="none"><circle cx="4" cy="3" r="2"/><circle cx="4" cy="13" r="2"/><circle cx="12" cy="3" r="2"/><path d="M4 5v6m8-6c0 6-8 1-8 6"/></svg>"#;
const UP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" stroke="currentColor" stroke-width="1.25" fill="none"><path d="M2 8l4-4 4 4"/></svg>"#;
const SYNC: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" stroke="currentColor" stroke-width="1.4" fill="none"><path d="M2 6a6 6 0 0 1 11-1l1 1m0-4v4h-4M14 10a6 6 0 0 1-11 1l-1-1m0 4v-4h4"/></svg>"#;

#[test]
fn git_toolbar_icons_render_at_sidebar_scale() {
    for icon in [BRANCH, UP, SYNC] {
        assert!(super::control_icon(icon, 20, 0x123456ff).is_some());
    }
}

pub(crate) fn paint_widget(
    frame: &GitWidgetFrame,
    scale: f32,
    viewport: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let rect = bounds(frame.rect, scale);
    let visible = bounds(frame.clip, scale).intersect(&viewport);
    if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
        return;
    }
    window.with_content_mask(Some(ContentMask { bounds: visible }), |window| {
        let mut row = Row {
            rect,
            scale,
            zoom: frame.scale_milli as f32 / (1000. * scale),
            alpha: frame.alpha,
            italic: false,
            mono: false,
            window,
            cx,
        };
        row.widget(frame);
    });
}

impl Row<'_> {
    fn section(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(
            self.rect.origin + point(px(x * self.zoom), px(y * self.zoom)),
            size(
                px(width.max(0.) * self.zoom),
                px(height.max(0.) * self.zoom),
            ),
        )
    }

    fn chip(&mut self, x: f32, w: f32, h: f32, radius: f32, color: u32, opacity: f32) {
        if w <= 0. || h <= 0. {
            return;
        }
        self.window.paint_quad(
            fill(self.area(x, w, h), rgba(self.tint(color, opacity)))
                .corner_radii(px(radius.min(w / 2.).min(h / 2.) * self.zoom)),
        );
    }

    fn widget(&mut self, frame: &GitWidgetFrame) {
        let theme = frame.theme;
        let w = f32::from(self.rect.size.width) / self.zoom;
        let h = f32::from(self.rect.size.height) / self.zoom;
        match &frame.widget {
            GitWidget::Branch {
                name,
                ahead,
                behind,
                open,
            } => {
                self.icon(BRANCH, 9., 13., theme.accent, 1.);
                self.icon(
                    if *open { UP } else { chevron(true) },
                    w - 18.,
                    9.,
                    theme.subtle,
                    1.,
                );
                self.mono = true;
                let mut end = w - 24.;
                for (value, arrow, color) in
                    [(*behind, "↓", theme.danger), (*ahead, "↑", theme.green)]
                {
                    if value > 0 {
                        end -= self.label(
                            &format!("{arrow}{value}"),
                            28.,
                            end,
                            11.,
                            FontWeight::NORMAL,
                            color,
                            true,
                        ) + 3.;
                    }
                }
                self.label(name, 28., end, 12., FontWeight::SEMIBOLD, theme.text, false);
            }
            GitWidget::Views {
                changes,
                graph,
                count,
                history,
                graph_active,
                hot,
            } => {
                let width = ((w - 12.) * 0.5).max(1.);
                let count_text = count.to_string();
                self.mono = true;
                let badge_width =
                    (self.measure(&count_text, 10., FontWeight::SEMIBOLD) + 10.).max(18.);
                self.mono = false;
                for (label, is_graph) in [(changes, false), (graph, true)] {
                    let active = is_graph == *graph_active;
                    let over = *hot
                        == Some(if is_graph {
                            GitHot::Graph
                        } else {
                            GitHot::Changes
                        });
                    let start = if is_graph { 6. + width } else { 6. };
                    let weight = if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    };
                    let extra = if !is_graph {
                        badge_width + 6.
                    } else if *history {
                        17.
                    } else {
                        0.
                    };
                    let label_width = self
                        .measure(label, 12., weight)
                        .min((width - extra).max(0.));
                    let left = start + (width - label_width - extra) * 0.5;
                    self.label(
                        label,
                        left,
                        left + label_width + 0.5,
                        12.,
                        weight,
                        if active || over {
                            theme.text
                        } else {
                            theme.muted
                        },
                        false,
                    );
                    let badge = left + label_width + 6.;
                    if !is_graph {
                        let color = if active && *count > 0 {
                            theme.accent
                        } else {
                            theme.muted
                        };
                        self.chip(badge, badge_width, 16., 8., color, 0.13);
                        self.mono = true;
                        let n = self.measure(&count_text, 10., FontWeight::SEMIBOLD);
                        self.label(
                            &count_text,
                            badge + (badge_width - n) * 0.5,
                            badge + badge_width,
                            10.,
                            FontWeight::SEMIBOLD,
                            color,
                            false,
                        );
                        self.mono = false;
                    } else if *history {
                        self.icon(tool_icon(TabTool::History), badge, 11., theme.accent, 1.);
                    }
                    if active {
                        self.window.paint_quad(fill(
                            self.section(start + 10., h - 3., width - 20., 2.),
                            rgba(self.tint(theme.accent, 1.)),
                        ));
                    }
                }
            }
            GitWidget::Composer {
                text,
                placeholder,
                scroll,
                scope,
                mixed,
                ai,
                enabled,
                loading,
                hot,
            } => {
                let field = self.section(11., 9., w - 22., h - 47.);
                self.message(
                    text,
                    *scroll,
                    field,
                    if *placeholder {
                        theme.subtle
                    } else {
                        theme.text
                    },
                );
                self.window.paint_quad(fill(
                    self.section(1., h - 33., w - 2., 1.),
                    rgba(self.tint(theme.divider, 0.55)),
                ));
                self.rect = self.section(0., h - 28., w, 22.);
                let ai_left = w - 55.;
                self.mono = true;
                self.label(
                    scope,
                    11.,
                    ai_left - 8.,
                    11.,
                    if *mixed {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    },
                    if *mixed { theme.accent } else { theme.subtle },
                    false,
                );
                self.mono = false;
                self.chip(ai_left, 48., 22., 6., theme.hover, 0.55);
                if *enabled && hot.is_some() {
                    let menu = *hot == Some(GitHot::Profiles);
                    self.chip(
                        if menu { w - 29. } else { ai_left },
                        if menu { 22. } else { 26. },
                        22.,
                        5.,
                        theme.hover,
                        1.,
                    );
                }
                if !enabled {
                    self.alpha = (self.alpha as f32 * 0.6) as u8;
                }
                if *loading {
                    self.feedback(ai_left + 5., Feedback::Running, theme.accent);
                } else {
                    let width = self.measure(ai, 11., FontWeight::SEMIBOLD);
                    self.label(
                        ai,
                        ai_left + ((26. - width) / 2.).max(0.),
                        ai_left + 26.,
                        11.,
                        FontWeight::SEMIBOLD,
                        if *enabled { theme.accent } else { theme.subtle },
                        false,
                    );
                }
                self.icon(
                    chevron(true),
                    w - 23.,
                    10.,
                    if *enabled { theme.muted } else { theme.subtle },
                    1.,
                );
            }
            GitWidget::Actions {
                name,
                action,
                ready,
                menu,
                loading,
                hot,
            } => {
                let split = (w - 32.).max(0.);
                let radius = px(6. * self.zoom);
                for tail in [false, true] {
                    let over = if tail {
                        *menu && *hot == Some(GitHot::Menu)
                    } else {
                        *ready && *hot == Some(GitHot::Primary)
                    };
                    let bg = match (ready, over) {
                        (true, true) => mix(theme.accent, theme.text, 88),
                        (true, false) => theme.accent,
                        (false, true) => theme.hover,
                        (false, false) => mix(theme.hover, theme.card, 68),
                    };
                    let r = if tail { px(0.) } else { radius };
                    let s = if tail { radius } else { px(0.) };
                    let rect = if tail {
                        self.section(split, 0., w - split, h)
                    } else {
                        self.section(0., 0., split, h)
                    };
                    self.window.paint_quad(
                        fill(rect, rgba(self.tint(bg, 1.)))
                            .corner_radii(Corners {
                                top_left: r,
                                bottom_left: r,
                                top_right: s,
                                bottom_right: s,
                            })
                            .border_widths(px(self.zoom))
                            .border_color(rgba(
                                self.tint(if *ready { bg } else { theme.divider }, 1.),
                            )),
                    );
                }
                let color = if *ready {
                    theme.on_primary
                } else {
                    theme.muted
                };
                self.window.paint_quad(fill(
                    self.section(split, 0., 1., h),
                    rgba(self.tint(
                        if *ready { color } else { theme.divider },
                        if *ready { 0.24 } else { 1. },
                    )),
                ));
                self.icon(chevron(true), w - 21., 10., color, 1.);
                let side = !matches!(action, GitAction::Pull | GitAction::Push) || *loading;
                let extra = if side { 21. } else { 0. };
                let mut x =
                    ((split - self.measure(name, 13., FontWeight::SEMIBOLD) - extra) * 0.5).max(4.);
                if *loading {
                    self.feedback(x, Feedback::Running, color);
                } else if side {
                    self.icon(
                        if *action == GitAction::Sync {
                            SYNC
                        } else {
                            STAGE
                        },
                        x,
                        13.,
                        color,
                        1.,
                    );
                }
                x += extra;
                self.label(name, x, split - 4., 13., FontWeight::SEMIBOLD, color, false);
            }
        }
    }

    fn message(&mut self, text: &str, scroll: i32, field: Bounds<Pixels>, color: u32) {
        if field.size.width <= px(0.) || field.size.height <= px(0.) || text.is_empty() {
            return;
        }
        let value = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut run = self.window.text_style().to_run(value.len());
        run.font = self.font(FontWeight::NORMAL);
        run.color = rgba(self.tint(color, 1.)).into();
        let Ok(lines) = self.window.text_system().shape_text(
            value.into(),
            px(13. * self.zoom),
            &[run],
            Some(field.size.width),
            None,
        ) else {
            return;
        };
        let line_height = px(19.5 * self.zoom);
        let mut origin = field.origin - point(px(0.), px(scroll as f32 * self.zoom));
        self.window
            .with_content_mask(Some(ContentMask { bounds: field }), |window| {
                for line in lines {
                    let height = line.size(line_height).height;
                    if origin.y >= field.bottom() {
                        break;
                    }
                    if origin.y + height > field.top() {
                        let _ = line.paint(
                            origin,
                            line_height,
                            TextAlign::Left,
                            Some(field),
                            window,
                            self.cx,
                        );
                    }
                    origin.y += height;
                }
            });
    }
}

impl Row<'_> {
    fn graph_link(&mut self, link: &GraphLink) {
        let h = f32::from(self.rect.size.height) / self.zoom;
        let mid = h * 0.5;
        let from = 4. + 11. * (link.from as f32 + 1.);
        let to = 4. + 11. * (link.to as f32 + 1.);
        let p = |x: f32, y: f32| self.rect.origin + point(px(x * self.zoom), px(y * self.zoom));
        let mut path = PathBuilder::stroke(px(self.zoom));
        match link.kind {
            GraphStroke::Up => {
                path.move_to(p(from, 0.));
                path.line_to(p(from, mid));
            }
            GraphStroke::Down => {
                path.move_to(p(from, mid));
                path.line_to(p(from, h));
            }
            GraphStroke::Join => {
                path.move_to(p(from, 0.));
                path.cubic_bezier_to(
                    p(from - 11., mid),
                    p(from, mid * 0.5523),
                    p(from - 4.925, mid),
                );
                path.line_to(p(to, mid));
            }
            GraphStroke::Fork => {
                path.move_to(p(from, mid));
                path.line_to(p(to - 11., mid));
                path.cubic_bezier_to(p(to, h), p(to - 4.925, mid), p(to, h - mid * 0.5523));
            }
            GraphStroke::Line => {
                path.move_to(p(from, 0.));
                if from != to {
                    path.line_to(p(from, mid - 5.));
                    path.curve_to(p(from - 5., mid), p(from, mid));
                    path.line_to(p(to + 5., mid));
                    path.curve_to(p(to, mid + 5.), p(to, mid));
                }
                path.line_to(p(to, h));
            }
        }
        if let Ok(path) = path.build() {
            self.window
                .paint_path(path, rgba(self.tint(link.color, 1.)));
        }
    }

    pub(super) fn graph(&mut self, row: &GraphRow, theme: SidebarTheme, hovered: bool, w: f32) {
        let mut left = 12. + 11. * (row.columns as f32 + 1.);
        let background = if row.selected {
            mix(theme.accent, theme.card, 12)
        } else if hovered {
            theme.hover
        } else {
            theme.card
        };
        if row.node.is_some() && (row.selected || hovered) {
            self.window
                .paint_quad(fill(self.rect, rgba(self.tint(background, 1.))));
        }
        for edge in &row.links {
            self.graph_link(edge);
        }
        if let Some(node) = &row.node {
            let x = 4. + (node.lane as f32 + 1.) * 11.;
            let outer = if node.head {
                7.
            } else if node.merge {
                6.
            } else {
                5.
            };
            let radius = if (node.head || node.merge) && (row.selected || hovered) {
                outer
            } else {
                outer - 1.
            };
            self.chip(
                x - outer - 1.,
                2. * (outer + 1.),
                2. * (outer + 1.),
                outer + 1.,
                background,
                1.,
            );
            self.chip(x - radius, 2. * radius, 2. * radius, radius, node.color, 1.);
            if node.head || node.merge {
                self.chip(x - 4., 8., 8., 4., background, 1.);
                if node.merge && !node.head {
                    self.chip(x - 2., 4., 4., 2., node.color, 1.);
                }
            }
            if left >= w {
                return;
            }
            self.mono = true;
            let oid_width = self.label(
                &node.oid,
                left,
                w - 4.,
                11.,
                FontWeight::NORMAL,
                theme.subtle,
                true,
            );
            self.mono = false;
            let end = w - 10. - oid_width;
            let mut remaining = (end - left - 22.).clamp(0., 140.);
            for (index, badge) in node.badges.iter().enumerate() {
                if remaining < 16. {
                    break;
                }
                let size = if badge.color.is_some() { 11. } else { 10. };
                let total = (self.measure(&badge.name, size, FontWeight::MEDIUM) + 12.)
                    .min(100.)
                    .min((remaining / (node.badges.len() - index) as f32).max(30.))
                    .min(remaining);
                if let Some(color) = badge.color {
                    self.chip(left, total, 18., 9., color, 1.);
                } else {
                    self.window.paint_quad(
                        fill(
                            self.area(left, total, 18.),
                            rgba(self.tint(theme.muted, 0.)),
                        )
                        .corner_radii(px(9. * self.zoom))
                        .border_widths(px(self.zoom))
                        .border_color(rgba(self.tint(theme.muted, 0.28))),
                    );
                }
                self.label(
                    &badge.name,
                    left + 6.,
                    left + total - 5.,
                    size,
                    FontWeight::MEDIUM,
                    badge.ink.unwrap_or(theme.muted),
                    false,
                );
                remaining -= total + 4.;
                left += total + 4.;
            }
            if !node.badges.is_empty() {
                left += 2.;
            }
            self.label(
                &row.name,
                left,
                end,
                12.,
                if node.head {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                },
                theme.text,
                false,
            );
        } else if let Some(file) = &row.file {
            if left >= w - 4. {
                return;
            }
            if row.selected || file.opening {
                let area = self.area(left, w - left - 4., 22.);
                let mut bg = fill(
                    area,
                    rgba(self.tint(theme.accent, if row.selected { 0.14 } else { 0.1 })),
                )
                .corner_radii(px(3. * self.zoom));
                if row.selected {
                    bg = bg
                        .border_widths(px(self.zoom))
                        .border_color(rgba(self.tint(theme.accent, 0.55)));
                }
                self.window.paint_quad(bg);
            }
            if file.opening {
                self.feedback(left + 4., Feedback::Running, file.tint);
            } else {
                self.icon(&file.icon, left + 4., 16., file.tint, 1.);
            }
            self.label(
                &file.badge,
                w - 21.,
                w - 12.,
                11.,
                FontWeight::SEMIBOLD,
                file.ink,
                true,
            );
            left += 26.;
            let start = left;
            let end = w - 30.;
            let deleted = file.badge == "D";
            if deleted {
                self.alpha = (self.alpha as f32 * 0.62) as u8;
            }
            if let Some(old) = &file.old {
                left += self.label(
                    &format!("{old} →"),
                    left,
                    (left + end) * 0.5,
                    10.,
                    FontWeight::NORMAL,
                    theme.subtle,
                    false,
                ) + 4.;
            }
            left += self.label(
                &row.name,
                left,
                end,
                11.,
                FontWeight::NORMAL,
                theme.text,
                false,
            );
            if !file.parent.is_empty() && end > left + 12. {
                left += 6.;
                left += self.label(
                    &file.parent,
                    left,
                    end,
                    10.,
                    FontWeight::NORMAL,
                    theme.subtle,
                    false,
                );
            }
            if deleted {
                self.chip(start, left - start, 1., 0., theme.text, 1.);
            }
        } else if let Some(note) = row.note {
            left += 4.;
            if note == GraphNote::Loading {
                self.feedback(left, Feedback::Running, theme.subtle);
                left += 20.;
            } else if note == GraphNote::Error {
                self.label(
                    "!",
                    left,
                    left + 12.,
                    12.,
                    FontWeight::BOLD,
                    theme.danger,
                    false,
                );
                left += 14.;
            }
            self.label(
                &row.name,
                left,
                w - 8.,
                11.,
                FontWeight::NORMAL,
                if note == GraphNote::Error {
                    theme.danger
                } else {
                    theme.subtle
                },
                false,
            );
        }
    }
}
