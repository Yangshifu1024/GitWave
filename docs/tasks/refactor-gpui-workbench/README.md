# GPUI 工作台迁移回放归档

GitWave 自 v1.0.0 起默认使用 GPUI 工作台，稳定版继续使用 `GitWave/state.db`。C1 的三平台托管发行演练覆盖了 Linux 安装包启动、Windows NSIS 升级与回退、macOS 签名与公证，以及更新清单和发行签名。[迁移合入](https://github.com/Yangshifu1024/GitWave/pull/280) · [C1 发行演练](https://github.com/Yangshifu1024/GitWave/actions/runs/46821778710)

Linux 软件渲染下，10,000 条多轨提交的冷缓存首屏样本均满足项目确认的 1 秒门槛。macOS 和 Windows 的实机交接范围见原交接文档。[验收报告](https://github.com/Yangshifu1024/GitWave/blob/0465edcc05cdd6b14b9f3e7285a08ce54ee7fe05/docs/tasks/refactor-gpui-workbench/review.md) · [交接文档](https://github.com/Yangshifu1024/GitWave/blob/0465edcc05cdd6b14b9f3e7285a08ce54ee7fe05/docs/tasks/refactor-gpui-workbench/handoff.md)

完整的 Tauri 对照脚本、夹具、截图和结果保存在 v1.1.0 对应的提交 `0465edcc`。从该提交查看回放说明及配套文件。[完整归档](https://github.com/Yangshifu1024/GitWave/tree/0465edcc05cdd6b14b9f3e7285a08ce54ee7fe05/docs/tasks/refactor-gpui-workbench) · [回放基线](https://github.com/Yangshifu1024/GitWave/blob/0465edcc05cdd6b14b9f3e7285a08ce54ee7fe05/docs/tasks/refactor-gpui-workbench/baseline.md) · [历史工作流](https://github.com/Yangshifu1024/GitWave/blob/0465edcc05cdd6b14b9f3e7285a08ce54ee7fe05/.github/workflows/gpui-desktop-replay.yml)

当前运行、打包和备份方式见[原生构建说明](../../native-build.md)。
