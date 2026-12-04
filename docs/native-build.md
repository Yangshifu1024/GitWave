# GitWave 原生桌面应用

桌面工作台由 Rust 和 NSH 0.8.0 构建，Git 操作由共享的 `gitwave-core` 执行。

## 运行

安装 Rust 1.100 或更新版本、NSH 0.8.0 及所在平台的原生依赖。Linux 需要 GTK 4 和 WebKitGTK 6 构建工具，Windows 需要 MSVC、Windows SDK 和 Inno Setup，macOS 需要 Xcode Command Line Tools。[NSH v0.8.0](https://github.com/longbridge/nsh/releases/tag/v0.8.0) · [项目构建说明](../CONTRIBUTING.md)

```sh
make dev
make check
```

开发运行把工作区数据库存入本机数据目录的 `GitWave-NSH-Preview/state.db`。可以通过 **工作区 → 新建** 建立测试工作区，再用 **仓库 → 添加** 注册本地仓库。

## 验证稳定档案

安装包默认打开既有的 `GitWave/state.db`，Windows 上位于 `%APPDATA%`。首次打开时从原有 GPUI 布局档案导入当前工作区、布局比例和应用偏好。数据库内已有的 NSH 偏好优先。仓库的工作目录、历史和暂存内容继续由各自的 Git 仓库保存。

在隔离数据目录验证迁移时，使用真实工作区数据库的副本和本机配置目录下的 `GitWave/layout-gpui.db` 副本。首次从 GPUI 切换时，打开对应平台的 NSH 安装包。安装后使用应用内更新检查。

## 打包

在目标系统的仓库根目录运行对应命令。各平台的包默认生成在 `package/`。

| 平台 | 命令 | 产物 |
|---|---|---|
| Linux x64 | `nsh package --target linux --out package` | 应用目录和 tar.gz |
| Windows x64 | `nsh package --target windows --out package` | Inno Setup 安装器和更新 ZIP |
| macOS arm64 | `nsh package --target macos --arch arm64 --out package` | .app 和更新归档 |

`make build` 先运行本地检查，再打包当前平台。版本标签启动 GitHub Actions，签名并公证 macOS 应用，为三平台归档生成签名更新清单，并上传到 GitHub Release 草稿。[发布流程](../.agents/skills/gitwave-release/SKILL.md)

## 更新

生产安装包读取 `nsh-latest.json` 和同目录的 `latest.json.sig`，更新前校验清单签名及安装包摘要。可在设置中开关启动时检查更新，也可手动检查和安装。安装在应用退出时完成。

`NSH_UPDATE_PUBLIC_KEY` 仓库变量配置包内信任的公钥，`NSH_UPDATE_SIGNING_KEY` 仓库密钥由发布工作流读取。验收工作流在测试运行器生成临时密钥和本机更新源，实际执行安装和更新。[打包验收](../.github/workflows/nsh-package-check.yml)
