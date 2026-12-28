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

pub(crate) mod clipboard;
pub(crate) mod general;
pub(crate) mod migration;
pub(crate) mod archives;
pub(crate) mod search_index;
pub(super) mod projects;
#[path = "../../shared/database/workspace_store.rs"]
mod store;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseBehavior {
    #[default]
    Ask,
    Background,
    Close,
}

impl CloseBehavior {
    pub fn from_index(i: usize) -> Self {
        match i {
            1 => Self::Background,
            2 => Self::Close,
            _ => Self::Ask,
        }
    }

    pub fn as_index(self) -> usize {
        match self {
            Self::Ask => 0,
            Self::Background => 1,
            Self::Close => 2,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Background => "background",
            Self::Close => "close",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayPrefs {
    pub cmd: bool,
    pub shell: String,
    pub font: usize,
    pub leading: usize,
    pub cursor: usize,
    pub blink: bool,
    pub editor_size: u8,
    pub indent: u8,
    pub hide_numbers: bool,
    pub markdown_source: bool,
    pub pet_skin: usize,
    pub pet_size: usize,
    pub pet_activity: bool,
}
impl Default for DisplayPrefs {
    fn default() -> Self {
        Self {
            cmd: false,
            shell: String::new(),
            font: 0,
            leading: 0,
            cursor: 0,
            blink: false,
            editor_size: 14,
            indent: 0,
            hide_numbers: false,
            markdown_source: false,
            pet_skin: 0,
            pet_size: 2,
            pet_activity: false,
        }
    }
}
impl DisplayPrefs {
    pub fn shell_id(&self) -> String {
        let saved = self.shell.trim();
        if !saved.is_empty() && crate::shells::parse_id(saved).is_some() {
            saved.to_owned()
        } else if self.cmd {
            "cmd".into()
        } else {
            "powershell".into()
        }
    }
    pub fn set_shell_id(&mut self, id: String) {
        self.cmd = id == "cmd";
        self.shell = id;
    }
    pub fn shell(&self) -> super::model::Agent {
        if self.shell_id() == "cmd" {
            super::model::Agent::Cmd
        } else {
            super::model::Agent::PowerShell
        }
    }
    pub fn line_factor(&self) -> f32 {
        match self.leading {
            12 => 1.2,
            14 => 1.4,
            16 => 1.6,
            18 => 1.8,
            _ => 8. / 7.,
        }
    }
    pub fn family(&self) -> Option<&'static str> {
        match self.font {
            1 => Some("Cascadia Mono"),
            2 => Some("Consolas"),
            3 => Some("JetBrains Mono"),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub follow_system: bool,
    pub scrollback: usize,
    pub stale_days: u16,
    pub confirm_close: bool,
    pub close_behavior: CloseBehavior,
    pub restore_tabs: bool,
    pub disable_proxy: bool,
    pub network_proxy: super::network_proxy::NetworkProxySettings,
    pub notify_exit: bool,
    pub system_notification: bool,
    pub sound_enabled: bool,
    pub notifications: super::notifications::NotificationPrefs,
    pub show_pet: bool,
    pub search_excludes: String,
    pub hidden: bool,
    pub wrap: bool,
    pub git: super::git::preferences::Settings,
    pub unified_diff: bool,
    pub font_size: u8,
    pub display: DisplayPrefs,
    pub agent: super::model::Agent,
    pub commands: Vec<String>,
    pub runner_wrap: bool,
    pub runner_height: Option<f32>,
    #[serde(default)]
    pub aux_widths: super::docks::AuxWidths,
    pub selected_command: String,
    pub command_usage: std::collections::BTreeMap<String, u64>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            follow_system: false,
            scrollback: 10000,
            stale_days: 0,
            confirm_close: false,
            close_behavior: CloseBehavior::Ask,
            restore_tabs: true,
            disable_proxy: false,
            network_proxy: Default::default(),
            notify_exit: false,
            system_notification: true,
            sound_enabled: true,
            notifications: Default::default(),
            show_pet: false,
            search_excludes: String::new(),
            hidden: true,
            wrap: false,
            git: Default::default(),
            unified_diff: false,
            font_size: 14,
            display: Default::default(),
            agent: super::model::Agent::PowerShell,
            commands: vec![],
            runner_wrap: false,
            runner_height: None,
            aux_widths: Default::default(),
            selected_command: Default::default(),
            command_usage: Default::default(),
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
    pub(super) fn apply_startup_preferences(&mut self) {
        if !self.preferences.restore_tabs {
            let m = &mut self.model;
            let fresh = Model::default();
            m.tree = fresh.tree;
            m.panes = fresh.panes;
            m.active = fresh.active;
            self.dir = self.root.clone();
        }
    }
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
        self.preferences.scrollback = self.preferences.scrollback.clamp(1000, 1_000_000);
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
                if let Some(c) = &t.diff {
                    if t.path.is_some()
                        || t.session.is_some()
                        || c.path.is_empty()
                        || !Path::new(&c.path)
                            .components()
                            .all(|part| matches!(part, std::path::Component::Normal(_)))
                    {
                        return false;
                    }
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
mod notification_settings;
pub(crate) mod attention;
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
        db.execute_batch("CREATE TABLE IF NOT EXISTS native_windows (
            project TEXT PRIMARY KEY, value TEXT NOT NULL
        )").map_err(error)?;
        let database = Self(db);
        database.journal()?;
        database.init_attention(crate::hook_ingest_core::now_ms())?;
        Ok(database)
    }
    pub(crate) fn window_value(&self, project: &str) -> Option<String> {
        self.0.query_row("SELECT value FROM native_windows WHERE project=?1", [project], |row| row.get(0)).ok()
    }
    pub(crate) fn save_window_value(&self, project: &str, value: &str) -> Result<(), String> {
        self.0.execute("INSERT OR REPLACE INTO native_windows VALUES (?1, ?2)", [project, value])
            .map(|_| ()).map_err(error)
    }
    pub(crate) fn remember_closed(&self, root: &Path) -> Result<(), String> {
        self.save_window_value("last_closed", root.to_str().ok_or("UTF-8")?)
    }
    pub(crate) fn open_mode(&self) -> usize {
        match self.window_value("open_mode").as_deref() {
            Some("current") => 1,
            Some("new") => 2,
            _ => 0,
        }
    }
    pub(crate) fn set_open_mode(&self, mode: usize) -> Result<(), String> {
        self.save_window_value("open_mode", match mode {
            1 => "current",
            2 => "new",
            _ => "ask",
        })
    }
    pub(crate) fn shortcut_settings(&self) -> Result<String, String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_shortcuts (id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)").map_err(error)?;
        self.0
            .query_row("SELECT value FROM native_shortcuts WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()
            .map(|v| v.unwrap_or_else(|| "{}".to_owned()))
            .map_err(error)
    }
    pub(crate) fn save_shortcuts(&self, value: &str) -> Result<(), String> {
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_shortcuts VALUES (1,?1)",
                [value],
            )
            .map(|_| ())
            .map_err(error)
    }
    pub(crate) fn voice_settings(&self) -> Result<Option<String>, String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_voice_settings (id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)").map_err(error)?;
        self.0
            .query_row(
                "SELECT value FROM native_voice_settings WHERE id=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)
    }
    pub(crate) fn save_voice_settings(&self, value: &str) -> Result<(), String> {
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_voice_settings VALUES (1,?1)",
                [value],
            )
            .map(|_| ())
            .map_err(error)
    }
    pub(crate) fn agent_settings(&self) -> Result<Option<String>, String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_agent_settings (id INTEGER PRIMARY KEY CHECK(id=1), value TEXT NOT NULL)").map_err(error)?;
        self.0
            .query_row(
                "SELECT value FROM native_agent_settings WHERE id=1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)
    }
    pub(crate) fn save_agent_settings(&self, value: &str) -> Result<(), String> {
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_agent_settings VALUES (1,?1)",
                [value],
            )
            .map(|_| ())
            .map_err(error)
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
    pub fn save(&self, project: &mut Project) -> Result<(), String> {
        let key = project.root.to_str().ok_or("UTF-8")?;
        let bytes = store::serialize_bounded(project, store::MAX_WORKSPACE_RECOVERY_BYTES)?;
        let json = std::str::from_utf8(&bytes).map_err(error)?;
        // 同项目的旧窗口不得覆盖其他实例已写入的新快照。
        let tx = rusqlite::Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)
            .map_err(error)?;
        let revision = Self::write_revision(&tx, key, json, project.revision)?;
        // 新版本已写入，撤销不再安全。不要长期保留已删除会话的副本。
        tx.execute("DELETE FROM native_imports WHERE project=?1", [key])
            .map_err(error)?;
        tx.commit().map_err(error)?;
        project.revision = Some(revision);
        Ok(())
    }

    fn write_revision(
        tx: &Connection,
        key: &str,
        json: &str,
        expected: Option<i64>,
    ) -> Result<i64, String> {
        let current: Option<i64> = tx
            .query_row(
                "SELECT updated_at_ms FROM workspace_recovery WHERE project_path=?1",
                [key],
                |r| r.get(0),
            )
            .optional()
            .map_err(error)?;
        if current != expected {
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
        store::write(tx, key, json, revision).map_err(error)?;
        Ok(revision)
    }
}

pub(super) mod usage;

#[path = "../../shared/database/antigravity.rs"]
pub(crate) mod antigravity;
