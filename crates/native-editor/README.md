# Krosna 原生编辑器

## 代码阅读

滚动时，顶部最多保留三层作用域，点击标题可回到声明。标题和折叠信息来自当前文档版本的结构索引。超出解析预算时，部分结构信息可能不可用。

### Windows 语法高亮

编辑器按文档实例和递增代次保存快照。后台线程按块读取文本，依据编辑记录更新 Tree-sitter 语法树。记录不连续时重新解析。滚动只改变查询和绘制范围。查询结果使用文档 UTF-8 字节位置，绘制前再按行片段转换为 DirectWrite 的 UTF-16 范围。过期结果不能写入当前视图。

每个视图最多保留四页颜色区间。超过 20 MiB 或 30 万行的文档跳过完整语法树，XML 单独限制为 5 MiB。节点数、耗时或估算内存超出预算时也可能降级。JSON、JSONC、JSONL 和 Go 可用词法检查点恢复部分上下文，其他语言降级为纯文本。语法结果不参与文件保存。

在仓库根目录运行以下检查。带有 `--ignored` 的命令分别测量解析与查询、隐藏窗口交互、打开至首次绘制。窗口测量不含显示器呈现延迟。

```powershell
cargo +1.100.1 test --locked --manifest-path crates/native-editor/Cargo.toml
cargo +1.100.1 test --locked --manifest-path crates/native-editor/Cargo.toml --release --lib benchmark_syntax -- --ignored --nocapture
cargo +1.100.1 test --locked --manifest-path crates/native-editor/Cargo.toml --release --lib benchmark_interaction -- --ignored --nocapture
cargo +1.100.1 test --locked --manifest-path crates/native-editor/Cargo.toml --release --lib benchmark_first_paint -- --ignored --nocapture
```

符号导航使用 Tree-sitter，支持 Java、JavaScript、TypeScript、Python、Go、Rust、C 和 C++。当前文件以编辑缓冲区为准，其余文件读磁盘。单文件上限 2 MiB，项目查询最多 200 个结果。跨文件结果是语法候选，重载、继承、动态绑定等可能有遗漏或同名项。

将鼠标悬停在当前行的 Git 作者信息上可以查看提交和最多六行历史差异，单击进入 Git 日志。单个历史版本超过 1 MiB 或 35,000 行时省略差异。

## Git 差异

Windows 工作台的 Git 差异和文件历史对比使用原生只读视图。并排模式用行号和居中连接带对应两侧的改动，蓝色表示修改，绿色表示新增，灰色表示删除。行内加深显示变化片段。单栏模式按删除、插入顺序显示。F7 和 Shift+F7 跳转到相邻改动，Ctrl+F 搜索，Shift+滚轮横向查看长行。并排时两侧各自连续显示原文，不插入占位行。垂直滚动和差异跳转按变更块对应位置同步，真实空行保留。

差异输入为 Git 提供的两份文本快照。路径只用于选择语法，编辑器不会从这个路径加载或写回内容。换行符 CRLF 统一为 LF，末尾是否换行仍会参与比较。原生对比每侧最多 16 MiB，每栏最多 30 万行。大量重写超出精确差分预算时使用有序匹配行分块。超过容量、原生初始化或绘制失败及非 Windows 环境使用 CodeMirror Merge。

单独运行 WebView2 集成检查会短暂创建合成示例窗口。

`cargo test --manifest-path src-tauri/Cargo.toml --lib webview_diff_lifecycle -- --ignored --nocapture`

## 使用

Windows 桌面版从文件树打开普通代码文件后，工作台在当前标签页内挂载原生编辑器。文件树、标签栏、分屏和状态栏仍由工作台管理。无需右键或启动额外程序。同一文件在两个面板显示时，共用一份文档和一个原生绘制区域。点击另一侧的“在此显示编辑器”即可切换。

原生编辑支持 UTF-8 和 UTF-8 BOM。用 Ctrl+S 保存，关闭未保存的标签时可以保存、放弃或取消。外部改动与未保存内容冲突时，编辑器拒绝覆盖磁盘版本。先复制需要保留的改动，再决定是否放弃本地草稿。

| 快捷键 | 操作 |
| --- | --- |
| F12 或 Ctrl+单击 | 跳转到定义。在定义上执行时列出引用 |
| Shift+F12 或 Ctrl+Shift+单击 | 查找引用，用方向键和回车选择位置 |
| Ctrl+F，F3，Shift+F3 | 字面查找、下一个、上一个 |
| Ctrl+H | 输入查找内容，回车后输入替换内容，逐项替换 |
| Ctrl+G | 跳到行号 |
| Ctrl+Shift+反斜杠 | 跳到配对的 XML 标签、圆括号、方括号或花括号 |
| Ctrl+左 / 右，配合 Shift | 按词移动或扩展选区 |
| Ctrl+Backspace / Delete | 向前或向后删除一组连续的标识符字符、空格或标点 |
| Ctrl+L | 选中当前行，重复按可向下扩展 |
| Ctrl+D | 选中当前词，再按追加下一处相同内容 |
| Alt+单击 | 增加或移除光标 |
| Ctrl+Shift+[ / Ctrl+Shift+] | 折叠或展开当前行开始的代码块 |
| Ctrl+J / Ctrl+Space | 请求本地补全。输入法占用空格组合键时可以用 Ctrl+J |
| Home | 在本行首个非空白字符和行首间切换 |
| Tab / Shift+Tab | 缩进或反缩进，多行调整可一次撤销 |
| Ctrl+上 / 下 | 保持光标位置并逐行滚动 |
| Esc | 取消查找或退出输入框 |
| Ctrl+S，Ctrl+Z，Ctrl+Y | 保存、撤销、重做 |
| Ctrl+滚轮，Ctrl+加减键，Ctrl+0 | 缩放、恢复字号 |
| Shift+滚轮 | 横向滚动 |
| Ctrl+Tab，Ctrl+Shift+Tab，Ctrl+W | 切换或关闭工作台标签 |

单击行号选中整行，按住拖动可跨行选择。Shift 加单击行号扩展到目标行。标签栏聚焦时，左右方向键、Home 和 End 可切换标签。长文件名优先保留扩展名。

在 Git 仓库内，光标停留在已提交的代码行时，行尾显示作者、日期和提交摘要。悬停查看详情，单击提示或卡片可在工作台的 Git 日志标签中定位提交。日志支持查找已加载的提交、跳转到父提交，以及点击变更文件查看差异。

文件显示时，工作台立即在后台调用本地 Git，预取光标所在的 1,024 行。块内换行直接读取内存，查询尚未完成时复用同一个任务。保存、重载、编辑或隐藏文件时会使缓存失效。查询成功后 60 秒、失败后 3 秒，下次换行会重新查询。单次 Git 进程最长运行 1.5 秒。文件有未保存的编辑、当前行尚未提交、选区或多光标正在使用、行尾空间不足时会隐藏提示。工作区文件或 HEAD 中的文件超过 8 MiB、配置了自定义 Git 过滤器或本地历史不可用时跳过查询。

编辑器根据开头 32 KiB 内最多 512 行推断制表符或空格缩进。缩进线、Tab 和状态栏使用相同设置。代码文件支持成对符号、选区包裹和智能换行。输入法提交和粘贴保留原文，不触发自动补全。选区包裹和批量缩进单次最多 16 MiB。

括号匹配在光标附近扫描最多 64 KiB。它会跳过常见引号和注释，但不能完整识别所有语言的多行字符串、正则表达式和模板插值。超出扫描范围时不跳转。

## 浏览和批量修改

单击行号旁的箭头折叠代码块，折叠行末显示隐藏行数。XML 按标签名配对折叠，其他文件按括号、注释和缩进推断，每次最多向后读取 1 MiB。查找或跳转到隐藏行时展开对应范围。编辑、撤销或重做会移动未受影响的折叠区，修改涉及的折叠区会展开。高精度纵向滚动保留不足一行的位移。

在 XML 文件中，把光标放在开始或结束标签内可以同时突出显示两个标签名。竖线标示当前多行元素的范围。配对高亮和跳转使用光标附近最多 64 KiB 的内容，超出范围时可能无法匹配。Windows 原生编辑器默认关闭代码连字，方便逐字符辨认 `<!--` 和 `-->`。可在编辑器字号旁开启连字。

多光标支持输入、删除、复制、剪切、粘贴和撤销。粘贴的行数与光标数一致时按文档顺序逐行分配，否则每个光标插入相同内容。Esc 或普通导航可回到单光标。状态栏显示当前光标数量。最多 256 个光标，一次插入合计不超过 16 MiB。多处修改共享一条撤销记录，不复制相距较远的光标之间的文本。

补全在输入标识符或点号并停顿约 105 ms 后触发。方向键选择，Tab 或单击接受，Esc 关闭。主动请求或移动过候选选区后也可以用回车接受。自动弹出的列表不会拦截普通回车换行。输入法组词、查找框和多光标模式不自动弹出建议。

补全只使用光标附近最多 24 KiB 的当前编辑内容，Tree-sitter 在后台解析。Java 可根据局部声明、参数、字段、简单调用链和部分常用标准库推断成员。其他已支持的编程语言提供关键词和文件内标识符等建议。此版本没有跨文件类型解析、项目依赖索引或重载推断。

Markdown、SVG、表格和 Mermaid 等预览保留原有视图。非 Windows 环境或原生初始化失败时，工作台沿用网页编辑与只读预览。超过 16 MiB 的文本优先走原生路径，回退时只显示开头 64 KiB，不允许写回该片段。

## 实现与限制

- Tauri 在项目根目录内校验规范路径，按工作台窗口和路径管理会话。Win32 子窗口使用 WS_CHILD，依附于现有工作台窗口。前端传递物理像素位置、大小和遮挡区域，标签切换时隐藏控件。菜单和浮层通过窗口区域裁剪让出空间。
- 一个原生会话独占文件写入租约。普通编辑不通过 WebView 传全文。工作台接收光标、脏状态、保存结果和快捷键事件。暂时卸载的脏文档保留到保存或明确放弃。
- 文档使用按字节、换行和 UTF-16 单元累计的 AVL Piece Tree。快照与新增内容写入临时文件。完整快照约占一个原文件大小，保存时另需目标目录内的临时输出空间。索引、撤销记录和页缓存仍需内存。
- 超过 8 MiB 时先显示只读前缀和准备状态，完整快照验证成功后恢复目标行。复制和剪切单次选区上限为 16 MiB。
- 原生编辑器崩溃恢复默认关闭。启用后，新会话向 %LOCALAPPDATA%\Krosna\native-recovery 写入明文编辑日志，每份文件最多 64 MiB。保存或明确放弃后清除日志内容。崩溃后启用该选项并重新打开同一路径，可选择恢复。磁盘基线不匹配时无法自动重放。
- DirectWrite 使用捆绑的 Geist Mono，失败时回退到 Consolas。Direct2D 绘制可见区域，默认软件渲染，可用 KROSNA_EDITOR_RENDERER=auto 对比。后台按视口和有限上文着色，XML 使用可处理不完整片段的词法扫描器，Java、YAML、JS/JSX、TS/TSX、Rust、Python、Go、C/C++ 和 JSON 使用 Tree-sitter。超长行和跨视口的多行结构可能缺少高亮。尚未实现语义补全和屏幕阅读器专用文本接口。

## 验证

在项目根目录运行以下命令。

~~~powershell
pnpm run build
pnpm exec vitest run --maxWorkers=4 --testTimeout=30000
cargo test --manifest-path src-tauri/Cargo.toml --lib -- --test-threads=4
cargo test --manifest-path crates/native-editor/Cargo.toml
cargo clippy --manifest-path crates/native-editor/Cargo.toml --tests -- -D warnings
cargo run --manifest-path src-tauri/Cargo.toml --example editor_surface_probe
$env:KROSNA_BENCH_MIB = "300"
cargo test --release --manifest-path crates/native-editor/Cargo.toml --test workbench -- --nocapture
cargo test --release --manifest-path crates/native-editor/Cargo.toml --lib benchmark_document -- --ignored --nocapture
cargo test --release --manifest-path crates/native-editor/Cargo.toml --lib benchmark_viewport -- --ignored --nocapture
~~~

Windows 的 editor_surface_probe 会短暂显示一个独立的测试面板，使用临时 WebView2 配置和合成 Java 文件。它检查首帧稳定后的编辑器背景、文本笔画、WebView 重绘、菜单留空区域，以及隐藏和重新显示后的颜色。测试需要可见的交互式桌面。WRY_WEBVIEW 宿主和编辑器都要启用 WS_CLIPSIBLINGS，否则即使子窗口的位置和可见状态正确，网页仍可能盖住代码。

2026-12-14 本机一次发布构建测试中，300 MiB 合成文件从创建编辑线程到预览状态约 71 ms，到完整文档状态约 468 ms。测试向文件末段输入“你好🦀”，保存确认约 688 ms，并校验全文长度和 BLAKE3。测试使用隐藏父窗口及真实跨线程子窗口，未测量用户点击到可见首帧的延迟、输入法候选框或显示器刷新率。单次数据不能用于推算 P95。
