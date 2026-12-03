# GitWave 纯 Rust NSH 迁移

从 `main` 的 Rust GPUI 版本迁移到 NSH。沿用现有工作台布局和操作流程，使用 NSH 原始控件及默认外观。每个可独立验证的步骤完成后，更新本清单并提交到 `main`。

- [ ] 固定 NSH 版本，搭建可编译、可启动的纯 Rust 桌面入口。
  - [x] 固定 NSH v0.8.0，接入 Rust 根组件，添加开发运行说明。
  - [ ] 验证 Linux 原生窗口实际启动。
- [ ] 接通只读工作台，覆盖工作区、仓库列表、History、提交图、文件树和 diff。
  - [x] 接独立预览工作区、选仓、历史分页、提交图、文件树和 NSH DiffView。
  - [x] 使用 NSH 原生对话框创建工作区，并保存工作区和仓库选择。
  - [ ] 验证原生窗口中的多工作区切换、键盘操作与大仓库滚动。
- [ ] 迁移 Changes 写入流程，覆盖暂存、提交、分支、同步和冲突处理。
  - [x] 接入文件级暂存、取消暂存、提交和按仓库保存会话草稿。
  - [x] 接入批量暂存、批量取消暂存，以及带确认的丢弃文件变更。
  - [x] 接入按代码块、按行暂存与取消暂存，操作前验证补丁与当前预览匹配。
  - [x] 对提交锁定并核验 HEAD、目标引用和索引，测试重命名及字面文件名取消暂存。
  - [x] 接入本地与远端分支定位和切换、本地分支创建、重命名与删除，复用核心层确认与过期检查。
  - [x] 接入基础 Fetch、快进 Pull 和普通 Push，确认同步目标并按仓库提供取消。
  - [x] 接入文本冲突编辑、暂存解决结果与合并提交。
  - [ ] 补充同步选项、交互式凭据输入，以及发起或中止合并和继续变基。
- [ ] 补齐 stash、worktree、子模块、标签、设置、快捷键以及现有辅助操作。
  - [x] 接入 stash 列表、保存、应用、弹出与删除，保留按仓库记录的保存草稿和范围。
  - [ ] 接入 stash 详情与 diff。
- [ ] 接入三平台打包与整应用更新，验证安装、启动及更新。
- [ ] 将 NSH 切为默认入口，移除 GPUI 打包及运行工具，完成核心流程回归。

## 实现与验收

- 从 NSH 官方 Rust 模板起步，固定 CLI 和对应 crate 版本。直接接入 `gitwave-core`，沿用现有 Git 操作和 SQLite 数据结构。读取 Git 与 diff 的阻塞工作放在后台，结果按仓库和当前选择更新。
- 保留顶部操作区、侧栏、上方提交历史、下方文件树与 diff、底部状态栏。先用真实仓库验证分页、虚拟列表、长 diff、键盘导航和多仓库切换。继续采用此前约定的一秒内出现可交互窗口的目标。
- 核心测试覆盖打开工作区、选择提交与 diff、暂存和提交。涉及冲突和仓库写入的验收使用临时仓库并同时核对 Git 结果。
- 分支推送运行 Clippy 和测试。版本 tag 在 macOS arm64、Windows x64、Linux x64 的原生 runner 上调用 `nsh package`。使用 NSH 自带 manifest 签名和 Rust 更新库，安装包格式及更新路径分别验收。

[NSH Rust 文档](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/rust.md) · [打包](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/packaging.md) · [更新](https://github.com/longbridge/nsh/blob/v0.8.0/website/docs/app-updates.md)
