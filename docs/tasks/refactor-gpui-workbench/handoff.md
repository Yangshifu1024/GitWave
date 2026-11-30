# GitWave v0.12.2 GPUI Kit 迁移交接

## 当前状态

迁移分支为 `feature/gpui-workbench`。交接前最新提交为 `1636d00`，记录了 Ubuntu 24.04.5 amd64 容器中 release DEB 的安装、普通用户从桌面入口启动和卸载。独立预览库通过 SQLite `quick_check`，卸载后稳定版与预览版数据库校验值一致。默认发行入口仍为 Tauri。[安装回放](linux-ubuntu-deb-install/result.json)

GPUI 已接入共享 Rust 核心。Linux 已回放自绘标题栏、对话框 Fade 和 History 滚动条，并验证 AppImage 解包模式启动。此前 Linux `make check` 与 40 项 GPUI 测试通过。[逐项验收记录](review.md) · [本地运行说明](../../../src-gpui/README.md)

GitHub Actions 运行 #145 对应 `953186e`。Windows 构建和测试通过。Ubuntu 已通过 release 构建、AppImage 的 Xvfb 启动检查，并上传 DEB 和 AppImage。交接查询时 macOS 仍在等待 runner。产物条目已确认，独立下载验包仍待完成。[CI 运行](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934) · [DEB](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15400703810) · [AppImage](https://github.com/Yangshifu1024/GitWave/actions/runs/46465395934/artifacts/15401726882)

## 剩余任务

恢复时按表中顺序执行。每个可独立验证的交付步骤完成后，在验收记录中写明场景、结果与剩余差异，再按分支工作流报告、提交和推送。[迁移计划](plan.md) · [验收记录](review.md)

| 编号 | 任务 | 现状与验收条件 |
| --- | --- | --- |
| F1 | 补齐原版功能与系统集成 | New worktree 的菜单、表单、固定仓库和失败回滚已实现。回滚只清理本次新建的管理目录，已有 worktree 和越界名称不会被删除。Linux 上已点开菜单：起始分支显示 `main`，Escape 取消不留下分支，把目录指到文件时表单留着并回滚，换有效目录后同一分支名创建成功。目录是键入的，没有走文件选择器 portal。Settings → SSH Keys 已在 Linux 上点开：没有 ssh-agent 时显示未运行，说明指向 `eval $(ssh-agent)`，没有 Windows 的启动按钮。加号打开添加表单。键入不存在的私钥后，指针放在 Add 上点击没有提交；从路径框 Tab 到 Add 再按 Space，表单留下 agent 未运行的错误，路径还在。Escape 只关掉表单，设置对话框仍停在 SSH Keys。没有点浏览。Repository → Git LFS 已在 Linux 上点开：菜单进入对话框，空白模式按 Enter 留在表单并提示先输入模式，`*.replay-lfs` 写入 `.gitattributes` 并出现在列表里。Shift+Tab 再按 Space 去掉这一行，再同样安装本地过滤器。指针点在 Install 文字和移除图标上没有执行。去掉模式后留下空的 `.gitattributes`。Repository → Git hooks 已在 Linux 上点开：菜单进入对话框，Tab 再按 Space 选中 pre-commit。指针点在 Insert sample 文字上没有插入；再往下一点击中按钮，示例出现在编辑区。保存后写入 `.git/hooks/pre-commit`，权限 0755，状态栏提示已保存。没有执行脚本，提交历史仍是原来的 seed。Escape 关闭对话框。Tab 从编辑区直接到 Save，没有停在 Insert sample。新建 worktree 的目录按钮已在 Linux 上打开 portal 的 Open Folder。取消后 Location 仍是占位符。点侧栏 Desktop 再点 Create worktree 后，Location 变成 `/tmp/gw-wt-home/Desktop`。Escape 关掉表单，没有新建分支或 worktree。停在 Recent 时接受按钮是浅色，地址栏键入路径后按回车没有进入该目录。初始化、克隆和添加本地仓库的目录按钮，以及 SSH 密钥的文件按钮，已在 Linux 上打开 portal。初始化点 Cancel 后 Location 仍是 `/Users/me/projects/new`。选中 Desktop 后，初始化和克隆把路径写成 `/tmp/gw-wt-home/Desktop`，添加把该路径放进 Selected (1)，输入框占位符还在。SSH 的 Open File 把 `/tmp/gw-wt-home/Desktop/replay-key` 写入密钥路径。Escape 关掉这些表单，没有新建仓库，也没有执行 ssh-add。重新关联已点开：启动后 linked 标签变淡，右键提示 missing，菜单有 Relink…。表单预填被删掉的目录，Relink 按钮是实心。Tab 再按 Space 打开 Open Folder，接受按钮写着 Relink。对选择器按 Escape 后路径不变，再按 Escape 关掉表单，没有点提交。档案里这一行仍是 active。测试连接已点开：表单预填 github.com 和 git。改成 127.0.0.1 和 replay 后，Tab 再按 Space，结果是 Failed，原文 ssh: connect to host 127.0.0.1 port 22: Connection refused。页面仍显示 ssh-agent 未运行。没有点 Close。Repository → Fetch 已在 Linux 上点开：菜单项在 Add 和 LFS 之间。没有远端时点击后状态栏显示 Fetched，历史仍是 seed。加上本地 origin 并在另一份克隆推进 main 后再次点击，历史出现 origin/main 的 fetch-replay，本地 HEAD 仍是 seed。没有仓库或同步进行中时禁用，以及认证失败弹框，这次没有在桌面点开。macOS 系统菜单只在仓库或同步状态变化时重建。外部终端和编辑器已在工具栏接上共享启动；选择存在预览档案，不读旧版 localStorage。启动失败用状态提示，扫不到程序时显示未发现。没有点开真实终端或编辑器。获取、拉取、推送、克隆和删除远端分支的认证失败会打开一次凭证框；再失败、后台刷新和缺少远端参数都不弹。侧栏 worktree 已在 Linux 上点开：主工作树只有 main 标记。点 replay-wt 的切换图标后，Workspace 新增 linked 标签并切过去，HEAD 变为 replay-wt，变更数从 1 变为 0。回到 seed 后点移除，git worktree 只剩主工作树，目录被删掉，linked 标签和档案里的仓库行还在，这次没有标成 Missing。图标正中点击没有执行，指针再往下一点才点中。已在 Workspace 中的路径直接打开，以及丢失条目不挡住后面的检出，这次没有在桌面点开。子模块可以初始化、更新、添加和停用；更新和添加占住同步槽，认证失败只弹一次框，超时后界面会放开。切走仓库会关掉还开着的凭证框和停用确认，不再挡住获取；隐藏的检出不会再弹框，进行中的传输回来后仍然占着按钮。侧栏标签已在 Linux 上点开：有标签时默认收起。点开后 `replay-tag` 指向 `eaeb70e`。点这一行切到历史并选中 seed，提交详情仍在。右键菜单上方是标签名，下面是 Delete tag。点在 Delete tag 文字上没有打开确认；再往下一点打开。确认后只删掉标签引用，提交还在，列表回到 No tags yet。恢复面板已在 Linux 上点开：默认收起，点开后范围是 HEAD，列表有一条 Initial commit。选中后详情是 commit (initial): seed。点 Recovery branch 打开对话框，名称预填 recovery-eaeb70e。点在 Create branch 文字上没有提交；指针再往下一点后创建成功，HEAD 仍是 main，状态栏提示已创建。没有切换到当前分支范围，没有点硬重置，也没有点 AI explain。子模块已在 Linux 上点开：Add submodule 打开表单。点在 URL 框里没有聚焦，指针再往下一点写入 `file:///tmp/gw-sub-src` 和 `vendor/replay`。点在 Add 文字上没有提交，再往下一点后暂存 `.gitmodules` 和检出，状态栏提示已添加、待提交，HEAD 仍是 seed。点在 Deinit 文字上没有打开确认，再往下一点确认后配置项被删，检出和 `.gitmodules` 还在。点在 Init 文字上没有执行，再往下一点后配置项回到原来的 URL。没有点 Update，也没有打开凭证框。侧栏远端已在 Linux 上点开：默认收起。展开后 origin 指向 `/tmp/gw-fetch-origin`。右键有 Fetch、Edit… 和 Remove。点在 Fetch 文字上没有获取，再往下一点打开了编辑框且没有保存。Tab 再按 Space 后状态栏显示 Fetched from origin，HEAD 仍是 seed。标题右键打开添加表单，回车加入 `replay-remote`。点在名称附近的右键打开的是 origin 的删除确认，确认后只去掉 origin，本地提交还在。点在 URL 一行上才打开 `replay-remote` 的菜单，确认后删掉它，再用同一表单把 origin 加回原地址。没有改推送地址，也没有打开凭证框。侧栏 Stash 已在 Linux 上点开。暂存的子模块目录让保存失败，错误留在表单上，仓库没有变化。移开这次暂存后，工具栏 Stash 写入 `replay-stash`，变更数从 2 变成 0，HEAD 仍是 seed。详情里能看到 `replay-note.txt` 的新增行。点在详情里的 Apply 文字上没有执行，再往下一点后状态栏显示 Stash applied，stash 还在，文件回到工作区。工作区不干净时再点 Apply，会提示可能冲突；Escape 关掉，没有继续。删除确认写着两条文件名，确认后状态栏显示 Stash deleted，文件还在，`git stash list` 为空。没有点 Apply & delete。随后把子模块暂存恢复回去。侧栏分支已在 Linux 上点开。点在 recovery-eaeb70e 的文字上打开的是 main 的菜单，历史选中 seed。再往下一点打开 replay-wt 的菜单，含 Merge、Rebase 和 Interactive rebase。从这条菜单新建 `replay-branch`，当前分支仍是 main，状态栏显示 Created branch replay-branch from replay-wt。工作区有 3 处未提交改动时，Checkout 打开 Switch to replay-branch?，没有点 Discard 或 Stash & switch，HEAD 仍是 main。删除确认写着 replay-branch，远端复选框未勾选。点在红色 Delete 下方确认后，状态栏显示 Deleted replay-branch，LOCAL 回到 3 条，工作区未变。没有点 Push、New Tag、Tracking、Rename、Merge 或 Rebase。工具栏 Terminal 已在 Linux 上点开：菜单列出 Xfce Terminal，点开后进程是 `xfce4-terminal --working-directory /tmp/gw-wt-repo`，提示符停在这个仓库。偏好写成 `terminal|xfce4-terminal`，按钮改成这个名字并标 Current，再点名字会再开一个。本机没有受支持的编辑器，Editor 菜单只有禁用的 No supported editor detected。工具栏 Fetch 对本地 HTTP 远端 auth-replay 弹出 Authentication required。空表单的 Save and retry 是浅色，记住钥匙串默认勾选。点在说明上可以取消勾选。错误口令提交后不再出现第二次凭证框，而是错误对话框，写着 too many redirects or authentication replays，状态栏是 Fetch failed。正确口令且不记住时状态栏变成 Fetched，跟踪引用停在同一提交 eaeb70e，git credential fill 读不到口令。再次获取会再弹框。点 Cancel 后操作历史记 Fetch Cancelled，状态栏仍不改成 Cancelled。测完已删除这个远端，origin 还在。点在 Save and retry 文字上没有提交，点在按钮下沿才提交。切换范围或分支后，列表等引用更新再查询，不会先用上一次的引用。 |
| D1 | 旧版数据与偏好迁移 | 预览已有独立档案和 SQLite 副本入口。启动时若偏好库旁有 `webview-preferences.json`，会填入还没有的活动工作区、活动仓库、外部终端、外部编辑器、五条分栏比例，以及主题、界面语言、字体名称和字号、调色板、调色板快捷键、AI 语言、工作区副本比例。预览一旦保存或清除过工作区选择，之后的导入不再改仓库，也不把清掉的工作区恢复回来。已有的外观值会留下来。自动刷新和自动更新只在预览设置里还没有这项时写入。稳定版数据库和传入的工作区库保持原字节。启动时界面语言按档案切换，没有档案时仍跟随系统；AI 回复语言按档案，缺省英语；调色板快捷键按档案绑定。文案在启动时选定，当前进程里不能再改语言。无衬线字体和字号作用在窗口根上，网页默认 16px 对应预览原来的 12px；等宽字体排在内置等宽字体前面。主题、调色板颜色和副本比例还没有接到界面。旧版启动时会把允许列表写到预览目录的 `webview-preferences.json`，不写进稳定版数据。 |
| D2 | 真实版本升级与回退 | Ubuntu release DEB 安装和卸载已通过。现有升级回退是隔离 dpkg 根演练，使用同一 debug 二进制。用不同的实际构建验证升级、中断重试、回退及数据可读。 |
| U1 | Linux 界面对齐 | 逐项关闭已有回放中记录的字体、间距、菜单、焦点及其他差异。保存同状态截图和交互证据。 |
| U2 | macOS 界面对齐 | 在实机对照标题栏、菜单、快捷键、输入法、焦点和工作台各场景。 |
| U3 | Windows 界面对齐 | 在实机对照自绘窗口按钮、DPI 缩放、快捷键、输入法及工作台各场景。 |
| P1 | 核对 GitHub Actions 产物 | 运行 46465395934 的 Ubuntu 与 Windows 任务已通过，macOS 仍在排队。已下载 Ubuntu DEB 与 AppImage：版本 `0.12.2~gpui1`，架构 amd64，两个包里的 `gitwave-gpui` 校验值相同。DEB 动态库没有缺失，无参数时打印用法并以退出码 1 结束。DEB 和 AppImage 解包后的 `AppRun` 在 Xvfb 下保持运行并写出预览档案。本机自带的 `fusermount` 指向 `fusermount3`，AppImage 运行时不接受它。另用 setuid 的 fusermount 2.9.9 挂载启动并截到空档案窗口，见第二百四十八步。这次运行没有 Windows 安装包产物。 |
| P2 | Linux 分发与签名更新 | AppImage 已用 setuid 的 fusermount 2.9.9 挂载启动。Ubuntu 24.04 自带的 fusermount3 不被该运行时接受，CI 冒烟使用解包模式。运行 46465395934 的 DEB 与 AppImage 文档目录和仓库许可文件逐字节一致，AppImage 另含 Type 2 runtime 许可。DEB control 没有 License 字段。仍须验证 arm64 构建与启动、GitWave 发行签名和自更新，以及 DEB/RPM 更新提示。 |
| P3 | macOS 发行验收 | 验证签名、公证、安装、更新及重启。 |
| P4 | Windows 发行验收 | 验证 NSIS 安装、签名、升级及回退。 |
| V1 | 三平台性能与回归验收 | 在相同设备、夹具与缓存条件下比较冷启动、大 History、Diff、滚动和内存，汇总平台构建及回放证据。 |
| C1 | 切换默认入口 | 功能、数据、界面与发行验收均通过后，切换默认入口，再清理 React、Vite 和 WebView 依赖。 |

## 恢复后的下一个交付

New worktree 已在 Linux 上点开：菜单里有这一项，起始分支是 `main`，取消不写分支，失败留在表单上并回滚，同一分支名换目录后创建成功。源仓库仍停在 `main`。目录是键入的，文件选择器 portal 没有点开。打开已保存的工作区时，恢复面板不再在仓库更新过程中读取仓库，否则启动会崩溃。切换 HEAD 和当前分支时，查询也等这次读取结束，不再先用上一次的引用。

Settings → SSH Keys 已在 Linux 上点开。没有 ssh-agent 时页面显示未运行。加号打开添加表单。指针点在 Add 上没有提交；Tab 到 Add 再按 Space 后，表单留下 agent 未运行的错误。Escape 只关掉表单。浏览按钮已打开文件选择器，路径写入表单后 Escape 关掉，没有点 Add。测试连接预填 github.com 和 git，改成 127.0.0.1 与 replay 后失败，提示 Connection refused。Windows 上启动 agent 后最多 8 次、每次间隔 2 秒的轮询仍只在代码里。

Repository → Git LFS 已在 Linux 上点开。空白模式按 Enter 留在表单。`*.replay-lfs` 写入 `.gitattributes`。Shift+Tab 再按 Space 去掉这一行，并安装本地过滤器。指针点在 Install 文字和移除图标上没有执行。去掉模式后留下空的 `.gitattributes`。

Repository → Git hooks 已在 Linux 上点开。Tab 再按 Space 选中 pre-commit。指针点在 Insert sample 文字上没有插入；再往下一点击中按钮后，示例出现在编辑区。保存写入 `.git/hooks/pre-commit`，权限 0755。没有执行脚本。Escape 关闭对话框。Tab 从编辑区直接到 Save，没有停在 Insert sample。

新建 worktree 的目录按钮已在 Linux 上打开 xdg-desktop-portal 的 Open Folder。取消后 Location 仍是 Path for the new worktree。点侧栏 Desktop 后，再点 Create worktree，Location 写成 `/tmp/gw-wt-home/Desktop`。Escape 关掉表单，`git worktree list` 仍只有主工作树。停在 Recent 时接受按钮是浅色。地址栏键入目录再按回车没有切换当前文件夹。初始化、克隆和添加本地仓库的目录按钮，以及 SSH 密钥的文件按钮，已在 Linux 上打开 portal。初始化点 Cancel 后 Location 仍是 `/Users/me/projects/new`。选中 Desktop 后，初始化和克隆把路径写成 `/tmp/gw-wt-home/Desktop`，添加把该路径放进 Selected (1)，输入框占位符还在。SSH 的 Open File 把 `/tmp/gw-wt-home/Desktop/replay-key` 写入密钥路径。Escape 关掉这些表单，没有新建仓库，也没有执行 ssh-add。重新关联已点开：启动后 linked 标签变淡，右键提示 missing，菜单有 Relink…。表单预填被删掉的目录，Relink 按钮是实心。Tab 再按 Space 打开 Open Folder，接受按钮写着 Relink。对选择器按 Escape 后路径不变，再按 Escape 关掉表单，没有点提交。档案里这一行仍是 active。测试连接已点开：表单预填 github.com 和 git。改成 127.0.0.1 和 replay 后，Tab 再按 Space，结果是 Failed，原文 ssh: connect to host 127.0.0.1 port 22: Connection refused。页面仍显示 ssh-agent 未运行。没有点 Close。选择器失败时 GPUI 会把错误留在表单上，原版只写控制台，这次没有遇到失败。

Repository → Fetch 已在 Linux 上点开。没有远端时状态栏显示 Fetched。本地 origin 有新提交时，再次获取把 origin/main 的 fetch-replay 显示在历史里，本地 HEAD 仍是 seed。没有仓库或同步进行中时的禁用，以及认证失败弹框，这次没有在桌面点开。macOS 系统菜单只在仓库或同步状态变化时重建。

外部终端和编辑器已落地：没有仓库或上一次启动未结束时禁用；只有启动成功才记住选择，终端和编辑器分开存在预览档案。旧版启动时把当前选择写入 `webview-preferences.json`，预览只在自己还没有记住时填入。没有点开真实程序。

认证重试已落地：获取、拉取、推送、克隆和删除远端分支在 HTTP 认证失败时弹一次框。提交后只重试一次，关掉按取消处理。后台刷新不弹框。子模块的更新和添加也走这一次提示。没有做凭证框的桌面回放。

侧栏 worktree 已在 Linux 上点开。主工作树只有 main 标记。切换 replay-wt 会把它加入 Workspace 并激活，HEAD 变成 replay-wt。移除后 git worktree 和目录都没了，Workspace 标签和档案行还在，这次没有标成 Missing。只剩主工作树时列表收起。图标正中点击没有执行，指针再往下一点才点中。已在 Workspace 中的路径直接打开，以及丢失条目不挡住后面的检出，这次没有在桌面点开。

子模块已在 Linux 上点开。添加本地 `file:///tmp/gw-sub-src` 到 `vendor/replay` 后，`.gitmodules` 和检出被暂存，没有新提交。停用确认后删掉 `.git/config` 里的子模块项，检出和 `.gitmodules` 还在。再初始化后 URL 写回去。点在输入框、Add、Deinit 和 Init 的文字上没有执行，指针再往下一点才点中。没有点 Update，也没有打开凭证框或切走仓库。

侧栏标签已在 Linux 上点开。有一条标签时默认收起。点开后 `replay-tag` 指向 `eaeb70e`。点这一行后历史选中 seed，详情仍显示这次提交。右键菜单上方是标签名，下面是 Delete tag。点在 Delete tag 文字上没有打开确认，再往下一点才打开。确认后 `git tag` 为空，HEAD 仍是 `eaeb70e`，列表显示 No tags yet。没有点没有提交号的标签，也没有在切走仓库后删。

恢复面板已在 Linux 上点开。点开后范围是 HEAD，列表有一条 Initial commit。选中后详情是 commit (initial): seed。Recovery branch 打开对话框，名称预填 recovery-eaeb70e。点在 Create branch 文字上没有提交，指针再往下一点创建成功，HEAD 仍停在 main。没有切换到当前分支范围，没有点硬重置，也没有点 AI explain。

侧栏远端已在 Linux 上点开。默认收起。展开后可以获取 origin，状态栏显示 Fetched from origin，HEAD 仍是 seed。添加表单回车写入 `replay-remote`。点在名称附近的右键打开的是上一条 origin 的删除确认，确认后只去掉这一条远端，本地提交还在，历史里的跟踪引用也一起消失。点在 URL 一行上才选中 `replay-remote`，确认后删掉。再用同一表单把 origin 加回 `/tmp/gw-fetch-origin`。点在 Fetch 文字上没有执行，再往下一点打开编辑框，这次没有保存。没有改推送地址，也没有打开凭证框。

侧栏 Stash 已在 Linux 上点开。工作区里有暂存的子模块目录时，保存失败并留在表单上，提示不能把目录做成 blob。换成普通未跟踪文件后，工具栏 Stash 以消息 `replay-stash` 保存成功，变更数变成 0，HEAD 仍是 seed。详情显示 `replay-note.txt` 的一行新增。点在 Apply 文字上没有执行，再往下一点后文件回来，stash 还在。工作区不干净时 Apply 会先警告可能冲突，Escape 关掉。删除确认列出两个文件名，确认后 stash 消失，文件还在。没有点 Apply & delete。测完已把子模块暂存恢复。

侧栏分支已在 Linux 上点开。点在下一条分支的文字上会打开上一条的菜单。再往下一点才打开 replay-wt，菜单里有 Merge、Rebase 和 Interactive rebase。从这里新建 `replay-branch` 后，HEAD 仍是 main。工作区不干净时 Checkout 先问要不要丢弃或暂存再切换，这次没有继续。删除确认只写本地分支名，确认后这条分支消失，提交和工作区都还在。没有点 Push、New Tag、Tracking、Rename、Merge 或 Rebase。

工具栏 Terminal 已在 Linux 上点开。菜单列出 Xfce Terminal。点这一项后启动 `/usr/bin/xfce4-terminal --working-directory /tmp/gw-wt-repo`，窗口提示符停在这个仓库。偏好记下 `terminal|xfce4-terminal`，按钮改成这个名字，再打开菜单会标 Current。点这个名字会再开一个终端，工作目录相同。本机没有受支持的编辑器，Editor 菜单只有禁用的 No supported editor detected。没有点 Files，也没有打开凭证框。会话管理器未设置，终端启动时打了一条警告，窗口仍然出现。

工具栏 Fetch 已在 Linux 上打开凭证框。本地 HTTP 远端 `auth-replay` 要求认证时，对话框标题是 Authentication required，用户名框已聚焦，记住钥匙串默认勾选，空着时 Save and retry 是浅色。点在说明文字上取消勾选。点在 Save and retry 文字上没有提交，点在按钮下沿才提交。错误口令后凭证框不再出现，错误对话框写着 Fetch failed: too many redirects or authentication replays，状态栏是红色的 Fetch failed。正确口令且不勾选记住时，状态栏变成 Fetched。`refs/remotes/auth-replay/*` 指到 `eaeb70e`，HEAD 仍是 seed，`git credential fill` 读不到口令。再次获取会再弹出空表单，记住钥匙串又是勾选的。点 Cancel 后对话框关掉，操作历史记 seed Fetch Cancelled，状态栏不改成 Cancelled。测完已删除 `auth-replay`，origin 仍是 `/tmp/gw-fetch-origin`。工作区未变。

新建 worktree 的目录按钮已在 Linux 上打开 portal 对话框，标题是 Open Folder，接受按钮写着 Create worktree。点 Cancel 后 Location 仍是 Path for the new worktree。当前停在 Recent 时接受按钮是浅色。地址栏键入 `/tmp/gw-pick-dir` 再按回车，当前目录没有改。点侧栏 Desktop 后面包屑变成这个文件夹，再点 Create worktree，Location 写成 `/tmp/gw-wt-home/Desktop`。Escape 关掉表单。`git branch` 仍是 main、recovery-eaeb70e、replay-wt，`git worktree list` 仍只有主工作树。初始化、克隆和添加本地仓库的目录按钮，以及 SSH 密钥的文件按钮，已在 Linux 上打开 portal。初始化点 Cancel 后 Location 仍是 `/Users/me/projects/new`。选中 Desktop 后，初始化和克隆把路径写成 `/tmp/gw-wt-home/Desktop`，添加把该路径放进 Selected (1)，输入框占位符还在。SSH 的 Open File 把 `/tmp/gw-wt-home/Desktop/replay-key` 写入密钥路径。Escape 关掉这些表单，没有新建仓库，也没有执行 ssh-add。重新关联已点开：启动后 linked 标签变淡，右键提示 missing，菜单有 Relink…。表单预填被删掉的目录，Relink 按钮是实心。Tab 再按 Space 打开 Open Folder，接受按钮写着 Relink。对选择器按 Escape 后路径不变，再按 Escape 关掉表单，没有点提交。档案里这一行仍是 active。测试连接已点开：表单预填 github.com 和 git。改成 127.0.0.1 和 replay 后，Tab 再按 Space，结果是 Failed，原文 ssh: connect to host 127.0.0.1 port 22: Connection refused。页面仍显示 ssh-agent 未运行。没有点 Close。

原版侧栏里的恢复、worktree、子模块、标签、远端、stash 和分支都已在 Linux 上点开。工具栏 Terminal 已打开本机的 Xfce Terminal，工作目录是当前仓库；本机没有受支持的编辑器。凭证框已在 Linux 上点开：错误口令不再弹第二次，正确口令可以获取，取消记在操作历史里。新建 worktree、初始化、克隆、添加本地仓库和 SSH 密钥的选择器已在 Linux 上点开。取消不改已有路径，选中后路径写回表单，关掉表单没有新建仓库，也没有执行 ssh-add。重新关联已点开：启动后 linked 标签变淡，右键提示 missing，菜单有 Relink…。表单预填被删掉的目录，Relink 按钮是实心。Tab 再按 Space 打开 Open Folder，接受按钮写着 Relink。对选择器按 Escape 后路径不变，再按 Escape 关掉表单，没有点提交。档案里这一行仍是 active。SSH 测试连接已点开：表单预填 github.com 和 git。改成 127.0.0.1 和 replay 后，Tab 再按 Space，结果是 Failed，原文 ssh: connect to host 127.0.0.1 port 22: Connection refused。页面仍显示 ssh-agent 未运行。没有点 Close。

D1 已开始：旧版启动时写出允许列表，预览再把还没有的工作区、仓库、外部工具、分栏比例和外观偏好填进档案。预览保存或清除过选择之后，导入不再改仓库，也不恢复被清掉的工作区。自动刷新和自动更新会进入现有设置。启动时界面语言、AI 回复语言、调色板快捷键和字体都会按档案生效。主题、调色板颜色和副本比例还没有接到界面。Ubuntu 预览 DEB、已解包的 AppImage，以及用 setuid fusermount 2.9.9 挂载的 AppImage 都已在 Xvfb 下启动。本机 fusermount3 被运行时拒绝，CI 冒烟走解包。这两个包里的许可文件和仓库原文逐字节一致。macOS 构建仍在排队，这次运行没有 Windows 安装包。macOS 和 Windows 的实机界面、签名和公证仍要在对应系统上验收。[验收记录](review.md)

调试时优先用 `--preview-profile` 或通过 SQLite `.backup` 生成的数据库副本。副本中保存的仓库路径仍指向实际 Git 仓库，写操作使用专门的测试仓库。[数据副本用法](../../../src-gpui/README.md)
