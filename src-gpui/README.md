# GitWave GPUI 工作台

GitWave 使用 GPUI Kit 0.12.0 和共享的 `gitwave-core`。可从 Workspace 切换仓库、翻页浏览 History、查看提交及文件 diff，并在 Changes 中暂存、取消暂存和提交。开发、稳定安装包和发行签名均使用原生构建流程。

## 运行

GPUI 预览版需要 Rust 1.100 或更新版本。GPUI Kit 依赖的 `gpui-pre-macros` 使用了 Rust 1.100 稳定的 `str::trim_prefix`。如果编译时报 `E0658` 或 `trim_prefix_suffix`，先更新 rustup 的 stable 工具链，再用 `cargo +stable` 启动以避开旧的目录工具链设置。[Rust 1.100 标准库](https://github.com/rust-lang/rust/blob/1.100.0/library/core/src/str/mod.rs)

```sh
rustup update stable
rustc +stable --version
```

安装 GPUI Kit 的平台构建依赖和 GitWave Rust 核心所需的 Git、TLS、系统凭证库依赖。[GPUI Kit 安装指南](https://gpui-kit.com/docs/installation) · [项目构建说明](../CONTRIBUTING.md)

从项目根目录运行 `make dev`，或直接启动 GPUI。首次运行会创建空档案，可通过 Workspace → New 创建工作区，再通过 Repository → Add 添加本地仓库。工作区目录库保存在平台本地数据目录的 `GitWave-GPUI-Preview/state.db`。

```sh
cargo +stable run --locked --manifest-path src-gpui/Cargo.toml
```

### 验证稳定档案

C1 的兼容性回放可在隔离账号或测试数据目录运行以下命令。GPUI 以可写方式打开与 Tauri 共用的 `GitWave/state.db`，并把 GPUI 布局保存在本地配置目录的 `GitWave/layout-gpui.db`。已由过渡构建导出的 WebView 偏好会在布局缺少值时导入。

```sh
cargo +stable run --locked --manifest-path src-gpui/Cargo.toml -- --stable-profile
```

稳定 AppImage、macOS 应用和 Windows NSIS 安装使用正式发行清单检查更新，安装前验证发行签名。DEB 和 RPM 显示系统包的下载与安装提示。

### macOS Apple Silicon 安装包

在 macOS 上从仓库根目录构建 `.app` 和 `.dmg`。需要 Xcode Command Line Tools、Python 3 和 Rust stable。

```sh
rustup target add aarch64-apple-darwin --toolchain stable
cargo +stable install cargo-packager --version 0.11.8 --locked
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml \
  --target aarch64-apple-darwin --features macos-preview-bundle
bash src-gpui/packaging/build-macos.sh \
  src-gpui/target/aarch64-apple-darwin/release/gitwave-gpui src-gpui/target/package
```

从 Finder 打开 **GitWave GPUI Preview.app** 会使用独立预览档案。`GPUI macOS packaging` 工作流提供签名公证后的 `.app.zip` 和 `.dmg` 候选。本地命令可用于构建开发包。

稳定安装包使用以下命令。从 Finder 打开 **GitWave.app** 时默认使用原版稳定档案。

```sh
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml \
  --target aarch64-apple-darwin --features stable-bundle
bash src-gpui/packaging/build-macos.sh --stable \
  src-gpui/target/aarch64-apple-darwin/release/gitwave-gpui src-gpui/target/package/stable
```

### Windows x64 安装包

在安装 Visual Studio C++ Build Tools 和 Windows SDK 的 Windows x64 构建机上，从仓库根目录用 PowerShell 7 运行：

```powershell
rustup target add x86_64-pc-windows-msvc --toolchain stable
cargo +stable install cargo-packager --version 0.11.8 --locked
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml `
  --target x86_64-pc-windows-msvc --features windows-preview-bundle
./src-gpui/packaging/build-windows.ps1 `
  -Binary src-gpui/target/x86_64-pc-windows-msvc/release/gitwave-gpui.exe `
  -OutputDirectory src-gpui/target/package
```

安装后从开始菜单打开 **GitWave GPUI Preview**。预览数据库位于 `%LOCALAPPDATA%\GitWave-GPUI-Preview\state.db`。`GPUI Windows packaging` 工作流上传 NSIS 安装器和 GitWave 发行签名。

稳定安装包使用以下命令。安装后从开始菜单打开 **GitWave**，默认使用 `%APPDATA%\GitWave\state.db`。

```powershell
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml `
  --target x86_64-pc-windows-msvc --features stable-bundle
./src-gpui/packaging/build-windows.ps1 `
  -Binary src-gpui/target/x86_64-pc-windows-msvc/release/gitwave-gpui.exe `
  -OutputDirectory src-gpui/target/package/stable -Stable
```

### Debian / Ubuntu 预览包

GPUI preview 工作流的 Linux 构建提供 `gitwave-gpui-preview-deb` 产物。安装后在应用菜单选择 **GitWave GPUI Preview**，桌面入口会使用上面的独立预览档案。

在目标架构的 Debian 或 Ubuntu 构建机上，安装 Rust 构建依赖和 `binutils`、`dpkg-dev`、`desktop-file-utils`、`python3`，然后从仓库根目录运行：

```sh
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml
src-gpui/packaging/build-deb.sh src-gpui/target/release/gitwave-gpui src-gpui/target/package
```

用产物的实际路径运行 `sudo apt install ./gitwave-gpui-preview_0.12.2~gpui1_amd64.deb`。替换同一版本号的 CI 快照时用 `sudo apt install --reinstall ./gitwave-gpui-preview_0.12.2~gpui1_amd64.deb`。包名、桌面标识和档案目录均带预览标识，可与稳定版共存。

仓库浏览按钮使用 XDG FileChooser 服务。安装精简桌面时，需要为 `xdg-desktop-portal` 提供匹配桌面环境的文件选择器后端。

### Linux AppImage 预览包

GPUI preview 工作流在 Ubuntu 24.04 amd64 构建后，用 Xvfb 验证 AppImage 启动和独立 SQLite 档案，再上传 `gitwave-gpui-preview-appimage` 产物。

AppImage 可直接运行，默认打开独立的 GPUI 预览档案。启动时传入 SQLite 副本路径可回放现有工作区。预览包使用宿主机的共享库、X11 或 Wayland、Vulkan 驱动、Git 和 XDG 桌面服务。已验证的 Debian 13 amd64 构建需要 glibc 2.39 或更高版本。

从仓库根目录运行以下命令。打包需要 `binutils`、`desktop-file-utils`、`python3`、可执行的 AppImage 格式 `appimagetool`，以及与应用二进制架构匹配的 Type 2 runtime。[appimagetool](https://github.com/AppImage/appimagetool/releases) · [Type 2 runtime](https://github.com/AppImage/type2-runtime/releases)

```sh
cargo +stable build --release --locked --manifest-path src-gpui/Cargo.toml
src-gpui/packaging/build-appimage.sh src-gpui/target/release/gitwave-gpui \
  src-gpui/target/package /path/to/appimagetool-x86_64.AppImage /path/to/runtime-x86_64
src-gpui/target/package/GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage
```

没有 FUSE 时，可用权限受限的临时目录解包并运行。

```sh
(
  tmp_dir=$(mktemp -d) || exit 1
  trap 'rm -rf -- "$tmp_dir"' EXIT
  TMPDIR="$tmp_dir" APPIMAGE_EXTRACT_AND_RUN=1 \
    src-gpui/target/package/GitWave-GPUI-Preview-0.12.2-gpui1-x86_64.AppImage
)
```

### Linux 稳定档案候选包

在相同构建环境用 `--stable` 生成 DEB 与 AppImage 候选，并安装 `rpm`（含 `rpmbuild`）以构建稳定 RPM。DEB 与 RPM 保留 `git-wave` 包名、`gitwave` 命令和 `GitWave.desktop`。三个候选默认启动 GPUI 并使用 `GitWave/state.db`。GPUI preview 工作流分别上传预览包和稳定档案候选。

```sh
src-gpui/packaging/build-deb.sh --stable src-gpui/target/release/gitwave-gpui src-gpui/target/package/stable
src-gpui/packaging/build-rpm.sh src-gpui/target/release/gitwave-gpui src-gpui/target/package/stable
src-gpui/packaging/build-appimage.sh --stable src-gpui/target/release/gitwave-gpui \
  src-gpui/target/package/stable /path/to/appimagetool-x86_64.AppImage /path/to/runtime-x86_64
```

### 从 SQLite 副本启动

使用已有测试 Workspace 回放时，可在 SQLite CLI 中打开 GitWave 的 `state.db`，执行 `.backup replay.db` 取得包含已提交 WAL 记录的副本，再传入副本的实际路径。副本中的路径仍指向本机仓库，Changes 的暂存与提交会写入对应的 Git index 和 refs。[测试数据与操作步骤](../docs/tasks/refactor-gpui-workbench/baseline.md)

```sh
cargo +stable run --locked --manifest-path src-gpui/Cargo.toml -- /path/to/replay.db
```

要迁移旧 WebView 的界面偏好，先在同一系统账号下启动含导出功能的 Tauri 过渡构建，再启动 GPUI。过渡构建启动时按允许列表写入 `GitWave-GPUI-Preview/webview-preferences.json`。GPUI 首次读到导出时会补齐缺失项，之后保留已在 GPUI 保存的选择。已发布的 Tauri v0.12.2 需要通过归档提交中的过渡构建导出。当前 GPUI 仍会读取导出文件。[过渡构建源码](https://github.com/Yangshifu1024/GitWave/tree/f22a285a640b3a3b56e0e2572126a8188c387b45)

打开仓库后，侧栏的 Repo health 可用鼠标、Enter 或 Space 展开，查看当前仓库的未推送提交、冲突残留、变更文件、陈旧分支、大文件、分支和标签数量。底栏显示当前分支，Operation history 可打开本次会话的操作记录。

Changes 的提交编辑区支持多行消息、Commit 类型和拖动分隔条。草稿在当前会话按仓库保留。暂存文件并输入消息后，可点击 Commit 或在编辑器内按 Ctrl+Enter 或 Cmd+Enter。提交失败时可继续编辑草稿，提交成功后可以在 History 定位新提交。

Amend 会先显示确认弹窗。确认后用当前提交的消息预填草稿，点击 Amend Commit 或使用提交快捷键才会改写该提交。分支有 upstream 时，弹窗显示发布历史的提示。

在 Changes 选中已修改的文件，可从 diff 的 Stage selected changes 或 Unstage selected changes 打开预览。可应用整个 hunk，或勾选同一 hunk 的增加行和删除行后应用所选行。预览过期时可用 Retry 刷新。当前文件的暂存层或未暂存层没有剩余改动时，弹窗会自动关闭。

Unstaged 分组的 More 可丢弃全部或选中的未暂存改动。确认窗口会列明是否包含永久删除的未跟踪文件。确认后，已跟踪文件恢复到暂存版本，已暂存内容保留。

右键点击未暂存文件，或聚焦该文件后按 Shift+F10，可打开单文件操作菜单。丢弃前会显示确认。对未跟踪文件可选文件路径、父目录或扩展名追加到仓库根目录的 `.gitignore`，文件仍保留在工作树中。

Changes 的 Edit .gitignore 打开当前仓库的规则编辑器。右下角可拖动调整文本区高度，Save 保存并刷新 Changes，Esc 取消。读取已有规则失败时，编辑器保留磁盘上的原文件。

发生文本合并冲突时，从顶部 Resolve 或 Changes 的 Resolve conflicts 打开冲突工作区。选择文件后可查看双方和共同祖先，使用一方文本或手动编辑。Mark resolved 更新当前文件并暂存。Abort merge 通过系统 Git 中止当前合并，保留无关的本地修改。

顶部工作区选择器列出所有 Workspace，并用勾标记当前项。鼠标或键盘可打开菜单，方向键移动焦点，输入名称前缀可定位，Enter 确认，Esc 返回触发按钮。

选中工作区后，Workspace → AI 直接打开该工作区的 AI provider 设置。

首次使用预览时，工作区选择器从未选中状态开始。即使数据库中已有 Workspace，也会先显示选择指引，可收起或调整侧栏，并打开本次会话的操作记录。

工作区中没有仓库或所有路径均缺失时，工作台显示仓库选择指引。Branches 和 Recovery 可分别展开；失效标签带琥珀色圆点，可获得焦点。使用方向键或 Home / End 浏览仓库标签时，可用仓库会随焦点切换。标签超出窗口宽度时，可在标签栏滚动，或点击两端的箭头按可见宽度的 80% 翻动。

预览以 SQLite 只读模式打开传入的文件。选过工作区后，重启会恢复上次的工作区和仓库；上次的仓库无法打开时，会选该工作区中第一个仍能打开的仓库。工作区与仓库 ID 保存在独立的预览配置库，历史列表中的提交、文件和滚动位置保留在当前进程中。点击仓库标签、commit、文件树和 diff 模式按钮可走完整条读取路径。工作台的 5px 分隔条支持鼠标拖动、双击复位、Tab 聚焦、方向键和 Shift + 方向键调节，Home 恢复默认，End 调到上限。比例保存在用户配置目录下独立的 `GitWave-GPUI-Preview/layout.db`，切库与重启都会恢复。每个仓库保留自己的模式、提交、工作区文件和 diff 选择。在 History 中可用 Tab 聚焦提交，Enter 选行，Space 与 Shift+Space 分别向下和向上翻页。HEAD 标记会随仓库刷新，可与查看中的另一条提交同时显示。同一提交上的同名本地与远端分支会合成同步徽标，点击 +N 可查看该行的全部标签和分支。可用 Search commits 按提交消息、作者和 SHA 搜索，继续加载较早的匹配项，并跳到对应提交。可在 History 设置比较基点、比较两个提交或查看选中文件的第一父提交历史，点击历史记录会在图中定位。Changes 对当前仓库每两秒刷新，支持方向键、Home / End、Ctrl 或 Command 多选、Shift 范围选择和 Focus diff。

## 验证

```sh
cargo +stable fmt --manifest-path src-gpui/Cargo.toml -- --check
cargo +stable clippy --locked --manifest-path src-gpui/Cargo.toml --all-targets -- -D warnings
cargo +stable test --locked --manifest-path src-gpui/Cargo.toml
cargo +stable build --locked --manifest-path src-gpui/Cargo.toml
```

代码字体使用仓库中已构建的 Roboto Mono 字体。需要重新生成字形时，解压 Fontsource Roboto Mono 5.3.0 的归档，用安装了 fontTools 4.61.1 的 Python 执行 `python src-gpui/assets/roboto-mono/build.py /path/to/fontsource/package`。[字体归档](https://registry.npmjs.org/@fontsource/roboto-mono/-/roboto-mono-5.3.0.tgz) · [字体授权](assets/roboto-mono/OFL.txt)

三端界面与交互按迁移方案逐项验收。各步骤的回放结果与剩余差异记录在交付报告中。[迁移计划](../docs/tasks/refactor-gpui-workbench/plan.md) · [交付报告](../docs/tasks/refactor-gpui-workbench/review.md)

History 按系统时区取日，再按区域选择历法和数字系统。公历和波斯历的年月日顺序、补零、纪元文字来自 Linux 基准 WebKitGTK（JavaScriptCore 2.54.3），包括显式指定 ISO 或波斯历的情况。原生构建直接读取约 8 KiB 的已提交数据。更新规则时，在装有基准 JavaScriptCore 的 Linux 环境运行下列命令，参数为本地 CLDR 语言标签清单。[CLDR 49.0.0 标签清单](https://raw.githubusercontent.com/unicode-org/cldr-json/49.0.0/cldr-json/cldr-core/availableLocales.json) · [数据授权](assets/history-dates/LICENSE)

```sh
python src-gpui/assets/history-dates/generate.py /path/to/availableLocales.json
```
