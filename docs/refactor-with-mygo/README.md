# GitWave Go + MyGo 重构工程方案

> 基线版本：GitWave Rust `v1.7.4`（6 个 workspace crates，191 个 `.rs` 文件，共 **83,531 行** Rust 代码，663 个 `#[test]` + 17 个 `#[tokio::test]`）。  
> 目标技术栈：**Go 1.27+**（`CGO_ENABLED=0`） + **[egoist/mygo](https://github.com/egoist/mygo)** 原生 GPU UI + 参考 **[jesseduffield/lazygit](https://github.com/jesseduffield/lazygit)** `pkg/commands` 自研的 Git CLI Wrapper + 纯 Go SQLite（`modernc.org/sqlite`）。  
> 编写日期：2026-12-08

## 1. 文档导航

| 文档 | 核心内容 | 适用角色 |
| --- | --- | --- |
| [01-architecture-and-repo-layout.md](./01-architecture-and-repo-layout.md) | 目标仓库目录结构、模块边界与依赖规则、并发与 UI 线程模型、Crate → Package 映射 | 架构师 / 全体开发者 |
| [02-domain-and-error-codes.md](./02-domain-and-error-codes.md) | 领域模型、JSON 兼容约束、259 个稳定错误码与翻译校验联动 | 后端开发者 |
| [03-storage-and-compatibility.md](./03-storage-and-compatibility.md) | SQLite Schema、与 Rust `v1.7.4` `state.db` 零迁移升级兼容、全量 `app_settings` 键与 Keychain 兼容 | 后端开发者 |
| [04-git-cli-wrapper.md](./04-git-cli-wrapper.md) | 参考 Lazygit `pkg/commands` 的 `internal/gitcli` 完整设计、命令映射表、内存 Patch 引擎、无 PTY 交互式 rebase | Git 核心开发者 |
| [05-core-application-and-infra.md](./05-core-application-and-infra.md) | Use Cases 编排、AI 子系统、基础设施（第 1–5 节）与 `egoist/mygo` UI 架构、42 文件映射、5 套主题材质、i18n（第 6 节） | 后端 / UI 开发者 |
| [08-testing-ci-and-release.md](./08-testing-ci-and-release.md) | 分层测试策略、680 测试迁移矩阵、CI/CD 与公证发布（第 1–6 节）及 Phase 0 PoC（含 Go/No-Go 门禁）至 Phase 5 路线图（第 7 节） | QA / DevOps / 负责人 |

## 2. 核心结论与重构动机

**结论：可行性高，建议以“先 PoC 后分阶段并行演进”的方式推进，禁止在 PoC 达标前停更现有 Rust 主线。**

1. **移除重型 C/C++ 编译链**：现行 `gitwave-git` 静态链接 vendored `libgit2` 与 `openssl`，跨平台编译慢且维护 patch 成本高；迁移至纯 Go + Git CLI Wrapper 后，可在 `CGO_ENABLED=0` 模式下实现全平台快速构建。
2. **Git 行为 100% 与用户环境一致**：纯 Git CLI 天然兼容 `.gitconfig`、`includeIf`、Git hooks、LFS、SSH 配置与 `git credential helper`，消除 `libgit2` 长期存在的协议/过滤器/SHA-256 兼容差异。
3. **UI 控件与材质高度契合**：[MyGo Native UI](https://github.com/egoist/mygo/blob/main/docs/ui/README.md) 原生提供零 WebView 的 GPU 渲染、`ui/editor.DiffView`（支持 hunk 按钮与补丁解析）、流式 `ui/markdown`、`ui/command` 命令面板、`Outline` 虚拟化树，以及 macOS 26 Liquid Glass / Windows 11 Mica 材质（见 [vibrancy.go](https://github.com/egoist/mygo/blob/main/vibrancy.go)）。
4. **核心产品原则保持不变**（继承自 `AGENTS.md`）：
   - **AI 是协作者而非替代者**：禁止自动 commit / push / merge；发送 diff 前必须预览并脱敏。
   - **Local-first 与隐私可控**：diff 默认不离开本机；HTTPS 凭据走 `git credential helper`；SSH 使用系统 agent/密钥。
   - **Workspace 是抽象主入口**：无文件系统实体，不依赖根目录；支持多 Workspace，各自持久化活动仓库、AI prompt 模板与离线规则；AI provider 配置全局共享。
   - **双语 UI 保持兼容**：完整保留中英双语（`en` / `zh-CN`）及全部 23 个翻译命名空间。

## 3. 现有代码规模基线（`v1.7.4`）

| Crate | `.rs` 文件数 | 代码行数（LOC） | `#[test]` 数量 | 核心职责 | Go 目标包 | 迁移难度 |
| --- | ---: | ---: | ---: | --- | --- | --- |
| `gitwave-domain` | 20 | 2,332 | 34 | 领域模型、259 个错误码、泳道路由 | `internal/domain` | 低 |
| `gitwave-storage` | 8 | 2,165 | 29 | SQLite、4 个迁移、profile 与导出 | `internal/storage` | 低 |
| `gitwave-git` | 37 | 24,823 | 342 | `git2` 适配、部分暂存、交互式 rebase、同步 | `internal/gitcli` | 高 |
| `gitwave-core` | 83 | 27,397 | 225 | Use Cases、AI、SSH、外部工具、代理 | `internal/app`, `internal/infra` | 中 |
| `gitwave-ui` | 42 | 26,765 | 33 | NSH 0.8.1 界面、5 套主题、快捷键 | `internal/ui` | 高 |
| `gitwave-desktop` | 1 | 49 | 0 | 桌面程序入口 | `cmd/gitwave` | 低 |
| **合计** | **191** | **83,531** | **663（+17 异步）** | — | — | — |

## 4. 关键架构决策记录（ADR）

| 编号 | 决策 | 选择 | 放弃的备选 | 核心理由 |
| --- | --- | --- | --- | --- |
| **ADR-01** | 重构模式 | 独立目录/分支并行孵化，发布为 `v2.0.0` | 在 Rust 中通过 FFI 混编 Go | 避免双重运行时与 ABI 维护成本，同时保留 `v1.7.x` 持续修复能力 |
| **ADR-02** | UI 框架 | `egoist/mygo` 纯 Go 原生 GPU UI | Wails / WebView、Gio、Fyne | 原生 `DiffView` + `Markdown` + `Liquid Glass` + `updater` + `CGO_ENABLED=0` |
| **ADR-03** | Git 实现 | 参考 Lazygit 自研 `internal/gitcli` | 直接 `import` Lazygit；或纯 `go-git` | Lazygit `pkg/commands` 耦合 TUI 与 fork 版 `go-git`；`go-git` 缺 rebase/worktree/LFS 完整支持 |
| **ADR-04** | SQLite 驱动 | `modernc.org/sqlite`（纯 Go） | `mattn/go-sqlite3`（依赖 CGO） | 保持全仓库 `CGO_ENABLED=0`，简化交叉编译与 CI |
| **ADR-05** | 数据兼容性 | 直接读写现有 `state.db` 与 Keychain 项 | 另建新库要求用户手动导入 | 老用户从 `v1.7.x` 升级到 `v2.0.0` 无感保留 Workspace、偏好与密钥 |
| **ADR-06** | 最低 Git 版本 | 运行时校验 `git >= 2.32.0` | 兼容任意古老版本 | 统一依赖 `--porcelain=v2`、`switch`/`restore`、worktree/rebase 现代语义（与 Lazygit 一致） |
| **ADR-07** | MyGo 版本锁定 | 锁定 `go.mod` 精确 tag（如 `v1.0.0-beta.4`），待 `v1.0.0` 正式版升级 | 追踪 `main` 分支 | `mygo` 近期仍有破坏性样式/上下文 API 改动（见 [Releases](https://github.com/egoist/mygo/releases)） |

## 5. 主要风险与缓解矩阵

| 风险 | 等级 | 触发场景 | 缓解措施 |
| --- | --- | --- | --- |
| `mygo` 1.0 beta API 变动 | 高 | 升级 `mygo` 版本时编译失败 | 锁定依赖版本；UI 层封装 `internal/ui/kit` 隔离基础控件与样式 token |
| Linux GPU/Wayland 兼容问题 | 高 | NVIDIA 专有驱动、多窗口 GL/Vulkan 回退（见 [#1219](https://github.com/egoist/mygo/issues/1219)、[#680](https://github.com/egoist/mygo/issues/680)） | Phase 0 即纳入 Ubuntu 24.04（X11 + Wayland）实测；保留 CPU 渲染回退检测 |
| Windows 高频 `git.exe` 进程开销 | 高 | 大仓自动刷新、批量读文件/图片 blob | 合并查询（`status --porcelain=v2 -z` / `for-each-ref`）、常驻 `cat-file --batch`、防抖缓存 |
| 多仓库并发写 `.git/index.lock` | 中 | 后台 fetch 与前台 stage/commit 重叠 | 按规范化 repo 路径分配 `RepoLocker`（写互斥/读并发） |
| 凭据弹窗阻塞或卡死 | 中 | HTTPS 私有仓或带密码 SSH key | 强制 `GIT_TERMINAL_PROMPT=0` + `GIT_ASKPASS`/`SSH_ASKPASS` 本地回环/管道回调 |
| 老用户升级后自动更新断链 | 中 | `v1.x` NSH 更新源与 `v2.x` MyGo 更新源格式不同 | `v1.x` 末版提供升级说明或桥接清单，详见 [08-testing-ci-and-release.md](./08-testing-ci-and-release.md) |

## 6. 外部参考

- `egoist/mygo` 仓库与架构：https://github.com/egoist/mygo
- MyGo Native UI 文档：https://github.com/egoist/mygo/blob/main/docs/ui/README.md
- MyGo Diff Viewer 文档：https://github.com/egoist/mygo/blob/main/docs/ui/diff-viewer.md
- MyGo 性能基准：https://github.com/egoist/mygo/blob/main/docs/ui/performance.md
- MyGo 发布记录：https://github.com/egoist/mygo/releases
- MyGo 社区组件库参考：[lobehub/lobe-mygo](https://github.com/lobehub/lobe-mygo)、[josexy/nuxt-ui-go](https://github.com/josexy/nuxt-ui-go)
- Lazygit 架构文档（DeepWiki）：https://deepwiki.com/jesseduffield/lazygit/2-architecture
- Lazygit 仓库：https://github.com/jesseduffield/lazygit
