use super::{
    file_icons,
    input::Input,
    shell::symbol,
    ui::{self, tokens},
    Panel, Workbench,
};
use gpui::{
    div, prelude::*, px, Context, Div, Entity, FontWeight, HighlightStyle, MouseButton,
    MouseMoveEvent, ScrollHandle, StyledText, Window,
};
use ignore::{gitignore::GitignoreBuilder, WalkBuilder};
use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MAX_DEFAULT_RECENT_ITEMS: usize = 10;
const MAX_VISIBLE_ROWS: usize = 10;
const MAX_SEARCH_RESULTS: usize = 200;
const MAX_AUX_RESULTS: usize = 80;
const RESULT_SETTLE_MS: u64 = 140;
const SLOW_LOADING_MS: u64 = 200;
const ROW_HEIGHT: f32 = 30.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FindTarget {
    Workspace,
    Auxiliary,
}

#[derive(Clone, Debug)]
struct MatchIndices {
    name: Vec<usize>,
    path: Vec<usize>,
}

impl MatchIndices {
    fn empty() -> Self {
        Self {
            name: Vec::new(),
            path: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Hit {
    path: PathBuf,
    name: String,
    parent: String,
    folder: bool,
    matches: MatchIndices,
}

type Hits = Vec<Hit>;

const IGNORED_DIRECTORIES: &[&str] = &[
    ".git",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    "coverage",
    "__pycache__",
    ".cache",
    ".pnpm-store",
];

fn normalize_slashes(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn is_windows_abs(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'/'
}

fn path_key(path: &Path) -> String {
    let normalized = normalize_slashes(path);
    if is_windows_abs(&normalized) {
        normalized.to_lowercase()
    } else {
        normalized
    }
}

fn relative_from_root(root: &Path, path: &Path) -> Option<String> {
    let norm_root = normalize_slashes(root);
    let norm_path = normalize_slashes(path);
    let prefix = if norm_root == "/" {
        "/".to_owned()
    } else {
        format!("{norm_root}/")
    };
    let case_insensitive = is_windows_abs(&prefix);
    if norm_path.len() == norm_root.len() {
        let same = if case_insensitive {
            norm_path.eq_ignore_ascii_case(&norm_root)
        } else {
            norm_path == norm_root
        };
        if same {
            return Some(String::new());
        }
    }
    if norm_path.len() > prefix.len() {
        let head = norm_path.get(..prefix.len())?;
        let matches = if case_insensitive {
            head.eq_ignore_ascii_case(&prefix)
        } else {
            head == prefix
        };
        if matches {
            return Some(norm_path[prefix.len()..].to_owned());
        }
    }
    None
}

fn normalize_relative(root: &Path, path: &Path) -> String {
    relative_from_root(root, path).unwrap_or_else(|| normalize_slashes(path))
}

fn split_parent_name(relative: &str) -> (String, String) {
    match relative.rsplit_once('/') {
        Some((parent, name)) => (parent.to_owned(), name.to_owned()),
        None => (String::new(), relative.to_owned()),
    }
}

fn fold(ch: char) -> char {
    if ch.is_ascii() {
        ch.to_ascii_lowercase()
    } else {
        ch.to_lowercase().next().unwrap_or(ch)
    }
}

fn boundary_bonus(chars: &[char], index: usize) -> i64 {
    if index == 0 {
        return 10;
    }
    let previous = chars[index - 1];
    let current = chars[index];
    if matches!(previous, '/' | '-' | '_' | '.' | ' ')
        || (previous.is_lowercase() && current.is_uppercase())
        || (previous.is_alphabetic() && current.is_ascii_digit())
    {
        8
    } else {
        0
    }
}

struct Alignment {
    position: usize,
    cost: i64,
    previous: usize,
}

#[derive(Default)]
pub(super) struct EntryMatcher {
    chars: Vec<char>,
    folded: Vec<char>,
    alignment: Vec<Alignment>,
}

impl EntryMatcher {
    pub(super) fn label_tier(&mut self, value: &str, word: &str) -> Option<u8> {
        let keyword: Vec<_> = word.chars().map(fold).collect();
        if keyword.is_empty() {
            return Some(0);
        }
        self.match_text(value, &keyword).map(|(tier, _, _)| tier)
    }

    fn match_text(&mut self, value: &str, keyword: &[char]) -> Option<(u8, i64, Vec<usize>)> {
        self.chars.clear();
        self.chars.extend(value.chars());
        let chars = &self.chars;
        if keyword.len() > chars.len() {
            return None;
        }
        self.folded.clear();
        self.folded.extend(chars.iter().copied().map(fold));
        let folded = &self.folded;
        let width = keyword.len();
        if folded.starts_with(keyword) {
            let tier = u8::from(folded.len() != width);
            return Some((tier, (folded.len() - width) as i64, (0..width).collect()));
        }
        if let Some((cost, start)) = folded
            .windows(width)
            .enumerate()
            .filter(|(_, window)| *window == keyword)
            .map(|(start, _)| (start as i64 - boundary_bonus(chars, start), start))
            .min()
        {
            return Some((2, cost, (start..start + width).collect()));
        }
        let mut matched = 0;
        for &ch in folded {
            if ch == keyword[matched] {
                matched += 1;
                if matched == width {
                    break;
                }
            }
        }
        if matched < width {
            return None;
        }
        let (cost, indices) = fuzzy_alignment(chars, folded, keyword, &mut self.alignment)?;
        Some((3, cost, indices))
    }
}

fn fuzzy_alignment(
    chars: &[char],
    folded: &[char],
    keyword: &[char],
    states: &mut Vec<Alignment>,
) -> Option<(i64, Vec<usize>)> {
    states.clear();
    let mut previous = 0..0;
    for (prefix, &expected) in keyword.iter().enumerate() {
        let row_start = states.len();
        let mut cursor = previous.start;
        let mut best_gap: Option<(i64, usize)> = None;
        for (position, _) in folded.iter().enumerate().filter(|(_, ch)| **ch == expected) {
            let bonus = boundary_bonus(chars, position);
            if prefix == 0 {
                states.push(Alignment {
                    position,
                    cost: position as i64 - bonus,
                    previous: 0,
                });
                continue;
            }
            while cursor < previous.end && states[cursor].position + 1 < position {
                let prior = &states[cursor];
                let gap = (prior.cost - prior.position as i64, cursor);
                best_gap = best_gap.into_iter().chain([gap]).min();
                cursor += 1;
            }
            let adjacent = (cursor < previous.end && states[cursor].position + 1 == position)
                .then(|| (states[cursor].cost - 5, cursor));
            let gap = best_gap.map(|(cost, prior)| (cost + position as i64 - 1, prior));
            if let Some((cost, previous)) = adjacent.into_iter().chain(gap).min() {
                states.push(Alignment {
                    position,
                    cost: cost - bonus,
                    previous,
                });
            }
        }
        previous = row_start..states.len();
    }
    let mut index = previous.min_by_key(|&state| states[state].cost)?;
    let cost = states[index].cost;
    let mut indices = vec![0; keyword.len()];
    for position in indices.iter_mut().rev() {
        let state = &states[index];
        *position = state.position;
        index = state.previous;
    }
    Some((cost, indices))
}

fn match_entry(
    matcher: &mut EntryMatcher,
    name: &str,
    relative: &str,
    parent: &str,
    keyword: &[char],
) -> Option<(u8, i64, MatchIndices)> {
    if let Some((tier, cost, indices)) = matcher.match_text(name, keyword) {
        return Some((
            tier,
            cost,
            MatchIndices {
                name: indices,
                path: Vec::new(),
            },
        ));
    }
    let (tier, cost, indices) = matcher.match_text(relative, keyword)?;
    let name_start = if parent.is_empty() {
        0
    } else {
        parent.chars().count() + 1
    };
    let mut result = MatchIndices::empty();
    for index in indices {
        if index >= name_start {
            result.name.push(index - name_start);
        } else if index < name_start.saturating_sub(1) {
            result.path.push(index);
        }
    }
    Some((tier + 4, cost, result))
}

struct RankedHit {
    score: (u8, i64, usize, bool),
    name_key: String,
    relative_key: String,
    hit: Hit,
}

fn search_paths(
    root: &Path,
    hidden: bool,
    excludes: &str,
    raw_query: &str,
    target: FindTarget,
    line: Option<usize>,
    token: &AtomicBool,
) -> Result<(Hits, usize), String> {
    let mut rows = Vec::new();
    let mut total = 0;
    if token.load(Ordering::Relaxed) {
        return Ok((rows, total));
    }
    let trimmed = raw_query.trim();
    let rel_query = relative_from_root(root, Path::new(trimmed))
        .unwrap_or_else(|| trimmed.to_owned());
    let keyword: Vec<char> = rel_query
        .chars()
        .map(|ch| if ch == '\\' { '/' } else { fold(ch) })
        .collect();
    if keyword.is_empty() {
        return Ok((rows, total));
    }
    let mut exclude_builder = GitignoreBuilder::new(root);
    for glob in excludes
        .split([',', ';'])
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        exclude_builder.add_line(None, glob).map_err(|e| e.to_string())?;
    }
    let exclude_matcher = exclude_builder.build().map_err(|e| e.to_string())?;
    let mut gitignore_builder = GitignoreBuilder::new(root);
    let _ = gitignore_builder.add(root.join(".gitignore"));
    let _ = gitignore_builder.add(root.join(".git/info/exclude"));
    let gitignore_matcher = gitignore_builder.build().ok();
    let walker = WalkBuilder::new(root)
        .hidden(!hidden)
        .git_ignore(false)
        .follow_links(false)
        .require_git(false)
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            if exclude_matcher
                .matched(e.path(), e.file_type().is_some_and(|t| t.is_dir()))
                .is_ignore()
            {
                return false;
            }
            !e.file_name().to_str().is_some_and(is_ignored_dir_name)
        })
        .build();
    let aux = target == FindTarget::Auxiliary;
    let limit = if aux {
        MAX_AUX_RESULTS
    } else {
        MAX_SEARCH_RESULTS
    };
    let mut matcher = EntryMatcher::default();
    let mut ranked: Vec<RankedHit> = Vec::new();
    let mut consider = |path: PathBuf, relative: &str, folder: bool, ignored: bool| {
        let (parent, name) = split_parent_name(relative);
        let Some((tier, cost, matches)) =
            match_entry(&mut matcher, &name, relative, &parent, &keyword)
        else {
            return;
        };
        total += 1;
        let depth = relative.matches('/').count();
        // 对齐旧版 entry_search.rs：Git 忽略条目保留可见但增加 12 分罚分靠后排序。
        let score = (tier, cost + if ignored { 12 } else { 0 }, depth, folder);
        if ranked.len() == limit && ranked.last().is_some_and(|row| row.score < score) {
            return;
        }
        let candidate = RankedHit {
            score,
            name_key: name.to_lowercase(),
            relative_key: relative.to_lowercase(),
            hit: Hit {
                path,
                name,
                parent,
                folder,
                matches,
            },
        };
        let pos = ranked.partition_point(|row| {
            row.score
                .cmp(&candidate.score)
                .then_with(|| row.name_key.cmp(&candidate.name_key))
                .then_with(|| row.relative_key.cmp(&candidate.relative_key))
                .is_le()
        });
        if pos < limit {
            ranked.insert(pos, candidate);
            ranked.truncate(limit);
        }
    };
    for entry in walker {
        if token.load(Ordering::Relaxed) {
            return Ok((Vec::new(), 0));
        }
        let Ok(entry) = entry else { continue };
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        let folder = kind.is_dir();
        if !(kind.is_file() || folder && !aux && line.is_none()) {
            continue;
        }
        let path = entry.path();
        let ignored = gitignore_matcher
            .as_ref()
            .is_some_and(|m| m.matched_path_or_any_parents(path, folder).is_ignore());
        let relative = normalize_relative(root, path);
        consider(path.to_owned(), &relative, folder, ignored);
    }
    rows = ranked.into_iter().map(|r| r.hit).collect();
    Ok((rows, total))
}

fn char_indices_to_byte_ranges(text: &str, indices: &[usize]) -> Vec<Range<usize>> {
    if indices.is_empty() {
        return Vec::new();
    }
    let char_bounds: Vec<(usize, usize)> = text
        .char_indices()
        .map(|(byte, ch)| (byte, byte + ch.len_utf8()))
        .collect();
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < indices.len() {
        let Some(&(start, mut end)) = char_bounds.get(indices[i]) else {
            i += 1;
            continue;
        };
        while i + 1 < indices.len() && indices[i + 1] == indices[i] + 1 {
            i += 1;
            if let Some(&(_, next_end)) = char_bounds.get(indices[i]) {
                end = next_end;
            }
        }
        ranges.push(start..end);
        i += 1;
    }
    ranges
}

fn highlighted_text(text: &str, indices: &[usize], accent: gpui::Rgba) -> StyledText {
    let ranges = char_indices_to_byte_ranges(text, indices);
    let style = HighlightStyle {
        color: Some(accent.into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    StyledText::new(text.to_owned()).with_highlights(ranges.into_iter().map(|r| (r, style)))
}

fn is_under_root(root: &Path, path: &Path) -> bool {
    relative_from_root(root, path).is_some_and(|rel| !rel.is_empty())
}

fn is_ignored_dir_name(name: &str) -> bool {
    IGNORED_DIRECTORIES.contains(&name)
}

fn is_under_ignored_dir(root: &Path, path: &Path) -> bool {
    let Some(rel) = relative_from_root(root, path) else {
        return true;
    };
    rel.split('/').any(is_ignored_dir_name)
}

fn root_fallback_entries(root: &Path, ignored: &HashSet<PathBuf>) -> Vec<(PathBuf, bool)> {
    let Ok(read_dir) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let ignored_keys: HashSet<String> = ignored.iter().map(|p| path_key(p)).collect();
    let mut entries: Vec<(PathBuf, bool, bool, String)> = Vec::new();
    for entry in read_dir.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_ignored_dir_name(&name) {
            continue;
        }
        let folder = file_type.is_dir();
        if !file_type.is_file() && !folder {
            continue;
        }
        let is_ignored = ignored_keys.contains(&path_key(&path));
        entries.push((path, folder, is_ignored, name.to_lowercase()));
    }
    // 对齐旧版回退排序：非忽略文件优先 → 忽略文件 → 目录，再按文件名排序。
    entries.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
    });
    entries
        .into_iter()
        .map(|(path, folder, _, _)| (path, folder))
        .collect()
}

fn build_default_hits(
    root: &Path,
    recent_files: Vec<PathBuf>,
    git_changes: &[(String, char)],
    fallback_entries: &[(PathBuf, bool)],
    limit: usize,
) -> Hits {
    if limit == 0 {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    let mut push_hit = |path: PathBuf, folder: bool| -> bool {
        if !is_under_root(root, &path) || is_under_ignored_dir(root, &path) {
            return false;
        }
        if !seen.insert(path_key(&path)) {
            return false;
        }
        let relative = normalize_relative(root, &path);
        let (parent, name) = split_parent_name(&relative);
        hits.push(Hit {
            path,
            name,
            parent,
            folder,
            matches: MatchIndices::empty(),
        });
        hits.len() >= limit
    };
    // 1. 已持久化最近打开文件（含当前已打开的文件标签兜底）
    for path in recent_files {
        if push_hit(path, false) {
            return hits;
        }
    }
    // 2. 当前 Git 变更文件（跳过已删除文件）
    for (rel, code) in git_changes {
        if *code == 'D' {
            continue;
        }
        let full = root.join(rel);
        if full.is_file() && push_hit(full, false) {
            return hits;
        }
    }
    // 3. 项目根目录回退条目补满 10 条
    for (path, folder) in fallback_entries {
        if push_hit(path.clone(), *folder) {
            return hits;
        }
    }
    hits
}

pub(super) struct QuickFind {
    pub view: FindView,
    cancel: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(super) struct FindView {
    pub input: Entity<Input>,
    target: FindTarget,
    line: Option<usize>,
    error: Option<String>,
    query: String,
    results: Arc<Hits>,
    total: usize,
    selected: usize,
    pending: bool,
    slow: bool,
    recent_failed: bool,
    queued_nav: isize,
    last_pointer: Option<(f32, f32)>,
    scroll: ScrollHandle,
}

impl std::ops::Deref for QuickFind {
    type Target = FindView;
    fn deref(&self) -> &FindView {
        &self.view
    }
}

impl std::ops::DerefMut for QuickFind {
    fn deref_mut(&mut self) -> &mut FindView {
        &mut self.view
    }
}

impl FindView {
    pub(super) fn workspace(&self) -> bool {
        self.target == FindTarget::Workspace
    }
}

impl Drop for QuickFind {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn split_query(input: &str) -> (&str, Option<usize>) {
    let query = input.trim();
    if let Some((raw_keyword, suffix)) = query.rsplit_once(':') {
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            let keyword = raw_keyword.trim_end();
            if let Ok(line) = suffix.parse::<usize>() {
                if !keyword.is_empty() && line >= 1 {
                    return (keyword, Some(line));
                }
            }
        }
    }
    (query, None)
}

impl Workbench {
    pub(super) fn record_recent_file(&mut self, path: &Path) {
        if self.standalone
            || !is_under_root(&self.project.root, path)
            || is_under_ignored_dir(&self.project.root, path)
        {
            return;
        }
        if let Err(err) = self.database.record_recent_file(&self.project.root, path) {
            eprintln!("record recent file: {err}");
        }
    }

    fn recent_quick_paths(&self) -> (Vec<PathBuf>, bool) {
        let mut seen = HashSet::new();
        let mut paths = Vec::new();
        let mut failed = false;
        match self.database.load_recent_files(&self.project.root) {
            Ok(saved) => {
                for p in saved {
                    if is_under_root(&self.project.root, &p)
                        && !is_under_ignored_dir(&self.project.root, &p)
                        && seen.insert(path_key(&p))
                    {
                        paths.push(p);
                    }
                }
            }
            Err(_) => failed = true,
        }
        for p in self
            .project
            .model
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().rev())
            .filter_map(|t| t.path.clone())
        {
            if is_under_root(&self.project.root, &p)
                && !is_under_ignored_dir(&self.project.root, &p)
                && seen.insert(path_key(&p))
            {
                paths.push(p);
            }
        }
        (paths, failed)
    }

    fn git_quick_changes(&self) -> Vec<(String, char)> {
        self.tools
            .git
            .as_ref()
            .filter(|s| s.root == self.project.root)
            .map(|s| {
                s.changes
                    .iter()
                    .map(|c| (c.path.clone(), c.code))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn default_quick_hits(&self, recent_paths: Vec<PathBuf>) -> Hits {
        let git_changes = self.git_quick_changes();
        let fallback = root_fallback_entries(&self.project.root, &self.chrome.ignored);
        build_default_hits(
            &self.project.root,
            recent_paths,
            &git_changes,
            &fallback,
            MAX_DEFAULT_RECENT_ITEMS,
        )
    }

    fn validate_recents(&mut self, target: FindTarget, token: Arc<AtomicBool>, cx: &mut Context<Self>) {
        let epoch = self.epoch;
        let root = self.project.root.clone();
        let (candidates, failed) = self.recent_quick_paths();
        if candidates.is_empty() {
            if failed {
                if let Some(q) = &mut self.chrome.quick {
                    if q.target == target && Arc::ptr_eq(&token, &q.cancel) && q.query.trim().is_empty() {
                        q.recent_failed = true;
                        cx.notify();
                    }
                }
            }
            return;
        }
        let base = root.clone();
        let cancel = token.clone();
        let task = cx.background_spawn(async move {
            let mut valid = Vec::new();
            let mut rejected = Vec::new();
            for path in candidates {
                if cancel.load(Ordering::Relaxed) {
                    return (Vec::new(), Vec::new());
                }
                if is_under_root(&base, &path)
                    && !is_under_ignored_dir(&base, &path)
                    && path.is_file()
                {
                    valid.push(path);
                } else {
                    rejected.push(path);
                }
            }
            (valid, rejected)
        });
        cx.spawn(async move |this, cx| {
            let (valid, rejected) = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.epoch != epoch || this.project.root != root {
                    return;
                }
                if !rejected.is_empty() {
                    let _ = this.database.remove_recent_files(&root, &rejected);
                }
                let hits = this.default_quick_hits(valid);
                let Some(q) = &mut this.chrome.quick else {
                    return;
                };
                if q.target != target || !Arc::ptr_eq(&token, &q.cancel) || !q.query.trim().is_empty() {
                    return;
                }
                let prev_key = q.results.get(q.selected).map(|h| path_key(&h.path));
                let unchanged = q.results.len() == hits.len()
                    && q.results
                        .iter()
                        .zip(hits.iter())
                        .all(|(a, b)| path_key(&a.path) == path_key(&b.path) && a.folder == b.folder);
                if unchanged && q.recent_failed == failed {
                    return;
                }
                q.selected = prev_key
                    .and_then(|key| hits.iter().position(|h| path_key(&h.path) == key))
                    .unwrap_or(0);
                q.total = hits.len();
                q.results = Arc::new(hits);
                q.pending = false;
                q.slow = false;
                q.recent_failed = failed;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn quick_open(&mut self, cx: &mut Context<Self>) {
        self.open_find(FindTarget::Workspace, cx);
    }

    pub(crate) fn open_aux_file_picker(&mut self, cx: &mut Context<Self>) {
        self.open_find(FindTarget::Auxiliary, cx);
    }

    fn open_find(&mut self, target: FindTarget, cx: &mut Context<Self>) {
        self.chrome.menu = None;
        let aux = target == FindTarget::Auxiliary;
        if self
            .chrome
            .quick
            .as_ref()
            .is_some_and(|q| q.target == target)
        {
            return;
        }
        let input = cx.new(|cx| {
            let mut field = Input::new(self.theme, "", cx);
            field.borderless = true;
            field.pad_x = Some(0.);
            field.height = Some(if aux { 40. } else { 44. });
            field.font_size = 14.;
            field.placeholder = if aux {
                self.aux_label("filePlaceholder")
            } else {
                self.t("quickSearchPlaceholder")
            };
            field
        });
        cx.observe(&input, move |this, field, cx| {
            let Some(q) = this.chrome.quick.as_mut() else {
                return;
            };
            let query = field.read(cx).text();
            if field != q.input || query == q.query {
                return;
            }
            q.query = query.clone();
            q.queued_nav = 0;
            q.last_pointer = None;
            q.error = None;
            q.recent_failed = false;
            q.cancel.store(true, Ordering::Relaxed);
            q.cancel = Default::default();
            let token = q.cancel.clone();
            let (raw, line) = if aux {
                (query.trim(), None)
            } else {
                split_query(&query)
            };
            q.line = line;
            if raw.is_empty() {
                q.pending = false;
                q.slow = false;
                q.selected = 0;
                q.scroll = ScrollHandle::new();
                if aux {
                    q.results = Arc::default();
                    q.total = 0;
                } else {
                    let (paths, failed) = this.recent_quick_paths();
                    let hits = this.default_quick_hits(paths);
                    if let Some(q) = &mut this.chrome.quick {
                        q.total = hits.len();
                        q.results = Arc::new(hits);
                        q.recent_failed = failed;
                    }
                    this.validate_recents(target, token, cx);
                }
                cx.notify();
                return;
            }
            // 保留上一帧结果避免打字期间高度闪动；超过 200ms 再切换加载环。
            q.pending = true;
            q.slow = false;
            cx.notify();

            let epoch = this.epoch;
            let root = this.project.root.clone();
            let base = root.clone();
            let hidden = this.project.preferences.hidden;
            let excludes = this.project.preferences.search_excludes.clone();
            let raw_owned = raw.to_owned();
            let delay = cx
                .background_executor()
                .timer(Duration::from_millis(75));
            let slow_timer = cx
                .background_executor()
                .timer(Duration::from_millis(SLOW_LOADING_MS));
            let started = Instant::now();
            let slow_token = token.clone();
            cx.spawn(async move |this, cx| {
                slow_timer.await;
                let _ = this.update(cx, |this, cx| {
                    let Some(q) = &mut this.chrome.quick else {
                        return;
                    };
                    if q.pending && Arc::ptr_eq(&slow_token, &q.cancel) {
                        q.slow = true;
                        cx.notify();
                    }
                });
            })
            .detach();
            let cancel = token.clone();
            let task = cx.background_spawn(async move {
                delay.await;
                search_paths(&base, hidden, &excludes, &raw_owned, target, line, &cancel)
            });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                // 与旧版一致：settle 窗口从输入时刻并行计算，仅补足剩余防闪烁时间。
                if result.is_ok() {
                    let settle = Duration::from_millis(RESULT_SETTLE_MS);
                    let elapsed = started.elapsed();
                    if elapsed < settle {
                        cx.background_executor().timer(settle - elapsed).await;
                    }
                }
                let _ = this.update(cx, |this, cx| {
                    if this.epoch != epoch || this.project.root != root {
                        return;
                    }
                    let Some(q) = &mut this.chrome.quick else {
                        return;
                    };
                    if q.target != target || !Arc::ptr_eq(&token, &q.cancel) {
                        return;
                    }
                    q.pending = false;
                    q.slow = false;
                    q.scroll = ScrollHandle::new();
                    match result {
                        Ok((rows, total)) => {
                            let len = rows.len();
                            q.results = Arc::new(rows);
                            q.total = total;
                            if len == 0 {
                                q.selected = 0;
                            } else {
                                let offset = q.queued_nav;
                                let len_i = len as isize;
                                q.selected = ((offset % len_i) + len_i) as usize % len;
                                q.scroll.scroll_to_item(q.selected);
                            }
                            q.queued_nav = 0;
                        }
                        Err(e) => {
                            q.results = Arc::default();
                            q.total = 0;
                            q.selected = 0;
                            q.queued_nav = 0;
                            q.error = Some(e);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        })
        .detach();
        let (initial_hits, recent_failed) = if aux {
            (Vec::new(), false)
        } else {
            let (paths, failed) = self.recent_quick_paths();
            (self.default_quick_hits(paths), failed)
        };
        let total = initial_hits.len();
        let token = Arc::new(AtomicBool::new(false));
        self.chrome.quick = Some(QuickFind {
            view: FindView {
                input,
                target,
                error: None,
                line: None,
                results: Arc::new(initial_hits),
                total,
                query: String::new(),
                pending: false,
                slow: false,
                recent_failed,
                queued_nav: 0,
                last_pointer: None,
                selected: 0,
                scroll: ScrollHandle::new(),
            },
            cancel: token.clone(),
        });
        if !aux {
            self.validate_recents(target, token, cx);
        }
        cx.notify();
    }

    pub(super) fn quick_key(
        &mut self,
        key: &str,
        shift: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(q) = &mut self.chrome.quick else {
            return false;
        };
        if q.input.read(cx).composing() {
            return false;
        }
        let count = q.results.len();
        match key {
            "escape" => self.chrome.quick = None,
            "up" | "down" | "tab" => {
                let offset: isize = if key == "up" || (key == "tab" && shift) {
                    -1
                } else {
                    1
                };
                if q.pending {
                    q.queued_nav += offset;
                } else if count > 0 {
                    let next = (q.selected as isize + offset).rem_euclid(count as isize) as usize;
                    q.selected = next;
                    q.scroll.scroll_to_item(next);
                }
            }
            "enter" if !q.pending => self.choose_result(w, cx),
            "enter" => {}
            _ => return false,
        }
        cx.notify();
        true
    }

    fn choose_result(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = &self.chrome.quick else { return };
        if q.pending
            || q.error.is_some()
            || q.input.read(cx).composing()
            || q.query != q.input.read(cx).text()
        {
            return;
        }
        if !q.workspace() {
            let path = q.results.get(q.selected).map(|r| r.path.clone());
            self.chrome.quick = None;
            if let Some(path) = path {
                self.open_aux_file_path(path, true, cx);
            }
            cx.notify();
            return;
        }
        let Some(hit) = q.results.get(q.selected).cloned() else {
            return;
        };
        let line = q.line;
        self.chrome.quick = None;
        self.tools.page = None;
        if hit.folder {
            self.panel = Panel::Files;
            self.project.model.sidebar = true;
            self.navigate(hit.path, cx);
            self.changed(cx);
        } else if let Some(n) = line {
            self.edit(hit.path, n, w, cx)
        } else {
            self.file(hit.path, cx)
        }
    }

    pub(super) fn find_modal(
        &self,
        q: &FindView,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let aux = !q.workspace();
        let max_list_h = if aux {
            (height * 0.52).min(340.)
        } else {
            (height * 0.58).min(MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT + 10.)
        }
        .max(120.);
        let empty = q.results.is_empty();
        let match_color = ui::mix_color(t.text, t.accent, 0.85);
        let mut list = ui::col()
            .id("quick-rows")
            .track_scroll(&q.scroll)
            .max_h(px(max_list_h))
            .overflow_y_scroll()
            .when(empty, |d| d.min_h(px(60.)))
            .when(!empty, |d| d.p(px(5.)))
            .on_hover(cx.listener(|this, hovered, _, _| {
                if !hovered {
                    if let Some(q) = &mut this.chrome.quick {
                        q.last_pointer = None;
                    }
                }
            }));
        if empty {
            let status_key = if q.error.is_some() {
                "quickSearchIndexUnavailable"
            } else if q.pending {
                "loading"
            } else if !q.query.trim().is_empty() {
                "quickSearchEmpty"
            } else if q.recent_failed {
                "quickSearchRecentUnavailable"
            } else {
                "quickSearchRecentEmpty"
            };
            list = list.child(
                div()
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(
                        q.error
                            .as_ref()
                            .map(|e| format!("{} {e}", self.t("quickSearchIndexUnavailable")))
                            .unwrap_or_else(|| {
                                if aux && !q.pending {
                                    self.aux_label(if q.query.trim().is_empty() {
                                        "fileHint"
                                    } else {
                                        "noFiles"
                                    })
                                } else {
                                    self.t(status_key)
                                }
                            }),
                    ),
            );
        } else {
            for (i, hit) in q.results.iter().enumerate() {
                let hover = q.results.clone();
                let click = hover.clone();
                let active = i == q.selected;
                let has_parent = !hit.parent.is_empty();
                let full_rel = if has_parent {
                    format!("{}/{}", hit.parent, hit.name)
                } else {
                    hit.name.clone()
                };
                let name_el = if hit.matches.name.is_empty() {
                    div().child(hit.name.clone())
                } else {
                    div().child(highlighted_text(&hit.name, &hit.matches.name, match_color))
                };
                let row_el = div()
                    .id(("hit-quick", i))
                    .tooltip(crate::shell::tip(full_rel, t))
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(ROW_HEIGHT))
                    .px(px(9.))
                    .gap_2()
                    .rounded(px(tokens::RADIUS_CONTROL))
                    .when(active, |d| d.bg(t.hover))
                    .when(q.pending, |d| d.cursor_default())
                    .when(!q.pending, |d| d.cursor_pointer())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_none()
                            .w(px(18.))
                            .child(file_icons::quick_icon(&hit.path, hit.folder, t)),
                    )
                    .child(
                        name_el
                            .min_w_0()
                            .text_size(px(tokens::TEXT_BODY))
                            .text_color(t.text)
                            .truncate()
                            .when(has_parent, |d| d.flex_shrink_0().max_w(gpui::relative(0.72)))
                            .when(!has_parent, |d| d.flex_1()),
                    )
                    .when(has_parent, |d| {
                        let parent_el = if hit.matches.path.is_empty() {
                            div().child(hit.parent.clone())
                        } else {
                            div().child(highlighted_text(&hit.parent, &hit.matches.path, match_color))
                        };
                        d.child(
                            parent_el
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(super::style::CODE)
                                .text_size(px(tokens::TEXT_MICRO))
                                .text_color(t.muted),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        let Some(q) = &mut this.chrome.quick else {
                            return;
                        };
                        if q.pending || !Arc::ptr_eq(&hover, &q.results) {
                            return;
                        }
                        let pos = (f32::from(e.position.x), f32::from(e.position.y));
                        if q.last_pointer == Some(pos) {
                            return;
                        }
                        q.last_pointer = Some(pos);
                        if q.selected != i {
                            q.selected = i;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let Some(q) = &mut this.chrome.quick else {
                            return;
                        };
                        if q.pending || !Arc::ptr_eq(&click, &q.results) {
                            return;
                        }
                        q.selected = i;
                        this.choose_result(w, cx);
                    }));
                list = list.child(row_el);
            }
        }
        let box_width = (if aux { 520f32 } else { 760f32 }).min((width - 32.).max(240.));
        let count = q.results.len();
        let position = if count == 0 { 0 } else { q.selected + 1 };
        let show_count = !q.pending || count > 0;
        let count_text = if show_count {
            format!("{position} / {count}")
        } else {
            String::new()
        };
        let truncated = q.total > count;
        let divider = ui::mix_color(t.border, t.accent, 0.55);
        let prefix = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .w(px(18.))
            .text_color(t.muted)
            .child(if q.slow && q.pending {
                ui::rotating_icon(
                    gpui::svg()
                        .data(include_bytes!("voice/loading.svg").as_slice())
                        .size(px(14.))
                        .text_color(t.muted),
                )
                .into_any_element()
            } else {
                symbol("search", 14.).into_any_element()
            });
        let modal = ui::modal_shell(t, box_width)
            .left(px((width - box_width) * 0.5))
            .top(px(if aux {
                (height * 0.14).min(120.)
            } else {
                (height * 0.12).min(112.)
            }));
        let modal = if aux {
            modal
                .child(
                    ui::modal_header(t)
                        .px(px(14.))
                        .h(px(42.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(tokens::TEXT_TITLE))
                                .text_color(t.text)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.aux_label("openFile")),
                        )
                        .child(
                            ui::icon_button(
                                t,
                                "aux-picker-close",
                                ui::ControlSize::IconSm,
                                symbol("close", 14.),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chrome.quick = None;
                                cx.notify();
                            })),
                        ),
                )
                .child(
                    ui::row()
                        .px(px(14.))
                        .border_b_1()
                        .border_color(t.card_border)
                        .gap_2()
                        .child(prefix)
                        .child(div().flex_1().min_w_0().child(q.input.clone())),
                )
        } else {
            modal.child(
                ui::modal_header(t)
                    .px(px(14.))
                    .h(px(44.))
                    .gap_2()
                    .border_color(divider)
                    .child(prefix)
                    .child(div().flex_1().min_w_0().child(q.input.clone()))
                    .child(
                        ui::mono(t, count_text)
                            .text_right()
                            .min_w(px(44.))
                            .flex_none(),
                    ),
            )
        };
        let mut modal = modal.child(list);
        if truncated {
            modal = modal.child(
                div()
                    .px(px(14.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(t.card_border)
                    .rounded_b(px(tokens::RADIUS_DIALOG - 1.))
                    .bg(t.app)
                    .text_size(px(tokens::TEXT_LABEL))
                    .text_color(t.muted)
                    .child(
                        self.t("quickSearchLimit")
                            .replace("{{shown}}", &count.to_string())
                            .replace("{{total}}", &q.total.to_string()),
                    ),
            );
        }
        root.child(ui::modal_backdrop().on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.chrome.quick = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(ui::motion::dialog(modal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_line_suffix_like_legacy_parser() {
        assert_eq!(split_query("src/中文.rs:12"), ("src/中文.rs", Some(12)));
        assert_eq!(split_query("src/a.rs :12"), ("src/a.rs", Some(12)));
        assert_eq!(split_query("lib.rs"), ("lib.rs", None));
        assert_eq!(split_query(":12"), (":12", None));
        assert_eq!(split_query("foo:0"), ("foo:0", None));
        assert_eq!(split_query("foo:bar"), ("foo:bar", None));
    }

    #[test]
    fn fuzzy_ranks_name_before_path_and_returns_exact_highlights() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        for rel in [
            "src/TitleBarQuickSearch.tsx",
            "src/hello_world/pixelPetHeroFrames.ts",
            "docs/frame-cache.md",
            "src/frame-core.rs",
            "public/nested/frame/other.txt",
        ] {
            let full = root.join(rel);
            std::fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
            std::fs::write(full, "").expect("write");
        }
        let cancel = AtomicBool::new(false);
        let (abbr, _) = search_paths(root, false, "", "tbqs", FindTarget::Workspace, None, &cancel)
            .expect("search");
        assert_eq!(abbr[0].name, "TitleBarQuickSearch.tsx");
        assert_eq!(abbr[0].parent, "src");
        assert!(!abbr[0].matches.name.is_empty());

        let (camel, _) = search_paths(root, false, "", "pphf", FindTarget::Workspace, None, &cancel)
            .expect("camel");
        assert_eq!(camel[0].name, "pixelPetHeroFrames.ts");
        assert_eq!(camel[0].matches.name, vec![0, 5, 8, 12]);

        let (ranked, _) =
            search_paths(root, false, "", "frame-", FindTarget::Workspace, None, &cancel)
                .expect("frame-");
        assert_eq!(ranked[0].name, "frame-core.rs");
        assert_eq!(ranked[1].name, "frame-cache.md");
        assert_eq!(ranked[0].matches.name, vec![0, 1, 2, 3, 4, 5]);
        assert!(ranked[0].matches.path.is_empty());
    }

    #[test]
    fn windows_path_variants_and_gitignored_penalty_behave_like_legacy() {
        let root = Path::new(r"E:\Repo\App");
        let lower_slash = Path::new("e:/repo/app/src/Main.rs");
        assert!(is_under_root(root, lower_slash));
        assert_eq!(normalize_relative(root, lower_slash), "src/Main.rs");
        assert_eq!(path_key(root), "e:/repo/app");

        let tmp = tempfile::tempdir().expect("tempdir");
        let repo = tmp.path();
        std::fs::write(repo.join(".gitignore"), "ignored-item.rs\n").expect("gitignore");
        std::fs::write(repo.join("normal-item.rs"), "").expect("normal");
        std::fs::write(repo.join("ignored-item.rs"), "").expect("ignored");
        let cancel = AtomicBool::new(false);
        let (rows, total) = search_paths(
            repo,
            false,
            "",
            "item.rs",
            FindTarget::Workspace,
            None,
            &cancel,
        )
        .expect("search");
        assert_eq!(total, 2);
        assert_eq!(rows[0].name, "normal-item.rs");
        assert_eq!(rows[1].name, "ignored-item.rs");
    }

    #[test]
    fn default_hits_fill_up_to_ten_with_recent_git_and_root_fallback() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        for rel in [
            "src/recent.ts",
            "src/changed.ts",
            "src/deleted.ts",
            "README.md",
            "package.json",
            "ignored.log",
            "Cargo.toml",
            "a.txt",
            "b.txt",
            "c.txt",
            "d.txt",
            "e.txt",
            "f.txt",
        ] {
            let full = root.join(rel);
            std::fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
            std::fs::write(full, "").expect("write");
        }
        std::fs::create_dir_all(root.join("src")).expect("mkdir");
        std::fs::create_dir_all(root.join("node_modules")).expect("mkdir");
        let mut ignored = HashSet::new();
        ignored.insert(root.join("ignored.log"));
        let fallback = root_fallback_entries(root, &ignored);
        let hits = build_default_hits(
            root,
            vec![root.join("src/recent.ts")],
            &[
                ("src/changed.ts".into(), 'M'),
                ("src/deleted.ts".into(), 'D'),
                ("src/recent.ts".into(), 'M'),
            ],
            &fallback,
            MAX_DEFAULT_RECENT_ITEMS,
        );
        assert_eq!(hits.len(), 10);
        assert_eq!(hits[0].name, "recent.ts");
        assert_eq!(hits[1].name, "changed.ts");
        assert!(!hits.iter().any(|h| h.name == "deleted.ts"));
        assert!(!hits.iter().any(|h| h.name == "node_modules"));
        assert_eq!(hits[2].name, "a.txt");
    }

    #[test]
    fn byte_ranges_handle_unicode_and_merge_contiguous_indices() {
        let text = "中文Abc";
        assert_eq!(char_indices_to_byte_ranges(text, &[0, 1, 3]), vec![0..6, 7..8]);
    }

    #[test]
    fn search_limits_targets_and_cancellation() -> Result<(), String> {
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let root = tmp.path();
        for i in 0..220 {
            std::fs::write(root.join(format!("Hit{i}.rs")), "").map_err(|e| e.to_string())?;
        }
        std::fs::create_dir(root.join("hit-dir")).map_err(|e| e.to_string())?;
        let cancel = AtomicBool::new(false);
        let find = |target, line| search_paths(root, false, "", "hit", target, line, &cancel);
        let (rows, total) = find(FindTarget::Workspace, None)?;
        assert_eq!((rows.len(), total), (MAX_SEARCH_RESULTS, 221));
        assert_eq!(find(FindTarget::Workspace, Some(1))?.1, 220);
        let (rows, total) = find(FindTarget::Auxiliary, None)?;
        assert_eq!((rows.len(), total), (MAX_AUX_RESULTS, 220));
        assert!(rows.iter().all(|row| !row.folder));
        assert_eq!(
            search_paths(
                root,
                false,
                "*.rs",
                "hit",
                FindTarget::Workspace,
                None,
                &cancel
            )?
            .1,
            1
        );
        assert!(search_paths(
            root,
            false,
            "{",
            "hit",
            FindTarget::Workspace,
            None,
            &cancel
        )
        .is_err());
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(find(FindTarget::Workspace, None)?.1, 0);
        Ok(())
    }
}
