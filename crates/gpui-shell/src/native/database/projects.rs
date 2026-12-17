use super::{error, Database};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub(crate) fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Icon {
    pub mode: String,
    pub color: usize,
    pub emoji: String,
    pub image: Option<String>,
}

impl Database {
    fn project_tables(&self) -> Result<(), String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_project_icons(path TEXT PRIMARY KEY,icon TEXT NOT NULL); CREATE TABLE IF NOT EXISTS native_hidden_recents(path TEXT PRIMARY KEY)").map_err(error)
    }
    pub(crate) fn hide_recent(&self, path: &Path, hide: bool) -> Result<(), String> {
        self.project_tables()?;
        let sql = if hide {
            "INSERT OR IGNORE INTO native_hidden_recents VALUES(?1)"
        } else {
            "DELETE FROM native_hidden_recents WHERE path=?1"
        };
        self.0.execute(sql, [key(path)]).map_err(error)?;
        Ok(())
    }
    pub(crate) fn save_icon(&self, path: &Path, icon: &Icon) -> Result<(), String> {
        self.project_tables()?;
        self.0
            .execute(
                "INSERT OR REPLACE INTO native_project_icons VALUES(?1,?2)",
                params![key(path), serde_json::to_string(icon).map_err(error)?],
            )
            .map_err(error)?;
        Ok(())
    }
    pub(crate) fn project_history(&self) -> Result<(Vec<PathBuf>, HashMap<String, Icon>), String> {
        let mut paths = self.recent()?;
        let mut icons = HashMap::new();
        if let Some(db) = dirs_next::data_dir().and_then(|dir| {
            Connection::open_with_flags(
                dir.join("com.krosna.desktop/krosna.db"),
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .ok()
        }) {
            let _ = db.busy_timeout(std::time::Duration::from_millis(50));
            if let Ok(mut stmt) = db.prepare(
                "SELECT project_path FROM workspace_recovery ORDER BY updated_at_ms DESC LIMIT 24",
            ) {
                if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                    paths.extend(rows.flatten().map(PathBuf::from));
                }
            }
            if let Ok(json) = db.query_row(
                "SELECT value FROM app_settings WHERE key='projects.iconPreferences.v1'",
                [],
                |r| r.get::<_, String>(0),
            ) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) {
                    if let Some(prefs) = value["preferences"].as_object() {
                        for (k, v) in prefs {
                            if let Ok(icon) = serde_json::from_value(v.clone()) {
                                icons.insert(k.to_owned(), icon);
                            }
                        }
                    }
                }
            }
        }
        self.project_tables()?;
        let mut stmt = self
            .0
            .prepare("SELECT path,icon FROM native_project_icons")
            .map_err(error)?;
        for row in stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(error)?
        {
            let (k, json) = row.map_err(error)?;
            icons.insert(k, serde_json::from_str(&json).map_err(error)?);
        }
        let mut hidden = self
            .0
            .prepare("SELECT path FROM native_hidden_recents")
            .map_err(error)?;
        let removed = hidden
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(error)?
            .collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(error)?;
        paths.retain(|p| !removed.contains(&key(p)));
        Ok((paths, icons))
    }
}
