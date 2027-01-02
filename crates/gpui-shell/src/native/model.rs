use super::layout::{Axis, Node, MAX_PANES};
use gpui::SharedString;
use serde::{Deserialize, Serialize};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Clone, Default)]
pub enum Preview {
    #[default]
    Empty,
    GitLog(gpui::Entity<crate::git_log::Log>),
    FileHistory(PathBuf, gpui::Entity<crate::file_history::Page>),
    Revision(String, std::sync::Arc<crate::git::file_history::Content>, bool),
    Loading,
    NativeText,
    Image(crate::documents::picture::Picture),
    Office(SharedString, Option<u64>),
    Media(super::documents::media::Media),
    Word(std::sync::Arc<super::documents::word::Document>),
    Spreadsheet(std::sync::Arc<super::documents::spreadsheet::Workbook>),
    Slides(std::sync::Arc<super::documents::slides::Deck>),
    Text(SharedString),
    Pdf(std::sync::Arc<super::documents::Page>),
    Markdown(SharedString, std::sync::Arc<Vec<super::documents::Block>>, super::status_bar::Stats),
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
    read_text(path, false)
}
pub fn read_text(path: &Path, native: bool) -> io::Result<Preview> {
    let limit = if native && path.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
    {
        2 * 1024 * 1024
    } else { 512 * 1024 };
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Ok(Preview::Unsupported);
    }
    let mut bytes = Vec::new();
    // 仅探测文件头，完整校验和大文件分阶段载入由原生编辑器负责。
    if native && file.metadata()?.len() > limit {
        file.take(65536).read_to_end(&mut bytes)?;
        return Ok(
            if bytes.contains(&0)
                || std::str::from_utf8(&bytes).is_err_and(|e| e.error_len().is_some())
            {
                Preview::Unsupported
            } else {
                Preview::NativeText
            },
        );
    }
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit || bytes.contains(&0) {
        return Ok(Preview::Unsupported);
    }
    Ok(match String::from_utf8(bytes) {
        Ok(s) => Preview::Text(s.into()),
        Err(_) => Preview::Unsupported,
    })
}
#[cfg(test)]
pub fn tree_rows(
    root: &Path,
    expanded: &std::collections::BTreeSet<PathBuf>,
    hidden: bool,
    reveal: Option<&Path>,
) -> io::Result<Vec<(PathBuf, bool)>> {
    Ok(tree_listing(root, expanded, hidden, reveal)?.0)
}
type Listing = (Vec<(PathBuf, bool)>, std::collections::HashSet<PathBuf>);
pub fn tree_listing(
    root: &Path,
    expanded: &std::collections::BTreeSet<PathBuf>,
    hidden: bool,
    reveal: Option<&Path>,
) -> io::Result<Listing> {
    use crate::explorer::core::{list_project_directory_blocking, FileTreeEntryKind};
    let load = |dir: &Path| {
        list_project_directory_blocking(root.display().to_string(), Some(dir.display().to_string()))
            .map(|v| v.entries)
            .map_err(io::Error::other)
    };
    let mut rows = vec![];
    let mut ignored = std::collections::HashSet::new();
    let mut pending = load(root)?;
    pending.reverse();
    while let Some(entry) = pending.pop() {
        let path = PathBuf::from(entry.path);
        if entry.name == ".git"
            || (!hidden
                && entry.name.starts_with('.')
                && !reveal.is_some_and(|p| p.starts_with(&path)))
        {
            continue;
        }
        let dir = entry.kind == FileTreeEntryKind::Directory;
        if dir && expanded.contains(&path) && inside(root, &path).is_ok_and(|safe| safe == path) {
            pending.extend(load(&path)?.into_iter().rev());
        }
        if entry.ignored {
            ignored.insert(path.clone());
        }
        rows.push((path, dir));
    }
    Ok((rows, ignored))
}
#[cfg(test)]
fn list(dir: &Path) -> io::Result<Vec<(PathBuf, bool)>> {
    tree_rows(dir, &Default::default(), true, None)
}
#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Hash, Clone, Copy)]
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
pub fn new_uuid() -> String {
    use std::{
        collections::hash_map::RandomState,
        hash::{BuildHasher, Hasher},
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut h1 = RandomState::new().build_hasher();
    h1.write_u128(now);
    h1.write_u64(seq);
    let mut h2 = RandomState::new().build_hasher();
    h2.write_u64(seq.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    h2.write_u32(std::process::id());
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&h1.finish().to_be_bytes());
    bytes[8..].copy_from_slice(&h2.finish().to_be_bytes());
    // RFC-4122 v4 标识位
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

pub fn valid_session_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    id.len() <= 256
        && first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub titles: crate::session_titles::Titles,
    #[serde(default)]
    pub effort: usize,
    #[serde(default)]
    pub yolo: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_mode: Option<crate::agent_options::PermissionMode>,
    #[serde(default)]
    pub options: crate::agent_options::Options,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub extra_args_raw: String,
    #[serde(default)]
    pub session_uuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_id: Option<String>,
    #[serde(default)]
    pub launched_once: bool,
    pub id: usize,
    pub agent: Agent,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<u64>,
    #[serde(default)]
    pub last_used: u64,
    // 切换标签也会更新 last_used，不能当作最近对话时间。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity_at: Option<u64>,
    pub created_at: u64,
    pub cwd: PathBuf,
}

impl Session {
    pub fn record_activity(&mut self, at: u64) -> bool {
        if at < self.created_at || self.last_activity_at.is_some_and(|last| last >= at) {
            return false;
        }
        self.last_activity_at = Some(at);
        true
    }

    // 自动启动时必须能定位原会话，--continue 可能指向同一目录的其他会话。
    pub fn can_auto_resume(&self) -> bool {
        self.can_resume_memory()
            && (matches!(self.agent, Agent::Claude | Agent::Pi)
                || self.agent_session_id.as_deref().is_some_and(valid_session_id))
    }

    pub fn can_resume_memory(&self) -> bool {
        if self.archived {
            return false;
        }
        self.has_saved_memory()
    }
    pub fn has_saved_memory(&self) -> bool {
        let native = self.agent_session_id.as_deref().filter(|s| valid_session_id(s));
        match self.agent {
            Agent::Claude | Agent::Pi => self.launched_once && valid_session_id(&self.session_uuid),
            Agent::Codex | Agent::OpenCode => native.is_some(),
            Agent::Antigravity | Agent::Qoder | Agent::Grok => native.is_some() || self.launched_once,
            Agent::PowerShell | Agent::Cmd => false,
        }
    }

    pub fn resume_args(&self, resume: bool) -> Vec<String> {
        let native = self
            .agent_session_id
            .as_deref()
            .filter(|s| valid_session_id(s));
        match self.agent {
            Agent::Claude => {
                if valid_session_id(&self.session_uuid) {
                    vec![
                        if resume { "--resume" } else { "--session-id" }.to_owned(),
                        self.session_uuid.clone(),
                    ]
                } else {
                    vec![]
                }
            }
            Agent::Pi => {
                if valid_session_id(&self.session_uuid) {
                    vec!["--session-id".to_owned(), self.session_uuid.clone()]
                } else {
                    vec![]
                }
            }
            Agent::Codex => {
                if resume {
                    native
                        .map(|id| vec!["resume".to_owned(), id.to_owned()])
                        .unwrap_or_default()
                } else {
                    vec![]
                }
            }
            Agent::OpenCode => {
                if resume {
                    native
                        .map(|id| vec!["--session".to_owned(), id.to_owned()])
                        .unwrap_or_default()
                } else {
                    vec![]
                }
            }
            Agent::Antigravity | Agent::Qoder | Agent::Grok => {
                if !resume {
                    vec![]
                } else if let Some(id) = native {
                    vec!["--resume".to_owned(), id.to_owned()]
                } else if self.launched_once {
                    vec!["--continue".to_owned()]
                } else {
                    vec![]
                }
            }
            Agent::PowerShell | Agent::Cmd => vec![],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tab {
    #[serde(default)]
    pub temporary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<super::git::Change>,
    pub session: Option<usize>,
    pub id: usize,
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub preview: Preview,
}
#[derive(Deserialize)]
pub struct Pane {
    pub id: usize,
    #[serde(skip)]
    pub strip: gpui::ScrollHandle,
    pub tabs: Vec<Tab>,
    pub selected: usize,
}
// 日志是临时视图。保存工作区时跳过它，避免重启后留下空白标签。
impl Serialize for Pane {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut pane = serializer.serialize_struct("Pane", 3)?;
        pane.serialize_field("id", &self.id)?;
        let keep = |tab: &Tab| !matches!(tab.preview, Preview::GitLog(_) | Preview::FileHistory(..) | Preview::Revision(..));
        let tabs: Vec<_> = self.tabs.iter().filter(|tab| keep(tab)).collect();
        if tabs.is_empty() {
            pane.serialize_field("tabs", &self.tabs[..self.tabs.len().min(1)])?;
            pane.serialize_field("selected", &0usize)?;
        } else {
            let selected = self.tabs.iter().take(self.selected.saturating_add(1))
                .filter(|tab| keep(tab)).count().saturating_sub(1);
            pane.serialize_field("tabs", &tabs)?;
            pane.serialize_field("selected", &selected)?;
        }
        pane.end()
    }
}
impl Pane {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.selected]
    }
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MarkdownLocation {
    Line(u32),
    Position { line: u32, offset: f32 },
}

#[derive(Serialize, Deserialize)]
pub struct Model {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown_split: Option<f32>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub markdown_locations: std::collections::BTreeMap<PathBuf, MarkdownLocation>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub hidden_status: std::collections::BTreeSet<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub favorite_branches: std::collections::BTreeSet<String>,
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
            markdown_split: None,
            markdown_locations: Default::default(),
            hidden_status: Default::default(),
            favorite_branches: Default::default(),
            sessions: vec![],
            tree: Node::Leaf(1),
            panes: vec![Pane {
                id: 1,
                strip: Default::default(),
                tabs: vec![Tab {
                    temporary: false,
                    diff: None,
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
    pub fn markdown_split_ratio(&self) -> f32 {
        self.markdown_split.filter(|ratio| ratio.is_finite()).unwrap_or(0.5).clamp(0.25, 0.75)
    }

    pub fn pane(&self, id: usize) -> &Pane {
        self.panes.iter().find(|p| p.id == id).expect("live pane")
    }
    pub fn select(&mut self, id: usize, index: usize) {
        self.select_tab(id, index, false);
    }
    pub fn select_tab(&mut self, id: usize, index: usize, keep: bool) {
        if let Some(p) = self
            .panes
            .iter_mut()
            .find(|p| p.id == id && index < p.tabs.len())
        {
            self.active = id;
            p.selected = index;
            if keep {
                p.tabs[index].temporary = false;
            }
            p.strip.scroll_to_item(index);
            if let Some(id) = p.tabs[index].session {
                self.touch_session(id);
            }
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
            pinned: false,
            title: String::new(),
            titles: Default::default(),
            effort: 0,
            yolo: false,
            permission_mode: None,
            options: Default::default(),
            extra_args: Vec::new(),
            extra_args_raw: String::new(),
            session_uuid: new_uuid(),
            agent_session_id: None,
            shell_id: None,
            launched_once: false,
            id,
            agent,
            cwd,
            archived: false,
            archived_at: None,
            last_used: 0,
            last_activity_at: None,
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
        });
        id
    }
    // 对齐 src/lib/sessions.ts 的历史列表。辅助终端注册为 Shell，底部命令独立存储。
    // 工作区仍需通过 session(id) 找到正在运行的普通终端。
    pub fn history_sessions(&self) -> impl DoubleEndedIterator<Item = &Session> {
        self.sessions.iter().filter(|s| match s.agent {
            Agent::PowerShell | Agent::Cmd => false,
            Agent::Claude | Agent::Codex | Agent::Antigravity | Agent::OpenCode
            | Agent::Qoder | Agent::Pi | Agent::Grok => true,
        })
    }

    pub fn sidebar_sessions(&self) -> impl DoubleEndedIterator<Item = &Session> {
        self.history_sessions().filter(|s| !s.archived)
    }
    pub fn session(&self, id: usize) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }
    pub fn touch_session(&mut self, id: usize) {
        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
            s.last_used = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
        }
    }
    pub fn resume(&mut self, id: usize) {
        self.touch_session(id);
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return;
        };
        s.archived = false;
        s.archived_at = None;
        if let Some((pane, index)) = self.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| t.session == Some(id))
                .map(|i| (p.id, i))
        }) {
            self.select(pane, index);
        } else {
            self.insert(None, Some(id), false);
        }
    }
    pub fn remove_archives(&mut self, ids: &std::collections::HashSet<usize>) {
        self.sessions.retain(|s| !s.archived || !ids.contains(&s.id));
    }
    pub fn archive(&mut self, id: usize) -> bool {
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id && !s.archived) else {
            return false;
        };
        s.archived = true;
        s.archived_at = u64::try_from(crate::hook_ingest_core::now_ms()).ok();
        while let Some((pane, index)) = self.panes.iter().find_map(|p| {
            p.tabs
                .iter()
                .position(|t| t.session == Some(id))
                .map(|i| (p.id, i))
        }) {
            self.close(pane, index);
        }
        true
    }
    pub fn open_diff(&mut self, c: super::git::Change) {
        let p = self.pane(self.active);
        if let Some(i) = p.tabs.iter().position(|t| t.diff.as_ref() == Some(&c)) {
            self.select(self.active, i);
            return;
        }
        let empty = matches!(p.tab().preview, Preview::Empty) && p.tab().path.is_none() && p.tab().session.is_none() && p.tab().diff.is_none();
        if !empty {
            self.open(None);
        }
        let p = self
            .panes
            .iter_mut()
            .find(|p| p.id == self.active)
            .expect("active pane");
        p.tabs[p.selected].diff = Some(c);
    }
    pub fn open(&mut self, path: Option<PathBuf>) -> bool {
        self.insert(path, None, false)
    }
    pub fn preview_file(&mut self, path: PathBuf) -> bool {
        self.insert(Some(path), None, true)
    }
    pub fn keep_file(&mut self, path: &Path) -> bool {
        let mut changed = false;
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            if tab.temporary && tab.path.as_deref() == Some(path) {
                tab.temporary = false;
                changed = true;
            }
        }
        changed
    }
    fn insert(&mut self, path: Option<PathBuf>, session: Option<usize>, temporary: bool) -> bool {
        let p = self
            .panes
            .iter_mut()
            .find(|p| p.id == self.active)
            .expect("active pane");
        if path.is_some() {
            if let Some(i) = p.tabs.iter().position(|t| t.path == path) {
                if !temporary {
                    p.tabs[i].temporary = false;
                }
                p.selected = i;
                p.strip.scroll_to_item(i);
                return false;
            }
        }
        let replace = p.tabs.iter().position(|t| temporary && t.temporary);
        if replace.is_none()
            && (session.is_some() || path.is_some())
            && matches!(p.tab().preview, Preview::Empty)
            && p.tab().diff.is_none()
            && p.tab().path.is_none()
            && p.tab().session.is_none()
        {
            p.tabs.remove(p.selected);
        }
        self.serial += 1;
        let tab = Tab {
            temporary,
            diff: None,
            session,
            id: self.serial,
            preview: if path.is_some() {
                Preview::Loading
            } else {
                Preview::Empty
            },
            path,
        };
        // 复用位置，分配新 ID，避免旧编辑器的异步关闭事件误关新文件。
        p.selected = if let Some(i) = replace {
            p.tabs[i] = tab;
            i
        } else {
            p.tabs.push(tab);
            p.tabs.len() - 1
        };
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
            p.tabs[0].temporary = false;
            p.tabs[0].diff = None;
            p.tabs[0].path = None;
            p.tabs[0].preview = Preview::Empty;
        }
    }
    // slot 是移除源标签之前的插入位置，移动过程不关闭会话。
    pub fn move_tab(&mut self, source: usize, tab: usize, target: usize, slot: usize) -> bool {
        let Some(from) = self.panes.iter().position(|p| p.id == source) else {
            return false;
        };
        let Some(index) = self.panes[from].tabs.iter().position(|t| t.id == tab) else {
            return false;
        };
        let Some(to) = self.panes.iter().position(|p| p.id == target && slot <= p.tabs.len()) else {
            return false;
        };
        let slot = slot - usize::from(source == target && index < slot);
        if source == target && index == slot {
            return false;
        }
        let pane = &mut self.panes[from];
        let moved = pane.tabs.remove(index);
        let empty = pane.tabs.is_empty();
        if source != target && !empty {
            if index < pane.selected || pane.selected == pane.tabs.len() {
                pane.selected -= 1;
            }
            pane.strip.scroll_to_item(pane.selected);
        }
        self.panes[to].tabs.insert(slot, moved);
        if empty && source != target {
            self.tree.remove(source);
            self.panes.remove(from);
        }
        self.select_tab(target, slot, true);
        true
    }

    // 右键拆分移动原标签，保留标签 ID 和编辑器状态。快捷键拆分仍可复制视图。
    pub fn move_to_split(&mut self, pane: usize, index: usize, axis: Axis) {
        if self.panes.len() >= MAX_PANES
            || !self
                .panes
                .iter()
                .any(|p| p.id == pane && p.tabs.len() > 1 && index < p.tabs.len())
        {
            return;
        }
        let tab = self.pane(pane).tabs[index].clone();
        self.close(pane, index);
        self.serial += 1;
        self.tree.split(pane, self.serial, axis);
        self.active = self.serial;
        self.panes.push(Pane {
            id: self.serial,
            strip: Default::default(),
            tabs: vec![tab],
            selected: 0,
        });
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
    fn native_preview_delegates_large_text_without_relaxing_other_readers() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("large.txt");
        let mut bytes = vec![b'a'; 512 * 1024];
        bytes[65535..65538].copy_from_slice("中".as_bytes());
        std::fs::write(&path, &bytes)?;
        assert!(matches!(read_text(&path, true)?, Preview::Text(_)));
        bytes.push(b'b');
        std::fs::write(&path, &bytes)?;
        assert!(matches!(read_text(&path, true)?, Preview::NativeText));
        assert!(matches!(read(&path)?, Preview::Unsupported));
        // 头部探测未覆盖的二进制内容仍由完整快照校验拦截。
        bytes.push(0);
        std::fs::write(&path, &bytes)?;
        assert!(krosna_native_editor::Document::open(&path).is_err());
        for bad in [0, 0xff] {
            bytes[13] = bad;
            std::fs::write(&path, &bytes)?;
            assert!(matches!(read_text(&path, true)?, Preview::Unsupported));
        }
        Ok(())
    }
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
    fn browsing_replaces_only_the_preview_in_place() {
        let mut m = Model::default();
        assert!(m.preview_file("one".into()));
        let old = m.pane(1).tab().id;
        for i in 0..100 {
            assert!(m.preview_file(format!("file-{i}").into()));
            assert_eq!(m.pane(1).tabs.len(), 1);
            assert!(m.pane(1).tab().temporary);
        }
        assert_ne!(m.pane(1).tab().id, old);
        m.open(Some("kept".into()));
        assert!(!m.preview_file("kept".into()));
        assert!(!m.pane(1).tab().temporary);
        m.preview_file("next".into());
        assert_eq!(m.pane(1).selected, 0);
        assert_eq!(m.pane(1).tabs.len(), 2);
        assert_eq!(m.pane(1).tabs[1].path.as_deref(), Some(Path::new("kept")));
    }
    #[test]
    fn double_click_and_edit_keep_previews_without_duplicates() {
        let mut m = Model::default();
        m.preview_file("one".into());
        assert!(!m.open(Some("one".into())));
        m.preview_file("two".into());
        m.select_tab(1, 1, true);
        m.preview_file("three".into());
        assert!(m.keep_file(Path::new("three")));
        m.preview_file("four".into());
        assert_eq!(m.pane(1).tabs.len(), 4);
        assert!(m.pane(1).tabs[..3].iter().all(|t| !t.temporary));
        m.split(Axis::Y);
        m.preview_file("five".into());
        assert_eq!(m.pane(m.active).tabs.len(), 1);
        assert_eq!(m.pane(1).tab().path.as_deref(), Some(Path::new("four")));
    }
    #[test]
    fn dragging_a_session_keeps_its_identity_and_other_selection() {
        let mut m = Model::default();
        let session = m.create_session(Agent::Codex, PathBuf::new());
        let tab = m.pane(1).tab().id;
        m.open(Some("one".into()));
        m.open(Some("two".into()));
        m.move_to_split(1, 2, Axis::Y);
        let target = m.active;
        m.select(1, 1);
        assert!(m.move_tab(1, tab, target, 1));
        assert_eq!(m.pane(1).tab().path.as_deref(), Some(Path::new("one")));
        assert_eq!(m.pane(target).tab().id, tab);
        assert_eq!(m.pane(target).tab().session, Some(session));
        assert_eq!(m.sessions.len(), 1);
        assert!(!m.sessions[0].archived);
    }

    #[test]
    fn drag_reorders_moves_and_collapses_the_empty_pane() {
        let mut m = Model::default();
        m.open(Some("one".into()));
        let first = m.pane(1).tab().id;
        m.open(Some("two".into()));
        let second = m.pane(1).tab().id;
        assert!(m.move_tab(1, first, 1, 2));
        assert_eq!(m.pane(1).tabs[0].id, second);
        assert_eq!(m.pane(1).tab().id, first);
        assert!(!m.move_tab(1, first, 1, 1));
        m.move_to_split(1, 1, Axis::X);
        let split = m.active;
        assert!(!m.move_tab(split, first, 999, 0));
        assert!(m.move_tab(split, first, 1, 0));
        assert_eq!(m.active, 1);
        assert_eq!(m.pane(1).tab().id, first);
        assert_eq!(m.pane(1).tabs[1].id, second);
        assert_eq!(m.panes.len(), 1);
        assert_eq!(m.tree.frame(900., 700., None).panes.len(), 1);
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
    pub fn stale(&self, days: u16, now: u64, running: bool) -> bool {
        days > 0
            && !self.pinned
            && !self.archived
            && !running
            && now.saturating_sub(self.last_used.max(self.created_at))
                >= u64::from(days) * 86_400_000
    }
    pub fn display_name(&self) -> String {
        if matches!(self.agent, Agent::PowerShell | Agent::Cmd) {
            if let Some(kind) = self.shell_id.as_deref().and_then(crate::shells::parse_id) {
                return kind.fallback_label();
            }
        }
        self.agent.name().to_owned()
    }
    pub fn label(&self) -> String {
        if let Some(title) = self.display_title() {
            return title.to_owned();
        }
        if self.created_at > 0 {
            if let Some(dt) = chrono::DateTime::from_timestamp_millis(self.created_at as i64) {
                let stamp = dt.with_timezone(&chrono::Local).format("%H:%M:%S");
                return format!("{} {stamp}", self.display_name());
            }
        }
        self.display_name()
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
    let rows = tree_rows(&root, &expanded, false, None)?;
    assert_eq!(rows.len(), 4);
    assert_eq!(
        tree_rows(&root, &expanded, false, Some(&root.join(".hidden/nested")))?.len(),
        5
    );
    assert_eq!(rows[1].0, first.join("nested"));
    expanded.remove(&first);
    let rows = tree_rows(&root, &expanded, true, None)?;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].0, second.join("nested"));
    assert!(!rows
        .iter()
        .any(|(p, _)| p.ends_with(".git") || p.starts_with(&first) && p != &first));
    Ok(())
}

#[test]
fn explorer_sort_matches_desktop() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    for file in ["README.md", "alpha.ts", "Beta.ts"] {
        std::fs::write(dir.path().join(file), "")?;
    }
    std::fs::create_dir(dir.path().join("src"))?;
    let names = list(dir.path())?
        .into_iter()
        .map(|(p, _)| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();
    assert_eq!(names, ["src", "alpha.ts", "Beta.ts", "README.md"]);
    Ok(())
}

#[test]
fn diff_tabs_reuse_and_restore_by_stage() {
    let mut m = Model::default();
    m.open(Some("sample.txt".into()));
    let c = super::git::Change {
        path: "sample.txt".into(),
        code: 'M',
        staged: false,
    };
    m.open_diff(c.clone());
    m.open_diff(super::git::Change {
        staged: true,
        ..c.clone()
    });
    m.open_diff(c.clone());
    assert_eq!(m.pane(1).tabs.len(), 3);
    assert_eq!(m.pane(1).selected, 1);
    let mut restored: Model =
        serde_json::from_str(&serde_json::to_string(&m).expect("serialize")).expect("restore");
    assert_eq!(restored.pane(1).tab().diff, Some(c));
    restored.close(1, 1);
    assert!(restored
        .pane(1)
        .tab()
        .diff
        .as_ref()
        .is_some_and(|c| c.staged));
    restored.close(1, 1);
    assert_eq!(
        restored.pane(1).tab().path.as_deref(),
        Some(Path::new("sample.txt"))
    );
}

#[test]
fn sidebar_hides_archives_until_restored() {
    let mut m = Model::default();
    let id = m.create_session(Agent::Codex, ".".into());
    m.sessions[0].pinned = true;
    assert!(m.archive(id));
    assert!(!m.archive(id));
    assert!(!m.archive(usize::MAX));
    assert!(m.sidebar_sessions().next().is_none());
    assert!(m.history_sessions().any(|s| s.id == id && s.archived));
    let other = m.create_session(Agent::Claude, ".".into());
    assert_eq!(m.sidebar_sessions().map(|s| s.id).collect::<Vec<_>>(), [other]);
    m.resume(id);
    assert_eq!(m.sidebar_sessions().count(), 2);
}

#[test]
fn history_excludes_shell_tabs_and_docks_even_after_restore() {
    let mut m = Model::default();
    let shell = m.create_session(Agent::PowerShell, ".".into());
    m.sessions[0].pinned = true;
    m.sessions[0].title = "Codex".into();
    let cmd = m.register_session(Agent::Cmd, ".".into());
    m.sessions[1].archived = true;
    m.register_session(Agent::PowerShell, ".".into());
    assert!(m.history_sessions().next().is_none());
    assert_eq!(m.pane(1).tab().session, Some(shell));
    for agent in crate::agent_panel::ORDER {
        m.register_session(agent, ".".into());
    }
    m.sessions[3].title = "PowerShell".into();
    m.sessions[3].archived = true;
    let restored: Model =
        serde_json::from_str(&serde_json::to_string(&m).expect("save")).expect("restore");
    assert_eq!(restored.history_sessions().map(|s| s.agent).collect::<Vec<_>>(),
        crate::agent_panel::ORDER);
    assert_eq!(restored.history_sessions().filter(|s| s.archived).count(), 1);
    assert_eq!(restored.pane(1).tab().session, Some(shell));
    assert!(restored.session(cmd).is_some());
}
