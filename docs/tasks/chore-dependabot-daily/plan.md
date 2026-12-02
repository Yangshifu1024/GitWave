# Dependabot 每日检查

Cargo 依赖从仓库根目录扫描。将 GitHub 仅在工作日执行的 `daily` 改为每天 09:00 的计划，使用 `Asia/Shanghai` 时区。

校验配置文件并运行 `make check`。合并后在 GitHub Actions 中确认新版配置已启动根目录 Cargo 检查。
