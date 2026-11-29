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

## 第五步 · History 与文件分隔条

Linux 1200 × 800 客户区对照了两根 5px 分隔条。鼠标按下后只移动一次再释放，1px 微调及越过另一面板释放均生效。鼠标操作保留原键盘焦点。Tab 切换轴，方向键按 2 个百分点、Shift 按 10 个百分点调整。Home 和双击恢复默认，End 到达上限。保存 46% / 26% 后切换 Atlas、Beacon 并重启，候选窗口复现退出前的像素位置。分栏默认比例为 42% / 24%，可调范围为 22–72% / 16–48%。

同机逐点对照显示，键盘聚焦时 5 个像素均为 #0485f7，悬停时两侧为 #dbdbdd、中间 3 个像素为 #0485f7。两张图保留完整窗口以说明被测控件的位置，整页布局仍在迁移。[Tauri 键盘焦点](linux-split/tauri-keyboard-focus.png) · [GPUI 键盘焦点](linux-split/final-keyboard-focus.png)

Linux 的 make check、新入口格式、Clippy、6 项单测与构建通过。上一步提交 c229259 的三平台构建与测试全部通过。[GitHub Actions](https://github.com/Yangshifu1024/GitWave/actions/runs/46258383957)

## 第六步 · 工作台导航与只读 Changes

Linux 默认窗口的导航分隔条 x=227–231、History 分隔条 y=386–390、文件分隔条 x=463–467、状态栏顶 y=768 与 Tauri 基准一致。导航栏可隐藏和恢复，也能在两个模式中聚焦和还原 diff。工作区文件按 index 和工作树分组，按实际路径去重显示计数。Atlas 的 checklist.txt 显示两个未暂存 hunk，notes.txt 显示未跟踪正文，README.md 显示已暂存修改。Beacon 工作树为空。来回切库、切换模式或还原布局后，再次看到原先选中的文件和 diff。

工作区读取、轮询与文件 diff 绑定到 Workspace 和 repo；只轮询当前仓库。两个文件组各自保留键盘焦点与多选，支持方向键、Home / End、空格、Shift、Ctrl 或 Command。审查和桌面回放发现原生入口最初缺少组内焦点、外部工作树刷新和 History 图标；已接入两秒刷新并使用与旧版相同的 Lucide 图形。[键盘移动焦点](linux-changes/ctrl-down.png) · [外部修改后的正文](linux-changes/external-content.png) · [切到干净仓库](linux-changes/beacon-empty.png)

Linux 项目全量检查、GPUI 格式、Clippy、8 项单测和构建通过。此步骤覆盖只读导航，标题栏菜单、导航下方工具、Changes 的写入按钮和编辑器、状态栏操作历史等仍有差异。上一步 2489c76 的三端 CI 已通过。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46259068427)

## 第七步 · Changes 空格多选和 Tab 焦点

Linux 完整按键回放发现，Space 松开后 GPUI 会额外派发一次无修饰键的点击，覆盖按下时的多选。文件行已区分键盘与指针事件。焦点句柄直接设置 Tab 可达性，每个分组保留一个 Tab 入口。复测时点击 checklist.txt，Ctrl 或 Super 加方向键移动到 notes.txt，按放 Space 后两项保持选中，再次按放只取消 notes.txt。Tab 到暂存 README.md，Shift+Tab 回到 notes.txt。Shift 加方向键扩展范围，切库后自动更新正文。测试仓库已恢复到初始状态。[Space 松开后](linux-changes/final-space-up.png) · [Shift+Tab 返回后](linux-changes/final-tab-return.png)

## 第八步 · History 提交信息和文件树

提交头可展开多行正文，并展示短 SHA、作者、本地日期、分支与标签。悬停可读完整 SHA 和作者邮箱。文件树显示数量，可以全部展开／折叠；切库返回时恢复所选文件并展开它的父目录。系统区域决定文件名排序。Linux 的 C.UTF-8 使用与 WebKitGTK 相同的 ICU POSIX 排序，另有明确的英语与瑞典语参考样本。

在同一临时提交的 10 个文件上，两版目录顺序均为 Apple、Zoo、alpha、étude、zebra，初始均显示 Apple/entry.txt 的 diff。实测选中条从 x244 开始，高 28px，点击 x240 的嵌套行缩进区保留原选中项，x245 可选中该行。同机对照了双语正文的换行和空段、鼠标折叠、键盘全部展开、切库后的祖先目录、refs 图标和悬停提示。[Tauri 文件树](linux-inspector/tauri-default.png) · [GPUI 文件树](linux-inspector/final-default.png) · [Tauri 正文](linux-inspector/tauri-body.png) · [GPUI 正文](linux-inspector/final-body.png)

Linux 项目全量检查、GPUI 格式、Clippy、10 项单测与构建通过。尚待对齐的内容包括提交头右侧操作、系统字体和字宽，比较工具栏的缺口使文件树整体上移约 30px。中文日期格式已接入，中文系统桌面的截屏验收待补。上一提交 e4b3665 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46259795135)

## 第九步 · 提交比较与路径历史

在 History 选基点后切换提交，可比较两棵 Git tree，选择文件查看统一 diff，并按需加载较大的预览。路径历史固定 Workspace、仓库、起始提交和完整路径，沿第一父提交分页。Tauri 和 GPUI 调用同一个 Rust 用例。对同一 README 连续翻三页，两个版本均能从路径历史跳到初始 300 条之外的根提交，并在图中定位。切到 Beacon 后比较基点清除，回到 Atlas 时保留所选根提交。验证了文件切换、Esc、关闭按钮、同一提交和缺少路径时的禁用状态。

在 Linux 默认窗口选 1c83c59 为基点时，工具栏底边都在 y419，颜色均为 #dbdbdd；两个操作按钮边框均为 #cbcbcf，水平边界最大偏差 3px。模态窗口随视口居中并根据 diff 行数收高。仍可见文字宽度和关闭图标差异；基准的背景模糊需要在原生端继续实现。[Tauri 工具栏](linux-revisions/tauri-toolbar.png) · [GPUI 工具栏](linux-revisions/surface-toolbar.png) · [Tauri 比较](linux-revisions/tauri-compare-second.png) · [GPUI 比较](linux-revisions/surface-compare-second.png) · [Tauri 路径历史](linux-revisions/tauri-path-first.png) · [GPUI 路径历史](linux-revisions/surface-path-first.png)

Linux 的 make check、GPUI 格式、Clippy、10 项单测与构建通过。上一提交 f2caa6b 已通过三平台 CI。[三平台检查](https://github.com/Yangshifu1024/GitWave/actions/runs/46260287871)
