# GPUI 工作台迁移交付记录

## 第一步 · 可重放的基准数据

已在 Linux 生成两套独立的测试仓库。自动测试对照固定 SHA、315 条提交的分页边界、merge 父提交、中英文 diff 和工作树状态，并验证重复使用已有目录时会保留原数据。审查发现用户的全局 Git ignore 会影响未跟踪文件，以及 Vitest 会误收集 Node 测试；两项均已修正并复测。

Linux 的 `make check` 通过，覆盖格式、lint、类型检查、4 项 Node 测试、417 项前端测试和 418 项 Rust 单测，另有 2 项既有 Rust 测试被忽略。独立的夹具回归测试通过。截图、操作回放和三端视觉一致性有各自的验收记录。[回放基线](baseline.md)

## 第三步 · 共享 Rust 核心

`src-tauri/core` 提供 domain、application、infrastructure 和原有 SQLite migrations。Tauri 入口继续导出原来的模块路径。Cargo 默认成员同时覆盖桌面包和 core；运行 `cargo tree -p gitwave-core` 可核查独立核心的运行时依赖。审查核对了三种平台的凭证存储、Git HTTPS、macOS 窗口依赖，以及版本脚本和 SQL 内容。实编译发现 Tauri 的宏直接使用 serde_json，已在桌面包保留该依赖。

Linux 全量 `make check` 通过。Rust 分别运行桌面包 6 项和 core 412 项，共 418 项通过、2 项既有忽略，前端 417 项通过。macOS 和 Windows 的检查在本步骤限于依赖图。
