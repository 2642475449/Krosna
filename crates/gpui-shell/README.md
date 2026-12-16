# 完整工作台的 GPUI 过渡入口

在 Windows 上从仓库根目录运行 `pnpm preview:gpui`，默认打开当前项目。也可运行 `pnpm preview:gpui "D:\Projects\Example"` 打开其他项目。启动器使用 Rust 1.100.1，复用项目的 Vite 产物，前端输入更新时会先运行 `pnpm build`。第一次编译需要下载和构建依赖。旧的双栏样例入口为 `pnpm preview:gpui-lab`。

## 当前边界

1. `krosna_lib::run_gpui` 与常规入口共享同一套 Tauri 命令、项目窗口、PTY、Git、文件、智能体和退出处理。原生窗口拖动、托盘、系统对话框和 IPC 仍由原应用处理。
2. 主窗口和项目窗口各有一个 GPUI 工作区。GPUI 在独立 Windows 消息线程创建窗口，将它作为原系统窗口的子窗口。系统窗口统一提供 GPUI 和浏览器客户区尺寸，恢复时忽略临时图标尺寸。WebView2 控制器的现有容器作为子窗口挂载到该工作区。
3. 原生编辑器和左右 Diff 在工作区完成注册后使用同一个父窗口。注册前、失效或非预览模式沿用原父窗口。WebView、编辑器及 Diff 仍是独立 HWND，保留原有裁剪和焦点逻辑。界面仍由现有 React、xterm.js 和编辑器实现，未实现所有面板统一绘制。不能据此推断启动或内存收益。
4. 在运行日志中查找 `GPUI_MOUNTED` 可确认 WebView 的挂载。如果图形设备、窗口句柄或层级不符合预期，检查 `GPUI fallback`、`Native editor fallback`。原应用入口不加载 GPUI。

## 第二阶段的绘制区域

GPUI 负责标题栏、状态栏、左侧导航和侧边栏、各分屏和辅助面板的标签栏。其他区域使用不获取焦点的 GPUI 子窗口，按布局顺序绘制圆角背景、边框、文字以及经过筛选的 SVG 和 PNG。子窗口仅覆盖各区域的物理像素范围。

### 固定控件的原生布局和交互

- 标题栏的最小化、最大化或还原、关闭由 GPUI 调用所在的 Tauri 窗口。关闭操作仍触发 `CloseRequested`。左侧的会话、文件、Git 和右下角的像素宠物开关通过窗口事件复用 Zustand 操作。
- `chrome.rs` 根据视口和缩放比例计算七个按钮的物理边界，绘制图标、选中态及 Git 计数。`useWorkspaceChrome` 只核对这些控件的外层区域，按主题和工作区状态提供数据。`collectScene` 跳过原生按钮子树，收到绘制确认后卸载网页图标。键盘焦点、读屏标签和提示仍使用原控件。
- 窗口和终端共用 Windows 客户区的物理尺寸。换屏或缩放时先保留网页按钮，等布局、WebView 裁剪和覆盖层绘制都确认后再交给 GPUI。回归时可在 150% 缩放下最大化到 3120 × 2008，确认网页上报的 1339 个 CSS 像素不会把客户区高度改成 2009。
- 在没有其他原生交互区域时，`GPUI_CONTROLS … count=6 applied=true` 表示三个窗口按钮和三个导航按钮已接管，像素宠物也由原生绘制时为 7。`GPUI_ACTION` 标明收到的原生点击。打开菜单、模态框或用 Tab 聚焦时，相关控件会交还网页。取消后应恢复原生交互。测试时也应检查最大化、还原、快速切换和最小化后恢复。
- 项目选择、搜索、快捷命令、配额、分支菜单、运行器和设置仍依赖网页。当前工作区继续使用一个 WebView2，更新这些控件不会移除浏览器进程。

React 仍负责布局与业务状态。`useWorkspaceChrome` 监听变化，通过 `sync_workspace_chrome` 发送当前窗口的绘制数据。宿主只保留最新帧，并在 GPUI 完成绘制后通知页面关闭相应区域的网页绘制。模态框、与浮层相交的区域、焦点输入框以及不支持的主题背景会恢复网页绘制。复杂阴影、渐变、动画与字体光栅化可能有差异。

调试日志中的 `GPUI_REGIONS` 列出当前原生绘制区域。展开侧边栏并打开一个文件后，应包含 `Title`、`Status`、`Rail`、`Sidebar` 和 `Tabs`。首页未显示标签栏时不会有 `Tabs`。调试时留意弹窗关闭后区域是否恢复。此阶段仍需 WebView 提供布局和交互，不能单独脱离前端运行。

调试构建可以在启动前设置环境变量 `KROSNA_GPUI_SMOKE=1`、`2` 或 `3`，分别使用 `com.krosna.gpui.smoke`、`com.krosna.gpui.scene` 或 `com.krosna.gpui.terminal` 独立配置做对照验证。普通预览仍使用下方数据目录。不同实例同时运行时，系统级语音快捷键可能已被其他实例占用。

### 左侧会话列表和文件树

- 会话组和文件树通过 `useWorkspaceRows` 提供行数据。`workspaceScene.ts` 读取容器的滚动位置和裁剪范围，跳过列表内普通行的 DOM 子树。`sidebar.rs` 根据可见行绘制文件图标、目录层级、Git 标记、选中背景、会话标题、相对时间和运行状态。收到当前帧确认后，React 才移除对应的网页图标和文字。
- 预览中超过 40 条会话的分组仅挂载视口和前后缓冲区，键盘焦点进入后保留完整操作顺序。浏览器不支持占位高度计算时保留全部行。文件树沿用已有虚拟滚动。正常状态下浏览器保留可见行的键盘和读屏节点，卸载文件行按钮及未悬停会话的操作区。
- 首帧绘制成功后，`sidebar_input.rs` 按可见行裁剪范围接收滚轮、悬停、单击、双击、右键和拖动。滚动量在 GPUI 中累积，`workspaceSidebarInput.ts` 将位置同步给网页滚动容器。滚动条拖动、分组标题和键盘定位仍由网页负责。列表重排时，过期的行编号不会触发新位置的操作。
- 文件行悬停直接更新 GPUI 画布。会话操作和右键菜单沿用现有 React 组件，进入编辑、拖放和框选后沿用原有逻辑。在预览里检查点击、双击、Ctrl 或 Shift 多选、Alt 框选和 Esc 取消重命名。日志 `GPUI_LIST_INPUT` 记录原生鼠标事件类型、视口内行号和滚动偏移。
- 调试日志 `GPUI_SIDEBAR sessions=… files=…` 记录原生列表可见行数，不记录标题和路径。检查长列表时可滚动到中间和末尾，核对选中项和实际打开的文件，再验证关闭右键菜单后行数恢复。

## 第三阶段已接入的区域

- GPUI 绘制终端的整个可见网格，包括中文、组合字符、彩色输出、装饰线、光标、选区和输入法预编辑文字。普通屏幕、滚动历史和备用屏幕共用此路径。原 PTY 和 xterm.js 负责终端协议、列宽、滚动缓冲、选择、复制、链接和输入事件。系统输入法候选窗仍由 Windows 处理。
- `workspaceTerminal.ts` 从 xterm 6 读取变化行，`workspaceTerminalSync.ts` 按动画帧合并输出，经 `sync_workspace_terminals` 独立发送当前窗口内可见的终端快照。GPUI 只接收当前视口，日志只记录状态。每个布局首次收到 `gpui-terminals-presented` 确认后，才暂停对应网页渲染器的行绘制。切换标签、调整窗口和弹出菜单时保留回退路径。
- 适配器依赖当前 xterm 版本的内部渲染服务、调色板、光标模式和选区通知。升级依赖后要复测。未挂载、绘制超时、模态框或搜索装饰遮挡、超出宿主边界的横向超宽网格等场景保留网页端绘制。默认安装版行为不变。
- 文件视图已有独立工具栏时由 GPUI 绘制，主标签中不额外添加工具栏。Git Diff 顶部的路径、增删统计和跳转控件也由 GPUI 绘制。正文继续使用原有 Rust 原生编辑器和 Diff 子窗口，预览文档、换行或折叠等场景保留原来的回退机制。
- 工具栏可在 `GPUI_REGIONS` 中看到 `EditorToolbar` 和 `DiffToolbar`。终端状态变更单独记录为 `GPUI_TERMINAL`。验证时检查中文输出、拖选和滚动期间 `grids` 仍大于零，并观察 `unicode`、`selection`、`scroll`、`alternate`、`cursor` 和 `preedit`。打开遮挡终端的菜单或切换到其他标签时，允许暂时显示零个网格。

## 原生语音服务和浮窗

GPUI 预览跳过 `voice-overlay` 和 `voice-worker` 两个 WebView。所有项目共享一个 Rust 语音服务，工作台负责传入设置、主题色和译文。全局快捷键直接通知服务，工作台按钮和窗口内快捷键通过 `control_native_voice` 进入同一套录音逻辑。常规 Tauri 入口继续使用原来的两个网页窗口。

只有开始录音才通过 Windows WASAPI 打开默认输入设备。录音为 16 kHz 单声道 PCM，最长 60 秒。实时模型通过现有 WebSocket 协议接收分段音频，其他模型在结束后接收 WAV。语音浮窗由 GPUI 按需创建，录音期间不抢焦点，取消后销毁。调试日志中的 `GPUI_VOICE configured` 和 `GPUI_VOICE sync` 可用于核对服务初始化和各项目的状态同步。

运行 `pnpm preview:gpui-voice` 可以单独查看模拟的权限等待、录音波形、实时字幕、转写和错误提示。演示约 11 秒后自动关闭，不启动工作台，不访问麦克风，也不会发送语音数据。该命令使用固定测试数据和浅色主题。实际录音需要在完整预览里验证快捷键、输入焦点、主题和文字回填。

## Windows x64 试用包

在仓库根目录运行 `pnpm package:gpui`。命令构建前端和 GPUI Release 程序，优先使用 Tauri 缓存的 NSIS，其次使用 PATH 中的 `makensis.exe`。产物写入 `output/release-v<版本号>-gpui-win-x64/`。

- 双击 `Krosna-GPUI.exe` 可直接试用，也可在命令行传入项目目录。两种包都使用系统的 WebView2 Runtime 和 Visual C++ x64 运行库。
- `Krosna-GPUI-<版本号>-x64-Setup.exe` 默认安装到当前用户的应用目录，可在目录页查看所需空间并选择其他盘。安装器会在目标盘暂存程序，写入成功后再替换原文件。安装后从开始菜单打开 Krosna GPUI Preview。可从 Windows 已安装的应用中单独卸载，保留试用数据。
- 两种方式启动同一试用版，共用配置和单实例。安装前请退出直接运行的试用版，隐藏到托盘仍会保留进程。本地构建不签名，试用包不从正式版渠道更新。
- `SHA256SUMS.txt` 包含两份程序的校验值。

## 数据和回退

开发预览使用 `com.krosna.gpui`，试用包使用 `com.krosna.gpui.preview`。两者分别存放数据库、WebView 存储和 CLI 文件。首次启动只读导入正式版的外观、语言、引导完成状态及键盘偏好，不复制会话、任务、凭据、权限和项目历史。项目目录、文件、Git 仓库和本机 CLI 仍是真实资源。在两个版本同时编辑同一文件时留意保存冲突。

退出实验版即可回到原来的 Krosna。切换预览构建前请退出旧预览实例，隐藏到托盘仍会保留旧进程。常规开发仍然使用 `pnpm tauri dev`。未更改正式安装入口或升级渠道。

## 验证

```powershell
pnpm test --maxWorkers=5
pnpm build
cargo test --manifest-path src-tauri/Cargo.toml -- --test-threads=4
cargo +1.100.1 test --locked --manifest-path crates/gpui-shell/Cargo.toml
pnpm preview:gpui
```

实际操作需检查项目打开、最大化与还原、文件导航、编辑器焦点、Diff 上的菜单、终端与底部运行面板、第二个项目窗口和关闭窗口。后续每迁移一处绘制逻辑，都应保留原有界面尺寸、快捷键、输入法和数据流，验证后再切换默认实现。
