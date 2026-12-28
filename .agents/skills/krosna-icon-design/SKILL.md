---
name: krosna-icon-design
description: 为 Krosna 设计、迭代和替换文件图标或小尺寸 SVG 图标。用户对某个图标不满意、要求重画或优化图标、对比多个方案并生成交互式 HTML 原型后再写回源码时使用。
---

# Krosna 图标设计与原型闭环

先用视觉闭环打磨出 3 个真正耐看、兼容 `resvg` 的候选方案，并交付 Krosna 风格的交互式 HTML 原型；**等用户明确选定后，再改动仓库源码**。

## 1. 定位现状与渲染约束

修改前先读取以下真源，不要凭记忆写坐标或配色：

- 图标源码与映射：`crates/gpui-shell/assets/fileIcon.tsx`（记录目标常量、颜色常量、`EXACT_FILE_MAP` / `EXTENSION_MAP` 及周边兄弟图标风格）
- 原生解析与测试：`crates/gpui-shell/src/native/file_icons.rs`（`icon` 14px、`quick_icon` 15px、`tree_icon` 16px）
- `resvg` 安全白名单：`crates/gpui-shell/src/icons.rs`
  - 仅允许 `svg`、`g`、`path`、`rect`、`circle`、`ellipse`、`line`、`polygon`、`polyline`、`title`、`desc`、`defs`、`clipPath`、`linearGradient`、`radialGradient`、`stop`、`mask`
  - 禁止滤镜、`href`、`on*` 和外部 URL
  - 文件图标统一使用 `viewBox="0 0 16 16" fill="none"`，主色走 `currentColor`（深浅主题自动适配），反白图形可用 `#ffffff`
- 主题色板：`crates/gpui-shell/assets/themes.css` 的 4 套主题（`light-glass`、`light-warm`、`dark-starry`、`dark-mocha`）

若用户附带了截图，先读图确认目标图标在真实侧边栏里的痛点（如无底框飘浮、线条过细、与邻近图标撞脸、辨识度低、16px 发糊等）。

## 2. 视觉闭环迭代（至少 2–3 轮）

1. **发散候选**：设计 4–6 个结构明显不同的 `16×16` 方向（例如：轻底色圆角框、实心折角页对齐 `SVG_PDF`、叠页/徽标组合、实心圆角徽章、极简线稿等），尽量贴合项目现有的 JetBrains New UI 轻量双色气质。
2. **渲染到 PNG（放 scratch 目录，不污染仓库）**：写对比 HTML（包含 `16px` 实尺寸、`32px`、`64px/80px` 格点放大、浅底/选中底/深底、以及真实兄弟图标并排），用无头 Chrome 截图：

```powershell
$prof = "$dir\chrome-profile"
$html = "file:///$($dir -replace '\\','/')/preview.html"
$out  = "$dir\round1.png"
Start-Process -FilePath "C:\Program Files\Google\Chrome\Application\chrome.exe" `
  -ArgumentList @("--headless=new","--disable-gpu","--user-data-dir=$prof","--hide-scrollbars","--force-device-scale-factor=2","--window-size=1240,860","--screenshot=$out",$html) `
  -Wait | Out-Null
```

> **Windows 避坑**：必须用 `Start-Process -Wait` + 独立 `--user-data-dir`；直接 `& chrome.exe` 会提前返回导致 PNG 还没写出，Edge 默认配置可能被已开进程占用管道。

3. **看图挑错并修正**：用 `read_file` 打开渲染出的 PNG，按 `16px` 实尺寸重点检查：
   - 内部图形是否撞边或撞折角
   - 留白是否对称、重心是否稳
   - 缩小到 `16px` 是否产生误读或错觉（例如横线紧贴字母读成多余字符）
   - 与紧邻兄弟图标（如 `MD`、`HTML`、`PDF`、`SHEET`）是否容易区分
   - 叠层色块是否从上到下重叠铺底（避免小数 DPI 下出现层间细缝）
4. 收敛出 **3 个最强定稿 + 旧版基线**，保留可复核的轮次截图链接。

## 3. 交付 Krosna 风格交互式 HTML 原型

复制 [prototype-template.html](./resources/prototype-template.html) 到当前会话的 scratch 目录，只替换顶部 `CONFIG` 配置块（标题、目标文件名、目录树示例、旧版基线、3 个定稿 SVG 生成函数与参数预设），即可得到统一风格的交互原型：

- **顶部栏**：`Krosna | <图标名>原型`、4 个真实主题斜分圆点切换（`light-glass` / `light-warm` / `dark-starry` / `dark-mocha`）、`重置`
- **左栏「侧栏实景」**：左侧活动栏 + `16px` 真实目录树（点击目标行切换选中高亮）
- **中栏「细节预览」**：点阵画布、`1× / 3× / 5× / 6×` 缩放、实尺寸行内胶囊和实时参数摘要
- **右栏「调整样式」**：样式切换分段、配色圆点与自定义取色、选中高亮开关、带进度条填充的几何微调滑块（线宽 / 圆角 / 透度 / 缩放），以及一键 **`复制 SVG`** / **`复制 TSX`**
- **底栏「全部候选」**：旧版基线 + 3 个定稿卡片切换，右侧附 `16px 同家族对照`

交付链接前，同样用无头 Chrome 截一张图并通过 `read_file` 核对排版、深浅对比度、图形裁切和滑块显示无误。

## 4. 用户确认后再写回源码

在用户明确选定代号（或直接发回原型里复制的 TSX）之前，**不要修改仓库文件**。选定后：

1. 更新 `crates/gpui-shell/assets/fileIcon.tsx` 中对应 `SVG_*` 常量（仅在用户要求时修改颜色常量 `COLOR_*`）。
2. 用 `git grep` 确认仓库里没有旧版 SVG 路径的其他重复副本。
3. 在 `crates/gpui-shell/src/native/file_icons.rs` 的 `extracts_native_artwork` 校验数组中，确认目标扩展名/文件名已被覆盖（未覆盖则补充）。

## 5. 验证与交付说明

运行原生目标测试，验证 `fileIcon.tsx` 解析与 `resvg` 栅格化全部通过：

```bash
cargo +1.100.1 test --locked --manifest-path crates/gpui-shell/Cargo.toml --no-default-features --bin krosna-native file_icons::extracts_native_artwork
```

若同时修改了图标渲染逻辑而非仅 SVG 字面量，运行完整的 `krosna-native` 测试并在 `pnpm preview:gpui-native` 中核对实际界面。回复中附上修改文件、原型路径、测试结果，并明确说明是否做了原生窗口实景核对。
