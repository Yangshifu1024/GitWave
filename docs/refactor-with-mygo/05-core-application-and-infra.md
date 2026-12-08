# 05 · 应用层、基础设施与 MyGo UI 主题设计（`internal/app` / `infra` / `ui`）

本模块对应 `crates/gitwave-core`（83 个文件，27,397 行，225 个单测 + 异步测试）。Go 版将其清晰拆分为：
- **`internal/app`**：业务用例编排、事务/乐观锁、AI 预览状态机、多仓后台刷新。
- **`internal/infra`**：AI HTTP 客户端、脱敏器、钥匙串、系统代理、SSH 管理、外部工具探测、GitHub PR、文件监听、资源采样与日志。

## 1. `AppContext` 依赖容器（`internal/app/context.go`）

```go
type AppContext struct {
    Workspaces  storage.WorkspaceRepository
    Settings    storage.AppSettingsRepository
    Git         *gitcli.GitClient
    AI          *ai.Client
    Secrets     keychain.Store
    Proxy       *proxy.Manager
    SSH         *ssh.Manager
    ExtTools    *exttools.Registry
    Watcher     *watcher.RepoWatcher
    Logger      *slog.Logger

    aiPreviews  *PreviewStore      // 内存暂存待发送 AI 预览（带 TTL）
    syncCancels *SyncCancelRegistry // 按 (workspaceID, repoID) 管理可取消同步任务
    closeOnce   sync.Once
}
```

## 2. 应用层 Use Cases 拆分清单

对照 `crates/gitwave-core/src/application/use_cases/*.rs` 的全部公共入口：

| Go 文件 | 对应 Rust 模块 | 核心用例与关键不变量 |
| --- | --- | --- |
| `workspaces.go` | `workspaces.rs` / `catalog.rs` | 创建/重命名/删除 Workspace、切换活动仓库并持久化 `last_active_repo_id`、名称非空校验（`usecases.workspace.name_empty`） |
| `repositories.go` | `repositories.rs` | `InitRepo`、`AddLocalRepo(s)`（批量去重与合法性校验）、`RemoveRepo`、`RelinkRepo`（修复 `missing` 状态）、`ReorderRepos`（事务更新 `position`）、`CloneRepoStaged`（分阶段原子克隆） |
| `working_copy.go` | `working_copy.rs` | `GetWorkingCopy`、`GetDirtyRepos`（供 Quit Guard 与侧边栏角标）、`StageFiles`/`UnstageFiles`/`StageAll`、`PreviewPartial`/`ApplyPartial`、`Commit`/`CommitAt`、`AmendCommit`、`CreateFixupCommit`、`DiscardChanges`、`IgnorePath` |
| `history.go` | `history.rs` | `GetCommitLog`、`GetCommitPage`（游标分页）、`GetCommitDetails`、`GetWorkdirDiff`、`GetCommitDiff`、`GetFileDiff`、`GetDiffPreview`、`GetImageBytesAt`、`GetBlame`、`GetHealth` |
| `references.go` | `references.rs` + `branch_checkout/*` | 分支 CRUD/重命名/upstream/ahead-behind、`CheckoutBranch`/`CheckoutRemoteBranch`/`CheckoutCommit`、`MergePreview`/`MergeBranch`/`ListConflicts`/`GetConflictSides`/`ResolveConflict`/`AbortMerge`、`RebaseBranch`、`PlanInteractiveRebase`/`ExecuteInteractiveRebase`/`Continue`/`Abort`、`RevertCommit`/`CherryPickCommit`、`ResetHard`、Tag CRUD |
| `synchronization.go` | `synchronization.rs` + `sync_ops.rs` | Remote CRUD（含独立 `pushurl`）、`Fetch`、`Pull`、`Push`（含 `PushLease` expected OID 安全强推、tag 提示）、`FetchWorkspaceRepos`（自动刷新只读/后台模式） |
| `repository_features.go` | `repository_features.rs` | Submodule CRUD、`LfsStatus`/`Install`/`Track`/`Untrack`、`.gitignore` 读写、Git Hooks 列表/读取/保存 |
| `ai_settings.go` | `ai_settings.rs` | 全局 AI provider 配置读写（`CompareAndSet` 防止多实例覆盖，冲突返回 `usecases.ai.settings_changed`） |
| `ai_providers.go` | `ai_providers.rs` | Keychain API Key 增删查状态（不向 UI 回传明文 Key）、各 provider 默认模型映射 |
| `ai_prompts.go` | `ai_prompts.rs` | Commit message / PR description / Diff explain / Conflict explain / Health summary 的 prompt 组装、仓库 AI rules 注入、回复语言指令拼接 |
| `ai_preview.go` | `ai_preview.rs` | 生成脱敏后的预览载荷并颁发 `previewID`（TTL 过期返回 `usecases.ai.preview_expired`）、用户确认后按 `previewID` 发送（确保“所见即所发”） |
| `network_settings.go` | `network_settings.rs` | 代理配置读写与实时生效（同步刷新 HTTP client 与 `gitcli` 代理快照）、SSH key 列表/添加/删除/连接测试/启动 Windows agent |
| `desktop_preferences.go` | `desktop_preferences.rs` | 主题、外观样式、字体、语言、快捷键、布局比例读写与双 key 回退 |
| `auto_refresh.go` | `auto_refresh.rs` | 定时后台 fetch 调度 + 结合 `fsnotify` 事件防抖刷新活动仓库 |
| `history_time.go` | `history_time.rs` | 相对时间（中英文）与绝对时间戳格式化 |

### 关键简化点：`branch_checkout/*` 事务逻辑

现行 Rust `crates/gitwave-core/src/application/branch_checkout/` 下有大量文件（`commit_rewrite/*`, `rebase/pause.rs`, `rebase/resume.rs`, `state_file.rs`）用于弥补 `libgit2` 缺乏原生 reflog/rebase 暂停态的问题。切换到 Git CLI 后：
- **交由 Git 原生维护**：`MERGE_HEAD`、`CHERRY_PICK_HEAD`、`REVERT_HEAD`、`rebase-merge/` 以及 `reflog` 均由 `git` 自身原子更新。
- **应用层仅需保留**：前置脏工作区检查（可选自动 stash 备份 → `backup_tracked`）、操作后状态快照刷新、以及与外部终端一致的暂停态识别函数 `DetectRepoState(repoPath)`。

## 3. AI 子系统（`internal/infra/ai`）

严格遵循 `AGENTS.md` 核心约束：**BYOK、绝不自动执行 commit/push/merge、发送前必须预览与脱敏、支持离线模式**。

### 3.1 Provider 适配与 Failover 链（对应 `provider.rs`）

支持 3 类 Provider，统一通过 Go 标准库 `net/http` 实现（复用系统/手动代理 `http.Transport`）：

| Provider | 协议与端点 | 认证头 | 特殊错误处理 |
| --- | --- | --- | --- |
| `openai` | OpenAI Chat Completions（兼容自定义 `base_url`） | `Authorization: Bearer <key>` | 缺失 Key → `ai.openai.key_missing`；空内容 → `ai.openai.empty_content` |
| `anthropic` | Anthropic Messages API（`anthropic-version`） | `x-api-key: <key>` | `stop_reason == "max_tokens"` 且无文本 → `ai.anthropic.max_tokens` |
| `ollama` | 本地 `/api/chat` 与 `/api/tags` 探测 | 无（校验 `offline_ollama_base` 仅限 loopback 地址） | 连接失败 → `ai.ollama.unreachable` |

**Failover 规则**：
- 主 provider + `ai_failover` 列表按序尝试。
- HTTP `401` / `403` 归类为凭据错误，**不重试**同一 provider，立即记录 `ProviderAttempt` 并中止或按策略返回 `ai.provider_http`。
- 网络错误 / `429` / `5xx` 切换下一个 fallback provider；全部失败返回 `ai.all_attempts_failed`（携带每次尝试摘要）。
- **离线模式（`ai_offline == true`）**：拒绝所有云端 provider（返回 `usecases.ai.offline_mode`），仅允许指向本机回环地址（`127.0.0.1` / `localhost` / `::1`）的 `ollama`。
- **流式输出支持**：新增可选 `Stream(ctx, req, onDelta func(string))` 方法，直接驱动 MyGo `ui/markdown` 实时渲染变更解释与 PR 描述。

### 3.2 敏感信息脱敏器（`scrubber.go`）

1:1 移植 `crates/gitwave-core/src/infrastructure/ai/scrubber.rs`（427 行）的全部正则规则与私钥块检测：
- `ContainsPrivateKey(input []byte) bool`：检测 `-----BEGIN ... PRIVATE KEY-----`。
- `Scrub(raw string) (PreparedPrompt, RedactionCounts)`：统计各类脱敏次数（API keys、Bearer tokens、AWS/GitHub tokens、URL 内嵌密码、私钥等），在 UI 预览弹窗中明确提示用户“已自动脱敏 N 处敏感内容”。
- 规则清单在 `scrubber_test.go` 中用与 Rust 相同的正反例逐条覆盖。

### 3.3 发送前预览两阶段协议（`ai_preview.go`）

1. **Stage 1 — `BuildPreview`**：收集 diff/commits + 仓库 AI rules（`rules.rs`）+ prompt 模板 → 经 `scrubber` 脱敏 → 存入 `PreviewStore`（分配递增 `uint64` ID 与 TTL，如 10 分钟；上限淘汰防内存增长）→ 返回完整 `system`/`user` 文本与 `RedactionCounts` 给 UI 展示。
2. **Stage 2 — `ConfirmAndSend(previewID, editedText?)`**：按 `previewID` 取出（过期报错 `usecases.ai.preview_expired`），允许用户在预览框二次编辑后再发送；取消时调用 `Discard(previewID)` 立即释放。

## 4. 其余基础设施模块

### 4.1 代理管理（`internal/infra/proxy`）

- 维护原子快照 `atomic.Pointer[ResolvedProxy]`，支持 `system` / `manual` / `none` 三种模式。
- 平台探测（纯 Go，零 CGO）：
  - **macOS**：执行 `scutil --proxy` 解析 HTTP/HTTPS/SOCKS 与 `ExceptionsList`（或调用 SystemConfiguration via purego）。
  - **Windows**：通过 `golang.org/x/sys/windows/registry` 读取 `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings`（`ProxyEnable`、`ProxyServer`、`ProxyOverride`）。
  - **Linux**：读取 `HTTPS_PROXY`/`HTTP_PROXY`/`NO_PROXY`（含小写）及可选 `gsettings`。
- **双端一致注入**：变更后同步更新 `http.Transport.Proxy` 与 `gitcli` 子进程环境变量，并在日志中自动掩码 URL 内嵌凭据。

### 4.2 SSH Key 与 Agent 管理（`internal/infra/ssh`）

- `ListLoaded()`：调用 `ssh-add -L` 并扫描 `~/.ssh/*.pub`。
- `Add(path)` / `Delete(path)`：调用 `ssh-add <path>` / `ssh-add -d <path>`（支持 `~` 展开与带密码私钥通过 `SSH_ASKPASS` 回调）。
- `TestConnection(host, user)`：调用 `ssh -T -o BatchMode=yes -o ConnectTimeout=10 <user>@<host>`（注意 GitHub 返回退出码 1 但 stderr 含 `successfully authenticated` 视为成功）。
- `StartWindowsAgentService()`：Windows 下通过 `sc start ssh-agent` / PowerShell 提示提权。

### 4.3 外部工具探测（`internal/infra/exttools`）

对照 `external_tools/mod.rs`（314 行）与 `terminals.rs`（424 行）：
- **文件管理器 / 浏览器**：macOS `open`（`-R` 选中文件）、Windows `explorer` / `rundll32 url.dll,FileProtocolHandler`、Linux `xdg-open`。
- **终端探测器**：macOS（Terminal, iTerm2, Ghostty, Warp, Kitty, Alacritty, WezTerm）、Windows（Windows Terminal, PowerShell 7, Git Bash, CMD）、Linux（GNOME Terminal, Konsole, Ghostty, Kitty, Alacritty, WezTerm）。
- **编辑器探测器**：VS Code, Cursor, Zed, Windsurf, JetBrains 系列, Sublime Text, Neovim GUI 等，保留用户自定义路径覆盖。

### 4.4 GitHub PR 创建（`internal/infra/githubpr`）

- 从 remote URL（SSH `git@github.com:owner/repo.git` 与 HTTPS）解析 `Target{Host, Owner, Repo, BaseBranch, HeadBranch}`（支持 GitHub Enterprise Host）。
- 沿用 `github_pr.rs`（336 行）的创建逻辑：优先调用已登录的 `gh pr create` CLI 或回退浏览器打开预填 compare URL（遵守绝不未经用户确认提交/推送原则）。

### 4.5 文件系统监听与防抖（`internal/infra/watcher`）

现行 Rust 版主要依赖手动/定时刷新；Go 版借助 `fsnotify` 提供更低延迟的自动刷新：
- 仅监听**当前活动仓库**的：
  - `.git/HEAD`、`.git/index`、`.git/MERGE_HEAD`、`.git/refs/`（捕获外部终端 commit/checkout/merge/rebase）。
  - 工作区顶层与已展开目录（**严格忽略** `.git/objects/`、`.git/logs/`、`node_modules/`、`target/`、`vendor/` 等高频噪声目录，防止 Linux `inotify` watch 耗尽）。
- 合并事件并做 **250ms–400ms 防抖**；在 GitWave 自身持有仓库写锁期间产生的事件自动抑制，写锁释放后统一做一次精确刷新。

### 4.6 日志与资源监控

- **日志（`internal/infra/logging`）**：Go 标准库 `log/slog` 输出 JSON 日志到 `<state_dir>/logs/gitwave.log`，通过 `lumberjack` 按大小/天数轮转；支持 `GITWAVE_LOG=debug`。
- **资源监控（`internal/infra/sysmon`）**：当 `gitwave.debug.showResourceUsage` 开启时，每 2 秒采样自身进程（及可选子进程）CPU% 与 RSS 内存，关闭时停止 goroutine 零开销。

## 5. 验收标准

- 移植 `crates/gitwave-core/src/application/use_cases/tests/` 全部 13 个集成测试文件（`ai_policies`, `catalog`, `checkout`, `history`, `history_remote_transport`, `history_rewrite`, `merge_rebase`, `network_settings`, `preview_transport`, `reference_management`, `synchronization`, `tags`, `working_copy`）。
- `scrubber` 脱敏规则 100% 通过正反例测试；离线模式下任何云端 AI 请求零外发网络包（用 `httptest.Server` 断言）。
- Windows / macOS / Linux 三端代理探测与 `fsnotify` 防抖单测通过。

## 6. MyGo UI 架构、核心视图与主题材质（`internal/ui`）

> 对应 `crates/gitwave-ui`（42 个文件，26,765 行，33 个单测），基于 [egoist/mygo](https://github.com/egoist/mygo)（锁 `v1.0.0-beta.4`，纯 Go 原生 GPU 渲染，零 WebView）构建。

### 6.1 API 隔离层（`internal/ui/kit`）

因 `mygo` 仍处 `1.0.0-beta.4`，近期发生过 `ui.Style` 替换为类型化样式属性、组件签名去 window context 等破坏性调整（见 [MyGo Releases](https://github.com/egoist/mygo/releases)）。为控制后续升级至 `1.0.0` 正式版的改动面：

- 在 `internal/ui/kit` 统一封装项目级原子控件：`Button`、`IconButton`、`Badge`、`Panel`、`Card`、`SectionHeader`、`SearchInput`、`Modal`、`ConfirmDialog`、`ToastHost`、`EmptyState`、`SplitPane`、`ContextMenu`。
- 业务视图包只消费 `kit` 与 `theme.Tokens`，避免在几十个文件里散落硬编码样式调用。
- 可参考社区开源的 [lobehub/lobe-mygo](https://github.com/lobehub/lobe-mygo) 与 [josexy/nuxt-ui-go](https://github.com/josexy/nuxt-ui-go) 的组件组织与无障碍实践。

### 6.2 状态管理与多仓库隔离

MyGo 采用即时模式风格的函数式视图构建，并保留元素身份节点与持久化 handle（见 [MyGo Native UI 文档](https://github.com/egoist/mygo/blob/main/docs/ui/README.md)）：

```go
type AppState struct {
    Ctx             *app.AppContext
    Locale          *i18n.Catalog
    Theme           *theme.Store
    Layout          LayoutState             // 5 个分割条比例 + navigator 显隐
    Workspaces      []domain.WorkspaceSummary
    ActiveWorkspace *domain.Workspace
    RepoStates      map[string]*RepoUIState // 按 repoID 隔离选中项、搜索词与提交草稿
    ActiveTab       WorkbenchTab            // TabChanges | TabHistory
    ActiveDialog    DialogState             // 互斥模态栈
    Toasts          []ToastItem
    CmdPaletteOpen  bool
    ResourceUsage   sysmon.Snapshot
}
```

- **按仓库隔离 UI 状态（`RepoStates[repoID]`）**：切换仓库时保留各自选中的文件 / commit SHA / tab、未提交 commit message 草稿（subject + body + amend 勾选）、历史搜索过滤条件、Diff 滚动位置及同步取消 handle。
- **跨 goroutine 安全**：后台任务完成后仅通过 MyGo 主线程 dispatch 回调修改 `AppState`，严禁在工作 goroutine 中直接写 `AppState` 或调用 `ui.*`。

### 6.3 42 个 Rust UI 文件 → Go 包全量映射

| Go 子包 | 对应 Rust 文件（含 LOC） | MyGo 核心控件 |
| --- | --- | --- |
| `internal/ui/app.go` | `lib.rs` (120), `ui.rs` (581), `quit_guard.rs` (169), `auto_refresh.rs` (209) | `mygo.NewWindow`, `WindowOptions`, 退出拦截回调 |
| `internal/ui/workbench` | `workbench.rs` (3,735), `chrome.rs` (281), `layout.rs` (266), `resource_monitor.rs` (127), `catalog.rs` (4) | 自绘标题栏（高 `42` DIP）、`Sidebar`、嵌套 `SplitView` |
| `internal/ui/changes` | `changes.rs` (2,293), `commit_actions.rs` (887), `ignore_rules.rs` (377) | `Outline`/`List`、`editor.DiffView`、多行 `TextInput` |
| `internal/ui/history` | `history_view.rs` (953), `history_search.rs` (361), `blame.rs` (159) | 虚拟化 `List` + `Canvas`/`Painter`、`SearchField`、`Table` |
| `internal/ui/branches` | `branches.rs` (1,874), `tags.rs` (1,118), `stashes.rs` (1,032), `sync.rs` (1,200), `remotes.rs` (456), `worktrees.rs` (661), `submodules.rs` (685) | `Tree`/`Outline`、`ContextMenu`、`ProgressBar`、`SplitButton` |
| `internal/ui/rebase` | `interactive_rebase.rs` (781) | 支持拖拽重排的 `List`、`Select` |
| `internal/ui/imagediff` | `image_diff.rs` (249) | `Image` + `Slider` |
| `internal/ui/ai` | `ai_settings.rs` (911), `ai_preview.rs` (395), `pr_description.rs` (387) | 流式 `ui/markdown`、`Dialog`、`TextInput`、`Badge` |
| `internal/ui/settings` | `settings.rs` (1,213), `ssh_settings.rs` (527), `external_tools.rs` (496), `hooks.rs` (329), `lfs.rs` (256), `health.rs` (211) | `Form`、`Tabs`、`ShortcutRecorder`、`editor.CodeEditor` |
| `internal/ui/dialogs` | `repository_setup.rs` (685), `repository_add.rs` (325), `workspace_transfer.rs` (362), `confirmation.rs` (223), `updater_feedback.rs` (542), `about.rs` (128), `palette_actions.rs` (14) | `ui/command`、`AlertDialog`、`mygo/plugins/updater/native` |
| `internal/ui/theme` | `appearance.rs` (951) + `radix-theme.json` | 主题 Token + `WindowOptions.Vibrancy` + `plugins/glass` |
| `internal/ui/i18n` | `locale.rs` (232) | 嵌入 `assets/locales/{en,zh-CN}/*.json` |

### 6.4 工作台布局与快捷键规范

窗口默认尺寸 **`1200 × 800`**（对齐 `nsh.json`），开启 `restoreBounds`；顶部自绘标题栏高度固定 **`42` DIP**。

- **左侧 `Navigator`（水平分割，默认 `0.178`，范围 `0.15–0.32`）**：Repos、Branches、Tags、Stashes、Worktrees、Submodules、Remotes。
- **右侧 `Changes` 标签页**：左栏变更文件（水平 `ChangesFiles`，默认 `0.293`）+ 下方 Commit Composer（垂直 `ChangesEditor`，默认 `0.835`）；右栏 `editor.DiffView` / `ImageDiff` / `Conflict Resolver`。
- **右侧 `History` 标签页**：上方搜索栏 + Commit Graph 虚拟列表（垂直 `History`，默认 `0.42`）；下方左栏文件列表（水平 `HistoryFiles`，默认 `0.24`）+ 右栏提交详情 / `DiffView` / `Blame`。
- **分割条键盘交互（对齐 `layout.rs`）**：方向键步进 **`0.02`**，`Shift + 方向键` 步进 **`0.10`**，`Home` 跳至默认值，`End` 跳至最大值；拖动结束后 300ms 防抖写入 `app_settings`。
- **默认快捷键（对齐 `DEFAULT_SHORTCUTS`）**：`mod+1`（Changes）、`mod+2`（History）、`mod+shift+s`（Sync）、`mod+k`（`ui/command` 命令面板），支持通过 `ShortcutRecorder` 自定义。

### 6.5 四大核心高难度组件

1. **Diff 查看器与行级/块级暂存（`internal/ui/changes`）**：基于 `ui/editor.DiffView`（见 [Diff Viewer 文档](https://github.com/egoist/mygo/blob/main/docs/ui/diff-viewer.md)）。
   - `editor.DiffState` 保持 `Old`/`New` buffer、滚动位置、展开状态与 `SplitPercent`，支持双栏/统一视图与 `editor.LanguageFor` 高亮。
   - 利用 `DiffHunkActions` 提供 `Stage Hunk` / `Unstage Hunk` / `Discard Hunk`；利用 `OnGutterButton` 渲染行级勾选态（支持 `Shift+Click` 连续多选）并调用 `app.ApplyPartial`。
   - 超过 `2 MiB` 或二进制文件展示摘要卡片；AI 变更解释可通过 `RenderAnnotation` 内联挂载到行下。
2. **万级提交 Commit Graph 泳道图（`internal/ui/history`）**：
   - 后端分页返回 `CommitPage`（每页 200–500 条），前端仅在数据变化时调用 `domain.Route(commits)` 缓存 `[]domain.RowArt`（严禁每帧重算）。
   - 虚拟化 `ui.List` + `Painter`（见 [Drawing 文档](https://github.com/egoist/mygo/blob/main/docs/ui/drawing.md)）绘制贯通竖线、三次贝塞尔父子连线与普通/Merge/HEAD 节点圆点；距底部 40 行时异步加载下一页。
3. **三方合并冲突解决器（`internal/ui/changes/conflict.go`）**：
   - 通过 `cat-file --batch` 读取 `:1:`（base）、`:2:`（ours）、`:3:`（theirs），解析工作区标准冲突块，支持顶部 `Remaining: N` 与上下跳转。
   - 提供**块级快捷模式**（`Accept Ours` / `Accept Theirs` / `Accept Both` / `Ask AI to Explain`）与**三栏编辑模式**（下方可编辑 `editor.CodeEditor`，保存后 `git add`）。
4. **图片 Diff 对比器（`internal/ui/imagediff`）**：
   - 支持 PNG/JPEG/GIF/WebP/BMP/ICO/SVG，展示双方分辨率、文件体积与变化百分比；提供并排、卷帘滑块与透明度叠层三种模式（透明图叠加棋盘格底纹）。

### 6.6 5 套外观主题与材质系统（`internal/ui/theme`）

完整保留 `crates/gitwave-ui/src/appearance.rs` 的 5 套样式（均支持 Light / Dark / System）：

| Style 枚举 | 持久化 JSON | 底层调色板 | macOS 材质 | Windows 11 材质 | Linux 材质 |
| --- | --- | --- | --- | --- | --- |
| `Neutral` | `"neutral"` | Neutral | `VibrancyNone` | `VibrancyNone` | 不透明画布 |
| `Radix` | `"radix"` | `radix-theme.json` | `VibrancyNone` | `VibrancyNone` | 不透明画布 |
| `NeutralGlass` | `"neutral_glass"` | Neutral + 银冰磨砂 | `VibrancyUnderWindow` / `VibrancySidebar` | `VibrancyMica` / `Acrylic` | 不透明渐变画布 |
| `RadixGlass` | `"radix_glass"` | Radix + 靛蓝磨砂 | `VibrancyUnderWindow` / `VibrancySidebar` | `VibrancyMica` / `Acrylic` | 不透明渐变画布 |
| `LiquidGlass` | `"liquid_glass"` | 清透边框 + 静止色斑 | macOS 26 `VibrancyGlass` | `VibrancyAcrylic` + `plugins/glass` | `plugins/glass` / 静止色斑画布 |

**必须移植至 `theme_test.go` 的对比度与透明度断言**：
- 磨砂/液态玻璃侧边栏与标题栏 alpha `< 0.90`，叠加 `workbench-frost-light` 后综合 alpha 仍 `< 0.90`。
- 浮层 `popover` 原生模糊平台 alpha `0.83–0.84`，非原生回退画布 `0.95–0.96`。
- 暗色侧边栏叠在纯白桌面上的前景对比度 `>= 7.0`（WCAG AAA）；`workbench-muted` 在所有磨砂叠加层上 `>= 4.5`（WCAG AA）。
- `LiquidGlass` 主按钮（`#0071E3` / `#FFFFFF`）对比度 `>= 4.5`，保留 4 个静止色斑 token（Blue / Violet / Rose / Amber）。
- 保留内置 `OpenMono-Regular.ttf` 等宽字体，并将历史值 `"GitWave Roboto Mono*"` 透明映射为内置默认等宽字体。

### 6.7 中英双语 i18n（`internal/ui/i18n`）

- 直接 `go:embed` 现有 **`assets/locales/{en,zh-CN}/*.json`**（23 个命名空间），并调用 `mygo.App.SetLanguages(...)` 同步 MyGo 内置控件语言。
- `TranslateError(err)` 按 `AppError.Code` 查找翻译，缺失时依次回退 `en` 与 `AppError.Message`。

### 6.8 UI 层验收标准

- 5 套主题 × 亮/暗双模式在 `theme_test.go` 中的 WCAG 对比度与 alpha 断言全部通过。
- Changes、History、Branches、AI Preview、Settings 均配备 `ui.Tester` 无头渲染测试（见 [MyGo 性能文档](https://github.com/egoist/mygo/blob/main/docs/ui/performance.md)）。
- 23 个 locale JSON 命名空间 key 一致性校验 100% 通过。
