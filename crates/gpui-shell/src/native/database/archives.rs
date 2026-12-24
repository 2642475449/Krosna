use super::{error, store, Database};
use crate::model::{Agent, Session};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub id: usize,
    uuid: String,
    created: u64,
    pub agent: Agent,
    pub archived_at: Option<u64>,
}
impl Identity {
    fn from(s: &Session) -> Self {
        Self {
            id: s.id,
            uuid: s.session_uuid.clone(),
            created: s.created_at,
            agent: s.agent,
            archived_at: s.archived_at,
        }
    }
    pub fn matches(&self, s: &Session) -> bool {
        s.archived && self == &Self::from(s)
    }
}

pub(crate) struct Entry {
    pub identity: Identity,
    pub name: String,
    pub cwd: PathBuf,
    pub memory: bool,
}
impl Entry {
    pub fn from(s: &Session) -> Self {
        Self {
            identity: Identity::from(s),
            name: s.label(),
            cwd: s.cwd.clone(),
            memory: s.has_saved_memory(),
        }
    }
}
#[derive(Default)]
pub(crate) struct Catalog {
    pub projects: Vec<(PathBuf, Vec<Entry>)>,
    pub skipped: usize,
}
#[derive(serde::Deserialize)]
struct Workspace {
    root: PathBuf,
    model: Sessions,
}
#[derive(serde::Deserialize)]
struct Sessions {
    sessions: Vec<Session>,
}

impl Database {
    pub(crate) fn archive_file(&self) -> Option<PathBuf> {
        self.0.path().filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}
impl Catalog {
    pub fn scan(path: &Path, cancelled: &std::sync::atomic::AtomicBool) -> Result<Self, String> {
        let db =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(error)?;
        db.busy_timeout(std::time::Duration::from_millis(200))
            .map_err(error)?;
        let mut result = Self::default();
        // 只读取会话字段。逐个释放快照与读锁，避免阻塞工作窗口的延迟保存。
        let paths = db
            .prepare("SELECT project_path FROM workspace_recovery")
            .map_err(error)?
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        for path in paths {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Some((json, _)) = store::read(&db, &path).map_err(error)? else {
                result.skipped += 1;
                continue;
            };
            let Ok(workspace) = serde_json::from_str::<Workspace>(&json) else {
                result.skipped += 1;
                continue;
            };
            if workspace.root != Path::new(&path) || !workspace.root.is_absolute() {
                result.skipped += 1;
                continue;
            }
            let rows: Vec<_> = workspace
                .model
                .sessions
                .iter()
                .filter(|s| s.archived && !matches!(s.agent, Agent::Cmd | Agent::PowerShell))
                .map(Entry::from)
                .collect();
            if !rows.is_empty() {
                result.projects.push((workspace.root, rows));
            }
        }
        Ok(result)
    }
}

#[test]
fn archive_catalog_is_scoped_and_preserves_legacy_records() {
    let dir = tempfile::tempdir().expect("tmp");
    let file = dir.path().join("workspace.sqlite3");
    let db = Database::connect(Connection::open(&file).expect("sqlite")).expect("db");
    for name in ["old", "new"] {
        let mut project = super::Project::new(dir.path().join(name));
        let m = &mut project.model;
        let id = m.create_session(Agent::Codex, project.root.clone());
        m.archive(id);
        if name == "old" {
            m.sessions[0].archived_at = None;
        }
        let shell = m.create_session(Agent::Cmd, project.root.clone());
        m.archive(shell);
        m.create_session(Agent::Claude, project.root.clone());
        db.save(&mut project).expect("save");
    }
    db.0.execute("INSERT INTO workspace_recovery(project_path,payload_json,updated_at_ms) VALUES('bad','{',0)",[]).expect("broken record");
    let mut catalog = Catalog::scan(&file, &false.into()).expect("catalog");
    assert_eq!(catalog.skipped, 1);
    assert!(Catalog::scan(&file, &true.into())
        .expect("cancel")
        .projects
        .is_empty());
    catalog.projects.sort_by_key(|p| p.0.clone());
    assert_eq!(catalog.projects.len(), 2);
    let (root, rows) = &catalog.projects[0];
    assert_eq!(rows.len(), 1);
    let key = &rows[0].identity;
    assert!(key.archived_at.is_some());
    assert!(catalog.projects[1].1[0].identity.archived_at.is_none());
    let mut p = db.load(root).expect("load");
    assert!(key.matches(&p.model.sessions[0]));
    assert!(!key.matches(
        &db.load(&catalog.projects[1].0)
            .expect("other")
            .model
            .sessions[0]
    ));
    p.model.resume(key.id);
    assert!(!key.matches(&p.model.sessions[0]));
    assert_eq!(p.model.sessions[0].archived_at, None);
}
