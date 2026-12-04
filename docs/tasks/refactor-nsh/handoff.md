# GitWave 纯 Rust NSH 迁移交接

**功能基线** [d83e515](https://github.com/Yangshifu1024/GitWave/commit/d83e5151f85b39c1fb38df3df3eb345ec76d272a) · **后续构建修复** [138b9f2](https://github.com/Yangshifu1024/GitWave/commit/138b9f2ec34ed74cbd918d6488bc18013a85bd77)

迁移目标是在 `main` 上完成纯 Rust NSH 重构。用 NSH 原生控件复刻 GPUI 的工作台、标题栏、顶部操作区、侧栏和设置。保留 `gitwave-core` 中的 Git 与 SQLite 逻辑。每项独立功能验证后更新计划、提交并推送，再汇报进度。以 [迁移计划](https://github.com/Yangshifu1024/GitWave/blob/main/docs/tasks/refactor-nsh/plan.md) 为验收清单。本次任务范围是 NSH 迁移。

## 当前 Cloud 工作区

- 在现有 `work` 分支上开发。使用 `source /workspace/.gitwave-dev/activate.sh` 加载 Rust 1.100.1、NSH 0.8.0 及 GTK 依赖，再执行 `make check` 或 `nsh run --target linux`。可复用环境配置已保存为待发布的草稿。
- [迁移计划](./plan.md) 记录了 Linux 原生窗口逐项验收结果。工作区数据保存在独立的 `GitWave-NSH-Preview` 目录。测试使用单独的 XDG 目录及临时 Git 仓库。
- 验证工作流在 Linux x64、Windows x64 和 macOS arm64 上使用临时密钥和回环源，核对了安装、签名更新、更新后的启动及 SQLite 数据。 [验证工作流](../../../.github/workflows/nsh-package-check.yml) · [三平台验收](https://github.com/Yangshifu1024/GitWave/actions/runs/47242771190)

## 在新 Cloud 环境复测

在环境设置中审核并发布可复用配置，再用该版本启动新实例。安装脚本准备 Rust、NSH CLI、Linux 构建依赖及 GTK schema，并在有 Fontconfig 工具时预热字体缓存。在 GitWave checkout 中执行以下命令。

```sh
source /workspace/.gitwave-dev/activate.sh
make check
nsh run --target linux
```

验收使用临时 Git 仓库和独立的 XDG 数据与配置目录。Linux 原生窗口测试覆盖 stash diff、提交与索引、同步、合并与变基、布局、仓库管理和 AI。每项已验证的 Git 结果和界面操作记录在迁移计划里。 [验收清单](./plan.md)

## 已推送的基线

| 提交 | 内容 |
| --- | --- |
| `bb80b52`、`ab4557a` | 迁移计划、Cargo GC 配置、NSH v0.8.0 的纯 Rust 预览入口 |
| `b383ed6`、`8d35231` | 独立预览数据目录、工作区和仓库选择、History 分页、提交图、文件树与 NSH DiffView |
| `8481b4e`、`63a6fe9`、`feca7a3` | Changes、暂存、取消暂存、丢弃、提交、按代码块和按行编辑索引 |
| `5b3d33d`、`7e032b0` | 分支定位与操作、Fetch、快进 Pull、普通 Push |
| `df3d961` | 文本冲突编辑、暂存解决结果和合并提交 |
| `d83e515` | stash 列表、保存、应用、弹出与删除；按仓库保留草稿及未追踪文件选项 |

NSH 预览从根目录的 `nsh.json` 和 `crates/gitwave-ui/src/lib.rs` 启动，工作台在 `crates/gitwave-ui/src/workbench.rs`。开发使用独立的 `GitWave-NSH-Preview` 数据目录。安装包使用既有的 `GitWave/state.db`，并导入 GPUI 的布局与设置。

## 当前验收状态

- Linux x64 已验证解包启动和回环源签名更新，核对了更新后二进制和 SQLite 数据。功能候选包响应 Changes 快捷键，500 次提交的性能样本中有冷启动超过一秒。
- 三平台安装及签名更新已有通过记录。本轮 Windows 常规 CI 核验了工作区导出覆盖修复。 [Windows 验证](https://github.com/Yangshifu1024/GitWave/actions/runs/47255233506)
- NSH 已成为默认入口。本地工作台和设置回归通过，迁移 PR 继续记录最终提交的三平台验收。正式发布需配置更新源和发布签名。 [迁移 PR](https://github.com/Yangshifu1024/GitWave/pull/309) · [验收清单](./plan.md)
