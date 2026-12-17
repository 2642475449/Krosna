use super::{
    layout::{Node, MAX_PANES},
    model::{Model, Preview},
    style::{LOCALES, THEMES},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};

#[path = "../../../../src-tauri/src/database/workspace_store.rs"]
mod store;
pub(super) mod projects;
#[cfg(test)]
mod tests;

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub hidden: bool,
    pub wrap: bool,
    pub unified_diff: bool,
    pub font_size: u8,
    pub agent: super::model::Agent,
    pub commands: Vec<String>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            hidden: true,
            wrap: false,
            unified_diff: false,
            font_size: 14,
            agent: super::model::Agent::PowerShell,
            commands: vec![],
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Project {
    version: u32,
    #[serde(default)]
    pub preferences: Preferences,
    pub root: PathBuf,
    pub dir: PathBuf,
    pub model: Model,
    pub palette: usize,
    pub language: usize,
    #[serde(skip)]
    revision: Option<i64>,
}

impl Project {
    pub fn is_new(&self) -> bool {
        self.revision.is_none()
    }
    pub fn new(root: PathBuf) -> Self {
        Self {
            version: 1,
            preferences: Default::default(),
            dir: root.clone(),
            root,
            model: Model::default(),
            palette: 2,
            language: 1,
            revision: None,
        }
    }
    fn restore(&mut self, root: &Path) -> bool {
        let local = |path: &Path| {
            path.strip_prefix(root).is_ok_and(|rel| {
                rel.components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            })
        };
        if self.version != 1
            || self.root != root
            || !local(&self.dir)
            || self.language >= LOCALES.len()
            || self.palette >= THEMES.len()
        {
            return false;
        }
        self.preferences.font_size = self.preferences.font_size.clamp(10, 26);
        self.preferences
            .commands
            .retain(|v| !v.trim().is_empty() && !v.contains(['\0', '\r', '\n']));
        let m = &mut self.model;
        if m.panes.is_empty()
            || m.panes.len() > MAX_PANES
            || m.serial > usize::MAX / 2
            || !(156.0..=600.0).contains(&m.width)
        {
            return false;
        }
        let valid = |id: usize| id > 0 && id <= m.serial;
        let mut sessions = HashSet::new();
        for s in &m.sessions {
            if !valid(s.id) || !sessions.insert(s.id) || !local(&s.cwd) {
                return false;
            }
        }
        let mut panes = HashSet::new();
        let mut tabs = HashSet::new();
        for p in &mut m.panes {
            if !valid(p.id) || !panes.insert(p.id) || p.selected >= p.tabs.len() {
                return false;
            }
            for t in &mut p.tabs {
                if !valid(t.id) || !tabs.insert(t.id) {
                    return false;
                }
                if let Some(id) = t.session {
                    if t.path.is_some() || !m.sessions.iter().any(|s| s.id == id && !s.archived) {
                        return false;
                    }
                }
                if let Some(path) = &t.path {
                    if !local(path) {
                        return false;
                    }
                    t.preview = Preview::Loading;
                }
            }
            p.strip.scroll_to_item(p.selected);
        }
        fn walk(
            node: &Node,
            panes: &mut HashSet<usize>,
            splits: &mut HashSet<usize>,
            serial: usize,
        ) -> bool {
            match node {
                Node::Leaf(id) => panes.remove(id),
                Node::Pair {
                    id,
                    ratio,
                    children,
                    ..
                } => {
                    *id > 0
                        && *id <= serial
                        && splits.insert(*id)
                        && (0.0..=1.0).contains(ratio)
                        && children.iter().all(|c| walk(c, panes, splits, serial))
                }
            }
        }
        panes.contains(&m.active)
            && walk(&m.tree, &mut panes, &mut HashSet::new(), m.serial)
            && panes.is_empty()
    }
}
pub struct Database(Connection);
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
impl Database {
    pub fn open() -> Result<Self, String> {
        let dir = dirs_next::data_local_dir()
            .ok_or("LOCALAPPDATA")?
            .join("com.krosna.gpui.native");
        std::fs::create_dir_all(&dir).map_err(error)?;
        Self::connect(Connection::open(dir.join("workspace.sqlite3")).map_err(error)?)
    }
    pub fn connect(db: Connection) -> Result<Self, String> {
        db.busy_timeout(Duration::from_millis(75)).map_err(error)?;
        store::ensure_table(&db).map_err(error)?;
        Ok(Self(db))
    }
    pub fn recent(&self) -> Result<Vec<PathBuf>, String> {
        let mut stmt = self
            .0
            .prepare(
                "SELECT project_path FROM workspace_recovery ORDER BY updated_at_ms DESC LIMIT 12",
            )
            .map_err(error)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0).map(PathBuf::from))
            .map_err(error)?;
        rows.collect::<Result<_, _>>().map_err(error)
    }
    pub fn load(&self, root: &Path) -> Result<Project, String> {
        let key = root.to_str().ok_or("UTF-8")?;
        let Some((json, revision)) = store::read(&self.0, key).map_err(error)? else {
            return Ok(Project::new(root.to_owned()));
        };
        let mut project: Project = serde_json::from_str(&json).map_err(error)?;
        if !project.restore(root) {
            return Err("INVALID_WORKSPACE".into());
        }
        project.revision = Some(revision);
        Ok(project)
    }
    pub fn save(&mut self, project: &mut Project) -> Result<(), String> {
        let key = project.root.to_str().ok_or("UTF-8")?;
        let bytes = store::serialize_bounded(project, store::MAX_WORKSPACE_RECOVERY_BYTES)?;
        let json = std::str::from_utf8(&bytes).map_err(error)?;
        // 同项目的旧窗口不得覆盖其他实例已写入的新快照。
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(error)?;
        let current: Option<i64> = tx
            .query_row(
                "SELECT updated_at_ms FROM workspace_recovery WHERE project_path=?1",
                [key],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)?;
        if current != project.revision {
            return Err("WORKSPACE_CONFLICT".into());
        }
        let latest: i64 = tx
            .query_row(
                "SELECT coalesce(max(updated_at_ms),0) FROM workspace_recovery",
                [],
                |r| r.get(0),
            )
            .map_err(error)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(error)?
            .as_millis() as i64;
        let revision = now.max(latest.checked_add(1).ok_or("INVALID_REVISION")?);
        store::write(&tx, key, json, revision).map_err(error)?;
        tx.commit().map_err(error)?;
        project.revision = Some(revision);
        Ok(())
    }
}

pub(super) mod usage;

#[path = "../../../../src-tauri/src/database/antigravity.rs"]
pub(crate) mod antigravity;
