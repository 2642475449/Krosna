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
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_project_icons(path TEXT PRIMARY KEY,icon TEXT NOT NULL); CREATE TABLE IF NOT EXISTS native_hidden_recents(path TEXT PRIMARY KEY); CREATE TABLE IF NOT EXISTS native_project_opens(seq INTEGER PRIMARY KEY,project TEXT UNIQUE NOT NULL,path TEXT NOT NULL); CREATE TABLE IF NOT EXISTS native_recent_files(seq INTEGER PRIMARY KEY,project TEXT NOT NULL,path_key TEXT NOT NULL,path TEXT NOT NULL,UNIQUE(project,path_key))").map_err(error)
    }
    pub(crate) fn load_recent_files(&self, project: &Path) -> Result<Vec<PathBuf>, String> {
        self.project_tables()?;
        let mut stmt = self
            .0
            .prepare("SELECT path FROM native_recent_files WHERE project=?1 ORDER BY seq DESC LIMIT 20")
            .map_err(error)?;
        let rows = stmt
            .query_map([key(project)], |row| row.get::<_, String>(0).map(PathBuf::from))
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        Ok(rows)
    }
    pub(crate) fn record_recent_file(&self, project: &Path, path: &Path) -> Result<(), String> {
        self.project_tables()?;
        let tx = self.0.unchecked_transaction().map_err(error)?;
        let proj = key(project);
        let file = key(path);
        tx.execute(
            "DELETE FROM native_recent_files WHERE project=?1 AND path_key=?2",
            params![proj, file],
        )
        .map_err(error)?;
        tx.execute(
            "INSERT INTO native_recent_files(project,path_key,path) VALUES(?1,?2,?3)",
            params![proj, file, path.to_string_lossy()],
        )
        .map_err(error)?;
        tx.execute(
            "DELETE FROM native_recent_files WHERE project=?1 AND seq IN (SELECT seq FROM native_recent_files WHERE project=?1 ORDER BY seq DESC LIMIT -1 OFFSET 20)",
            [proj],
        )
        .map_err(error)?;
        tx.commit().map_err(error)
    }
    pub(crate) fn remove_recent_files(&self, project: &Path, paths: &[PathBuf]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        self.project_tables()?;
        let tx = self.0.unchecked_transaction().map_err(error)?;
        let proj = key(project);
        for path in paths {
            tx.execute(
                "DELETE FROM native_recent_files WHERE project=?1 AND path_key=?2",
                params![proj, key(path)],
            )
            .map_err(error)?;
        }
        tx.commit().map_err(error)
    }
    // 用独立的打开顺序，后台自动保存和退出时的批量写入不能改变排序。
    pub(crate) fn record_open(&self, path: &Path) -> Result<(), String> {
        self.project_tables()?;
        let tx = self.0.unchecked_transaction().map_err(error)?;
        let id = key(path);
        tx.execute("DELETE FROM native_hidden_recents WHERE path=?1", [&id])
            .map_err(error)?;
        tx.execute(
            "INSERT OR REPLACE INTO native_project_opens(project,path) VALUES(?1,?2)",
            params![id, path.to_string_lossy()],
        )
        .map_err(error)?;
        tx.execute("DELETE FROM native_project_opens WHERE seq IN (SELECT seq FROM native_project_opens ORDER BY seq DESC LIMIT -1 OFFSET 64)",[]).map_err(error)?;
        tx.commit().map_err(error)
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
    // 旧工作区可能尚未写入 last_closed。仅使用原生历史，不自动打开旧版导入的项目。
    fn native_recent_projects(&self) -> Result<Vec<PathBuf>, String> {
        self.project_tables()?;
        let mut paths = self
            .0
            .prepare("SELECT path FROM native_project_opens ORDER BY seq DESC")
            .map_err(error)?
            .query_map([], |row| row.get::<_, String>(0).map(PathBuf::from))
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        paths.extend(self.recent()?);
        Ok(paths)
    }

    pub(crate) fn startup_fallback(&self) -> Result<Option<PathBuf>, String> {
        let mut paths = self.native_recent_projects()?;
        self.filter_recents(&mut paths)?;
        Ok(paths
            .into_iter()
            .find(|path| path.is_absolute() && path.is_dir()))
    }

    fn filter_recents(&self, paths: &mut Vec<PathBuf>) -> Result<(), String> {
        let mut hidden = self
            .0
            .prepare("SELECT path FROM native_hidden_recents")
            .map_err(error)?;
        let removed = hidden
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(error)?
            .collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(error)?;
        let mut seen = removed;
        paths.retain(|p| seen.insert(key(p)));
        Ok(())
    }

    pub(crate) fn project_history(
        &self,
        load_icons: bool,
    ) -> Result<(Vec<PathBuf>, HashMap<String, Icon>), String> {
        let mut paths = self.native_recent_projects()?;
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
            if load_icons {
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
        }
        if load_icons {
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
        }
        self.filter_recents(&mut paths)?;
        Ok((paths, icons))
    }
}

#[test]
fn project_open_order_survives_saves_and_manual_removal() {
    let db = Database::connect(Connection::open_in_memory().expect("connection")).expect("db");
    let dir = tempfile::tempdir().expect("root");
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    let history = || db.project_history(false).expect("recent").0;
    db.record_open(&a).expect("open A");
    db.record_open(&b).expect("open B");
    db.save(&mut super::Project::new(a.clone()))
        .expect("autosave A");
    assert_eq!(&history()[..2], &[b.clone(), a.clone()]);
    db.hide_recent(&b, true).expect("hide B");
    assert!(!history().contains(&b));
    db.record_open(&b).expect("reopen B");
    db.record_open(&a).expect("reopen A");
    assert_eq!(&history()[..2], &[a.clone(), b]);
    assert_eq!(history().iter().filter(|p| **p == a).count(), 1);
}

#[test]
fn recent_files_persist_dedupe_cap_and_prune_per_project() {
    let db = Database::connect(Connection::open_in_memory().expect("connection")).expect("db");
    let proj_a = Path::new("E:/repo-a");
    let proj_b = Path::new("E:/repo-b");
    for i in 0..25 {
        db.record_recent_file(proj_a, &proj_a.join(format!("f{i}.rs")))
            .expect("record");
    }
    db.record_recent_file(proj_a, &proj_a.join("f10.rs"))
        .expect("reopen");
    db.record_recent_file(proj_b, &proj_b.join("other.rs"))
        .expect("other");
    let files_a = db.load_recent_files(proj_a).expect("load a");
    assert_eq!(files_a.len(), 20);
    assert_eq!(files_a[0], proj_a.join("f10.rs"));
    assert_eq!(files_a[1], proj_a.join("f24.rs"));
    db.remove_recent_files(proj_a, &[proj_a.join("f10.rs")])
        .expect("prune");
    assert!(!db.load_recent_files(proj_a).expect("reloaded").contains(&proj_a.join("f10.rs")));
    assert_eq!(db.load_recent_files(proj_b).expect("load b"), vec![proj_b.join("other.rs")]);
}

// 与正式版共存时仅只读打开其设置，不覆盖另一窗口正在使用的 SQLite 快照。
pub(crate) fn runner_settings(
    root: &Path,
    prefs: &mut super::Preferences,
) -> super::super::model::Agent {
    use super::super::model::Agent;
    let Some(db) = dirs_next::data_dir().and_then(|d| {
        Connection::open_with_flags(
            d.join("com.krosna.desktop/krosna.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .ok()
    }) else {
        return Agent::PowerShell;
    };
    let _ = db.busy_timeout(std::time::Duration::from_millis(50));
    let setting = |name: &str| {
        db.query_row("SELECT value FROM app_settings WHERE key=?1", [name], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
    };
    super::notification_settings::import_legacy(prefs, &setting);
    if let Some(data) = setting("quickCommands.usageByProject") {
        if let Some(map) = data
            .as_object()
            .and_then(|v| v.iter().find(|(path, _)| key(Path::new(path)) == key(root)))
            .and_then(|(_, v)| v.as_object())
        {
            for (id, time) in map {
                if let Some(time) = time.as_u64() {
                    let current = prefs.command_usage.entry(id.clone()).or_default();
                    *current = (*current).max(time);
                }
            }
        }
    }
    if setting("terminal.defaultShell")
        .as_ref()
        .and_then(|v| v.as_str())
        == Some("cmd")
    {
        Agent::Cmd
    } else {
        Agent::PowerShell
    }
}
