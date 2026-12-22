---
name: krosna-gpui-ui
description: 设计、实现和验收 Krosna GPUI 原生页面、控件、弹层和主题。适用于设置、侧栏、工作台布局、键盘焦点及原生视觉问题。
---

# Krosna GPUI 原生界面

## 从已有界面出发

先查根目录 DESIGN.md，再在 `crates/gpui-shell/src/native/` 找同层级的页面及 `ui/` 中的真实签名。对照截图时区分系统缩放与逻辑尺寸，保留原有信息密度、字号、对齐和滚动范围。

- 布局和文字复用 crate::ui 的 row、col、heading、muted 等。按钮使用 ButtonVariant 和 ControlSize。设置优先组合 section_block、setting_row、toggle、select_trigger。先查是否已有同用途控件，避免在页面重写共享原语。
- 模态框使用 modal_backdrop 与 modal_shell，轻量弹层按现有调用组合 dismiss_backdrop、popup_surface 或 popup_menu。检查触发点击冒泡、外部点击、Esc、焦点归还、滚动区域和窗口边缘裁切。复用已有遮罩、阴影与事件阻挡。
- 从 style.rs 的 Theme 取色，配对前景和背景。检查四套主题，正文和浮层对比度至少 4.5:1，实心主控件至少 3.5:1。主题源为 src/styles/themes.css，变更时同步四套值并验证两端。
- 在 src/locales/ 下同步 zh-CN、en-US、ja-JP 三份 JSON，检查 style.rs 的 locale 映射。设置项变动要同步核对 tools/settings.rs 的 SECTIONS、section_title、pref_matches 和实际渲染分支。移动开关时保留原偏好字段与保存路径。

## 验收

运行 `cargo +1.100.1 test --locked --manifest-path crates/gpui-shell/Cargo.toml --no-default-features --bin krosna-native`。通过 `pnpm preview:gpui-native` 检查实际变更的界面，覆盖窄窗口、长文案和相关输入方式。设置项验证搜索、切换、重新打开和持久化。记录实际检查过的场景，无法目视确认时明确标注。
