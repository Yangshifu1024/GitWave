# 02 · 领域模型与错误码体系（`internal/domain`）

`internal/domain` 对应 `crates/gitwave-domain`（20 个文件，2,332 行，34 个单测）。该包**零第三方依赖**，是存储层、Git 层、应用层与 UI 层的共同数据契约。

## 1. JSON 序列化兼容性铁律

因为 Go 版必须**直接读取 Rust `v1.7.4` 写入的 `state.db` 与 Workspace 导出文件**，所有持久化的结构体与枚举必须严格保持字段名、类型与默认值一致：

1. **字段命名**：一律 `snake_case`（与 Rust `serde` 默认一致）。
2. **可选字段**：指针类型 `*string` / `*int64` / `*float32`，必要时使用 `omitempty`，反序列化缺省时不得报错。
3. **枚举值**：统一序列化为 `snake_case` 字符串（例如 `RepoStatus`: `"active"` / `"missing"`）。
4. **未知字段容错**：`encoding/json` 默认忽略未知字段，**禁止**在反序列化数据库 JSON 时调用 `DisallowUnknownFields()`，以确保旧/新版本混用平滑降级。
5. **历史字段保真**：`PromptTemplates` 必须保留 `reflog` 字段（Rust 中的 `legacy_reflog`），读写 round-trip 不能丢弃用户的旧恢复模板（参见 `crates/gitwave-domain/src/workspace.rs` 单测 `saving_settings_preserves_the_legacy_reflog_template`）。

## 2. 核心结构体精确映射

### 2.1 Workspace 与 Repo（对应 `workspace.rs`）

```go
package domain

type RepoStatus string

const (
    RepoStatusActive  RepoStatus = "active"
    RepoStatusMissing RepoStatus = "missing"
)

type Workspace struct {
    ID               string            `json:"id"`
    Name             string            `json:"name"`
    Repos            []RepoRef         `json:"repos"`
    Settings         WorkspaceSettings `json:"settings"`
    LastActiveRepoID *string           `json:"last_active_repo_id"`
    CreatedAt        int64             `json:"created_at"`
    UpdatedAt        int64             `json:"updated_at"`
}

type WorkspaceSettings struct {
    AIProvider        *string            `json:"ai_provider"`
    AIModel           *string            `json:"ai_model"`
    AIBaseURL         *string            `json:"ai_base_url"`
    AIOffline         bool               `json:"ai_offline"`
    AIFailover        []AIProviderConfig `json:"ai_failover"`
    PromptTemplates   PromptTemplates    `json:"prompt_templates"`
    CommitConvention  *string            `json:"commit_convention"`
    ThemeOverride     *string            `json:"theme_override"`
    KeyBindingProfile *string            `json:"key_binding_profile"`
}

type AIProviderConfig struct {
    Provider string  `json:"provider"` // "openai" | "anthropic" | "ollama"
    Model    *string `json:"model"`
    BaseURL  *string `json:"base_url"`
}

type PromptTemplates struct {
    Commit       *string `json:"commit"`
    Conflict     *string `json:"conflict"`
    PR           *string `json:"pr"`
    LegacyReflog *string `json:"reflog,omitempty"` // 保留旧版恢复模板，UI 不展示
    Health       *string `json:"health"`
}

type RepoRef struct {
    ID               string             `json:"id"`
    WorkspaceID      string             `json:"workspace_id"`
    Path             string             `json:"path"`
    Nickname         *string            `json:"nickname"`
    SettingsOverride *WorkspaceSettings `json:"settings_override"`
    Status           RepoStatus         `json:"status"` // 空值默认 RepoStatusActive
    MissingSince     *int64             `json:"missing_since"`
    AddedAt          int64              `json:"added_at"`
}
```

> **开发注意**：Go 中空切片默认序列化为 `null` 而 Rust `Vec` 序列化为 `[]`。为保持 JSON 兼容，在构造 `Workspace.Repos`、`WorkspaceSettings.AIFailover` 等结构体时应初始化为非 nil 空切片，或在自定义 `MarshalJSON` 中兜底。

### 2.2 其余领域文件映射表

| Rust 文件 | 核心类型 | 关键迁移说明 |
| --- | --- | --- |
| `app_settings.go` | `ProxyMode`, `ProxySettings` | `ProxyMode`：`system` / `manual` / `none`（核对 Rust serde tag） |
| `blame.go` | `BlameLine` | 行号、SHA、作者、时间戳、行文本 |
| `branch.go` | `BranchKind`, `BranchInfo`, `CheckoutRemoteOutcome` | `local` / `remote`，含 upstream、ahead/behind、HEAD 标记 |
| `desktop_preferences.go` | `FontPreference`, `LayoutDivider`, `LayoutRatios` | 完整保留全部 key 常量与 `clamp` 范围（见 [03-storage-and-compatibility.md](./03-storage-and-compatibility.md)） |
| `diff.go` | `DiffLineKind`, `DiffLine`, `DiffHunk`, `FileDiff` | `Context` / `Addition` / `Deletion` |
| `history.go` | `FileStatus`, `FileSummary`, `CommitRefKind`, `CommitRef`, `CommitSummary`, `CommitPage`, `CommitDetails`, `PrCommit` | `CommitPage` 游标分页结构需配合 `gitcli` 游标缓存 |
| `history_graph.go` | `RowArt`, `Route(commits []CommitSummary) []RowArt` | 纯函数，直接 1:1 翻译（仅 48 行核心代码） |
| `hooks.go` | `HookInfo` | hook 名称、是否存在、是否可执行 |
| `language.go` | 语言规范化与 locale 匹配 | 统一 `en` / `zh-CN` |
| `lfs.go` | `LfsStatus` | 是否可用、是否已安装、tracked patterns |
| `stash.go` | `StashEntry`, `StashAction` | index、OID、message、timestamp |
| `working_copy.go` | `FileStatusKind`, `FileChange`, `WorkingCopy` | 区分 staged / unstaged / untracked / conflicted |
| `worktree.go` | `WorktreeInfo` | name、path、head SHA、branch、is_main、is_locked |

### 2.3 Commit Graph 泳道路由（`history_graph.go`）

直接保留现行 `route()` 算法，确保泳道连线逻辑与 Rust 版完全一致：

```go
type RowArt struct {
    Through  []uint32
    Incoming []uint32
    Outgoing []uint32
}

func Route(commits []CommitSummary) []RowArt {
    rows := make(map[string]int, len(commits))
    for i, c := range commits {
        rows[c.SHA] = i
    }
    art := make([]RowArt, len(commits))
    for i, child := range commits {
        k := 0
        for _, pSHA := range child.Parents {
            p, ok := rows[pSHA]
            if !ok {
                continue
            }
            target := commits[p].Lane
            travel := child.Lane
            if k > 0 {
                travel = target
            }
            if p > i {
                for r := i + 1; r < p; r++ {
                    art[r].Through = appendUnique(art[r].Through, travel)
                }
            }
            art[p].Incoming = appendUnique(art[p].Incoming, travel)
            if k > 0 {
                art[i].Outgoing = appendUnique(art[i].Outgoing, target)
            }
            k++
        }
    }
    return art
}
```

## 3. 统一错误模型与 259 个错误码

现行 `crates/gitwave-domain/src/error_codes/` 包含 **259 个**稳定 `dot.case` 错误码常量，与 `assets/locales/{en,zh-CN}/errors-*.json` 一一对应：

| 错误码文件 | 常量数 | 对应翻译文件 |
| --- | ---: | --- |
| `error_codes/git.rs` | 153 | `assets/locales/{en,zh-CN}/errors-git.json` |
| `error_codes/infra.rs` | 49 | `assets/locales/{en,zh-CN}/errors-infra.json` |
| `error_codes/usecases.rs` | 57 | `assets/locales/{en,zh-CN}/errors-usecases.json` |

### 3.1 Go `AppError` 定义

```go
package domain

import "fmt"

type ErrorKind string

const (
    ErrKindNotFound   ErrorKind = "not_found"
    ErrKindValidation ErrorKind = "validation"
    ErrKindPermission ErrorKind = "permission"
    ErrKindConflict   ErrorKind = "conflict"
    ErrKindAuth       ErrorKind = "auth"
    ErrKindNetwork    ErrorKind = "network"
    ErrKindTimeout    ErrorKind = "timeout"
    ErrKindCancelled  ErrorKind = "cancelled"
    ErrKindProtocol   ErrorKind = "protocol"
    ErrKindUnknown    ErrorKind = "unknown"
)

type ErrorParam struct {
    Key   string
    Value string
}

type AppError struct {
    Kind    ErrorKind
    Code    string       // dot.case 常量，如 "git.push_lease_stale"
    Message string       // 英文 fallback 文案（翻译缺失时展示）
    Params  []ErrorParam // 模板插值参数
    Cause   error        // 底层原始 error，支持 errors.Is / errors.As
}

func (e *AppError) Error() string {
    if e.Message != "" {
        return fmt.Sprintf("[%s] %s", e.Code, e.Message)
    }
    return e.Code
}

func (e *AppError) Unwrap() error { return e.Cause }
```

### 3.2 错误码迁移与自动校验规则

1. **禁止改名现有错误码字符串**：所有 259 个 `"git.*"`, `"ai.*"`, `"persist.*"`, `"usecases.*"` 值保持原样，从而 100% 复用现有中英文翻译文件。
2. **新增 Git CLI 专属错误码**（同步补充 `en` 与 `zh-CN` 翻译）：
   - `git.binary_missing`：未在 `PATH` 找到 `git` 可执行文件。
   - `git.version_unsupported`：本机 `git` 版本低于 `2.32.0`（附带 `found` / `required` 参数）。
   - `git.index_locked`：`.git/index.lock` 在重试后仍被占用。
3. **Go 单元测试防漂移**：在 `internal/domain/errcodes/consistency_test.go` 中读取嵌入式 `assets/locales/{en,zh-CN}/errors-*.json`，校验：
   - 每个 Go 常量在 `en` 与 `zh-CN` 中都存在对应 key（允许白名单中的纯透传码）。
   - 替换或继续保留 `assets/locales/check.py`，并接入 `make test` 与 CI。
4. **Git stderr → `errcodes/git.go` 分类器**：在 `internal/gitcli/errors.go` 中集中实现 stderr 正则/关键字匹配，将 `LC_ALL=C` 下的 Git 原生报错映射为精确的 `git.*` 错误码（例如 `stale info` → `git.push_lease_stale`，`non-fast-forward` → `git.push_non_fast_forward`，`Authentication failed` / `Permission denied (publickey)` → `git.auth_failed`），避免上层做字符串判断。

## 4. 验收标准

- `go test ./internal/domain/...` 通过且移植全部 34 个 Rust 单测用例。
- 使用 Rust 版生成的真实 JSON 夹具（fixture）测试 Go `Unmarshal` → `Marshal` round-trip 无字段丢失（含 `legacy_reflog`、缺省 `ai_failover`、`RepoStatus` 默认值）。
- 259 个错误码 + 新增 3 个 CLI 错误码与双语 JSON 100% 对齐。
