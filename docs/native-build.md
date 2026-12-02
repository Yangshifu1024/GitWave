# GitWave 原生构建

GitWave 使用 Go 1.27.3、NSGo 和本机安装的 Git。当前目标为 Linux x64、Windows x64 和 macOS arm64。

## 开发和测试

在终端确认 `go version` 与 `git --version`。开发和 CI 使用 Git 2.46 或更新版本，完整测试还需要安装 Git LFS。应用中普通仓库可以在没有 Git LFS 的情况下使用。Linux 运行需要 GTK 4.14 或更新版本、Pango 和 Cairo。

```sh
make dev
make check
```

也可以直接运行 `go -C cmd/gitwave tool nsgo dev -target native`。使用 `go tool nsgo check` 做静态检查，`go tool nsgo test` 运行无窗口测试。Windows 使用 Git for Windows 的 Bash 执行格式检查脚本。

打包版使用 GitWave 数据目录下的 `nsgo-state.db`，开发运行使用独立的 `GitWave Preview` 数据目录。可从侧栏创建工作区，然后添加或克隆本机仓库。

## 安装包

使用 NSGo CLI。在对应平台运行以下命令。

| 系统 | 命令 | 安装包 |
|---|---|---|
| Linux x64 | `go -C cmd/gitwave tool nsgo build -target linux_x64 -channel none` | DEB、AppImage、Arch 包 |
| Windows x64 | `go -C cmd/gitwave tool nsgo build -target windows_x64 -channel none` | NSIS 安装器，需要 NSIS 3.06 或更新版本 |
| macOS arm64 | `go -C cmd/gitwave tool nsgo build -target macos_arm64 -channel none` | DMG，需要 macOS 的签名与磁盘映像工具 |

安装包位于 `cmd/gitwave/dist/releases`。发布候选默认使用 `-channel none`。`检查更新` 会打开 GitHub Releases。正式启用签名更新时，用 NSGo 的 `keygen` 生成更新密钥，将公钥加入 `nsgo.yaml` 的 `updates.key`，通过 CI secret `NSGO_UPDATES_KEY` 注入私钥，再使用 `-channel direct`。系统安装包签名和 macOS 公证按官方参数配置。[NSGo 构建和发布](https://nsgo.dev/docs/building.md)

分支推送运行静态检查和测试。版本 tag 由 GitHub Actions 生成三端候选安装包并上传工作流产物。
