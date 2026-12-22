# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

重度使用多个终端 CLI 智能体的个人开发者（当前以 Windows 桌面环境为主），需要在同一项目下并行管理多个智能体会话、终端进程、源码编辑与 Git 变更上下文。

## Product Purpose

Krosna（原名 Termflow）是一款本地优先的桌面工作台，将多种 CLI 智能体的命令行体验组织到统一的本地图形界面中，让项目、会话、嵌入式终端、原生代码编辑、文件预览与 Git 工作流保持在同一个上下文里，减少在多个独立终端窗口与工具间频繁切换的摩擦。

## Positioning

- **本地优先、不绑定特定模型或 IDE**：原生整合多种上游 CLI 智能体（Claude Code、Codex、Antigravity CLI、OpenCode、Qoder CLI、Pi、Grok、PowerShell、Cmd 等），不强制替换用户既有的编辑器与命令行工作方式，也不依赖云端账号。
- **高性能原生桌面工作台演进**：从 Tauri 2 + WebView2 外壳向 **GPUI 原生绘制 + Rust 原生编辑器/差异视图** 演进，围绕桌面端高频任务提供零重排终端、AVL Piece Tree 大文件编辑、并排原生 Git Diff、原生语音输入（WASAPI + MiMo / DashScope ASR）及历史会话持久化。

## Operating Context

- **运行环境与双轨构筑形态**：以 Windows 桌面端为主，支持三条运行与验证路径：
  1. **常规 Tauri 桌面入口**（`pnpm tauri dev` / 正式安装包）：Tauri 2 + React WebView2 完整工作台，与主/语音多窗口架构协作，并在 Windows 下挂载 `crates/native-editor` 原生编辑器与 Diff 子窗口。
  2. **GPUI 混合工作台预览**（`pnpm preview:gpui` / 试用包 `pnpm package:gpui`）：GPUI 接管标题栏、状态栏、左侧导航栏、侧边栏会话/文件树、标签栏、终端可见网格与原生语音服务/浮窗；WebView2 作为子窗口继续承载设置、项目切换、快捷命令与复杂弹层，通过帧确认与物理像素裁剪同步交接。
  3. **纯原生 GPUI 工作台**（`pnpm preview:gpui-native`，`crates/gpui-shell/src/native/`）：不加载 Tauri、WebView2 或 DOM 同步的纯 Rust/GPUI 工作台，直接提供分屏布局树、本地 SQLite 会话持久化、内置 Git 面板、全局搜索、快速命令、原生设置与 PTY 终端。
- **本地数据与项目协作**：数据存储于本地 SQLite 与工作区配置（试用版与正式版数据目录隔离），支持 `.krosna/quick-commands.json`（项目级快捷命令）与 `.krosna/launchers.json`（多终端启动组合）的本地与 Git 协作复用。
- **典型工作流**：打开或切换本地 Git 项目 → 并行开启多个 CLI 智能体或终端会话（主标签区或底部/右侧停靠面板）→ 在原生编辑器中阅读/多光标编辑代码并查看行尾 Git 提交归因 → 在侧边栏完成文件操作、Git 暂存/提交/冲突解决、原生并排 Diff 对比与 AI 提交信息生成。

## Capabilities and Constraints

- **核心能力**：
  - 多智能体与多会话管理（置顶、重命名、归档、重启、分屏移动与状态监控）。
  - 双端终端渲染：xterm.js 6（Web/混合协议源）与 GPUI 原生终端可见网格（含中文、组合字符、选区与 IME 预编辑）。
  - 原生编辑器与差异视图（`crates/native-editor`）：Direct2D + DirectWrite 绘制、AVL Piece Tree、Tree-sitter 语法高亮与符号导航（跳定义/查引用）、多光标（最多 256 个）、代码块折叠、行尾 Git Blame 提示与原生并排/单栏 Git Diff（单侧上限 16 MiB / 30 万行）。
  - 原生语音输入与浮窗（WASAPI 16 kHz 单声道录音，不抢占编辑器与终端焦点）、全局文本搜索、快速命令与脚本运行停靠栏。
- **技术与架构约束**：
  - **后端与原生层**：Rust (Edition 2021) + Tauri 2 + `portable-pty` + `git2` + `rusqlite`；原生渲染层位于 `crates/gpui-shell`（GPUI 1.100.1）、`crates/native-editor`（Direct2D/DirectWrite/Tree-sitter）与 `crates/native-workbench`。
  - **Web/混合层**：React 19 + TypeScript（严格模式）+ Vite 6 + Zustand 5 + Ant Design 6 + Tailwind CSS 4；严禁前端组件绕过 `src/lib/api/` 直接调用 `invoke()`，全局状态统一走 Zustand store。
  - **跨端共享单一真相源**：四套主题配色由 `src/styles/themes.css` 定义，GPUI 在编译期通过 `include_str!` 直接解析其中 `--cs-*` 十六进制变量；三语译文由 `src/locales/`（`zh-CN.json`、`en-US.json`、`ja-JP.json`）统一供给 Web 与 GPUI 原生壳层，禁止硬编码颜色或用户可见字符串。
  - **渲染与焦点边界**：混合模式下仅在 GPUI 完成物理像素裁剪与帧呈现确认（`gpui-presented`）后才隐藏对应 WebView 回退控件；任何浮层/语音提示不得抢占当前终端或编辑器焦点。
  - **未决演进边界**：当前处于混合模式与纯原生 GPUI 并行打磨阶段，长期目标是逐步收拢至更完整的原生桌面体验，但现阶段正式发布渠道仍以 Tauri 主入口为准，混合模式中的设置、搜索与部分富文本预览仍依赖 WebView2。
- **交互与密度约束**：保持高信息密度的桌面操作效率（Operate 模式），优先支持键盘快捷键、多窗格分屏（最多 4 窗格）与高频扫视可读性。

## Brand Commitments

- **产品名称**：已由 **Termflow** 更名为 **Krosna**，保留旧版数据与配置迁移兼容。
- **隐私与本地边界**：严格本地优先，无强制云端账号或云端锁死，会话、配置与索引数据留存本地；调试日志不输出会话标题、文件路径或终端内容。

## Evidence on Hand

- 仓库文档与架构约定：[README.md](README.md)、[AGENTS.md](AGENTS.md)、[crates/gpui-shell/README.md](crates/gpui-shell/README.md)、[crates/native-editor/README.md](crates/native-editor/README.md)
- 视觉对比与交互验证截图：`output/*.png`（含代理面板、侧栏面板、设置与主题实拍验证）、`.github/assets/krosna-overview.png`、`public/logo.png`、`public/agents/`
- 自动化校验测试：`src/lib/colorContrast.test.ts`、`src/lib/antdTheme.test.ts`、Rust 单元测试（`src-tauri`、`crates/gpui-shell`、`crates/native-editor`）

## Product Principles

1. **同一上下文，零冗余切换**：项目、终端、智能体会话、原生编辑器与 Git Diff 始终围绕同一工作区协同，不把用户推向割裂的窗口。
2. **本地优先与隐私可控**：默认本地运行与本地持久化，所有外部连接（ASR、远程通知、更新检查）均为显式可选。
3. **高密度且克制的操作效率**：面向高频开发者优化信息密度、键盘直达与可预测性，避免牺牲可用空间的纯装饰元素。
4. **跨渲染栈单一真相源**：Web 与 GPUI 共享同一套 `--cs-*` 主题资产与 `zh-CN` / `en-US` / `ja-JP` 三语词库，确保混合过渡与纯原生路径体验一致。

## Accessibility & Inclusion

- 所有 4 套主题下的正文、浮层（Tooltip、Popover）文字与背景对比度必须 ≥ 4.5:1，实心控件主色与前景对比度必须 ≥ 3.5:1（由 `src/lib/colorContrast.test.ts` 与 `src/lib/antdTheme.test.ts` 自动门禁校验）。
- Windows 高分屏缩放（125% / 150%）下必须按整数物理像素边界对齐裁剪，消除点击穿透缝隙与字体模糊。
- 覆盖全局键盘快捷键操作、IME 预编辑组合输入以及简中/英/日三语长度变化下的布局兼容。
