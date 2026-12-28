<h1 align="center">
  <img src="crates/gpui-shell/assets/logo.png" width="56" alt="Krosna Logo" align="absmiddle">
  Krosna
</h1>

> **Termflow** is now **Krosna**. From another project, open Settings → Data & Privacy → Import legacy data. Scan and import individual projects. The original database stays intact. You can undo an import until the next workspace save.

<p align="center">
  <a href="README.md">简体中文</a> | English | <a href="README.ja-JP.md">日本語</a>
</p>

<p align="center">
  <strong>A CLI agent workspace for the terminal</strong><br>
  Local-first · Project and session management · Embedded terminal · Git workflow
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Windows-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Windows">
</p>

![Krosna overview](.github/assets/krosna-overview.png)

## Supported agents

Krosna natively supports the following CLI agents:

<p align="center">
  <code><img src="crates/gpui-shell/assets/agents/claude.svg" width="16" alt="" align="absmiddle"> Claude Code</code>
  <code><img src="crates/gpui-shell/assets/agents/codex.svg" width="16" alt="" align="absmiddle"> Codex</code>
  <code><img src="crates/gpui-shell/assets/agents/antigravity.svg" width="16" alt="" align="absmiddle"> Antigravity CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/opencode.svg" width="16" alt="" align="absmiddle"> OpenCode</code>
  <code><img src="crates/gpui-shell/assets/agents/qoder.svg" width="16" alt="" align="absmiddle"> Qoder CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/pi.svg" width="16" alt="" align="absmiddle"> Pi</code>
</p>

---

## Overview

**Krosna** is a native GPUI desktop workspace for terminal-based CLI agents. It brings the command-line experience of multiple agents into one local graphical application, keeping projects, sessions, terminals, and Git work in the same context.

Key capabilities:

- **Multiple agents and sessions** — organize several conversations for each project.
- **Embedded terminal** — keep a familiar CLI workflow inside the application.
- **File management and editing** — browse project files, preview and edit Markdown in place, and drag files into the active CLI input.
- **Voice input** — MiMo and DashScope ASR with a global shortcut.
- **Git panel** — a complete Git workflow plus AI-generated commit messages.
- **Quick commands** — define and run common actions with one click.
- **Persistent sessions** — reopen historical conversations after restarting the app.

The baseline experience also includes dark, light, and system-following themes, plus Simplified Chinese, English, and Japanese interfaces.

## Why open source?

Krosna started as an application built around the workflow I wanted to use every day. As its features and experience matured, it was open-sourced to offer another choice to people selecting an AI-assisted development tool.

## Core features

| Feature | What it provides |
| :--- | :--- |
| **Project and session workspace** | Automatically organize sessions from different agents by project directory, create and switch tasks quickly, and see the live state of every session.<br><br><img src=".github/assets/demos/multi-session-management.gif" alt="Krosna project and session workspace demo" width="240"> |
| **Side tasks and auxiliary workspace** | When a terminal error or file issue appears, launch a side question from the selected terminal output, then inspect related files or run an independent task in the right-hand workspace without leaving the main session. |
| **File and context collaboration** | Browse, search, and edit project files, preview Markdown, and drag files from the project tree into the active CLI input to give an agent context quickly.<br><br><img src=".github/assets/demos/file-context-collaboration.gif" alt="Krosna file and context collaboration demo" width="240"> |
| **Git change workflow** | Review and stage changes, manage branches, commit, push, pull, and sync from one place, with optional AI-generated commit messages. |
| **Quick commands and voice input** | Run common actions through searchable, parameterized quick commands; use MiMo or DashScope ASR with a global shortcut and recording-status overlay. |
| **Work status overview** | Summarize session activity, token usage, and work patterns, while the attention center and smart notifications highlight tasks that need action.<br><br><img src=".github/assets/demos/work-status-overview.gif" alt="Krosna work status overview demo" width="240"> |

Additional capabilities include persistent sessions, a custom title bar and borderless window controls, dark/light/system themes, and Simplified Chinese, English, and Japanese interfaces.

## Local development

Windows x64 · Rust 1.100.1 · [GPUI](https://www.gpui.rs/) · portable-pty · vt100 · SQLite · git2

Run from the repository root

```sh
pnpm preview:gpui-native
pnpm test
pnpm build
```

## License

This project is open source under the [MIT License](./LICENSE).
