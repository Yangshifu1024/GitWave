# 04 · Git CLI Wrapper 架构设计（`internal/gitcli`）

`internal/gitcli` 对应 `crates/gitwave-git`（37 个文件，24,823 行，342 个单测）。本层**借鉴 [jesseduffield/lazygit](https://deepwiki.com/jesseduffield/lazygit/2-architecture) 的 `pkg/commands` 分层思想**，但不直接 `import` Lazygit 源码（因其耦合 TUI 状态、`pkg/common` 翻译与 fork 版 `go-git`）。

## 1. 分层架构

```text
internal/gitcli
├── GitClient (Facade，按仓库路径路由，参考 lazygit/pkg/commands/git.go)
│   ├── WorkingTree   (status / stage / unstage / discard / ignore)
│   ├── Commit        (commit / amend / fixup / reset)
│   ├── Branch        (list / create / delete / checkout / rename / upstream / ahead-behind)
│   ├── History       (log / cursor paging / commit details / recent messages)
│   ├── Diff          (workdir / staged / commit / path / preview / image)
│   ├── Blame         (porcelain blame)
│   ├── Partial       (内存 Patch 引擎 + git apply --cached)
│   ├── Merge         (preview / merge / conflict sides / resolve / abort)
│   ├── Rebase        (regular rebase + 无 PTY interactive rebase)
│   ├── Revert        (revert / cherry-pick)
│   ├── Stash         (list / save / backup / apply / pop / drop / diff)
│   ├── Tag           (list / create / delete)
│   ├── Remote        (list / add / set-url / rename / remove)
│   ├── Sync          (fetch / pull / push / force-with-lease / progress / cancel)
│   ├── Repo          (init / staged clone / head / health)
│   ├── Worktree      (list / add / remove)
│   ├── Submodule     (list / init / update / add / deinit)
│   ├── LFS           (available / install / track / untrack)
│   └── Hooks         (list / read / write + chmod +x)
├── RepoLocker        (按 common .git dir 读写锁 + index.lock 退避重试)
├── batch.CatFilePool (常驻 git cat-file --batch 进程池)
├── patch             (unified diff 解析 / 按行重建 / token 防脏写)
├── askpass           (自调用子进程 --askpass / --seq-editor / --commit-editor)
└── oscommands        (CmdRunner / CmdObj / CmdObjBuilder / 进程树清理)
```

## 2. 执行引擎：`oscommands`（参考 Lazygit `pkg/commands/oscommands`）

### 2.1 核心接口

```go
package oscommands

type CmdRunner interface {
    Run(ctx context.Context, spec CmdSpec) (Result, error)
    RunStream(ctx context.Context, spec CmdSpec, stdout, stderr io.Writer) (exitCode int, err error)
}

type CmdSpec struct {
    Dir           string            // 显式指定仓库路径（禁止依赖进程 cwd）
    Program       string            // 默认已解析的 git 绝对路径
    Args          []string          // 参数切片，严禁拼接 shell 字符串
    Env           []string          // 追加覆盖环境变量
    Stdin         io.Reader         // 如 git apply --cached、git hash-object
    Timeout       time.Duration     // 默认只读 30s；网络同步按策略（如 5m）
    LogRedactions []string          // 日志脱敏关键字（如代理密码/token）
}

type Result struct {
    Stdout   []byte
    Stderr   []byte
    ExitCode int
    Duration time.Duration
}
```

### 2.2 `GitCmdBuilder` 统一注入的安全默认项

所有 `git` 子进程通过 `GitCmdBuilder` 构造，强制注入以下环境变量与参数：

| 项目 | 值 | 目的 |
| --- | --- | --- |
| `LC_ALL` | `C` | 固定英文输出，确保 porcelain/stderr 解析不受系统语言影响 |
| `GIT_TERMINAL_PROMPT` | `0` | 禁止 `git` 阻塞等待 stdin 密码输入 |
| `GIT_OPTIONAL_LOCKS` | `0`（仅只读命令） | 防止 `git status` 刷新索引时与写操作争抢 `index.lock` |
| `GCM_INTERACTIVE` | `never`（当未启用交互回调时） | 防止 Git Credential Manager 后台静默挂起 |
| `-c core.quotepath=false` | CLI 参数 | 禁止把中文/Unicode 文件名转义为八进制 `\344\270\255` |
| `-c color.ui=false` | CLI 参数 | 防止 ANSI 颜色码污染结构化输出 |
| `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` | 来自 `proxy.Snapshot()` | 与 Rust `process.rs` 行为一致 |

### 2.3 跨平台隐藏窗口与进程树清理（补齐 Rust `process.rs` 缺口）

- **Unix（macOS / Linux）**：
  - 设置 `cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}`。
  - 超时或 `ctx.Done()` 时调用 `syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)`，彻底清理 `ssh`、`git-remote-https`、`git-lfs` 等孙子进程（解决 Rust `process.rs` 注释中提到的 plain `child.kill()` 遗留孤儿进程问题）。
- **Windows**：
  - 设置 `cmd.SysProcAttr = &syscall.SysProcAttr{HideWindow: true, CreationFlags: 0x08000000}`（`CREATE_NO_WINDOW`），防止 GUI 闪黑框。
  - 优先使用 Win32 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`），回退 `taskkill /PID <pid> /T /F`。
- **管道排空防死锁**：并发读取 `stdout` 和 `stderr`，子进程退出后设置 5s 排空宽限（对齐 Rust `DRAIN_JOIN_GRACE`），防止 daemon 化孙子进程长期占用管道导致 UI 挂死。

## 3. 多仓库隔离与 `RepoLocker`

GUI 与 Lazygit（单仓 TUI）最大的差异是**多 Workspace 与后台刷新并发**。

1. 通过 `git rev-parse --path-format=absolute --git-common-dir` 归一化仓库锁 key（同一仓库的多个 worktree 共享同一个 common `.git` 目录，ref/pack/config 写操作必须互斥）。
2. 对只读操作获取 `RLock()` 并申请全局并发信号量（默认 `max(4, runtime.NumCPU())`）；对写操作获取 `Lock()`。
3. 若仍遇到外部终端/IDE 占用的 `.git/index.lock`（stderr 含 `Unable to create '...index.lock': File exists`），自动指数退避重试 3 次（50ms → 150ms → 400ms），仍失败则返回 `errcodes.GitIndexLocked`。

## 4. 37 个 Rust 模块 → Git CLI 全量命令映射表

### 4.1 仓库与工作区

| Rust 函数 | Git CLI 命令与关键 Flags | 输出解析 / 关键细节 |
| --- | --- | --- |
| `init(path)` | `git init <path>` | 支持创建目录 |
| `clone_remote` (staged) | `git clone --progress -- <url> <stagingDir>` | 先克隆到同卷临时目录，成功后原子替换目标目录（复用 `clone_destination.rs` 状态机）；解析 stderr `\r` 进度 |
| `head(repo)` | `git status --porcelain=v2 --branch -z` | 一次调用同时拿到 `branch.oid`、`branch.head`、`branch.upstream`、`branch.ab` |
| `status(repo)` | `git status --porcelain=v2 --branch --untracked-files=all --renames -z` | **`-z` NUL 分隔**彻底规避空格/换行/引号文件名；`1`=普通变更、`2`=重命名、`u`=冲突、`?`=未跟踪 |
| `line_counts` | `git diff --numstat -z` 与 `git diff --cached --numstat -z` | 一次合并统计全部文件增删行数，二进制文件输出 `-\t-` |
| `stage_paths` | `git add -- <paths...>` | 超长路径列表分批传入（Windows 命令行上限 32KB，保守按 8KB 分片或 `--pathspec-from-file=- --pathspec-file-nul`） |
| `unstage_paths` | 有 HEAD：`git reset -q HEAD -- <paths...>`；无 HEAD：`git rm --cached -q -- <paths...>` | 兼容 unborn branch（首次提交前） |
| `stage_all` | `git add -A` | — |
| `discard_worktree_changes` | 已跟踪：`git checkout -- <paths...>` 或 `git restore --worktree -- <paths...>`；未跟踪：校验在 workdir 内后删除文件 | 必须先过 `worktree_guard` 防路径逃逸 |
| `commit` / `commit_at` | 先校验 `git rev-parse HEAD` == `expected.OID`，再 `git commit --file=-`（stdin 传 message） | 避免 shell 转义；支持 hooks 自动执行 |
| `create_fixup_commit` | `git commit --fixup=<targetSHA>` | 与 Git 原生 autosquash 前缀一致 |
| `amend_commit` | `git commit --amend --file=-` | 若仅改消息且无暂存改动支持 `--only` |
| `reset_head_hard` | `git reset --hard <oid>` | 写锁保护 |

### 4.2 历史、图谱、Diff 与 Blame

| Rust 函数 | Git CLI 命令与关键 Flags | 输出解析 / 关键细节 |
| --- | --- | --- |
| `commit_log_page` | `git log --topo-order --all --skip=<offset> -n <limit+1> --format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%s%x1f%D%x1e` | 使用 `\x1f`/`\x1e` 分隔符；支持 `--grep` / `--author` / `-- <path>` 过滤；泳道 `Lane` 分配在 Go 内存按页增量计算，游标缓存绑定 `HEAD + refs` 快照 hash（过期返回 `git.history_cursor_expired`） |
| `commit_details` | `git show --no-patch --format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ce%x1f%ct%x1f%B%x1e <sha>` + `git diff-tree --no-commit-id --name-status -r -M --root -z <sha>` | `--root` 兼容根提交 |
| `commits_ahead_of` | `git rev-list --format=... <base>..<head>` | 用于 PR commit 列表 |
| `diff_workdir_to_index` | `git diff --no-ext-diff --no-color -M --unified=3 -- [<path>]` | 禁用外部 diff 工具确保标准 unified diff |
| `diff_index_to_head` | `git diff --cached --no-ext-diff --no-color -M --unified=3 -- [<path>]` | 兼容 unborn branch（对空树 `4b825dc642cb6eb9a060e54bf8d69288fbee4904`） |
| `diff_commit_vs_parent` | `git diff-tree -p --no-commit-id --no-ext-diff --no-color -M --root <sha> -- [<path>]` | — |
| `read_file_content` / `image_preview` | **走常驻 `cat-file --batch`**（输入 `<rev>:<path>\n`） | 避免每次点击文件/图片都 spawn `git.exe`；超过大小上限先通过 `cat-file --batch-check` 拦截 |
| `blame_file` | `git blame --line-porcelain -- <path>` | 解析提交元数据缓存 + 逐行内容 |

### 4.3 分支、标签、Merge、冲突、Rebase、Revert

| Rust 函数 | Git CLI 命令与关键 Flags | 输出解析 / 关键细节 |
| --- | --- | --- |
| `list_branches` | `git for-each-ref --format=%(refname)%00%(refname:short)%00%(objectname)%00%(HEAD)%00%(upstream:short)%00%(upstream:track,nobracket)%00%(committerdate:unix)%00%(subject)%01 refs/heads refs/remotes` | **单次调用**替代 `libgit2` 逐分支遍历与 ahead/behind 计算，性能极佳 |
| `create_branch` | `git branch [-f] <name> <fromSHA>` | — |
| `delete_branch` | `git branch -d <name>`（强制 `-D`） | — |
| `checkout_branch` / `checkout_commit` | `git checkout [-f] <target>`（或 `git switch`） | — |
| `checkout_remote_branch` | `git checkout --track -b <local> <remoteRef>` | — |
| `rename_branch` | `git branch -m/-M <old> <new>` | — |
| `set_branch_upstream` | `git branch --set-upstream-to=<upstream> <branch>` / `--unset-upstream` | — |
| `list_tags` / `create_tag` / `delete_tag` | `git for-each-ref --format=... refs/tags` / `git tag [-a -m ...]` / `git tag -d <name>` | 区分 lightweight 与 annotated tag（`%(objecttype)` / `%(*objectname)`） |
| `merge_preview` | `git merge-tree --write-tree HEAD <branch>`（Git >= 2.38 原生支持；2.32–2.37 回退三方 `merge-base` + `merge-tree`） | **不修改工作区与索引**即可预判冲突文件列表 |
| `merge_branch` | `git merge [--no-ff] --no-edit <branch>` | 退出码非 0 且存在 `MERGE_HEAD` 时识别为冲突状态 |
| `list_conflicts` | `git diff --name-only --diff-filter=U -z` 或 `git ls-files -u -z` | 区分 text 冲突与 delete/modify 树冲突 |
| `get_conflict_sides` | 通过 `cat-file --batch` 读取 `:1:<path>`（base）、`:2:<path>`（ours）、`:3:<path>`（theirs） | 零临时文件 |
| `resolve_conflict` | 写入解决后内容到工作区 + `git add -- <path>` | 校验路径安全与无残留冲突标记（可选） |
| `abort_merge` | `git merge --abort` | `is_merge_in_progress` 检测 `<git-dir>/MERGE_HEAD` 是否存在 |
| `rebase_branch` | `git rebase <upstream>` | 暂停态检测 `<git-dir>/rebase-merge` 或 `rebase-apply` |
| `revert_commit` / `cherry_pick_commit` | `git revert --no-edit <oid>` / `git cherry-pick <oid>` | 支持冲突检测与 `--continue` / `--abort` |

### 4.4 远程同步、Stash、Worktree、Submodule、LFS、Health

| Rust 函数 | Git CLI 命令与关键 Flags | 输出解析 / 关键细节 |
| --- | --- | --- |
| `list_remote_details` | `git remote -v` + `git config --get-regexp '^remote\..*\.(url|pushurl)$'` | 准确区分 fetch URL 与 push URL |
| `fetch` | `git fetch --prune --progress <remote>` | 支持 cancel/timeout + stderr 进度解析 |
| `pull` | `git pull [--rebase|--ff-only] --progress <remote> <branch>` | — |
| `push_with_options` | `git push --progress [--force-with-lease=<ref>:<expectedOID>] [--follow-tags] <remote> <refspec>` | 精确传递 expected OID 保证安全强推 |
| `delete_remote_branch` / tag | `git push <remote> --delete <name>` | 映射 `git.delete_remote_branch_failed` |
| `list_stashes` | `git stash list --format=%gd%x1f%H%x1f%ct%x1f%s%x1e` | — |
| `save_stash` / `apply` / `pop` / `drop` | `git stash push [-u] -m <msg>` / `apply` / `pop` / `drop` | — |
| `stash_diff` | `git stash show -p [--include-untracked] <oid>` | — |
| `list_worktrees` / `add` / `remove` | `git worktree list --porcelain -z` / `add` / `remove` | — |
| `list_submodules` / `init` / `update` / `add` / `deinit` | `git submodule status --recursive` / `init` / `update` / `add` / `deinit` | 结合 `.gitmodules` 读取 URL/branch |
| `lfs_*` | `git lfs version` / `install --local` / `track` / `untrack` | 直接复用现有 Rust CLI 逻辑 |
| `hooks_*` | 直接读写 `git rev-parse --git-path hooks` 下文件 | 不需要调 git 写操作；Unix 自动 `chmod 0755` |
| `collect_health` | `git count-objects -vH` + `git for-each-ref`（陈旧分支） + `git rev-list --objects --all \| git cat-file --batch-check`（大文件 Top N） | 后台异步执行，大仓加超时保护 |

## 5. 内存级 Patch 构建引擎（替代 `partial.rs`）

参考 Lazygit `pkg/commands/patch`，同时严格保留 `crates/gitwave-git/src/partial.rs` 的安全约束：

1. **生成快照（`Preview`）**：
   - 未暂存（`staged=false`）：`git diff --no-ext-diff --no-color --full-index --unified=3 -- <path>`
   - 已暂存（`staged=true`）：`git diff --cached -R --no-ext-diff --no-color --full-index --unified=3 -- <path>`（`-R` 反向补丁用于 unstage）
   - 校验：仅单文件 Modified、普通/可执行 Blob 且 mode 未变、补丁大小 `<= 2 MiB`、合法 UTF-8。
   - **No-newline-at-EOF 改进**：Rust 版遇到 `\ No newline at end of file` 会直接返回 `PARTIAL_UNAVAILABLE`；Go 版初期可保持同样保守策略，Phase 4 参考 Lazygit 增强对尾行缺失换行的支持。
   - 计算防脏写 Token：`sha1(repoGitDir) + ":" + staged + ":" + sha1(rawPatchBytes)`。
2. **按选中行重建 Hunk（`BuildPatch`）**：
   - 遍历目标 Hunk 的行：
     - 未选中的 `+` 行：**跳过**（不计入 `oldCount`/`newCount`）。
     - 未选中的 `-` 行：**转为上下文行 `' ' + line[1:]`**（`oldCount++`, `newCount++`）。
     - 上下文行 `' '`：原样保留（`oldCount++`, `newCount++`）。
     - 选中的 `+` 行：保留（`newCount++`）。
     - 选中的 `-` 行：保留（`oldCount++`）。
   - 重新计算 `@@ -oldStart,oldCount +newStart,newCount @@`（处理 `oldCount==0` 或 `newCount==0` 边界）。
3. **应用到暂存区**：
   - 再次生成快照并比对 `token`，不一致立即返回 `git.partial_unavailable`。
   - 将构建好的补丁写入 stdin 执行：`git apply --cached --unidiff-zero=false --whitespace=nowarn -`。

## 6. 无 PTY 交互式 Rebase（替代 `interactive_rebase.rs`）

Rust `interactive_rebase.rs`（2,146 行）为了绕开终端手动在 `libgit2` 里重放了 commit 与 pause state；切换 Git CLI 后可大幅简化并完全复用 Git 原生 rebase 状态机：

1. **生成计划（`PlanInteractiveRebase`）**：
   - `git log --reverse --format=... <base>..HEAD` 构造 `[]InteractiveRebaseTodo`。
   - 保留 `autosquash` 前缀识别（`fixup!` / `squash!` / `amend!`）与 `pushed_oids_in_todos` 风险提示。
2. **执行（`ExecuteInteractiveRebase`）**：
   - 在临时目录写入目标 todo 文件路径 `GITWAVE_REBASE_TODO_SRC`（如 `pick <sha> ...`, `reword <sha> ...`, `squash <sha> ...`, `fixup <sha> ...`, `drop <sha> ...`）以及可选的 reword/squash 消息映射 JSON `GITWAVE_REBASE_MSGS`。
   - 设置环境变量：
     - `GIT_SEQUENCE_EDITOR=<selfExecutable>`
     - `GIT_EDITOR=<selfExecutable>`
     - `GITWAVE_INTERNAL_MODE` 通过短 wrapper 参数区分（`GIT_SEQUENCE_EDITOR="<exe> --internal-seq-editor"`）
   - 执行 `git rebase -i --no-autosquash <base>`（autosquash 顺序已在 UI 计划阶段可视化重排完成）。
3. **暂停与恢复**：
   - 若遇到冲突或 `edit`，Git 自动暂停并维护 `.git/rebase-merge/`。
   - **重要**：直接兼容用户在外部终端继续/中止 rebase！继续执行 `git rebase --continue`，中止执行 `git rebase --abort`，跳过执行 `git rebase --skip`。

## 7. 凭据与 SSH 认证（`askpass`）

1. 默认完全依赖用户本机的 `git credential helper` 与 `ssh-agent`。
2. 当操作允许弹窗交互（如用户手动点 Fetch/Push/Clone）时：
   - `askpass.Broker` 在本机启动一次性临时 listener（Unix domain socket，权限 `0600`；Windows 用 `127.0.0.1:0` + 随机 256-bit Bearer Token）。
   - 注入环境变量：`GIT_ASKPASS=<exe>`、`SSH_ASKPASS=<exe>`、`SSH_ASKPASS_REQUIRE=force`、`DISPLAY=gitwave:0`、`GITWAVE_ASKPASS_ADDR=...`、`GITWAVE_ASKPASS_TOKEN=...`。
   - `git`/`ssh` 触发 askpass 时，子进程把 prompt（如 `Username for ...` / `Password for ...` / `Enter passphrase ...`）发给主进程，主进程弹出 MyGo 认证对话框，用户输入后返回 stdout 并按用户勾选决定是否通过 `git credential approve` 或 `gitwave.remote` 钥匙串持久化。
   - 后台自动刷新（Auto-Refresh）**绝不注入交互式 askpass**，认证失败静默标记并提示状态角标。

## 8. 性能优化：常驻 `cat-file --batch` 进程池

针对 Windows 上拉起 `git.exe` 约 20–50ms 的开销：

- 每个活动仓库维护最多 1 个 `git cat-file --batch` 与 1 个 `git cat-file --batch-check` 常驻子进程（通过 `sync.Mutex` 串行化单管道请求/响应）。
- 60 秒无请求自动关闭回收，切换/移除仓库或退出应用时主动关闭 stdin 并 `Wait()`。
- 读取错误或 EOF 时自动销毁并在下次请求透明重建。
- **适用场景**：文件 diff 前后全文读取（供 MyGo `DiffView` 展示完整上下文）、图片 diff 的 blob 字节读取、三方冲突 `:1:`/`:2:`/`:3:` 基准读取、仓库健康检查大文件扫描。

## 9. 验收标准

- 本机缺少 `git` 或版本 `< 2.32.0` 时，启动校验返回明确的 `git.binary_missing` / `git.version_unsupported`。
- 移植全部 342 个 `gitwave-git` 测试中的核心行为用例（含 fake `CmdRunner` 解析单测 + 真实临时 Git 仓库集成测试）。
- 压测对比（见 [08-testing-ci-and-release.md](./08-testing-ci-and-release.md) 第 7.2 节 Phase 0 基准与门禁）：万级提交仓库的首屏刷新、分支列表、文件 diff 与图片 blob 读取延迟达标。
