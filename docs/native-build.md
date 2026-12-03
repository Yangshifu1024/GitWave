# GitWave 原生构建

GitWave 使用 Go 1.27.3、NSGo 和本机安装的 Git。当前目标为 Linux x64、Windows x64 和 macOS arm64。

## 开发和测试

在终端确认 `go version` 与 `git --version`。开发和 CI 使用 Git 2.46 或更新版本，完整测试还需要安装 Git LFS。应用中普通仓库可以在没有 Git LFS 的情况下使用。Linux 运行需要 GTK 4.14 或更新版本、Pango 和 Cairo。

```sh
make dev
make check
```

在仓库根目录也可以直接运行 `go tool nsgo dev`。使用 `go tool nsgo check` 做静态检查，`go tool nsgo test` 运行无窗口测试。Windows 使用 Git for Windows 的 Bash 执行格式检查脚本。

指定原生平台时，NSGo 只发现当前包的测试。要在 Linux 图形会话中验证工作台，可以从仓库根目录运行：

```sh
go -C internal/workbench tool nsgo test -target linux -run '^TestNativeHistoryFolderIndentAndDisclosure$'
```

打包版使用 GitWave 数据目录下的 `nsgo-state.db`，开发运行使用独立的 `GitWave Preview` 数据目录。可从侧栏创建工作区，然后添加或克隆本机仓库。

## 安装包

使用 NSGo CLI。在对应平台运行以下命令。

| 系统 | 命令 | 安装包 |
|---|---|---|
| Linux x64 | `go tool nsgo build -target linux_x64 -channel none` | DEB、AppImage、Arch 包 |
| Windows x64 | `go tool nsgo build -target windows_x64 -channel none` | NSIS 安装器，需要 NSIS 3.06 或更新版本 |
| macOS arm64 | `go tool nsgo build -target macos_arm64 -channel none` | DMG，需要 macOS 的签名与磁盘映像工具 |

本地安装包位于 `dist/releases`。`-channel none` 构建的应用通过「检查更新」打开 GitHub Releases。

## 正式发布与自动更新

分支推送运行静态检查和测试。`vX.Y.Z` tag 触发发布，版本需与 `nsgo.yaml` 一致。使用下一个未发布的版本号。

| GitHub Actions 配置 | 用途 |
|---|---|
| Repository variable `NSGO_UPDATES_PUBLIC_KEY` | `go tool nsgo keygen` 输出中 `public:` 后的值。发布构建将它写入临时的 `updates.key`。 |
| Secret `NSGO_UPDATES_KEY` | 同一密钥对中 `secret:` 后的值。生成一次并安全备份，后续发版沿用它。 |
| Secrets `APPLE_CERTIFICATE`、`APPLE_CERTIFICATE_PASSWORD`、`APPLE_SIGNING_IDENTITY` | 原 macOS 流程的 Base64 Developer ID Application `.p12`、证书密码和签名身份。 |
| Secrets `APPLE_API_KEY_P8`、`APPLE_API_KEY`、`APPLE_API_ISSUER` | 原 Apple 公证流程的 App Store Connect 团队 `.p8` 文本、Key ID 和 Issuer ID。 |
| Secrets `WINDOWS_SIGNING_PFX`、`WINDOWS_SIGNING_PFX_PASSWORD` | Windows 受信任 Authenticode 证书的 Base64 `.pfx` 和密码。Windows 构建需要 NSIS 3.08 或更新版本。 |

NSGo 用 Developer ID 签 macOS 应用和 DMG，向 Apple 公证并附加票据。Windows 应用、安装器和卸载器使用带时间戳的 Authenticode 签名。使用硬件令牌或云签名服务的 Windows 证书，可按该服务的配置接入 NSGo `-sign-command`。[NSGo 签名及公证](https://nsgo.dev/docs/building.md#signing)

发布构建使用 `-channel direct`，生成各平台 `appcast-<target>.xml`。CI 核对包名、版本、SHA-256 和 Ed25519 签名，再上传到 GitHub 草稿。成功后在 GitHub 审阅并发布为最新正式版本，客户端才会看到新版本。保留安装包和对应 appcast 的原文件名。[NSGo 更新机制](https://nsgo.dev/docs/building.md#updates)

首个 NSGo 直发版本需从 GitHub Releases 安装一次。发布第二个直发版本后，可从首版验证「检查更新」、签名验证、安装及重启。macOS 由 Sparkle 更新，Windows 由 WinSparkle 更新，Linux 支持 AppImage、DEB 和 Arch 包。用户可以在设置里控制自动检查，安装仍需用户确认。
