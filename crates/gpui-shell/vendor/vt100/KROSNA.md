# 本地 vt100 维护说明

来源为 crates.io 的 vt100 0.16.2，保留 MIT LICENSE、README 和运行时依赖。仅供 GPUI 使用。上游没有完整行移出网格时的回调，无法从公开接口获取所有被滚出的样式和换行信息。

本地修改集中于 history.rs、grid.rs、cell.rs、row.rs 和 screen.rs。升级时先比对 Cell 的字节长度与宽字符标志、Row 的换行语义以及 Grid 的备用屏幕行为。压缩数据仅在当前进程内使用，不提供跨版本序列化。回归用例在 src/native/terminal/history_tests.rs，含需单独运行的百万行压力测试。
