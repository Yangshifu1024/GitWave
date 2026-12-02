# Windows 应用图标审查

代码审查通过。已从 v1.0.0 发布安装器复现。外层安装器包含 Windows 图标，包内应用只有 manifest 资源。修复为 Windows 目标的应用 EXE 链接现有 ICO。资源 ID 1 与 GPUI 的窗口图标加载一致。安装脚本继续复制应用二进制。

本地 `make check` 和 `git diff --check` 通过。Windows 托管测试将在 Cargo 生成的实际应用 EXE 中检查图标组。
