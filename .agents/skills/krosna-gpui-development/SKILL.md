---
name: krosna-gpui-development
description: 实现或排查 Krosna 原生工作台的 Rust 业务、状态、持久化和构建。用于 krosna-native 的会话、终端、文件、Git、异步任务和测试。
---

# Krosna GPUI 原生开发

## 定位目标

从仓库根目录检查 `crates/gpui-shell/Cargo.toml` 和 `src/native/main.rs`（相对该 crate）。默认特性启用 hybrid，原生入口是 krosna-native。先确认用户实际启动目标。检查 main.rs 中的 path 引用，区分复用的 Rust 模块和 Tauri 专用命令。

## 跟踪状态

- 以 `src/native/` 为基准，从 Workbench 和实际事件入口定位状态所有者。会话看 terminal_sessions.rs 与 terminal/，项目切换看 projects.rs，文档看 documents.rs，Git 看 git/。跟踪现有命令的其他入口，避免快捷键与点击产生两份逻辑。
- 临时选中、展开等状态按需触发 cx.notify()。保存项目偏好时先核对 model.rs 的默认值、旧数据反序列化和 persistence.rs 的写入路径。已有持久化字段沿用 changed(cx)，它会通知重绘并安排延迟保存。检查切换项目和退出时的 flush。
- 将耗时 I/O 放到已有后台执行路径。区分需要持有的 Task 和可独立完成的任务，检查取消、实体关闭、切换项目后结果迟到的路径。回写时校验对应项目、会话或请求标识，避免将旧结果应用于当前选择。
- 保持原生目标可在关闭默认特性时编译。复用共享模块前检查其依赖和条件编译。新增业务行为在对应模块补回归测试，覆盖实际状态变化和相关失败路径。

## 验证

在仓库根目录执行以下命令。可以在 test 命令末尾加测试名进行定位，交付时说明实际运行范围。

```sh
cargo +1.100.1 test --locked --manifest-path crates/gpui-shell/Cargo.toml --no-default-features --bin krosna-native
```

独立构建时将 test 换为 build。需要核对运行行为时用 `pnpm preview:gpui-native`。仅改原生代码无需运行 Web 或 Tauri 套件。改动两端共享的 Rust 逻辑时追加 `cargo test --manifest-path src-tauri/Cargo.toml`。修改 Web 也消费的资源时追加 `pnpm test` 和 `pnpm build`。
