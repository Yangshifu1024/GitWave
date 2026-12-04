# GitWave · 功能列表

> v0.12.0 交付：History 提交搜索、两提交比较与路径历史，Changes 按 hunk 或行暂存、冲突处理与交互式 rebase 键盘排序，会话操作记录、仓库 AI 离线设置、命令面板快捷键，以及 AI 脱敏预览和 GitHub PR 创建。

> v0.11.0 交付：[F018](../features/F018-workbench-redesign.md) Tide 工作台第一阶段——双工作区导航、History / Changes 同级工作区、可调分栏、仓库级会话与写操作隔离、虚拟化 diff、受控弹窗确定性关闭。保留现有 Git 能力与确认保护；冲突、stash、工具、AI/设置的整体容器迁移属于后续阶段。见 [任务](../../tasks/feat-workbench-redesign/plan.md) 与 [设计](../../design/09-workbench-redesign.md)。

> v0.10.4 交付：修复历史图节点与 merge 曲线几何、对齐 refs / SHA / 作者 / 时间列，隐藏横向滚动条并保留平移；同步依赖更新。见 [发布任务](../../tasks/chore-release-v0.10.4/plan.md)。

> v0.10.3 交付：历史优先界面重整侧栏、健康摘要、提交图与文件详情的信息层级，完整 Git 能力和显式操作不变。见 [任务](../../tasks/feat-history-first-ui/plan.md) 与 [设计](../../design/08-history-first.md)。

> 本文仅列出 GitWave 应具备的功能与明确不做的事。产品原则与 Workspace 概念作为内联说明融入对应功能小节。
> 当前发布版本为 NSH **v1.0.0**。产品功能和旧版开发基线见 `02-scope.md` §3 和 `03-roadmap.md`。

## 1. 功能范围

### 1.1 Core Git Operations

GUI友好的 Git 全集是基本盘，不做简化版 Git GUI。

clone / init / open · commit / amend / revert · branch / checkout / switch / create / delete · merge · rebase (interactive) · cherry-pick · push / pull / fetch · stash · tag

v0.12.0 Changes 可按 hunk 或变更行暂存或取消暂存。适用于模式未变、已跟踪的普通修改文件，UTF-8 文本补丁上限为 2 MiB，补丁涉及的行须有行终止符。[任务计划](../../tasks/feat-partial-staging/plan.md)

stash 面板：每条 stash 常驻一排带标签的操作按钮（查看 / 应用 / 应用并删除 / 删除）；详情窗口把文件列表与 diff 并排；应用前先检查工作区是否有未提交改动；丢弃前需确认；以未跟踪方式保存的文件也出现在 stash 内容里。

未解决的 index 冲突即使没有进行中的合并，也计入「变更」数量并可打开冲突解决面板；拉取在 stash / fetch 前检查冲突及未完成的 Git 操作。

### 1.2 Visualization

性能为入场券级要求（基线对标 Fork / Sublime Merge）：打开应用到首个可交互界面不可有可感知等待；仓库 history 图（含数万 commit）渲染必须流畅；提交列表在大仓库中滚动同样不得卡顿；大文件 diff 不卡 UI；后台 git 操作不阻塞用户主操作；视觉化渲染具备 lazy 策略。

History graph（commit DAG，筛选 / 搜索；紧凑模式保持圆形节点与 merge 曲线几何，支持横向平移并对齐 refs / SHA / 作者 / 时间列）· 文件 diff（split / unified，character-level 高亮；Shiki 按需加载语言资源并高亮，小文件支持语法着色）· blame / annotate · file tree（**未交付**）· branch tree

History 按提交消息、作者或 SHA 搜索并定位提交。选中提交后展示变更文件、diff 和逐行归属。NSH 迁移移除了 v0.12.0 的两提交比较与路径历史。[迁移计划](../../tasks/refactor-nsh/plan.md)

### 1.3 Advanced Git

- Worktree UI
- Submodule 管理
- Git LFS
- Reflog explorer
- Hooks 编辑器

### 1.4 Workspace 管理

**概念**：Workspace = 一个有名字、持久的 Git 仓库集合 + 共享配置。Workspace 是抽象概念，在文件系统中无实体——不依赖任何 root 目录，也不对应真实文件夹。任何时刻只有一个 active 仓库，但可同时打开多个 Workspace 并一键切换。

**存储**：数据库或 settings 文件，重启后状态完整恢复。

**数据模型**：

```ts
Workspace { id, name, repos: [RepoRef], settings, lastActiveRepoId?, createdAt, updatedAt }
WorkspaceSettings { aiProvider, promptTemplates, commitConvention, themeOverride?, keyBindingProfile }
RepoRef { id, path, nickname?, settingsOverride? }
```

**功能**：

- Workspace CRUD（创建 / 打开 / 重命名 / 删除）
- Repo 添加：init 本地新仓库（不自动初始 commit）/ clone HTTPS（走 `git credential helper`）/ clone SSH（走配置 key）/ 本地已有仓库
- Repo 批量添加：一次选择多个本地文件夹加入，跳过已加入的路径与本批内的重复；不可用的路径会报告，但不中断整批
- Repo 移除 / 重新链接缺失 repo
- Workspace 内切换 repo（侧边栏点击主视图，单 active）
- 新增、init 或 clone 的仓库会保持激活；批量添加激活最后一个新增仓库；worktree 切换保持所选仓库。
- 侧栏工作区选择器与仓库列表支持切换、纵向滚动和拖拽调整顺序，自动滚动到当前仓库
- 多 Workspace 同时打开，状态并行
- 自动刷新：按可配置间隔刷新全部仓库的状态（一次刷新工作区里的每个仓库，默认 5 分钟，间隔可在设置里配置）
- Workspace-scoped 配置：AI prompt 模板和离线模式。commit 规范、主题及 key binding profile 保留工作区字段，命令面板快捷键保存在本机。
- Per-repo 覆盖 Workspace 配置：v0.12.0 可为当前仓库单独启用 AI 离线模式

本次迭代为仓库提供 AI 离线偏好。Workspace 强制离线时所有仓库均离线；允许联网时，单个仓库仍可选择离线。可在常规设置中为命令面板选择本机快捷键，适用于所有仓库。[任务计划](../../tasks/feat-workspace-preferences/plan.md)

**用户旅程**：

- 首次启动：命名 + 添加 repo（手动 file picker / init / clone 任一方式）
- 可选批量导入：用户指定扫描路径，自动加入 Git 仓库（便利功能，非必须）
- 日常：侧边栏显示所有 repo，点击切换 active
- 切换 Workspace：保存当前状态 + 加载 lastActiveRepo

**边界**：

- ❌ 不做并排双 repo 视图
- ❌ 不做 Workspace 嵌套 / 共享 / 同步
- 🔍 待评估：Workspace 模板、全局搜索、启动快捷键（导入 / 导出已交付）

### 1.5 AI 增强能力

**原则**：AI 是协作者而非替代者。所有 AI 输出可审、可改、可一键拒绝。绝不自动 commit / push / merge。AI 默认「建议而非执行」。

- AI commit message 生成：多 commit 累积理解
- AI conflict 解释：语义级，非 diff 罗列
- AI PR 描述
- AI command palette：Cmd+K / Ctrl+K 自然语言驱动（已随 v0.2 交付）
- AI history 解释
- AI repo health
- AI 误操作恢复

### 1.6 AI Provider 集成

**原则**：本地优先 + 隐私可控 + 可配置。diff 默认不离开本机；云端 provider 走 BYOK（API key 不上传至服务端）；在本机筛查 AI prompt 后再发送；完全离线模式一键禁用所有云端调用；AI provider / prompt 模板 / commit 规范 / 主题 / 快捷键均可自定义。

- BYOK：OpenAI / Anthropic / Gemini / DeepSeek / Qwen / Azure OpenAI / 自定义 endpoint
- 本地：Ollama 一键检测 + LM Studio 兼容 endpoint
- Prompt 模板管理（commit / conflict / PR / reflog / health；后两套随 v0.3 恢复与 health 接入）
- Per-repo AI rules（从 `.gitwave/` 目录读取）
- Provider 故障转移
- 「设置 → AI 提供商」统一配置所有工作区的主提供商、模型、端点、备用顺序及密钥。未选择工作区时也可配置。
- 发送前预览（v0.12.0）：七个 AI 入口均可先查看脱敏后的系统提示、用户内容和替换计数，再决定是否发送；也支持直接生成。筛查范围包括已识别的凭证行、常见邮箱和电话号码。详见 [F019](../features/F019-ai-redaction-preview.md)。

### 1.7 Repo 添加 UX

- clone / init 进度 UI 可见
- 错误明确（区分网络 / 凭证 / 权限）
- 一键重试

### 1.8 SSH key 管理

- 一键 add / test / 删除
- GUI 列出已加载 key
- 测试与 GitHub / GitLab 连通性

### 1.9 Collaboration

Remote 管理支持 GitHub、GitLab、Gitea 和自建服务器。GitLab MR、lightweight code review 和 Issue 链接仍待后续。

v0.12.0 支持用已登录的 GitHub CLI 在 github.com 的 origin 仓库创建 PR。先推送当前分支，确认远端同名分支与本地 SHA 一致；在 PR 描述窗口核对目标分支、标题和正文后发起创建，成功后可打开 PR 链接。[任务计划](../../tasks/feat-github-pr/plan.md)

### 1.10 Platform & UX

**原则**：中文 + 英文一等公民；可配置（Theme + CSS 变量覆盖；快捷键全可配，支持 vim mode）。

- macOS 优先：Apple Silicon native
- Windows
- Linux
- Theme：light / dark / follow system + CSS 变量覆盖
- 快捷键全可配（支持 vim mode）— **未交付**
- 本地化：中文 / English 双语 — **已交付**
- macOS 原生菜单可正常打开设置、添加仓库等弹框（启动与菜单重建后保持可用）— **v0.10.1 修复**
- macOS 更新安装后的重启通过系统重新打开应用；重启请求失败时保留已安装状态并显示可重试的错误提示 — **v0.10.2 修复**，见 [任务计划](../../tasks/fix-updater-restart/plan.md)
- 应用、关于窗口与官网使用一致的新版图标 — **v0.9.6**
- 历史优先界面：紧凑 source-list 侧栏与健康摘要、图宽受控且可查看完整拓扑、refs 按需展开、紧凑文件列表、键盘调宽与底栏操作状态 — **v0.10.3**，见 [设计](../../design/08-history-first.md)。新版侧栏的调整见 [F021](../features/F021-workbench-design-directions.md)
- 时间显示统一：各面板的提交时间与操作时间走同一套格式化规则，表现一致 — **已交付**

---

安装包继续使用现有工作区档案，外观、子页布局和偏好迁移按桌面验收清单验证。[迁移验收](../../tasks/refactor-nsh/plan.md)

## 2. 不做清单

### 2.1 永远不做

- 自动 commit / push / merge
- 训练用户代码
- 收集用户代码至服务端
- 锁定 AI provider
- 任何形式的商业化（订阅 / 付费 tier / 团队版收费 / 永久授权）
- IDE 插件

### 2.2 近期不做

- VS Code / JetBrains 插件
- 完整 code review 工具
- CI/CD 编排
- Issue 管理
- 自托管 Git 服务
- 移动端
