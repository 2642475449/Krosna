//! Git 工作台只接收展示数据。提交和分支操作仍由原有控件校验、确认并执行。
use super::{bounded, SidebarTheme};
use serde::Deserialize;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GitAction {
    Commit,
    Push,
    Pull,
    Sync,
    None,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GitHot {
    Changes,
    Graph,
    Generate,
    Profiles,
    Primary,
    Menu,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum GitWidget {
    Branch {
        name: String,
        ahead: u32,
        behind: u32,
        open: bool,
    },
    Views {
        changes: String,
        graph: String,
        count: u32,
        graph_active: bool,
        history: bool,
        hot: Option<GitHot>,
    },
    Composer {
        text: String,
        placeholder: bool,
        scroll: i32,
        scope: String,
        mixed: bool,
        ai: String,
        enabled: bool,
        loading: bool,
        hot: Option<GitHot>,
    },
    Actions {
        name: String,
        action: GitAction,
        ready: bool,
        menu: bool,
        loading: bool,
        hot: Option<GitHot>,
    },
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GitWidgetFrame {
    pub rect: [i32; 4],
    pub clip: [i32; 4],
    pub scale_milli: u32,
    pub alpha: u8,
    pub hovered: bool,
    pub theme: SidebarTheme,
    pub widget: GitWidget,
}

impl GitWidgetFrame {
    pub(super) fn valid(&self, [x, y, w, h]: [i32; 4], bytes: &mut usize) -> bool {
        let [left, top, width, height] = self.clip;
        let [rx, ry, rw, rh] = self.rect;
        if !bounded(self.rect)
            || !bounded(self.clip)
            || !(500..=6000).contains(&self.scale_milli)
            || !(1..=32768).contains(&rw)
            || !(1..=4096).contains(&rh)
            || width == 0
            || height == 0
            || left < x.max(rx)
            || top < y.max(ry)
            || left + width > (x + w).min(rx + rw)
            || top + height > (y + h).min(ry + rh)
        {
            return false;
        }
        let size = match &self.widget {
            GitWidget::Branch { name, .. } | GitWidget::Actions { name, .. } => name.len(),
            GitWidget::Views { changes, graph, .. } => changes.len() + graph.len(),
            GitWidget::Composer {
                text,
                scroll,
                scope,
                ai,
                ..
            } => {
                if !(0..=4_000_000).contains(scroll) {
                    return false;
                }
                text.len() + scope.len() + ai.len()
            }
        };
        *bytes += size;
        size <= 65536 && *bytes <= 4 * 1024 * 1024
    }
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GraphStroke {
    Line,
    Join,
    Fork,
    Up,
    Down,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphLink {
    pub kind: GraphStroke,
    pub from: u16,
    pub to: u16,
    pub color: u32,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GraphBadge {
    pub name: String,
    pub color: Option<u32>,
    pub ink: Option<u32>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    pub lane: u16,
    pub head: bool,
    pub merge: bool,
    pub oid: String,
    pub color: u32,
    pub badges: Vec<GraphBadge>,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GraphFile {
    pub parent: String,
    pub old: Option<String>,
    pub icon: String,
    pub tint: u32,
    pub badge: String,
    pub ink: u32,
    pub opening: bool,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GraphNote {
    Loading,
    Error,
    Empty,
}

#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GraphRow {
    pub name: String,
    pub columns: u16,
    pub selected: bool,
    pub links: Vec<GraphLink>,
    pub node: Option<GraphNode>,
    pub file: Option<GraphFile>,
    pub note: Option<GraphNote>,
}

impl GraphRow {
    pub(super) fn extra_bytes(&self) -> Option<usize> {
        if !(1..=256).contains(&self.columns)
            || self.links.len() > 512
            || self
                .links
                .iter()
                .any(|e| e.from >= self.columns || e.to >= self.columns)
        {
            return None;
        }
        let size = match (&self.node, &self.file, &self.note) {
            (Some(node), None, None)
                if node.lane < self.columns && node.oid.len() <= 64 && node.badges.len() <= 128 =>
            {
                if node
                    .badges
                    .iter()
                    .any(|b| b.name.len() > 4096 || b.color.is_some() != b.ink.is_some())
                {
                    return None;
                }
                node.oid.len() + node.badges.iter().map(|b| b.name.len() + 8).sum::<usize>()
            }
            (None, Some(file), None)
                if file.badge.len() <= 8
                    && file.icon.len() <= 65536
                    && file.parent.len() <= 16384
                    && file.old.as_ref().is_none_or(|s| s.len() <= 16384) =>
            {
                file.badge.len()
                    + file.icon.len()
                    + file.parent.len()
                    + file.old.as_ref().map_or(0, String::len)
            }
            (None, None, Some(_)) => 0,
            _ => return None,
        };
        Some(size + self.links.len() * std::mem::size_of::<GraphLink>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn graph_requires_one_kind_and_valid_lane_endpoints() -> Result<(), serde_json::Error> {
        let mut row: GraphRow = serde_json::from_value(json!({
            "name": "merge", "columns": 2, "selected": true,
            "links": [{"kind":"fork", "from":0, "to":1, "color":7}],
            "node": {"lane":0, "head":true, "merge":true, "oid":"abc", "color":7,
                "badges":[{"name":"main","color":3,"ink":4}]}
        }))?;
        assert!(row.extra_bytes().is_some());
        row.links[0].to = 2;
        assert!(row.extra_bytes().is_none());
        row.links[0].to = 1;
        row.note = Some(GraphNote::Loading);
        assert!(row.extra_bytes().is_none());
        row.node = None;
        assert_eq!(row.extra_bytes(), Some(std::mem::size_of::<GraphLink>()));
        row.note = None;
        assert!(row.extra_bytes().is_none());
        row.file = Some(serde_json::from_value(json!({
            "parent":"src", "old":"file.ts", "icon":"", "tint":1,
            "badge":"R", "ink":1, "opening":false
        }))?);
        assert!(row.extra_bytes().is_some());
        row.links.resize(513, row.links[0]);
        assert!(row.extra_bytes().is_none());
        Ok(())
    }

    #[test]
    fn widget_validates_clipping_scroll_and_shared_text_budget() -> Result<(), serde_json::Error> {
        let panel = [0, 0, 250, 600];
        let mut frame = GitWidgetFrame {
            rect: [10, 20, 200, 100],
            clip: [10, 40, 200, 80],
            alpha: 255,
            scale_milli: 1250,
            hovered: false,
            theme: SidebarTheme::default(),
            widget: serde_json::from_value(json!({
                "kind":"views", "changes":"变更", "graph":"图形", "count":5,
                "graphActive":true, "history":false, "hot":"graph"
            }))?,
        };
        let mut bytes = 0;
        assert!(frame.valid(panel, &mut bytes));
        assert_eq!(bytes, "变更图形".len());
        frame.clip[2] += 1;
        assert!(!frame.valid(panel, &mut 0));
        frame.clip[2] -= 1;
        frame.widget = serde_json::from_value(json!({
            "kind":"composer", "text":"hello\n新提交", "scope":"staged", "placeholder":false,
            "scroll":10,"mixed":true,"ai":"AI","enabled":true,"loading":false
        }))?;
        assert!(frame.valid(panel, &mut 0));
        let mut full = 4 * 1024 * 1024;
        assert!(!frame.valid(panel, &mut full));
        if let GitWidget::Composer { scroll, .. } = &mut frame.widget {
            *scroll = -1;
        }
        assert!(!frame.valid(panel, &mut 0));
        Ok(())
    }
}
