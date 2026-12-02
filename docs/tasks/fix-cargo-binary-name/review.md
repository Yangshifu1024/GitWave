# Cargo 可执行文件命名复核

独立复核确认应用包名为 `gitwave`，Cargo 自动发现 `src/main.rs` 中唯一的 `gitwave` 二进制目标。Cargo.lock 的变化仅涉及应用包名，三平台工作流和 Windows 图标检查已使用新构建路径。

- Linux `make check` 通过，692 项测试通过，2 项跳过。`actionlint`、打包脚本语法及 `git diff --check` 均通过。
- 使用新构建的 `gitwave` 打包并检查了预览和稳定 DEB。macOS 预览和稳定打包入口通过模拟校验。macOS、Windows 原生安装验收留待实机执行。
