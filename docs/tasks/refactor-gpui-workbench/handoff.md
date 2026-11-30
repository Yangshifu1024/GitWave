# GitWave v0.12.2 GPUI Kit 迁移交接

## 当前状态

迁移分支为 `feature/gpui-workbench`。交接前最新提交为 `1636d00`，记录了 Ubuntu 24.04.5 amd64 容器中 release DEB 的安装、普通用户从桌面入口启动和卸载。独立预览库通过 SQLite `quick_check`，卸载后稳定版与预览版数据库校验值一致。默认发行入口仍为 Tauri。[安装回放](linux-ubuntu-deb-install/result.json)

GPUI 已接入共享 Rust 核心。Linux 已回放自绘标题栏、对话框 Fade 和 History 滚动条，并验证 AppImage 解包模式启动。此前 Linux `make check` 与 40 项 GPUI 测试通过。[逐项验收记录](review.md) · [本地运行说明](../../../src-gpui/README.md)

GitHub Actions 运行 #145 对应 `953186e`。Windows 构建和测试通过。Ubuntu 已通过 release 构建、AppImage 的 Xvfb 启动检查，并上传 DEB 和 AppImage。交接查询时 macOS 仍在等待 runner。产物条目已确认，独立下载验包仍待完成。[CI 运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934) · [DEB](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15400703810) · [AppImage](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15401726882)

## 剩余任务

恢复时按表中顺序执行。每个可独立验证的交付步骤完成后，在验收记录中写明场景、结果与剩余差异，再按分支工作流报告、提交和推送。[迁移计划](plan.md) · [验收记录](review.md)

| 编号 | 任务 | 现状与验收条件 |
| --- | --- | --- |
| F1 | 补齐原版功能与系统集成 | New worktree 的菜单、表单、固定仓库和失败回滚已实现。回滚只清理本次新建的管理目录，已有 worktree 和越界名称不会被删除。Settings → SSH Keys、Repository → Git LFS 和 Git hooks 已接到共享实现。hooks 只编辑脚本，不执行。桌面点击回放未做。原生文件选择器的六个原版入口已在代码里对齐，实机 portal 回放未做。Repository → Fetch 已在 Linux 菜单和 macOS 系统菜单中接上，没有仓库或同步进行中时禁用，点击走现有获取。外部终端和编辑器已在工具栏接上共享启动；选择存在预览档案，不读旧版 localStorage。启动失败用状态提示，扫不到程序时显示未发现。没有点开真实终端或编辑器。获取、拉取、推送、克隆和删除远端分支的认证失败会打开一次凭证框；再失败、后台刷新和缺少远端参数都不弹。侧栏 worktree 列表可以切换和移除；已在 Workspace 中的路径直接打开，不重复添加。子模块可以初始化、更新、添加和停用；更新和添加在认证失败时只弹一次框。侧栏标签可以跳到对应提交，右键删除要确认。reflog 面板尚未迁移。桌面点击回放未做。 |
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

## 恢复后的下一个交付

New worktree 的代码和核心测试已经落地，见验收记录。无效路径会留下 worktree 管理目录；失败路径现在删掉本次新建的分支和该目录，已有分支保留，同名可以重试。打开表单时选中的仓库在提交时保持不变，Workspace 仓库列表不因创建而增加。

Settings → SSH Keys 已落地：行内添加和测试、失败后保持表单、Escape 不关闭设置对话框，以及 Windows 上启动 agent 后最多 8 次、每次间隔 2 秒的轮询。桌面点击回放未做。

Repository → Git LFS 已落地：没有仓库时菜单禁用；对话框查询活动仓库的 LFS 状态，安装过滤器，并增删 `.gitattributes` 模式。空白模式不能提交。桌面点击回放未做。

Repository → Git hooks 已落地：没有仓库时菜单禁用；对话框列出并编辑 hook 脚本，不执行它们。空白的 `pre-commit` 可以插入原版示例。切换活动仓库会清空编辑区。桌面点击回放未做。

原生文件选择器的六个原版入口已在代码里对齐：初始化、克隆、添加本地仓库、新建 worktree、重新关联和 SSH 密钥。实机 portal 回放未做。选择器失败时 GPUI 会把错误留在表单上，原版只写控制台。

Repository → Fetch 已落地：没有仓库或同步进行中时菜单项禁用；点击调用现有获取。macOS 系统菜单只在仓库或同步状态变化时重建。没有做菜单点击回放。

外部终端和编辑器已落地：没有仓库或上一次启动未结束时禁用；只有启动成功才记住选择，终端和编辑器分开存在预览档案。旧版 localStorage 选择尚未迁入。没有点开真实程序。

认证重试已落地：获取、拉取、推送、克隆和删除远端分支在 HTTP 认证失败时弹一次框。提交后只重试一次，关掉按取消处理。后台刷新不弹框。子模块的更新和添加也走这一次提示。没有做凭证框的桌面回放。

侧栏 worktree 列表已落地：主工作树不能切换或移除。切换会打开已有仓库，或把新路径加入 Workspace。移除不删除 Workspace 条目。没有做桌面点击回放。

子模块侧栏已落地：未初始化的显示初始化，已初始化的可以更新或同步，并要确认后才停用。添加需要 URL 和路径。更新和添加遇到认证失败只弹一次框，HTTP(S) 重试限制在该来源。没有做桌面点击回放。

侧栏标签已落地：默认收起，查出标签后才能展开。点一行会切到历史并定位那次提交。和当前选中提交一致的行会高亮。右键可以删除，确认后只删标签引用。查询按这个仓库视图自己的路径。没有做桌面点击回放。

下一项是 reflog 面板。已落地功能的桌面点击回放仍待补。[验收记录](review.md)

调试时优先用 `--preview-profile` 或通过 SQLite `.backup` 生成的数据库副本。副本中保存的仓库路径仍指向实际 Git 仓库，写操作使用专门的测试仓库。[数据副本用法](../../../src-gpui/README.md)
