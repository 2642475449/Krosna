//! 原生编辑区与网页使用同一工作区坐标系。仅从进程内宿主注册，不暴露为 IPC。
pub mod git;
use git::{GitWidgetFrame, GraphRow};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{Manager, WebviewWindow, Window, WindowEvent};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetParent, GetWindowThreadProcessId},
};

#[derive(Default)]
pub(crate) struct Surfaces(Mutex<HashMap<isize, Host>>);

struct Host {
    hwnd: isize,
    frame: SurfaceFrame,
    publish: Box<dyn Fn(SurfaceFrame) + Send + Sync>,
}

// 两条通道各自替换快照。队列只保留最新状态，丢帧时不会丢失另一通道的更新。
#[derive(Clone, Default)]
pub struct SurfaceFrame {
    pub chrome: Arc<ChromeFrame>,
    pub terminals: Arc<TerminalFrame>,
}

// 紧凑的单元格序列，列号和跨度以终端网格为准，不能用 UTF-8 字节数推算。
#[derive(serde::Deserialize)]
pub struct CellRun(
    pub u16, // 首列
    pub u16, // 列数
    pub u32, // 前景 RGBA
    pub u32, // 背景 RGBA
    pub u16, // 字形和光标样式
    pub u32, // 下划线 RGBA
    pub String,
);

#[derive(serde::Deserialize)]
pub struct TerminalGrid {
    pub rect: [i32; 4],
    pub cols: u16,
    pub rows: Vec<Vec<CellRun>>,
    pub font: u16,
    pub background: u32,
    pub foreground: u32,
    pub preedit: Option<(u16, u16, String)>,
    pub alternate: bool,
    pub scrolled: bool,
    pub selected: bool,
}

#[derive(serde::Deserialize, Default)]
pub struct TerminalFrame {
    pub width: i32,
    pub height: i32,
    pub generation: u32,
    pub grids: Vec<TerminalGrid>,
    pub voice: Option<[i32; 4]>,
}

impl TerminalFrame {
    fn valid(&self) -> bool {
        let inside = |[x, y, w, h]: [i32; 4]| {
            w > 0
                && h > 0
                && x >= 0
                && y >= 0
                && w <= self.width
                && h <= self.height
                && x <= self.width - w
                && y <= self.height - h
        };
        if !(1..=32768).contains(&self.width)
            || !(1..=32768).contains(&self.height)
            || self.grids.len() > 16
            || self.voice.is_some_and(|r| !inside(r))
        {
            return false;
        }
        let mut cells = 0;
        let mut bytes = 0;
        for grid in &self.grids {
            if !inside(grid.rect)
                || !(1..=512).contains(&grid.font)
                || !(1..=4096).contains(&grid.cols)
                || !(1..=1024).contains(&grid.rows.len())
                || grid.preedit.as_ref().is_some_and(|(x, y, text)| {
                    *x >= grid.cols
                        || *y as usize >= grid.rows.len()
                        || text.len() > 4096
                        || text.contains(['\n', '\r'])
                })
            {
                return false;
            }
            cells += grid.cols as usize * grid.rows.len();
            if cells > 262144 {
                return false;
            }
            for row in &grid.rows {
                let mut end = 0;
                for CellRun(x, span, _, _, _, _, text) in row {
                    bytes += text.len();
                    if *x < end
                        || *span == 0
                        || *span > grid.cols
                        || *x > grid.cols - *span
                        || bytes > 2 * 1024 * 1024
                        || text.len() > 16384
                        || text.contains(['\n', '\r'])
                    {
                        return false;
                    }
                    end = x + span;
                }
            }
        }
        true
    }
}

// 仅接受控件状态。网页不能指定原生按钮的命中区域或窗口操作。
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Sessions,
    Project,
    Git,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Rail {
    pub active: Section,
    pub changes: u8,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Pet {
    pub visible: bool,
    pub rows: Vec<String>,
    pub palette: std::collections::BTreeMap<char, u32>,
}

impl Pet {
    fn valid(&self) -> bool {
        let cols = self.rows.first().map_or(0, String::len);
        (1..=64).contains(&cols)
            && self.rows.len() <= 64
            && self
                .rows
                .iter()
                .all(|line| line.len() == cols && line.is_ascii())
            && (1..=95).contains(&self.palette.len())
            && self.palette.values().all(|&rgb| rgb <= 0xffffff)
    }
}

#[derive(serde::Deserialize, Clone, Copy, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChromeTheme {
    pub app: u32,
    pub header: u32,
    pub card: u32,
    pub border: u32,
    pub side_border: u32,
    pub text: u32,
    pub secondary: u32,
    pub hover: u32,
    pub active: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub close_hover: u32,
    pub close_pressed: u32,
    pub close_text: u32,
}

#[derive(serde::Deserialize, Clone, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Controls {
    pub scale_milli: u32,
    pub theme: ChromeTheme,
    pub maximized: Option<bool>,
    pub rail: Option<Rail>,
    pub pet: Option<Pet>,
}

impl Controls {
    fn valid(&self, frame: &ChromeFrame) -> bool {
        if !(500..=6000).contains(&self.scale_milli) {
            return false;
        }
        let scale = self.scale_milli as f32 / 1000.;
        let has = |kind| frame.regions.iter().any(|r| r.kind == kind);
        frame.width as f32 >= 600. * scale
            && frame.height as f32 >= 320. * scale
            && (self.maximized.is_none() || has(RegionKind::Title))
            && self
                .rail
                .as_ref()
                .is_none_or(|rail| has(RegionKind::Rail) && rail.changes <= 100)
            && self
                .pet
                .as_ref()
                .is_none_or(|pet| has(RegionKind::Status) && pet.valid())
    }
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SceneItem {
    pub rect: [i32; 4],
    pub clip: [i32; 4],
    pub color: u32,
    pub radius: i32,
    pub font: i32,
    pub weight: i32,
    pub italic: bool,
    pub text: String,
    pub icon: String,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Title,
    Status,
    Rail,
    Sidebar,
    Tabs,
    EditorToolbar,
    DiffToolbar,
}

#[derive(serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SidebarTheme {
    pub divider: u32,
    pub on_primary: u32,
    pub text: u32,
    pub muted: u32,
    pub subtle: u32,
    pub hover: u32,
    pub active: u32,
    pub accent: u32,
    pub yellow: u32,
    pub green: u32,
    pub danger: u32,
    pub card: u32,
    pub border: u32,
    pub radius: u8,
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GitTone {
    Added,
    Modified,
    Deleted,
    Conflicted,
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Feedback {
    Running,
    Starting,
    Waiting,
    Permission,
    Completed,
    Error,
}

#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TabTool {
    Settings,
    Tasks,
    Market,
    History,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SidebarRow {
    Graph(Box<GraphRow>),
    Git {
        name: String,
        parent: String,
        old: Option<String>,
        change: char,
        added: Option<String>,
        removed: Option<String>,
        disabled: bool,
        staged: bool,
        selected: bool,
        icon: String,
        tint: u32,
    },
    Tab {
        name: String,
        extension: Option<String>,
        agent: Option<String>,
        icon: Option<String>,
        tint: Option<u32>,
        tool: Option<TabTool>,
        active: bool,
        preview: bool,
        file: bool,
        dirty: bool,
        close: bool,
        hot: bool,
        status: Option<Feedback>,
    },
    File {
        name: String,
        depth: u16,
        directory: bool,
        expanded: bool,
        selected: bool,
        active: bool,
        excluded: bool,
        ignored: bool,
        cut: bool,
        before: bool,
        after: bool,
        icon: String,
        tint: u32,
        tone: Option<GitTone>,
        badge: Option<String>,
    },
    Session {
        name: String,
        active: bool,
        agent: String,
        time: String,
        status: Option<Feedback>,
    },
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SidebarInput {
    pub route: u32,
    pub view: u32,
    pub top: i32,
    pub limit: i32,
    pub ack: u32,
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SidebarList {
    pub input: Option<SidebarInput>,
    pub clip: [i32; 4],
    pub origin: [i32; 2],
    pub width: i32,
    pub scale_milli: u32,
    pub row_height: u8,
    // 水平列表仅传可见标签的公共边界，首尾允许越过裁剪区。
    #[serde(default)]
    pub columns: Vec<i32>,
    pub alpha: u8,
    pub focused: bool,
    pub hovered: Option<u16>,
    pub theme: SidebarTheme,
    // 指针悬停的会话临时交给原有操作栏绘制，空槽保留其位置。
    pub rows: Vec<Option<SidebarRow>>,
}

impl SidebarList {
    fn valid(&self, [x, y, w, h]: [i32; 4], bytes: &mut usize) -> bool {
        let [left, top, width, height] = self.clip;
        let [ox, oy] = self.origin;
        if !bounded(self.clip)
            || width == 0
            || height == 0
            || left < x
            || top < y
            || left + width > x + w
            || top + height > y + h
            || !(1..=32768).contains(&self.width)
            || !(-32768..=32768).contains(&ox)
            || !(-512..=32768).contains(&oy)
            || !(500..=6000).contains(&self.scale_milli)
            || !matches!(self.row_height, 22 | 24 | 28 | 36 | 48)
            || self.rows.is_empty()
            || self.rows.len() > 512
            || self.input.as_ref().is_some_and(|input| {
                input.route == 0
                    || input.view == 0
                    || !(0..=200_000_000).contains(&input.limit)
                    || !(0..=input.limit).contains(&input.top)
            })
            || self
                .hovered
                .is_some_and(|index| index as usize >= self.rows.len())
        {
            return false;
        }
        if self.row_height == 36 {
            if self.input.is_some()
                || self.columns.len() != self.rows.len() + 1
                || self.columns.iter().any(|x| !(-32768..=65536).contains(x))
                || self
                    .columns
                    .windows(2)
                    .any(|pair| pair[0] >= pair[1] || pair[1] - pair[0] > 32768)
            {
                return false;
            }
        } else if !self.columns.is_empty() {
            return false;
        }
        self.rows.iter().all(|row| {
            let Some(row) = row else {
                return self.row_height == 48;
            };
            let (name, extra) = match row {
                SidebarRow::Graph(graph) => {
                    if self.row_height != 22 {
                        return false;
                    }
                    let Some(size) = graph.extra_bytes() else {
                        return false;
                    };
                    (&graph.name, size)
                }
                SidebarRow::Git {
                    name,
                    parent,
                    old,
                    icon,
                    added,
                    removed,
                    change,
                    ..
                } => {
                    if self.row_height != 28
                        || icon.len() > 65536
                        || parent.len() > 16384
                        || old.as_ref().is_some_and(|s| s.len() > 16384)
                        || !matches!(change, 'M' | 'A' | 'D' | 'U' | 'R' | 'T' | 'C')
                        || [added, removed].into_iter().flatten().any(|s| s.len() > 24)
                    {
                        return false;
                    }
                    (
                        name,
                        icon.len()
                            + parent.len()
                            + [old, added, removed]
                                .into_iter()
                                .flatten()
                                .map(String::len)
                                .sum::<usize>(),
                    )
                }
                SidebarRow::Tab {
                    name,
                    extension,
                    agent,
                    icon,
                    ..
                } => {
                    if self.row_height != 36
                        || icon.as_ref().is_some_and(|s| s.len() > 65536)
                        || agent.as_ref().is_some_and(|s| s.len() > 64)
                        || extension.as_ref().is_some_and(|s| s.len() > 64)
                    {
                        return false;
                    }
                    (
                        name,
                        [extension, agent, icon]
                            .into_iter()
                            .flatten()
                            .map(String::len)
                            .sum::<usize>(),
                    )
                }
                SidebarRow::File {
                    name,
                    depth,
                    icon,
                    badge,
                    ..
                } => {
                    if self.row_height != 24
                        || *depth > 1024
                        || icon.len() > 65536
                        || badge.as_ref().is_some_and(|value| value.len() > 12)
                    {
                        return false;
                    }
                    (name, icon.len() + badge.as_ref().map_or(0, String::len))
                }
                SidebarRow::Session {
                    name, agent, time, ..
                } => {
                    if self.row_height != 48 || agent.len() > 64 || time.len() > 256 {
                        return false;
                    }
                    (name, agent.len() + time.len())
                }
            };
            *bytes += name.len() + extra;
            name.len() <= 16384 && *bytes <= 4 * 1024 * 1024
        })
    }
}

#[derive(serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub kind: RegionKind,
    pub rect: [i32; 4],
    pub items: Vec<SceneItem>,
    #[serde(default)]
    pub lists: Vec<SidebarList>,
    #[serde(default)]
    pub widgets: Vec<GitWidgetFrame>,
}

fn bounded([x, y, w, h]: [i32; 4]) -> bool {
    (-65536..=65536).contains(&x)
        && (-65536..=65536).contains(&y)
        && (0..=131072).contains(&w)
        && (0..=131072).contains(&h)
}

#[derive(serde::Deserialize, Clone, Default, Debug, PartialEq, Eq)]
pub struct ChromeFrame {
    pub width: i32,
    pub height: i32,
    pub controls: Option<Controls>,
    pub generation: u32,
    pub regions: Vec<Region>,
}

impl ChromeFrame {
    fn valid(&self) -> bool {
        let mut count = 0usize;
        let mut bytes = 0usize;
        self.regions.len() <= 40
            && self.regions.iter().all(|region| {
                let [x, y, w, h] = region.rect;
                count += region.items.len();
                bounded(region.rect)
                    && w > 0
                    && h > 0
                    && x >= 0
                    && y >= 0
                    && x + w <= self.width
                    && y + h <= self.height
                    && count <= 8192
                    && (region.widgets.is_empty()
                        || (region.kind == RegionKind::Sidebar
                            && region.widgets.len() <= 4
                            && region
                                .widgets
                                .iter()
                                .all(|widget| widget.valid(region.rect, &mut bytes))))
                    && (region.lists.is_empty()
                        || (matches!(region.kind, RegionKind::Sidebar | RegionKind::Tabs)
                            && region.lists.len() <= 3
                            && region.lists.iter().all(|list| {
                                (region.kind == RegionKind::Tabs) == (list.row_height == 36)
                                    && list.valid(region.rect, &mut bytes)
                            })))
                    && region.items.iter().all(|item| {
                        bytes += item.icon.len() + item.text.len();
                        bounded(item.rect)
                            && bounded(item.clip)
                            && (0..=512).contains(&item.font)
                            && (0..=1000).contains(&item.weight)
                            && (0..=65536).contains(&item.radius)
                            && item.text.len() <= 16384
                            && item.icon.len() <= 65536
                            && bytes <= 4 * 1024 * 1024
                    })
            })
            && (1..=32768).contains(&self.width)
            && (1..=32768).contains(&self.height)
            && self
                .controls
                .as_ref()
                .is_none_or(|controls| controls.valid(self))
    }
}

pub(crate) fn publish(window: &WebviewWindow, frame: ChromeFrame) -> Result<bool, String> {
    let accepted = frame.valid();
    update(window, move |current| {
        current.chrome = Arc::new(if accepted {
            frame
        } else {
            ChromeFrame::default()
        });
        accepted
    })
}

pub(crate) fn publish_terminals(
    window: &WebviewWindow,
    frame: TerminalFrame,
) -> Result<bool, String> {
    let accepted = frame.valid();
    update(window, move |current| {
        current.terminals = Arc::new(if accepted {
            frame
        } else {
            TerminalFrame::default()
        });
        accepted
    })
}

fn update(
    window: &WebviewWindow,
    replace: impl FnOnce(&mut SurfaceFrame) -> bool,
) -> Result<bool, String> {
    let Some(surfaces) = window.try_state::<Surfaces>() else {
        return Ok(false);
    };
    let root = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let mut hosts = surfaces.0.lock();
    let Some(host) = hosts.get_mut(&root).filter(|h| valid(root, h.hwnd)) else {
        return Ok(false);
    };
    let accepted = replace(&mut host.frame);
    (host.publish)(host.frame.clone());
    if !accepted {
        return Err("Invalid workspace frame".into());
    }
    Ok(true)
}

fn valid(root: isize, surface: isize) -> bool {
    let hwnd = HWND(surface as _);
    let mut process = 0;
    // 只接受本进程当前顶层窗口的直接子窗口，防止 HWND 复用。
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process)) != 0
            && process == std::process::id()
            && GetParent(hwnd).is_ok_and(|parent| parent.0 as isize == root)
    }
}

pub fn register(
    window: &Window,
    surface: isize,
    publish: impl Fn(SurfaceFrame) + Send + Sync + 'static,
) -> Result<(), String> {
    let root = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    if !valid(root, surface) {
        return Err("Invalid workspace surface".into());
    }
    let app = window.app_handle().clone();
    let surfaces = app
        .try_state::<Surfaces>()
        .ok_or("Missing workspace host")?;
    surfaces.0.lock().insert(
        root,
        Host {
            hwnd: surface,
            frame: SurfaceFrame::default(),
            publish: Box::new(publish),
        },
    );
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            app.state::<Surfaces>().0.lock().remove(&root);
        }
    });
    Ok(())
}

pub(crate) fn parent(window: &WebviewWindow) -> Result<isize, String> {
    let root = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    let surface = window
        .try_state::<Surfaces>()
        .and_then(|s| s.0.lock().get(&root).map(|h| h.hwnd));
    Ok(surface.filter(|&h| valid(root, h)).unwrap_or(root))
}

#[test]
fn terminal_frames_require_bounded_non_overlapping_cells() {
    let mut frame = TerminalFrame {
        width: 801,
        height: 601,
        generation: 1,
        voice: None,
        grids: vec![TerminalGrid {
            rect: [10, 20, 791, 581],
            cols: 4,
            font: 14,
            background: 0,
            foreground: 0,
            rows: vec![vec![
                CellRun(0, 2, 0, 0, 64, 0, "你".into()),
                CellRun(2, 2, 0, 0, 64, 0, "好".into()),
            ]],
            preedit: Some((1, 0, "ni".into())),
            alternate: true,
            selected: false,
            scrolled: false,
        }],
    };
    assert!(frame.valid());
    frame.grids[0].rows[0][1].0 = 1;
    assert!(!frame.valid());
    frame.grids[0].rows[0][1].0 = u16::MAX;
    assert!(!frame.valid());
    frame.grids[0].rows[0][1].0 = 2;
    frame.grids[0].rows[0][0].6 = "a\nb".into();
    assert!(!frame.valid());
    frame.grids[0].rows[0][0].6.clear();
    frame.grids[0].preedit = Some((0, 1, "a".into()));
    assert!(!frame.valid());
    frame.grids[0].preedit = None;
    frame.grids[0].rect[2] = i32::MAX;
    assert!(!frame.valid());
}

#[test]
fn missing_child_cannot_replace_a_workspace_window() {
    assert!(!valid(0, 0));
}

#[test]
fn controls_require_visible_regions_and_bounded_state() {
    let mut frame = ChromeFrame {
        width: 1024,
        height: 700,
        generation: 1,
        controls: Some(Controls {
            scale_milli: 1000,
            maximized: Some(false),
            ..Default::default()
        }),
        regions: vec![],
    };
    assert!(!frame.valid());
    frame.regions.push(Region {
        kind: RegionKind::Title,
        rect: [0, 0, 1024, 40],
        items: vec![],
        lists: vec![],
        widgets: vec![],
    });
    assert!(frame.valid());
    if let Some(controls) = frame.controls.as_mut() {
        controls.scale_milli = u32::MAX;
    }
    assert!(!frame.valid());
    frame.controls = None;
    assert!(frame.valid());
    frame.width = i32::MAX;
    assert!(!frame.valid());
}

#[test]
fn controls_reject_unbounded_or_malformed_pet_pixels() {
    let mut pet = Pet {
        visible: false,
        rows: vec![".a".into(), "aa".into()],
        palette: [('a', 0x123456)].into(),
    };
    assert!(pet.valid());
    pet.rows.push("a".into());
    assert!(!pet.valid());
    pet.rows = vec!["a".repeat(65)];
    assert!(!pet.valid());
    pet.rows = vec!["a".into(); 65];
    assert!(!pet.valid());
    pet.rows = vec!["a".into()];
    pet.palette.insert('a', 0x1000000);
    assert!(!pet.valid());
}

#[test]
fn scene_rejects_invalid_geometry_and_unbounded_resources() {
    let rect = [10, 40, 120, 34];
    let mut frame = ChromeFrame {
        width: 800,
        height: 600,
        generation: 1,
        controls: None,
        regions: vec![Region {
            kind: RegionKind::Tabs,
            rect,
            lists: vec![],
            widgets: vec![],
            items: vec![SceneItem {
                rect,
                clip: rect,
                color: u32::MAX,
                font: 14,
                radius: 0,
                weight: 400,
                italic: false,
                icon: String::new(),
                text: "Tab".into(),
            }],
        }],
    };
    assert!(frame.valid());
    frame.regions[0].rect[0] = 700;
    assert!(!frame.valid());
    frame.regions[0].rect = rect;
    frame.regions[0].items[0].clip[1] = i32::MIN;
    assert!(!frame.valid());
    frame.regions[0].items[0].clip = rect;
    frame.regions[0].items[0].icon = "x".repeat(65537);
    assert!(!frame.valid());
}

#[test]
fn sidebar_limits_rows_and_shares_the_scene_payload_budget() {
    let rect = [10, 20, 240, 480];
    let mut list = SidebarList {
        input: Some(SidebarInput {
            route: 2,
            view: 1,
            top: 10,
            limit: 50,
            ack: 0,
        }),
        clip: [20, 40, 200, 400],
        origin: [20, 20],
        width: 200,
        scale_milli: 1250,
        row_height: 48,
        columns: vec![],
        alpha: 255,
        focused: false,
        hovered: Some(1),
        theme: SidebarTheme::default(),
        rows: vec![
            Some(SidebarRow::Session {
                name: "任务".into(),
                agent: "codex".into(),
                time: "1h".into(),
                active: false,
                status: Some(Feedback::Waiting),
            }),
            None,
        ],
    };
    let valid = |list: &SidebarList| list.valid(rect, &mut 0);
    assert!(valid(&list));
    if let Some(input) = &mut list.input {
        input.top = 51;
    }
    assert!(!valid(&list));
    list.input = None;
    let mut bytes = 4 * 1024 * 1024 - 2;
    assert!(!list.valid(rect, &mut bytes));
    list.clip[0] = 5;
    assert!(!valid(&list));
    list.clip[0] = 20;
    list.hovered = Some(2);
    assert!(!valid(&list));
    list.hovered = None;
    list.row_height = 24;
    assert!(!valid(&list));
    list.rows = vec![None];
    assert!(!valid(&list));
    list.row_height = 48;
    list.rows = vec![None; 513];
    assert!(!valid(&list));
    list.rows.truncate(1);
    let mut frame = ChromeFrame {
        width: 800,
        height: 600,
        regions: vec![Region {
            kind: RegionKind::Sidebar,
            rect,
            items: vec![],
            lists: vec![list],
            widgets: vec![],
        }],
        ..Default::default()
    };
    assert!(frame.valid());
    frame.regions[0].kind = RegionKind::Rail;
    assert!(!frame.valid());
}

#[test]
fn tab_columns_and_git_rows_are_validated_by_region() {
    let rect = [10, 40, 400, 45];
    let tab = serde_json::json!({
        "kind":"tab", "name":"入口文件", "extension":".ts", "icon":"<svg/>",
        "active":true, "file":true, "preview":true, "dirty":false, "close":true, "hot":false
    });
    let list = SidebarList {
        clip: rect,
        origin: [10, 40],
        width: 400,
        row_height: 36,
        scale_milli: 1250,
        alpha: 255,
        focused: false,
        hovered: Some(0),
        theme: SidebarTheme::default(),
        input: None,
        columns: vec![-15, 126, 437],
        rows: vec![
            Some(serde_json::from_value(tab).expect("tab")),
            Some(SidebarRow::Tab {
                name: "任务".into(),
                extension: None,
                icon: None,
                tint: None,
                tool: None,
                active: false,
                file: false,
                dirty: false,
                preview: false,
                close: false,
                hot: false,
                agent: Some("codex".into()),
                status: Some(Feedback::Running),
            }),
        ],
    };
    let mut frame = ChromeFrame {
        width: 900,
        height: 600,
        regions: vec![Region {
            kind: RegionKind::Tabs,
            rect,
            items: vec![],
            lists: vec![list],
            widgets: vec![],
        }],
        ..Default::default()
    };
    assert!(frame.valid());
    for columns in [
        vec![],
        vec![10, 20],
        vec![10, 20, 20],
        vec![0, 32, -1],
        vec![i32::MIN, 10, 410],
    ] {
        frame.regions[0].lists[0].columns = columns;
        assert!(!frame.valid());
    }
    frame.regions[0].lists[0].columns = vec![-15, 126, 437];
    frame.regions[0].kind = RegionKind::Sidebar;
    assert!(!frame.valid());
    let list = &mut frame.regions[0].lists[0];
    list.columns.clear();
    list.row_height = 28;
    list.rows = vec![Some(
        serde_json::from_value(serde_json::json!({
            "kind":"git", "name":"file.rs", "parent":"src", "old":"before.rs", "change":"R",
            "added":"+12", "removed":"-10", "icon":"<svg/>", "tint":1,
            "staged":true, "selected":false, "disabled":false
        }))
        .expect("git file"),
    )];
    assert!(frame.valid());
    if let Some(SidebarRow::Git { change, .. }) = &mut frame.regions[0].lists[0].rows[0] {
        *change = '?';
    }
    assert!(!frame.valid());
}
