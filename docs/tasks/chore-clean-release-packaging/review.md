# 发行打包清理复核

独立复核通过。正式打包调用已同步。DEB、RPM 和 AppImage 直接安装 `usr/bin/gitwave`，AppImage 自更新使用相同路径。正式资产名、更新清单键与签名检查沿用原有约定，Windows 安装器保留许可清理与升级回退验证。

- Linux `make check` 通过。用 `stable-bundle` 构建并解包 DEB、RPM 和 AppImage，确认三个包都包含同一份授权声明，以及位于 `usr/bin/gitwave` 的 ELF。三个包均在 X11 隔离环境成功启动，稳定档案通过 SQLite `quick_check`。
- 使用测试密钥为五种正式更新资产签名，验证清单保留既有的平台键和兼容别名，且拒绝已退役的预览资产名。
- `actionlint`、Shell 语法、PowerShell 语法和 Python 语法通过。macOS 打包配置用模拟工具核对，macOS 与 Windows 安装仍需实机验收。
