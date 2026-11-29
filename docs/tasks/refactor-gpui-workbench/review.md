# GPUI 工作台迁移交付记录

## 第一步 · 可重放的基准数据

已在 Linux 生成两套独立的测试仓库。自动测试对照固定 SHA、315 条提交的分页边界、merge 父提交、中英文 diff 和工作树状态，并验证重复使用已有目录时会保留原数据。审查发现用户的全局 Git ignore 会影响未跟踪文件，以及 Vitest 会误收集 Node 测试；两项均已修正并复测。

Linux 的 `make check` 通过，覆盖格式、lint、类型检查、4 项 Node 测试、417 项前端测试和 418 项 Rust 单测，另有 2 项既有 Rust 测试被忽略。独立的夹具回归测试通过。截图、操作回放和三端视觉一致性有各自的验收记录。[回放基线](baseline.md)

## 第三步 · 共享 Rust 核心

`src-tauri/core` 提供 domain、application、infrastructure 和原有 SQLite migrations。Tauri 入口继续导出原来的模块路径。Cargo 默认成员同时覆盖桌面包和 core；运行 `cargo tree -p gitwave-core` 可核查独立核心的运行时依赖。审查核对了三种平台的凭证存储、Git HTTPS、macOS 窗口依赖，以及版本脚本和 SQL 内容。实编译发现 Tauri 的宏直接使用 serde_json，已在桌面包保留该依赖。

Linux 全量 `make check` 通过。Rust 分别运行桌面包 6 项和 core 412 项，共 418 项通过、2 项既有忽略，前端 417 项通过。macOS 和 Windows 的检查在本步骤限于依赖图。

## 第四步 · GPUI Kit 原生读操作

独立入口从 SQLite 副本读取 Workspace，以仓库为单位持有视图和分页状态。Git 读取在后台运行。可浏览 300 行一页的 History，在目录树选择文件，查看统一或并排 diff。图线和文本差异由 GPUI 绘制，两个列表都只渲染可见行。

Linux X11 原生窗口用相同的 Atlas 和 Beacon 夹具验证了第 315 条提交、库间隔离、默认选中 `docs/greeting.txt`、中文词内高亮和切换 diff 模式。手动选 README.md 并切到 Beacon 再返回时，Atlas 保留原文件和并排模式。只读数据库回归验证了缺失路径不会新建文件，写入尝试会被拒绝。审查发现并修正同 SHA 的过期详情覆盖新选择、临时分页错误丢失已加载前缀，以及默认文件排序的问题。文件名的语言排序和全页面布局仍需对齐。

Linux 的新入口通过格式检查、clippy、4 项单测与实际链接构建，项目的 `make check` 通过。三平台依赖图解析通过。此次交付可用于数据通路验证，界面对照仍有标题栏、侧栏、分栏、菜单、状态栏、主题字体和交互差异。三端基准与候选实机结果分别记录。[运行方法](../../../src-gpui/README.md)
