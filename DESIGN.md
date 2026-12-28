---
name: Krosna
description: 面向终端 CLI 智能体的本地优先桌面工作台设计系统，统一支撑 WebView2 与 GPUI 原生绘制，包含四套实色主题与 WCAG AA 对比度门禁。
colors:
  cobalt-signal: "#4263eb"
  warm-terracotta: "#a75d2b"
  starlight-periwinkle: "#8198ff"
  mocha-amber: "#f5bd69"
  moss-accent: "#6b8e5e"
  starlight-lavender: "#cba6f7"
  signal-green: "#16a34a"
  signal-amber: "#d97706"
  signal-red: "#ef4444"
  close-crimson: "#c42b1c"
  light-canvas: "#f1f3f7"
  light-surface: "#ffffff"
  light-hover: "#e9edf4"
  light-active: "#e5eafa"
  light-ink: "#20242c"
  light-ink-secondary: "#4f5f79"
  light-ink-tertiary: "#596b88"
  light-border: "#d3d9e4"
  light-border-card: "#e0e5ed"
  warm-canvas: "#f3eee6"
  warm-surface: "#fffcf6"
  warm-ink: "#30271f"
  warm-border: "#ddd1c1"
  starry-canvas: "#15181f"
  starry-surface: "#1e232d"
  starry-elevated: "#282f3c"
  starry-ink: "#e4edf9"
  starry-border: "#3d4759"
  mocha-canvas: "#211c19"
  mocha-surface: "#2b2521"
  mocha-elevated: "#37302a"
  mocha-ink: "#f3e5d6"
  mocha-border: "#554738"
  ink-on-dark-primary: "#15171b"
typography:
  title:
    fontFamily: "Inter, system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', 'Noto Sans CJK SC', sans-serif"
    fontSize: "15px"
    fontWeight: 500
    lineHeight: 1.4
  body:
    fontFamily: "Inter, system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', 'Noto Sans CJK SC', sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.5
  label:
    fontFamily: "'Geist Mono', 'Cascadia Mono', 'SFMono-Regular', Consolas, 'Liberation Mono', Menlo, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
  badge:
    fontFamily: "Inter, system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei UI', 'Noto Sans CJK SC', sans-serif"
    fontSize: "10px"
    fontWeight: 600
    lineHeight: 1
  gpui-ui:
    fontFamily: "'Microsoft YaHei UI', 'Inter', system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  gpui-mono:
    fontFamily: "'Geist Mono', Consolas, 'Cascadia Mono', monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
rounded:
  segment: "4px"
  control: "6px"
  overlay: "8px"
  panel: "10px"
  dialog: "14px"
  pill: "9999px"
spacing:
  xs: "3px"
  gap: "6px"
  sm: "8px"
  md: "12px"
  lg: "20px"
components:
  button-primary:
    backgroundColor: "{colors.cobalt-signal}"
    textColor: "{colors.light-surface}"
    rounded: "{rounded.control}"
    height: "32px"
    padding: "0 14px"
  button-default:
    backgroundColor: "{colors.light-surface}"
    textColor: "{colors.light-ink}"
    rounded: "{rounded.control}"
    height: "32px"
    padding: "0 14px"
  input-field:
    backgroundColor: "{colors.light-surface}"
    textColor: "{colors.light-ink}"
    rounded: "{rounded.control}"
    height: "36px"
    padding: "4px 12px"
  titlebar-search:
    backgroundColor: "{colors.light-surface}"
    textColor: "{colors.light-ink-secondary}"
    rounded: "{rounded.control}"
    height: "30px"
    width: "168px"
    padding: "0 8px"
  rail-button-active:
    backgroundColor: "{colors.light-active}"
    textColor: "{colors.cobalt-signal}"
    rounded: "{rounded.control}"
    size: "40px"
  workspace-tab:
    backgroundColor: "{colors.light-surface}"
    textColor: "{colors.light-ink}"
    height: "37px"
    width: "192px"
    padding: "0 8px"
  popup-menu-item:
    backgroundColor: "{colors.light-surface}"
    textColor: "{colors.light-ink}"
    rounded: "{rounded.control}"
    height: "31px"
    padding: "0 8px"
  session-list-item:
    backgroundColor: "{colors.light-canvas}"
    textColor: "{colors.light-ink}"
    rounded: "{rounded.overlay}"
    padding: "7px 10px"
  toggle-switch-on:
    backgroundColor: "{colors.cobalt-signal}"
    textColor: "{colors.light-surface}"
    rounded: "{rounded.pill}"
    width: "44px"
    height: "22px"
---

# Design System: Krosna

## Overview

**Creative North Star: "The Quiet Workbench"**

Krosna 是一套跨越 **Web（React / Ant Design / Tailwind）** 与 **GPUI 原生桌面渲染（`crates/gpui-shell`、`crates/native-editor`）** 的双栈桌面工作台视觉系统。温润纸感与深邃夜色并存，以高信息密度承载多智能体会话、嵌入式终端、原生代码编辑器与并排 Git Diff，同时在视觉上保持克制、不喧宾夺主。界面主体摒弃玻璃拟态与多余阴影，依靠实色阶层、`1px` 细描边与精准的 `2px` 状态指示线组织空间，让用户的注意力始终停留在终端输出与代码本身。

全系统以 `src/styles/themes.css` 为唯一语义配色真相源，四套可切换主题（清朗蓝白 `light-glass`、暖木书房 `light-warm`、星空沉浸 `dark-starry`、摩卡棕夜 `dark-mocha`）既驱动 Web 端 CSS 变量（`--cs-*`）与 Ant Design token，也在编译期由 `crates/gpui-shell/src/native/style.rs` 直接解析并映射为 GPUI `Theme` 结构体，确保混合过渡模式与纯原生 GPUI 模式在视觉语言、密度与对比度上保持一致。

**Key Characteristics:**
- **跨渲染栈单一真相源**：四套主题由 `themes.css` 定义，Web 端通过 `--cs-*` 与 `antdTheme.ts` 消费，GPUI 端通过编译期 `Theme::load` 解析同一套十六进制色值，禁止两套配色分叉。
- **主体扁平、浮层跃迁**：工作区面板、文件树、标签栏、终端表面默认无阴影、无毛玻璃，依靠背景色阶与 `1px` 细边框分层；阴影仅用于悬浮弹窗、下拉菜单、Tooltip 与通知浮层。
- **高密度桌面秩序**：固定 `40px` 标题栏、`48px` 左侧导航轨、`28px` 状态栏、`37px` 标签栏与 `1px` 分屏线，配合等宽遥测数字与明确的两像素选中指示线。
- **物理像素级边界协同**：混合模式下通过整数舍入物理像素矩形与帧同步呈现门禁（`gpui-presented`）衔接 GPUI 与 WebView2，高分屏缩放下不留穿透缝隙或重排抖动。

## Colors

以“材质与自然意象”命名四套主题的主色与底色角色，每套主题均由低饱和外壳基底（`--cs-bg-app`）、实色内容卡片层（`--cs-bg-card-solid`）、三级高对比文字阶层与单一高辨识度主色构成。

### Primary
- **清朗钴蓝（`cobalt-signal` / `light-glass`）**：用于亮色蓝白主题的主操作按钮、激活态指示线、聚焦边框、选中边框与导航徽章底色，传递理性、清爽的工程秩序感。
- **暖木赤陶（`warm-terracotta` / `light-warm`）**：用于暖色书房主题的主操作按钮与高亮指示，在米白纸感基底上提供沉稳温润的视觉锚点。
- **星夜矢车菊（`starlight-periwinkle` / `dark-starry`）**：用于星空深色主题的主操作与激活态，在深蓝灰夜色背景上保持高对比冷光提示，并与深色前景文字（`ink-on-dark-primary`）成对使用。
- **摩卡琥珀（`mocha-amber` / `dark-mocha`）**：用于摩卡深棕主题的主操作与激活态，与深咖啡基底形成温暖高对比，同样搭配深色前景文字。

### Secondary
- **主题点缀辅色**：`moss-accent`（`light-warm` 辅色）与 `starlight-lavender`（`dark-mocha` 辅色），仅在特定主题的次级状态、装饰渐层或图表标识中少量使用。
- **语义状态色**：`signal-green` 用于成功态与新增行统计、`signal-amber` 用于警告与被排除目录微弱高亮（约 `9%` 不透明度底色）、`signal-red` 用于错误与删除状态，`close-crimson` 专用于 Windows 窗口关闭按钮悬停态。
- **项目标识 12 色序列**：工作区项目图标与 Git 分支标识从 `themes.css` 的 12 个 `--cs-project-icon-*` 语义色轮询取值，Web 与 GPUI `Theme.project_colors` 共用同一组色板。

### Neutral
- **应用基底与实色卡片**：亮色采用 `light-canvas` / `warm-canvas` 作为外壳底（标题栏、状态栏、轨道背景），搭配 `light-surface` / `warm-surface` 实色面板；暗色采用 `starry-canvas` / `mocha-canvas` 作为外壳底，抬升至 `starry-surface` / `mocha-surface`（面板）及 `starry-elevated` / `mocha-elevated`（浮层）。
- **悬停与激活层**：交互态统一通过轻度调色板迁移表达——亮色悬停使用 `light-hover`（暖色为 `#eee5d8`），激活使用 `light-active`（暖色为 `#f0e2cf`）；暗色悬停与激活随底色逐级提亮。
- **三级文字与描边**：主文字（`--cs-text-primary`）、次文字（`--cs-text-secondary`）、辅助/占位文字（`--cs-text-tertiary`）严格区分信息主次；窗格与卡片使用 `1px` `--cs-border`、`--cs-border-card` 与 `--cs-border-sidebar` 切分，暗色 Web 浮层额外混入 `22%` 白色强化边缘识别。

### Named Rules
**The Paired Contrast Rule.** 无论是 Web 端 `src/lib/antdTheme.ts` 还是 GPUI 端 `Theme` 控件，前景色与背景色必须成对声明（如 `--cs-primary` 必须配对 `--cs-text-on-primary`），严禁只改文字色或只改背景色；正文与浮层对比度必须 ≥ 4.5:1，实心主色控件对比度必须 ≥ 3.5:1。

**The Single-CSS-Truth Rule.** 任何 Web 组件、Tailwind 样式或 GPUI 界面代码都禁止直接写死十六进制颜色值；所有色彩必须经由 `src/styles/themes.css` 的 `--cs-*` 变量或 GPUI 编译期解析的 `Theme` 结构体引用。

## Typography

**Display & Body Font (Web):** `Inter`, `system-ui`, `-apple-system`, `"Segoe UI"`, `"PingFang SC"`, `"Microsoft YaHei UI"`, `"Noto Sans CJK SC"`, `sans-serif`
**GPUI Native UI Font:** `"Microsoft YaHei UI"`（搭配图标字形字体 `"Segoe MDL2 Assets"` 与单色内联 SVG 位图）
**Mono / Code Font:** `"Geist Mono"`, `"Cascadia Mono"`, `"SFMono-Regular"`, `Consolas`, `"Liberation Mono"`, `Menlo`, `monospace`（`crates/native-editor` 优先使用捆绑 `Geist Mono`，失败回退 `Consolas`；`gpui-shell` 原生壳层代码字体使用 `Consolas`）

**Character:** 高可读无衬线 UI 字体与锐利等宽字体组合，优先满足 Windows 桌面端中、英、日三语混排的清晰度，以及路径、光标行列号、提交摘要与状态计数的等宽对齐精度。

### Hierarchy
- **Title**（`500`/`600`, `15px`, `1.4`）：用于弹窗标题、设置分组标题、卡片标题（GPUI `home.rs` 使用 `15px` `SEMIBOLD`）及激活态标签页强调。
- **Input / Notice**（`400`, `14px`, `1.4`）：用于 GPUI 单行/多行文本输入框（`input.rs` 占位符与正文）与顶部更新提示条。
- **Body**（`400`, `13px`, `1.5`）：用于桌面工作台正文、文件树行、标签页标题、会话条目与错误详情（开发错误面板行高 `1.6`）。
- **Label / Telemetry**（`400`, `12px`, `1.4`）：用于状态栏信息、面包屑路径、设置项说明文案、Tooltip 气泡、快捷键提示与时间元信息。
- **Micro Status**（`400`, `11px`, `1.2`）：用于文件树右侧 Git 单字母状态标记（`M`/`A`/`?`）与标签页只读/已保存视图微标签。
- **Badge**（`600`, `10px`, `1`）用于实心和浅色数量胶囊。带单位的任务统计使用 `11px`。三种样式均启用等宽数字（`tnum`），同位数更新时保持宽度稳定。

### Named Rules
**The Mono-For-Telemetry Rule.** 文件路径、命令行参数、光标行列位置、快捷键提示、终端标题与状态栏计数优先使用等宽字体族，确保数值刷新或高频扫视时不发生横向抖动。

## Layout

采用全屏桌面工作台壳层布局，Web 壳层与 GPUI 原生壳层保持一致的空间骨架与比例约束：
- **外框四边锚定**：顶部固定 `40px` 标题栏（`app-titlebar` / `layout::TITLE`），含 `16px` 品牌标识、`24px` 项目图标与切换器（宽屏 `150px` / 窄屏 `<960px` 截断为 `86px`）、最小宽度 `168px` 的 `30px` 高紧凑搜索框、右侧 `40px` 宽辅助停靠触发器与 `40px` 宽窗口控制按钮；左侧固定 `48px` 导航轨（`layout::RAIL`），上下分置面板切换与底部运行器/设置入口；底部固定 `28px` 状态栏（`layout::STATUS`），展示像素宠物、文件路径面包屑、Git 分支弹出入口、行列坐标、语言与当前智能体名称。
- **工作区与分屏树**：主工作区支持最多 `4` 个分屏面板（`layout::MAX_PANES`），单窗格最小安全尺寸 `190px × 112px`，面板共用 `1px` 分隔线（`layout::DIVIDER`），两侧各扩展 `4px` 透明拖拽区，面板容器内边距 `12px`（`layout::INSET`）。
- **双侧可调节停靠区**：右侧终端停靠区占视口宽度 `30%`（夹紧在 `248px`–`550px`），底部命令/脚本运行器默认高度 `260px`（夹紧在 `120px`–`650px`，支持最大化至除标题栏与状态栏外的全高），停靠区顶栏统一 `36px` 高。
- **混合模式高分屏裁剪**：在 `pnpm preview:gpui` 下，GPUI 控件区域按 `(v * scale_milli + 500) / 1000` 进行整数物理像素取整，保证 `125%` / `150%` Windows 缩放下 WebView2 与原生子窗口边缘无缝贴合。

### Named Rules
**The Zero-PTY-Reflow Rule.** 侧边栏折叠、标签切换与面板切换通过显隐状态或透明度过渡完成，禁止在动画过程中对主舞台或终端容器做宽度插值，防止 PTY 字符网格频繁重排。

**The Synchronized-Handoff Rule.** 混合模式下仅当 `presentation.rs` 同时收到当前帧的布局（`Layout`）、裁剪纪元（`Clipped`）与渲染完成确认（`Painted` / `gpui-presented`）后，才允许隐藏网页端回退控件；遇到模态弹窗、输入框聚焦或窗口缩放异常时立即交还网页或保持安全回退。

## Elevation & Depth

本系统坚持**主体扁平分层 + 浮层环境阴影**的克制深度策略：主工作台外壳、标题栏、左侧轨道、侧边栏面板、标签栏、停靠区与终端表面在静止状态下完全扁平（无投影、无毛玻璃），仅靠外壳底色（`--cs-bg-app`）与内容面板底色（`--cs-bg-card-solid`）的明度差及 `1px` 实线边框建立秩序；只有脱离主工作平面的临时交互层才携带投影与边框抬升。

### Shadow Vocabulary
- **Floating Overlay Shadow**（Web: `0 8px 28px var(--cs-shadow-overlay)` / GPUI: `shadow_md()`）：用于 Tooltip 气泡与轻量浮动控件。
- **Dialog / Popup Shadow**（Web: `0 12px 32px var(--cs-shadow-overlay)` / GPUI: `shadow_lg()`）：用于模态弹窗、抽屉、上下文菜单、分支/项目弹出列表（配合 `.occlude()` 阻断穿透点击）及顶部更新提示条。
- **Active Segment Lift**（GPUI: `shadow_sm()`）：仅用于设置页分段选择器中当前选中的滑块胶囊，与 `t.app` 轨道底形成轻量化触感区分。

### Named Rules
**The Flat-By-Default Rule.** 主工作区面板、卡片、工具栏与终端表面默认 `box-shadow: none` 且禁止使用 `backdrop-filter` 毛玻璃；阴影只属于临时浮层（Modal / Popover / Dropdown / Drawer / Tooltip）与分段选中滑块。

## Shapes

圆角尺度严格随容器层级与信息密度递增，呈现利落的工程几何感：
- **极小控件与分隔徽标（`4px` / `rounded_sm`）**：设置页分段选项块（`4px`）及标签页内 `20×20px` 关闭按钮悬停底色。
- **标准交互控件（`6px` / `rounded_md` / `--cs-radius-control`）**：主次按钮、文本输入框、标题栏搜索触发器、左侧 `40×40px` 导航按钮、弹出菜单行（`31px` 高）、文件树行（`24px` 高）、右键触发按钮及 Tooltip。
- **列表项与中型浮层（`8px` / `rounded_lg` / `--cs-radius-overlay`）**：侧边栏会话条目、GPUI 文件面板容器、弹出菜单外框及更新提示浮窗。
- **大型卡片与弹出面板（`10px` / `--cs-radius-panel`）**：首页统计卡片（`home.rs` `10px` 圆角、`19px` 内边距）、设置区卡片与下拉组合面板。
- **模态弹窗与抽屉（`14px` / `--cs-overlay-radius-dialog`）**：全局搜索弹窗、新建会话弹窗、侧边抽屉（仅朝向工作区一侧圆角）。
- **全圆角（`9999px` / `rounded_full`）** 用于开关组件（`44×22px` 轨道和 `18px` 圆钮）、数量胶囊及未保存标签页的 `7px` 状态圆点。
- **直角表面（`0px`）**：PTY 终端网格、原生 Direct2D 代码编辑器及并排 Git Diff 子窗口采用完全直角裁切，最大化字符可视面积。

## Components

所有组件均强调清晰边界、瞬时悬停反馈与不抢占核心编辑流焦点的克制交互。

### Buttons
- **Shape:** 标准矩形圆角（`6px`），Web 端标准高度 `32px`、水平内边距 `14px`；标题栏及工具栏紧凑icon按钮为 `30×30px`（`26×26px` 用于停靠区操作按钮）；默认禁用投影。
- **Primary:** 成对使用主题主色（`--cs-primary` / `t.accent`）与 `--cs-text-on-primary`（`t.on_primary`）；亮色为纯白文字，暗色为深炭黑文字。
- **Hover / Active / Disabled:** 悬停切换 `--cs-bg-hover`（`t.hover`）与主色边框；Web 按钮点击呈现干脆的 `scale(0.96)` 按压反馈；窗口关闭按钮独立使用 `close-crimson` 背景与纯白图标。
- **Secondary / Ghost:** 次级按钮使用 `--cs-bg-card-solid` 配 `1px` `--cs-border` 描边；轨道与标签栏内置icon按钮静止态透明，悬停显现 `t.hover`。

### Inputs / Fields
- **Style:** `1px` `--cs-border` 描边，填充 `--cs-bg-card-solid`（`t.panel`），圆角 `6px`；GPUI 标准单行输入框高度 `36px`（内边距 `12px`），带搜索图标的过滤框高度 `30px`（内边距 `8px`），多行输入区高度 `122px`（行高 `22px`）。
- **Focus & IME:** 聚焦时边框切换为 `--cs-primary`（`t.accent`）；Web 端外扩 `2px` 半透焦点环，GPUI 原生输入框内渲染 `1.5px` 宽主色光标与 UTF-16 安全的半透明选区底色，IME 预编辑组合字下方绘制 `1px` 主色下划线。

### 数量胶囊

| 样式 | 高度 | 最小宽度 | 每侧水平内边距 | 配色与用途 |
|---|---|---|---|---|
| 实心 | 18px | 18px | 3px | 导航和多文件拖拽使用 `t.accent` 底色、`t.on_primary` 数字及 2px 面板色描边 |
| 浅色 | 16px | 18px | 5px | 会话与 Git 分组、额外参数、技能和 Hooks 范围使用浅底，选中标签用主色浅底强调 |
| 状态 | 22px | 随内容 | 7px | 任务监控保留状态色圆点、数字和单位，使用 1px 描边标示筛选状态 |

只有导航数量使用绝对定位。其他计数随文字排版，显示完整数字，沿用各入口的零值显示规则。空间不足时优先截断长标题，任务监控允许整颗胶囊换行。

### Navigation & Tabs
- **Left Navigation Rail** 宽 `48px`，按钮为 `40×40px`，纵向间距 `6px`。激活时使用 `t.active` 底色、`1px` 的 `t.border` 描边和 `t.accent` 图标色。Git 和脚本运行器的 `22px` 图标固定居中，实心胶囊从按钮右下角向左延伸，可覆盖部分图标。数量为零时隐藏，超过 999 显示 `999+`。
- **Workspace Tab Strip & TabClose:** 标签栏高 `37px`，底边 `1px` `t.card_border`；单个标签固定 `192px` 宽，内含 `16px` 图标、`13px` 截断标题与右侧 `20×20px` 关闭区，激活态底部绘制 `2px` 主色指示线并将标题加粗至 `MEDIUM`；遵循三态关闭策略——普通文件激活态常驻显示关闭按钮，未激活文件仅悬停整行显示，终端/会话或存在未保存脏状态（显示 `7px` 主色圆点）时仅悬停关闭区才切换为关闭图标。

### Menus, Popups & Form Controls
- **Popup Menus:** `Popup::File`、`Popup::Branches`、`Popup::Projects`、`Popup::New`、`Popup::Tab` 等统一使用 `8px` 圆角、`t.panel` 实色底、`1px` `t.card_border` 与 `shadow_lg()`；常规菜单项高 `31px`（内边距 `0 8px`），分支弹出列表最大高度 `368px` 并自适应状态栏上方锚点。
- **Toggle Switch & Segmented Control:** 开关控件 `44×22px` 全圆角轨道（开启填充 `t.accent`，关闭填充 `t.muted`）内嵌 `18px` 圆形滑块；设置页分段控制条以 `t.app` 为 `3px` 内边距底槽，激活段以 `t.panel` 配 `shadow_sm()` 抬升。

### Signature Component: File Tree Row & Session List Item
- **File Tree Row:** GPUI 虚拟滚动行高 `24px`，逐级左缩进 `4px + depth × 16px`，`11px` 折叠箭头、`18px` 图标槽、`13px` 文件名与右侧 `11px` Git 状态字；支持拖放目标框（`1px` 主色框）、框选高亮（`14%` 主色填充配 `1px` 框）与排除目录微弱琥珀底色（`9%` 不透明度）。
- **Session List Item:** 最小高度 `48px`，内边距 `7px 10px`，圆角 `8px`；默认展示会话标题、相对时间与运行态图标，激活态使用 `--cs-bg-active` 配合主色强调，悬停或聚焦时显现操作按钮组。

## Do's and Don'ts

### Do:
- **Do** 在 `src/styles/themes.css` 中维护全部 4 套主题，并确保 `src/lib/antdTheme.ts` 与 `crates/gpui-shell/src/native/style.rs` 始终从这一单一真相源成对读取前景色与背景色。
- **Do** 为所有用户可见文本使用 `src/locales/` 的 `zh-CN` / `en-US` / `ja-JP` 三语键，禁止在 React 或 Rust UI 代码中硬编码文案或颜色值。
- **Do** 在 GPUI 混合渲染下使用 `scale_milli` 整数取整物理像素矩形，并严格遵守 `presentation.rs` 的帧确认（`gpui-presented`）后再隐藏网页端回退控件。
- **Do** 在新建原生态弹窗、菜单与语音浮窗时显式处理 `.occlude()` 与不抢焦点原则，避免打断终端输入或编辑器光标状态。

### Don't:
- **Don't** 单边覆盖 Ant Design token 或 GPUI 控件前景色/背景色，避免暗色与亮色主题下出现低对比度或“灰底深字”事故。
- **Don't** 在主体工作区面板、工具栏、标签栏或终端表面重新引入 `backdrop-filter` 毛玻璃或常驻投影。
- **Don't** 在侧边栏折叠、面板切换或混合窗口裁剪期间对主舞台执行宽度动画插值，以免触发 PTY 终端与原生编辑器频繁重排。
- **Don't** 让 GPUI 调试日志或视图状态记录包含用户项目路径、会话标题或终端输出内容。
