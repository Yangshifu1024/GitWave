# GitWave · 范围与优先级

> v0.12.0 交付：History 提交搜索、两提交比较与路径历史，Changes 按 hunk 或行暂存、冲突处理与交互式 rebase 键盘排序，会话操作记录、仓库 AI 离线设置、命令面板快捷键，以及 AI 脱敏预览和 GitHub PR 创建。

> v0.11.0 交付：[F018](../features/F018-workbench-redesign.md) Tide 工作台第一阶段——双工作区导航、History / Changes 同级工作区、可调分栏、仓库级会话与写操作隔离、虚拟化 diff、受控弹窗确定性关闭。保留现有 Git 能力与确认保护；冲突、stash、工具、AI/设置的整体容器迁移属于后续阶段。见 [任务](../../tasks/feat-workbench-redesign/plan.md) 与 [设计](../../design/09-workbench-redesign.md)。

> v0.10.4 交付：修复历史图节点与 merge 曲线几何、对齐 refs / SHA / 作者 / 时间列，隐藏横向滚动条并保留 graph panning；更新 Tauri、React Aria、Shiki、Lucide 与开发依赖。见 [发布任务](../../tasks/chore-release-v0.10.4/plan.md)。

> v0.10.3 交付：历史优先 UI（[任务](../../tasks/feat-history-first-ui/plan.md)），范围为阅读空间、导航密度、视觉层级与键盘调宽；保留完整 Git 能力与显式操作。

> 本文档定义功能优先级与各版本范围。
> v0.12.0 包括七个 AI 入口的凭证、邮箱和电话脱敏，以及可选的本地发送预览。验收条件见 [F019](../features/F019-ai-redaction-preview.md)。
> 各项交付范围见[路线图 §2.5 后续功能优先级](./03-roadmap.md#25-后续功能优先级)。
> §1–§2 是 v0.1 之前的规划基线。§3 记录历史开发基线和截至 NSH **v1.0.1** 的发布范围。

## 1. 范围优先级

### 1.1 必须（Must，14 项）

**Workspace 操作（4 项）**

| 编号 | 场景 | 验收标准 |
|---|---|---|
| W1 | Workspace CRUD（创建 / 打开 / 重命名 / 删除） | UI 弹窗 + switcher |
| W2 | 添加 repo（init 不自动 commit / clone HTTPS 走 git credential helper / clone SSH 走配置 key / 本地） | file picker + clone UI + init 流程；URL 自动识别协议；进度可见 / 错误明确 / 可重试 |
| W3 | 从 Workspace 移除 / 重新链接 repo | 确认对话框 + missing 检测 |
| W4 | Workspace 内切换 repo + 多 Workspace 切换 | 侧边栏点击切换主视图，单 active 模型 |

**Git 核心能力（6 项）**

| 编号 | 场景 | 验收标准 |
|---|---|---|
| 5 | clone / fetch / push / pull / branch / merge / 普通 rebase | 全套基础操作 |
| 6 | interactive rebase 拖拽 | pick / reword / edit / squash / fixup / drop |
| 7 | history 图 + 文件 diff + blame | 大仓 history 流畅，character-level diff |
| 8 | worktree 创建 / 切换 | UI 可视化 |
| 9 | stash（保存 / 应用 / 弹出 / diff） | 全套 |
| 10 | SSH key 管理（clone SSH 的前置） | 一键 add / test / 删除；列出已加载 key；测试连通性 |

**AI 协作能力（2 项）**

| 编号 | 场景 | 验收标准 |
|---|---|---|
| 11 | commit + AI 生成 message | BYOK + Ollama 都可，生成后必可编辑，多 commit 累积理解 |
| 12 | AI provider 配置 UI（Workspace-scoped） | OpenAI / Anthropic / Ollama 三选 |

**冲突解决（1 项）**

| 编号 | 场景 | 验收标准 |
|---|---|---|
| 13 | 3-way merge + AI conflict explain | 解释在面板里，不直接改代码（确定性引擎 + AI 双轨） |

**UI 能力（1 项）**

| 编号 | 场景 | 验收标准 |
|---|---|---|
| 14 | AI command palette | Cmd+K 自然语言驱动 Git 操作（**v0.1 may-slip → v0.2**；见 §2.1） |

### 1.2 应该（Should，6 项）

| 编号 | 场景 | 验收标准 |
|---|---|---|
| S1 | submodule init / update | 嵌套可视 |
| S2 | .gitignore 编辑器 | 语法高亮 |
| S3 | tag + annotated tag | 操作简洁 |
| S4 | PR 创建（GitHub） | 含 AI 描述生成 |
| S5 | 主题切换（light / dark / follow system） | 实时 |
| S6 | Workspace 导入 / 导出 | `.gitwave-workspace.json` |

### 1.3 可以（Could，后续版本，4 项）

| 编号 | 场景 | 备注 |
|---|---|---|
| N1 | Git LFS | 后续 |
| N2 | reflog 浏览器 + 误操作恢复（基础；AI 增强） | 后续 |
| N3 | hooks 编辑器 | 后续 |
| N4 | AI repo health | 后续 |

---

## 2. 版本范围与完成定义

### 2.1 v0.1（首个可用版本）

**范围**：见 §1.1 必须 14 项

**完成定义**：

- 14 个 must-have 全部可用（**例外**：项 14 AI command palette 已标注 may-slip，v0.1 可不交付，顺延 v0.2）
- 三个核心场景（commit → push、conflict 解决、Workspace 切换）端到端可走通
- 内部 dogfooding 时间合理，主要场景无崩溃
- AI 行为符合 P1（永不自动 commit / push / merge）

### 2.2 v0.2

**新增范围**：

- Windows 适配
- Git LFS / 完整 submodule / reflog 浏览器 / hooks 编辑器
- AI PR 描述 / AI history 解释 / AI command palette（Cmd+K）
- 自定义 prompt template UI（commit / conflict / PR 三套）
- Per-repo AI rules（`.gitwave/` 目录）
- Provider 故障转移

**完成定义**：

- macOS + Windows 同时可用
- v0.1 全量功能在 Win 上跑通
- AI 进阶能力端到端可用
- 用户能从 v0.1 平滑升级到 v0.2

### 2.3 v0.3

**新增范围**：

- AI repo health dashboard
- AI 误操作恢复（reflog 语义化 + 恢复建议）
- 协作（remote / PR / lightweight review）
- Linux 稳定版

**完成定义**：

- 三平台可用
- AI 智能能力端到端可用
- 协作能力走通

---

## 3. 历史功能对照与 NSH v1.0.1 发布范围

规划原文不改；本表说明每一项现在是否已在产品里。

### 3.1 Must（§1.1）

全部 14 项已交付，含原 may-slip 的项 14（AI command palette，随 v0.2）。

### 3.2 Should（§1.2）

| 编号 | 场景 | 状态 |
|---|---|---|
| S1 | submodule init / update | **已交付**（含 add / recursive update / deinit / status） |
| S2 | .gitignore 编辑器 | **已交付**（纯文本编辑；无语法高亮） |
| S3 | tag + annotated tag | **已交付** |
| S4 | PR 创建（GitHub） | **部分**：AI 生成可编辑 title / body + Copy；**不**调 GitHub API 建 PR |
| S5 | 主题切换（light / dark / follow system） | **已交付**（另有 Native Blue / Tide 配色） |
| S6 | Workspace 导入 / 导出 | **已交付**（`.gitwave-workspace.json`） |

### 3.3 Could（§1.3）

| 编号 | 场景 | 状态 |
|---|---|---|
| N1 | Git LFS | **已交付** |
| N2 | reflog 浏览器 + 误操作恢复 | **已交付**（时间线 + 确认后 reset / 建恢复分支 + AI 解释） |
| N3 | hooks 编辑器 | **已交付**（只编辑，不执行；与 libgit2 边界一致） |
| N4 | AI repo health | **已交付** |

### 3.4 版本完成定义

| 版本 | 规划完成定义 | 现状 |
|---|---|---|
| v0.1 | 14 must-have（palette 可顺延）、三核心场景、P1 | **已交付** |
| v0.2 | 双平台 + AI 进阶 + 平滑升级 | **已交付** |
| v0.3 | 三平台 + AI 智能 + 协作走通 | **已交付**（协作 = remote 管理；PR/MR 仍未做） |

### 3.5 v0.8.8–v0.12.2

v0.3 之后按功能提案合入、tag 发版；下表按版本号列出代表性交付。

| 版本 | 交付内容 |
|---|---|
| v0.8.8 | 自动刷新全部仓库（一次刷新工作区里的每个仓库，间隔可在设置里配置，默认 5 分钟）；前端工具链升级到 Vite 8.3.0 / TypeScript 6 |
| v0.9.0 | 一次添加多个本地仓库（添加对话框可多选文件夹；跳过已加入的路径与本批内的重复；不可用的路径会报告，但不中断整批） |
| v0.9.1 | 仓库标签栏溢出时用鼠标滚轮横向滚动，并把激活标签带回视野 |
| v0.9.2 | stash 面板重做（每条 stash 常驻一排带标签的操作按钮 View / Apply / Apply & delete / Delete；详情窗口把文件列表与 diff 并排；应用前检查工作区是否有未提交改动；丢弃前确认；以未跟踪方式保存的文件也出现在 stash 内容里） |
| v0.9.3 | 提交列表在大仓库滚动时保持流畅（削减每次滚动的重渲染开销）；所有面板的时间格式统一走一个共享格式化函数；更新清单改用普通下载链接（修掉 v0.9.2 的更新失败）；前端工具链的 eslint js 升到 10、图标库升到 lucide 1.x |
| v0.9.4 | 未解决的 index 冲突即使没有 MERGE_HEAD 也显示在「变更」计数并可直接进入冲突解决面板；pull 在 stash / fetch 前检查冲突与未完成的 Git 操作，给出明确提示 |
| v0.9.5 | 可靠性与工作流优化：离线 AI 请求仅允许本机 endpoint，绕过代理且不跟随重定向，发送 diff 前对完整 blob 筛查私钥；commit 草稿按 Workspace/repo 在会话内保留，冲突文件缓冲区受保护；clean 工作区支持 message-only amend；diff 查看器加入按文件/侧的有界预览、虚拟滚动、连续增删行配对与小文件语法高亮；历史改用 cursor 分页，搜索可继续扫描且显示范围；hooks 解析尊重 worktree common dir 与 core.hooksPath |
| v0.9.6 | 更新应用、关于窗口与官网图标；缩小前端 JavaScript 分包并按需加载语法资源；改进弹窗重开、仓库切换与列表刷新状态隔离；前后端完整质量门禁无 warning |
| v0.10.0 | 修复添加、init、clone 仓库后被切回第一个 tab 的问题；批量添加激活最后一个新增仓库，worktree 切换保持所选仓库；修复 pnpm lock 重复依赖条目并更新 Tauri 插件和开发依赖 |
| v0.10.1 | 修复 macOS 原生菜单点击无响应，设置、添加仓库等弹框在启动与菜单重建后可正常打开 |
| v0.10.2 | 修复 macOS 更新安装后退出却未重新打开应用的问题；重启请求失败保留已安装状态并显示可重试提示；更新 Tauri runtime / updater、React Aria Components / React Query / react-i18next 以及开发与测试依赖 |
| v0.10.3 | 历史优先界面：紧凑侧栏与健康摘要、有界图预览及完整拓扑入口、低饱和度 lane 与 refs 按需展开、整行展开文件列表、键盘调宽和底栏操作状态；保留虚拟滚动及文件懒加载 |
| v0.10.4 | 修复历史图圆形节点与 merge 曲线几何，统一 refs / SHA / 作者 / 时间列对齐，隐藏横向滚动条并保留平移；更新 Tauri runtime / plugins、React Aria、Shiki、Lucide、Vite 与开发依赖 |
| v0.11.0 | Tide 工作台第一阶段：History / Changes 同级工作区与可调分栏、仓库级选中与草稿、全高提交编辑器与紧凑提交框、diff 虚拟化填充、受控弹窗确定关闭、Blame 窄宽可读、写操作钉住起始仓库并跨切换保留失败反馈；更新 @tanstack/react-query、i18next、@tauri-apps/cli、serde_json 与开发依赖 |
| v0.12.0 | History 提交搜索、两提交比较与路径历史，Changes 按 hunk 或行暂存、冲突处理与交互式 rebase 键盘排序，会话操作记录、仓库 AI 离线设置、命令面板快捷键，以及 AI 脱敏预览和 GitHub PR 创建。 |
| v0.12.1 | 工作台导航补齐「历史」「变更」中文标签；移除标题栏重复的变更入口，修复贮藏与同步按钮悬停后点击受阻的问题。 |
| v0.12.2 | 标题栏分别记住上次成功打开的终端和编辑器。点击工具名称即可在当前仓库打开，点击箭头可从紧凑菜单切换。[F020](../features/F020-terminal-picker.md) |

### 3.6 GPUI 开发基线 v1.0.0

三平台默认启动 GPUI 原生工作台，保留 History、Changes 和既有工作区数据库。旧 WebView 界面偏好可通过过渡构建导出。[档案兼容说明](../../native-build.md#验证稳定档案)

### 3.7 GPUI 开发基线 v1.0.1

修复暗色 Diff 的区块标题、增删行和字符高亮配色。界面语言和 AI 语言改为横排分段切换，网络代理卡片和标题栏焦点样式与主题一致。

### 3.8 v1.0.2

快捷键、主题和配色方案改为横排分段控件，设置导航缩小字号并左对齐。Windows 应用 EXE 内嵌 GitWave 图标。

### 3.9 v1.1.0

侧栏集中提供工作区与仓库切换。仓库列表支持纵向键盘导航、拖拽排序和右键菜单。移除顶部仓库标签行、顶部工作区选择器与仓库健康摘要。原有命令面板快捷键继续可用。[F021](../features/F021-workbench-design-directions.md)

### 3.10 NSH v1.0.0 发布

稳定安装包继续打开既有工作区数据库，首次启动导入已有的布局和设置。开发档案独立保存。验收覆盖自绘标题栏、双语界面、通用／外观／AI／网络／SSH 设置，以及三平台签名更新。[迁移验收](../../tasks/refactor-nsh/plan.md)

### 3.11 NSH v1.0.1 发布

应用内弹窗恢复 GPUI 的布局和操作层级，进出场使用原位淡入淡出。Fetch 保留远程选择，冲突草稿的确认允许返回继续编辑。[弹窗修复](../../tasks/fix-nsh-dialog-parity/plan.md)
