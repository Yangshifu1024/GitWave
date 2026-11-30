# GitWave v0.12.2 GPUI Kit 迁移交接

## 当前状态

迁移分支为 `feature/gpui-workbench`。交接前最新提交为 `1636d00`，记录了 Ubuntu 24.04.5 amd64 容器中 release DEB 的安装、普通用户从桌面入口启动和卸载。独立预览库通过 SQLite `quick_check`，卸载后稳定版与预览版数据库校验值一致。默认发行入口仍为 Tauri。[安装回放](linux-ubuntu-deb-install/result.json)

GPUI 已接入共享 Rust 核心。Linux 已回放自绘标题栏、对话框 Fade 和 History 滚动条，并验证 AppImage 解包模式启动。此前 Linux `make check` 与 40 项 GPUI 测试通过。[逐项验收记录](review.md) · [本地运行说明](../../../src-gpui/README.md)

GitHub Actions 运行 #145 对应 `953186e`。Windows 构建和测试通过。Ubuntu 已通过 release 构建、AppImage 的 Xvfb 启动检查，并上传 DEB 和 AppImage。交接查询时 macOS 仍在等待 runner。产物条目已确认，独立下载验包仍待完成。[CI 运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934) · [DEB](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15400703810) · [AppImage](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15401726882)

## 剩余任务

恢复时按表中顺序执行。每个可独立验证的交付步骤完成后，在验收记录中写明场景、结果与剩余差异，再按分支工作流报告、提交和推送。[迁移计划](plan.md) · [验收记录](review.md)

| 编号 | 任务 | 现状与验收条件 |
| --- | --- | --- |
| F1 | 补齐原版功能与系统集成 | 首个已定位缺口是 `Repository → New worktree`。另外核对 Settings 的 SSH Keys、原生文件选择器、系统菜单、外部终端与编辑器、认证重试及错误恢复。按 v0.12.2 场景记录入口、取消、失败重试和实际副作用。 |
| D1 | 旧版数据与偏好迁移 | 预览已有独立档案和 SQLite 副本入口。验证允许迁移的 WebView 偏好、Workspace 和活动仓库，覆盖重复导入与稳定版数据保护。 |
| D2 | 真实版本升级与回退 | Ubuntu release DEB 安装和卸载已通过。现有升级回退是隔离 dpkg 根演练，使用同一 debug 二进制。用不同的实际构建验证升级、中断重试、回退及数据可读。 |
| U1 | Linux 界面对齐 | 逐项关闭已有回放中记录的字体、间距、菜单、焦点及其他差异。保存同状态截图和交互证据。 |
| U2 | macOS 界面对齐 | 在实机对照标题栏、菜单、快捷键、输入法、焦点和工作台各场景。 |
| U3 | Windows 界面对齐 | 在实机对照自绘窗口按钮、DPI 缩放、快捷键、输入法及工作台各场景。 |
| P1 | 核对 GitHub Actions 产物 | Ubuntu 与 Windows 任务已通过，Ubuntu 两个产物已上传。跟进 macOS 构建，并下载检查 DEB 与 AppImage 的内容、校验值和启动。 |
| P2 | Linux 分发与签名更新 | 验证 AppImage FUSE 挂载启动、arm64 构建与启动、GitWave 发行签名和自更新，以及 DEB/RPM 更新提示。完成随包许可复核。 |
| P3 | macOS 发行验收 | 验证签名、公证、安装、更新及重启。 |
| P4 | Windows 发行验收 | 验证 NSIS 安装、签名、升级及回退。 |
| V1 | 三平台性能与回归验收 | 在相同设备、夹具与缓存条件下比较冷启动、大 History、Diff、滚动和内存，汇总平台构建及回放证据。 |
| C1 | 切换默认入口 | 功能、数据、界面与发行验收均通过后，切换默认入口，再清理 React、Vite 和 WebView 依赖。 |

## 恢复后的第一个交付

从 F1 的 New worktree 开始。静态核对确认原版 Repository 菜单含此入口，Create Worktree 表单包含本地起始分支、新分支名和带目录选择器的位置输入。GPUI 对应入口尚未实现。原版桌面回放与代码改动在交接时均未开始。[原版菜单](../../../src/lib/appMenuSpec.ts) · [原版表单](../../../src/components/ActionBar.tsx) · [GPUI 工作台](../../../src-gpui/src/main.rs)

1. 用独立的 v0.12.2 桌面与临时仓库回放菜单入口、起始分支选择、目录浏览、取消、成功和失败后重试。记录新分支指向、linked worktree 的 HEAD、源工作树和 Workspace 目录记录的变化。[回放基线](baseline.md)
2. 实现 GPUI 入口时复用共享 Git 核心，提交时固定用户打开表单时选中的仓库。共享实现目前先建分支，再建 worktree。先用无效目标路径验证是否留下分支，再决定如何处理重试和失败后的 Git 状态。[共享实现](../../../src-tauri/core/src/infrastructure/git/worktree.rs)
3. 在两端使用独立夹具回放，记录功能结果及留给 U1–U3 的视觉差异。跑 `make check`、GPUI 的格式检查、Clippy 和测试。相关命令见 [GPUI README](../../../src-gpui/README.md)。

调试时优先用 `--preview-profile` 或通过 SQLite `.backup` 生成的数据库副本。副本中保存的仓库路径仍指向实际 Git 仓库，写操作使用专门的测试仓库。[数据副本用法](../../../src-gpui/README.md)
