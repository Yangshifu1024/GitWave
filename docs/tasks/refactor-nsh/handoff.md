# GitWave 纯 Rust NSH 迁移交接

**功能基线** [d83e515](https://github.com/Yangshifu1024/GitWave/commit/d83e5151f85b39c1fb38df3df3eb345ec76d272a) · **后续构建修复** [138b9f2](https://github.com/Yangshifu1024/GitWave/commit/138b9f2ec34ed74cbd918d6488bc18013a85bd77)

迁移目标是在 `main` 上完成纯 Rust NSH 重构。保持原工作台布局，使用 NSH 原始控件和默认外观。保留 `gitwave-core` 中的 Git 与 SQLite 逻辑。每项独立功能验证后更新计划、提交并推送，再汇报进度。以 [迁移计划](https://github.com/Yangshifu1024/GitWave/blob/main/docs/tasks/refactor-nsh/plan.md) 为验收清单。本次任务范围是 NSH 迁移。

## 新环境先做什么

1. 在新 Cloud 环境打开 GitWave 仓库的 `main`，执行 `git fetch origin` 和 `git pull --ff-only`。用 `git merge-base --is-ancestor 138b9f2 HEAD` 确认已包含 GPUI 默认入口的构建修复。
2. 从交接会话的附件下载 `stash-diff-recovery.patch` 并放在新工作区。补丁尚未提交到仓库，包含 `crates/gitwave-ui/src/stashes.rs` 和 `history_view.rs` 的 stash 文件选取和 diff 预览代码。先检查，再应用：

   ```sh
   git status --short
   git apply --check /path/to/stash-diff-recovery.patch
   git apply /path/to/stash-diff-recovery.patch
   git diff --check
   ```

   如果首次检查失败，先用 `git apply --reverse --check /path/to/stash-diff-recovery.patch` 判断是否已应用。若两种检查均失败，查看新环境已有改动及 `main` 的后续提交，再决定如何合并补丁。
3. 使用 NSH CLI **v0.8.0**，确保 `nsh --version` 与 `crates/gitwave-ui/Cargo.toml` 一致。上一执行器用 Rust **1.100.0** 验证；当前仓库没有根目录工具链锁文件。Linux 依赖见 [NSH Linux 文档](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/linux.md)，Ubuntu 24.04 的基础包包括 `libgtk-4-dev`、`libwebkitgtk-6.0-dev` 和 `clang`，GitWave 的其他构建依赖见 [现有 CI](https://github.com/Yangshifu1024/GitWave/blob/main/.github/workflows/ci.yml)。可使用仓库配置的 `cargo-gc` 管理缓存。
4. 先验证 stash diff。切换两条 stash 或两个仓库时确认旧请求结果不会覆盖当前视图。使用一个包含未追踪文件的 stash，确认能列出文件并显示选中文件的 diff。完成后记录验证并提交。

   ```sh
   cargo fmt --all --check
   cargo clippy --locked -p gitwave-ui --all-targets -- -D warnings
   cargo test --locked -p gitwave-core infrastructure::git::stash::tests
   nsh run --target linux
   ```

## 已交付

| 提交 | 内容 |
| --- | --- |
| `bb80b52`、`ab4557a` | 迁移计划、Cargo GC 配置、NSH v0.8.0 的纯 Rust 预览入口 |
| `b383ed6`、`8d35231` | 独立预览数据目录、工作区和仓库选择、History 分页、提交图、文件树与 NSH DiffView |
| `8481b4e`、`63a6fe9`、`feca7a3` | Changes、暂存、取消暂存、丢弃、提交、按代码块和按行编辑索引 |
| `5b3d33d`、`7e032b0` | 分支定位与操作、Fetch、快进 Pull、普通 Push |
| `df3d961` | 文本冲突编辑、暂存解决结果和合并提交 |
| `d83e515` | stash 列表、保存、应用、弹出与删除；按仓库保留草稿及未追踪文件选项 |

NSH 预览从根目录的 `nsh.json` 和 `crates/gitwave-ui/src/lib.rs` 启动，工作台在 `crates/gitwave-ui/src/workbench.rs`。GPUI 入口仍在根 Cargo 项目的 `src/main.rs`。预览使用独立的 `GitWave-NSH-Preview` 数据目录。

## 验证状态

- 已推送里程碑的 NSH UI Clippy 通过。最近两项分别通过 7 项冲突及提交核心测试、10 项 stash 核心测试。基础同步通过 14 项核心测试。
- stash diff 补丁已通过反向应用检查，尚未确认其编译和界面交互。提交 `d83e515` 的三平台 CI 均因 `src/graph.rs` 缺少 `CommitSummary` 导入失败。`138b9f2` 补齐了导入，修复后的 [三平台 CI](https://github.com/Yangshifu1024/GitWave/actions/runs/47170985603) 已启动。
- 上一执行器约有 3 万个僵尸进程，普通命令、编译器和链接器间歇报 `Resource temporarily unavailable (os error 11)`。Linux 原生窗口仍需在新环境启动确认。三平台打包、安装和更新尚待验收。旧环境的单线程和链接器参数属于临时排查，新环境可先用默认构建配置。

## 剩余工作顺序

1. 完成 stash diff 并验证 Linux 原生窗口。用真实仓库验证多工作区切换、键盘操作、History 分页和长 diff，记录一秒内出现可交互窗口的目标是否满足。
2. 补齐同步选项、交互认证、发起和中止合并、继续变基。
3. 迁移 worktree、子模块、标签、设置、快捷键和现有辅助操作。
4. 在 **Linux x64、Windows x64、macOS arm64** 原生 runner 上通过 `nsh package` 验证打包及安装。使用 NSH 自带的 manifest 签名与整应用更新，分支推送保持 Clippy 和测试，打包由版本 tag 触发。[NSH 打包](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/packaging.md) · [NSH 更新](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/app-updates.md)
5. 核心流程和三平台验收通过后，将默认入口切到 NSH，移除旧 GPUI 入口和打包工具。
