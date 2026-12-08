# 03 · 存储层与数据兼容方案（`internal/storage`）

`internal/storage` 对应 `crates/gitwave-storage`（8 个文件，2,165 行，29 个单测）。目标是 **100% 兼容 Rust `v1.7.4` 的 `state.db`、开发档案目录、偏好设置键和系统钥匙串**，让老用户升级 `v2.0.0` 零数据丢失。

## 1. 数据库路径与安全初始化

与 `crates/gitwave-storage/src/sqlite.rs` 保持完全一致的目录解析规则：

| 平台 | 生产环境 `state_dir` | 数据库文件 |
| --- | --- | --- |
| macOS | `~/Library/Application Support/GitWave` | `<state_dir>/state.db` |
| Linux | `$XDG_DATA_HOME/GitWave`（默认 `~/.local/share/GitWave`） | `<state_dir>/state.db` |
| Windows | `%APPDATA%\GitWave` | `<state_dir>/state.db` |

> **Go 标准库注意**：`os.UserConfigDir()` 在 macOS 返回 `~/Library/Application Support`，在 Windows 返回 `%APPDATA%`，但**在 Linux 返回 `$XDG_CONFIG_HOME`（`~/.config`）而非 `$XDG_DATA_HOME`（`~/.local/share`）**！因此在 Linux 上必须显式读取 `XDG_DATA_HOME`，为空时回退 `filepath.Join(home, ".local", "share", "GitWave")`，确保与 Rust `dirs::data_dir()` 完全一致。

### 连接参数与 PRAGMA

使用 `modernc.org/sqlite` 打开连接后必须立即设置：

```go
// 1. 单进程内建议对写操作序列化：db.SetMaxOpenConns(1) 或拆分读/写池
// 2. PRAGMA 设置（或通过 DSN _pragma=... 注入每条连接）：
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000; // 5 秒，与 Rust 版一致
```

### Unix 文件权限加固

打开并迁移完成后，在 `unix` 平台上将以下存在的文件统一 `chmod 0600`（失败仅记 `slog.Warn`，不阻断启动）：
- `state.db`
- `state.db-wal`
- `state.db-shm`
- `state.db-journal`

## 2. Schema 与幂等迁移器

### 迁移版本表（精确对齐 `migrations.rs`）

```sql
CREATE TABLE IF NOT EXISTS schema_version (
    version INTEGER PRIMARY KEY NOT NULL
);
```

### 4 个内置迁移文件（逐字节复用 `crates/gitwave-storage/migrations/*.sql`）

1. **`0001-workspaces-repos.sql`**（`version = 1`）
   - `workspaces(id TEXT PK, name TEXT, settings_json TEXT DEFAULT '{}', last_active_repo_id TEXT, created_at INTEGER, updated_at INTEGER)` + `idx_workspaces_updated_at(updated_at DESC)`
   - `repos(id TEXT PK, workspace_id TEXT FK CASCADE, path TEXT, nickname TEXT, settings_override_json TEXT, added_at INTEGER)` + `idx_repos_workspace_id(workspace_id)`
2. **`0002-repos-status.sql`**（`version = 2`）
   - `ALTER TABLE repos ADD COLUMN status TEXT NOT NULL DEFAULT 'active';`
   - `ALTER TABLE repos ADD COLUMN missing_at INTEGER;`
3. **`0003-repos-position.sql`**（`version = 3`）
   - `ALTER TABLE repos ADD COLUMN position INTEGER NOT NULL DEFAULT 0;`
   - 按 `(added_at, id)` 回填每个 workspace 的 `position`。
4. **`0004-app-settings.sql`**（`version = 4`）
   - `app_settings(key TEXT PK, value_json TEXT, updated_at INTEGER)`

### 事务语义要求

- 使用单条 **`BEGIN IMMEDIATE`** 事务包裹整个 `Apply(conn)`，防止双实例并发首次启动时竞态建表。
- 若数据库中 `MAX(version) > latestKnown`（降级运行场景），记录 `slog.Warn` 并跳过未知版本，**不得报错拒绝启动**。
- 新版 Go 如需扩展表结构，必须从 `0005-*.sql` 顺延追加，严禁修改 `0001`–`0004`。

## 3. 全量 `app_settings` 键兼容清单

以下键名全部提取自现有 Rust 源码，Go 版必须继续按原 key 读取；仅在确有必要时新增 key，并做读取回退。

| Key | JSON 值类型 | 默认值 | 来源文件 | 兼容策略 |
| --- | --- | --- | --- | --- |
| `gitwave.ai.providers` | 全局 AI provider JSON | 未配置 | `ai_settings.rs` | 原样读写（含乐观锁/版本冲突检测） |
| `auto_refresh` | 自动刷新配置 JSON | 默认间隔 | `auto_refresh.rs` | 原样读写 |
| `proxy` | `ProxySettings` JSON | `system` | `network_settings.rs` | 原样读写 |
| `auto_update` | `bool` | `true` | `desktop_preferences.rs` | 接入 `mygo/plugins/updater` 开关 |
| `gitwave-theme` | `"system"` / `"light"` / `"dark"` | `"system"` | `desktop_preferences.rs` | 原样读写 |
| `gitwave-style` | `"neutral"` / `"radix"` / `"neutral_glass"` / `"radix_glass"` / `"liquid_glass"` | `"neutral"` | `appearance.rs` | 未知值回退 `"neutral"` |
| `gitwave-font-sans` | `string` | `""`（系统字体） | `desktop_preferences.rs` | 原样读写 |
| `gitwave-font-sans-size` | `string`（整数） | `"16"`（UI scale ×0.75） | `desktop_preferences.rs` | `clamp(12, 20)` |
| `gitwave-font-mono` | `string` | 内置 `OpenMono-Regular` | `desktop_preferences.rs` | 旧值 `"GitWave Roboto Mono*"` 映射为默认等宽字体 |
| `gitwave-font-mono-size` | `string`（浮点） | `"12"` | `desktop_preferences.rs` | `clamp(10.0, 20.0)` |
| `gitwave.language` | `"en"` / `"zh-CN"` | 跟随系统 | `desktop_preferences.rs` | 原样读写 |
| `gitwave.aiLanguage` | `string` | 同 UI 或自动 | `desktop_preferences.rs` | 原样读写 |
| `gitwave.externalTool.terminal` | `string` | 自动探测 | `desktop_preferences.rs` | 原样读写 |
| `gitwave.externalTool.editor` | `string` | 自动探测 | `desktop_preferences.rs` | 原样读写 |
| `gitwave.debug.showResourceUsage` | `bool` | `false` | `desktop_preferences.rs` | 原样读写 |
| `nsh.shortcuts` | `[4]string` | `["mod+1","mod+2","mod+shift+s","mod+k"]` | `desktop_preferences.rs` | **双读兼容**：优先读 `gitwave.shortcuts`，缺失时回退读 `nsh.shortcuts` |
| `nsh.workbench_layout` | `LayoutRatios` JSON | 见下表 | `desktop_preferences.rs` | **双读兼容**：优先读 `gitwave.workbench_layout`，缺失时回退读 `nsh.workbench_layout` |

### `LayoutDivider` 精确范围（`desktop_preferences.rs`）

| 分割条 | JSON 字段 | 最小值 | 默认值 | 最大值 | 轴向 |
| --- | --- | ---: | ---: | ---: | --- |
| `Navigator` | `navigator` | `0.15` | `0.178` | `0.32` | 水平 |
| `History` | `history` | `0.22` | `0.42` | `0.72` | 垂直 |
| `HistoryFiles` | `history_files` | `0.16` | `0.24` | `0.48` | 水平 |
| `ChangesFiles` | `changes_files` | `0.28` | `0.293` | `0.58` | 水平 |
| `ChangesEditor` | `changes_editor` | `0.25` | `0.835` | `0.90` | 垂直 |

## 4. 系统钥匙串（Keychain）兼容

Rust 版在 `crates/gitwave-git/src/keychain.rs` 与 `crates/gitwave-core/src/infrastructure/ai/secrets.rs` 中严格隔离了两个 Service 名，Go 版**必须保持完全一致**：

| 用途 | Service 名称 | Account 格式 | 说明 |
| --- | --- | --- | --- |
| AI Provider API Key | `gitwave.ai` | 保持与 Rust `secrets::account(workspace_id, provider)` 一致 | 升级后用户无需重填 OpenAI / Anthropic Key |
| Git HTTPS 凭据 | `gitwave.remote` | `https/<key>` | 仅用于 inline 认证兜底；常规仍走 `git credential helper` |

> **关键验证点**：在 Phase 0 必须实测 **Rust `keyring` 写入 → Go `go-keyring` 读取** 在 macOS Keychain、Windows Credential Manager、Linux Secret Service 三端是否使用相同的 GenericPassword/TargetName 编码格式；若 Windows TargetName 格式存在差异（例如 `service:account` vs `account.service`），需在 `internal/infra/keychain` 中显式适配旧格式回退读取。

## 5. Repository 接口定义

```go
type WorkspaceRepository interface {
    List(ctx context.Context) ([]domain.WorkspaceSummary, error)
    Get(ctx context.Context, id string) (*domain.Workspace, error)
    Create(ctx context.Context, ws domain.Workspace) error
    Rename(ctx context.Context, id, name string, updatedAt int64) (*domain.RenamedWorkspace, error)
    Delete(ctx context.Context, id string) error
    UpdateSettings(ctx context.Context, id string, settings domain.WorkspaceSettings, updatedAt int64) error
    SetLastActiveRepo(ctx context.Context, workspaceID string, repoID *string, updatedAt int64) error

    AddRepo(ctx context.Context, repo domain.RepoRef) error
    RemoveRepo(ctx context.Context, workspaceID, repoID string) error
    RelinkRepo(ctx context.Context, workspaceID, repoID, newPath string) error
    MarkRepoStatus(ctx context.Context, repoID string, status domain.RepoStatus, missingAt *int64) error
    ReorderRepos(ctx context.Context, workspaceID string, orderedIDs []string) error
}

type AppSettingsRepository interface {
    Get(ctx context.Context, key string) (valueJSON string, ok bool, err error)
    Set(ctx context.Context, key, valueJSON string, updatedAt int64) error
    // CompareAndSet 支持 AI 设置并发修改检测（对应 usecases.ai.settings_changed）
    CompareAndSet(ctx context.Context, key string, expectedJSON *string, newJSON string, updatedAt int64) (updated bool, err error)
    Delete(ctx context.Context, key string) error
}
```

## 6. 隔离开发档案与 Workspace 导入导出

- **Dev Profile**：`make dev` 通过环境变量（如 `GITWAVE_PROFILE=dev`）使用独立数据目录（对齐 `crates/gitwave-storage/src/profile.rs`），避免开发调试污染用户正式 `state.db`。
- **原子写入**：Workspace 导出文件（`transfer.go`）采用 `临时文件 + fsync + os.Rename` 原子替换；校验导出文件名合法性（过滤路径分隔符与非法字符）。

## 7. 验收标准

- 拿一份 Rust `v1.7.4` 实际使用过的 `state.db` 样本直接用 Go `storage.OpenAt` 打开，能无损读出全部 Workspace、仓库顺序（`position`）、`missing` 状态、设置 JSON 与偏好键。
- 移植全部 29 个 Rust `gitwave-storage` 单测（含 v2 → v3 `position` 回填、并发 `Apply` 幂等性、Unix `0600` 权限检查）。
- 完成三端 Keychain 跨语言读写互操作测试。
