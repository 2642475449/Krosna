# GPUI 原生工作台 UI 构造规范（`crates/gpui-shell/src/native/`）

本文档为 Krosna 原生 GPUI 工作台（`krosna-native`）的界面构造规范与避坑手册，配套共享组件库位于 `crates/gpui-shell/src/native/ui/`，视觉令牌与设计原则对齐根目录 [`DESIGN.md`](../../DESIGN.md)。

---

## 1. 铁律总览

1. **先读旧版权威源码，禁止目测估尺寸**
   - 还原或改造任何已有界面前，必须先完整阅读 `src/components/` 中对应的 `.tsx` 与 `.css`（以及 `src/styles/`、`src/locales/`），以原版精确的容器宽/高、内边距、图标尺寸、字号、行高、圆角和交互状态为唯一依据。
2. **强制复用 `crate::ui::*`，禁止页面私造重复原语**
   - 禁止在业务页面文件里重复定义本地 `fn row()`、`fn col()`、`fn card()`、`fn button()`、`fn toggle()`，或手拼模态遮罩、投影与 `.occlude()`。
   - 确有 3 处以上相同意图复用的新控件，先沉淀到 `src/native/ui/` 再消费。
3. **单一配色与三语真相源**
   - 禁止在 Rust UI 代码中硬编码十六进制颜色或用户可见文本。
   - 所有颜色必须来自 `Theme`（编译期解析 `src/styles/themes.css`）；主操作按钮必须成对使用 `t.accent` + `t.on_primary`。
   - 所有用户可见文案必须复用 `src/locales/`（`zh-CN.json`、`en-US.json`、`ja-JP.json`），新增键时三语同步补齐。

---

## 2. 共享原语速查（`crate::ui::*`）

入口文件：`crates/gpui-shell/src/native/ui/mod.rs`

| 模块 | 公开 API | 用途与内置约束 |
|---|---|---|
| `ui::tokens` | `TEXT_{TITLE,INPUT,BODY,LABEL,MICRO,BADGE}`、`RADIUS_{SEGMENT,CONTROL,OVERLAY,PANEL,DIALOG}`、`CONTROL_H`、`CONTROL_COMPACT_H`、`ICON_SM`、`MENU_ITEM_H`、`ROW_COMPACT_H`、`ROW_LIST_H`、`BACKDROP_ALPHA` | 对齐 `DESIGN.md` 的唯一语义尺寸常数 |
| `ui::primitives` | `row()`、`row_gap()`、`col()`、`rect(Rect)`、`heading(String)`、`subheading(String)`、`muted(t, text)`、`mono(t, text)` | 基础排版与弹性布局（`row()` 无隐式间距，`row_gap()` 带 `gap_2`） |
| `ui::button` | `button(t, id, ButtonVariant, ControlSize, label)`、`toggle_button(...)`、`icon_button(...)` | `ButtonVariant::{Primary, Secondary, Ghost, Danger}`，内部锁死成对对比度与 `6px` 圆角 |
| `ui::surface` | `card(t)`、`panel(t)`、`keycap(t, label)`、`tooltip(label, t)` | 扁平卡片（`10px` 圆角 + `card_border`）、面板、等宽键帽与 `shadow_md` 提示 |
| `ui::surface` 数量胶囊 | `rail_count_badge(t, count)`、`count_badge(t, count)`、`inline_count_badge(t, count, highlighted)`、`status_count_badge(t, color, count, unit)` | 依次用于导航叠放、拖拽实心计数、浅色行内计数和带单位的状态统计。只有导航使用绝对定位和 `999+` 上限。 |
| `ui::overlay` | `modal_backdrop()`、`dismiss_backdrop()`、`modal_shell(t, width)`、`modal_header(t)`、`modal_footer(t)`、`popup_surface(t)`、`popup_menu(t, id, w, max_h)`、`menu_item(t, id)` | 统一 `0.36` 黑色遮罩、`14px`/`8px` 圆角、`1px` `card_border`、`shadow_lg`、`.occlude()` 以及**内嵌顶/底圆角** |
| `ui::form` | `toggle(...)`、`segmented_strip(t)`、`segment(...)`、`section_block(t, title)`、`setting_row(...)`、`select_trigger_box(...)`、`select_trigger(...)`、`select_dropdown(...)`、`list_row(...)` | 设置页与表单受控组件 |

---

## 3. GPUI 独有陷阱与避坑手册

以下均为本仓库真实踩过的 GPUI 渲染与交互陷阱，写新界面时必须逐条核对：

### 3.1 `overflow_hidden()` 不会按圆角裁切子元素背景
- **现象**：父容器设置了 `.rounded(px(14.)).overflow_hidden()`，但内部带有独立背景色（如 `.bg(t.app)`）的顶栏或底栏仍会在四角露出锐利直角，甚至压过外框 `1px` 描边。
- **原因**：GPUI 的 `overflow_hidden()` 只做轴对齐矩形裁切，不像浏览器 CSS 会做圆角蒙版裁切。
- **正确做法**：模态框顶栏/底栏直接调用 `ui::modal_header(t)` / `ui::modal_footer(t)`；若是自定义圆角卡片内带底色的首尾区块，必须显式设置 `.rounded_t(px(外圆角 - 1.))` 或 `.rounded_b(px(外圆角 - 1.))`。

### 3.2 模态遮罩严禁使用 `t.text` 作为底色
- **现象**：用 `t.text` 降透明度当遮罩，亮色主题下偏灰正常，切到暗色主题（`t.text` 为近白色）会整个屏幕泛白。
- **正确做法**：始终使用 `ui::modal_backdrop()`（固定基于 `gpui::black()` + `BACKDROP_ALPHA = 0.36` + `.occlude()`）；弹出菜单用 `ui::dismiss_backdrop()`。

### 3.3 弹出菜单与可滚动列表切忌手算过小的 `max_h`
- **现象**：按估算行高减去固定头部像素算出过紧的 `max_h`，导致最后一行文字或副标题被半截裁掉。
- **正确做法**：参考 `terminal_links.rs`——外框用 `max_h(px(480f32.min(h - 32.)))` 兜底，让内容在合理高度内自然撑开，仅对锚点定位使用保守估算高度 `est_h`。

### 3.4 焦点治理：禁止每帧强抢非弹窗页面的输入框焦点
- **现象**：在 `render` / `page_focus` 里无条件把焦点拉回页面内置搜索框（如设置页 `fields[4]`），导致一打开页面就有刺眼蓝框与闪烁光标，且点击其他区域无法取消。
- **正确做法**：
  - 非搜索专页打开时，焦点保持在主容器 `self.focus`，仅当 `!self.focus.contains_focused(w, cx)` 时兜底归位。
  - `Input` 左键按下必须调用 `cx.stop_propagation()`；外层页面根容器监听左键点击与 `Esc`，在搜索框聚焦时将焦点交还 `self.focus` 即可自然失焦。

### 3.5 主色与选中态克制原则
- 列表项激活态不要把整行标题强行染成 `t.accent`（参考 `quick_commands.rs`）：标题保持 `t.text`，仅用背景色阶（`t.active`）、低透明主色细边（如 `26%`）或右侧 `✓` / 图标徽章表达选中。
- 主色填充控件（`ButtonVariant::Primary`、导航角标、激活图标徽章）必须成对使用 `t.accent` + `t.on_primary`，确保四套主题（尤其暗色亮主色配深字）全部满足对比度。

### 3.6 禁止把内部自增序号暴露为可见标题
- `model.serial` 供标签、分屏与会话共享，直接拼进会话标题会出现莫名跳号（如 `Codex · 64`）。无手动标题时统一按 `created_at` 格式化为 `<名称> HH:mm:ss`（`Session::label()`）。

### 3.7 相邻列表项避免“双圆弧夹缝”
- **现象**：下拉菜单或列表中两个带圆角的行以 `gap: 0` 直接紧贴，当选中项与相邻悬停项同时高亮时，左右边缘会夹出明显的三角小缝。
- **正确做法**：下拉与弹出菜单（`ui::select_dropdown`、`ui::popup_menu`、项目切换列表）采用 `py_1()` + 贴边无圆角连续行（`.rounded_none()`），使相邻高亮无缝衔接为一个整体；独立胶囊式导航/搜索列表则必须显式保留 `.gap(px(2.))` 均匀间距。

---

## 4. 提交前检查清单

1. 未在业务文件中新增重复的 `row/col/card/button/toggle` 或裸模态遮罩；带底色的模态顶/底栏使用了 `ui::modal_header` / `ui::modal_footer`（或显式内圆角）。
2. 亮色与暗色主题下均无硬编码颜色、单边前背景覆盖或遮罩泛白。
3. 无硬编码中文/英文文案，涉及新增键时同步更新 `zh-CN.json`、`en-US.json`、`ja-JP.json`。
4. 运行原生单测并保持零编译告警全绿：
   ```powershell
   cargo +1.100.1 test --locked --manifest-path crates/gpui-shell/Cargo.toml --no-default-features --bin krosna-native
   ```
