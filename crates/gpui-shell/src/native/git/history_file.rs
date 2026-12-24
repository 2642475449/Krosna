//! 提交历史文件行。选中态、泳道与点击后的导航由各视图管理。
use super::{details, log::File, Action};
use crate::{
    shell::tip,
    style::{Theme, CODE},
    ui,
};
use git2::Oid;
use gpui::{div, prelude::*, px, Div, ElementId, FontWeight, Rgba, Stateful};
use std::path::Path;

pub(crate) const GRAPH_SELECTION_ALPHA: f32 = 0.14;

fn status_color(t: Theme, status: char) -> Rgba {
    let base = match status {
        'A' => t.green,
        'D' => t.danger,
        'R' | 'C' => t.accent,
        _ => t.yellow,
    };
    // 提交图使用半透明强调色，其他列表使用主题选中色。
    let selected = details::mix_rgba(t.accent, t.panel, GRAPH_SELECTION_ALPHA);
    for step in 0..10 {
        let ink = details::mix_rgba(base, t.text, 1. - step as f32 / 10.);
        if [t.active, selected, t.hover, t.panel]
            .into_iter()
            .all(|bg| details::contrast_ratio(ink, bg) >= 4.5)
        {
            return ink;
        }
    }
    t.text
}

pub(crate) fn status_badge(t: Theme, status: char) -> Div {
    div()
        .flex_none()
        .w(px(16.))
        .font_family(CODE)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(ui::tokens::TEXT_MICRO))
        .text_color(status_color(t, status))
        .child(status.to_string())
}

impl File {
    fn path_tip(&self) -> String {
        match &self.old {
            Some(old) => format!("{old} → {}", self.path),
            None => self.path.clone(),
        }
    }

    pub(crate) fn history_row(&self, t: Theme, id: impl Into<ElementId>) -> Stateful<Div> {
        ui::row_gap()
            .id(id)
            .min_w_0()
            .cursor_pointer()
            .tooltip(tip(self.path_tip(), t))
    }

    pub(crate) fn path_parts(&self) -> (String, String) {
        let (parent, name) = self
            .path
            .rsplit_once(['/', '\\'])
            .unwrap_or(("", &self.path));
        (
            name.to_owned(),
            parent.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR),
        )
    }

    pub(crate) fn icon(&self, t: Theme) -> Div {
        crate::file_icons::icon(Path::new(&self.path), false, false, t)
    }

    pub(crate) fn show_at(&self, commit: Oid) -> Action {
        Action::ShowFile(commit, self.path.clone(), self.old.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_text_is_readable_on_history_rows() {
        for index in 0..4 {
            let t = Theme::load(index);
            let graph_selection = details::mix_rgba(t.accent, t.panel, GRAPH_SELECTION_ALPHA);
            for status in ['A', 'D', 'R', 'C', 'M', 'T', 'U'] {
                let ink = status_color(t, status);
                for bg in [t.panel, t.hover, t.active, graph_selection] {
                    assert!(details::contrast_ratio(ink, bg) >= 4.5, "{index} {status}");
                }
            }
        }
    }

    #[test]
    fn history_file_preserves_paths_for_tooltip_and_comparison() {
        let id = Oid::zero();
        for status in ['A', 'M', 'D', 'R', 'C'] {
            let path = format!("src/{}/新文件.rs", "长目录".repeat(60));
            let old = matches!(status, 'R' | 'C').then(|| "old name.rs".to_owned());
            let file = File {
                path: path.clone(),
                old: old.clone(),
                status,
            };
            let (name, parent) = file.path_parts();
            assert_eq!(name, "新文件.rs");
            assert_eq!(
                parent.replace('\\', "/"),
                path.trim_end_matches("/新文件.rs")
            );
            let expected = if old.is_some() {
                format!("old name.rs → {path}")
            } else {
                path.clone()
            };
            assert_eq!(file.path_tip(), expected);
            assert!(
                matches!(file.show_at(id), Action::ShowFile(oid, new, previous)
                if oid == id && new == path && previous == old)
            );
        }
        let mut file = File {
            path: "README".into(),
            old: None,
            status: 'M',
        };
        assert_eq!(file.path_parts(), ("README".into(), String::new()));
        file.path = r"docs\README".into();
        assert_eq!(file.path_parts(), ("README".into(), "docs".into()));
    }
}
