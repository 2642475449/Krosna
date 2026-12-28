<h1 align="center">
  <img src="crates/gpui-shell/assets/logo.png" width="56" alt="Krosna Logo" align="absmiddle">
  Krosna
</h1>

> 项目已由 **Termflow** 更名为 **Krosna**。在其他项目中打开「设置 → 数据与隐私 → 旧版数据迁移」，扫描并按项目导入。旧版数据库只读，工作区再次保存前可撤销导入。

<p align="center">
  简体中文 | <a href="README.en-US.md">English</a> | <a href="README.ja-JP.md">日本語</a>
</p>

<p align="center">
  <strong>面向终端的 CLI 智能体工作台</strong><br>
  本地优先 · 项目与会话管理 · 嵌入式终端 · Git 工作流
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Windows-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Windows">
</p>

<p align="center">
  <img src=".github/assets/krosna-overview.png" alt="Krosna 界面预览" width="100%">
</p>

## 支持的智能体

Krosna 原生支持以下 CLI 智能体：

<p align="center">
  <code><img src="crates/gpui-shell/assets/agents/claude.svg" width="16" alt="" align="absmiddle"> Claude Code</code>
  <code><img src="crates/gpui-shell/assets/agents/codex.svg" width="16" alt="" align="absmiddle"> Codex</code>
  <code><img src="crates/gpui-shell/assets/agents/antigravity.svg" width="16" alt="" align="absmiddle"> Antigravity CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/opencode.svg" width="16" alt="" align="absmiddle"> OpenCode</code>
  <code><img src="crates/gpui-shell/assets/agents/qoder.svg" width="16" alt="" align="absmiddle"> Qoder CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/pi.svg" width="16" alt="" align="absmiddle"> Pi</code>
</p>

---

## 简介

**Krosna** 是一款基于 GPUI 构建、面向终端的 CLI 智能体工作台。它将多种 CLI 智能体的命令行体验组织到统一的本地图形界面中，让项目、会话、终端与 Git 工作流保持在同一个上下文里。

核心特性：
- 🤖 **多智能体与多会话**：按项目组织不同智能体的多个会话
- 🖥️ **嵌入式终端**：在图形界面中保留熟悉的 CLI 工作方式
- 📁 **文件管理与编辑**：浏览项目文件，支持 Markdown 预览与即时编辑，并可将文件拖放到当前 CLI 输入框
- 🎤 **语音输入**：支持 MiMo 与 DashScope ASR，全局快捷键触发
- 📊 **Git 面板**：完整的 Git 工作流 + AI 生成提交信息
- ⚡ **快速命令**：自定义快捷命令，一键执行常用操作
- 💾 **会话持久化**：关闭应用后无缝恢复历史对话

基础体验包括深色、浅色与跟随系统的主题切换，以及简体中文、英文和日语界面。


## 项目快捷命令

项目级快捷命令保存在项目根目录的 `.krosna/quick-commands.json`，终端命令和智能体提示都使用这个文件。在「旧版数据迁移」中选择旧版全局命令，检查内容后保存到当前项目。文件可能被 Git 跟踪，请勿写入密钥。

将该文件随项目一起复制到其他电脑，或提交到 Git，即可恢复项目快捷命令，无需保持相同的项目路径。终端命令以当前项目目录为工作目录，建议使用相对路径。打开项目或快捷命令列表时会读取配置；编辑、删除命令也会更新文件。

## 为什么开源

Krosna 最初是为了做一款符合自己使用习惯的应用。在功能与使用体验逐渐完善后，我将它开源，也希望为大家选择工具时提供另一种选择。

## 核心功能

| 功能说明 | 界面预览 |
| :--- | :--- |
| **项目与会话工作区**：按项目目录自动组织不同智能体的会话，快速创建和切换任务，并实时掌握每个会话的运行状态。 | <img src=".github/assets/demos/multi-session-management.gif" alt="Krosna 项目与会话工作区演示" width="240"> |
| **旁路任务与辅助工作区**：遇到终端报错或文件问题时，可从终端选区发起侧边提问，并在右侧同时查看相关文件或运行独立任务；主会话保持原位，排查完成后随时返回。 | <img src=".github/assets/demos/side-task-workspace.gif" alt="Krosna 旁路任务与辅助工作区演示" width="240"> |
| **文件与上下文协作**：浏览、搜索和编辑项目文件，预览 Markdown，并将文件从项目树拖放到当前 CLI 输入框，为智能体快速补充上下文。 | <img src=".github/assets/demos/file-context-collaboration.gif" alt="Krosna 文件与上下文协作演示" width="240"> |
| **Git 变更工作流**：集中完成变更查看、暂存、分支管理、提交、推送、拉取和同步，并可使用 AI 生成提交信息。 | <a href=".github/assets/demos/git-change-workflow.mp4"><img src=".github/assets/krosna-overview.png" alt="Krosna Git 变更工作流" width="240"></a> |
| **快捷命令与语音输入**：通过可搜索、可参数化的快捷命令执行常用操作；支持 MiMo 与 DashScope ASR、全局快捷键和录音状态悬浮窗。 | <img src=".github/assets/krosna-overview.png" alt="Krosna 快捷命令与语音输入" width="240"> |
| **工作状态概览**：汇总会话活动、Token 使用和工作节奏，通过注意力中心与智能通知提示需要处理的任务。 | <img src=".github/assets/demos/work-status-overview.gif" alt="Krosna 工作状态概览演示" width="240"> |

其他基础能力包括会话持久化、自定义标题栏与无边框窗口控制、深色/浅色/跟随系统主题，以及简体中文、英文和日语界面。

## 本地开发

Windows x64 · Rust 1.100.1 · [GPUI](https://www.gpui.rs/) · portable-pty · vt100 · SQLite · git2

在仓库根目录运行

```sh
pnpm preview:gpui-native
pnpm test
pnpm build
```

## 许可证

本项目基于 [MIT 许可证](./LICENSE) 开源。
