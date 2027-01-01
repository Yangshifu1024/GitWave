# GitWave

[English](README.md) · 简体中文

GitWave 是一款使用纯 Go（`CGO_ENABLED=0`）与 [MyGo](https://github.com/egoist/mygo) 构建的原生桌面 Git 客户端，提供可选的 AI 辅助功能。[官网](https://gitwave.work)

## 下载

[下载 GitWave](https://github.com/Yangshifu1024/GitWave/releases/latest)，支持 macOS arm64、Windows x64 和 Linux x64。GitHub Releases 提供 macOS 磁盘镜像（`.dmg`）、Windows NSIS 安装程序、Linux 归档/发行包及签名自动更新清单。[发布历史](https://github.com/Yangshifu1024/GitWave/releases)

## 功能

- **工作区** — 整理仓库，支持拖拽调整侧边栏仓库列表高度与实时筛选、通过侧边栏或命令面板快速切换仓库，并按仓库分别保存选择状态和草稿。
- **比较与追溯** — 按住 Ctrl（macOS 上为 Cmd）点击第二个提交即可比较两者。在历史面板的“比较”中可输入两个 ref 并选择合并基准。工作区或提交文件的“文件历史”显示从 HEAD 可达的路径变更。
- **历史与变更** — 搜索提交，查看差异与逐行归属（blame），按区块或逐行暂存/丢弃，并解决合并冲突。
- **Git 操作** — 管理分支、标签、贮藏（stash）、工作树和子模块；在工作台执行 fetch、pull、push 与交互式 rebase。
- **撤销与重做** — 提交、重置、改写历史或删除分支后，可通过“编辑 → 撤销上次 Git 操作”预览并恢复分支。最近 50 次操作记录保存在本地。
- **AI 辅助** — 起草提交消息和 PR 描述、解释差异/提交/冲突，并在向已配置的提供商发送前预览与脱敏提示词。
- **外观** — 默认（Default）、毛玻璃（Glass）与液态玻璃（Liquid Glass）三种材质，支持 macOS 与 Windows 原生窗口通透效果。

## 提交签名

GitWave 使用当前仓库生效的 Git 配置。使用 OpenPGP 时，设置 `commit.gpgsign=true`，并将 `user.signingkey` 设为签名密钥。使用 SSH 签名需要 Git 2.34 或更高版本，将 `gpg.format` 设为 `ssh`，并将 `user.signingkey` 设为签名密钥路径或由本地 agent 提供的公钥。配置 `gpg.ssh.allowedSignersFile` 可验证受信任的 SSH 签名者。需要口令时通过本地 agent 或图形 pinentry 解锁。在通用设置查看生效配置，在历史记录中打开已签名提交可查看验证结果。

## 开发

安装 Go 1.27+、Git >= 2.32.0、GNU Make 与 Python 3。全仓采用纯 Go（`CGO_ENABLED=0`）构建，使用 `modernc.org/sqlite` 与原生 Git CLI，无需 C 编译器或 `libgit2` 头文件。

| 命令 | 用途 |
| --- | --- |
| `make dev` | 使用隔离的 `GITWAVE_PROFILE=dev` 档案启动桌面应用 |
| `make check` | 运行格式化检查、`go vet`、全量单测与 UI 无头测试、`-race` 竞态检测、翻译校验及构建 |
| `make build` | 构建 `CGO_ENABLED=0` 桌面可执行文件到 `build/gitwave` |
| `make package` | 调用 `go tool mygo build` 生成原生安装包与签名更新清单 |

贡献流程见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 许可证

[MIT](LICENSE) © Yangzhenbiao
