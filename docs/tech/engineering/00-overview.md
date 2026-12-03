# GitWave · 工程约定

> 工程实践与质量门禁。Git 工作流与分支 / Commit / PR 规则见 `AGENTS.md`，本目录仅补充工程层面未覆盖的内容。

## 代码风格与测试

Rust 代码使用 rustfmt 和 Clippy。可选的 pre-commit hook 运行这两项检查。提交说明遵循 Conventional Commits。

`make check` 检查 Cargo 工作区的格式、Lint 和测试，并校验中英文翻译目录。核心覆盖领域、应用以及 SQLite、libgit2、HTTP、代理和凭证存储适配器。GPUI 工作台有原生单元测试。

应用保存代理设置后发布新的配置快照。Git 传输、AI 请求、更新下载和子进程按各自操作使用快照。Git 的仓库和远端代理配置优先，启动环境与系统代理提供回退来源。

## 错误处理与日志

### 错误分类

| 类别 | 例子 | 用户文案策略 |
|---|---|---|
| **网络** | fetch / push 失败 | "网络不可达，检查代理 / VPN" |
| **凭证** | auth 失败 | "凭证被拒绝，请检查 SSH key / HTTPS helper 配置" |
| **权限** | EACCES | "权限不足，尝试以管理员 / 调整文件权限" |
| **版本冲突** | rebase / merge 冲突 | "需要手动解决冲突，已为你打开冲突面板" |
| **协议** | 远端协议不支持 | 明确说明支持范围（git / https / ssh / ssh+git） |
| **未知** | 其他 | "未知错误，已记录，请反馈 issue（附 trace id）" |

所有错误必须带 **trace id**（短 UUID），日志与 UI 文案双向可查。

### 日志

- **Rust**：`tracing` + 结构化字段；日志写在 `dirs::data_dir()/GitWave/logs/`
- **崩溃**：无自动上报。不上传用户路径与仓库内容
- **PII 过滤**：AI prompt 与部分错误日志过 scrubber；不是每一条 tracing 事件都经过同一套规则

## CI 与发行

`ci.yml` 在普通分支推送时执行三平台 Clippy 和测试。版本标签启动 `build.yml` 打包、验证安装包和签名并上传发行草稿。Windows 打包会验证 NSIS 升级与回退。发行发布后部署静态官网。macOS 发行额外使用 Developer ID 签名及公证。DEB 和 RPM 使用系统包更新提示，AppImage、macOS .app 和 NSIS 支持应用内更新。[发行步骤](../../../.agents/skills/gitwave-release/SKILL.md)

## 仓库目录

- `src/` 为 GPUI 工作台与更新器。
- `crates/gitwave-core/` 为共享 Rust 核心与 SQLite 迁移。
- `packaging/` 和 `crates/gitwave-release-signer/` 为原生打包及发行签名工具。
- `release.json` 提供应用版本和更新配置。
- `site/` 为静态官网。

## 安全

- **API key**：仅 OS Keychain；内存中按需解密使用，不落盘
- **AI prompt 脱敏**：对系统提示和用户内容先按凭证标记、token 前缀和私钥特征遮盖整行，再遮盖常见邮箱与可识别的电话号码。预览与 provider 故障转移复用同一份脱敏文本；完整 blob 的私钥筛查发生在选择 diff hunk 之前。覆盖示例见 [F019](../../pm/features/F019-ai-redaction-preview.md)。
- **发送路径**：直接生成和预览后发送都使用经过本地脱敏的消息。
- **不收集**任何用户代码、提交内容、commit message 至服务端（除非用户主动通过 AI 调用上传）
- **本地优先**：diff 默认不离开本机；所有网络调用显式列出

## 性能预算

- 应用冷启动到首个可交互界面：< 1s（macOS Apple Silicon 基线）
- history 图打开到首次可交互：< 500ms（10k commit 仓）
- 单文件 diff 渲染：< 200ms（1MB 文件）
- 后台 git 操作不阻塞 UI：取消令牌 + tokio task

## 文档同步

- 任何用户可感知行为变更 → 同步更新 `docs/pm/core/`
- 任何技术选型 / 架构变更 → 同步更新 `docs/tech/`
- 任何具体 PR / 任务执行过程 → 同步更新 `docs/tasks/<任务名>/`
- 见 `AGENTS.md` "技术文档归属"小节的判定规则
