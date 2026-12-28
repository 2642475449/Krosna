<h1 align="center">
  <img src="crates/gpui-shell/assets/logo.png" width="56" alt="Krosna Logo" align="absmiddle">
  Krosna
</h1>

> **Termflow** は **Krosna** に名称を変更しました。別のプロジェクトから「設定 → データとプライバシー → 旧版データの移行」で検索し、プロジェクト単位で取り込みます。旧データは保持され、次回の保存前まで取り消せます。

<p align="center">
  <a href="README.md">简体中文</a> | <a href="README.en-US.md">English</a> | 日本語
</p>

<p align="center">
  <strong>ターミナル向け CLI エージェント・ワークスペース</strong><br>
  ローカルファースト · プロジェクトとセッションの管理 · 組み込みターミナル · Git ワークフロー
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Windows-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Windows">
</p>

![Krosna の概要](.github/assets/krosna-overview.png)

## 対応エージェント

Krosna は次の CLI エージェントをネイティブにサポートします。

<p align="center">
  <code><img src="crates/gpui-shell/assets/agents/claude.svg" width="16" alt="" align="absmiddle"> Claude Code</code>
  <code><img src="crates/gpui-shell/assets/agents/codex.svg" width="16" alt="" align="absmiddle"> Codex</code>
  <code><img src="crates/gpui-shell/assets/agents/antigravity.svg" width="16" alt="" align="absmiddle"> Antigravity CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/opencode.svg" width="16" alt="" align="absmiddle"> OpenCode</code>
  <code><img src="crates/gpui-shell/assets/agents/qoder.svg" width="16" alt="" align="absmiddle"> Qoder CLI</code>
  <code><img src="crates/gpui-shell/assets/agents/pi.svg" width="16" alt="" align="absmiddle"> Pi</code>
</p>

---

## 概要

**Krosna** は、GPUI で構築されたターミナル向け CLI エージェントのデスクトップワークスペースです。複数の CLI エージェントのコマンドライン体験を一つのローカル GUI にまとめ、プロジェクト、セッション、ターミナル、Git 作業を同じコンテキストで扱えます。

主な特長：

- **複数エージェント・複数セッション**：プロジェクトごとに複数の会話を整理します。
- **組み込みターミナル**：使い慣れた CLI ワークフローを GUI 内でも維持します。
- **ファイル管理と編集**：プロジェクトファイルを閲覧し、Markdown をプレビュー・その場で編集できます。ファイルをアクティブな CLI 入力欄へドラッグ＆ドロップすることもできます。
- **音声入力**：MiMo と DashScope ASR、グローバルショートカットをサポートします。
- **Git パネル**：完全な Git ワークフローと AI によるコミットメッセージ生成を提供します。
- **クイックコマンド**：よく使う操作を登録し、ワンクリックで実行できます。
- **セッション永続化**：再起動後も過去の会話を復元できます。

基本機能として、明暗・システム連動テーマと、簡体字中国語、英語、日本語の UI を提供します。

## オープンソースにした理由

Krosna は、日常的に使いたいワークフローに合わせて作り始めたアプリケーションです。機能と使い心地が整ってきたため、AI 支援開発ツールを選ぶ人に別の選択肢を届けるべくオープンソース化しました。

## コア機能

| 機能 | 内容 |
| :--- | :--- |
| **プロジェクトとセッションのワークスペース** | プロジェクトディレクトリごとに各エージェントのセッションを自動整理し、タスクを素早く作成・切替しながら、各セッションの稼働状態をリアルタイムで確認できます。<br><br><img src=".github/assets/demos/multi-session-management.gif" alt="Krosna プロジェクトとセッションのワークスペースデモ" width="240"> |
| **サイドタスクと補助ワークスペース** | ターミナルのエラーやファイルの問題が発生したとき、選択したターミナル出力からサイド質問を開始し、メインセッションを離れずに右側で関連ファイルの確認や独立したタスクの実行ができます。 |
| **ファイルとコンテキストの連携** | プロジェクトファイルの閲覧・検索・編集、Markdown のプレビュー、CLI 入力欄へのファイルのドラッグ＆ドロップにより、エージェントへ素早くコンテキストを渡せます。<br><br><img src=".github/assets/demos/file-context-collaboration.gif" alt="Krosna ファイルとコンテキストの連携デモ" width="240"> |
| **Git 変更ワークフロー** | 変更確認、ステージング、ブランチ管理、コミット、プッシュ、プル、同期を一か所で行い、AI によるコミットメッセージ生成も利用できます。 |
| **クイックコマンドと音声入力** | 検索可能でパラメータ化されたクイックコマンドから定型操作を実行できます。MiMo と DashScope ASR、グローバルショートカット、録音状態オーバーレイにも対応します。 |
| **作業状況の概要** | セッション活動、Token 使用量、作業ペースを集約し、アテンションセンターとスマート通知で対応が必要なタスクを示します。<br><br><img src=".github/assets/demos/work-status-overview.gif" alt="Krosna 作業状況の概要デモ" width="240"> |

そのほか、セッションの永続化、カスタムタイトルバーとフレームレスウィンドウ操作、明暗・システム連動テーマ、簡体字中国語・英語・日本語の UI を提供します。

## ローカル開発

Windows x64 · Rust 1.100.1 · [GPUI](https://www.gpui.rs/) · portable-pty · vt100 · SQLite · git2

リポジトリのルートで実行

```sh
pnpm preview:gpui-native
pnpm test
pnpm build
```

## ライセンス

このプロジェクトは [MIT License](./LICENSE) の下で公開されています。
