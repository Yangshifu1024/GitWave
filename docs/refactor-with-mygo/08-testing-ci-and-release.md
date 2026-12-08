# 08 · 测试策略、CI/CD、发布与实施路线图

本文档定义 Go 版 GitWave 的质量门禁、测试迁移矩阵、本地 `Makefile`、GitHub Actions 流水线、`v1.x → v2.0` 的平滑升级策略，以及 Phase 0 PoC 至 Phase 5 发布的分阶段路线图。

## 1. 分层测试金字塔

Go 版延续并强化 Rust `v1.7.4` 的 **680 个测试**（663 `#[test]` + 17 `#[tokio::test]`），按 4 层组织：

| 测试层级 | 运行速度 | 执行方式 | 覆盖重点 |
| --- | --- | --- | --- |
| **L1 纯逻辑单测** | `< 2s` | `go test ./internal/domain/... ./internal/gitcli/patch/...` | 模型 JSON 兼容、泳道图 `Route`、错误码↔locale 校验、Patch 重建算法、AI `scrubber` 脱敏、stderr 分类、主题 WCAG 对比度 |
| **L2 Fake CLI 单测** | `< 3s` | 注入 `FakeCmdRunner` | 各种极端 `porcelain=v2 -z` / `for-each-ref` / `blame --line-porcelain` / `progress` 输出解析、错误码映射、命令参数转义与 Windows 分片 |
| **L3 真实 Git & SQLite 集成测试** | `15–40s` | `t.TempDir()` 真实 `git init` + 本地 bare remote | Checkout、Merge 冲突、交互式 Rebase 暂停/继续/中止、Partial Stage、Staged Clone、Worktree、Submodule、`index.lock` 退避、进程树超时强杀、v1.7.4 `state.db` 样本升级 |
| **L4 无头 UI 视图测试** | `< 10s` | `mygo` `ui.Tester`（见 [MyGo 文档](https://github.com/egoist/mygo/blob/main/docs/ui/README.md)） | Changes/History/Branches/AI Preview/Settings 关键交互、键盘分割条步进、Locale 切换、Quit Guard |

### Rust 测试迁移追踪矩阵

| 原 Rust Crate | 原测试数 | Go 目标包 | 迁移策略 |
| --- | ---: | --- | --- |
| `gitwave-domain` | 34 | `internal/domain` | 100% 逐条移植 |
| `gitwave-storage` | 29 | `internal/storage` | 100% 逐条移植 + 新增真实 `v1.7.4` DB 样本测试 |
| `gitwave-git` | 342 | `internal/gitcli` | 移除 `libgit2` 内部实现细节测试；**100% 保留** Git 行为契约测试，新增 `askpass`/`cat-file --batch`/`killpg` 测试 |
| `gitwave-core` | 225 (+17 async) | `internal/app`, `internal/infra` | 100% 移植 13 个 `use_cases/tests/*` 套件与 `ai/scrubber` 测试 |
| `gitwave-ui` | 33 | `internal/ui` | 100% 移植 `appearance.rs` 对比度/alpha 测试，扩展 `ui.Tester` 交互测试 |

### 强制竞态检测

所有非 UI 后端包在 CI 中必须开启 **`-race`**（注：`-race` 仅在测试阶段启用 CGO，**发布构建严格使用 `CGO_ENABLED=0`**）：
```bash
go test -race -count=1 ./internal/domain/... ./internal/storage/... ./internal/gitcli/... ./internal/app/... ./internal/infra/...
```

## 2. 本地 `Makefile` 规范（对齐现有开发体验）

保留与现行 `Makefile` 一致的命令名（`format` / `fmt-check` / `lint` / `test` / `check` / `build` / `dev`）：

```makefile
GO ?= go
PYTHON ?= python3
GOLANGCI_LINT ?= golangci-lint
MYGO ?= $(GO) tool mygo

.DEFAULT_GOAL := help
.PHONY: format fmt-check lint test check build dev bench help

format: ## 格式化 Go 源码
	gofmt -s -w .

fmt-check: ## 检查 Go 格式
	@test -z "$$(gofmt -s -l .)" || (gofmt -s -l . && exit 1)

lint: ## 静态检查（含依赖边界校验）
	CGO_ENABLED=0 $(GO) vet ./...
	$(GOLANGCI_LINT) run ./...

test: ## 运行全量单元测试与翻译目录校验
	CGO_ENABLED=0 $(GO) test -count=1 ./...
	$(PYTHON) assets/locales/check.py

test-race: ## 运行后端竞态检测测试
	$(GO) test -race -count=1 ./internal/domain/... ./internal/storage/... ./internal/gitcli/... ./internal/app/... ./internal/infra/...

check: fmt-check lint test ## 提交前全量检查（等价 CI）

build: check ## 为当前平台打包 MyGo 桌面应用
	CGO_ENABLED=0 $(MYGO) build

dev: ## 使用隔离开发档案热重载运行
	GITWAVE_PROFILE=dev CGO_ENABLED=0 $(MYGO) dev

bench: ## 运行 Git CLI 性能基准
	CGO_ENABLED=0 $(GO) run ./cmd/gitwave-bench
```

### 架构依赖边界 Linter（`.golangci.yml`）

配置 `depguard` 规则自动阻止越层引用：
- `internal/domain` 仅允许标准库。
- `internal/gitcli` 禁止引入 `internal/app`、`internal/storage`、`internal/ui`、`github.com/egoist/mygo`。
- `internal/ui` 禁止引入 `os/exec`、`database/sql`、`modernc.org/sqlite`、`internal/gitcli`、`internal/storage`。

## 3. 应用配置：`mygo.json`（替代 `nsh.json`）

保持与应用 ID、默认窗口尺寸和图标一致：
- `name`: `"GitWave"`
- `id`: `"desktop.gitwave.work"`（**不得修改**，确保 macOS TCC 权限/钥匙串归属与 Windows 安装升级标识延续）
- `version`: 与 `release.json` 保持同步（CI 强校验）
- `icons`: 复用 `assets/icons/app-icon-macos.png`、`app-icon-desktop.png`、`icon.icns`、`icon.ico`
- `window`: `1200 × 800`，`restoreBounds: true`

## 4. GitHub Actions CI/CD 改造

### 4.1 PR 检查流水线（`.github/workflows/ci.yml`）

三端矩阵并行运行（`ubuntu-24.04`、`windows-2025`、`macos-15`）：
1. `actions/setup-go` 安装 `go-version-file: go.mod`（Go 1.27+）。
2. 检查 `gofmt -s -l .`、`go vet`、`golangci-lint`（含 `depguard`）。
3. 校验 `CGO_ENABLED=0 go build ./cmd/gitwave`（确保零 CGO 退化）。
4. 运行 `go test ./...`（Linux/macOS 追加 `-race`）。
5. 运行 `python3 assets/locales/check.py` 与错误码一致性测试。
6. 对比现行 Rust CI：不再需要安装 `clang`、`cmake`、`libclang-dev`、`libwebkitgtk-6.0-dev`、`libssl-dev` 与编译 vendored `libgit2`/`openssl`，单次 CI 预计从 30–60 分钟缩短至 **5–10 分钟**。

### 4.2 发布流水线（`.github/workflows/build.yml`）

触发条件保持不变：`push` tags `v*` 与 `workflow_dispatch`。

| 平台 | Runner | 打包产物 | 签名与公证 |
| --- | --- | --- | --- |
| **macOS arm64** | `macos-15` | `GitWave-<ver>-macos-arm64.tar.gz` / `.dmg` | 复用现有 `APPLE_CERTIFICATE`、`APPLE_SIGNING_IDENTITY`、`APPLE_API_KEY*`，通过 `mygo` 集成的 `codesign` + `notarytool` + `stapler`（见 [MyGo 架构文档](https://github.com/egoist/mygo/blob/main/docs/architecture.md)） |
| **Windows x64** | `windows-2025` | `GitWave-<ver>-windows-x86_64.zip` + `GitWave-<ver>-windows-x86_64-setup.exe` | 保留 Inno Setup（或 `mygo` 内置安装器）+ 可选代码签名 |
| **Linux x64** | `ubuntu-24.04` | `GitWave-<ver>-linux-x86_64.tar.gz`（可选 AppImage） | 运行时仅依赖系统 GTK（无需 WebKitGTK） |

> **依赖许可证清单**：在 CI 打包前自动生成 `assets/LICENSES-DEPENDENCIES.txt`（例如使用 `go-licenses`），替代现有 Rust `cargo-about`/手工依赖许可文件。

## 5. 自动更新与 `v1.x → v2.0` 升级过渡

### 5.1 `v2.x` 自动更新（`mygo/plugins/updater`）

- 集成 [mygo/plugins/updater](https://github.com/egoist/mygo/blob/main/docs/plugins/updater.md)（使用 `updater/native.Plugin`，全原生 UI，零 WebView）。
- 使用 `mygo keygen` 生成新一对更新签名密钥，写入 GitHub Secrets（如 `MYGO_UPDATE_SIGNING_KEY` / `vars.MYGO_UPDATE_PUBLIC_KEY`），**保留**原 `NSH_UPDATE_*` Secrets 直至 `v1.x` 停止维护。
- 将菜单项 `updater.MenuItem()` 挂载到 macOS App 菜单 About 下方及 Windows/Linux Help 菜单。
- 将现有 `app_settings` 中的 `auto_update` 开关绑定到后台检查策略。

### 5.2 老用户从 `v1.7.x`（NSH）升级到 `v2.0.0`（MyGo）

因为 NSH 的 `nsh-latest.json` 签名格式与 MyGo Updater 清单格式不兼容，**禁止**直接把 `v2.0.0` 推送到旧的 `nsh-latest.json` 导致老客户端验签或自更新崩溃。推荐过渡方案：

1. **发布 `v1.7.last` 过渡提示版**（可选）：在 release notes 与更新弹窗中提示 `v2.0.0` 为 Go 原生架构大版本，引导用户前往 GitHub Releases 手动下载安装（并强调需本机安装 `git >= 2.32.0`）。
2. **首次启动备份**：`v2.0.0` 首次打开 `state.db` 时，若检测到为旧版（无 `v2` 标记 key），自动复制一份 `state.db.v1.bak`（权限 `0600`）以便极端情况回滚。
3. **本机 Git 缺失引导**：`v2.0.0` 首次启动若未检测到 `git` 或版本 `< 2.32.0`，弹出友好引导页，给出平台一键安装命令（macOS `xcode-select --install` / `brew install git`、Windows `winget install Git.Git`、Linux `apt`/`dnf`）与手动指定 `git` 可执行文件路径入口。
4. **回滚方案**：若 `v2.0.0` 出现严重回归，用户重新安装 `v1.7.x` 即可直接兼容读取未改 Schema（`0001`–`0004`）的 `state.db`（或恢复 `state.db.v1.bak`）。

## 6. 第三方依赖安全与版本治理

- `mygo` 升级采用**独立 PR + 三端手测清单**（DiffView、Commit Graph、Liquid Glass、IME、Updater），不与业务功能 PR 混提。
- 启用 Dependabot / Renovate 定期检查 `go.mod` CVE 与 `govulncheck ./...` 接入每周定时 CI。
- 每次 `git release` 严格校验 `release.json`、`mygo.json`、`git tag` 三者版本号一致（沿用现有 `build.yml` `metadata` job 校验逻辑）。

## 7. PoC 验证与分阶段实施路线图（Phase 0 – Phase 5）

本路线图将 83,531 行 Rust 代码重构拆分为 **6 个可独立验收的阶段**（总计约 **10–16 周**，按 1–2 名主力工程师估算）。在 Phase 0 达标前**不得停更**现有 Rust 主线。

### 7.1 阶段总览

| 阶段 | 周期估算 | 核心交付物 | 关键门禁 |
| --- | --- | --- | --- |
| **Phase 0** | 1–2 周 | 高风险项技术 PoC + `cmd/gitwave-bench` | 通过下表 Go/No-Go 量化阈值 |
| **Phase 1** | 2–3 周 | `domain` + `storage` + `gitcli` 无 UI 后端 | 34 + 29 + 342 项核心行为测试与 `-race` 全绿 |
| **Phase 2** | 1–2 周 | `infra` + `app`（Use Cases、AI、SSH、Watcher） | 13 个 `use_cases/tests/*` 套件等价通过 |
| **Phase 3** | 4–5 周 | MyGo 核心工作台 MVP（Changes/History/Sync/AI） | 三端连续一周内部日常自用，P0/P1 清零 |
| **Phase 4** | 2–3 周 | 长尾功能 + 3 套玻璃材质主题 + 双语打磨 | 功能 100% 对齐、`theme_test.go` 全绿 |
| **Phase 5** | 1 周 | 三端 CI 公证 + `updater` + `v2.0.0` 发布切换 | `v2.0.0-beta.1` 老库升级验证通过 |

### 7.2 Phase 0：高风险项技术 PoC（1–2 周）

1. **P0.1 工具链与 `CGO_ENABLED=0` 验证**：搭建最小 `go.mod`（Go 1.27.3+，锁 `mygo@v1.0.0-beta.4`、`modernc.org/sqlite`、`go-keyring`、`fsnotify`、`gopsutil/v4`），在 macOS arm64、Windows x64、Ubuntu 24.04（X11 + Wayland）验证编译与弹窗。
2. **P0.2 `editor.DiffView` 行级/块级暂存原型**：加载 2,000 行含中文/Emoji/超长行的 unified diff，验证双栏/统一模式、`DiffHunkActions`、`OnGutterButton` 行多选及三端中文 IME 候选窗定位。
3. **P0.3 万级提交 Commit Graph 压测**：用 10,000+ 条真实提交配合虚拟化 `ui.List` + `Painter` 绘制贝塞尔泳道图，记录 FPS 与 RSS。
4. **P0.4 Git CLI 性能基准（`cmd/gitwave-bench`）**：在中仓（5k 文件/5k 提交）与大仓（50k 文件/50k 提交）对比 Rust `libgit2` 与 Go `gitcli`（`status --porcelain=v2 -z`、`for-each-ref`、`log` 500 条、连续读取 50 个 blob 的单次 spawn vs `cat-file --batch`）。
5. **P0.5 数据与 Keychain 互操作验证**：用 Go 打开真实 `v1.7.4` `state.db` 验证 WAL 与 JSON round-trip；实测三端 Rust `keyring` 写入的 `gitwave.ai` / `gitwave.remote` 项能否被 Go 正常读取。

**Go / No-Go 量化门禁**：

| 指标 | 通过门槛 | 不达标时的应对方案 |
| --- | --- | --- |
| 三端 `CGO_ENABLED=0` 启动 | macOS / Windows 零崩溃；Linux Wayland/X11 可正常渲染（含软件回退） | 提 issue 跟踪并等待 `1.0.0-rc`，或启用软件渲染回退 |
| `DiffView` 2k 行滚动与行选 | 帧率 `>= 60 FPS`，IME 输入正常 | 提 PR / fork 补丁或自绘虚拟化 diff 列表 |
| 10k 提交图谱滚动 | 帧率 `>= 60 FPS`，RSS `< 150 MB` | 引入离屏曲线缓存或简化连线绘制 |
| Windows 大仓状态刷新 | `status` + `for-each-ref` `< 400 ms`；`cat-file --batch` 50 blobs `< 50 ms` | 加强增量缓存并引导开启 `core.fsmonitor=true` / `core.untrackedCache=true` |
| `state.db` 与 Keychain 兼容 | `state.db` 100% 无损读取；Keychain 三端可读或具备适配层 | 补齐 Windows TargetName 回退读取逻辑 |

### 7.3 Phase 1：底层三件套（2–3 周）

- **Step 1.1 `internal/domain`（2–3 天）**：结构体/JSON tag（空切片序列化 `[]`、`legacy_reflog` 保真）、`Route()` 泳道路由、259 个错误码 + 3 个 CLI 错误码及双语 JSON 一致性测试。
- **Step 1.2 `internal/storage`（2–3 天）**：嵌入 `0001`–`0004` SQL、`BEGIN IMMEDIATE` 幂等迁移器、Linux `$XDG_DATA_HOME` 路径修正、`0600` 权限、Repository 实现（含 `CompareAndSet`）、Dev Profile 与导出导入。
- **Step 1.3 `internal/gitcli` 核心引擎（4–5 天）**：`oscommands`（Unix `killpg`、Windows `HideWindow` + Job Object、5s 管道排空）、`git >= 2.32.0` 校验、`RepoLocker` + `index.lock` 退避、`CatFilePool`、`worktree_guard`、stderr 错误分类器。
- **Step 1.4 `internal/gitcli` 业务命令（7–9 天）**：依次完成 `working_copy`/`commit`/`diff` → `branch`/`history`/`blame`/`tag` → `patch` 引擎 → `merge`/`conflict`/`revert`/`stash` → `remote`/`sync`/`clone`（staged） → `interactive_rebase`（`--internal-seq-editor`） → `askpass` → `worktree`/`submodule`/`lfs`/`hooks`/`health`。

### 7.4 Phase 2：应用层用例与基础设施（1–2 周）

- **Step 2.1 `internal/infra`（4–5 天）**：`logging`、`keychain`、三端 `proxy`、`ai`（OpenAI/Anthropic/Ollama + 流式 + Failover + 离线拦截 + `scrubber`）、`ssh`、`exttools`、`githubpr`、`watcher`（`fsnotify` 防抖 + 写锁抑制）、`sysmon`。
- **Step 2.2 `internal/app`（4–5 天）**：`AppContext`、15 个 use case 模块、`ai_preview` 两阶段 TTL 缓存、`auto_refresh` 后台只读 fetch（禁用交互式 askpass）。

### 7.5 Phase 3：MyGo 核心工作台 MVP（4–5 周）

- **Step 3.1 应用壳与 `kit`（1 周）**：`cmd/gitwave`（含自调用子进程 dispatch）、`mygo.json`、`i18n`、`Neutral`/`Radix` 亮暗主题、`kit` 原子控件、`TaskRunner`（`generation` 防竞态）、42 DIP 标题栏 + 5 分割条 + 多仓 UI 状态隔离。
- **Step 3.2 Changes 工作流（1.5 周）**：文件树/平铺列表、右键菜单、`editor.DiffView`（双栏/统一 + Hunk 按钮 + 行级勾选暂存）、提交框（Amend/Fixup/草稿保留）。
- **Step 3.3 History 与 Commit Graph（1 周）**：虚拟列表 + `Canvas` 贝塞尔泳道图、Ref 标签、游标分页、搜索过滤、提交详情与文件 Diff。
- **Step 3.4 分支、同步与 AI 辅助（1 周）**：分支管理、添加/克隆仓库（staged 进度）、Fetch/Pull/Push 进度与取消、`--force-with-lease` 确认、`askpass` 弹窗、AI 提交消息生成（脱敏预览）、AI 设置、Quit Guard 与 `mod+k` 命令面板。

### 7.6 Phase 4：长尾功能补齐与视觉打磨（2–3 周）

- **高阶 Git 视图（1–1.5 周）**：三方冲突解决器、交互式 Rebase 弹窗（拖拽重排 + autosquash + 暂停恢复条）、Blame、Image Diff、Stash/Tag/Remote/Worktree/Submodule 面板、`.gitignore`、Hooks 编辑器、LFS、健康报告、PR 描述与创建 GitHub PR。
- **系统设置与工具集成（3–4 天）**：SSH Key 管理、代理设置、外部终端/编辑器、自定义快捷键（`ShortcutRecorder`）、Workspace 导入导出、资源监控角标。
- **玻璃材质主题（3–4 天）**：落地 `NeutralGlass`、`RadixGlass`、`LiquidGlass`（含 `OpenMono-Regular.ttf` 与旧字体名映射），补齐 `theme_test.go` 全部 WCAG 对比度断言。

### 7.7 Phase 5：打包公证与发布切换（1 周）

1. 切换 GitHub Actions `ci.yml` / `build.yml` 为 Go + `mygo build` 流水线。
2. 接入 `mygo/plugins/updater/native` 并配置独立签名密钥。
3. 发布 `v2.0.0-beta.1` 三端公测，验证 `v1.7.x` `state.db` 自动备份与无损升级。
4. 在 `v1.7.x` 末版提供升级说明；将原 Rust `main` 打 tag `v1-rust-eol`，合入 `v2-go` 并发布 `v2.0.0`，同步更新 `README.md`、`README.zh-CN.md`、`website/index.html` 与 `release.json`。
