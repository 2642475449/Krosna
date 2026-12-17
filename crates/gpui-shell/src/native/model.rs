use super::layout::{Axis, Node, MAX_PANES};
use gpui::SharedString;
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Clone, Default)]
pub enum Preview {
    #[default]
    Empty,
    Loading,
    Text(SharedString),
    Pdf(std::sync::Arc<super::documents::Page>),
    Markdown(SharedString, std::sync::Arc<Vec<super::documents::Block>>),
    Unsupported,
    Error(String),
}
pub fn inside(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let canonical = dunce::canonicalize(path)?;
    if !canonical.starts_with(root) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(canonical)
}
pub fn read(path: &Path) -> io::Result<Preview> {
    const LIMIT: u64 = 512 * 1024;
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(Preview::Unsupported);
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT || bytes.contains(&0) {
        return Ok(Preview::Unsupported);
    }
    Ok(match String::from_utf8(bytes) {
        Ok(s) => Preview::Text(s.into()),
        Err(_) => Preview::Unsupported,
    })
}
pub fn tree_rows(
    root: &Path,
    expanded: &std::collections::BTreeSet<PathBuf>,
    hidden: bool,
) -> io::Result<Vec<(PathBuf, bool)>> {
    let mut rows = vec![];
    let mut pending = list(root)?;
    pending.reverse();
    while let Some((path, dir)) = pending.pop() {
        if path
            .file_name()
            .is_some_and(|f| f == ".git" || (!hidden && f.to_string_lossy().starts_with('.')))
        {
            continue;
        }
        if dir && expanded.contains(&path) {
            if let Ok(entries) = inside(root, &path).and_then(|safe| list(&safe)) {
                pending.extend(entries.into_iter().rev());
            }
        }
        rows.push((path, dir));
    }
    Ok(rows)
}
pub fn list(dir: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    let mut rows = Vec::new();
    for item in dir.read_dir()? {
        let entry = item?;
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_file() {
            rows.push((entry.path(), kind.is_dir()));
        }
    }
    rows.sort_by(|(p, d), (q, e)| e.cmp(d).then_with(|| p.cmp(q)));
    Ok(rows)
}
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
pub enum Agent {
    Codex,
    Claude,
    Antigravity,
    OpenCode,
    Qoder,
    Pi,
    Grok,
    PowerShell,
    Cmd,
}
impl Agent {
    pub const ALL: [Self; 9] = [
        Self::Codex,
        Self::Claude,
        Self::Antigravity,
        Self::OpenCode,
        Self::Qoder,
        Self::Pi,
        Self::Grok,
        Self::PowerShell,
        Self::Cmd,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity CLI",
            Self::OpenCode => "OpenCode",
            Self::Qoder => "Qoder CLI",
            Self::Pi => "Pi",
            Self::Grok => "Grok",
            Self::PowerShell => "PowerShell",
            Self::Cmd => "CMD",
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub effort: usize,
    pub id: usize,
    pub agent: Agent,
    pub archived: bool,
    pub created_at: u64,
    pub cwd: PathBuf,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tab {
    pub session: Option<usize>,
    pub id: usize,
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub preview: Preview,
}
#[derive(Serialize, Deserialize)]
pub struct Pane {
    pub id: usize,
    #[serde(skip)]
    pub strip: gpui::ScrollHandle,
    pub tabs: Vec<Tab>,
    pub selected: usize,
}
impl Pane {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.selected]
    }
}
#[derive(Serialize, Deserialize)]
pub struct Model {
    pub sessions: Vec<Session>,
    pub tree: Node,
    pub panes: Vec<Pane>,
    pub active: usize,
    pub(super) serial: usize,
    pub sidebar: bool,
    pub width: f32,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            sessions: vec![],
            tree: Node::Leaf(1),
            panes: vec![Pane {
                id: 1,
                strip: Default::default(),
                tabs: vec![Tab {
                    id: 1,
                    session: None,
                    path: None,
                    preview: Preview::Empty,
                }],
                selected: 0,
            }],
            active: 1,
            serial: 1,
            sidebar: true,
            width: 248.,
        }
    }
}
impl Model {
    pub fn pane(&self, id: usize) -> &Pane {
        self.panes.iter().find(|p| p.id == id).expect("live pane")
    }
    pub fn select(&mut self, id: usize, index: usize) {
        if let Some(p) = self
            .panes
            .iter_mut()
            .find(|p| p.id == id && index < p.tabs.len())
        {
            self.active = id;
            p.selected = index;
            p.strip.scroll_to_item(index);
        }
    }
    pub fn create_session(&mut self, agent: Agent, cwd: PathBuf) -> usize {
        let id = self.register_session(agent, cwd);
        self.resume(id);
        id
    }
    pub(super) fn register_session(&mut self, agent: Agent, cwd: PathBuf) -> usize {
        self.serial += 1;
        let id = self.serial;
        self.sessions.push(Session {
            title: String::new(),
            effort: 0,
            id,
            agent,
            cwd,
            archived: false,
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        });
        id
    }
    pub fn session(&self, id: usize) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }
    pub fn resume(&mut self, id: usize) {
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        s.archived = false;
        if let Some((pane, index)) = self.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| t.session == Some(id))
                .map(|i| (p.id, i))
        }) {
            self.select(pane, index);
        } else {
            self.insert(None, Some(id));
        }
    }
    pub fn archive(&mut self, id: usize) {
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        s.archived = true;
        while let Some((pane, index)) = self.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| t.session == Some(id))
                .map(|i| (p.id, i))
        }) {
            self.close(pane, index);
        }
    }
    pub fn open(&mut self, path: Option<PathBuf>) -> bool {
        self.insert(path, None)
    }
    fn insert(&mut self, path: Option<PathBuf>, session: Option<usize>) -> bool {
        let p = self
            .panes
            .iter_mut()
            .find(|p| p.id == self.active)
            .expect("active pane");
        if path.is_some() {
            if let Some(i) = p.tabs.iter().position(|t| t.path == path) {
                p.selected = i;
                p.strip.scroll_to_item(i);
                return false;
            }
        }
        if (session.is_some() || path.is_some())
            && p.tab().path.is_none()
            && p.tab().session.is_none()
        {
            p.tabs.remove(p.selected);
        }
        self.serial += 1;
        p.tabs.push(Tab {
            session,
            id: self.serial,
            preview: if path.is_some() {
                Preview::Loading
            } else {
                Preview::Empty
            },
            path,
        });
        p.selected = p.tabs.len() - 1;
        p.strip.scroll_to_item(p.selected);
        true
    }
    pub fn close(&mut self, id: usize, index: usize) {
        let Some(p) = self
            .panes
            .iter_mut()
            .find(|p| p.id == id && index < p.tabs.len())
        else {
            return;
        };
        if p.tabs.len() > 1 {
            p.tabs.remove(index);
            if index < p.selected || p.selected == p.tabs.len() {
                p.selected -= 1;
            }
            p.strip.scroll_to_item(p.selected);
        } else if self.tree.remove(id) {
            self.panes.retain(|p| p.id != id);
            if self.active == id {
                self.active = self.panes[0].id;
            }
        } else {
            p.tabs[0].session = None;
            p.tabs[0].path = None;
            p.tabs[0].preview = Preview::Empty;
        }
    }
    pub fn split(&mut self, axis: Axis) {
        if self.panes.len() >= MAX_PANES {
            return;
        }
        let mut tab = self.pane(self.active).tab().clone();
        self.serial += 1;
        tab.id = self.serial;
        self.tree.split(self.active, self.serial, axis);
        self.active = self.serial;
        self.panes.push(Pane {
            id: self.serial,
            strip: Default::default(),
            tabs: vec![tab],
            selected: 0,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_listing_and_read_only_preview() -> io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let entries = list(root)?;
        assert!(entries.contains(&(root.join("src"), true)));
        let manifest = root.join("Cargo.toml");
        assert!(entries.contains(&(manifest.clone(), false)));
        assert!(matches!(read(&manifest)?,Preview::Text(s) if s.contains("krosna-native")));
        Ok(())
    }
    #[test]
    fn split_tabs_keep_independent_selection() {
        let mut m = Model::default();
        m.open(Some("one".into()));
        m.split(Axis::Y);
        let second = m.active;
        m.open(Some("two".into()));
        m.select(1, 0);
        assert_eq!(m.pane(1).tab().path.as_deref(), Some(Path::new("one")));
        assert_eq!(m.pane(second).selected, 1);
        m.close(second, 0);
        assert_eq!(m.pane(second).tab().path.as_deref(), Some(Path::new("two")));
        assert_eq!(m.active, 1);
    }
    #[test]
    fn close_preserves_selection_and_last_pane() {
        let mut m = Model::default();
        m.open(None);
        m.open(Some("a".into()));
        assert!(!m.open(Some("a".into())));
        m.close(1, 0);
        assert_eq!(m.pane(1).selected, 0);
        for _ in 0..8 {
            m.split(Axis::X);
        }
        assert_eq!(m.panes.len(), MAX_PANES);
        for _ in 0..8 {
            m.close(m.active, 0);
        }
        assert_eq!(m.panes.len(), 1);
        assert!(m.pane(m.active).tab().path.is_none());
    }
}

impl Session {
    pub fn label(&self) -> String {
        if self.title.is_empty() {
            format!("{} · {}", self.agent.name(), self.id)
        } else {
            self.title.clone()
        }
    }
}
pub fn effort(i: usize) -> Option<&'static str> {
    match i {
        1 => Some("low"),
        2 => Some("medium"),
        3 => Some("high"),
        _ => None,
    }
}

#[test]
fn tree_preserves_siblings_and_hides_git_metadata() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = dunce::canonicalize(temp.path())?;
    let first = root.join("a");
    let second = root.join("b");
    for dir in [&first, &second] {
        std::fs::create_dir(dir)?;
        std::fs::write(dir.join("nested"), "")?;
    }
    std::fs::create_dir(root.join(".git"))?;
    std::fs::create_dir(root.join(".hidden"))?;
    let mut expanded = std::collections::BTreeSet::from([first.clone(), second.clone()]);
    let rows = tree_rows(&root, &expanded, false)?;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1].0, first.join("nested"));
    expanded.remove(&first);
    let rows = tree_rows(&root, &expanded, true)?;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].0, second.join("nested"));
    assert!(!rows
        .iter()
        .any(|(p, _)| p.ends_with(".git") || p.starts_with(&first) && p != &first));
    Ok(())
}
