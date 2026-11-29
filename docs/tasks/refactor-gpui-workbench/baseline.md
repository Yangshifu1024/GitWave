# 只读工作台复刻基线

参考端为 `main@a9a71f6` 的 GitWave v0.12.2 Tauri 桌面应用。以下清单供实机采集和重放使用，当前验证范围见末节。

## 创建对照仓库

在项目根目录运行以下命令，使用 Node 和 Git。两个目的目录均须是尚未创建的路径，父目录须存在。每次生成约 315 条提交，通过标准 Git 对象固定内容、作者、时间和提交 SHA。两端各用独立的应用配置目录或测试系统账号，使用同名 Workspace `GPUI Replay`，依次添加各自的 Atlas 和 Beacon。

```sh
node docs/tasks/refactor-gpui-workbench/fixture.mjs ../gitwave-replay-tauri
node docs/tasks/refactor-gpui-workbench/fixture.mjs ../gitwave-replay-gpui
node --test docs/tasks/refactor-gpui-workbench/fixture.node-test.mjs
```

| 仓库 | 打开后的 Git 状态 |
| --- | --- |
| Atlas | HEAD `b59c34f`，315 条可达提交。顶部有两条父线的 merge、`feature/localize` 分支和 `review-base` 标签。README.md 已暂存，docs/checklist.txt 有两个未暂存 hunk，notes.txt 未跟踪。 |
| Beacon | HEAD `a14dada`，共两条提交，工作区干净。最新提交把 status.txt 的 idle 改为 ready。 |

## 重放

在每个平台的同一台机器上先采集 Tauri，再按同样顺序执行 GPUI。记录应用提交 SHA、系统版本、字体及字号、主题、UI 语言、显示缩放、窗口逻辑尺寸和系统时区。初始条件为两个全新应用配置和相同的偏好。以同一初始布局开局；先记录分隔线初始位置，再测试拖动。

| 场景 | 输入序列 | 对照点 |
| --- | --- | --- |
| History 和详情 | 选 Atlas，打开 History，点选 `Review bilingual wording`，依次选 README.md 和 docs/greeting.txt。展开 diff，切换统一／并排查看。 | 快照记录标题栏、侧栏、标签、选中行、分栏边界、文件树与 diff 的行号和增删色。问候语从“你好”变为“您好”。 |
| 图线与分页 | 查看前四条提交及 `review-base`、`feature/localize` 标记，再向下滚过第 300 行至 `Initialize Atlas`，返回顶部。 | 比较 merge 曲线、图线和列的对齐、滚动容器、加载下一页过程、最后一条可见记录。 |
| 切库隔离 | 在 Atlas 选中问候语后立即切 Beacon，选 `Beacon ready` 的 status.txt；等详情加载后切回 Atlas。 | 对照两个标签的激活、选中状态和内容。Beacon 的详情显示 idle → ready；切回后核对原选择和 diff。 |
| 焦点和输入 | 在 History 打开搜索，用中文输入法输入“你好”，观察候选和空结果。改输 `bilingual`，用 Tab 移动焦点再 Esc 关闭；右键 commit 行后点击菜单外。 | 逐步核对输入内容、焦点环、快捷键、弹层位置、命中范围、关闭方式和焦点归属。 |
| 宽度和工作区 | 将夹具窗口从默认 1200 × 800 调至最小 1024 × 768，另在宽窗口拖动分隔线；切到 Changes 选 docs/checklist.txt，切回 History。 | 对照截断、滚动、分栏比例、光标反馈，以及两个 hunk 和已暂存／未暂存列表。 |

首轮在平台默认缩放、中英文界面和 Native Blue 明／暗、Tide 明／暗下保存对应状态截图；用系统高 DPI 重放窗口缩放与拖动。按平台和场景配对原图与候选图。逐张标注差异位置和实际操作结果，焦点变化和滚动过程保留短录屏。仓库绝对路径因目录不同而产生的文字差别应在原图中标注，保留其布局边界和可读性供对照。阶段结论引用对应截图、录屏及未解决差异。

## 验证范围

`fixture.node-test.mjs` 独立生成两套夹具，验证固定提交、merge 第二父提交、跨页数量、双语文件、用户全局忽略 notes.txt 时的工作树与两段 diff，并验证目标目录重复使用时已有数据得到保留。这个测试验证回放输入；三平台原生截图、交互和渲染差异需在对应桌面入口完成后采集。

## Linux Tauri 首轮实测

2026-11-29 在干净的 `a9a71f62a3b30109906841fffe7035805f593e0b` checkout 运行 `pnpm build`，再用 `cargo build --locked --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol --bin gitwave` 构建。启动该二进制，使用内嵌的生产前端资源和独立 XDG 目录。通过临时 SQLite 配置载入同名 Workspace 及两份夹具，在实际桌面窗口中点击标签、commit 和文件，保存可见客户区的原始 PNG。

采集环境为 Debian 13 x86_64、Rust 1.100.1、GTK 3.24.49、WebKitGTK 2.54.3、X11（Xvfb 1600 × 1000，96 DPI，1×）和 Xfwm4。英文界面、系统浅色、Native Blue、默认字体设置（正文 16 px，等宽 12 px）、UTC。用户目录下安装的 Debian WebKitGTK 库使用临时副本重定位其子进程查找路径，以便启动同一软件包中的原始 WebKit 子进程。此次采集仅覆盖 Linux X11 基准端的以下五个状态，候选端需按同一条件逐项对照。

| PNG 文件名 | 截图中的状态 | SHA-256 前 16 位 |
| --- | --- | --- |
| [linux-empty-1200x800.png](linux-baseline/linux-empty-1200x800.png) | 未选择 Workspace，History 空态 | `f4b61ed4d6bcf1a4` |
| [linux-atlas-history-1200x800.png](linux-baseline/linux-atlas-history-1200x800.png) | 选中 Atlas 的 `b59c34f`，显示 main、review-base、feature/localize 及 greeting.txt 的“你好 → 您好” | `b48875fd6100e234` |
| [linux-atlas-history-1024x768.png](linux-baseline/linux-atlas-history-1024x768.png) | 同一选择缩至最小窗口，检查侧栏压缩、标签截断和 diff 分栏 | `ebe149f305166140` |
| [linux-atlas-changes-1200x800.png](linux-baseline/linux-atlas-changes-1200x800.png) | 选中 docs/checklist.txt，已暂存 1，未暂存 2，diff 呈现第 1 行和第 24 行两个 hunk | `77a3d6555c4b5092` |
| [linux-beacon-history-1200x800.png](linux-baseline/linux-beacon-history-1200x800.png) | 切到 Beacon，选中 `a14dada`，工作区干净，status.txt 显示 idle → ready | `3f1f262987781f60` |

完整哈希与五张原图同目录，可在该目录运行 `sha256sum -c SHA256SUMS` 复核。[校验清单](linux-baseline/SHA256SUMS)

## 全新用户首次启动

用尚无 GitWave state.db 的测试账号运行 capture-startup.py，依次传入基准和 GPUI 的可执行文件路径，以及一个尚未创建的输出目录。Linux 可用独立 XDG 用户目录，需 X11、xdotool、xwininfo 和 Pillow。脚本先启动原版，在退出后用 SQLite backup 复制其创建的空数据库，再用该副本启动原生入口。两个窗口各写一张原图，记录系统、区域和像素尺寸。Windows 的窗口截图取客户区，macOS 的单窗口截图包含系统装饰。该场景比较同一平台的两张图。

macOS 与 Windows 的回放使用 v0.12.2 官方发布资产，下载后校验 SHA-256。发布标签的提交为 2cc44ae，和对照主线 a9a71f6 的差别仅在 Pages 工作流与相关任务文档，两者的应用源码一致。工作流分别上传已获得的截图；状态数据库和用户配置留在测试机。成功采集只表示窗口产生了可检查的画面，布局与交互仍须逐项对照。
