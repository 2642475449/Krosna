//! 旧版仅作只读数据源。预览绑定原生快照版本，回退不覆盖导入后的编辑。
use super::*;
use crate::model::{valid_session_id, Agent, Pane, Tab};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone)]
pub(crate) struct Candidate {
    pub root: PathBuf,
    pub count: usize,
    pub skipped: usize,
    pub tabs: usize,
    pub merge: bool,
    pub undo: bool,
    revision: Option<i64>,
    payload: std::sync::Arc<str>,
}

fn layout(
    node: &Value,
    w: &Value,
    project: &mut Project,
    ids: &HashMap<String, usize>,
) -> Option<Node> {
    let m = &mut project.model;
    if m.panes.len() >= MAX_PANES {
        return None;
    }
    m.serial += 1;
    let id = m.serial;
    if node["type"] == "split" {
        let first = layout(&node["first"], w, project, ids);
        let second = layout(&node["second"], w, project, ids);
        return match (first, second) {
            (Some(a), Some(b)) => Some(Node::Pair {
                id,
                axis: if node["direction"] == "vertical" {
                    crate::layout::Axis::Y
                } else {
                    crate::layout::Axis::X
                },
                ratio: node["ratio"].as_f64().unwrap_or(0.5).clamp(0.1, 0.9) as f32,
                children: Box::new([a, b]),
            }),
            (a, b) => a.or(b),
        };
    }
    let name = node["paneId"].as_str()?;
    let pane = &w["panesById"][name];
    let mut tabs = Vec::new();
    let mut seen = HashSet::new();
    let mut selected = 0;
    for key in pane["tabIds"].as_array()?.iter().filter_map(Value::as_str) {
        if !seen.insert(key) {
            continue;
        }
        let tab = &w["tabsById"][key];
        let Some(resource) = tab["resourceId"].as_str() else {
            continue;
        };
        let (path, session) = match tab["kind"].as_str() {
            Some("session") if ids.contains_key(resource) => (None, Some(ids[resource])),
            Some("file") => {
                let Ok(p) = dunce::canonicalize(project.root.join(resource)) else {
                    continue;
                };
                if !p.starts_with(&project.root) || !p.is_file() {
                    continue;
                }
                (Some(p), None)
            }
            _ => continue,
        };
        m.serial += 1;
        if pane["activeTabId"] == key {
            selected = tabs.len();
        }
        tabs.push(Tab {
            id: m.serial,
            session,
            path,
            diff: None,
            temporary: false,
            preview: Preview::Empty,
        });
    }
    if tabs.is_empty() {
        return None;
    }
    if m.panes.is_empty() || w["activePaneId"] == name {
        m.active = id;
    }
    m.panes.push(Pane {
        id,
        strip: Default::default(),
        tabs,
        selected,
    });
    Some(Node::Leaf(id))
}

pub(crate) fn plan(mut p: Project, data: &Value) -> Result<Candidate, String> {
    let root = p.root.clone();
    if data["version"] != 1
        || projects::key(Path::new(
            data["projectPath"].as_str().ok_or("INVALID_WORKSPACE")?,
        )) != projects::key(&root)
    {
        return Err("INVALID_WORKSPACE".into());
    }
    let sessions = data["sessions"].as_array().ok_or("INVALID_WORKSPACE")?;
    let mut ids = HashMap::new();
    let before = p.model.sessions.len();
    let mut uuids: HashSet<_> = p
        .model
        .sessions
        .iter()
        .map(|s| s.session_uuid.clone())
        .collect();
    let mut bindings: HashSet<_> = p
        .model
        .sessions
        .iter()
        .filter_map(|s| Some((s.agent, s.agent_session_id.clone()?)))
        .collect();
    let mut seen = HashSet::new();
    for old in sessions {
        let Some(id) = old["id"].as_str().filter(|k| valid_session_id(k)) else {
            continue;
        };
        let Some((_, agent)) = crate::agent_panel::catalog().find(|(k, _)| old["agentId"] == *k)
        else {
            continue;
        };
        let binding = old["agentSessionId"]
            .as_str()
            .filter(|k| valid_session_id(k));
        let uuid = if matches!(agent, Agent::Claude | Agent::Pi) {
            binding.unwrap_or(id)
        } else {
            id
        };
        if !seen.insert(id)
            || uuids.contains(uuid)
            || binding.is_some_and(|v| !bindings.insert((agent, v.to_owned())))
        {
            continue;
        }
        uuids.insert(uuid.to_owned());
        let cwd = old["path"]
            .as_str()
            .and_then(|v| dunce::canonicalize(v).ok())
            .filter(|v| v.starts_with(&root) && v.is_dir())
            .unwrap_or_else(|| root.clone());
        let sid = p.model.register_session(agent, cwd);
        let s = p.model.sessions.last_mut().ok_or("INVALID_WORKSPACE")?;
        s.session_uuid = uuid.to_owned();
        s.agent_session_id = binding.map(str::to_owned);
        s.title = old["name"].as_str().unwrap_or_default().to_owned();
        s.titles.manual = !s.title.is_empty();
        s.pinned = old["pinned"] == true;
        s.created_at = old["createdAt"].as_u64().unwrap_or(s.created_at);
        s.last_activity_at = old["lastActivityAt"].as_u64();
        s.launched_once = binding.is_some();
        if s.can_auto_resume() {
            ids.insert(id.to_owned(), sid);
        }
    }
    let count = p.model.sessions.len() - before;
    let mut tabs = 0;
    if p.is_new() {
        let w = &data["workspace"];
        let original = std::mem::take(&mut p.model.panes);
        if let Some(tree) = layout(&w["layout"]["root"], w, &mut p, &ids) {
            p.model.tree = tree;
            tabs = p.model.panes.iter().map(|v| v.tabs.len()).sum();
        } else {
            p.model.panes = original;
        }
    }
    if !p.restore(&root) {
        return Err("INVALID_WORKSPACE".into());
    }
    let payload = String::from_utf8(store::serialize_bounded(
        &p,
        store::MAX_WORKSPACE_RECOVERY_BYTES,
    )?)
    .map_err(error)?;
    Ok(Candidate {
        root,
        count,
        tabs,
        skipped: sessions.len() - count,
        merge: !p.is_new(),
        undo: false,
        revision: p.revision,
        payload: payload.into(),
    })
}

impl Database {
    pub(super) fn journal(&self) -> Result<(), String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS native_imports(project TEXT PRIMARY KEY, previous TEXT, revision INTEGER NOT NULL)").map_err(error)
    }
    pub(crate) fn apply_import(&self, c: &Candidate) -> Result<(), String> {
        let key = c.root.to_str().ok_or("UTF-8")?;
        let tx = rusqlite::Transaction::new_unchecked(&self.0, TransactionBehavior::Immediate)
            .map_err(error)?;
        let old = store::read(&tx, key).map_err(error)?;
        if old.as_ref().map(|v| v.1) != c.revision {
            return Err("WORKSPACE_CONFLICT".into());
        }
        if c.undo {
            let backup: Option<String> = tx
                .query_row(
                    "SELECT previous FROM native_imports WHERE project=?1 AND revision=?2",
                    rusqlite::params![key, c.revision],
                    |r| r.get(0),
                )
                .map_err(error)?;
            if let Some(json) = backup {
                Self::write_revision(&tx, key, &json, c.revision)?;
            } else {
                tx.execute(
                    "DELETE FROM workspace_recovery WHERE project_path=?1",
                    [key],
                )
                .map_err(error)?;
            }
            tx.execute("DELETE FROM native_imports WHERE project=?1", [key])
                .map_err(error)?;
        } else {
            if c.count + c.tabs == 0 {
                return Err("INVALID_WORKSPACE".into());
            }
            let rev = Self::write_revision(&tx, key, &c.payload, c.revision)?;
            tx.execute(
                "INSERT OR REPLACE INTO native_imports VALUES(?1,?2,?3)",
                rusqlite::params![key, old.map(|v| v.0), rev],
            )
            .map_err(error)?;
        }
        tx.commit().map_err(error)
    }
    fn candidates(&self, source: Option<&Connection>) -> Result<(Vec<Candidate>, usize), String> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let mut skipped = 0;
        let mut stmt=self.0.prepare("SELECT project,revision FROM native_imports JOIN workspace_recovery ON project=project_path AND revision=updated_at_ms").map_err(error)?;
        for r in stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))
            .map_err(error)?
        {
            let (path, rev) = r.map_err(error)?;
            let root = PathBuf::from(path);
            seen.insert(projects::key(&root));
            rows.push(Candidate {
                root,
                count: 0,
                tabs: 0,
                skipped: 0,
                merge: false,
                undo: true,
                revision: Some(rev),
                payload: "".into(),
            });
        }
        if let Some(db) = source {
            let mut st=db.prepare("SELECT project_path, CASE WHEN length(CAST(payload_json AS BLOB))<=?1 THEN payload_json END FROM workspace_recovery ORDER BY updated_at_ms DESC").map_err(error)?;
            for row in st
                .query_map([store::MAX_WORKSPACE_RECOVERY_BYTES as i64], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(error)?
            {
                let Ok((path, json)) = row else {
                    skipped += 1;
                    continue;
                };
                let Ok(root) = dunce::canonicalize(&path) else {
                    skipped += 1;
                    continue;
                };
                if !root.is_dir() || !seen.insert(projects::key(&root)) {
                    continue;
                }
                let result = serde_json::from_str(&json)
                    .map_err(error)
                    .and_then(|v| plan(self.load(&root)?, &v));
                match result {
                    Ok(c) => rows.push(c),
                    Err(_) => skipped += 1,
                }
            }
        }
        Ok((rows, skipped))
    }
}

pub(crate) fn scan() -> Result<(Vec<Candidate>, usize), String> {
    let path = dirs_next::data_dir()
        .ok_or("APPDATA")?
        .join("com.krosna.desktop/krosna.db");
    let db = if path.try_exists().map_err(error)? {
        Some(
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(error)?,
        )
    } else {
        None
    };
    let path = dirs_next::data_local_dir()
        .ok_or("LOCALAPPDATA")?
        .join("com.krosna.gpui.native/workspace.sqlite3");
    let native = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(error)?;
    native
        .busy_timeout(Duration::from_millis(100))
        .map_err(error)?;
    Database(native).candidates(db.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_project_restores_split_and_ignores_unknown_tabs(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dunce::canonicalize(dir.path())?;
        std::fs::write(root.join("a.txt"), "example")?;
        let data = serde_json::json!({"projectPath":root,"version":1,"sessions":[
            {"agentId":"codex","id":"first","agentSessionId":"thread-1"}
        ],"workspace":{"layout":{"root":{"type":"split","direction":"vertical","ratio":0.6,"first":{"paneId":"a"},"second":{"paneId":"b"}}},
          "activePaneId":"b","panesById":{"a":{"tabIds":["t"]},"b":{"tabIds":["f","missing"]}},
          "tabsById":{"t":{"kind":"session","resourceId":"first"},"f":{"kind":"file","resourceId":"a.txt"}}}});
        let c = plan(Project::new(root.clone()), &data)?;
        let db = Database::connect(Connection::open_in_memory()?)?;
        db.apply_import(&c)?;
        let m = db.load(&root)?.model;
        assert_eq!(m.panes.len(), 2);
        assert_eq!(
            m.pane(m.active).tab().path.as_ref(),
            Some(&root.join("a.txt"))
        );
        assert!(matches!(
            m.tree,
            Node::Pair {
                axis: crate::layout::Axis::Y,
                ..
            }
        ));
        Ok(())
    }
    #[test]
    fn preview_import_merge_conflict_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dunce::canonicalize(dir.path())?;
        let key = root.to_str().ok_or("unicode")?;
        let source = Connection::open_in_memory()?;
        store::ensure_table(&source)?;
        let db = Database::connect(Connection::open_in_memory()?)?;
        let data = serde_json::json!({"projectPath":key,"version":1,"sessions":[
        {"agentId":"codex","id":"one","agentSessionId":"thread-1","name":"test","pinned":true},
        {"agentId":"codex","id":"two","agentSessionId":"thread-1"},
        {"agentId":"codex","id":"three"}
    ],"workspace":{"layout":{"root":{"type":"pane","paneId":"p"}},"panesById":{"p":{"tabIds":["t","u"]}},"tabsById":{"t":{"kind":"session","resourceId":"one"},"u":{"kind":"session","resourceId":"three"}}}});
        let mut unsupported = data.clone();
        unsupported["version"] = 2.into();
        assert!(plan(Project::new(root.clone()), &unsupported).is_err());
        store::write(&source, key, "bad", 1)?;
        assert_eq!(db.candidates(Some(&source))?.1, 1);
        store::write(&source, key, &data.to_string(), 2)?;
        let c = db.candidates(Some(&source))?.0.remove(0);
        assert_eq!((c.count, c.skipped, c.tabs), (2, 1, 1));
        db.apply_import(&c)?;
        assert!(db.apply_import(&c).is_err());
        let p = db.load(&root)?;
        assert!(p.model.sessions[0].pinned);
        assert!(!p.model.sessions[1].can_auto_resume());
        assert_eq!(plan(p, &data)?.count, 0);
        let undo = db.candidates(None)?.0.remove(0);
        db.apply_import(&undo)?;
        assert!(db.load(&root)?.is_new());
        let mut original = Project::new(root.clone());
        original.model.width = 320.;
        db.save(&mut original)?;
        let merge = plan(original, &data)?;
        assert!(merge.merge);
        assert_eq!(merge.tabs, 0);
        db.apply_import(&merge)?;
        assert_eq!(db.load(&root)?.model.width, 320.);
        db.apply_import(&db.candidates(None)?.0.remove(0))?;
        assert!(db.load(&root)?.model.sessions.is_empty());
        db.apply_import(&plan(db.load(&root)?, &data)?)?;
        let undo = db.candidates(None)?.0.remove(0);
        db.save(&mut db.load(&root)?)?;
        assert!(db.apply_import(&undo).is_err());
        assert_eq!(db.load(&root)?.model.sessions.len(), 2);
        Ok(())
    }
}
