# GitWave

[English](README.md) · 简体中文

GitWave 是一款使用 Rust 和 NSH 构建的桌面 Git 客户端，提供可选的 AI 辅助功能。[官网](https://gitwave.work)

## 下载

[下载 GitWave](https://github.com/Yangshifu1024/GitWave/releases/latest)，支持 macOS arm64、Windows x64 和 Linux x64。GitHub Releases 提供已签名并通过公证的 macOS 归档包、Windows 安装程序和 Linux 应用归档包。[发布历史](https://github.com/Yangshifu1024/GitWave/releases)

## 功能

- **工作区** — 整理仓库，通过侧边栏切换，并按仓库分别保存选择状态和草稿。
- **历史与变更** — 搜索提交，查看差异与逐行归属（blame），按差异块或逐行暂存，并解决合并冲突。
- **Git 操作** — 管理分支、标签、贮藏（stash）、工作树和子模块。在工作台执行 fetch、pull、push 和 rebase。
- **AI 辅助** — 起草提交消息和 PR 描述、解释变更，并在向已配置的提供商发送文本前预览内容。
- **外观** — NSH Neutral、Radix 和毛玻璃，以及液态玻璃：清透的边框叠在静止的色斑上。macOS 上窗口会模糊背后的桌面；Windows 和 Linux 上同一套材质画在不透明的画布上。

## 开发

所有平台均需安装 Rust 1.100 或更新版本、GNU Make、Python 3 和 [NSH 0.8.1 CLI](https://github.com/longbridge/nsh/releases/tag/v0.8.1)。

| 平台 | 依赖 |
| --- | --- |
| Linux x64 | GTK 4、WebKitGTK 6，以及 [CI 使用的原生构建依赖](.github/workflows/nsh-package-check.yml) |
| Windows x64 | MSVC 和 Windows SDK。打包还需 Inno Setup。 |
| macOS arm64 | Xcode 命令行工具 |

| 命令 | 用途 |
| --- | --- |
| `make dev` | 使用隔离的开发配置运行桌面应用 |
| `make check` | 检查格式和翻译、运行 lint 与测试 |
| `make build` | 运行检查并为当前平台打包 |
| `make gc` | 使用 `cargo-gc` 清理过期的 Cargo 构建产物 |

### 可选构建加速与清理工具（`sccache` 与 `cargo-gc`）

- **[`sccache`](https://github.com/mozilla/sccache)** 用于跨分支与 worktree 复用 Rust 编译缓存：
  - 通过 `brew install sccache`（macOS）或 `cargo install sccache --locked` 安装。
  - 通过 `export RUSTC_WRAPPER=sccache` 或在 `~/.cargo/config.toml` 的 `[build]` 下配置 `rustc-wrapper = "sccache"` 启用。
  - 运行 `sccache --show-stats` 查看缓存命中统计。
- **[`cargo-gc`](https://github.com/leostera/cargo-gc/releases/tag/v0.2)** 用于控制 `target/` 目录体积（仓库 `.cargo/config.toml` 默认保留 4 代产物、每个 profile 上限 `12G`）：
  - 通过 `cargo install --git https://github.com/leostera/cargo-gc --tag v0.2 --locked` 安装。
  - 安装后 `make lint`、`make test` 和 `make check` 会自动通过 `cargo gc` 执行；也可手动运行 `make gc` 或 `cargo gc --dry-run` 清理或预览过期产物。

贡献流程见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 许可证

[MIT](LICENSE) © Yangzhenbiao
