# 代理快照与 Rust 2024 独立评审

独立源码复核通过。Git 传输、凭证助手和递归子模块使用同一份代理快照。保存新设置时，正在运行的操作继续使用已有配置，后续操作读取新配置。子进程通过自己的 `Command` 环境接收代理设置。

- Git 仓库配置保留优先级，代理回退按请求实际地址计算。IPv4 和 IPv6 回环地址均可直连。
- 明文 HTTP 在代理连接上发送请求行、正文与分块结束符。请求行保留主机、路径和查询参数，并省略 URL 中的源站凭据。
- 代理地址或登录信息变化时清理旧连接和认证状态。同一代理的认证重试保留对应状态。WinHTTP 使用实际代理地址检查默认凭据的适用范围。
- `gitwave-core`、`gitwave-ui` 和 `gitwave-release-signer` 统一继承 workspace 的 Rust 2024 edition。Core 的 `rustfmt` 保留既有排版。

## 验证范围

Linux 自动化测试覆盖代理切换、Git 配置优先级、IPv4／IPv6 回环、HTTP 到 HTTPS CONNECT 重定向后的认证隔离，以及通过 Git 自带 HTTP 后端的 Fetch 和 Push。macOS 和 Windows 实机验证沿用发行验收安排。

- Linux `make check` 通过，692 项测试通过，2 项跳过。格式、Clippy 和翻译目录检查均通过。
- `cargo metadata --locked --no-deps` 确认三个自有 crate 均使用 Rust 2024。`git diff --check` 通过。
