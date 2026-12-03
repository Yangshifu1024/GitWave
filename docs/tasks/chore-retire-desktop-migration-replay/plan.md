# 退役桌面迁移回放

- 将 Tauri 对照回放、夹具、截图和验收报告从当前工作树移出，保留[固定提交归档](../refactor-gpui-workbench/README.md)。
- 删除迁移回放的手动工作流和仅供该回放使用的夹具测试调用。日常检查继续覆盖格式、Clippy、Rust 测试和翻译。
- 统一绝对日期及时间的显示格式，使用系统时区。
- 将界面 crate 命名为 `gitwave-ui`。自有 crate 统一继承 Cargo 工作区版本，发行技能同步版本和 lockfile。
- 更新运行及 CI 说明。检查 tag 打包、原生启动验证和 Windows 安装升级回退仍由原发行工作流接入。

验收包括 `make check`、归档快照核对和现行入口引用检查。
