# 恢复 Windows 应用图标

安装器有图标，但 Cargo 生成的应用 EXE 缺少图标资源。安装器复制应用二进制，因此资源管理器为安装后的 `gitwave.exe` 显示默认图标。

把已有多尺寸 ICO 链接到 Windows 目标。Windows 的 Cargo 测试调用系统图标提取 API 验证实际构建出的应用。运行 `make check`，并核对托管 Windows 检查。
