# 01 · 目标架构与仓库目录规划

本文档定义 Go 版 GitWave 的仓库布局、包依赖边界、并发与线程模型，以及与现行 Rust crates 的精确映射关系。

## 1. 仓库托管策略

建议在 **PoC 阶段** 使用独立分支或同仓子目录验证；正式进入 Phase 1 后，推荐两种模式二选一：

- **推荐：单仓双分支（`main` 维持 Rust `v1.7.x`，`v2-go` 承载 Go 重构）**。复用同一 GitHub Issues / Releases / 签名 Secrets，切换时将 `main` 打 tag `v1-rust-eol` 并把 `v2-go` 合并为 `v2.0.0`。
- **备选：同仓根目录先放 `go/` 子模块**。便于直接复用 `assets/locales/`、`assets/icons/` 与 SQL 迁移文件，避免双边拷贝漂移。

无论哪种方式，所有 `assets/locales/{en,zh-CN}/*.json` 与 `assets/icons/` **必须作为单一事实源**通过 `go:embed` 打包进二进制。

## 2. 目标 Go 目录结构

```text
gitwave/
├── go.mod                          # go 1.27.3+, CGO_ENABLED=0
├── go.sum
├── mygo.json                       # 应用元信息（替代 nsh.json，id: desktop.gitwave.work）
├── release.json                    # 版本号单一事实源
├── Makefile                        # dev / fmt / lint / test / check / build
├── assets/                         # 复用现有资源（icons / locales / fonts / licenses）
│   ├── embed.go                    # //go:embed locales icons fonts ...
│   ├── icons/
│   ├── fonts/OpenMono-Regular.ttf
│   └── locales/{en,zh-CN}/*.json   # 23 个命名空间 + check.py
├── cmd/
│   ├── gitwave/
│   │   └── main.go                 # 桌面主入口（含 --askpass / --seq-editor 子模式 dispatch）
│   └── gitwave-bench/
│       └── main.go                 # CLI 性能基准工具（对比 libgit2 与 gitcli）
└── internal/
    ├── domain/                     # 零外部依赖：领域模型、错误码、泳道图算法
    │   ├── app_settings.go
    │   ├── blame.go
    │   ├── branch.go
    │   ├── desktop_preferences.go
    │   ├── diff.go
    │   ├── error.go
    │   ├── errcodes/
    │   │   ├── git.go              # 153 个 git.* 错误码
    │   │   ├── infra.go            # 49 个 ai.*/persist.*/infra.* 错误码
    │   │   └── usecases.go         # 57 个 usecases.* 错误码
    │   ├── history.go
    │   ├── history_graph.go        # RowArt 与 route() 纯函数
    │   ├── hooks.go
    │   ├── lfs.go
    │   ├── stash.go
    │   ├── working_copy.go
    │   ├── workspace.go
    │   └── worktree.go
    ├── storage/                    # 仅依赖 domain + modernc.org/sqlite
    │   ├── sqlite.go               # state_dir、WAL、FK、busy_timeout、0600 权限
    │   ├── migrations.go           # 幂等迁移器（兼容 schema_version 表）
    │   ├── migrations/             # 0001..0004 SQL（与 Rust 版逐字节一致）
    │   ├── workspace_repo.go
    │   ├── app_settings_repo.go
    │   ├── profile.go              # Prod / Dev 隔离档案
    │   └── transfer.go             # Workspace 导入导出 JSON
    ├── gitcli/                     # 仅依赖 domain；参考 Lazygit pkg/commands
    │   ├── client.go               # GitClient 门面（聚合子 commands + RepoLocker）
    │   ├── version.go              # 启动校验 git >= 2.32.0
    │   ├── lock.go                 # 按 repo 路径分片的读写锁 + index.lock 重试
    │   ├── worktree_guard.go       # 路径逃逸防护、脏工作区检查
    │   ├── oscommands/             # 参考 lazygit/pkg/commands/oscommands
    │   │   ├── runner.go           # CmdRunner 接口（支持单测 Fake）
    │   │   ├── cmd_obj.go          # 流式/缓冲/超时/取消/stdin 管道
    │   │   ├── cmd_builder.go      # 注入 LC_ALL=C、proxy、GIT_TERMINAL_PROMPT=0
    │   │   ├── proc_unix.go        # Setpgid + killpg 杀进程树
    │   │   └── proc_windows.go     # HideWindow + Job Object / taskkill 杀进程树
    │   ├── batch/
    │   │   └── catfile.go          # 常驻 git cat-file --batch 进程池（带空闲回收）
    │   ├── patch/                  # 参考 lazygit/pkg/commands/patch
    │   │   ├── parser.go           # unified diff -> FilePatch / Hunk / Line
    │   │   ├── builder.go          # 按选中行重建合法 patch（替代 partial.rs）
    │   │   └── token.go            # SHA-1 快照 token 防脏写
    │   ├── askpass/
    │   │   ├── helper.go           # 自调用子进程模式（--askpass / --seq-editor）
    │   │   └── broker.go           # 本地 IPC（Unix socket / localhost token）回调 UI
    │   ├── working_copy.go
    │   ├── commit.go
    │   ├── branch.go
    │   ├── history.go
    │   ├── diff.go
    │   ├── diff_preview.go
    │   ├── image_preview.go
    │   ├── blame.go
    │   ├── merge.go
    │   ├── conflict.go
    │   ├── rebase.go
    │   ├── interactive_rebase.go
    │   ├── revert.go
    │   ├── stash.go
    │   ├── tag.go
    │   ├── remote.go
    │   ├── sync.go
    │   ├── clone.go                # 分阶段 staged clone 原子替换
    │   ├── worktree.go
    │   ├── submodule.go
    │   ├── lfs.go
    │   ├── hooks.go
    │   └── health.go
    ├── infra/                      # 仅依赖 domain（少量工具接口）
    │   ├── ai/
    │   │   ├── provider.go         # OpenAI / Anthropic / Ollama + failover 链
    │   │   ├── scrubber.go         # 密钥/Token/私钥脱敏 + RedactionCounts
    │   │   ├── rules.go            # 仓库 AI rules 读取
    │   │   ├── language.go         # 回复语言指令拼接
    │   │   └── secrets.go          # Keychain (service: "gitwave.ai")
    │   ├── keychain/
    │   │   └── keyring.go          # 统一封装 go-keyring（gitwave.ai / gitwave.remote）
    │   ├── proxy/
    │   │   ├── proxy.go            # 代理配置快照与 HTTP/CLI 注入
    │   │   ├── detect_darwin.go    # macOS 系统代理探测
    │   │   ├── detect_windows.go   # Windows 注册表代理探测
    │   │   └── detect_linux.go     # 环境变量/桌面代理探测
    │   ├── ssh/
    │   │   └── keys.go             # ssh-add / ssh -T / Windows OpenSSH agent
    │   ├── exttools/
    │   │   ├── open.go             # 文件管理器 / 浏览器打开
    │   │   ├── editors.go          # IDE/编辑器自动探测
    │   │   └── terminals.go        # 终端自动探测与启动
    │   ├── githubpr/
    │   │   └── pr.go               # 解析 GitHub remote 与 gh/API 创建 PR
    │   ├── watcher/
    │   │   └── watcher.go          # fsnotify 仓库监听 + 防抖
    │   ├── sysmon/
    │   │   └── sampler.go          # CPU/内存采样（替代 sysinfo）
    │   └── logging/
    │       └── logger.go           # slog + 按日轮转文件日志
    ├── app/                        # 应用层 Use Cases（依赖 domain/storage/gitcli/infra 接口）
    │   ├── context.go              # AppContext（依赖注入容器、生命周期关闭）
    │   ├── workspaces.go
    │   ├── repositories.go
    │   ├── working_copy.go
    │   ├── history.go
    │   ├── references.go           # branch / tag / merge / rebase / revert / cherry-pick
    │   ├── synchronization.go      # fetch / pull / push / remote 管理 / 多仓后台 fetch
    │   ├── repository_features.go  # submodule / lfs / gitignore / hooks
    │   ├── ai_settings.go
    │   ├── ai_providers.go
    │   ├── ai_prompts.go
    │   ├── ai_preview.go           # 发送前预览缓存与过期清理
    │   ├── network_settings.go
    │   ├── desktop_preferences.go
    │   ├── auto_refresh.go
    │   └── history_time.go
    └── ui/                         # 仅依赖 app + domain + egoist/mygo
        ├── app.go                  # 窗口创建、生命周期、quit guard、menu bar
        ├── state/                  # 应用/仓库状态树、异步任务调度、主线程 dispatch
        ├── i18n/                   # 加载 23 个 JSON 命名空间 + 错误码翻译
        ├── theme/                  # 5 套外观（Neutral/Radix/Glass/LiquidGlass）与字体
        ├── kit/                    # 隔离 mygo beta API 的薄封装基础组件
        ├── workbench/              # 主工作台壳、5 分割条布局、侧边栏、标题栏
        ├── changes/                # 变更列表、DiffView 行/块暂存、提交框、冲突解决
        ├── history/                # Commit Graph Canvas、搜索栏、提交详情、Blame
        ├── branches/               # 分支/标签/Stash/Worktree/Submodule/Remote 面板
        ├── rebase/                 # 交互式 Rebase 拖拽/重排/autosquash 弹窗
        ├── imagediff/              # 图片并排/叠层对比
        ├── ai/                     # AI 预览确认、PR 描述生成、AI 设置
        ├── settings/               # 通用、外观、SSH、代理、外部工具、LFS、Hooks、健康报告
        └── dialogs/                # 添加/克隆仓库、工作区导入导出、命令面板、关于、更新
```

## 3. 分层依赖规则（强制 CI 检查）

依赖方向严格单向，禁止反向或跨层循环引用：

```text
cmd/gitwave
    └──► internal/ui
            └──► internal/app
                    ├──► internal/storage ──► internal/domain
                    ├──► internal/gitcli  ──► internal/domain
                    └──► internal/infra   ──► internal/domain
```

硬性约束：
1. `internal/domain` **禁止** `import` 任何第三方包（仅允许 Go 标准库）。
2. `internal/gitcli` **禁止** `import` `internal/ui`、`internal/storage`、`internal/app`。需要向 UI 请求凭据或上报进度时，通过注入的回调接口 `AskPassHandler` / `ProgressFunc` 完成。
3. `internal/ui` **禁止**直接执行 `os/exec` 或操作 SQLite，所有业务动作必须经由 `internal/app` 的 `Service` 方法调用。
4. `internal/ui` 下除 `internal/ui/kit` 与 `internal/ui/theme` 外，业务视图尽量通过 `kit` 使用样式 token，以降低 `mygo` 从 `1.0.0-beta.4` 升级至 `1.0.0` 的改动面。

## 4. 自调用子进程模式（Zero Extra Binaries）

桌面端需要两个轻量 CLI 钩子给 `git` 回调：
- `GIT_ASKPASS` / `SSH_ASKPASS`：私有仓库认证回调。
- `GIT_SEQUENCE_EDITOR` / `GIT_EDITOR`：无终端交互式 `git rebase -i` 自动改写 todo 文件与 reword 消息。

为了避免打包额外可执行文件引发 macOS 公证/Windows 杀毒误报，`cmd/gitwave/main.go` 在初始化 MyGo 图形后端**之前**检查环境变量或首个参数：

```go
func main() {
    switch os.Getenv("GITWAVE_INTERNAL_MODE") {
    case "askpass":
        os.Exit(askpass.RunHelper(os.Args[1:]))
    case "seq-editor":
        os.Exit(askpass.RunSequenceEditor(os.Args[1:]))
    case "commit-editor":
        os.Exit(askpass.RunCommitEditor(os.Args[1:]))
    }
    // 正常启动 MyGo 桌面应用
    runDesktopApp()
}
```

这样 `git` 调用当前可执行文件路径 `os.Executable()` 时，进程在毫秒级内完成 IPC 通信并退出，**完全不触发 Cocoa/GTK/Win32 窗口初始化**。

## 5. 并发与线程模型

MyGo 在 `init()` 中执行 `runtime.LockOSThread()`（见 [mygo.go](https://github.com/egoist/mygo/blob/main/mygo.go)），要求所有 `ui.*` 构建与渲染必须在主线程完成：

1. **UI 主线程**：只做帧绘制、状态读取与轻量同步交互（绝不在 `view(c *ui.Context)` 内调用 Git CLI、SQLite 或 HTTP）。
2. **后台任务调度器（`internal/ui/state.TaskRunner`）**：
   - 每个异步请求绑定 `context.Context` 与 `generation uint64`（版本号）。
   - 切换仓库或重复触发查询（如快速输入搜索词）时，自动 `cancel()` 旧请求并丢弃过期 `generation` 的结果，杜绝 UI 竞态回写。
   - 后台 goroutine 计算完毕后，通过 MyGo 提供的线程安全调度方法（dispatch 回主线程并触发重绘）原子更新 UI 状态 struct。
3. **仓库级锁（`internal/gitcli.RepoLocker`）**：
   - 以规范化后的 `.git` 目录路径（处理 symlink 与 worktree 共享 common dir）为 key 维护 `sync.RWMutex`。
   - **只读命令**（`log`、`diff`、`blame`、`show`、`cat-file`）持读锁，可并发执行（并受全局信号量限制，默认 `max(4, runtime.NumCPU())`，防止 Windows 瞬时拉起过多 `git.exe`）。
   - **写命令**（`add`、`commit`、`checkout`、`merge`、`rebase`、`stash`、`fetch`、`push`）持写锁，保证同一仓库同一时刻仅有一个写操作，避免 `.git/index.lock` 冲突。
4. **长耗时网络同步**：支持主动取消（Cancel 按钮）、全局超时，以及进度流式回传（通过解析 `git --progress` stderr 中的 `\r` 进度行）。

## 6. 纯 Go 工具链与依赖选型（`CGO_ENABLED=0`）

| 能力 | Rust 现用 Crate | Go 目标依赖 | CGO 需求 |
| --- | --- | --- | --- |
| 桌面 UI / GPU 渲染 | `nsh-core` / `nsh-base` 0.8.1 | `github.com/egoist/mygo`（锁 `v1.0.0-beta.4`） | 无 |
| 图标集 | `nsh-icon-phosphor` 0.2.4 | 嵌入式 SVG（Lucide 或导出 Phosphor SVG） | 无 |
| SQLite | `rusqlite` 0.40 (bundled) | `modernc.org/sqlite` | 无 |
| Git 引擎 | `git2` (vendored libgit2 + openssl) | `internal/gitcli`（调用本机 `git` >= 2.32） | 无 |
| HTTP / TLS | `reqwest` 0.12 (rustls) | Go 标准库 `net/http` + `crypto/tls` | 无 |
| 系统钥匙串 | `keyring` 3 | `github.com/zalando/go-keyring`（验证 3 端无 CGO） | 无（macOS 走 `security` CLI / Windows 走 Win32 DLL / Linux 走 D-Bus） |
| 文件监听 | 轮询 / 手动刷新 | `github.com/fsnotify/fsnotify` | 无 |
| UUID | 字符串 ID | `github.com/google/uuid` | 无 |
| 图片解码 / SVG | `image` 0.25 + `resvg` 0.50 | 标准库 `image/*` + `golang.org/x/image` + MyGo 原生 SVG | 无 |
| 结构化日志 | `tracing` 0.1 + `tracing-appender` | Go 标准库 `log/slog` + `gopkg.in/natefinch/lumberjack.v2` | 无 |
| 系统资源采样 | `sysinfo` 0.40 | `github.com/shirou/gopsutil/v4`（仅进程 CPU/RSS） | 无 |

> **注意**：在 Phase 0 初始化 `go.mod` 后，必须在 macOS/Windows/Linux 三个 CI runner 上均以 `CGO_ENABLED=0 go build ./...` 验证上述全部依赖确实零 CGO（重点验证 `go-keyring` 与 `gopsutil/v4` 在 macOS/Windows 上的行为）。
